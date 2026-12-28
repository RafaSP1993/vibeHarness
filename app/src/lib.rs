//! The desktop app: windows, commands and their permissions.

mod chat;
#[cfg(test)]
mod commands;
#[cfg(any(feature = "demo", test))]
mod demo;
mod links;
mod log;
mod navigation;
mod protected;
#[cfg(windows)]
mod single_instance;
mod status;
#[cfg(test)]
mod testing;
mod windows;

use std::error::Error;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use providers::Provider;
use tauri::async_runtime::block_on;
use tauri::{App, AppHandle, Builder, Context, Manager, RunEvent, Runtime};

#[cfg(windows)]
use tokio::sync::Notify;

use chat::Chat;
use links::Asking;
use protected::Keys;
use status::Database;
use windows::Profiles;

/// The app does not wait longer than this for pending work when it ends.
const CLOSE_LIMIT: Duration = Duration::from_secs(10);

pub fn run() {
    let context = context();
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
    let app = commands_of(Builder::default())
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
        if let RunEvent::Exit = event {
            block_on(close(app));
        }
    });
}

/// The real configuration, also for the tests.
fn context<R: Runtime>() -> Context<R> {
    tauri::generate_context!()
}

fn commands_of<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder.invoke_handler(tauri::generate_handler![
        status::app_status,
        windows::protected_open,
        links::link_open,
        chat::models_list,
        chat::instances_list,
        chat::instances_create,
        chat::messages_list,
        chat::messages_send,
        chat::turns_stop,
        chat::turns_retry,
        chat::spending_today,
        chat::updates_open,
        chat::updates_watch,
        chat::updates_read,
        protected::approvals_list,
        protected::approvals_decide,
        protected::provider_keys_list,
        protected::provider_key_set,
        protected::provider_key_delete,
        protected::domains_list,
        protected::domains_save,
        protected::budgets_get,
        protected::budgets_save,
        links::privacy_panel_open,
    ])
}

fn set_up(app: &App) -> tauri::Result<()> {
    let folder = app.path().app_local_data_dir()?;
    // What is approved in the demo must not reach the real data.
    #[cfg(feature = "demo")]
    let folder = folder.join("demo");
    log::start(&folder.join("logs"));
    log::write(log::Level::Info, "app_started", &[]);
    prepare(app.handle(), &folder)?;
    #[cfg(feature = "demo")]
    if let Ok(store) = app.state::<Database>().store() {
        let _ = block_on(demo::fill(store));
    }
    Ok(())
}

/// Opens the data in `folder` and then the main window.
fn prepare<R: Runtime>(app: &AppHandle<R>, folder: &Path) -> tauri::Result<()> {
    let database = block_on(Database::open(&folder.join("vibeharness.db")));
    let keys = Keys::new();
    let provider = provider(&keys)?;
    app.manage(block_on(Chat::open(&database, provider)));
    app.manage(database);
    app.manage(keys);
    app.manage(Asking::default());
    app.manage(Profiles::new(folder.join("protected")));
    windows::open_main(app)
}

/// The demo and the tests have a model without network or cost.
#[cfg(all(feature = "demo", not(test)))]
fn provider(_keys: &Keys) -> tauri::Result<Arc<dyn Provider>> {
    Ok(Arc::new(demo::model()))
}

#[cfg(test)]
fn provider(_keys: &Keys) -> tauri::Result<Arc<dyn Provider>> {
    Ok(Arc::new(engine::simulated::Simulated::default()))
}

#[cfg(not(any(feature = "demo", test)))]
fn provider(keys: &Keys) -> tauri::Result<Arc<dyn Provider>> {
    let limits = security::NetworkLimits::default();
    let exit = security::Exit::new(keys.store(), limits).map_err(std::io::Error::other)?;
    Ok(Arc::new(providers::mistral::Mistral::new(Arc::new(exit))))
}

/// Saves what is pending, and closes the database at the end.
async fn close<R: Runtime>(app: &AppHandle<R>) {
    if let Some(chat) = app.try_state::<Chat>() {
        chat.close().await;
    }
    if let Some(database) = app.try_state::<Database>() {
        match tokio::time::timeout(CLOSE_LIMIT, database.close()).await {
            Ok(()) => log::write(log::Level::Info, "app_ended", &[]),
            Err(_) => log::write(log::Level::Error, "database_close_too_slow", &[]),
        }
    }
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
        let say = |step: &'static str, ok: bool| {
            let minimized = window.is_minimized().unwrap_or(false);
            log::write(log::Level::Info, step, &[("ok", log::Value::Number(ok.into())), ("minimized", log::Value::Number(minimized.into()))]);
        };
        say("before", true);
        say("show", window.show().is_ok());
        say("unminimize", window.unminimize().is_ok());
        say("set_focus", window.set_focus().is_ok());
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(150));
            say("later", true);
        }
    }
}
