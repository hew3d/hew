//! A plugin's files on the desktop. A path the person picks for a plugin
//! stays in the shell: the page is given a pick id and the file's name,
//! and writes by id. Such a path never joins the window's approved paths,
//! so no other command can reach it.
//!
//! A plugin's write replaces the file in one rename or not at all: unlike
//! Hew's own saves it never rewrites a file in place, so a write that
//! fails leaves the original as it was.
//!
//! The page is Hew's own, but each command still checks the calling
//! window and the plugin id, and the shell holds a name to the same rules
//! as the page (`app/src/plugins/fileRules.ts`).

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use plugin_manifest::EXECUTABLE_EXTENSIONS;
use tauri::Manager;

use super::dialog_labels::DialogLabels;
use super::plugins::{
    check_id, check_window, now_ms, refusal, window_words, PluginState, ShellError,
};
use plugin_host::Words;

/// How long a pick may be written to.
pub const PICK_TTL_MS: u64 = 5 * 60 * 1000;
/// The most files one open may pick.
pub const MAX_OPEN_FILES: usize = 16;
/// The largest file an open reads, and the most it reads together.
pub const MAX_FILE_BYTES: u64 = 64 << 20;
pub const MAX_PICK_BYTES: u64 = 128 << 20;
/// The most clipboard text, either way, in bytes of UTF-8.
const MAX_CLIPBOARD_BYTES: usize = 1 << 20;
/// The most formats one panel offers.
const MAX_SAVE_FORMATS: usize = 8;
/// The longest panel title and format list name, in characters.
const MAX_TITLE_CHARS: usize = 128;
/// The longest file name Hew suggests, in bytes of UTF-8.
const MAX_NAME_BYTES: usize = 255;

/// The paths picked for saving that have not been written to yet.
#[derive(Debug, Default)]
pub struct SavePicks {
    /// By id: the window that picked, the path, and when.
    held: HashMap<String, (String, PathBuf, u64)>,
    /// Hashed with a key of this process's own into ids nothing can guess.
    keys: RandomState,
    count: u64,
}

impl SavePicks {
    /// Remembers `path`, picked in window `label`, and returns the id the
    /// page writes it by.
    pub fn record(&mut self, label: &str, path: PathBuf, now_ms: u64) -> String {
        self.held
            .retain(|_, (_, _, at)| now_ms.saturating_sub(*at) <= PICK_TTL_MS);
        self.count += 1;
        let id = format!(
            "pick-{}-{:016x}{:016x}",
            self.count,
            self.keys.hash_one((self.count, 0u8)),
            self.keys.hash_one((self.count, 1u8))
        );
        self.held
            .insert(id.clone(), (label.to_string(), path, now_ms));
        id
    }

    /// The path of pick `id`, once: only for the window that picked it,
    /// and only within [`PICK_TTL_MS`].
    pub fn take(&mut self, label: &str, id: &str, now_ms: u64) -> Option<PathBuf> {
        if self.held.get(id)?.0 != label {
            return None;
        }
        let (_, path, at) = self.held.remove(id)?;
        (now_ms.saturating_sub(at) <= PICK_TTL_MS).then_some(path)
    }
}

fn save_failed() -> ShellError {
    refusal("save_failed", "The file could not be saved.")
}

fn too_large() -> ShellError {
    refusal("files_too_large", "A file is too large.")
}

fn extension_refused() -> ShellError {
    refusal(
        "files_extension_refused",
        "That kind of file is not one of the named formats.",
    )
}

fn read_failed() -> ShellError {
    refusal("files_read_failed", "A picked file could not be read.")
}

/// `plugin_write_picked`, without the window: refused
/// `window_not_allowed` for a window that may not run plugins,
/// `files_token_invalid` for an id that is unknown, used, expired or
/// another window's, `files_extension_refused` when the pick is now a link
/// to a file the system may run, and `save_failed` (words with no path and
/// no system message) when the file cannot be written. The picks are
/// locked only to take the path, never across the write.
pub fn write_picked(
    label: &str,
    picks: &Mutex<SavePicks>,
    id: &str,
    bytes: &[u8],
    now_ms: u64,
) -> Result<(), ShellError> {
    write_picked_with(label, picks, id, bytes, now_ms, write_export)
}

