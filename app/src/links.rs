//! Opens links in the system browser, after the user sees the whole address.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use tauri::{Runtime, State, Url, WebviewWindow};

use crate::status::AppError;

const MAX_LENGTH: usize = 2048;
/// Where Mistral's users choose if their requests can be used for training.
const PRIVACY_PANEL: &str = "https://admin.mistral.ai/";
/// After a "no", the time without questions, so that a page cannot fill the screen with them.
const PAUSE: Duration = Duration::from_secs(3);
/// A "yes" that comes sooner is a click meant for something else.
const READ: Duration = Duration::from_secs(1);

/// Allows one question at a time.
#[derive(Default)]
pub(crate) struct Asking {
    busy: AtomicBool,
    last_no: Mutex<Option<Instant>>,
}

struct Turn<'a>(&'a Asking);

impl Asking {
    fn start(&self, now: Instant) -> Option<Turn<'_>> {
        if self.busy.swap(true, Ordering::AcqRel) {
            return None;
        }
        let turn = Turn(self);
        let last_no = *self.last_no.lock().unwrap_or_else(PoisonError::into_inner);
        let free = last_no.is_none_or(|no| now.duration_since(no) >= PAUSE);
        free.then_some(turn)
    }
}

impl Turn<'_> {
    fn refuse(self, now: Instant) {
        let mut last_no = self
            .0
            .last_no
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *last_no = Some(now);
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.busy.store(false, Ordering::Release);
    }
}

#[tauri::command]
pub(crate) async fn link_open<R: Runtime>(
    window: WebviewWindow<R>,
    asking: State<'_, Asking>,
    url: String,
) -> Result<(), AppError> {
    ask_and_open(window, &asking, &url).await
}

/// For the protected window, which cannot open any other address.
#[tauri::command]
pub(crate) async fn privacy_panel_open<R: Runtime>(
    window: WebviewWindow<R>,
    asking: State<'_, Asking>,
) -> Result<(), AppError> {
    ask_and_open(window, &asking, PRIVACY_PANEL).await
}

async fn ask_and_open<R: Runtime>(
    window: WebviewWindow<R>,
    asking: &Asking,
    url: &str,
) -> Result<(), AppError> {
    let url = check(url).ok_or_else(|| AppError::invalid("url"))?;
    let turn = asking
        .start(Instant::now())
        .ok_or_else(|| AppError::refused("link_busy", &"there was another question"))?;
    let asked = url.clone();
    let question = move || {
        accepts(|| {
            let shown = Instant::now();
            let yes = ask(&window, &asked);
            (shown.elapsed(), yes)
        })
    };
    let failed = |_| AppError::refused("link_not_opened", &"no question");
    if !tauri::async_runtime::spawn_blocking(question)
        .await
        .map_err(failed)?
    {
        turn.refuse(Instant::now());
        return Ok(());
    }
    open(&url)
        .then_some(())
        .ok_or_else(|| AppError::refused("link_not_opened", &"no browser"))
}

/// Asks again while the "yes" comes too soon. `ask` also says how long the user had to read.
fn accepts(mut ask: impl FnMut() -> (Duration, bool)) -> bool {
    loop {
        let (time, yes) = ask();
        if !yes || time >= READ {
            return yes;
        }
    }
}

/// Accepts only complete web addresses, without a user, which can look like a host.
fn check(text: &str) -> Option<Url> {
    let url: Url = text.parse().ok()?;
    let valid = matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
        && url.as_str().len() <= MAX_LENGTH;
    valid.then_some(url)
}

#[cfg(all(windows, not(test)))]
fn ask<R: Runtime>(window: &WebviewWindow<R>, url: &Url) -> bool {
    use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};

    const CLOSE: &str = "No abrir";
    const OPEN: &str = "Abrir";

    // `Url` writes everything in ASCII, so nothing in it can hide or change its order.
    let answer = MessageDialog::new()
        .set_parent(window)
        .set_level(MessageLevel::Warning)
        .set_title("vibeHarness: abrir un enlace")
        .set_description(format!(
            "¿Abrir esta dirección en tu navegador?\n\n{url}\n\nEl sitio es: {}",
            url.host_str().unwrap_or_default()
        ))
        // The first button is the default one, so an Enter by accident opens nothing.
        .set_buttons(MessageButtons::OkCancelCustom(CLOSE.into(), OPEN.into()))
        .show();
    answer == MessageDialogResult::Custom(OPEN.into())
}

