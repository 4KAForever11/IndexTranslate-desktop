use crate::{engine::Engine, prompt::Request, store::Store};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rusqlite::{Result, params};
use serde_json::{Value, json};
use std::sync::Arc;

pub fn record(store: &mut Store, r: &Request, answer: &Value, elapsed: i64) -> Result<()> {
    if r.history_limit == Some(0) {
        return Ok(());
    }
    let tx = store.db.transaction()?;
    let image = !r.image.is_empty();
    let thumb = r
        .thumbnail
        .split_once(',')
        .and_then(|(_, b)| STANDARD.decode(b).ok());
    tx.execute("INSERT INTO history(ts,kind,source_lang,target_lang,model,source_text,result_text,image_thumb,elapsed_ms,source_process)
 VALUES(strftime('%Y-%m-%dT%H:%M:%S','now','localtime'),?,?,?,?,?,?,?,?,?)",
 params![if image{"image"}else{"text"},r.source,r.target,answer["model"].as_str(),r.text,answer["text"].as_str(),thumb,elapsed,r.source_process])?;
    let id = tx.last_insert_rowid();
    let digest = if !image || !r.cache || r.capacity == 0 {
        String::new()
    } else if answer["fromOriginal"] == true {
        r.restored_image_digest.clone()
    } else {
        crate::store::image_digest(&r.image)
    };
    tx.execute(
        "INSERT INTO hist.history_context(history_id,requested_model,instruction,image_digest,cached) VALUES(?,?,?,?,?)",
        params![id, r.model, r.instruction, digest, answer["cached"] == true],
    )?;
    if image && !r.history_preview.is_empty() {
        tx.execute(
            "INSERT INTO hist.image_previews(history_id,jpeg) VALUES(?,?)",
            params![id, r.history_preview],
        )?;
    }
    let limit = r.history_limit.unwrap_or(500);
    if limit > 0 {
        tx.execute(
            "DELETE FROM history WHERE id NOT IN (SELECT id FROM history ORDER BY id DESC LIMIT ?)",
            [limit],
        )?;
    }
    tx.commit()
}
pub fn image_preview(store: &Store, id: i64) -> Option<String> {
    let bytes: Vec<u8> = store
        .db
        .query_row(
            "SELECT jpeg FROM hist.image_previews WHERE history_id=?",
            [id],
            |row| row.get(0),
        )
        .ok()?;
    Some(format!(
        "data:{};base64,{}",
        "image/jpeg",
        STANDARD.encode(bytes)
    ))
}

