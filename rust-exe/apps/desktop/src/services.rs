use super::{Desktop, strings, value};
use index_core::{
    batch,
    engine::{self, Engine, proxy},
    history, profile,
    prompt::{LONG, MODELS, Request},
    store::Edit,
};
use index_parsers::{DocumentParser, Format, decode};
use serde_json::{Value, json};
use slint::{ComponentHandle, Model, Weak};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::{Arc, Mutex},
};

pub struct App {
    pub engine: Arc<Engine>,
    pub root: PathBuf,
    pub settings: Value,
    pub picture: Mutex<(String, String, String)>,
    pub rows: Mutex<Value>,
    pub jobs: Mutex<Value>,
    pub extensions: Mutex<Vec<Value>>,
    remote: Mutex<Vec<Value>>,
    pub dropped: Mutex<Vec<PathBuf>>,
    queue: batch::Queue,
    server: proxy::Server,
    pub save: Mutex<()>,
    active_job: Mutex<String>,
    recording: Mutex<Option<tokio_util::sync::CancellationToken>>,
}
impl App {
    pub fn new(engine: Arc<Engine>, root: PathBuf, settings: Value) -> Self {
        Self {
            engine,
            root,
            settings,
            picture: Mutex::default(),
            rows: Mutex::default(),
            jobs: Mutex::default(),
            extensions: Mutex::default(),
            remote: Mutex::default(),
            dropped: Mutex::default(),
            queue: Default::default(),
            server: Default::default(),
            save: Mutex::default(),
            active_job: Mutex::default(),
            recording: Mutex::default(),
        }
    }
}
impl Drop for App {
    fn drop(&mut self) {
        self.stop_audio()
    }
}
impl App {
    pub fn stop_audio(&self) {
        if let Some(token) = self.recording.lock().unwrap().take() {
            token.cancel();
            engine::cancel(&self.engine, "captions".into());
        }
    }
}
pub struct Command {
    op: String,
    page: i32,
    history_page: u32,
    request: Request,
    settings: Value,
    pdf_mode: bool,
    layout: bool,
    plural: bool,
    past: bool,
    batch_filter: i32,
    image_url: String,
    ext_selected: i32,
    remote_index: i32,
    job: String,
    selected: Value,
    keyword: String,
    review: String,
    term: String,
    meaning: String,
    group: String,
    selected_group: String,
    dual: bool,
    online: bool,
    rect: [i32; 4],
}
fn parse_qps(raw: &str) -> f64 {
    raw.trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map_or(3.0, |v| v.clamp(0.0, 30.0))
}
impl Command {
    pub fn capture(w: &Desktop, op: &str, langs: &[Value], app: &App) -> Self {
        let s = &app.settings;
        let lang = |i: i32| value(&langs[i.max(0) as usize][0]).to_string();
        let custom = op == "probe" || w.get_model() == 4;
        let model = if custom {
            w.get_custom().trim().to_string()
        } else {
            MODELS[w.get_model().clamp(0, 3) as usize].to_string()
        };
        let (image, thumbnail, restored_image_digest) = if op == "translate" && w.get_attached() {
            app.picture.lock().unwrap().clone()
        } else {
            Default::default()
        };
        let mut request = Request {
            text: if op == "translate" {
                w.get_original().to_string()
            } else {
                String::new()
            },
            model,
            custom,
            source: lang(w.get_src()),
            target: lang(w.get_dst()),
            instruction: w.get_instruction().trim().to_string(),
            endpoint: w.get_endpoint().trim().to_owned(),
            key: w.get_secret().to_string(),
            source_process: if w.get_record_source()
                && matches!(op, "clipboard" | "selection" | "replace")
            {
                super::platform::foreground_name()
            } else {
                String::new()
            },
            stream: w.get_pdf_mode() || w.get_streaming(),
            image,
            thumbnail,
            restored_image_digest,
            history_preview: Vec::new(),
            group: if !w.get_glossary_on() {
                String::new()
            } else {
                "*".into()
            },
            timeout: w.get_timeout_sec().clamp(10, 300) as u64,
            cache: w.get_cache(),
            days: w.get_cache_ttl().clamp(1, 90) as u32,
            capacity: s["cache_max_rows"].as_u64().unwrap_or(10000) as u32,
            history_limit: Some(w.get_keep_history().clamp(0, 5000) as u32),
            fallback: w.get_fallback(),
            first_seconds: w.get_delay() as u64,
            batch_concurrency: Some(if w.get_pdf_mode() {
                1
            } else {
                w.get_parallel() as usize
            }),
            temperature: w
                .get_temperature()
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map_or(0.0, |v| v.clamp(0.0, 2.0)),
            ..Default::default()
        };
        if op == "probe" {
            request.text = "Hello".into();
            request.cache = false;
            request.group.clear();
            request.instruction.clear();
            request.timeout = 20;
        }
        let qps = parse_qps(&w.get_proxy_qps());
        let settings = if matches!(op, "save" | "proxy" | "stats" | "clear") {
            json!({
                "native_source": w.get_record_source(),
                "stream": w.get_streaming(),
                "use_glossary": w.get_glossary_on(),
                "native_startup": w.get_startup(),
                "native_tray": w.get_tray_hide(),
                "native_float": w.get_floating(),
                "always_on_top": w.get_pin(),
                "capture_target": if w.get_capture_target() == 1 { "main" } else { "popup" },
                "temperature": request.temperature,
                "model": if custom { "custom" } else { &request.model },
                "source_lang": request.source,
                "target_lang": request.target,
                "active_style": w.get_style_id().to_string(),
                "instruction": w.get_instruction().to_string(),
                "theme": if w.get_dark() { "dark" } else { "light" },
                "ui_language": if w.get_english() { "en" } else { "zh" },
                "api_base": w.get_api_base().trim().to_string(),
                "timeout": w.get_timeout_sec().clamp(10, 300),
                "cache_ttl_days": w.get_cache_ttl().clamp(1, 90),
                "keep_history": w.get_keep_history().clamp(0, 5000),
                "cache_enabled": w.get_cache(),
                "fallback_enabled": w.get_fallback(),
                "fallback_first_token": w.get_delay(),
                "batch_concurrency": w.get_parallel(),
                "rate_max_concurrency": w.get_rate_concurrency().clamp(1, 8),
                "rate_min_interval": w
                    .get_rate_interval()
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map_or(0.25, |v| v.clamp(0.0, 3.0)),
                "autostart_proxy": w.get_auto_start(),
                "proxy_port": w.get_port(),
                "proxy_max_concurrency": w.get_proxy_concurrency().clamp(1, 32),
                "proxy_qps": qps,
                "proxy_cache": w.get_proxy_cache(),
                "proxy_cache_size": w.get_proxy_cache_size().clamp(0, 50000),
                "proxy_inject_glossary": w.get_proxy_glossary(),
                "proxy_fallback": w.get_proxy_fallback(),
                "native_proxy_backup": w.get_use_backup(),
                "fallback_api_base": request.endpoint,
                "fallback_model": w.get_custom().to_string()
            })
        } else {
            Value::Null
        };
        let selected = if op == "remove-segments" {
            let rows = app.rows.lock().unwrap();
            Value::Array(
                w.get_marks()
                    .iter()
                    .enumerate()
                    .filter(|(_, marked)| *marked)
                    .map(|(i, _)| rows[i]["index"].clone())
                    .collect(),
            )
        } else if matches!(
            op,
            "delete" | "restore" | "one" | "edit" | "hold" | "resume"
        ) {
            app.rows
                .lock()
                .unwrap()
                .get(w.get_selected() as usize)
                .cloned()
                .unwrap_or_default()
        } else {
            Value::Null
        };
        Self {
            op: op.into(),
            page: w.get_page(),
            pdf_mode: w.get_pdf_mode(),
            layout: w.get_preserve_layout(),
            plural: w.get_plural(),
            past: w.get_past(),
            batch_filter: w.get_batch_filter(),
            image_url: w.get_image_url().to_string(),
            ext_selected: w.get_ext_selected(),
            remote_index: w.get_remote_index(),
            history_page: w.get_history_page().max(0) as u32,
            request,
            settings,
            job: w.get_job_id().to_string(),
            selected,
            keyword: w.get_keyword().to_string(),
            review: if op == "edit" {
                w.get_review().to_string()
            } else {
                String::new()
            },
            term: w.get_term().to_string(),
            meaning: w.get_meaning().to_string(),
            group: w.get_group_name().to_string(),
            selected_group: {
                let idx = w.get_glossary_group_index();
                if idx >= 0 {
                    slint::Model::row_data(&w.get_glossary_groups(), idx as usize)
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| "默认".into())
                } else {
                    "默认".into()
                }
            },
            dual: w.get_dual(),
            online: w.get_online(),
            rect: [
                w.get_patch_x(),
                w.get_patch_y(),
                w.get_patch_w(),
                w.get_patch_h(),
            ],
        }
    }
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn parse_terms(text: &str, csv: bool) -> Result<Vec<(String, String)>, String> {
    let mut pairs = vec![];
    let mut push = |k: &str, v: &str| {
        if !k.trim().is_empty() && !v.trim().is_empty() {
            pairs.push((k.trim().to_owned(), v.trim().to_owned()))
        }
    };
    if csv {
        for row in csv::ReaderBuilder::new()
            .has_headers(false)
            .from_reader(text.as_bytes())
            .records()
        {
            let row = row.map_err(err)?;
            if row.len() < 2 {
                return Err("CSV 需要两列".into());
            }
            push(&row[0], &row[1])
        }
    } else {
        for line in text.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
            if let Some((a, b)) = ["=>", "→", "->", "=", ":", "\t"]
                .iter()
                .find_map(|d| line.split_once(d))
            {
                push(a, b)
            }
        }
    }
    if pairs.is_empty() {
        return Err("未找到有效术语".into());
    }
    Ok(pairs)
}
#[test]
fn term_formats() {
    assert_eq!(
        parse_terms("one→一\n#hidden=2\ntwo => 二", false)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(parse_terms("\"a,b\",甲", true).unwrap()[0].0, "a,b");
    assert!(parse_terms("blank", false).is_err());
}

#[test]
fn qps_and_folder_collect() {
    assert_eq!(parse_qps("3.5"), 3.5);
    assert_eq!(parse_qps("0"), 0.0);
    assert_eq!(parse_qps("99"), 30.0);
    assert_eq!(parse_qps("bad"), 3.0);

    let tmp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let sub = tmp.path().join("nested");
    fs::create_dir_all(&sub).unwrap();
    fs::write(tmp.path().join("a.txt"), "hello").unwrap();
    fs::write(tmp.path().join("ignore.exe"), "bin").unwrap();
    fs::write(sub.join("b.md"), "# hi").unwrap();
    let found = collect_paths(vec![tmp.path().to_path_buf()]);
    assert_eq!(found.len(), 2);
}
fn save_document(snapshot: &Value, dual: bool) -> Result<(), String> {
    let job = snapshot["jobs"]
        .as_array()
        .and_then(|jobs| jobs.iter().find(|j| j["id"] == snapshot["id"]))
        .ok_or("请选择任务")?;
    let kind = value(&job["kind"]);
    if kind == "pdf" {
        if let Ok(info) = serde_json::from_str::<Value>(value(&snapshot["original"]))
            && info["layout"] == 1
            && snapshot["items"][0]["meta"]["rect"].is_array()
        {
            let bytes = super::layout::render(
                &info,
                snapshot["items"].as_array().ok_or("任务缺少分段")?,
                dual,
            )
            .map_err(err)?;
            return save_bytes("pdf", &bytes);
        }
        let bytes = super::pdf::render(snapshot["items"].as_array().ok_or("任务缺少分段")?, dual)
            .map_err(err)?;
        return save_bytes("pdf", &bytes);
    }
    let (kind, output) = if kind == "image" || kind == "image_batch" {
        (
            "md",
            snapshot["items"]
                .as_array()
                .ok_or("任务缺少分段")?
                .iter()
                .map(|r| format!("### {}\n\n{}", value(&r["label"]), value(&r["result"])))
                .collect::<Vec<_>>()
                .join("\n\n"),
        )
    } else if matches!(kind, "markdown" | "subtitle" | "json_i18n") {
        (
            "txt",
            snapshot["items"]
                .as_array()
                .ok_or("任务缺少分段")?
                .iter()
                .map(|r| format!("{}\n{}", value(&r["text"]), value(&r["result"])))
                .collect::<Vec<_>>()
                .join("\n\n"),
        )
    } else {
        let format = Format::for_extension(kind)?;
        (
            kind,
            format.export(
                value(&snapshot["original"]),
                snapshot["items"].as_array().ok_or("任务缺少分段")?,
                dual,
            )?,
        )
    };
    save_bytes(kind, output.as_bytes())
}
pub fn save_bytes(kind: &str, bytes: &[u8]) -> Result<(), String> {
    let Some(path) = rfd::FileDialog::new()
        .set_file_name(format!("translated.{kind}"))
        .save_file()
    else {
        return Ok(());
    };
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or("无效路径")?).map_err(err)?;
    tmp.write_all(bytes).map_err(err)?;
    tmp.as_file().sync_all().map_err(err)?;
    tmp.persist(path).map_err(err)?;
    Ok(())
}
fn is_image_ext(ext: &str) -> bool {
    matches!(ext, "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp")
}

