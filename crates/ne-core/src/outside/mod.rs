//! Changes other programs make to an open file.
//!
//! When the file on disk changes, an unedited document takes the new contents; an
//! edited one keeps its edits and is marked, and saving then asks whether to
//! overwrite (the way Zed does it). A deleted file is marked, not closed.
//!
//! - [`check`] reads the file and says what the document should do; [`check_through`]
//!   does it for a path that may be a link, naming the file it read.
//! - [`Quiet`] waits for a burst of writes to settle before a file is checked.
//! - [`carry`] keeps the cursor on the same line and column across a reload.
//! - [`Folders`] keeps count of the watched folders and which watches stand.

mod folders;
mod place;
mod quiet;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::disk::{self, OpenSize, Stamp};
use crate::document::{self, Decoded};
use crate::rights::Rights;

pub use folders::Folders;
pub use place::carry;
pub use quiet::Quiet;

/// What a document should do about the file on disk.
#[derive(Debug, PartialEq, Eq)]
pub enum Reaction {
    /// The file holds what the document was read from or last saved as.
    InSync,
    /// The document is unedited: take the file's new contents.
    Reload {
        decoded: Decoded,
        stamp: Stamp,
        rights: Option<Rights>,
    },
    /// The document is edited and the file changed too: keep the edits, mark the tab.
    /// Saving then asks whether to overwrite or to discard the edits.
    Conflict,
    /// The file is gone. The document keeps its contents; saving recreates it.
    Deleted,
    /// The file changed, but cannot be shown: too large, not UTF-8, or unreadable.
    Unreadable(String),
}

/// Read the file at `path` and compare it with `held`, the stamp of what the document
/// was read from or last saved as. `dirty`: the document has unsaved edits.
pub fn check(path: &Path, held: Stamp, dirty: bool) -> Reaction {
    let gone = |error: &io::Error| error.kind() == io::ErrorKind::NotFound;
    let len = match fs::metadata(path) {
        Ok(metadata) => metadata.len(),
        Err(error) if gone(&error) => return Reaction::Deleted,
        Err(error) => return Reaction::Unreadable(disk::why(&error)),
    };
    if disk::classify(len) == OpenSize::Large {
        return Reaction::Unreadable(format!(
            "{} MB を超えています",
            disk::LARGE_FILE_BYTES / 1024 / 1024
        ));
    }
    let loaded = match disk::read(path) {
        Ok(loaded) => loaded,
        Err(error) if gone(&error) => return Reaction::Deleted,
        Err(error) => return Reaction::Unreadable(disk::why(&error)),
    };
    if loaded.stamp == held {
        return Reaction::InSync;
    }
    if dirty {
        return Reaction::Conflict;
    }
    match document::decode(&loaded.bytes) {
        Ok(decoded) => Reaction::Reload {
            decoded,
            stamp: loaded.stamp,
            rights: loaded.rights,
        },
        Err(error) => Reaction::Unreadable(error.to_string()),
    }
}

/// What [`check_through`] found.
#[derive(Debug, PartialEq, Eq)]
pub enum Checked {
    /// `file` was read: where the path led ([`disk::leads_to`]). `None`: it leads
    /// nowhere that can be named (links in a loop), and the path was read as given.
    Read {
        reaction: Reaction,
        file: Option<PathBuf>,
    },
    /// The path came to lead elsewhere while it was read: check again.
    Moved,
}

/// [`check`] the file `path` leads to, and say which file that was. The file is found
/// first and read by its own path, so what was read and the file it is named as are
/// one: a link that moves meanwhile gives [`Checked::Moved`], not one file's contents
/// under another's name.
pub fn check_through(path: &Path, held: Stamp, dirty: bool) -> Checked {
    check_through_with(path, held, dirty, || {})
}

