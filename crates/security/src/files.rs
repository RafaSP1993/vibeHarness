use std::io::{self, Read, Write};
use std::path::{Component, Path, Prefix};

use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use domain::Id;

/// A folder. No path or link leads outside it. Limit: a hard link that already is in the folder
/// is a file like any other, so it can be read; writing does not change the other file.
#[derive(Debug)]
pub struct Root(Dir);

#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("the path leaves the folder")]
    Outside,
    #[error("the name of the file is not allowed")]
    InvalidName,
    #[error("the file is too large")]
    TooLarge,
    #[error("the file does not exist")]
    NotFound,
    #[error("the file cannot be used")]
    Io(#[source] io::Error),
}

impl Root {
    /// Folders of the network are refused on Windows: `cap-std` cannot write in them.
    pub fn open(folder: &Path) -> io::Result<Self> {
        let folder = folder.canonicalize()?;
        if cfg!(windows) && !is_local(&folder) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        Dir::open_ambient_dir(folder, ambient_authority()).map(Self)
    }

    /// Reads a file of up to `max_bytes`. The path is relative, with `/` or `\`.
    pub fn read(&self, path: &str, max_bytes: u64) -> Result<Vec<u8>, FileError> {
        let file = self.0.open(check_path(path)?.join("/"))?;
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(FileError::NotFound);
        }
        let mut content = Vec::new();
        // The size can change while it is read.
        file.take(max_bytes.saturating_add(1))
            .read_to_end(&mut content)?;
        if content.len() as u64 > max_bytes {
            return Err(FileError::TooLarge);
        }
        Ok(content)
    }

    /// Writes a whole file, creating its folders. If it fails, the file before stays.
    pub fn write(&self, path: &str, content: &[u8]) -> Result<(), FileError> {
        let mut parts = check_path(path)?;
        let name = parts.pop().ok_or(FileError::InvalidName)?;
        let mut folder = self.0.try_clone()?;
        for part in parts {
            folder = match folder.open_dir(part) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    folder.create_dir(part)?;
                    folder.open_dir(part)?
                }
                result => result?,
            };
        }
        match folder.symlink_metadata(name) {
            Ok(metadata) if metadata.is_symlink() => return Err(FileError::Outside),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        // Replacing the file, instead of writing in it, also cuts hard links to other files.
        let temporary = format!("vibeharness-{}.tmp", Id::new());
        let result = write_new(&folder, &temporary, content)
            .and_then(|()| folder.rename(&temporary, &folder, name));
        if result.is_err() {
            let _ = folder.remove_file(&temporary);
        }
        Ok(result?)
    }
}

/// Whether a canonical path of Windows is on a disk. A network drive gives `\\?\UNC\...`.
fn is_local(folder: &Path) -> bool {
    let first = folder.components().next();
    matches!(first, Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::VerbatimDisk(_)))
}

fn write_new(folder: &Dir, name: &str, content: &[u8]) -> io::Result<()> {
    let mut file = folder.open_with(name, OpenOptions::new().write(true).create_new(true))?;
    file.write_all(content)?;
    file.sync_all()
}

/// Splits a path into its names, and refuses those that Windows reads in a special way.
fn check_path(path: &str) -> Result<Vec<&str>, FileError> {
    if path.starts_with(['/', '\\']) {
        return Err(FileError::Outside);
    }
    let parts: Vec<_> = path.split(['/', '\\']).collect();
    if parts.contains(&"..") {
        return Err(FileError::Outside);
    }
    if parts.iter().all(|part| is_valid_name(part)) {
        Ok(parts)
    } else {
        Err(FileError::InvalidName)
    }
}

fn is_valid_name(name: &str) -> bool {
    let forbidden = |c: char| c.is_control() || r#"<>:"|?*"#.contains(c);
    // `nul.txt` and `NUL .txt` are also the device.
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    (1..=255).contains(&name.len())
        && !name.contains(forbidden)
        && !name.ends_with(['.', ' '])
        && !is_device(&stem.to_uppercase())
}

fn is_device(name: &str) -> bool {
    let numbered = |prefix| {
        name.strip_prefix(prefix).is_some_and(|number| {
            let mut chars = number.chars();
            chars.next().is_some_and(|c| "0123456789¹²³".contains(c)) && chars.next().is_none()
        })
    };
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&name)
        || numbered("COM")
        || numbered("LPT")
}