fn is_supported_ext(ext: &str) -> bool {
    is_image_ext(ext) || matches!(ext, "pdf" | "md" | "srt" | "vtt" | "txt" | "json")
}

fn collect_paths(roots: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = roots;
    stack.reverse();
    while let Some(path) = stack.pop() {
        if out.len() >= 500 {
            break;
        }
        if path.is_dir() {
            if let Ok(entries) = fs::read_dir(&path) {
                let mut children: Vec<_> = entries.flatten().map(|e| e.path()).collect();
                children.sort();
                children.reverse();
                stack.extend(children);
            }
        } else if path.is_file() {
            let ext = path
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            if is_supported_ext(&ext) {
                out.push(path);
            }
        }
    }
    out
}

async fn import_paths(
    app: &App,
    r: &Request,
    raw_paths: Vec<PathBuf>,
    layout: bool,
) -> Result<String, String> {
    let paths = tokio::task::spawn_blocking(move || collect_paths(raw_paths))
        .await
        .map_err(err)?;
    if paths.is_empty() {
        return Ok(String::new());
    }
    let mut id = String::new();
    let mut photos = Vec::new();
    for path in paths {
        let title = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let kind = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        if is_image_ext(&kind) {
            photos.push(path);
            continue;
        }
        let format = Format::for_extension(&kind)?;
        let root = app.root.clone();
        let long = r.model == LONG;
        let (original, items) = tokio::task::spawn_blocking(move || {
            if fs::metadata(&path).map_err(err)?.len() > 32 * 1024 * 1024 {
                return Err("文件超过 32 MB".to_owned());
            }
            if layout && matches!(format, Format::PdfText) {
                let info = super::layout::source(&path).map_err(err)?;
                let data = super::extensions::read("layout", &path, &root)?;
                let rows = serde_json::from_str::<Vec<Value>>(&data).map_err(err)?;
                return Ok((info, rows));
            }
            let text = if matches!(format, Format::PdfText) {
                super::extensions::read("pdf", &path, &root)?
            } else {
                decode(&fs::read(path).map_err(err)?)?
            };
            let items = format.parse(&text, long)?;
            Ok::<_, String>((text, items))
        })
        .await
        .map_err(err)??;
        let result=batch::jobs(&app.engine,&app.queue,json!({"op":"create","kind":kind,"title":title,"files":[title],
            "options":{"custom":r.custom,"model":r.model,"source":r.source,"target":r.target,"instruction":r.instruction,"group":r.group,"endpoint":r.endpoint},
            "original":original,"items":items})).await?;
        id = value(&result["id"]).to_owned();
    }
    if !photos.is_empty() {
        if r.model == LONG {
            return Err("长文模型仅支持文本，图片请选择其他模型".into());
        }
        let items = tokio::task::spawn_blocking(move || super::pictures::read(photos))
            .await
            .map_err(err)??;
        let title = format!("图片组 · {}", items.len());
        let result=batch::jobs(&app.engine,&app.queue,json!({"op":"create","kind":"image","title":title,
            "options":{"custom":r.custom,"model":r.model,"source":r.source,"target":r.target,"instruction":r.instruction,"group":r.group,"endpoint":r.endpoint},
            "items":items})).await?;
        id = value(&result["id"]).to_owned();
    }
    Ok(id)
}

