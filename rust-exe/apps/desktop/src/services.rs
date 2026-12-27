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
use slint::{ComponentHandle, Weak};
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
    pub picture: Mutex<String>,
    pub rows: Mutex<Value>,
    pub jobs: Mutex<Value>,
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
    plural: bool,
    past: bool,
    job: String,
    selected: Value,
    keyword: String,
    review: String,
    term: String,
    meaning: String,
    group: String,
    dual: bool,
    online: bool,
    rect: [i32; 4],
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
            instruction: [w.get_style_prompt(), w.get_instruction()]
                .iter()
                .map(|s| s.as_str().trim())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n"),
            endpoint: w.get_endpoint().trim().to_owned(),
            key: w.get_secret().to_string(),
            source_process: if w.get_record_source()
                && matches!(op, "clipboard" | "selection" | "replace")
            {
                super::platform::foreground_name()
            } else {
                String::new()
            },
            stream: w.get_streaming(),
            image: if op == "translate" && w.get_attached() {
                app.picture.lock().unwrap().clone()
            } else {
                String::new()
            },
            group: if !w.get_glossary_on() {
                String::new()
            } else {
                "*".into()
            },
            timeout: s["timeout"].as_u64().unwrap_or(120),
            cache: w.get_cache(),
            days: s["cache_ttl_days"].as_u64().unwrap_or(7) as u32,
            capacity: s["cache_max_rows"].as_u64().unwrap_or(10000) as u32,
            history_limit: Some(s["keep_history"].as_u64().unwrap_or(500) as u32),
            fallback: w.get_fallback(),
            first_seconds: w.get_delay() as u64,
            batch_concurrency: Some(w.get_parallel() as usize),
            temperature: s["temperature"].as_f64().unwrap_or(0.),
            ..Default::default()
        };
        if op == "probe" {
            request.text = "Hello".into();
            request.cache = false;
            request.group.clear();
            request.instruction.clear();
            request.timeout = 20;
        }
        let settings = if matches!(op, "save" | "proxy" | "stats" | "clear") {
            json!({"native_source":w.get_record_source(),"stream":w.get_streaming(),"use_glossary":w.get_glossary_on(),"native_startup":w.get_startup(),"native_tray":w.get_tray_hide(),"native_float":w.get_floating(),"model":if custom{"custom"}else{&request.model},"source_lang":request.source,"target_lang":request.target,
            "active_style":w.get_style_id().to_string(),"instruction":w.get_instruction().to_string(),"theme":if w.get_dark(){"dark"}else{"light"},"ui_language":if w.get_english(){"en"}else{"zh"},
            "cache_enabled":w.get_cache(),"fallback_enabled":w.get_fallback(),"fallback_first_token":w.get_delay(),
            "batch_concurrency":w.get_parallel(),"autostart_proxy":w.get_auto_start(),"proxy_port":w.get_port(),
            "native_proxy_backup":w.get_use_backup(),"fallback_api_base":request.endpoint,"fallback_model":w.get_custom().to_string()})
        } else {
            Value::Null
        };
        let selected = if matches!(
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
            plural: w.get_plural(),
            past: w.get_past(),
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
fn save_document(snapshot: &Value, dual: bool) -> Result<(), String> {
    let job = snapshot["jobs"]
        .as_array()
        .and_then(|jobs| jobs.iter().find(|j| j["id"] == snapshot["id"]))
        .ok_or("请选择任务")?;
    let kind = value(&job["kind"]);
    if kind == "pdf" {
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
async fn import_files(app: &App, r: &Request, pdf: bool) -> Result<String, String> {
    let paths = tokio::task::spawn_blocking(move || {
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
        if matches!(
            kind.as_str(),
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp"
        ) {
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

async fn apply(app: &App, ui: &Weak<Desktop>, mut c: Command) -> Result<Value, String> {
    let op = c.op.as_str();
    match op {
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
                *app.picture.lock().unwrap() = value(&item["image"]).into();
                let thumb = value(&item["meta"]["thumb"]).to_owned();
                let _ = ui.upgrade_in_event_loop(move |w| {
                    w.set_picture(super::pictures::preview(&thumb));
                    w.set_attached(true);
                });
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
                    use windows::ApplicationModel::DataTransfer::Clipboard;
                    let text = Clipboard::GetContent()
                        .and_then(|c| c.GetTextAsync()?.join())
                        .map_err(err)?;
                    (0, text.to_string())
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
            c.job = app.active_job.lock().unwrap().clone();
            if c.job.is_empty() {
                return Ok(Value::Null);
            }
            return batch::jobs(&app.engine, &app.queue, json!({"op":"stop","id":c.job})).await;
        }
        "proxy" | "stats" | "clear" => {
            let op = if op == "proxy" {
                if c.online { "stop" } else { "start" }
            } else {
                op
            };
            let s = &app.settings;
            let allow = c.settings["native_proxy_backup"] == true;
            let cfg=serde_json::from_value(json!({"port":c.settings["proxy_port"],"rate":s["proxy_qps"].as_f64().unwrap_or(3.),
                "capacity":if s["proxy_cache"]==false{0}else{s["proxy_cache_size"].as_u64().unwrap_or(2000)},
                "concurrency":s["proxy_max_concurrency"].as_u64().unwrap_or(4),"fallback":s["proxy_fallback"]!=false,
                "glossary":s["proxy_inject_glossary"]!=false,"firstSeconds":c.request.first_seconds,
                "endpoint":if allow{c.request.endpoint}else{String::new()},"key":if allow{c.request.key}else{String::new()},
                "model":c.settings["fallback_model"]})).map_err(err)?;
            return proxy::proxy(&app.server, &app.engine, op.into(), Some(cfg)).await;
        }
        _ => {}
    }
    match c.page {
        1 => history::history(
            &app.engine,
            if op == "purge" { "clear" } else { op }.into(),
            c.selected["id"].as_i64().unwrap_or(0),
            c.keyword,
            c.history_page,
        ),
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
                "import" | "pdf-import" => {
                    if op == "pdf-import" {
                        c.request.model = LONG.into();
                        c.request.custom = false;
                    }
                    let id = import_files(app, &c.request, op == "pdf-import").await?;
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
                    let result = batch::run_job(
                        &app.engine,
                        &app.queue,
                        c.job.clone(),
                        mode,
                        c.request,
                        |e| {
                            let index = e["index"].as_u64().unwrap_or(0) + 1;
                            let progress = format!("#{}  {}", index, value(&e["delta"]));
                            let start = e["start"] == true;
                            let delta = value(&e["delta"]).to_owned();
                            let end = e["end"] == true;
                            ui.upgrade_in_event_loop(move |w| {
                                w.set_status(progress.into());
                                if w.get_page() == 3 && w.get_comparison() {
                                    if start && (w.get_selected() < 0 || w.get_parallel() == 1) {
                                        w.set_selected(index as i32 - 1);
                                        w.invoke_choose(index as i32 - 1);
                                    }
                                    if w.get_selected() == index as i32 - 1 {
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
            let mut data=batch::jobs(&app.engine,&app.queue,json!({"op":op,"id":c.job,"index":c.selected["index"],"label":c.selected["label"],"result":c.review})).await?;
            if c.pdf_mode {
                data["jobs"]
                    .as_array_mut()
                    .ok_or("任务列表无效")?
                    .retain(|v| v["kind"] == "pdf" && v["model"] == LONG);
            }
            if c.job.is_empty() && data["jobs"][0]["id"].is_string() {
                let jobs = data["jobs"].take();
                data = batch::jobs(
                    &app.engine,
                    &app.queue,
                    json!({"op":"list","id":jobs[0]["id"]}),
                )
                .await?;
                data["jobs"] = jobs;
            }
            Ok(data)
        }
        _ => Ok(Value::Null),
    }
}

pub fn dispatch(app: Arc<App>, ui: &Desktop, c: Command) {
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
    if op == "restore" {
        ui.set_original(value(&c.selected["text"]).into());
        ui.set_translated(value(&c.selected["result"]).into());
        ui.set_page(0);
        return;
    }
    let busy = matches!(
        op.as_str(),
        "install"
            | "csv"
            | "json"
            | "review"
            | "pdf-import"
            | "load-terms"
            | "save-terms"
            | "attach"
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
        if !matches!(op.as_str(), "import" | "pdf-import") {
            ui.set_busy_page(page);
        }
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
                ui.set_busy(false)
            }
            let mut data = match result {
                Ok(v) => v,
                Err(e) => {
                    if matches!(op.as_str(), "selection" | "snip" | "clipboard" | "replace") {
                        ui.set_quick(true);
                    }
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
                ui.set_status(
                    format!(
                        "{} · {}",
                        value(&data["model"]),
                        if data["cached"] == true {
                            "Cache"
                        } else {
                            "OK"
                        }
                    )
                    .into(),
                );
                return;
            }
            if busy {
                ui.set_status("完成 / Done".into())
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
                    ui.set_history_page(ui.get_history_page() - 1);
                    ui.invoke_action("refresh".into());
                    return;
                }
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
            let excerpt = |v: &Value| value(v).chars().take(160).collect::<String>();
            ui.set_rows(strings(rows.iter().map(|row| match page {
                1 => format!(
                    "{}   {}   {}\n{}   →   {}",
                    value(&row["process"]),
                    value(&row["ts"]),
                    value(&row["model"]),
                    excerpt(&row["text"]),
                    excerpt(&row["result"])
                ),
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
                && rows.get(ui.get_selected() as usize).is_some();
            if page == 3 {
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
