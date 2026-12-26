#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod runtime;

use std::{fs, io, path::Path};
use tauri::{Manager, WebviewWindowBuilder};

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
            if let Some(profile) = prepare_profile(&app.path().app_local_data_dir()?)? {
                window = window.data_directory(profile.path().to_owned());
                app.manage(profile);
            }
            window.build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![runtime_info])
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
