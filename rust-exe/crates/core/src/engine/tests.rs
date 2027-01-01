use super::*;
use crate::store::{Edit, forms};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread;

fn request() -> Request {
    Request {
        source: "auto".into(),
        target: "zh".into(),
        model: MODELS[2].into(),
        text: "a cat".into(),
        group: "*".into(),
        timeout: 5,
        stream: true,
        cache: true,
        days: 7,
        capacity: 2,
        first_seconds: 1,
        fallback: true,
        ..Default::default()
    }
}

#[tokio::test]
async fn cancel_stream_after_first_chunk_does_not_record() {
    let (engine, base) = mock(vec![(200, PART.into(), 2000)]);
    let engine = Arc::new(engine);
    let mut req = request();
    req.custom = true;
    req.endpoint = base;
    let partial = Mutex::new(String::new());
    let result = translate(&engine, "cancel-test".into(), req, |e| {
        if let Some(delta) = e["delta"].as_str() {
            partial.lock().unwrap().push_str(delta);
            cancel(&engine, "cancel-test".into());
        }
        true
    })
    .await;
    assert_eq!(result.unwrap_err(), "已停止");
    assert_eq!(*partial.lock().unwrap(), "译");
    assert_eq!(
        engine.store.lock().unwrap().snapshot().unwrap()["entries"],
        0
    );
    assert_eq!(
        crate::history::history(&engine, "list".into(), 0, String::new(), 0).unwrap()["count"],
        0
    );
}

