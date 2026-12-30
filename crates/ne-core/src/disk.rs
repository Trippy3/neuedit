//! Reading and saving files.
//!
//! - Only regular files are read ([`open`]): waiting for a pipe would stop the app.
//! - Files over [`LARGE_FILE_BYTES`] open only after confirmation, read-only.
//! - A [`Stamp`] taken when the file was read lets [`save`] refuse to overwrite
//!   changes another program made in the meantime, including while saving.
//! - Saving writes a temporary file next to the target and renames it over the
//!   target, so a crash never leaves a half-written file. A symlink is followed
//!   and its target replaced; the target's permissions, group and ACL are kept, or
//!   nothing is saved. (The owner and hard links are not preserved by the rename.)
//! - A new file never takes the place of one that came to be there meanwhile.

use std::fmt;
use std::fs;
use std::hash::{DefaultHasher, Hasher as _};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

use crate::access::{self, Access};
use crate::rights::{self, Rights};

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
    /// Read this much at a time, to compare a file of any size.
    const PART: usize = 64 * 1024;

    pub fn of(bytes: &[u8]) -> Self {
        let mut hasher = DefaultHasher::new();
        bytes.chunks(Self::PART).for_each(|part| hasher.write(part));
        Self {
            len: bytes.len() as u64,
            hash: hasher.finish(),
        }
    }

    /// As [`Stamp::of`] all that is left in `file`, without holding it at once.
    fn of_file(file: &fs::File) -> io::Result<Self> {
        let mut hasher = DefaultHasher::new();
        let mut len = 0;
        let mut part = Vec::with_capacity(Self::PART);
        loop {
            part.clear();
            io::Read::take(file, Self::PART as u64).read_to_end(&mut part)?;
            if part.is_empty() {
                break;
            }
            hasher.write(&part);
            len += part.len() as u64;
        }
        Ok(Self {
            len,
            hash: hasher.finish(),
        })
    }
}

#[derive(Debug)]
pub struct Loaded {
    pub bytes: Vec<u8>,
    pub stamp: Stamp,
    /// Who may read it. `None`: the system does not tell.
    pub rights: Option<Rights>,
}

/// Open a file to read it. An error for anything but a regular file: opening or reading a
/// pipe or a device may never end.
pub fn open(path: &Path) -> io::Result<fs::File> {
    open_with(path, || {})
}

/// [`open`], running `between` after the first look (to replace the file, in tests).
fn open_with(path: &Path, between: impl FnOnce()) -> io::Result<fs::File> {
    // Before opening it, which the other end of a pipe, or a device, would notice.
    ensure_regular(&fs::metadata(path)?)?;
    between();
    let mut options = fs::OpenOptions::new();
    options.read(true);
    // It may be another file by now, so opening does not wait, and what was opened is
    // looked at again. Reading a regular file is not changed by this.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    let file = options.open(path)?;
    ensure_regular(&file.metadata()?)?;
    Ok(file)
}

fn ensure_regular(metadata: &fs::Metadata) -> io::Result<()> {
    if metadata.is_file() {
        return Ok(());
    }
    let reason = "フォルダーやパイプなど、通常のファイルではないものは読めません";
    Err(io::Error::new(io::ErrorKind::InvalidInput, reason))
}

/// Why reading or saving failed, for the user. The system's own words are in the language
/// its locale happens to be set to, so the usual reasons are put in Neu Edit's.
pub fn why(error: &io::Error) -> String {
    if error.raw_os_error().is_none() {
        return error.to_string(); // in Neu Edit's words already
    }
    let why = match error.kind() {
        io::ErrorKind::NotFound => "ファイルまたはフォルダーが見つかりません",
        io::ErrorKind::PermissionDenied => "権限がありません",
        io::ErrorKind::StorageFull => "ディスクに空きがありません",
        io::ErrorKind::ReadOnlyFilesystem => "読み取り専用の場所です",
        _ => return error.to_string(),
    };
    why.into()
}

