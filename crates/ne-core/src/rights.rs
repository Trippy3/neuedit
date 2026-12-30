//! What the system lets people do with a file: its mode, its group and its ACL. A save makes a
//! new file in place of the old one, so these have to be carried over, or nobody may be let in
//! who was not before.

#[cfg(target_os = "macos")]
#[path = "rights/acl_macos.rs"]
mod acl;
#[cfg(target_os = "linux")]
#[path = "rights/acl_linux.rs"]
mod acl;

use std::fs::{File, Permissions};
use std::io;
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

/// Who may read, write and run a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rights {
    /// Also with the bits beyond those for reading, writing and running.
    pub(crate) mode: u32,
    pub(crate) group: u32,
    /// The ACL beyond the mode, as the system gives it. With one, Linux has the widest rights
    /// of all it names in the mode, for the group's.
    pub(crate) acl: Option<Vec<u8>>,
}

const FOR_ALL: u32 = 0o777;

impl Rights {
    pub fn of(file: &File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        Ok(Self {
            mode: metadata.mode() & 0o7777,
            group: metadata.gid(),
            acl: acl::of(file)?,
        })
    }

    /// Give `file`, which only its owner may read, these. Returns whether it lets the same people
    /// do the same then, but for its owner, who is always the user: only an administrator can
    /// give a file away. If not, it is still open to nobody else.
    pub(crate) fn give(&self, file: &File) -> io::Result<bool> {
        let has = Self::of(file)?;
        if has.group != self.group {
            // SAFETY: the file is open. To fail is usual, for a group the user is not in.
            unsafe { libc::fchown(file.as_raw_fd(), libc::uid_t::MAX, self.group) };
        }
        // Each is looked at before the next, which may open the file: to its group, or to those
        // that an ACL from the folder names.
        if !self.fits_group(Self::of(file)?.group) {
            return Ok(false);
        }
        if has.acl != self.acl && acl::set(file, self.acl.as_deref()).is_err() {
            return Ok(false);
        }
        let has = Self::of(file)?;
        if has.acl != self.acl {
            return Ok(false);
        }
        if has.mode != self.mode {
            let _ = file.set_permissions(Permissions::from_mode(self.mode));
        }
        Ok(Self::of(file)?.lets_in_as(self))
    }

    /// Whether the same people may do the same if the file has `group`. It does not matter which
    /// group may do what everyone may.
    fn fits_group(&self, group: u32) -> bool {
        let (of_group, others) = (self.mode >> 3 & 0o7, self.mode & 0o7);
        self.group == group || (self.acl.is_none() && of_group == others)
    }

    /// Whether the same people may do the same as with `other`.
    fn lets_in_as(&self, other: &Self) -> bool {
        self.mode & FOR_ALL == other.mode & FOR_ALL
            && self.acl == other.acl
            && self.fits_group(other.group)
    }
}

/// Take from the new `file` the ACL its folder gave it.
pub(crate) fn clear_acl(file: &File) -> io::Result<()> {
    match acl::of(file)? {
        Some(_) => acl::set(file, None),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_group_matters_unless_it_may_do_what_everyone_may() {
        let rights = |mode, group| Rights {
            mode,
            group,
            acl: None,
        };
        for (mode, same) in [(0o644, true), (0o600, true), (0o640, false), (0o664, false)] {
            assert_eq!(
                rights(mode, 1).lets_in_as(&rights(mode, 2)),
                same,
                "{mode:o}"
            );
            assert!(rights(mode, 1).lets_in_as(&rights(mode, 1)), "{mode:o}");
        }
        assert!(!rights(0o640, 1).lets_in_as(&rights(0o600, 1)));
        let named = Rights {
            acl: Some(vec![1]),
            ..rights(0o644, 1)
        };
        assert!(!named.lets_in_as(&rights(0o644, 1)));
        assert!(!rights(0o644, 1).lets_in_as(&named));
    }

    #[test]
    fn it_is_told_when_a_group_cannot_be_kept() {
        // SAFETY: only asks. An administrator can give any group.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let file = File::create(dir.path().join("a")).unwrap();
        file.set_permissions(Permissions::from_mode(0o600)).unwrap();
        // "daemon" on Linux and macOS: no one's own.
        for (mode, kept) in [(0o640, false), (0o644, true)] {
            let rights = Rights {
                mode,
                group: 1,
                acl: None,
            };
            assert_eq!(rights.give(&file).unwrap(), kept, "{mode:o}");
            // Not for a moment is it open to the wrong group.
            let mode = if kept { mode } else { 0o600 };
            assert_eq!(Rights::of(&file).unwrap().mode, mode);
        }
    }
}
