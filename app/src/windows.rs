//! The two windows. Approvals and keys live in the protected one, away from what models write.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use std::{fs, thread};

use domain::Id;
use serde::Deserialize;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, Runtime, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use ts_rs::TS;

use crate::navigation;
use crate::status::AppError;

pub(crate) const MAIN: &str = "main";
pub(crate) const PROTECTED: &str = "protected";

/// What the protected window shows.
#[derive(Clone, Copy, Debug, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub(crate) enum Section {
    Approvals,
    Keys,
    Providers,
    Domains,
    Limits,
    Backups,
}

impl Section {
    fn name(self) -> &'static str {
        match self {
            Self::Approvals => "approvals",
            Self::Keys => "keys",
            Self::Providers => "providers",
            Self::Domains => "domains",
            Self::Limits => "limits",
            Self::Backups => "backups",
        }
    }
}

/// Browser profiles of the protected window. Each opening uses a new one.
pub(crate) struct Profiles {
    folder: PathBuf,
    opening: Mutex<()>,
    opened: AtomicU32,
}

impl Profiles {
    /// Also deletes what earlier runs left behind.
    pub(crate) fn new(folder: PathBuf) -> Self {
        for old in fs::read_dir(&folder).into_iter().flatten().flatten() {
            delete_later(old.path());
        }
        Self {
            folder,
            opening: Mutex::new(()),
            opened: AtomicU32::new(0),
        }
    }

    fn next(&self) -> PathBuf {
        self.opened.fetch_add(1, Ordering::Relaxed);
        self.folder.join(Id::new().to_string())
    }
}

/// Deletes a profile. The browser frees its files a little after the window closes.
fn delete_later(profile: PathBuf) {
    thread::spawn(move || {
        for _ in 0..20 {
            if fs::remove_dir_all(&profile).is_ok() || !profile.exists() {
                return;
            }
            thread::sleep(Duration::from_millis(500));
        }
    });
}

/// The security policy of the page does not stop calls between computers, which could send data out.
const NO_CALLS: &str = "delete window.RTCPeerConnection; delete window.webkitRTCPeerConnection;";

/// The windows have no network. The security policy leaves ways open, such as downloads and
/// connections made in advance. Tauri answers for the files of the app before the network.
/// The first option is the usual one of Tauri, which this replaces.
const NO_NETWORK: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
                          --host-resolver-rules=\"MAP * ~NOTFOUND\"";

/// Nothing but the app is ever loaded: no other pages, windows or downloads.
/// The taskbar covers no part of the window when it opens.
fn only_the_app<'a, R: Runtime, M: Manager<R>>(
    builder: WebviewWindowBuilder<'a, R, M>,
) -> WebviewWindowBuilder<'a, R, M> {
    // During development, a local server gives the files.
    let builder = if tauri::is_dev() {
        builder
    } else {
        builder.additional_browser_args(NO_NETWORK)
    };
    builder
        .initialization_script_for_all_frames(NO_CALLS)
        .on_navigation(navigation::is_app_url)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_download(|_, _| false)
        .center()
        .prevent_overflow()
}

pub(crate) fn open_main<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    for window in &app.config().app.windows {
        only_the_app(WebviewWindowBuilder::from_config(app, window)?).build()?;
    }
    Ok(())
}

/// Opens the protected window. If it is already open, it only comes to the front:
/// its content never changes while the user looks at it.
pub(crate) fn open_protected<R: Runtime>(
    app: &AppHandle<R>,
    section: Section,
) -> tauri::Result<()> {
    let profiles = app.state::<Profiles>();
    // Without it, two calls at the same time would create two windows.
    let _opening = profiles
        .opening
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(open) = app.get_webview_window(PROTECTED) {
        return open.set_focus();
    }
    let main = app
        .get_webview_window(MAIN)
        .ok_or(tauri::Error::WindowNotFound)?;
    let profile = profiles.next();
    let page = WebviewUrl::App(format!("index.html#{}", section.name()).into());
    let mut window = only_the_app(WebviewWindowBuilder::new(app, PROTECTED, page))
        .title("vibeHarness: ventana protegida")
        .inner_size(640.0, 720.0)
        .min_inner_size(480.0, 400.0)
        .minimizable(false)
        .data_directory(profile.clone())
        .incognito(true)
        .general_autofill_enabled(false);
    // The test runtime has no real windows. The installer test checks the owner.
    if cfg!(not(test)) {
        window = window.parent(&main)?;
    }
    window.build()?.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            delete_later(profile.clone());
        }
    });
    Ok(())
}

