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
    Domains,
    Limits,
}

impl Section {
    fn name(self) -> &'static str {
        match self {
            Self::Approvals => "approvals",
            Self::Keys => "keys",
            Self::Domains => "domains",
            Self::Limits => "limits",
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

/// Nothing but the app is ever loaded: no other pages, windows or downloads.
fn only_the_app<'a, R: Runtime, M: Manager<R>>(
    builder: WebviewWindowBuilder<'a, R, M>,
) -> WebviewWindowBuilder<'a, R, M> {
    builder
        .on_navigation(navigation::is_app_url)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_download(|_, _| false)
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
        .center()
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

    use tauri::ipc::{CallbackFn, InvokeBody};
    use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
    use tauri::webview::InvokeRequest;
    use tauri::{App, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
    use tempfile::{TempDir, tempdir};

    use super::*;
    use crate::commands::COMMANDS;
    use crate::status::Database;
    use crate::{commands_of, context};

    /// The only window that can call each command.
    const OWNERS: &[(&str, &str)] = &[("app_status", MAIN), ("protected_open", MAIN)];

    fn app() -> (App<MockRuntime>, TempDir) {
        let app = commands_of(mock_builder()).build(context()).unwrap();
        let dir = tempdir().unwrap();
        let path = dir.path().join("app.db");
        app.manage(tauri::async_runtime::block_on(Database::open(&path)));
        app.manage(Profiles::new(dir.path().join("protected")));
        open_main(app.handle()).unwrap();
        (app, dir)
    }

    fn call(window: &WebviewWindow<MockRuntime>, command: &str, body: serde_json::Value) -> String {
        let request = InvokeRequest {
            cmd: command.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: window.url().unwrap(),
            body: InvokeBody::Json(body),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.into(),
        };
        match get_ipc_response(window, request) {
            Ok(_) => "ok".into(),
            Err(error) => error.to_string(),
        }
    }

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
                let answer = call(&window, command, serde_json::json!({}));
                assert!(!answer.contains("not found"), "{command}: {answer}");
                let allowed = !answer.contains("not allowed");
                assert_eq!(allowed, label == *owner, "{command} from {label}: {answer}");
            }
        }
    }

    #[test]
    fn the_main_window_opens_each_section() {
        for section in ["approvals", "keys", "domains", "limits"] {
            let (app, _dir) = app();
            let main = app.get_webview_window(MAIN).unwrap();
            let body = serde_json::json!({ "section": section });
            assert_eq!(call(&main, "protected_open", body), "ok");
            let protected = app.get_webview_window(PROTECTED).unwrap();
            assert_eq!(protected.url().unwrap().fragment(), Some(section));
        }
    }

    #[test]
    fn nothing_but_a_section_can_be_opened() {
        let (app, _dir) = app();
        let main = app.get_webview_window(MAIN).unwrap();
        for section in ["", "Keys", "keys?x", "https://example.com"] {
            let body = serde_json::json!({ "section": section });
            assert_ne!(call(&main, "protected_open", body), "ok", "{section}");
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
