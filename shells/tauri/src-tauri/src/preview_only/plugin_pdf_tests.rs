//! Specs for the PDF hand-off's shell command (M5 D50, ruling S29): the
//! bytes of a plugin's PDF go to a file the shell creates itself, exclusively,
//! in a per-user temporary folder, under a name the plugin does not control,
//! and are opened from Rust. Written before `plugin_pdf.rs`; included from it
//! with
//!
//! ```text
//! #[cfg(test)]
//! #[path = "plugin_pdf_tests.rs"]
//! mod tests;
//! ```
//!
//! and `pub mod plugin_pdf;` in `mod.rs`. The module is to provide, besides
//! the `#[tauri::command] plugin_view_pdf` (a raw body, the name in the
//! `x-hew-name` header, percent-encoded):
//!
//! - `const MAX_PDF_BYTES: u64`, 64 MiB;
//! - `fn pdf_file_name(given: &str) -> String`: the cleaned name, ending in
//!   `.pdf`;
//! - `fn pdf_dir_in(base: &Path) -> Result<PathBuf, ShellError>`: the per-user
//!   folder under `base` (the command passes `std::env::temp_dir()`),
//!   created private (0700 on Unix), refused when something else is there;
//! - `fn write_pdf_in(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, ShellError>`
//!   and `fn write_pdf_in_with(dir, name, bytes, token: &str)`, the first
//!   passing a fresh random token: it checks the bytes, then creates the
//!   file with `create_new`, mode 0600 on Unix, and writes them.
//!
//! Errors are `"<refusal name>: <words>"` with no path in the words:
//! `not_a_pdf`, `files_too_large`, `save_failed`.

use super::*;
use std::path::{Path, PathBuf};

/// A folder of the test's own, removed when dropped.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!(
            "hew-plugin-pdf-spec-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        Dir(dir)
    }

    fn entries(&self) -> Vec<PathBuf> {
        std::fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const PDF: &[u8] = b"%PDF-1.7\nbody";

/// That a refusal is `name`, and tells the plugin nothing of the disk.
fn assert_refused<T: std::fmt::Debug>(result: Result<T, ShellError>, name: &str) {
    let error = result.expect_err(name);
    assert!(
        error.starts_with(&format!("{name}: ")),
        "expected {name}, got {error}"
    );
    for leak in [
        "hew-plugin-pdf",
        "os error",
        "denied",
        "No such file",
        "/tmp",
    ] {
        assert!(!error.contains(leak), "{name} tells of {leak}: {error}");
    }
}

fn is_executable(name: &str) -> bool {
    let name = name.trim_end_matches(['.', ' ']).to_lowercase();
    name.rsplit_once('.')
        .is_some_and(|(_, e)| plugin_manifest::EXECUTABLE_EXTENSIONS.contains(&e))
}

// ------------------------------------------------------------ the name

/// What a plugin may name its PDF is cleaned like any suggested name, and
/// ends in `.pdf`, so nothing it sends can be a folder, a device or a
/// program.
#[test]
fn a_name_is_cleaned_and_ends_in_pdf() {
    for given in [
        "plan",
        "plan.pdf",
        "plan.PDF",
        "plan.pdf.pdf",
        "run.exe",
        "run.sh.",
        "../../private/CON",
        "..\\..\\private\\plan",
        "  .. ",
        "",
        "pl\u{202e}an",
        "pla\u{0}n<>:\"|?*",
        "com1",
        "Küche Plan",
        &"x".repeat(1_000),
    ] {
        let name = pdf_file_name(given);
        assert!(
            name.to_lowercase().ends_with(".pdf"),
            "{given:?} -> {name:?}"
        );
        assert!(name.len() <= 255, "{given:?} is {} bytes", name.len());
        assert!(
            !name.contains(['/', '\\', '<', '>', ':', '"', '|', '?', '*', '\u{0}', '\u{202e}']),
            "{given:?} -> {name:?}"
        );
        assert!(!name.starts_with(['.', ' ']), "{given:?} -> {name:?}");
        assert!(!is_executable(&name), "{given:?} -> {name:?}");
        let stem = name.split('.').next().unwrap().to_lowercase();
        assert!(
            !["con", "prn", "aux", "nul", "com1"].contains(&stem.as_str()),
            "{given:?} -> {name:?}"
        );
        assert!(
            name.len() > ".pdf".len(),
            "{given:?} leaves no name: {name:?}"
        );
    }
    assert_eq!(pdf_file_name("plan"), "plan.pdf");
    assert_eq!(pdf_file_name("plan.pdf"), "plan.pdf");
    assert_eq!(pdf_file_name("plan.PDF").to_lowercase(), "plan.pdf");
}

// ----------------------------------------------------- the per-user folder

#[test]
fn the_folder_is_made_under_the_base_and_is_the_same_each_time() {
    let base = Dir::new("base");
    let first = pdf_dir_in(&base.0).unwrap();
    assert!(first.is_dir());
    assert_eq!(first.parent(), Some(base.0.as_path()));
    assert_eq!(pdf_dir_in(&base.0).unwrap(), first);
}

#[cfg(unix)]
#[test]
fn the_folder_is_private_to_the_user() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let base = Dir::new("private");
    let dir = pdf_dir_in(&base.0).unwrap();
    let meta = std::fs::symlink_metadata(&dir).unwrap();
    assert!(meta.is_dir() && !meta.file_type().is_symlink());
    assert_eq!(
        meta.permissions().mode() & 0o077,
        0,
        "{:o}",
        meta.permissions().mode()
    );
    // Owned by whoever made it: the base's own owner is this user.
    assert_eq!(meta.uid(), std::fs::metadata(&base.0).unwrap().uid());
}