fn query(store: &Store, op: &str, id: i64, keyword: &str, page: u32) -> Result<Value> {
    let db = &store.db;
    match op {
        "delete" => {
            db.execute("DELETE FROM history WHERE id=?", [id])?;
        }
        "clear" => {
            db.execute("DELETE FROM history", [])?;
        }
        _ => {}
    }
    let keyword = keyword.trim();
    let like = format!(
        "%{}%",
        keyword
            .replace('!', "!!")
            .replace('%', "!%")
            .replace('_', "!_")
    );
    let filter = if keyword.is_empty() {
        "FROM history WHERE ?1 IS NOT NULL"
    } else {
        "FROM history WHERE source_text LIKE ?1 ESCAPE '!' OR result_text LIKE ?1 ESCAPE '!' OR source_process LIKE ?1 ESCAPE '!'"
    };
    let count: i64 = db.query_row(&format!("SELECT COUNT(*) {filter}"), [&like], |row| {
        row.get(0)
    })?;
    let mut stmt=db.prepare(&format!("SELECT h.*, c.requested_model,c.instruction,c.image_digest,c.cached
        FROM (SELECT id,ts,kind,source_lang,target_lang,model,source_text,result_text,image_thumb,elapsed_ms,source_process {filter} ORDER BY id DESC LIMIT 30 OFFSET ?2) h
        LEFT JOIN hist.history_context c ON c.history_id=h.id ORDER BY h.id DESC"))?;
    let rows=stmt.query_map(params![like,i64::from(page)*30],|r|{
 let thumb:Option<Vec<u8>>=r.get(8)?;
 let s=|i:usize|r.get::<_,String>(i);
 Ok(json!({"id":r.get::<_,i64>(0)?,"ts":s(1)?,"kind":s(2)?,"source":s(3)?,"target":s(4)?,"model":s(5)?,"text":s(6)?,"result":s(7)?,"thumb":thumb.map(|b|format!("data:{};base64,{}","image/jpeg",STANDARD.encode(b))),"elapsed":r.get::<_,i64>(9)?,"process":s(10)?,
 "requestedModel":r.get::<_,Option<String>>(11)?, "instruction":r.get::<_,Option<String>>(12)?,
 "imageDigest":r.get::<_,Option<String>>(13)?, "cached":r.get::<_,Option<bool>>(14)?.unwrap_or(false)}))
 })?.collect::<Result<Vec<_>>>()?;
    Ok(json!({"count":count,"rows":rows}))
}

pub fn history(
    state: &Arc<Engine>,
    op: String,
    id: i64,
    keyword: String,
    page: u32,
) -> Result<Value, String> {
    query(&state.store.lock().unwrap(), &op, id, &keyword, page).map_err(|e| e.to_string())
}

#[test]
fn long_history_search_and_last_page_deletion() {
    let mut store = Store::open(None).unwrap();
    let text = format!("{}\r\n100%_ok!", "测试".repeat(10000));
    for i in 0..31 {
        record(
            &mut store,
            &Request {
                text: if i == 0 {
                    text.clone()
                } else {
                    format!("100abok!{i}")
                },
                ..Default::default()
            },
            &json!({"model":"9B","text": "translation"}),
            10,
        )
        .unwrap();
    }
    let hit = query(&store, "", 0, "%_ok!", 0).unwrap();
    assert_eq!(hit["count"], 1);
    assert_eq!(hit["rows"][0]["text"], text);
    let last = query(&store, "", 0, "", 1).unwrap();
    assert_eq!(last["rows"], hit["rows"]);
    let deleted = query(
        &store,
        "delete",
        last["rows"][0]["id"].as_i64().unwrap(),
        "",
        1,
    )
    .unwrap();
    assert_eq!(deleted["count"], 30);
    assert_eq!(deleted["rows"], json!([]));
    assert_eq!(
        query(&store, "", 0, "", 0).unwrap()["rows"]
            .as_array()
            .unwrap()
            .len(),
        30
    );
}

#[test]
fn previews_are_loaded_separately_and_follow_history_deletion() {
    let mut store = Store::open(None).unwrap();
    let mut request = Request {
        image: "image".into(),
        thumbnail: "data:,YQ==".into(),
        history_limit: Some(1),
        ..Default::default()
    };
    for id in 1..=3 {
        record(&mut store, &request, &json!({"model":"2B","text":"ok"}), 1).unwrap();
        assert!(image_preview(&store, id - 1).is_none());
        let row = &query(&store, "", 0, "", 0).unwrap()["rows"][0];
        assert!(row["thumb"].as_str().unwrap().ends_with(",YQ=="));
        if id == 1 {
            assert!(image_preview(&store, id).is_none());
        } else {
            assert!(image_preview(&store, id).unwrap().ends_with(",Yg=="));
        }
        request.history_preview = vec![b'b'];
    }
    query(&store, "clear", 0, "", 0).unwrap();
    assert!(image_preview(&store, 3).is_none());
}

#[test]
fn search_trim_and_clear() {
    let mut store = Store::open(None).unwrap();
    record(
        &mut store,
        &Request {
            history_limit: Some(0),
            ..Default::default()
        },
        &Value::Null,
        0,
    )
    .unwrap();
    assert_eq!(query(&store, "", 0, "", 0).unwrap()["count"], 0);
    for source in ["old", "new"] {
        record(
            &mut store,
            &Request {
                text: source.into(),
                history_limit: Some(1),
                source_process: "editor".into(),
                ..Default::default()
            },
            &json!({"model":"2B","text":"译文"}),
            25,
        )
        .unwrap();
    }
    assert_eq!(query(&store, "", 0, "old", 0).unwrap()["count"], 0);
    assert_eq!(
        query(&store, "", 0, "editor", 0).unwrap()["rows"][0]["text"],
        "new"
    );
    assert_eq!(query(&store, "clear", 0, "", 0).unwrap()["count"], 0);
}
