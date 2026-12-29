use crate::{
    prompt::{LONG, MODELS, Request},
    store::{Store, cache_key, key_with_digest},
};
use futures_util::TryStreamExt;
use serde_json::{Value, json};
use std::sync::Arc;
use std::{collections::HashMap, sync::Mutex, time::Duration};
use tokio::{
    io::AsyncBufReadExt,
    sync::Semaphore,
    time::{Instant, sleep, sleep_until, timeout_at},
};
use tokio_util::{io::StreamReader, sync::CancellationToken};
pub mod proxy;

#[cfg(test)]
mod tests;

pub struct Engine {
    pub store: Mutex<Store>,
    client: tokio::sync::OnceCell<reqwest::Client>,
    tasks: Mutex<HashMap<String, CancellationToken>>,
    slots: Semaphore,
    next: tokio::sync::Mutex<Instant>,
    cooldown: Mutex<HashMap<(String, String), Instant>>,
}

#[derive(Debug)]
enum Failure {
    Fatal(&'static str),
    Transient,
    Timeout,
    Status(u16),
}
impl Failure {
    fn message(&self) -> String {
        match self {
            Self::Fatal(s) => s.to_string(),
            Self::Status(code) => format!(
                "HTTP {code} · {}",
                match code {
                    401 | 403 => "请检查密钥和访问权限",
                    404 => "接口地址或模型不存在",
                    429 => "请求过于频繁，模型冷却 30 秒",
                    _ => "翻译服务请求失败",
                }
            ),
            Self::Timeout => "等待译文超时".into(),
            Self::Transient => "翻译服务连接失败或未返回译文".into(),
        }
    }
    fn retry(&self) -> bool {
        matches!(self,Self::Transient|Self::Status(408|409|425|500..=503|505..=599))
    }
}

fn content(value: &Value) -> String {
    if let Some(parts) = value.as_array() {
        parts.iter().filter_map(|p| p["text"].as_str()).collect()
    } else {
        value.as_str().unwrap_or_default().to_owned()
    }
}

fn check(frame: &Value) -> Result<(), Failure> {
    if frame.get("error").is_some() {
        return Err(Failure::Fatal("服务返回错误，请检查模型和请求参数"));
    }
    if frame["choices"][0]["finish_reason"] == "length" {
        return Err(Failure::Fatal("译文达到输出上限，请缩短分段后重试"));
    }
    Ok(())
}

async fn before_first<T>(
    end: Option<Instant>,
    future: impl std::future::Future<Output = T>,
) -> Result<T, Failure> {
    if let Some(deadline) = end {
        timeout_at(deadline, future)
            .await
            .map_err(|_| Failure::Timeout)
    } else {
        Ok(future.await)
    }
}

fn candidates(req: &Request) -> Vec<&str> {
    if req.fallback
        && !req.custom
        && let Some(i) = MODELS[..2].iter().position(|m| *m == req.model)
    {
        return MODELS[i..3].to_vec();
    }
    vec![&req.model]
}
impl Engine {
    pub fn new(store: Store) -> Result<Self, reqwest::Error> {
        Ok(Self {
            store: Mutex::new(store),
            client: Default::default(),
            tasks: Mutex::default(),
            slots: Semaphore::new(3),
            next: tokio::sync::Mutex::new(Instant::now()),
            cooldown: Mutex::default(),
        })
    }