/// Async because on Windows a window cannot be created while the main thread answers.
#[tauri::command]
pub(crate) async fn protected_open<R: Runtime>(
    app: AppHandle<R>,
    section: Section,
) -> Result<(), AppError> {
    open_protected(&app, section).map_err(|error| AppError::window(&error))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fs;

    use serde_json::json;
    use tauri::{WebviewUrl, WebviewWindowBuilder};
    use tempfile::tempdir;

    use super::*;
    use crate::commands::COMMANDS;
    use crate::testing::{app, call};

    /// The only window that can call each command.
    const OWNERS: &[(&str, &str)] = &[
        ("app_status", MAIN),
        ("protected_open", MAIN),
        ("link_open", MAIN),
        ("models_list", MAIN),
        ("stats_query", MAIN),
        ("instances_list", MAIN),
        ("instances_create", MAIN),
        ("messages_list", MAIN),
        ("messages_send", MAIN),
        ("turns_stop", MAIN),
        ("turns_retry", MAIN),
        ("spending_today", MAIN),
        ("updates_open", MAIN),
        ("updates_watch", MAIN),
        ("updates_read", MAIN),
        ("projects_list", MAIN),
        ("projects_create", MAIN),
        ("projects_update", MAIN),
        ("projects_delete", MAIN),
        ("instructions_get", MAIN),
        ("instructions_save", MAIN),
        ("instructions_history", MAIN),
        ("instances_update", MAIN),
        ("instances_delete", MAIN),
        ("instances_search", MAIN),
        ("queue_list", MAIN),
        ("queue_edit", MAIN),
        ("queue_remove", MAIN),
        ("queue_send_now", MAIN),
        ("backups_notice", MAIN),
        ("approvals_list", PROTECTED),
        ("approvals_decide", PROTECTED),
        ("provider_keys_list", PROTECTED),
        ("provider_key_set", PROTECTED),
        ("provider_key_delete", PROTECTED),
        ("domains_list", PROTECTED),
        ("domains_save", PROTECTED),
        ("budgets_get", PROTECTED),
        ("budgets_save", PROTECTED),
        ("privacy_panel_open", PROTECTED),
        ("project_providers_get", PROTECTED),
        ("project_providers_save", PROTECTED),
        ("default_providers_get", PROTECTED),
        ("default_providers_save", PROTECTED),
        ("local_models_list", PROTECTED),
        ("local_models_save", PROTECTED),
        ("local_models_remove", PROTECTED),
        ("backups_get", PROTECTED),
        ("backups_create", PROTECTED),
        ("backups_folder_pick", PROTECTED),
        ("backups_restore", PROTECTED),
        ("backup_key_show", PROTECTED),
        ("backup_key_saved", PROTECTED),
        ("retention_get", PROTECTED),
        ("retention_save", PROTECTED),
        ("retention_preview", PROTECTED),
    ];

    #[test]
    fn every_command_belongs_to_one_window() {
        let (app, _dir) = app();
        let handle = app.handle();
        open_protected(handle, Section::Keys).unwrap();
        WebviewWindowBuilder::new(&app, "unknown", WebviewUrl::default())
            .build()
            .unwrap();

        let listed: Vec<_> = OWNERS.iter().map(|(command, _)| *command).collect();
        assert_eq!(listed, COMMANDS);
        for (command, owner) in OWNERS {
            for label in [MAIN, PROTECTED, "unknown"] {
                let window = app.get_webview_window(label).unwrap();
                let answer = call(&window, command, json!({}));
                let answer = answer.map_or_else(|error| error.to_string(), |_| "ok".into());
                assert!(!answer.contains("not found"), "{command}: {answer}");
                let allowed = !answer.contains("not allowed");
                assert_eq!(allowed, label == *owner, "{command} from {label}: {answer}");
            }
        }
    }

    #[test]
    fn the_main_window_opens_each_section() {
        for section in [
            "approvals",
            "keys",
            "providers",
            "domains",
            "limits",
            "backups",
        ] {
            let (app, _dir) = app();
            let main = app.get_webview_window(MAIN).unwrap();
            let body = json!({ "section": section });
            call(&main, "protected_open", body).unwrap();
            let protected = app.get_webview_window(PROTECTED).unwrap();
            assert_eq!(protected.url().unwrap().fragment(), Some(section));
        }
    }

    #[test]
    fn nothing_but_a_section_can_be_opened() {
        let (app, _dir) = app();
        let main = app.get_webview_window(MAIN).unwrap();
        for section in ["", "Keys", "keys?x", "https://example.com"] {
            let body = json!({ "section": section });
            call(&main, "protected_open", body).unwrap_err();
        }
        assert!(app.get_webview_window(PROTECTED).is_none());
    }

    #[test]
    fn there_is_only_one_protected_window() {
        let (app, _dir) = app();
        open_protected(app.handle(), Section::Keys).unwrap();
        open_protected(app.handle(), Section::Limits).unwrap();
        assert_eq!(app.webview_windows().len(), 2);
        let protected = app.get_webview_window(PROTECTED).unwrap();
        assert_eq!(protected.url().unwrap().fragment(), Some("keys"));
    }

    #[test]
    fn opening_many_at_once_creates_one() {
        for _ in 0..20 {
            let (app, _dir) = app();
            let handle = app.handle();
            thread::scope(|scope| {
                for _ in 0..8 {
                    scope.spawn(|| open_protected(handle, Section::Keys).unwrap());
                }
            });
            // Each creation takes one profile.
            assert_eq!(handle.state::<Profiles>().opened.load(Ordering::Relaxed), 1);
        }
    }

    #[test]
    fn a_profile_is_never_used_twice() {
        let dir = tempdir().unwrap();
        let before = Profiles::new(dir.path().into());
        let after = Profiles::new(dir.path().into());
        let used = [before.next(), before.next(), after.next(), after.next()];
        let different: HashSet<_> = used.iter().collect();
        assert_eq!(different.len(), used.len());
        assert!(used.iter().all(|used| used.parent() == Some(dir.path())));
    }

    #[test]
    fn profiles_left_behind_are_deleted_at_the_start() {
        let dir = tempdir().unwrap();
        let old = dir.path().join("old");
        fs::create_dir_all(old.join("cache")).unwrap();
        Profiles::new(dir.path().into());
        for _ in 0..100 {
            if !old.exists() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!("the old profile is still there");
    }
}
