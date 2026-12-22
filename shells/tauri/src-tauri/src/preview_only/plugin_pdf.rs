//! A plugin's PDF on the desktop (`hew.files.view_pdf`). The bytes go to a
//! file this module creates itself, exclusively, in a private folder of the
//! user's own under the system's temporary folder, under a name that starts
//! with a token the plugin cannot know, and the file is opened in the
//! person's PDF viewer from here. The path joins no set of approved paths,
//! so no other command can reach it, and the webview needs no capability to
//! open a file. The page is given the path only when no program could open
//! the file, for the host to tell the person where it is; never the plugin.
//!
//! The page has already judged the bytes and the size; they are judged
//! again here, since this command is the one that touches the disk.
//! Refusals are `"<name>: <words>"` with no path and no system message.

use std::fs::OpenOptions;
use std::hash::{BuildHasher, RandomState};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::plugin_files::sanitize_name;
use super::plugins::{check_window, refusal, ShellError};

/// The most bytes of one PDF.
pub const MAX_PDF_BYTES: u64 = 64 << 20;
/// The longest file name, in bytes of UTF-8.
const MAX_NAME_BYTES: usize = 255;
/// What every PDF starts with.
const MAGIC: &[u8] = b"%PDF-";
/// How long a PDF stays in the folder before the next call removes it.
pub const MAX_PDF_AGE: Duration = Duration::from_secs(24 * 60 * 60);

fn save_failed() -> ShellError {
    refusal("save_failed", "The PDF could not be saved.")
}

fn not_a_pdf() -> ShellError {
    refusal(
        "not_a_pdf",
        "The bytes are not a PDF: a PDF starts with %PDF-.",
    )
}

fn too_large() -> ShellError {
    refusal("files_too_large", "A PDF may be at most 64 MiB.")
        .with(serde_json::json!({ "what": "pdf" }))
}

/// `name` cleaned like any suggested name and ending in `.pdf` (any case),
/// at most 255 bytes. Never empty and never an executable.
pub fn pdf_file_name(given: &str) -> String {
    let name = sanitize_name(given);
    if name.to_lowercase().ends_with(".pdf") && name.len() > ".pdf".len() {
        return name;
    }
    format!("{}.pdf", cut(&name, MAX_NAME_BYTES - ".pdf".len()))
}

/// The first `max` bytes of `text`, cut between characters, without a dot or
/// space at the end (which Windows drops); "file" when nothing is left.
fn cut(text: &str, max: usize) -> String {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let cut = text[..end].trim_end_matches(['.', ' ']);
    if cut.is_empty() {
        "file".to_string()
    } else {
        cut.to_string()
    }
}

/// The user's folder for PDFs under `base`: made private when it is new,
/// and used only when it is a real folder that only this user can enter. A
/// link or a file at its name, or a folder that cannot be made private, is
/// refused. A folder there that another user owns is passed over for a
/// fresh private one beside it, under a name nobody can guess.
#[cfg_attr(not(test), allow(dead_code))]
pub fn pdf_dir_in(base: &Path) -> Result<PathBuf, ShellError> {
    pdf_dir_in_as(base, None)
}

/// [`pdf_dir_in`] for the user `uid` (Unix), or for the user running Hew
/// when `None`, learned from a folder it has just made.
pub fn pdf_dir_in_as(base: &Path, uid: Option<u32>) -> Result<PathBuf, ShellError> {
    let user: String = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(32)
        .collect();
    let dir = base.join(format!(
        "hew-plugin-pdf-{}",
        if user.is_empty() { "user" } else { &user }
    ));
    make_private_dir(&dir, uid)
}

/// A token nothing can guess: 32 hex digits.
fn fresh_token() -> String {
    let keys = RandomState::new();
    format!(
        "{:016x}{:016x}",
        keys.hash_one((std::process::id(), 0u8)),
        keys.hash_one((std::process::id(), 1u8))
    )
}

/// A new private folder beside `dir`, under `dir`'s name, a dash and a
/// fresh token: made here, so it is this user's.
#[cfg(unix)]
fn fresh_private_sibling(dir: &Path) -> Result<PathBuf, ShellError> {
    use std::os::unix::fs::DirBuilderExt;
    let mut name = dir.file_name().ok_or_else(save_failed)?.to_owned();
    name.push(format!("-{}", fresh_token()));
    let fresh = dir.with_file_name(name);
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&fresh)
        .map_err(|_| save_failed())?;
    Ok(fresh)
}

