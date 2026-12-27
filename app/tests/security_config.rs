//! Fails if the window gets more permissions. Change it only after reviewing the threat model.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

fn read(file: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn security_settings_are_the_reviewed_ones() {
    let config = read("tauri.conf.json");
    let csp = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
               img-src 'self' data:; connect-src ipc: http://ipc.localhost; \
               object-src 'none'; frame-src 'none'; base-uri 'none'";
    assert_eq!(
        config["app"]["security"],
        json!({ "capabilities": ["main"], "freezePrototype": true, "csp": csp })
    );
    assert_eq!(config["app"].get("withGlobalTauri"), None);
    for window in config["app"]["windows"].as_array().unwrap() {
        // Windows are created in code, which adds the navigation rules.
        assert_eq!(window["create"], false);
        assert_eq!(window.get("devtools"), None);
        assert_eq!(window.get("url"), None);
    }
}

#[test]
fn main_window_can_only_read_the_status() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
    let files: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(files, ["main.json"]);

    let main = read("capabilities/main.json");
    assert_eq!(main["windows"], json!(["main"]));
    assert_eq!(main["permissions"], json!(["allow-app-status"]));
    for wider in ["remote", "webviews", "local"] {
        assert_eq!(main.get(wider), None, "{wider}");
    }
}

#[test]
fn no_other_file_can_change_the_settings() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    // Tauri merges files such as `tauri.windows.conf.json` over the main one.
    let mut files: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.to_lowercase().starts_with("tauri"))
        .collect();
    files.sort();
    assert_eq!(files, ["tauri.conf.json"]);

    let manifest = fs::read_to_string(folder.join("Cargo.toml")).unwrap();
    assert!(!manifest.contains("devtools"));
}
