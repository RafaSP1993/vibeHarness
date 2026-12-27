//! The desktop app: windows, commands and their permissions.

mod log;
mod navigation;
#[cfg(windows)]
mod single_instance;
mod status;

use std::error::Error;
#[cfg(windows)]
use std::sync::Arc;
use std::time::Duration;

use tauri::async_runtime::block_on;
use tauri::webview::NewWindowResponse;
use tauri::{App, Manager, RunEvent, WebviewWindowBuilder};

#[cfg(windows)]
use tokio::sync::Notify;

use status::Database;

/// The app does not wait longer than this for pending work when it ends.
const CLOSE_LIMIT: Duration = Duration::from_secs(10);

pub fn run() {
    let context = tauri::generate_context!();
    // Goes first, so that a second copy ends before it opens the database.
    #[cfg(windows)]
    let first = {
        let name = single_instance::pipe_name(&context.config().identifier);
        match block_on(single_instance::claim(&name)) {
            Ok(Some(first)) => first,
            Ok(None) => return,
            Err(error) => stop(&error),
        }
    };
    #[cfg(windows)]
    let closing = Arc::new(Notify::new());
    #[cfg(windows)]
    let listener_closing = closing.clone();
    let app = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![status::app_status])
        .setup(move |app| {
            set_up(app).unwrap_or_else(|error| stop(&error));
            #[cfg(windows)]
            {
                let app = app.handle().clone();
                tauri::async_runtime::spawn(
                    first.listen(listener_closing, move || show_main_window(&app)),
                );
            }
            Ok(())
        })
        .build(context)
        .unwrap_or_else(|error| stop(&error));
    app.run(move |app, event| {
        #[cfg(windows)]
        if let RunEvent::Exit = event {
            closing.notify_one();
        }
        if let RunEvent::Exit = event
            && let Some(database) = app.try_state::<Database>()
        {
            let closed =
                block_on(async { tokio::time::timeout(CLOSE_LIMIT, database.close()).await });
            match closed {
                Ok(()) => log::write(log::Level::Info, "app_ended", &[]),
                Err(_) => log::write(log::Level::Error, "database_close_too_slow", &[]),
            }
        }
    });
}

fn set_up(app: &App) -> tauri::Result<()> {
    let folder = app.path().app_local_data_dir()?;
    log::start(&folder.join("logs"));
    log::write(log::Level::Info, "app_started", &[]);
    app.manage(block_on(Database::open(&folder.join("vibeharness.db"))));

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

/// Ends the app when it cannot open its window.
fn stop(error: &dyn Error) -> ! {
    eprintln!("the app cannot start: {error}");
    #[cfg(windows)]
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("vibeHarness no puede abrirse")
        .set_description(error.to_string())
        .show();
    std::process::exit(1);
}

#[cfg(windows)]
fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}
