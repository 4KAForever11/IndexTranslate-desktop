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
    engine: Arc<Engine>,
    root: PathBuf,
    pub settings: Value,
    pub rows: Mutex<Value>,
    pub jobs: Mutex<Value>,
    queue: batch::Queue,
    server: proxy::Server,
    save: Mutex<()>,
    active_job: Mutex<String>,
}
impl App {
    pub fn new(engine: Arc<Engine>, root: PathBuf, settings: Value) -> Self {
        Self {
            engine,
            root,
            settings,
            rows: Mutex::default(),
            jobs: Mutex::default(),
            queue: Default::default(),
            server: Default::default(),
            save: Mutex::default(),
            active_job: Mutex::default(),
        }
    }
}
pub struct Command {
    op: String,
    page: i32,
    history_page: u32,
    request: Request,
    settings: Value,
    job: String,
    selected: Value,
    keyword: String,
    review: String,
    term: String,
    meaning: String,
    group: String,
    dual: bool,
    online: bool,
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
            text: w.get_original().to_string(),
            model,
            custom,
            source: lang(w.get_src()),
            target: lang(w.get_dst()),
            instruction: w.get_instruction().to_string(),
            endpoint: w.get_endpoint().trim().to_owned(),
            key: w.get_secret().to_string(),
            stream: s["stream"] != false,
            group: if s["use_glossary"] == false {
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
        let settings = json!({"model":if custom{"custom"}else{&request.model},"source_lang":request.source,"target_lang":request.target,
            "instruction":request.instruction,"theme":if w.get_dark(){"dark"}else{"light"},"ui_language":if w.get_english(){"en"}else{"zh"},
            "cache_enabled":w.get_cache(),"fallback_enabled":w.get_fallback(),"fallback_first_token":w.get_delay(),
            "batch_concurrency":w.get_parallel(),"autostart_proxy":w.get_auto_start(),"proxy_port":w.get_port(),
            "native_proxy_backup":w.get_use_backup(),"fallback_api_base":request.endpoint,"fallback_model":w.get_custom().to_string()});
        let selected = app
            .rows
            .lock()
            .unwrap()
            .get(w.get_selected() as usize)
            .cloned()
            .unwrap_or_default();
        Self {
            op: op.into(),
            page: w.get_page(),
            history_page: w.get_history_page().max(0) as u32,
            request,
            settings,
            job: w.get_job_id().to_string(),
            selected,
            keyword: w.get_keyword().to_string(),
            review: w.get_review().to_string(),
            term: w.get_term().to_string(),
            meaning: w.get_meaning().to_string(),
            group: w.get_group_name().to_string(),
            dual: w.get_dual(),
            online: w.get_online(),
        }
    }
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn save_document(snapshot: &Value, dual: bool) -> Result<(), String> {
    let job = snapshot["jobs"]
        .as_array()
        .and_then(|jobs| jobs.iter().find(|j| j["id"] == snapshot["id"]))
        .ok_or("请选择任务")?;
    let kind = value(&job["kind"]);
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
    } else if matches!(kind, "markdown" | "subtitle" | "json_i18n" | "pdf") {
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
    let Some(path) = rfd::FileDialog::new()
        .set_file_name(format!("translated.{kind}"))
        .save_file()
    else {
        return Ok(());
    };
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or("无效路径")?).map_err(err)?;
    tmp.write_all(output.as_bytes()).map_err(err)?;
    tmp.as_file().sync_all().map_err(err)?;
    tmp.persist(path).map_err(err)?;
    Ok(())
}
async fn import_files(app: &App, r: &Request) -> Result<String, String> {
    let paths = tokio::task::spawn_blocking(|| {
        rfd::FileDialog::new()
            .add_filter(
                "Documents + Images",
                &[
                    "md", "srt", "vtt", "txt", "json", "jpg", "jpeg", "png", "gif", "webp", "bmp",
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
        let long = r.model == LONG;
        let (original, items) = tokio::task::spawn_blocking(move || {
            if fs::metadata(&path).map_err(err)?.len() > 32 * 1024 * 1024 {
                return Err("文件超过 32 MB".to_owned());
            }
            let text = decode(&fs::read(path).map_err(err)?)?;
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
        "translate" | "probe" => {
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
            op.into(),
            c.selected["id"].as_i64().unwrap_or(0),
            c.keyword,
            c.history_page,
        ),
        2 => {
            let mut store = app.engine.store.lock().unwrap();
            if op == "term" {
                if c.term.trim().is_empty()
                    || c.meaning.trim().is_empty()
                    || c.group.trim().is_empty()
                {
                    return Err("请填写分组、术语与译法".into());
                }
                let groups = store.snapshot().map_err(err)?;
                if !groups["groups"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|g| g["name"] == c.group)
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
                        entries: vec![(c.term, c.meaning)],
                        plural: false,
                        past: false,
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
                "import" => c.job = import_files(app, &c.request).await?,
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
                            let end = e["end"] == true;
                            ui.upgrade_in_event_loop(move |w| {
                                w.set_status(progress.into());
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
            if c.job.is_empty() && data["jobs"][0]["id"].is_string() {
                data = batch::jobs(
                    &app.engine,
                    &app.queue,
                    json!({"op":"list","id":data["jobs"][0]["id"]}),
                )
                .await?;
            }
            Ok(data)
        }
        _ => Ok(Value::Null),
    }
}

pub fn dispatch(app: Arc<App>, ui: &Desktop, c: Command) {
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
        "translate" | "probe" | "run" | "warn" | "one" | "failed" | "import"
    );
    if busy {
        if ui.get_busy() {
            return;
        }
        ui.set_busy(true);
        if op != "import" {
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
    if op == "translate" {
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
            let data = match result {
                Ok(v) => v,
                Err(e) => {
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
            if op == "translate" {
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
            ui.set_rows(strings(rows.iter().map(|row| match page {
                1 => format!(
                    "{}   {}\n{}   →   {}",
                    value(&row["ts"]),
                    value(&row["model"]),
                    value(&row["text"]),
                    value(&row["result"])
                ),
                2 => format!(
                    "{}    {}   →   {}",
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
                    value(&row["text"]),
                    value(&row["result"])
                ),
            })));
            let preserve_selection = page == 3
                && op == "refresh"
                && value(&data["id"]) == ui.get_job_id().as_str()
                && rows.get(ui.get_selected() as usize).is_some();
            if page == 3 {
                ui.set_job_id(value(&data["id"]).into());
                if let Some(jobs) = data["jobs"].as_array() {
                    ui.set_jobs(strings(jobs.iter().map(|j| {
                        format!("{}/{}  {}", j["done"], j["total"], value(&j["title"]))
                    })));
                    *app.jobs.lock().unwrap() = data["jobs"].clone();
                }
            }
            *app.rows.lock().unwrap() = data[key].clone();
            if !preserve_selection {
                ui.set_selected(-1);
                ui.set_review("".into());
            }
        });
    });
}