/// [`write_picked`] with its write given, for the specs.
fn write_picked_with(
    label: &str,
    picks: &Mutex<SavePicks>,
    id: &str,
    bytes: &[u8],
    now_ms: u64,
    write: impl FnOnce(&Path, &[u8]) -> std::io::Result<()>,
) -> Result<(), ShellError> {
    check_window(label)?;
    let path = picks
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take(label, id, now_ms)
        .ok_or_else(|| {
            refusal(
                "files_token_invalid",
                "This save is unknown, used or too old.",
            )
        })?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(too_large());
    }
    if links_to_executable(&path) {
        return Err(extension_refused());
    }
    write(&path, bytes).map_err(|e| {
        eprintln!("hew: a plugin's file could not be written: {e}");
        save_failed()
    })
}

/// Whether `path` is a link whose target's name is one the system may run.
/// The name `path` itself has is checked where it is picked.
fn links_to_executable(path: &Path) -> bool {
    std::fs::canonicalize(path).is_ok_and(|target| {
        target
            .file_name()
            .is_some_and(|name| is_executable_name(&name.to_string_lossy()))
    })
}

/// Writes a file a plugin exports: a temp file beside it and a rename,
/// with the permissions a new file gets whatever it replaces, and a
/// failure when the temp file cannot be made.
pub fn write_export(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    write_export_with(
        path,
        |options, temp| options.open(temp),
        |file| file.write_all(bytes),
    )
}

/// [`write_export`] with its two steps given, for the specs.
pub fn write_export_with(
    path: &Path,
    open_temp: impl FnMut(&OpenOptions, &Path) -> std::io::Result<File>,
    write: impl FnOnce(&mut File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    // A link to a file is written through, as Hew's own saves are, unless
    // it leads to a file the system may run. One that points nowhere is
    // left for the write to refuse.
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if target != path
        && target
            .file_name()
            .is_some_and(|name| is_executable_name(&name.to_string_lossy()))
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the destination links to an executable file",
        ));
    }
    crate::write_atomic_with(&target, crate::WriteKind::Export, open_temp, write)
}

/// The last extension of `name`, lowercase, when it has a dot.
fn extension_of(name: &str) -> Option<String> {
    name.rsplit_once('.').map(|(_, e)| e.to_lowercase())
}

/// Whether a file called `name` is one the system may run, counting past
/// the dots and spaces Windows drops from the end.
fn is_executable_name(name: &str) -> bool {
    extension_of(name.trim_end_matches(['.', ' ']))
        .is_some_and(|e| EXECUTABLE_EXTENSIONS.contains(&e.as_str()))
}

/// Whether a format may name `extension`.
fn format_extension_ok(extension: &str) -> bool {
    (1..=8).contains(&extension.len())
        && extension
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && !EXECUTABLE_EXTENSIONS.contains(&extension)
}

/// Whether Windows opens `stem` (a name up to its first dot) as a device.
fn is_device_name(stem: &str) -> bool {
    let stem = stem.trim().to_ascii_lowercase();
    if ["con", "prn", "aux", "nul", "conin$", "conout$"].contains(&stem.as_str()) {
        return true;
    }
    let mut digit = match stem
        .strip_prefix("com")
        .or_else(|| stem.strip_prefix("lpt"))
    {
        Some(rest) => rest.chars(),
        None => return false,
    };
    matches!(
        digit.next(),
        Some('0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}')
    ) && digit.next().is_none()
}

/// What is left of a suggested file name: no folder, nothing invisible or
/// refused by a file system, no dot or space at either end, no device
/// name, at most 255 bytes with its extension kept. Never empty.
pub(super) fn sanitize_name(given: &str) -> String {
    let base = given.rsplit(['/', '\\']).next().unwrap_or_default();
    // `clean_text` drops controls and invisible and direction characters.
    let mut name: String = plugin_host::clean_text(base, 4 * MAX_NAME_BYTES)
        .chars()
        .filter(|c| !c.is_control() && !"<>:\"|?*".contains(*c))
        .collect();
    name = name
        .trim_start_matches(['.', ' '])
        .trim_end_matches(['.', ' '])
        .to_string();
    if name.is_empty() {
        return "file".to_string();
    }
    if is_device_name(name.split('.').next().unwrap_or_default()) {
        name.insert(0, '_');
    }
    if name.len() > MAX_NAME_BYTES {
        let suffix = match name.rfind('.') {
            Some(dot) if dot > 0 && name.len() - dot < MAX_NAME_BYTES / 2 => {
                name[dot..].to_string()
            }
            _ => String::new(),
        };
        let mut end = MAX_NAME_BYTES - suffix.len();
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        // The cut can end on a dot or a space, which Windows drops.
        name = format!("{}{suffix}", &name[..end])
            .trim_end_matches(['.', ' '])
            .to_string();
    }
    name
}

