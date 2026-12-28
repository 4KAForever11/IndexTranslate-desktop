use serde_json::{Value, json};
use std::{
    fs,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use windows::{
    Graphics::Imaging::BitmapDecoder,
    Media::Ocr::OcrEngine,
    Storage::Streams::{DataWriter, InMemoryRandomAccessStream},
};

fn ocr(path: &Path, boxes: bool) -> windows::core::Result<String> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(&fs::read(path)?)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
    let bitmap = decoder.GetSoftwareBitmapAsync()?.join()?;
    let result = OcrEngine::TryCreateFromUserProfileLanguages()?
        .RecognizeAsync(&bitmap)?
        .join()?;
    if boxes {
        let mut rows = Vec::new();
        let (w, h) = (bitmap.PixelWidth()? as f32, bitmap.PixelHeight()? as f32);
        for line in result.Lines()? {
            let (mut x, mut y, mut r, mut b) = (w, h, 0f32, 0f32);
            for word in line.Words()? {
                let a = word.BoundingRect()?;
                x = x.min(a.X);
                y = y.min(a.Y);
                r = r.max(a.X + a.Width);
                b = b.max(a.Y + a.Height);
            }
            if r > x && b > y {
                rows.push((
                    join_cjk(&line.Text()?.to_string()),
                    [x / w, y / h, (r - x) / w, (b - y) / h],
                ));
            }
        }
        return Ok(serde_json::to_string(&rows).unwrap());
    }
    let text = result.Text()?.to_string();
    Ok(join_cjk(&text))
}

pub fn join_cjk(text: &str) -> String {
    let is_han = |c: char| ('一'..='鿿').contains(&c);
    let mut chars = text.chars().peekable();
    let mut result = String::new();
    let mut prev = false;
    while let Some(c) = chars.next() {
        if !(c == ' ' && prev && chars.peek().copied().is_some_and(is_han)) {
            result.push(c)
        }
        prev = is_han(c);
    }
    result
}
#[test]
fn ocr_spaces() {
    assert_eq!(
        join_cjk("Hello Windows 中 文 测 试 2026"),
        "Hello Windows 中文测试 2026"
    )
}
pub fn worker() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() != 6 {
        return Err("invalid worker request".into());
    }
    let path = Path::new(&args[3]);
    let result = match args[2].to_str() {
        Some(kind @ ("pdf" | "layout")) => {
            super::layout::extract(path, kind == "layout").map_err(|e| e.to_string())
        }
        Some(k @ ("ocr" | "overlay")) => ocr(path, k == "overlay").map_err(|e| e.to_string()),
        _ => Err("unsupported worker".into()),
    };
    let reply = match result {
        Ok(text) => json!({"text":text}),
        Err(error) => json!({"error":error}),
    };
    fs::write(
        &args[4],
        serde_json::to_vec(&json!({"version":1,"id":args[5].to_string_lossy(),"result":reply}))?,
    )?;
    Ok(())
}

