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