/// Reads the picked files: each one's name (never its folder) and bytes.
/// All or nothing, refused `files_too_many`, `files_too_large` (judged on
/// the bytes read), `files_extension_refused` (executable, or none of
/// `extensions`, which are lowercase with no dot) or `files_read_failed`
/// (words with no path and no system message).
pub fn read_picked(
    paths: &[PathBuf],
    extensions: &[String],
) -> Result<Vec<(String, Vec<u8>)>, ShellError> {
    if paths.len() > MAX_OPEN_FILES {
        return Err(refusal("files_too_many", "Too many files were picked."));
    }
    let mut names = Vec::with_capacity(paths.len());
    for path in paths {
        let name = path
            .file_name()
            .ok_or_else(read_failed)?
            .to_string_lossy()
            .into_owned();
        let fits = extension_of(&name).is_some_and(|e| extensions.contains(&e));
        if !fits || is_executable_name(&name) || links_to_executable(path) {
            return Err(extension_refused());
        }
        names.push(name);
    }
    let mut files = Vec::with_capacity(paths.len());
    let mut total = 0u64;
    for (path, name) in paths.iter().zip(names) {
        // Asked before opening: opening a pipe would wait for a writer.
        if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
            return Err(read_failed());
        }
        let mut bytes = Vec::new();
        File::open(path)
            .and_then(|f| f.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes))
            .map_err(|_| read_failed())?;
        total += bytes.len() as u64;
        if bytes.len() as u64 > MAX_FILE_BYTES || total > MAX_PICK_BYTES {
            return Err(too_large());
        }
        files.push((name, bytes));
    }
    Ok(files)
}

/// `plugin_pick_open`'s raw reply: a little-endian u32, that many bytes
/// of JSON (`{"cancelled":true}`, or `{"cancelled":false,"files":
/// [{"name":..,"len":..}]}`), then each file's bytes in order. `None` is
/// a cancelled panel.
pub fn frame_open_reply(files: Option<&[(String, Vec<u8>)]>) -> Vec<u8> {
    let head = match files {
        None => serde_json::json!({ "cancelled": true }),
        Some(files) => serde_json::json!({
            "cancelled": false,
            "files": files
                .iter()
                .map(|(name, bytes)| serde_json::json!({ "name": name, "len": bytes.len() }))
                .collect::<Vec<_>>(),
        }),
    }
    .to_string()
    .into_bytes();
    let bodies = files.unwrap_or_default();
    let mut reply =
        Vec::with_capacity(4 + head.len() + bodies.iter().map(|(_, b)| b.len()).sum::<usize>());
    // A header of at most 16 names is far below 4 GiB.
    reply.extend_from_slice(&(head.len() as u32).to_le_bytes());
    reply.extend_from_slice(&head);
    for (_, bytes) in bodies {
        reply.extend_from_slice(bytes);
    }
    reply
}

// ------------------------------------------------------------- commands

/// One format a save panel offers.
#[derive(serde::Deserialize)]
pub struct SaveFormat {
    id: String,
    label: String,
    extension: String,
}

/// One format an open panel takes.
#[derive(serde::Deserialize)]
pub struct OpenFormat {
    label: String,
    extensions: Vec<String>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavePicked {
    pick_id: String,
    format: String,
    name: String,
}

/// Which panel the page asks for. The page names a kind and never words.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelKind {
    Save,
    Open,
    OpenMany,
}

/// A panel's title: the shell's words for `kind` in `locale`, with the name
/// the store holds for plugin `id` (its id when there is no record to
/// read), cleaned.
pub(super) fn panel_title(state: &PluginState, locale: &str, kind: PanelKind, id: &str) -> String {
    let name = state
        .dir()
        .ok()
        .and_then(|dir| {
            let _store = state.store_lock();
            plugin_host::store::installed(dir, id).ok()
        })
        .map_or_else(
            || id.to_string(),
            |(_, manifest)| plugin_host::display_name(&manifest),
        );
    let key = match kind {
        PanelKind::Save => "panel.save",
        PanelKind::Open => "panel.open",
        PanelKind::OpenMany => "panel.open_many",
    };
    let title = DialogLabels::for_locale(locale).say(key, &[("name", &name)]);
    plugin_host::clean_text(&title, MAX_TITLE_CHARS)
}