/// All that the file `path` holds ([`open`]).
pub fn read_bytes(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = open(path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// How much of a file tells what it is.
pub(crate) const HEAD: usize = 8 * 1024;

/// The first part of a file.
#[derive(Debug)]
pub struct Head {
    pub bytes: Vec<u8>,
    /// How long the whole file is.
    pub len: u64,
}

impl Head {
    pub fn whole(&self) -> bool {
        self.len <= self.bytes.len() as u64
    }
}

/// The first part of the file `path` ([`open`]), enough to tell what it is.
pub fn read_head(path: &Path) -> io::Result<Head> {
    let file = open(path)?;
    let len = file.metadata()?.len();
    let mut bytes = Vec::with_capacity(HEAD);
    file.take(HEAD as u64).read_to_end(&mut bytes)?;
    Ok(Head { bytes, len })
}

/// [`read_bytes`] of a file with at most `most` bytes. An error for a larger one, without
/// reading it, and for one that grows past that meanwhile.
pub fn read_at_most(path: &Path, most: u64) -> io::Result<Vec<u8>> {
    let too_large = || io::Error::new(io::ErrorKind::InvalidData, "ファイルが大きすぎます");
    let file = open(path)?;
    if file.metadata()?.len() > most {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    file.take(most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(too_large());
    }
    Ok(bytes)
}

pub fn read(path: &Path) -> io::Result<Loaded> {
    let mut file = open(path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(Loaded {
        stamp: Stamp::of(&bytes),
        rights: Rights::of(&file).ok(),
        bytes,
    })
}

/// A file that a save would replace.
#[derive(Debug)]
pub struct There {
    pub stamp: Stamp,
    file: fs::File,
}

/// The file at `path`, if there is one. Unlike [`read`], this takes no memory for its contents.
pub fn look(path: &Path) -> io::Result<Option<There>> {
    let file = match open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    Ok(Some(There {
        stamp: Stamp::of_file(&file)?,
        file,
    }))
}

/// The path that identifies a file however it was named: symlinks and `..` resolved.
/// A file not there (or a link to one) is named by where it would be, as [`leads_to`]
/// gives it, so the documents watching it and the paths naming it agree. Links in a
/// loop leave the path as given, made absolute.
pub fn identity(path: &Path) -> PathBuf {
    leads_to(path)
        .unwrap_or_else(|| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
}

/// Where `path` leads now: the file itself, or through symbolic links the file they
/// point to, with symlinks and `..` resolved. A file not there yet (or any more) leads
/// to where it would be, so it can be watched for. `None` if there are more links than
/// Linux follows (a loop) or one cannot be read.
pub fn leads_to(path: &Path) -> Option<PathBuf> {
    /// As many links as Linux follows before giving up (`ELOOP`).
    const MOST_LINKS: usize = 40;
    let mut path = std::path::absolute(path).ok()?;
    let mut followed = 0;
    loop {
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                if followed == MOST_LINKS {
                    return None;
                }
                followed += 1;
                // A relative target counts from the link's folder; joining an absolute
                // one replaces the folder.
                let target = fs::read_link(&path).ok()?;
                path = path.parent()?.join(target);
            }
            Ok(_) => return fs::canonicalize(&path).ok(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Some(resolve_missing(&path));
            }
            Err(_) => return None,
        }
    }
}

/// A path to a file that is not there, resolved as far as its folders exist.
fn resolve_missing(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut existing = path;
    loop {
        if let Ok(real) = fs::canonicalize(existing) {
            return missing
                .iter()
                .rev()
                .fold(real, |path, name| path.join(name));
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                missing.push(name.to_owned());
                existing = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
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
    /// The file the path leads to is not one the caller may replace ([`save_if`]):
    /// nothing was written.
    NotAllowed(PathBuf),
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
            SaveError::NotAllowed(file) => write!(f, "{} には保存できません", file.display()),
            SaveError::Io(error) => write!(f, "保存できません: {}", why(error)),
        }
    }
}

impl std::error::Error for SaveError {}

impl From<io::Error> for SaveError {
    fn from(error: io::Error) -> Self {
        SaveError::Io(error)
    }
}

/// What a save wrote.
#[derive(Debug)]
pub struct Saved {
    pub stamp: Stamp,
    pub rights: Option<Rights>,
}

/// How far a save has come, for tests to step in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// The new contents are written beside the file.
    Written,
    /// The file on disk is as expected.
    Checked,
}

/// Write `bytes` to `path` if the file on disk is still as `expected`.
///
/// The new contents go to a private temporary file first, which is flushed, and only
/// then is the file on disk checked and replaced. Checking last keeps the window in
/// which another program's write could be lost down to the check and the rename.
/// It cannot be closed: AI agents and other editors take no locks.
pub fn save(path: &Path, bytes: &[u8], expected: Expected) -> Result<Stamp, SaveError> {
    save_if(path, bytes, expected, |_| true).map(|saved| saved.stamp)
}

/// [`save`], if `may_replace` accepts the file `path` leads to. The file it is asked
/// about is the one written: a link that moves meanwhile cannot send the bytes to a
/// file it was not asked about.
pub fn save_if(
    path: &Path,
    bytes: &[u8],
    expected: Expected,
    may_replace: impl FnOnce(&Path) -> bool,
) -> Result<Saved, SaveError> {
    save_new(path, bytes, expected, Access::OwnerOnly, may_replace)
}

/// [`save_if`] under a name the document did not have. If that makes a file, `access` tells
/// who may read it.
pub fn save_new(
    path: &Path,
    bytes: &[u8],
    expected: Expected,
    access: Access,
    may_replace: impl FnOnce(&Path) -> bool,
) -> Result<Saved, SaveError> {
    save_with_hook(path, bytes, expected, access, may_replace, |_| {})
}

/// [`save_new`], running `at` between its steps (for tests).
fn save_with_hook(
    path: &Path,
    bytes: &[u8],
    expected: Expected,
    access: Access,
    may_replace: impl FnOnce(&Path) -> bool,
    mut at: impl FnMut(Step),
) -> Result<Saved, SaveError> {
    let target = real_path(path)?;
    if !may_replace(&target) {
        return Err(SaveError::NotAllowed(target));
    }
    let temporary = write_temporary(&target, bytes)?;
    at(Step::Written);
    let put = temporary.put_at(&target, expected, access, || at(Step::Checked));
    if put.is_err() {
        let _ = fs::remove_file(&temporary.path);
    }
    put.map(|()| Saved {
        stamp: Stamp::of(bytes),
        rights: Rights::of(&temporary.file).ok(),
    })
}

/// The new contents, beside the file they are for.
struct Temporary {
    file: fs::File,
    path: PathBuf,
}

impl Temporary {
    /// Put it at `target`, if what is there is as `expected`. The new contents stay private
    /// until that is known; only then do they take the permissions of the file they replace,
    /// as it is now, or those for a new file with `access`.
    fn put_at(
        &self,
        target: &Path,
        expected: Expected,
        access: Access,
        checked: impl FnOnce(),
    ) -> Result<(), SaveError> {
        let there = look(target)?;
        let now = there.as_ref().map(|there| there.stamp);
        let as_expected = match expected {
            Expected::Unchanged(stamp) => now == Some(stamp),
            Expected::Missing => now.is_none(),
            Expected::Anything => true,
        };
        if !as_expected {
            return Err(SaveError::Changed { now });
        }
        checked();
        let Some(there) = there else {
            access::give(&self.file, &self.path.with_extension("new"), access)?;
            let made = rename_exclusively(&self.path, target).or_else(|error| {
                // Not all disks can.
                match cannot_rename_exclusively(&error) {
                    true => self.make_new(target),
                    false => Err(error),
                }
            });
            return match made {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    let now = look(target)?.map(|there| there.stamp);
                    Err(SaveError::Changed { now })
                }
                made => Ok(made?),
            };
        };
        if !Rights::of(&there.file)?.give(&self.file)? {
            return Err(access::not_kept().into());
        }
        Ok(fs::rename(&self.path, target)?)
    }

    /// Put it at `target`, where there must be no file, without renaming: by a second name for
    /// it, or on disks without those (FAT) by writing a new file. Neither can replace a file.
    fn make_new(&self, target: &Path) -> io::Result<()> {
        match fs::hard_link(&self.path, target) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => self.write_new(target),
            Ok(()) => {
                // There under its own name already.
                let _ = fs::remove_file(&self.path);
                Ok(())
            }
            exists => exists,
        }
    }

    /// If this fails halfway, a file that is empty or not whole may stay: by its name, a file of others that has come
    /// in its place could be removed.
    fn write_new(&self, target: &Path) -> io::Result<()> {
        let mut new = create_private(target)?;
        let written = rights::clear_acl(&new)
            .and_then(|()| io::copy(&mut open(&self.path)?, &mut new))
            .and_then(|_| match Rights::of(&self.file)?.give(&new)? {
                true => new.sync_all(),
                false => Err(access::not_kept()),
            });
        match written {
            Ok(()) => {
                let _ = fs::remove_file(&self.path);
                Ok(())
            }
            Err(error) => {
                let _ = new.set_len(0);
                Err(error)
            }
        }
    }
}

