//! The desktop app: windows, commands and their permissions.

mod allowed;
#[cfg(any(windows, test))]
mod background;
mod backups;
mod chat;
#[cfg(test)]
mod commands;
#[cfg(any(feature = "demo", test))]
mod demo;
mod links;
mod local;
mod log;
mod navigation;
#[cfg(any(windows, test))]
mod notices;
mod projects;
mod protected;
mod question;
#[cfg(windows)]
mod single_instance;
mod stats;
mod status;
#[cfg(test)]
mod testing;
mod waiting;
mod windows;

use std::error::Error;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use engine::Engine;
use providers::ollama::Ollama;
use providers::{Provider, Providers};
use store::Store;
use tauri::async_runtime::block_on;
use tauri::{App, AppHandle, Builder, Context, Manager, RunEvent, Runtime};

#[cfg(windows)]
use tokio::sync::Notify;

#[cfg(any(windows, test))]
use background::Background;
use backups::Backups;
use chat::Chat;
use protected::Keys;
use question::Asking;
use status::Database;
use windows::Profiles;

/// The app does not wait longer than this for pending work when it ends.
const CLOSE_LIMIT: Duration = Duration::from_secs(10);
/// How often it looks if the copy of the day is missing.
const COPY_CHECK: Duration = Duration::from_secs(60 * 60);
const DAY: store::Millis = 24 * 60 * 60 * 1000;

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
    let builder = commands_of(Builder::default());
    #[cfg(windows)]
    let builder = builder.on_window_event(background::on_window_event);
    let app = builder
        .setup(move |app| {
            set_up(app).unwrap_or_else(|error| stop(&error));
            // The first window can take many seconds on a busy computer.
            log::write(log::Level::Info, "window_opened", &[]);
            #[cfg(windows)]
            {
                let app = app.handle().clone();
                tauri::async_runtime::spawn(
                    first.listen(listener_closing, move || background::open(&app)),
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
        stats::stats_query,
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
        projects::projects_list,
        projects::projects_create,
        projects::projects_update,
        projects::projects_delete,
        projects::instructions_get,
        projects::instructions_save,
        projects::instructions_history,
        projects::instances_update,
        projects::instances_delete,
        projects::instances_search,
        waiting::queue_list,
        waiting::queue_edit,
        waiting::queue_remove,
        waiting::queue_send_now,
        backups::commands::backups_notice,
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
        allowed::project_providers_get,
        allowed::project_providers_save,
        allowed::default_providers_get,
        allowed::default_providers_save,
        local::local_models_list,
        local::local_models_save,
        local::local_models_remove,
        backups::commands::backups_get,
        backups::commands::backups_create,
        backups::commands::backups_folder_pick,
        backups::commands::backups_restore,
        backups::commands::backup_key_show,
        backups::commands::backup_key_saved,
        protected::retention_get,
        protected::retention_save,
        protected::retention_preview,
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
    #[cfg(windows)]
    background::start(app);
    if let Ok(store) = app.state::<Database>().store() {
        #[cfg(feature = "demo")]
        let _ = block_on(demo::fill(store));
        let backups = app.state::<Arc<Backups>>().inner().clone();
        let engine = app.state::<Chat>().started();
        tauri::async_runtime::spawn(copy_daily(backups, store.clone(), engine));
    }
    Ok(())
}

/// Copies the data and then deletes what the user no longer wants to keep, once a day.
async fn copy_daily(backups: Arc<Backups>, store: Store, engine: Option<Engine>) {
    let mut deleted_at = None;
    loop {
        let (backups, store) = (backups.clone(), store.clone());
        let now = store::now();
        let work = move || backups.daily(&store, now);
        let copied = tauri::async_runtime::spawn_blocking(work).await;
        // Without a copy, a mistake in the chosen time could not be undone.
        if matches!(copied, Ok(true))
            && deleted_at.is_none_or(|before| now - before >= DAY)
            && let Some(engine) = &engine
            && engine.delete_expired(now).await.is_ok()
        {
            deleted_at = Some(now);
        }
        tokio::time::sleep(COPY_CHECK).await;
    }
}

/// Opens the data in `folder` and then the main window.
fn prepare<R: Runtime>(app: &AppHandle<R>, folder: &Path) -> tauri::Result<()> {
    let keys = Keys::new();
    let backups = Backups::new(folder, keys.store());
    let database = open_database(folder, &backups);
    let (providers, ollama) = providers(&keys)?;
    app.manage(block_on(Chat::open(&database, providers)));
    app.manage(database);
    app.manage(keys);
    app.manage(ollama);
    app.manage(Arc::new(backups));
    app.manage(Asking::default());
    #[cfg(any(windows, test))]
    app.manage(Background::new(folder));
    app.manage(Profiles::new(folder.join("protected")));
    windows::open_main(app)
}

/// Ends a restore, and copies the data before an update changes it.
fn open_database(folder: &Path, backups: &Backups) -> Database {
    let path = folder.join(backups::DATABASE);
    if backups::finish(folder).is_err() {
        log::write(log::Level::Error, "restore_not_finished", &[]);
        return Database::refused(&path, "restore_not_finished");
    }
    // If the file cannot be read, opening it says why.
    if store::needs_migration(&path).unwrap_or(false)
        && backups.before_update(store::now()).is_err()
    {
        return Database::refused(&path, "backup_before_update_failed");
    }
    let database = block_on(Database::open(&path));
    if database.store().is_ok() {
        let _ = backups::confirm(folder);
        return database;
    }
    match backups::undo(folder) {
        Ok(true) => {
            log::write(log::Level::Error, "restore_undone", &[]);
            backups.set_undone();
            block_on(Database::open(&path))
        }
        _ => database,
    }
}

/// The demo and the tests have a model without network or cost.
#[cfg(all(feature = "demo", not(test)))]
fn providers(keys: &Keys) -> tauri::Result<(Providers, Arc<Ollama>)> {
    let ollama = Arc::new(Ollama::new(exit(keys)?));
    let list: Vec<Arc<dyn Provider>> = vec![ollama.clone()];
    let simulated = demo::models().map(|model| Arc::new(model) as Arc<dyn Provider>);
    Ok((Providers::new([list, simulated.to_vec()].concat()), ollama))
}

#[cfg(test)]
fn providers(_keys: &Keys) -> tauri::Result<(Providers, Arc<Ollama>)> {
    let nobody = std::net::SocketAddr::from(([127, 0, 0, 1], 1));
    let ollama = Arc::new(Ollama::new(Arc::new(security::testing::exit_to_local(
        nobody,
    ))));
    let list = vec![Arc::new(engine::simulated::Simulated::default()) as Arc<dyn Provider>];
    Ok((Providers::new(list), ollama))
}

#[cfg(not(any(feature = "demo", test)))]
fn providers(keys: &Keys) -> tauri::Result<(Providers, Arc<Ollama>)> {
    let exit = exit(keys)?;
    let ollama = Arc::new(Ollama::new(exit.clone()));
    let mistral = Arc::new(providers::mistral::Mistral::new(exit.clone()));
    let claude = Arc::new(providers::anthropic::Anthropic::new(exit.clone()));
    let openai = Arc::new(providers::openai::OpenAi::new(exit.clone()));
    let gemini = Arc::new(providers::gemini::Gemini::new(exit));
    let list: Vec<Arc<dyn Provider>> = vec![mistral, claude, openai, gemini, ollama.clone()];
    Ok((Providers::new(list), ollama))
}

#[cfg(not(test))]
fn exit(keys: &Keys) -> tauri::Result<Arc<security::Exit>> {
    let limits = security::NetworkLimits::default();
    let exit = security::Exit::new(keys.store(), limits).map_err(std::io::Error::other)?;
    Ok(Arc::new(exit))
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