/// Another user's folder at the name, or a wide-open one, is not used as it
/// is: the folder is made private or refused, never trusted.
#[cfg(unix)]
#[test]
fn a_folder_that_is_open_to_others_is_made_private_or_refused() {
    use std::os::unix::fs::PermissionsExt;
    let base = Dir::new("open");
    let dir = pdf_dir_in(&base.0).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
    match pdf_dir_in(&base.0) {
        Ok(again) => {
            let mode = std::fs::metadata(&again).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "{mode:o}");
        }
        Err(e) => assert_refused::<PathBuf>(Err(e), "save_failed"),
    }
}

/// A link planted at the folder's name leads somewhere the person did not
/// choose.
#[cfg(unix)]
#[test]
fn a_link_at_the_folders_name_is_not_followed() {
    let base = Dir::new("link-base");
    let elsewhere = Dir::new("link-elsewhere");
    let real = pdf_dir_in(&base.0).unwrap();
    let name = real.file_name().unwrap().to_owned();
    std::fs::remove_dir(&real).unwrap();
    std::os::unix::fs::symlink(&elsewhere.0, base.0.join(&name)).unwrap();
    assert_refused(pdf_dir_in(&base.0), "save_failed");
    assert!(elsewhere.entries().is_empty());
}

#[test]
fn a_file_at_the_folders_name_is_refused() {
    let base = Dir::new("file-base");
    let real = pdf_dir_in(&base.0).unwrap();
    let name = real.file_name().unwrap().to_owned();
    std::fs::remove_dir(&real).unwrap();
    std::fs::write(base.0.join(&name), b"x").unwrap();
    assert_refused(pdf_dir_in(&base.0), "save_failed");
}

// ---------------------------------------------------------- the file

#[test]
fn the_bytes_are_written_to_a_new_file_in_the_folder() {
    let dir = Dir::new("write");
    let path = write_pdf_in(&dir.0, "plan.pdf", PDF).unwrap();
    assert_eq!(path.parent(), Some(dir.0.as_path()));
    assert_eq!(std::fs::read(&path).unwrap(), PDF);
    assert!(path.to_string_lossy().to_lowercase().ends_with(".pdf"));
    assert_eq!(dir.entries(), vec![path]);
}

/// A PDF that is exactly the magic is a PDF; the judgment is on the bytes.
#[test]
fn the_bytes_are_judged_not_the_name() {
    let dir = Dir::new("magic");
    assert!(write_pdf_in(&dir.0, "a.pdf", b"%PDF-").is_ok());
    for bad in [
        &b""[..],
        b"%PDF",
        b"%pdf-1.7",
        b" %PDF-1.7",
        b"\xef\xbb\xbf%PDF-1.7",
        b"<!doctype html>",
        b"junk\n%PDF-1.7",
    ] {
        assert_refused(write_pdf_in(&dir.0, "a.pdf", bad), "not_a_pdf");
    }
    // Only the good one made a file.
    assert_eq!(dir.entries().len(), 1);
}

