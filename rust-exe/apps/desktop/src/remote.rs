use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::Path,
    time::Duration,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const RAW: &str = "https://raw.githubusercontent.com/4KAForever11/IndexTranslate-desktop/main/extensions/catalog.json";
const BASE: &str = "https://github.com/4KAForever11/IndexTranslate-desktop/releases/download";

fn validate(data: Value) -> Result<Vec<Value>> {
    if data["version"] != 1 || data["app"] != "IndexTranslate desktop" {
        return Err("目录格式错误".into());
    }
    let tag = data["tag"].as_str().ok_or("缺少版本")?;
    semver::Version::parse(tag.strip_prefix('v').ok_or("标签错误")?)?;
    let rows = data["extensions"].as_array().ok_or("目录为空")?;
    for r in rows {
        let id = super::value(&r["id"]);
        let version = semver::Version::parse(super::value(&r["version"]))?;
        let hash = super::value(&r["sha256"]);
        if !id.starts_with("ext-")
            || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            || r["url"] != format!("{BASE}/{tag}/{id}-{version}.zip")
            || hash.len() != 64
            || !hash.bytes().all(|c| c.is_ascii_hexdigit())
            || !(1..=250_000_000).contains(&r["size"].as_u64().unwrap_or_default())
        {
            return Err("目录包含无效的包信息".into());
        }
    }
    Ok(rows.clone())
}

pub fn fetch() -> Result<Vec<Value>> {
    let client = reqwest::blocking::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(20))
        .build()?;
    let body = client.get(RAW).send()?.error_for_status()?.take(524288);
    validate(serde_json::from_reader(body)?)
}

pub fn download(root: &Path, entry: &Value) -> Result<String> {
    let client = reqwest::blocking::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(300))
        .build()?;
    let size = entry["size"].as_u64().ok_or("无效大小")?;
    let mut reader = client
        .get(super::value(&entry["url"]))
        .send()?
        .error_for_status()?
        .take(size + 1);
    let mut file = tempfile::NamedTempFile::new_in(root)?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        file.write_all(&buffer[..n])?;
        hash.update(&buffer[..n]);
    }
    if file.as_file().metadata()?.len() != size
        || !format!("{:x}", hash.finalize()).eq_ignore_ascii_case(super::value(&entry["sha256"]))
    {
        return Err("扩展大小或 SHA-256 校验失败".into());
    }
    Ok(super::extensions::install_checked(
        root,
        file.path(),
        Some(entry),
    )?)
}

#[test]
fn official_catalog() {
    let mut v: Value =
        serde_json::from_str(include_str!("../../../../extensions/catalog.json")).unwrap();
    assert!(!validate(v.clone()).unwrap().is_empty());
    v["extensions"][0]["url"] = "https://example.org/other.zip".into();
    assert!(validate(v).is_err());
}
#[test]
#[ignore = "live catalog"]
fn live_catalog() {
    let rows = fetch().unwrap();
    let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    for item in &rows {
        println!("Installed {}", download(dir.path(), item).unwrap());
    }
    let list = super::extensions::list(dir.path(), &[]);
    for id in ["ext-pdf-bilingual", "ext-live-asr", "ext-ocr-overlay"] {
        assert!(
            list.iter()
                .any(|e| e["origin"] == "native" && e["id"] == id && e["enabled"] == true)
        );
    }
}