#[tokio::test]
async fn paused_parallel_queue_can_stop_or_clear_without_waiting_for_streams() {
    use crate::batch::{Queue, jobs, run_job};
    for action in ["stop", "clear-jobs"] {
        let (engine, base) = mock(vec![(200, PART.into(), 5000), (200, PART.into(), 5000)]);
        let engine = Arc::new(engine);
        let queue = Queue::default();
        let mut req = request();
        req.endpoint = base;
        req.batch_concurrency = Some(2);
        let snapshot = jobs(&engine,&queue,json!({"op":"create","kind":"txt","title":"parallel",
            "options":{"model":MODELS[2],"group":"","source":"auto","target":"zh","custom":true,"endpoint":req.endpoint},
            "items":[{"text":"A"},{"text":"B"},{"text":"C"}]})).await.unwrap();
        let id = snapshot["id"].as_str().unwrap().to_owned();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let run = run_job(&engine, &queue, id.clone(), "run".into(), req, |e| {
            if e["delta"].is_string() {
                tx.send(()).unwrap();
            }
            true
        });
        let control = async {
            rx.recv().await.unwrap();
            rx.recv().await.unwrap();
            jobs(&engine, &queue, json!({"op":"pause","id":id}))
                .await
                .unwrap();
            jobs(&engine, &queue, json!({"op":action,"id":id}))
                .await
                .unwrap();
        };
        let (result, ()) =
            tokio::time::timeout(Duration::from_secs(3), async { tokio::join!(run, control) })
                .await
                .unwrap();
        result.unwrap();
        let snapshot = jobs(&engine, &queue, json!({"op":"list","id":id}))
            .await
            .unwrap();
        if action == "stop" {
            assert_eq!(snapshot["jobs"][0]["status"], "paused");
            assert_eq!(snapshot["items"].as_array().unwrap().len(), 3);
            assert!(
                snapshot["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|r| r["status"] == "pending" && r["result"] == "")
            );
        } else {
            assert_eq!(snapshot["jobs"], json!([]));
            assert_eq!(snapshot["items"], json!([]));
        }
    }
}

#[tokio::test]
async fn hold_only_one_of_two_active_segments() {
    use crate::batch::{Queue, jobs, run_job};
    let (engine, base) = mock(vec![
        (200, format!("{PART}{DONE}"), 0),
        (200, format!("{PART}{DONE}"), 0),
    ]);
    let engine = Arc::new(engine);
    let queue = Queue::default();
    let mut r = request();
    r.endpoint = base;
    r.batch_concurrency = Some(2);
    let data=jobs(&engine,&queue,json!({"op":"create","title":"parallel","kind":"txt",
      "options":{"source":"auto","target":"zh","group":"*","model":MODELS[2],"custom":true,"endpoint":r.endpoint},
      "items":[{"text":"A"},{"text":"B"},{"text":"C"}]})).await.unwrap();
    let id = data["id"].as_str().unwrap().to_owned();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let run = run_job(&engine, &queue, id.clone(), "pending".into(), r, |e| {
        if e["start"] == true {
            let _ = tx.send(e["index"].clone());
        }
        true
    });
    let control = async {
        assert_eq!(rx.recv().await, Some(json!(0)));
        assert_eq!(rx.recv().await, Some(json!(1)));
        jobs(&engine, &queue, json!({"op":"hold","id":id,"index":1}))
            .await
            .unwrap();
    };
    let (result, ()) = tokio::join!(run, control);
    result.unwrap();
    let state = jobs(&engine, &queue, json!({"op":"list","id":id}))
        .await
        .unwrap();
    assert_eq!(state["items"][1]["status"], "paused");
    assert_eq!(state["jobs"][0]["done"], 2);
}

#[test]
fn prompt_and_cache_match_python() {
    let mut r = request();
    let terms = vec!["cat→猫".to_owned()];
    assert_eq!(
        cache_key(&r, "", &terms),
        "7ac3d0176b0b104e139d87b07a3ebf51e749b6e5d3c734d5bf10da3dca77bee7"
    );
    let p = r.payload(&r.model, &terms, true).unwrap();
    assert_eq!(
        p["messages"][0]["content"],
        "请将以下文本翻译成中文，并且严格遵循所有约束要求。\n\n【源文】\na cat\n\n【约束要求】\n1. 【硬性要求】专名/术语对照: cat→猫\n\n只输出译文，不要有任何额外说明。"
    );
    assert_eq!(p["chat_template_kwargs"]["enable_thinking"], false);
    r.instruction = "1. 保留 JSON".into();
    r.text = r#"{"a":"Hi"}"#.into();
    assert!(
        r.payload(&r.model, &[], false).unwrap()["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("key 保持不变")
    );
}

#[test]
fn limits_and_images() {
    let mut r = request();
    r.text = "汉".repeat(96000);
    assert!(r.payload(&r.model, &[], true).is_err());
    let p = r.payload(LONG, &[], true).unwrap();
    let count = p["messages"][0]["content"]
        .as_str()
        .unwrap()
        .chars()
        .count();
    assert_eq!(p["max_tokens"], 260096 - (count * 2 - 2));
    r.text.push('汉');
    assert!(r.payload(LONG, &[], true).is_err());
    r.text.clear();
    r.image = concat!("data:", "image/png;base64,AA==").into();
    assert!(r.payload(LONG, &[], true).is_err());
    let p = r.payload(MODELS[1], &[], true).unwrap();
    assert_eq!(p["messages"][0]["content"][1]["image_url"]["url"], r.image);
    assert_eq!(p["max_tokens"], 2048);
}

#[test]
fn custom_never_switches_or_reuses_another_endpoint() {
    let mut r = request();
    r.model = MODELS[0].into();
    assert_eq!(candidates(&r), MODELS[..3]);
    r.custom = true;
    assert!(r.base().is_err());
    r.endpoint = "http://localhost/v1/chat/completions/".into();
    assert_eq!(r.base().unwrap(), "http://localhost/v1");
    assert_eq!(candidates(&r), [MODELS[0]]);
    assert_ne!(cache_key(&r, "a", &[]), cache_key(&r, "b", &[]));
    assert!(
        r.payload(&r.model, &[], true)
            .unwrap()
            .get("chat_template_kwargs")
            .is_none()
    );
}

#[test]
fn glossary_boundaries_priority_and_groups() {
    let mut db = Store::open(None).unwrap();
    let group = "默认".to_owned();
    db.edit(Edit::Save {
        name: group.clone(),
        entries: vec![
            ("cat".into(), "猫".into()),
            ("光遇国际".into(), "B".into()),
            ("光遇".into(), "A".into()),
            ("cats".into(), "多只".into()),
        ],
        plural: true,
        past: false,
    })
    .unwrap();
    let mut r = request();
    r.text = "category CAT cats 光遇国际服".into();
    assert_eq!(
        db.resolve(&r).unwrap(),
        ["cats→多只", "光遇国际→B", "cat→猫", "光遇→A"]
    );
    r.text = "category".into();
    assert!(db.resolve(&r).unwrap().is_empty());
    db.edit(Edit::Enable {
        name: group,
        enabled: false,
    })
    .unwrap();
    assert!(db.resolve(&request()).unwrap().is_empty());
    assert_eq!(forms("study"), Some(("studies".into(), "studied".into())));
    assert_eq!(forms("stop").unwrap().1, "stopped");
    assert!(forms("API").is_none());
}

#[test]
fn cache_persists_and_prunes() {
    let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut r = request();
    r.capacity = 1;
    let mut db = Store::open(Some(dir.path())).unwrap();
    db.put("first", &r, "a", "old").unwrap();
    thread::sleep(Duration::from_millis(10));
    db.put("second", &r, "b", "new").unwrap();
    drop(db);
    let mut db = Store::open(Some(dir.path())).unwrap();
    assert!(db.lookup("first", 7).unwrap().is_none());
    assert_eq!(db.lookup("second", 7).unwrap().unwrap().0, "new");
    assert_eq!(db.snapshot().unwrap()["entries"], 1);
    db.edit(Edit::ClearCache).unwrap();
    assert_eq!(db.snapshot().unwrap()["entries"], 0);
}

const PART: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"译\"}}]}\r\n\r\n";
const DONE: &str = "data: [DONE]\n\n";
pub(super) fn mock(replies: Vec<(u16, String, u64)>) -> (Engine, String) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.local_addr().unwrap());
    thread::spawn(move || {
        for (code, body, ms) in replies {
            let (mut socket, _) = server.accept().unwrap();
            thread::spawn(move || {
                let mut reader = BufReader::new(&socket);
                let mut size = 0;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(n) = line.to_lowercase().strip_prefix("content-length: ") {
                        size = n.trim().parse().unwrap()
                    }
                }
                reader.read_exact(&mut vec![0; size]).unwrap();
                let mime = if body.starts_with('{') {
                    "application/json"
                } else {
                    "text/event-stream"
                };
                write!(
                    socket,
                    "HTTP/1.1 {code} OK\r\nContent-Type: {mime}\r\nConnection: close\r\n\r\n{body}"
                )
                .unwrap();
                thread::sleep(Duration::from_millis(ms));
            });
        }
    });
    let mut engine = Engine::new(Store::open(None).unwrap()).unwrap();
    engine.client = tokio::sync::OnceCell::new_with(Some(
        reqwest::Client::builder().no_proxy().build().unwrap(),
    ));
    (engine, base)
}

