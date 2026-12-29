use crate::prompt::Request;
use rusqlite::{Connection, OptionalExtension, Result, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

pub struct Store {
    pub(crate) db: Connection,
    hits: u64,
    lookups: u64,
    persistent: bool,
}
pub(crate) fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

pub fn cache_key(req: &Request, base: &str, terms: &[String]) -> String {
    let digest = if req.image.is_empty() {
        String::new()
    } else {
        image_digest(&req.image)
    };
    key_with_digest(req, base, terms, &digest)
}

pub(crate) fn image_digest(image: &str) -> String {
    format!("{:x}", Sha256::digest(image.as_bytes()))
}

// Preserve Python's text key format, including spaces after commas.
pub(crate) fn key_with_digest(req: &Request, base: &str, terms: &[String], digest: &str) -> String {
    let model = if req.custom {
        format!("openai_compat:{base}:{}", req.model)
    } else {
        req.model.clone()
    };
    let quoted = |s: &String| json!(s).to_string();
    let text = req.text.trim().replace("\r\n", "\n");
    let fields = [&text, &req.source, &req.target, &model, &req.instruction]
        .into_iter()
        .map(quoted)
        .collect::<Vec<_>>()
        .join(", ");
    let list = terms.iter().map(quoted).collect::<Vec<_>>().join(", ");
    let mut input = format!("[{fields}, [{list}]]");
    if !digest.is_empty() {
        input.push_str("\nimage:");
        input.push_str(digest);
    }
    if req.temperature != 0.0 || req.max_tokens.is_some() {
        input.push_str(&json!([req.temperature, req.max_tokens]).to_string());
    }
    format!("{:x}", Sha256::digest(input))
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Edit {
    Create {
        name: String,
    },
    Rename {
        name: String,
        new: String,
    },
    Enable {
        name: String,
        enabled: bool,
    },
    Remove {
        name: String,
    },
    Save {
        name: String,
        entries: Vec<(String, String)>,
        plural: bool,
        past: bool,
    },
    Delete {
        name: String,
        term: String,
    },
    Clear {
        name: String,
    },
    ClearCache,
}

pub fn forms(term: &str) -> Option<(String, String)> {
    if term.len() < 2
        || !term.bytes().all(|b| b.is_ascii_alphabetic())
        || term == term.to_uppercase()
    {
        return None;
    }
    let w = term.to_lowercase();
    let vowel = |b: u8| b"aeiou".contains(&b);
    let bytes = w.as_bytes();
    let prev = bytes[w.len() - 2];
    if w.ends_with('y') && !vowel(prev) {
        let stem = &term[..term.len() - 1];
        return Some((format!("{stem}ies"), format!("{stem}ied")));
    }
    let suffix = if ["s", "x", "z", "ch", "sh"].iter().any(|s| w.ends_with(s)) {
        "es"
    } else {
        "s"
    };
    let past = if w.ends_with('e') {
        format!("{term}d")
    } else if vowel(prev)
        && b"bdgmnprt".contains(bytes.last().unwrap())
        && !w.bytes().take(w.len() - 2).any(vowel)
    {
        format!("{term}{}ed", &term[term.len() - 1..])
    } else {
        format!("{term}ed")
    };
    Some((format!("{term}{suffix}"), past))
}

fn matches(text: &str, term: &str) -> bool {
    let word = |b: &u8| *b == b'_' || b.is_ascii_alphanumeric();
    let needle = term.to_lowercase();
    if !term.is_ascii() {
        return text.contains(&needle);
    }
    text.match_indices(&needle).any(|(i, _)| {
        let bytes = text.as_bytes();
        !bytes[..i].last().is_some_and(word) && !bytes.get(i + needle.len()).is_some_and(word)
    })
}

impl Store {
    pub fn open(dir: Option<&Path>) -> Result<Self> {
        let db = match dir {
            Some(path) => Connection::open(path.join("translation_cache.db"))?,
            None => Connection::open_in_memory()?,
        };
        db.execute(
            "ATTACH ? AS glossary",
            [
                dir.map(|p| p.join("glossary.db").to_string_lossy().into_owned())
                    .unwrap_or(":memory:".into()),
            ],
        )?;
        for (schema, file) in [
            ("hist", "history.db"),
            ("jobs", "jobs.db"),
            ("proxy", "proxy_cache.db"),
        ] {
            let name = dir
                .map(|p| p.join(file).to_string_lossy().into_owned())
                .unwrap_or(":memory:".into());
            db.execute(&format!("ATTACH ? AS {schema}"), [name])?;
        }
        let mut upgrades = Vec::new();
        for (schema, version) in [
            ("main", 1),
            ("hist", 1),
            ("jobs", 1),
            ("proxy", 1),
            ("glossary", 2),
        ] {
            let old: i64 =
                db.query_row(&format!("PRAGMA {schema}.user_version"), [], |r| r.get(0))?;
            if old > version {
                return Err(rusqlite::Error::InvalidQuery);
            }
            if old < version {
                upgrades.push((schema, version));
            }
            if let Some(root) = dir.filter(|_| old < version) {
                let existing: bool = db.query_row(
                    &format!(
                        "SELECT EXISTS(SELECT 1 FROM {schema}.sqlite_master WHERE type='table')"
                    ),
                    [],
                    |r| r.get(0),
                )?;
                if existing {
                    let backup = root.join(format!("{schema}-v{old}-{}.bak", now()));
                    db.backup(schema, backup, None)?;
                }
            }
        }
        let tx = db.unchecked_transaction()?;
        let v1:bool=db.query_row("SELECT count(*)>0 AND sum(name='group_name')=0 FROM pragma_table_info('terms','glossary')",[],|r|r.get(0))?;
        if v1 {
            db.execute_batch("ALTER TABLE glossary.terms RENAME TO terms_legacy;")?;
        }
        db.execute_batch("CREATE TABLE IF NOT EXISTS translation_cache(cache_key TEXT PRIMARY KEY,result_text TEXT NOT NULL,engine_used TEXT NOT NULL DEFAULT '',model_used TEXT NOT NULL DEFAULT '',updated_at REAL NOT NULL);
 CREATE INDEX IF NOT EXISTS idx_translation_cache_used ON translation_cache(updated_at);
 CREATE TABLE IF NOT EXISTS glossary.groups(name TEXT PRIMARY KEY COLLATE NOCASE,enabled INTEGER NOT NULL DEFAULT 1,sort INTEGER NOT NULL DEFAULT 0);
 CREATE TABLE IF NOT EXISTS glossary.terms(term TEXT NOT NULL COLLATE NOCASE,translation TEXT NOT NULL DEFAULT '',group_name TEXT NOT NULL DEFAULT '默认',created_at TEXT NOT NULL DEFAULT '',PRIMARY KEY(term,group_name));
 CREATE INDEX IF NOT EXISTS glossary.idx_terms_group ON terms(group_name);
 INSERT INTO groups(name) SELECT '默认' WHERE NOT EXISTS (SELECT 1 FROM groups);")?;
        if v1 {
            db.execute_batch("INSERT INTO glossary.terms(term,translation,created_at) SELECT term,translation,created_at FROM glossary.terms_legacy;DROP TABLE glossary.terms_legacy;")?;
        }
        db.execute_batch(include_str!("schema.sql"))?;
        if !db
            .prepare("SELECT * FROM history")?
            .column_names()
            .contains(&"source_process")
        {
            db.execute(
                "ALTER TABLE history ADD COLUMN source_process TEXT NOT NULL DEFAULT ''",
                [],
            )?;
        }
        for (schema, version) in upgrades {
            db.execute_batch(&format!("PRAGMA {schema}.user_version={version}"))?;
        }
        tx.commit()?;
        let _ =
            db.execute_batch("PRAGMA cache_size=-1024; PRAGMA mmap_size=0; PRAGMA shrink_memory;");
        Ok(Self {
            db,
            hits: 0,
            lookups: 0,
            persistent: dir.is_some(),
        })
    }

    pub fn shrink_memory(&self) {
        let _ = self.db.execute_batch("PRAGMA shrink_memory;");
    }

    pub fn lookup(&mut self, key: &str, days: u32) -> Result<Option<(String, String)>> {
        self.lookups += 1;
        let hit=self.db.query_row("SELECT result_text,model_used FROM translation_cache WHERE cache_key=? AND updated_at>=? AND trim(result_text)<>''",params![key,if days==0{0.}else{now()-days as f64*86400.}],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        if hit.is_some() {
            self.db.execute(
                "UPDATE translation_cache SET updated_at=? WHERE cache_key=?",
                params![now(), key],
            )?;
            self.hits += 1
        }
        Ok(hit)
    }
    pub fn put(&mut self, key: &str, req: &Request, model: &str, text: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO translation_cache VALUES(?,?,?,?,?)",
            params![
                key,
                text,
                if req.custom {
                    "openai_compat"
                } else {
                    "index_translate"
                },
                model,
                now()
            ],
        )?;
        if req.days > 0 {
            tx.execute(
                "DELETE FROM translation_cache WHERE updated_at<?",
                [now() - req.days as f64 * 86400.],
            )?;
        }
        tx.execute("DELETE FROM translation_cache WHERE cache_key IN (SELECT cache_key FROM translation_cache ORDER BY updated_at DESC LIMIT -1 OFFSET ?)",[req.capacity])?;
        tx.commit()
    }
    pub fn resolve(&self, req: &Request) -> Result<Vec<String>> {
        if req.group.is_empty() {
            return Ok(vec![]);
        }
        let mut stmt=self.db.prepare("SELECT term, translation FROM terms JOIN groups ON group_name=groups.name WHERE enabled=1 AND (?1='*' OR group_name=?1) AND translation<>'' ORDER BY term COLLATE NOCASE,groups.sort")?;
        let text = req.text.trim().to_lowercase();
        let mut pairs = stmt
            .query_map([&req.group], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>>>()?;
        if !text.is_empty() {
            pairs.retain(|(k, _)| matches(&text, k));
            pairs.sort_by_cached_key(|(k, _)| (std::cmp::Reverse(k.chars().count()), k.clone()));
            pairs.truncate(40);
        }
        Ok(pairs.into_iter().map(|(k, v)| format!("{k}→{v}")).collect())
    }
    pub fn snapshot(&self) -> Result<Value> {
        let mut stmt = self
            .db
            .prepare("SELECT name,enabled FROM groups ORDER BY sort,name")?;
        let groups = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
            })?
            .collect::<Result<Vec<_>>>()?;
        let mut stmt = self.db.prepare(
            "SELECT group_name,term,translation FROM terms ORDER BY term COLLATE NOCASE",
        )?;
        let terms = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>>>()?;
        let entries: i64 =
            self.db
                .query_row("SELECT COUNT(*) FROM translation_cache", [], |r| r.get(0))?;
        Ok(
            json!({"groups":groups,"terms":terms,"entries":entries,"hits":self.hits,"lookups":self.lookups,"persistent":self.persistent}),
        )
    }
    pub fn edit(&mut self, edit: Edit) -> Result<()> {
        let tx = self.db.transaction()?;
        match edit {
            Edit::Create { name } => {
                tx.execute(
                    "INSERT INTO groups(name,sort) VALUES(?,(SELECT MAX(sort)+1 FROM groups))",
                    [name],
                )?;
            }
            Edit::Enable { name, enabled } => {
                tx.execute(
                    "UPDATE groups SET enabled=? WHERE name=?",
                    params![enabled, name],
                )?;
            }
            Edit::Rename { name, new } => {
                tx.execute("UPDATE groups SET name=? WHERE name=?", [&new, &name])?;
                tx.execute(
                    "UPDATE terms SET group_name=? WHERE group_name=?",
                    [new, name],
                )?;
            }
            Edit::Remove { name } => {
                tx.execute("DELETE FROM terms WHERE group_name=?", [&name])?;
                tx.execute("DELETE FROM groups WHERE name=?", [name])?;
                tx.execute("INSERT INTO groups(name) SELECT '默认' WHERE NOT EXISTS (SELECT 1 FROM groups)",[])?;
            }
            Edit::Delete { name, term } => {
                tx.execute(
                    "DELETE FROM terms WHERE group_name=? AND term=?",
                    [name, term],
                )?;
            }
            Edit::Clear { name } => {
                tx.execute("DELETE FROM terms WHERE group_name=?", [name])?;
            }
            Edit::ClearCache => {
                tx.execute("DELETE FROM translation_cache", [])?;
            }
            Edit::Save {
                name,
                entries,
                plural,
                past,
            } => {
                tx.query_row("SELECT name FROM groups WHERE name=?", [&name], |_| Ok(()))?;
                for (k, v) in entries {
                    let k = k.trim();
                    let v = v.trim();
                    if k.is_empty() {
                        continue;
                    }
                    tx.execute("INSERT INTO terms(term,translation,group_name,created_at) VALUES(?,?,?,datetime('now','localtime')) ON CONFLICT(term,group_name) DO UPDATE SET translation=excluded.translation",params![k,v,name])?;
                    if (plural || past)
                        && !v.is_empty()
                        && let Some((a, b)) = forms(k)
                    {
                        for (add, form) in [(plural, a), (past, b)] {
                            if add {
                                tx.execute("INSERT OR IGNORE INTO terms(term,translation,group_name) VALUES(?,?,?)",params![form,v,name])?;
                            }
                        }
                    }
                }
            }
        }
        tx.commit()
    }
}