#[test]
fn a_pdf_is_at_most_64_mib() {
    assert_eq!(MAX_PDF_BYTES, 64 << 20);
    let dir = Dir::new("size");
    let mut big = vec![0u8; (64 << 20) + 1];
    big[..5].copy_from_slice(b"%PDF-");
    assert_refused(write_pdf_in(&dir.0, "big.pdf", &big), "files_too_large");
    assert!(dir.entries().is_empty());
    big.pop();
    assert!(write_pdf_in(&dir.0, "big.pdf", &big).is_ok());
}

/// The path is the shell's: the same name twice is two files, and the name
/// the plugin gave is never the whole of the file's name.
#[test]
fn the_path_is_not_the_plugins_to_choose() {
    let dir = Dir::new("names");
    let a = write_pdf_in(&dir.0, "plan.pdf", PDF).unwrap();
    let b = write_pdf_in(&dir.0, "plan.pdf", PDF).unwrap();
    assert_ne!(a, b);
    assert_ne!(a.file_name().unwrap(), "plan.pdf");
    assert_eq!(dir.entries().len(), 2);
}

#[test]
fn a_hostile_name_stays_in_the_folder_and_ends_in_pdf() {
    let dir = Dir::new("hostile");
    for name in [
        "../../escape",
        "/etc/passwd",
        "..\\..\\escape",
        "a/b/c",
        "CON",
        "run.exe",
        "run.sh.",
        "",
        "\u{202e}fdp.exe",
        &"x".repeat(1_000),
    ] {
        let path = write_pdf_in(&dir.0, name, PDF).unwrap();
        assert_eq!(path.parent(), Some(dir.0.as_path()), "{name:?}");
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            file.to_lowercase().ends_with(".pdf"),
            "{name:?} -> {file:?}"
        );
        assert!(!is_executable(&file), "{name:?} -> {file:?}");
        assert!(file.len() <= 255, "{name:?}");
    }
    // Nothing went outside.
    let parent = dir.0.parent().unwrap();
    assert!(!parent.join("escape").exists());
    assert!(!parent.join("escape.pdf").exists());
}

#[cfg(unix)]
#[test]
fn the_file_is_private_to_the_user() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Dir::new("mode");
    let path = write_pdf_in(&dir.0, "plan.pdf", PDF).unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0, "{mode:o}");
    assert_eq!(mode & 0o111, 0, "not executable: {mode:o}");
}

/// Created exclusively: a file already there is never written over, with
/// the same token, which is how a name that was guessed would meet it.
#[test]
fn an_existing_file_is_never_written_over() {
    let dir = Dir::new("exclusive");
    let first = write_pdf_in_with(&dir.0, "plan.pdf", PDF, "fixed-token").unwrap();
    let before = std::fs::read(&first).unwrap();
    assert_refused(
        write_pdf_in_with(
            &dir.0,
            "plan.pdf",
            b"%PDF-1.7\nsomething else",
            "fixed-token",
        ),
        "save_failed",
    );
    assert_eq!(std::fs::read(&first).unwrap(), before);
    assert_eq!(dir.entries().len(), 1);
}

/// A link left at the name a guess would take is not followed: the write is
/// refused and the file it points to is as it was.
#[cfg(unix)]
#[test]
fn a_planted_link_is_not_followed() {
    let dir = Dir::new("planted");
    let victim = Dir::new("victim");
    let target = victim.0.join("precious.txt");
    std::fs::write(&target, b"keep me").unwrap();
    let path = write_pdf_in_with(&dir.0, "plan.pdf", PDF, "fixed-token").unwrap();
    std::fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();
    assert_refused(
        write_pdf_in_with(&dir.0, "plan.pdf", PDF, "fixed-token"),
        "save_failed",
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"keep me");
}

/// A dangling link is no different: creating through it would make the file
/// it names.
#[cfg(unix)]
#[test]
fn a_dangling_link_is_not_followed_either() {
    let dir = Dir::new("dangling");
    let victim = Dir::new("dangling-victim");
    let target = victim.0.join("not-yet.txt");
    let path = write_pdf_in_with(&dir.0, "plan.pdf", PDF, "fixed-token").unwrap();
    std::fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();
    assert!(write_pdf_in_with(&dir.0, "plan.pdf", PDF, "fixed-token").is_err());
    assert!(!target.exists());
}