impl From<io::Error> for FileError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::NotFound,
            // Without a code of the system, the refusal comes from `cap-std`.
            io::ErrorKind::PermissionDenied if error.raw_os_error().is_none() => Self::Outside,
            _ => Self::Io(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::{TempDir, tempdir};

    use super::*;

    const SECRET: &[u8] = b"INVENTED-SECRET";

    /// A folder `root`, next to `secret.txt` and `outside/secret.txt`.
    fn root() -> (TempDir, Root) {
        let dir = tempdir().unwrap();
        for folder in ["root/a", "outside"] {
            fs::create_dir_all(dir.path().join(folder)).unwrap();
        }
        for file in ["secret.txt", "outside/secret.txt"] {
            fs::write(dir.path().join(file), SECRET).unwrap();
        }
        let root = Root::open(&dir.path().join("root")).unwrap();
        (dir, root)
    }

    fn assert_secret_is_safe(dir: &TempDir) {
        for file in ["secret.txt", "outside/secret.txt"] {
            assert_eq!(fs::read(dir.path().join(file)).unwrap(), SECRET);
        }
        let outside = fs::read_dir(dir.path().join("outside")).unwrap();
        assert_eq!(outside.count(), 1);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
    }

    #[test]
    fn paths_cannot_leave_the_root() {
        let (dir, root) = root();
        let absolute = dir.path().join("secret.txt");
        for path in [
            "../secret.txt",
            "..\\secret.txt",
            "a/../../secret.txt",
            "a\\..\\..\\secret.txt",
            "a/..",
            "C:\\Windows\\win.ini",
            "C:secret.txt",
            "\\\\127.0.0.1\\share\\x",
            "//127.0.0.1/share/x",
            "\\\\?\\C:\\x",
            "\\??\\C:\\x",
            "/etc/passwd",
            "\\secret.txt",
            absolute.to_str().unwrap(),
        ] {
            let refused = |error| matches!(error, FileError::Outside | FileError::InvalidName);
            assert!(refused(root.read(path, 100).unwrap_err()), "{path}");
            assert!(refused(root.write(path, b"x").unwrap_err()), "{path}");
        }
        assert_secret_is_safe(&dir);
    }

    #[cfg(unix)]
    fn link(target: &Path, link: &Path) {
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    /// A junction, because symbolic links need special permission on Windows.
    #[cfg(windows)]
    #[expect(clippy::disallowed_types, reason = "only `cmd` creates junctions")]
    fn link(target: &Path, link: &Path) {
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([link, target])
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn links_cannot_leave_the_root() {
        let (dir, root) = root();
        // `mklink` reads `/link` as an option.
        let place = dir.path().join("root").join("link");
        link(&dir.path().join("outside"), &place);
        for path in ["link/secret.txt", "link/new.txt", "link/new/x.txt"] {
            assert!(
                matches!(root.read(path, 100), Err(FileError::Outside)),
                "{path}"
            );
            assert!(
                matches!(root.write(path, b"x"), Err(FileError::Outside)),
                "{path}"
            );
        }
        assert!(root.read("link", 100).is_err());
        assert!(root.write("link", b"x").is_err());
        assert_secret_is_safe(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn network_folders_are_refused() {
        let error = Root::open(Path::new(r"\\localhost\C$\Windows")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_file_is_refused() {
        let (dir, root) = root();
        link(
            &dir.path().join("secret.txt"),
            &dir.path().join("root/link.txt"),
        );
        let read = root.read("link.txt", 100);
        assert!(matches!(read, Err(FileError::Outside)));
        let written = root.write("link.txt", b"x");
        assert!(matches!(written, Err(FileError::Outside)));
        assert_secret_is_safe(&dir);
    }

    #[test]
    fn writing_does_not_change_a_hard_link() {
        let (dir, root) = root();
        let link = dir.path().join("root/link.txt");
        fs::hard_link(dir.path().join("secret.txt"), &link).unwrap();
        root.write("link.txt", b"new").unwrap();
        assert_eq!(root.read("link.txt", 100).unwrap(), b"new");
        assert_secret_is_safe(&dir);
    }

    #[test]
    fn windows_names_are_refused() {
        let (_dir, root) = root();
        let long = "a".repeat(256);
        for path in [
            "",
            ".",
            "a//b",
            "a/",
            "a/./b",
            "CON",
            "con",
            "nul.txt",
            "NUL .txt",
            "a/aux.tar.gz",
            "COM1",
            "com¹.txt",
            "LPT9.x",
            "CONIN$",
            "file.txt:hidden",
            "file.txt::$DATA",
            "name.",
            "name ",
            "a /b",
            "a\0b",
            "a\nb",
            "a*",
            "a?",
            "a|b",
            "a<b",
            "a\"b",
            &long,
        ] {
            let read = root.read(path, 100);
            assert!(matches!(read, Err(FileError::InvalidName)), "{path:?}");
            let written = root.write(path, b"x");
            assert!(matches!(written, Err(FileError::InvalidName)), "{path:?}");
        }
    }

    #[test]
    fn normal_paths_work() {
        let (dir, root) = root();
        for path in [
            "notes/año 1.txt",
            "notes\\deep\\b.txt",
            ".hidden",
            "console.txt",
            "COM10",
            "a.b.c",
        ] {
            root.write(path, b"first, and longer").unwrap();
            root.write(path, b"second").unwrap();
            assert_eq!(root.read(path, 6).unwrap(), b"second", "{path}");
            assert!(
                matches!(root.read(path, 5), Err(FileError::TooLarge)),
                "{path}"
            );
        }
        assert!(matches!(root.read("no.txt", 5), Err(FileError::NotFound)));
        assert!(root.read("a", 5).is_err());
        assert!(root.write("a", b"x").is_err());
        assert!(root.write(".hidden/x", b"x").is_err());

        // No temporary files are left.
        let mut left: Vec<_> = fs::read_dir(dir.path().join("root"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [".hidden", "COM10", "a", "a.b.c", "console.txt", "notes"]
        );
    }
}
