//! Carrying a file's extended attributes, which is where Linux keeps its
//! access control lists, over to the file that replaces it.
//!
//! The desktop shell includes this file too (`shells/tauri`), so it uses
//! `std` and `libc` alone.

use std::ffi::{CStr, CString};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// The access list of a file; a directory's default list gives a new file
/// one whether or not the file it replaces had any.
const ACCESS_LIST: &CStr = c"system.posix_acl_access";

/// Attributes that describe the old content or grant powers to run it, and
/// so do not belong on new content.
const LEFT_BEHIND: [&[u8]; 3] = [b"security.ima", b"security.evm", b"security.capability"];

/// Gives `new` the extended attributes of the file at `old`. Best effort: an
/// attribute this user may not set, or a file system without them, leaves
/// that one behind and the save goes on.
pub(crate) fn carry_over(old: &Path, new: &File) {
    let Ok(old) = CString::new(old.as_os_str().as_bytes()) else {
        return;
    };
    let fd = new.as_raw_fd();
    // SAFETY: `old` is a NUL-terminated string that outlives the calls, and
    // `read` passes a buffer and its own length.
    let Some(names) = read(|buf, len| unsafe { libc::listxattr(old.as_ptr(), buf.cast(), len) })
    else {
        return;
    };
    let mut had_access_list = false;
    for name in names.split_inclusive(|&b| b == 0) {
        let Ok(name) = CStr::from_bytes_with_nul(name) else {
            continue;
        };
        if LEFT_BEHIND.contains(&name.to_bytes()) {
            continue;
        }
        had_access_list |= name == ACCESS_LIST;
        // SAFETY: as above, with `name` NUL-terminated too.
        let value = read(|buf, len| unsafe {
            libc::getxattr(old.as_ptr(), name.as_ptr(), buf.cast(), len)
        });
        let Some(value) = value else {
            continue;
        };
        // SAFETY: `fd` stays open while `new` is borrowed, and the value is
        // passed with its own length.
        unsafe {
            libc::fsetxattr(fd, name.as_ptr(), value.as_ptr().cast(), value.len(), 0);
        }
    }
    if !had_access_list {
        // SAFETY: as above.
        unsafe {
            libc::fremovexattr(fd, ACCESS_LIST.as_ptr());
        }
    }
}

/// Runs one of the calls that reports a size when given no room and fills a
/// buffer when given enough. `None` when it fails or the answer outgrew the
/// size it reported.
fn read(mut call: impl FnMut(*mut u8, usize) -> isize) -> Option<Vec<u8>> {
    let size = usize::try_from(call(std::ptr::null_mut(), 0)).ok()?;
    let mut buf = vec![0; size];
    if size > 0 {
        let got = usize::try_from(call(buf.as_mut_ptr(), size)).ok()?;
        buf.truncate(got);
    }
    Some(buf)
}