    async fn attempt(
        &self,
        req: &Request,
        url: &str,
        payload: &Value,
        mut deadline: Option<Instant>,
        mut emit: impl FnMut(&str),
    ) -> Result<(), Failure> {
        let timeout = if req.model == LONG {
            req.timeout.max(600)
        } else {
            req.timeout.max(1)
        };
        let mut post = self
            .client
            .get_or_try_init(|| async {
                reqwest::Client::builder()
                    .connect_timeout(Duration::from_secs(10))
                    .redirect(reqwest::redirect::Policy::none())
                    .user_agent("Index-Translate-Client/1.0")
                    .build()
                    .map_err(|_| Failure::Transient)
            })
            .await?
            .post(url)
            .header("Accept", "text/event-stream, application/json")
            .json(payload);
        if req.custom && !req.key.trim().is_empty() {
            post = post.bearer_auth(req.key.trim())
        }
        let read = Duration::from_secs(timeout.min(3600));
        let response = before_first(deadline, tokio::time::timeout(read, post.send()))
            .await?
            .map_err(|_| Failure::Timeout)?
            .map_err(|_| Failure::Transient)?;
        if !response.status().is_success() {
            return Err(Failure::Status(response.status().as_u16()));
        }
        if payload["stream"] == false
            || response
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.contains("application/json"))
        {
            let frame = before_first(
                deadline,
                tokio::time::timeout(read, response.json::<Value>()),
            )
            .await?
            .map_err(|_| Failure::Timeout)?
            .map_err(|_| Failure::Transient)?;
            check(&frame)?;
            let text = content(&frame["choices"][0]["message"]["content"]);
            let text = text
                .split_once("</think>")
                .map_or(text.as_str(), |p| p.1)
                .trim()
                .trim_start_matches("<think>")
                .trim();
            if text.is_empty() {
                return Err(Failure::Transient);
            }
            emit(text);
            return Ok(());
        }
        let stream = response.bytes_stream().map_err(std::io::Error::other);
        let mut lines = StreamReader::new(stream).lines();
        let mut stopped = false;
        let mut received = false;
        loop {
            let line = before_first(deadline, tokio::time::timeout(read, lines.next_line()))
                .await?
                .map_err(|_| Failure::Timeout)?
                .map_err(|_| Failure::Transient)?;
            let Some(line) = line else { break };
            let Some(data) = line.trim().strip_prefix("data:").map(str::trim) else {
                continue;
            };
            if data == "[DONE]" {
                stopped = true;
                break;
            }
            let Ok(frame) = serde_json::from_str::<Value>(data) else {
                continue;
            };
            check(&frame)?;
            let choice = &frame["choices"][0];
            let piece = content(&choice["delta"]["content"]);
            if !piece.is_empty() {
                received = true;
                deadline = None;
                emit(&piece)
            }
            if choice["finish_reason"] == "stop" {
                stopped = true;
                break;
            }
        }
        if !received {
            return Err(Failure::Transient);
        }
        if !stopped {
            return Err(Failure::Fatal("传输中断，未收到完整译文，请重试"));
        }
        Ok(())
    }

    pub async fn execute(&self, req: &Request, send: impl Fn(Value)) -> Result<Value, String> {
        self.execute_at(req, req.base()?, send).await
    }

