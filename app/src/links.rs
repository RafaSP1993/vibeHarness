//! Opens links in the system browser, after the user sees the whole address.

use tauri::{Runtime, State, Url, WebviewWindow};

use crate::question::{Asking, Question, ask};
use crate::status::AppError;

const MAX_LENGTH: usize = 2048;
/// Where Mistral's users choose if their requests can be used for training.
const PRIVACY_PANEL: &str = "https://admin.mistral.ai/";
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
    // `Url` writes everything in ASCII, so nothing in it can hide or change its order.
    let text = format!(
        "¿Abrir esta dirección en tu navegador?\n\n{url}\n\nEl sitio es: {}",
        url.host_str().unwrap_or_default()
    );
    let question = Question {
        title: "vibeHarness: abrir un enlace".into(),
        text,
        no: "No abrir",
        yes: "Abrir",
    };
    if !ask(window, asking, question).await? {
        return Ok(());
    }
    open(&url)
        .then_some(())
        .ok_or_else(|| AppError::refused("link_not_opened", &"no browser"))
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
fn open(url: &Url) -> bool {
    open::that_detached(url.as_str()).is_ok()
}

/// Outside Windows and in the tests, there is no browser.
#[cfg(any(not(windows), test))]
fn open(_: &Url) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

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
        assert_eq!(open("https://example.com"), "question_busy");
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
}
