//! Reading and saving files.
//!
//! - Files over [`LARGE_FILE_BYTES`] open only after confirmation, read-only.
//! - A [`Stamp`] taken when the file was read lets [`save`] refuse to overwrite
//!   changes another program made in the meantime, including while saving.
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

/// The path that identifies a file however it was named: symlinks and `..` resolved.
/// A path that cannot be resolved (missing) is made absolute instead.
pub fn identity(path: &Path) -> PathBuf {
    fs::canonicalize(path)
        .unwrap_or_else(|_| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
}

/// What the file on disk must look like for a save to go ahead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expected {
    /// As read or last saved, or as the user saw it when agreeing to overwrite.
    Unchanged(Stamp),
    /// Absent: a new file, or one the user agreed to recreate after it was deleted.
    Missing,
    /// Whatever is there. Not used by the editor; for callers that truly mean it.
    Anything,
}

#[derive(Debug)]
pub enum SaveError {
    /// The file on disk is not what was expected. `now` is what it holds (`None`:
    /// missing), so an overwrite can be confirmed against exactly that.
    Changed {
        now: Option<Stamp>,
    },
    Io(io::Error),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SaveError::Changed { now: Some(_) } => {
                f.write_str("ほかのプログラムがファイルを変更しました")
            }
            SaveError::Changed { now: None } => {
                f.write_str("ほかのプログラムがファイルを削除しました")
            }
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

/// Write `bytes` to `path` if the file on disk is still as `expected`.
///
/// The new contents go to a private temporary file first, which is flushed, and only
/// then is the file on disk checked and replaced. Checking last keeps the window in
/// which another program's write could be lost down to the check and the rename.
/// It cannot be closed: AI agents and other editors take no locks.
pub fn save(path: &Path, bytes: &[u8], expected: Expected) -> Result<Stamp, SaveError> {
    save_with_hook(path, bytes, expected, || {})
}

/// [`save`], running `before_check` between writing and checking (for tests).
fn save_with_hook(
    path: &Path,
    bytes: &[u8],
    expected: Expected,
    before_check: impl FnOnce(),
) -> Result<Stamp, SaveError> {
    let target = real_path(path)?;
    let temporary = write_temporary(&target, bytes)?;
    before_check();
    // The new contents stay private until the check passes; only then do they take the
    // permissions of the file they replace, as it is now.
    let replaced = check(&target, expected).and_then(|()| {
        if let Ok(metadata) = fs::metadata(&target) {
            fs::set_permissions(&temporary, metadata.permissions())?;
        }
        fs::rename(&temporary, &target).map_err(SaveError::from)
    });
    if replaced.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    replaced.map(|()| Stamp::of(bytes))
}

fn check(target: &Path, expected: Expected) -> Result<(), SaveError> {
    let now = match fs::read(target) {
        Ok(current) => Some(Stamp::of(&current)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let ok = match expected {
        Expected::Unchanged(stamp) => now == Some(stamp),
        Expected::Missing => now.is_none(),
        Expected::Anything => true,
    };
    if ok {
        Ok(())
    } else {
        Err(SaveError::Changed { now })
    }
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

/// Write `bytes` to a new private file beside `target`, flushed to disk. A new file
/// keeps the private mode.
fn write_temporary(target: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let (mut file, temporary) = create_temporary(target)?;
    let written = (|| {
        file.write_all(bytes)?;
        file.sync_all()
    })();
    match written {
        Ok(()) => Ok(temporary),
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            Err(error)
        }
    }
}

/// Create an empty file beside `target` that only the owner can read (on Unix).
fn create_temporary(target: &Path) -> io::Result<(fs::File, PathBuf)> {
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
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        match options.open(&temporary) {
            Ok(file) => return Ok((file, temporary)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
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
        let stamp = save(&path, b"A=2\n", Expected::Unchanged(loaded.stamp)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"A=2\n");
        assert_eq!(stamp, Stamp::of(b"A=2\n"));
        // The returned stamp allows the next save.
        save(&path, b"A=3\n", Expected::Unchanged(stamp)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"A=3\n");
    }

    #[test]
    fn refuses_to_overwrite_outside_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.md");
        fs::write(&path, "mine").unwrap();
        let loaded = read(&path).unwrap();
        fs::write(&path, "theirs").unwrap();
        let refused = save(&path, b"edited", Expected::Unchanged(loaded.stamp));
        assert!(
            matches!(refused, Err(SaveError::Changed { now: Some(now) }) if now == Stamp::of(b"theirs"))
        );
        assert_eq!(fs::read(&path).unwrap(), b"theirs");
    }

    #[test]
    fn overwriting_is_confirmed_against_what_the_user_saw() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.md");
        fs::write(&path, "theirs").unwrap();
        let seen = Stamp::of(b"theirs");
        // Changed again while the user was deciding: ask again.
        fs::write(&path, "theirs, later").unwrap();
        assert!(matches!(
            save(&path, b"edited", Expected::Unchanged(seen)),
            Err(SaveError::Changed { .. })
        ));
        // Deleted: overwriting a missing file is allowed only when that is what was seen.
        fs::remove_file(&path).unwrap();
        assert!(matches!(
            save(&path, b"edited", Expected::Unchanged(seen)),
            Err(SaveError::Changed { now: None })
        ));
        save(&path, b"edited", Expected::Missing).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"edited");
        assert!(matches!(
            save(&path, b"again", Expected::Missing),
            Err(SaveError::Changed { now: Some(_) })
        ));
        save(&path, b"forced", Expected::Anything).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"forced");
    }