#[test]
fn a_folder_that_cannot_be_written_says_no_more_than_that() {
    let dir = Dir::new("gone");
    let missing = dir.0.join("nope");
    assert_refused(write_pdf_in(&missing, "plan.pdf", PDF), "save_failed");
}

// -------------------------------------------------------- the source

/// The code before the specs.
fn code() -> &'static str {
    include_str!("plugin_pdf.rs")
        .split("#[cfg(test)]")
        .next()
        .unwrap()
}

/// How the file is made and opened is a property of the source: a test
/// cannot see a race, but it can see which calls are made.
#[test]
fn the_file_is_created_exclusively_and_opened_from_rust() {
    let code = code();
    assert!(
        code.contains("create_new(true)"),
        "the file is created exclusively"
    );
    assert!(!code.contains(".truncate(true)"));
    assert!(
        !code.contains("fs::write("),
        "fs::write follows links and overwrites"
    );
    assert!(
        !code.contains("File::create("),
        "File::create follows links and truncates"
    );
    assert!(
        code.contains("OpenerExt"),
        "opened by the opener plugin from Rust"
    );
    assert!(code.contains("open_path"));
    assert!(
        code.contains("std::env::temp_dir()"),
        "a per-user temporary folder"
    );
}

/// The command is one a window that runs plugins may call, and the path it
/// makes joins no approved set.
#[test]
fn the_command_checks_its_window_and_approves_no_path() {
    let code = code();
    assert!(code.contains("check_window("));
    assert!(code.contains("pub async fn plugin_view_pdf"));
    assert!(!code.contains("approve_file"));
    assert!(!code.contains("ApprovedPaths"));
    assert!(!code.contains("pick_open_path"));
}

/// Registered in a preview build only, on a line of its own, so a
/// production handler list has none of it.
#[test]
fn the_command_is_registered_in_a_preview_build_only() {
    let main = include_str!("../main.rs");
    let lines: Vec<&str> = main.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.trim() == "preview_only::plugin_pdf::plugin_view_pdf,")
        .expect("registered in generate_handler!");
    assert_eq!(lines[at - 1].trim(), "#[cfg(hew_preview)]");
    let features = include_str!("../../../../../preview-features.json");
    assert!(
        features.contains("\"plugin_view_pdf\""),
        "listed in shellCommands"
    );
}

/// No capability for the webview: the file is opened from Rust, so the
/// capability files stay as they are.
#[test]
fn the_webview_gains_no_capability_to_open_a_file() {
    for caps in [
        include_str!("../../capabilities/default.json"),
        include_str!("../../capabilities/update.json"),
    ] {
        assert!(!caps.contains("allow-open-path"));
        assert!(!caps.contains("opener:default"));
    }
}

// ------------------------------------------------ the retention sweep (Q7)
//
// Before a new file is written the folder is swept of the shell's own files
// older than 24 hours by modification time: regular files only (judged with
// `symlink_metadata`, so no link is followed), named as the writer names
// them (32 lower-case hex digits, a dash, a name ending `.pdf`), never
// outside the folder, every error ignored, no refusal. No sweep at startup
// or exit. The module is to provide:
//
// - `const MAX_PDF_AGE: std::time::Duration`, 24 hours;
// - `fn sweep_old_pdfs_in(dir: &Path, now: SystemTime)`, which answers
//   nothing and cannot fail;
// - `fn view_pdf_in(base: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, ShellError>`:
//   what the command does short of opening the file: `pdf_dir_in(base)`,
//   then the sweep at the current time, then `write_pdf_in`.

use std::time::{Duration, SystemTime};

const HOUR: Duration = Duration::from_secs(3600);
const OLD_TOKEN: &str = "0123456789abcdef0123456789abcdef";

fn aged(path: &Path, age: Duration) {
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::now() - age)
        .unwrap();
}

/// A file of the writer's naming shape, made `age` ago.
fn made(dir: &Path, file: &str, age: Duration) -> PathBuf {
    let path = dir.join(file);
    std::fs::write(&path, PDF).unwrap();
    aged(&path, age);
    path
}

#[test]
fn files_are_kept_for_a_day() {
    assert_eq!(MAX_PDF_AGE, 24 * HOUR);
}

