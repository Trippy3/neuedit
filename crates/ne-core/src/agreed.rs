//! Whether the file dialog can have asked about the file that a save would replace.
//!
//! The dialog asks before it gives the path, and the file is looked at only after. Meanwhile
//! another file may have come to be there: by itself, by a link, or with its folder.

use std::fs::{self, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;
use std::time::{Duration, SystemTime};

/// As many links as Linux follows before giving up (`ELOOP`).
const MOST_LINKS: usize = 40;

/// Whether `path`, which leads to a file, has led to that same file, unchanged, since before
/// `asked`. `false` also if that is not certain, and for a link: the dialog tells of the link's
/// name, not of the file that would be replaced.
pub fn is_what_was_asked_about(path: &Path, asked: SystemTime) -> bool {
    let led = std::path::absolute(path).and_then(|path| {
        let is_link = fs::symlink_metadata(&path)?.is_symlink();
        Ok(!is_link && has_led_since(&path, asked, MOST_LINKS)?)
    });
    led.unwrap_or(false)
}

/// Whether nothing on the way to `path` came or was led elsewhere since `asked`.
fn has_led_since(path: &Path, asked: SystemTime, links: usize) -> io::Result<bool> {
    for part in path.ancestors() {
        let own = fs::symlink_metadata(part)?;
        if came_since(&own, asked) {
            return Ok(false);
        }
        if own.is_symlink() {
            let target = part.with_file_name(fs::read_link(part)?);
            if links == 0 || !has_led_since(&target, asked, links - 1)? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Whether what `own` tells of came to its name, or was changed, since `asked`. A folder is
/// also changed by every file made in it, which says nothing of its own name: moving a folder
/// leaves the time of its contents as it was.
fn came_since(own: &Metadata, asked: SystemTime) -> bool {
    let changed = at(own.ctime(), own.ctime_nsec());
    let only_contents = own.is_dir() && at(own.mtime(), own.mtime_nsec()) >= asked;
    changed >= asked && !only_contents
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

    /// A file in a folder, reached by its own path and by a link to the folder, and the time
    /// after they were made.
    fn made() -> (tempfile::TempDir, PathBuf, PathBuf, SystemTime) {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("folder");
        fs::create_dir(&folder).unwrap();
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
        // Others may make files beside it, and on the way to it.
        fs::write(dir.path().join("folder").join("b"), "x").unwrap();
        fs::write(dir.path().join("b"), "x").unwrap();
        for path in [&file, &through] {
            assert!(is_what_was_asked_about(path, asked), "{path:?}");
        }
    }

    #[test]
    fn a_file_that_came_or_changed_was_not() {
        let (dir, file, through, asked) = made();
        assert!(!is_what_was_asked_about(&dir.path().join("none"), asked));
        fs::write(&file, "y").unwrap();
        for path in [&file, &through] {
            assert!(!is_what_was_asked_about(path, asked), "{path:?}");
        }
    }

    #[test]
    fn a_link_was_not_though_its_file_is_old() {
        let (dir, file, _, asked) = made();
        let link = dir.path().join("new");
        symlink(&file, &link).unwrap();
        assert!(!is_what_was_asked_about(&link, asked));
        assert!(!is_what_was_asked_about(&link, later()));
    }

    #[test]
    fn nor_was_one_in_a_folder_that_came() {
        let (dir, file, through, asked) = made();
        let moved = dir.path().join("moved");
        fs::rename(dir.path().join("folder"), &moved).unwrap();
        assert!(!is_what_was_asked_about(&moved.join("a"), asked));
        fs::rename(&moved, dir.path().join("folder")).unwrap();
        let asked = later();
        assert!(is_what_was_asked_about(&file, asked));
        // The link to the folder is another one.
        let link = dir.path().join("link");
        fs::remove_file(&link).unwrap();
        symlink(dir.path().join("folder"), &link).unwrap();
        assert!(!is_what_was_asked_about(&through, asked));
        assert!(is_what_was_asked_about(&file, asked));
    }
}
