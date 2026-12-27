use super::{Desktop, platform, services::App, update, value};
use index_core::profile;
use reqwest::{
    Url,
    blocking::{Client, RequestBuilder},
    header,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use slint::ComponentHandle;
use std::{
    fs,
    io::Read,
    sync::{Arc, Mutex},
    time::Duration,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const EMPTY: &[u8] = br#"{"version":1,"records":[]}"#;
const LIMIT: u64 = 16 * 1024 * 1024;
struct Dav {
    base: String,
    user: String,
    password: String,
}
impl Dav {
    fn request(&self, client: &Client, put: bool) -> Result<RequestBuilder> {
        let mut url = Url::parse(self.base.trim())?;
        if !(url.scheme() == "https"
            || url.scheme() == "http"
                && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("请使用 HTTPS WebDAV 目录，账号密码单独填写".into());
        }
        url.path_segments_mut()
            .map_err(|_| "目录错误")?
            .pop_if_empty()
            .push("index-translate-sync.json");
        let mut req = if put {
            client.put(url)
        } else {
            client.get(url)
        };
        if !self.user.is_empty() {
            req = req.basic_auth(&self.user, Some(&self.password))
        }
        Ok(req)
    }
    fn fetch(&self, client: &Client) -> Result<(Vec<u8>, Option<String>)> {
        let res = self
            .request(client, false)?
            .send()
            .map_err(|e| e.without_url())?;
        if res.status() == 404 {
            return Ok((EMPTY.to_vec(), None));
        }
        if res.status() != 200 {
            return Err(format!("WebDAV HTTP {}", res.status()).into());
        }
        let tag = res
            .headers()
            .get(header::ETAG)
            .and_then(|s| s.to_str().ok())
            .unwrap_or("")
            .to_owned();
        let mut bytes = Vec::new();
        res.take(LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return Err("同步文件超过 16 MiB".into());
        }
        Ok((bytes, Some(tag)))
    }
    fn run(&self, app: &App, op: &str, preview: &Mutex<Option<Vec<u8>>>) -> Result<String> {
        if op == "save-dav" {
            let cipher = if self.password.is_empty() {
                vec![]
            } else {
                platform::protect(self.password.as_bytes(), false)?
            };
            let _guard = app.save.lock().unwrap();
            profile::save(
                &app.root,
                &json!({"native_dav":self.base,"native_user":self.user,"native_password":cipher}),
            )?;
            return Ok("已保存 / Saved".into());
        }
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(25))
            .build()?;
        let backup = op == "recover" || op == "recover-preview";
        let (bytes, etag) = if backup {
            (fs::read(app.root.join("sync.json.bak"))?, None)
        } else {
            self.fetch(&client)?
        };
        let plan = {
            let _guard = app.save.lock().unwrap();
            app.engine
                .store
                .lock()
                .unwrap()
                .plan_sync(&app.root, &bytes, backup)?
        };
        let mut digest = Sha256::new();
        digest.update(serde_json::to_vec(&(backup, &self.base, &self.user))?);
        digest.update(&bytes);
        digest.update(plan.local_hash);
        digest.update(plan.report.as_bytes());
        let id = digest.finalize().to_vec();
        if op.ends_with("preview") {
            *preview.lock().unwrap() = Some(id);
            let mode = if backup {
                "本地备份 / Backup"
            } else if etag.is_none() {
                "首次同步 / New file"
            } else if plan.needs_upload {
                "双向合并 / Merge"
            } else {
                "拉取 / Pull"
            };
            return Ok(format!("{mode}\n{}", plan.report));
        }
        if preview.lock().unwrap().take() != Some(id) {
            return Err("数据发生变化，请重新预览 / Preview again".into());
        }
        if !backup && plan.needs_upload {
            if plan.upload.len() as u64 > LIMIT {
                return Err("同步文件超过 16 MiB".into());
            }
            let mut req = self.request(&client, true)?;
            req = match etag {
                None => req.header(header::IF_NONE_MATCH, "*"),
                Some(tag) if !tag.is_empty() && !tag.starts_with("W/") => {
                    req.header(header::IF_MATCH, tag)
                }
                _ => return Err("服务器未提供强 ETag，已停止覆盖。请启用 ETag 后重试".into()),
            };
            let res = req
                .header(header::CONTENT_TYPE, "application/json")
                .body(plan.upload.clone())
                .send()
                .map_err(|e| e.without_url())?;
            if !res.status().is_success() {
                return Err(format!("WebDAV HTTP {}，请重新预览", res.status()).into());
            }
        }
        let _guard = app.save.lock().unwrap();
        app.engine
            .store
            .lock()
            .unwrap()
            .apply_sync(&app.root, &plan)?;
        Ok(format!("完成 / Done\n{}", plan.report))
    }
}
pub fn bind(w: &Desktop, app: Arc<App>, langs: Arc<Vec<serde_json::Value>>) {
    let p = &app.settings;
    w.set_version(update::VERSION.into());
    w.set_auto_update(p["native_updates"] != false);
    w.set_update_source(match p["native_update_source"].as_str() {
        Some("github") => 1,
        Some("gitee") => 2,
        _ => 0,
    });
    w.set_dav(value(&p["native_dav"]).into());
    w.set_user(value(&p["native_user"]).into());
    if let Ok(bytes) = serde_json::from_value::<Vec<u8>>(p["native_password"].clone())
        && !bytes.is_empty()
        && let Ok(data) = platform::protect(&bytes, true)
        && let Ok(password) = String::from_utf8(data)
    {
        w.set_password(password.into())
    }
    let preview = Arc::new(Mutex::new(None));
    let release = Arc::new(Mutex::new(None));
    let weak = w.as_weak();
    w.on_maintain(move |op| {
        let Some(ui) = weak.upgrade() else { return };
        let app = app.clone();
        let langs = langs.clone();
        let preview = preview.clone();
        let release = release.clone();
        let weak = ui.as_weak();
        let op = op.to_string();
        let auto = ui.get_auto_update();
        let source = match ui.get_update_source() {
            1 => "github",
            2 => "gitee",
            _ => "auto",
        };
        if op == "reset-settings" {
            if rfd::MessageDialog::new()
                .set_title("IndexTranslate")
                .set_description("恢复全部设置为默认值？ / Reset all settings to defaults?")
                .set_buttons(rfd::MessageButtons::YesNo)
                .show()
                != rfd::MessageDialogResult::Yes
            {
                return;
            }
            let _guard = app.save.lock().unwrap();
            let path = app.root.join("settings.json");
            let _ = fs::remove_file(&path);
            let empty = json!({});
            if let Err(e) = profile::save(&app.root, &empty) {
                ui.set_status(e.to_string().into());
                return;
            }
            super::restore(&ui, &empty, &langs);
            ui.set_dav("".into());
            ui.set_user("".into());
            ui.set_password("".into());
            ui.set_update_source(0);
            ui.set_auto_update(true);
            ui.set_status("已恢复默认设置 / Settings reset".into());
            return;
        }
        if matches!(op.as_str(), "check" | "upgrade" | "auto") {
            if op == "auto" {
                let _guard = app.save.lock().unwrap();
                if let Err(e) = profile::save(
                    &app.root,
                    &json!({"native_updates": auto, "native_update_source": source}),
                ) {
                    ui.set_update_info(e.to_string().into())
                }
                return;
            }
            if ui.get_checking() {
                return;
            }
            {
                let _guard = app.save.lock().unwrap();
                let _ = profile::save(&app.root, &json!({"native_update_source": source}));
            }
            ui.set_checking(true);
            ui.set_update_info("处理中 / Working…".into());
            std::thread::spawn(move || {
                let install = op == "upgrade";
                let res = if install {
                    release
                        .lock()
                        .unwrap()
                        .as_ref()
                        .ok_or_else(|| "请先检查更新".into())
                        .and_then(update::install)
                        .map(|_| None)
                } else {
                    update::check_from(source)
                };
                let result = res.map_err(|e| e.to_string());
                let _ = weak.upgrade_in_event_loop(move |w| {
                    w.set_checking(false);
                    match result {
                        Ok(_) if install => {
                            let _ = slint::quit_event_loop();
                        }
                        Ok(r) => {
                            w.set_available(r.is_some());
                            w.set_update_info(
                                r.as_ref()
                                    .map_or_else(
                                        || "暂无新版 / Up to date".into(),
                                        |v| v.title.clone(),
                                    )
                                    .into(),
                            );
                            if r.is_some() {
                                w.set_status("发现新版 / Update available".into())
                            }
                            *release.lock().unwrap() = r;
                        }
                        Err(e) => w.set_update_info(e.into()),
                    }
                });
            });
            return;
        }
        if ui.get_syncing() {
            return;
        }
        let dav = Dav {
            base: ui.get_dav().to_string(),
            user: ui.get_user().to_string(),
            password: ui.get_password().to_string(),
        };
        ui.set_syncing(true);
        ui.set_pending(0);
        ui.set_report("处理中 / Working…".into());
        std::thread::spawn(move || {
            let mut result = dav.run(&app, &op, &preview).map_err(|e| e.to_string());
            let prefs = if result.is_ok() && matches!(op.as_str(), "sync" | "recover") {
                match profile::load(&app.root) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        result = Err(e.to_string());
                        None
                    }
                }
            } else {
                None
            };
            let _ = weak.upgrade_in_event_loop(move |w| {
                w.set_syncing(false);
                if let Some(p) = prefs {
                    super::restore(&w, &p, &langs)
                }
                if result.is_ok() {
                    w.set_pending(match op.as_str() {
                        "preview" => 1,
                        "recover-preview" => 2,
                        _ => 0,
                    })
                }
                w.set_report(result.unwrap_or_else(|e| e).into());
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    #[test]
    fn webdav_precondition_and_offline() -> Result<()> {
        let root = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
        let app = App::new(
            Arc::new(index_core::engine::Engine::new(
                index_core::store::Store::open(Some(root.path()))?,
            )?),
            root.path().into(),
            json!({}),
        );
        let srv = std::net::TcpListener::bind("127.0.0.1:0")?;
        let dav = Dav {
            base: format!("http://{}/目录", srv.local_addr()?),
            user: "".into(),
            password: "".into(),
        };
        let worker = std::thread::spawn(move || {
            for i in 0..3 {
                let (mut conn, _) = srv.accept().unwrap();
                let mut lines = BufReader::new(&mut conn);
                let mut headers = String::new();
                loop {
                    let n = lines.read_line(&mut headers).unwrap();
                    if n == 0 || headers.ends_with("\r\n\r\n") {
                        break;
                    }
                }
                assert!(headers.contains("/index-translate-sync.json"));
                let code = if i < 2 {
                    "404 Not Found"
                } else {
                    assert!(headers.to_lowercase().contains("if-none-match: *"));
                    "412 Precondition Failed"
                };
                write!(
                    conn,
                    "HTTP/1.1 {code}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
            }
        });
        let state = Mutex::default();
        dav.run(&app, "preview", &state)?;
        assert!(
            dav.run(&app, "sync", &state)
                .unwrap_err()
                .to_string()
                .contains("412")
        );
        worker.join().unwrap();
        assert!(dav.run(&app, "preview", &state).is_err());
        Ok(())
    }
}
