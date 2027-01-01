#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![recursion_limit = "256"]
mod captions;
mod extensions;
#[cfg(windows)]
mod hotkeys;
mod layout;
mod maintenance;
mod pdf;
mod pictures;
#[cfg(windows)]
mod platform;
mod remote;
mod review;
mod services;
mod snip;
mod update;
mod view;
use index_core::{engine::Engine, profile, prompt::MODELS, store::Store};
use serde_json::{Value, json};
use services::{App, Command};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{env, fs, path::PathBuf, sync::Arc, time::Duration};
use view::{Desktop, Tray};

fn strings(items: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    std::rc::Rc::new(VecModel::from(
        items
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
    .into()
}
fn value(s: &Value) -> &str {
    s.as_str().unwrap_or_default()
}
fn catalog() -> &'static Value {
    static CATALOG: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    CATALOG.get_or_init(|| serde_json::from_str(include_str!("../../../src/catalog.json")).unwrap())
}
fn reload_styles(w: &Desktop, p: &Value) {
    let catalog = catalog();
    let mut styles = catalog["styles"].as_array().unwrap().clone();
    styles.extend(p["styles"].as_array().into_iter().flatten().cloned());
    let column = |key: &str| strings(styles.iter().map(|v| value(&v[key]).to_string()));
    w.set_style_names(column("name"));
    w.set_style_ids(column("id"));
    w.set_style_prompts(column("text"));
    w.set_style_index(
        styles
            .iter()
            .position(|v| v["id"] == p["active_style"])
            .unwrap_or(0) as i32,
    );
}

fn restore(w: &Desktop, p: &Value, langs: &[Value]) {
    let lang = |key: &str, default: i32| {
        langs
            .iter()
            .position(|pair| pair[0] == p[key])
            .map_or(default, |i| i as i32)
    };
    reload_styles(w, p);
    w.set_record_source(p["native_source"] == true);
    w.set_streaming(p["stream"] != false);
    w.set_glossary_on(p["use_glossary"] != false);
    w.set_startup(p["native_startup"] == true);
    w.set_tray_hide(p["native_tray"] == true);
    w.set_floating(p["native_float"] != false);
    w.set_pin(p["always_on_top"] == true);
    w.set_capture_target(if p["capture_target"] == "main" { 1 } else { 0 });
    w.set_temperature(
        format!(
            "{:.1}",
            p["temperature"].as_f64().unwrap_or(0.0).clamp(0.0, 2.0)
        )
        .into(),
    );
    w.set_src(lang("source_lang", 0));
    w.set_dst(lang("target_lang", 1));
    w.set_model(
        MODELS
            .iter()
            .position(|m| p["model"] == *m)
            .map_or(if p["model"] == "custom" { 4 } else { 0 }, |i| i as i32),
    );
    w.set_instruction(value(&p["instruction"]).into());
    w.set_api_base(value(&p["api_base"]).into());
    w.set_timeout_sec(p["timeout"].as_i64().unwrap_or(120).clamp(10, 300) as i32);
    w.set_cache_ttl(p["cache_ttl_days"].as_i64().unwrap_or(7).clamp(1, 90) as i32);
    w.set_keep_history(p["keep_history"].as_i64().unwrap_or(500).clamp(0, 5000) as i32);
    w.set_dark(p["theme"] == "dark");
    w.set_english(p["ui_language"] == "en");
    w.set_cache(p["cache_enabled"] != false);
    w.set_fallback(p["fallback_enabled"] != false);
    w.set_auto_start(p["autostart_proxy"] != false);
    w.set_use_backup(p["native_proxy_backup"] == true);
    w.set_port(p["proxy_port"].as_i64().unwrap_or(8080).clamp(1, 65535) as i32);
    w.set_proxy_concurrency(
        p["proxy_max_concurrency"]
            .as_i64()
            .unwrap_or(4)
            .clamp(1, 32) as i32,
    );
    w.set_proxy_qps(
        format!(
            "{:.1}",
            p["proxy_qps"].as_f64().unwrap_or(3.0).clamp(0.0, 30.0)
        )
        .into(),
    );
    w.set_proxy_cache(p["proxy_cache"] != false);
    w.set_proxy_cache_size(
        p["proxy_cache_size"]
            .as_i64()
            .unwrap_or(2000)
            .clamp(0, 50000) as i32,
    );
    w.set_proxy_glossary(p["proxy_inject_glossary"] != false);
    w.set_proxy_fallback(p["proxy_fallback"] != false);
    w.set_parallel(p["batch_concurrency"].as_i64().unwrap_or(1).clamp(1, 3) as i32);
    w.set_rate_concurrency(p["rate_max_concurrency"].as_i64().unwrap_or(3).clamp(1, 8) as i32);
    w.set_rate_interval(
        format!(
            "{:.2}",
            p["rate_min_interval"]
                .as_f64()
                .unwrap_or(0.25)
                .clamp(0.0, 3.0)
        )
        .into(),
    );
    w.set_delay(
        p["fallback_first_token"]
            .as_i64()
            .unwrap_or(5)
            .clamp(0, 600) as i32,
    );
    w.set_endpoint(value(&p["fallback_api_base"]).into());
    w.set_custom(value(&p["fallback_model"]).into());
    let hk = |key: &str, default: &str| {
        let s = value(&p[key]).trim();
        if s.is_empty() { default } else { s }.to_string()
    };
    w.set_shot_hotkey(hk("shot_hotkey", "Ctrl+Alt+F6").into());
    w.set_popup_hotkey(hk("popup_hotkey", "Ctrl+Alt+F7").into());
    w.set_popup_enabled(p["popup_enabled"] != false);
    w.set_replace_hotkey(hk("replace_hotkey", "Ctrl+Alt+F8").into());
    w.set_replace_enabled(p["replace_enabled"] != false);
    w.set_show_hotkey(hk("show_hotkey", "Ctrl+Alt+F9").into());
    if let Some(draft) = p["draft_text"].as_str()
        && !draft.is_empty()
    {
        w.set_original(draft.into());
    }
    if let Some(inst) = p["draft_instruction"].as_str()
        && !inst.is_empty()
        && w.get_instruction().is_empty()
    {
        w.set_instruction(inst.into());
    }
    #[cfg(windows)]
    if let Ok(cipher) = serde_json::from_value::<Vec<u8>>(p["native_dpapi"].clone())
        && let Ok(data) = platform::protect(&cipher, true)
        && let Ok(key) = String::from_utf8(data)
    {
        w.set_secret(key.into());
    }
}

#[derive(Clone)]
struct HotkeyConfig {
    shot: String,
    popup: String,
    popup_enabled: bool,
    replace: String,
    replace_enabled: bool,
    show: String,
}

impl HotkeyConfig {
    fn from_ui(w: &Desktop) -> Self {
        Self {
            shot: w.get_shot_hotkey().to_string(),
            popup: w.get_popup_hotkey().to_string(),
            popup_enabled: w.get_popup_enabled(),
            replace: w.get_replace_hotkey().to_string(),
            replace_enabled: w.get_replace_enabled(),
            show: w.get_show_hotkey().to_string(),
        }
    }
}

fn save_draft(ui: &Desktop, app: &App) {
    let text: String = ui.get_original().chars().take(96_000).collect();
    let instruction = ui.get_instruction().to_string();
    let _guard = app.save.lock().unwrap();
    let _ = profile::save(
        &app.root,
        &json!({
            "draft_text": text,
            "draft_instruction": instruction
        }),
    );
}

fn super_clipboard_external() -> bool {
    unsafe {
        let owner = windows_sys::Win32::System::DataExchange::GetClipboardOwner();
        let mut pid = 0;
        windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(owner, &mut pid);
        pid != std::process::id()
    }
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    if env::args().nth(1).as_deref() == Some("--apply-native") {
        return update::helper();
    }
    if env::args().nth(1).as_deref() == Some("--worker-v1") {
        return extensions::worker();
    }
    #[cfg(windows)]
    let _instance = match platform::Instance::acquire("Local\\IndexTranslateRustPreview") {
        Ok(handle) => handle,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            platform::signal(true)?;
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    };
    let live = env::args().any(|s| s == "--smoke-test-live");
    let testing = live || env::args().any(|s| s == "--smoke-test");
    let ephemeral = if testing {
        Some(tempfile::tempdir_in(env::current_exe()?.parent().unwrap())?)
    } else {
        None
    };
    let local = env::var_os("LOCALAPPDATA")
        .or_else(|| env::var_os("APPDATA"))
        .map(PathBuf::from);
    let base = profile::directory(
        env::var_os("INDEX_TRANSLATE_HOME").map(PathBuf::from),
        local,
    );
    // During development, an existing production profile is only opened by explicit choice.
    let mut root = if let Some(dir) = &ephemeral {
        dir.path().to_owned()
    } else if env::var_os("INDEX_TRANSLATE_HOME").is_some()
        || env::args().any(|s| s == "--legacy-profile")
    {
        base
    } else {
        base.with_file_name("IndexTranslateRustPreview")
    };
    if fs::create_dir_all(&root).is_err() && root.ends_with("IndexTranslateRustPreview") {
        root = env::current_exe()?.with_file_name("IndexTranslateRustPreview");
        fs::create_dir_all(&root)?;
    }
    let dir = root.clone();
    let storage = std::thread::spawn(move || {
        let prefs = profile::load(&dir).map_err(|e| e.to_string())?;
        Store::open(Some(&dir))
            .map_err(|e| e.to_string())
            .and_then(|s| Engine::new(s).map_err(|e| e.to_string()))
            .map(|engine| (engine, prefs))
    });
    let w = Desktop::new()?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let catalog = catalog();
    let mut langs = vec![json!(["auto", "自动检测"])];
    langs.extend(catalog["languages"].as_array().unwrap().iter().cloned());
    let (engine, prefs) = storage.join().map_err(|_| "存储初始化失败")??;
    let engine = Arc::new(engine);
    let _runtime = runtime.enter();
    let mut state = App::new(engine, root, prefs);
    w.set_languages(strings(langs.iter().map(|v| value(&v[1]).to_owned())));
    restore(&w, &state.settings, &langs);
    if let Some(settings) = state.settings.as_object_mut() {
        settings.remove("draft_text");
        settings.remove("draft_instruction");
    }
    let app = Arc::new(state);
    let langs = Arc::new(langs);
    maintenance::bind(&w, app.clone(), langs.clone());
    w.set_data_dir(app.root.display().to_string().into());

    // Debounced draft auto-save (500ms)
    let draft_timer = std::rc::Rc::new(slint::Timer::default());
    {
        let timer = draft_timer.clone();
        let weak = w.as_weak();
        let draft_app = app.clone();
        w.on_draft_dirty(move || {
            let weak = weak.clone();
            let draft_app = draft_app.clone();
            timer.start(
                slint::TimerMode::SingleShot,
                Duration::from_millis(500),
                move || {
                    if let Some(ui) = weak.upgrade() {
                        save_draft(&ui, &draft_app);
                    }
                },
            );
        });
    }

    // Live glossary inflection preview
    {
        let weak = w.as_weak();
        w.on_term_changed(move || {
            if let Some(ui) = weak.upgrade() {
                let term = ui.get_term();
                let preview = if !ui.get_plural() && !ui.get_past() {
                    String::new()
                } else if let Some((pl, pa)) = index_core::store::forms(term.trim()) {
                    let mut parts = Vec::new();
                    if ui.get_plural() {
                        parts.push(format!("复数: {pl}"));
                    }
                    if ui.get_past() {
                        parts.push(format!("过去式: {pa}"));
                    }
                    parts.join(" · ")
                } else if !term.trim().is_empty() {
                    "（仅英文单词自动生成词形）".into()
                } else {
                    String::new()
                };
                ui.set_inflection_preview(preview.into());
            }
        });
    }

    // Dynamic hotkey channel
    #[cfg(windows)]
    let (hk_tx, hk_rx) = std::sync::mpsc::channel::<hotkeys::Request>();
    #[cfg(windows)]
    hotkeys::bind(&w);

    let tray = Tray::new()?;
    let weak = w.as_weak();
    tray.on_restore(move || {
        if let Some(w) = weak.upgrade() {
            let _ = w.show();
            w.window().set_minimized(false);
        }
    });
    let weak = w.as_weak();
    tray.on_selection(move || {
        if let Some(w) = weak.upgrade()
            && !w.get_busy()
        {
            w.invoke_action("selection".into());
        }
    });
    let weak = w.as_weak();
    tray.on_snip(move || {
        if let Some(w) = weak.upgrade()
            && !w.get_busy()
        {
            w.invoke_action("select".into());
        }
    });
    let weak = w.as_weak();
    tray.on_toggle_proxy(move || {
        if let Some(w) = weak.upgrade() {
            w.invoke_action("proxy".into());
        }
    });
    tray.on_exit_app(|| {
        let _ = slint::quit_event_loop();
    });
    let weak = w.as_weak();
    let close_app = app.clone();
    w.window().on_close_requested(move || {
        if let Some(w) = weak.upgrade() {
            save_draft(&w, &close_app);
            w.set_hotkey_slot(0);
            if w.get_tray_hide() {
                if w.get_recording() {
                    w.invoke_action("captions".into());
                }
                close_app.engine.store.lock().unwrap().shrink_memory();
                return slint::CloseRequestResponse::HideWindow;
            }
        }
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });
    let weak = w.as_weak();
    let service = app.clone();
    #[cfg(windows)]
    let hk_sender = hk_tx.clone();
    w.on_has_image(platform::has_image);
    let search_window = w.as_weak();
    let search_timer = slint::Timer::default();
    w.on_search_history(move |immediate| {
        let weak = search_window.clone();
        search_timer.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(if immediate { 0 } else { 220 }),
            move || {
                if let Some(ui) = weak.upgrade() && ui.get_page() == 1 {
                    ui.set_history_page(0);
                    ui.invoke_action("refresh".into());
                }
            },
        );
    });
    w.on_action(move |op| {
        if let Some(ui) = weak.upgrade() {
            if op == "swap" {
                let src = ui.get_src();
                ui.set_src(ui.get_dst());
                ui.set_dst(src);
                return;
            }
            if op == "select-group" {
                let idx = ui.get_glossary_group_index();
                if idx >= 0
                    && let Some(name) = slint::Model::row_data(&ui.get_glossary_groups(), idx as usize)
                {
                    ui.set_group_name(name);
                }
                return;
            }
            if op == "style-save" {
                let name = ui.get_edit_style_name().trim().to_string();
                let prompt = ui.get_edit_style_prompt().trim().to_string();
                if name.is_empty() {
                    ui.set_status("请填写风格名称 / Enter style name".into());
                    return;
                }
                let _guard = service.save.lock().unwrap();
                let mut prefs = profile::load(&service.root).unwrap_or_else(|_| json!({}));
                let mut custom_styles: Vec<Value> = prefs["styles"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                let id = format!(
                    "custom-{}",
                    name.chars()
                        .map(|c| if c.is_alphanumeric() { c } else { '_' })
                        .collect::<String>()
                );
                if let Some(existing) = custom_styles.iter_mut().find(|v| v["name"] == name || v["id"] == id) {
                    existing["name"] = json!(name);
                    existing["text"] = json!(prompt);
                } else {
                    custom_styles.push(json!({"id": id, "name": name, "text": prompt}));
                }
                prefs["styles"] = json!(custom_styles);
                prefs["active_style"] = json!(id);
                if let Err(e) = profile::save(
                    &service.root,
                    &json!({"styles": prefs["styles"], "active_style": prefs["active_style"]}),
                ) {
                    ui.set_status(e.to_string().into());
                    return;
                }
                reload_styles(&ui, &prefs);
                ui.set_edit_style_name("".into());
                ui.set_edit_style_prompt("".into());
                ui.set_show_style_editor(false);
                ui.set_status("自定义风格已保存 / Style saved".into());
                return;
            }
            if op == "style-delete" {
                let current_id = ui.get_style_id().to_string();
                let builtin = self::catalog()["styles"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v["id"] == current_id);
                if builtin {
                    ui.set_status("内置风格不可删除 / Built-in style cannot be deleted".into());
                    return;
                }
                let _guard = service.save.lock().unwrap();
                let mut prefs = profile::load(&service.root).unwrap_or_else(|_| json!({}));
                let mut custom_styles: Vec<Value> = prefs["styles"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                custom_styles.retain(|v| v["id"] != current_id);
                prefs["styles"] = json!(custom_styles);
                prefs["active_style"] = json!("plain");
                if let Err(e) = profile::save(
                    &service.root,
                    &json!({"styles": prefs["styles"], "active_style": "plain"}),
                ) {
                    ui.set_status(e.to_string().into());
                    return;
                }
                reload_styles(&ui, &prefs);
                ui.set_status("已删除自定义风格 / Style deleted".into());
                return;
            }
            #[cfg(windows)]
            if matches!(op.as_str(), "apply-hotkeys" | "save") {
                let applied = hotkeys::submit(&ui, &hk_sender);
                if !applied || op == "apply-hotkeys" { return; }
            }
            if matches!(op.as_str(), "copy" | "copy-history" | "copy-proxy-url" | "paste") {
                #[cfg(windows)]
                {
                    if op == "paste" && platform::has_image() {
                        if ui.get_model() == 3 {
                            ui.set_status_kind(2);
                            ui.set_status("长文模型不支持图片，请切换模型".into());
                            return;
                        }
                        let command = Command::capture(&ui, "paste-image", &langs, &service);
                        services::dispatch(service.clone(), &ui, command);
                        return;
                    }
                    let result = if op == "paste" {
                        platform::clipboard_text().map(|text| {
                            ui.set_original(text.into());
                            ui.invoke_draft_dirty();
                        })
                    } else {
                        let text = if op == "copy" {
                            ui.get_translated().to_string()
                        } else if op == "copy-proxy-url" {
                            format!("http://127.0.0.1:{}/v1", ui.get_port())
                        } else {
                            value(&service.rows.lock().unwrap()[ui.get_selected() as usize]["result"])
                                .to_string()
                        };
                        platform::set_clipboard_text(&text)
                    };
                    match result {
                        Ok(()) => {
                            ui.set_status_kind(1);
                            ui.set_status("剪贴板已更新 / Clipboard OK".into());
                        }
                        Err(e) => {
                            ui.set_status_kind(2);
                            ui.set_status(e.into());
                        }
                    }
                }
                return;
            }
            if matches!(op.as_str(), "project" | "data-dir" | "releases" | "service-home") {
                let mut cmd = std::process::Command::new("explorer.exe");
                match op.as_str() {
                    "project" => cmd.arg("https://github.com/4KAForever11/IndexTranslate-desktop/tree/rust-rewrite"),
                    "releases" => {
                        cmd.arg(concat!("https://github.com/4KAForever11/IndexTranslate-desktop/releases/tag/rust-v", env!("CARGO_PKG_VERSION")))
                    }
                    "service-home" => cmd.arg("https://index-translate.bilibili.com"),
                    _ => cmd.arg(&service.root),
                };
                if let Err(e) = cmd.spawn() {
                    ui.set_status(e.to_string().into())
                }
                return;
            }
            if op == "remove-segments" {
                let count = ui.get_marked_count();
                let description = if ui.get_english() {
                    format!("Remove {count} segments and their translations from the job and export? Removing every segment deletes the job. The source file is unchanged.")
                } else {
                    format!("移除选中的 {count} 段及译文？导出时将省略这些段落，移除全部分段会删除任务。源文件不变。")
                };
                let command = Command::capture(&ui, op.as_str(), &langs, &service);
                if count > 0 && rfd::MessageDialog::new()
                    .set_title("IndexTranslate").set_description(description)
                    .set_buttons(rfd::MessageButtons::YesNo).show() == rfd::MessageDialogResult::Yes {
                    services::dispatch(service.clone(), &ui, command);
                }
                return;
            }
            if (op == "purge" || op == "clear-jobs" || (op == "delete" && ui.get_page() == 3) || op == "ext-uninstall")
                && rfd::MessageDialog::new()
                    .set_title("IndexTranslate")
                    .set_description(if op == "purge" {
                        "清空所有历史记录？ / Clear all history?"
                    } else if op == "clear-jobs" {
                        "终止并清空全部批量任务及译文？ / Stop and clear all batch jobs?"
                    } else if op == "ext-uninstall" {
                        "卸载所选扩展？ / Uninstall selected extension?"
                    } else {
                        "删除当前任务及译文？ / Delete job and translations?"
                    })
                    .set_buttons(rfd::MessageButtons::YesNo)
                    .show()
                    != rfd::MessageDialogResult::Yes
            {
                return;
            }
            if op == "detach"
                || matches!(
                    op.as_str(),
                    "restore"
                        | "snip"
                        | "clipboard"
                        | "selection"
                        | "replace"
                        | "pdf"
                        | "asr"
                        | "ocr"
                )
            {
                if op != "detach" {
                    ui.set_pdf_mode(false);
                }
                ui.set_attached(false);
                ui.set_picture(Default::default());
                *service.picture.lock().unwrap() = Default::default();
                if op == "detach" {
                    return;
                }
            }
            if op == "select" {
                ui.set_quick(false);
                if let Err(e) = snip::select(&ui) {
                    ui.set_status(e.to_string().into())
                }
                return;
            }
            if op == "refresh" && !(1..=3).contains(&ui.get_page()) && ui.get_page() != 5 {
                *service.rows.lock().unwrap() = Value::Null;
                *service.jobs.lock().unwrap() = Value::Null;
                ui.set_jobs(Default::default());
                ui.set_preview(Default::default());
                service.engine.store.lock().unwrap().shrink_memory();
                return;
            }
            let command = Command::capture(&ui, op.as_str(), &langs, &service);
            services::dispatch(service.clone(), &ui, command);
        }
    });
    let weak = w.as_weak();
    let service = app.clone();
    let units = service.clone();
    w.on_find_unit(move |index| {
        units
            .rows
            .lock()
            .unwrap()
            .as_array()
            .and_then(|rows| {
                rows.binary_search_by_key(&(index as i64), |r| r["index"].as_i64().unwrap_or(-1))
                    .ok()
            })
            .map_or(-1, |i| i as i32)
    });
    w.on_choose(move |i| {
        if let Some(ui) = weak.upgrade() {
            let rows = service.rows.lock().unwrap();
            let Some(row) = rows.get(i as usize) else {
                return;
            };
            if ui.get_page() == 2 {
                ui.set_group_name(value(&row[0]).into());
                ui.set_term(value(&row[1]).into());
                ui.set_meaning(value(&row[2]).into());
            } else {
                ui.set_segment(value(&row["text"]).into());
                ui.set_review(value(&row["result"]).into());
                if ui.get_page() == 3 {
                    ui.set_preview(pictures::preview(value(&row["meta"]["thumb"])));
                }
            }
        }
    });
    let weak = w.as_weak();
    let shutdown = app.clone();
    let mark_ui = w.as_weak();
    w.on_mark_unit(move |row, range| {
        use slint::Model;
        let Some(ui) = mark_ui.upgrade() else { return };
        let marks = ui.get_marks();
        let anchor = ui.get_mark_anchor();
        if row < 0 || row as usize >= marks.row_count() { return; }
        if range && anchor >= 0 {
            for i in anchor.min(row)..=anchor.max(row) {
                marks.set_row_data(i as usize,true);
            }
        } else {
            marks.set_row_data(row as usize,!marks.row_data(row as usize).unwrap_or(false));
            ui.set_mark_anchor(row);
        }
        ui.set_marked_count(marks.iter().filter(|b| *b).count() as i32);
    });
    w.on_select_job(move |i| {
        if let Some(ui) = weak.upgrade() {
            let Some(id) = app
                .jobs
                .lock()
                .unwrap()
                .get(i as usize)
                .and_then(|j| j["id"].as_str())
                .map(str::to_owned)
            else {
                return;
            };
            ui.set_job_id(id.into());
            ui.invoke_reset_marks();
            ui.set_can_remove_segments(false);
            ui.set_segment("".into());
            ui.set_rows(ModelRc::default());
            ui.set_selected(-1);
            ui.set_review("".into());
            ui.invoke_action("refresh".into());
        }
    });
    #[cfg(windows)]
    let hotkey = {
        let weak = w.as_weak();
        let stop = tokio_util::sync::CancellationToken::new();
        let token = stop.clone();
        let mut current = HotkeyConfig::from_ui(&w);
        let service = shutdown.clone();
        let thread = std::thread::spawn(move || {
            let signal = platform::signal(false).ok();
            let mut keys: Vec<platform::Hotkey> = Vec::new();
            let report = current.register(&mut keys).unwrap_or_else(|e| e);
            let _ = weak.upgrade_in_event_loop(move |w| w.set_hotkey_status(report.into()));
            while !token.is_cancelled() {
                if let Ok((cfg, reply)) = hk_rx.recv_timeout(Duration::from_millis(30)) {
                    let result = cfg.apply(&current, &mut keys, &service);
                    if result.is_ok() {
                        current = cfg;
                    }
                    let _ = reply.send(result);
                }
                let external = signal.as_ref().is_some_and(|s| s.raised());
                let key = if external {
                    Some(4)
                } else {
                    platform::Hotkey::pressed()
                };
                if let Some(k) = key {
                    let chord = current.chord(k);
                    let _ = weak.upgrade_in_event_loop(move |w| {
                        // Windows consumes registered combinations before Slint receives them.
                        if !external
                            && w.get_hotkey_slot() != 0
                            && w.get_page() == 4
                            && w.window().is_visible()
                            && let Some(name) = chord
                        {
                            hotkeys::set(&w, name);
                            return;
                        }
                        if k == 4 {
                            let _ = w.show();
                            w.window().set_minimized(false);
                        } else if !w.get_busy() {
                            w.invoke_action(if k == 1 {
                                "select".into()
                            } else if k == 2 {
                                "selection".into()
                            } else {
                                "replace".into()
                            });
                        }
                    });
                }
            }
        });
        (stop, thread)
    };
    let smoke = slint::Timer::default();
    if testing {
        if !live {
            use index_parsers::DocumentParser;
            let sample = "First paragraph.\n\nSecond paragraph.\n\nThird paragraph.";
            let items = index_parsers::Format::Text.parse(sample, false)?;
            runtime.block_on(index_core::batch::jobs(&shutdown.engine, &Default::default(), json!({
                "op":"create", "title":"sample.txt", "kind":"txt", "original":sample, "items":items,
                "options":{"source":"auto","target":"zh","model":MODELS[2],"group":""}
            })))?;
            let mut store = shutdown.engine.store.lock().unwrap();
            for (text, result) in [
                ("Hello".to_owned(), "你好".to_owned()),
                ("AnUnbrokenIdentifier".repeat(100), "连续文本".repeat(100)),
                ("\n\n  From the city of the future\r\nto the sea.\n\n".repeat(400),
                 "从未来之城\n\n到大海。\r\n".repeat(400)),
            ] {
                index_core::history::record(
                    &mut store,
                    &index_core::prompt::Request {
                        source: "en".into(), target: "zh".into(), text,
                        source_process: "editor.exe".into(),
                        ..Default::default()
                    },
                    &json!({"model":MODELS[3],"text":result}),
                    1234,
                )?;
            }
        }
        if live {
            w.set_model(2);
            w.set_original("Good morning.".into());
            w.invoke_action("translate".into());
        }
        let step = std::cell::Cell::new(0);
        let smoke_root = shutdown.root.clone();
        let weak = w.as_weak();
        smoke.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(300),
            move || {
                if let Some(ui) = weak.upgrade() {
                    if live && ui.get_busy() {
                        return;
                    }
                    if live && ui.get_page() == 0 {
                        if ui.get_translated().is_empty() {
                            let _ = slint::quit_event_loop();
                            return;
                        }
                        if step.get() == 0 {
                            step.set(1);
                            ui.invoke_action("translate".into());
                            return;
                        }
                        println!("Translation {} ({})", ui.get_translated(), ui.get_status());
                    }
                    if ui.get_page() == 4 && !live {
                        if step.get() == 0 {
                            ui.set_hotkey_slot(4);
                            step.set(1);
                            return;
                        }
                        hotkeys::smoke(&ui, &smoke_root);
                    }
                    if !live && ui.get_page() == 3 && !ui.get_pdf_mode() {
                        assert!(ui.get_can_remove_segments());
                        ui.invoke_mark_unit(0, false);
                        ui.invoke_mark_unit(2, true);
                        assert_eq!(ui.get_marked_count(),3);
                        ui.invoke_mark_unit(1, false);
                        assert_eq!(ui.get_marked_count(),2);
                    }
                    if let Some(folder) = env::var_os("INDEX_TRANSLATE_SMOKE_IMAGES")
                        && let Ok(frame) = ui.window().take_snapshot()
                    {
                        let path = PathBuf::from(folder).join(format!(
                            "native-{}.png",
                            if ui.get_pdf_mode() { 7 } else { ui.get_page() }
                        ));
                        image::save_buffer(
                            path,
                            frame.as_bytes(),
                            frame.width(),
                            frame.height(),
                            image::ColorType::Rgba8,
                        )
                        .expect("save smoke screenshot");
                    }
                    if !live && ui.get_page() == 1 {
                        assert_eq!(ui.get_history_count(), 3);
                        ui.set_selected(0);
                        ui.invoke_choose(0);
                        ui.set_history_detail(true);
                        if let Some(folder) = env::var_os("INDEX_TRANSLATE_SMOKE_IMAGES")
                            && let Ok(frame) = ui.window().take_snapshot()
                        {
                            image::save_buffer(
                                PathBuf::from(folder).join("history-detail.png"),
                                frame.as_bytes(), frame.width(), frame.height(),
                                image::ColorType::Rgba8,
                            ).expect("save history detail");
                        }
                        ui.invoke_action("restore".into());
                        assert_eq!(ui.get_page(), 0);
                        assert_eq!((ui.get_src(), ui.get_dst(), ui.get_model()), (2, 1, 3));
                        assert_eq!(ui.get_original().as_str(), "\n\n  From the city of the future\r\nto the sea.\n\n".repeat(400));
                        assert_eq!(ui.get_translated().as_str(), "从未来之城\n\n到大海。\r\n".repeat(400));
                        ui.invoke_navigate(2);
                        return;
                    }
                    if ui.get_pdf_mode() {
                        let _ = slint::quit_event_loop();
                        return;
                    }
                    if ui.get_page() == 6 {
                        ui.set_pdf_mode(true);
                        ui.set_comparison(true);
                        ui.set_model(3);
                        ui.set_page(3);
                    } else {
                        ui.set_page(ui.get_page() + 1);
                    }
                    ui.set_dark(ui.get_page() % 2 == 0);
                    ui.set_english(ui.get_page() > 2);
                    ui.invoke_action("refresh".into());
                }
            },
        );
    }
    #[cfg(windows)]
    let (drop_tx, drop_rx) = std::sync::mpsc::channel::<Vec<PathBuf>>();
    let mut popup: Option<view::FloatView> = None;
    let weak = w.as_weak();
    let timer = slint::Timer::default();
    let mut last = slint::SharedString::default();
    let mut shown = false;
    let mut clipboard = None;
    let drop_app = shutdown.clone();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(150),
        move || {
            if let Some(ui) = weak.upgrade() {
                #[cfg(windows)]
                if let Ok(paths) = drop_rx.try_recv()
                    && !paths.is_empty()
                    && !ui.get_busy()
                {
                    *drop_app.dropped.lock().unwrap() = paths;
                    ui.invoke_action("drop-import".into());
                }
                if ui.get_monitoring() && ui.get_page() == 0 {
                    let sequence = platform::clipboard_sequence();
                    if clipboard
                        .replace(sequence)
                        .is_some_and(|last| last != sequence)
                        && sequence != 0
                        && !ui.get_busy()
                        && !ui.get_attached()
                        && super_clipboard_external()
                        && !ui.get_syncing()
                    {
                        ui.invoke_action("clipboard".into());
                    }
                } else {
                    clipboard = None;
                }
                if ui.get_floating() && ui.get_quick() && ui.get_capture_target() == 0 {
                    if popup.is_none() {
                        let Ok(float) = view::FloatView::new() else {
                            return;
                        };
                        let owner = ui.as_weak();
                        float.window().on_close_requested(move || {
                            if let Some(ui) = owner.upgrade() {
                                ui.set_quick(false)
                            }
                            slint::CloseRequestResponse::HideWindow
                        });
                        let owner_copy = ui.as_weak();
                        float.on_copy_result(move || {
                            if let Some(ui) = owner_copy.upgrade() {
                                ui.invoke_action("copy".into());
                            }
                        });
                        let owner_open = ui.as_weak();
                        float.on_open_main(move || {
                            if let Some(ui) = owner_open.upgrade() {
                                ui.set_quick(false);
                                let _ = ui.show();
                                ui.window().set_minimized(false);
                            }
                        });
                        popup = Some(float);
                    }
                    let float = popup.as_ref().unwrap();
                    float.set_dark(ui.get_dark());
                    float.set_status(ui.get_status());
                    let text = if ui.get_translated().is_empty() {
                        ui.get_status()
                    } else {
                        ui.get_translated()
                    };
                    if !shown {
                        if ui.get_patch_w() > 0 {
                            float.window().set_position(slint::PhysicalPosition::new(
                                ui.get_patch_x(),
                                ui.get_patch_y(),
                            ));
                            float.window().set_size(slint::PhysicalSize::new(
                                ui.get_patch_w().max(220) as u32,
                                ui.get_patch_h().max(95) as u32,
                            ));
                        }
                        let _ = float.show();
                        shown = true;
                    }
                    if text != last {
                        float.set_result(text.clone());
                        last = text
                    }
                } else if shown {
                    if let Some(f) = popup.take() {
                        let _ = f.hide();
                    }
                    last = Default::default();
                    shown = false;
                }
            }
        },
    );
    w.show()?;
    if !testing && w.get_auto_start() {
        let weak = w.as_weak();
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let Some(ui) = weak.upgrade() {
                ui.invoke_action("proxy".into());
            }
        });
    }
    #[cfg(windows)]
    if !platform::install_file_drop(drop_tx.clone()) {
        slint::Timer::single_shot(Duration::from_millis(250), move || {
            let _ = platform::install_file_drop(drop_tx);
        });
    }
    if env::args().any(|s| s == "--update-failed") {
        w.set_status("更新未完成，已恢复旧版".into())
    }
    if let Some(path) = env::var_os("INDEX_NATIVE_READY") {
        slint::Timer::single_shot(Duration::from_millis(500), move || {
            let path = PathBuf::from(path);
            let _ = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&path);
            if let Some(dir) = path.parent()
                && path.file_name().is_some_and(|n| n == "ready")
                && dir
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with(".index-update-"))
                && env::current_exe()
                    .ok()
                    .is_some_and(|p| p.parent() == dir.parent())
            {
                let dir = dir.to_owned();
                slint::Timer::single_shot(Duration::from_secs(5), move || {
                    if fs::remove_file(dir.join("updater.exe")).is_ok() {
                        for file in ["payload", "previous.exe", "ready"] {
                            let _ = fs::remove_file(dir.join(file));
                        }
                        let _ = fs::remove_dir(dir);
                    }
                });
            }
        });
    }
    if !testing {
        let weak = w.as_weak();
        slint::Timer::single_shot(Duration::from_secs(6), move || {
            if let Some(ui) = weak.upgrade()
                && ui.get_auto_update()
                && !ui.get_checking()
            {
                ui.invoke_maintain("check".into());
            }
        });
    }
    let result = slint::run_event_loop_until_quit();
    save_draft(&w, &shutdown);
    #[cfg(windows)]
    {
        hotkey.0.cancel();
        let _ = hotkey.1.join();
    }
    shutdown.stop_audio();
    result?;
    if live && (w.get_translated().is_empty() || !(w.get_status().contains("Cache hit") || w.get_status().contains("缓存命中"))) {
        return Err(format!("Live translation/cache check failed: {}", w.get_status()).into());
    }
    Ok(())
}