#[test]
fn an_old_file_is_removed_and_a_fresh_one_is_kept() {
    let dir = Dir::new("sweep-age");
    let old = made(&dir.0, &format!("{OLD_TOKEN}-old.pdf"), 25 * HOUR);
    let older = made(&dir.0, &format!("{OLD_TOKEN}-older.pdf"), 400 * 24 * HOUR);
    let fresh = made(&dir.0, &format!("{OLD_TOKEN}-fresh.pdf"), 23 * HOUR);
    let new = made(&dir.0, &format!("{OLD_TOKEN}-new.pdf"), Duration::ZERO);
    sweep_old_pdfs_in(&dir.0, SystemTime::now());
    assert!(!old.exists());
    assert!(!older.exists());
    assert!(fresh.exists());
    assert!(new.exists());
}

/// A name of another shape is not the shell's, however old.
#[test]
fn a_file_of_another_name_shape_is_kept_even_when_old() {
    let dir = Dir::new("sweep-shape");
    let kept: Vec<PathBuf> = [
        // 31 and 33 hex digits, a non-hex digit, no dash, another extension.
        "0123456789abcdef0123456789abcde-a.pdf".to_string(),
        "0123456789abcdef0123456789abcdef0-a.pdf".to_string(),
        "0123456789abcdef0123456789abcdeg-a.pdf".to_string(),
        "0123456789abcdef0123456789abcdefa.pdf".to_string(),
        format!("{OLD_TOKEN}-a.txt"),
        format!("{OLD_TOKEN}-a.pdf.exe"),
        format!("{OLD_TOKEN}-a"),
        // The person's own files and the plugin's guessable names.
        "plan.pdf".to_string(),
        "notes.txt".to_string(),
        format!("{OLD_TOKEN}.pdf"),
        format!("x{OLD_TOKEN}-a.pdf"),
    ]
    .iter()
    .map(|name| made(&dir.0, name, 30 * 24 * HOUR))
    .collect();
    sweep_old_pdfs_in(&dir.0, SystemTime::now());
    for path in kept {
        assert!(path.exists(), "{path:?} was deleted");
    }
}

/// A folder opened so its modified time can be set. Windows refuses a plain
/// open of a folder: it needs the backup-semantics flag, and write access to
/// its attributes.
#[cfg(windows)]
fn open_folder_for_times(folder: &Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    std::fs::OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(folder)
        .unwrap()
}

#[cfg(not(windows))]
fn open_folder_for_times(folder: &Path) -> std::fs::File {
    std::fs::File::open(folder).unwrap()
}

/// Only regular files: a folder of the shell's naming, however old, stays,
/// with what is in it.
#[test]
fn a_folder_of_the_writers_naming_is_kept_with_its_contents() {
    let dir = Dir::new("sweep-folder");
    let folder = dir.0.join(format!("{OLD_TOKEN}-dir.pdf"));
    std::fs::create_dir(&folder).unwrap();
    let inside = made(&folder, &format!("{OLD_TOKEN}-inner.pdf"), 30 * 24 * HOUR);
    open_folder_for_times(&folder)
        .set_modified(SystemTime::now() - 30 * 24 * HOUR)
        .unwrap();
    sweep_old_pdfs_in(&dir.0, SystemTime::now());
    assert!(folder.is_dir());
    assert!(inside.exists());
}

/// The sweep stays inside the folder: an old file of the right shape in the
/// folder above, or beside it, is not touched.
#[test]
fn nothing_outside_the_folder_is_touched() {
    let base = Dir::new("sweep-outside");
    let dir = base.0.join("pdfs");
    std::fs::create_dir(&dir).unwrap();
    let above = made(&base.0, &format!("{OLD_TOKEN}-above.pdf"), 30 * 24 * HOUR);
    let inside = made(&dir, &format!("{OLD_TOKEN}-inside.pdf"), 30 * 24 * HOUR);
    sweep_old_pdfs_in(&dir, SystemTime::now());
    assert!(above.exists());
    assert!(!inside.exists());
}

