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
    // An ACL may keep out someone whom the mode alone would let in, and its folder's may too.
    if source.acl.is_some() || usual.acl.is_some() {
        return OWNER_ONLY;
    }
    let (group, others) = (source.mode >> 3 & 0o6, source.mode & 0o6);
    let (group, others) = if usual.group == source.group {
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

    /// Change the ACL of `path` with the system's own tool. `false` if that cannot be done here:
    /// without `setfacl`, or on a disk without ACLs. macOS always can, and so can the machines of
    /// CI: there it is a failure, so that a test is not taken for one that has tried it.
    fn change_acl(path: &Path, rule: Rule) -> bool {
        let macos = cfg!(target_os = "macos");
        let (program, option) = if macos {
            ("/bin/chmod", "+a")
        } else {
            ("setfacl", "-m")
        };
        let rule = match (rule, macos) {
            (Rule::LetIn, true) => "daemon allow read",
            (Rule::LetIn, false) => "u:65534:r--,g::---,o::---",
            (Rule::KeepOut, true) => "daemon deny read",
            (Rule::KeepOut, false) => "u:65534:---,g::r--,o::r--",
            (Rule::LetInToNewFiles, true) => "daemon allow read,write,file_inherit",
            (Rule::LetInToNewFiles, false) => "d:u:65534:rw",
            (Rule::KeepOutOfNewFiles, true) => "daemon deny read,file_inherit",
            (Rule::KeepOutOfNewFiles, false) => "d:u:65534:---,d:g::---,d:m::r--,d:o::r--",
        };
        let mut command = std::process::Command::new(program);
        let done = command.args([option, rule]).arg(path).output();
        let changed = done.as_ref().is_ok_and(|done| done.status.success());
        let must = macos || std::env::var_os("CI").is_some();
        assert!(changed || !must, "ACLs were not tried: {done:?}");
        if !changed {
            eprintln!("ACLs were not tried: {done:?}");
        }
        changed
    }

    #[derive(Clone, Copy, Debug)]
    enum Rule {
        LetIn,
        KeepOut,
        LetInToNewFiles,
        KeepOutOfNewFiles,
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
    fn a_copy_is_private_if_an_acl_is_involved() {
        let named = |mode| Rights {
            acl: Some(vec![1]),
            ..plain(mode)
        };
        assert_eq!(no_wider(&named(0o664), &plain(0o640)), 0o600);
        assert_eq!(no_wider(&named(0o664), &plain(0o644)), 0o600);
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
    fn a_copy_lets_in_nobody_its_folder_keeps_out() {
        let elsewhere = tempfile::tempdir().unwrap();
        let source = elsewhere.path().join("source");
        fs::write(&source, "x").unwrap();
        fs::set_permissions(&source, fs::Permissions::from_mode(0o644)).unwrap();
        let read = rights_of(&source);
        for rule in [Rule::KeepOutOfNewFiles, Rule::LetInToNewFiles] {
            let dir = tempfile::tempdir().unwrap();
            if !change_acl(dir.path(), rule) {
                return;
            }
            let made = |name: &str, access: Access| {
                let made = dir.path().join(name);
                save_new(&made, b"x", Expected::Missing, access, |_| true).unwrap();
                rights_of(&made)
            };
            // What the folder says holds for a new file, as when any program makes it.
            let usual = dir.path().join("usual");
            fs::write(&usual, "x").unwrap();
            assert!(rights_of(&usual).acl.is_some(), "{rule:?}");
            assert_eq!(made("new", Access::Usual), rights_of(&usual), "{rule:?}");
            let copy = made("copy", copy_of(&source, &read));
            assert_eq!((copy.mode, copy.acl), (0o600, None), "{rule:?}");
        }
    }

    #[test]
    fn a_file_replaced_keeps_its_acl() {
        let dir = tempfile::tempdir().unwrap();
        let there = |name: &str| {
            let there = dir.path().join(name);
            fs::write(&there, "x").unwrap();
            there
        };
        for (name, rule) in [("in", Rule::LetIn), ("out", Rule::KeepOut)] {
            let there = there(name);
            if !change_acl(&there, rule) {
                return;
            }
            let before = rights_of(&there);
            assert!(before.acl.is_some(), "{rule:?}");
            save(&there, b"y", Expected::Unchanged(Stamp::of(b"x"))).unwrap();
            assert_eq!(rights_of(&there), before, "{rule:?}");
            assert_eq!(fs::read(&there).unwrap(), b"y");
        }
        // Nor does it get the one its folder gives to new files.
        let plain = there("plain");
        let before = rights_of(&plain);
        assert_eq!(before.acl, None);
        assert!(change_acl(dir.path(), Rule::LetInToNewFiles));
        save(&plain, b"y", Expected::Anything).unwrap();
        assert_eq!(rights_of(&plain), before);
    }
}