#[tokio::test]
async fn repeat_text_and_image_requests_use_one_response_each() {
    let (engine, base) = mock(vec![
        (200, format!("{PART}{DONE}"), 0),
        (200, format!("{PART}{DONE}"), 0),
    ]);
    let engine = Arc::new(engine);
    let mut r = request();
    r.custom = true;
    r.endpoint = base;
    r.instruction = "Keep labels".into();
    r.text = "  hello\r\nthere\r\n".into();
    let run = |req| translate(&engine, "main".into(), req, |_| true);
    assert_eq!(run(r.clone()).await.unwrap()["cached"], false);
    r.text = "hello\nthere".into();
    assert_eq!(run(r.clone()).await.unwrap()["cached"], true);
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let png = include_bytes!("../../../../../assets/icon.png");
    r.image = format!("data:{};base64,{}", "image/png", STANDARD.encode(png));
    assert_eq!(run(r.clone()).await.unwrap()["cached"], false);
    assert_eq!(run(r.clone()).await.unwrap()["cached"], true);
    let records = crate::history::history(&engine, "list".into(), 0, "".into(), 0).unwrap();
    let row = &records["rows"][0];
    assert_eq!(row["cached"], true);
    assert_eq!(row["instruction"], r.instruction);
    assert_eq!(row["requestedModel"], r.model);
    r.restored_image_digest = row["imageDigest"].as_str().unwrap().into();
    r.image = format!(
        "data:{};base64,{}",
        "image/png",
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
    );
    let restored = run(r).await.unwrap();
    assert_eq!(restored["cached"], true);
    assert_eq!(restored["fromOriginal"], true);
    assert_eq!(restored["text"], "译");
}

