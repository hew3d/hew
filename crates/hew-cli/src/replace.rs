//! Writing a user's file so that a write that fails partway (a full disk, a
//! killed process) leaves the old file as it was.

use std::ffi::OsStr;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{ErrorKind, Result, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// `std::fs::write`, atomic wherever the destination allows it: the bytes go
/// to a new file in the same directory, which then takes the destination's
/// name.
///
/// Every destination `std::fs::write` can write is still written. A symbolic
/// link is written through, and an existing file keeps its permissions and
/// owner. Where a replacement cannot stand in for the file (a pipe or a
/// device, a file with other hard links, a directory that takes no new
/// files), the bytes go straight into it.
pub(crate) fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let (target, old) = match std::fs::metadata(path) {
        Ok(meta) => {
            if meta.is_file() && names_an_open_file(path) {
                return write_open_file(path, bytes);
            }
            if !meta.is_file() || has_other_names(&meta) {
                return std::fs::write(path, bytes);
            }
            // Replacing a file needs no access to the file itself, so ask
            // for the access a plain write needs.
            drop(OpenOptions::new().write(true).open(path)?);
            let Some(target) = through_links(path) else {
                return std::fs::write(path, bytes);
            };
            (target, Some(meta))
        }
        // A link to a file that does not exist yet creates that file.
        Err(e) if e.kind() == ErrorKind::NotFound && !is_link(path) => (path.to_path_buf(), None),
        Err(_) => return std::fs::write(path, bytes),
    };
    let Some(name) = target.file_name() else {
        return std::fs::write(path, bytes);
    };
    let (temp, mut file) = match create_temp(&target, name, old.is_some()) {
        Ok(created) => created,
        Err(e) if replacing_refused(e.kind()) => return std::fs::write(path, bytes),
        Err(e) => return Err(e),
    };
    // Before the bytes, so they are never readable by more people than the
    // old file was.
    if let Some(old) = &old
        && copy_access(old, &file).is_err()
    {
        drop(file);
        let _ = std::fs::remove_file(&temp);
        return std::fs::write(path, bytes);
    }
    let written = file.write_all(bytes).and_then(|()| sync(&file));
    drop(file);
    if let Err(e) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }
    // Replaces an existing file on Windows too.
    if let Err(e) = std::fs::rename(&temp, &target) {
        let _ = std::fs::remove_file(&temp);
        if replacing_refused(e.kind()) {
            return std::fs::write(path, bytes);
        }
        return Err(e);
    }
    Ok(())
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

fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// The file `path` names once links are followed. A path that is no link is
/// kept as given: some Windows volumes cannot canonicalize.
fn through_links(path: &Path) -> Option<PathBuf> {
    if is_link(path) {
        std::fs::canonicalize(path).ok()
    } else {
        Some(path.to_path_buf())
    }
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
/// where the next write would land over the bytes. A later JSON reply stays
/// out of a file that was stdout ([`crate::stdout::holds_a_file`]).
#[cfg(unix)]
pub(crate) fn write_open_file(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::{Seek, SeekFrom};
    use std::os::fd::AsFd;

    let held = match own_descriptor(path) {
        Some(1) => std::io::stdout().as_fd().try_clone_to_owned()?,
        Some(2) => std::io::stderr().as_fd().try_clone_to_owned()?,
        _ => return std::fs::write(path, bytes),
    };
    let mut held = File::from(held);
    crate::stdout::holds_a_file(&held);
    held.set_len(0)?;
    held.seek(SeekFrom::Start(0))?;
    held.write_all(bytes)
}

#[cfg(not(unix))]
pub(crate) fn write_open_file(path: &Path, bytes: &[u8]) -> Result<()> {
    std::fs::write(path, bytes)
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

/// Gives `file` the owner and permissions of the file it replaces.
#[cfg(unix)]
fn copy_access(old: &Metadata, file: &File) -> Result<()> {
    use std::os::unix::fs::{MetadataExt, fchown};
    let new = file.metadata()?;
    if (new.uid(), new.gid()) != (old.uid(), old.gid()) {
        fchown(file, Some(old.uid()), Some(old.gid()))?;
    }
    if file.metadata()?.mode() != old.mode() {
        file.set_permissions(old.permissions())?;
    }
    Ok(())
}

/// A writable Windows file has no permission bits to carry over.
#[cfg(not(unix))]
fn copy_access(_old: &Metadata, _file: &File) -> Result<()> {
    Ok(())
}

/// Puts the bytes on the disk before the file takes the old one's name.
/// Some network and FUSE file systems have no such call; a plain write never
/// needed it, so that is not a failure.
fn sync(file: &File) -> Result<()> {
    match file.sync_all() {
        Err(e) if matches!(e.kind(), ErrorKind::Unsupported | ErrorKind::InvalidInput) => Ok(()),
        done => done,
    }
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
}
