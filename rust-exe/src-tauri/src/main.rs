#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod runtime;
use index_core::{
    batch,
    engine::{self, proxy, Engine},
    history,
    prompt::Request,
    store,
};
use serde_json::Value;
use std::{fs, io, path::Path, sync::Arc};
use tauri::{ipc::Channel, State};
use tauri::{Manager, WebviewWindowBuilder};

#[tauri::command]
fn library(
    state: tauri::State<'_, Arc<Engine>>,
    edit: Option<store::Edit>,
) -> Result<serde_json::Value, String> {
    let mut db = state.store.lock().unwrap();
    if let Some(action) = edit {
        db.edit(action).map_err(|e| e.to_string())?
    }
    db.snapshot().map_err(|e| e.to_string())
}

#[tauri::command]
fn suggest(term: String) -> Option<(String, String)> {
    store::forms(&term)
}

fn prepare_profile(path: &Path) -> io::Result<Option<tempfile::TempDir>> {
    // A pre-existing directory may still be read-only for WebView2.
    match fs::create_dir_all(path).and_then(|_| tempfile::tempfile_in(path)) {
        Ok(_) => Ok(None),
        Err(err) if err.kind() == io::ErrorKind::PermissionDenied => tempfile::Builder::new()
            .prefix("indextranslate-")
            .tempdir_in(std::env::current_exe()?.with_file_name("."))
            .map(Some),
        Err(err) => Err(err),
    }
}

#[tauri::command]
fn runtime_info() -> runtime::RuntimeInfo {
    runtime::info()
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let mut window = WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?;
            let mut dir = app.path().app_local_data_dir()?;
            if let Some(profile) = prepare_profile(&dir)? {
                dir = std::env::current_exe()?.with_file_name("IndexTranslatePreviewData");
                let web = dir.join("WebView");
                if fs::create_dir_all(&web)
                    .and_then(|_| tempfile::tempfile_in(&web))
                    .is_ok()
                {
                    window = window.data_directory(web);
                } else {
                    window = window.data_directory(profile.path().to_owned());
                    app.manage(profile);
                }
            }
            let init = std::thread::spawn(move || {
                let db = if fs::create_dir_all(&dir).is_ok() {
                    store::Store::open(Some(&dir)).or_else(|_| store::Store::open(None))?
                } else {
                    store::Store::open(None)?
                };
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(Engine::new(db)?)
            });
            app.manage(engine::proxy::Server::default());
            app.manage(batch::Queue::default());
            window.build()?;
            let engine = init
                .join()
                .map_err(|_| io::Error::other("Engine initialization failed"))?
                .map_err(io::Error::other)?;
            app.manage(Arc::new(engine));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            runtime_info,
            library,
            suggest,
            history,
            jobs,
            run_job,
            proxy,
            translate,
            fetch_image,
            cancel
        ])
        .run(tauri::generate_context!())
        .expect("failed to run IndexTranslate Desktop");
}

#[tauri::command]
async fn translate(
    state: State<'_, Arc<Engine>>,
    id: String,
    request: Request,
    events: Channel<Value>,
) -> Result<Value, String> {
    engine::translate(&state, id, request, |data| events.send(data).is_ok()).await
}
#[tauri::command]
fn cancel(state: State<'_, Arc<Engine>>, id: String) {
    engine::cancel(&state, id)
}
#[tauri::command]
async fn fetch_image(url: String) -> Result<tauri::ipc::Response, String> {
    engine::fetch_image(url)
        .await
        .map(tauri::ipc::Response::new)
}
#[tauri::command]
async fn history(
    state: State<'_, Arc<Engine>>,
    op: String,
    id: i64,
    keyword: String,
    page: u32,
) -> Result<Value, String> {
    history::history(&state, op, id, keyword, page)
}
#[tauri::command]
async fn jobs(
    state: State<'_, Arc<Engine>>,
    queue: State<'_, batch::Queue>,
    action: Value,
) -> Result<Value, String> {
    batch::jobs(&state, &queue, action).await
}
#[tauri::command]
async fn run_job(
    state: State<'_, Arc<Engine>>,
    queue: State<'_, batch::Queue>,
    id: String,
    mode: String,
    request: Request,
    events: Channel<Value>,
) -> Result<(), String> {
    batch::run_job(&state, &queue, id, mode, request, |data| {
        events.send(data).is_ok()
    })
    .await
}
#[tauri::command]
async fn proxy(
    server: State<'_, proxy::Server>,
    state: State<'_, Arc<Engine>>,
    op: String,
    options: Option<proxy::Options>,
) -> Result<Value, String> {
    proxy::proxy(&server, &state, op, options).await
}
#[test]
fn writable_profile_stays_in_place() {
    let base = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let profile = base.path().join("profile");
    assert!(prepare_profile(&profile).unwrap().is_none());
    assert!(profile.is_dir());
    assert_eq!(fs::read_dir(profile).unwrap().count(), 0);
}