#[test]
fn image_cache_separates_content_language_model_and_rules() {
    let mut r = request();
    r.image = "data:,YQ==".into();
    let key = cache_key(&r, "", &[]);
    assert_ne!(key, cache_key(&r, "", &["cat→猫".into()]));
    for variant in [
        Request {
            image: String::new(),
            ..r.clone()
        },
        Request {
            image: "data:,Yg==".into(),
            ..r.clone()
        },
        Request {
            target: "ja".into(),
            ..r.clone()
        },
        Request {
            model: MODELS[0].into(),
            ..r.clone()
        },
        Request {
            instruction: "formal".into(),
            ..r.clone()
        },
        Request {
            temperature: 0.8,
            ..r.clone()
        },
    ] {
        assert_ne!(key, cache_key(&variant, "", &[]));
    }
}

#[tokio::test]
async fn fallback_cooldown_then_cache() {
    let (engine, base) = mock(vec![
        (429, String::new(), 0),
        (200, format!("{PART}{DONE}"), 0),
        (200, format!("{PART}{DONE}"), 0),
    ]);
    let mut r = request();
    r.model = MODELS[1].into();
    let first = engine.execute_at(&r, base.clone(), |_| {}).await.unwrap();
    assert_eq!(first["model"], MODELS[2]);
    let second = engine
        .execute_at(&r, base.clone(), |_| panic!("unexpected request"))
        .await
        .unwrap();
    assert_eq!(second["cached"], true);
    r.text.push('!');
    let last = engine
        .execute_at(&r, base, |v| {
            if v.get("model").is_some() {
                assert_eq!(v["model"], MODELS[2])
            }
        })
        .await
        .unwrap();
    assert_eq!(last["text"], "译");
}

#[tokio::test]
async fn heartbeat_does_not_cancel_first_token_deadline() {
    let (engine, base) = mock(vec![
        (200, "data: {\"choices\":[]}\n\n".into(), 2000),
        (200, format!("{PART}{DONE}"), 0),
    ]);
    let mut r = request();
    r.model = MODELS[1].into();
    assert_eq!(
        engine.execute_at(&r, base, |_| {}).await.unwrap()["model"],
        MODELS[2]
    );
}

#[tokio::test]
async fn partial_never_splices_or_caches() {
    let (engine, base) = mock(vec![(200, PART.into(), 0)]);
    let mut r = request();
    r.model = MODELS[0].into();
    let events = Mutex::new(Vec::new());
    assert!(
        engine
            .execute_at(&r, base, |e| events.lock().unwrap().push(e))
            .await
            .is_err()
    );
    assert_eq!(events.lock().unwrap().len(), 2);
    assert_eq!(
        engine.store.lock().unwrap().snapshot().unwrap()["entries"],
        0
    );
}

#[tokio::test]
async fn json_ignoring_stream() {
    let (engine, base) = mock(vec![(
        200,
        json!({"choices":[{"message":{"content":"<think>x</think>结果"}}]}).to_string(),
        0,
    )]);
    assert_eq!(
        engine.execute_at(&request(), base, |_| {}).await.unwrap()["text"],
        "结果"
    );
}