/// [`panel_title`] for the panel over `window`.
fn window_title(window: &tauri::WebviewWindow, kind: PanelKind, id: &str) -> String {
    let (locale, _) = window_words(window);
    panel_title(&window.state::<PluginState>(), &locale, kind, id)
}

/// Shows the save panel for plugin `id` and records the path the person
/// confirms. `None` when canceled.
#[tauri::command]
pub async fn plugin_pick_save(
    window: tauri::WebviewWindow,
    id: String,
    kind: PanelKind,
    suggested_name: String,
    formats: Vec<SaveFormat>,
) -> Result<Option<SavePicked>, ShellError> {
    check_window(window.label())?;
    check_id(&id)?;
    if !(1..=MAX_SAVE_FORMATS).contains(&formats.len()) {
        return Err(refusal("files_format_unknown", "No format was named."));
    }
    if !formats.iter().all(|f| format_extension_ok(&f.extension)) {
        return Err(extension_refused());
    }
    let request = crate::save_panel::PanelRequest {
        title: window_title(&window, kind, &id),
        default_name: sanitize_name(&suggested_name),
        formats: formats
            .into_iter()
            .map(|f| crate::save_panel::PanelFormat {
                id: f.id,
                label: plugin_host::clean_text(&f.label, MAX_TITLE_CHARS),
                extension: f.extension,
                options: Vec::new(),
            })
            .collect(),
        initial: 0,
    };
    let panel_window = window.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        crate::save_panel::run(&panel_window, request)
    })
    .await
    .map_err(|_| save_failed())?
    // A panel that could not be shown, or a name that ends on a file the
    // person was not asked about.
    .map_err(|e| {
        eprintln!("hew: a plugin's save panel: {e}");
        save_failed()
    })?;
    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = PathBuf::from(picked.path);
    let name = path
        .file_name()
        .ok_or_else(save_failed)?
        .to_string_lossy()
        .into_owned();
    if is_executable_name(&name) || links_to_executable(&path) {
        return Err(extension_refused());
    }
    let picks = window.state::<Mutex<SavePicks>>();
    let pick_id =
        picks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .record(window.label(), path, now_ms());
    Ok(Some(SavePicked {
        pick_id,
        format: picked.format,
        name,
    }))
}

/// Writes the raw body to the pick named in the `x-hew-pick` header.
#[tauri::command]
pub async fn plugin_write_picked(
    window: tauri::WebviewWindow,
    request: tauri::ipc::Request<'_>,
) -> Result<(), ShellError> {
    check_window(window.label())?;
    let id = request
        .headers()
        .get("x-hew-pick")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| refusal("files_token_invalid", "The write names no save."))?
        .to_string();
    let tauri::ipc::InvokeBody::Raw(body) = request.body() else {
        return Err(save_failed());
    };
    if body.len() as u64 > MAX_FILE_BYTES {
        return Err(too_large());
    }
    let bytes = body.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let picks = window.state::<Mutex<SavePicks>>();
        write_picked(window.label(), &picks, &id, &bytes, now_ms())
    })
    .await
    .map_err(|_| save_failed())?
}

/// Shows the open panel for plugin `id` and reads what the person picks:
/// [`frame_open_reply`] as a raw response.
#[tauri::command]
pub async fn plugin_pick_open(
    window: tauri::WebviewWindow,
    id: String,
    kind: PanelKind,
    formats: Vec<OpenFormat>,
) -> Result<tauri::ipc::Response, ShellError> {
    use tauri_plugin_dialog::DialogExt;
    check_window(window.label())?;
    check_id(&id)?;
    let mut extensions: Vec<String> = Vec::new();
    for extension in formats.iter().flat_map(|f| &f.extensions) {
        if !format_extension_ok(extension) {
            return Err(extension_refused());
        }
        if !extensions.contains(extension) {
            extensions.push(extension.clone());
        }
    }
    if extensions.is_empty() {
        return Err(refusal("files_format_unknown", "No format was named."));
    }
    // One filter that takes every named extension, so the person need not
    // find the right one.
    let labels: Vec<&str> = formats.iter().map(|f| f.label.as_str()).collect();
    let filter = plugin_host::clean_text(&labels.join(", "), MAX_TITLE_CHARS);
    let shown: Vec<&str> = extensions.iter().map(String::as_str).collect();
    let dialog = window
        .dialog()
        .file()
        .set_parent(&window)
        .set_title(window_title(&window, kind, &id))
        .add_filter(filter, &shown);
    let reply = tauri::async_runtime::spawn_blocking(move || {
        let picked = if matches!(kind, PanelKind::OpenMany) {
            dialog.blocking_pick_files()
        } else {
            dialog.blocking_pick_file().map(|file| vec![file])
        };
        let Some(picked) = picked else {
            return Ok(frame_open_reply(None));
        };
        let paths = picked
            .into_iter()
            .map(|file| file.into_path().map_err(|_| read_failed()))
            .collect::<Result<Vec<_>, _>>()?;
        read_picked(&paths, &extensions).map(|files| frame_open_reply(Some(&files)))
    })
    .await
    .map_err(|_| read_failed())??;
    Ok(tauri::ipc::Response::new(reply))
}