async fn import_files(
    app: &App,
    r: &Request,
    pdf: bool,
    folder: bool,
    layout: bool,
) -> Result<String, String> {
    let paths = tokio::task::spawn_blocking(move || {
        if folder {
            return rfd::FileDialog::new().pick_folder().map(|p| vec![p]);
        }
        if pdf {
            return rfd::FileDialog::new()
                .add_filter("PDF", &["pdf"])
                .pick_files();
        }
        rfd::FileDialog::new()
            .add_filter(
                "Documents + Images",
                &[
                    "pdf", "md", "srt", "vtt", "txt", "json", "jpg", "jpeg", "png", "gif", "webp",
                    "bmp",
                ],
            )
            .pick_files()
    })
    .await
    .map_err(err)?
    .unwrap_or_default();
    import_paths(app, r, paths, layout).await
}

fn attach(app: &App, ui: &Weak<Desktop>, mut item: Value) {
    let Value::String(image) = item["image"].take() else {
        return;
    };
    let thumb = value(&item["meta"]["thumb"]).to_owned();
    let pixels = super::pictures::pixels(&image);
    *app.picture.lock().unwrap() = (image, thumb, String::new());
    let _ = ui.upgrade_in_event_loop(move |w| {
        w.set_picture(pixels.map(slint::Image::from_rgb8).unwrap_or_default());
        w.set_attached(true);
        w.set_show_url_bar(false);
    });
}

