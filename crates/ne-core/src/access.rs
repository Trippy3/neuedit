//! Who may read and write a file that a save makes. (One that a save replaces keeps its
//! permissions.)
//!
//! What is usual for new files is for the system to say: the umask, or the default ACL of the
//! folder. The umask cannot be read without changing it, for every thread of the app. So an
//! empty file is made in the folder the usual way, looked at and removed.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;

use crate::rights::Rights;

/// Who may read and write a new file, beside its owner.
#[derive(Clone, Copy, Debug)]
pub enum Access<'a> {
    OwnerOnly,
    /// As for any new file in the folder.
    Usual,
    /// As usual, but nobody who may not read or write the file whose contents it gets. It is
    /// not made executable either.
    NoWiderThan {
        /// As that file was when it was read or saved. `None`: that is not known.
        read: Option<&'a Rights>,
        /// Where it was. What is there by now may be open to fewer, or be another file.
        path: &'a Path,
    },
}

const OWNER_ONLY: u32 = 0o600;
/// What programs ask for when they make a file, for the system to take from.
const ASKED: u32 = 0o666;

/// Give `temporary`, which only its owner may read, the permissions of a new file with
/// `access`. `probe` is a path in the same folder where there is no file.
pub(crate) fn give(temporary: &File, probe: &Path, access: Access) -> io::Result<()> {
    if matches!(access, Access::OwnerOnly) {
        return Ok(());
    }
    // The permissions of all files are the same on some disks (FAT), and refuse to be set.
    if Rights::of(temporary)?.mode != OWNER_ONLY {
        return Ok(());
    }
    let usual = usual_at(probe)?;
    let rights = match access {
        Access::NoWiderThan { read, path } => {
            // Gone, or not to be told: then there is nothing to say who might read it.
            let now = crate::disk::open(path).and_then(|file| Rights::of(&file));
            let mode = match (read, now) {
                (Some(read), Ok(now)) => no_wider(&usual, read) & no_wider(&usual, &now),
                _ => OWNER_ONLY,
            };
            Rights {
                mode,
                acl: None,
                ..usual
            }
        }
        Access::Usual | Access::OwnerOnly => usual,
    };
    if rights.give(temporary)? {
        Ok(())
    } else {
        Err(not_kept())
    }
}

/// The error if a file cannot be let in the same people as it should.
pub(crate) fn not_kept() -> io::Error {
    io::Error::other(
        "ファイルを読み書きできる人（グループやアクセス制御リスト）を保てません。別の名前で保存してください",
    )
}

/// The mode for a file without an ACL which would have `usual`, with the contents of `source`.
fn no_wider(usual: &Rights, source: &Rights) -> u32 {
    // Its ACL may keep out someone whom the mode alone would let in.
    if source.acl.is_some() {
        return OWNER_ONLY;
    }
    let (group, others) = (source.mode >> 3 & 0o6, source.mode & 0o6);
    let (group, others) = if usual.group == source.group && usual.acl.is_none() {
        (group, others)
    } else {
        // Those of one group may be among the others of the other file: only what everyone
        // may do is left.
        (group & others, group & others)
    };
    OWNER_ONLY | (usual.mode & (group << 3 | others))
}

