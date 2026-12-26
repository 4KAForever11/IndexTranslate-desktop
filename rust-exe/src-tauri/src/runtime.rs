use serde::Serialize;
use std::env::consts::{ARCH, OS};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeInfo {
    version: &'static str,
    tauri_version: &'static str,
    os: &'static str,
    arch: &'static str,
}

pub fn info() -> RuntimeInfo {
    RuntimeInfo {
        version: env!("CARGO_PKG_VERSION"),
        tauri_version: tauri::VERSION,
        os: OS,
        arch: ARCH,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn runtime_payload_matches_desktop_version_and_wire_format() {
        let package: Value = serde_json::from_str(include_str!("../../package.json")).unwrap();
        assert_eq!(
            serde_json::to_value(info()).unwrap(),
            json!({
                "version": package["version"],
                "tauriVersion": tauri::VERSION,
                "os": OS,
                "arch": ARCH,
            })
        );
    }
}