pub fn read(kind: &str, path: &Path, root: &Path) -> Result<String, String> {
    read_cancel(kind, path, root, None)
}
pub fn read_cancel(
    kind: &str,
    path: &Path,
    root: &Path,
    stop: Option<&tokio_util::sync::CancellationToken>,
) -> Result<String, String> {
    let err = |e: std::io::Error| e.to_string();
    let tmp = tempfile::tempdir_in(root).map_err(err)?;
    let output = tmp.path().join("result.txt");
    let id = tmp.path().file_name().unwrap().to_string_lossy();
    let mut command = if kind == "asr" {
        let dir = root.join("extensions/whisper-1.7.6");
        let exe = dir.join("whisper-cli.exe");
        let model = dir.join("ggml-model.bin");
        if !exe.is_file() || !model.is_file() {
            return Err("缺少 whisper-cli.exe 或 ggml-model.bin".into());
        }
        let mut cmd = Command::new(exe);
        cmd.current_dir(&dir)
            .arg("-m")
            .arg(model)
            .args(["-l", "auto", "-otxt", "-of"])
            .arg(tmp.path().join("result"))
            .arg("-f")
            .arg(path);
        cmd
    } else {
        let mut cmd = Command::new(std::env::current_exe().map_err(err)?);
        cmd.args(["--worker-v1", kind])
            .arg(path)
            .arg(&output)
            .arg(id.as_ref());
        cmd
    };
    let mut process = command
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(err)?;
    let _job = super::platform::supervise(&process).map_err(|e| {
        let _ = process.kill();
        let _ = process.wait();
        e.to_string()
    })?;
    let start = Instant::now();
    loop {
        if let Some(code) = process.try_wait().map_err(err)? {
            if !code.success() {
                return Err(format!("{kind} 进程异常退出 {code}"));
            }
            break;
        }
        if stop.is_some_and(|s| s.is_cancelled()) {
            let _ = process.kill();
            let _ = process.wait();
            return Err("已停止".into());
        }
        if start.elapsed()
            > Duration::from_secs(if matches!(kind, "pdf" | "layout" | "asr") {
                600
            } else {
                90
            })
        {
            let _ = process.kill();
            let _ = process.wait();
            return Err(format!("{kind} 超时"));
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    if fs::metadata(&output).map_err(err)?.len() > 64 * 1024 * 1024 {
        return Err("识别结果过大".into());
    }
    let data = fs::read_to_string(output).map_err(err)?;
    let text = if kind == "asr" {
        data
    } else {
        let v: Value = serde_json::from_str(&data).map_err(|e| e.to_string())?;
        if v["id"] != id.as_ref() || v["version"] != 1 {
            return Err("无效扩展响应".into());
        }
        let r = &v["result"];
        r["text"]
            .as_str()
            .ok_or_else(|| format!("{kind}: {}", r["error"]))?
            .to_string()
    };
    if text.trim().is_empty() {
        return Err("未提取到文字，请检查识别语言或扫描件".into());
    }
    Ok(text)
}
const ZIP_HASH: &str = "0d2eca299c248f965bd0341bcb219db4b433c7f0c0ce2200d4df85765e8156a9";
const MODEL_HASH: &str = "818710568da3ca15689e31a743197b520007872ff9576237bda97bd1b469c3d7";
fn verified(bytes: &[u8], hash: &str) -> std::io::Result<()> {
    use sha2::{Digest, Sha256};
    if format!("{:x}", Sha256::digest(bytes)) != hash {
        return Err(std::io::Error::other("SHA-256 校验失败"));
    }
    Ok(())
}
fn unpack(root: &Path, zip: &[u8], model: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    verified(zip, ZIP_HASH)?;
    verified(model, MODEL_HASH)?;
    let dir = root.join("extensions");
    fs::create_dir_all(&dir)?;
    let stage = tempfile::tempdir_in(&dir)?;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip))?;
    for name in [
        "whisper-cli.exe",
        "whisper.dll",
        "ggml.dll",
        "ggml-cpu.dll",
        "ggml-base.dll",
        "SDL2.dll",
    ] {
        let mut f = archive.by_name(&format!("Release/{name}"))?;
        std::io::copy(&mut f, &mut fs::File::create(stage.path().join(name))?)?;
    }
    fs::write(stage.path().join("ggml-model.bin"), model)?;
    fs::rename(stage.path(), dir.join("whisper-1.7.6"))?;
    Ok(())
}

pub fn install(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use std::io::Read;
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(180))
        .build()?;
    let get = |url: &str| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let mut bytes = Vec::new();
        client
            .get(url)
            .send()?
            .error_for_status()?
            .take(40_000_000)
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let zip = get(
        "https://github.com/ggml-org/whisper.cpp/releases/download/v1.7.6/whisper-bin-x64.zip",
    )?;
    let model = get("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny-q5_1.bin")
        .or_else(|_| {
            get("https://hf-mirror.com/ggerganov/whisper.cpp/resolve/main/ggml-tiny-q5_1.bin")
        })?;
    unpack(root, &zip, &model)
}

fn dir_size(path: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                total = total.saturating_add(dir_size(&p));
            } else if let Ok(meta) = entry.metadata() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

