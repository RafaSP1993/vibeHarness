//! Fails if the window gets more permissions. Change it only after reviewing the threat model.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

fn read(file: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn the_policy_is_the_reviewed_one() {
    let config = read("tauri.conf.json");
    let csp = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
               img-src 'self' data:; connect-src ipc: http://ipc.localhost; \
               object-src 'none'; frame-src 'none'; base-uri 'none'; worker-src 'none'; \
               form-action 'none'; frame-ancestors 'none'; \
               require-trusted-types-for 'script'; trusted-types angular";
    assert_eq!(
        config["app"]["security"],
        json!({ "capabilities": ["main", "protected"], "freezePrototype": true, "csp": csp })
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
fn each_window_has_exactly_its_commands() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
    let mut files: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    files.sort();
    assert_eq!(files, ["main.json", "protected.json"]);

    let windows = [
        (
            "main",
            json!([
                "allow-app-status",
                "allow-protected-open",
                "allow-link-open",
                "allow-models-list",
                "allow-stats-query",
                "allow-instances-list",
                "allow-instances-create",
                "allow-messages-list",
                "allow-messages-send",
                "allow-turns-stop",
                "allow-turns-retry",
                "allow-spending-today",
                "allow-updates-open",
                "allow-updates-watch",
                "allow-updates-read",
                "allow-projects-list",
                "allow-projects-create",
                "allow-projects-update",
                "allow-projects-delete",
                "allow-instructions-get",
                "allow-instructions-save",
                "allow-instructions-history",
                "allow-instances-update",
                "allow-instances-delete",
                "allow-instances-search",
                "allow-queue-list",
                "allow-queue-edit",
                "allow-queue-remove",
                "allow-queue-send-now",
                "allow-backups-notice"
            ]),
        ),
        (
            "protected",
            json!([
                "allow-approvals-list",
                "allow-approvals-decide",
                "allow-provider-keys-list",
                "allow-provider-key-set",
                "allow-provider-key-delete",
                "allow-domains-list",
                "allow-domains-save",
                "allow-budgets-get",
                "allow-budgets-save",
                "allow-privacy-panel-open",
                "allow-project-providers-get",
                "allow-project-providers-save",
                "allow-default-providers-get",
                "allow-default-providers-save",
                "allow-local-models-list",
                "allow-local-models-save",
                "allow-local-models-remove",
                "allow-backups-get",
                "allow-backups-create",
                "allow-backups-folder-pick",
                "allow-backups-restore",
                "allow-backup-key-show",
                "allow-backup-key-saved",
                "allow-retention-get",
                "allow-retention-save",
                "allow-retention-preview"
            ]),
        ),
    ];
    for (window, permissions) in windows {
        let capability = read(&format!("capabilities/{window}.json"));
        assert_eq!(capability["identifier"], window);
        assert_eq!(capability["windows"], json!([window]));
        assert_eq!(capability["permissions"], permissions);
        for wider in ["remote", "webviews", "local"] {
            assert_eq!(capability.get(wider), None, "{window}: {wider}");
        }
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

#[test]
fn the_installer_has_no_test_features() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = fs::read_to_string(folder.join("Cargo.toml")).unwrap();
    let features = manifest.split("[features]").nth(1).unwrap();
    assert!(!features.contains("default"), "nothing is on by default");
    let config = read("tauri.conf.json");
    assert_eq!(config["build"].get("features"), None);
    // The simulated model comes only with the demo.
    let normal = manifest.split("[dev-dependencies]").next().unwrap();
    assert!(!normal.contains("simulated"), "{normal}");
    assert!(features.contains(r#"demo = ["engine/simulated"]"#));
}
