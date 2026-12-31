//! Encrypted copies of the database: when, where, and how to return to one.

pub(crate) mod commands;
mod names;
mod swap;
#[cfg(test)]
mod tests;

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use backup::{BackupError, Key};
use security::{KeyError, KeyStore};
use serde::{Deserialize, Serialize};
use store::audit::{self, Actor, Entry};
use store::{AllowedProviders, Millis, Retention, Spent, Store, StoreError};
use tauri::async_runtime::block_on;

pub(crate) use names::{Copy, Kind};
pub(crate) use swap::{DATABASE, confirm, finish, undo};

use crate::log::{self, Level, Value};
use crate::status::AppError;

const SETTINGS: &str = "backups.json";
const STAGING: &str = "copy.part";
const CHECKING: &str = "check.part";
const RESTORING: &str = "restore.part";

#[derive(Debug, thiserror::Error)]
pub(crate) enum Problem {
    #[error("the folder of the copies is not there")]
    FolderMissing,
    #[error("the folder of the copies cannot be used")]
    FolderNotWritable,
    #[error("there is no copy with this name")]
    NotFound,
    #[error("the copy needs its recovery key")]
    NeedsRecovery,
    #[error(transparent)]
    Copy(#[from] BackupError),
    #[error(transparent)]
    Database(#[from] StoreError),
    #[error(transparent)]
    Key(#[from] KeyError),
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl Problem {
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::FolderMissing => "backup_folder_missing",
            Self::FolderNotWritable => "backup_folder_not_writable",
            Self::NotFound => "backup_not_found",
            Self::NeedsRecovery | Self::Copy(BackupError::WrongKey) => "backup_needs_recovery",
            Self::Copy(BackupError::BadRecovery) => "backup_bad_recovery",
            Self::Copy(BackupError::NewerFormat)
            | Self::Database(StoreError::SchemaTooNew { .. }) => "backup_too_new",
            Self::Copy(BackupError::Damaged) | Self::Database(StoreError::Corrupt { .. }) => {
                "backup_damaged"
            }
            Self::Key(_) => "key_store_unavailable",
            _ => "backup_failed",
        }
    }
}

impl From<Problem> for AppError {
    fn from(problem: Problem) -> Self {
        // The text could have a path. The code is enough.
        Self::refused(problem.code(), &problem.code())
    }
}

/// Outside the database: a restore must not change them, and they are needed before it opens.
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct Settings {
    folder: Option<PathBuf>,
    /// Their copies are still listed, and grow old like the others.
    earlier: Vec<PathBuf>,
    recovery_saved: bool,
}

/// Every call works with files and can take long: not for an async thread.
pub(crate) struct Backups {
    data: PathBuf,
    keys: Arc<dyn KeyStore>,
    settings: Mutex<Settings>,
    /// One copy or restore at a time.
    working: Mutex<()>,
    problem: Mutex<Option<&'static str>>,
    undone: AtomicBool,
}

impl Backups {
    pub(crate) fn new(data: &Path, keys: Arc<dyn KeyStore>) -> Self {
        let settings = fs::read(data.join(SETTINGS)).ok();
        let settings = settings.and_then(|text| serde_json::from_slice(&text).ok());
        for left in [STAGING, CHECKING, RESTORING] {
            let _ = swap::remove(data, left);
        }
        Self {
            data: data.into(),
            keys,
            settings: Mutex::new(settings.unwrap_or_default()),
            working: Mutex::new(()),
            problem: Mutex::new(None),
            undone: AtomicBool::new(false),
        }
    }

    pub(crate) fn folder(&self) -> PathBuf {
        let chosen = lock(&self.settings).folder.clone();
        chosen.unwrap_or_else(|| self.own_folder())
    }

    /// Used until the user picks another one, and always before a big change.
    fn own_folder(&self) -> PathBuf {
        self.data.join("backups")
    }

    pub(crate) fn set_folder(&self, folder: PathBuf) -> Result<(), Problem> {
        let test = folder.join(format!("{}.part", names::name(Kind::Manual, 0)));
        fs::write(&test, "").map_err(|_| Problem::FolderNotWritable)?;
        swap::delete(&test)?;
        self.change(|settings| {
            settings.earlier.extend(settings.folder.take());
            settings.earlier.retain(|earlier| *earlier != folder);
            settings.folder = Some(folder);
        })
    }

    /// If the user said that the recovery key is in a safe place.
    pub(crate) fn recovery_saved(&self) -> bool {
        lock(&self.settings).recovery_saved
    }

    pub(crate) fn set_recovery_saved(&self) -> Result<(), Problem> {
        self.change(|settings| settings.recovery_saved = true)
    }

    fn change(&self, change: impl FnOnce(&mut Settings)) -> Result<(), Problem> {
        let mut settings = lock(&self.settings);
        let mut new = settings.clone();
        change(&mut new);
        let text = serde_json::to_vec(&new).map_err(io::Error::other)?;
        let staged = self.data.join(format!("{SETTINGS}.part"));
        fs::write(&staged, text)?;
        fs::rename(staged, self.data.join(SETTINGS))?;
        *settings = new;
        Ok(())
    }

    /// Why the last copy failed, if it did.
    pub(crate) fn problem(&self) -> Option<&'static str> {
        *lock(&self.problem)
    }

    /// The newest one first.
    pub(crate) fn list(&self) -> Vec<Copy> {
        let mut copies: Vec<_> = self.files().into_iter().map(|(copy, _)| copy).collect();
        copies.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.name.cmp(&a.name)));
        copies
    }

    /// Without repeating any.
    fn folders(&self) -> Vec<PathBuf> {
        let mut folders = vec![self.folder()];
        let earlier = lock(&self.settings).earlier.clone();
        for folder in earlier.into_iter().chain([self.own_folder()]) {
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        folders
    }

    /// The copies made with the key of this computer. Without it, none can be known.
    fn own_files(&self) -> Vec<(Copy, PathBuf)> {
        let Ok(Some(key)) = self.saved_key() else {
            return Vec::new();
        };
        let mut files = self.files();
        files.retain(|(_, path)| {
            let file = File::open(path).ok();
            file.is_some_and(|mut file| backup::is_of(&key, &mut file).unwrap_or(false))
        });
        files
    }

    pub(crate) fn newest_own(&self) -> Option<Millis> {
        self.own_files().iter().map(|(copy, _)| copy.at).max()
    }

    fn files(&self) -> Vec<(Copy, PathBuf)> {
        let files = self.folders();
        let files = files.iter().flat_map(fs::read_dir).flatten().flatten();
        files
            .filter_map(|file| {
                let size = file.metadata().ok().filter(fs::Metadata::is_file)?.len();
                let copy = names::parse(file.file_name().to_str()?, size)?;
                Some((copy, file.path()))
            })
            .collect()
    }

    /// Makes the copy of the day if it is missing, and then deletes the old ones. It says whether
    /// there is a copy of today.
    pub(crate) fn daily(&self, store: &Store, now: Millis) -> bool {
        // The problem is kept for the screen, and it tries again in an hour.
        let own: Vec<_> = (self.own_files().into_iter())
            .map(|(copy, _)| copy)
            .collect();
        !names::is_due(&own, now) || self.make(Kind::Daily, store, now).is_ok()
    }

    pub(crate) fn make(&self, kind: Kind, store: &Store, now: Millis) -> Result<Copy, Problem> {
        self.copy(kind, now, |to| block_on(store.snapshot(to)))
    }

    /// Before an update changes a database that is not open yet.
    pub(crate) fn before_update(&self, now: Millis) -> Result<(), Problem> {
        let database = self.data.join(DATABASE);
        self.copy(Kind::BeforeUpdate, now, |to| {
            store::snapshot_of(&database, to)
        })
        .map(drop)
    }

    fn copy(
        &self,
        kind: Kind,
        now: Millis,
        snapshot: impl FnOnce(&Path) -> Result<(), StoreError>,
    ) -> Result<Copy, Problem> {
        let _working = lock(&self.working);
        let made = self.try_copy(kind, now, snapshot);
        for left in [STAGING, CHECKING] {
            let _ = swap::delete(&self.data.join(left));
        }
        let code = made.as_ref().err().map(Problem::code);
        *lock(&self.problem) = code;
        match (&made, code) {
            (_, Some(code)) => log::write(
                Level::Error,
                "backup_failed",
                &[("code", Value::Code(code))],
            ),
            (Ok(copy), None) => {
                let size = i64::try_from(copy.size).unwrap_or(i64::MAX);
                log::write(Level::Info, "backup_made", &[("size", Value::Number(size))]);
                // The user can still need any of them to go back.
                if kind != Kind::BeforeRestore {
                    self.delete_old(now);
                }
            }
            _ => {}
        }
        made
    }

    fn try_copy(
        &self,
        kind: Kind,
        now: Millis,
        snapshot: impl FnOnce(&Path) -> Result<(), StoreError>,
    ) -> Result<Copy, Problem> {
        let own = self.own_folder();
        let folder = match kind {
            Kind::Daily | Kind::Manual => self.folder(),
            Kind::BeforeUpdate | Kind::BeforeRestore => own.clone(),
        };
        if folder == own {
            fs::create_dir_all(&own)?;
        } else if !folder.is_dir() {
            // It could be a disk that is not connected.
            return Err(Problem::FolderMissing);
        }
        let key = self.key()?;
        let staged = self.data.join(STAGING);
        snapshot(&staged)?;

        let name = names::name(kind, now);
        let part = folder.join(format!("{name}.part"));
        let made = seal(&key, &staged, &part).and_then(|()| {
            // Only what can be opened again is a copy.
            open_and_check(&key, &part, &self.data.join(CHECKING))?;
            fs::rename(&part, folder.join(&name))?;
            Ok(fs::metadata(folder.join(&name))?.len())
        });
        if made.is_err() {
            let _ = swap::delete(&part);
        }
        names::parse(&name, made?).ok_or(Problem::NotFound)
    }

    fn delete_old(&self, now: Millis) {
        // The ones of another computer can be all that is left of it.
        let files = self.own_files();
        let copies: Vec<_> = files.iter().map(|(copy, _)| copy.clone()).collect();
        let old = names::to_delete(&copies, now);
        for (copy, path) in files {
            if old.contains(&copy.name) {
                let _ = swap::delete(&path);
            }
        }
        let folders = self.folders();
        for file in folders.iter().flat_map(fs::read_dir).flatten().flatten() {
            let name = file.file_name();
            let cut = (name.to_str())
                .and_then(|name| name.strip_suffix(".part"))
                .and_then(|name| names::parse(name, 0));
            // A recent one can be of another computer, which is making it now.
            if cut.is_some_and(|cut| now - cut.at > names::DAY) {
                let _ = swap::delete(&file.path());
            }
        }
    }

    /// The key of the copies. The first copy creates it.
    fn key(&self) -> Result<Key, Problem> {
        if let Some(key) = self.saved_key()? {
            return Ok(key);
        }
        let key = Key::new()?;
        security::save_backup_key(&*self.keys, &key.to_recovery())?;
        // A new key is not the one that the user kept.
        self.change(|settings| settings.recovery_saved = false)?;
        Ok(key)
    }

    /// An unreadable key is an error, never a reason to create another one.
    fn saved_key(&self) -> Result<Option<Key>, Problem> {
        match security::backup_key(&*self.keys)? {
            Some(text) => Ok(Some(Key::from_recovery(&text)?)),
            None => Ok(None),
        }
    }

    /// For the user to keep it in a safe place.
    pub(crate) fn recovery(&self) -> Result<String, Problem> {
        let _working = lock(&self.working);
        Ok(self.key()?.to_recovery().to_string())
    }

    /// Leaves everything ready, and the next start changes the database.
    pub(crate) fn restore(
        &self,
        name: &str,
        recovery: Option<&str>,
        store: &Store,
        now: Millis,
    ) -> Result<(), Problem> {
        let files = self.files();
        let mut files = files.iter();
        let (_, path) = files
            .find(|(copy, _)| copy.name == name)
            .ok_or(Problem::NotFound)?;
        let key = match recovery {
            Some(text) => Key::from_recovery(text)?,
            None => self.saved_key()?.ok_or(Problem::NeedsRecovery)?,
        };
        let restored = self.data.join(RESTORING);
        let ready = open_and_check(&key, path, &restored).and_then(|()| {
            let last = block_on(store.read(audit::last_hash))?;
            self.make(Kind::BeforeRestore, store, now)?;
            let spent = block_on(store.spent_on(now))?;
            let allowed = block_on(store.all_allowed())?;
            block_on(update(&restored, last, spent, allowed))?;
            Ok(swap::prepare(&self.data, &restored)?)
        });
        if ready.is_err() {
            let _ = swap::remove(&self.data, RESTORING);
        }
        ready
    }

    /// The database of a restore did not open.
    pub(crate) fn set_undone(&self) {
        self.undone.store(true, Ordering::Relaxed);
    }

    pub(crate) fn was_undone(&self) -> bool {
        self.undone.load(Ordering::Relaxed)
    }
}

