//! The desktop app: windows, commands and their permissions.

mod navigation;
mod status;

use std::time::Duration;

use tauri::async_runtime::block_on;
use tauri::webview::NewWindowResponse;
use tauri::{App, AppHandle, Manager, RunEvent, WebviewWindowBuilder};

use status::Database;

/// The app does not wait longer than this for pending work when it ends.
const CLOSE_LIMIT: Duration = Duration::from_secs(10);

pub fn run() {
    let app = tauri::Builder::default()
        // Goes first, so that a second copy ends before it opens the database.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            show_main_window(app);
        }))
        .invoke_handler(tauri::generate_handler![status::app_status])
        .setup(|app| Ok(set_up(app)?))
        .build(tauri::generate_context!())
        .expect("the app can start");
    app.run(|app, event| {
        if let RunEvent::Exit = event
            && let Some(database) = app.try_state::<Database>()
        {
            let _ = block_on(async { tokio::time::timeout(CLOSE_LIMIT, database.close()).await });
        }
    });
}

fn set_up(app: &App) -> tauri::Result<()> {
    let path = app.path().app_local_data_dir()?.join("vibeharness.db");
    app.manage(block_on(Database::open(&path)));

    // Nothing but the app is ever loaded: no other pages, windows or downloads.
    for window in &app.config().app.windows {
        WebviewWindowBuilder::from_config(app, window)?
            .on_navigation(navigation::is_app_url)
            .on_new_window(|_, _| NewWindowResponse::Deny)
            .on_download(|_, _| false)
            .build()?;
    }
    Ok(())
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}
