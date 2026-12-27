use super::*;
use crate::{prompt::PUBLIC, store::now};
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, State as Web},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use tokio::sync::mpsc;
use tower_http::cors::CorsLayer;

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    port: u16,
    concurrency: usize,
    rate: f64,
    capacity: u32,
    glossary: bool,
    fallback: bool,
    endpoint: String,
    model: String,
    key: String,
    first_seconds: u64,
}
#[derive(Default)]
struct Metrics {
    hits: u64,
    misses: u64,
    waits: VecDeque<u64>,
    waiting: u32,
    rejected: u64,
    cooldown: HashMap<(String, String), Instant>,
}
struct Proxy {
    engine: Arc<Engine>,
    cfg: Options,
    gate: Semaphore,
    bucket: tokio::sync::Mutex<(Instant, f64)>,
    metrics: Mutex<Metrics>,
    stop: CancellationToken,
    base: String,
}
#[derive(Default)]
pub struct Server(tokio::sync::Mutex<Option<(Arc<Proxy>, tokio::task::JoinHandle<()>)>>);

fn error(code: u16, msg: &str) -> Response {
    (StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_GATEWAY),Json(json!({"error":{"message":msg,"type":if code==429{"rate_limited"}else if code==400{"invalid_request_error"}else{"upstream_error"}}}))).into_response()
}
fn stats(s: &Proxy) -> Value {
    let count: i64 = s
        .engine
        .store
        .lock()
        .unwrap()
        .db
        .query_row("SELECT count(*) FROM responses", [], |r| r.get(0))
        .unwrap_or_default();
    let m = s.metrics.lock().unwrap();
    let mut waits: Vec<_> = m.waits.iter().copied().collect();
    waits.sort_unstable();
    let n = waits.len();
    json!({"status":"ok","port":s.cfg.port,"upstream":s.base,
 "cache":{"entries":count,"hits":m.hits,"misses":m.misses,"hit_rate":m.hits as f64/(m.hits+m.misses).max(1) as f64},
 "gate":{"queue_samples":n,"queue_wait_p95_ms":waits.get((n*95).div_ceil(100).saturating_sub(1)).copied().unwrap_or_default(),"active":s.cfg.concurrency-s.gate.available_permits(),"waiting":m.waiting,"rejected":m.rejected}})
}
async fn health(Web(s): Web<Arc<Proxy>>) -> Json<Value> {
    Json(stats(&s))
}
async fn models() -> Json<Value> {
    Json(
        json!({"object":"list","data":MODELS.map(|m|json!({"id":m,"object":"model","created":0,"owned_by":"bilibili-index-translate"}))}),
    )
}

fn prepare(s: &Proxy, p: &mut Value) -> Result<String, String> {
    let model = p
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or(MODELS[0])
        .to_owned();
    if model.trim().is_empty() {
        return Err("缺少模型名".into());
    }
    let messages = p
        .get_mut("messages")
        .and_then(Value::as_array_mut)
        .filter(|m| !m.is_empty())
        .ok_or("messages 需要非空数组")?;
    if messages.iter().any(|m| !m.is_object()) {
        return Err("无效消息".into());
    }
    if s.cfg.glossary {
        let last = messages.iter().rposition(|m| m["role"] == "user");
        let text = messages
            .iter()
            .filter(|m| last.is_none() || m["role"] == "user")
            .map(|m| content(&m["content"]))
            .collect::<Vec<_>>()
            .join("\n");
        if !text.trim().is_empty() {
            let terms = s
                .engine
                .store
                .lock()
                .unwrap()
                .resolve(&Request {
                    text,
                    group: "*".into(),
                    ..Default::default()
                })
                .map_err(|e| e.to_string())?;
            if !terms.is_empty() {
                let block = format!("\n\n【硬性要求】专名/术语对照: {}", terms.join("、"));
                let index = last.unwrap_or(messages.len() - 1);
                match &mut messages[index]["content"] {
                    Value::String(text) => text.push_str(&block),
                    Value::Array(parts) => parts.push(json!({"type":"text","text":block})),
                    _ => {}
                }
            }
        }
    }
    if model == LONG {
        if messages.iter().any(|m| {
            m["content"]
                .as_array()
                .is_some_and(|parts| parts.iter().any(|v| v["type"] != "text"))
        }) {
            return Err("长文模型仅支持文本".into());
        }
        let text = messages
            .iter()
            .map(|m| content(&m["content"]))
            .collect::<Vec<_>>()
            .join("\n");
        let max = p
            .get("max_tokens")
            .map(|v| v.as_u64().unwrap_or(0) as usize);
        p["max_tokens"] = json!(crate::prompt::long_budget(&text, max)?);
    }
    p["chat_template_kwargs"] = json!({"enable_thinking":false});
    if p.get("temperature").is_none() {
        p["temperature"] = json!(0.0)
    }
    p["model"] = json!(model);
    Ok(legacy_key(p))
}

