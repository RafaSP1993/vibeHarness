//! The app without its window: the icon next to the clock and how the app ends.

use std::collections::HashSet;
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use tauri::{AppHandle, Manager, Runtime};
#[cfg(windows)]
use tauri::{Window, WindowEvent};

use crate::chat::Chat;
use crate::question::{self, Asking, Question};
use crate::windows::MAIN;
#[cfg(windows)]
use crate::{log, notices, windows::PROTECTED};

#[cfg(windows)]
const ICON: &str = "clock";

pub(crate) struct Background {
    /// The windows that have the focus.
    front: Mutex<HashSet<String>>,
    /// Exists once the user knows that closing the window does not end the app.
    told: PathBuf,
    /// Apart, so that a page that asks something cannot stop the user from leaving.
    asking: Asking,
}

impl Background {
    pub(crate) fn new(folder: &Path) -> Self {
        Self {
            front: Mutex::default(),
            told: folder.join("window-closed"),
            asking: Asking::default(),
        }
    }

    fn focus(&self, window: &str, focused: bool) {
        if focused {
            self.front().insert(window.into());
        } else {
            self.front().remove(window);
        }
    }

    pub(crate) fn in_front(&self) -> bool {
        !self.front().is_empty()
    }

    fn front(&self) -> MutexGuard<'_, HashSet<String>> {
        self.front.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_first_time(&self) -> bool {
        let mut new = OpenOptions::new();
        new.write(true).create_new(true).open(&self.told).is_ok()
    }
}

pub(crate) fn open<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Asks only if a reply is being written. The messages that wait always wait for one.
async fn can_quit<R: Runtime>(app: &AppHandle<R>) -> bool {
    let engine = app.state::<Chat>().started();
    if !engine.is_some_and(|engine| engine.is_busy()) {
        return true;
    }
    open(app);
    let Some(window) = app.get_webview_window(MAIN) else {
        return true;
    };
    let question = Question {
        title: "vibeHarness: salir".into(),
        text: "Se está escribiendo una respuesta. Si sales, se guarda lo que haya hasta ahora, y \
               los mensajes en espera se quedan sin enviar."
            .into(),
        no: "Seguir",
        yes: "Salir",
    };
    let answer = question::ask(window, &app.state::<Background>().asking, question).await;
    answer.unwrap_or(false)
}

/// Closing the main window only hides it, if there is an icon to open it again.
#[cfg(windows)]
pub(crate) fn on_window_event(window: &Window, event: &WindowEvent) {
    let app = window.app_handle();
    let Some(background) = app.try_state::<Background>() else {
        return;
    };
    match event {
        WindowEvent::Focused(focused) => background.focus(window.label(), *focused),
        WindowEvent::Destroyed => background.focus(window.label(), false),
        WindowEvent::CloseRequested { api, .. }
            if window.label() == MAIN && app.tray_by_id(ICON).is_some() =>
        {
            api.prevent_close();
            if let Some(protected) = app.get_webview_window(PROTECTED) {
                let _ = protected.close();
            }
            let _ = window.hide();
            background.focus(MAIN, false);
            if background.is_first_time() {
                notices::show(app, notices::Notice::StillOpen);
            }
        }
        _ => {}
    }
}

#[cfg(windows)]
pub(crate) fn start(app: &tauri::App) {
    // Without the icon, closing the window ends the app.
    if add_icon(app).is_err() {
        log::write(log::Level::Error, "icon_failed", &[]);
    }
    let updates = app.state::<Chat>().updates().subscribe();
    let looking = app.handle().clone();
    let telling = app.handle().clone();
    tauri::async_runtime::spawn(notices::announce(
        updates,
        move || looking.state::<Background>().in_front(),
        move |notice| notices::show(&telling, notice),
    ));
}

/// Puts the icon next to the clock.
#[cfg(windows)]
fn add_icon(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    const QUIT: &str = "quit";
    let show = MenuItem::with_id(app, "open", "Abrir", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, QUIT, "Salir", true, None::<&str>)?;
    let mut icon = TrayIconBuilder::with_id(ICON)
        .tooltip("vibeHarness")
        .menu(&Menu::with_items(app, &[&show, &quit])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            if event.id() != QUIT {
                return open(app);
            }
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if can_quit(&app).await {
                    app.exit(0);
                }
            });
        })
        .on_tray_icon_event(|icon, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                open(icon.app_handle());
            }
        });
    if let Some(image) = app.default_window_icon() {
        icon = icon.icon(image.clone());
    }
    icon.build(app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::time::Instant;

    use tauri::async_runtime::block_on;
    use tempfile::tempdir;

    use super::*;
    use crate::testing::{app, main, new_chat, send};
    use crate::windows::PROTECTED;

    #[test]
    fn it_is_in_front_while_a_window_has_the_focus() {
        let dir = tempdir().unwrap();
        let background = Background::new(dir.path());
        assert!(!background.in_front());
        background.focus(MAIN, true);
        // The events of two windows can come in any order.
        background.focus(PROTECTED, true);
        background.focus(MAIN, false);
        assert!(background.in_front());
        background.focus(PROTECTED, false);
        assert!(!background.in_front());
    }

    #[test]
    fn the_first_time_is_only_one() {
        let dir = tempdir().unwrap();
        assert!(Background::new(dir.path()).is_first_time());
        let next_run = Background::new(dir.path());
        assert!(!next_run.is_first_time());
    }

    #[test]
    fn leaving_asks_only_while_a_reply_is_written() {
        let (app, _dir) = app();
        let handle = app.handle();
        app.state::<Asking>().says_no.store(true, Ordering::Release);
        assert!(block_on(can_quit(handle)));

        let window = main(&app);
        let chat = new_chat(&window);
        send(&window, &chat, &"una respuesta larga ".repeat(50)).unwrap();
        // Another question of a page does not count.
        let asking = app.state::<Asking>();
        let _other = asking.start(Instant::now()).unwrap();
        assert!(!block_on(can_quit(handle)));
    }
}