/// A link of the writer's naming is neither followed nor deleted through,
/// nor counted as a file: the file it points to, outside the folder, is
/// as it was, and so is the link.
#[cfg(unix)]
#[test]
fn a_link_is_not_followed_counted_or_deleted_through() {
    let dir = Dir::new("sweep-link");
    let outside = Dir::new("sweep-link-outside");
    let target = made(&outside.0, "precious.pdf", 30 * 24 * HOUR);
    let link = dir.0.join(format!("{OLD_TOKEN}-link.pdf"));
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let dangling = dir.0.join(format!("{OLD_TOKEN}-dangling.pdf"));
    std::os::unix::fs::symlink(outside.0.join("not-there.pdf"), &dangling).unwrap();
    // A link to a folder of the same name shape.
    let to_dir = dir.0.join(format!("{OLD_TOKEN}-todir.pdf"));
    std::os::unix::fs::symlink(&outside.0, &to_dir).unwrap();
    sweep_old_pdfs_in(&dir.0, SystemTime::now());
    assert_eq!(std::fs::read(&target).unwrap(), PDF);
    for path in [&link, &dangling, &to_dir] {
        assert!(
            std::fs::symlink_metadata(path).is_ok(),
            "{path:?} was deleted"
        );
    }
    assert!(outside.0.join("precious.pdf").exists());
}

/// An entry the sweep cannot judge or delete, or a folder it cannot list,
/// does not fail it: it answers nothing, and the other old files still go.
#[cfg(unix)]
#[test]
fn an_error_is_ignored_and_the_rest_is_swept() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Dir::new("sweep-errors");
    // An old file that cannot be deleted: its folder cannot be written.
    let locked = dir.0.join("locked");
    std::fs::create_dir(&locked).unwrap();
    let stuck = made(&locked, &format!("{OLD_TOKEN}-stuck.pdf"), 30 * 24 * HOUR);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500)).unwrap();
    let old = made(&dir.0, &format!("{OLD_TOKEN}-old.pdf"), 30 * 24 * HOUR);
    sweep_old_pdfs_in(&dir.0, SystemTime::now());
    assert!(!old.exists());
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(stuck.exists());
    // A folder that cannot be listed, and one that is not there at all.
    std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o300)).unwrap();
    sweep_old_pdfs_in(&dir.0, SystemTime::now());
    std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o700)).unwrap();
    sweep_old_pdfs_in(&dir.0.join("nope"), SystemTime::now());
}

/// The command's order: the folder, the sweep, then the new file, which is
/// there afterward with the bytes it was given, however the sweep went.
#[test]
fn a_new_file_is_written_after_the_sweep() {
    let base = Dir::new("sweep-view");
    let dir = pdf_dir_in(&base.0).unwrap();
    let old = made(&dir, &format!("{OLD_TOKEN}-old.pdf"), 25 * HOUR);
    let fresh = made(&dir, &format!("{OLD_TOKEN}-fresh.pdf"), HOUR);
    let other = made(&dir, "mine.pdf", 25 * HOUR);
    let path = view_pdf_in(&base.0, "plan.pdf", b"%PDF-1.7\nnew").unwrap();
    assert_eq!(path.parent(), Some(dir.as_path()));
    assert_eq!(std::fs::read(&path).unwrap(), b"%PDF-1.7\nnew");
    assert!(!old.exists());
    assert!(fresh.exists());
    assert!(other.exists());
}

/// A refusal of the bytes leaves the folder as it was: nothing is swept for
/// a call that was not going to write.
#[test]
fn a_refused_call_sweeps_nothing_and_adds_no_refusal() {
    let base = Dir::new("sweep-refused");
    let dir = pdf_dir_in(&base.0).unwrap();
    let old = made(&dir, &format!("{OLD_TOKEN}-old.pdf"), 25 * HOUR);
    assert_refused(view_pdf_in(&base.0, "plan.pdf", b"not a pdf"), "not_a_pdf");
    assert!(old.exists());
}

/// The sweep is part of the command's path and nowhere else: no sweep at
/// startup or at exit, and it never deletes through a followed link.
#[test]
fn the_sweep_is_only_in_the_command() {
    let main = include_str!("../main.rs");
    assert!(!main.contains("sweep_old_pdfs_in"));
    let code = code();
    assert!(code.contains("symlink_metadata"));
    assert!(code.contains("sweep_old_pdfs_in"));
    assert!(code.contains("MAX_PDF_AGE"));
}

// ------------------------------------------- a folder that is not the user's