async fn apply(app: &App, ui: &Weak<Desktop>, mut c: Command) -> Result<Value, String> {
    let op = c.op.as_str();
    match op {
        "overlay" => {
            let root = app.root.clone();
            let Some((path, rows)) = tokio::task::spawn_blocking(move || -> Result<_, String> {
                let Some(path) = rfd::FileDialog::new()
                    .add_filter("Image", &["png", "jpg", "jpeg", "bmp"])
                    .pick_file()
                else {
                    return Ok(None);
                };
                if fs::metadata(&path).map_err(err)?.len() > 32 * 1024 * 1024 {
                    return Err("图片超过 32 MB".into());
                }
                let data = super::extensions::read("overlay", &path, &root)?;
                let rows: Vec<(String, [f32; 4])> = serde_json::from_str(&data).map_err(err)?;
                Ok(Some((path, rows)))
            })
            .await
            .map_err(err)??
            else {
                return Ok(Value::Null);
            };
            if rows.is_empty() {
                return Err("没有识别到文字".into());
            }
            let mut patches = Vec::new();
            let count = rows.len();
            for (i, (text, rect)) in rows.into_iter().enumerate() {
                let _ = ui.upgrade_in_event_loop(move |w| {
                    w.set_status(format!("OCR {}/{count}", i + 1).into())
                });
                c.request.text = text;
                c.request.history_limit = Some(0);
                let res =
                    engine::translate(&app.engine, "overlay".into(), c.request.clone(), |_| true)
                        .await?;
                patches.push((rect, value(&res["text"]).to_owned()));
            }
            let _ = ui.upgrade_in_event_loop(move |w| {
                if let Ok(img) = slint::Image::load_from_path(&path) {
                    w.set_overlay(img);
                    w.set_show_patches(true);
                    w.set_patches(slint::ModelRc::new(slint::VecModel::from(
                        patches
                            .into_iter()
                            .map(|([left, top, wide, high], s)| super::view::PatchBox {
                                left,
                                top,
                                wide,
                                high,
                                label: s.into(),
                            })
                            .collect::<Vec<_>>(),
                    )));
                } else {
                    w.set_status("无法显示原图".into());
                }
            });
            return Ok(json!({"status":format!("OCR · {count} 行")}));
        }
        "paste-image" => {
            let item = tokio::task::spawn_blocking(|| -> Result<_, String> {
                let bytes = super::platform::clipboard_image().ok_or("剪贴板中没有可读取的图片")?;
                let img = super::pictures::decode(bytes)?;
                super::pictures::from_dynamic(&img, "clipboard.png")
            })
            .await
            .map_err(err)??;
            attach(app, ui, item);
            return Ok(json!({"status": "已粘贴剪贴板图片 / Image pasted"}));
        }
        "attach-url" => {
            let url = c.image_url.clone();
            let item = tokio::task::spawn_blocking(move || super::pictures::from_url(&url))
                .await
                .map_err(err)??;
            attach(app, ui, item);
            return Ok(json!({"status": "已加载图片链接 / Image URL loaded"}));
        }
        "drop-import" => {
            let dropped = std::mem::take(&mut *app.dropped.lock().unwrap());
            if dropped.is_empty() {
                return Ok(Value::Null);
            }
            if c.page == 0 {
                let first = &dropped[0];
                let ext = first
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                if first.is_file() && is_image_ext(&ext) && dropped.len() == 1 {
                    if c.request.model == LONG {
                        return Err("长文模型仅支持文本，图片请选择其他模型".into());
                    }
                    let path = first.clone();
                    let item = tokio::task::spawn_blocking(move || {
                        super::pictures::read(vec![path]).map(|mut v| v.pop())
                    })
                    .await
                    .map_err(err)??;
                    if let Some(item) = item {
                        attach(app, ui, item);
                    }
                    return Ok(json!({"status": "已拖入图片 / Image dropped"}));
                }
                if first.is_file()
                    && dropped.len() == 1
                    && matches!(ext.as_str(), "txt" | "md" | "srt" | "vtt" | "json")
                {
                    let path = first.clone();
                    let text = tokio::task::spawn_blocking(move || {
                        if fs::metadata(&path).map_err(err)?.len() > 4 * 1024 * 1024 {
                            return Err("文件较大，请切到批量页拖入".into());
                        }
                        decode(&fs::read(&path).map_err(err)?)
                    })
                    .await
                    .map_err(err)??;
                    if text.chars().count() <= 96000 {
                        return Ok(json!({"input": text}));
                    }
                }
                // Multiple files or folder dropped on Translate page -> import to Batch!
                let id = import_paths(app, &c.request, dropped, c.layout).await?;
                if !id.is_empty() {
                    let _ = ui.upgrade_in_event_loop(move |w| {
                        w.set_pdf_mode(false);
                        w.set_page(3);
                        w.set_job_id(id.into());
                        w.invoke_action("refresh".into());
                    });
                    return Ok(json!({"status": "已拖入批量队列 / Imported to batch"}));
                }
                return Err("未找到支持的文件".into());
            }
            if c.page == 2 {
                let first = dropped[0].clone();
                let ext = first
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                if !first.is_file() || !matches!(ext.as_str(), "txt" | "csv") {
                    return Err("术语表仅支持拖入 TXT 或 CSV 文件".into());
                }
                let entries = tokio::task::spawn_blocking(move || {
                    let text = decode(&fs::read(&first).map_err(err)?)?;
                    parse_terms(&text, ext == "csv")
                })
                .await
                .map_err(err)??;
                let mut store = app.engine.store.lock().unwrap();
                let group = if c.group.trim().is_empty() {
                    "默认".to_string()
                } else {
                    c.group.clone()
                };
                let groups = store.snapshot().map_err(err)?;
                if !groups["groups"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|g| g[0] == group)
                {
                    store
                        .edit(Edit::Create {
                            name: group.clone(),
                        })
                        .map_err(err)?;
                }
                store
                    .edit(Edit::Save {
                        name: group,
                        entries,
                        plural: c.plural,
                        past: c.past,
                    })
                    .map_err(err)?;
                let mut data = store.snapshot().map_err(err)?;
                data["terms"].as_array_mut().unwrap().retain(|v| {
                    v.to_string()
                        .to_lowercase()
                        .contains(&c.keyword.to_lowercase())
                });
                return Ok(data);
            }
            if c.page == 3 {
                if c.pdf_mode {
                    c.request.model = LONG.into();
                    c.request.custom = false;
                }
                let id = import_paths(app, &c.request, dropped, c.layout).await?;
                if !id.is_empty() {
                    c.job = id;
                }
                let mut data =
                    batch::jobs(&app.engine, &app.queue, json!({"op":"list","id":c.job})).await?;
                if c.pdf_mode {
                    data["jobs"]
                        .as_array_mut()
                        .ok_or("任务列表无效")?
                        .retain(|v| v["kind"] == "pdf" && v["model"] == LONG);
                }
                return Ok(data);
            }
            return Ok(Value::Null);
        }
        "catalog" => {
            let entries = tokio::task::spawn_blocking(|| super::remote::fetch().map_err(err))
                .await
                .map_err(err)??;
            let mut labels = vec!["Whisper 1.7.6 · Rust".to_string()];
            labels.extend(entries.iter().map(|e| {
                format!(
                    "{} v{} · {} MB · Rust 原生",
                    value(&e["name"]),
                    value(&e["version"]),
                    e["size"].as_u64().unwrap_or(0) / 1_000_000
                )
            }));
            *app.remote.lock().unwrap() = entries;
            let _ = ui.upgrade_in_event_loop(move |w| {
                w.set_remote_rows(strings(labels));
                w.set_remote_index(0);
            });
            return Ok(json!({"status":"官方目录已加载 / Catalog loaded"}));
        }
        "catalog-install" => {
            let root = app.root.clone();
            let selected = c.remote_index;
            let entry = app
                .remote
                .lock()
                .unwrap()
                .get((selected - 1) as usize)
                .cloned();
            let name = tokio::task::spawn_blocking(move || -> Result<String, String> {
                if selected == 0 || entry.as_ref().is_some_and(|e| e["id"] == "ext-live-asr") {
                    if !root
                        .join("extensions/whisper-1.7.6/ggml-model.bin")
                        .is_file()
                    {
                        super::extensions::install(&root).map_err(err)?;
                    }
                    if selected == 0 {
                        return Ok("Whisper".into());
                    }
                }
                super::remote::download(&root, &entry.ok_or("请选择扩展")?).map_err(err)
            })
            .await
            .map_err(err)??;
            let _ = ui.upgrade_in_event_loop(|w| w.invoke_action("refresh".into()));
            return Ok(json!({"status":format!("已安装 / Installed · {name}")}));
        }
        "ext-install-zip" => {
            let root = app.root.clone();
            let name = tokio::task::spawn_blocking(move || -> Result<Option<String>, String> {
                let Some(path) = rfd::FileDialog::new()
                    .add_filter("Extension ZIP", &["zip"])
                    .pick_file()
                else {
                    return Ok(None);
                };
                Ok(Some(super::extensions::install_zip(&root, &path)?))
            })
            .await
            .map_err(err)??;
            if let Some(name) = name {
                let _ = ui.upgrade_in_event_loop(|w| w.invoke_action("refresh".into()));
                return Ok(json!({"status": format!("已安装扩展: {name}")}));
            }
            return Ok(Value::Null);
        }
        "ext-preflight" => {
            let root = app.root.clone();
            let report = tokio::task::spawn_blocking(move || super::extensions::preflight(&root))
                .await
                .map_err(err)?;
            let _ = ui.upgrade_in_event_loop(move |w| w.set_preflight_report(report.into()));
            return Ok(json!({"status": "预检完成 / Preflight done"}));
        }
        "ext-update-all" => {
            let root = app.root.clone();
            let report = tokio::task::spawn_blocking(move || -> Result<String, String> {
                if !root
                    .join("extensions/whisper-1.7.6/ggml-model.bin")
                    .is_file()
                {
                    super::extensions::install(&root).map_err(err)?;
                }
                Ok(super::extensions::preflight(&root))
            })
            .await
            .map_err(err)??;
            let _ = ui.upgrade_in_event_loop(move |w| {
                w.set_preflight_report(report.into());
                w.invoke_action("refresh".into());
            });
            return Ok(json!({"status": "批量检查完成 / Extensions checked"}));
        }
        "ext-toggle" => {
            let ext = app
                .extensions
                .lock()
                .unwrap()
                .get(c.ext_selected as usize)
                .cloned()
                .ok_or("请先选择一个扩展")?;
            let id = value(&ext["id"]).to_string();
            let _guard = app.save.lock().unwrap();
            let prefs = profile::load(&app.root).map_err(err)?;
            let mut disabled: Vec<String> =
                serde_json::from_value(prefs["disabled_extensions"].clone()).unwrap_or_default();
            if let Some(pos) = disabled.iter().position(|x| x == &id) {
                disabled.remove(pos);
            } else {
                disabled.push(id);
            }
            profile::save(&app.root, &json!({"disabled_extensions": disabled})).map_err(err)?;
            let _ = ui.upgrade_in_event_loop(|w| w.invoke_action("refresh".into()));
            return Ok(json!({"status": "扩展状态已更新"}));
        }
        "ext-uninstall" => {
            let ext = app
                .extensions
                .lock()
                .unwrap()
                .get(c.ext_selected as usize)
                .cloned()
                .ok_or("请先选择一个扩展")?;
            let id = value(&ext["id"]).to_string();
            let name = value(&ext["name"]).to_string();
            let origin = value(&ext["origin"]).to_string();
            if origin != "native" {
                return Err("旧版 2.x 扩展为只读展示，请在旧版扩展目录中手动管理".into());
            }
            let root = app.root.clone();
            tokio::task::spawn_blocking(move || super::extensions::uninstall(&root, &id))
                .await
                .map_err(err)??;
            let _ = ui.upgrade_in_event_loop(|w| w.invoke_action("refresh".into()));
            return Ok(json!({"status": format!("已卸载扩展: {name}")}));
        }
        "attach" => {
            let item = tokio::task::spawn_blocking(|| -> Result<_, String> {
                let Some(path) = rfd::FileDialog::new()
                    .add_filter("Image", &["png", "jpg", "jpeg", "webp", "bmp", "gif"])
                    .pick_file()
                else {
                    return Ok(None);
                };
                Ok(super::pictures::read(vec![path])?.pop())
            })
            .await
            .map_err(err)??;
            if let Some(item) = item {
                attach(app, ui, item);
            }
            return Ok(Value::Null);
        }
        "install" => {
            let root = app.root.clone();
            if !root.join("extensions/whisper-1.7.6").exists() {
                tokio::task::spawn_blocking(move || super::extensions::install(&root).map_err(err))
                    .await
                    .map_err(err)??;
            }
            return Ok(json!({"status":"Whisper · OK"}));
        }
        "folder" => {
            let folder = app.root.join("extensions");
            fs::create_dir_all(&folder).map_err(err)?;
            std::process::Command::new("explorer.exe")
                .arg(folder)
                .spawn()
                .map_err(err)?;
            return Ok(Value::Null);
        }
        "ocr" | "asr" | "pdf" => {
            let root = app.root.clone();
            let kind = c.op;
            return tokio::task::spawn_blocking(move || {
                let filter: &[&str] = match kind.as_str() {
                    "pdf" => &["pdf"],
                    "asr" => &["wav"],
                    _ => &["png", "jpg", "jpeg", "bmp"],
                };
                let Some(path) = rfd::FileDialog::new().add_filter(&kind, filter).pick_file()
                else {
                    return Ok(Value::Null);
                };
                let text = super::extensions::read(&kind, &path, &root)?;
                if text.chars().count() > 96000 {
                    return Err("超过长文上限，请从批量页导入文档".into());
                }
                Ok(json!({"input":text}))
            })
            .await
            .map_err(err)?;
        }
        "save" => {
            #[cfg(windows)]
            {
                c.settings["native_dpapi"] = if c.request.key.is_empty() {
                    Value::Null
                } else {
                    json!(super::platform::protect(c.request.key.as_bytes(), false).map_err(err)?)
                };
            }
            let _guard = app.save.lock().unwrap();
            let startup = c.settings["native_startup"] == true;
            if (profile::load(&app.root).map_err(err)?["native_startup"] == true) != startup {
                super::platform::startup(startup).map_err(err)?
            }
            profile::save(&app.root, &c.settings).map_err(err)?;
            return Ok(json!({"status":"已保存 / Saved"}));
        }
        "logs" => {
            let path = app.root.join("native.log");
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .map_err(err)?;
            #[cfg(windows)]
            std::process::Command::new("notepad.exe")
                .arg(path)
                .spawn()
                .map_err(err)?;
            return Ok(Value::Null);
        }
        "translate" | "probe" | "selection" | "replace" | "clipboard" | "snip" => {
            let mut target = None;
            if matches!(op, "selection" | "replace" | "clipboard" | "snip") {
                let (hwnd, text) = if op == "snip" {
                    let root = app.root.clone();
                    let text = tokio::task::spawn_blocking(move || {
                        let dir = tempfile::tempdir_in(&root).map_err(err)?;
                        let path = dir.path().join("screen.png");
                        super::snip::capture(c.rect, &path)?;
                        super::extensions::read("ocr", &path, &root)
                    })
                    .await
                    .map_err(err)??;
                    (0, text)
                } else if op == "clipboard" {
                    let text = tokio::task::spawn_blocking(super::platform::clipboard_text)
                        .await
                        .map_err(err)??;
                    (0, text)
                } else {
                    tokio::task::spawn_blocking(super::platform::selection)
                        .await
                        .map_err(err)??
                };
                c.request.text = text.clone();
                if op == "replace" {
                    target = Some((hwnd, text.clone()))
                }
                let quick = op != "replace";
                let _ = ui.upgrade_in_event_loop(move |w| {
                    w.set_quick(quick);
                    w.set_busy_page(0);
                    w.set_original(text.into());
                    w.set_page(0);
                });
            }
            if c.request.target == "auto" {
                return Err("请指定目标语言".into());
            }
            let probe = op == "probe";
            if !c.request.thumbnail.is_empty() && c.request.history_limit != Some(0) {
                c.request.history_preview =
                    super::pictures::history_preview(&c.request.image).unwrap_or_default();
            }
            let response = engine::translate(
                &app.engine,
                if probe { "probe" } else { "main" }.into(),
                c.request,
                |event| {
                    if let Some(delta) = event["delta"].as_str().filter(|_| !probe) {
                        let text = delta.to_string();
                        return ui
                            .upgrade_in_event_loop(move |w| {
                                let mut output = w.get_translated();
                                output.push_str(&text);
                                w.set_translated(output)
                            })
                            .is_ok();
                    }
                    true
                },
            )
            .await?;
            if let Some((hwnd, text)) = target {
                let translated = value(&response["text"]).to_owned();
                tokio::task::spawn_blocking(move || {
                    super::platform::replace(hwnd, &text, &translated)
                })
                .await
                .map_err(err)??;
            }
            return Ok(if probe {
                json!({"status":"连接成功 / Connected"})
            } else {
                response
            });
        }
        "stop" => {
            engine::cancel(&app.engine, "main".into());
            engine::cancel(&app.engine, "probe".into());
            let active = app.active_job.lock().unwrap().clone();
            if active.is_empty() {
                return Ok(Value::Null);
            }
            batch::jobs(&app.engine, &app.queue, json!({"op":"stop","id":active})).await?;
            return Ok(Value::Null);
        }
        "proxy" | "stats" | "clear" => {
            let op = if op == "proxy" {
                if c.online { "stop" } else { "start" }
            } else {
                op
            };
            let allow = c.settings["native_proxy_backup"] == true;
            let cache_on = c.settings["proxy_cache"] != false;
            let cfg = serde_json::from_value(json!({
                "port": c.settings["proxy_port"],
                "rate": c.settings["proxy_qps"].as_f64().unwrap_or(3.0),
                "capacity": if !cache_on { 0 } else { c.settings["proxy_cache_size"].as_u64().unwrap_or(2000) },
                "concurrency": c.settings["proxy_max_concurrency"].as_u64().unwrap_or(4),
                "fallback": c.settings["proxy_fallback"] != false,
                "glossary": c.settings["proxy_inject_glossary"] != false,
                "firstSeconds": c.request.first_seconds,
                "endpoint": if allow { c.request.endpoint } else { String::new() },
                "key": if allow { c.request.key } else { String::new() },
                "model": c.settings["fallback_model"]
            }))
            .map_err(err)?;
            let res = proxy::proxy(&app.server, &app.engine, op.into(), Some(cfg)).await;
            if op == "clear" {
                app.engine.store.lock().unwrap().shrink_memory();
            }
            return res;
        }
        _ => {}
    }
    match c.page {
        5 => {
            let root = app.root.clone();
            let disabled: Vec<String> = {
                let _guard = app.save.lock().unwrap();
                profile::load(&root)
                    .ok()
                    .and_then(|p| serde_json::from_value(p["disabled_extensions"].clone()).ok())
                    .unwrap_or_default()
            };
            let list =
                tokio::task::spawn_blocking(move || super::extensions::list(&root, &disabled))
                    .await
                    .map_err(err)?;
            let labels: Vec<String> = list
                .iter()
                .map(|e| {
                    let origin = if e["origin"] == "legacy" {
                        "[旧版 2.x] "
                    } else {
                        ""
                    };
                    let state = if e["enabled"] == true {
                        "已启用"
                    } else {
                        "已停用"
                    };
                    format!(
                        "{origin}[{state}] {} v{} ({}) — {}",
                        value(&e["name"]),
                        value(&e["version"]),
                        value(&e["size"]),
                        value(&e["description"])
                    )
                })
                .collect();
            *app.extensions.lock().unwrap() = list;
            let _ = ui.upgrade_in_event_loop(move |w| {
                w.set_ext_rows(strings(labels));
                w.set_ext_selected(-1);
            });
            Ok(Value::Null)
        }
        1 => {
            let res = history::history(
                &app.engine,
                if op == "purge" { "clear" } else { op }.into(),
                c.selected["id"].as_i64().unwrap_or(0),
                c.keyword,
                c.history_page,
            );
            if op == "purge" {
                app.engine.store.lock().unwrap().shrink_memory();
            }
            res
        }
        2 => {
            if op == "save-terms" {
                let data = app.engine.store.lock().unwrap().snapshot().map_err(err)?;
                let text = data["terms"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|v| v[0] == c.group)
                    .map(|v| format!("{}→{}", value(&v[1]), value(&v[2])))
                    .collect::<Vec<_>>()
                    .join("\n");
                if text.is_empty() {
                    return Err("当前分组为空".into());
                }
                tokio::task::spawn_blocking(move || save_bytes("txt", text.as_bytes()))
                    .await
                    .map_err(err)??;
                return Ok(Value::Null);
            }
            let imported = if op == "load-terms" {
                let entries = tokio::task::spawn_blocking(|| -> Result<_, String> {
                    let Some(p) = rfd::FileDialog::new()
                        .add_filter("Glossary", &["csv", "txt"])
                        .pick_file()
                    else {
                        return Ok(None);
                    };
                    if p.metadata().map_err(err)?.len() > 16 * 1024 * 1024 {
                        return Err("术语文件超过 16 MiB".into());
                    }
                    let text = decode(&fs::read(&p).map_err(err)?)?;
                    Ok(Some(parse_terms(
                        &text,
                        p.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")),
                    )?))
                })
                .await
                .map_err(err)??;
                let Some(entries) = entries else {
                    return Ok(Value::Null);
                };
                Some(entries)
            } else {
                None
            };
            let mut store = app.engine.store.lock().unwrap();
            if op == "term" || imported.is_some() {
                if (imported.is_none() && (c.term.trim().is_empty() || c.meaning.trim().is_empty()))
                    || c.group.trim().is_empty()
                {
                    return Err("请填写分组、术语与译法".into());
                }
                let groups = store.snapshot().map_err(err)?;
                if !groups["groups"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|g| g[0] == c.group)
                {
                    store
                        .edit(Edit::Create {
                            name: c.group.clone(),
                        })
                        .map_err(err)?;
                }
                store
                    .edit(Edit::Save {
                        name: c.group,
                        entries: imported.unwrap_or_else(|| vec![(c.term, c.meaning)]),
                        plural: c.plural,
                        past: c.past,
                    })
                    .map_err(err)?;
            } else if op == "group-create" {
                if c.group.trim().is_empty() {
                    return Err("请填写分组名".into());
                }
                store
                    .edit(Edit::Create {
                        name: c.group.trim().to_string(),
                    })
                    .map_err(err)?;
            } else if op == "group-rename" {
                let target = c.group.trim().to_string();
                if target.is_empty() || c.selected_group == "默认" {
                    return Err("请选择非默认分组并填写新名称".into());
                }
                store
                    .edit(Edit::Rename {
                        name: c.selected_group.clone(),
                        new: target,
                    })
                    .map_err(err)?;
            } else if op == "group-delete" {
                if c.group.trim().is_empty() || c.group.trim() == "默认" {
                    return Err("默认分组不能删除".into());
                }
                store
                    .edit(Edit::Remove {
                        name: c.group.trim().to_string(),
                    })
                    .map_err(err)?;
            } else if op == "enable" || op == "disable" {
                store
                    .edit(Edit::Enable {
                        name: c.group,
                        enabled: op == "enable",
                    })
                    .map_err(err)?;
            } else if op == "delete" {
                store
                    .edit(Edit::Delete {
                        name: value(&c.selected[0]).into(),
                        term: value(&c.selected[1]).into(),
                    })
                    .map_err(err)?;
            }
            let mut data = store.snapshot().map_err(err)?;
            data["terms"].as_array_mut().unwrap().retain(|v| {
                v.to_string()
                    .to_lowercase()
                    .contains(&c.keyword.to_lowercase())
            });
            Ok(data)
        }
        3 => {
            match op {
                "pause" => {
                    let active = app.active_job.lock().unwrap().clone();
                    if !active.is_empty() {
                        batch::jobs(&app.engine, &app.queue, json!({"op":"pause","id":active}))
                            .await?;
                    }
                    return Ok(Value::Null);
                }
                "import" | "pdf-import" | "import-folder" => {
                    if op == "pdf-import" {
                        c.request.model = LONG.into();
                        c.request.custom = false;
                    }
                    let id = import_files(
                        app,
                        &c.request,
                        op == "pdf-import",
                        op == "import-folder",
                        c.layout,
                    )
                    .await?;
                    if !id.is_empty() {
                        c.job = id
                    }
                }
                "review" | "csv" | "json" => {
                    let data =
                        batch::jobs(&app.engine, &app.queue, json!({"op":"list","id":c.job}))
                            .await?;
                    let mode = op.to_string();
                    let rows = tokio::task::spawn_blocking(move || {
                        super::review::process(data, &mode).map_err(err)
                    })
                    .await
                    .map_err(err)??;
                    if rows.is_empty() {
                        return Ok(Value::Null);
                    }
                    return batch::jobs(
                        &app.engine,
                        &app.queue,
                        json!({"op":"review","id":c.job,"rows":rows}),
                    )
                    .await;
                }
                "run" | "failed" | "warn" | "one" => {
                    let mode = if op == "one" {
                        format!("one:{}", c.selected["index"])
                    } else {
                        op.into()
                    };
                    *app.active_job.lock().unwrap() = c.job.clone();
                    let last_refresh = std::sync::Mutex::new(std::time::Instant::now());
                    let job = c.job.clone();
                    let result = batch::run_job(
                        &app.engine,
                        &app.queue,
                        c.job.clone(),
                        mode,
                        c.request,
                        |e| {
                            let index = e["index"].as_u64().unwrap_or(0) + 1;
                            let job = job.clone();
                            let start = e["start"] == true;
                            let delta = value(&e["delta"]).to_owned();
                            let end = e["end"] == true && {
                                let mut last = last_refresh.lock().unwrap();
                                let due = last.elapsed().as_millis() >= 400;
                                if due {
                                    *last = std::time::Instant::now();
                                }
                                due
                            };
                            ui.upgrade_in_event_loop(move |w| {
                                if w.get_page() != 3 || w.get_job_id().as_str() != job {
                                    return;
                                }
                                if start {
                                    w.set_status(
                                        format!("#{} · 翻译中 / Translating", index).into(),
                                    );
                                }
                                if w.get_comparison() {
                                    let row = w.invoke_find_unit(index as i32 - 1);
                                    if row < 0 {
                                        return;
                                    }
                                    if start
                                        && (w.get_selected() < 0
                                            || w.get_pdf_mode()
                                            || w.get_parallel() == 1)
                                    {
                                        w.set_selected(row);
                                        w.invoke_choose(row);
                                    }
                                    if w.get_selected() == row {
                                        if start {
                                            w.set_review("".into())
                                        }
                                        if !delta.is_empty() {
                                            let mut text = w.get_review();
                                            text.push_str(&delta);
                                            w.set_review(text)
                                        }
                                    }
                                }
                                if end && w.get_page() == 3 {
                                    w.invoke_action("refresh".into())
                                }
                            })
                            .is_ok()
                        },
                    )
                    .await;
                    app.active_job.lock().unwrap().clear();
                    result?;
                }
                "export" => {
                    let data =
                        batch::jobs(&app.engine, &app.queue, json!({"op":"export","id":c.job}))
                            .await?;
                    tokio::task::spawn_blocking(move || save_document(&data, c.dual))
                        .await
                        .map_err(err)??;
                    return Ok(Value::Null);
                }
                _ => {}
            }
            let action = if op == "remove-segments" {
                json!({"op":op,"id":c.job,"indices":c.selected})
            } else {
                json!({"op":op,"id":c.job,"index":c.selected["index"],"label":c.selected["label"],"result":c.review})
            };
            let mut data = batch::jobs(&app.engine, &app.queue, action).await?;
            if op == "clear-jobs" {
                app.engine.store.lock().unwrap().shrink_memory();
            }
            if c.pdf_mode {
                data["jobs"]
                    .as_array_mut()
                    .ok_or("任务列表无效")?
                    .retain(|v| v["kind"] == "pdf" && v["model"] == LONG);
            }
            if !data["jobs"]
                .as_array()
                .is_some_and(|jobs| jobs.iter().any(|j| j["id"] == data["id"]))
            {
                data["id"] = json!("");
                data["items"] = json!([]);
            }
            if data["id"] == "" && data["jobs"][0]["id"].is_string() {
                let jobs = data["jobs"].take();
                data = batch::jobs(
                    &app.engine,
                    &app.queue,
                    json!({"op":"list","id":jobs[0]["id"]}),
                )
                .await?;
                data["jobs"] = jobs;
            }
            if c.batch_filter > 0
                && let Some(items) = data["items"].as_array_mut()
            {
                items.retain(|row| match c.batch_filter {
                    1 => matches!(value(&row["status"]), "pending" | "paused" | "running"),
                    2 => value(&row["status"]) == "failed",
                    3 => !value(&row["warn"]).is_empty(),
                    4 => value(&row["status"]) == "done",
                    _ => true,
                });
            }
            Ok(data)
        }
        _ => Ok(Value::Null),
    }
}

