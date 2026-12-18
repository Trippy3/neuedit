//! Reading and saving files.
//!
//! - Files over [`LARGE_FILE_BYTES`] open only after confirmation, read-only.
//! - A [`Stamp`] taken when the file was read lets [`save`] refuse to overwrite
//!   changes another program made in the meantime.
//! - Saving writes a temporary file next to the target and renames it over the
//!   target, so a crash never leaves a half-written file. A symlink is followed
//!   and its target replaced; the target's permissions are kept. (Ownership and
//!   hard links are not preserved by the rename.)

use std::fmt;
use std::fs;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

/// Larger files open read-only after the user confirms.
pub const LARGE_FILE_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenSize {
    Normal,
    /// Confirm, then open read-only.
    Large,
}

pub fn classify(len: u64) -> OpenSize {
    if len > LARGE_FILE_BYTES {
        OpenSize::Large
    } else {
        OpenSize::Normal
    }
}

/// What the file held when it was read or saved, to detect outside changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    len: u64,
    hash: u64,
}

impl Stamp {
    pub fn of(bytes: &[u8]) -> Self {
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        Self {
            len: bytes.len() as u64,
            hash: hasher.finish(),
        }
    }
}

#[derive(Debug)]
pub struct Loaded {
    pub bytes: Vec<u8>,
    pub stamp: Stamp,
}

pub fn read(path: &Path) -> io::Result<Loaded> {
    let bytes = fs::read(path)?;
    let stamp = Stamp::of(&bytes);
    Ok(Loaded { bytes, stamp })
}

#[derive(Debug)]
pub enum SaveError {
    /// The file on disk differs from the expected stamp (changed or deleted).
    Changed,
    Io(io::Error),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SaveError::Changed => f.write_str("ほかのプログラムがファイルを変更しました"),
            SaveError::Io(error) => write!(f, "保存できません: {error}"),
        }
    }
}

impl std::error::Error for SaveError {}

impl From<io::Error> for SaveError {
    fn from(error: io::Error) -> Self {
        SaveError::Io(error)
    }
}

/// Write `bytes` to `path`. With `expected`, refuse if the file no longer matches it;
/// with `None` (a new file, or the user chose to overwrite), write unconditionally.
pub fn save(path: &Path, bytes: &[u8], expected: Option<Stamp>) -> Result<Stamp, SaveError> {
    let target = real_path(path)?;
    if let Some(expected) = expected {
        let current = match fs::read(&target) {
            Ok(current) => Some(Stamp::of(&current)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        if current != Some(expected) {
            return Err(SaveError::Changed);
        }
    }
    let permissions = fs::metadata(&target)
        .ok()
        .map(|metadata| metadata.permissions());
    let temporary = write_temporary(&target, bytes, permissions)?;
    if let Err(error) = fs::rename(&temporary, &target) {
        let _ = fs::remove_file(&temporary);
        return Err(error.into());
    }
    Ok(Stamp::of(bytes))
}

/// The file a save replaces: a symlink's target rather than the link itself.
fn real_path(path: &Path) -> io::Result<PathBuf> {
    match fs::canonicalize(path) {
        Ok(path) => Ok(path),
        // A new file: its folder must exist; the name is kept as given.
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let is_dangling_link = fs::symlink_metadata(path).is_ok();
            if is_dangling_link {
                Err(error)
            } else {
                Ok(path.to_path_buf())
            }
        }
        Err(error) => Err(error),
    }
}

/// Write `bytes` to a new file beside `target`, flushed to disk.
fn write_temporary(
    target: &Path,
    bytes: &[u8],
    permissions: Option<fs::Permissions>,
) -> io::Result<PathBuf> {
    let folder = target
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = target
        .file_name()
        .ok_or_else(|| io::Error::other("no file name"))?;
    for attempt in 0..100u32 {
        let mut temporary_name = std::ffi::OsString::from(".");
        temporary_name.push(name);
        temporary_name.push(format!(".neuedit-{}-{attempt}.tmp", std::process::id()));
        let temporary = folder.join(temporary_name);
        let mut file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        let written = (|| {
            file.write_all(bytes)?;
            if let Some(permissions) = &permissions {
                file.set_permissions(permissions.clone())?;
            }
            file.sync_all()
        })();
        if let Err(error) = written {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        return Ok(temporary);
    }
    Err(io::Error::other("could not create a temporary file"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_megabytes_is_the_limit() {
        assert_eq!(classify(0), OpenSize::Normal);
        assert_eq!(classify(LARGE_FILE_BYTES), OpenSize::Normal);
        assert_eq!(classify(LARGE_FILE_BYTES + 1), OpenSize::Large);
    }

    #[test]
    fn saves_when_the_file_is_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".env");
        fs::write(&path, "A=1\n").unwrap();
        let loaded = read(&path).unwrap();
        let stamp = save(&path, b"A=2\n", Some(loaded.stamp)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"A=2\n");
        assert_eq!(stamp, Stamp::of(b"A=2\n"));
        // The returned stamp allows the next save.
        save(&path, b"A=3\n", Some(stamp)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"A=3\n");
    }

    #[test]
    fn refuses_to_overwrite_outside_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.md");
        fs::write(&path, "mine").unwrap();
        let loaded = read(&path).unwrap();
        fs::write(&path, "theirs").unwrap();
        assert!(matches!(
            save(&path, b"edited", Some(loaded.stamp)),
            Err(SaveError::Changed)
        ));
        assert_eq!(fs::read(&path).unwrap(), b"theirs");
        fs::remove_file(&path).unwrap();
        assert!(matches!(
            save(&path, b"edited", Some(loaded.stamp)),
            Err(SaveError::Changed)
        ));
        // Overwriting is the caller's explicit choice.
        save(&path, b"edited", None).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"edited");
    }

    #[test]
    fn leaves_no_temporary_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        save(&path, b"x", None).unwrap();
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("a.txt")]);
    }

    #[cfg(unix)]
    #[test]
    fn keeps_permissions_and_writes_through_symlinks() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("real.env");
        fs::write(&target, "old").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
        let link = dir.path().join("link.env");
        symlink(&target, &link).unwrap();

        let loaded = read(&link).unwrap();
        save(&link, b"new", Some(loaded.stamp)).unwrap();

        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}
