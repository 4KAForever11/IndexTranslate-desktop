#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod prompt;
mod runtime;
mod store;
use engine::Engine;
use std::{fs, io, path::Path};
use tauri::{Manager, WebviewWindowBuilder};

#[tauri::command]
fn library(
    state: tauri::State<'_, Engine>,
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
                window = window.data_directory(profile.path().to_owned());
                app.manage(profile);
            }
            let db = if fs::create_dir_all(&dir).is_ok() {
                store::Store::open(Some(&dir)).or_else(|_| store::Store::open(None))?
            } else {
                store::Store::open(None)?
            };
            app.manage(Engine::new(db)?);
            window.build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            runtime_info,
            library,
            suggest,
            engine::translate,
            engine::fetch_image,
            engine::cancel
        ])
        .run(tauri::generate_context!())
        .expect("failed to run IndexTranslate Desktop");
}

#[test]
fn writable_profile_stays_in_place() {
    let base = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let profile = base.path().join("profile");
    assert!(prepare_profile(&profile).unwrap().is_none());
    assert!(profile.is_dir());
    assert_eq!(fs::read_dir(profile).unwrap().count(), 0);
}