// 2.x uses json.dumps(..., sort_keys=True, ensure_ascii=False) with default separators.
fn legacy_key(p: &Value) -> String {
    fn dump(v: &Value) -> String {
        match v {
            Value::Array(a) => format!("[{}]", a.iter().map(dump).collect::<Vec<_>>().join(", ")),
            Value::Object(obj) => {
                let sorted = obj.iter().collect::<std::collections::BTreeMap<_, _>>();
                let entries = sorted
                    .into_iter()
                    .map(|(k, v)| format!("{}: {}", json!(k), dump(v)))
                    .collect::<Vec<_>>();
                format!("{{{}}}", entries.join(", "))
            }
            _ => v.to_string(),
        }
    }
    let mut picked = json!({});
    for k in [
        "model",
        "messages",
        "temperature",
        "top_p",
        "max_tokens",
        "max_completion_tokens",
        "stop",
        "presence_penalty",
        "frequency_penalty",
        "response_format",
    ] {
        if let Some(v) = p.get(k) {
            picked[k] = v.clone()
        }
    }
    format!("{:x}", Sha256::digest(dump(&picked)))
}

fn cached(s: &Proxy, key: &str) -> Option<(String, String)> {
    if s.cfg.capacity == 0 {
        return None;
    }
    let store = s.engine.store.lock().unwrap();
    let row = store
        .db
        .query_row(
            "SELECT model,payload FROM responses WHERE key=? AND last_used>?",
            params![key, now() - 604800.],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()
        .ok()
        .flatten();
    if let Some((model, data)) = row {
        let text = serde_json::from_str::<Value>(&data).ok()?["content"]
            .as_str()?
            .to_string();
        let _ = store.db.execute(
            "UPDATE responses SET hits=hits+1,last_used=? WHERE key=?",
            params![now(), key],
        );
        s.metrics.lock().unwrap().hits += 1;
        return Some((model, text));
    }
    s.metrics.lock().unwrap().misses += 1;
    None
}
fn save(s: &Proxy, key: &str, model: &str, text: &str) -> rusqlite::Result<()> {
    if s.cfg.capacity == 0 {
        return Ok(());
    }
    let mut store = s.engine.store.lock().unwrap();
    let tx = store.db.transaction()?;
    tx.execute("INSERT OR REPLACE INTO responses(key,model,payload,created_at,last_used) VALUES(?,?,?,?,?)",params![key,model,json!({"content":text,"model":model}).to_string(),now(),now()])?;
    tx.execute("DELETE FROM responses WHERE last_used<? OR key IN (SELECT key FROM responses ORDER BY last_used DESC LIMIT -1 OFFSET ?)",params![now()-604800.,s.cfg.capacity])?;
    tx.commit()
}

type Event = Result<(String, String), (u16, String)>;
type Sender = mpsc::UnboundedSender<Event>;

// A client disconnect can drop the forward future at either queue await.
struct Waiting<'a>(&'a Mutex<Metrics>);
impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.lock().unwrap().waiting -= 1;
    }
}

