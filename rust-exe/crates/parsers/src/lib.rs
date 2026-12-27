//! Lossless text replacement using byte ranges in a validated UTF-8 document.
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

pub trait DocumentParser: Send + Sync {
    fn parse(&self, source: &str, long: bool) -> Result<Vec<Value>, String>;
    fn export(&self, source: &str, rows: &[Value], dual: bool) -> Result<String, String>;
}

#[derive(Clone, Copy, PartialEq)]
pub enum Format {
    Text,
    Markdown,
    Subtitles,
    Json,
    PdfText,
}

impl Format {
    /// Choose a parser by file extension.
    pub fn for_extension(ext: &str) -> Result<Self, String> {
        Ok(match ext.to_ascii_lowercase().as_str() {
            "txt" => Self::Text,
            "md" => Self::Markdown,
            "vtt" | "srt" => Self::Subtitles,
            "json" => Self::Json,
            "pdf" => Self::PdfText,
            _ => return Err("不支持的文档类型".into()),
        })
    }
}

/// Decode legacy Windows text without silently replacing invalid bytes.
pub fn decode(bytes: &[u8]) -> Result<String, String> {
    let (enc, skip) = encoding_rs::Encoding::for_bom(bytes).unwrap_or_else(|| {
        if std::str::from_utf8(bytes).is_ok() {
            (encoding_rs::UTF_8, 0)
        } else {
            (encoding_rs::GBK, 0)
        }
    });
    enc.decode_without_bom_handling_and_without_replacement(&bytes[skip..])
        .map(|s| s.into_owned())
        .ok_or_else(|| "文本编码无效".into())
}

fn push(items: &mut Vec<Value>, text: &str, start: usize, end: usize, label: &str) {
    if text.trim().is_empty() {
        return;
    }
    let label = if label.is_empty() {
        format!("段落 {}", items.len() + 1)
    } else {
        label.to_owned()
    };
    items.push(json!({"label":label,"text":text,"meta":{"byteStart":start,"byteEnd":end}}));
}

fn segment(
    items: &mut Vec<Value>,
    source: &str,
    mut start: usize,
    end: usize,
    limit: usize,
    label: &str,
) {
    while start < end {
        let s = source[start..end].trim_start();
        if s.is_empty() {
            break;
        }
        start = end - s.len();
        let mut len = s.char_indices().nth(limit).map_or(s.len(), |p| p.0);
        if len < s.len()
            && let Some((i, c)) = s[..len]
                .rmatch_indices(['。', '！', '？', '\n', ' '])
                .next()
            && i > len / 2
        {
            len = i + c.len();
        }
        let text = s[..len].trim_end();
        push(items, text, start, start + text.len(), label);
        start += len;
    }
}

