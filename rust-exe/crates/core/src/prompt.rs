use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::LazyLock;

pub const LONG: &str = "Index-Nailong-9B";
pub const MODELS: [&str; 4] = [
    "Index-Translate-35B-A3B",
    "Index-Translate-9B",
    "Index-Translate-2B",
    LONG,
];
pub const PUBLIC: &str = "https://index-translate.bilibili.com/v1";

#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct Request {
    pub text: String,
    pub image: String,
    pub source: String,
    pub target: String,
    pub model: String,
    pub instruction: String,
    pub endpoint: String,
    pub key: String,
    pub custom: bool,
    pub stream: bool,
    pub fallback: bool,
    pub first_seconds: u64,
    pub group: String,
    pub cache: bool,
    pub days: u32,
    pub capacity: u32,
    pub temperature: f64,
    pub timeout: u64,
    pub max_tokens: Option<usize>,
    pub thumbnail: String,
    #[serde(skip)]
    pub history_preview: Vec<u8>,
    #[serde(skip)]
    pub restored_image_digest: String,
    pub history_limit: Option<u32>,
    pub batch_concurrency: Option<usize>,
    pub source_process: String,
}

fn language(code: &str) -> Option<&'static str> {
    static CATALOG: LazyLock<Value> =
        LazyLock::new(|| serde_json::from_str(include_str!("../../../src/catalog.json")).unwrap());
    CATALOG["languages"]
        .as_array()?
        .iter()
        .find(|p| p[0] == code)?[1]
        .as_str()
}

impl Request {
    pub fn base(&self) -> Result<String, String> {
        let s = if self.custom {
            self.endpoint.trim()
        } else {
            PUBLIC
        };
        let base = s
            .trim_end_matches('/')
            .trim_end_matches("/chat/completions");
        let url = reqwest::Url::parse(base).map_err(|_| "请填写有效的接口地址")?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host().is_none()
            || url.password().is_some()
            || !url.username().is_empty()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.port() == Some(0)
            || self.model.trim().is_empty()
            || (!self.custom && !MODELS.contains(&self.model.as_str()))
        {
            return Err("请检查模型和接口地址".into());
        }
        Ok(base.to_owned())
    }

    pub fn payload(&self, model: &str, terms: &[String], stream: bool) -> Result<Value, String> {
        let src = if self.source == "auto" {
            ""
        } else {
            language(&self.source).ok_or("未知源语言")?
        };
        let dst = language(&self.target).ok_or("未知目标语言")?;
        let long = model == LONG;
        let n = self.text.chars().count();
        if n > if long { 96000 } else { 12000 } {
            return Err("超过输入上限，请分段翻译".into());
        }
        let (content, budget) = if !self.image.is_empty() {
            if long {
                return Err("Index-Nailong-9B 仅支持文本，请切换模型后翻译图片。".into());
            }
            if !self.image.starts_with("data:image/") || !self.image.contains(";base64,") {
                return Err("图片格式无效".into());
            }
            let mut lines = vec![format!(
                "请将图片中的{src}文本翻译为{dst}，直接输出翻译结果，不要进行任何解释。"
            )];
            if !self.text.is_empty() {
                lines.push(format!("【参考文本/关注内容】\n{}", self.text))
            }
            if !self.instruction.is_empty() {
                lines.push(format!("【指令要求】{}", self.instruction))
            }
            if !terms.is_empty() {
                lines.push(format!("【术语对照】{}", terms.join("、")))
            }
            if lines.len() > 1 {
                lines.push("只输出翻译结果，不要进行任何解释。".into())
            }
            (
                json!([{"type":"text","text":lines.join("\n\n")},{"type":"image_url","image_url":{"url":self.image}}]),
                2048,
            )
        } else {
            let text = self.text.trim();
            if text.is_empty() {
                return Err("请输入原文".into());
            }
            let mut rules = Vec::new();
            if !terms.is_empty() {
                rules.push(format!("【硬性要求】专名/术语对照: {}", terms.join("、")))
            }
            for line in self.instruction.lines() {
                let s = line
                    .trim()
                    .trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ' ');
                if s.is_empty() {
                    continue;
                }
                rules.push(
                    if ["【硬性要求】", "【注意】", "【软性要求】"]
                        .iter()
                        .any(|p| s.starts_with(p))
                    {
                        s.into()
                    } else {
                        format!("【注意】{s}")
                    },
                )
            }
            let prompt = if rules.is_empty() {
                format!(
                    "请将以下{src}文本翻译为{dst}，直接输出翻译结果，不要进行任何解释。\n\n{text}"
                )
            } else {
                let suffix = if rules
                    .iter()
                    .any(|x| x.contains("JSON") || x.contains("json"))
                    && matches!(serde_json::from_str::<Value>(text), Ok(Value::Object(_)))
                {
                    "请以相同的 JSON 格式输出翻译结果，key 保持不变，value 为对应译文。只输出 JSON，不要有任何额外说明。"
                } else {
                    "只输出译文，不要有任何额外说明。"
                };
                let rules = rules
                    .iter()
                    .enumerate()
                    .map(|(i, r)| format!("{}. {r}", i + 1))
                    .collect::<Vec<_>>()
                    .join("\n");
                format!(
                    "请将以下{src}文本翻译成{dst}，并且严格遵循所有约束要求。\n\n【源文】\n{text}\n\n【约束要求】\n{rules}\n\n{suffix}"
                )
            };
            let budget = if long {
                long_budget(&prompt, self.max_tokens)?
            } else {
                (n * 5 / 4 + 256).clamp(1024, 4096)
            };
            (Value::String(prompt), budget)
        };
        let mut data = json!({"model":model,"messages":[{"role":"user","content":content}],"max_tokens":budget,"stream":stream,"temperature":self.temperature});
        if !self.custom {
            data["chat_template_kwargs"] = json!({"enable_thinking":false})
        }
        Ok(data)
    }
}

pub fn long_budget(prompt: &str, max: Option<usize>) -> Result<usize, String> {
    let estimate: usize = prompt
        .chars()
        .map(|c| if c.is_ascii() { 1 } else { c.len_utf16() * 2 })
        .sum();
    let cap = 260096usize.saturating_sub(estimate).min(131072);
    if cap < 1024 {
        return Err("长文上下文不足，请缩短原文或术语表".into());
    }
    let tokens = max.unwrap_or((prompt.chars().count() * 2 + 1024).clamp(4096, cap));
    if tokens == 0 || tokens > cap {
        return Err(format!("max_tokens 应在 1 到 {cap} 之间"));
    }
    Ok(tokens)
}
