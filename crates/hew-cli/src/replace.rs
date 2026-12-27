//! Writing a user's file so that a write that fails partway (a full disk, a
//! killed process) leaves the old file as it was.

use std::ffi::OsStr;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{ErrorKind, Result, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// `std::fs::write`, atomic wherever the destination allows it: the bytes go
/// to a temp file beside it, which then takes the destination's name. Every
/// file `hew-cli` writes for a user goes through here.
///
/// A symbolic link is written through, including one whose target does not
/// exist yet, and an existing file keeps its permissions and owner, and its
/// extended attributes and ACLs (on Windows, whatever a file copy carries).
///
/// Where a rename cannot do that, the file is written in place as
/// `std::fs::write` would: not a regular file, a file with other hard links,
/// a directory that takes no new entries, an owner this user cannot give the
/// replacement, a file system that does not support setting permissions or
/// syncing, or a rename the system refuses. An open file named through
/// `/dev` or `/proc` (`/dev/stdout` redirected to a file) is written as
/// [`write_open_file`] says.
pub(crate) fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    #[cfg(unix)]
    if let Some(number @ (1 | 2)) = own_descriptor(path)
        && let Some(held) = crate::stdout::original(number)
    {
        return write_through(held?, bytes);
    }
    let old = match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() && names_an_open_file(path) => {
            return write_open_file(path, bytes);
        }
        Ok(meta) if !meta.is_file() || has_other_names(&meta) => {
            return write_in_place(path, bytes);
        }
        Ok(meta) => {
            // A rename would replace a read-only file, which a plain write
            // refuses to do.
            drop(OpenOptions::new().write(true).open(path)?);
            Some(meta)
        }
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(_) => return write_in_place(path, bytes),
    };
    let Some(target) = link_target(path) else {
        return write_in_place(path, bytes);
    };
    // A link that names no real path (`/proc/self/fd/…`) is only reachable
    // through itself.
    if old.is_some() && std::fs::metadata(&target).is_err() {
        return write_in_place(path, bytes);
    }
    let Some(name) = target.file_name() else {
        return write_in_place(path, bytes);
    };
    // The copy of an existing file is private until it has that file's own
    // mode; a new file gets what any new file does.
    let (temp, mut file) = match create_temp(&target, name, old.is_some()) {
        Ok(created) => created,
        Err(e) if replacing_refused(e.kind()) => return write_in_place(path, bytes),
        Err(e) => return Err(e),
    };
    if old.is_some() {
        // Start from a copy of the old file for the metadata a plain write
        // would have kept (on macOS, extended attributes and ACLs). Best
        // effort: its content is cut off again below. Linux copies no
        // attributes this way, so it has [`crate::xattrs`] instead.
        // Windows will not copy over a file that is held open.
        #[cfg(windows)]
        drop(file);
        #[cfg(not(target_os = "linux"))]
        let _ = std::fs::copy(&target, &temp);
        #[cfg(windows)]
        {
            file = match OpenOptions::new().write(true).open(&temp) {
                Ok(file) => file,
                Err(_) => {
                    let _ = std::fs::remove_file(&temp);
                    return write_in_place(path, bytes);
                }
            };
        }
    }
    let written = file
        .set_len(0)
        .and_then(|()| file.write_all(bytes))
        .and_then(|()| {
            let finish = || -> Result<bool> {
                let keeps_owner = match &old {
                    Some(meta) => {
                        let owned = keep_owner(&file, meta)?;
                        file.set_permissions(meta.permissions())?;
                        #[cfg(target_os = "linux")]
                        crate::xattrs::carry_over(&target, &file);
                        owned
                    }
                    None => true,
                };
                file.sync_all()?;
                Ok(keeps_owner)
            };
            // Where these cannot be done at all, write in place instead.
            match finish() {
                Err(e) if is_unsupported(&e) => Ok(false),
                other => other,
            }
        });
    drop(file);
    let renamed = match written {
        // Replaces an existing file on Windows too.
        Ok(true) => std::fs::rename(&temp, &target),
        Ok(false) => Err(ErrorKind::PermissionDenied.into()),
        Err(e) => {
            let _ = std::fs::remove_file(&temp);
            return Err(e);
        }
    };
    if let Err(e) = renamed {
        let _ = std::fs::remove_file(&temp);
        // A full disk would truncate the old file and fail again.
        if replacing_refused(e.kind()) {
            return write_in_place(path, bytes);
        }
        return Err(e);
    }
    Ok(())
}

