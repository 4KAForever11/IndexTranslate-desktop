use super::*;

#[test]
fn compatible_with_python_proxy_utils() {
    let p = json!({"messages":[{"role":"user","content":"你好"}],"model":MODELS[2],"temperature":0.0,"stream":true,"user":"ignored"});
    assert_eq!(
        legacy_key(&p),
        "cba42b0ab81174122cdc30e7d57a17ba319a0839280bc424812a2656dcbebc8f"
    );
}
use crate::engine::tests::mock;
use axum::body::to_bytes;

fn server(replies: Vec<(u16, String, u64)>) -> Arc<Proxy> {
    let (engine, base) = mock(replies);
    Arc::new(Proxy {
        engine: Arc::new(engine),
        base,
        gate: Semaphore::new(1),
        bucket: tokio::sync::Mutex::new((Instant::now(), 6.)),
        metrics: Mutex::default(),
        stop: CancellationToken::new(),
        cfg: Options {
            port: 0,
            rate: 0.,
            concurrency: 1,
            capacity: 8,
            glossary: true,
            fallback: true,
            endpoint: String::new(),
            model: String::new(),
            key: String::new(),
            first_seconds: 1,
        },
    })
}

#[tokio::test]
async fn fallback_stream_is_reused_as_json() {
    let s = server(vec![
        (429, String::new(), 0),
        (
            200,
            "data: {\"choices\":[{\"delta\":{\"content\":\"OK\"}}]}\n\ndata: [DONE]\n\n".into(),
            0,
        ),
    ]);
    let mut payload =
        json!({"model":MODELS[1],"messages":[{"role":"user","content":"Hi"}],"stream":true});
    let response = chat(Web(s.clone()), Ok(Json(payload.clone()))).await;
    assert_eq!(response.headers()["x-proxy-cache"], "MISS");
    let stream = String::from_utf8(
        to_bytes(response.into_body(), 65536)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(stream.contains(MODELS[2]) && stream.ends_with("data: [DONE]\n\n"));
    payload["stream"] = json!(false);
    let response = chat(Web(s.clone()), Ok(Json(payload))).await;
    assert_eq!(response.headers()["x-proxy-cache"], "HIT");
    let data: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(data["choices"][0]["message"]["content"], "OK");
    let report = stats(&s);
    assert_eq!(report["gate"]["queue_samples"], 1);
    assert_eq!(report["cache"]["hit_rate"], 0.5);
}

#[tokio::test]
async fn disconnected_and_cooling_requests_leave_no_queue() {
    let s = server(vec![]);
    let _permit = s.gate.acquire().await.unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let p = json!({"model":MODELS[2]});
    assert!(
        tokio::time::timeout(
            Duration::from_millis(20),
            forward(&s, p.clone(), "key", &tx)
        )
        .await
        .is_err()
    );
    assert_eq!(stats(&s)["gate"]["waiting"], 0);
    s.metrics.lock().unwrap().cooldown.insert(
        (s.base.clone(), MODELS[2].into()),
        Instant::now() + Duration::from_secs(30),
    );
    assert_eq!(forward(&s, p, "key", &tx).await.unwrap_err().0, 429);
    assert_eq!(stats(&s)["gate"]["queue_samples"], 0);
}

#[tokio::test]
async fn reject_invalid_and_long_image_requests() {
    let s = server(vec![]);
    for p in [
        json!({"messages":[]}),
        json!({"model":LONG,"messages":[{"role":"user","content":[{"type":"image_url"}]}]}),
    ] {
        assert_eq!(chat(Web(s.clone()), Ok(Json(p))).await.status(), 400);
    }
    s.stop.cancel();
    assert_eq!(chat(Web(s), Ok(Json(json!({})))).await.status(), 503);
}
