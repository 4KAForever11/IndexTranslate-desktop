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
const GT: &str = "https://gitee.com/Oceanforever11/IndexTranslate-desktop/releases/download";
const SOURCES: [&str; 2] = [
    "https://raw.githubusercontent.com/4KAForever11/IndexTranslate-desktop/main/updates/latest.json",
    "https://gitee.com/Oceanforever11/IndexTranslate-desktop/raw/main/updates/latest-gitee.json",
];
#[derive(Clone, Debug)]
pub struct Release {
    pub title: String,
    url: String,
    size: u64,
    hash: String,
}
fn parse(v: &Value, base: &str) -> Result<Option<Release>> {
    if v["app"] != "IndexTranslate-desktop" {
        return Err("清单应用不匹配".into());
    }
    let version = Version::parse(v["version"].as_str().ok_or("缺少版本")?)?;
    let build = v["build_id"].as_u64().unwrap_or(0);
    let cmp = version.cmp_precedence(&Version::parse(VERSION)?);
    if version.major != 3 || cmp.is_lt() || (cmp.is_eq() && !build.cmp(&BUILD).is_gt()) {
        return Ok(None);
    }
    let name = format!("IndexTranslate-native-{version}-win64.exe");
    let url = format!("{base}/v{version}/{name}");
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
pub fn check_from(source: &str) -> Result<Option<Release>> {
    let client = Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()?;
    let pairs: Vec<(&str, &str)> = match source {
        "github" => vec![(SOURCES[0], GH)],
        "gitee" => vec![(SOURCES[1], GT)],
        _ => vec![(SOURCES[0], GH), (SOURCES[1], GT)],
    };
    let mut errors = vec![];
    for (url, base) in pairs {
        let get = || -> Result<_> {
            let res = client.get(url).send()?.error_for_status()?;
            parse(&serde_json::from_reader(res.take(512 * 1024))?, base)
        };
        match get() {
            Ok(v) => return Ok(v),
            Err(e) => errors.push(e.to_string()),
        }
    }
    Err(format!("检查失败 / Update failed · {}", errors.join(" / ")).into())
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
pub fn install(release: &Release) -> Result<()> {
    let exe = env::current_exe()?;
    if exe.file_name().unwrap() != "index-native.exe" {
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
        .spawn()?;
    let _ = dir.keep();
    Ok(())
}
fn swap(dir: &Path, hash: &str, size: u64, start: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let dest = dir.parent().unwrap().join("index-native.exe");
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
    let result = swap(dir, &hash, size, |dest| {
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
        Command::new(dir.parent().unwrap().join("index-native.exe"))
            .arg("--update-failed")
            .spawn()?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manifest_policy() {
        let mut v = serde_json::json!({"app":"IndexTranslate-desktop","version":"2.7.4","assets":[{"size":123,"sha256":"a".repeat(64)}]});
        assert!(parse(&v, GH).unwrap().is_none());
        v["version"] = VERSION.into();
        v["build_id"] = 1.into();
        assert!(parse(&v, GH).is_err());
        let name = format!("IndexTranslate-native-{VERSION}-win64.exe");
        v["assets"][0]["name"] = name.clone().into();
        v["assets"][0]["url"] = format!("{GH}/v{VERSION}/{name}").into();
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
        assert!(swap(dir.path(), "bad", 3, |_| panic!()).is_err());
        assert!(swap(dir.path(), &hash, 3, |_| Err("failure".into())).is_err());
        assert_eq!(fs::read(&dest)?, b"old");
        swap(dir.path(), &hash, 3, |_| Ok(()))?;
        assert_eq!(fs::read(&dest)?, b"new");
        Ok(())
    }
}