#[cfg(unix)]
fn make_private_dir(dir: &Path, uid: Option<u32>) -> Result<PathBuf, ShellError> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    let made = match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
        Err(_) => return Err(save_failed()),
    };
    // Not followed: a link at the name leads where nobody chose.
    let meta = std::fs::symlink_metadata(dir).map_err(|_| save_failed())?;
    if !meta.is_dir() {
        return Err(save_failed());
    }
    if !made {
        // A folder already there may be another user's, made first under
        // the shared temporary folder: this user could not write in it.
        // The user is learned from a folder made now, which is also where
        // the PDF goes when the old one is not theirs.
        let fresh = fresh_private_sibling(dir)?;
        let mine = match uid {
            Some(uid) => uid,
            None => std::fs::symlink_metadata(&fresh)
                .map_err(|_| save_failed())?
                .uid(),
        };
        if meta.uid() != mine {
            return Ok(fresh);
        }
        let _ = std::fs::remove_dir(&fresh);
    }
    if meta.permissions().mode() & 0o077 != 0 {
        // Only the owner can do this: another user's folder is refused.
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|_| save_failed())?;
        let again = std::fs::symlink_metadata(dir).map_err(|_| save_failed())?;
        if !again.is_dir() || again.permissions().mode() & 0o077 != 0 {
            return Err(save_failed());
        }
    }
    Ok(dir.to_path_buf())
}

/// Windows' temporary folder is already the user's own.
#[cfg(not(unix))]
fn make_private_dir(dir: &Path, _uid: Option<u32>) -> Result<PathBuf, ShellError> {
    match std::fs::create_dir(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(save_failed()),
    }
    let meta = std::fs::symlink_metadata(dir).map_err(|_| save_failed())?;
    if meta.is_dir() && !meta.file_type().is_symlink() {
        Ok(dir.to_path_buf())
    } else {
        Err(save_failed())
    }
}

/// [`write_pdf_in_with`] under a fresh token nothing can guess.
pub fn write_pdf_in(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, ShellError> {
    write_pdf_in_with(dir, name, bytes, &fresh_token())
}

/// Writes `bytes` to a new file in `dir` called `token`, a dash and the
/// cleaned `name`: the size and the bytes are judged first, and the file is
/// made with `create_new`, so one that is already there (or a link, even a
/// dangling one) is never followed or written over.
pub fn write_pdf_in_with(
    dir: &Path,
    name: &str,
    bytes: &[u8],
    token: &str,
) -> Result<PathBuf, ShellError> {
    if bytes.len() as u64 > MAX_PDF_BYTES {
        return Err(too_large());
    }
    if !bytes.starts_with(MAGIC) {
        return Err(not_a_pdf());
    }
    let prefix = format!("{token}-");
    let cleaned = pdf_file_name(name);
    // `cleaned` ends in the four ASCII bytes of `.pdf`.
    let stem = &cleaned[..cleaned.len() - ".pdf".len()];
    let room = MAX_NAME_BYTES.saturating_sub(prefix.len() + ".pdf".len());
    let path = dir.join(format!("{prefix}{}.pdf", cut(stem, room)));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path).map_err(|e| {
        eprintln!("hew: a plugin's PDF could not be created: {e}");
        save_failed()
    })?;
    if let Err(e) = file.write_all(bytes).and_then(|()| file.flush()) {
        eprintln!("hew: a plugin's PDF could not be written: {e}");
        drop(file);
        let _ = std::fs::remove_file(&path);
        return Err(save_failed());
    }
    Ok(path)
}

/// Whether `name` is one `write_pdf_in` makes: a 32-digit hex token, a
/// dash, and a name ending in `.pdf`.
fn is_writers_name(name: &str) -> bool {
    let Some((token, rest)) = name.split_once('-') else {
        return false;
    };
    token.len() == 32
        && token.bytes().all(|b| b.is_ascii_hexdigit())
        && rest.to_ascii_lowercase().ends_with(".pdf")
}