/// [`check_through`], running `between` after reading (to move a link, in tests).
fn check_through_with(path: &Path, held: Stamp, dirty: bool, between: impl FnOnce()) -> Checked {
    let file = disk::leads_to(path);
    let reaction = check(file.as_deref().unwrap_or(path), held, dirty);
    between();
    if disk::leads_to(path) != file {
        return Checked::Moved;
    }
    Checked::Read { reaction, file }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::LineEnding;

    fn stamp_of(path: &Path) -> Stamp {
        disk::read(path).unwrap().stamp
    }

    #[cfg(unix)]
    mod through {
        use super::*;
        use std::os::unix::fs::symlink;

        fn replace_link(link: &Path, target: &Path) {
            let temporary = link.with_file_name(".link.tmp");
            symlink(target, &temporary).unwrap();
            fs::rename(&temporary, link).unwrap();
        }

        #[test]
        fn reads_the_file_the_link_leads_to_and_names_it() {
            let dir = tempfile::tempdir().unwrap();
            let (a, b) = (dir.path().join("a.md"), dir.path().join("b.md"));
            fs::write(&a, "a\n").unwrap();
            fs::write(&b, "b\n").unwrap();
            let link = dir.path().join("link.md");
            symlink(&b, &link).unwrap();
            let held = stamp_of(&b);
            replace_link(&link, &a);
            let Checked::Read { reaction, file } = check_through(&link, held, false) else {
                panic!("expected a read");
            };
            let Reaction::Reload { decoded, .. } = reaction else {
                panic!("expected a reload");
            };
            assert_eq!(decoded.text, "a\n");
            assert_eq!(file, Some(a.canonicalize().unwrap()));
        }

        #[test]
        fn a_plain_file_is_named_as_itself() {
            let dir = tempfile::tempdir().unwrap();
            let a = dir.path().join("a.md");
            fs::write(&a, "a\n").unwrap();
            let held = stamp_of(&a);
            assert_eq!(
                check_through(&a, held, false),
                Checked::Read {
                    reaction: Reaction::InSync,
                    file: Some(a.canonicalize().unwrap()),
                }
            );
        }

        #[test]
        fn a_link_moved_while_it_is_read_is_checked_again() {
            let dir = tempfile::tempdir().unwrap();
            let (a, b) = (dir.path().join("a.md"), dir.path().join("b.md"));
            fs::write(&a, "a\n").unwrap();
            fs::write(&b, "b\n").unwrap();
            let link = dir.path().join("link.md");
            symlink(&a, &link).unwrap();
            let held = stamp_of(&a);
            let checked = check_through_with(&link, held, false, || replace_link(&link, &b));
            assert_eq!(checked, Checked::Moved);
        }

        #[test]
        fn links_in_a_loop_are_read_as_given() {
            let dir = tempfile::tempdir().unwrap();
            let (x, y) = (dir.path().join("x.md"), dir.path().join("y.md"));
            symlink(&y, &x).unwrap();
            symlink(&x, &y).unwrap();
            let other = dir.path().join("other.md");
            fs::write(&other, "o\n").unwrap();
            let held = stamp_of(&other);
            let Checked::Read { reaction, file } = check_through(&x, held, false) else {
                panic!("expected a read");
            };
            assert!(matches!(reaction, Reaction::Unreadable(_)), "{reaction:?}");
            assert_eq!(file, None);
        }
    }

    #[test]
    fn unchanged_file_is_in_sync_edited_or_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, "# 見出し\n").unwrap();
        let held = stamp_of(&path);
        assert_eq!(check(&path, held, false), Reaction::InSync);
        assert_eq!(check(&path, held, true), Reaction::InSync);
    }

    #[test]
    fn changed_file_reloads_an_unedited_document_in_its_own_shape() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, "old\n").unwrap();
        let held = stamp_of(&path);
        fs::write(&path, "\u{feff}新しい\r\n行\r\n").unwrap();
        let Reaction::Reload { decoded, stamp, .. } = check(&path, held, false) else {
            panic!("expected a reload");
        };
        assert_eq!(decoded.text, "新しい\n行\n");
        assert!(decoded.format.bom);
        assert_eq!(decoded.format.line_ending, LineEnding::Crlf);
        assert_eq!(stamp, stamp_of(&path));
    }

    #[test]
    fn file_replaced_by_rename_reloads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.html");
        fs::write(&path, "<p>1</p>").unwrap();
        let held = stamp_of(&path);
        let temporary = dir.path().join(".report.html.tmp");
        fs::write(&temporary, "<p>2</p>").unwrap();
        fs::rename(&temporary, &path).unwrap();
        assert!(matches!(
            check(&path, held, false),
            Reaction::Reload { decoded, .. } if decoded.text == "<p>2</p>"
        ));
    }

    #[test]
    fn changed_file_under_an_edited_document_is_a_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".env");
        fs::write(&path, "A=1\n").unwrap();
        let held = stamp_of(&path);
        fs::write(&path, "A=2\n").unwrap();
        assert_eq!(check(&path, held, true), Reaction::Conflict);
    }

    #[test]
    fn missing_file_is_deleted_edited_or_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "x").unwrap();
        let held = stamp_of(&path);
        fs::remove_file(&path).unwrap();
        assert_eq!(check(&path, held, false), Reaction::Deleted);
        assert_eq!(check(&path, held, true), Reaction::Deleted);
    }

    #[test]
    fn file_back_as_it_was_is_in_sync_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "same").unwrap();
        let held = stamp_of(&path);
        fs::write(&path, "other").unwrap();
        fs::write(&path, "same").unwrap();
        assert_eq!(check(&path, held, true), Reaction::InSync);
    }

    /// Reading it the ordinary way would never return.
    #[cfg(unix)]
    #[test]
    fn a_file_replaced_by_a_pipe_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, "text").unwrap();
        let held = stamp_of(&path);
        fs::remove_file(&path).unwrap();
        let made = std::process::Command::new("mkfifo").arg(&path).status();
        assert!(made.unwrap().success());
        for dirty in [false, true] {
            assert!(matches!(check(&path, held, dirty), Reaction::Unreadable(_)));
        }
    }

    #[test]
    fn invalid_utf8_is_not_reloaded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "ok").unwrap();
        let held = stamp_of(&path);
        fs::write(&path, b"ok\xff").unwrap();
        let Reaction::Unreadable(reason) = check(&path, held, false) else {
            panic!("expected unreadable");
        };
        assert!(reason.contains("UTF-8"), "{reason}");
    }

    #[test]
    fn file_grown_past_the_limit_is_not_reloaded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "small").unwrap();
        let held = stamp_of(&path);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(disk::LARGE_FILE_BYTES + 1)
            .unwrap();
        let Reaction::Unreadable(reason) = check(&path, held, false) else {
            panic!("expected unreadable");
        };
        assert!(reason.contains("MB"), "{reason}");
    }

    #[test]
    fn a_folder_in_place_of_the_file_is_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "x").unwrap();
        let held = stamp_of(&path);
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(matches!(check(&path, held, false), Reaction::Unreadable(_)));
    }
}
