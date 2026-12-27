#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod captions;
mod extensions;
mod maintenance;
mod pdf;
mod pictures;
#[cfg(windows)]
mod platform;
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
fn restore(w: &Desktop, p: &Value, langs: &[Value]) {
    let lang = |key: &str, default: i32| {
        langs
            .iter()
            .position(|pair| pair[0] == p[key])
            .map_or(default, |i| i as i32)
    };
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
    w.set_record_source(p["native_source"] == true);
    w.set_streaming(p["stream"] != false);
    w.set_glossary_on(p["use_glossary"] != false);
    w.set_startup(p["native_startup"] == true);
    w.set_tray_hide(p["native_tray"] == true);
    w.set_floating(p["native_float"] != false);
    w.set_src(lang("source_lang", 0));
    w.set_dst(lang("target_lang", 1));
    w.set_model(
        MODELS
            .iter()
            .position(|m| p["model"] == *m)
            .map_or(if p["model"] == "custom" { 4 } else { 0 }, |i| i as i32),
    );
    w.set_instruction(value(&p["instruction"]).into());
    w.set_dark(p["theme"] == "dark");
    w.set_english(p["ui_language"] == "en");
    w.set_cache(p["cache_enabled"] != false);
    w.set_fallback(p["fallback_enabled"] != false);
    w.set_auto_start(p["autostart_proxy"] != false);
    w.set_use_backup(p["native_proxy_backup"] == true);
    w.set_port(p["proxy_port"].as_i64().unwrap_or(8080).clamp(1, 65535) as i32);
    w.set_parallel(p["batch_concurrency"].as_i64().unwrap_or(1).clamp(1, 3) as i32);
    w.set_delay(
        p["fallback_first_token"]
            .as_i64()
            .unwrap_or(5)
            .clamp(0, 600) as i32,
    );
    w.set_endpoint(value(&p["fallback_api_base"]).into());
    w.set_custom(value(&p["fallback_model"]).into());
    #[cfg(windows)]
    if let Ok(cipher) = serde_json::from_value::<Vec<u8>>(p["native_dpapi"].clone())
        && let Ok(data) = platform::protect(&cipher, true)
        && let Ok(key) = String::from_utf8(data)
    {
        w.set_secret(key.into());
    }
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
        Store::open(Some(&dir))
            .map_err(|e| e.to_string())
            .and_then(|s| Engine::new(s).map_err(|e| e.to_string()))
    });
    let w = Desktop::new()?;
    let prefs = profile::load(&root)?;
    let catalog = catalog();
    let mut langs = vec![json!(["auto", "自动检测"])];
    langs.extend(catalog["languages"].as_array().unwrap().iter().cloned());
    let engine = Arc::new(storage.join().map_err(|_| "存储初始化失败")??);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        .enable_all()
        .build()?;
    let _runtime = runtime.enter();
    let app = Arc::new(App::new(engine, root, prefs));
    let langs = Arc::new(langs);
    maintenance::bind(&w, app.clone(), langs.clone());
    w.set_languages(strings(langs.iter().map(|v| value(&v[1]).to_owned())));
    restore(&w, &app.settings, &langs);
    let tray = Tray::new()?;
    let weak = w.as_weak();
    tray.on_restore(move || {
        if let Some(w) = weak.upgrade() {
            let _ = w.show();
            w.window().set_minimized(false);
        }
    });
    tray.on_exit_app(|| {
        let _ = slint::quit_event_loop();
    });
    let weak = w.as_weak();
    w.window().on_close_requested(move || {
        if let Some(w) = weak.upgrade()
            && w.get_tray_hide()
        {
            if w.get_recording() {
                w.invoke_action("captions".into());
            }
            return slint::CloseRequestResponse::HideWindow;
        }
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });
    let weak = w.as_weak();
    let service = app.clone();
    w.on_action(move |op| {
        if let Some(ui) = weak.upgrade() {
            if op == "swap" {
                let src = ui.get_src();
                ui.set_src(ui.get_dst());
                ui.set_dst(src);
                return;
            }
            if matches!(op.as_str(), "copy" | "copy-history" | "paste") {
                use windows::ApplicationModel::DataTransfer::{Clipboard, DataPackage};
                let result = if op == "paste" {
                    Clipboard::GetContent()
                        .and_then(|c| c.GetTextAsync()?.join())
                        .map(|text| ui.set_original(text.to_string().into()))
                } else {
                    let text = if op == "copy" {
                        ui.get_translated().to_string()
                    } else {
                        value(&service.rows.lock().unwrap()[ui.get_selected() as usize]["result"])
                            .to_string()
                    };
                    DataPackage::new().and_then(|d| {
                        d.SetText(&text.into())?;
                        Clipboard::SetContent(&d)?;
                        Clipboard::Flush()
                    })
                };
                ui.set_status(
                    result
                        .map_or_else(|e| e.to_string(), |_| "剪贴板已更新 / Clipboard OK".into())
                        .into(),
                );
                return;
            }
            if matches!(op.as_str(), "project" | "data-dir" | "releases") {
                let mut cmd = std::process::Command::new("explorer.exe");
                match op.as_str() {
                    "project" => cmd.arg("https://github.com/4KAForever11/IndexTranslate-desktop"),
                    "releases" => {
                        cmd.arg("https://github.com/4KAForever11/IndexTranslate-desktop/releases")
                    }
                    _ => cmd.arg(&service.root),
                };
                if let Err(e) = cmd.spawn() {
                    ui.set_status(e.to_string().into())
                }
                return;
            }
            if (op == "purge" || (op == "delete" && ui.get_page() == 3))
                && rfd::MessageDialog::new()
                    .set_title("IndexTranslate")
                    .set_description(if op == "purge" {
                        "清空所有历史记录？ / Clear all history?"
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
                service.picture.lock().unwrap().clear();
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
            if op == "refresh" && !(1..=3).contains(&ui.get_page()) {
                *service.rows.lock().unwrap() = Value::Null;
                *service.jobs.lock().unwrap() = Value::Null;
                ui.set_jobs(Default::default());
                ui.set_preview(Default::default());
                return;
            }
            let command = Command::capture(&ui, op.as_str(), &langs, &service);
            services::dispatch(service.clone(), &ui, command);
        }
    });
    let weak = w.as_weak();
    let service = app.clone();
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
                ui.set_preview(pictures::preview(value(&row["meta"]["thumb"])));
            }
        }
    });
    let weak = w.as_weak();
    let shutdown = app.clone();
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
        let thread = std::thread::spawn(move || {
            let signal = platform::signal(false).ok();
            let mut keys = Vec::new();
            for key in 0x75..=0x78 {
                match if key == 0x78 {
                    platform::Hotkey::register()
                } else {
                    platform::Hotkey::bind(key)
                } {
                    Ok(k) => keys.push(k),
                    Err(_) => {
                        let _ = weak.upgrade_in_event_loop(move |w| {
                            w.set_status(format!("Ctrl+Alt+F{} 已被占用", key - 0x6f).into())
                        });
                    }
                }
            }
            while !token.is_cancelled() {
                let key = if signal.as_ref().is_some_and(|s| s.raised()) {
                    Some(0x78)
                } else {
                    platform::Hotkey::pressed()
                };
                if let Some(k) = key {
                    let _ = weak.upgrade_in_event_loop(move |w| {
                        if k == 0x78 {
                            let _ = w.show();
                            w.window().set_minimized(false);
                        } else if !w.get_busy() {
                            w.invoke_action(if k == 0x75 {
                                "select".into()
                            } else if k == 0x76 {
                                "selection".into()
                            } else {
                                "replace".into()
                            });
                        }
                    });
                }
                std::thread::sleep(Duration::from_millis(40));
            }
        });
        (stop, thread)
    };
    if !testing && w.get_auto_start() {
        w.invoke_action("proxy".into())
    }
    let smoke = slint::Timer::default();
    if testing {
        if live {
            w.set_model(2);
            w.set_original("Good morning.".into());
            w.invoke_action("translate".into());
        }
        let step = std::cell::Cell::new(0);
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
    let mut popup: Option<view::FloatView> = None;
    let weak = w.as_weak();
    let timer = slint::Timer::default();
    let mut last = slint::SharedString::default();
    let mut shown = false;
    let mut clipboard = None;
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(100),
        move || {
            if let Some(ui) = weak.upgrade() {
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
                if ui.get_floating() && ui.get_quick() {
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
                        popup = Some(float);
                    }
                    let float = popup.as_ref().unwrap();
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
    if env::args().any(|s| s == "--update-failed") {
        w.set_status("更新未完成，已恢复旧版".into())
    }
    if let Some(path) = env::var_os("INDEX_NATIVE_READY") {
        slint::Timer::single_shot(Duration::from_millis(500), move || {
            let _ = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(path);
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
    #[cfg(windows)]
    {
        hotkey.0.cancel();
        let _ = hotkey.1.join();
    }
    shutdown.stop_audio();
    result?;
    if live && (w.get_translated().is_empty() || !w.get_status().contains("Cache")) {
        return Err(format!("Live translation/cache check failed: {}", w.get_status()).into());
    }
    Ok(())
}