fn preview_line(text: &str) -> String {
    let mut space = false;
    let mut chars = text.trim_start().chars().filter_map(|c| {
        if c.is_whitespace() {
            (!std::mem::replace(&mut space, true)).then_some(' ')
        } else {
            space = false;
            Some(c)
        }
    });
    let mut line: String = chars.by_ref().take(160).collect();
    if chars.any(|c| c != ' ') {
        line.pop();
        line.push('…');
    }
    line.trim_end().to_owned()
}

#[test]
fn history_preview_preserves_boundaries() {
    assert_eq!(
        preview_line(" \r\n中文\t\t test\u{2028} 123\n"),
        "中文 test 123"
    );
    assert_eq!(preview_line(&"中".repeat(160)), "中".repeat(160));
    assert_eq!(
        preview_line(&"中".repeat(96000)),
        format!("{}…", "中".repeat(159))
    );
}

fn language_index(code: &str) -> Option<i32> {
    if code == "auto" {
        return Some(0);
    }
    super::catalog()["languages"]
        .as_array()?
        .iter()
        .position(|pair| pair[0] == code)
        .map(|i| i as i32 + 1)
}

fn history_item(row: &Value, english: bool) -> super::view::HistoryItem {
    let language = |code: &str| -> String {
        match language_index(code) {
            Some(0) if !english => "自动检测".into(),
            Some(i) if i > 0 && !english => {
                value(&super::catalog()["languages"][i as usize - 1][1]).to_owned()
            }
            _ => code.to_owned(),
        }
    };
    let mut meta = vec![
        value(&row["ts"]).replace('T', " "),
        format!(
            "{} → {}",
            language(value(&row["source"])),
            language(value(&row["target"]))
        ),
        value(&row["model"]).to_owned(),
    ];
    if row["cached"] == true {
        meta.insert(0, if english { "Cache hit" } else { "缓存命中" }.into());
    }
    if let Some(ms) = row["elapsed"].as_u64().filter(|ms| *ms > 0) {
        meta.push(format!("{:.1}s", ms as f64 / 1000.));
    }
    meta.push(value(&row["process"]).to_owned());
    let mut source = preview_line(value(&row["text"]));
    if row["kind"] == "image" {
        source.insert_str(0, if english { "[Image] " } else { "[图片] " });
    }
    super::view::HistoryItem {
        source: source.into(),
        result: preview_line(value(&row["result"])).into(),
        meta: preview_line(
            &meta
                .into_iter()
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>()
                .join("  ·  "),
        )
        .into(),
        thumb: super::pictures::preview(value(&row["thumb"])),
    }
}