/// Whether an error from setting permissions or syncing says the file system
/// cannot do it, as opposed to a write that failed.
pub(crate) fn is_unsupported(e: &std::io::Error) -> bool {
    // macOS has an ENOTSUP of its own beside EOPNOTSUPP.
    (cfg!(target_os = "macos") && e.raw_os_error() == Some(45))
        || matches!(
            e.kind(),
            ErrorKind::Unsupported | ErrorKind::PermissionDenied | ErrorKind::InvalidInput
        )
}

/// The path a write to `path` lands on, following symlinks, including one
/// whose target does not exist yet. `None` for a chain too long to follow.
fn link_target(path: &Path) -> Option<PathBuf> {
    let mut at = path.to_path_buf();
    for _ in 0..40 {
        match std::fs::read_link(&at) {
            Ok(to) => at = at.parent().unwrap_or(Path::new("")).join(to),
            Err(_) => return Some(at),
        }
    }
    None
}

/// Writes into the file itself. Where that file is this process's own stdout
/// or stderr (`> out.stl` while exporting to `out.stl`), the bytes go through
/// the descriptor, as [`write_open_file`] does.
#[cfg(unix)]
fn write_in_place(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    if let Ok(meta) = std::fs::metadata(path)
        && meta.is_file()
    {
        for fd in [1, 2] {
            let held = descriptor(fd)?;
            if held
                .metadata()
                .is_ok_and(|m| (m.dev(), m.ino()) == (meta.dev(), meta.ino()))
            {
                return write_through(held, bytes);
            }
        }
    }
    std::fs::write(path, bytes)
}

#[cfg(not(unix))]
fn write_in_place(path: &Path, bytes: &[u8]) -> Result<()> {
    std::fs::write(path, bytes)
}

/// Whether an error means the file cannot be replaced although it may still
/// be writable: a read-only or sticky directory, a file mounted on its own,
/// a file another Windows program holds open. A full disk is not one.
fn replacing_refused(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::PermissionDenied
            | ErrorKind::ReadOnlyFilesystem
            | ErrorKind::ResourceBusy
            | ErrorKind::CrossesDevices
            | ErrorKind::InvalidFilename
    )
}

/// Whether `path` leads through `/dev` or `/proc`, as `/dev/stdout` does.
/// With output redirected to a file it looks like that file, but whoever
/// redirected it holds the file open and would not see a replacement.
#[cfg(unix)]
pub(crate) fn names_an_open_file(path: &Path) -> bool {
    let mut hop = path.to_path_buf();
    // As many links as Linux itself follows.
    for _ in 0..40 {
        let parent = match hop.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        if let Ok(dir) = std::fs::canonicalize(parent)
            && (dir.starts_with("/proc")
                || (dir.starts_with("/dev") && !dir.starts_with("/dev/shm")))
        {
            return true;
        }
        match std::fs::read_link(&hop) {
            Ok(next) => hop = parent.join(next),
            Err(_) => return false,
        }
    }
    false
}

#[cfg(not(unix))]
pub(crate) fn names_an_open_file(_path: &Path) -> bool {
    false
}

/// Replaces the content of a regular file named as an open one
/// ([`names_an_open_file`]). Where it is this process's own stdout or stderr,
/// the bytes go through that descriptor, so whatever is written there next
/// follows them; opening the path again does that on macOS but not on Linux,
/// where the next write would land over the bytes. Nothing more that this
/// process prints goes into the file ([`crate::stdout::holds_a_file`]).
#[cfg(unix)]
fn write_open_file(path: &Path, bytes: &[u8]) -> Result<()> {
    match own_descriptor(path) {
        Some(fd @ (1 | 2)) => write_through(descriptor(fd)?, bytes),
        _ => std::fs::write(path, bytes),
    }
}

#[cfg(not(unix))]
fn write_open_file(path: &Path, bytes: &[u8]) -> Result<()> {
    std::fs::write(path, bytes)
}

/// This process's stdout (1) or stderr (2), as a file of its own to close.
#[cfg(unix)]
fn descriptor(number: u32) -> Result<File> {
    use std::os::fd::AsFd;
    let owned = match number {
        1 => std::io::stdout().as_fd().try_clone_to_owned()?,
        _ => std::io::stderr().as_fd().try_clone_to_owned()?,
    };
    Ok(File::from(owned))
}

#[cfg(unix)]
fn write_through(mut held: File, bytes: &[u8]) -> Result<()> {
    use std::io::{Seek, SeekFrom};
    crate::stdout::holds_a_file(&held)?;
    held.set_len(0)?;
    held.seek(SeekFrom::Start(0))?;
    held.write_all(bytes)
}