fn clipboard_unavailable() -> ShellError {
    refusal("clipboard_unavailable", "The clipboard could not be used.")
}

fn clipboard_too_large() -> ShellError {
    refusal("clipboard_too_large", "The clipboard text is over 1 MiB.")
}

/// The system clipboard's text; empty when it holds none. A command of the
/// shell's own, so the webview's capabilities need no clipboard grant.
#[tauri::command]
pub async fn plugin_clipboard_read(
    window: tauri::WebviewWindow,
    id: String,
) -> Result<String, ShellError> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    check_window(window.label())?;
    check_id(&id)?;
    let text = tauri::async_runtime::spawn_blocking(move || match window.clipboard().read_text() {
        Ok(text) => Ok(text),
        // The clipboard library's words for a clipboard with no text.
        Err(e) if e.to_string().contains("requested format") => Ok(String::new()),
        Err(_) => Err(clipboard_unavailable()),
    })
    .await
    .map_err(|_| clipboard_unavailable())??;
    if text.len() > MAX_CLIPBOARD_BYTES {
        return Err(clipboard_too_large());
    }
    Ok(text)
}

/// Replaces the system clipboard's text.
#[tauri::command]
pub async fn plugin_clipboard_write(
    window: tauri::WebviewWindow,
    id: String,
    text: String,
) -> Result<(), ShellError> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    check_window(window.label())?;
    check_id(&id)?;
    if text.len() > MAX_CLIPBOARD_BYTES {
        return Err(clipboard_too_large());
    }
    tauri::async_runtime::spawn_blocking(move || {
        window
            .clipboard()
            .write_text(text)
            .map_err(|_| clipboard_unavailable())
    })
    .await
    .map_err(|_| clipboard_unavailable())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Error, ErrorKind, Write};

    const NOW: u64 = 1_000_000;

    /// A folder of the test's own, removed when dropped.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!(
                "hew-plugin-files-{name}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir(&dir).unwrap();
            Dir(dir)
        }

        fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        }

        /// A file of `len` zero bytes, without writing them.
        fn sized(&self, name: &str, len: u64) -> PathBuf {
            let path = self.0.join(name);
            File::create(&path).unwrap().set_len(len).unwrap();
            path
        }

        fn entries(&self) -> usize {
            std::fs::read_dir(&self.0).unwrap().count()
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

    /// That a refusal is `name`, and tells the plugin nothing of the disk.
    fn assert_refused<T: std::fmt::Debug>(result: Result<T, ShellError>, name: &str) {
        let error = result.expect_err(name);
        assert!(
            error.starts_with(&format!("{name}: ")),
            "expected {name}, got {error}"
        );
        for leak in ["hew-plugin-files", "os error", "denied", "No such file"] {
            assert!(!error.contains(leak), "{name} tells of {leak}: {error}");
        }
    }

    #[test]
    fn a_pick_is_taken_once_by_the_window_that_made_it() {
        let mut picks = SavePicks::default();
        let first = picks.record("main", PathBuf::from("/picked/secret/a.csv"), NOW);
        let second = picks.record("main", PathBuf::from("/picked/secret/b.csv"), NOW);
        assert_ne!(first, second);
        for id in [&first, &second] {
            assert!(!id.is_empty());
            assert!(!id.contains("secret") && !id.contains("csv"), "{id}");
            // It travels in a header.
            assert!(id.bytes().all(|b| b.is_ascii_graphic()), "{id}");
        }
        assert_eq!(picks.take("main-2", &first, NOW), None);
        assert_eq!(picks.take("main", "forged", NOW), None);
        assert_eq!(
            picks.take("main", &first, NOW),
            Some(PathBuf::from("/picked/secret/a.csv"))
        );
        assert_eq!(picks.take("main", &first, NOW), None);
        assert!(picks.take("main", &second, NOW).is_some());
    }

    #[test]
    fn a_pick_lasts_five_minutes() {
        assert_eq!(PICK_TTL_MS, 300_000);
        let mut picks = SavePicks::default();
        let early = picks.record("main", PathBuf::from("/picked/a.csv"), NOW);
        let late = picks.record("main", PathBuf::from("/picked/b.csv"), NOW);
        assert!(picks.take("main", &early, NOW + PICK_TTL_MS - 1).is_some());
        assert_eq!(picks.take("main", &late, NOW + PICK_TTL_MS + 1), None);
    }

    #[test]
    fn a_pick_is_written_once_and_a_forged_id_writes_nothing() {
        let dir = Dir::new("once");
        let path = dir.0.join("parts.csv");
        let picks = Mutex::new(SavePicks::default());
        let id = picks.lock().unwrap().record("main", path.clone(), NOW);
        assert_refused(
            write_picked("main", &picks, "forged", b"x", NOW),
            "files_token_invalid",
        );
        // A path is not an id.
        assert_refused(
            write_picked("main", &picks, path.to_str().unwrap(), b"x", NOW),
            "files_token_invalid",
        );
        assert_refused(
            write_picked("main-2", &picks, &id, b"x", NOW),
            "files_token_invalid",
        );
        assert_eq!(dir.entries(), 0);
        write_picked("main", &picks, &id, b"a,b", NOW).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"a,b");
        assert_refused(
            write_picked("main", &picks, &id, b"again", NOW),
            "files_token_invalid",
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"a,b");
        assert_eq!(dir.entries(), 1);
    }

    #[test]
    fn only_a_window_that_runs_plugins_may_write() {
        let dir = Dir::new("window");
        let path = dir.file("parts.csv", b"original");
        let picks = Mutex::new(SavePicks::default());
        let id = picks.lock().unwrap().record("library", path.clone(), NOW);
        assert_refused(
            write_picked("library", &picks, &id, b"x", NOW),
            "window_not_allowed",
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
    }

    #[test]
    fn writing_over_a_read_only_file_fails_and_keeps_it() {
        let dir = Dir::new("read-only-file");
        let path = dir.file("parts.csv", b"original");
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions.clone()).unwrap();
        let picks = Mutex::new(SavePicks::default());
        let id = picks.lock().unwrap().record("main", path.clone(), NOW);
        assert_refused(
            write_picked("main", &picks, &id, b"new", NOW),
            "save_failed",
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        assert_eq!(dir.entries(), 1);
        // Windows will not remove a read-only file.
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(&path, permissions).unwrap();
    }

    /// Hew's own save rewrites such a file in place. A plugin's write does
    /// not: it fails, and the file is byte for byte what it was.
    #[cfg(unix)]
    #[test]
    fn overwriting_in_a_read_only_folder_fails_and_keeps_the_original() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Dir::new("read-only-dir");
        let path = dir.file("parts.csv", b"a longer original file");
        std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o555)).unwrap();
        // Folder modes do not bind a privileged user; the injected errors
        // below still hold the rule for one.
        if File::create(dir.0.join("probe")).is_ok() {
            return;
        }
        let picks = Mutex::new(SavePicks::default());
        let id = picks.lock().unwrap().record("main", path.clone(), NOW);
        assert_refused(
            write_picked("main", &picks, &id, b"new", NOW),
            "save_failed",
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"a longer original file");
        assert_eq!(dir.entries(), 1);
    }

    #[test]
    fn no_failure_to_make_the_temp_file_rewrites_in_place() {
        let dir = Dir::new("temp-errors");
        let path = dir.file("parts.csv", b"original");
        for kind in [
            ErrorKind::PermissionDenied,
            ErrorKind::ReadOnlyFilesystem,
            ErrorKind::StorageFull,
            ErrorKind::Other,
        ] {
            let failed = write_export_with(
                &path,
                |_, _| Err(Error::from(kind)),
                |file| file.write_all(b"new"),
            )
            .expect_err("no temp file, no write");
            assert_eq!(failed.kind(), kind);
            assert_eq!(std::fs::read(&path).unwrap(), b"original");
        }
        assert_eq!(dir.entries(), 1);
    }

    #[test]
    fn a_write_that_fails_part_way_keeps_the_original_and_leaves_no_temp_file() {
        let dir = Dir::new("partial");
        let path = dir.file("parts.csv", b"original");
        let failed = write_export_with(
            &path,
            |options, temp| options.open(temp),
            |file| {
                file.write_all(b"part")?;
                Err(Error::other("injected"))
            },
        );
        assert!(failed.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        assert_eq!(dir.entries(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn an_export_gets_the_permissions_an_export_gets() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Dir::new("modes");
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        // A new file: what any new file gets under this umask.
        let plain = dir.file("plain", b"");
        let new = dir.0.join("new.csv");
        write_export(&new, b"a").unwrap();
        assert_eq!(mode(&new), mode(&plain));
        // A replaced file gets the same, never its own: over an executable
        // that leaves no execute bit.
        for given in [0o755, 0o640] {
            let old = dir.file("old.csv", b"original");
            std::fs::set_permissions(&old, std::fs::Permissions::from_mode(given)).unwrap();
            write_export(&old, b"b").unwrap();
            assert_eq!(std::fs::read(&old).unwrap(), b"b");
            assert_eq!(mode(&old), mode(&plain), "over {given:o}");
            assert_eq!(mode(&old) & 0o111, 0, "over {given:o}");
        }
        assert_eq!(dir.entries(), 3);
    }

    #[cfg(unix)]
    #[test]
    fn a_write_through_a_link_to_an_executable_is_refused() {
        let dir = Dir::new("link");
        let script = dir.file("run.sh", b"#!/bin/sh\n");
        let link = dir.0.join("parts.csv");
        std::os::unix::fs::symlink(&script, &link).unwrap();
        let picks = Mutex::new(SavePicks::default());
        let id = picks.lock().unwrap().record("main", link.clone(), NOW);
        assert_refused(
            write_picked("main", &picks, &id, b"echo gotcha", NOW),
            "files_extension_refused",
        );
        assert!(write_export(&link, b"echo gotcha").is_err());
        assert_eq!(std::fs::read(&script).unwrap(), b"#!/bin/sh\n");
        // Read through the same link: refused too.
        assert_refused(
            read_picked(&[link], &extensions(&["csv"])),
            "files_extension_refused",
        );
        // A link to a file of a format is written through.
        let data = dir.file("data.csv", b"old");
        let to_data = dir.0.join("alias.csv");
        std::os::unix::fs::symlink(&data, &to_data).unwrap();
        write_export(&to_data, b"new").unwrap();
        assert_eq!(std::fs::read(&data).unwrap(), b"new");
    }

    /// The write happens with the picks free: another window can record a
    /// pick while a write is on the disk.
    #[test]
    fn a_write_does_not_hold_the_picks() {
        let dir = Dir::new("unlocked");
        let picks = Mutex::new(SavePicks::default());
        let id = picks
            .lock()
            .unwrap()
            .record("main", dir.0.join("a.csv"), NOW);
        let mut free = false;
        write_picked_with("main", &picks, &id, b"a,b", NOW, |path, bytes| {
            free = picks.try_lock().is_ok();
            write_export(path, bytes)
        })
        .unwrap();
        assert!(free);
        assert_eq!(std::fs::read(dir.0.join("a.csv")).unwrap(), b"a,b");
    }

    #[test]
    fn a_long_name_cut_ends_on_no_dot_or_space() {
        for given in [
            format!("{} {}", "a".repeat(254), "b".repeat(10)),
            format!("{}.{}", "a".repeat(254), "b".repeat(200)),
            format!("{}. {}", "a".repeat(253), "b".repeat(200)),
        ] {
            let name = sanitize_name(&given);
            assert!(name.len() <= MAX_NAME_BYTES, "{given:?}");
            assert!(!name.ends_with(['.', ' ']), "{given:?} -> {name:?}");
            assert!(!name.is_empty());
        }
        let kept = sanitize_name(&format!("{}.csv", "d".repeat(300)));
        assert!(kept.ends_with(".csv") && kept.len() == MAX_NAME_BYTES);
    }

    fn extensions(list: &[&str]) -> Vec<String> {
        list.iter().map(|e| e.to_string()).collect()
    }

    #[test]
    fn picked_files_are_read_with_their_names_and_no_folder() {
        let dir = Dir::new("read");
        let paths = vec![dir.file("a.CSV", b"one"), dir.file("b.txt", b"")];
        assert_eq!(
            read_picked(&paths, &extensions(&["csv", "txt"])).unwrap(),
            vec![
                ("a.CSV".to_string(), b"one".to_vec()),
                ("b.txt".to_string(), Vec::new())
            ]
        );
    }

    #[test]
    fn at_most_sixteen_files_are_read() {
        let dir = Dir::new("many");
        let paths: Vec<PathBuf> = (0..=MAX_OPEN_FILES)
            .map(|i| dir.file(&format!("{i}.csv"), b"a"))
            .collect();
        let csv = extensions(&["csv"]);
        assert_eq!(
            read_picked(&paths[..MAX_OPEN_FILES], &csv).unwrap().len(),
            16
        );
        assert_refused(read_picked(&paths, &csv), "files_too_many");
    }

    #[test]
    fn a_file_and_a_pick_have_a_largest_size() {
        let dir = Dir::new("large");
        let csv = extensions(&["csv"]);
        let full = [
            dir.sized("a.csv", MAX_FILE_BYTES),
            dir.sized("b.csv", MAX_FILE_BYTES),
        ];
        assert_eq!(read_picked(&full, &csv).unwrap().len(), 2);
        let over = [dir.sized("over.csv", MAX_FILE_BYTES + 1)];
        assert_refused(read_picked(&over, &csv), "files_too_large");
        let one_more = [full[0].clone(), full[1].clone(), dir.file("c.csv", b"a")];
        assert_refused(read_picked(&one_more, &csv), "files_too_large");
    }

    #[test]
    fn a_file_of_another_kind_refuses_the_whole_pick() {
        let dir = Dir::new("kinds");
        let good = dir.file("a.csv", b"a");
        for name in ["b.pdf", "csv", "b.csv.exe", "run.sh", "b.csvx"] {
            let paths = [good.clone(), dir.file(name, b"b")];
            // Even a list that names an executable extension takes none.
            let listed = extensions(&["csv", "sh", "exe"]);
            let refused_by = if name == "run.sh" || name == "b.csv.exe" {
                listed
            } else {
                extensions(&["csv"])
            };
            assert_refused(read_picked(&paths, &refused_by), "files_extension_refused");
        }
    }

    #[test]
    fn a_file_that_cannot_be_read_says_no_more_than_that() {
        let dir = Dir::new("unreadable");
        let paths = [dir.0.join("gone.csv")];
        assert_refused(
            read_picked(&paths, &extensions(&["csv"])),
            "files_read_failed",
        );
    }

    #[test]
    fn the_open_reply_frames_names_and_bytes() {
        let split = |reply: Vec<u8>| -> (serde_json::Value, Vec<u8>) {
            let len = u32::from_le_bytes(reply[..4].try_into().unwrap()) as usize;
            (
                serde_json::from_slice(&reply[4..4 + len]).unwrap(),
                reply[4 + len..].to_vec(),
            )
        };
        let (head, body) = split(frame_open_reply(None));
        assert_eq!(head, serde_json::json!({ "cancelled": true }));
        assert!(body.is_empty());
        let files = [
            ("ü.csv".to_string(), b"one".to_vec()),
            ("b.csv".to_string(), Vec::new()),
            ("c.csv".to_string(), vec![0, 255]),
        ];
        let (head, body) = split(frame_open_reply(Some(&files)));
        assert_eq!(
            head,
            serde_json::json!({ "cancelled": false, "files": [
                { "name": "ü.csv", "len": 3 },
                { "name": "b.csv", "len": 0 },
                { "name": "c.csv", "len": 2 },
            ] })
        );
        assert_eq!(body, [b'o', b'n', b'e', 0, 255]);
    }

    /// A path picked for a plugin joins no approved set, so `read_file`
    /// and `write_file_bytes` can never be pointed at it.
    #[test]
    fn nothing_here_approves_a_path() {
        let source = include_str!("plugin_files.rs");
        let code = source.split("#[cfg(test)]").next().unwrap();
        assert!(!code.contains("approve_file"));
        assert!(!code.contains("ApprovedPaths"));
        assert!(!code.contains("pick_open_path"));
    }
}
