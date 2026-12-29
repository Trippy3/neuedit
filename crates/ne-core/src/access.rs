//! Who may read and write a file that a save makes. (One that a save replaces keeps its
//! permissions.)
//!
//! What is usual for new files is for the system to say: the umask, or the default ACL of the
//! folder. The umask cannot be read without changing it, for every thread of the app. So an
//! empty file is made in the folder the usual way, looked at and removed.

use std::path::Path;

/// Who may read and write a new file, beside its owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access<'a> {
    OwnerOnly,
    /// As for any new file in the folder.
    Usual,
    /// As usual, but nobody who may not read or write this file, whose contents it gets. It is
    /// not made executable either.
    NoWiderThan(&'a Path),
}

/// What the system says of a file.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    mode: u32,
    group: u32,
    /// It has an ACL. The mode has the widest rights of all named in it for the group's.
    acl: bool,
}

#[cfg(unix)]
mod unix {
    use std::fs;
    use std::io;
    use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _};
    use std::path::Path;

    use super::{Access, Seen};

    const OWNER_ONLY: u32 = 0o600;
    /// What programs ask for when they make a file, for the system to take from.
    const ASKED: u32 = 0o666;

    /// Give `temporary`, which only its owner may read, the permissions of a new file with
    /// `access`. `probe` is a path in the same folder where there is no file.
    pub(crate) fn give(temporary: &Path, probe: &Path, access: Access) -> io::Result<()> {
        if access == Access::OwnerOnly {
            return Ok(());
        }
        // The permissions of all files are the same on some disks (FAT), and refuse to be set.
        if seen(temporary)?.mode != OWNER_ONLY {
            return Ok(());
        }
        let usual = usual_at(probe)?;
        let mode = match access {
            Access::NoWiderThan(source) => match seen(source) {
                Ok(source) => no_wider(usual, source),
                // Gone, so there is nothing to tell who might read it.
                Err(_) => OWNER_ONLY,
            },
            Access::Usual | Access::OwnerOnly => usual.mode,
        };
        fs::set_permissions(temporary, fs::Permissions::from_mode(mode))
    }

    /// The mode for a file which would have `usual`, with the contents of `source`.
    pub(super) fn no_wider(usual: Seen, source: Seen) -> u32 {
        // Its ACL may keep out someone whom the mode alone would let in.
        if source.acl {
            return OWNER_ONLY;
        }
        let (group, others) = (source.mode >> 3 & 0o6, source.mode & 0o6);
        let (group, others) = if usual.group == source.group && !usual.acl {
            (group, others)
        } else {
            // Those of one group may be among the others of the other file, and those named
            // in an ACL may be anyone: only what everyone may do is left.
            (group & others, group & others)
        };
        OWNER_ONLY | (usual.mode & (group << 3 | others))
    }

    fn usual_at(probe: &Path) -> io::Result<Seen> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true).mode(ASKED);
        options.open(probe)?;
        let usual = seen(probe);
        fs::remove_file(probe)?;
        usual
    }

    fn seen(path: &Path) -> io::Result<Seen> {
        let metadata = fs::metadata(path)?;
        Ok(Seen {
            mode: metadata.mode() & 0o777,
            group: metadata.gid(),
            acl: has_acl(path),
        })
    }

    /// Whether `path` has an ACL beyond its mode.
    #[cfg(target_os = "linux")]
    fn has_acl(path: &Path) -> bool {
        use std::os::unix::ffi::OsStrExt as _;
        let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        let name = c"system.posix_acl_access";
        // SAFETY: both are C strings, and with a size of 0 nothing is written.
        let size = unsafe { libc::getxattr(path.as_ptr(), name.as_ptr(), std::ptr::null_mut(), 0) };
        size > 0
    }

    /// Those of macOS are not looked at. They stand beside the mode, and a folder rarely
    /// hands one on.
    #[cfg(not(target_os = "linux"))]
    fn has_acl(_: &Path) -> bool {
        false
    }
}

#[cfg(unix)]
pub(crate) use unix::give;

#[cfg(not(unix))]
pub(crate) fn give(_: &Path, _: &Path, _: Access) -> std::io::Result<()> {
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

    use super::unix::no_wider;
    use super::*;
    use crate::disk::{Expected, save_new};

    fn plain(mode: u32) -> Seen {
        Seen {
            mode,
            group: 1000,
            acl: false,
        }
    }

    fn mode_of(path: &Path) -> u32 {
        fs::metadata(path).unwrap().mode() & 0o777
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
            let mode = no_wider(plain(usual), plain(source));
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
            let usual = Seen {
                group: 2000,
                ..plain(0o664)
            };
            assert_eq!(no_wider(usual, plain(source)), copy, "{source:o}");
        }
    }

    #[test]
    fn those_named_in_an_acl_get_only_what_everyone_had() {
        let named = |mode| Seen {
            acl: true,
            ..plain(mode)
        };
        assert_eq!(no_wider(named(0o664), plain(0o640)), 0o600);
        assert_eq!(no_wider(named(0o664), plain(0o644)), 0o644);
        assert_eq!(no_wider(plain(0o644), named(0o644)), 0o600);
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
            let access = Access::NoWiderThan(&source);
            save_new(&made, b"x", Expected::Missing, access, |_| true).unwrap();
            assert_eq!(mode_of(&made), 0o600 | (usual & mode & 0o666), "{mode:o}");
        }
        let made = dir.path().join("of one that is gone");
        let access = Access::NoWiderThan(Path::new("/nonexistent/a"));
        save_new(&made, b"x", Expected::Missing, access, |_| true).unwrap();
        assert_eq!(mode_of(&made), 0o600);
    }

    /// With `setfacl`; without it, or on a disk without ACLs, there is nothing to try.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_that_lets_someone_in_does_not_for_a_private_file() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        fs::write(&source, "x").unwrap();
        fs::set_permissions(&source, fs::Permissions::from_mode(0o640)).unwrap();
        let let_in = |rule: &str, path: &Path| {
            let done = std::process::Command::new("setfacl")
                .args(["-m", rule])
                .arg(path)
                .status();
            done.is_ok_and(|status| status.success())
        };
        if !let_in("d:u:65534:rw", dir.path()) {
            return;
        }
        let made = |name: &str, access| {
            let made = dir.path().join(name);
            save_new(&made, b"x", Expected::Missing, access, |_| true).unwrap();
            mode_of(&made)
        };
        // The mode of the group is that of all who are named.
        assert_eq!(made("usual", Access::Usual) & 0o060, 0o060);
        assert_eq!(made("private", Access::NoWiderThan(&source)), 0o600);
        assert!(let_in("u:65534:r", &source));
        assert_eq!(made("of a shared one", Access::NoWiderThan(&source)), 0o600);
    }

    #[test]
    fn a_file_replaced_keeps_its_own_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let (source, there) = (dir.path().join("source"), dir.path().join("there"));
        for (path, mode) in [(&source, 0o600), (&there, 0o640)] {
            fs::write(path, "x").unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
        let access = Access::NoWiderThan(&source);
        save_new(&there, b"y", Expected::Anything, access, |_| true).unwrap();
        assert_eq!(mode_of(&there), 0o640);
    }
}
