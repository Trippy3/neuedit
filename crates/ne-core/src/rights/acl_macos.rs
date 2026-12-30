//! ACLs on macOS (acl(3)): they stand beside the mode and may let in or keep out whom it does
//! not. A folder can hand entries on to the files made in it.

use std::ffi::{c_int, c_void};
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd as _;
use std::ptr;

/// `ACL_TYPE_EXTENDED`: the only kind macOS has.
const EXTENDED: c_int = 0x100;
/// `ACL_FIRST_ENTRY`.
const FIRST: c_int = 0;

// Of the system's own library, which every program has. The `libc` crate does not name them.
unsafe extern "C" {
    fn acl_get_fd_np(file: c_int, kind: c_int) -> *mut c_void;
    fn acl_set_fd_np(file: c_int, acl: *mut c_void, kind: c_int) -> c_int;
    fn acl_init(entries: c_int) -> *mut c_void;
    fn acl_get_entry(acl: *mut c_void, which: c_int, entry: *mut *mut c_void) -> c_int;
    fn acl_size(acl: *mut c_void) -> isize;
    fn acl_copy_ext(buffer: *mut c_void, acl: *mut c_void, size: isize) -> isize;
    fn acl_copy_int(buffer: *const c_void) -> *mut c_void;
    fn acl_free(acl: *mut c_void) -> c_int;
}

/// An ACL of the system's library, given back when dropped.
struct Acl(*mut c_void);

impl Acl {
    fn new(acl: *mut c_void) -> io::Result<Self> {
        if acl.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(acl))
        }
    }

    fn is_empty(&self) -> io::Result<bool> {
        let mut entry = ptr::null_mut();
        // SAFETY: the ACL is live, and the entry is only pointed to.
        if unsafe { acl_get_entry(self.0, FIRST, &mut entry) } == 0 {
            return Ok(false);
        }
        let error = io::Error::last_os_error();
        // What it says if there is no first one.
        match error.raw_os_error() {
            Some(libc::EINVAL) => Ok(true),
            _ => Err(error),
        }
    }

    fn bytes(&self) -> io::Result<Vec<u8>> {
        // SAFETY: the ACL is live.
        let size = unsafe { acl_size(self.0) };
        let mut bytes = vec![0u8; usize::try_from(size).map_err(|_| io::Error::last_os_error())?];
        // SAFETY: the buffer is as long as is said.
        let written = unsafe { acl_copy_ext(bytes.as_mut_ptr().cast(), self.0, size) };
        if written < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(bytes)
    }
}

impl Drop for Acl {
    fn drop(&mut self) {
        // SAFETY: it came from the library, and nothing else has it.
        unsafe { acl_free(self.0) };
    }
}

pub(super) fn of(file: &File) -> io::Result<Option<Vec<u8>>> {
    // SAFETY: the file is open.
    let acl = match Acl::new(unsafe { acl_get_fd_np(file.as_raw_fd(), EXTENDED) }) {
        Ok(acl) => acl,
        // There is none, or the disk has none at all. Anything else says nothing of it.
        Err(error) => {
            return match error.raw_os_error() {
                Some(libc::ENOENT | libc::ENOTSUP | libc::EOPNOTSUPP) => Ok(None),
                _ => Err(error),
            };
        }
    };
    if acl.is_empty()? {
        return Ok(None);
    }
    acl.bytes().map(Some)
}

pub(super) fn set(file: &File, acl: Option<&[u8]>) -> io::Result<()> {
    // SAFETY: the bytes are those `of` was given by the library. One without entries stands
    // for none.
    let acl = Acl::new(unsafe {
        match acl {
            Some(bytes) => acl_copy_int(bytes.as_ptr().cast()),
            None => acl_init(1),
        }
    })?;
    // SAFETY: the file is open and the ACL live.
    if unsafe { acl_set_fd_np(file.as_raw_fd(), acl.0, EXTENDED) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