    #[test]
    fn changes_made_while_writing_are_not_lost() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".env");
        fs::write(&path, "A=1\n").unwrap();
        let loaded = read(&path).unwrap();
        let result = save_with_hook(&path, b"A=2\n", Expected::Unchanged(loaded.stamp), || {
            fs::write(&path, "AGENT=1\n").unwrap();
        });
        assert!(matches!(result, Err(SaveError::Changed { now: Some(_) })));
        assert_eq!(fs::read(&path).unwrap(), b"AGENT=1\n");
        assert_eq!(names_in(dir.path()), vec![".env"]);
    }

    fn names_in(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn leaves_no_temporary_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        save(&path, b"x", Expected::Missing).unwrap();
        assert_eq!(names_in(dir.path()), vec!["a.txt"]);
    }

    #[cfg(unix)]
    #[test]
    fn temporary_files_are_private_from_the_start() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let (file, temporary) = create_temporary(&dir.path().join(".env")).unwrap();
        let mode = file.metadata().unwrap().permissions().mode() & 0o777;
        drop(file);
        fs::remove_file(&temporary).unwrap();
        assert_eq!(mode, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn the_same_file_has_one_identity() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.md");
        fs::write(&real, "").unwrap();
        let link = dir.path().join("link.md");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let dotted = dir.path().join("sub").join("..").join("real.md");
        fs::create_dir(dir.path().join("sub")).unwrap();
        assert_eq!(identity(&link), identity(&real));
        assert_eq!(identity(&dotted), identity(&real));
        let missing = dir.path().join("missing.md");
        assert_eq!(identity(&missing), missing);
    }

    #[cfg(unix)]
    #[test]
    fn stays_private_until_the_check_passes() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".env");
        fs::write(&path, "SECRET=1\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let loaded = read(&path).unwrap();
        // Another program replaces the file with a world-readable one while the user edits.
        fs::remove_file(&path).unwrap();
        fs::write(&path, "PUBLIC=1\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();

        let mut modes = Vec::new();
        let result = save_with_hook(
            &path,
            b"SECRET=2\n",
            Expected::Unchanged(loaded.stamp),
            || {
                for entry in fs::read_dir(dir.path()).unwrap() {
                    let entry = entry.unwrap();
                    if entry.file_name().to_string_lossy().contains(".neuedit-") {
                        modes.push(entry.metadata().unwrap().permissions().mode() & 0o777);
                    }
                }
            },
        );
        assert!(matches!(result, Err(SaveError::Changed { .. })));
        assert_eq!(modes, vec![0o600]);
        assert_eq!(names_in(dir.path()), vec![".env"]);
    }

    #[cfg(unix)]
    #[test]
    fn keeps_permissions_and_writes_through_symlinks() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("real.sh");
        fs::write(&target, "old").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o750)).unwrap();
        let link = dir.path().join("link.sh");
        symlink(&target, &link).unwrap();

        let loaded = read(&link).unwrap();
        save(&link, b"new", Expected::Unchanged(loaded.stamp)).unwrap();

        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o750
        );
    }
}