/// A folder at the name that another user owns (pretended here by naming a
/// uid that is not the folder's owner) is not used, and the call does not
/// fail: a fresh private folder beside it, under a name nobody can guess,
/// is used instead.
#[cfg(unix)]
#[test]
fn a_folder_another_user_owns_is_passed_over_for_a_fresh_private_one() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let base = Dir::new("foreign");
    let theirs = pdf_dir_in(&base.0).unwrap();
    let owner = std::fs::metadata(&theirs).unwrap().uid();
    let fresh = pdf_dir_in_as(&base.0, Some(owner.wrapping_add(1))).unwrap();
    assert_ne!(fresh, theirs);
    assert_eq!(fresh.parent(), Some(base.0.as_path()));
    let meta = std::fs::symlink_metadata(&fresh).unwrap();
    assert!(meta.is_dir() && !meta.file_type().is_symlink());
    assert_eq!(meta.permissions().mode() & 0o077, 0);
    let again = pdf_dir_in_as(&base.0, Some(owner.wrapping_add(1))).unwrap();
    assert_ne!(again, fresh, "the fresh name is not predictable");
    // The user's own folder is still used as it is.
    assert_eq!(pdf_dir_in_as(&base.0, Some(owner)).unwrap(), theirs);
    assert_eq!(pdf_dir_in(&base.0).unwrap(), theirs);
}

/// A folder another user owns sends each call to a fresh sibling; the
/// 24 hour sweep still reaches the old PDFs the earlier calls left in the
/// siblings this user owns, and nothing else.
#[cfg(unix)]
#[test]
fn the_sweep_reaches_owned_siblings_when_the_shared_folder_is_not_ours() {
    use std::os::unix::fs::MetadataExt;
    let base = Dir::new("sibling-sweep");
    let theirs = pdf_dir_in(&base.0).unwrap();
    let other = std::fs::metadata(&theirs).unwrap().uid().wrapping_add(1);
    let first = view_pdf_in_as(&base.0, "a.pdf", PDF, Some(other)).unwrap();
    let first_dir = first.parent().unwrap().to_path_buf();
    assert_ne!(first_dir, theirs);
    aged(&first, 30 * 24 * HOUR);
    // A recent PDF in another owned sibling, and an old file of the shell's
    // shape in the foreign folder, are not swept.
    let young = view_pdf_in_as(&base.0, "b.pdf", PDF, Some(other)).unwrap();
    let foreign = made(&theirs, &format!("{OLD_TOKEN}-x.pdf"), 30 * 24 * HOUR);
    let third = view_pdf_in_as(&base.0, "c.pdf", PDF, Some(other)).unwrap();
    assert!(!first.exists(), "the old PDF in an owned sibling was left");
    assert!(!first_dir.exists(), "the emptied sibling was left");
    assert!(young.exists() && third.exists() && foreign.exists());
}

/// Learning who the user is leaves nothing behind in the base.
#[cfg(unix)]
#[test]
fn checking_the_owner_leaves_no_folder_behind() {
    let base = Dir::new("owner-probe");
    let dir = pdf_dir_in(&base.0).unwrap();
    for _ in 0..3 {
        assert_eq!(pdf_dir_in(&base.0).unwrap(), dir);
    }
    assert_eq!(base.entries(), vec![dir]);
}

// --------------------------------------------- saved but not opened (M09)

/// The file is saved, then opened. When no program can open it, the call
/// does not say the PDF could not be saved: it answers the path of the file
/// it saved, for the host to tell the person.
#[test]
fn a_pdf_no_program_can_open_is_still_saved_and_its_path_answered() {
    let base = Dir::new("unopened");
    let mut tried = None;
    let answer = view_and_open_in(&base.0, "plan.pdf", PDF, |path: &Path| {
        tried = Some(path.to_path_buf());
        Err("no viewer".to_string())
    })
    .unwrap();
    let path = answer.expect("the saved path when it could not be opened");
    assert_eq!(tried.as_deref(), Some(path.as_path()));
    assert_eq!(std::fs::read(&path).unwrap(), PDF);
}

#[test]
fn a_pdf_that_opens_answers_no_path() {
    let base = Dir::new("opened");
    let answer = view_and_open_in(&base.0, "plan.pdf", PDF, |_: &Path| Ok(())).unwrap();
    assert_eq!(answer, None);
}

#[test]
fn a_refused_pdf_is_never_opened() {
    let base = Dir::new("refused-open");
    let result = view_and_open_in(
        &base.0,
        "plan.pdf",
        b"nope",
        |_: &Path| -> Result<(), String> { panic!("opened a refused PDF") },
    );
    assert_refused(result, "not_a_pdf");
}