/// The number of this process's descriptor that `path` names, following
/// links: `/dev/stdout` leads to 1 through `/proc/self/fd` or `/dev/fd`.
#[cfg(unix)]
fn own_descriptor(path: &Path) -> Option<u32> {
    let descriptors = std::fs::canonicalize("/dev/fd").ok()?;
    let mut hop = path.to_path_buf();
    for _ in 0..40 {
        let parent = hop.parent()?;
        if std::fs::canonicalize(parent).is_ok_and(|dir| dir == descriptors) {
            return hop.file_name()?.to_str()?.parse().ok();
        }
        let next = std::fs::read_link(&hop).ok()?;
        hop = parent.join(next);
    }
    None
}

/// Whether the file has other hard links, which a replacement would leave
/// with the old content.
#[cfg(unix)]
pub(crate) fn has_other_names(meta: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.nlink() > 1
}

#[cfg(not(unix))]
pub(crate) fn has_other_names(_meta: &Metadata) -> bool {
    false
}

/// Creates a file beside `target` under a name nothing else has. Until it
/// has the old file's access, a replacement is open to its owner alone.
fn create_temp(target: &Path, name: &OsStr, replacing: bool) -> Result<(PathBuf, File)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    // File systems cap a name at 255 bytes or fewer, so a long one is cut.
    let stem: String = name.to_string_lossy().chars().take(25).collect();
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(if replacing { 0o600 } else { 0o666 });
    }
    #[cfg(not(unix))]
    let _ = replacing;
    loop {
        let temp = target.with_file_name(format!(
            "{stem}.{}.{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match options.open(&temp) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            opened => return opened.map(|file| (temp, file)),
        }
    }
}

/// Gives the replacement `file` the owner and group of the file it replaces;
/// `false` when this user may not.
#[cfg(unix)]
fn keep_owner(file: &File, old: &Metadata) -> Result<bool> {
    use std::os::unix::fs::{MetadataExt, fchown};
    let new = file.metadata()?;
    Ok((new.uid(), new.gid()) == (old.uid(), old.gid())
        || fchown(file, Some(old.uid()), Some(old.gid())).is_ok())
}

#[cfg(not(unix))]
fn keep_owner(_: &File, _: &Metadata) -> Result<bool> {
    Ok(true)
}

