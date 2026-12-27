//! Version 1 WebDAV records. The network layer never sees the settings document.
use crate::{profile, store::Store};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path, time::SystemTime};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Rows = BTreeMap<(String, String), Record>;
const PREFS: &[&str] = &[
    "target_lang",
    "source_lang",
    "model",
    "stream",
    "use_glossary",
    "keep_history",
    "instruction",
    "active_style",
    "batch_export",
    "capture_target",
    "theme",
];
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Record {
    kind: String,
    key: String,
    uuid: String,
    updated_at: f64,
    deleted: bool,
    data: Value,
}
#[derive(Serialize, Deserialize)]
struct Snapshot {
    version: u32,
    records: Vec<Record>,
}
fn norm(s: &str) -> String {
    s.trim().to_lowercase().replace('ß', "ss").replace('ς', "σ")
}
fn field<'a>(d: &'a Value, k: &str) -> Result<&'a str> {
    Ok(d[k].as_str().ok_or("同步字段类型错误")?)
}
fn key_for(kind: &str, d: &Value) -> Result<String> {
    let key = match kind {
        "glossary_group" if d["enabled"].is_boolean() => norm(field(d, "name")?),
        "glossary_term" if d["translation"].is_string() && !field(d, "term")?.trim().is_empty() => {
            format!("{}|{}", norm(field(d, "group")?), norm(field(d, "term")?))
        }
        "style" if d["text"].is_string() && d["name"].is_string() => field(d, "id")?.into(),
        "pref"
            if PREFS.contains(&field(d, "key")?)
                && (d["value"].is_string()
                    || d["value"].is_boolean()
                    || d["value"].is_number()) =>
        {
            field(d, "key")?.into()
        }
        _ => return Err("同步文件包含非法记录".into()),
    };
    if key.is_empty() {
        return Err("同步记录缺少名称".into());
    }
    Ok(key)
}
fn parse(bytes: &[u8]) -> Result<Rows> {
    let s: Snapshot = serde_json::from_slice(bytes)?;
    if s.version != 1 {
        return Err("不支持的同步版本".into());
    }
    let mut rows = Rows::new();
    for r in s.records {
        if !matches!(
            r.kind.as_str(),
            "style" | "glossary_group" | "glossary_term" | "pref"
        ) || r.updated_at < 0.
            || r.key.is_empty()
            || (r.kind == "pref" && !PREFS.contains(&r.key.as_str()))
            || (!r.deleted && key_for(&r.kind, &r.data)? != r.key)
            || (r.deleted && r.data != json!({}))
        {
            return Err("同步记录与标识不一致".into());
        }
        if rows.insert((r.kind.clone(), r.key.clone()), r).is_some() {
            return Err("同步记录重复".into());
        }
    }
    Ok(rows)
}
fn encode(rows: &Rows) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(
        &json!({"version":1,"app":"IndexTranslate desktop","device":"Rust","records":rows.values().collect::<Vec<_>>()}),
    )?)
}
fn now() -> f64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as f64
        / 1000.
}
fn collect(store: &Store, p: &Value, prev: &Rows) -> Result<Rows> {
    let mut rows = Rows::new();
    let stamp = now();
    let mut add = |kind: &str, data: Value| -> Result<()> {
        let key = key_for(kind, &data)?;
        let id = (kind.to_string(), key.clone());
        let last = prev.get(&id);
        let mut r = last.cloned().unwrap_or_else(|| Record {
            kind: kind.into(),
            key,
            uuid: format!(
                "{:x}",
                Sha256::digest(format!("{id:?}{:?}", SystemTime::now()))
            )[..32]
                .into(),
            updated_at: stamp,
            deleted: false,
            data: Value::Null,
        });
        if r.deleted || r.data != data {
            r.updated_at = if last.is_some() {
                stamp.max(r.updated_at + 0.001)
            } else if data == json!({"name":"默认","enabled":true})
                || (kind == "pref"
                    && json!({"source_lang":"auto","target_lang":"zh","keep_history":500,"model":"Index-Translate-35B-A3B","stream":true,"use_glossary":true,"theme":"auto","active_style":"plain","instruction":""})
                        [&key_for(kind, &data)?]
                        == data["value"])
            {
                0.
            } else {
                stamp
            };
            r.deleted = false;
            r.data = data;
        }
        if rows.insert(id, r).is_some() {
            return Err("本地存在重名记录，已停止同步".into());
        }
        Ok(())
    };
    let s = store.snapshot()?;
    for g in s["groups"].as_array().unwrap() {
        add("glossary_group", json!({"name":g[0],"enabled":g[1]}))?
    }
    for t in s["terms"].as_array().unwrap() {
        add(
            "glossary_term",
            json!({"group":t[0],"term":t[1],"translation":t[2]}),
        )?
    }
    for k in PREFS {
        if !p[k].is_null() {
            add("pref", json!({"key":k,"value":p[k]}))?
        }
    }
    for v in p["styles"].as_array().into_iter().flatten() {
        add(
            "style",
            json!({"id":v["id"],"name":v["name"],"text":v["text"]}),
        )?
    }
    for (id, r) in prev {
        rows.entry(id.clone()).or_insert_with(|| {
            let mut r = r.clone();
            if !r.deleted {
                r.updated_at = stamp.max(r.updated_at + 0.001);
                r.deleted = true;
                r.data = json!({});
            }
            r
        });
    }
    Ok(rows)
}
pub struct Plan {
    pub local_hash: [u8; 32],
    before: Rows,
    after: Rows,
    pub report: String,
    pub upload: Vec<u8>,
    pub changed: usize,
    pub needs_upload: bool,
}
impl Store {
    fn local_rows(&self, root: &Path) -> Result<Rows> {
        self.db.execute_batch("CREATE TABLE IF NOT EXISTS glossary.native_sync(id INTEGER PRIMARY KEY, records BLOB NOT NULL)")?;
        let previous: Option<Vec<u8>> = self
            .db
            .query_row(
                "SELECT records FROM glossary.native_sync WHERE id=1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let prev = previous
            .as_deref()
            .map(parse)
            .transpose()?
            .unwrap_or_default();
        let current = collect(self, &profile::load(root)?, &prev)?;
        if current != prev {
            self.db.execute(
                "INSERT OR REPLACE INTO glossary.native_sync VALUES(1,?)",
                [encode(&current)?],
            )?;
        }
        Ok(current)
    }
    pub fn plan_sync(&self, root: &Path, remote: &[u8], restore: bool) -> Result<Plan> {
        let cloud = parse(remote)?;
        let before = self.local_rows(root)?;
        let mut after = before.clone();
        let mut conflicts = Vec::new();
        for (id, r) in &cloud {
            if let Some(local) = before.get(id) {
                if local.data != r.data && (local.updated_at - r.updated_at).abs() <= 60. {
                    conflicts.push(format!(
                        "{} · {} → {}",
                        id.0,
                        id.1.chars().take(38).collect::<String>(),
                        if restore || r.updated_at > local.updated_at {
                            "远端 / Remote"
                        } else {
                            "本地 / Local"
                        }
                    ));
                }
                if !restore && local.updated_at >= r.updated_at {
                    continue;
                }
            }
            after.insert(id.clone(), r.clone());
        }
        if restore {
            for (id, r) in &mut after {
                if !cloud.contains_key(id) {
                    r.deleted = true;
                    r.data = json!({})
                }
                if before.get(id) != Some(r) {
                    r.updated_at = now().max(before.get(id).map_or(0., |b| b.updated_at + 0.001))
                }
            }
        }
        let changes = after
            .iter()
            .filter(|(id, r)| before.get(*id) != Some(*r))
            .collect::<Vec<_>>();
        let changed = changes.len();
        let removed = changes.iter().filter(|(_, r)| r.deleted).count();
        let report = format!(
            "本地变更 / Changes {changed}   删除 / Delete {removed}   冲突 / Conflicts {}\n{}",
            conflicts.len(),
            conflicts.into_iter().take(5).collect::<Vec<_>>().join("\n")
        );
        Ok(Plan {
            local_hash: Sha256::digest(encode(&before)?).into(),
            needs_upload: after != cloud,
            upload: encode(&after)?,
            before,
            after,
            report,
            changed,
        })
    }
    pub fn apply_sync(&mut self, root: &Path, plan: &Plan) -> Result<()> {
        if self.local_rows(root)? != plan.before {
            return Err("本地数据已变化，请重新预览".into());
        }
        if plan.changed == 0 {
            return Ok(());
        }
        let mut bak = tempfile::NamedTempFile::new_in(root)?;
        std::io::Write::write_all(&mut bak, &encode(&plan.before)?)?;
        bak.as_file().sync_all()?;
        bak.persist(root.join("sync.json.bak"))?;
        let old = profile::load(root)?;
        let mut prefs = json!({});
        let mut styles = old["styles"].as_array().cloned().unwrap_or_default();
        let tx = self.db.transaction()?;
        for (id, r) in &plan.after {
            let prior = plan.before.get(id);
            if prior == Some(r) {
                continue;
            }
            let d = &r.data;
            match r.kind.as_str() {
                "glossary_group" => {
                    if let Some(b) =
                        prior.filter(|b| !b.deleted && (r.deleted || b.data["name"] != d["name"]))
                    {
                        tx.execute("DELETE FROM groups WHERE name=?", [field(&b.data, "name")?])?;
                    }
                    if !r.deleted {
                        tx.execute("INSERT INTO groups(name,enabled) VALUES(?,?) ON CONFLICT(name) DO UPDATE SET enabled=excluded.enabled",params![field(d,"name")?,d["enabled"]==true])?;
                    }
                }
                "glossary_term" => {
                    if let Some(b) = prior.filter(|b| !b.deleted) {
                        tx.execute(
                            "DELETE FROM terms WHERE term=? AND group_name=?",
                            params![field(&b.data, "term")?, field(&b.data, "group")?],
                        )?;
                    }
                    if !r.deleted {
                        tx.execute(
                            "INSERT INTO terms(term,translation,group_name) VALUES(?,?,?)",
                            params![
                                field(d, "term")?,
                                field(d, "translation")?,
                                field(d, "group")?
                            ],
                        )?;
                    }
                }
                "style" => {
                    styles.retain(|v| v["id"] != r.key);
                    if !r.deleted {
                        styles.push(json!({"name":d["name"],"id":r.key,"text":d["text"]}))
                    }
                    prefs["styles"] = json!(styles);
                }
                "pref" => prefs[&r.key] = d["value"].clone(),
                _ => unreachable!(),
            }
        }
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM terms t WHERE NOT EXISTS(SELECT 1 FROM groups g WHERE g.name=t.group_name))",[],|r|r.get::<_,bool>(0))?{return Err("分组删除与术语修改冲突，请先处理对应分组".into())}
        tx.execute(
            "INSERT OR REPLACE INTO glossary.native_sync VALUES(1,?)",
            [&plan.upload],
        )?;
        let undo: Value = prefs
            .as_object()
            .unwrap()
            .keys()
            .map(|k| (k.clone(), old[k].clone()))
            .collect::<serde_json::Map<_, _>>()
            .into();
        profile::save(root, &prefs)?;
        if let Err(e) = tx.commit() {
            profile::save(root, &undo)?;
            return Err(e.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Edit;
    const EMPTY: &[u8] = br#"{"version":1,"records":[]}"#;
    #[test]
    fn two_devices_repeat_delete_restore() -> Result<()> {
        let a = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
        let b = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
        let (pa, pb) = (a.path(), b.path());
        let mut one = Store::open(Some(pa))?;
        let mut two = Store::open(Some(pb))?;
        profile::save(
            pa,
            &json!({"instruction":"plain","native_dpapi":[19],"fallback_api_key":"private","styles":[{"id":"a","name":"A","text":"x"}]}),
        )?;
        one.edit(Edit::Save {
            name: "默认".into(),
            entries: vec![("Sun".into(), "太阳".into())],
            plural: false,
            past: false,
        })?;
        let initial = one.plan_sync(pa, EMPTY, false)?;
        let text = std::str::from_utf8(&initial.upload)?;
        assert!(!text.contains("private") && !text.contains("native_dpapi"));
        let download = two.plan_sync(pb, &initial.upload, false)?;
        two.apply_sync(pb, &download)?;
        assert_eq!(profile::load(pb)?["styles"][0]["id"], "a");
        assert_eq!(two.snapshot()?["terms"][0][2], "太阳");
        let repeat = two.plan_sync(pb, &download.upload, false)?;
        assert_eq!(repeat.changed, 0);
        assert!(!repeat.needs_upload);
        two.edit(Edit::Delete {
            name: "默认".into(),
            term: "Sun".into(),
        })?;
        let deletion = two.plan_sync(pb, &download.upload, false)?;
        assert!(deletion.needs_upload);
        let remote = one.plan_sync(pa, &deletion.upload, false)?;
        assert!(remote.report.contains("Conflicts 1"));
        one.apply_sync(pa, &remote)?;
        assert_eq!(one.snapshot()?["terms"], json!([]));
        let backup = std::fs::read(pa.join("sync.json.bak"))?;
        let restore = one.plan_sync(pa, &backup, true)?;
        one.apply_sync(pa, &restore)?;
        assert_eq!(one.snapshot()?["terms"][0][1], "Sun");
        assert_eq!(profile::load(pa)?["fallback_api_key"], "private");
        Ok(())
    }
    #[test]
    fn reject_unknown_and_stale() -> Result<()> {
        let d = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
        let mut store = Store::open(Some(d.path()))?;
        let mut data = json!({"version":1,"records":[{"kind":"pref","key":"theme","updated_at":42,"uuid":"x","deleted":false,"data":{"key":"native_startup","value":true}}]});
        assert!(
            store
                .plan_sync(d.path(), &serde_json::to_vec(&data)?, false)
                .is_err()
        );
        data["records"][0]["data"] = json!({"key":"theme","value":"dark"});
        let plan = store.plan_sync(d.path(), &serde_json::to_vec(&data)?, false)?;
        profile::save(d.path(), &json!({"theme":"light"}))?;
        assert!(store.apply_sync(d.path(), &plan).is_err());
        assert_eq!(profile::load(d.path())?["theme"], "light");
        Ok(())
    }
}
