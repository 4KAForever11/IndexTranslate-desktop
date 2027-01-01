use crate::{
    engine::Engine,
    prompt::Request,
    store::{Store, now},
};
use regex::Regex;
use rusqlite::{Connection, Result, params};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};
use tokio_util::sync::CancellationToken;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub struct Queue(Mutex<HashMap<String, ActiveJob>>);

#[derive(Default)]
struct ActiveJob {
    halt: CancellationToken,
    tasks: HashMap<i64, CancellationToken>,
}

static PROTECTED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"`[^`\n]+`|</?[a-zA-Z][^>]*>|\{\{[^{}]+\}\}|\{[a-zA-Z0-9_.\-]+\}|%(?:\([a-zA-Z0-9_]+\))?[sdif]|⟦P\d+⟧").unwrap()
});
static TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"⟦P(\d+)⟧").unwrap());
fn protect(text: &str) -> (String, Vec<String>) {
    let mut parts = Vec::new();
    let result = PROTECTED.replace_all(text, |c: &regex::Captures| {
        let key = format!("⟦P{}⟧", parts.len());
        parts.push(c[0].to_owned());
        key
    });
    (result.into_owned(), parts)
}
fn restore(text: &str, parts: &[String]) -> (String, String) {
    let mut counts = vec![0; parts.len()];
    let mut bad = false;
    let result = TOKEN.replace_all(text, |c: &regex::Captures| {
        let i = c[1].parse().unwrap_or(usize::MAX);
        if let Some(v) = parts.get(i) {
            counts[i] += 1;
            v.clone()
        } else {
            bad = true;
            String::new()
        }
    });
    let warn = if bad || counts.iter().any(|n| *n != 1) {
        "占位符缺失、重复或异常"
    } else {
        ""
    };
    (result.into_owned(), warn.into())
}

