use super::{
    Desktop, HotkeyConfig,
    platform::{Hotkey, parse_hotkey},
    profile,
    services::App,
};
use serde_json::json;
use slint::{ComponentHandle, platform::Key};
use std::sync::mpsc;

type Reply = mpsc::Sender<Result<String, String>>;
pub type Request = (HotkeyConfig, Reply);

impl HotkeyConfig {
    fn specs(&self) -> [(i32, &'static str, bool, &str); 4] {
        [
            (1, "框选", true, &self.shot),
            (2, "划词", self.popup_enabled, &self.popup),
            (3, "替换", self.replace_enabled, &self.replace),
            (4, "唤起", true, &self.show),
        ]
    }
    fn validate(&self) -> Result<(), String> {
        let mut used = std::collections::HashMap::new();
        for (_, label, enabled, spec) in self.specs() {
            if !enabled {
                continue;
            }
            let (mods, key, name) = parse_hotkey(spec).map_err(|e| format!("{label}: {e}"))?;
            if let Some(other) = used.insert((mods, key), label) {
                return Err(format!("{label}与{other}重复 / Duplicate: {name}"));
            }
        }
        Ok(())
    }

    pub fn register(&self, keys: &mut Vec<Hotkey>) -> Result<String, String> {
        keys.clear();
        let mut errors = Vec::new();
        let mut report = Vec::new();
        for (id, label, enabled, spec) in self.specs() {
            if !enabled {
                continue;
            }
            match parse_hotkey(spec) {
                Ok((mods, vk, name)) => match Hotkey::bind_custom(id, mods, vk) {
                    Ok(k) => {
                        keys.push(k);
                        report.push(format!("{label}:{name}"));
                    }
                    Err(_) => errors.push(format!("{label} {name} 已占用 / Unavailable")),
                },
                Err(e) => errors.push(format!("{label}: {e}")),
            }
        }
        if errors.is_empty() {
            Ok(report.join("  "))
        } else {
            Err(errors.join("  "))
        }
    }

    pub fn apply(
        &self,
        previous: &Self,
        keys: &mut Vec<Hotkey>,
        app: &App,
    ) -> Result<String, String> {
        self.validate()?;
        let result = self.register(keys).and_then(|report| {
            let _guard = app.save.lock().unwrap();
            profile::save(
                &app.root,
                &json!({
                    "shot_hotkey": self.shot,
                    "popup_hotkey": self.popup,
                    "popup_enabled": self.popup_enabled,
                    "replace_hotkey": self.replace,
                    "replace_enabled": self.replace_enabled,
                    "show_hotkey": self.show,
                }),
            )
            .map_err(|e| e.to_string())?;
            Ok(report)
        });
        if let Err(e) = &result
            && let Err(old) = previous.register(keys)
        {
            return Err(format!("{e} · 恢复时 / Restore: {old}"));
        }
        result
    }

    pub fn chord(&self, id: i32) -> Option<String> {
        self.specs()
            .into_iter()
            .find(|s| s.0 == id && s.2)
            .map(|s| s.3.to_owned())
    }
}

pub fn submit(ui: &Desktop, tx: &mpsc::Sender<Request>) -> bool {
    ui.set_hotkey_slot(0);
    let (reply, rx) = mpsc::channel();
    let _ = tx.send((HotkeyConfig::from_ui(ui), reply));
    match rx
        .recv()
        .unwrap_or_else(|_| Err("快捷键服务不可用 / Hotkeys offline".into()))
    {
        Ok(info) => {
            ui.set_hotkey_status(info.into());
            ui.set_status_kind(0);
            ui.set_status("已应用快捷键 / Hotkeys applied".into());
            true
        }
        Err(e) => {
            ui.set_hotkey_status(e.clone().into());
            ui.set_status_kind(2);
            ui.set_status(e.into());
            false
        }
    }
}

pub fn set(ui: &Desktop, name: String) {
    match ui.get_hotkey_slot() {
        1 => ui.set_shot_hotkey(name.into()),
        2 => ui.set_popup_hotkey(name.into()),
        3 => ui.set_replace_hotkey(name.into()),
        4 => ui.set_show_hotkey(name.into()),
        _ => return,
    }
    ui.set_hotkey_slot(0);
    ui.set_hotkey_status("待应用 / Pending".into());
}

fn decode(text: &str, mods: &str) -> Result<Option<String>, String> {
    let Some(c) = text.chars().next() else {
        return Ok(None);
    };
    let special = [
        (Key::UpArrow, "Up"),
        (Key::DownArrow, "Down"),
        (Key::LeftArrow, "Left"),
        (Key::RightArrow, "Right"),
        (Key::Home, "Home"),
        (Key::End, "End"),
        (Key::PageUp, "PageUp"),
        (Key::PageDown, "PageDown"),
        (Key::Insert, "Insert"),
        (Key::Delete, "Delete"),
        (Key::Tab, "Tab"),
        (Key::Space, "Space"),
    ];
    let key = if (char::from(Key::F1)..=char::from(Key::F24)).contains(&c) {
        format!("F{}", c as u32 - char::from(Key::F1) as u32 + 1)
    } else if let Some((_, name)) = special.into_iter().find(|(k, _)| char::from(*k) == c) {
        name.to_string()
    } else if c.is_ascii_alphanumeric() {
        c.to_ascii_uppercase().to_string()
    } else if c.is_control() {
        return Ok(None);
    } else {
        return Err("不支持的按键 / Unsupported key".into());
    };
    parse_hotkey(&format!("{mods}{key}")).map(|(_, _, name)| Some(name))
}

pub fn bind(w: &Desktop) {
    let weak = w.as_weak();
    w.on_capture_key(move |text, mods| {
        let Some(ui) = weak.upgrade() else { return };
        match decode(&text, &mods) {
            Ok(Some(name)) => set(&ui, name),
            Ok(None) => (),
            Err(e) => ui.set_hotkey_status(e.into()),
        }
    });
}

// Exercise the real Slint focus handler and Windows registration with a temporary profile.
pub fn smoke(ui: &Desktop, root: &std::path::Path) {
    use slint::platform::WindowEvent;
    for key in [Key::Control, Key::Shift, Key::F10] {
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: key.into() });
    }
    for key in [Key::F10, Key::Shift, Key::Control] {
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    }
    assert_eq!(ui.get_show_hotkey(), "Ctrl+Shift+F10");
    ui.invoke_action("apply-hotkeys".into());
    assert_eq!(ui.get_status_kind(), 0, "{}", ui.get_hotkey_status());
    ui.set_show_hotkey(ui.get_shot_hotkey());
    ui.invoke_action("apply-hotkeys".into());
    assert!(ui.get_hotkey_status().contains("Duplicate"));
    assert_eq!(
        profile::load(root).unwrap()["show_hotkey"],
        "Ctrl+Shift+F10"
    );
    ui.set_show_hotkey("Ctrl+Alt+F9".into());
    ui.invoke_action("apply-hotkeys".into());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn record_keys() {
        assert_eq!(
            decode(&char::from(Key::F9).to_string(), "Ctrl+Shift+")
                .unwrap()
                .unwrap(),
            "Ctrl+Shift+F9"
        );
        assert_eq!(decode("a", "Ctrl+Alt+").unwrap().unwrap(), "Ctrl+Alt+A");
        assert_eq!(
            decode(&char::from(Key::Control).to_string(), "").unwrap(),
            None
        );
        assert!(decode("S", "").is_err());
    }
    #[test]
    fn duplicate_and_disabled() {
        let mut c = HotkeyConfig {
            shot: "Ctrl+Alt+S".into(),
            popup: "alt+ctrl+s".into(),
            popup_enabled: true,
            replace: "".into(),
            replace_enabled: false,
            show: "Win+F9".into(),
        };
        assert!(c.validate().is_err());
        c.popup_enabled = false;
        assert!(c.validate().is_ok());
    }
}