/// Removes the files in `dir` this module made that are older than
/// [`MAX_PDF_AGE`] at `now`. Regular files only, judged without following
/// links; nothing outside `dir`; every error is ignored.
pub fn sweep_old_pdfs_in(dir: &Path, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !is_writers_name(name) {
            continue;
        }
        let path = dir.join(name);
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let old = meta
            .modified()
            .ok()
            .and_then(|at| now.duration_since(at).ok())
            .is_some_and(|age| age > MAX_PDF_AGE);
        if meta.file_type().is_file() && old {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// The command's work under `base`: the bytes are judged first (a refused
/// call sweeps nothing), then the folder is made, old PDFs are swept, and the
/// new file is written.
pub fn view_pdf_in(base: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, ShellError> {
    view_pdf_in_as(base, name, bytes, None)
}

/// [`view_pdf_in`] for the user `uid` (see [`pdf_dir_in_as`]).
pub fn view_pdf_in_as(
    base: &Path,
    name: &str,
    bytes: &[u8],
    uid: Option<u32>,
) -> Result<PathBuf, ShellError> {
    if bytes.len() as u64 > MAX_PDF_BYTES {
        return Err(too_large());
    }
    if !bytes.starts_with(MAGIC) {
        return Err(not_a_pdf());
    }
    let dir = pdf_dir_in_as(base, uid)?;
    let now = SystemTime::now();
    sweep_old_pdfs_in(&dir, now);
    sweep_owned_siblings(&dir, now);
    write_pdf_in(&dir, name, bytes)
}

/// Sweeps the siblings of `dir` that earlier calls made under the user's
/// name when the shared folder was another user's: folders beside `dir`
/// named like it, a dash and a 32-digit token, that this user owns. Each is
/// swept as `dir` is, and removed when that leaves it empty. `dir` itself,
/// links, files and anyone else's folders are left alone; errors are ignored.
#[cfg(unix)]
fn sweep_owned_siblings(dir: &Path, now: SystemTime) {
    use std::os::unix::fs::MetadataExt;
    let (Some(parent), Some(name)) = (dir.parent(), dir.file_name().and_then(|n| n.to_str()))
    else {
        return;
    };
    let stem = match name.rsplit_once('-') {
        Some((stem, token))
            if token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            stem
        }
        _ => name,
    };
    let Ok(mine) = std::fs::symlink_metadata(dir).map(|m| m.uid()) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(sibling) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(token) = sibling.strip_prefix(stem).and_then(|r| r.strip_prefix('-')) else {
            continue;
        };
        if path == dir || token.len() != 32 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_dir() || meta.uid() != mine {
            continue;
        }
        sweep_old_pdfs_in(&path, now);
        let _ = std::fs::remove_dir(&path);
    }
}

#[cfg(not(unix))]
fn sweep_owned_siblings(_dir: &Path, _now: SystemTime) {}

/// [`view_pdf_in`], then `open` on the file it saved. Answers `None` when it
/// opened and the saved path when no program could open it: the PDF was
/// saved, so that is not a failure to save, and the person is told where it
/// is.
pub fn view_and_open_in(
    base: &Path,
    name: &str,
    bytes: &[u8],
    open: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<Option<PathBuf>, ShellError> {
    let path = view_pdf_in(base, name, bytes)?;
    match open(&path) {
        Ok(()) => Ok(None),
        Err(e) => {
            eprintln!("hew: a plugin's PDF could not be opened: {e}");
            Ok(Some(path))
        }
    }
}

/// A header value the page percent-encoded.
fn percent_decode(text: &str) -> String {
    let raw = text.as_bytes();
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let digit = |at: usize| raw.get(at).and_then(|b| (*b as char).to_digit(16));
        match (raw[i], digit(i + 1), digit(i + 2)) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (byte, _, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Saves the raw body, a PDF named in the `x-hew-name` header, to a new
/// file of the shell's own naming in the user's temporary PDF folder, and
/// opens it in the person's viewer. Answers null when it opened. When no
/// program could open it, answers the saved path, which the host shows the
/// person and never gives the plugin.
#[tauri::command]
pub async fn plugin_view_pdf(
    window: tauri::WebviewWindow,
    request: tauri::ipc::Request<'_>,
) -> Result<Option<String>, ShellError> {
    use tauri_plugin_opener::OpenerExt;
    check_window(window.label())?;
    let name = request
        .headers()
        .get("x-hew-name")
        .and_then(|v| v.to_str().ok())
        .map(percent_decode)
        .unwrap_or_default();
    let tauri::ipc::InvokeBody::Raw(body) = request.body() else {
        return Err(save_failed());
    };
    if body.len() as u64 > MAX_PDF_BYTES {
        return Err(too_large());
    }
    let bytes = body.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let unopened = view_and_open_in(&std::env::temp_dir(), &name, &bytes, |path| {
            window
                .opener()
                .open_path(path.to_string_lossy().into_owned(), None::<&str>)
                .map_err(|e| e.to_string())
        })?;
        Ok(unopened.map(|path| path.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|_| save_failed())?
}

#[cfg(test)]
#[path = "plugin_pdf_tests.rs"]
mod tests;