impl DocumentParser for Format {
    fn parse(&self, source: &str, long: bool) -> Result<Vec<Value>, String> {
        let mut items = Vec::new();
        match self {
            Self::Json => {
                // Validate with Serde, then locate literal spans to preserve numeric precision and key order.
                serde_json::from_str::<Value>(source).map_err(|e| e.to_string())?;
                static STR: LazyLock<Regex> =
                    LazyLock::new(|| Regex::new(r#""(?:[^"\\]|\\.)*""#).unwrap());
                for m in STR.find_iter(source) {
                    if source[m.end()..].trim_start().starts_with(':') {
                        continue;
                    }
                    let text: String =
                        serde_json::from_str(m.as_str()).map_err(|e| e.to_string())?;
                    if ["https://", "http://", "mailto:", "data:"]
                        .iter()
                        .any(|prefix| text.trim().to_ascii_lowercase().starts_with(prefix))
                    {
                        continue;
                    }
                    push(&mut items, &text, m.start(), m.end(), "");
                }
            }
            Self::Subtitles => {
                static CUE: LazyLock<Regex> = LazyLock::new(|| {
                    Regex::new(r"(?m)^([^\r\n]+-->[^\r\n]*)\r?\n([^\r\n]+(?:\r?\n[^\r\n]+)*)")
                        .unwrap()
                });
                for cue in CUE.captures_iter(source) {
                    let m = cue.get(2).unwrap();
                    push(&mut items, m.as_str(), m.start(), m.end(), &cue[1]);
                }
            }
            Self::PdfText => {
                let mut pos = 0;
                for (i, page) in source.split('\u{c}').enumerate() {
                    segment(
                        &mut items,
                        source,
                        pos,
                        pos + page.len(),
                        if long { 12000 } else { 2400 },
                        &format!("第 {} 页", i + 1),
                    );
                    pos += page.len() + 1;
                }
            }
            Self::Markdown | Self::Text => {
                let (mut pos, mut start) = (0, 0);
                let mut fence = String::new();
                let mut front = false;
                let limit = if long { 48000 } else { 2400 };
                for line in source.split_inclusive('\n') {
                    let text = line.trim();
                    let mark = if *self == Self::Markdown
                        && (text.starts_with("\x60\x60\x60") || text.starts_with("~~~"))
                    {
                        text.chars()
                            .take_while(|&c| text.starts_with(c))
                            .collect::<String>()
                    } else {
                        String::new()
                    };
                    if pos == 0 && *self == Self::Markdown && text == "---" {
                        front = true
                    }
                    if text.is_empty() || front || !mark.is_empty() || !fence.is_empty() {
                        segment(&mut items, source, start, pos, limit, "");
                        start = pos + line.len();
                        if front {
                            if pos > 0 && matches!(text, "---" | "...") {
                                front = false
                            }
                        } else if fence.is_empty() {
                            fence = mark
                        } else if text.starts_with(&fence) {
                            fence.clear()
                        }
                    }
                    pos += line.len();
                }
                segment(&mut items, source, start, source.len(), limit, "");
            }
        }
        if items.is_empty() {
            return Err("没有可翻译的文字".into());
        }
        Ok(items)
    }
    fn export(&self, source: &str, rows: &[Value], dual: bool) -> Result<String, String> {
        let mut output = String::new();
        let newline = if source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let mut cursor = 0;
        for row in rows.iter().filter(|r| r["status"] == "done") {
            let value = row["result"].as_str().ok_or("无译文")?;
            let offset = |k: &str| {
                row["meta"][k]
                    .as_u64()
                    .map(|n| n as usize)
                    .ok_or("缺少原文位置")
            };
            let start = offset("byteStart")?;
            let end = offset("byteEnd")?;
            output.push_str(source.get(cursor..start).ok_or("原文位置错误")?);
            let original = source.get(start..end).ok_or("原文位置错误")?;
            if *self == Self::Json {
                output.push_str(&json!(value).to_string());
            } else {
                if dual {
                    output.push_str(original);
                    output.push_str(newline)
                }
                output.push_str(&value.replace("\r\n", "\n").replace('\n', newline));
            }
            cursor = end;
        }
        output.push_str(&source[cursor..]);
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn structured_round_trip() {
        for (ext, src, count) in [
            (
                "md",
                "---\ntitle: hello\n---\n~~~\nhello\n~~~\n正文 hello",
                1,
            ),
            (
                "srt",
                "1\r\n01:02 --> 01:04\r\nhello\r\n\r\n2\r\n01:04 --> 01:06\r\nworld",
                2,
            ),
            ("vtt", "WEBVTT\n\n01:02 --> 01:04\nhello", 1),
            ("json", r#"{"键": ["a\"b", 1.00, "https://test"]}"#, 1),
            ("txt", "中文\n\nEnglish", 2),
        ] {
            let parser = Format::for_extension(ext).unwrap();
            let mut units = parser.parse(src, false).unwrap();
            assert_eq!(units.len(), count);
            for u in &mut units {
                u["status"] = json!("done");
                u["result"] = u["text"].clone();
            }
            assert_eq!(parser.export(src, &units, false).unwrap(), src);
        }
    }
    #[test]
    fn limits_and_encodings() {
        assert_eq!(decode(&[0xd6, 0xd0]).unwrap(), "中");
        assert_eq!(
            Format::PdfText
                .parse(&"汉".repeat(12001), true)
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            Format::Text.parse(&"𠮷".repeat(48001), true).unwrap().len(),
            2
        );
        assert!(Format::Json.parse("{", false).is_err());
    }
}