/// Opens the restored database once, so that the next start finds it ready and up to date.
async fn update(
    restored: &Path,
    last: [u8; 32],
    spent: Vec<Spent>,
    allowed: AllowedProviders,
) -> Result<(), StoreError> {
    let store = Store::open(restored)?;
    let entry = Entry {
        actor: Actor::User,
        action: "backup_restored",
        object_id: None,
        // Joins this log with the one that it replaces.
        args_hash: Some(last),
    };
    let change = async {
        store
            .write(move |connection| audit::append(connection, &entry))
            .await?;
        // Going back does not give back the money of today.
        store.add_spent(spent).await?;
        // Nor allows a provider that the user has taken out.
        store.restrict_allowed(allowed).await?;
        // What the user wanted to recover can be old enough to be deleted at once.
        if store.retention().await? != Retention::Forever {
            store.save_retention(Retention::Forever).await?;
        }
        Ok(())
    };
    let changed = change.await;
    store.close().await;
    changed
}

fn seal(key: &Key, from: &Path, to: &Path) -> Result<(), Problem> {
    let mut from = BufReader::new(File::open(from)?);
    let mut to = BufWriter::new(File::create(to)?);
    backup::seal(key, &mut from, &mut to)?;
    let to = to.into_inner().map_err(io::IntoInnerError::into_error)?;
    Ok(to.sync_all()?)
}

fn open_and_check(key: &Key, from: &Path, to: &Path) -> Result<(), Problem> {
    let mut from = BufReader::new(File::open(from)?);
    let mut file = BufWriter::new(File::create(to)?);
    backup::open(key, &mut from, &mut file)?;
    drop(file.into_inner().map_err(io::IntoInnerError::into_error)?);
    Ok(store::check_copy(to)?)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
