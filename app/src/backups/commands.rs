//! Commands of the protected window for the copies.

use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use tauri::async_runtime::spawn_blocking;
use tauri::{AppHandle, Manager, Runtime, State, WebviewWindow};
use ts_rs::TS;

use super::{Backups, Copy, Kind, Problem};
use crate::chat::Chat;
use crate::question::{Asking, Question, ask};
use crate::status::{AppError, Database};

#[derive(Serialize, TS)]
#[ts(export)]
pub(crate) struct BackupsState {
    folder: String,
    copies: Vec<Copy>,
    /// The code of the last failure, until a copy is made.
    problem: Option<&'static str>,
    recovery_saved: bool,
}

type Shared<'a> = State<'a, Arc<Backups>>;

#[tauri::command]
pub(crate) async fn backups_get(backups: Shared<'_>) -> Result<BackupsState, AppError> {
    work(&backups, |backups| {
        Ok(BackupsState {
            folder: backups.folder().display().to_string(),
            copies: backups.list(),
            problem: backups.problem(),
            recovery_saved: backups.recovery_saved(),
        })
    })
    .await
}

/// What the user has to do about the copies.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub(crate) enum BackupsNotice {
    /// There is no correct copy of the last days.
    Old,
    /// The database of the last restore did not open, and the data from before is back.
    RestoreUndone,
    /// Without the recovery key, the copies are lost with this computer.
    KeyNotSaved,
}

/// Without a copy and without a problem, the first one is being made.
const OLD: store::Millis = 3 * 24 * 60 * 60 * 1000;

pub(super) fn notice(backups: &Backups, now: store::Millis) -> Option<BackupsNotice> {
    if backups.was_undone() {
        return Some(BackupsNotice::RestoreUndone);
    }
    let old = match backups.newest_own() {
        Some(at) => now - at > OLD,
        None => backups.problem().is_some(),
    };
    if old {
        return Some(BackupsNotice::Old);
    }
    (!backups.recovery_saved()).then_some(BackupsNotice::KeyNotSaved)
}

#[tauri::command]
pub(crate) async fn backups_notice(backups: Shared<'_>) -> Result<Option<BackupsNotice>, AppError> {
    work(&backups, |backups| Ok(notice(backups, store::now()))).await
}

#[tauri::command]
pub(crate) async fn backups_create(
    database: State<'_, Database>,
    backups: Shared<'_>,
) -> Result<(), AppError> {
    let store = database.store()?.clone();
    work(&backups, move |backups| {
        backups.make(Kind::Manual, &store, store::now()).map(drop)
    })
    .await
}

/// The folder comes from a system dialog, never from the page. Without a choice, nothing changes.
#[tauri::command]
pub(crate) async fn backups_folder_pick<R: Runtime>(
    window: WebviewWindow<R>,
    backups: Shared<'_>,
) -> Result<(), AppError> {
    work(&backups, move |backups| match pick(&window) {
        Some(folder) => backups.set_folder(folder),
        None => Ok(()),
    })
    .await
}

/// Replaces all the data and starts the app again, if the user accepts.
#[tauri::command]
pub(crate) async fn backups_restore<R: Runtime>(
    app: AppHandle<R>,
    window: WebviewWindow<R>,
    asking: State<'_, Asking>,
    database: State<'_, Database>,
    backups: Shared<'_>,
    name: String,
    recovery: Option<String>,
) -> Result<(), AppError> {
    let store = database.store()?.clone();
    check_quiet(&app)?;
    let copies = backups.list();
    let copy = copies.iter().find(|copy| copy.name == name);
    let copy = copy.ok_or(Problem::NotFound)?;
    let question = Question {
        title: "vibeHarness: restaurar una copia".into(),
        text: format!(
            "¿Volver a los datos del {}?\n\n\
             Todo lo que hay ahora se cambia por lo de esa copia: conversaciones, límites y \
             sitios permitidos. Lo que borraste después vuelve a aparecer, y el borrado \
             automático de conversaciones se queda apagado hasta que lo elijas otra vez. Los \
             proveedores que has quitado de un proyecto siguen quitados.\n\n\
             Antes se guarda una copia de lo que tienes ahora. La app se abrirá otra vez.",
            super::names::shown(copy.at)
        ),
        no: "No cambiar nada",
        yes: "Restaurar",
    };
    if !ask(window, &asking, question).await? {
        return Ok(());
    }
    check_quiet(&app)?;
    work(&backups, move |backups| {
        backups.restore(&name, recovery.as_deref(), &store, store::now())
    })
    .await?;
    restart(&app);
    Ok(())
}

/// The rest of a reply would be in no copy.
fn check_quiet<R: Runtime>(app: &AppHandle<R>) -> Result<(), AppError> {
    let engine = app.state::<Chat>().started();
    if engine.is_some_and(|engine| engine.is_busy()) {
        return Err(AppError::refused("turn_running", &"a reply is running"));
    }
    Ok(())
}

/// The recovery key. Only for the screen: it is in no log or file.
#[tauri::command]
pub(crate) async fn backup_key_show(backups: Shared<'_>) -> Result<String, AppError> {
    work(&backups, Backups::recovery).await
}

/// The user says that the key is in a safe place.
#[tauri::command]
pub(crate) async fn backup_key_saved(backups: Shared<'_>) -> Result<(), AppError> {
    work(&backups, Backups::set_recovery_saved).await
}

async fn work<T: Send + 'static>(
    backups: &Arc<Backups>,
    work: impl FnOnce(&Backups) -> Result<T, Problem> + Send + 'static,
) -> Result<T, AppError> {
    let backups = backups.clone();
    let done = spawn_blocking(move || work(&backups)).await;
    let done = done.map_err(|_| AppError::refused("backup_failed", &"backup_failed"))?;
    Ok(done?)
}

#[cfg(all(windows, not(test)))]
fn pick<R: Runtime>(window: &WebviewWindow<R>) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_parent(window)
        .set_title("vibeHarness: carpeta de las copias")
        .pick_folder()
}

/// Outside Windows and in the tests, the user chooses nothing.
#[cfg(any(not(windows), test))]
fn pick<R: Runtime>(_: &WebviewWindow<R>) -> Option<PathBuf> {
    None
}

fn restart<R: Runtime>(app: &AppHandle<R>) {
    // The test runtime would start the tests again.
    if cfg!(not(test)) {
        app.request_restart();
    }
}