#[cfg(all(test, unix))]
mod tests {
    use super::write;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    use std::path::{Path, PathBuf};

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hew-replace-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        dir
    }

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }

    fn entries(dir: &Path) -> usize {
        std::fs::read_dir(dir).unwrap().count()
    }

    #[test]
    fn a_link_is_written_through_and_permissions_stay() {
        let dir = scratch("link");
        let target = dir.join("model.hew");
        let link = dir.join("shortcut.hew");
        std::fs::write(&target, b"old").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();
        symlink("model.hew", &link).unwrap();
        let inode = std::fs::metadata(&target).unwrap().ino();

        write(&link, b"new").unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), Path::new("model.hew"));
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        assert_ne!(std::fs::metadata(&target).unwrap().ino(), inode);
        assert_eq!(mode(&target), 0o640);
        assert_eq!(entries(&dir), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn new_files_are_what_a_plain_write_makes() {
        let dir = scratch("new");
        std::fs::write(dir.join("plain"), b"x").unwrap();
        let long = "a".repeat(251) + ".hew";
        write(&dir.join(&long), b"model").unwrap();
        assert_eq!(mode(&dir.join(&long)), mode(&dir.join("plain")));

        symlink("later.hew", dir.join("dangling")).unwrap();
        write(&dir.join("dangling"), b"made").unwrap();
        assert_eq!(std::fs::read(dir.join("later.hew")).unwrap(), b"made");
        assert_eq!(entries(&dir), 4);
        assert!(write(&dir.join("absent").join("m.hew"), b"x").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn hard_links_keep_sharing_one_file() {
        let dir = scratch("hard");
        std::fs::write(dir.join("a"), b"old").unwrap();
        std::fs::hard_link(dir.join("a"), dir.join("b")).unwrap();
        write(&dir.join("a"), b"new").unwrap();
        assert_eq!(std::fs::read(dir.join("b")).unwrap(), b"new");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_pipe_receives_the_bytes() {
        let dir = scratch("pipe");
        let pipe = dir.join("out");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&pipe)
                .status()
                .unwrap()
                .success()
        );
        let reader = std::thread::spawn({
            let pipe = pipe.clone();
            move || std::fs::read(pipe).unwrap()
        });
        write(&pipe, b"through").unwrap();
        assert_eq!(reader.join().unwrap(), b"through");
        assert_eq!(entries(&dir), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// `/dev/fd/N` on a regular file writes into that open file.
    #[test]
    fn an_open_file_is_written_not_replaced() {
        use std::os::fd::AsRawFd;
        let dir = scratch("fd");
        let path = dir.join("redirected");
        let held = std::fs::File::create(&path).unwrap();
        let inode = held.metadata().unwrap().ino();
        write(
            Path::new(&format!("/dev/fd/{}", held.as_raw_fd())),
            b"bytes",
        )
        .unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().ino(), inode);
        assert_eq!(std::fs::read(&path).unwrap(), b"bytes");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_read_only_file_is_refused_and_a_read_only_directory_is_not() {
        let dir = scratch("read-only");
        let path = dir.join("model.hew");
        std::fs::write(&path, b"old").unwrap();
        let set =
            |p: &Path, m| std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
        set(&path, 0o444);
        // Modes do not bind a privileged user.
        let enforced = std::fs::OpenOptions::new().write(true).open(&path).is_err();
        if enforced {
            assert!(write(&path, b"new").is_err());
            assert_eq!(std::fs::read(&path).unwrap(), b"old");
        }
        set(&path, 0o644);
        set(&dir, 0o555);
        let saved = write(&path, b"new");
        set(&dir, 0o755);
        saved.unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert_eq!(entries(&dir), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_replaced_file_keeps_its_extended_attributes_and_acl() {
        let dir = scratch("xattrs");
        let path = dir.join("model.hew");
        std::fs::write(&path, b"old").unwrap();
        // An ACL: owner rw, user 12345 rw, group r, mask rw, others none.
        let mut acl = 2u32.to_le_bytes().to_vec();
        for (tag, perm, id) in [
            (0x01u16, 6u16, u32::MAX),
            (0x02, 6, 12345),
            (0x04, 4, u32::MAX),
            (0x10, 6, u32::MAX),
            (0x20, 0, u32::MAX),
        ] {
            acl.extend(tag.to_le_bytes());
            acl.extend(perm.to_le_bytes());
            acl.extend(id.to_le_bytes());
        }
        if !set_xattr(&path, c"user.hew.test", b"kept")
            || !set_xattr(&path, c"system.posix_acl_access", &acl)
        {
            // This file system holds neither.
            std::fs::remove_dir_all(dir).unwrap();
            return;
        }
        let inode = std::fs::metadata(&path).unwrap().ino();
        write(&path, b"new").unwrap();
        assert_ne!(std::fs::metadata(&path).unwrap().ino(), inode);
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert_eq!(get_xattr(&path, c"user.hew.test"), Some(b"kept".to_vec()));
        assert_eq!(get_xattr(&path, c"system.posix_acl_access"), Some(acl));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A directory's default ACL gives a new file one; the replacement of a
    /// file that had none does not take it.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_replacement_does_not_gain_the_directorys_default_acl() {
        let dir = scratch("default-acl");
        let path = dir.join("model.hew");
        std::fs::write(&path, b"old").unwrap();
        let mut acl = 2u32.to_le_bytes().to_vec();
        for (tag, perm, id) in [
            (0x01u16, 6u16, u32::MAX),
            (0x02, 6, 12345),
            (0x04, 4, u32::MAX),
            (0x10, 6, u32::MAX),
            (0x20, 0, u32::MAX),
        ] {
            acl.extend(tag.to_le_bytes());
            acl.extend(perm.to_le_bytes());
            acl.extend(id.to_le_bytes());
        }
        if set_xattr(&dir, c"system.posix_acl_default", &acl) {
            write(&path, b"new").unwrap();
            assert_eq!(get_xattr(&path, c"system.posix_acl_access"), None);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(target_os = "linux")]
    fn set_xattr(path: &Path, name: &std::ffi::CStr, value: &[u8]) -> bool {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: NUL-terminated strings and a value with its own length.
        unsafe {
            libc::setxattr(
                path.as_ptr(),
                name.as_ptr(),
                value.as_ptr().cast(),
                value.len(),
                0,
            ) == 0
        }
    }

    #[cfg(target_os = "linux")]
    fn get_xattr(path: &Path, name: &std::ffi::CStr) -> Option<Vec<u8>> {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        let mut buf = vec![0u8; 256];
        // SAFETY: NUL-terminated strings and a buffer with its own length.
        let got = unsafe {
            libc::getxattr(
                path.as_ptr(),
                name.as_ptr(),
                buf.as_mut_ptr().cast(),
                buf.len(),
            )
        };
        buf.truncate(usize::try_from(got).ok()?);
        Some(buf)
    }
}