async fn forward(s: &Proxy, mut p: Value, key: &str, tx: &Sender) -> Result<(), (u16, String)> {
    let primary = p["model"].as_str().unwrap().to_string();
    let req = Request {
        model: primary.clone(),
        fallback: s.cfg.fallback,
        timeout: 120,
        ..Default::default()
    };
    let mut routes: Vec<_> = candidates(&req)
        .iter()
        .map(|m| (s.base.clone(), m.to_string(), false))
        .collect();
    if s.cfg.fallback && !s.cfg.endpoint.is_empty() && primary != LONG {
        let model = if s.cfg.model.is_empty() {
            primary.clone()
        } else {
            s.cfg.model.clone()
        };
        routes.push((s.cfg.endpoint.clone(), model, true));
    }
    let start = Instant::now();
    {
        let mut metrics = s.metrics.lock().unwrap();
        metrics.cooldown.retain(|_, expiry| *expiry > start);
        routes.retain(|(base, model, _)| {
            !metrics
                .cooldown
                .contains_key(&(base.clone(), model.clone()))
        });
        if routes.is_empty() {
            return Err((429, "模型冷却中，请在 30 秒后重试".into()));
        }
        metrics.waiting += 1;
    }
    let waiting = Waiting(&s.metrics);
    let permit = tokio::time::timeout(Duration::from_secs(30), async {
        let slot = s.gate.acquire().await.unwrap();
        if s.cfg.rate > 0.0 {
            let mut bucket = s.bucket.lock().await;
            loop {
                bucket.1 = (bucket.1 + bucket.0.elapsed().as_secs_f64() * s.cfg.rate)
                    .min((s.cfg.rate * 2.).max(6.));
                bucket.0 = Instant::now();
                if bucket.1 >= 1. {
                    bucket.1 -= 1.;
                    break;
                }
                sleep(Duration::from_secs_f64(
                    ((1. - bucket.1) / s.cfg.rate).min(31.),
                ))
                .await
            }
        }
        slot
    })
    .await;
    drop(waiting);
    {
        let mut m = s.metrics.lock().unwrap();
        if permit.is_err() {
            m.rejected += 1;
            return Err((503, "请求排队超时，请稍后再试".into()));
        }
        if m.waits.len() == 512 {
            m.waits.pop_front();
        }
        m.waits.push_back(start.elapsed().as_millis() as u64);
    }
    let mut last = (429, "模型冷却中，请在 30 秒后重试".to_string());
    let stream = p["stream"] == true;
    for (idx, (base, model, custom)) in routes.iter().enumerate() {
        let tag = (base.clone(), model.clone());
        if s.metrics
            .lock()
            .unwrap()
            .cooldown
            .get(&tag)
            .is_some_and(|t| *t > Instant::now())
        {
            continue;
        }
        let mut r = req.clone();
        if *custom {
            p.as_object_mut().unwrap().remove("chat_template_kwargs");
            r.custom = true;
            r.key = s.cfg.key.clone()
        }
        p["model"] = json!(model);
        let mut result = String::new();
        let deadline = (idx + 1 < routes.len() && s.cfg.first_seconds > 0)
            .then(|| Instant::now() + Duration::from_secs(s.cfg.first_seconds.min(600)));
        // Measure first-token latency even for clients requesting one JSON response.
        p["stream"] = json!(stream || deadline.is_some());
        let response = s
            .engine
            .attempt(
                &r,
                &format!("{base}/chat/completions"),
                &p,
                deadline,
                |piece| {
                    result.push_str(piece);
                    let _ = tx.send(Ok((model.to_string(), piece.to_owned())));
                },
            )
            .await;
        match response {
            Ok(()) => {
                if !tx.is_closed() && !result.trim().is_empty() {
                    let _ = save(s, key, model, &result);
                }
                return Ok(());
            }
            Err(e) => {
                let code = match e {
                    Failure::Status(n) => n,
                    Failure::Timeout => 504,
                    _ => 502,
                };
                last = (code, e.message());
                if code == 429 {
                    let mut m = s.metrics.lock().unwrap();
                    m.cooldown.retain(|_, t| *t > Instant::now());
                    m.cooldown
                        .insert(tag, Instant::now() + Duration::from_secs(30));
                }
                if !result.is_empty() || !(e.retry() || matches!(code, 429 | 504)) {
                    break;
                }
            }
        }
    }
    Err(last)
}

