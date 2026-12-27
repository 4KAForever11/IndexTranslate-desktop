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

fn ocr(path: &Path) -> windows::core::Result<String> {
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
    let text = result.Text()?.to_string();
    Ok(join_cjk(&text))
}

fn pdf(path: &Path) -> lopdf::Result<String> {
    let doc = lopdf::Document::load(path)?;
    let pages = doc
        .get_pages()
        .keys()
        .map(|page| doc.extract_text(&[*page]))
        .collect::<lopdf::Result<Vec<_>>>()?;
    Ok(pages.join("\x0c"))
}
fn join_cjk(text: &str) -> String {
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
        Some("pdf") => pdf(path).map_err(|e| e.to_string()),
        Some("ocr") => ocr(path).map_err(|e| e.to_string()),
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
        if start.elapsed() > Duration::from_secs(if kind == "asr" { 600 } else { 90 }) {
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

#[test]
fn corrupt_archive_rejected() {
    assert!(verified(b"bad", ZIP_HASH).is_err());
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
