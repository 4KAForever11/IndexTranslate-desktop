//! Profile discovery and safe settings updates shared by the native services.
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Use the portable override first, then the existing 2.x profile location.
pub fn directory(portable: Option<PathBuf>, local: Option<PathBuf>) -> PathBuf {
    portable
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| {
            local
                .unwrap_or_else(std::env::temp_dir)
                .join("IndexTranslate")
        })
}

/// Load settings without discarding unknown legacy fields.
pub fn load(root: &Path) -> io::Result<Value> {
    match fs::read(root.join("settings.json")) {
        Ok(data) => {
            let obj: Value = serde_json::from_slice(&data)?;
            if !obj.is_object() {
                return Err(io::Error::other("settings.json 格式无效"));
            }
            Ok(obj)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(e),
    }
}

/// Merge changes into the latest JSON document, then atomically replace it.
pub fn save(root: &Path, changes: &Value) -> io::Result<()> {
    let mut settings = load(root)?;
    for (k, v) in changes
        .as_object()
        .ok_or_else(|| io::Error::other("无效配置"))?
    {
        settings[k] = v.clone();
    }
    let file = tempfile::NamedTempFile::new_in(root)?;
    serde_json::to_writer_pretty(file.as_file(), &settings)?;
    file.as_file().sync_all()?;
    file.persist(root.join("settings.json"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use rusqlite::Connection;

    #[test]
    #[ignore = "requires INDEX_TRANSLATE_TEST_PROFILE pointing to a 2.x data directory"]
    fn migrate_profile_copy() -> Result<(), Box<dyn std::error::Error>> {
        let source = PathBuf::from(
            std::env::var_os("INDEX_TRANSLATE_TEST_PROFILE").ok_or("missing profile path")?,
        );
        let tmp = tempfile::tempdir()?;
        let mut expected = Vec::new();
        for (file, tables) in [
            ("translation_cache.db", &["translation_cache"][..]),
            ("glossary.db", &["terms"]),
            ("history.db", &["history"]),
            ("jobs.db", &["batch_jobs", "batch_units"]),
            ("proxy_cache.db", &["responses"]),
        ] {
            // Test an offline profile without opening SQLite sidecars in the original directory.
            let copy = tmp.path().join(file);
            fs::copy(source.join(file), &copy)?;
            let wal = format!("{file}-wal");
            if source.join(&wal).try_exists()? {
                fs::copy(source.join(&wal), tmp.path().join(wal))?;
            }
            let snapshot = Connection::open(&copy)?;
            let check: String = snapshot.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
            assert_eq!(check, "ok", "{file}");
            for table in tables {
                let query = format!("SELECT COUNT(*) FROM {table}");
                let count: i64 = snapshot.query_row(&query, [], |row| row.get(0))?;
                expected.push((query, count));
            }
        }
        for _ in 0..2 {
            let db = Store::open(Some(tmp.path()))?;
            db.snapshot()?;
            for (query, count) in &expected {
                let actual: i64 = db.db.query_row(query, [], |row| row.get(0))?;
                assert_eq!(actual, *count, "{query}");
            }
        }
        Ok(())
    }

    #[test]
    fn portable_and_legacy_config() {
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let root = dir.path();
        assert_eq!(
            directory(None, Some(root.into())),
            root.join("IndexTranslate")
        );
        assert_eq!(directory(Some(root.into()), None), root);
        save(root, &json!({"old":"keep","stream":false})).unwrap();
        save(root, &json!({"stream":true})).unwrap();
        assert_eq!(load(root).unwrap(), json!({"old":"keep","stream":true}));
    }
    #[test]
    fn migrate_old_database_and_restore_after_failure() {
        for broken in [false, true] {
            let tmp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
            let dir = tmp.path();
            let path = dir.join("glossary.db");
            let old = Connection::open(&path).unwrap();
            old.execute_batch(
                "CREATE TABLE terms(term TEXT PRIMARY KEY,translation TEXT,created_at TEXT);
            INSERT INTO terms VALUES('hello','你好','2020'); PRAGMA user_version=1;",
            )
            .unwrap();
            drop(old);
            if broken {
                Connection::open(dir.join("history.db"))
                    .unwrap()
                    .execute_batch("CREATE TABLE history(bad INTEGER)")
                    .unwrap();
            }
            let db = Store::open(Some(dir));
            assert_eq!(broken, db.is_err());
            drop(db);
            let current = Connection::open(&path).unwrap();
            assert_eq!(
                current
                    .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                    .unwrap(),
                if broken { 1 } else { 2 }
            );
            let backup = fs::read_dir(dir)
                .unwrap()
                .flatten()
                .find(|p| p.file_name().to_string_lossy().starts_with("glossary-v1"))
                .unwrap();
            for conn in [current, Connection::open(backup.path()).unwrap()] {
                assert_eq!(
                    conn.query_row(
                        "SELECT translation FROM terms WHERE term='hello'",
                        [],
                        |r| r.get::<_, String>(0)
                    )
                    .unwrap(),
                    "你好"
                );
            }
        }
    }
}