/// Make a file at `path`, where there must be none, that only its owner can read.
fn create_private(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Rename `from` to `to`, where there must be no file: `AlreadyExists` if there is one.
fn rename_exclusively(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt as _;
    let name = |path: &Path| std::ffi::CString::new(path.as_os_str().as_bytes());
    let (from, to) = (name(from)?, name(to)?);
    // SAFETY: both are C strings. (By number on Linux: older C libraries have no function.)
    #[cfg(target_os = "linux")]
    let done = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    // SAFETY: both are C strings.
    #[cfg(target_os = "macos")]
    let done = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    if done == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn cannot_rename_exclusively(error: &io::Error) -> bool {
    let codes = [libc::EINVAL, libc::ENOSYS, libc::ENOTSUP, libc::EOPNOTSUPP];
    error
        .raw_os_error()
        .is_some_and(|code| codes.contains(&code))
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
fn write_temporary(target: &Path, bytes: &[u8]) -> io::Result<Temporary> {
    let temporary = create_temporary(target)?;
    let mut file = &temporary.file;
    // First, so that the folder lets nobody in.
    let written = rights::clear_acl(file)
        .and_then(|()| file.write_all(bytes))
        .and_then(|()| file.sync_all());
    if written.is_err() {
        let _ = fs::remove_file(&temporary.path);
    }
    written.map(|()| temporary)
}

/// Create an empty file beside `target` that only the owner can read (on Unix).
fn create_temporary(target: &Path) -> io::Result<Temporary> {
    let folder = target
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    for attempt in 0..100u32 {
        // Without the target's name, which may be as long as a name can be.
        let name = format!(".neuedit-{}-{attempt}.tmp", std::process::id());
        let path = folder.join(name);
        match create_private(&path) {
            Ok(file) => return Ok(Temporary { file, path }),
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
    fn a_file_over_the_given_size_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        fs::write(&path, b"12345").unwrap();
        assert_eq!(read_at_most(&path, 5).unwrap(), b"12345");
        let error = read_at_most(&path, 4).unwrap_err();
        assert_eq!(why(&error), "ファイルが大きすぎます");
        assert!(read_at_most(dir.path(), 5).is_err());
    }

    #[test]
    fn the_usual_errors_are_told_in_one_language() {
        let dir = tempfile::tempdir().unwrap();
        let missing = read(&dir.path().join("no.md")).unwrap_err();
        assert_eq!(why(&missing), "ファイルまたはフォルダーが見つかりません");
        assert_eq!(
            SaveError::Io(missing).to_string(),
            "保存できません: ファイルまたはフォルダーが見つかりません"
        );
        // One of Neu Edit's own stays as it is, and one that is not usual keeps the system's.
        let folder = read(dir.path()).unwrap_err();
        assert_eq!(why(&folder), folder.to_string());
        #[cfg(unix)]
        {
            let denied = io::Error::from_raw_os_error(libc::EACCES);
            assert_eq!(why(&denied), "権限がありません");
            let other = io::Error::from_raw_os_error(libc::EIO);
            assert_eq!(why(&other), other.to_string());
        }
    }

    #[cfg(unix)]
    fn make_pipe(path: &Path) {
        let made = std::process::Command::new("mkfifo").arg(path).status();
        assert!(made.unwrap().success());
    }

    /// Opening a pipe the ordinary way waits for its other end: these would never return.
    #[cfg(unix)]
    #[test]
    fn a_pipe_is_refused_without_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipe.md");
        make_pipe(&path);
        let refused = |error: &io::Error| error.kind() == io::ErrorKind::InvalidInput;
        assert!(refused(&read(&path).unwrap_err()));
        assert!(refused(&read(dir.path()).unwrap_err()));
        assert!(refused(&read(Path::new("/dev/zero")).unwrap_err()));
        for expected in [Expected::Unchanged(Stamp::of(b"")), Expected::Missing] {
            assert!(
                matches!(save(&path, b"x", expected), Err(SaveError::Io(error)) if refused(&error))
            );
        }
        assert_eq!(names_in(dir.path()), vec!["pipe.md"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_replaced_by_a_pipe_while_it_is_opened_is_refused_too() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, "text").unwrap();
        let opened = open_with(&path, || {
            fs::remove_file(&path).unwrap();
            make_pipe(&path);
        });
        assert_eq!(opened.unwrap_err().kind(), io::ErrorKind::InvalidInput);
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
        let result = save_with_hook(
            &path,
            b"A=2\n",
            Expected::Unchanged(loaded.stamp),
            Access::OwnerOnly,
            |_| true,
            |step| {
                if step == Step::Written {
                    fs::write(&path, "AGENT=1\n").unwrap();
                }
            },
        );
        assert!(matches!(result, Err(SaveError::Changed { now: Some(_) })));
        assert_eq!(fs::read(&path).unwrap(), b"AGENT=1\n");
        assert_eq!(names_in(dir.path()), vec![".env"]);
    }

    #[test]
    fn a_new_file_does_not_replace_one_that_came_at_the_last_moment() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        let theirs = |step| {
            if step == Step::Checked {
                fs::write(&path, "theirs").unwrap();
            }
        };
        let missing = Expected::Missing;
        let result = save_with_hook(&path, b"mine", missing, Access::Usual, |_| true, theirs);
        assert!(
            matches!(result, Err(SaveError::Changed { now: Some(now) }) if now == Stamp::of(b"theirs"))
        );
        assert_eq!(fs::read(&path).unwrap(), b"theirs");
        assert_eq!(names_in(dir.path()), vec!["a.txt"]);
    }

    #[test]
    fn a_disk_that_cannot_rename_so_replaces_nothing_either() {
        use std::os::unix::fs::PermissionsExt as _;
        type Make = fn(&Temporary, &Path) -> io::Result<()>;
        for make in [Temporary::make_new as Make, Temporary::write_new] {
            let dir = tempfile::tempdir().unwrap();
            let [there, new] = ["there", "new"].map(|name| dir.path().join(name));
            fs::write(&there, "theirs").unwrap();
            let temporary = write_temporary(&new, b"mine").unwrap();
            let readable = fs::Permissions::from_mode(0o644);
            temporary.file.set_permissions(readable).unwrap();
            let refused = make(&temporary, &there).unwrap_err();
            assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(fs::read(&there).unwrap(), b"theirs");
            make(&temporary, &new).unwrap();
            assert_eq!(fs::read(&new).unwrap(), b"mine");
            let mode = fs::metadata(&new).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o644);
            assert_eq!(names_in(dir.path()), vec!["new", "there"]);
        }
    }

    #[test]
    fn a_file_is_compared_in_parts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a");
        for len in [0, 1, Stamp::PART - 1, Stamp::PART, 2 * Stamp::PART + 7] {
            let bytes: Vec<u8> = (0..len).map(|at| (at % 251) as u8).collect();
            fs::write(&path, &bytes).unwrap();
            assert_eq!(
                look(&path).unwrap().unwrap().stamp,
                Stamp::of(&bytes),
                "{len}"
            );
        }
        assert!(look(&dir.path().join("none")).unwrap().is_none());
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

    #[test]
    fn a_name_as_long_as_can_be_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("あ".repeat(85)); // 255 bytes
        save(&path, b"x", Expected::Missing).unwrap();
        save(&path, b"y", Expected::Unchanged(Stamp::of(b"x"))).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"y");
    }

    #[cfg(unix)]
    #[test]
    fn temporary_files_are_private_from_the_start() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let Temporary { file, path } = create_temporary(&dir.path().join(".env")).unwrap();
        let mode = file.metadata().unwrap().permissions().mode() & 0o777;
        drop(file);
        fs::remove_file(&path).unwrap();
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
        assert_eq!(
            identity(&missing),
            dir.path().canonicalize().unwrap().join("missing.md")
        );
    }

    /// A link to a file not there names that file, as the watch does (`leads_to`), so
    /// naming the link again finds the document open on it.
    #[cfg(unix)]
    #[test]
    fn a_broken_link_is_the_file_it_points_to() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("go.txt");
        std::os::unix::fs::symlink("missing.txt", &link).unwrap();
        assert_eq!(
            identity(&link),
            dir.path().canonicalize().unwrap().join("missing.txt")
        );
        assert_eq!(identity(&link), leads_to(&link).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn links_in_a_loop_are_named_as_given() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        std::os::unix::fs::symlink("b.txt", &a).unwrap();
        std::os::unix::fs::symlink("a.txt", dir.path().join("b.txt")).unwrap();
        assert_eq!(identity(&a), a);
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
            Access::OwnerOnly,
            |_| true,
            |step| {
                assert_eq!(step, Step::Written);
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

    #[cfg(unix)]
    #[test]
    fn refuses_a_file_the_caller_may_not_replace_and_writes_nothing() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data.json");
        fs::write(&data, "\"same\"").unwrap();
        let link = dir.path().join("main.html");
        symlink(&data, &link).unwrap();
        let loaded = read(&link).unwrap();
        let is_html = |file: &Path| file.extension().is_some_and(|ext| ext == "html");

        let refused = save_if(&link, b"x", Expected::Unchanged(loaded.stamp), is_html);

        let Err(SaveError::NotAllowed(file)) = refused else {
            panic!("expected a refusal, got {refused:?}");
        };
        assert_eq!(file, data.canonicalize().unwrap());
        assert_eq!(fs::read(&data).unwrap(), b"\"same\"");
        assert_eq!(names_in(dir.path()), vec!["data.json", "main.html"]);
    }

    #[cfg(unix)]
    #[test]
    fn writes_a_file_the_caller_may_replace() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.html");
        fs::write(&real, "<p>").unwrap();
        let link = dir.path().join("main.html");
        symlink(&real, &link).unwrap();
        let loaded = read(&link).unwrap();
        let mut asked = None;

        save_if(&link, b"<p>x", Expected::Unchanged(loaded.stamp), |file| {
            asked = Some(file.to_path_buf());
            true
        })
        .unwrap();

        assert_eq!(asked, Some(real.canonicalize().unwrap()));
        assert_eq!(fs::read(&real).unwrap(), b"<p>x");
    }

    #[cfg(unix)]
    mod leads_to {
        use super::super::*;
        use std::os::unix::fs::symlink;

        fn real(dir: &tempfile::TempDir) -> PathBuf {
            dir.path().canonicalize().unwrap()
        }

        #[test]
        fn a_file_leads_to_itself() {
            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join("a.env"), "A=1").unwrap();
            assert_eq!(
                leads_to(&dir.path().join("a.env")),
                Some(real(&dir).join("a.env"))
            );
        }

        #[test]
        fn a_deleted_file_leads_to_where_it_was() {
            let dir = tempfile::tempdir().unwrap();
            assert_eq!(
                leads_to(&dir.path().join("gone.env")),
                Some(real(&dir).join("gone.env"))
            );
        }

        #[test]
        fn a_link_leads_to_its_file() {
            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join("real.env"), "A=1").unwrap();
            symlink(dir.path().join("real.env"), dir.path().join("alias.env")).unwrap();
            assert_eq!(
                leads_to(&dir.path().join("alias.env")),
                Some(real(&dir).join("real.env"))
            );
        }

        #[test]
        fn a_relative_link_counts_from_its_own_folder() {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir(dir.path().join("a")).unwrap();
            fs::create_dir(dir.path().join("b")).unwrap();
            fs::write(dir.path().join("b/real.env"), "A=1").unwrap();
            symlink("../b/real.env", dir.path().join("a/alias.env")).unwrap();
            assert_eq!(
                leads_to(&dir.path().join("a/alias.env")),
                Some(real(&dir).join("b/real.env"))
            );
        }

        #[test]
        fn a_link_to_a_file_not_there_yet_leads_to_where_it_will_be() {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir(dir.path().join("b")).unwrap();
            symlink("b/new.env", dir.path().join("alias.env")).unwrap();
            assert_eq!(
                leads_to(&dir.path().join("alias.env")),
                Some(real(&dir).join("b/new.env"))
            );
        }

        #[test]
        fn links_are_followed_through_a_chain() {
            let dir = tempfile::tempdir().unwrap();
            symlink("second.env", dir.path().join("first.env")).unwrap();
            symlink("missing.env", dir.path().join("second.env")).unwrap();
            assert_eq!(
                leads_to(&dir.path().join("first.env")),
                Some(real(&dir).join("missing.env"))
            );
        }

        #[test]
        fn a_link_into_a_missing_folder_leads_there() {
            let dir = tempfile::tempdir().unwrap();
            symlink("nowhere/new.env", dir.path().join("alias.env")).unwrap();
            assert_eq!(
                leads_to(&dir.path().join("alias.env")),
                Some(real(&dir).join("nowhere/new.env"))
            );
        }

        /// `first` -> link1 -> ... -> link{n-1} -> real.env: `n` links to follow.
        fn chain(dir: &tempfile::TempDir, n: usize) -> PathBuf {
            fs::write(dir.path().join("real.env"), "A=1").unwrap();
            for i in (0..n).rev() {
                let target = if i + 1 == n {
                    "real.env".to_string()
                } else {
                    format!("link{}", i + 1)
                };
                symlink(target, dir.path().join(format!("link{i}"))).unwrap();
            }
            dir.path().join("link0")
        }

        #[test]
        fn forty_links_are_followed() {
            let dir = tempfile::tempdir().unwrap();
            let first = chain(&dir, 40);
            assert_eq!(leads_to(&first), Some(real(&dir).join("real.env")));
        }

        #[test]
        fn forty_one_links_are_too_many() {
            let dir = tempfile::tempdir().unwrap();
            let first = chain(&dir, 41);
            assert_eq!(leads_to(&first), None);
        }

        #[test]
        fn links_in_a_loop_lead_nowhere() {
            let dir = tempfile::tempdir().unwrap();
            symlink("b.env", dir.path().join("a.env")).unwrap();
            symlink("a.env", dir.path().join("b.env")).unwrap();
            assert_eq!(leads_to(&dir.path().join("a.env")), None);
        }
    }
}