fn format_size(bytes: u64) -> String {
    if bytes == 0 {
        "—".into()
    } else if bytes < 1024 * 1024 {
        format!("{} KB", bytes / 1024)
    } else {
        format!("{:.1} MB", bytes as f64 / 1048576.0)
    }
}

fn legacy_extensions_dir(root: &Path) -> Option<std::path::PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(std::path::PathBuf::from)?;
    let legacy = local.join("IndexTranslate").join("extensions");
    if legacy != root.join("extensions") && legacy.is_dir() {
        Some(legacy)
    } else {
        None
    }
}

fn scan_dir(dir: &Path, origin: &str, disabled: &[String], out: &mut Vec<Value>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut dirs: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    for path in dirs {
        let folder = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        if folder.starts_with('.') {
            continue;
        }
        let manifest_path = path.join("manifest.json");
        let (id, name, version, desc) = if let Ok(raw) = fs::read_to_string(&manifest_path)
            && let Ok(v) = serde_json::from_str::<Value>(&raw)
        {
            (
                v["id"].as_str().unwrap_or(&folder).to_string(),
                v["name"].as_str().unwrap_or(&folder).to_string(),
                v["version"].as_str().unwrap_or("0.0.0").to_string(),
                v["description"].as_str().unwrap_or("").to_string(),
            )
        } else if folder == "whisper-1.7.6" {
            let ready =
                path.join("whisper-cli.exe").is_file() && path.join("ggml-model.bin").is_file();
            (
                "whisper-1.7.6".into(),
                "Whisper ASR 运行时".into(),
                "1.7.6".into(),
                if ready {
                    "离线语音转写与系统音频字幕 (ggml-tiny-q5_1)".into()
                } else {
                    "文件不完整，请重新安装".into()
                },
            )
        } else {
            (
                folder.clone(),
                folder.clone(),
                "—".into(),
                "未包含 manifest.json 的扩展目录".into(),
            )
        };
        let enabled = !disabled.iter().any(|d| d == &id);
        let size = dir_size(&path);
        out.push(json!({
            "id": id,
            "name": name,
            "version": version,
            "description": desc,
            "size": format_size(size),
            "enabled": enabled,
            "origin": origin,
            "path": path.display().to_string(),
        }));
    }
}

/// List managed extensions in `<root>/extensions` and any legacy 2.x extensions.
pub fn list(root: &Path, disabled: &[String]) -> Vec<Value> {
    let mut items = Vec::new();
    scan_dir(&root.join("extensions"), "native", disabled, &mut items);
    if let Some(legacy) = legacy_extensions_dir(root) {
        scan_dir(&legacy, "legacy", disabled, &mut items);
    }
    items
}

fn safe_rel_path(name: &str) -> Result<std::path::PathBuf, String> {
    let p = Path::new(name);
    if p.is_absolute()
        || name.contains("..")
        || name.starts_with('/')
        || name.starts_with('\\')
        || name.contains(':')
    {
        return Err(format!("压缩包包含不安全路径: {name}"));
    }
    Ok(p.to_path_buf())
}

