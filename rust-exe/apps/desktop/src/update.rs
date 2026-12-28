use reqwest::blocking::Client;
use semver::Version;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{Read, Write},
    path::Path,
    process::Command,
    thread::sleep,
    time::Duration,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const BUILD: u64 = 0;
const GH: &str = "https://github.com/4KAForever11/IndexTranslate-desktop/releases/download";
const SOURCE: &str = "https://raw.githubusercontent.com/4KAForever11/IndexTranslate-desktop/rust-rewrite/updates/native.json";
#[derive(Clone, Debug)]
pub struct Release {
    pub title: String,
    url: String,
    size: u64,
    hash: String,
}
fn parse(v: &Value, base: &str) -> Result<Option<Release>> {
    if v["app"] != "IndexTranslate-native" {
        return Err("清单应用不匹配".into());
    }
    let version = Version::parse(v["version"].as_str().ok_or("缺少版本")?)?;
    let build = v["build_id"].as_u64().unwrap_or(0);
    let cmp = version.cmp_precedence(&Version::parse(VERSION)?);
    if !version.pre.is_empty() || cmp.is_lt() || (cmp.is_eq() && !build.cmp(&BUILD).is_gt()) {
        return Ok(None);
    }
    let name = format!("IndexTranslate-native-{version}-win64.exe");
    let url = format!("{base}/rust-v{version}/{name}");
    let a = v["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|a| a["name"] == name && a["url"] == url))
        .ok_or("缺少原生版 EXE")?;
    let hash = a["sha256"]
        .as_str()
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or("缺少 SHA-256")?
        .to_lowercase();
    let size = a["size"]
        .as_u64()
        .filter(|s| (1..=200_000_000).contains(s))
        .ok_or("文件大小无效")?;
    Ok(Some(Release {
        title: format!("{version} (build {build})"),
        url,
        size,
        hash,
    }))
}
pub fn check() -> Result<Option<Release>> {
    let client = Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()?;
    let res = client.get(SOURCE).send()?.error_for_status()?;
    parse(&serde_json::from_reader(res.take(512 * 1024))?, GH)
}
fn copy_verified(mut r: impl Read, mut out: impl Write, size: u64, hash: &str) -> Result<()> {
    let mut digest = Sha256::new();
    let mut buf = [0; 65536];
    let mut count = 0;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        if count > size {
            return Err("下载超过清单大小".into());
        }
        digest.update(&buf[..n]);
        out.write_all(&buf[..n])?;
    }
    if count != size || format!("{:x}", digest.finalize()) != hash {
        return Err("大小或 SHA-256 校验失败".into());
    }
    Ok(())
}
fn valid_name(name: &str) -> bool {
    name == "index-native.exe"
        || name
            .strip_prefix("IndexTranslate-native-")
            .and_then(|n| n.strip_suffix("-win64.exe"))
            .is_some_and(|v| Version::parse(v).is_ok())
}
pub fn install(release: &Release) -> Result<()> {
    let exe = env::current_exe()?;
    let name = exe.file_name().and_then(|s| s.to_str()).unwrap_or_default();
    if !valid_name(name) {
        return Err("请将程序名恢复为 index-native.exe".into());
    }
    let dir = tempfile::Builder::new()
        .prefix(".index-update-")
        .tempdir_in(exe.parent().unwrap())?;
    let client = Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(180))
        .build()?;
    let mut urls = vec![release.url.clone()];
    if release.url.starts_with(GH) {
        urls.push(format!("https://gh-proxy.gdpicp.top/{}", release.url))
    }
    let mut failure = None;
    for url in urls {
        let download = || -> Result<()> {
            let mut f = fs::File::create(dir.path().join("payload"))?;
            copy_verified(
                client.get(url).send()?.error_for_status()?,
                &mut f,
                release.size,
                &release.hash,
            )?;
            f.sync_all()?;
            Ok(())
        };
        failure = download().err();
        if failure.is_none() {
            break;
        }
    }
    if let Some(e) = failure {
        return Err(e);
    }
    let helper = dir.path().join("updater.exe");
    fs::copy(&exe, &helper)?;
    Command::new(helper)
        .arg("--apply-native")
        .arg(&release.hash)
        .arg(release.size.to_string())
        .arg(name)
        .spawn()?;
    let _ = dir.keep();
    Ok(())
}
fn swap(
    dir: &Path,
    name: &str,
    hash: &str,
    size: u64,
    start: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    if !valid_name(name) {
        return Err("更新目标无效".into());
    }
    let dest = dir.parent().unwrap().join(name);
    let backup = dir.join("previous.exe");
    let mut next = tempfile::NamedTempFile::new_in(dir)?;
    copy_verified(fs::File::open(dir.join("payload"))?, &mut next, size, hash)?;
    next.as_file().sync_all()?;
    fs::copy(&dest, &backup)?;
    let mut tmp = next.into_temp_path();
    for i in 0..150 {
        match tmp.persist(&dest) {
            Ok(()) => break,
            Err(e) if i < 149 => {
                tmp = e.path;
                sleep(Duration::from_millis(100))
            }
            Err(e) => return Err(e.into()),
        }
    }
    if let Err(e) = start(&dest) {
        fs::rename(&backup, &dest)?;
        return Err(e);
    }
    Ok(())
}
pub fn helper() -> Result<()> {
    let exe = env::current_exe()?;
    let dir = exe.parent().unwrap();
    if exe.file_name().unwrap() != "updater.exe"
        || !dir
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(".index-update-")
    {
        return Err("更新路径无效".into());
    }
    let hash = env::args().nth(2).ok_or("missing hash")?;
    let size = env::args().nth(3).ok_or("missing size")?.parse()?;
    let ready = dir.join("ready");
    let name = env::args()
        .nth(4)
        .unwrap_or_else(|| "index-native.exe".into());
    if !valid_name(&name) {
        return Err("更新目标无效".into());
    }
    let result = swap(dir, &name, &hash, size, |dest| {
        let mut child = Command::new(dest)
            .env("INDEX_NATIVE_READY", &ready)
            .spawn()?;
        for _ in 0..200 {
            sleep(Duration::from_millis(100));
            if child.try_wait()?.is_some() {
                return Err("新版启动失败".into());
            }
            if ready.exists() {
                return Ok(());
            }
        }
        let _ = child.kill();
        child.wait()?;
        Err("新版启动超时".into())
    });
    if let Err(e) = result {
        let _ = fs::write(dir.join("error.txt"), e.to_string());
        Command::new(dir.parent().unwrap().join(name))
            .arg("--update-failed")
            .spawn()?;
    } else {
        // The replacement has signalled readiness. Keep rollback files on failure only.
        for file in ["payload", "previous.exe"] {
            let _ = fs::remove_file(dir.join(file));
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manifest_policy() {
        assert!(valid_name("IndexTranslate-native-1.0.0-win64.exe"));
        assert!(!valid_name("../index-native.exe"));
        assert!(!valid_name("IndexTranslate-native-../test-win64.exe"));
        let mut v = serde_json::json!({"app":"IndexTranslate-native","version":"0.9.0","assets":[{"size":123,"sha256":"a".repeat(64)}]});
        assert!(parse(&v, GH).unwrap().is_none());
        v["version"] = VERSION.into();
        assert!(parse(&v, GH).unwrap().is_none());
        v["app"] = "IndexTranslate-desktop".into();
        assert!(parse(&v, GH).is_err());
        v["app"] = "IndexTranslate-native".into();
        v["build_id"] = 1.into();
        assert!(parse(&v, GH).is_err());
        let name = format!("IndexTranslate-native-{VERSION}-win64.exe");
        v["assets"][0]["name"] = name.clone().into();
        v["assets"][0]["url"] = format!("{GH}/rust-v{VERSION}/{name}").into();
        assert!(parse(&v, GH).unwrap().is_some());
        v["assets"][0]["sha256"] = "".into();
        assert!(parse(&v, GH).is_err());
    }
    #[test]
    fn integrity_and_rollback() -> Result<()> {
        let root = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
        let dest = root.path().join("index-native.exe");
        let dir = tempfile::tempdir_in(root.path())?;
        fs::write(&dest, "old")?;
        fs::write(dir.path().join("payload"), "new")?;
        let hash = format!("{:x}", Sha256::digest(b"new"));
        assert!(swap(dir.path(), "index-native.exe", "bad", 3, |_| panic!()).is_err());
        assert!(
            swap(dir.path(), "index-native.exe", &hash, 3, |_| Err(
                "failure".into()
            ))
            .is_err()
        );
        assert_eq!(fs::read(&dest)?, b"old");
        swap(dir.path(), "index-native.exe", &hash, 3, |_| Ok(()))?;
        assert_eq!(fs::read(&dest)?, b"new");
        Ok(())
    }
}
