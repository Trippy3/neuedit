//! Whether the file dialog can have asked about the file that a save would replace.
//!
//! The dialog asks before it gives the path, and the file is looked at only after. Meanwhile
//! another file may have come to be there: by itself, by a link, or with its folder.

use std::fs::{self, Metadata};
use std::io;
#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::MetadataExt as _;
#[cfg(target_os = "linux")]
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::time::{Duration, SystemTime};

/// As many links as Linux follows before giving up (`ELOOP`).
const MOST_LINKS: usize = 40;

/// Whether `path`, which leads to a file, has led to that same file, unchanged, since before
/// `asked`. `false` also if that is not certain, and for a link: the dialog tells of the link's
/// name, not of the file that would be replaced.
///
/// The times of a folder do not tell whether it was moved, as every file made in it changes them
/// too. But if nothing came to or left the folder it is in, it has not come to its name since.
pub fn is_what_was_asked_about(path: &Path, asked: SystemTime) -> bool {
    has_been_there_since(path, asked, keeps_time)
}

/// Whether the times of what is at a path count (`keeps_time`).
type KeepsTime = fn(&Path) -> io::Result<bool>;

fn has_been_there_since(path: &Path, asked: SystemTime, keeps_time: KeepsTime) -> bool {
    let led = std::path::absolute(path).and_then(|path| {
        let is_link = fs::symlink_metadata(&path)?.is_symlink();
        Ok(!is_link && has_led_since(&path, asked, keeps_time, MOST_LINKS)?)
    });
    led.unwrap_or(false)
}

