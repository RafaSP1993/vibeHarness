//! Technical log: one JSON line per event, in a few small files.
//! Its values are only numbers and fixed codes, so that private data cannot get in.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{io, panic};

use serde_json::{Map, json};

const FILES: usize = 5;
const FILE_LIMIT: u64 = 1_000_000;

static LOG: OnceLock<Mutex<Log>> = OnceLock::new();

#[derive(Clone, Copy, Debug)]
pub(crate) enum Level {
    Info,
    Error,
}

/// It has no variant for free text on purpose.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Value {
    Number(i64),
    Code(&'static str),
}

/// Starts the log and records every panic from now on.
pub(crate) fn start(folder: &Path) {
    if LOG
        .set(Mutex::new(Log::new(folder.into(), FILE_LIMIT)))
        .is_err()
    {
        return;
    }
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        // The text of a panic may hold private data, so only its place is saved.
        let place = info.location();
        save(
            Level::Error,
            "panic",
            [
                ("file", json!(place.map(|place| place.file()))),
                ("line", json!(place.map(|place| place.line()))),
            ],
        );
        previous(info);
    }));
}

/// Records an event. A failure to write is ignored: the log must never stop the app.
pub(crate) fn write(level: Level, event: &'static str, fields: &[(&'static str, Value)]) {
    let fields = fields.iter().map(|&(name, value)| match value {
        Value::Number(number) => (name, json!(number)),
        Value::Code(code) => (name, json!(code)),
    });
    save(level, event, fields);
}

fn save(
    level: Level,
    event: &'static str,
    fields: impl IntoIterator<Item = (&'static str, serde_json::Value)>,
) {
    let Some(log) = LOG.get() else { return };
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let level = match level {
        Level::Info => "info",
        Level::Error => "error",
    };
    let mut line = Map::new();
    line.insert("time".into(), json!(i64::try_from(time).ok()));
    line.insert("level".into(), json!(level));
    line.insert("event".into(), json!(event));
    line.extend(fields.into_iter().map(|(name, value)| (name.into(), value)));
    let line = format!("{}\n", serde_json::Value::Object(line));
    let _ = log
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .append(&line);
}

struct Log {
    folder: PathBuf,
    limit: u64,
}

impl Log {
    fn new(folder: PathBuf, limit: u64) -> Self {
        Self { folder, limit }
    }

    fn append(&mut self, line: &str) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        let mut file = self.open()?;
        let size = file.metadata()?.len();
        if size > 0 && size + line.len() as u64 > self.limit {
            // Windows does not rename an open file.
            drop(file);
            // If it fails, the current file keeps growing and the old ones stay.
            let _ = self.rotate();
            file = self.open()?;
        }
        file.write_all(line.as_bytes())
    }

    fn open(&self) -> io::Result<File> {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path(0))
    }

    /// Moves each file to the next number. The oldest one is lost.
    fn rotate(&self) -> io::Result<()> {
        // The current file goes first: if another program blocks it, the others do not move.
        let moving = self.folder.join("app.0.log");
        fs::rename(self.path(0), &moving)?;
        for number in (1..FILES - 1).rev() {
            match fs::rename(self.path(number), self.path(number + 1)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        fs::rename(moving, self.path(1))
    }

    fn path(&self, number: usize) -> PathBuf {
        self.folder.join(match number {
            0 => "app.log".into(),
            number => format!("app.{number}.log"),
        })
    }
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    fn files(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn log_rotates() {
        let dir = tempdir().unwrap();
        let folder = dir.path().join("logs");
        for number in 0..200 {
            // Opening it again each time must not lose lines or go over the limit.
            let mut log = Log::new(folder.clone(), 1000);
            log.append(&format!("{number:099}\n")).unwrap();
        }

        assert_eq!(
            files(&folder),
            [
                "app.1.log",
                "app.2.log",
                "app.3.log",
                "app.4.log",
                "app.log"
            ]
        );
        let kept: String = [
            "app.4.log",
            "app.3.log",
            "app.2.log",
            "app.1.log",
            "app.log",
        ]
        .iter()
        .map(|name| fs::read_to_string(folder.join(name)).unwrap())
        .collect();
        let expected: String = (150..200).map(|number| format!("{number:099}\n")).collect();
        assert_eq!(kept, expected);
    }

    #[test]
    fn a_blocked_rotation_loses_nothing() {
        let dir = tempdir().unwrap();
        let mut log = Log::new(dir.path().into(), 10);
        for line in ["first....\n", "second...\n"] {
            log.append(line).unwrap();
        }
        // A folder with files in the way blocks the first step, as an open file does on Windows.
        fs::create_dir_all(dir.path().join("app.0.log/blocked")).unwrap();
        for line in ["third....\n", "fourth...\n", "fifth....\n"] {
            log.append(line).unwrap();
        }

        let read = |name| fs::read_to_string(dir.path().join(name)).unwrap();
        assert_eq!(read("app.1.log"), "first....\n");
        assert_eq!(
            read("app.log"),
            "second...\nthird....\nfourth...\nfifth....\n"
        );
    }

    // One test, because the log is shared by the whole process.
    #[test]
    fn a_panic_logs_its_place_but_not_its_text() {
        let dir = tempdir().unwrap();
        write(Level::Info, "before_start", &[]);
        start(dir.path());
        write(
            Level::Error,
            "example",
            &[("count", Value::Number(7)), ("reason", Value::Code("full"))],
        );
        let line = line!() + 1;
        let _ = panic::catch_unwind(|| panic!("INVENTED-SECRET"));

        let text = fs::read_to_string(dir.path().join("app.log")).unwrap();
        let lines: Vec<serde_json::Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let find = |event| lines.iter().find(|line| line["event"] == event);
        let example = find("example").unwrap();
        assert_eq!(example["level"], "error");
        assert_eq!(example["count"], 7);
        assert_eq!(example["reason"], "full");
        assert!(example["time"].as_i64().unwrap() > 1_700_000_000_000);
        assert!(
            lines.iter().any(|entry| entry["event"] == "panic"
                && entry["line"] == line
                && entry["file"].as_str().unwrap().ends_with("log.rs")),
            "{text}"
        );
        assert!(!text.contains("INVENTED-SECRET"));
        assert!(find("before_start").is_none());
    }
}