pub fn dispatch(app: Arc<App>, ui: &Desktop, c: Command) {
    if c.op == "ext-run" {
        let selected = app
            .extensions
            .lock()
            .unwrap()
            .get(c.ext_selected as usize)
            .cloned()
            .unwrap_or_default();
        if selected["enabled"] != true {
            ui.set_status("请先启用扩展".into());
            return;
        }
        let _ = ui
            .as_weak()
            .upgrade_in_event_loop(move |ui| match value(&selected["id"]) {
                "ext-pdf-bilingual" => {
                    ui.invoke_navigate(7);
                    ui.set_preserve_layout(true);
                    ui.invoke_action("pdf-import".into());
                }
                "ext-ocr-overlay" => ui.invoke_action("overlay".into()),
                "ext-live-asr" | "whisper-1.7.6" => ui.invoke_action("captions".into()),
                _ => ui.set_status("此扩展没有原生实现".into()),
            });
        return;
    }
    if c.op == "captions" {
        if ui.get_recording() {
            app.stop_audio();
            ui.set_recording(false);
            return;
        }
        if !app
            .root
            .join("extensions/whisper-1.7.6/ggml-model.bin")
            .is_file()
        {
            ui.set_status("请先安装 Whisper".into());
            return;
        }
        let token = tokio_util::sync::CancellationToken::new();
        *app.recording.lock().unwrap() = Some(token.clone());
        ui.set_recording(true);
        ui.set_caption("WASAPI…".into());
        let bilingual = ui.get_bilingual();
        let weak = ui.as_weak();
        let audio_stop = token.clone();
        let root = app.root.clone();
        let engine = app.engine.clone();
        let (tx, mut rx) = tokio::sync::mpsc::channel(2);
        let worker =
            tokio::task::spawn_blocking(move || super::captions::capture(&root, audio_stop, tx));
        tokio::spawn(async move {
            while let Some(line) = rx.recv().await {
                if token.is_cancelled() {
                    break;
                }
                let mut text = line.trim().to_owned();
                if bilingual {
                    let mut request = c.request.clone();
                    request.text = text.clone();
                    request.history_limit = Some(0);
                    request.cache = false;
                    let response = engine::translate(&engine, "captions".into(), request, |_| {
                        !token.is_cancelled()
                    })
                    .await;
                    text.push('\n');
                    match response {
                        Ok(result) => text.push_str(value(&result["text"])),
                        Err(error) => text.push_str(&error),
                    }
                }
                let active = token.clone();
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    if !active.is_cancelled() {
                        ui.set_caption(text.into())
                    }
                });
            }
            let result = worker.await.map_err(err).and_then(|r| r);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                if !token.is_cancelled() {
                    ui.set_recording(false);
                    if let Err(e) = result {
                        ui.set_status(e.into())
                    }
                }
            });
        });
        return;
    }
    let op = c.op.clone();
    let page = c.page;
    if ui.get_batch_running() && matches!(op.as_str(), "stop" | "pause" | "clear-jobs") {
        ui.set_batch_control(op.as_str().into());
        ui.set_status(
            if op == "pause" {
                "正在暂停，等待当前分段完成 / Pausing"
            } else {
                "正在终止 / Stopping"
            }
            .into(),
        );
    }
    if op == "restore" {
        if c.selected.is_null() || ui.get_busy() {
            return;
        }
        if let Some(i) = language_index(value(&c.selected["source"])) {
            ui.set_src(i);
        }
        if let Some(i) = language_index(value(&c.selected["target"])) {
            ui.set_dst(i);
        }
        let model = c.selected["requestedModel"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| value(&c.selected["model"]));
        if let Some(instruction) = c.selected["instruction"].as_str() {
            ui.set_instruction(instruction.into());
            let styles = ui.get_style_prompts();
            let index = (0..styles.row_count())
                .find(|i| styles.row_data(*i).is_some_and(|s| s == instruction))
                .unwrap_or(0);
            ui.set_style_index(index as i32);
        }
        if let Some(i) = MODELS.iter().position(|m| *m == model) {
            ui.set_model(i as i32);
        } else if !model.is_empty() && model == ui.get_custom().as_str() {
            ui.set_model(4);
        }
        ui.set_elapsed(
            c.selected["elapsed"]
                .as_u64()
                .filter(|ms| *ms > 0)
                .map(|ms| format!("{:.1}s", ms as f64 / 1000.))
                .unwrap_or_default()
                .into(),
        );
        ui.set_status_kind(1);
        ui.set_status(
            if ui.get_english() {
                "History loaded"
            } else {
                "已载入历史记录"
            }
            .into(),
        );
        ui.set_patch_w(0);
        ui.set_original(value(&c.selected["text"]).into());
        ui.set_translated(value(&c.selected["result"]).into());
        let thumb = value(&c.selected["thumb"]);
        if !thumb.is_empty() {
            let image = c.selected["id"]
                .as_i64()
                .and_then(|id| history::image_preview(&app.engine.store.lock().unwrap(), id))
                .unwrap_or_else(|| thumb.to_string());
            let img = super::pictures::preview(&image);
            if img.size().width > 0 {
                *app.picture.lock().unwrap() = (
                    image,
                    thumb.to_string(),
                    value(&c.selected["imageDigest"]).to_owned(),
                );
                ui.set_picture(img);
                ui.set_attached(true);
            }
        }
        ui.invoke_navigate(0);
        ui.invoke_draft_dirty();
        return;
    }
    let busy = matches!(
        op.as_str(),
        "install"
            | "catalog"
            | "catalog-install"
            | "ext-install-zip"
            | "ext-preflight"
            | "ext-update-all"
            | "ext-uninstall"
            | "csv"
            | "json"
            | "review"
            | "pdf-import"
            | "import-folder"
            | "drop-import"
            | "load-terms"
            | "save-terms"
            | "overlay"
            | "paste-image"
            | "attach"
            | "attach-url"
            | "snip"
            | "selection"
            | "replace"
            | "clipboard"
            | "ocr"
            | "asr"
            | "pdf"
            | "translate"
            | "probe"
            | "run"
            | "warn"
            | "one"
            | "failed"
            | "import"
    );
    if busy {
        if ui.get_busy() {
            return;
        }
        ui.set_busy(true);
        ui.set_batch_running(matches!(op.as_str(), "run" | "failed" | "warn" | "one"));
        ui.set_batch_control("".into());
        if !matches!(op.as_str(), "import" | "pdf-import") {
            ui.set_busy_page(page);
        }
        ui.set_status_kind(0);
        ui.set_elapsed("".into());
        ui.set_status("处理中 / Working…".into());
    }
    // Invalidate old snapshots on navigation and before applying a list mutation.
    let list_op =
        (1..=3).contains(&page) && !matches!(op.as_str(), "export" | "stats" | "proxy" | "clear");
    if list_op {
        ui.set_list_generation(ui.get_list_generation().wrapping_add(1));
    }
    let generation = ui.get_list_generation();
    if matches!(
        op.as_str(),
        "translate" | "replace" | "selection" | "clipboard" | "snip"
    ) {
        if op != "snip" {
            ui.set_patch_w(0)
        }
        ui.set_quick(false);
        ui.set_translated("".into())
    }
    let started = std::time::Instant::now();
    let weak = ui.as_weak();
    tokio::spawn(async move {
        let result = apply(&app, &weak, c).await;
        if result.is_err()
            && let Ok(mut f) = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(app.root.join("native.log"))
        {
            let _ = writeln!(f, "{:?} failed {op}", std::time::SystemTime::now());
        }
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if busy {
                ui.set_busy_page(-1);
                ui.set_batch_running(false);
                ui.set_busy(false)
            }
            let mut data = match result {
                Ok(v) => v,
                Err(e) => {
                    if matches!(op.as_str(), "selection" | "snip" | "clipboard" | "replace") {
                        ui.set_quick(true);
                    }
                    ui.set_status_kind(3);
                    ui.set_status(e.into());
                    return;
                }
            };
            if matches!(op.as_str(), "stats" | "proxy" | "clear") {
                ui.set_online(data["status"] == "ok");
                ui.set_stats(if ui.get_online() {
                    format!(
                        "127.0.0.1:{}    P95 {} ms    Cache {}%   Queue {}",
                        data["port"],
                        data["gate"]["queue_wait_p95_ms"],
                        (data["cache"]["hit_rate"].as_f64().unwrap_or(0.) * 100.).round(),
                        data["gate"]["waiting"]
                    )
                    .into()
                } else {
                    "".into()
                });
                return;
            }
            if matches!(
                op.as_str(),
                "translate" | "replace" | "selection" | "clipboard" | "snip"
            ) {
                ui.set_translated(value(&data["text"]).into());
                ui.set_status_kind(1);
                let tag = if data["cached"] == true {
                    if ui.get_english() {
                        "Cache hit"
                    } else {
                        "缓存命中"
                    }
                } else if data["cacheError"] == true {
                    if ui.get_english() {
                        "Cache write failed"
                    } else {
                        "缓存写入失败"
                    }
                } else {
                    "OK"
                };
                ui.set_status(format!("{} · {}", tag, value(&data["model"])).into());
                ui.set_elapsed(format!("耗时 {:.1}s", started.elapsed().as_secs_f32()).into());
                return;
            }
            if busy {
                ui.set_status_kind(1);
                ui.set_status(
                    match ui.get_batch_control().as_str() {
                        "pause" => "已暂停 / Paused",
                        "stop" => "已终止，保留已完成译文 / Stopped",
                        "clear-jobs" => "队列已清空 / Queue cleared",
                        _ => "完成 / Done",
                    }
                    .into(),
                )
            } else if op == "clear-jobs" {
                ui.set_status("队列已清空 / Queue cleared".into());
            } else if op == "remove-segments" {
                ui.set_status("已移除选段 / Segments removed".into());
            }
            if ui.get_page() != page {
                return;
            }
            if list_op && generation != ui.get_list_generation() {
                if op != "refresh" {
                    ui.invoke_action("refresh".into());
                }
                return;
            }
            if let Some(input) = data["input"].as_str() {
                if op == "pdf" || input.chars().count() > 12000 {
                    ui.set_model(3)
                }
                ui.set_original(input.into());
                ui.set_translated("".into());
                ui.set_page(0);
                return;
            }
            if data["status"].is_string() {
                ui.set_status(value(&data["status"]).into());
                return;
            }
            if data.is_null() {
                return;
            }
            let key = match page {
                1 => "rows",
                2 => "terms",
                3 => "items",
                _ => return,
            };
            let Some(rows) = data[key].as_array() else {
                return;
            };
            if page == 1 {
                ui.set_history_count(data["count"].as_i64().unwrap_or(0) as i32);
                if rows.is_empty() && ui.get_history_page() > 0 {
                    ui.set_history_page((ui.get_history_count() - 1).max(0) / 30);
                    ui.invoke_action("refresh".into());
                    return;
                }
                let items = rows
                    .iter()
                    .map(|r| history_item(r, ui.get_english()))
                    .collect::<Vec<_>>();
                ui.set_selected(-1);
                ui.set_history_detail(false);
                ui.set_segment("".into());
                ui.set_review("".into());
                ui.set_history_items(slint::ModelRc::new(slint::VecModel::from(items)));
                *app.rows.lock().unwrap() = data[key].take();
                return;
            }
            if page == 2
                && let Some(groups) = data["groups"].as_array()
            {
                let names: Vec<String> = groups.iter().map(|g| value(&g[0]).to_string()).collect();
                let active_idx = names
                    .iter()
                    .position(|n| n == ui.get_group_name().as_str())
                    .unwrap_or(0) as i32;
                ui.set_glossary_groups(strings(names));
                ui.set_glossary_group_index(active_idx);
            }
            let disabled = data["groups"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|g| g[1] == false)
                .map(|g| value(&g[0]))
                .collect::<std::collections::HashSet<_>>();
            let mut counts = std::collections::HashMap::new();
            if page == 2 {
                for row in rows.iter().filter(|r| !disabled.contains(value(&r[0]))) {
                    *counts
                        .entry(value(&row[1]).to_lowercase())
                        .or_insert(0usize) += 1;
                }
            }
            let excerpt = |v: &Value| preview_line(value(v));
            ui.set_rows(strings(rows.iter().map(|row| match page {
                2 => format!(
                        "{}{}    {}   →   {}",
                        if disabled.contains(value(&row[0])) {
                            "[Off] "
                        } else if counts
                            .get(&value(&row[1]).to_lowercase())
                            .is_some_and(|n| *n > 1)
                        {
                            if ui.get_english() {
                                "[Conflict] "
                            } else {
                                "[跨组冲突] "
                            }
                        } else {
                            ""
                        },
                        value(&row[0]),
                        value(&row[1]),
                        value(&row[2])
                    ),
                _ => format!(
                    "{}   {}   {}{}\n{}   →   {}",
                    value(&row["label"]),
                    value(&row["status"]),
                    value(&row["error"]),
                    value(&row["warn"]),
                    excerpt(&row["text"]),
                    excerpt(&row["result"])
                ),
            })));
            let preserve_selection = page == 3
                && matches!(
                    op.as_str(),
                    "refresh"
                        | "run"
                        | "warn"
                        | "one"
                        | "failed"
                        | "edit"
                        | "hold"
                        | "resume"
                        | "pause"
                )
                && value(&data["id"]) == ui.get_job_id().as_str()
                && {
                    let previous = app.rows.lock().unwrap();
                    let unit = previous
                        .get(ui.get_selected() as usize)
                        .and_then(|r| r["index"].as_i64());
                    if let Some(index) =
                        unit.and_then(|id| rows.iter().position(|r| r["index"] == id))
                    {
                        ui.set_selected(index as i32);
                        true
                    } else {
                        false
                    }
                };
            if page == 3 {
                let can_remove = !ui.get_pdf_mode()
                    && data["jobs"].as_array().is_some_and(|jobs| {
                        jobs.iter().any(|j| {
                            j["id"] == data["id"] && matches!(value(&j["kind"]), "txt" | "md")
                        })
                    });
                ui.set_can_remove_segments(can_remove);
                let mut marks = vec![false; rows.len()];
                let mut anchor = -1;
                if can_remove && value(&data["id"]) == ui.get_job_id().as_str() {
                    let previous = app.rows.lock().unwrap();
                    let selected: std::collections::HashSet<_> = ui
                        .get_marks()
                        .iter()
                        .enumerate()
                        .filter(|(_, b)| *b)
                        .filter_map(|(i, _)| previous[i]["index"].as_i64())
                        .collect();
                    let prev_anchor = previous
                        .get(ui.get_mark_anchor() as usize)
                        .and_then(|r| r["index"].as_i64());
                    for (i, row) in rows.iter().enumerate() {
                        let index = row["index"].as_i64();
                        marks[i] = index.is_some_and(|id| selected.contains(&id));
                        if prev_anchor == index {
                            anchor = i as i32;
                        }
                    }
                }
                ui.set_mark_anchor(anchor);
                ui.set_marked_count(marks.iter().filter(|b| **b).count() as i32);
                ui.set_marks(std::rc::Rc::new(slint::VecModel::from(marks)).into());
                ui.set_job_id(value(&data["id"]).into());
                if let Some(jobs) = data["jobs"].as_array() {
                    ui.set_jobs(strings(jobs.iter().map(|j| {
                        format!("{}/{}  {}", j["done"], j["total"], value(&j["title"]))
                    })));
                    *app.jobs.lock().unwrap() = data["jobs"].take();
                }
            }
            *app.rows.lock().unwrap() = data[key].take();
            if !preserve_selection {
                ui.set_selected(-1);
                ui.set_review("".into());
                ui.set_segment("".into());
                if page == 3 && ui.get_comparison() && app.rows.lock().unwrap().get(0).is_some() {
                    ui.set_selected(0);
                    ui.invoke_choose(0);
                }
            } else if ui.get_comparison() && (!ui.get_busy() || op != "refresh") {
                ui.invoke_choose(ui.get_selected())
            }
        });
    });
}
