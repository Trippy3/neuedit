//! ACLs on Linux: an extended attribute, which is there only if it says more than the mode.

use std::ffi::CStr;
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd as _;

const NAME: &CStr = c"system.posix_acl_access";
/// The most the system keeps in one attribute.
const MOST: usize = 64 * 1024;

pub(super) fn of(file: &File) -> io::Result<Option<Vec<u8>>> {
    let mut acl = vec![0u8; MOST];
    // SAFETY: the file is open, the name ends in 0, and the buffer is as long as is said.
    let read = unsafe {
        libc::fgetxattr(
            file.as_raw_fd(),
            NAME.as_ptr(),
            acl.as_mut_ptr().cast(),
            MOST,
        )
    };
    match usize::try_from(read) {
        Ok(0) => Ok(None),
        Ok(read) => {
            acl.truncate(read);
            Ok(Some(acl))
        }
        Err(_) => {
            let error = io::Error::last_os_error();
            // There is none, or the disk has none at all. Anything else says nothing of it.
            match error.raw_os_error() {
                Some(libc::ENODATA | libc::EOPNOTSUPP | libc::ENOSYS) => Ok(None),
                _ => Err(error),
            }
        }
    }
}

pub(super) fn set(file: &File, acl: Option<&[u8]>) -> io::Result<()> {
    let (file, name) = (file.as_raw_fd(), NAME.as_ptr());
    // SAFETY: the file is open, the name ends in 0, and the ACL is as long as is said.
    let done = unsafe {
        match acl {
            Some(acl) => libc::fsetxattr(file, name, acl.as_ptr().cast(), acl.len(), 0),
            None => libc::fremovexattr(file, name),
        }
    };
    if done == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