#[cfg(all(windows, not(test)))]
fn open(url: &Url) -> bool {
    open::that_detached(url.as_str()).is_ok()
}

/// Outside Windows and in the tests, the answer is "yes" but there is no browser.
#[cfg(any(not(windows), test))]
fn ask<R: Runtime>(_: &WebviewWindow<R>, _: &Url) -> bool {
    std::thread::sleep(READ);
    true
}

#[cfg(any(not(windows), test))]
fn open(_: &Url) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tauri::Manager;

    use super::*;
    use crate::testing::{app, call};
    use crate::windows::{MAIN, PROTECTED, Section, open_protected};

    #[test]
    fn only_web_addresses_can_be_opened() {
        for (text, shown) in [
            ("https://example.com/a?b=1#c", "https://example.com/a?b=1#c"),
            ("HTTP://Example.com", "http://example.com/"),
            (
                "https://bänk.example/\u{202E}x",
                "https://xn--bnk-qla.example/%E2%80%AEx",
            ),
        ] {
            assert_eq!(check(text).unwrap().as_str(), shown);
        }
        let long = format!("https://example.com/{}", "a".repeat(MAX_LENGTH));
        for text in [
            "",
            "example.com",
            "//example.com",
            "file:///C:/Windows/System32/calc.exe",
            r"C:\Windows\System32\calc.exe",
            r"\\server\share",
            "javascript:alert(1)",
            "ms-msdt:/id",
            "https://example.com@evil.example/",
            "https://user:pass@example.com/",
            &long,
        ] {
            assert_eq!(check(text), None, "{text}");
        }
    }

    #[test]
    fn there_is_one_question_at_a_time() {
        let (app, _dir) = app();
        let window = app.get_webview_window(MAIN).unwrap();
        let open = |url: &str| {
            let error = call(&window, "link_open", json!({ "url": url })).unwrap_err();
            error["code"].as_str().unwrap().to_string()
        };
        assert_eq!(open("file:///x"), "validation_failed");
        assert_eq!(open("https://example.com"), "link_not_opened");
        let turn = app.state::<Asking>().inner().start(Instant::now());
        assert_eq!(open("https://example.com"), "link_busy");
        drop(turn);
        assert_eq!(open("https://example.com"), "link_not_opened");
    }

    #[test]
    fn the_privacy_panel_can_be_opened() {
        assert_eq!(check(PRIVACY_PANEL).unwrap().as_str(), PRIVACY_PANEL);
        let (app, _dir) = app();
        open_protected(app.handle(), Section::Keys).unwrap();
        let window = app.get_webview_window(PROTECTED).unwrap();
        // Without a browser here, after the question.
        let error = call(&window, "privacy_panel_open", json!({})).unwrap_err();
        assert_eq!(error["code"], "link_not_opened");
    }

    #[test]
    fn after_a_no_there_is_a_pause() {
        let asking = Asking::default();
        let now = Instant::now();
        asking.start(now).unwrap().refuse(now);
        assert!(asking.start(now + PAUSE / 2).is_none());
        assert!(asking.start(now + PAUSE).is_some());
    }

    #[test]
    fn a_yes_without_time_to_read_asks_again() {
        // Each question: how long it is on the screen, and the answer.
        for (questions, result) in [
            (vec![(READ, true)], true),
            (vec![(READ / 2, true), (READ, true)], true),
            (vec![(READ / 2, true), (READ, false)], false),
            (vec![(READ / 2, false)], false),
        ] {
            let mut left = questions.into_iter();
            assert_eq!(accepts(|| left.next().unwrap()), result);
            assert_eq!(left.next(), None);
        }
    }
}