/// Install a local `.zip` extension package containing `manifest.json` with path-traversal protection.
pub fn install_zip(root: &Path, zip_path: &Path) -> Result<String, String> {
    install_checked(root, zip_path, None)
}
pub fn install_checked(
    root: &Path,
    zip_path: &Path,
    expected: Option<&Value>,
) -> Result<String, String> {
    let meta = fs::metadata(zip_path).map_err(|e| e.to_string())?;
    if meta.len() > 250 * 1024 * 1024 {
        return Err("扩展包超过 250 MB".into());
    }
    let file = fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("无效 ZIP: {e}"))?;
    let ext_root = root.join("extensions");
    fs::create_dir_all(&ext_root).map_err(|e| e.to_string())?;
    let stage = tempfile::tempdir_in(&ext_root).map_err(|e| e.to_string())?;
    let mut total_unpacked = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let rel = safe_rel_path(entry.name())?;
        let out = stage.path().join(&rel);
        if entry.is_dir() {
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = out.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            total_unpacked = total_unpacked.saturating_add(entry.size());
            if total_unpacked > 512 * 1024 * 1024 {
                return Err("解压体积超过 512 MB 限制".into());
            }
            let mut dest = fs::File::create(&out).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut dest).map_err(|e| e.to_string())?;
        }
    }
    // Support either root manifest.json or single top-level folder containing manifest.json
    let content_dir = if stage.path().join("manifest.json").is_file() {
        stage.path().to_path_buf()
    } else {
        let subdirs: Vec<_> = fs::read_dir(stage.path())
            .map_err(|e| e.to_string())?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        if subdirs.len() == 1 && subdirs[0].join("manifest.json").is_file() {
            subdirs[0].clone()
        } else {
            return Err("扩展包缺少 manifest.json".into());
        }
    };
    let manifest: Value = serde_json::from_str(
        &fs::read_to_string(content_dir.join("manifest.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("manifest.json 解析失败: {e}"))?;
    let id = manifest["id"]
        .as_str()
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && !s.starts_with('.')
                && !s.ends_with('.')
                && !s.contains("..")
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
        .ok_or("manifest.json 缺少合法的 id")?;
    let name = manifest["name"].as_str().unwrap_or(id).to_string();
    if let Some(e) = expected
        && (e["id"] != id || e["version"] != manifest["version"])
    {
        return Err("扩展身份或版本与目录不一致".into());
    }
    let target = ext_root.join(id);
    let backup = tempfile::tempdir_in(&ext_root).map_err(|e| e.to_string())?;
    let old = backup.path().join("previous");
    if target.exists() {
        fs::rename(&target, &old).map_err(|e| e.to_string())?;
    }
    if let Err(e) = fs::rename(&content_dir, &target) {
        if old.exists() && fs::rename(&old, &target).is_err() {
            return Err(format!("安装失败，备份位于 {}", backup.keep().display()));
        }
        return Err(e.to_string());
    }
    Ok(name)
}

pub fn uninstall(root: &Path, id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.starts_with('.')
        || id.ends_with('.')
        || id.contains("..")
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err("无效扩展 ID".into());
    }
    let target = root.join("extensions").join(id);
    if !target.exists() {
        return Err("仅支持卸载当前原生扩展目录中的扩展".into());
    }
    fs::remove_dir_all(&target).map_err(|e| e.to_string())
}

/// Probe local extension directory, Windows OCR, Whisper runtime, and mirror reachability.
pub fn preflight(root: &Path) -> String {
    let mut lines = Vec::new();
    let ext_dir = root.join("extensions");
    match fs::create_dir_all(&ext_dir).and_then(|_| tempfile::NamedTempFile::new_in(&ext_dir)) {
        Ok(_) => lines.push(format!("[OK] 扩展目录可写: {}", ext_dir.display())),
        Err(e) => lines.push(format!("[FAIL] 扩展目录不可写: {e}")),
    }
    if let Some(legacy) = legacy_extensions_dir(root) {
        let count = fs::read_dir(&legacy)
            .map(|r| r.flatten().filter(|e| e.path().is_dir()).count())
            .unwrap_or(0);
        lines.push(format!(
            "[INFO] 检测到旧版 2.x 扩展目录 ({count} 项): {}",
            legacy.display()
        ));
    }
    match OcrEngine::TryCreateFromUserProfileLanguages() {
        Ok(_) => lines.push("[OK] Windows OCR 引擎就绪".into()),
        Err(e) => lines.push(format!("[WARN] Windows OCR 不可用: {e}")),
    }
    let whisper_ok = ext_dir.join("whisper-1.7.6/whisper-cli.exe").is_file()
        && ext_dir.join("whisper-1.7.6/ggml-model.bin").is_file();
    lines.push(if whisper_ok {
        "[OK] Whisper 1.7.6 运行时与模型就绪".into()
    } else {
        "[INFO] Whisper 1.7.6 尚未安装（可点击安装 36 MB）".into()
    });
    if let Ok(client) = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(6))
        .build()
    {
        for (label, url) in [
            (
                "GitHub",
                "https://raw.githubusercontent.com/4KAForever11/IndexTranslate-desktop/main/updates/latest.json",
            ),
            (
                "Gitee",
                "https://gitee.com/Oceanforever11/IndexTranslate-desktop/raw/main/updates/latest-gitee.json",
            ),
            (
                "HF-Mirror",
                "https://hf-mirror.com/ggerganov/whisper.cpp/resolve/main/ggml-tiny-q5_1.bin",
            ),
        ] {
            let start = Instant::now();
            match client.head(url).send() {
                Ok(res) if res.status().is_success() || res.status().is_redirection() => {
                    lines.push(format!(
                        "[OK] 镜像 {label}: HTTP {} ({} ms)",
                        res.status().as_u16(),
                        start.elapsed().as_millis()
                    ));
                }
                Ok(res) => lines.push(format!(
                    "[WARN] 镜像 {label}: HTTP {}",
                    res.status().as_u16()
                )),
                Err(e) => lines.push(format!("[FAIL] 镜像 {label}: {}", e.without_url())),
            }
        }
    }
    lines.join("\n")
}

