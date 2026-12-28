//! Opens links in the system browser, after the user sees the whole address.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{Runtime, State, Url, WebviewWindow};

use crate::status::AppError;

const MAX_LENGTH: usize = 2048;

/// Set while a question is on the screen, so that a page cannot fill it with them.
#[derive(Default)]
pub(crate) struct Asking(AtomicBool);

struct Turn<'a>(&'a AtomicBool);

impl Asking {
    fn start(&self) -> Option<Turn<'_>> {
        (!self.0.swap(true, Ordering::AcqRel)).then_some(Turn(&self.0))
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[tauri::command]
pub(crate) async fn link_open<R: Runtime>(
    window: WebviewWindow<R>,
    asking: State<'_, Asking>,
    url: String,
) -> Result<(), AppError> {
    let url = check(&url).ok_or_else(|| AppError::refused("validation_failed", &"url"))?;
    let _turn = asking
        .start()
        .ok_or_else(|| AppError::refused("link_busy", &"another link waits for an answer"))?;
    let opened = tauri::async_runtime::spawn_blocking(move || ask_and_open(&window, &url)).await;
    match opened {
        Ok(true) => Ok(()),
        _ => Err(AppError::refused("link_not_opened", &"no browser")),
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

/// Returns false if the browser could not be opened. A "no" is not a failure.
#[cfg(all(windows, not(test)))]
fn ask_and_open<R: Runtime>(window: &WebviewWindow<R>, url: &Url) -> bool {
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
    answer != MessageDialogResult::Custom(OPEN.into()) || open::that_detached(url.as_str()).is_ok()
}

#[cfg(any(not(windows), test))]
fn ask_and_open<R: Runtime>(_: &WebviewWindow<R>, _: &Url) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tauri::Manager;

    use super::*;
    use crate::testing::{app, call};
    use crate::windows::MAIN;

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
        let turn = app.state::<Asking>().inner().start();
        assert_eq!(open("https://example.com"), "link_busy");
        drop(turn);
        assert_eq!(open("https://example.com"), "link_not_opened");
    }
}