/// Whether nothing on the way to `path` came or was led elsewhere since `asked`.
fn has_led_since(
    path: &Path,
    asked: SystemTime,
    keeps_time: KeepsTime,
    links: usize,
) -> io::Result<bool> {
    for part in path.ancestors() {
        let own = fs::symlink_metadata(part)?;
        let same = !changed_since(&own, asked) || own.is_dir() && was_not_moved(part, asked)?;
        if !same || !keeps_time(part)? {
            return Ok(false);
        }
        if own.is_symlink() {
            let target = part.with_file_name(fs::read_link(part)?);
            if links == 0 || !has_led_since(&target, asked, keeps_time, links - 1)? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Whether the folder `path` surely had its name before `asked`.
fn was_not_moved(path: &Path, asked: SystemTime) -> io::Result<bool> {
    let Some(parent) = path.parent() else {
        return Ok(true);
    };
    // What is before a `..` is not the folder that it is in.
    let named = path.file_name().is_some();
    // Through a link: the folder that has the name is what counts.
    Ok(named && !changed_since(&fs::metadata(parent)?, asked))
}

/// Whether anything about what `own` tells of changed since `asked`: also its name, or for a
/// folder a name in it.
fn changed_since(own: &Metadata, asked: SystemTime) -> bool {
    at(own.ctime(), own.ctime_nsec()) >= asked
}

/// Whether `path` is on a disk that marks every change, and by the clock of this computer: a
/// server has its own, and FAT does not tell of a move. A guide to when asking again can be left
/// out, not a proof.
#[cfg(target_os = "linux")]
fn keeps_time(path: &Path) -> io::Result<bool> {
    const EXT4: u32 = 0xEF53;
    const BTRFS: u32 = 0x9123_683E;
    const XFS: u32 = 0x5846_5342;
    const F2FS: u32 = 0xF2F5_2010;
    const TMPFS: u32 = 0x0102_1994;
    // Opened as itself, were it a link, and without reading it.
    let itself = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)?;
    let mut disk = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the file is open, and `disk` has room for what is written to it.
    if unsafe { libc::fstatfs(itself.as_raw_fd(), disk.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: filled in, as the call succeeded. The kinds have 32 bits.
    let kind = unsafe { disk.assume_init() }.f_type as u32;
    Ok([EXT4, BTRFS, XFS, F2FS, TMPFS].contains(&kind))
}

/// Not looked at where the dialog's question is never relied on.
#[cfg(not(target_os = "linux"))]
fn keeps_time(_: &Path) -> io::Result<bool> {
    Ok(false)
}

fn at(seconds: i64, more: i64) -> SystemTime {
    let seconds = Duration::from_secs(seconds.try_into().unwrap_or(0));
    let more = Duration::from_nanos(more.try_into().unwrap_or(0));
    SystemTime::UNIX_EPOCH + seconds + more
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    use super::*;

    /// On a disk whose times count, whatever the tests run on.
    fn was_there(path: &Path, asked: SystemTime) -> bool {
        has_been_there_since(path, asked, |_| Ok(true))
    }

    struct Made(tempfile::TempDir);

    impl Made {
        fn path(&self) -> PathBuf {
            self.0.path().join("top")
        }
    }

    /// A file in a folder, reached by its own path and by a link to the folder, and the time
    /// after they were made. The folder is in one of its own: other tests make files in the
    /// folder for temporary ones all the time.
    fn made() -> (Made, PathBuf, PathBuf, SystemTime) {
        let dir = Made(tempfile::tempdir().unwrap());
        let folder = dir.path().join("folder");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("a"), "x").unwrap();
        symlink(&folder, dir.path().join("link")).unwrap();
        let through = dir.path().join("link").join("a");
        let asked = later();
        (dir, folder.join("a"), through, asked)
    }

    /// Now, when the times that files get have passed what they were: they go on in steps.
    fn later() -> SystemTime {
        std::thread::sleep(Duration::from_millis(30));
        let now = SystemTime::now();
        std::thread::sleep(Duration::from_millis(30));
        now
    }

    #[test]
    fn a_file_that_was_there_was_asked_about() {
        let (dir, file, through, asked) = made();
        // Others may make files beside it, or further up.
        fs::write(dir.path().join("folder").join("b"), "x").unwrap();
        for path in [&file, &through] {
            assert!(was_there(path, asked), "{path:?}");
        }
        let asked = later();
        fs::write(dir.path().join("b"), "x").unwrap();
        for path in [&file, &through] {
            assert!(was_there(path, asked), "{path:?}");
        }
    }

    #[test]
    fn what_cannot_be_told_was_not() {
        // The folder may have been moved here, and then the file made in it.
        let (dir, file, through, asked) = made();
        fs::write(dir.path().join("folder").join("b"), "x").unwrap();
        fs::write(dir.path().join("b"), "x").unwrap();
        for path in [&file, &through] {
            assert!(!was_there(path, asked), "{path:?}");
        }
        // It holds what the path names before it goes back up.
        let inner = dir.path().join("folder").join("inner");
        fs::create_dir(&inner).unwrap();
        let asked = later();
        let moved = dir.path().join("moved");
        fs::rename(dir.path().join("folder"), &moved).unwrap();
        fs::write(moved.join("c"), "x").unwrap();
        let around = moved.join("inner").join("..").join("a");
        assert!(!was_there(&around, asked));
    }

    #[test]
    fn nor_was_one_where_times_do_not_count() {
        let (_dir, file, through, asked) = made();
        for path in [&file, &through] {
            assert!(!has_been_there_since(path, asked, |_| Ok(false)));
            let unknown = |_: &Path| Err(io::Error::other("unknown"));
            assert!(!has_been_there_since(path, asked, unknown));
            if cfg!(not(target_os = "linux")) {
                assert!(!is_what_was_asked_about(path, asked));
            }
        }
        // There only on Linux, and never on a disk.
        assert!(!is_what_was_asked_about(
            Path::new("/proc/version"),
            later()
        ));
    }

    #[test]
    fn a_file_that_came_or_changed_was_not() {
        let (dir, file, through, asked) = made();
        assert!(!was_there(&dir.path().join("none"), asked));
        fs::write(&file, "y").unwrap();
        for path in [&file, &through] {
            assert!(!was_there(path, asked), "{path:?}");
        }
    }

    #[test]
    fn a_link_was_not_though_its_file_is_old() {
        let (dir, file, _, asked) = made();
        let link = dir.path().join("new");
        symlink(&file, &link).unwrap();
        assert!(!was_there(&link, asked));
        assert!(!was_there(&link, later()));
    }

    #[test]
    fn nor_was_one_in_a_folder_that_came() {
        let (dir, file, through, asked) = made();
        let moved = dir.path().join("moved");
        fs::rename(dir.path().join("folder"), &moved).unwrap();
        assert!(!was_there(&moved.join("a"), asked));
        // Whatever was made in it since.
        fs::write(moved.join("b"), "x").unwrap();
        assert!(!was_there(&moved.join("a"), asked));
        fs::rename(&moved, dir.path().join("folder")).unwrap();
        let asked = later();
        assert!(was_there(&file, asked));
        // The link to the folder is another one.
        let link = dir.path().join("link");
        fs::remove_file(&link).unwrap();
        symlink(dir.path().join("folder"), &link).unwrap();
        assert!(!was_there(&through, asked));
        assert!(was_there(&file, asked));
    }
}