fn chunk(model: &str, text: &str) -> String {
    format!(
        "data: {}\n\n",
        json!({"id":"chatcmpl-local","object":"chat.completion.chunk","created":now() as u64,"model":model,"choices":[{"index":0,"delta":{"content":text},"finish_reason":null}]})
    )
}
fn end(model: &str) -> String {
    format!(
        "data: {}\n\ndata: [DONE]\n\n",
        json!({"id":"chatcmpl-local","object":"chat.completion.chunk","model":model,"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]})
    )
}

async fn chat(
    Web(s): Web<Arc<Proxy>>,
    body: Result<Json<Value>, axum::extract::rejection::JsonRejection>,
) -> Response {
    if s.stop.is_cancelled() {
        return error(503, "代理已停止");
    }
    let Ok(Json(mut p)) = body else {
        return error(400, "无效的 JSON 请求");
    };
    let key = match prepare(&s, &mut p) {
        Ok(k) => k,
        Err(e) => return error(400, &e),
    };
    let stream = p["stream"] == true;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let hit = cached(&s, &key);
    let cache = if hit.is_some() { "HIT" } else { "MISS" };
    if let Some((model, text)) = hit {
        let _ = tx.send(Ok((model, text)));
        drop(tx);
    } else {
        tokio::spawn(async move {
            tokio::select! {
            _=tx.closed()=>{},
            _=s.stop.cancelled()=>{let _=tx.send(Err((503,"代理已停止".into())));},
            result=forward(&s,p,&key,&tx)=>if let Err(e)=result{let _=tx.send(Err(e));}
            }
        });
    }
    let (model, mut text) = match rx.recv().await {
        Some(Ok(v)) => v,
        Some(Err((code, e))) => return error(code, &e),
        None => return error(502, "空响应"),
    };
    let mut response = if stream {
        let first = chunk(&model, &text);
        let body = futures_util::stream::unfold(
            (rx, Some(first), model, false),
            |(mut rx, first, model, done)| async move {
                if done {
                    return None;
                }
                let (data, done) = if let Some(f) = first {
                    (f, false)
                } else {
                    match rx.recv().await {
                        Some(Ok((_, t))) => (chunk(&model, &t), false),
                        Some(Err((_, msg))) => (
                            format!("data: {}\n\n", json!({"error":{"message":msg}})),
                            true,
                        ),
                        None => (end(&model), true),
                    }
                };
                Some((
                    Ok::<_, std::convert::Infallible>(data),
                    (rx, None, model, done),
                ))
            },
        );
        (
            [
                ("content-type", "text/event-stream; charset=utf-8"),
                ("cache-control", "no-cache"),
            ],
            Body::from_stream(body),
        )
            .into_response()
    } else {
        while let Some(event) = rx.recv().await {
            match event {
                Ok((_, v)) => text.push_str(&v),
                Err((code, e)) => return error(code, &e),
            }
        }
        Json(json!({"id":"chatcmpl-local","object":"chat.completion","created":now() as u64,"model":model,"choices":[{"index":0,"message":{"role":"assistant","content":text},"finish_reason":"stop"}]})).into_response()
    };
    response
        .headers_mut()
        .insert("x-proxy-cache", cache.parse().unwrap());
    response
}

fn router(proxy: Arc<Proxy>) -> Router {
    let mut app = Router::new().route("/", get(health));
    for prefix in ["", "/v1"] {
        for suffix in ["", "/"] {
            app = app
                .route(&format!("{prefix}/models{suffix}"), get(models))
                .route(&format!("{prefix}/stats{suffix}"), get(health))
                .route(&format!("{prefix}/health{suffix}"), get(health))
                .route(&format!("{prefix}/chat/completions{suffix}"), post(chat));
        }
    }
    app.layer(DefaultBodyLimit::max(16 * 1024 * 1024))
        .layer(CorsLayer::permissive())
        .with_state(proxy)
}

pub async fn proxy(
    server: &Server,
    state: &Arc<Engine>,
    op: String,
    options: Option<Options>,
) -> Result<Value, String> {
    let mut server = server.0.lock().await;
    if op == "stop"
        && let Some((s, handle)) = server.take()
    {
        s.stop.cancel();
        handle.abort();
        let _ = handle.await;
    }
    if op == "clear" {
        state
            .store
            .lock()
            .unwrap()
            .db
            .execute("DELETE FROM responses", [])
            .map_err(|e| e.to_string())?;
    }
    if op == "start" && server.is_none() {
        let mut cfg = options.ok_or("缺少配置")?;
        if cfg.port == 0 || cfg.rate < 0. || !(1..=64).contains(&cfg.concurrency) {
            return Err("请检查端口、速率和并发数".into());
        }
        if !cfg.endpoint.trim().is_empty() {
            cfg.endpoint = Request {
                custom: true,
                model: "test".into(),
                endpoint: cfg.endpoint,
                ..Default::default()
            }
            .base()?;
            let url = reqwest::Url::parse(&cfg.endpoint).map_err(|_| "备用端点无效")?;
            if url.port_or_known_default() == Some(cfg.port)
                && matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "0.0.0.0"))
            {
                return Err("备用端点不能指向代理自身".into());
            }
        } else {
            cfg.endpoint.clear()
        }
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", cfg.port))
            .await
            .map_err(|e| format!("端口 {} 无法监听，{e}", cfg.port))?;
        let proxy = Arc::new(Proxy {
            engine: state.clone(),
            gate: Semaphore::new(cfg.concurrency),
            bucket: tokio::sync::Mutex::new((Instant::now(), (cfg.rate * 2.).max(6.))),
            metrics: Mutex::default(),
            stop: CancellationToken::new(),
            base: PUBLIC.into(),
            cfg,
        });
        let routes = router(proxy.clone());
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, routes).await;
        });
        *server = Some((proxy, handle))
    }
    Ok(server
        .as_ref()
        .filter(|(_, h)| !h.is_finished())
        .map(|(s, _)| stats(s))
        .unwrap_or(json!({"status":"off"})))
}