fn refresh(db: &Connection, id: &str) -> Result<()> {
    db.execute("UPDATE batch_jobs SET
 total=(SELECT count(*) FROM batch_units WHERE job_id=?1),
 done=(SELECT count(*) FROM batch_units WHERE job_id=?1 AND status IN ('done','skipped')),
 failed=(SELECT count(*) FROM batch_units WHERE job_id=?1 AND status='failed'),updated_at=?2 WHERE job_id=?1",params![id,now()])?;
    Ok(())
}

fn create(db: &mut Connection, data: &Value) -> Result<String> {
    let tx = db.transaction()?;
    let id: String = tx.query_row("SELECT lower(hex(randomblob(8)))", [], |r| r.get(0))?;
    let items = data["items"]
        .as_array()
        .filter(|v| !v.is_empty())
        .ok_or(rusqlite::Error::InvalidQuery)?;
    let opt = &data["options"];
    let t = now();
    tx.execute("INSERT INTO batch_jobs(job_id,title,parser_id,files,source_lang,target_lang,model,glossary_group,total,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?)",
 params![id,data["title"].as_str(),data["kind"].as_str(),data["files"].to_string(),opt["source"].as_str(),opt["target"].as_str(),opt["model"].as_str(),opt["group"].as_str(),items.len(),t,t])?;
    // Keep only translation options, never the credential or the current draft.
    let mut settings = json!({});
    for name in [
        "instruction",
        "custom",
        "endpoint",
        "source",
        "target",
        "model",
        "group",
        "maxTokens",
    ] {
        settings[name] = opt[name].clone()
    }
    tx.execute(
        "INSERT INTO documents VALUES(?,?,?)",
        params![
            id,
            data["original"].as_str().unwrap_or(""),
            settings.to_string()
        ],
    )?;
    for (i, unit) in items.iter().enumerate() {
        tx.execute("INSERT INTO batch_units(job_id,unit_index,source_text,image_path,context_hint,meta_json) VALUES(?,?,?,?,?,?)",
 params![id,i,unit["text"].as_str().unwrap_or(""),unit["file"].as_str(),unit["label"].as_str().unwrap_or(""),unit["meta"].to_string()])?;
        if let Some(image) = unit["image"].as_str() {
            tx.execute("INSERT INTO images VALUES(?,?,?)", params![id, i, image])?;
        }
    }
    tx.commit()?;
    Ok(id)
}

fn list(db: &Connection, id: &str, export: bool) -> Result<Value> {
    let mut s=db.prepare("SELECT job_id,title,parser_id,total,done,failed,status,model,source_lang,target_lang FROM batch_jobs ORDER BY created_at DESC")?;
    let jobs=s.query_map([],|r|{
 let v=|i:usize|r.get::<_,String>(i);
 Ok(json!({"id":v(0)?,"title":v(1)?,"kind":v(2)?,"total":r.get::<_,i64>(3)?,"done":r.get::<_,i64>(4)?,"failed":r.get::<_,i64>(5)?,"status":v(6)?,"model":v(7)?,"source":v(8)?,"target":v(9)?}))
 })?.collect::<Result<Vec<_>>>()?;
    let mut s=db.prepare("SELECT unit_index,source_text,context_hint,translated_text,status,warn,error_msg,meta_json FROM batch_units WHERE job_id=? ORDER BY unit_index")?;
    let items=s.query_map([id],|r|{
 let v=|i:usize|r.get::<_,String>(i);
 Ok(json!({"index":r.get::<_,i64>(0)?,"text":v(1)?,"label":v(2)?,"result":v(3)?,"status":v(4)?,"warn":v(5)?,"error":v(6)?,"meta":serde_json::from_str::<Value>(&v(7)?).unwrap_or_default()}))
 })?.collect::<Result<Vec<_>>>()?;
    let original = if export {
        db.query_row("SELECT original FROM documents WHERE job_id=?", [id], |r| {
            r.get(0)
        })?
    } else {
        String::new()
    };
    Ok(json!({"jobs":jobs,"items":items,"id":id,"original":original}))
}

fn delete_job(db: &Connection, id: &str) -> Result<()> {
    for table in ["images", "documents", "batch_units", "batch_jobs"] {
        db.execute(&format!("DELETE FROM {table} WHERE job_id=?"), [id])?;
    }
    Ok(())
}

// Keep unit IDs stable for in-flight requests. The exporter copies gaps in the
// original verbatim, so remove the same byte ranges from the saved document.
fn remove_segments(db: &Connection, id: &str, selected: &HashSet<i64>) -> Result<bool> {
    let invalid = rusqlite::Error::InvalidQuery;
    if selected.is_empty() {
        return Err(invalid);
    }
    let source: String = db.query_row(
        "SELECT original FROM documents JOIN batch_jobs USING(job_id)
         WHERE job_id=? AND parser_id IN ('txt','md')",
        [id],
        |r| r.get(0),
    )?;
    let mut stmt = db.prepare("SELECT unit_index,meta_json,source_text FROM batch_units WHERE job_id=? ORDER BY unit_index")?;
    let rows = stmt
        .query_map([id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>>>()?;
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    let mut removed = 0;
    let total = rows.len();
    for (index, raw, text) in rows {
        let mut meta: Value =
            serde_json::from_str(&raw).map_err(|_| rusqlite::Error::InvalidQuery)?;
        let offset = |key: &str| {
            meta[key]
                .as_u64()
                .map(|v| v as usize)
                .ok_or(rusqlite::Error::InvalidQuery)
        };
        let start = offset("byteStart")?;
        let end = offset("byteEnd")?;
        if start < cursor || source.get(start..end) != Some(text.as_str()) {
            return Err(invalid);
        }
        output.push_str(&source[cursor..start]);
        cursor = end;
        if selected.contains(&index) {
            db.execute(
                "DELETE FROM batch_units WHERE job_id=? AND unit_index=?",
                params![id, index],
            )?;
            removed += 1;
        } else {
            let shifted = output.len() != start;
            meta["byteStart"] = json!(output.len());
            output.push_str(&text);
            if shifted {
                meta["byteEnd"] = json!(output.len());
                db.execute(
                    "UPDATE batch_units SET meta_json=? WHERE job_id=? AND unit_index=?",
                    params![meta.to_string(), id, index],
                )?;
            }
        }
    }
    if removed != selected.len() {
        return Err(invalid);
    }
    if removed == total {
        delete_job(db, id)?;
        return Ok(true);
    }
    output.push_str(&source[cursor..]);
    db.execute(
        "UPDATE documents SET original=? WHERE job_id=?",
        params![output, id],
    )?;
    refresh(db, id)?;
    db.execute(
        "UPDATE batch_jobs SET status='done' WHERE job_id=? AND total=done AND status<>'running'",
        [id],
    )?;
    Ok(false)
}

fn change(store: &mut Store, queue: &Queue, action: &Value) -> Result<Value> {
    let db = &mut store.db;
    let op = action["op"].as_str().unwrap_or_default();
    let mut id = action["id"].as_str().unwrap_or_default().to_owned();
    let i = action["index"].as_i64().unwrap_or(-1);
    match op {
        "create" => id = create(db, action)?,
        "image" => {
            return db.query_row(
                "SELECT data_url FROM images WHERE job_id=? AND unit_index=?",
                params![id, i],
                |r| Ok(Value::String(r.get(0)?)),
            );
        }
        "delete" | "clear-jobs" | "remove-segments" => {
            let selected = action["indices"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|v| v.as_i64().ok_or(rusqlite::Error::InvalidQuery))
                .collect::<Result<HashSet<_>>>()?;
            let tx = db.transaction()?;
            let whole = match op {
                "clear-jobs" => {
                    tx.execute_batch("DELETE FROM images; DELETE FROM documents; DELETE FROM batch_units; DELETE FROM batch_jobs;")?;
                    true
                }
                "remove-segments" => remove_segments(&tx, &id, &selected)?,
                _ => {
                    delete_job(&tx, &id)?;
                    true
                }
            };
            tx.commit()?;
            for (job, active) in queue.0.lock().unwrap().iter() {
                if op == "clear-jobs" || job == &id {
                    if whole {
                        active.halt.cancel();
                    }
                    for (index, token) in &active.tasks {
                        if whole || selected.contains(index) {
                            token.cancel();
                        }
                    }
                }
            }
            if whole {
                id.clear();
            }
        }
        "pause" | "stop" => {
            db.execute(
                "UPDATE batch_jobs SET status='paused' WHERE job_id=?",
                [&id],
            )?;
            if let Some(active) = queue.0.lock().unwrap().get(&id) {
                active.halt.cancel();
                if op == "stop" {
                    db.execute("UPDATE batch_units SET status=CASE WHEN warn<>'' THEN 'done' ELSE 'pending' END WHERE job_id=? AND status='running'", [&id])?;
                    for t in active.tasks.values() {
                        t.cancel();
                    }
                }
            }
        }
        "hold" | "resume" => {
            if op == "hold" {
                db.execute("UPDATE batch_units SET status='paused' WHERE job_id=? AND unit_index=? AND status IN ('running','pending','failed')",params![id,i])?;
                if let Some(token) = queue
                    .0
                    .lock()
                    .unwrap()
                    .get(&id)
                    .and_then(|active| active.tasks.get(&i))
                {
                    token.cancel()
                }
            } else {
                db.execute("UPDATE batch_units SET status='pending' WHERE job_id=? AND unit_index=? AND status='paused'",params![id,i])?;
            }
        }
        "edit" | "review" => {
            let tx = db.transaction()?;
            let rows = if op == "edit" {
                vec![action.clone()]
            } else {
                action["rows"]
                    .as_array()
                    .ok_or(rusqlite::Error::InvalidQuery)?
                    .clone()
            };
            for row in rows {
                let result = row["result"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or(rusqlite::Error::InvalidQuery)?;
                let index = row["index"].as_i64().ok_or(rusqlite::Error::InvalidQuery)?;
                if tx.execute("UPDATE batch_units SET translated_text=?,status='done',warn='',error_msg='' WHERE job_id=? AND unit_index=? AND status<>'running' AND context_hint=?",params![result,id,index,row["label"].as_str()])?!=1{return Err(rusqlite::Error::InvalidQuery)}
            }
            refresh(&tx, &id)?;
            tx.execute("UPDATE batch_jobs SET status='done' WHERE job_id=? AND done=total AND status<>'running'",[&id])?;
            tx.commit()?;
        }
        _ => {}
    }
    list(db, &id, op == "export")
}

pub async fn jobs(state: &Arc<Engine>, queue: &Queue, action: Value) -> Result<Value, String> {
    change(&mut state.store.lock().unwrap(), queue, &action)
        .map_err(|e| format!("任务操作失败，请核对分段和状态。{e}"))
}

fn begin(db: &Connection, id: &str, mode: &str, req: &mut Request) -> Result<Vec<i64>, String> {
    let opt: String = db
        .query_row("SELECT options FROM documents WHERE job_id=?", [id], |r| {
            r.get(0)
        })
        .map_err(|_| "任务不存在")?;
    let opt: Value = serde_json::from_str(&opt).map_err(|_| "任务参数损坏")?;
    if opt["legacy"] == 1 {
        let image: bool = db
            .query_row(
                "SELECT parser_id='image_batch' FROM batch_jobs WHERE job_id=?",
                [id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if image {
            return Err("旧版任务只有图片路径，请重新选择图片后再翻译".into());
        }
    }
    let get = |name: &str| opt[name].as_str().unwrap_or_default().to_owned();
    req.custom = opt["custom"] == true;
    if req.custom && req.endpoint != get("endpoint") {
        return Err("请先恢复此任务使用的备用端点".into());
    }
    req.source = get("source");
    req.target = get("target");
    req.model = get("model");
    req.group = get("group");
    req.instruction = get("instruction");
    req.max_tokens = opt["maxTokens"].as_u64().map(|v| v as usize);
    if !req.custom {
        req.key.clear();
        req.endpoint.clear();
    }
    req.base()?;
    let single = mode
        .strip_prefix("one:")
        .map(|v| v.parse::<i64>())
        .transpose()
        .map_err(|_| "分段序号无效")?;
    let criteria = match mode {
        _ if single.is_some() => "status='failed'",
        "failed" => "status='failed'",
        "warn" => "warn<>'' AND status='done'",
        _ => "status IN ('pending','failed','running')",
    };
    let mut stmt = db
        .prepare(&format!(
            "SELECT unit_index FROM batch_units WHERE job_id=? AND {criteria} ORDER BY unit_index"
        ))
        .map_err(|e| e.to_string())?;
    let mut ids = stmt
        .query_map([id], |r| r.get(0))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<i64>>>()
        .map_err(|e| e.to_string())?;
    if let Some(i) = single {
        ids.retain(|v| *v == i);
    }
    if ids.is_empty() {
        return Err("没有可执行分段".into());
    }
    db.execute(
        "UPDATE batch_jobs SET status='running' WHERE job_id=?",
        [id],
    )
    .map_err(|e| e.to_string())?;
    Ok(ids)
}

fn claim(
    engine: &Engine,
    queue: &Queue,
    id: &str,
    index: i64,
    req: &mut Request,
    token: CancellationToken,
    retry: bool,
) -> Result<bool> {
    let store = engine.store.lock().unwrap();
    let db = &store.db;
    let status = if retry {
        "'done'"
    } else {
        "'pending','failed','running'"
    };
    let n=db.execute(&format!("UPDATE batch_units SET status='running' WHERE job_id=?1 AND unit_index=?2 AND status IN ({status}) AND EXISTS(SELECT 1 FROM batch_jobs WHERE job_id=?1 AND status='running')"),params![id,index])?;
    if n == 0 {
        return Ok(false);
    }
    (req.text,req.image)=db.query_row("SELECT source_text,coalesce(data_url,'') FROM batch_units LEFT JOIN images USING(job_id,unit_index) WHERE job_id=? AND unit_index=?",params![id,index],|r|Ok((r.get(0)?,r.get(1)?)))?;
    queue
        .0
        .lock()
        .unwrap()
        .entry(id.into())
        .or_default()
        .tasks
        .insert(index, token);
    Ok(true)
}

fn finish(
    db: &mut Connection,
    id: &str,
    index: i64,
    outcome: Option<Result<Value, String>>,
    parts: &[String],
) -> Result<()> {
    let tx = db.transaction()?;
    match outcome {
        Some(Ok(answer)) => {
            let (text, warn) = restore(answer["text"].as_str().unwrap_or_default(), parts);
            tx.execute("UPDATE batch_units SET translated_text=?,warn=?,error_msg='',status='done' WHERE job_id=? AND unit_index=? AND status='running'",params![text,warn,id,index])?;
        }
        Some(Err(e)) => {
            tx.execute("UPDATE batch_units SET status='failed',error_msg=? WHERE job_id=? AND unit_index=? AND status='running'",params![e,id,index])?;
        }
        None => {
            tx.execute("UPDATE batch_units SET status=CASE WHEN warn<>'' THEN 'done' ELSE 'pending' END WHERE job_id=? AND unit_index=? AND status='running'",params![id,index])?;
        }
    }
    refresh(&tx, id)?;
    tx.commit()
}

pub async fn run_job(
    state: &Arc<Engine>,
    queue: &Queue,
    id: String,
    mode: String,
    mut request: Request,
    events: impl Fn(Value) -> bool,
) -> Result<(), String> {
    let (ids, halt) = {
        let store = state.store.lock().unwrap();
        let mut active = queue.0.lock().unwrap();
        if active.contains_key(&id) {
            return Err("任务正在执行".into());
        }
        let ids = begin(&store.db, &id, &mode, &mut request)?;
        let job = ActiveJob::default();
        let halt = job.halt.clone();
        active.insert(id.clone(), job);
        (ids, halt)
    };
    use futures_util::StreamExt;
    let concurrency = request.batch_concurrency.unwrap_or(1).clamp(1, 3);
    let task = |index| {
        let mut req = request.clone();
        let id = &id;
        let events = &events;
        let warn = mode == "warn";
        async move {
            let token = CancellationToken::new();
            if !claim(state, queue, id, index, &mut req, token.clone(), warn)? {
                return Ok(());
            }
            let (text, parts) = protect(&req.text);
            req.text = text;
            if !parts.is_empty() {
                req.instruction
                    .push_str("\n保留所有 ⟦P0⟧ 形式的占位符原样输出，不得增删。")
            }
            if warn {
                req.cache = false;
                req.instruction
                    .push_str("\n【硬性要求】逐个核对占位符，编号和数量必须完全一致。")
            }
            events(json!({"index":index,"start":true}));
            let outcome = tokio::select! {
                biased;
                _=token.cancelled()=>None,
                r=state.execute(&req,|e|{if let Some(d)=e.get("delta"){events(json!({"index":index,"delta":d}));}})=>Some(r)
            };
            finish(
                &mut state.store.lock().unwrap().db,
                id,
                index,
                outcome,
                &parts,
            )?;
            if let Some(tasks) = queue.0.lock().unwrap().get_mut(id) {
                tasks.tasks.remove(&index);
            }
            events(json!({"index":index,"end":true}));
            Ok::<(), rusqlite::Error>(())
        }
    };
    let mut pending =
        futures_util::stream::iter(ids.into_iter().take_while(|_| !halt.is_cancelled()))
            .map(task)
            .buffer_unordered(concurrency);
    let mut run = Ok(());
    while let Some(result) = pending.next().await {
        if let Err(e) = result {
            run = Err(e)
        }
    }
    drop(pending);
    let store = state.store.lock().unwrap();
    queue.0.lock().unwrap().remove(&id);
    store.db.execute("UPDATE batch_jobs SET status=CASE WHEN done=total THEN 'done' WHEN failed>0 THEN 'failed' ELSE 'paused' END WHERE job_id=?",[id]).map_err(|e|e.to_string())?;
    run.map_err(|e| e.to_string())
}
