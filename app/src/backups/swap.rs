//! Puts a restored database in its place before it is opened. Each step is one change of name,
//! so a cut at any moment goes on at the next start.

use std::path::{Path, PathBuf};
use std::{fs, io};

pub(crate) const DATABASE: &str = "vibeharness.db";
/// A database that is complete and only waits for the next start.
const READY: &str = "restore.db";
/// The data from before the restore, until the new one opens well.
const REPLACED: &str = "replaced.db";
const FAILED: &str = "failed-restore.db";

/// Leaves a complete database for the next start.
pub(crate) fn prepare(data: &Path, restored: &Path) -> io::Result<()> {
    remove(data, REPLACED)?;
    remove(data, READY)?;
    fs::File::options().write(true).open(restored)?.sync_all()?;
    fs::rename(restored, data.join(READY))
}

/// Ends what a restore left to do.
pub(crate) fn finish(data: &Path) -> io::Result<()> {
    while let Some((from, to)) = next_step(data) {
        // Made again when the database opens. It must not stay with another database.
        delete(&data.join(format!("{DATABASE}-shm")))?;
        fs::rename(from, to)?;
    }
    Ok(())
}

/// The restored database opened well.
pub(crate) fn confirm(data: &Path) -> io::Result<()> {
    remove(data, REPLACED)?;
    remove(data, FAILED)
}

/// The restored database did not open: the earlier one returns.
pub(crate) fn undo(data: &Path) -> io::Result<bool> {
    if !data.join(REPLACED).exists() {
        return Ok(false);
    }
    remove(data, FAILED)?;
    delete(&data.join(format!("{DATABASE}-wal")))?;
    fs::rename(data.join(DATABASE), data.join(FAILED))?;
    finish(data)?;
    Ok(true)
}

fn next_step(data: &Path) -> Option<(PathBuf, PathBuf)> {
    let exists = |name: &str| data.join(name).exists();
    let wal = |name: &str| format!("{name}-wal");
    let (from, to) = if exists(READY) {
        // The WAL goes first: with it still here, the database would not be complete.
        if exists(&wal(DATABASE)) {
            (wal(DATABASE), wal(REPLACED))
        } else if exists(DATABASE) {
            (DATABASE.into(), REPLACED.into())
        } else {
            (READY.into(), DATABASE.into())
        }
    } else if exists(REPLACED) && !exists(DATABASE) {
        if exists(&wal(REPLACED)) {
            (wal(REPLACED), wal(DATABASE))
        } else {
            (REPLACED.into(), DATABASE.into())
        }
    } else {
        return None;
    };
    Some((data.join(from), data.join(to)))
}

/// A database with its other files.
pub(crate) fn remove(data: &Path, name: &str) -> io::Result<()> {
    for end in ["", "-wal", "-shm"] {
        delete(&data.join(format!("{name}{end}")))?;
    }
    Ok(())
}

pub(crate) fn delete(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use tempfile::{TempDir, tempdir};

    use super::*;

    /// The current data, with a WAL that was left behind, and a restored database.
    fn restoring() -> TempDir {
        let dir = tempdir().unwrap();
        let write = |name: &str, text: &str| fs::write(dir.path().join(name), text).unwrap();
        write("vibeharness.db", "old");
        write("vibeharness.db-wal", "old wal");
        write("vibeharness.db-shm", "old shm");
        write("staged", "new");
        prepare(dir.path(), &dir.path().join("staged")).unwrap();
        dir
    }

    fn files(dir: &TempDir) -> Vec<(String, String)> {
        let read = |entry: io::Result<fs::DirEntry>| {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            (name, fs::read_to_string(path).unwrap())
        };
        let mut files: Vec<_> = fs::read_dir(dir.path()).unwrap().map(read).collect();
        files.sort();
        files
    }

    fn file(name: &str, text: &str) -> (String, String) {
        (name.into(), text.into())
    }

    /// Does only the first steps, as if the power went out.
    fn cut(data: &Path, steps: usize) {
        for _ in 0..steps {
            let (from, to) = next_step(data).unwrap();
            fs::rename(from, to).unwrap();
        }
    }

    #[test]
    fn a_restore_cut_at_any_step_keeps_one_whole_database() {
        for steps in 0..=3 {
            let dir = restoring();
            cut(dir.path(), steps);
            finish(dir.path()).unwrap();
            confirm(dir.path()).unwrap();
            let files = files(&dir);
            let of = |(name, _): &&(String, String)| !name.ends_with("-shm");
            let files: Vec<_> = files.iter().filter(of).cloned().collect();
            assert_eq!(files, [file("vibeharness.db", "new")], "after {steps}");
        }
    }

    #[test]
    fn the_old_data_returns_if_the_new_does_not_open() {
        let old = [
            file("failed-restore.db", "new"),
            file("vibeharness.db", "old"),
            file("vibeharness.db-wal", "old wal"),
        ];
        let dir = restoring();
        finish(dir.path()).unwrap();
        fs::write(dir.path().join("vibeharness.db-wal"), "new wal").unwrap();
        assert!(undo(dir.path()).unwrap());
        assert_eq!(files(&dir), old);
        assert!(!undo(dir.path()).unwrap(), "only once");

        // Cut in the middle of the way back.
        for steps in 0..=2 {
            let dir = restoring();
            finish(dir.path()).unwrap();
            let database = dir.path().join("vibeharness.db");
            fs::rename(database, dir.path().join("failed-restore.db")).unwrap();
            cut(dir.path(), steps);
            finish(dir.path()).unwrap();
            assert_eq!(files(&dir), old, "after {steps}");
        }
    }

    #[test]
    fn without_a_restore_nothing_changes() {
        let dir = tempdir().unwrap();
        finish(dir.path()).unwrap();
        confirm(dir.path()).unwrap();
        assert!(!undo(dir.path()).unwrap());
        fs::write(dir.path().join("vibeharness.db"), "data").unwrap();
        finish(dir.path()).unwrap();
        assert!(!undo(dir.path()).unwrap());
        assert_eq!(files(&dir), [file("vibeharness.db", "data")]);
    }
}
