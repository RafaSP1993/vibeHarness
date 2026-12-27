use tauri::Url;

/// Whether an address belongs to the app itself.
pub(crate) fn is_app_url(url: &Url) -> bool {
    // On Windows, Tauri serves the app from `http://tauri.localhost`.
    let own = [
        "tauri://localhost",
        "http://tauri.localhost",
        "https://tauri.localhost",
    ];
    let development = "http://localhost:4200";
    let host = url.host_str().unwrap_or_default();
    let mut origin = format!("{}://{host}", url.scheme());
    if let Some(port) = url.port() {
        origin.push_str(&format!(":{port}"));
    }
    let plain = url.username().is_empty() && url.password().is_none();
    plain && (own.contains(&origin.as_str()) || (tauri::is_dev() && origin == development))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_app_can_be_opened() {
        let allowed = |url: &str| is_app_url(&url.parse().unwrap());
        for url in [
            "tauri://localhost/",
            "http://tauri.localhost/index.html",
            "https://tauri.localhost/",
        ] {
            assert!(allowed(url), "{url}");
        }
        for url in [
            "https://example.com/",
            "http://tauri.localhost.example.com/",
            "http://tauri.localhost:8080/",
            "http://user@tauri.localhost/",
            "http://localhost:3000/",
            "http://127.0.0.1:4200/",
            "tauri://example.com/",
            "file:///C:/Windows/win.ini",
            "data:text/html,hello",
            "about:blank",
            "javascript:alert(1)",
        ] {
            assert!(!allowed(url), "{url}");
        }
    }
}