fn usual_at(probe: &Path) -> io::Result<Rights> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true).mode(ASKED);
    let file = options.open(probe)?;
    let usual = Rights::of(&file);
    fs::remove_file(probe)?;
    usual
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

    use super::*;
    use crate::disk::{Expected, Stamp, save, save_new};

    fn plain(mode: u32) -> Rights {
        Rights {
            mode,
            group: 1000,
            acl: None,
        }
    }

    fn mode_of(path: &Path) -> u32 {
        fs::metadata(path).unwrap().mode() & 0o777
    }

    fn rights_of(path: &Path) -> Rights {
        Rights::of(&File::open(path).unwrap()).unwrap()
    }

    fn copy_of<'a>(path: &'a Path, read: &'a Rights) -> Access<'a> {
        Access::NoWiderThan {
            read: Some(read),
            path,
        }
    }

    /// Change the ACL of `path`. Without the tool for it, or on a disk without ACLs, there is
    /// nothing to try: `false`.
    fn change_acl(path: &Path, rule: Rule) -> bool {
        let mut command = if cfg!(target_os = "macos") {
            std::process::Command::new("/bin/chmod")
        } else {
            std::process::Command::new("setfacl")
        };
        let arguments: &[&str] = match (rule, cfg!(target_os = "macos")) {
            (Rule::LetIn, true) => &["+a", "daemon allow read"],
            (Rule::LetIn, false) => &["-m", "u:65534:r--,g::---,o::---"],
            (Rule::LetInToNewFiles, true) => &["+a", "daemon allow read,write,file_inherit"],
            (Rule::LetInToNewFiles, false) => &["-m", "d:u:65534:rw"],
        };
        let done = command.args(arguments).arg(path).status();
        done.is_ok_and(|status| status.success())
    }

    #[derive(Clone, Copy)]
    enum Rule {
        LetIn,
        LetInToNewFiles,
    }

    #[test]
    fn a_copy_is_no_wider_than_its_source_nor_than_usual() {
        for (source, usual, copy) in [
            (0o600, 0o644, 0o600),
            (0o640, 0o644, 0o640),
            (0o644, 0o644, 0o644),
            (0o664, 0o644, 0o644),
            (0o755, 0o644, 0o644),
            (0o700, 0o644, 0o600),
            (0o604, 0o644, 0o604),
            (0o664, 0o664, 0o664),
            (0o660, 0o664, 0o660),
            (0o644, 0o600, 0o600),
            // Its owner can write what is their own.
            (0o444, 0o644, 0o644),
            (0o400, 0o644, 0o600),
        ] {
            let mode = no_wider(&plain(usual), &plain(source));
            assert_eq!(mode, copy, "{source:o} with {usual:o} gave {mode:o}");
        }
    }

    #[test]
    fn another_group_gets_only_what_everyone_had() {
        for (source, copy) in [
            (0o640, 0o600),
            (0o644, 0o644),
            (0o664, 0o644),
            (0o604, 0o600),
        ] {
            let usual = Rights {
                group: 2000,
                ..plain(0o664)
            };
            assert_eq!(no_wider(&usual, &plain(source)), copy, "{source:o}");
        }
    }

    #[test]
    fn those_named_in_an_acl_get_only_what_everyone_had() {
        let named = |mode| Rights {
            acl: Some(vec![1]),
            ..plain(mode)
        };
        assert_eq!(no_wider(&named(0o664), &plain(0o640)), 0o600);
        assert_eq!(no_wider(&named(0o664), &plain(0o644)), 0o644);
        assert_eq!(no_wider(&plain(0o644), &named(0o644)), 0o600);
    }

    #[test]
    fn a_new_file_is_as_the_system_makes_them() {
        let dir = tempfile::tempdir().unwrap();
        let usual = dir.path().join("usual");
        fs::write(&usual, "").unwrap();
        for name in ["a.md", ".env"] {
            let made = dir.path().join(name);
            save_new(&made, b"x", Expected::Missing, Access::Usual, |_| true).unwrap();
            assert_eq!(mode_of(&made), mode_of(&usual), "{name}");
        }
        // Nothing else is left behind.
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
    }

    #[test]
    fn saved_under_another_name_it_stays_as_private() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        fs::write(&source, "x").unwrap();
        let usual = mode_of(&source);
        for mode in [0o600, 0o640, 0o644, 0o755] {
            fs::set_permissions(&source, fs::Permissions::from_mode(mode)).unwrap();
            let made = dir.path().join(format!("{mode:o}"));
            let read = rights_of(&source);
            let access = copy_of(&source, &read);
            save_new(&made, b"x", Expected::Missing, access, |_| true).unwrap();
            assert_eq!(mode_of(&made), 0o600 | (usual & mode & 0o666), "{mode:o}");
        }
        let made = dir.path().join("of one that is gone");
        let read = rights_of(&source);
        let access = copy_of(Path::new("/nonexistent/a"), &read);
        save_new(&made, b"x", Expected::Missing, access, |_| true).unwrap();
        assert_eq!(mode_of(&made), 0o600);
    }

    #[test]
    fn a_folder_that_lets_someone_in_does_not_for_a_private_file() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        fs::write(&source, "x").unwrap();
        fs::set_permissions(&source, fs::Permissions::from_mode(0o640)).unwrap();
        if !change_acl(dir.path(), Rule::LetInToNewFiles) {
            return;
        }
        let made = |name: &str, access: Access| {
            let made = dir.path().join(name);
            save_new(&made, b"x", Expected::Missing, access, |_| true).unwrap();
            let rights = rights_of(&made);
            (rights.mode, rights.acl.is_some())
        };
        assert!(made("usual", Access::Usual).1);
        assert_eq!(
            made("private", copy_of(&source, &rights_of(&source))),
            (0o600, false)
        );
        assert_eq!(made("deleted", Access::OwnerOnly), (0o600, false));
        assert!(change_acl(&source, Rule::LetIn));
        assert_eq!(
            made("of a shared one", copy_of(&source, &rights_of(&source))),
            (0o600, false)
        );
    }

    #[test]
    fn a_file_replaced_keeps_its_own_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let (source, there) = (dir.path().join("source"), dir.path().join("there"));
        for (path, mode) in [(&source, 0o600), (&there, 0o640)] {
            fs::write(path, "x").unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
        let read = rights_of(&source);
        let access = copy_of(&source, &read);
        save_new(&there, b"y", Expected::Anything, access, |_| true).unwrap();
        assert_eq!(mode_of(&there), 0o640);
    }

    #[test]
    fn what_was_private_when_read_stays_so() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        fs::write(&source, "x").unwrap();
        let mode = |mode| fs::set_permissions(&source, fs::Permissions::from_mode(mode)).unwrap();
        let copied = |name: &str, access: Access| {
            let made = dir.path().join(name);
            save_new(&made, b"x", Expected::Missing, access, |_| true).unwrap();
            mode_of(&made)
        };
        mode(0o600);
        let private = rights_of(&source);
        mode(0o644);
        let public = rights_of(&source);
        assert_eq!(
            copied("another file by now", copy_of(&source, &private)),
            0o600
        );
        let unknown = Access::NoWiderThan {
            read: None,
            path: &source,
        };
        assert_eq!(copied("not known", unknown), 0o600);
        mode(0o600);
        assert_eq!(
            copied("made private since", copy_of(&source, &public)),
            0o600
        );
    }

    #[test]
    fn a_file_replaced_keeps_its_acl() {
        let dir = tempfile::tempdir().unwrap();
        let (there, plain) = (dir.path().join("there"), dir.path().join("plain"));
        fs::write(&there, "x").unwrap();
        fs::write(&plain, "x").unwrap();
        if !change_acl(&there, Rule::LetIn) {
            return;
        }
        let before = rights_of(&there);
        assert!(before.acl.is_some());
        save(&there, b"y", Expected::Unchanged(Stamp::of(b"x"))).unwrap();
        assert_eq!(rights_of(&there), before);
        assert_eq!(fs::read(&there).unwrap(), b"y");
        // Nor does it get the one its folder gives to new files.
        let before = rights_of(&plain);
        assert!(change_acl(dir.path(), Rule::LetInToNewFiles));
        save(&plain, b"y", Expected::Anything).unwrap();
        assert_eq!(rights_of(&plain), before);
    }
}
