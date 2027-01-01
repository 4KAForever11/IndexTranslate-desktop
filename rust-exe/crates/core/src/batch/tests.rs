use super::*;

#[test]
fn legacy_text_tasks_resume_without_reading_the_original_file() {
    let tmp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db = Connection::open(tmp.path().join("jobs.db")).unwrap();
    let schema = include_str!("../schema.sql");
    let legacy = &schema[schema
        .find("CREATE TABLE IF NOT EXISTS jobs.batch_jobs")
        .unwrap()
        ..schema
            .find("CREATE TABLE IF NOT EXISTS proxy.responses")
            .unwrap()];
    db.execute_batch(&legacy.replace("jobs.", "")).unwrap();
    db.execute_batch("INSERT INTO batch_jobs(job_id,parser_id,total,model,status) VALUES ('old','markdown',2,'Index-Translate-2B','running');
      INSERT INTO batch_units(job_id,unit_index,source_text,translated_text,status) VALUES ('old',0,'hello','你好','done'),('old',1,'world','','running');").unwrap();
    drop(db);
    let store = Store::open(Some(tmp.path())).unwrap();
    let mut request = Request::default();
    assert_eq!(
        begin(&store.db, "old", "pending", &mut request).unwrap(),
        vec![1]
    );
    assert_eq!(request.model, "Index-Translate-2B");
    assert_eq!(
        list(&store.db, "old", true).unwrap()["items"][0]["result"],
        "你好"
    );
}

fn fixture(store: &mut Store) -> String {
    create(&mut store.db,&json!({
        "kind":"txt","title":"task",
        "options":{"source":"auto","target":"zh","model":"Index-Translate-2B","group":"*","key":"do-not-store"},
        "items":[{"text":"one","label":"1"},{"text":"two","label":"2"},{"text":"three","label":"3"}]
    })).unwrap()
}

#[test]
fn removed_segments_preserve_utf8_offsets_and_reject_stale_selection() {
    let mut store = Store::open(None).unwrap();
    let queue = Queue::default();
    let source = "甲\n~~~\nx\n~~~\n乙丙";
    let items: Vec<_> = ["甲", "乙", "丙"]
        .iter()
        .map(|s| {
            let start = source.find(s).unwrap();
            json!({"text":s,"meta":{"byteStart":start,"byteEnd":start+s.len()}})
        })
        .collect();
    let id = create(&mut store.db,&json!({"kind":"md","title":"test.md","original":source,
        "options":{"source":"auto","target":"zh","model":"Index-Translate-2B","group":""},"items":items})).unwrap();
    let remove = |ids: Value| json!({"op":"remove-segments","id":id,"indices":ids});
    assert!(change(&mut store, &queue, &remove(json!([0, 9]))).is_err());
    assert_eq!(list(&store.db, &id, true).unwrap()["original"], source);
    let mut active = ActiveJob::default();
    for i in 0..3 {
        active.tasks.insert(i, CancellationToken::new());
    }
    let tokens = active.tasks.clone();
    queue.0.lock().unwrap().insert(id.clone(), active);
    change(&mut store, &queue, &remove(json!([0, 2]))).unwrap();
    assert!(tokens[&0].is_cancelled() && tokens[&2].is_cancelled());
    assert!(!tokens[&1].is_cancelled());
    finish(&mut store.db, &id, 0, Some(Ok(json!({"text":"late"}))), &[]).unwrap();
    let snapshot = list(&store.db, &id, true).unwrap();
    assert_eq!(snapshot["jobs"][0]["total"], 1);
    assert_eq!(snapshot["original"], "\n~~~\nx\n~~~\n乙");
    let row = &snapshot["items"][0];
    assert_eq!(row["index"], 1);
    assert_eq!(row["meta"]["byteStart"], 11);
    assert_eq!(row["meta"]["byteEnd"], 14);
    assert_eq!(
        change(&mut store, &queue, &remove(json!([1]))).unwrap()["jobs"],
        json!([])
    );
}

#[test]
fn pause_stop_and_clear_cancel_only_the_intended_work() {
    let mut store = Store::open(None).unwrap();
    let queue = Queue::default();
    let first = fixture(&mut store);
    let second = fixture(&mut store);
    let a = CancellationToken::new();
    let b = CancellationToken::new();
    for (id, t) in [(&first, &a), (&second, &b)] {
        let mut job = ActiveJob::default();
        job.tasks.insert(1, t.clone());
        queue.0.lock().unwrap().insert(id.clone(), job);
        store
            .db
            .execute(
                "UPDATE batch_units SET status='running' WHERE job_id=? AND unit_index<2",
                [id],
            )
            .unwrap();
        finish(&mut store.db, id, 0, Some(Ok(json!({"text":"saved"}))), &[]).unwrap();
    }
    change(&mut store, &queue, &json!({"op":"pause","id":first})).unwrap();
    assert!(!a.is_cancelled());
    change(&mut store, &queue, &json!({"op":"stop","id":first})).unwrap();
    assert!(a.is_cancelled() && !b.is_cancelled());
    finish(
        &mut store.db,
        &first,
        1,
        Some(Ok(json!({"text":"late"}))),
        &[],
    )
    .unwrap();
    let snapshot = list(&store.db, &first, false).unwrap();
    assert_eq!(snapshot["items"][0]["result"], "saved");
    assert_eq!(snapshot["items"][1]["status"], "pending");
    assert_eq!(snapshot["items"][1]["result"], "");
    change(&mut store, &queue, &json!({"op":"delete","id":first})).unwrap();
    assert_eq!(
        list(&store.db, &second, false).unwrap()["jobs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    change(&mut store, &queue, &json!({"op":"pause","id":second})).unwrap();
    change(&mut store, &queue, &json!({"op":"clear-jobs"})).unwrap();
    assert!(b.is_cancelled());
    for table in ["batch_jobs", "documents", "batch_units", "images"] {
        assert_eq!(
            store
                .db
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}

#[test]
fn restart_skips_finished_and_held_units() {
    let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut store = Store::open(Some(dir.path())).unwrap();
    let id = fixture(&mut store);
    let options: String = store
        .db
        .query_row("SELECT options FROM documents", [], |r| r.get(0))
        .unwrap();
    assert!(!options.contains("do-not-store"));
    change(
        &mut store,
        &Queue::default(),
        &json!({"op":"hold","id":id,"index":1}),
    )
    .unwrap();
    store
        .db
        .execute_batch(
            "UPDATE batch_jobs SET status='running';
        UPDATE batch_units SET status='running' WHERE status='pending';",
        )
        .unwrap();
    finish(&mut store.db, &id, 0, Some(Ok(json!({"text":"done"}))), &[]).unwrap();
    drop(store);
    let db = Store::open(Some(dir.path())).unwrap().db;
    let snapshot = list(&db, &id, false).unwrap();
    assert_eq!(snapshot["jobs"][0]["status"], "paused");
    assert_eq!(snapshot["items"][0]["result"], "done");
    assert_eq!(snapshot["items"][1]["status"], "paused");
    assert_eq!(snapshot["items"][2]["status"], "pending");
    assert_eq!(
        begin(&db, &id, "pending", &mut Request::default()).unwrap(),
        [2]
    );
}

#[test]
fn invalid_review_rolls_back_and_retry_is_scoped() {
    let mut store = Store::open(None).unwrap();
    let id = fixture(&mut store);
    let review = json!({"op":"review","id":id,"rows":[{"index":0,"label":"1","result":"一"},{"index":1,"label":"wrong","result":"二"}]});
    assert!(change(&mut store, &Queue::default(), &review).is_err());
    assert_eq!(
        list(&store.db, &id, false).unwrap()["items"][0]["result"],
        ""
    );
    store
        .db
        .execute(
            "UPDATE batch_units SET status='failed' WHERE unit_index<>1",
            [],
        )
        .unwrap();
    let mut r = Request::default();
    assert_eq!(begin(&store.db, &id, "one:2", &mut r).unwrap(), [2]);
    assert!(begin(&store.db, &id, "one:1", &mut r).is_err());
    assert_eq!(begin(&store.db, &id, "failed", &mut r).unwrap(), [0, 2]);
}

#[test]
fn placeholder_roundtrip_and_warnings() {
    let raw = "<b>{{name}}</b> %s {0} ⟦P0⟧";
    let (encoded, parts) = protect(raw);
    assert_eq!(parts.len(), 6);
    assert_eq!(restore(&encoded, &parts), (raw.to_owned(), String::new()));
    for changed in [
        encoded.replace("⟦P0⟧", ""),
        encoded.clone() + "⟦P1⟧",
        encoded + "⟦P99⟧",
    ] {
        assert!(!restore(&changed, &parts).1.is_empty());
    }
}