#[test]
fn corrupt_archive_rejected() {
    assert!(verified(b"bad", ZIP_HASH).is_err());
}

#[test]
fn zip_install_and_path_traversal_guard() {
    use std::io::Write;
    let tmp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let bad_zip = tmp.path().join("bad.zip");
    {
        let mut z = zip::ZipWriter::new(fs::File::create(&bad_zip).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        z.start_file("../escape.txt", opts).unwrap();
        z.write_all(b"evil").unwrap();
        z.finish().unwrap();
    }
    assert!(install_zip(tmp.path(), &bad_zip).is_err());

    let good_zip = tmp.path().join("good.zip");
    {
        let mut z = zip::ZipWriter::new(fs::File::create(&good_zip).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        z.start_file("demo-ext/manifest.json", opts).unwrap();
        z.write_all(
            br#"{"id":"demo-ext","name":"Demo Ext","version":"1.0.0","description":"Test"}"#,
        )
        .unwrap();
        z.finish().unwrap();
    }
    let name = install_zip(tmp.path(), &good_zip).unwrap();
    assert_eq!(name, "Demo Ext");
    let listed = list(tmp.path(), &[]);
    assert!(
        listed
            .iter()
            .any(|v| v["id"] == "demo-ext" && v["enabled"] == true)
    );
    uninstall(tmp.path(), "demo-ext").unwrap();
    assert!(!tmp.path().join("extensions/demo-ext").exists());
}
#[test]
#[ignore = "requires local Whisper runtime archive, model and WAV fixture"]
fn asr_fixture() {
    let base = std::path::PathBuf::from(std::env::var_os("INDEX_TRANSLATE_FIXTURES").unwrap());
    let tmp = tempfile::tempdir_in(&base).unwrap();
    unpack(
        tmp.path(),
        &fs::read(base.join("whisper-x64.zip")).unwrap(),
        &fs::read(base.join("ggml-model.bin")).unwrap(),
    )
    .unwrap();
    let text = read("asr", &base.join("test.wav"), tmp.path()).unwrap();
    assert!(text.contains("fellow Americans"));
    let stop = tokio_util::sync::CancellationToken::new();
    stop.cancel();
    let cancelled = read_cancel("asr", &base.join("test.wav"), tmp.path(), Some(&stop));
    assert_eq!(cancelled.unwrap_err(), "已停止");
}
#[test]
#[ignore = "requires Windows OCR and image"]
fn overlay_fixture() {
    let path = std::path::PathBuf::from(std::env::var_os("INDEX_TRANSLATE_FIXTURES").unwrap())
        .join("native-0.png");
    let boxes: Vec<(String, [f32; 4])> = serde_json::from_str(&ocr(&path, true).unwrap()).unwrap();
    assert!(!boxes.is_empty());
    for (_, [x, y, w, h]) in boxes {
        assert!(w > 0. && h > 0. && x + w <= 1.001 && y + h <= 1.001);
    }
}