    async fn execute_at(
        &self,
        req: &Request,
        base: String,
        send: impl Fn(Value),
    ) -> Result<Value, String> {
        let terms = self
            .store
            .lock()
            .unwrap()
            .resolve(req)
            .map_err(|e| e.to_string())?;
        let chain = candidates(req);
        let enabled = req.cache && req.capacity > 0;
        // A restored preview may be smaller than the original. Only use its
        // original fingerprint for reads, never for writing a new result.
        if enabled && !req.image.is_empty() && !req.restored_image_digest.is_empty() {
            let original = key_with_digest(req, &base, &terms, &req.restored_image_digest);
            if let Ok(Some((text, model))) = self.store.lock().unwrap().lookup(&original, req.days)
            {
                return Ok(
                    json!({"text":text,"model":model,"cached":true,"terms":terms,"fromOriginal":true}),
                );
            }
        }
        let key = enabled.then(|| cache_key(req, &base, &terms));
        if let Some(k) = &key
            && let Ok(Some((text, model))) = self.store.lock().unwrap().lookup(k, req.days)
        {
            return Ok(json!({"text":text,"model":model,"cached":true,"terms":terms}));
        }
        let mut last = "当前模型处于限流冷却中，请稍后重试".to_owned();
        for (i, &model) in chain.iter().enumerate() {
            let tag = (base.clone(), model.to_string());
            let cooling = || {
                self.cooldown
                    .lock()
                    .unwrap()
                    .get(&tag)
                    .is_some_and(|t| *t > Instant::now())
            };
            if cooling() {
                continue;
            }
            let timed = i + 1 < chain.len() && req.first_seconds > 0;
            let payload = req.payload(model, &terms, req.stream || timed)?;
            let _slot = self.slots.acquire().await.unwrap();
            let mut next = self.next.lock().await;
            sleep_until(*next).await;
            if cooling() {
                continue;
            }
            *next = Instant::now() + Duration::from_millis(250);
            drop(next);
            send(json!({"model":model,"terms":terms}));
            let mut output = String::new();
            for attempt in 0..2 {
                let deadline =
                    timed.then(|| Instant::now() + Duration::from_secs(req.first_seconds.min(600)));
                let result = self
                    .attempt(
                        req,
                        &format!("{base}/chat/completions"),
                        &payload,
                        deadline,
                        |s| {
                            output.push_str(s);
                            if req.stream {
                                send(json!({"delta":s}))
                            }
                        },
                    )
                    .await;
                match result {
                    Ok(()) => {
                        if output.trim().is_empty() {
                            return Err("服务没有返回译文".into());
                        }
                        let failed = key.as_ref().is_some_and(|k| {
                            self.store
                                .lock()
                                .unwrap()
                                .put(k, req, model, &output)
                                .is_err()
                        });
                        return Ok(
                            json!({"text":output,"model":model,"cached":false,"terms":terms,"cacheError":failed}),
                        );
                    }
                    Err(e) => {
                        last = e.message();
                        if matches!(e, Failure::Status(429)) {
                            let mut map = self.cooldown.lock().unwrap();
                            map.retain(|_, t| *t > Instant::now());
                            map.insert(tag.clone(), Instant::now() + Duration::from_secs(30));
                        }
                        if !output.is_empty()
                            || !(e.retry()
                                || matches!(e, Failure::Timeout | Failure::Status(429 | 504)))
                        {
                            return Err(last);
                        }
                        if attempt == 0 && e.retry() {
                            sleep(Duration::from_millis(1200)).await
                        } else {
                            break;
                        }
                    }
                }
            }
        }
        Err(last)
    }
}

pub async fn fetch_image(url: String) -> Result<Vec<u8>, String> {
    let url = reqwest::Url::parse(url.trim()).map_err(|_| "无效的图片网址")?;
    if !matches!(url.scheme(), "http" | "https")
        || url.password().is_some()
        || !url.username().is_empty()
    {
        return Err("请使用 HTTP 或 HTTPS 图片网址".into());
    }
    let mut response = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .map_err(|_| "网络初始化失败")?
        .get(url)
        .send()
        .await
        .map_err(|_| "图片下载失败")?;
    if !response.status().is_success() {
        return Err(format!("图片下载失败 · HTTP {}", response.status()));
    }
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "图片传输中断")? {
        if data.len() + chunk.len() > 20 * 1024 * 1024 {
            return Err("远程图片超过 20 MB".into());
        }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

pub async fn translate(
    state: &Arc<Engine>,
    id: String,
    request: Request,
    events: impl Fn(Value) -> bool,
) -> Result<Value, String> {
    let start = Instant::now();
    let token = CancellationToken::new();
    {
        let mut tasks = state.tasks.lock().unwrap();
        if tasks.contains_key(&id) {
            return Err("任务已存在".into());
        }
        tasks.insert(id.clone(), token.clone());
    }
    let mut result = tokio::select! {
    biased;
    _=token.cancelled()=>Err("已停止".into()),
    v=state.execute(&request,|data|{if !events(data){token.cancel()}})=>v
    };
    state.tasks.lock().unwrap().remove(&id);
    if id != "probe"
        && let Ok(ref mut answer) = result
        && crate::history::record(
            &mut state.store.lock().unwrap(),
            &request,
            answer,
            start.elapsed().as_millis() as i64,
        )
        .is_err()
    {
        answer["historyError"] = json!(true);
    }
    result
}
pub fn cancel(state: &Arc<Engine>, id: String) {
    if let Some(token) = state.tasks.lock().unwrap().get(&id) {
        token.cancel()
    }
}
