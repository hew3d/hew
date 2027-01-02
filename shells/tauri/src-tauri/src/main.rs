// Prevents an additional console window on Windows in release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// Outside the determinism-critical kernel scope (kernel / inference /
// tessellate / mesh-heal). The workspace `clippy.toml` bans HashMap/HashSet for
// kernel determinism, but it also applies to this desktop shell, where the only
// hit is HashMap inside `tauri::generate_context!()`'s macro-generated code —
// not kernel output, and not ours to change. Suppress the ban for this crate
// exactly as wasm-api / dae-import / gltf-import do. (Previously latent: the
// Tauri-shell clippy result was cache-masked until touched main.rs.)
#![allow(clippy::disallowed_types)]

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use menu_labels::MenuLabels;
use tauri::{
    menu::{
        CheckMenuItem, CheckMenuItemBuilder, MenuBuilder, MenuItem, MenuItemBuilder, MenuItemKind,
        PredefinedMenuItem, SubmenuBuilder,
    },
    Emitter, Manager,
};

// System font enumeration + reading for the 3D Text font picker — see
// fonts.rs's top-of-file doc comment for the security model
// (`read_font_file` takes an opaque token, never a path).
mod fly_cursor;
mod fonts;
// How this copy was installed, and so how it updates. Only the updater reads
// it; a build without it (no `updater` feature, or a preview build, see
// build.rs) leaves it unused, which the module itself allows for.
mod install_channel;
mod menu_labels;
// The Preview wall in the native menu: a production build prunes every
// Preview feature's item (preview-features.json) before attaching it.
mod preview_menu;
// The plugin commands: the install store, the menus, the files, the index and
// the developer-folder watcher.
mod plugins;
/// Tells a window a plugin package was handed to the shell
/// (plugins/package_notice.rs).
const PACKAGE_OPENED_EVENT: &str = "plugin-package-opened";
mod version;
/// Shared with `hew-cli`, which replaces the user's files the same way.
#[cfg(target_os = "linux")]
#[path = "../../../../crates/hew-cli/src/xattrs.rs"]
mod xattrs;

// The desktop half of `--live` (docs/agents/HEW_API.md §11.2): the local socket
// transport, the discovery file, and the token gate. See live.rs's
// top-of-file doc comment for the full contract with
// crates/wasm-api/src/live.rs (the webview-side dispatch half).
mod live;
mod live_router;
mod live_wait;

// "Open on Phone" QR handoff (docs/design/shop-mode.md §4, workers/
// share-relay/README.md): the desktop encrypts the document and uploads it
// to a Cloudflare Worker dead-drop; this module only renders the resulting
// URL as an SVG QR code (the encryption and upload happen entirely in the
// webview — see qr.rs's own doc comment).
mod print;
mod qr;
// The native save panel with the format list (and its options) in it.
mod save_panel;
mod settings_resize;
// Cut, Copy, Paste and Select All in native macOS panels.
#[cfg(target_os = "macos")]
mod panel_edit_menu;
// The "Open on Phone" relay client + the server setting it is bound to
// (Settings ▸ Server) — see its module doc for why the requests
// live in Rust rather than behind an HTTP plugin scope.
mod follow;
mod relay_client;
mod remote_fetch;
mod report_client;
// 3D mouse input, forwarded to the webview. No reader for macOS yet.
#[cfg(not(target_os = "macos"))]
mod spacemouse;

// The in-app updater and its update window: see the module doc in
// updater.rs (the IPC contract lives there). `update_state` is the pure part
// (update.json, the launch decision, the window's payload shapes) and builds
// everywhere, because the "automatic updates" preference is read by Settings.
mod update_state;
#[cfg(hew_updater)]
mod updater;

/// Manually trigger an update check — the entry point for the in-app menu
/// bar's "Check for Updates" item (Windows/Linux, where the webview drives the
/// menu). macOS routes its native menu item through `on_menu_event` instead. A
/// no-op when the updater was compiled out.
#[tauri::command]
async fn check_for_updates(app: tauri::AppHandle) {
    #[cfg(hew_updater)]
    updater::run_check(app, true).await;
    #[cfg(not(hew_updater))]
    let _ = app;
}

/// Whether this build carries the update check. The in-app menu bar shows the
/// "Check for Updates" item only when true. Every channel of a default
/// production build has it (package-manager copies are told the command to
/// run), so it is false only for a `--no-default-features` build, which no
/// shipped package uses, and for a preview build (`HEW_PREVIEW=1`), which
/// never updates itself (build.rs).
#[tauri::command]
fn updater_available() -> bool {
    cfg!(hew_updater)
}

// ---------------------------------------------------------------------------
// Recent files — stored as JSON in the app config dir.
// Max 10 entries, most-recent first, deduped by path.
// ---------------------------------------------------------------------------

const RECENTS_MAX: usize = 10;

/// Load the recent-files list from the JSON store file.
fn load_recents(app: &tauri::AppHandle) -> Vec<String> {
    let Some(config_dir) = app.path().app_config_dir().ok() else {
        return Vec::new();
    };
    let path = config_dir.join("recents.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<String>>(&text).unwrap_or_default()
}

/// Persist the recent-files list to the JSON store file.
fn save_recents(app: &tauri::AppHandle, recents: &[String]) {
    let Some(config_dir) = app.path().app_config_dir().ok() else {
        return;
    };
    let _ = std::fs::create_dir_all(&config_dir);
    let path = config_dir.join("recents.json");
    if let Ok(text) = serde_json::to_string(recents) {
        let _ = std::fs::write(&path, text);
    }
}

/// Extract the filename (basename) from an absolute path.
fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Attach the per-platform menu accelerator: macOS keeps its long-standing
/// Cmd-combo scheme; every other platform advertises the
/// SketchUp-for-Windows scheme so the native menu, the tool rail, and
/// the TS keydown handler all show the same keys for the same tools.
/// `None` = no accelerator on that platform.
fn accel(
    builder: tauri::menu::MenuItemBuilder,
    mac: Option<&str>,
    win: Option<&str>,
) -> tauri::menu::MenuItemBuilder {
    match if cfg!(target_os = "macos") { mac } else { win } {
        Some(a) => builder.accelerator(a),
        None => builder,
    }
}

/// Build a checkable menu item (per-platform accelerator like `accel`) and
/// register its handle in `checks` so `sync_menu_state` can reach it later.
/// Used for every stateful item: the active tool radio group, View toggles,
/// and the Window pane toggles.
fn check_item(
    handle: &tauri::AppHandle,
    checks: &mut HashMap<String, CheckMenuItem<tauri::Wry>>,
    id: &str,
    label: &str,
    mac: Option<&str>,
    win: Option<&str>,
) -> tauri::Result<CheckMenuItem<tauri::Wry>> {
    let builder = CheckMenuItemBuilder::with_id(id, label).checked(false);
    let builder = match if cfg!(target_os = "macos") { mac } else { win } {
        Some(a) => builder.accelerator(a),
        None => builder,
    };
    let item = builder.build(handle)?;
    checks.insert(id.to_string(), item.clone());
    Ok(item)
}

/// An Edit-menu clipboard item: on macOS an UNGATED item carrying its
/// standard key equivalent (a disabled item has no key equivalent, and the
/// key must reach a focused text field's own editing command — see the
/// Edit menu comment where these are built); elsewhere a gated,
/// accelerator-free item exactly like `gated_item`.
fn edit_item(
    handle: &tauri::AppHandle,
    items: &mut HashMap<String, MenuItem<tauri::Wry>>,
    id: &str,
    label: &str,
    mac_accel: &str,
) -> tauri::Result<MenuItem<tauri::Wry>> {
    if cfg!(target_os = "macos") {
        MenuItemBuilder::with_id(id, label)
            .accelerator(mac_accel)
            .build(handle)
    } else {
        gated_item(handle, items, id, label, None, None)
    }
}

/// Build a plain menu item and register its handle in `items` so
/// `sync_menu_state` can enable/disable it (selection-dependent Edit
/// commands: Group, Explode, …).
fn gated_item(
    handle: &tauri::AppHandle,
    items: &mut HashMap<String, MenuItem<tauri::Wry>>,
    id: &str,
    label: &str,
    mac: Option<&str>,
    win: Option<&str>,
) -> tauri::Result<MenuItem<tauri::Wry>> {
    let builder = accel(MenuItemBuilder::with_id(id, label), mac, win);
    let item = builder.build(handle)?;
    items.insert(id.to_string(), item.clone());
    Ok(item)
}

// ---------------------------------------------------------------------------
// Managed state
// ---------------------------------------------------------------------------

/// Holds the mutable recents list + a handle to the "Open Recent" submenu so
/// commands can rebuild it without recreating the whole menu bar.
struct RecentState {
    paths: Vec<String>,
    submenu: tauri::menu::Submenu<tauri::Wry>,
}

/// Paths to open on app startup, in arrival order (cold-start file
/// association, the first launch's argv file, and every second launch that
/// lands before `setup` finishes). Only populated while no webview has
/// signaled readiness (`frontend_ready`) or `setup` is still running — once
/// it is done, opens are delivered live via `menu-open-path` instead, so a
/// consumed-once buffer can never go stale and leak into a later File ▸ New
/// window's mount-time poll. The first window's poll takes the front path;
/// the rest are opened in new windows right after (see `take_pending_open`).
struct PendingOpen(Vec<String>);

/// Labels of webviews that have registered their `menu-open-path` listener
/// (via the `frontend_ready` command). Gates live delivery vs. buffering for
/// file-association opens; labels are removed when their window is destroyed.
struct ReadyWindows(HashSet<String>);

/// The most recently focused document (non-settings) window. Menu events and
/// warm file-association opens are delivered here when the OS reports no
/// focused webview (all windows minimized, Settings focused, menu used while
/// the app is inactive) — never broadcast: a broadcast reaches every document
/// window and runs destructive actions (Undo, Delete, Open) in all of them.
struct ActiveWindow(Option<String>);

/// Snapshot slots assigned to not-yet-mounted recovery windows: `new_window`
/// with a `recover_slot` records `new label → slot` here, and the new
/// webview claims it at mount via `take_pending_recovery`.
struct PendingRecovery(HashMap<String, String>);

/// Which snapshot slot each window label holds: the one this run's page in
/// that window wrote or adopted. A window changes no other slot, and a slot
/// nobody holds is crash work the user has not decided about, whether it was
/// declined for now (Escape on the recovery dialog), would not load, or was
/// never offered (a launch that opened a file). So "the offer returns next
/// launch" stays true however the user goes on working.
#[derive(Default)]
struct OwnedSlots(HashMap<String, String>);

impl OwnedSlots {
    fn holds(&self, slot: &str) -> bool {
        self.0.values().any(|held| held == slot)
    }

    fn held_by_another(&self, slot: &str, label: &str) -> bool {
        self.0
            .iter()
            .any(|(other, held)| other != label && held == slot)
    }

    /// Forget what `label` holds, leaving the files: its page is new, or its
    /// window is gone.
    fn release(&mut self, label: &str) {
        self.0.remove(label);
    }
}

/// The slot window `label` writes its snapshot to. The first time, that is
/// the first of `label`, `label-deferred`, `label-deferred-2`, … which no
/// window holds and which has no snapshot in it.
fn writing_slot(config_dir: &Path, owned: &mut OwnedSlots, label: &str) -> String {
    if let Some(slot) = owned.0.get(label) {
        return slot.clone();
    }
    let side_slots = std::iter::once(format!("{label}-deferred"))
        .chain((2u32..).map(|n| format!("{label}-deferred-{n}")));
    let slot = std::iter::once(label.to_string())
        .chain(side_slots)
        .find(|slot| !owned.holds(slot) && !slot_paths(config_dir, slot).0.exists())
        .expect("the side-slot names do not run out");
    // A sidecar or source without its snapshot is debris of a torn write,
    // and must not attach itself to this window's document.
    remove_slot(config_dir, &slot);
    owned.0.insert(label.to_string(), slot.clone());
    slot
}

/// Remove the snapshot window `label` holds, if it holds one.
fn clear_owned(config_dir: &Path, owned: &mut OwnedSlots, label: &str) {
    if let Some(slot) = owned.0.remove(label) {
        remove_slot(config_dir, &slot);
    }
}

fn remove_slot(config_dir: &Path, slot: &str) {
    let (hew, json) = slot_paths(config_dir, slot);
    let _ = std::fs::remove_file(slot_source_path(&hew));
    let _ = std::fs::remove_file(hew);
    let _ = std::fs::remove_file(json);
}

/// Filesystem paths the user has approved through a real interaction — a
/// native dialog pick, a file-association open, a drag-drop, or the persisted
/// recents list (approved in a past session). The `read_file` / `write_file`
/// / `list_dir` commands refuse everything else, so a compromised webview
/// cannot use them as arbitrary file I/O: every reachable path traces back to
/// an explicit user gesture.
///
/// `read_dirs` approves a directory for listing and for reading its files
/// (and one subdirectory level below it). Only a native dialog pick of a
/// COLLADA file grants this scope: its external texture scan needs siblings
/// such as `textures/wood.png`. The renderer cannot request this authority
/// for other formats.
#[derive(Default)]
struct ApprovedPaths {
    read_files: HashSet<PathBuf>,
    write_files: HashSet<PathBuf>,
    read_dirs: HashSet<PathBuf>,
}

/// Throttle + maximize bookkeeping for window-state persistence.
struct WindowStateCache {
    /// The most recent non-maximized geometry seen this session — what a
    /// quit-while-maximized should persist alongside `maximized: true`.
    last_normal: Option<WindowState>,
    /// When the state file was last written (Moved/Resized fire dozens of
    /// times per drag; unforced writes are throttled).
    last_write: Option<Instant>,
}

/// Handles to the stateful native menu items, so the webview can reflect its
/// state (active tool, Axes/Guides, open panes, selection-gated commands)
/// into the menu bar via `sync_menu_state`.
struct MenuHandles {
    checks: HashMap<String, CheckMenuItem<tauri::Wry>>,
    items: HashMap<String, MenuItem<tauri::Wry>>,
    /// The macOS app-menu items Tauri supplies (About, Hide, Quit, …),
    /// keyed `predefined:<name>`: they carry no id of their own, so
    /// `set_menu_locale` relabels them through these handles.
    predefined: Vec<(String, PredefinedMenuItem<tauri::Wry>)>,
}

/// In-memory desktop clipboard for Copy/Cut/Paste/Paste In Place (Lane D,
/// v1.1-cycle.md): raw `.hew` item bytes from `Scene::extract_item`, shared
/// across every open document window in this process so a copy in one
/// window pastes in another. Plain app state — never touches the OS
/// clipboard, cleared on quit. `None` until the first copy.
struct ClipboardState(Mutex<Option<Vec<u8>>>);

/// Store the request body as the shared desktop clipboard (Copy/Cut). The
/// bytes ride the raw IPC body, like `write_file_bytes`: a JSON byte array
/// costs about four bytes of IPC per byte and stalls the webview on a large
/// selection.
#[tauri::command]
fn clipboard_set(app: tauri::AppHandle, request: tauri::ipc::Request<'_>) -> Result<(), String> {
    let bytes = match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) => bytes.clone(),
        tauri::ipc::InvokeBody::Json(_) => {
            return Err("clipboard_set expects a raw byte body".to_owned());
        }
    };
    let state = app.state::<ClipboardState>();
    let mut guard = state.0.lock().map_err(|e| e.to_string())?;
    *guard = Some(bytes);
    Ok(())
}

/// Read the shared desktop clipboard (Paste/Paste In Place) as a raw IPC
/// response. An empty response means nothing has been copied yet in this
/// process (a real copy is never empty: `.hew` item bytes start with a
/// header).
#[tauri::command]
fn clipboard_get(app: tauri::AppHandle) -> Result<tauri::ipc::Response, String> {
    let state = app.state::<ClipboardState>();
    let guard = state.0.lock().map_err(|e| e.to_string())?;
    Ok(tauri::ipc::Response::new(guard.clone().unwrap_or_default()))
}

/// Monotonic counter for extra document windows ("main-2", "main-3", …).
struct WindowCounter(u32);

/// Path queued by `open_in_new_window` for a not-yet-mounted document
/// window: `new label -> path`. Claimed once, at mount, via
/// `take_pending_window_open` — the same one-shot shape as
/// [`PendingRecovery`], just for a plain open instead of a recovery slot.
struct PendingWindowOpen(HashMap<String, PendingWindowOpenEntry>);

/// Which window asked for each `open_in_new_window` window: `new label ->
/// opener label`. Unlike [`PendingWindowOpen`] the entry survives the new
/// window's mount, so a refused open can hand its error back to the window
/// that asked (`window_open_refused`). Entries drop with their window.
struct WindowOpeners(HashMap<String, String>);

/// What the shell does with the bookkeeping when a new window reports its
/// open was refused: forget the window's opener entry and path claim, and
/// say which window should show the error — `Some(opener)` when that opener
/// is still alive, `None` when it is gone (the new window then stays and
/// shows the error itself, but it still holds no file, so its claim goes
/// too: a later open of the same path must not focus this blank window).
/// A window with no opener entry is left as it is.
fn settle_refused_open(
    openers: &mut HashMap<String, String>,
    paths: &mut HashMap<String, String>,
    label: &str,
    opener_alive: impl Fn(&str) -> bool,
) -> Option<String> {
    let opener = openers.remove(label)?;
    paths.remove(label);
    opener_alive(&opener).then_some(opener)
}

/// Which `.hew` file each document window currently has open (label →
/// canonical path), reported by the webview through `set_document_path`
/// whenever its document session changes (open, Save As, New, Close). Read
/// by every open entry point so opening a path that is ALREADY open in some
/// window focuses that window instead of minting a second one — two windows
/// editing one file would be confusing at best and, at worst, two writers
/// that don't know about each other. Entries drop with their window.
struct DocumentPaths(HashMap<String, String>);

/// A comparable form of `path`: the filesystem's canonical path when it
/// resolves (symlinks, `..`, case-insensitive volumes), else the raw string
/// — good enough to keep two windows apart on a path that no longer exists.
fn canonical_document_path(path: &str) -> String {
    std::fs::canonicalize(path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_string())
}

/// The label of the document window that has `path` open — or is ABOUT to:
/// a window minted by `open_in_new_window` whose queued path is still in
/// `PendingWindowOpen` (created, not yet mounted) counts too, so a second
/// open of the same file racing the first one's load focuses the window
/// already on its way instead of minting another. `as_copy` entries are a
/// fresh untitled document and never claim the file.
fn window_label_for_path<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    path: &str,
) -> Option<String> {
    let wanted = canonical_document_path(path);
    {
        let state = app.state::<Mutex<DocumentPaths>>();
        let guard = state.lock().ok()?;
        if let Some((label, _)) = guard
            .0
            .iter()
            .find(|(label, p)| **p == wanted && app.get_webview_window(label).is_some())
        {
            return Some(label.clone());
        }
    }
    let state = app.state::<Mutex<PendingWindowOpen>>();
    let guard = state.lock().ok()?;
    guard
        .0
        .iter()
        .find(|(label, entry)| {
            !entry.as_copy
                && canonical_document_path(&entry.path) == wanted
                && app.get_webview_window(label).is_some()
        })
        .map(|(label, _)| label.clone())
}

/// Every document window's open `.hew` path (label → path), for the live
/// API's document list.
fn document_paths_snapshot(app: &tauri::AppHandle) -> HashMap<String, String> {
    app.state::<Mutex<DocumentPaths>>()
        .lock()
        .map(|g| g.0.clone())
        .unwrap_or_default()
}

/// Record that window `label` holds `path` (see [`DocumentPaths`]) — the
/// shell-side twin of `set_document_path`, for a window the live API opens.
fn claim_document_path(app: &tauri::AppHandle, label: &str, path: &str) {
    if let Ok(mut guard) = app.state::<Mutex<DocumentPaths>>().lock() {
        guard
            .0
            .insert(label.to_string(), canonical_document_path(path));
    }
}

/// Report whether this window's document has unsaved changes — the one
/// piece of document state the shell cannot see for itself, and the live
/// API's `hew.meta.documents` `dirty` field. The webview pushes it on every
/// change (App.tsx).
#[tauri::command]
fn set_document_dirty(app: tauri::AppHandle, window: tauri::WebviewWindow, dirty: bool) {
    if let Ok(mut docs) = app.state::<live::LiveApi>().docs.lock() {
        docs.set_dirty(window.label(), dirty);
    }
}

/// Report this window's document's persistent id (`document_id`,
/// HEW_FILE_FORMAT.md §2), or `None` when it has none — the live API's
/// `hew.meta.documents` `document_id` field. The webview pushes it after
/// every open and save, beside `set_document_path`.
#[tauri::command]
fn set_document_id(app: tauri::AppHandle, window: tauri::WebviewWindow, id: Option<String>) {
    if let Ok(mut docs) = app.state::<live::LiveApi>().docs.lock() {
        docs.set_document_id(window.label(), id);
    }
}

/// Record (or clear, with `None`) the `.hew` path this window has open —
/// see [`DocumentPaths`].
#[tauri::command]
fn set_document_path(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    path: Option<String>,
) -> Result<(), String> {
    let state = app.state::<Mutex<DocumentPaths>>();
    let mut guard = state.lock().map_err(|e| e.to_string())?;
    match path {
        Some(p) => {
            guard
                .0
                .insert(window.label().to_string(), canonical_document_path(&p));
        }
        None => {
            guard.0.remove(window.label());
        }
    }
    Ok(())
}

/// If some OTHER document window already has `path` open, raise and focus
/// it and return `true` — the caller then skips its own open. `false` when
/// no window has it, or when the only window that does is the CALLER
/// itself: a window minted for a queued open holds the claim on its own
/// path before it loads (`take_pending_window_open`), and asking "is this
/// open elsewhere?" from that very window must not answer "yes, in you"
/// and abort the load it is about to do (the regression that left every
/// second-opened file as a blank Untitled window).
#[tauri::command]
fn focus_window_with_path(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    path: String,
) -> Result<bool, String> {
    match window_label_for_path(&app, &path) {
        Some(label) if label != window.label() => {
            focus_window_by_label(&app, &label)?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// One queued open for a freshly created window: the path, whether the
/// window should treat it as a COPY (library "Open as Document" — import
/// semantics, Save always prompts) rather than a path-bound open, and the
/// display name a copy adopts.
#[derive(Clone, serde::Serialize)]
struct PendingWindowOpenEntry {
    path: String,
    as_copy: bool,
    name: Option<String>,
}

/// One entry in the Window menu's "open windows" tail, and in the
/// `window-list` event the in-app React menu bar (Windows/Linux) renders it
/// from.
#[derive(Clone, serde::Serialize)]
struct WindowInfo {
    label: String,
    title: String,
    focused: bool,
}

/// Handle to the native Window submenu's dynamic tail (the open-windows
/// list) plus how many entries it currently holds (a separator + one item
/// per window) — a rebuild removes exactly that many from the end before
/// appending the fresh set, leaving the static entries above (minimize /
/// maximize / pane toggles) undisturbed. Built on every platform (the
/// submenu itself exists everywhere, for menu parity — see the `set_menu`
/// note in `main()`), but only actually rebuilt into a visible native menu
/// on macOS; Windows/Linux read the same list from the `window-list`
/// broadcast instead.
// The fields' readers, `rebuild_window_menu_tail` and (preview builds) the
// plugin items placed ahead of the tail, act on macOS alone; in a
// production build elsewhere the fields are (intentionally) never read.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct WindowMenuState {
    submenu: tauri::menu::Submenu<tauri::Wry>,
    dynamic_count: usize,
}

// ---------------------------------------------------------------------------
// Window state — main-window size/position persisted across launches.
// First run (no state file): ~2/3 of the current monitor, centered.
// ---------------------------------------------------------------------------

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy)]
struct WindowState {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    maximized: bool,
}

fn window_state_path(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|d| d.join("window-state.json"))
}

fn load_window_state(app: &tauri::AppHandle) -> Option<WindowState> {
    let text = std::fs::read_to_string(window_state_path(app)?).ok()?;
    serde_json::from_str(&text).ok()
}

/// Whose file [`write_atomic_with`] is replacing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WriteKind {
    /// The app's own state (window geometry, recovery snapshots). A new
    /// file is the owner's alone, and the replacement is atomic or nothing.
    Private,
    /// A file the user saves. A new one gets the permissions any new file
    /// gets, and an existing one is still saved when its directory refuses
    /// a temp file.
    Document,
    /// A file a plugin writes where the user picked: atomic or nothing, it
    /// is never written in place. It always gets the permissions a new
    /// file gets, never those of a file it replaces, so writing over an
    /// executable leaves a file that is not.
    Export,
}

/// Write the app's own state beside the destination, then replace it in one
/// rename. A unique create-new temp file keeps concurrent writers from
/// sharing scratch space.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    write_atomic_with(path, WriteKind::Private, open_temp, |file| {
        file.write_all(bytes)
    })
}

/// Save a user's file, atomically wherever its directory allows that.
fn write_document(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    write_atomic_with(path, WriteKind::Document, open_temp, |file| {
        file.write_all(bytes)
    })
}

fn open_temp(options: &std::fs::OpenOptions, temp: &Path) -> std::io::Result<std::fs::File> {
    options.open(temp)
}

/// How much of the destination's name a temp file name repeats. File systems
/// cap one name at 255 bytes or units, some at fewer (eCryptfs: about 143),
/// so a long name has to be cut to leave room for the suffix.
const TEMP_STEM_MAX_BYTES: usize = 100;

/// The scratch name for replacing `name`. The process id and sequence number
/// make it unique, so the stem is only there to say what it belongs to: a
/// name that is not Unicode is converted lossily, and a long one is cut on a
/// character boundary, which keeps the result valid for file systems that
/// refuse malformed UTF-8.
fn temp_file_name(name: &std::ffi::OsStr, pid: u32, seq: u64) -> String {
    let name = name.to_string_lossy();
    let mut end = name.len().min(TEMP_STEM_MAX_BYTES);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}.{pid}.{seq}.tmp", &name[..end])
}

fn write_atomic_with(
    path: &Path,
    kind: WriteKind,
    mut open_temp: impl FnMut(&std::fs::OpenOptions, &Path) -> std::io::Result<std::fs::File>,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let fresh_mode = kind == WriteKind::Export;
    let permissions = match std::fs::metadata(path) {
        Ok(meta) => {
            if !meta.is_file() {
                return Err(Error::new(
                    ErrorKind::InvalidInput,
                    "destination is not a regular file",
                ));
            }
            if meta.permissions().readonly() {
                return Err(Error::new(
                    ErrorKind::PermissionDenied,
                    "destination is read-only",
                ));
            }
            // A writable parent directory can permit rename over a file
            // that this user cannot write directly (for example, another
            // user's 0644 file). Match std::fs::write's access check without
            // opening with truncate, before creating the replacement temp.
            drop(std::fs::OpenOptions::new().write(true).open(path)?);
            Some(meta.permissions())
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {
            match std::fs::symlink_metadata(path) {
                // A dangling symlink is an existing path. Fail rather than
                // replacing the link itself; also fail if the path appeared
                // between the two metadata calls.
                Ok(_) => return Err(e),
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                Err(e) => return Err(e),
            }
        }
        Err(e) => return Err(e),
    };
    let name = path
        .file_name()
        .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "destination has no file name"))?;
    let mut writer = Some(write);
    loop {
        let temp = path.with_file_name(temp_file_name(
            name,
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed),
        ));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // A private existing document must never be copied into a temp
            // that is readable under the process's usual 022 umask; its own
            // mode is applied once the bytes are in. A new document asks
            // for the ordinary 0666 and lets the OS apply the umask, which
            // cannot be read without racing the process's other threads.
            let new_document = kind != WriteKind::Private && (permissions.is_none() || fresh_mode);
            options.mode(if new_document { 0o666 } else { 0o600 });
        }
        let mut file = match open_temp(&options, &temp) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            // A writable file in a directory that takes no new entries can
            // still be saved, only not atomically: a write that fails part
            // way leaves a partial file. Any other failure to create the
            // temp file, a full disk above all, leaves the old file alone.
            Err(e)
                if kind == WriteKind::Document
                    && permissions.is_some()
                    && matches!(
                        e.kind(),
                        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem
                    ) =>
            {
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .truncate(true)
                    .open(path)?;
                writer.take().expect("writer called once")(&mut file)?;
                return file.sync_all();
            }
            Err(e) => return Err(e),
        };
        let write_result = (|| {
            writer.take().expect("writer called once")(&mut file)?;
            // A saved document keeps the old one's ACL and other attributes.
            #[cfg(target_os = "linux")]
            let carries = kind == WriteKind::Document && permissions.is_some();
            if let Some(permissions) = permissions.filter(|_| !fresh_mode) {
                file.set_permissions(permissions)?;
            }
            #[cfg(target_os = "linux")]
            if carries {
                xattrs::carry_over(path, &file);
            }
            file.sync_all()
        })();
        drop(file);
        let result = write_result.and_then(|()| {
            // std::fs::rename replaces an existing file on Unix and Windows;
            // the temp lives in the same directory, hence on the same volume.
            std::fs::rename(&temp, path)
        });
        if result.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
        return result;
    }
}

/// Minimum interval between unforced window-state writes; Moved/Resized fire
/// continuously during a drag, and each write is synchronous on the event
/// loop. The trailing edge is covered by a forced write on
/// CloseRequested/ExitRequested.
const WINDOW_STATE_WRITE_INTERVAL_MS: u128 = 500;

/// Capture the window's current logical geometry and persist it. Logical
/// (scale-independent) units keep the state portable across DPI changes.
/// While maximized, the last non-maximized geometry seen this session (or the
/// prior state file) is persisted with `maximized: true`, so both a
/// quit-while-maximized and a maximize-on-first-run restore sensibly.
/// Unforced calls are throttled; `force` (window close / app exit) always
/// writes so the final geometry is never lost to the throttle.
fn save_window_state(app: &tauri::AppHandle, window: &tauri::Window, force: bool) {
    let Some(path) = window_state_path(app) else {
        return;
    };
    let cache = app.state::<Mutex<WindowStateCache>>();
    let Ok(mut cache) = cache.lock() else { return };
    if !force {
        if let Some(last) = cache.last_write {
            if last.elapsed().as_millis() < WINDOW_STATE_WRITE_INTERVAL_MS {
                return;
            }
        }
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let maximized = window.is_maximized().unwrap_or(false);
    let state = if maximized {
        // Keep the restore geometry from this session, or the prior file;
        // with neither (maximized since the very first event), fall back to
        // the first-run default so the flag itself still persists.
        let mut prev = cache
            .last_normal
            .or_else(|| load_window_state(app))
            .unwrap_or_else(|| default_window_state(window));
        prev.maximized = true;
        prev
    } else {
        let scale = window.scale_factor().unwrap_or(1.0);
        let (Ok(size), Ok(pos)) = (window.inner_size(), window.outer_position()) else {
            return;
        };
        // Ignore the degenerate geometry some platforms report mid-teardown.
        if size.width == 0 || size.height == 0 {
            return;
        }
        let state = WindowState {
            x: f64::from(pos.x) / scale,
            y: f64::from(pos.y) / scale,
            width: f64::from(size.width) / scale,
            height: f64::from(size.height) / scale,
            maximized: false,
        };
        cache.last_normal = Some(state);
        state
    };
    if let Ok(text) = serde_json::to_string(&state) {
        if write_atomic(&path, text.as_bytes()).is_ok() {
            cache.last_write = Some(Instant::now());
        }
    }
}

/// The first-run default geometry: ~2/3 of the window's current monitor,
/// centered — proportional to the screen instead of a fixed 1280x800.
fn default_window_state(window: &tauri::Window) -> WindowState {
    if let Ok(Some(monitor)) = window.current_monitor() {
        let scale = monitor.scale_factor();
        let mw = f64::from(monitor.size().width) / scale;
        let mh = f64::from(monitor.size().height) / scale;
        let mx = f64::from(monitor.position().x) / scale;
        let my = f64::from(monitor.position().y) / scale;
        let width = mw * (2.0 / 3.0);
        let height = mh * (2.0 / 3.0);
        return WindowState {
            x: mx + (mw - width) / 2.0,
            y: my + (mh - height) / 2.0,
            width,
            height,
            maximized: false,
        };
    }
    WindowState {
        x: 100.0,
        y: 100.0,
        width: 1280.0,
        height: 800.0,
        maximized: false,
    }
}

/// 1-D overlap length of `[a0, a1)` and `[b0, b1)`, 0 when disjoint.
fn overlap(a0: i32, a1: i32, b0: i32, b1: i32) -> i32 {
    (a1.min(b1) - a0.max(b0)).max(0)
}

/// Whether enough of the window's top (title/drag) strip is visible on some
/// monitor to grab it with the mouse. `current_monitor()` alone cannot answer
/// this: on Windows it maps to `MONITOR_DEFAULTTONEAREST`, which always
/// returns a monitor even for fully off-screen coordinates, and a window
/// hanging almost entirely off one edge still "has" a monitor everywhere.
fn window_reachably_on_screen(window: &tauri::WebviewWindow) -> bool {
    let (Ok(pos), Ok(size)) = (window.outer_position(), window.outer_size()) else {
        return true; // can't tell — don't fight the WM
    };
    let Ok(monitors) = window.available_monitors() else {
        return true;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    // The window is grabbable when ≥100x30 logical px of its top 64-px strip
    // land on a monitor (the drag region on the borderless shells, the title
    // bar on macOS).
    let strip_h = (64.0 * scale) as i32;
    let need_w = (100.0 * scale) as i32;
    let need_h = (30.0 * scale) as i32;
    for m in monitors {
        let mp = m.position();
        let ms = m.size();
        let vis_w = overlap(
            pos.x,
            pos.x + size.width as i32,
            mp.x,
            mp.x + ms.width as i32,
        );
        let vis_h = overlap(pos.y, pos.y + strip_h, mp.y, mp.y + ms.height as i32);
        if vis_w >= need_w && vis_h >= need_h.min(strip_h) {
            return true;
        }
    }
    false
}

/// Apply persisted state to the main window, or fall back to ~2/3 of the
/// current monitor, centered — a first-run default proportional to the
/// screen instead of a fixed 1280x800.
fn apply_initial_window_state(app: &tauri::AppHandle, window: &tauri::WebviewWindow) {
    if let Some(state) = load_window_state(app) {
        if state.width >= 400.0 && state.height >= 300.0 {
            let _ = window.set_size(tauri::LogicalSize::new(state.width, state.height));
            let _ = window.set_position(tauri::LogicalPosition::new(state.x, state.y));
            // If the saved position no longer leaves a grabbable strip on any
            // monitor (display unplugged, resolution change, or a mostly
            // off-screen drag persisted), pull the window back into view.
            if !window_reachably_on_screen(window) {
                let _ = window.center();
            }
            if state.maximized {
                let _ = window.maximize();
            }
            return;
        }
    }
    if let Ok(Some(monitor)) = window.current_monitor() {
        let scale = monitor.scale_factor();
        let width = f64::from(monitor.size().width) / scale * (2.0 / 3.0);
        let height = f64::from(monitor.size().height) / scale * (2.0 / 3.0);
        let _ = window.set_size(tauri::LogicalSize::new(width, height));
        let _ = window.center();
    }
}

/// Sort key for document window labels ("main", "main-2", "main-3", …) in
/// creation order — a lexical sort would put "main-10" before "main-2".
fn window_sort_key(label: &str) -> u32 {
    if label == "main" {
        0
    } else {
        label
            .strip_prefix("main-")
            .and_then(|s| s.parse().ok())
            .unwrap_or(u32::MAX)
    }
}

/// Strip Hew's constant " — Hew" title suffix (see `window_list`'s doc
/// comment) for display in the Window-menu list.
fn strip_hew_suffix(raw: &str) -> String {
    raw.strip_suffix(" — Hew").unwrap_or(raw).to_string()
}

/// A window's title as just applied via `window.set_title`, not yet
/// reflected by that same window's `w.title()` getter — see
/// `refresh_window_list_after_retitle`'s doc comment for why the two can
/// disagree. A named struct rather than a bare `(&str, &str)` tuple so a
/// `label`/`title` argument-order mistake at a call site is a compile-time
/// field-name mismatch, not a silent bug an override can mask.
#[derive(Clone, Copy)]
struct Retitled<'a> {
    label: &'a str,
    title: &'a str,
}

/// Resolve the display title for the window `label`, whose OS-reported
/// title is `os_title` — `retitled`, when it names this same `label`,
/// wins over `os_title` unconditionally. Pure and unit-tested directly
/// (see the `tests` module below); `window_list_impl` is its only caller
/// and needs a live `AppHandle` to get an `os_title` to pass in, but the
/// override-vs-OS-value decision itself needs neither.
fn resolved_window_title(label: &str, os_title: &str, retitled: Option<Retitled>) -> String {
    match retitled {
        Some(r) if r.label == label => strip_hew_suffix(r.title),
        _ => strip_hew_suffix(os_title),
    }
}

/// Snapshot of every open document window (Settings excluded — it manages no
/// document and was never meant to appear in a document-window list), in
/// creation order. `title` is whatever the webview last pushed via
/// `set_window_title` (Hew's "<mark><name> — Hew" format, `deriveTitle` in
/// App.tsx); stripping the constant " — Hew" suffix here keeps the
/// Window-menu list — already inside the Hew app — from repeating the app
/// name on every line. Purely cosmetic: if `deriveTitle`'s format ever
/// changes this stops matching and the raw title shows instead, so nothing
/// breaks, it just gets a little more verbose.
///
/// `retitled` overrides one window's title with a value the caller already
/// knows to be authoritative rather than reading it back from `w.title()` —
/// see `refresh_window_list_after_retitle`'s doc comment for why that
/// matters right after a `set_title` call specifically.
fn window_list(app: &tauri::AppHandle) -> Vec<WindowInfo> {
    window_list_impl(app, None)
}

fn window_list_impl(app: &tauri::AppHandle, retitled: Option<Retitled>) -> Vec<WindowInfo> {
    let mut list: Vec<WindowInfo> = app
        .webview_windows()
        .values()
        .filter(|w| is_document_window_label(w.label()))
        .map(|w| {
            let os_title = w.title().unwrap_or_default();
            let title = resolved_window_title(w.label(), &os_title, retitled);
            WindowInfo {
                label: w.label().to_string(),
                title,
                focused: w.is_focused().unwrap_or(false),
            }
        })
        .collect();
    list.sort_by_key(|w| window_sort_key(&w.label));
    list
}

/// Rebuild the native Window submenu's dynamic tail from `list` (macOS only
/// — see [`WindowMenuState`]). Each entry's id is `win-focus:<label>`,
/// dispatched in `on_menu_event` below; the focused window's entry is
/// checked.
#[cfg(target_os = "macos")]
fn rebuild_window_menu_tail(app: &tauri::AppHandle, list: &[WindowInfo]) {
    let Some(state) = app.try_state::<Mutex<WindowMenuState>>() else {
        return;
    };
    let Ok(mut guard) = state.lock() else { return };
    for _ in 0..guard.dynamic_count {
        let last = match guard.submenu.items() {
            Ok(items) if !items.is_empty() => items.len() - 1,
            _ => break,
        };
        let _ = guard.submenu.remove_at(last);
    }
    guard.dynamic_count = 0;
    if list.is_empty() {
        return;
    }
    if let Ok(sep) = PredefinedMenuItem::separator(app) {
        if guard.submenu.append(&sep).is_ok() {
            guard.dynamic_count += 1;
        }
    }
    let labels = current_menu_labels(app);
    for w in list {
        let label = if w.title.is_empty() {
            labels.get("fallback:untitled").to_string()
        } else {
            w.title.clone()
        };
        if let Ok(item) = CheckMenuItemBuilder::with_id(format!("win-focus:{}", w.label), label)
            .checked(w.focused)
            .build(app)
        {
            if guard.submenu.append(&item).is_ok() {
                guard.dynamic_count += 1;
            }
        }
    }
}

/// Refresh every observer of the open-window list after a window is created,
/// destroyed, focused, or retitled: rebuild the native Window menu's tail
/// (macOS) and broadcast the list to every webview (all platforms — the
/// in-app React menu bar on Windows/Linux renders it from here). A plain
/// `emit` (not `emit_to_active`) is correct: the list is identical for every
/// window and reading it is never destructive, unlike the targeted commands
/// `emit_to_active` guards.
///
/// The macOS rebuild is dispatched via `run_on_main_thread` rather than
/// called directly, and deliberately does NOT block waiting for it to run.
/// `create_document_window` calls this from an async command, which Tauri
/// runs off the main thread (see that function's doc comment); every
/// `Submenu` mutation (`items`/`remove_at`/`append`, inside
/// `rebuild_window_menu_tail`) blocks its calling thread on a main-thread
/// round trip. Locking `WindowMenuState` for that whole round trip from a
/// background thread — while `WindowEvent::Focused`/`Destroyed` can lock the
/// very same mutex synchronously ON the main thread at any moment — is a
/// real deadlock: the main thread can end up blocked acquiring the mutex
/// inside its own event dispatch, which is the only place that could ever
/// service the background thread's queued main-thread task, so neither side
/// can proceed. Posting the whole rebuild (lock included) as one
/// `run_on_main_thread` closure keeps the mutex main-thread-only in
/// practice: `run_on_main_thread` itself never blocks its caller (it either
/// runs synchronously in place when already on the main thread — the
/// Focused/Destroyed/set_window_title call sites — or posts the closure and
/// returns immediately otherwise), so it can never be the far end of a
/// cross-thread wait cycle.
///
/// The closure re-fetches `window_list(app)` itself rather than closing over
/// the snapshot taken above: back-to-back calls to this function (e.g. a
/// window's `Focused` handler firing moments after `create_document_window`
/// posts its own rebuild) can have their `run_on_main_thread` closures
/// execute out of POST order — a call already on the main thread runs its
/// closure synchronously in place, while a call from a background thread
/// only gets its closure queued, so an EARLIER call's rebuild can execute
/// AFTER a LATER call's. Rebuilding from a snapshot captured at post time
/// would let that stale, earlier snapshot silently overwrite the menu with
/// out-of-date window titles/focus state; re-fetching inside the closure
/// means whichever rebuild runs last always reflects the true state at that
/// moment, regardless of post order.
///
/// `retitled`, when set, is threaded through every re-fetch inside this call
/// (the broadcast above and the macOS closure's own re-fetch) — see
/// `refresh_window_list_after_retitle`'s doc comment for why a freshly-set
/// title can't just be read back from the window.
fn refresh_window_list(app: &tauri::AppHandle) {
    refresh_window_list_impl(app, None);
}

fn refresh_window_list_impl(app: &tauri::AppHandle, retitled: Option<Retitled>) {
    let list = window_list_impl(app, retitled);
    let _ = app.emit("window-list", &list);
    #[cfg(target_os = "macos")]
    {
        let app_for_closure = app.clone();
        let retitled_for_closure = retitled.map(|r| (r.label.to_string(), r.title.to_string()));
        let _ = app.run_on_main_thread(move || {
            let retitled_ref = retitled_for_closure
                .as_ref()
                .map(|(label, title)| Retitled { label, title });
            let list = window_list_impl(&app_for_closure, retitled_ref);
            rebuild_window_menu_tail(&app_for_closure, &list);
        });
    }
}

/// `refresh_window_list`, but for the window that was JUST retitled via
/// `window.set_title(title)` (called immediately before this) — the only
/// caller that needs it. On macOS, `tao::window::Window::set_title` never
/// applies the OS-level title change synchronously, even when already
/// called from the main thread: it unconditionally marshals through
/// `DispatchQueue::main().exec_async` (`tao`'s
/// `platform_impl::macos::util::set_title_async`), which only enqueues the
/// real `NSWindow.setTitle:` call on the main dispatch queue — it runs once
/// this whole command handler returns control to the run loop, not before.
/// `set_window_title`'s own command handler *does* run on the main thread
/// (it is a non-async `#[tauri::command]`), so re-reading this window's
/// title via `w.title()` in the very same call — exactly what a plain
/// `refresh_window_list(app)` would do — reads back the value from BEFORE
/// this call, not the one just set: a real ordering race, not a threading
/// one. It self-corrects on the next window-list refresh (any focus/
/// create/destroy event re-reads the by-then-actually-applied OS title),
/// which is why the native Window-menu entry and the broadcast list both
/// showed the stale title until an unrelated focus switch forced another
/// rebuild. Passing the just-set title through as `retitled` sidesteps the
/// race entirely instead of trying to wait for the queued dispatch: nothing
/// downstream needs to ask the OS for a value the caller already knows.
///
/// Takes a `Retitled` (named fields) rather than two bare `&str` arguments
/// on purpose: `set_window_title` is this function's only caller, and a
/// `label`/`title` argument-order slip at that one call site is exactly the
/// kind of mistake that would silently defeat the whole fix (the wrong
/// window would show the wrong title) without failing any test that only
/// exercises `resolved_window_title` in isolation — see the `tests` module.
/// Named fields turn that slip into a call site that reads
/// `Retitled { label: title, title: label }`, which is a lot harder to
/// write by accident.
fn refresh_window_list_after_retitle(app: &tauri::AppHandle, retitled: Retitled) {
    refresh_window_list_impl(app, Some(retitled));
}

/// Put `label`'s window back in front and give it key focus WITHOUT
/// unminimizing it — what the live API does for the user's window after
/// creating a background one where there is no `order_window_behind`.
/// A minimized window stays minimized.
#[cfg(not(target_os = "macos"))]
fn refocus_window(app: &tauri::AppHandle, label: &str) -> Result<(), String> {
    match app.get_webview_window(label) {
        Some(w) if !w.is_minimized().unwrap_or(false) => w.set_focus().map_err(|e| e.to_string()),
        _ => Ok(()),
    }
}

/// Slot `label`'s window directly BEHIND `anchor`'s in the window order —
/// without activating the app, taking key status, or moving anything else
/// — so a window the live API creates for background work never covers the
/// one the user is using, whether or not Hew is the active app. macOS only
/// (`orderWindow:relativeTo:` is exactly this operation); AppKit insists on
/// the main thread, hence the hop. Elsewhere there is no such primitive, and
/// the caller falls back to [`refocus_window`].
#[cfg(target_os = "macos")]
fn order_window_behind(app: &tauri::AppHandle, label: &str, anchor: &str) {
    use objc2_app_kit::{NSWindow, NSWindowOrderingMode};
    let handle = app.clone();
    let (label, anchor) = (label.to_string(), anchor.to_string());
    let _ = app.run_on_main_thread(move || {
        let (Some(win), Some(anchor_win)) = (
            handle.get_webview_window(&label),
            handle.get_webview_window(&anchor),
        ) else {
            return;
        };
        let (Ok(win_ptr), Ok(anchor_ptr)) = (win.ns_window(), anchor_win.ns_window()) else {
            return;
        };
        if win_ptr.is_null() || anchor_ptr.is_null() {
            return;
        }
        // SAFETY: both pointers are live NSWindows owned by their Tauri
        // windows, which `handle` keeps alive for this call, and this
        // closure runs on the main thread.
        unsafe {
            let win: &NSWindow = &*(win_ptr as *const NSWindow);
            let anchor: &NSWindow = &*(anchor_ptr as *const NSWindow);
            win.orderWindow_relativeTo(NSWindowOrderingMode::Below, anchor.windowNumber());
        }
    });
}

/// Raise and focus the document window with the given label. Shared by the
/// `focus_window` command (the in-app React Window-menu tail) and the native
/// macOS Window-menu tail's own `win-focus:<label>` dispatch.
fn focus_window_by_label<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    label: &str,
) -> Result<(), String> {
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.unminimize();
        w.set_focus().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Focus (raise) an open document window by label — the in-app React
/// Window-menu tail's click handler (Windows/Linux/web multi-window).
#[tauri::command]
fn focus_window(app: tauri::AppHandle, label: String) -> Result<(), String> {
    focus_window_by_label(&app, &label)
}

/// Return the current open-window list. Called once by a freshly-mounted
/// webview for its initial state; the `window-list` broadcast
/// (`refresh_window_list`) keeps it fresh after that.
#[tauri::command]
fn list_windows(app: tauri::AppHandle) -> Vec<WindowInfo> {
    window_list(&app)
}

/// Set this window's OS title and refresh every open-window observer — the
/// one path the webview uses to push its document title (App.tsx's
/// `deriveTitle` effect), replacing a bare Tauri `setTitle` call so the
/// Window-menu list (native and broadcast) never goes stale.
///
/// Refreshes via `refresh_window_list_after_retitle`, not a plain
/// `refresh_window_list(&app)` — see that function's doc comment for why a
/// freshly-set title can't be read back from `window` in this same call.
#[tauri::command]
fn set_window_title(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    title: String,
) -> Result<(), String> {
    window.set_title(&title).map_err(|e| e.to_string())?;
    refresh_window_list_after_retitle(
        &app,
        Retitled {
            label: window.label(),
            title: &title,
        },
    );
    Ok(())
}

/// Create a new document window cascaded from the calling window, returning
/// its label. Shared by `new_window` (File ▸ New / startup crash recovery)
/// and `open_in_new_window` (File ▸ Open onto a non-pristine window); with
/// `recover_slot`, the new window claims that recovery snapshot at mount
/// (via `take_pending_recovery`) instead of starting blank.
///
/// `async` is load-bearing, not style: on Windows, creating a webview inside a
/// synchronous command deadlocks WebView2 initialization (the sync command
/// holds the main thread the webview needs to finish creating itself — see the
/// "Known issues" note on `WebviewWindowBuilder::build`). The result is a
/// zombie window: a frame with no content whose close button does nothing.
/// An async command runs off the main thread, so the build can complete.
///
/// `window` is the window to cascade from; `None` (no window is open, as
/// after an update restart closed every document and the install then
/// failed) opens one at the configured default size, centered.
async fn create_document_window(
    app: &tauri::AppHandle,
    window: Option<&tauri::WebviewWindow>,
    recover_slot: Option<String>,
    focus: bool,
) -> Result<String, String> {
    if recover_slot
        .as_deref()
        .is_some_and(|slot| !valid_recovery_slot(slot))
    {
        return Err("invalid recovery slot".into());
    }
    let label = {
        let state = app.state::<Mutex<WindowCounter>>();
        let mut guard = state.lock().map_err(|e| e.to_string())?;
        guard.0 += 1;
        format!("main-{}", guard.0)
    };
    if let Some(slot) = recover_slot {
        let state = app.state::<Mutex<PendingRecovery>>();
        let mut guard = state.lock().map_err(|e| e.to_string())?;
        guard.0.insert(label.clone(), slot);
    }
    // Standard macOS document-window cascade offset.
    const CASCADE: f64 = 28.0;
    let builder =
        tauri::WebviewWindowBuilder::new(app, &label, tauri::WebviewUrl::App("index.html".into()))
            .title("Hew")
            .focused(focus);
    let builder = match window {
        Some(window) => {
            let scale = window.scale_factor().unwrap_or(1.0);
            let size = window.inner_size().map_err(|e| e.to_string())?;
            let pos = window.outer_position().map_err(|e| e.to_string())?;
            builder
                .inner_size(
                    f64::from(size.width) / scale,
                    f64::from(size.height) / scale,
                )
                .position(
                    f64::from(pos.x) / scale + CASCADE,
                    f64::from(pos.y) / scale + CASCADE,
                )
        }
        // tauri.conf.json's `main` window size.
        None => builder.inner_size(1280.0, 800.0).center(),
    };
    // Linux/WebKitGTK draws its own chrome (see the setup() note); Windows and
    // macOS keep native decorations.
    #[cfg(target_os = "linux")]
    let builder = builder.decorations(false);
    builder.build().map_err(|e| e.to_string())?;
    refresh_window_list(app);
    Ok(label)
}

/// Open a new document window cascaded from the calling window — File → New
/// when the current model isn't blank, and startup crash recovery when more
/// than one snapshot exists. See [`create_document_window`].
#[tauri::command]
async fn new_window(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    recover_slot: Option<String>,
) -> Result<(), String> {
    create_document_window(&app, Some(&window), recover_slot, true).await?;
    Ok(())
}

/// Open `path` in a brand-new document window rather than the calling one —
/// File ▸ Open (or a recent/dropped/associated path) onto a window that
/// isn't pristine. Mints the window via [`create_document_window`] and
/// queues the path for it in [`PendingWindowOpen`]; the new window claims it
/// at startup via `take_pending_window_open`, reusing the same ready
/// handshake `deliver_open` already established rather than re-deriving one.
#[tauri::command]
async fn open_in_new_window(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    path: String,
    as_copy: Option<bool>,
    name: Option<String>,
) -> Result<(), String> {
    open_path_in_new_window(&app, &window, &path, as_copy.unwrap_or(false), name).await
}

/// The body of `open_in_new_window`, shared with the startup queue drain in
/// `take_pending_open`.
async fn open_path_in_new_window(
    app: &tauri::AppHandle,
    window: &tauri::WebviewWindow,
    path: &str,
    as_copy: bool,
    name: Option<String>,
) -> Result<(), String> {
    let path = path.to_string();
    let app = app.clone();
    // Already open somewhere (and not a Library "open as copy", which is a
    // fresh untitled document that merely STARTS from that file)? Focus that
    // window instead of opening the same file twice — see `DocumentPaths`.
    if !as_copy {
        if let Some(label) = window_label_for_path(&app, &path) {
            return focus_window_by_label(&app, &label);
        }
    }
    let label = create_document_window(&app, Some(window), None, true).await?;
    // Propagate a lock failure (matches the sibling recover_slot insert in
    // create_document_window) rather than swallowing it: on a poisoned
    // mutex, silently returning Ok would leave the freshly opened window
    // blank forever — take_pending_window_open would find nothing to
    // deliver, and the caller would have no idea the open never happened.
    if let Ok(mut openers) = app.state::<Mutex<WindowOpeners>>().lock() {
        openers.0.insert(label.clone(), window.label().to_string());
    }
    let state = app.state::<Mutex<PendingWindowOpen>>();
    let mut guard = state.lock().map_err(|e| e.to_string())?;
    guard.0.insert(
        label,
        PendingWindowOpenEntry {
            path,
            as_copy,
            name,
        },
    );
    Ok(())
}

/// What the opener window is told when the window it asked for could not
/// open the file.
#[derive(Clone, serde::Serialize)]
struct WindowOpenRefused {
    path: String,
    as_copy: bool,
    name: Option<String>,
    message: String,
    code: Option<String>,
}

/// A window made by `open_in_new_window` was refused its file (the kernel
/// answered with an error and is still alive, so the window is still
/// pristine). Hand the error back to the window that asked, focus it, and
/// destroy this empty window. Returns `false`, leaving this window open, when
/// the opener is gone: an error with no window to show it in is worse than
/// an empty window, so the caller shows it here (its path claim is released
/// either way, see [`settle_refused_open`]).
#[tauri::command]
fn window_open_refused(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    path: String,
    as_copy: Option<bool>,
    name: Option<String>,
    message: String,
    code: Option<String>,
) -> bool {
    let label = window.label().to_string();
    let opener = {
        let openers = app.state::<Mutex<WindowOpeners>>();
        let paths = app.state::<Mutex<DocumentPaths>>();
        let (Ok(mut openers), Ok(mut paths)) = (openers.lock(), paths.lock()) else {
            return false;
        };
        settle_refused_open(&mut openers.0, &mut paths.0, &label, |l| {
            app.get_webview_window(l).is_some()
        })
    };
    let Some(opener) = opener else {
        return false;
    };
    let payload = WindowOpenRefused {
        path,
        as_copy: as_copy.unwrap_or(false),
        name,
        message,
        code,
    };
    let _ = app.emit_to(opener.as_str(), "window-open-refused", payload);
    let _ = focus_window_by_label(&app, &opener);
    // Destroy, not close: the close guard exists to protect a document and
    // this one is pristine. `Destroyed` refreshes the window list.
    let _ = window.destroy();
    true
}

/// Claim (remove) the path queued by `open_in_new_window` for this window, if
/// any — called once at startup by every window, mirroring
/// `take_pending_recovery`. A window not created via `open_in_new_window`
/// (the initial `main` window, a File ▸ New window, a recovery window) never
/// has an entry and this is a no-op `None`.
#[tauri::command]
fn take_pending_window_open(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Option<PendingWindowOpenEntry> {
    let entry = app
        .state::<Mutex<PendingWindowOpen>>()
        .lock()
        .ok()
        .and_then(|mut guard| guard.0.remove(window.label()))?;
    // Carry the claim over: from here until the webview reports its loaded
    // document, this window is the one opening `path` (see `DocumentPaths`
    // and `window_label_for_path`). An open-as-copy claims nothing.
    if !entry.as_copy {
        if let Ok(mut paths) = app.state::<Mutex<DocumentPaths>>().lock() {
            paths.0.insert(
                window.label().to_string(),
                canonical_document_path(&entry.path),
            );
        }
    }
    Some(entry)
}

/// The label table the menu bar currently shows (English if the state is
/// somehow unavailable), for code that rebuilds part of the menu at runtime.
fn current_menu_labels(app: &tauri::AppHandle) -> MenuLabels {
    app.try_state::<Mutex<MenuLabels>>()
        .and_then(|s| s.lock().ok().map(|g| g.clone()))
        .unwrap_or_else(|| MenuLabels::for_locale("en"))
}

/// Relabel every id-bearing item under `items` from `labels`, recursing
/// into submenus. Ids with no label entry (`recent:<path>` file names, the
/// dynamic undo/redo text the frontend pushes) are left alone.
fn relabel_menu_items(items: Vec<MenuItemKind<tauri::Wry>>, labels: &MenuLabels) {
    for item in items {
        match item {
            MenuItemKind::MenuItem(i) => {
                if let Some(text) = labels.lookup(i.id().as_ref()) {
                    let _ = i.set_text(text);
                }
            }
            MenuItemKind::Check(i) => {
                if let Some(text) = labels.lookup(i.id().as_ref()) {
                    let _ = i.set_text(text);
                }
            }
            MenuItemKind::Submenu(sub) => {
                if let Some(text) = labels.lookup(sub.id().as_ref()) {
                    let _ = sub.set_text(text);
                }
                if let Ok(children) = sub.items() {
                    relabel_menu_items(children, labels);
                }
            }
            MenuItemKind::Predefined(_) | MenuItemKind::Icon(_) => {}
        }
    }
}

/// The app command (`menuActionRef` payload) a native menu item dispatches,
/// or `None` for an id the shell handles itself or that runs nothing.
/// Shared by `on_menu_event` and `set_menu_accelerators`, so the keymap's
/// command ids reach the same items a click does.
fn menu_action_for(id: &str) -> Option<&'static str> {
    Some(match id {
        "app-settings" => "open-settings",
        "file-new" => "new",
        "file-open" => "open",
        "file-import" => "import",
        "file-import-image" => "import-image",
        "file-export" => "export",
        "file-print" => "print",
        "file-open-on-phone" => "open-on-phone",
        "file-save" => "save",
        "file-save-as" => "save-as",
        "file-revert" => "revert-to-saved",
        "file-save-to-library" => "save-to-library-doc",
        "file-purge-unused" => "purge-unused",
        "file-close" => "close",
        "edit-undo" => "undo",
        "edit-redo" => "redo",
        "edit-cut" => "edit-cut",
        "edit-copy" => "edit-copy",
        "edit-paste" => "edit-paste",
        "edit-paste-in-place" => "edit-paste-in-place",
        "edit-paste-independent" => "edit-paste-independent",
        "edit-paste-linked" => "edit-paste-linked",
        "edit-delete" => "edit-delete",
        "edit-lock" => "edit-lock",
        "edit-unlock-selected" => "edit-unlock-selected",
        "edit-unlock-all" => "edit-unlock-all",
        "edit-hide" => "edit-hide",
        "edit-unhide-last" => "edit-unhide-last",
        "edit-unhide-all" => "edit-unhide-all",
        "edit-delete-guides" => "edit-delete-guides",
        "edit-select-all" => "edit-select-all",
        "edit-select-none" => "edit-select-none",
        "edit-invert-selection" => "edit-invert-selection",
        "edit-group" => "edit-group",
        "edit-ungroup" => "edit-ungroup",
        "edit-make-component" => "edit-make-component",
        "edit-place-copy" => "edit-place-copy",
        "edit-save-selection-to-library" => "save-to-library",
        "edit-explode" => "edit-explode",
        "edit-make-unique" => "edit-make-unique",
        "edit-unlink" => "edit-unlink",
        "edit-unlink-all" => "edit-unlink-all",
        "edit-link-identical-copies" => "edit-link-identical-copies",
        "edit-select-all-copies" => "edit-select-all-copies",
        "edit-flip-red" => "edit-flip-red",
        "edit-flip-green" => "edit-flip-green",
        "edit-flip-blue" => "edit-flip-blue",
        "edit-union" => "edit-union",
        "edit-subtract" => "edit-subtract",
        "edit-intersect" => "edit-intersect",
        "object-make-solid" => "make-solid",
        "object-smooth-off" => "smooth-off",
        "object-smooth-1" => "smooth-1",
        "object-smooth-2" => "smooth-2",
        "object-smooth-3" => "smooth-3",
        "object-bake-smooth" => "bake-smooth",
        "object-soften-edges" => "soften-edges",
        "object-model-health" => "model-health",
        "view-axes" => "toggle-axes",
        "view-part-axes" => "toggle-part-axes",
        "view-hide-rest" => "toggle-hide-rest",
        "view-realistic-materials" => "toggle-realistic-materials",
        "view-reset-axes" => "reset-axes",
        "view-grid" => "toggle-grid",
        "view-guides" => "toggle-guides",
        "view-tangent-edges" => "toggle-tangent-edges",
        "view-section-plane" => "toggle-section-active",
        "view-xray" => "toggle-xray",
        "view-wireframe" => "toggle-wireframe",
        "scenes-add" => "scenes-add",
        "scenes-update" => "scenes-update",
        "scenes-next" => "scenes-next",
        "scenes-previous" => "scenes-previous",
        "scenes-transitions" => "scenes-transitions",
        "view-palette" => "open-palette",
        "draw-rectangle" => "tool-rectangle",
        "draw-circle" => "tool-circle",
        "draw-polygon" => "tool-polygon",
        "draw-arc" => "tool-arc",
        "draw-line" => "tool-line",
        "draw-3d-text" => "draw-3d-text",
        "tool-select" => "tool-select",
        "tool-paint" => "tool-paint",
        "tool-position-texture" => "tool-position-texture",
        "tool-move" => "tool-move",
        "tool-rotate" => "tool-rotate",
        "tool-scale" => "tool-scale",
        "tool-flip" => "tool-flip",
        "tool-pushpull" => "tool-pushpull",
        "tool-follow-me" => "tool-follow-me",
        "tool-revolve" => "tool-revolve",
        "tool-loft" => "tool-loft",
        "tool-deform-twist" => "tool-deform-twist",
        "tool-deform-bend" => "tool-deform-bend",
        "tool-deform-taper" => "tool-deform-taper",
        "tool-deform-bend-path" => "tool-deform-bend-path",
        "tool-offset" => "tool-offset",
        "tool-fillet" => "tool-fillet",
        "tool-chamfer" => "tool-chamfer",
        "tool-path-array" => "tool-path-array",
        "tool-shell" => "tool-shell",
        "tool-project" => "tool-project",
        "tool-eraser" => "tool-eraser",
        "tool-tape-measure" => "tool-tape-measure",
        "tool-dimension" => "tool-dimension",
        "tool-protractor" => "tool-protractor",
        "tool-slice" => "tool-slice",
        "tool-section-plane" => "tool-section-plane",
        "tool-edit-vertex" => "tool-edit-vertex",
        "tool-axes" => "tool-axes",
        "tool-text" => "tool-text",
        "cam-orbit" => "tool-orbit",
        "cam-pan" => "tool-pan",
        "cam-zoom" => "tool-zoom",
        "cam-position-camera" => "tool-position-camera",
        "cam-walk" => "tool-walk",
        "cam-look-around" => "tool-look-around",
        "cam-fly" => "toggle-fly",
        "cam-zoom-window" => "tool-zoom-window",
        "cam-zoom-extents" => "zoom-extents",
        "cam-parallel-projection" => "toggle-parallel-projection",
        "cam-view-top" => "view-top",
        "cam-view-bottom" => "view-bottom",
        "cam-view-front" => "view-front",
        "cam-view-back" => "view-back",
        "cam-view-left" => "view-left",
        "cam-view-right" => "view-right",
        "cam-view-iso" => "view-iso",
        "cam-view-home" => "view-home",
        "view-compact-rail" => "toggle-compact-rail",
        "view-tray" => "toggle-tray",
        "view-dock" => "toggle-dock",
        "win-model-info" => "toggle-model-info",
        "win-materials" => "toggle-materials",
        "win-components" => "toggle-components",
        "win-tags" => "toggle-tags",
        "win-scenes" => "toggle-scenes",
        "win-changes" => "toggle-changes",
        "win-object-info" => "toggle-object-info",
        "win-library" => "toggle-library",
        "win-plugins" => "open-plugins",
        "win-more-plugin-commands" => "open-palette",
        "win-debug-log" => "toggle-debug-log",
        "help-report-bug" => "report-bug",
        "help-sent-reports" => "sent-reports",
        "help-guide" => "open-guide",
        _ => return None,
    })
}

/// Apply the keymap's accelerators (Settings ▸ Keyboard shortcuts) to the native menu
/// bar in place: `accelerators` maps an app command id to the accelerator
/// its item should carry, `None` to carry none. Commands with no native item
/// are ignored. Returns the command ids whose item took the new accelerator,
/// so the webview leaves exactly those chords to the menu and handles every
/// other one itself (a string the menu library cannot parse is refused).
///
/// macOS only: it is the one platform where the menu bar is attached; on
/// Windows and Linux the menu library's accelerators would run before the
/// webview, even while typing in a text field.
#[tauri::command]
fn set_menu_accelerators(
    app: tauri::AppHandle,
    accelerators: HashMap<String, Option<String>>,
) -> Result<Vec<String>, String> {
    let mut applied = Vec::new();
    if !cfg!(target_os = "macos") {
        return Ok(applied);
    }
    if let Some(menu) = app.menu() {
        let items = menu.items().map_err(|e| e.to_string())?;
        apply_menu_accelerators(items, &accelerators, &mut applied);
        #[cfg(target_os = "macos")]
        if let (Some(mtm), Ok(items)) = (objc2::MainThreadMarker::new(), menu.items()) {
            if let Some(main_menu) = objc2_app_kit::NSApplication::sharedApplication(mtm).mainMenu()
            {
                clear_native_accelerators(&items, &main_menu, &accelerators);
            }
        }
    }
    Ok(applied)
}

/// Takes the key equivalent off every native item whose command now has no
/// accelerator. The menu library only records a removed accelerator: its
/// macOS `set_accelerator(None)` leaves the `NSMenuItem` untouched, so the
/// old key would keep showing in the menu and firing the item. `ns_menu`
/// mirrors `items` index for index; an item whose title differs from the
/// Tauri item's is left alone rather than risk clearing the wrong one.
#[cfg(target_os = "macos")]
fn clear_native_accelerators(
    items: &[MenuItemKind<tauri::Wry>],
    ns_menu: &objc2_app_kit::NSMenu,
    accelerators: &HashMap<String, Option<String>>,
) {
    use objc2_app_kit::NSEventModifierFlags;
    use objc2_foundation::ns_string;
    for (index, item) in items.iter().enumerate() {
        let Some(ns_item) = ns_menu.itemAtIndex(index as isize) else {
            return;
        };
        let (action, text) = match item {
            MenuItemKind::MenuItem(i) => (menu_action_for(i.id().as_ref()), i.text()),
            MenuItemKind::Check(i) => (menu_action_for(i.id().as_ref()), i.text()),
            MenuItemKind::Submenu(sub) => {
                if let (Some(ns_sub), Ok(children)) = (ns_item.submenu(), sub.items()) {
                    clear_native_accelerators(&children, &ns_sub, accelerators);
                }
                continue;
            }
            _ => continue,
        };
        let Some(action) = action else {
            continue;
        };
        if !matches!(accelerators.get(action), Some(None)) {
            continue;
        }
        let same_item = text
            .map(|t| t.replace('&', "") == ns_item.title().to_string())
            .unwrap_or(false);
        if same_item {
            ns_item.setKeyEquivalent(ns_string!(""));
            ns_item.setKeyEquivalentModifierMask(NSEventModifierFlags::empty());
        }
    }
}

fn apply_menu_accelerators(
    items: Vec<MenuItemKind<tauri::Wry>>,
    accelerators: &HashMap<String, Option<String>>,
    applied: &mut Vec<String>,
) {
    for item in items {
        let (id, result) = match &item {
            MenuItemKind::MenuItem(i) => {
                let Some(action) = menu_action_for(i.id().as_ref()) else {
                    continue;
                };
                let Some(accel) = accelerators.get(action) else {
                    continue;
                };
                (action, i.set_accelerator(accel.as_deref()))
            }
            MenuItemKind::Check(i) => {
                let Some(action) = menu_action_for(i.id().as_ref()) else {
                    continue;
                };
                let Some(accel) = accelerators.get(action) else {
                    continue;
                };
                (action, i.set_accelerator(accel.as_deref()))
            }
            MenuItemKind::Submenu(sub) => {
                if let Ok(children) = sub.items() {
                    apply_menu_accelerators(children, accelerators, applied);
                }
                continue;
            }
            MenuItemKind::Predefined(_) | MenuItemKind::Icon(_) => continue,
        };
        if result.is_ok() {
            applied.push(id.to_string());
        }
    }
}

/// Switch the native menu bar to `locale`'s labels in place — no rebuild,
/// so ids, accelerators, check states, and enabled states all survive —
/// and remember the locale so the next launch starts in it
/// (docs/LOCALIZATION.md "Native menus"). An unshipped locale shows
/// English. The frontend calls this after activating a catalog; every
/// window does, so repeated calls with the same locale must be cheap and
/// harmless.
#[tauri::command]
fn set_menu_locale(app: tauri::AppHandle, locale: String) -> Result<(), String> {
    let labels = MenuLabels::for_locale(&locale);
    if let Ok(config_dir) = app.path().app_config_dir() {
        menu_labels::write_persisted_locale(&config_dir, labels.locale());
    }
    let already = app
        .try_state::<Mutex<MenuLabels>>()
        .and_then(|s| s.lock().ok().map(|g| g.locale() == labels.locale()))
        .unwrap_or(false);
    if !already {
        if let Some(menu) = app.menu() {
            let items = menu.items().map_err(|e| e.to_string())?;
            relabel_menu_items(items, &labels);
        }
        if let Some(state) = app.try_state::<Mutex<MenuHandles>>() {
            if let Ok(guard) = state.lock() {
                for (key, item) in &guard.predefined {
                    let _ = item.set_text(labels.get(key));
                }
            }
        }
        // The shell-built tool windows carry fixed titles; the document
        // windows retitle themselves from the webview.
        if let Some(window) = app.get_webview_window("settings") {
            let _ = window.set_title(labels.get("window:settings"));
        }
        if let Some(window) = app.get_webview_window("library") {
            let _ = window.set_title(labels.get("win-library"));
        }
        if let Some(window) = app.get_webview_window("update") {
            let _ = window.set_title(labels.get("updater:window-title"));
        }
        if let Some(window) = app.get_webview_window("about") {
            let _ = window.set_title(labels.get("window:about"));
        }
        if let Some(state) = app.try_state::<Mutex<MenuLabels>>() {
            if let Ok(mut guard) = state.lock() {
                *guard = labels;
            }
        }
        // The relabel above reset Sent Reports to its plain form; put the
        // unread count back (in the new language).
        follow::refresh_menu_label(&app);
    }
    Ok(())
}

/// Whether a menu push from the window `caller` may repaint the one menu
/// bar every window shares: the focused window's may; with no document
/// window focused, so may the one menu events would go to (the
/// last-focused; any, before the first focus event).
fn menu_push_accepted(
    caller: &str,
    caller_focused: bool,
    any_document_focused: bool,
    last_focused: Option<&str>,
) -> bool {
    caller_focused || (!any_document_focused && last_focused.is_none_or(|last| last == caller))
}

/// What [`menu_push_accepted`] decides from, for a push from `window`:
/// whether it has focus, whether any document window does, and the
/// last-focused document window.
fn menu_push_facts(
    app: &tauri::AppHandle,
    window: &tauri::WebviewWindow,
) -> (bool, bool, Option<String>) {
    let focused = window.is_focused().unwrap_or(false);
    let any_document_focused = app
        .webview_windows()
        .into_values()
        .any(|w| is_document_window_label(w.label()) && w.is_focused().unwrap_or(false));
    let last_focused = app
        .state::<Mutex<ActiveWindow>>()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .0
        .clone();
    (focused, any_document_focused, last_focused)
}

#[cfg(test)]
#[path = "menu_push_tests.rs"]
mod menu_push_tests;

/// What `sync_menu_state` drives on a native menu entry. A trait so the
/// mapping from the pushed maps to the entries is testable without a
/// running shell.
trait MenuSwitch {
    fn switch_enabled(&self, value: bool);
}

/// An entry that also carries a check mark.
trait CheckSwitch: MenuSwitch {
    fn switch_checked(&self, value: bool);
}

impl MenuSwitch for MenuItem<tauri::Wry> {
    fn switch_enabled(&self, value: bool) {
        let _ = self.set_enabled(value);
    }
}

impl MenuSwitch for CheckMenuItem<tauri::Wry> {
    fn switch_enabled(&self, value: bool) {
        let _ = self.set_enabled(value);
    }
}

impl CheckSwitch for CheckMenuItem<tauri::Wry> {
    fn switch_checked(&self, value: bool) {
        let _ = self.set_checked(value);
    }
}

impl MenuSwitch for tauri::menu::Submenu<tauri::Wry> {
    fn switch_enabled(&self, value: bool) {
        let _ = self.set_enabled(value);
    }
}

/// Apply the pushed check marks to the check items (an id with no check
/// item is ignored).
fn apply_checked<C: CheckSwitch>(checks: &HashMap<String, C>, checked: &HashMap<String, bool>) {
    for (id, value) in checked {
        if let Some(item) = checks.get(id) {
            item.switch_checked(*value);
        }
    }
}

/// Apply the pushed enabled states: the Open Recent submenu by its
/// reserved id, then a check item, then a plain item; an id in none of
/// them is ignored.
fn apply_enabled<C: MenuSwitch, I: MenuSwitch, S: MenuSwitch>(
    checks: &HashMap<String, C>,
    items: &HashMap<String, I>,
    recent: Option<&S>,
    enabled: &HashMap<String, bool>,
) {
    for (id, value) in enabled {
        if id == "submenu:open-recent" {
            if let Some(submenu) = recent {
                submenu.switch_enabled(*value);
            }
        } else if let Some(item) = checks.get(id) {
            item.switch_enabled(*value);
        } else if let Some(item) = items.get(id) {
            item.switch_enabled(*value);
        }
    }
}

#[cfg(test)]
#[path = "menu_state_tests.rs"]
mod menu_state_tests;

/// Reflect webview state into the native menu bar: `checked` drives check
/// marks (active tool radio group, Axes/Guides, open panes); `enabled` gates
/// selection-dependent items (Group, Explode, …). Unknown ids are ignored so
/// the webview can stay ahead of the shell.
///
/// There is one menu bar and many document windows, so only the focused
/// window's push may win — a background window whose state changes (or whose
/// sync races a focus switch) must not repaint the foreground window's menu.
/// Pushes are accepted from an unfocused window only while NO document window
/// has focus (the startup sync, before the first focus event lands).
#[tauri::command]
fn sync_menu_state(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    checked: HashMap<String, bool>,
    enabled: HashMap<String, bool>,
    // Lane C (docs/design/v1.1-cycle.md): "Undo Push/Pull" / "Redo Move" —
    // the top undo/redo entry's label, derived from `Scene::
    // history_entries_json`. Reaches only items registered in `guard.items`
    // (edit-undo/edit-redo, via `gated_item` — see their construction
    // above) since `MenuItem::set_text` isn't offered on a `CheckMenuItem`.
    text: HashMap<String, String>,
) -> Result<(), String> {
    // With no document window focused, accept only the window menu events
    // would be routed to (the last-focused one) — otherwise any background
    // window's async state change repaints the shared menu for a window
    // that won't receive the resulting actions. Before any focus event has
    // landed (startup), every push is welcome.
    let (focused, any_document_focused, last_focused) = menu_push_facts(&app, &window);
    if !menu_push_accepted(
        window.label(),
        focused,
        any_document_focused,
        last_focused.as_deref(),
    ) {
        return Ok(());
    }
    let state = app.state::<Mutex<MenuHandles>>();
    let guard = state.lock().map_err(|e| e.to_string())?;
    apply_checked(&guard.checks, &checked);
    // A submenu is in neither handle map: Open Recent is held by
    // `RecentState` so its entries can be rebuilt in place.
    let recent = app.state::<Mutex<RecentState>>();
    let recent = recent.lock().ok();
    apply_enabled(
        &guard.checks,
        &guard.items,
        recent.as_ref().map(|r| &r.submenu),
        &enabled,
    );
    // "More plugin commands…" is greyed with Window > Plugins.
    if let (Some(&on), Some(more)) = (
        enabled.get("win-plugins"),
        guard.items.get("win-more-plugin-commands"),
    ) {
        let _ = more.set_enabled(on);
    }
    for (id, value) in &text {
        if let Some(item) = guard.items.get(id) {
            let _ = item.set_text(value);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Autosave / crash-recovery store.
//
// One snapshot pair per document window in the app config dir:
// recovery-<label>.hew (geometry bytes, the same format scene.save()
// produces) and recovery-<label>.json (the RecoveryMeta JSON). Metadata is
// untrusted; claiming it can never grant a new filesystem permission. The un-suffixed
// "recovery.hew"/"recovery.json" pair is the pre-multi-window legacy name,
// listed under the reserved slot name "legacy".
//
// Lifecycle: `recovery_list` enumerates every snapshot no window holds at
// startup (the `main` window offers them all — with N crashed documents all N
// are recoverable, one per window); `recovery_claim` reads one without
// touching it; `recovery_adopt`, sent once that snapshot has loaded, gives it
// to the claiming window, RENAMING its files to that window's slot when it is
// free; `recovery_clear` drops only the snapshot the calling window wrote or
// adopted (after a successful save — one window's save must never destroy a
// sibling window's snapshot); `recovery_discard_all` is the startup dialog's
// explicit "Discard All". [`OwnedSlots`] is what keeps a window to its own.
// ---------------------------------------------------------------------------

/// Reserved slot name for the legacy un-suffixed snapshot pair.
const LEGACY_SLOT: &str = "legacy";

/// Only labels generated for document windows, their deferred side-slots,
/// and the legacy pair may be addressed through recovery commands.
fn valid_recovery_slot(slot: &str) -> bool {
    if slot == LEGACY_SLOT {
        return true;
    }
    let number = |digits: &str, least: u32| {
        digits.bytes().all(|c| c.is_ascii_digit())
            && digits.parse::<u32>().is_ok_and(|n| n >= least)
    };
    let label = match slot.split_once("-deferred") {
        None => slot,
        Some((label, "")) => label,
        Some((label, rest)) if rest.strip_prefix('-').is_some_and(|n| number(n, 2)) => label,
        Some(_) => return false,
    };
    label == "main"
        || label
            .strip_prefix("main-")
            .is_some_and(|digits| number(digits, 1))
}

/// Keep a recovered document bound to its path only when native state already
/// permits writing that path. Everything else recovers as an unsaved document
/// and uses the normal Save As picker; metadata is never an authorization source.
fn recovery_meta_for_approved_paths(
    meta: Option<String>,
    approved: &ApprovedPaths,
) -> Option<String> {
    let meta = meta?;
    let mut value: serde_json::Value = serde_json::from_str(&meta).ok()?;
    let object = value.as_object_mut()?;
    let path_approved = object
        .get("path")
        .and_then(serde_json::Value::as_str)
        .and_then(|path| canonical_or_synthesized(Path::new(path)))
        .is_some_and(|path| approved.write_files.contains(&path));
    if path_approved {
        return Some(meta);
    }
    object.insert("path".into(), serde_json::Value::Null);
    serde_json::to_string(&value).ok()
}

/// [`recovery_meta_for_approved_paths`], plus whether it took a path away.
fn claimed_recovery_meta(meta: Option<String>, approved: &ApprovedPaths) -> (Option<String>, bool) {
    let had_path = recovery_meta_has_path(meta.as_deref());
    let meta = recovery_meta_for_approved_paths(meta, approved);
    let withheld = had_path && !recovery_meta_has_path(meta.as_deref());
    (meta, withheld)
}

fn recovery_meta_has_path(meta: Option<&str>) -> bool {
    meta.and_then(|meta| serde_json::from_str::<serde_json::Value>(meta).ok())
        .is_some_and(|value| value["path"].is_string())
}

/// The `.hew`/`.json` file pair backing a snapshot slot. Pure path mapping —
/// no filesystem access (unit-tested below).
fn slot_paths(config_dir: &Path, slot: &str) -> (PathBuf, PathBuf) {
    if slot == LEGACY_SLOT {
        (
            config_dir.join("recovery.hew"),
            config_dir.join("recovery.json"),
        )
    } else {
        (
            config_dir.join(format!("recovery-{slot}.hew")),
            config_dir.join(format!("recovery-{slot}.json")),
        )
    }
}

/// The `.skpsrc` companion of a snapshot slot: the `.skp` source bytes a
/// SketchUp document saves back onto (see the `Scene` source in wasm-api).
/// Written only when it changes, so unlike the pair it is not part of every
/// autosave. Pure path mapping, derived from the slot's `.hew` path.
fn slot_source_path(hew_path: &Path) -> PathBuf {
    hew_path.with_extension("skpsrc")
}

/// The slot name for a snapshot `.hew` filename, or None for non-snapshots.
/// Pure (unit-tested below).
fn slot_of_filename(name: &str) -> Option<String> {
    if name == "recovery.hew" {
        return Some(LEGACY_SLOT.to_string());
    }
    let label = name.strip_prefix("recovery-")?.strip_suffix(".hew")?;
    // Never let a stray file alias the reserved legacy slot.
    if label == LEGACY_SLOT || !valid_recovery_slot(label) {
        return None;
    }
    Some(label.to_string())
}

/// The numeric suffix a document-window slot name implies for the window
/// counter: "main" → 1, "main-7" / "main-7-deferred" → 7, anything else →
/// None. Pure (unit-tested below). Used to seed [`WindowCounter`] past every
/// slot left by a crashed session, so a fresh window gets its own label's
/// slot rather than a side-slot.
fn main_slot_suffix(slot: &str) -> Option<u32> {
    if slot == "main" {
        return Some(1);
    }
    let rest = slot.strip_prefix("main-")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse().ok()
}

/// The highest window-counter value implied by snapshot slots on disk (≥ 1).
fn seed_window_counter(config_dir: Option<&Path>) -> u32 {
    let mut max = 1;
    let Some(dir) = config_dir else { return max };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return max;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(String::from) else {
            continue;
        };
        if let Some(n) = slot_of_filename(&name)
            .as_deref()
            .and_then(main_slot_suffix)
        {
            max = max.max(n);
        }
    }
    max
}

/// One recoverable snapshot as listed at startup. `meta` is the RecoveryMeta
/// JSON when its sidecar file is readable; a snapshot whose sidecar was lost
/// (crash between the pair's writes on an old build) is still listed — the
/// geometry is recoverable even if the display name is not.
#[derive(serde::Serialize)]
struct RecoveryEntry {
    slot: String,
    meta: Option<String>,
    modified_ms: u64,
}

/// Payload returned by `recovery_claim`.
#[derive(serde::Serialize)]
struct RecoveryPayload {
    contents: Vec<u8>,
    meta: Option<String>,
    modified_ms: u64,
    /// The snapshot named an original file that this session may not write,
    /// so `meta` carries no path and the app has to say why.
    path_withheld: bool,
}

/// Persist a recovery snapshot, overwriting any previous one from the same
/// window. Snapshots are namespaced per window label so concurrent document
/// windows don't clobber each other's autosaves. Both files are written
/// atomically (temp + rename), sidecar first, so a crash mid-write — this
/// feature's operating condition — can never pair new bytes with stale meta:
/// the `.hew` rename is the commit point and its sidecar is already current.
#[tauri::command]
fn recovery_write(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    request: tauri::ipc::Request<'_>,
) -> Result<(), String> {
    // Raw IPC body (a JSON byte array costs about four bytes of IPC per
    // snapshot byte and stalls the webview for seconds on a large model);
    // the sidecar rides percent-encoded in the `meta` header.
    let meta = request
        .headers()
        .get("meta")
        .ok_or_else(|| "recovery_write: missing meta header".to_owned())?
        .to_str()
        .map_err(|_| "recovery_write: meta header is not valid ASCII".to_owned())?;
    let meta = percent_decode(meta)?;
    let contents = match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) => bytes,
        tauri::ipc::InvokeBody::Json(_) => {
            return Err("recovery_write expects a raw byte body".to_owned());
        }
    };
    let Some(config_dir) = app.path().app_config_dir().ok() else {
        return Err("could not resolve app config dir".into());
    };
    let drop_source = request.headers().contains_key("drop-source");
    std::fs::create_dir_all(&config_dir).map_err(|e| e.to_string())?;
    let slot = own_writing_slot(&app, &config_dir, window.label())?;
    let (hew_path, json_path) = slot_paths(&config_dir, &slot);
    store_snapshot(
        &hew_path,
        &json_path,
        meta.as_bytes(),
        contents,
        drop_source,
    )
}

/// Write a snapshot and its sidecar into a slot's files, then, with
/// `drop_source`, remove the slot's `.skp` source.
fn store_snapshot(
    hew_path: &Path,
    json_path: &Path,
    meta: &[u8],
    contents: &[u8],
    drop_source: bool,
) -> Result<(), String> {
    write_atomic(json_path, meta).map_err(|e| e.to_string())?;
    write_atomic(hew_path, contents).map_err(|e| e.to_string())?;
    // Only after the snapshot is in: until then the source belongs to the
    // older one.
    if drop_source {
        match std::fs::remove_file(slot_source_path(hew_path)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
    }
    Ok(())
}

/// [`writing_slot`] against the app's [`OwnedSlots`].
fn own_writing_slot(
    app: &tauri::AppHandle,
    config_dir: &Path,
    label: &str,
) -> Result<String, String> {
    let owned = app.state::<Mutex<OwnedSlots>>();
    let mut owned = owned.lock().map_err(|e| e.to_string())?;
    Ok(writing_slot(config_dir, &mut owned, label))
}

/// Persist the `.skp` source of the calling window's document beside its
/// snapshot (raw IPC body, atomic). Sources are tens to hundreds of MB, so
/// this is called only when the source changes, never per autosave.
#[tauri::command]
fn recovery_source_write(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    request: tauri::ipc::Request<'_>,
) -> Result<(), String> {
    let bytes = match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) => bytes,
        tauri::ipc::InvokeBody::Json(_) => {
            return Err("recovery_source_write expects a raw byte body".to_owned());
        }
    };
    let Some(config_dir) = app.path().app_config_dir().ok() else {
        return Err("could not resolve app config dir".into());
    };
    std::fs::create_dir_all(&config_dir).map_err(|e| e.to_string())?;
    let slot = own_writing_slot(&app, &config_dir, window.label())?;
    let (hew_path, _) = slot_paths(&config_dir, &slot);
    write_atomic(&slot_source_path(&hew_path), bytes).map_err(|e| e.to_string())
}

/// Remove the calling window's `.skp` source companion (no-op if none).
#[tauri::command]
fn recovery_source_clear(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<(), String> {
    let Some(config_dir) = app.path().app_config_dir().ok() else {
        return Ok(());
    };
    let owned = app.state::<Mutex<OwnedSlots>>();
    let owned = owned.lock().map_err(|e| e.to_string())?;
    if let Some(slot) = owned.0.get(window.label()) {
        let (hew_path, _) = slot_paths(&config_dir, slot);
        let _ = std::fs::remove_file(slot_source_path(&hew_path));
    }
    Ok(())
}

/// Read the `.skp` source companion of `slot` as a raw response. Errors when
/// there is none (the caller treats that as "no source"). Called before
/// `recovery_adopt`, which re-homes the slot's files.
#[tauri::command]
fn recovery_source_read(
    app: tauri::AppHandle,
    slot: String,
) -> Result<tauri::ipc::Response, String> {
    if !valid_recovery_slot(&slot) {
        return Err(format!("recovery_source_read: invalid slot {slot:?}"));
    }
    let config_dir = app
        .path()
        .app_config_dir()
        .map_err(|_| "could not resolve app config dir".to_owned())?;
    let (hew_path, _) = slot_paths(&config_dir, &slot);
    let path = slot_source_path(&hew_path);
    let bytes =
        std::fs::read(&path).map_err(|e| format!("no recovery source for {slot:?}: {e}"))?;
    Ok(tauri::ipc::Response::new(bytes))
}

/// Enumerate every recovery snapshot no window holds (all window labels +
/// legacy), newest first. Called by the `main` window at startup to offer
/// recovery of every crashed document, not just the newest one.
#[tauri::command]
fn recovery_list(app: tauri::AppHandle) -> Vec<RecoveryEntry> {
    let Ok(config_dir) = app.path().app_config_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&config_dir) else {
        return Vec::new();
    };
    let mut result: Vec<RecoveryEntry> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(slot) = slot_of_filename(name) else {
            continue;
        };
        let modified_ms = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let meta = std::fs::read_to_string(path.with_extension("json")).ok();
        result.push(RecoveryEntry {
            slot,
            meta,
            modified_ms,
        });
    }
    result.sort_by_key(|e| std::cmp::Reverse(e.modified_ms));
    // An open window's own autosave is not crash work.
    if let Ok(owned) = app.state::<Mutex<OwnedSlots>>().lock() {
        result.retain(|e| !owned.holds(&e.slot));
    }
    result
}

/// Read the snapshot in `slot` for the calling window. Nothing moves and the
/// window does not come to hold it: a snapshot the app cannot load (written
/// by a newer build, or damaged) must still be there afterwards. See
/// [`recovery_adopt`].
/// An original file path is retained only when native state already approves
/// writing it (for example, a persisted recent). Other snapshots recover as
/// unsaved documents without granting file access.
#[tauri::command]
fn recovery_claim(app: tauri::AppHandle, slot: String) -> Option<RecoveryPayload> {
    if !valid_recovery_slot(&slot) {
        return None;
    }
    let config_dir = app.path().app_config_dir().ok()?;
    let (src_hew, src_json) = slot_paths(&config_dir, &slot);
    let modified_ms = std::fs::metadata(&src_hew)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let contents = std::fs::read(&src_hew).ok()?;
    // The sidecar may be missing (torn write on an old build) — the
    // geometry alone is still worth recovering.
    let (meta, path_withheld) = {
        let approved = app.state::<Mutex<ApprovedPaths>>();
        let approved = approved.lock().ok()?;
        claimed_recovery_meta(std::fs::read_to_string(&src_json).ok(), &approved)
    };
    Some(RecoveryPayload {
        contents,
        meta,
        modified_ms,
        path_withheld,
    })
}

/// Re-home the snapshot in `slot` to the calling window, once the app has
/// loaded it, so the claimer's next autosave overwrites what it adopted.
#[tauri::command]
fn recovery_adopt(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    slot: String,
) -> Result<(), String> {
    if !valid_recovery_slot(&slot) {
        return Err(format!("recovery_adopt: invalid slot {slot:?}"));
    }
    let config_dir = app
        .path()
        .app_config_dir()
        .map_err(|_| "could not resolve app config dir".to_owned())?;
    let owned = app.state::<Mutex<OwnedSlots>>();
    let mut owned = owned.lock().map_err(|e| e.to_string())?;
    adopt_slot(&config_dir, &mut owned, &slot, window.label());
    Ok(())
}

/// Give window `label` the snapshot in `slot`: moved to the label's own slot
/// when that is free, held where it is when the label's slot has someone
/// else's snapshot in it. Nothing changes if the snapshot is gone or another
/// window holds it. What the window held before is superseded and removed.
fn adopt_slot(config_dir: &Path, owned: &mut OwnedSlots, slot: &str, label: &str) {
    if !slot_paths(config_dir, slot).0.exists() || owned.held_by_another(slot, label) {
        return;
    }
    let previous = owned.0.get(label).cloned();
    let label_taken =
        previous.as_deref() != Some(label) && slot_paths(config_dir, label).0.exists();
    let moved = !owned.held_by_another(label, label)
        && move_snapshot(config_dir, slot, label, label_taken)
        && (slot == label || !slot_paths(config_dir, slot).0.exists());
    let now = if moved { label } else { slot };
    if let Some(previous) = previous.filter(|previous| previous != now) {
        remove_slot(config_dir, &previous);
    }
    owned.0.insert(label.to_string(), now.to_string());
}

/// Move the snapshot files of `slot` to the slot of window `label`. The move
/// is skipped when that slot still holds someone else's undecided snapshot
/// (`label_taken`): it must never be clobbered. False when it was skipped
/// for that reason.
fn move_snapshot(config_dir: &Path, slot: &str, label: &str, label_taken: bool) -> bool {
    let (src_hew, src_json) = slot_paths(config_dir, slot);
    let (dst_hew, dst_json) = slot_paths(config_dir, label);
    if src_hew == dst_hew || !src_hew.exists() {
        return true;
    }
    if label_taken && dst_hew.exists() {
        return false;
    }
    remove_slot(config_dir, label);
    if std::fs::rename(&src_hew, &dst_hew).is_ok() {
        let _ = std::fs::rename(&src_json, &dst_json);
        let _ = std::fs::rename(slot_source_path(&src_hew), slot_source_path(&dst_hew));
    }
    true
}

/// Discard the snapshot the calling window holds, ignoring not-found errors.
/// Called after a successful Save/Save As — scoped so saving in one window
/// can never destroy a sibling window's autosave of a different, still-dirty
/// document, or a snapshot still waiting to be recovered.
#[tauri::command]
fn recovery_clear(app: tauri::AppHandle, window: tauri::WebviewWindow) -> Result<(), String> {
    clear_recovery_for_label(&app, window.label());
    Ok(())
}

/// [`recovery_clear`] by label — for the live API closing a window whose
/// webview no longer answers, so it cannot clear its own snapshot.
fn clear_recovery_for_label(app: &tauri::AppHandle, label: &str) {
    let Some(config_dir) = app.path().app_config_dir().ok() else {
        return;
    };
    if let Ok(mut owned) = app.state::<Mutex<OwnedSlots>>().lock() {
        clear_owned(&config_dir, &mut owned, label);
    }
}

/// Discard every recovery snapshot no window holds (all window labels +
/// legacy), ignoring not-found errors. Only the startup recovery dialog's
/// explicit "Discard All" calls this — the dialog listed those snapshots, so
/// the user declined each of them by name.
#[tauri::command]
fn recovery_discard_all(app: tauri::AppHandle) -> Result<(), String> {
    let Some(config_dir) = app.path().app_config_dir().ok() else {
        return Ok(());
    };
    let owned = app.state::<Mutex<OwnedSlots>>();
    let owned = owned.lock().map_err(|e| e.to_string())?;
    discard_unowned(&config_dir, &owned);
    Ok(())
}

fn discard_unowned(config_dir: &Path, owned: &OwnedSlots) {
    let Ok(entries) = std::fs::read_dir(config_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let is_recovery = name == "recovery.hew"
            || name == "recovery.json"
            || (name.starts_with("recovery-")
                && (name.ends_with(".hew")
                    || name.ends_with(".json")
                    || name.ends_with(".skpsrc")));
        let held = Path::new(name)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| owned.holds(stem.strip_prefix("recovery-").unwrap_or(LEGACY_SLOT)));
        if is_recovery && !held {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Take the recovery slot assigned to this window by `new_window` — returns
/// Some once for a recovery window's mount, then None. Every document page
/// asks this as it mounts, so it is also where a reloaded page lets go of the
/// snapshot the page before it held: that is crash work now.
#[tauri::command]
fn take_pending_recovery(app: tauri::AppHandle, window: tauri::WebviewWindow) -> Option<String> {
    if let Ok(mut owned) = app.state::<Mutex<OwnedSlots>>().lock() {
        owned.release(window.label());
    }
    app.state::<Mutex<PendingRecovery>>()
        .lock()
        .ok()?
        .0
        .remove(window.label())
}

// ---------------------------------------------------------------------------
// Diagnostic log — rolling file (docs/dev/DEVELOPMENT.md).
//
// One file in the app log dir: diagnostic.log. On rotation (size cap
// exceeded), it's renamed to diagnostic.1.log (replacing any prior backup)
// and a fresh diagnostic.log is started — one backup kept, kept simple.
// ---------------------------------------------------------------------------

/// Size cap (bytes) before `log_rotate` rolls `diagnostic.log` to `diagnostic.1.log`.
const LOG_ROTATE_BYTES: u64 = 10 * 1024 * 1024;

/// Append `lines` (already-formatted NDJSON, newline-terminated) to the
/// rolling diagnostic log file, creating the log dir/file if needed.
#[tauri::command]
fn log_append(app: tauri::AppHandle, lines: String) -> Result<(), String> {
    let Some(log_dir) = app.path().app_log_dir().ok() else {
        return Err("could not resolve app log dir".into());
    };
    std::fs::create_dir_all(&log_dir).map_err(|e| e.to_string())?;
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_dir.join("diagnostic.log"))
        .map_err(|e| e.to_string())?;
    file.write_all(lines.as_bytes())
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Rotate `diagnostic.log` to `diagnostic.1.log` (replacing any prior backup)
/// if it has grown past `LOG_ROTATE_BYTES`. No-op if the file is missing or
/// under the cap.
#[tauri::command]
fn log_rotate(app: tauri::AppHandle) -> Result<(), String> {
    let Some(log_dir) = app.path().app_log_dir().ok() else {
        return Err("could not resolve app log dir".into());
    };
    let current = log_dir.join("diagnostic.log");
    let Ok(metadata) = std::fs::metadata(&current) else {
        return Ok(()); // nothing to rotate yet
    };
    if metadata.len() <= LOG_ROTATE_BYTES {
        return Ok(());
    }
    let backup = log_dir.join("diagnostic.1.log");
    let _ = std::fs::remove_file(&backup);
    std::fs::rename(&current, &backup).map_err(|e| e.to_string())?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Auto-reproducer dump (docs/dev/DEVELOPMENT.md) — on a failure, the app
// bundles {recorded command stream + serialized .hew + diagnostic-log tail}
// into one JSON file under the app log dir, so "it broke" becomes "here is a
// model + an input log that reproduces it". See app/src/log/reproducerDump.ts.
// ---------------------------------------------------------------------------

/// Write a reproducer bundle (`contents`, already-serialized JSON) to
/// `<app_log_dir>/reproducers/<name>`, creating the directory if needed.
/// Returns the absolute path. `name` is restricted to a plain filename (no
/// path separators or `..`) since it crosses the invoke boundary from the
/// webview.
#[tauri::command]
fn reproducer_write(
    app: tauri::AppHandle,
    name: String,
    contents: String,
) -> Result<String, String> {
    if name.is_empty() || name.contains(['/', '\\']) || name.contains("..") {
        return Err("invalid reproducer file name".into());
    }
    let Some(log_dir) = app.path().app_log_dir().ok() else {
        return Err("could not resolve app log dir".into());
    };
    let dir = log_dir.join("reproducers");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(&name);
    std::fs::write(&path, contents).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

// ---------------------------------------------------------------------------
// Custom file-I/O commands, gated by the ApprovedPaths registry.
//
// These bypass the fs plugin so we need no fs capability entries — but
// app-defined commands also require no capability grant, which makes them
// reachable from ANY window's webview. Ungated, they would be arbitrary
// user-file read/write for a compromised webview; every path must therefore
// trace back to an explicit user gesture (dialog pick, file association,
// drag-drop, recents) recorded via the approve_* helpers.
// ---------------------------------------------------------------------------

/// Canonicalize a path for registry membership checks. Falls back to the
/// raw path when canonicalization fails (nonexistent file) — such paths can
/// still be approved for WRITE via their canonicalized parent + file name.
fn canonical_or_synthesized(path: &Path) -> Option<PathBuf> {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return Some(canon);
    }
    let parent = std::fs::canonicalize(path.parent()?).ok()?;
    Some(parent.join(path.file_name()?))
}

/// Record read (and optionally write) approval for a user-designated file.
fn approve_file<R: tauri::Runtime>(app: &tauri::AppHandle<R>, path: &Path, write: bool) {
    let Some(canon) = canonical_or_synthesized(path) else {
        return;
    };
    let state = app.state::<Mutex<ApprovedPaths>>();
    let Ok(mut approved) = state.lock() else {
        return;
    };
    approved.read_files.insert(canon.clone());
    if write {
        approved.write_files.insert(canon);
    }
}

/// Record read approval for a directory (listing + reading files in it and
/// one level below it). Called only for a picked COLLADA file, whose texture
/// scan reads siblings and `textures/`-style subfolders.
fn approve_dir_reads(app: &tauri::AppHandle, dir: &Path) {
    let Ok(canon) = std::fs::canonicalize(dir) else {
        return;
    };
    let state = app.state::<Mutex<ApprovedPaths>>();
    if let Ok(mut approved) = state.lock() {
        approved.read_dirs.insert(canon);
    };
}

/// Whether `path` may be read: itself approved (read or write), or inside an
/// approved directory (directly, or one subdirectory level below it).
fn read_allowed(app: &tauri::AppHandle, path: &Path) -> bool {
    let Ok(canon) = std::fs::canonicalize(path) else {
        return false;
    };
    let state = app.state::<Mutex<ApprovedPaths>>();
    let Ok(approved) = state.lock() else {
        return false;
    };
    if approved.read_files.contains(&canon) || approved.write_files.contains(&canon) {
        return true;
    }
    let mut dir = canon.parent();
    for _ in 0..2 {
        let Some(d) = dir else { break };
        if approved.read_dirs.contains(d) {
            return true;
        }
        dir = d.parent();
    }
    false
}

/// Whether `dir` may be listed: approved itself, or one level below an
/// approved directory (the import texture scan lists `<dir>/textures` etc.).
fn list_allowed(app: &tauri::AppHandle, dir: &Path) -> bool {
    let Ok(canon) = std::fs::canonicalize(dir) else {
        return false;
    };
    let state = app.state::<Mutex<ApprovedPaths>>();
    let Ok(approved) = state.lock() else {
        return false;
    };
    approved.read_dirs.contains(&canon)
        || canon
            .parent()
            .is_some_and(|p| approved.read_dirs.contains(p))
}

/// Return the approved canonical write target. Resolving it once also keeps
/// Save through a symlink aimed at its original target: renaming over the
/// symlink itself would change the link rather than the document it opened.
/// Approval comes from a save dialog, open pick, file association, drag-drop,
/// or the recents list.
fn write_allowed_target(app: &tauri::AppHandle, path: &Path) -> Option<PathBuf> {
    let canon = canonical_or_synthesized(path)?;
    let state = app.state::<Mutex<ApprovedPaths>>();
    let Ok(approved) = state.lock() else {
        return None;
    };
    approved.write_files.contains(&canon).then_some(canon)
}

/// Read a user-approved file and return its raw bytes.
///
/// Returns the bytes as a raw IPC response (`tauri::ipc::Response`) rather than
/// a `Vec<u8>`: a `Vec<u8>` return is marshalled as a JSON array of numbers,
/// which for a multi-megabyte model is a huge JSON string that blocks the
/// webview main thread while it parses. A raw response transfers the bytes as
/// an `ArrayBuffer` with no JSON round-trip. `Err` is still serialized and
/// rejects the JS promise, preserving the error contract.
#[tauri::command]
fn read_file(app: tauri::AppHandle, path: String) -> Result<tauri::ipc::Response, String> {
    if !read_allowed(&app, Path::new(&path)) {
        return Err(format!("read_file: {path:?} is not a user-approved path"));
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("read_file failed for {path:?}: {e}"))?;
    Ok(tauri::ipc::Response::new(bytes))
}

/// Write raw bytes to a user-approved file, creating or overwriting it.
#[tauri::command]
fn write_file(app: tauri::AppHandle, path: String, contents: Vec<u8>) -> Result<(), String> {
    let target = write_allowed_target(&app, Path::new(&path))
        .ok_or_else(|| format!("write_file: {path:?} is not a user-approved path"))?;
    write_document(&target, &contents).map_err(|e| format!("write_file failed for {path:?}: {e}"))
}

/// Percent-decode (the inverse of JS's `encodeURIComponent`) a string carried
/// in an IPC request header. Header values reach Rust through the same
/// ASCII/Latin-1-only `Headers` model the browser Fetch API uses, so a path
/// containing any non-ASCII character would arrive silently mangled (or, for
/// most non-Latin-1 text, outright corrupted — JS's `Headers` coerces to a
/// "byte string" by truncating each UTF-16 code unit) if sent raw; the caller
/// percent-encodes it first, and this undoes that.
fn percent_decode(s: &str) -> Result<String, String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s
                .get(i + 1..i + 3)
                .ok_or("percent_decode: truncated %XX escape")?;
            let byte = u8::from_str_radix(hex, 16)
                .map_err(|_| format!("percent_decode: invalid escape %{hex}"))?;
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "percent_decode: not valid UTF-8 after decoding".to_owned())
}

/// The raw-IPC-body twin of `write_file`, for a payload where `Vec<u8>` JSON
/// marshalling (roughly 4 bytes of IPC JSON per file byte — every byte
/// becomes a decimal number 0-255 plus a comma) would be prohibitively slow:
/// the Report Bug dialog's Save to file… writes exactly this way, and a
/// bundle carrying an imported model easily reaches hundreds of megabytes of
/// JSON for what's really a few hundred megabytes of bytes, which is what
/// hung the webview.
///
/// A raw-body invoke's argument position IS the byte buffer (see
/// `relay_client.rs::relay_put`, the same pattern), so the destination path
/// can't ride along as a normal argument — it comes in the `path` request
/// header instead, percent-encoded by the caller. Gated by the exact same
/// `write_allowed_target` approval check `write_file` uses, not a looser one: this
/// is still arbitrary-file-write from the webview's perspective if that
/// check were skipped or reimplemented more permissively.
#[tauri::command]
fn write_file_bytes(app: tauri::AppHandle, request: tauri::ipc::Request<'_>) -> Result<(), String> {
    let path_header = request
        .headers()
        .get("path")
        .ok_or_else(|| "write_file_bytes: missing path header".to_owned())?
        .to_str()
        .map_err(|_| "write_file_bytes: path header is not valid ASCII".to_owned())?;
    let path = percent_decode(path_header)?;

    let bytes = match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) => bytes,
        tauri::ipc::InvokeBody::Json(_) => {
            return Err("write_file_bytes expects a raw byte body".to_owned());
        }
    };

    let target = write_allowed_target(&app, Path::new(&path))
        .ok_or_else(|| format!("write_file_bytes: {path:?} is not a user-approved path"))?;
    write_document(&target, bytes).map_err(|e| format!("write_file_bytes failed for {path:?}: {e}"))
}

/// List the direct children of a user-approved directory, returning their
/// absolute paths. Only regular files are included (directories are omitted).
#[tauri::command]
fn list_dir(app: tauri::AppHandle, path: String) -> Result<Vec<String>, String> {
    if !list_allowed(&app, Path::new(&path)) {
        return Err(format!("list_dir: {path:?} is not a user-approved path"));
    }
    let entries =
        std::fs::read_dir(&path).map_err(|e| format!("list_dir failed for {path:?}: {e}"))?;
    let mut result = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            result.push(entry.path().to_string_lossy().to_string());
        }
    }
    Ok(result)
}

/// One filter row for the native pick dialogs.
#[derive(serde::Deserialize)]
struct DialogFilter {
    name: String,
    extensions: Vec<String>,
}

/// External texture lookup is needed only for COLLADA. Decide this from the
/// path returned by the native picker, never a renderer-supplied scope flag.
fn pick_needs_directory_reads(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("dae"))
}

/// Show the native open-file dialog and, when the user picks a file, record
/// its approval before returning the path. Approval happens HERE, at the
/// only place that knows a real dialog interaction occurred — the JS side
/// merely receives the already-approved path. `write` additionally approves
/// write-back (opening a .hew implies Save may later overwrite it);
/// A picked COLLADA file additionally approves sibling texture reads; other
/// formats approve only the selected file.
#[tauri::command]
async fn pick_open_path(
    app: tauri::AppHandle,
    filters: Vec<DialogFilter>,
    write: bool,
) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let mut dialog = app.dialog().file();
    for f in &filters {
        let exts: Vec<&str> = f.extensions.iter().map(String::as_str).collect();
        dialog = dialog.add_filter(&f.name, &exts);
    }
    // Blocking dialog off the event loop (the dialog plugin forbids its
    // blocking API on the main thread).
    let picked = tauri::async_runtime::spawn_blocking(move || dialog.blocking_pick_file())
        .await
        .ok()
        .flatten()?;
    let path = picked.into_path().ok()?;
    approve_file(&app, &path, write);
    if pick_needs_directory_reads(&path) {
        if let Some(dir) = path.parent() {
            approve_dir_reads(&app, dir);
        }
    }
    Some(path.to_string_lossy().into_owned())
}

/// The folder a save dialog should open in, when `directory` names one
/// that exists. No value, an empty one, a file, or a folder that is gone
/// gives `None`, and the dialog opens where it does today.
fn start_directory(directory: Option<&str>) -> Option<&Path> {
    let path = Path::new(directory?);
    path.is_dir().then_some(path)
}

/// Show the native save-file dialog and, when the user confirms a target,
/// record write approval before returning the path (same trust model as
/// `pick_open_path`). `directory` only sets where the dialog opens; the
/// path the user confirms is the one approved.
///
/// A dialog may append the extension to a name typed with it. That is
/// settled here, before approval (`save_panel::settle_typed_name`), so the
/// path approved is the path the webview writes.
#[tauri::command]
async fn pick_save_path(
    app: tauri::AppHandle,
    default_name: String,
    filters: Vec<DialogFilter>,
    directory: Option<String>,
) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let mut dialog = app.dialog().file().set_file_name(&default_name);
    if let Some(dir) = start_directory(directory.as_deref()) {
        dialog = dialog.set_directory(dir);
    }
    for f in &filters {
        let exts: Vec<&str> = f.extensions.iter().map(String::as_str).collect();
        dialog = dialog.add_filter(&f.name, &exts);
    }
    let picked = tauri::async_runtime::spawn_blocking(move || dialog.blocking_save_file())
        .await
        .ok()
        .flatten()?;
    let mut path = picked.into_path().ok()?;
    let extension = filters.first().and_then(|f| f.extensions.first());
    if let (Some(typed), Some(extension)) = (path.to_str(), extension) {
        path = save_panel::settle_typed_name(typed, extension, |p| Path::new(p).exists()).into();
    }
    approve_file(&app, &path, true);
    Some(path.to_string_lossy().into_owned())
}

/// Show the platform's save panel with the format list in it (and the
/// chosen format's options), and record write approval for the path the
/// user confirmed. `None` when canceled; an error when the panel could
/// not be shown, so the webview says so rather than treating it as a
/// cancel. The webview writes the bytes afterwards, since they depend on
/// the format picked.
#[tauri::command]
async fn pick_save_target(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    title: String,
    default_name: String,
    formats: Vec<save_panel::PanelFormat>,
    initial: String,
) -> Result<Option<save_panel::PanelResult>, String> {
    let initial = formats.iter().position(|f| f.id == initial).unwrap_or(0);
    let request = save_panel::PanelRequest {
        title,
        default_name,
        formats,
        initial,
    };
    let picked = tauri::async_runtime::spawn_blocking(move || save_panel::run(&window, request))
        .await
        .map_err(|e| e.to_string())??;
    if let Some(p) = &picked {
        approve_file(&app, Path::new(&p.path), true);
    }
    Ok(picked)
}

/// Record `path` as the document of window `label`, so a later open of the
/// same file focuses that window instead of minting another.
fn claim_pending_first<R: tauri::Runtime>(app: &tauri::AppHandle<R>, label: &str, path: &str) {
    if let Ok(mut paths) = app.state::<Mutex<DocumentPaths>>().lock() {
        paths
            .0
            .insert(label.to_string(), canonical_document_path(path));
    }
}

/// Take the first pending-open path (cold-start file association) — returns
/// Some once, then None on subsequent calls. The calling window claims the
/// path (see `DocumentPaths`) before anything else is done, and only then
/// are the remaining queued paths opened, in order, each in its own new
/// window (or by focusing the window that already holds it). Because the
/// claim precedes the opens and the opens run one after another, no second
/// open can land on the still-pristine first window.
#[tauri::command]
fn take_pending_open(app: tauri::AppHandle, window: tauri::WebviewWindow) -> Option<String> {
    let (first, rest) = {
        let state = app.state::<Mutex<PendingOpen>>();
        let mut guard = state.lock().ok()?;
        let first = take_pending_open_inner(&mut guard)?;
        (first, take_pending_rest(&mut guard))
    };
    claim_pending_first(&app, window.label(), &first);
    if !rest.is_empty() {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            for path in rest {
                // Errors (e.g. window creation failing) skip that file only.
                if let Err(e) = open_path_in_new_window(&app, &window, &path, false, None).await {
                    eprintln!("pending open of {path} failed: {e}");
                }
            }
        });
    }
    Some(first)
}

/// Mark the calling webview as ready to receive `menu-open-path` events.
/// Called once per window after its listener is registered; from then on,
/// file-association opens are delivered live instead of buffered.
#[tauri::command]
fn frontend_ready(app: tauri::AppHandle, window: tauri::WebviewWindow) {
    if let Ok(mut ready) = app.state::<Mutex<ReadyWindows>>().lock() {
        ready.0.insert(window.label().to_string());
    }
    // Its live bridge is listening by now: tell it its document's id.
    if is_document_window_label(window.label()) {
        live_router::emit_document_id(&app, window.label());
    }
}
/// Whether a window label names a DOCUMENT window — the windows that hold a
/// model and can receive menu actions, file opens, and library actions.
/// The settings window, the library browser window, the update window and
/// the about window are auxiliary: they must never be the "active document"
/// target, never appear in the Window menu's focus list, and never absorb a
/// routed open.
fn is_document_window_label(label: &str) -> bool {
    label != "settings" && label != "library" && label != "update" && label != "about"
}

/// The shortest the Settings window is ever made, in points.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const AUX_FIT_FLOOR: f64 = 240.0;
/// The least room under the Hew window that is worth capping to.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const AUX_FIT_USABLE: f64 = 360.0;

/// The height of the Settings window's frame for a pane that needs
/// `content_height`, and whether it was capped. `room_*` is the distance
/// from the top edge of the window's frame down to that bottom edge;
/// `chrome` is the frame height minus the content height.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn fit_height(
    content_height: f64,
    chrome: f64,
    room_to_document: Option<f64>,
    room_to_screen: f64,
) -> (f64, bool) {
    let limit = match room_to_document {
        Some(room) if room >= AUX_FIT_USABLE => room.min(room_to_screen),
        _ => room_to_screen,
    };
    let wanted = content_height + chrome;
    let height = wanted.min(limit).max(AUX_FIT_FLOOR);
    (height, wanted > height)
}

/// What the menu handler does with an item picked while an auxiliary
/// window is focused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AuxRoute {
    /// Dropped, as most document commands are.
    Drop,
    /// Handled by the arms for an auxiliary window or by the shell.
    AsToday,
    /// Sent to the active document window as `menu-action`; `focus`
    /// brings that window forward first.
    Document { focus: bool },
}

fn aux_menu_route(id: &str) -> AuxRoute {
    match id {
        // Items the shell handles, or the auxiliary window's own arms take.
        "app-about"
        | "app-settings"
        | "app-check-updates"
        | "file-new"
        | "file-open"
        | "file-close"
        | "edit-cut"
        | "edit-copy"
        | "edit-paste"
        | "edit-select-all"
        | "recent-clear"
        | "win-library"
        | "win-plugins"
        | "win-more-plugin-commands" => AuxRoute::AsToday,
        _ if id.starts_with("recent:") || id.starts_with("win-focus:") => AuxRoute::AsToday,
        // Help items act on the Hew window, which comes forward first.
        "help-report-bug" | "help-sent-reports" | "win-debug-log" => {
            AuxRoute::Document { focus: true }
        }
        "help-guide" => AuxRoute::Document { focus: false },
        _ => AuxRoute::Drop,
    }
}

/// Whether the window `caller_label` may have `action` run in the active
/// document window.
fn document_action_allowed(caller_label: &str, action: &str) -> bool {
    matches!(caller_label, "about" | "settings") && matches!(action, "report-bug" | "sent-reports")
}

/// Opens the About window, or brings the open one forward. Opened from the
/// app menu (macOS), so it runs on the menu's thread like `focus_window_by_label`.
fn open_about_window(app: &tauri::AppHandle) -> Result<(), String> {
    if let Some(existing) = app.get_webview_window("about") {
        let _ = existing.unminimize();
        return existing.set_focus().map_err(|e| e.to_string());
    }
    let title = current_menu_labels(app).get("window:about").to_string();
    tauri::WebviewWindowBuilder::new(
        app,
        "about",
        tauri::WebviewUrl::App("index.html#about".into()),
    )
    .title(title)
    .inner_size(340.0, 420.0)
    .center()
    .resizable(false)
    .minimizable(false)
    .maximizable(false)
    .build()
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Runs a Help item that the About window asked for in the active document
/// window (M31). The About window stays open. `Ok(false)` when there is no
/// document window.
#[tauri::command]
fn open_in_document(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    action: String,
) -> Result<bool, String> {
    if !document_action_allowed(window.label(), &action) {
        return Err(format!("{} may not ask for {action}", window.label()));
    }
    let Some(target) = active_document_window(&app) else {
        return Ok(false);
    };
    let _ = target.unminimize();
    target.set_focus().map_err(|e| e.to_string())?;
    app.emit_to(target.label(), "menu-action", action)
        .map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(test)]
#[path = "aux_window_tests.rs"]
mod aux_window_tests;

/// The document window menu/open events should land in: the focused
/// non-settings window, else the most recently focused one that still
/// exists, else `main`, else any document window.
fn active_document_window<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Option<tauri::WebviewWindow<R>> {
    let windows = app.webview_windows();
    if let Some(w) = windows
        .values()
        .find(|w| is_document_window_label(w.label()) && w.is_focused().unwrap_or(false))
    {
        return Some(w.clone());
    }
    // `ActiveWindow` is managed in `setup`, so a caller that runs before
    // setup (a second launch, see `handle_second_launch`) must not panic.
    if let Some(state) = app.try_state::<Mutex<ActiveWindow>>() {
        if let Ok(active) = state.lock() {
            if let Some(label) = active.0.as_deref() {
                if let Some(w) = windows.get(label) {
                    return Some(w.clone());
                }
            }
        }
    }
    windows.get("main").cloned().or_else(|| {
        windows
            .values()
            .find(|w| is_document_window_label(w.label()))
            .cloned()
    })
}

/// Emit an event to exactly one document window (see
/// `active_document_window`). Never broadcasts: `app.emit` reaches every
/// window-scoped listener, so a broadcast Undo/Delete/Open would mutate
/// every open document at once. With no document window alive the event is
/// dropped — there is nothing meaningful to apply it to.
fn emit_to_active<R: tauri::Runtime>(app: &tauri::AppHandle<R>, event: &str, payload: &str) {
    if let Some(w) = active_document_window(app) {
        let _ = app.emit_to(w.label(), event, payload);
    }
}

/// Route a file-association/second-instance open: approve the path (it came
/// from the OS on the user's behalf), then deliver it live if the window it
/// would target has its listener registered, else buffer it for a mount-time
/// poll. The readiness check is on the TARGET window, not "any window" — a
/// freshly created File ▸ New window can be focused before its listener
/// exists, and an event emitted at it would vanish. The buffer is only ever
/// written before setup has finished (always) or while the target window
/// has no listener yet; every path is kept, in order, and the first
/// window's poll takes the front one and opens the rest (see
/// `take_pending_open`). Once the target is ready the buffer is no longer
/// touched, so it cannot go stale and leak into a later File ▸ New window.
fn deliver_open<R: tauri::Runtime>(app: &tauri::AppHandle<R>, path: &str) {
    // Cold start: the macOS "open document" Apple event (or a racing
    // second-instance open) can arrive BEFORE `setup` has managed the rest
    // of the app state, so none of it can be consulted yet. Buffer the path
    // — the buffer itself is managed on the builder — and let `setup`
    // approve it; the first window's mount-time poll then opens it. The
    // buffer lock is held across the check so it pairs with `setup`.
    {
        let pending_state = app.state::<Mutex<PendingOpen>>();
        let Ok(mut pending) = pending_state.lock() else {
            return;
        };
        if app.try_state::<Mutex<WindowMenuState>>().is_none() {
            if !pending.0.iter().any(|p| p == path) {
                pending.0.push(path.to_string());
            }
            return;
        }
    }
    // Already open in some window (a second double-click on the same file
    // in Finder/Explorer, say)? Focus it — never a second copy.
    if let Some(label) = window_label_for_path(app, path) {
        let _ = focus_window_by_label(app, &label);
        return;
    }
    approve_file(app, Path::new(path), true);
    let target_ready = active_document_window(app).is_some_and(|w| {
        app.state::<Mutex<ReadyWindows>>()
            .lock()
            .map(|r| r.0.contains(w.label()))
            .unwrap_or(false)
    });
    if target_ready {
        emit_to_active(app, "menu-open-path", path);
    } else if let Ok(mut guard) = app.state::<Mutex<PendingOpen>>().lock() {
        if !guard.0.iter().any(|p| p == path) {
            guard.0.push(path.to_string());
        }
    }
}

/// Pop the front (first-arrived) pending path; the rest stay queued.
fn take_pending_open_inner(pending: &mut PendingOpen) -> Option<String> {
    if pending.0.is_empty() {
        None
    } else {
        Some(pending.0.remove(0))
    }
}

/// Drain whatever is still queued, in order.
fn take_pending_rest(pending: &mut PendingOpen) -> Vec<String> {
    std::mem::take(&mut pending.0)
}

/// Seed the cold-start argv files at the front of the queue, in order,
/// skipping any exact path already queued or repeated.
fn seed_pending_open(pending: &mut PendingOpen, argv_paths: Vec<String>) {
    let mut fresh: Vec<String> = Vec::new();
    for p in argv_paths {
        if !pending.0.contains(&p) && !fresh.contains(&p) {
            fresh.push(p);
        }
    }
    pending.0.splice(0..0, fresh);
}

/// A relative path from a launch is relative to THAT launch's working
/// directory. Join only: no canonicalize, no filesystem access.
fn resolve_launch_path(path: &str, cwd: &Path) -> String {
    let p = Path::new(path);
    if p.is_absolute() {
        path.to_string()
    } else {
        cwd.join(p).to_string_lossy().into_owned()
    }
}

/// Every document argument after argv[0], in order, each resolved
/// against `cwd`.
fn launch_document_paths(args: &[String], cwd: &Path) -> Vec<String> {
    args.iter()
        .skip(1)
        .filter(|a| is_document_name(a))
        .map(|p| resolve_launch_path(p, cwd))
        .collect()
}

/// Decide how one launch's document paths are routed. Before setup every
/// path goes through `deliver` (it buffers them all) and `open_rest` is not
/// called. After setup only the first goes through `deliver`, and the
/// remaining paths, in order, go to `open_rest` exactly once (not at all
/// when there are none): one window per file.
fn route_launch_paths(
    setup_done: bool,
    paths: Vec<String>,
    mut deliver: impl FnMut(&str),
    open_rest: impl FnOnce(Vec<String>),
) {
    if !setup_done {
        for p in &paths {
            deliver(p);
        }
        return;
    }
    let mut iter = paths.into_iter();
    if let Some(first) = iter.next() {
        deliver(&first);
    }
    let rest: Vec<String> = iter.collect();
    if !rest.is_empty() {
        open_rest(rest);
    }
}

/// Atomically decide whether a second launch's paths are buffered because
/// setup is still pending: read the setup flag UNDER the pending lock and
/// enqueue under the same lock. Returns true when every path was buffered.
fn buffer_if_setup_pending(
    pending: &Mutex<PendingOpen>,
    setup_done: impl Fn() -> bool,
    paths: &[String],
) -> bool {
    let Ok(mut guard) = pending.lock() else {
        return false;
    };
    if setup_done() {
        return false;
    }
    for p in paths {
        if !guard.0.iter().any(|q| q == p) {
            guard.0.push(p.clone());
        }
    }
    true
}

/// Open each path in its own new window, anchored on the active document
/// window (each path approved first). With no document window to anchor on,
/// fall back to `deliver_open` for each.
fn open_launch_rest(app: &tauri::AppHandle, rest: Vec<String>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        for path in rest {
            match active_document_window(&app) {
                Some(window) => {
                    approve_file(&app, Path::new(&path), true);
                    if let Err(e) = open_path_in_new_window(&app, &window, &path, false, None).await
                    {
                        eprintln!("second-launch open of {path} failed: {e}");
                    }
                }
                None => deliver_open(&app, &path),
            }
        }
    });
}

/// A second launch joined this running instance: route its file argument
/// (resolved against that launch's cwd), then raise the active document
/// window.
fn handle_second_launch<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    args: &[String],
    cwd: &Path,
    open_rest: impl FnOnce(Vec<String>),
) {
    if args.iter().skip(1).any(|a| is_package_name(a)) {
        plugins::package_notice::announce(app);
    }
    let paths = launch_document_paths(args, cwd);
    let buffered = buffer_if_setup_pending(
        &app.state::<Mutex<PendingOpen>>(),
        || app.try_state::<Mutex<WindowMenuState>>().is_some(),
        &paths,
    );
    // Buffered: the first window's poll opens them and setup approves them.
    // Otherwise setup is done for good (the flag never un-sets).
    if !buffered {
        route_launch_paths(true, paths, |p| deliver_open(app, p), open_rest);
    }
    // This callback can run while `setup` is still going (the plugin's
    // listener is up from plugin init). Until `WindowMenuState` exists there
    // is no window to raise: the first window shows itself at setup, and
    // the buffered path is picked up by its mount-time poll.
    if app.try_state::<Mutex<WindowMenuState>>().is_none() {
        return;
    }
    if let Some(w) = active_document_window(app) {
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Open (or focus) the Settings window. Lives here rather than in the
/// webview so the capability set needs no window-creation grants — a
/// compromised webview must not be able to mint windows (new document
/// windows are likewise created by the `new_window` command).
///
/// The window is created hidden and placed; its first
/// [`fit_settings_window`] sets the height and shows it, and
/// [`SETTINGS_SHOW_FALLBACK`] shows it as placed if no fit arrives.
///
/// `async` is load-bearing: a synchronous command deadlocks WebView2 creation
/// on Windows and yields a zombie window — see the note on [`new_window`].
#[tauri::command]
async fn open_settings_window(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(existing) = app.get_webview_window("settings") {
        // A window still hidden may get no fit at all (the app was hidden
        // before its first one), so choosing Settings again shows it.
        if !existing.is_visible().map_err(|e| e.to_string())? {
            existing.show().map_err(|e| e.to_string())?;
        }
        existing.set_focus().map_err(|e| e.to_string())?;
        return Ok(());
    }
    // Not resizable: the height follows the pane (`fit_settings_window`).
    let title = current_menu_labels(&app).get("window:settings").to_string();
    let window = tauri::WebviewWindowBuilder::new(
        &app,
        "settings",
        tauri::WebviewUrl::App("index.html#settings".into()),
    )
    .title(title)
    .inner_size(760.0, 520.0)
    .resizable(false)
    .visible(false)
    .minimizable(false)
    .maximizable(false)
    .build()
    .map_err(|e| e.to_string())?;
    // Queued ahead of any fit, which needs the webview to have loaded.
    #[cfg(target_os = "macos")]
    {
        let (handle, placed) = (app.clone(), window.clone());
        app.run_on_main_thread(move || place_settings_window(&handle, &placed))
            .map_err(|e| e.to_string())?;
    }
    std::thread::spawn(move || {
        std::thread::sleep(SETTINGS_SHOW_FALLBACK);
        let target = window.clone();
        let _ = window
            .app_handle()
            .run_on_main_thread(move || show_unfitted_settings(&target));
    });
    Ok(())
}

/// How long the Settings window waits for its first fit before it is shown.
const SETTINGS_SHOW_FALLBACK: std::time::Duration = std::time::Duration::from_secs(3);

/// Whether the fallback shows the Settings window, and whether it focuses
/// it. A visible window needs neither, a hidden app is not brought back, and
/// an app the person has switched away from keeps them where they are.
fn fallback_show(visible: bool, app_hidden: bool, app_active: bool) -> (bool, bool) {
    if visible || app_hidden {
        (false, false)
    } else {
        (true, app_active)
    }
}

/// Whether the app is hidden, and whether it is the active one. Main thread
/// only; off macOS a window is always shown and focused.
fn app_hidden_and_active() -> (bool, bool) {
    #[cfg(target_os = "macos")]
    if let Some(mtm) = objc2::MainThreadMarker::new() {
        let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
        return (app.isHidden(), app.isActive());
    }
    (false, true)
}

/// The fallback itself, for a window that got no fit. Main thread only.
fn show_unfitted_settings(window: &tauri::WebviewWindow) {
    // A window closed in the meantime answers with an error, and one opened
    // after it is a different window.
    let Ok(visible) = window.is_visible() else {
        return;
    };
    let (hidden, active) = app_hidden_and_active();
    let (show, focus) = fallback_show(visible, hidden, active);
    if show {
        let _ = window.show();
    }
    if focus {
        let _ = window.set_focus();
    }
}

/// How far below the top of the document window's frame the top of a new
/// Settings window's frame sits.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const SETTINGS_DROP: f64 = 72.0;

/// A rectangle in AppKit's coordinates: `(x, y)` is the bottom left corner
/// and y grows upward.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy)]
struct ScreenRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// The origin of a new Settings window's frame of `width` by `height`:
/// centered on the document window and dropped below its top, or centered on
/// the screen with no document window, and in either case kept inside the
/// screen's `visible` frame. A window too tall for it keeps its top there.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn settings_origin(
    width: f64,
    height: f64,
    document: Option<ScreenRect>,
    visible: ScreenRect,
) -> (f64, f64) {
    let (x, y) = match document {
        Some(d) => (
            d.x + (d.width - width) / 2.0,
            d.y + d.height - SETTINGS_DROP - height,
        ),
        None => (
            visible.x + (visible.width - width) / 2.0,
            visible.y + (visible.height - height) / 2.0,
        ),
    };
    (
        x.min(visible.x + visible.width - width).max(visible.x),
        y.max(visible.y).min(visible.y + visible.height - height),
    )
}

#[cfg(test)]
mod settings_origin_tests {
    use super::{settings_origin, ScreenRect};

    const VISIBLE: ScreenRect = ScreenRect {
        x: 0.0,
        y: 80.0,
        width: 1600.0,
        height: 900.0,
    };

    fn document(x: f64, y: f64) -> Option<ScreenRect> {
        Some(ScreenRect {
            x,
            y,
            width: 1000.0,
            height: 700.0,
        })
    }

    #[test]
    fn it_is_centered_on_the_document_and_dropped_below_its_top() {
        assert_eq!(
            settings_origin(760.0, 548.0, document(100.0, 200.0), VISIBLE),
            (220.0, 280.0)
        );
    }

    #[test]
    fn with_no_document_it_is_centered_on_the_screen() {
        assert_eq!(settings_origin(760.0, 548.0, None, VISIBLE), (420.0, 256.0));
    }

    #[test]
    fn it_is_moved_inside_the_visible_frame() {
        assert_eq!(
            settings_origin(760.0, 548.0, document(-500.0, -300.0), VISIBLE),
            (0.0, 80.0)
        );
        assert_eq!(
            settings_origin(760.0, 548.0, document(1400.0, 900.0), VISIBLE),
            (840.0, 432.0)
        );
    }

    #[test]
    fn a_window_taller_than_the_screen_keeps_its_top_on_it() {
        assert_eq!(
            settings_origin(760.0, 1000.0, None, VISIBLE),
            (420.0, -20.0)
        );
    }
}

/// `window`'s NSWindow. Main thread only.
#[cfg(target_os = "macos")]
fn ns_window_of(window: &tauri::WebviewWindow) -> Option<&objc2_app_kit::NSWindow> {
    let ptr = window.ns_window().ok()? as *const objc2_app_kit::NSWindow;
    // SAFETY: a non-null pointer is the live NSWindow `window` owns, and
    // every caller is on the main thread, where it cannot be closed while
    // the borrow of `window` lasts.
    unsafe { ptr.as_ref() }
}

#[cfg(target_os = "macos")]
fn screen_rect(rect: objc2_foundation::NSRect) -> ScreenRect {
    ScreenRect {
        x: rect.origin.x,
        y: rect.origin.y,
        width: rect.size.width,
        height: rect.size.height,
    }
}

/// Put a new Settings window where [`settings_origin`] says. Main thread only.
#[cfg(target_os = "macos")]
fn place_settings_window(app: &tauri::AppHandle, window: &tauri::WebviewWindow) {
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return;
    };
    let Some(settings) = ns_window_of(window) else {
        return;
    };
    let document = active_document_window(app);
    let document = document.as_ref().and_then(ns_window_of);
    let Some(screen) = document
        .and_then(|d| d.screen())
        .or_else(|| settings.screen())
        .or_else(|| objc2_app_kit::NSScreen::mainScreen(mtm))
    else {
        return;
    };
    let mut frame = settings.frame();
    let (x, y) = settings_origin(
        frame.size.width,
        frame.size.height,
        document.map(|d| screen_rect(d.frame())),
        screen_rect(screen.visibleFrame()),
    );
    frame.origin.x = x;
    frame.origin.y = y;
    settings.setFrame_display_animate(frame, false, false);
}

/// What [`fit_settings_window`] answers.
#[derive(serde::Serialize)]
struct SettingsFit {
    /// Height of the web content area after the fit.
    height: f64,
    /// True when the content is taller than the window was allowed to be.
    capped: bool,
}

/// Set the Settings window's height to suit `content_height`, the height the
/// web content needs, keeping its top edge where it is ([`fit_height`]). The
/// first fit of a hidden window also shows it.
#[tauri::command]
async fn fit_settings_window(
    window: tauri::WebviewWindow,
    content_height: f64,
    animate: bool,
    sequence: u64,
) -> Result<SettingsFit, String> {
    if window.label() != "settings" {
        return Err("only the Settings window may fit itself".to_string());
    }
    #[cfg(target_os = "macos")]
    {
        // Recorded here, before any waiting, so that a fit that arrives
        // later with a higher number overtakes this one.
        SETTINGS_FITS.arrive(sequence);
        // The waits for the paint and for the main thread, which lasts as
        // long as the animation, do not hold a runtime worker.
        tauri::async_runtime::spawn_blocking(move || {
            fit_in_turn(window, content_height, animate, sequence)
        })
        .await
        .map_err(|e| e.to_string())?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (content_height, animate, sequence);
        let size = window.inner_size().map_err(|e| e.to_string())?;
        let scale = window.scale_factor().map_err(|e| e.to_string())?;
        Ok(SettingsFit {
            height: size.to_logical::<f64>(scale).height,
            capped: false,
        })
    }
}

/// The newest fit number to have arrived.
#[cfg(target_os = "macos")]
static SETTINGS_FITS: settings_resize::Latest = settings_resize::Latest::new();

/// One fit at a time: the web view is pinned between two turns on the main
/// thread, and a second fit must not find it like that.
#[cfg(target_os = "macos")]
static SETTINGS_RESIZING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// [`fit_settings_window`] off the main thread: start the fit, wait for the
/// web view to paint if it has to, and finish it.
#[cfg(target_os = "macos")]
fn fit_in_turn(
    window: tauri::WebviewWindow,
    content_height: f64,
    animate: bool,
    sequence: u64,
) -> Result<SettingsFit, String> {
    let _turn = SETTINGS_RESIZING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let overtaken = SETTINGS_FITS.overtaken(sequence);
    let target = window.clone();
    let started = on_main(&window, move || {
        start_fit(&target, content_height, animate, overtaken)
    })??;
    match started {
        FitStep::Done(fit) => Ok(fit),
        FitStep::Painting(pin, painted) => {
            // Resize all the same if no answer comes.
            let _ = painted.recv_timeout(settings_resize::PAINT_TIMEOUT);
            let target = window.clone();
            on_main(&window, move || {
                finish_fit(&target, content_height, animate, sequence, &pin)
            })?
        }
    }
}

/// Run `work` on the main thread and wait for what it returns.
#[cfg(target_os = "macos")]
fn on_main<T: Send + 'static>(
    window: &tauri::WebviewWindow,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    window
        .app_handle()
        .run_on_main_thread(move || {
            let _ = tx.send(work());
        })
        .map_err(|e| e.to_string())?;
    rx.recv().map_err(|e| e.to_string())
}

/// What the Settings window's frame should become.
#[cfg(target_os = "macos")]
struct FitTarget {
    frame: objc2_foundation::NSRect,
    /// How much taller than now.
    change: f64,
    fit: SettingsFit,
}

#[cfg(target_os = "macos")]
fn fit_target(
    window: &tauri::WebviewWindow,
    settings: &objc2_app_kit::NSWindow,
    content_height: f64,
) -> Result<FitTarget, String> {
    let mtm = objc2::MainThreadMarker::new().ok_or("not on the main thread")?;
    let mut frame = settings.frame();
    let top = frame.origin.y + frame.size.height;
    // What the title bar covers. The content view reaches under it (Tauri
    // sets the full-size mask), so the content rect would not show it.
    let chrome = frame.size.height - settings.contentLayoutRect().size.height;
    let screen = settings
        .screen()
        .or_else(|| objc2_app_kit::NSScreen::mainScreen(mtm))
        .ok_or("there is no screen")?;
    let room_to_screen = top - screen.visibleFrame().origin.y;
    let document = active_document_window(window.app_handle());
    let room_to_document = document
        .as_ref()
        .and_then(ns_window_of)
        .filter(|d| !d.isMiniaturized() && d.screen().is_some_and(|s| s.frame() == screen.frame()))
        .map(|d| top - d.frame().origin.y);
    // Frames are whole points; rounding up keeps the pane from scrolling
    // by a fraction of one.
    let (height, capped) = fit_height(
        content_height.ceil(),
        chrome,
        room_to_document,
        room_to_screen,
    );
    let change = height - frame.size.height;
    frame.size.height = height;
    frame.origin.y = top - height;
    Ok(FitTarget {
        frame,
        change,
        fit: SettingsFit {
            height: height - chrome,
            capped,
        },
    })
}

/// Where the first main-thread turn of a fit leaves it.
#[cfg(target_os = "macos")]
enum FitStep {
    Done(SettingsFit),
    /// The web view is pinned; the channel answers once it has painted.
    Painting(settings_resize::Pin, std::sync::mpsc::Receiver<()>),
}

/// The first main-thread turn: a window nobody can see is resized here and
/// now, and a visible one has its web view pinned. An `overtaken` fit
/// changes nothing.
#[cfg(target_os = "macos")]
fn start_fit(
    window: &tauri::WebviewWindow,
    content_height: f64,
    animate: bool,
    overtaken: bool,
) -> Result<FitStep, String> {
    let settings = ns_window_of(window).ok_or("the Settings window is gone")?;
    let target = fit_target(window, settings, content_height)?;
    // A hidden app's windows read as not visible too, and a later fit must
    // not bring the app back.
    let (app_hidden, app_active) = app_hidden_and_active();
    let first = !settings.isVisible() && !app_hidden;
    // An overtaken fit leaves the size and the showing to the newer one: a
    // hidden window is shown by the newest fit, at its size, and the
    // fallback covers a newer fit that fails.
    if !overtaken && target.change != 0.0 {
        let occluded = !settings
            .occlusionState()
            .contains(objc2_app_kit::NSWindowOcclusionState::Visible);
        let seen = settings_resize::waits_for_paint(settings.isVisible(), occluded);
        if seen {
            let (tx, painted) = std::sync::mpsc::channel();
            let pin = settings_resize::pin(settings, target.change, move || {
                let _ = tx.send(());
            });
            if let Some(pin) = pin {
                return Ok(FitStep::Painting(pin, painted));
            }
        }
        // With no web view to pin, a resize someone can see still animates.
        if seen && animate {
            settings_resize::animate_frame(settings, target.frame);
        } else {
            settings.setFrame_display_animate(target.frame, true, false);
        }
    }
    if first && !overtaken {
        window.show().map_err(|e| e.to_string())?;
        // Showing does not activate the app; focusing would.
        if app_active {
            window.set_focus().map_err(|e| e.to_string())?;
        }
    }
    Ok(FitStep::Done(target.fit))
}

/// The second main-thread turn: resize the window over the painted web view
/// and give the web view back. The target is worked out again, as the person
/// may have moved a window in between. A fit overtaken by a newer one leaves
/// the size alone, but the web view is always given back.
#[cfg(target_os = "macos")]
fn finish_fit(
    window: &tauri::WebviewWindow,
    content_height: f64,
    animate: bool,
    sequence: u64,
    pin: &settings_resize::Pin,
) -> Result<SettingsFit, String> {
    let settings = ns_window_of(window).ok_or("the Settings window is gone")?;
    let target = fit_target(window, settings, content_height);
    // A newer fit has the window: this one leaves its size alone.
    if let (Ok(target), false) = (&target, SETTINGS_FITS.overtaken(sequence)) {
        if animate && settings.isVisible() {
            settings_resize::animate_frame(settings, target.frame);
        } else {
            settings.setFrame_display_animate(target.frame, true, false);
        }
    }
    settings_resize::unpin(settings, pin);
    target.map(|t| t.fit)
}

/// The event that switches an open Library window to a side.
const LIBRARY_SHOW_SIDE_EVENT: &str = "library-show-side";

/// The page a new Library window loads: the side travels in the hash. A
/// side nobody defined is the Library, and never reaches the URL.
fn library_window_url(side: Option<&str>) -> &'static str {
    match side {
        Some("plugins") => "index.html#library/plugins",
        _ => "index.html#library",
    }
}

/// What an open Library window is told: nothing, so that its side does not
/// change, unless a known side was asked for.
fn library_side_payload(side: Option<&str>) -> Option<serde_json::Value> {
    match side {
        Some("plugins") => Some(serde_json::json!({ "side": "plugins" })),
        _ => None,
    }
}

/// Opens (or focuses) the Library browser as a real native window — the
/// Settings-window pattern, but resizable: the Library is a working
/// surface, not a fixed-form preferences pane. `side` asks for one side of
/// the window (`"plugins"`); without it a new window opens on the Library
/// and an open one stays as it is.
#[tauri::command]
async fn open_library_window(app: tauri::AppHandle, side: Option<String>) -> Result<(), String> {
    if let Some(existing) = app.get_webview_window("library") {
        let _ = existing.unminimize();
        existing.set_focus().map_err(|e| e.to_string())?;
        if let Some(payload) = library_side_payload(side.as_deref()) {
            app.emit_to("library", LIBRARY_SHOW_SIDE_EVENT, payload)
                .map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    let title = current_menu_labels(&app).get("win-library").to_string();
    tauri::WebviewWindowBuilder::new(
        &app,
        "library",
        tauri::WebviewUrl::App(library_window_url(side.as_deref()).into()),
    )
    .title(title)
    .inner_size(920.0, 632.0)
    .min_inner_size(640.0, 420.0)
    .resizable(true)
    .build()
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Routes a Library-window action (insert / open-as-document / paint /
/// add-to-palette) to the ACTIVE DOCUMENT window — the same delivery the
/// native menus use (`emit_to_active`), which is exactly why clicking in
/// the focused Library window still reaches the right model: the library
/// label is excluded from active-document tracking, so the last document
/// window the user worked in stays the target. `focus_target` pulls that
/// window forward (an insert continues with cursor placement there).
/// Forwards a document window's placements/palette push to the Library
/// window — ONLY when the sender is the active document window, so the
/// Library's badges always describe the same document its actions target
/// (`library_dispatch` routes through the same `active_document_window`).
/// A background window's docRev churn or a stale request answer is
/// silently discarded here rather than racing the active window's data.
#[tauri::command]
fn library_push_placements(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    payload: String,
) -> Result<(), String> {
    let is_active =
        active_document_window(&app).is_some_and(|active| active.label() == window.label());
    if is_active {
        let _ = app.emit_to("library", "library-placements-json", payload);
    }
    Ok(())
}

#[tauri::command]
fn library_dispatch(
    app: tauri::AppHandle,
    payload: String,
    focus_target: bool,
) -> Result<bool, String> {
    let Some(target) = active_document_window(&app) else {
        // No document window exists (all closed) — report honestly so the
        // Library window can tell the user instead of silently no-oping.
        return Ok(false);
    };
    if focus_target {
        let _ = target.set_focus();
    }
    let _ = app.emit_to(target.label(), "library-action", payload);
    Ok(true)
}

/// One row of a native library context menu (`library_popup_menu`).
#[derive(serde::Deserialize)]
struct LibraryMenuEntry {
    id: String,
    label: String,
    #[serde(default)]
    disabled: bool,
    #[serde(default)]
    separator: bool,
}

/// Pops a NATIVE context menu on the Library window (the item tiles' `⋯`
/// and right-click menu — stock menus, not hand-drawn DOM). Selection is
/// delivered asynchronously through the app's menu-event handler, which
/// forwards any `libmenu:`-prefixed id back to the library window as a
/// `library-menu` event; dismissal delivers nothing, exactly like every
/// native menu.
#[tauri::command]
fn library_popup_menu(
    window: tauri::WebviewWindow,
    entries: Vec<LibraryMenuEntry>,
) -> Result<(), String> {
    use tauri::menu::{MenuBuilder, MenuItemBuilder, PredefinedMenuItem};
    let app = window.app_handle().clone();
    let win = window.clone();
    window
        .run_on_main_thread(move || {
            let mut builder = MenuBuilder::new(&app);
            for e in &entries {
                if e.separator {
                    if let Ok(sep) = PredefinedMenuItem::separator(&app) {
                        builder = builder.item(&sep);
                    }
                    continue;
                }
                let item = MenuItemBuilder::new(&e.label)
                    .id(format!("libmenu:{}", e.id))
                    .enabled(!e.disabled)
                    .build(&app);
                if let Ok(item) = item {
                    builder = builder.item(&item);
                }
            }
            if let Ok(menu) = builder.build() {
                let _ = win.popup_menu(&menu);
            }
        })
        .map_err(|e| e.to_string())
}

/// A native confirmation dialog on the Library window (the destructive
/// delete's stock confirm — OK is `action_label`, cancel is Cancel).
#[tauri::command]
async fn library_confirm(
    window: tauri::WebviewWindow,
    title: String,
    message: String,
    action_label: String,
) -> Result<bool, String> {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
    let dialog = window.dialog().message(message).title(title).buttons(
        MessageDialogButtons::OkCancelCustom(action_label, "Cancel".to_string()),
    );
    tauri::async_runtime::spawn_blocking(move || dialog.blocking_show())
        .await
        .map_err(|e| e.to_string())
}

/// True when `name` is a path Hew opens as a document: `.hew` or SketchUp's
/// `.skp` (case-insensitive). Pure; the extension test every open route
/// (argv, single-instance, macOS Open With) and the recents gate share.
fn is_document_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.ends_with(".hew") || lower.ends_with(".skp")
}

/// True only for an existing regular file whose name ends `.hew` or `.skp`
/// (case-insensitive), with symlinks resolved. Gate for what may enter or
/// stay in the recents list: recents are auto-approved (read+write) at
/// launch, and their path — unlike every other `ApprovedPaths` input —
/// originates from persisted state / a JS `push_recent` argument, not a
/// native picker. This keeps a compromised webview from persisting an
/// arbitrary path (a launch agent, `~/.zshrc`, `/etc/...`) that the next
/// launch would then approve.
fn is_recentable_document_file(path: &str) -> bool {
    let Ok(canon) = std::fs::canonicalize(path) else {
        return false;
    };
    canon.is_file()
        && canon
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("hew") || e.eq_ignore_ascii_case("skp"))
}

/// Prepend `path` to the recents list (dedup, cap RECENTS_MAX), persist, and
/// rebuild the "Open Recent" submenu.
#[tauri::command]
fn push_recent(path: String, app: tauri::AppHandle) -> Result<(), String> {
    // A recent must be a real .hew or .skp document — never an arbitrary path a
    // compromised webview could plant for the launch-time auto-approval to
    // pick up (audit sec-desktop). Silently ignore anything else: a genuine
    // just-opened/just-saved .hew always qualifies, so this never rejects a
    // legitimate call.
    if !is_recentable_document_file(&path) {
        return Ok(());
    }
    let state = app.state::<Mutex<RecentState>>();
    let mut guard = state.lock().map_err(|e| e.to_string())?;
    // Dedup: remove existing entry for this path, then prepend.
    guard.paths.retain(|p| p != &path);
    guard.paths.insert(0, path);
    guard.paths.truncate(RECENTS_MAX);
    let paths = guard.paths.clone();
    save_recents(&app, &paths);
    rebuild_recent_submenu(&guard.submenu, &app, &paths, &current_menu_labels(&app))
}

/// Return the recents list (most-recent first) for the in-app web menu (Linux,
/// where the native "Open Recent" submenu isn't used).
#[tauri::command]
fn get_recents(app: tauri::AppHandle) -> Result<Vec<String>, String> {
    let state = app.state::<Mutex<RecentState>>();
    let guard = state.lock().map_err(|e| e.to_string())?;
    Ok(guard.paths.clone())
}

/// Clear the recents list, persist, and rebuild the submenu.
#[tauri::command]
fn clear_recent(app: tauri::AppHandle) -> Result<(), String> {
    let state = app.state::<Mutex<RecentState>>();
    let mut guard = state.lock().map_err(|e| e.to_string())?;
    guard.paths.clear();
    save_recents(&app, &[]);
    rebuild_recent_submenu(&guard.submenu, &app, &[], &current_menu_labels(&app))
}

// ---------------------------------------------------------------------------
// Library — a folder of `.hew` files (default `$HOME/Hew Library`) organized
// by type into `Components/`, `Materials/`, `Models/` subfolders (legacy
// flat items directly in the folder still work), plus a thumbnail cache in
// `<folder>/.thumbnails/`. The configured folder is stored as JSON in the
// app config dir (`library.json`, `{"dir": "..."}`), mirroring
// `recents.json` above.
//
// The on-disk layout itself — folder resolution, item-name/thumbnail-key
// validation, atomic list/read/write/remove — is owned by `crates/library`
// (docs/design/v1.1-cycle.md's Lane B), the SAME crate `hew-cli` uses for
// `hew.library.*`: this shell used to carry its own copy of every one of
// those rules, which is exactly the two-implementations-that-can-drift
// problem that crate exists to close. What stays HERE, necessarily
// Tauri-specific: the native folder-picker dialog, the `settings-changed`/
// `library-changed` cross-window broadcast, and the config file's own
// read/write (`crates/library` only ever READS it, via `library::LibraryDir::
// resolve` — the desktop app is what WRITES a user's folder choice, so this
// half stays the shell's job, at the exact path `library::config_path()`
// gives it, so the two directions can never resolve to different files).
// ---------------------------------------------------------------------------

/// The effective library folder: `HEW_LIBRARY_DIR` (documented override,
/// shared with `hew-cli`), else the configured one, else `$HOME/Hew
/// Library` — `library::LibraryDir::resolve`'s own fallback chain. Never
/// creates it.
fn resolved_library_dir() -> PathBuf {
    library::LibraryDir::resolve(None).root().to_path_buf()
}

/// A refusal the webview knows by name, as the whole of a command's error.
fn refusal(name: &str) -> String {
    name.to_owned()
}

/// The configured (or default) library folder as a display path. Errs with
/// the literal `"library_setting_unreadable"` when `library.json` cannot be
/// read, which `tauriLibraryStore.ts` shows as a blocked Library.
#[tauri::command]
fn library_get_dir() -> Result<String, String> {
    let dir = library::LibraryDir::resolve(None);
    if dir.setting_unreadable() {
        return Err(refusal("library_setting_unreadable"));
    }
    Ok(dir.root().to_string_lossy().into_owned())
}

/// Show a native folder picker; on a pick, persist it as the library folder
/// and broadcast `settings-changed` (`{"key": "libraryFolder"}`) to every
/// window, so the browser and any other open Settings window pick it up
/// without polling. Returns `None` on cancel — not an error.
#[tauri::command]
async fn library_choose_dir(app: tauri::AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let current = resolved_library_dir();
    let title = current_menu_labels(&app)
        .get("dialog:choose-library-folder")
        .to_string();
    let dialog = app.dialog().file().set_title(title).set_directory(&current);
    let picked = tauri::async_runtime::spawn_blocking(move || dialog.blocking_pick_folder())
        .await
        .map_err(|e| e.to_string())?;
    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|e| e.to_string())?;
    library::save_configured_dir(&path).map_err(|e| e.to_string())?;
    let _ = app.emit(
        "settings-changed",
        serde_json::json!({ "key": "libraryFolder" }),
    );
    Ok(Some(path.to_string_lossy().into_owned()))
}

/// One `.hew` file in the library folder, as `library_list` reports it —
/// `tauriLibraryStore.ts`'s `LibraryListEntry` shape, unchanged by the
/// switch to `crates/library` underneath.
#[derive(serde::Serialize)]
struct LibraryEntry {
    name: String,
    size: u64,
    mtime_ms: u64,
}

/// List every `.hew` item in the library folder: legacy flat files directly
/// in the folder (kept working) plus each of the three category subfolders
/// (`Components/`, `Materials/`, `Models/`), reported as `"Category/
/// name.hew"`. A missing folder — nothing saved to the library yet — lists
/// as empty, not an error. A file that fails to parse (`library::list`'s
/// `error` entries) is still reported by name/size/mtime — the web app's
/// own `libraryModel.ts` is what turns that into an error tile, so this
/// stays a bare listing exactly as it was before the switch.
#[tauri::command]
fn library_list() -> Result<Vec<LibraryEntry>, String> {
    let dir = library::LibraryDir::resolve(None);
    Ok(library::try_list(&dir)
        .map_err(|e| format!("library_list failed: {e}"))?
        .into_iter()
        .map(|item| LibraryEntry {
            name: item.rel_path,
            size: item.size,
            mtime_ms: item.mtime_ms,
        })
        .collect())
}

/// Read a library item's raw bytes. Same `tauri::ipc::Response` shape as
/// `read_file` — no JSON round-trip for multi-megabyte models.
#[tauri::command]
fn library_read(name: String) -> Result<tauri::ipc::Response, String> {
    let dir = library::LibraryDir::resolve(None);
    let bytes =
        library::read(&dir, &name).map_err(|e| format!("library_read failed for {name:?}: {e}"))?;
    Ok(tauri::ipc::Response::new(bytes))
}

/// Write a library item, creating the library folder — and, for a
/// two-segment name, its category subfolder — on first use.
#[tauri::command]
fn library_write(app: tauri::AppHandle, request: tauri::ipc::Request<'_>) -> Result<(), String> {
    // Raw IPC body, name in the percent-encoded `name` header — the same
    // shape as `write_file_bytes`, since an item can be a large model.
    let name = request
        .headers()
        .get("name")
        .ok_or_else(|| "library_write: missing name header".to_owned())?
        .to_str()
        .map_err(|_| "library_write: name header is not valid ASCII".to_owned())?;
    let name = percent_decode(name)?;
    let contents = match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) => bytes,
        tauri::ipc::InvokeBody::Json(_) => {
            return Err("library_write expects a raw byte body".to_owned());
        }
    };
    let dir = library::LibraryDir::resolve(None);
    // Content changed: every window's listing (an open Library window, the
    // command palette's index in other document windows) refreshes off the
    // notice the helper raises on success.
    library_write_to(&dir, &name, contents, &mut |event| {
        let _ = app.emit(event, ());
    })
}

/// Delete a library item. Deleting an already-absent file is not an error —
/// the caller's goal ("this name is gone") is already satisfied.
#[tauri::command]
fn library_delete(app: tauri::AppHandle, name: String) -> Result<(), String> {
    let dir = library::LibraryDir::resolve(None);
    library::remove(&dir, &name).map_err(|e| format!("library_delete failed for {name:?}: {e}"))?;
    let _ = app.emit("library-changed", ());
    Ok(())
}

/// Reveal a library item in the OS file manager (Finder/Explorer/etc).
#[tauri::command]
fn library_reveal(name: String) -> Result<(), String> {
    if !library::valid_item_name(&name) {
        return Err(format!("library_reveal: invalid item name {name:?}"));
    }
    let dir = library::LibraryDir::resolve(None);
    dir.check().map_err(|e| e.to_string())?;
    tauri_plugin_opener::reveal_item_in_dir(dir.root().join(&name)).map_err(|e| e.to_string())
}

/// Resolve a library item's absolute filesystem path — the Library ▸ Open
/// as Document flow's non-pristine-window case needs a real path to hand
/// `open_in_new_window` (`LibraryStore` otherwise only deals in bare names,
/// deliberately: everywhere else a path would be an unvalidated escape
/// hatch). Same name validation as every other `library_*` command; the
/// path is never checked to exist — the caller (`open_in_new_window`'s
/// eventual read) reports that failure.
///
/// `edit` is set only by Edit: the window saves back to this file, and once
/// another Library folder is chosen it does so as an ordinary file write,
/// so this one path is approved for writing too.
#[tauri::command]
fn library_item_path(
    app: tauri::AppHandle,
    name: String,
    edit: Option<bool>,
) -> Result<String, String> {
    let dir = library::LibraryDir::resolve(None);
    dir.check().map_err(|e| e.to_string())?;
    library_item_in(&app, dir.root(), &name, edit == Some(true))
}

fn library_item_in<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    root: &std::path::Path,
    name: &str,
    edit: bool,
) -> Result<String, String> {
    if !library::valid_item_name(name) {
        return Err(format!("library_item_path: invalid item name {name:?}"));
    }
    let path = root.join(name);
    // The caller's next step is handing this path to the ORDINARY open
    // machinery (`open_in_new_window` → the new window's `read_file`),
    // which enforces the approved-paths registry the `library_*` commands
    // themselves bypass. The request is the user's own click on a library
    // item — approve it like any picked/OS-delivered open (`deliver_open`'s
    // rationale), or the fresh window refuses the read and strands as an
    // Untitled document (playtest round 2).
    // Never write through a link: the approval would be for its target.
    let linked = std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink());
    approve_file(app, &path, edit && !linked);
    Ok(path.to_string_lossy().into_owned())
}

/// The library-relative name of `path` when it is an item inside `root`,
/// else `None`. Both sides are canonicalized, so a symlinked folder or a
/// case-insensitive volume cannot fool a prefix check.
fn library_name_within(root: &std::path::Path, path: &std::path::Path) -> Option<String> {
    let root = std::fs::canonicalize(root).ok()?;
    let path = std::fs::canonicalize(path).ok()?;
    let rel = path.strip_prefix(&root).ok()?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_str().map(str::to_owned))
        .collect::<Option<_>>()?;
    let name = parts.join("/");
    library::valid_item_name(&name).then_some(name)
}

/// The library-relative name of `path` when it is an item inside the
/// library folder, else `None`. A window opened on such a file edits the
/// Library item in place (`App.tsx`'s `libraryEditRef`), and re-asks at
/// save time, so a Library folder moved in Settings mid-edit falls back to
/// an ordinary save.
#[tauri::command]
fn library_name_for_path(path: String) -> Option<String> {
    let dir = library::LibraryDir::resolve(None);
    dir.check().ok()?;
    library_name_within(dir.root(), std::path::Path::new(&path))
}

/// Read a cached thumbnail PNG by content-hash key. Errs with the literal
/// string `"not_found"` when absent (vs. any other message on a real I/O
/// failure) — the one signal `tauriLibraryStore.ts` treats as "no thumbnail
/// yet" and maps to `null`, rather than surfacing a Vec<u8>-empty-means-
/// missing convention that a genuinely empty (0-byte) cached PNG could
/// collide with.
#[tauri::command]
fn library_thumb_read(key: String) -> Result<tauri::ipc::Response, String> {
    let dir = library::LibraryDir::resolve(None);
    match library::read_thumbnail(&dir, &key) {
        Ok(Some(bytes)) => Ok(tauri::ipc::Response::new(bytes)),
        Ok(None) => Err("not_found".to_string()),
        Err(e) => Err(format!("library_thumb_read failed for {key:?}: {e}")),
    }
}

/// Write a cached thumbnail PNG, creating `.thumbnails/` on first use.
#[tauri::command]
fn library_thumb_write(key: String, contents: Vec<u8>) -> Result<(), String> {
    let dir = library::LibraryDir::resolve(None);
    library::write_thumbnail(&dir, &key, &contents)
        .map_err(|e| format!("library_thumb_write failed for {key:?}: {e}"))
}

// ---------------------------------------------------------------------------
// Sources file, source cache, notices and the edit registry
// (docs/design/shared-library-sources.md 7.3).
// ---------------------------------------------------------------------------

/// App-wide event raised by an item write or delete.
const LIBRARY_CHANGED_EVENT: &str = "library-changed";
/// App-wide event raised by a `.sources.json` write (and by nothing else).
const LIBRARY_SOURCES_CHANGED_EVENT: &str = "library-sources-changed";

/// Raw bytes of `.sources.json`; `Err("not_found")` when absent (the same
/// sentinel as `library_thumb_read`).
#[tauri::command]
fn library_sources_read() -> Result<tauri::ipc::Response, String> {
    let dir = library::LibraryDir::resolve(None);
    match library::read_sources(&dir) {
        Ok(Some(bytes)) => Ok(tauri::ipc::Response::new(bytes)),
        Ok(None) => Err("not_found".to_string()),
        Err(e) => Err(format!("library_sources_read failed: {e}")),
    }
}

/// The body of `library_sources_write`: `library::write_sources`, then
/// `emit(LIBRARY_SOURCES_CHANGED_EVENT)` and never `library-changed`.
/// A failed write emits nothing.
fn library_sources_write_to(
    dir: &library::LibraryDir,
    source: &str,
    entry: Option<&serde_json::Value>,
    emit: &mut dyn FnMut(&str),
) -> Result<(), String> {
    library::write_sources(dir, source, entry)
        .map_err(|e| format!("library_sources_write failed: {e}"))?;
    emit(LIBRARY_SOURCES_CHANGED_EVENT);
    Ok(())
}

/// Merge one source's entry into `.sources.json` (`entry: null` removes it).
#[tauri::command]
fn library_sources_write(
    app: tauri::AppHandle,
    source: String,
    entry: Option<serde_json::Value>,
) -> Result<(), String> {
    let dir = library::LibraryDir::resolve(None);
    library_sources_write_to(&dir, &source, entry.as_ref(), &mut |event| {
        let _ = app.emit(event, ());
    })
}

/// Renames a damaged `.sources.json` aside so a new list can be started.
/// Returns the name it now has, or `None` when the file reads fine.
#[tauri::command]
fn library_sources_set_aside(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let dir = library::LibraryDir::resolve(None);
    let name = library::set_aside_damaged_sources(&dir)
        .map_err(|e| format!("library_sources_set_aside failed: {e}"))?;
    let _ = app.emit(LIBRARY_SOURCES_CHANGED_EVENT, ());
    Ok(name)
}

/// `.sources/<key>` bytes; `Err("not_found")` when absent.
#[tauri::command]
fn library_source_cache_read(key: String) -> Result<tauri::ipc::Response, String> {
    let dir = library::LibraryDir::resolve(None);
    match library::read_source_cache(&dir, &key) {
        Ok(Some(bytes)) => Ok(tauri::ipc::Response::new(bytes)),
        Ok(None) => Err("not_found".to_string()),
        Err(e) => Err(format!("library_source_cache_read failed for {key:?}: {e}")),
    }
}

/// Cache write; never emits any event.
#[tauri::command]
fn library_source_cache_write(key: String, contents: Vec<u8>) -> Result<(), String> {
    let dir = library::LibraryDir::resolve(None);
    library::write_source_cache(&dir, &key, &contents)
        .map_err(|e| format!("library_source_cache_write failed for {key:?}: {e}"))
}

/// Delete one `.sources/<key>` cache entry (absent is fine); never emits any
/// event.
#[tauri::command]
fn library_source_cache_remove(key: String) -> Result<(), String> {
    let dir = library::LibraryDir::resolve(None);
    library::remove_source_cache(&dir, &key)
        .map_err(|e| format!("library_source_cache_remove failed for {key:?}: {e}"))
}

/// The body of `library_write`: `library::write` then
/// `emit(LIBRARY_CHANGED_EVENT)` and nothing else; a failed write emits
/// nothing.
fn library_write_to(
    dir: &library::LibraryDir,
    name: &str,
    bytes: &[u8],
    emit: &mut dyn FnMut(&str),
) -> Result<(), String> {
    library::write(dir, name, bytes)
        .map_err(|e| format!("library_write failed for {name:?}: {e}"))?;
    emit(LIBRARY_CHANGED_EVENT);
    Ok(())
}

/// The set of Library item names open for editing, per window. Registered
/// by the window that opens an item; dropped when that window closes.
#[derive(Default)]
struct LibraryEditRegistry {
    inner: std::sync::Mutex<Vec<(String, String)>>,
}

impl LibraryEditRegistry {
    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<(String, String)>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Record that window `window` has item `name` open. Errs when `name`
    /// is not a valid item name. Idempotent per (window, name).
    fn register(&self, window: &str, name: &str) -> Result<(), String> {
        if !library::valid_item_name(name) {
            return Err(format!("library_edit_register: invalid item name {name:?}"));
        }
        let mut inner = self.lock();
        let key = (window.to_string(), name.to_string());
        if !inner.contains(&key) {
            inner.push(key);
        }
        Ok(())
    }
    /// Remove one (window, name) registration; absent is not an error.
    fn unregister(&self, window: &str, name: &str) {
        self.lock().retain(|(w, n)| !(w == window && n == name));
    }
    /// Every name registered by any window: sorted, no duplicates.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.lock().iter().map(|(_, n)| n.clone()).collect();
        names.sort();
        names.dedup();
        names
    }
    /// Drop every registration made by `window` (called when it closes).
    fn drop_window(&self, window: &str) {
        self.lock().retain(|(w, _)| w != window);
    }
}

/// `library_edit_register(name)`: registry.register(window.label(), name).
#[tauri::command]
fn library_edit_register(
    window: tauri::Window,
    registry: tauri::State<'_, LibraryEditRegistry>,
    name: String,
) -> Result<(), String> {
    registry.register(window.label(), &name)
}

/// `library_edit_unregister(name)`.
#[tauri::command]
fn library_edit_unregister(
    window: tauri::Window,
    registry: tauri::State<'_, LibraryEditRegistry>,
    name: String,
) {
    registry.unregister(window.label(), &name);
}

/// `library_edit_list()`: `registry.names()`.
#[tauri::command]
fn library_edit_list(registry: tauri::State<'_, LibraryEditRegistry>) -> Vec<String> {
    registry.names()
}

// ---------------------------------------------------------------------------
// Submenu rebuild helper.
// Removes all current items from the submenu and repopulates from `paths`.
// Layout:
//   <path items>
//   ----  (separator, only when paths non-empty)
//   Clear Recent
// ---------------------------------------------------------------------------
fn rebuild_recent_submenu(
    submenu: &tauri::menu::Submenu<tauri::Wry>,
    app: &tauri::AppHandle,
    paths: &[String],
    labels: &MenuLabels,
) -> Result<(), String> {
    // Remove every existing item.
    while let Ok(Some(_)) = submenu.remove_at(0) {}

    // Append one item per path.
    for path in paths {
        let label = basename(path);
        let item = MenuItemBuilder::with_id(format!("recent:{path}"), label)
            .build(app)
            .map_err(|e| e.to_string())?;
        submenu.append(&item).map_err(|e| e.to_string())?;
    }

    // Separator + "Clear Recent" (always present so users know there's a menu).
    let sep = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    submenu.append(&sep).map_err(|e| e.to_string())?;

    let clear = MenuItemBuilder::with_id("recent-clear", labels.get("recent-clear"))
        .build(app)
        .map_err(|e| e.to_string())?;
    submenu.append(&clear).map_err(|e| e.to_string())?;

    Ok(())
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

/// The one-line version string `hew --version` prints.
fn version_line() -> String {
    format!("hew {}", version::VERSION)
}

/// The `hew --help` page.
fn help_text() -> String {
    format!(
        "{}\n\nUSAGE\n    hew [FILE]\n\nARGUMENTS\n    FILE          A .hew or .skp document to open\n\n\
         OPTIONS\n    -h, --help       Print this help\n    -V, --version    Print the version\n",
        version_line()
    )
}

/// What the command line asks for before any window exists: the text to
/// print for `-V`/`--version` or `-h`/`--help`, or `None` to start the app.
/// Pure. Only a leading flag counts, so a document path that happens to
/// follow another argument is never mistaken for one.
fn cli_flag_output(args: &[String]) -> Option<String> {
    match args.first().map(String::as_str)? {
        "-V" | "--version" => Some(format!("{}\n", version_line())),
        "-h" | "--help" => Some(help_text()),
        _ => None,
    }
}

/// Where `hew --flag` output goes, given what standard output is.
#[cfg(any(windows, test))]
#[derive(Debug, PartialEq, Eq)]
enum CliSink {
    /// Standard output is a pipe or file the caller handed us (a launcher or
    /// package manager capturing the version): write there, never to a console.
    Stdout,
    /// No usable standard output (a console launch from a GUI-subsystem
    /// binary): attach to the parent console and write to it.
    ParentConsole,
}

/// The kind of thing standard output is, as far as the sink choice cares.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StdoutKind {
    /// Null or invalid handle: nothing was inherited.
    Missing,
    /// A pipe or a disk file.
    PipeOrFile,
    /// A console, character device, or anything else.
    Other,
}

/// Pure sink decision. Only a pipe or file is written to directly; writing
/// to the console (`CONOUT$`) would bypass a redirected stream.
#[cfg(any(windows, test))]
fn cli_sink(kind: StdoutKind) -> CliSink {
    match kind {
        StdoutKind::PipeOrFile => CliSink::Stdout,
        StdoutKind::Missing | StdoutKind::Other => CliSink::ParentConsole,
    }
}

/// Classifies the process's standard output handle (Windows only).
#[cfg(windows)]
fn stdout_kind() -> StdoutKind {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_DISK, FILE_TYPE_PIPE};
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_OUTPUT_HANDLE};
    // SAFETY: GetStdHandle and GetFileType only read process/handle state; a
    // null or invalid handle is checked before use.
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        if h.is_null() || h == INVALID_HANDLE_VALUE {
            return StdoutKind::Missing;
        }
        match GetFileType(h) {
            FILE_TYPE_PIPE | FILE_TYPE_DISK => StdoutKind::PipeOrFile,
            _ => StdoutKind::Other,
        }
    }
}

/// Prints `text` where whoever ran `hew --flag` can see it. If standard
/// output is a pipe or file, write there. Otherwise, on Windows, a
/// GUI-subsystem binary has no console of its own, so attach to the parent's
/// (best effort; nothing to attach to when launched from Explorer).
fn print_cli_output(text: &str) {
    use std::io::Write;
    #[cfg(windows)]
    {
        if cli_sink(stdout_kind()) == CliSink::ParentConsole {
            // SAFETY: AttachConsole takes a plain process-id constant.
            let attached = unsafe {
                windows_sys::Win32::System::Console::AttachConsole(
                    windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
                )
            } != 0;
            if attached {
                if let Ok(mut con) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
                    let _ = con.write_all(text.as_bytes());
                    return;
                }
            }
        }
    }
    let mut out = std::io::stdout();
    let _ = out.write_all(text.as_bytes());
    let _ = out.flush();
}

/// What a cold start's command line asks for: the document paths to queue,
/// in order, and whether a plugin package was named.
#[derive(Debug, Default, PartialEq, Eq)]
struct ColdStartArgs {
    documents: Vec<String>,
    package: bool,
}

/// True when `name` is a plugin package: a `.hewplugin` with a name before
/// the extension, in any case.
fn is_package_name(name: &str) -> bool {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    file.to_lowercase()
        .strip_suffix(".hewplugin")
        .is_some_and(|stem| !stem.is_empty())
}

/// The cold-start command line on `target_os` (`std::env::consts::OS`).
/// argv[0] is skipped. On macOS a flag and `-psn_...` are never a path
/// (LaunchServices may add the latter); elsewhere flags are read as they
/// always were. A path named twice is listed once, in order. A macOS
/// document arrives as an Apple event too, so `seed_pending_open` dedups
/// against that. Relative paths are resolved by the caller.
fn cold_start_args(target_os: &str, args: &[String]) -> ColdStartArgs {
    let mac = target_os == "macos";
    let mut out = ColdStartArgs::default();
    for arg in args.iter().skip(1) {
        if mac && arg.starts_with('-') {
            continue;
        }
        if is_document_name(arg) {
            if !out.documents.contains(arg) {
                out.documents.push(arg.clone());
            }
        } else if is_package_name(arg) {
            out.package = true;
        }
    }
    out
}

fn main() {
    // One TLS provider for the whole process, installed before anything can
    // reach the network: the updater installs its own ring provider when none
    // is set, which would leave every connection without post-quantum key
    // exchange.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    // `--version` / `--help` answer before any window or webview exists, so
    // they work with no display and never reach a running copy through the
    // single-instance plugin.
    let cli_args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(text) = cli_flag_output(&cli_args) {
        print_cli_output(&text);
        return;
    }

    // The cold-start command line, read the same way on every desktop. A
    // relative path is resolved against this launch's directory first, so
    // the same file given by an Apple event (an absolute URL) is not queued
    // twice on macOS.
    let cold_start = {
        let cwd = std::env::current_dir().unwrap_or_default();
        let args: Vec<String> = std::env::args()
            .enumerate()
            .map(|(i, a)| {
                if i == 0 || a.starts_with('-') {
                    a
                } else {
                    resolve_launch_path(&a, &cwd)
                }
            })
            .collect();
        cold_start_args(std::env::consts::OS, &args)
    };
    let argv_path: Vec<String> = cold_start.documents;

    let builder = tauri::Builder::default()
        // Managed here, not in `setup`: a macOS cold-start open event can
        // fire before `setup` runs and needs somewhere to land (see
        // `deliver_open`). `setup` seeds it from argv on Windows/Linux.
        .manage(Mutex::new(PendingOpen(Vec::new())))
        .manage(LibraryEditRegistry::default())
        // Single-instance guard, registered first (its docs require it): a
        // second launch — a Windows/Linux file-association double-click —
        // joins the running instance instead of spawning a second process
        // whose "main" window would fight this one over recovery-main.hew
        // and window-state.json.
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            handle_second_launch(app, &args, Path::new(&cwd), |rest| {
                open_launch_rest(app, rest)
            });
        }))
        // Register the dialog plugin (open/save native dialogs).
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        // Opener: lets the webview hand a URL (the getting-started guide link on
        // the welcome screen) to the OS default browser instead of trying to
        // navigate the app's own webview.
        .plugin(tauri_plugin_opener::init());

    // A package on the command line is said by the first window, on every
    // desktop.
    let builder = builder.manage(plugins::package_notice::PendingPackageNotice::for_launch(
        cold_start.package,
    ));

    // The updater plugin ships only in updater-enabled builds (the `updater`
    // feature); package-manager builds compile it out.
    #[cfg(hew_updater)]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());

    // The all-frames guard (plugins/frame_guard.rs): the shell's bridge
    // made inert in every plugin frame, frames a plugin makes included. Left
    // out only by the B2 probe build (build.rs, HEW_PROBE_NO_FRAME_GUARD).
    #[cfg(not(hew_no_frame_guard))]
    let builder = builder.plugin(plugins::frame_guard::init());
    #[cfg(hew_no_frame_guard)]
    eprintln!(
        "hew: this is the bridge test's B2 probe build: the all-frames guard is left out (HEW_PROBE_NO_FRAME_GUARD=1)"
    );

    // Register custom file-I/O commands.
    builder
        .invoke_handler(tauri::generate_handler![
            read_file,
            write_file,
            write_file_bytes,
            list_dir,
            pick_open_path,
            pick_save_path,
            pick_save_target,
            take_pending_open,
            take_pending_recovery,
            frontend_ready,
            new_window,
            open_in_new_window,
            window_open_refused,
            take_pending_window_open,
            list_windows,
            focus_window,
            set_document_path,
            set_document_dirty,
            set_document_id,
            focus_window_with_path,
            set_window_title,
            fly_cursor::set_fly_cursor_lock,
            #[cfg(not(target_os = "macos"))]
            spacemouse::spacemouse_present,
            open_settings_window,
            fit_settings_window,
            open_library_window,
            #[cfg(hew_updater)]
            updater::update_info,
            #[cfg(hew_updater)]
            updater::update_install,
            #[cfg(hew_updater)]
            updater::update_skip,
            #[cfg(hew_updater)]
            updater::update_remind,
            #[cfg(hew_updater)]
            updater::update_restart,
            #[cfg(hew_updater)]
            updater::update_copy_command,
            #[cfg(hew_updater)]
            updater::update_show_notes,
            #[cfg(hew_updater)]
            updater::update_ready_get,
            #[cfg(hew_updater)]
            updater::update_auto_get,
            #[cfg(hew_updater)]
            updater::update_auto_set,
            #[cfg(hew_updater)]
            updater::close_cancelled,
            #[cfg(all(hew_updater, debug_assertions))]
            updater::update_open_fixture,
            library_dispatch,
            library_push_placements,
            library_popup_menu,
            library_confirm,
            sync_menu_state,
            set_menu_accelerators,
            set_menu_locale,
            clipboard_set,
            clipboard_get,
            push_recent,
            get_recents,
            clear_recent,
            library_get_dir,
            library_choose_dir,
            library_list,
            library_read,
            library_write,
            library_delete,
            library_reveal,
            library_item_path,
            library_name_for_path,
            library_thumb_read,
            library_thumb_write,
            library_sources_read,
            library_sources_write,
            library_sources_set_aside,
            library_source_cache_read,
            library_source_cache_write,
            library_source_cache_remove,
            library_edit_register,
            library_edit_unregister,
            library_edit_list,
            recovery_write,
            recovery_list,
            recovery_claim,
            recovery_adopt,
            recovery_clear,
            recovery_source_write,
            recovery_source_clear,
            recovery_source_read,
            recovery_discard_all,
            log_append,
            log_rotate,
            reproducer_write,
            check_for_updates,
            updater_available,
            fonts::list_system_fonts,
            fonts::read_font_file,
            fonts::find_pdf_japanese_fonts,
            qr::qr_svg,
            print::print_document,
            print::print_defaults,
            print::screen_mm_per_px,
            relay_client::get_server_setting,
            relay_client::set_server_setting,
            relay_client::relay_identity,
            relay_client::relay_put,
            relay_client::relay_peek,
            relay_client::relay_delete,
            remote_fetch::remote_fetch,
            report_client::report_submit,
            follow::follow_list,
            follow::follow_check,
            follow::follow_post,
            follow::follow_seen,
            follow::follow_attach,
            follow::follow_forget,
            follow::follow_unread_count,
            open_in_document,
            plugins::plugins::plugin_list,
            plugins::package_notice::take_pending_package_notice,
            plugins::plugins::plugin_pick_package,
            plugins::plugins::plugin_pick_dir,
            plugins::plugins::plugin_stage_file,
            plugins::plugins::plugin_stage_dir,
            plugins::plugins::plugin_commit,
            plugins::plugins::plugin_hold_pending,
            plugins::plugins::plugin_set_enabled,
            plugins::plugins::plugin_set_grant,
            plugins::plugins::plugin_cancel_confirm,
            plugins::plugins::plugin_uninstall,
            plugins::plugins::plugin_rollback,
            plugins::plugins::plugin_read_file,
            plugins::plugins::plugin_storage_get,
            plugins::plugins::plugin_storage_set,
            plugins::plugins::plugin_storage_delete,
            plugins::plugins::plugin_storage_list,
            plugins::plugins::plugin_dev_mode,
            plugins::plugins::plugin_set_dev_mode,
            plugins::plugins::plugin_dev_review,
            plugins::plugins::plugin_dev_request,
            plugins::plugins::plugin_dev_request_dismiss,
            plugins::plugins::plugin_host_present,
            plugins::frame_guard::plugin_link_preconnect_off,
            plugins::plugin_data::plugin_doc_storage_get,
            plugins::plugin_data::plugin_doc_storage_set,
            plugins::plugin_data::plugin_doc_storage_delete,
            plugins::plugin_data::plugin_doc_storage_list,
            plugins::plugin_data::plugin_report_state,
            plugins::plugin_data::plugin_activity_read,
            plugins::plugin_data::plugin_report_failures,
            plugins::plugin_data::plugin_failures_read,
            plugins::plugin_data::plugin_console_append,
            plugins::plugin_data::plugin_console_read,
            plugins::plugin_menus::plugin_set_menus,
            plugins::plugin_files::plugin_pick_save,
            plugins::plugin_files::plugin_write_picked,
            plugins::plugin_files::plugin_pick_open,
            plugins::plugin_files::plugin_clipboard_read,
            plugins::plugin_files::plugin_clipboard_write,
            plugins::plugin_pdf::plugin_view_pdf,
            plugins::plugin_index::plugin_index_view,
            plugins::plugin_index::plugin_index_refresh,
            plugins::plugin_index::plugin_index_start_check,
            plugins::plugin_index::plugin_index_icon,
            plugins::plugin_index::plugin_stage_index,
        ])
        // Build and attach the native menu bar; wire menu-item clicks to
        // `menu-action` events emitted to the webview.
        .setup(move |app| {
            let handle = app.handle();
            #[cfg(target_os = "macos")]
            panel_edit_menu::install();

            // Handle registries for stateful menu items (filled in as the
            // menus below are built; managed as MenuHandles at the end).
            let mut checks: HashMap<String, CheckMenuItem<tauri::Wry>> = HashMap::new();
            let mut gated: HashMap<String, MenuItem<tauri::Wry>> = HashMap::new();

            // Every label below comes from the per-locale table
            // (menu_labels.rs; docs/LOCALIZATION.md "Native menus"), in the
            // language the last session recorded so the first frame is
            // already right. `set_menu_locale` relabels in place later.
            let labels = MenuLabels::for_locale(
                menu_labels::read_persisted_locale(handle.path().app_config_dir().ok().as_deref())
                    .as_deref()
                    .unwrap_or("en"),
            );
            // A macro rather than a closure: a closure returning a borrow of
            // `labels` cannot name that lifetime, and every use here is a
            // plain inline lookup.
            macro_rules! lbl {
                ($key:expr) => {
                    labels.get($key)
                };
            }
            let mut predefined: Vec<(String, PredefinedMenuItem<tauri::Wry>)> = Vec::new();
            let mut predef = |key: &str, item: PredefinedMenuItem<tauri::Wry>| {
                predefined.push((key.to_string(), item.clone()));
                item
            };
            let predef_services = predef(
                "predefined:services",
                PredefinedMenuItem::services(handle, Some(lbl!("predefined:services")))?,
            );
            let predef_hide = predef(
                "predefined:hide",
                PredefinedMenuItem::hide(handle, Some(lbl!("predefined:hide")))?,
            );
            let predef_hide_others = predef(
                "predefined:hide-others",
                PredefinedMenuItem::hide_others(handle, Some(lbl!("predefined:hide-others")))?,
            );
            let predef_show_all = predef(
                "predefined:show-all",
                PredefinedMenuItem::show_all(handle, Some(lbl!("predefined:show-all")))?,
            );
            let predef_quit = predef(
                "predefined:quit",
                PredefinedMenuItem::quit(handle, Some(lbl!("predefined:quit")))?,
            );
            let predef_minimize = predef(
                "predefined:minimize",
                PredefinedMenuItem::minimize(handle, Some(lbl!("predefined:minimize")))?,
            );
            let predef_maximize = predef(
                "predefined:maximize",
                PredefinedMenuItem::maximize(handle, Some(lbl!("predefined:maximize")))?,
            );

            // ----------------------------------------------------------------
            // App menu (macOS — About + Quit)
            // ----------------------------------------------------------------
            let app_settings = MenuItemBuilder::with_id("app-settings", lbl!("app-settings"))
                .accelerator("CmdOrCtrl+,")
                .build(handle)?;

            // "Check for Updates…" follows About (macOS convention), present
            // only in updater-enabled builds.
            let app_about =
                MenuItemBuilder::with_id("app-about", lbl!("app-about")).build(handle)?;
            let app_menu_builder =
                SubmenuBuilder::with_id(handle, "submenu:app", lbl!("submenu:app"))
                    .item(&app_about);
            #[cfg(hew_updater)]
            let app_menu_builder = app_menu_builder.item(
                &MenuItemBuilder::with_id("app-check-updates", lbl!("app-check-updates"))
                    .build(handle)?,
            );
            let app_menu = app_menu_builder
                .separator()
                .item(&app_settings)
                .separator()
                .item(&predef_services)
                .separator()
                .item(&predef_hide)
                .item(&predef_hide_others)
                .item(&predef_show_all)
                .separator()
                .item(&predef_quit)
                .build()?;

            // ----------------------------------------------------------------
            // Open Recent submenu — populated from persisted recents.
            // ----------------------------------------------------------------
            let recents = load_recents(handle);

            // Build an empty submenu first, then populate via the helper so
            // the rebuild logic stays in one place.
            let open_recent_submenu =
                SubmenuBuilder::with_id(handle, "submenu:open-recent", lbl!("submenu:open-recent"))
                    .build()?;
            rebuild_recent_submenu(&open_recent_submenu, handle, &recents, &labels)
                .map_err(|e| tauri::Error::Anyhow(anyhow::anyhow!(e)))?;

            // ----------------------------------------------------------------
            // File menu
            // ----------------------------------------------------------------
            let file_new = gated_item(
                handle,
                &mut gated,
                "file-new",
                lbl!("file-new"),
                Some("CmdOrCtrl+N"),
                Some("CmdOrCtrl+N"),
            )?;
            let file_open = gated_item(
                handle,
                &mut gated,
                "file-open",
                lbl!("file-open"),
                Some("CmdOrCtrl+O"),
                Some("CmdOrCtrl+O"),
            )?;
            // Registered as a GATED item: Import refuses while an explode
            // session is open (ExplodeSessionScope), and the frontend's
            // sync_menu_state push disables the native item to match the
            // web MenuBar/palette gating.
            let file_import = gated_item(
                handle,
                &mut gated,
                "file-import",
                lbl!("file-import"),
                None,
                None,
            )?;
            // Place Image: gated like Import (a picture is placed as an
            // instance, which an open component refuses).
            let file_import_image = gated_item(
                handle,
                &mut gated,
                "file-import-image",
                lbl!("file-import-image"),
                None,
                None,
            )?;
            // Export… opens the unified Export dialog (format — glTF/GLB or
            // STL — chosen there); there used to be a second "Export STL…"
            // item here, but the design calls for format choice handled in-dialog like
            // every other app.
            let file_export = gated_item(
                handle,
                &mut gated,
                "file-export",
                lbl!("file-export"),
                None,
                None,
            )?;
            let file_print = gated_item(
                handle,
                &mut gated,
                "file-print",
                lbl!("file-print"),
                Some("CmdOrCtrl+P"),
                Some("CmdOrCtrl+P"),
            )?;
            // "Open on Phone…" (qr.rs, workers/share-relay/README.md):
            // encrypts the document and uploads it to a cloud dead-drop,
            // showing a QR the phone scans to fetch and decrypt it. Always
            // enabled here — like Save to Library above, macOS gets no live
            // disabled-state push for this item; the frontend refuses an
            // empty document with a toast instead (the web MenuBar's
            // `openOnPhoneDisabled` gating, App.tsx's "open-on-phone"
            // action).
            let file_open_on_phone = gated_item(
                handle,
                &mut gated,
                "file-open-on-phone",
                lbl!("file-open-on-phone"),
                None,
                None,
            )?;
            let file_save = gated_item(
                handle,
                &mut gated,
                "file-save",
                lbl!("file-save"),
                Some("CmdOrCtrl+S"),
                Some("CmdOrCtrl+S"),
            )?;
            let file_save_as = gated_item(
                handle,
                &mut gated,
                "file-save-as",
                lbl!("file-save-as"),
                Some("Shift+CmdOrCtrl+S"),
                Some("Shift+CmdOrCtrl+S"),
            )?;
            // Throws away every change since the last save after one
            // confirmation (App.tsx's "revert-to-saved"). A GATED item: the
            // frontend's sync_menu_state push enables it only while the
            // document has a file and unsaved changes, as the web MenuBar
            // does. Starts disabled: nothing is open at launch.
            let file_revert = gated_item(
                handle,
                &mut gated,
                "file-revert",
                lbl!("file-revert"),
                None,
                None,
            )?;
            let _ = file_revert.set_enabled(false);
            // Prompts for a name (SaveToLibraryPopover's centered "modal"
            // variant) then writes the whole document as a library item —
            // always enabled here (macOS has no equivalent of the web
            // MenuBar's `disabled` prop); the frontend no-ops with a toast on
            // a platform without a library backend, same posture as every
            // other native item that has no web-gated counterpart.
            let file_save_to_library = gated_item(
                handle,
                &mut gated,
                "file-save-to-library",
                lbl!("file-save-to-library"),
                None,
                None,
            )?;
            // Deletes every unused palette material and component
            // definition as one undoable step (v1.1 assets lane). No
            // accelerator — a housekeeping action, not a frequent one. The
            // frontend confirms with a preview modal before committing; the
            // native item just opens that same flow (App.tsx's
            // "purge-unused" action).
            let file_purge_unused = gated_item(
                handle,
                &mut gated,
                "file-purge-unused",
                lbl!("file-purge-unused"),
                None,
                None,
            )?;
            let file_close = gated_item(
                handle,
                &mut gated,
                "file-close",
                lbl!("file-close"),
                Some("CmdOrCtrl+W"),
                Some("CmdOrCtrl+W"),
            )?;

            // HIG File order (TextEdit/Pages shape): the document block
            // (New/Open/Open Recent), then Close + the save block, then
            // interchange (Import/Export), then sharing, with Print… last —
            // as the platform guidelines put it.
            let file_menu = SubmenuBuilder::with_id(handle, "submenu:file", lbl!("submenu:file"))
                .item(&file_new)
                .item(&file_open)
                .item(&open_recent_submenu)
                .separator()
                .item(&file_close)
                .item(&file_save)
                .item(&file_save_as)
                .item(&file_revert)
                .item(&file_save_to_library)
                .separator()
                .item(&file_purge_unused)
                .separator()
                .item(&file_import)
                .item(&file_import_image)
                .item(&file_export)
                .separator()
                .item(&file_open_on_phone)
                .separator()
                .item(&file_print)
                .build()?;

            // ----------------------------------------------------------------
            // Edit menu
            // ----------------------------------------------------------------
            // Registered via `gated_item` (not a bare `MenuItemBuilder`) so
            // `sync_menu_state` can reach them through `guard.items` — Lane C
            // (docs/design/v1.1-cycle.md) wants their TEXT to track the top
            // undo/redo entry's label ("Undo Push/Pull"), which needs the
            // same handle enable/disable already uses.
            let edit_undo = gated_item(
                handle,
                &mut gated,
                "edit-undo",
                lbl!("edit-undo"),
                Some("CmdOrCtrl+Z"),
                Some("CmdOrCtrl+Z"),
            )?;
            let edit_redo = gated_item(
                handle,
                &mut gated,
                "edit-redo",
                lbl!("edit-redo"),
                Some("Shift+CmdOrCtrl+Z"),
                Some("Shift+CmdOrCtrl+Z"),
            )?;
            // No accelerator: a bare Backspace/Delete binding here would be a
            // global OS-level shortcut that fires even while typing in a text
            // field or dialog, unlike the JS keydown handler (App.tsx), which
            // is scoped to the Select tool and guards typing contexts. Relying
            // on the JS handler for the keyboard path is the documented
            // fallback when the menu lib's accelerator can't be scoped.
            let edit_delete = gated_item(
                handle,
                &mut gated,
                "edit-delete",
                lbl!("edit-delete"),
                None,
                None,
            )?;
            // Cut / Copy / Select All / Paste In Place carry their standard
            // key equivalents on macOS ONLY, ungated there (`edit_item`):
            // WebKit hands a Command key equivalent to the page — and to a
            // focused text field — before AppKit consults the menu bar, so
            // the JS keydown handler (App.tsx) keeps the viewport path, and
            // the menu item only fires when neither claimed the key. The
            // dispatcher then forwards a fire that lands while a text field
            // has focus to that field's own editing command, which is what
            // makes Cmd+C/X/A work in a rename field at all: a WebKit text
            // field has no editing key equivalents of its own on macOS and
            // relies on the Edit menu for them. A gated (disabled) item has
            // no key equivalent, hence ungated on macOS (Cut has the one
            // exception noted below it). Paste is the same
            // kind of item: a fire that lands in a text field reads the OS
            // clipboard through the clipboard-manager plugin and inserts the
            // text, so every Edit item is an ordinary one (no native paste
            // action with its own icon). On Windows and Linux the menu
            // library's accelerator
            // table runs BEFORE the webview, so these items stay
            // accelerator-free and gated there (the JS handler owns the
            // keyboard path), exactly as before.
            let edit_cut = edit_item(
                handle,
                &mut gated,
                "edit-cut",
                lbl!("edit-cut"),
                "CmdOrCtrl+X",
            )?;
            // Cut has a handle on macOS too: the app greys it while a plugin
            // window's control has the keyboard, and pushes it enabled at
            // every other time.
            gated.insert("edit-cut".to_string(), edit_cut.clone());
            let edit_copy = edit_item(
                handle,
                &mut gated,
                "edit-copy",
                lbl!("edit-copy"),
                "CmdOrCtrl+C",
            )?;
            let edit_paste = edit_item(
                handle,
                &mut gated,
                "edit-paste",
                lbl!("edit-paste"),
                "CmdOrCtrl+V",
            )?;
            let edit_paste_in_place = edit_item(
                handle,
                &mut gated,
                "edit-paste-in-place",
                lbl!("edit-paste-in-place"),
                "Shift+CmdOrCtrl+V",
            )?;
            // Linked copies: Paste independent (the explicit unlinked form) and
            // Paste linked (the explicit linked form while "Copies are linked"
            // is off). Both gate on the clipboard having content, like Paste.
            let edit_paste_independent = gated_item(
                handle,
                &mut gated,
                "edit-paste-independent",
                lbl!("edit-paste-independent"),
                None,
                None,
            )?;
            let edit_paste_linked = gated_item(
                handle,
                &mut gated,
                "edit-paste-linked",
                lbl!("edit-paste-linked"),
                None,
                None,
            )?;
            let edit_select_all = edit_item(
                handle,
                &mut gated,
                "edit-select-all",
                lbl!("edit-select-all"),
                "CmdOrCtrl+A",
            )?;
            let edit_select_none = gated_item(
                handle,
                &mut gated,
                "edit-select-none",
                lbl!("edit-select-none"),
                Some("Shift+CmdOrCtrl+A"),
                None,
            )?;
            // No accelerator on any platform: SketchUp's own Shift+Cmd+I /
            // Ctrl+Shift+I is already claimed by Hew's Outliner toggle, so
            // Invert Selection is menu- and palette-only.
            let edit_invert_selection = gated_item(
                handle,
                &mut gated,
                "edit-invert-selection",
                lbl!("edit-invert-selection"),
                None,
                None,
            )?;
            let edit_delete_guides = gated_item(
                handle,
                &mut gated,
                "edit-delete-guides",
                lbl!("edit-delete-guides"),
                None,
                None,
            )?;

            // Object commands (previously buttons inside the Outliner panel —
            // they belong in the menu bar, enabled per selection via
            // `sync_menu_state`). Start disabled: nothing is selected at launch.
            let edit_group = gated_item(
                handle,
                &mut gated,
                "edit-group",
                lbl!("edit-group"),
                Some("CmdOrCtrl+G"),
                Some("CmdOrCtrl+G"),
            )?;
            let edit_ungroup = gated_item(
                handle,
                &mut gated,
                "edit-ungroup",
                lbl!("edit-ungroup"),
                Some("Shift+CmdOrCtrl+G"),
                Some("Shift+CmdOrCtrl+G"),
            )?;
            let edit_make_component = gated_item(
                handle,
                &mut gated,
                "edit-make-component",
                lbl!("edit-make-component"),
                None,
                None,
            )?;
            let edit_place_copy = gated_item(
                handle,
                &mut gated,
                "edit-place-copy",
                lbl!("edit-place-copy"),
                None,
                None,
            )?;
            let edit_explode = gated_item(
                handle,
                &mut gated,
                "edit-explode",
                lbl!("edit-explode"),
                None,
                None,
            )?;
            // The contextual dock's Save to Library verb, here too so it
            // stays reachable with the dock turned off (View ▸ Contextual
            // Dock). Distinct from File ▸ Save to Library…, which saves the
            // whole document.
            let edit_save_selection_to_library = gated_item(
                handle,
                &mut gated,
                "edit-save-selection-to-library",
                lbl!("edit-save-selection-to-library"),
                None,
                None,
            )?;
            let edit_make_unique = gated_item(
                handle,
                &mut gated,
                "edit-make-unique",
                lbl!("edit-make-unique"),
                None,
                None,
            )?;
            let edit_unlink = gated_item(
                handle,
                &mut gated,
                "edit-unlink",
                lbl!("edit-unlink"),
                None,
                None,
            )?;
            let edit_unlink_all = gated_item(
                handle,
                &mut gated,
                "edit-unlink-all",
                lbl!("edit-unlink-all"),
                None,
                None,
            )?;
            // Lock (OW-1): Edit ▸ Lock and Unlock ▸ Selected / All. No
            // accelerator, by design: locking is a deliberate act, and the
            // shortcut policy keeps keys for what is used constantly.
            let edit_lock = gated_item(
                handle,
                &mut gated,
                "edit-lock",
                lbl!("edit-lock"),
                None,
                None,
            )?;
            let edit_unlock_selected = gated_item(
                handle,
                &mut gated,
                "edit-unlock-selected",
                lbl!("edit-unlock-selected"),
                None,
                None,
            )?;
            let edit_unlock_all = gated_item(
                handle,
                &mut gated,
                "edit-unlock-all",
                lbl!("edit-unlock-all"),
                None,
                None,
            )?;
            // Hide block (Edit ▸ Hide / Unhide Last / Unhide All). Gated like
            // the Unlock entries; no accelerator.
            let edit_hide = gated_item(
                handle,
                &mut gated,
                "edit-hide",
                lbl!("edit-hide"),
                None,
                None,
            )?;
            let edit_unhide_last = gated_item(
                handle,
                &mut gated,
                "edit-unhide-last",
                lbl!("edit-unhide-last"),
                None,
                None,
            )?;
            let edit_unhide_all = gated_item(
                handle,
                &mut gated,
                "edit-unhide-all",
                lbl!("edit-unhide-all"),
                None,
                None,
            )?;
            let edit_link_identical_copies = gated_item(
                handle,
                &mut gated,
                "edit-link-identical-copies",
                lbl!("edit-link-identical-copies"),
                None,
                None,
            )?;
            let edit_select_all_copies = gated_item(
                handle,
                &mut gated,
                "edit-select-all-copies",
                lbl!("edit-select-all-copies"),
                None,
                None,
            )?;
            // Flip Along ▸ Red / Green / Blue: mirror the selection in place
            // across the plane through its center whose normal is that axis.
            let edit_flip_red = gated_item(
                handle,
                &mut gated,
                "edit-flip-red",
                lbl!("edit-flip-red"),
                None,
                None,
            )?;
            let edit_flip_green = gated_item(
                handle,
                &mut gated,
                "edit-flip-green",
                lbl!("edit-flip-green"),
                None,
                None,
            )?;
            let edit_flip_blue = gated_item(
                handle,
                &mut gated,
                "edit-flip-blue",
                lbl!("edit-flip-blue"),
                None,
                None,
            )?;
            let edit_union = gated_item(
                handle,
                &mut gated,
                "edit-union",
                lbl!("edit-union"),
                None,
                None,
            )?;
            let edit_subtract = gated_item(
                handle,
                &mut gated,
                "edit-subtract",
                lbl!("edit-subtract"),
                None,
                None,
            )?;
            let edit_intersect = gated_item(
                handle,
                &mut gated,
                "edit-intersect",
                lbl!("edit-intersect"),
                None,
                None,
            )?;
            for item in [
                &edit_group,
                &edit_ungroup,
                &edit_make_component,
                &edit_place_copy,
                &edit_explode,
                &edit_save_selection_to_library,
                &edit_make_unique,
                &edit_unlink,
                &edit_unlink_all,
                &edit_lock,
                &edit_unlock_selected,
                &edit_unlock_all,
                &edit_hide,
                &edit_unhide_last,
                &edit_unhide_all,
                &edit_link_identical_copies,
                &edit_select_all_copies,
                &edit_flip_red,
                &edit_flip_green,
                &edit_flip_blue,
                &edit_paste_independent,
                &edit_paste_linked,
                &edit_union,
                &edit_subtract,
                &edit_intersect,
            ] {
                let _ = item.set_enabled(false);
            }

            // Edit stays textbook HIG (undo block, delete/select block, then
            // the specialized guide cleanup); everything object-level lives in
            // the Object menu below.
            let unlock_menu =
                SubmenuBuilder::with_id(handle, "submenu:unlock", lbl!("submenu:unlock"))
                    .item(&edit_unlock_selected)
                    .item(&edit_unlock_all)
                    .build()?;
            let edit_menu = SubmenuBuilder::with_id(handle, "submenu:edit", lbl!("submenu:edit"))
                .item(&edit_undo)
                .item(&edit_redo)
                .separator()
                .item(&edit_cut)
                .item(&edit_copy)
                .item(&edit_paste)
                .item(&edit_paste_in_place)
                .item(&edit_paste_independent)
                .item(&edit_paste_linked)
                .separator()
                .item(&edit_delete)
                .item(&edit_select_all)
                .item(&edit_select_none)
                .item(&edit_invert_selection)
                .separator()
                .item(&edit_lock)
                .item(&unlock_menu)
                .separator()
                .item(&edit_hide)
                .item(&edit_unhide_last)
                .item(&edit_unhide_all)
                .separator()
                .item(&edit_delete_guides)
                .build()?;

            // ----------------------------------------------------------------
            // Object menu — commands that act on the selected Objects/Groups/
            // Components (containers, component lifecycle, booleans). Split
            // out of Edit so the HIG-standard Edit menu stays small and
            // future object commands (mirror, flip, lock, …) have an obvious
            // home. Item ids keep their historical `edit-` prefix — they are
            // wire ids shared with the dispatch switch, sync_menu_state, and
            // the palette, not user-visible text.
            // ----------------------------------------------------------------
            // Make Solid… — always enabled (it works on the selection, or the whole
            // model when nothing is selected), so a plain item rather than `gated_item`.
            let object_make_solid = gated_item(
                handle,
                &mut gated,
                "object-make-solid",
                lbl!("object-make-solid"),
                None,
                None,
            )?;
            // Model Health… opens the floating window (docs/design/import-health.md),
            // or brings it forward; also always enabled, so a plain item.
            let object_model_health = gated_item(
                handle,
                &mut gated,
                "object-model-health",
                lbl!("object-model-health"),
                None,
                None,
            )?;
            // Smooth ▸ Off / 1 / 2 / 3 (check items reflecting the selection's
            // level) / Bake Smooth, and Soften Edges… — selection-gated like
            // the booleans (docs/design/true-curves-ui-organization.md
            // section 6). The levels are check items so `sync_menu_state`
            // reaches them through `checks`.
            let object_smooth_off = check_item(
                handle,
                &mut checks,
                "object-smooth-off",
                lbl!("object-smooth-off"),
                None,
                None,
            )?;
            let object_smooth_1 = check_item(
                handle,
                &mut checks,
                "object-smooth-1",
                lbl!("object-smooth-1"),
                None,
                None,
            )?;
            let object_smooth_2 = check_item(
                handle,
                &mut checks,
                "object-smooth-2",
                lbl!("object-smooth-2"),
                None,
                None,
            )?;
            let object_smooth_3 = check_item(
                handle,
                &mut checks,
                "object-smooth-3",
                lbl!("object-smooth-3"),
                None,
                None,
            )?;
            let object_bake_smooth = gated_item(
                handle,
                &mut gated,
                "object-bake-smooth",
                lbl!("object-bake-smooth"),
                None,
                None,
            )?;
            let object_soften_edges = gated_item(
                handle,
                &mut gated,
                "object-soften-edges",
                lbl!("object-soften-edges"),
                None,
                None,
            )?;
            for item in [
                &object_smooth_off,
                &object_smooth_1,
                &object_smooth_2,
                &object_smooth_3,
            ] {
                let _ = item.set_enabled(false);
            }
            for item in [&object_bake_smooth, &object_soften_edges] {
                let _ = item.set_enabled(false);
            }
            let object_smooth_menu = SubmenuBuilder::with_id(
                handle,
                "submenu:object-smooth",
                lbl!("submenu:object-smooth"),
            )
            .item(&object_smooth_off)
            .item(&object_smooth_1)
            .item(&object_smooth_2)
            .item(&object_smooth_3)
            .separator()
            .item(&object_bake_smooth)
            .build()?;
            let flip_along_menu =
                SubmenuBuilder::with_id(handle, "submenu:flip-along", lbl!("submenu:flip-along"))
                    .item(&edit_flip_red)
                    .item(&edit_flip_green)
                    .item(&edit_flip_blue)
                    .build()?;
            let object_menu =
                SubmenuBuilder::with_id(handle, "submenu:object", lbl!("submenu:object"))
                    .item(&edit_group)
                    .item(&edit_ungroup)
                    .separator()
                    .item(&edit_make_component)
                    .item(&edit_make_unique)
                    .item(&edit_unlink)
                    .item(&edit_unlink_all)
                    .item(&edit_link_identical_copies)
                    .item(&edit_select_all_copies)
                    .item(&flip_along_menu)
                    .item(&edit_place_copy)
                    .item(&edit_explode)
                    .item(&edit_save_selection_to_library)
                    .separator()
                    .item(&edit_union)
                    .item(&edit_subtract)
                    .item(&edit_intersect)
                    .separator()
                    .item(&object_smooth_menu)
                    .item(&object_soften_edges)
                    .separator()
                    .item(&object_make_solid)
                    .item(&object_model_health)
                    .build()?;

            // ----------------------------------------------------------------
            // View menu
            // ----------------------------------------------------------------
            let view_axes = check_item(
                handle,
                &mut checks,
                "view-axes",
                lbl!("view-axes"),
                None,
                None,
            )?;
            // Part Axes: the frame of the selected or edited component.
            let view_part_axes = check_item(
                handle,
                &mut checks,
                "view-part-axes",
                lbl!("view-part-axes"),
                None,
                None,
            )?;
            // Hide Rest of Model: while a context is open, hide everything outside it.
            let view_hide_rest = check_item(
                handle,
                &mut checks,
                "view-hide-rest",
                lbl!("view-hide-rest"),
                None,
                None,
            )?;
            // Realistic Materials: the resolved preference, shared with the web View menu.
            let view_realistic_materials = check_item(
                handle,
                &mut checks,
                "view-realistic-materials",
                lbl!("view-realistic-materials"),
                None,
                None,
            )?;
            // Reset the movable drawing axes (tool-parity §4) back to world
            // identity — a plain action, not a checkable toggle like Axes/
            // Grid/Guides above, so it's built with `MenuItemBuilder`
            // directly (same shape as "edit-delete-guides" below) rather
            // than `check_item`.
            let view_reset_axes = gated_item(
                handle,
                &mut gated,
                "view-reset-axes",
                lbl!("view-reset-axes"),
                None,
                None,
            )?;
            let view_grid = check_item(
                handle,
                &mut checks,
                "view-grid",
                lbl!("view-grid"),
                None,
                None,
            )?;
            let view_guides = check_item(
                handle,
                &mut checks,
                "view-guides",
                lbl!("view-guides"),
                None,
                None,
            )?;
            let view_tangent_edges = check_item(
                handle,
                &mut checks,
                "view-tangent-edges",
                lbl!("view-tangent-edges"),
                None,
                None,
            )?;
            // Section Plane's active (clipping) toggle — moved here from Tools
            // (section-plane-polish D3); same "toggle-section-active" dispatch
            // it always had. Checked only when a section is BOTH placed and
            // active; `sync_menu_state`'s `enabled` map (driven by the same
            // `view-section-plane` id) disables it while nothing is placed.
            // Labelled "Section Cut", not "Section Plane": the TOOL (which
            // places the plane) keeps that name under Tools; this toggle
            // clips/unclips the placed cut — the same naming split SketchUp
            // draws (View ▸ Section Cuts vs Tools ▸ Section Plane). The id
            // stays `view-section-plane` (wire id, not user-visible).
            let view_section_plane = check_item(
                handle,
                &mut checks,
                "view-section-plane",
                lbl!("view-section-plane"),
                None,
                None,
            )?;
            // Whole-model render modes: independent checkable toggles, no
            // accelerators (SketchUp binds none), per window, never saved.
            let view_xray = check_item(
                handle,
                &mut checks,
                "view-xray",
                lbl!("view-xray"),
                None,
                None,
            )?;
            let view_wireframe = check_item(
                handle,
                &mut checks,
                "view-wireframe",
                lbl!("view-wireframe"),
                None,
                None,
            )?;
            // Command palette — `Cmd/Ctrl+/` on every platform, matching the
            // JS keydown handler's binding in App.tsx so one shortcut is true
            // in both shells and the web build. `/` rather than `K` because
            // `Cmd+K` is Rectangle's classic macOS SketchUp accelerator and
            // keeps that job; the palette isn't a tool and has no claim on the
            // SketchUp key scheme. (Ctrl+K still opens the palette off-macOS
            // as an unadvertised alias — the JS handler keeps it.)
            let view_palette = gated_item(
                handle,
                &mut gated,
                "view-palette",
                lbl!("view-palette"),
                Some("CmdOrCtrl+/"),
                Some("CmdOrCtrl+/"),
            )?;

            // The window's chrome — the tool rail's icons-only mode, the
            // whole right-hand tray, and the contextual dock — ahead of the
            // tray's own sections. No accelerators: these are
            // set-and-forget layout choices, not worth a reserved chord
            // (SketchUp keeps none for its trays either).
            let view_compact_rail = check_item(
                handle,
                &mut checks,
                "view-compact-rail",
                lbl!("view-compact-rail"),
                None,
                None,
            )?;
            let view_tray = check_item(
                handle,
                &mut checks,
                "view-tray",
                lbl!("view-tray"),
                None,
                None,
            )?;
            let view_dock = check_item(
                handle,
                &mut checks,
                "view-dock",
                lbl!("view-dock"),
                None,
                None,
            )?;

            // Panel toggles — HIG puts show/hide of interface panels in the
            // View menu (Window holds actual windows). Ids keep their
            // historical `win-` prefix from when these lived on the Window
            // menu — wire ids, not user-visible text.
            let win_model_info = check_item(
                handle,
                &mut checks,
                "win-model-info",
                lbl!("win-model-info"),
                Some("Shift+CmdOrCtrl+I"),
                Some("Shift+CmdOrCtrl+I"),
            )?;
            let win_object_info = check_item(
                handle,
                &mut checks,
                "win-object-info",
                lbl!("win-object-info"),
                Some("Shift+CmdOrCtrl+O"),
                Some("Shift+CmdOrCtrl+O"),
            )?;
            let win_materials = check_item(
                handle,
                &mut checks,
                "win-materials",
                lbl!("win-materials"),
                Some("Shift+CmdOrCtrl+C"),
                Some("Shift+CmdOrCtrl+C"),
            )?;
            let win_components = check_item(
                handle,
                &mut checks,
                "win-components",
                lbl!("win-components"),
                Some("Shift+CmdOrCtrl+M"),
                Some("Shift+CmdOrCtrl+M"),
            )?;
            let win_tags = check_item(
                handle,
                &mut checks,
                "win-tags",
                lbl!("win-tags"),
                Some("Shift+CmdOrCtrl+T"),
                Some("Shift+CmdOrCtrl+T"),
            )?;
            // The Scenes panel toggle lives inside the Scenes submenu below,
            // keeping the whole feature (panel + actions + transitions) in
            // one place. No accelerator, same reasoning as win-debug-log: a
            // sixth Shift+Cmd pane chord isn't worth reserving.
            let win_scenes = check_item(
                handle,
                &mut checks,
                "win-scenes",
                lbl!("win-scenes"),
                None,
                None,
            )?;
            // Changes panel (Lane C, docs/design/v1.1-cycle.md): this
            // session's undo/redo entries since the last save. No
            // accelerator, same reasoning as win-scenes/win-debug-log.
            let win_changes = check_item(
                handle,
                &mut checks,
                "win-changes",
                lbl!("win-changes"),
                None,
                None,
            )?;

            // View ▸ Scenes (docs/design/scenes.md §5): Add/Update/Next/
            // Previous plus the Scene Transitions checkmark (a SPEC.md
            // deviation — the design put transitions in Settings; it lives
            // here at a fixed 600ms instead, App.tsx's own comment on why).
            // Next/Previous carry NO native accelerator on purpose: the JS
            // keydown handler already binds bare Page Down/Page Up on every
            // platform (no CmdOrCtrl, so it isn't gated behind
            // `nativeMenuOwnsModCombos`) — a native accelerator here would
            // double-fire alongside it on macOS.
            let scenes_add = gated_item(
                handle,
                &mut gated,
                "scenes-add",
                lbl!("scenes-add"),
                None,
                None,
            )?;
            let scenes_update = gated_item(
                handle,
                &mut gated,
                "scenes-update",
                lbl!("scenes-update"),
                None,
                None,
            )?;
            let _ = scenes_update.set_enabled(false); // nothing active at launch
            let scenes_next = gated_item(
                handle,
                &mut gated,
                "scenes-next",
                lbl!("scenes-next"),
                None,
                None,
            )?;
            let _ = scenes_next.set_enabled(false); // no Scenes at launch
            let scenes_previous = gated_item(
                handle,
                &mut gated,
                "scenes-previous",
                lbl!("scenes-previous"),
                None,
                None,
            )?;
            let _ = scenes_previous.set_enabled(false);
            let scenes_transitions = check_item(
                handle,
                &mut checks,
                "scenes-transitions",
                lbl!("scenes-transitions"),
                None,
                None,
            )?;
            let scenes_menu =
                SubmenuBuilder::with_id(handle, "submenu:scenes", lbl!("submenu:scenes"))
                    .item(&win_scenes)
                    .item(&PredefinedMenuItem::separator(handle)?)
                    .item(&scenes_add)
                    .item(&scenes_update)
                    .item(&PredefinedMenuItem::separator(handle)?)
                    .item(&scenes_next)
                    .item(&scenes_previous)
                    .item(&PredefinedMenuItem::separator(handle)?)
                    .item(&scenes_transitions)
                    .build()?;

            let view_menu = SubmenuBuilder::with_id(handle, "submenu:view", lbl!("submenu:view"))
                .item(&view_axes)
                .item(&view_part_axes)
                .item(&view_hide_rest)
                .item(&view_realistic_materials)
                .item(&view_reset_axes)
                .item(&view_grid)
                .item(&view_guides)
                .item(&view_tangent_edges)
                .item(&view_section_plane)
                .item(&view_xray)
                .item(&view_wireframe)
                .item(&PredefinedMenuItem::separator(handle)?)
                .item(&view_compact_rail)
                .item(&view_tray)
                .item(&view_dock)
                .item(&PredefinedMenuItem::separator(handle)?)
                .item(&win_model_info)
                .item(&win_object_info)
                .item(&win_materials)
                .item(&win_components)
                .item(&win_tags)
                .item(&PredefinedMenuItem::separator(handle)?)
                .item(&scenes_menu)
                .item(&win_changes)
                .item(&PredefinedMenuItem::separator(handle)?)
                .item(&view_palette)
                .build()?;

            // ----------------------------------------------------------------
            // Draw menu
            // ----------------------------------------------------------------
            let draw_rect = check_item(
                handle,
                &mut checks,
                "draw-rectangle",
                lbl!("draw-rectangle"),
                Some("CmdOrCtrl+K"),
                Some("R"),
            )?;

            let draw_circle = check_item(
                handle,
                &mut checks,
                "draw-circle",
                lbl!("draw-circle"),
                None,
                Some("C"),
            )?;

            // Polygon: SketchUp assigns no default key (it lives in the
            // shapes flyout) — no accelerator on either platform.
            let draw_polygon = check_item(
                handle,
                &mut checks,
                "draw-polygon",
                lbl!("draw-polygon"),
                None,
                None,
            )?;

            // Arc : Cmd+J is SketchUp's arc-family
            // key on macOS, even though Hew's Arc is the simpler 2-point
            // gesture rather than SketchUp's multi-mode arc tool family.
            let draw_arc = check_item(
                handle,
                &mut checks,
                "draw-arc",
                lbl!("draw-arc"),
                Some("CmdOrCtrl+J"),
                Some("A"),
            )?;

            let draw_line = check_item(
                handle,
                &mut checks,
                "draw-line",
                lbl!("draw-line"),
                Some("CmdOrCtrl+L"),
                Some("L"),
            )?;

            // "3D Text…" opens a dialog rather than arming a tool, so it's a
            // plain one-off item (no checked state — see `cam_zoom_extents`
            // above for the same pattern), not `check_item`. Draw placement
            // matches the web MenuBar and command palette (docs/design/3d-text.md).
            // Registered as a GATED item like Import above: 3D Text refuses
            // while an explode session is open.
            let draw_3d_text = gated_item(
                handle,
                &mut gated,
                "draw-3d-text",
                lbl!("draw-3d-text"),
                None,
                None,
            )?;

            // Flat, in two groups: stroke tools (open paths), then closed
            // shapes — future curve tools join the first group, new
            // primitives the second. Submenus return only if the menu ever
            // outgrows ~10 items (the old "Lines" submenu held ONE item).
            let draw_menu = SubmenuBuilder::with_id(handle, "submenu:draw", lbl!("submenu:draw"))
                .item(&draw_line)
                .item(&draw_arc)
                .separator()
                .item(&draw_rect)
                .item(&draw_circle)
                .item(&draw_polygon)
                .separator()
                .item(&draw_3d_text)
                .build()?;

            // ----------------------------------------------------------------
            // Tools menu
            // ----------------------------------------------------------------
            let tool_select = check_item(
                handle,
                &mut checks,
                "tool-select",
                lbl!("tool-select"),
                None,
                Some("Space"),
            )?;
            let tool_paint = check_item(
                handle,
                &mut checks,
                "tool-paint",
                lbl!("tool-paint"),
                None,
                Some("B"),
            )?;
            let tool_position_texture = check_item(
                handle,
                &mut checks,
                "tool-position-texture",
                lbl!("tool-position-texture"),
                None,
                None,
            )?;
            let tool_move = check_item(
                handle,
                &mut checks,
                "tool-move",
                lbl!("tool-move"),
                Some("CmdOrCtrl+0"),
                Some("M"),
            )?;
            let tool_rotate = check_item(
                handle,
                &mut checks,
                "tool-rotate",
                lbl!("tool-rotate"),
                Some("CmdOrCtrl+8"),
                Some("Q"),
            )?;
            let tool_scale = check_item(
                handle,
                &mut checks,
                "tool-scale",
                lbl!("tool-scale"),
                Some("CmdOrCtrl+9"),
                Some("S"),
            )?;
            let tool_flip = check_item(
                handle,
                &mut checks,
                "tool-flip",
                lbl!("tool-flip"),
                None,
                None,
            )?;
            let tool_pushpull = check_item(
                handle,
                &mut checks,
                "tool-pushpull",
                lbl!("tool-pushpull"),
                Some("CmdOrCtrl+="),
                Some("P"),
            )?;
            let tool_follow_me = check_item(
                handle,
                &mut checks,
                "tool-follow-me",
                lbl!("tool-follow-me"),
                None,
                None,
            )?;

            let tool_revolve = check_item(
                handle,
                &mut checks,
                "tool-revolve",
                lbl!("tool-revolve"),
                None,
                None,
            )?;
            let tool_loft = check_item(
                handle,
                &mut checks,
                "tool-loft",
                lbl!("tool-loft"),
                None,
                None,
            )?;
            // Deform is one tool in four modes; each mode is its own radio
            // item, and only the running mode is checked.
            let tool_deform_twist = check_item(
                handle,
                &mut checks,
                "tool-deform-twist",
                lbl!("tool-deform-twist"),
                None,
                None,
            )?;
            let tool_deform_bend = check_item(
                handle,
                &mut checks,
                "tool-deform-bend",
                lbl!("tool-deform-bend"),
                None,
                None,
            )?;
            let tool_deform_taper = check_item(
                handle,
                &mut checks,
                "tool-deform-taper",
                lbl!("tool-deform-taper"),
                None,
                None,
            )?;
            let tool_deform_bend_path = check_item(
                handle,
                &mut checks,
                "tool-deform-bend-path",
                lbl!("tool-deform-bend-path"),
                None,
                None,
            )?;
            let tool_offset = check_item(
                handle,
                &mut checks,
                "tool-offset",
                lbl!("tool-offset"),
                None,
                Some("F"),
            )?;
            let tool_fillet = check_item(
                handle,
                &mut checks,
                "tool-fillet",
                lbl!("tool-fillet"),
                None,
                Some("Shift+F"),
            )?;
            let tool_chamfer = gated_item(
                handle,
                &mut gated,
                "tool-chamfer",
                lbl!("tool-chamfer"),
                None,
                None,
            )?;
            let tool_path_array = check_item(
                handle,
                &mut checks,
                "tool-path-array",
                lbl!("tool-path-array"),
                None,
                None,
            )?;
            let tool_shell = check_item(
                handle,
                &mut checks,
                "tool-shell",
                lbl!("tool-shell"),
                None,
                None,
            )?;
            let tool_project = check_item(
                handle,
                &mut checks,
                "tool-project",
                lbl!("tool-project"),
                None,
                None,
            )?;
            let tool_eraser = check_item(
                handle,
                &mut checks,
                "tool-eraser",
                lbl!("tool-eraser"),
                None,
                Some("E"),
            )?;
            let tool_tape_measure = check_item(
                handle,
                &mut checks,
                "tool-tape-measure",
                lbl!("tool-tape-measure"),
                Some("CmdOrCtrl+D"),
                Some("T"),
            )?;
            let tool_dimension = check_item(
                handle,
                &mut checks,
                "tool-dimension",
                lbl!("tool-dimension"),
                None,
                None,
            )?;
            let tool_protractor = check_item(
                handle,
                &mut checks,
                "tool-protractor",
                lbl!("tool-protractor"),
                None,
                None,
            )?;
            let tool_slice = check_item(
                handle,
                &mut checks,
                "tool-slice",
                lbl!("tool-slice"),
                None,
                None,
            )?;
            let tool_section_plane = check_item(
                handle,
                &mut checks,
                "tool-section-plane",
                lbl!("tool-section-plane"),
                None,
                None,
            )?;
            let tool_edit_vertex = check_item(
                handle,
                &mut checks,
                "tool-edit-vertex",
                lbl!("tool-edit-vertex"),
                None,
                None,
            )?;
            let tool_axes = check_item(
                handle,
                &mut checks,
                "tool-axes",
                lbl!("tool-axes"),
                None,
                None,
            )?;
            let tool_text = check_item(
                handle,
                &mut checks,
                "tool-text",
                lbl!("tool-text"),
                None,
                None,
            )?;

            // SketchUp's Tools order (docs/design/true-curves-ui-organization.md
            // section 4): select and eraser, transform, the everyday shaping
            // tools, then two submenus — Shape (tools that make or reshape a
            // whole solid) and Deform (its four modes) — then the measure,
            // annotate, and model-space utilities. Mirrors the web MenuBar.
            let shape_menu =
                SubmenuBuilder::with_id(handle, "submenu:shape", lbl!("submenu:shape"))
                    .item(&tool_revolve)
                    .item(&tool_loft)
                    .item(&tool_shell)
                    .item(&tool_project)
                    .separator()
                    .item(&tool_path_array)
                    .build()?;
            let deform_menu =
                SubmenuBuilder::with_id(handle, "submenu:deform", lbl!("submenu:deform"))
                    .item(&tool_deform_twist)
                    .item(&tool_deform_bend)
                    .item(&tool_deform_taper)
                    .item(&tool_deform_bend_path)
                    .build()?;
            let tools_menu =
                SubmenuBuilder::with_id(handle, "submenu:tools", lbl!("submenu:tools"))
                    .item(&tool_select)
                    .item(&tool_eraser)
                    .item(&tool_paint)
                    .item(&tool_position_texture)
                    .separator()
                    .item(&tool_move)
                    .item(&tool_rotate)
                    .item(&tool_scale)
                    .item(&tool_flip)
                    .separator()
                    .item(&tool_pushpull)
                    .item(&tool_follow_me)
                    .item(&tool_offset)
                    .item(&tool_fillet)
                    .item(&tool_chamfer)
                    .separator()
                    .item(&shape_menu)
                    .item(&deform_menu)
                    .separator()
                    .item(&tool_slice)
                    .item(&tool_edit_vertex)
                    .separator()
                    .item(&tool_tape_measure)
                    .item(&tool_protractor)
                    .item(&tool_dimension)
                    .item(&tool_text)
                    .separator()
                    .item(&tool_axes)
                    .item(&tool_section_plane)
                    .build()?;

            // ----------------------------------------------------------------
            // Camera menu
            // ----------------------------------------------------------------
            // Camera tools: SketchUp's real O / H / Z on non-Mac (
            // verified against the official 2024 Windows Quick Reference
            // Card); macOS keeps its pre-existing Cmd-combos.
            let cam_orbit = check_item(
                handle,
                &mut checks,
                "cam-orbit",
                lbl!("cam-orbit"),
                Some("CmdOrCtrl+B"),
                Some("O"),
            )?;
            let cam_pan = check_item(
                handle,
                &mut checks,
                "cam-pan",
                lbl!("cam-pan"),
                Some("CmdOrCtrl+R"),
                Some("H"),
            )?;
            let cam_zoom = check_item(
                handle,
                &mut checks,
                "cam-zoom",
                lbl!("cam-zoom"),
                Some("CmdOrCtrl+\\"),
                Some("Z"),
            )?;
            // Position Camera / Walk / Look Around (docs/design/camera.md §4):
            // the first REAL camera tools (Orbit/Pan/Zoom above are just
            // OrbitControls mouse-button remaps). Sticky like Orbit/Pan/Zoom
            // (`check_item`, not a one-shot `MenuItemBuilder` — they stay
            // active until Escape/another tool switch, unlike Zoom Window
            // below), and — like Zoom Window — no default bare-letter
            // shortcut in v1 (SketchUp ships none for these either).
            let cam_position_camera = check_item(
                handle,
                &mut checks,
                "cam-position-camera",
                lbl!("cam-position-camera"),
                None,
                None,
            )?;
            let cam_walk = check_item(
                handle,
                &mut checks,
                "cam-walk",
                lbl!("cam-walk"),
                None,
                None,
            )?;
            let cam_look_around = check_item(
                handle,
                &mut checks,
                "cam-look-around",
                lbl!("cam-look-around"),
                None,
                None,
            )?;
            // Fly (docs/design/fly-navigation.md): holding the right mouse
            // button flies under any tool with no menu involved; this entry
            // LATCHES the same flight on for trackpads (§10) — a CHECK item
            // (on/off, synced from the webview), not a tool. No accelerator:
            // its keys (W A S D Q E) are live only while flying.
            let cam_fly = check_item(handle, &mut checks, "cam-fly", lbl!("cam-fly"), None, None)?;
            // Zoom Window (docs/design/camera.md §3): one-shot rectangle-drag
            // reframe, springs back to Select — no default shortcut in v1
            // (SketchUp ships none for it either), same as the tool registry.
            // A PLAIN item, not `check_item` — unlike Orbit/Pan/Zoom this
            // mode is never "sticky": it always springs back to Select right
            // after the drag, so a persistent checkmark would be misleading
            // (matches the web `MenuBar`'s plain `MenuItem` for the same
            // entry).
            let cam_zoom_window = gated_item(
                handle,
                &mut gated,
                "cam-zoom-window",
                lbl!("cam-zoom-window"),
                None,
                None,
            )?;
            let cam_zoom_extents = gated_item(
                handle,
                &mut gated,
                "cam-zoom-extents",
                lbl!("cam-zoom-extents"),
                None,
                None,
            )?;
            // No standalone fov-entry menu item (camera-playtest2.md §2 —
            // Kurt's playtest call): the lens is reachable only through
            // Zoom (typed-degree/mm entry, or Shift-drag/wheel — design
            // §2-3), never a separate menu entry.
            // Parallel Projection (design §1): perspective <-> parallel
            // toggle, visually stable at the orbit target.
            let cam_parallel_projection = check_item(
                handle,
                &mut checks,
                "cam-parallel-projection",
                lbl!("cam-parallel-projection"),
                None,
                None,
            )?;

            // Standard Views — axis-aligned + isometric framings.
            let view_top = gated_item(
                handle,
                &mut gated,
                "cam-view-top",
                lbl!("cam-view-top"),
                None,
                None,
            )?;
            let view_bottom = gated_item(
                handle,
                &mut gated,
                "cam-view-bottom",
                lbl!("cam-view-bottom"),
                None,
                None,
            )?;
            let view_front = gated_item(
                handle,
                &mut gated,
                "cam-view-front",
                lbl!("cam-view-front"),
                None,
                None,
            )?;
            let view_back = gated_item(
                handle,
                &mut gated,
                "cam-view-back",
                lbl!("cam-view-back"),
                None,
                None,
            )?;
            let view_left = gated_item(
                handle,
                &mut gated,
                "cam-view-left",
                lbl!("cam-view-left"),
                None,
                None,
            )?;
            let view_right = gated_item(
                handle,
                &mut gated,
                "cam-view-right",
                lbl!("cam-view-right"),
                None,
                None,
            )?;
            let view_iso = gated_item(
                handle,
                &mut gated,
                "cam-view-iso",
                lbl!("cam-view-iso"),
                None,
                None,
            )?;
            let view_home = gated_item(
                handle,
                &mut gated,
                "cam-view-home",
                lbl!("cam-view-home"),
                None,
                None,
            )?;
            let standard_views = SubmenuBuilder::with_id(
                handle,
                "submenu:standard-views",
                lbl!("submenu:standard-views"),
            )
            .item(&view_top)
            .item(&view_bottom)
            .item(&view_front)
            .item(&view_back)
            .item(&view_left)
            .item(&view_right)
            .separator()
            .item(&view_iso)
            .item(&view_home)
            .build()?;

            let camera_menu =
                SubmenuBuilder::with_id(handle, "submenu:camera", lbl!("submenu:camera"))
                    .item(&cam_orbit)
                    .item(&cam_pan)
                    .item(&cam_zoom)
                    .separator()
                    .item(&cam_position_camera)
                    .item(&cam_walk)
                    .item(&cam_look_around)
                    .item(&cam_fly)
                    .separator()
                    .item(&cam_zoom_window)
                    .item(&cam_zoom_extents)
                    .separator()
                    .item(&cam_parallel_projection)
                    .separator()
                    .item(&standard_views)
                    .build()?;

            // ----------------------------------------------------------------
            // Window menu
            // ----------------------------------------------------------------
            // Window holds actual windows (HIG): Minimize/Zoom, the Library
            // (a real second window on desktop, unlike the View-menu panes),
            // and the dynamic open-windows tail appended by
            // rebuild_window_menu_tail. The pane toggles that used to sit
            // here live in View now.
            //
            // Bare Shift+L (the in-app bare-letter shortcut) can't be a safe
            // native accelerator — it would fire while typing in any native
            // text field — so the menu advertises the same modifier chord
            // the pane toggles use instead.
            let win_library = check_item(
                handle,
                &mut checks,
                "win-library",
                lbl!("win-library"),
                Some("Shift+CmdOrCtrl+L"),
                Some("Shift+CmdOrCtrl+L"),
            )?;
            // Preview: opens the Library window on its Plugins side. A
            // production build prunes it (preview_menu.rs).
            let win_plugins = gated_item(
                handle,
                &mut gated,
                "win-plugins",
                lbl!("win-plugins"),
                None,
                None,
            )?;
            // Not clickable until the document window's first menu push: the
            // command would be dropped.
            win_plugins.set_enabled(false)?;
            // Preview: stands for the plugins a menu push left out. Built
            // here, with a handle like every item, and placed after Plugins
            // by plugins/plugin_menus.rs only while a push needs it.
            gated_item(
                handle,
                &mut gated,
                "win-more-plugin-commands",
                lbl!("win-more-plugin-commands"),
                None,
                None,
            )?
            .set_enabled(false)?;
            let window_menu =
                SubmenuBuilder::with_id(handle, "submenu:window", lbl!("submenu:window"))
                    .item(&predef_minimize)
                    .item(&predef_maximize)
                    .separator()
                    .item(&win_library)
                    .item(&win_plugins)
                    .build()?;

            // ----------------------------------------------------------------
            // Help menu
            // ----------------------------------------------------------------
            // Debug Log lives here rather than among the document panes above
            // — it isn't a common pane, it's a diagnostic tool.
            let win_debug_log = check_item(
                handle,
                &mut checks,
                "win-debug-log",
                lbl!("win-debug-log"),
                None,
                None,
            )?;
            let help_report_bug = gated_item(
                handle,
                &mut gated,
                "help-report-bug",
                lbl!("help-report-bug"),
                None,
                None,
            )?;
            // Opens the online user guide in the default browser — dispatched
            // to the frontend ("open-guide"), which routes through the opener
            // plugin (the WelcomeScreen's guide-link pattern).
            let help_guide = gated_item(
                handle,
                &mut gated,
                "help-guide",
                lbl!("help-guide"),
                None,
                None,
            )?;
            // Follow a bug report: opens the Sent Reports list. Relabeled
            // "Sent Reports (n new)…" from follow.rs when replies are unread.
            let help_sent_reports = gated_item(
                handle,
                &mut gated,
                follow::MENU_ID,
                &follow::menu_text_with(
                    lbl!("help-sent-reports"),
                    lbl!("help-sent-reports-new"),
                    0,
                ),
                None,
                None,
            )?;

            let help_menu = SubmenuBuilder::with_id(handle, "submenu:help", lbl!("submenu:help"))
                .item(&help_guide)
                .separator()
                .item(&help_report_bug)
                .item(&help_sent_reports)
                .item(&win_debug_log)
                .build()?;
            // ----------------------------------------------------------------
            // Assemble and set the menu bar
            // ----------------------------------------------------------------
            let menu = MenuBuilder::new(handle)
                .item(&app_menu)
                .item(&file_menu)
                .item(&edit_menu)
                .item(&object_menu)
                .item(&view_menu)
                .item(&camera_menu)
                .item(&draw_menu)
                .item(&tools_menu)
                .item(&window_menu)
                .item(&help_menu)
                .build()?;
            // A production build holds no Preview feature's item
            // (preview_menu.rs); a preview build keeps them all.
            preview_menu::wall_off(&menu)?;

            // Attach the menu. macOS shows a single global menu bar owned by the
            // app, so the app-level menu is correct there.
            #[cfg(target_os = "macos")]
            app.set_menu(menu)?;
            // Registering as THE help menu makes macOS add its standard
            // search field (which searches menu items and help) at the top.
            // MUST run after set_menu: muda resolves the NSMenu through the
            // app's attached main menu, so an earlier call silently no-ops.
            #[cfg(target_os = "macos")]
            help_menu.set_as_help_menu_for_nsapp()?;
            // Windows and Linux both drive the menus from the in-app HTML
            // MenuBar (the native menu is built for parity but not attached):
            // Linux settled on this after the experiments — the native GTK
            // menubar can only stack ABOVE the custom title bar and can't match
            // Hew's theme beyond a dark/light flip.
            //
            // Window chrome, however, splits by platform. Linux/WebKitGTK can't
            // repaint the server-side titlebar after `setTitle` (Wayland's
            // stale-title bug), so it goes borderless and draws its own
            // TitleBar. Windows keeps NATIVE decorations: WebView2 repaints the
            // native caption fine, the OS title bar reflects `setTitle`, and the
            // native caption buttons behave exactly as users expect — no reason
            // to reimplement min/maximize/close in-app there.
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            {
                let _ = menu; // built for parity; not attached on Windows/Linux.
                #[cfg(target_os = "linux")]
                if let Some(main_window) = app.webview_windows().values().next() {
                    let _ = main_window.set_decorations(false);
                }
            }

            // ----------------------------------------------------------------
            // Managed state: approved paths — seeded from the persisted
            // recents (each entry was user-picked in a past session) and the
            // argv open; every other approval flows through a dialog pick,
            // file association, or drag-drop at the moment it happens.
            // ----------------------------------------------------------------
            app.manage(Mutex::new(ApprovedPaths::default()));
            // System font enumeration state for the 3D Text picker — see
            // fonts.rs's top-of-file doc comment for the token registry's
            // security role.
            app.manage(fonts::SystemFontState::default());
            // The paths picked for plugins to write (preview builds only).
            app.manage(Mutex::new(plugins::plugin_files::SavePicks::default()));
            // The plugin install commands' picks, waiting installs and store
            // folder (preview builds only, like the commands themselves).
            app.manage(plugins::plugins::PluginState::resolve(
                handle
                    .config()
                    .app
                    .security
                    .csp
                    .as_ref()
                    .map(ToString::to_string)
                    .as_deref(),
                env!("HEW_PLUGIN_BOOT_HASH"),
                handle.path().app_config_dir().ok().as_deref(),
            ));
            // Each window's plugin items for the native menu bar.
            app.manage(Mutex::new(plugins::plugin_menus::PluginMenus::default()));
            // The plugin list: its address and what this launch has done.
            app.manage(plugins::plugin_index::PluginIndex::for_app());
            // The developer-folder watcher, once the state is there.
            plugins::plugins::start_watching(handle);
            // The writer of each plugin's activity log, once a second at most.
            plugins::plugin_data::start_activity_writer(handle);
            // "Open on Phone" server setting + HTTP client — loaded once from
            // server.json; only `set_server_setting` ever changes it.
            app.manage(relay_client::RelayState::new(relay_client::load_setting(
                handle,
            )));
            // Recents are read+write approved so opening one and saving back
            // works with no dialog, exactly as before — but ONLY when the
            // entry still resolves to a real .hew file. Combined with
            // push_recent's own gate, this keeps the auto-approval from ever
            // covering a non-document path (a launch agent, a shell rc file),
            // even if recents.json was hand-edited on disk (audit sec-desktop).
            for path in &recents {
                if is_recentable_document_file(path) {
                    approve_file(handle, Path::new(path), true);
                }
            }
            // ----------------------------------------------------------------
            // Managed state: recents + submenu handle
            // ----------------------------------------------------------------
            app.manage(Mutex::new(RecentState {
                paths: recents,
                submenu: open_recent_submenu,
            }));

            // ----------------------------------------------------------------
            // Managed state: stateful menu handles, document-window counter,
            // multi-window routing/recovery bookkeeping, window-state cache
            // ----------------------------------------------------------------
            app.manage(Mutex::new(MenuHandles {
                checks,
                items: gated,
                predefined,
            }));
            app.manage(Mutex::new(labels));
            app.manage(ClipboardState(Mutex::new(None)));
            app.manage(fly_cursor::FlyCursorState::default());
            // Seeded past any main-N recovery slot a crashed session left, so
            // this session's fresh window labels never alias an unclaimed
            // snapshot slot (see main_slot_suffix).
            let config_dir = handle.path().app_config_dir().ok();
            app.manage(Mutex::new(WindowCounter(seed_window_counter(
                config_dir.as_deref(),
            ))));
            app.manage(Mutex::new(ReadyWindows(HashSet::new())));
            app.manage(Mutex::new(DocumentPaths(HashMap::new())));
            app.manage(Mutex::new(ActiveWindow(None)));
            app.manage(Mutex::new(PendingRecovery(HashMap::new())));
            app.manage(Mutex::new(PendingWindowOpen(HashMap::new())));
            app.manage(Mutex::new(WindowOpeners(HashMap::new())));
            app.manage(Mutex::new(OwnedSlots::default()));
            app.manage(Mutex::new(WindowStateCache {
                last_normal: None,
                last_write: None,
            }));
            // Handle to the Window submenu's dynamic tail (see
            // `rebuild_window_menu_tail`) — built on every platform since
            // `window_menu` itself is (menu parity), even though only macOS
            // actually attaches and rebuilds it.
            // `WindowMenuState` is the LAST state `setup` manages, so its
            // presence is `deliver_open`'s "setup is done" signal. The
            // pending-open lock is held across seeding, approving, and
            // managing it: a Windows/Linux second-instance open (another
            // thread) either buffers first — and is approved here — or
            // waits and then sees a fully set-up app.
            {
                let pending_state = app.state::<Mutex<PendingOpen>>();
                let mut pending = pending_state.lock().unwrap_or_else(|e| e.into_inner());
                // The argv path (Windows/Linux) seeds the buffer; a macOS
                // cold-start open event may already be sitting in it. Either
                // way the path came from the OS on the user's behalf, so
                // approve it like any other file-association open.
                seed_pending_open(&mut pending, argv_path.clone());
                for path in &pending.0 {
                    approve_file(handle, Path::new(path), true);
                }
                app.manage(Mutex::new(WindowMenuState {
                    submenu: window_menu,
                    dynamic_count: 0,
                }));
            }
            // Seed the Window-menu tail / broadcast with this launch's first
            // window before anything triggers the usual create/focus refresh.
            refresh_window_list(handle);

            // ----------------------------------------------------------------
            // Main window geometry: restore the persisted size/position, or
            // default to ~2/3 of the screen on first run.
            // ----------------------------------------------------------------
            if let Some(main_window) = app.get_webview_window("main") {
                apply_initial_window_state(handle, &main_window);
                let _ = main_window.show();
            }

            // Serialize update checks (launch + manual) behind one flag, then
            // kick off the silent launch check (updater-enabled builds only):
            // quiet unless an update is actually available, at which point the
            // user is prompted to download and restart.
            #[cfg(hew_updater)]
            {
                app.manage(updater::UpdateGuard::default());
                app.manage(updater::Pending::default());
                app.manage(updater::RestartPass::default());
                #[cfg(debug_assertions)]
                updater::spawn_fixture_from_env(handle);
                let handle = handle.clone();
                tauri::async_runtime::spawn(async move { updater::run_check(handle, false).await });
            }

            // Follow a bug report (docs/design/follow-a-report.md §6.3): once
            // per process, 15 s from now, poll followed reports that are due.
            follow::spawn_launch_check(handle.clone());

            // `--live` (docs/agents/HEW_API.md §11.2): sweep stale discovery files
            // from a previous unclean exit, then bind this launch's own
            // socket and publish its discovery file. Best-effort — see
            // live::start's doc comment for why a failure here never blocks
            // the app from starting normally.
            live::start(handle);

            // A 3D mouse, if there is one: its events go to the webview.
            #[cfg(not(target_os = "macos"))]
            spacemouse::spawn(handle.clone());

            Ok(())
        })
        // A reload (F5 or Ctrl+R on Windows) closes no window, so the
        // installs its sheets held are released here.
        .on_page_load(|webview, payload| {
            if payload.event() == tauri::webview::PageLoadEvent::Started {
                if let Some(state) = webview.try_state::<plugins::plugins::PluginState>() {
                    plugins::plugins::page_started(&state, webview.label());
                }
            }
        })
        // Per-window bookkeeping: focus tracking for menu/open routing,
        // drag-drop path approval, readiness cleanup, and main-window
        // geometry persistence (extra "main-N" document windows are
        // transient and don't overwrite the primary window's saved state).
        .on_window_event(|window, event| {
            let app = window.app_handle();
            // The person closing the update window on the open offer means
            // "Remind Me Later" (updater::remind_on_close).
            #[cfg(hew_updater)]
            if window.label() == "update" {
                if let tauri::WindowEvent::Destroyed = event {
                    updater::on_window_closed(app);
                }
                return;
            }
            match event {
                tauri::WindowEvent::Focused(true) if is_document_window_label(window.label()) => {
                    if let Ok(mut active) = app.state::<Mutex<ActiveWindow>>().lock() {
                        active.0 = Some(window.label().to_string());
                    }
                    // The shared menu bar shows this window's plugin items.
                    plugins::plugin_menus::window_focused(app, window.label());
                    refresh_window_list(app);
                }
                // An auxiliary window's text fields get Cmd+X only from Edit >
                // Cut, which a document window may have greyed for a plugin
                // window's control and then closed without another push.
                // `try_lock`: this thread must never wait for the handles.
                #[cfg(target_os = "macos")]
                tauri::WindowEvent::Focused(true) => {
                    if let Some(state) = app.try_state::<Mutex<MenuHandles>>() {
                        if let Ok(handles) = state.try_lock() {
                            if let Some(cut) = handles.items.get("edit-cut") {
                                let _ = cut.set_enabled(true);
                            }
                        }
                    }
                }
                // A flight's hidden, frozen cursor must not outlive the
                // window's focus (src/fly_cursor.rs).
                tauri::WindowEvent::Focused(false) => {
                    fly_cursor::unlock_if_locked(app, window);
                }
                // Dropped files are a user gesture — approve them like a
                // dialog pick (write too: a dropped .hew is opened, and Save
                // then writes back to it).
                tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) => {
                    for path in paths {
                        approve_file(app, path, true);
                    }
                }
                tauri::WindowEvent::Destroyed => {
                    fly_cursor::unlock_if_locked(app, window);
                    // A closed window no longer has any Library item open.
                    app.state::<LibraryEditRegistry>()
                        .drop_window(window.label());
                    // The window's plugin host is gone with it.
                    plugins::plugins::window_gone(app, window.label());
                    if let Ok(mut ready) = app.state::<Mutex<ReadyWindows>>().lock() {
                        ready.0.remove(window.label());
                    }
                    // Whatever snapshot it left behind is crash work now.
                    if let Ok(mut owned) = app.state::<Mutex<OwnedSlots>>().lock() {
                        owned.release(window.label());
                    }
                    if let Ok(mut paths) = app.state::<Mutex<DocumentPaths>>().lock() {
                        paths.0.remove(window.label());
                    }
                    if let Ok(mut active) = app.state::<Mutex<ActiveWindow>>().lock() {
                        if active.0.as_deref() == Some(window.label()) {
                            active.0 = None;
                        }
                    }
                    // Its plugin items leave the menu bar; with no document
                    // window left, every plugin item does.
                    plugins::plugin_menus::window_gone(app, window.label());
                    // The Library window may be holding the destroyed
                    // document's placements — ask the surviving active
                    // window to re-push (the gate in
                    // `library_push_placements` picks the right one).
                    if is_document_window_label(window.label()) {
                        let _ = app.emit("library-placements-request", ());
                        // An auxiliary browser must not outlive the last
                        // document window (playtest round 2: quitting the
                        // documents left a live Library window keeping the
                        // app running) — its whole purpose is acting on a
                        // document.
                        let docs_remaining = app
                            .webview_windows()
                            .values()
                            .any(|w| is_document_window_label(w.label()));
                        if !docs_remaining {
                            if let Some(lib) = app.get_webview_window("library") {
                                let _ = lib.close();
                            }
                            // Settings is declared equally auxiliary by
                            // is_document_window_label — same rule.
                            if let Some(settings) = app.get_webview_window("settings") {
                                let _ = settings.close();
                            }
                            // About goes with the last document too (M32).
                            if let Some(about) = app.get_webview_window("about") {
                                let _ = about.close();
                            }
                            // And the update window, except while a restart
                            // is closing the documents: it shows that
                            // restart's progress and its outcome. The
                            // person did not close it, so this is not
                            // "Remind Me Later".
                            #[cfg(hew_updater)]
                            if !updater::restart_pass_active(app) {
                                updater::close_window_quietly(app);
                            }
                        }
                    }
                    // A recovery window that dies before claiming leaves its
                    // assignment unconsumed; drop it (the slot files stay on
                    // disk and are re-offered next launch).
                    if let Ok(mut pending) = app.state::<Mutex<PendingRecovery>>().lock() {
                        pending.0.remove(window.label());
                    }
                    // Likewise for a window closed before claiming its
                    // open_in_new_window path — nothing left to deliver it to.
                    if let Ok(mut pending) = app.state::<Mutex<PendingWindowOpen>>().lock() {
                        pending.0.remove(window.label());
                    }
                    if let Ok(mut openers) = app.state::<Mutex<WindowOpeners>>().lock() {
                        openers.0.remove(window.label());
                    }
                    refresh_window_list(app);
                    // Last, once the shell no longer counts the window: a
                    // running update restart moves on to the next one.
                    #[cfg(hew_updater)]
                    if is_document_window_label(window.label()) {
                        updater::on_document_destroyed(app, window.label());
                    }
                }
                _ => {}
            }
            if window.label() != "main" {
                return;
            }
            match event {
                tauri::WindowEvent::Resized(_) | tauri::WindowEvent::Moved(_) => {
                    save_window_state(app, window, false);
                }
                // Forced (unthrottled): the final geometry of a close must
                // never be dropped by the Moved/Resized throttle.
                tauri::WindowEvent::CloseRequested { .. } => {
                    save_window_state(app, window, true);
                }
                _ => {}
            }
        })
        // Map menu-item ids to action strings and emit them to exactly one
        // document window (focused, else last-focused — see emit_to_active;
        // a broadcast would run Undo/Delete/Open in every open document).
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            // Library context-menu picks route back to the library window
            // (the only place that pops `libmenu:` menus).
            if let Some(action) = id.strip_prefix("libmenu:") {
                let _ = app.emit_to("library", "library-menu", action);
                return;
            }
            // A plugin's item (added at run time) goes, id unchanged, to the
            // last-focused document window whatever has focus; the app checks
            // it against that window's plugins.
            if preview_menu::is_plugin_menu_id(id) {
                emit_to_active(app, "menu-action", id);
                return;
            }
            // macOS's menu bar is APP-wide: its accelerators fire whichever
            // window is key. With an AUXILIARY window focused (Library,
            // Settings), document-directed actions must not reach the
            // hidden document window — Cmd+W there would close a window
            // the user isn't looking at (adversarial review). The
            // Mac-correct split: Close closes the FOCUSED auxiliary
            // window; window-management/new-window actions pass through;
            // every document-mutating action is dropped.
            if let Some(focused) = app
                .webview_windows()
                .into_values()
                .find(|w| w.is_focused().unwrap_or(false))
            {
                if !is_document_window_label(focused.label()) {
                    match aux_menu_route(id) {
                        // Anything else would mutate or reframe a document
                        // the user cannot see — drop it.
                        AuxRoute::Drop => return,
                        AuxRoute::AsToday => match id {
                            "file-close" => {
                                let _ = focused.close();
                                return;
                            }
                            // The text-editing items belong to whichever text
                            // field is focused — an auxiliary window's own
                            // (Settings' server address, Library's search). A
                            // WebKit field on macOS gets Cmd+C/X/V/A only
                            // through these items, so they go to the FOCUSED
                            // window, which applies them to its field (see
                            // useTextFieldMenuActions.ts); the document window
                            // never sees them.
                            "edit-cut" | "edit-copy" | "edit-paste" | "edit-select-all" => {
                                let _ = app.emit_to(focused.label(), "menu-action", id);
                                return;
                            }
                            // Window management, new-window creation and the
                            // shell's own items behave sensibly from anywhere.
                            _ => {}
                        },
                        // Help items act on the Hew window; `focus` brings it
                        // forward first. The item then goes on to the document
                        // below, as it does from a document window.
                        AuxRoute::Document { focus } => {
                            if focus {
                                if let Some(doc) = active_document_window(app) {
                                    let _ = doc.unminimize();
                                    let _ = doc.set_focus();
                                }
                            }
                        }
                    }
                }
            }
            if let Some(path) = id.strip_prefix("recent:") {
                emit_to_active(app, "menu-open-path", path);
                return;
            }
            if id == "recent-clear" {
                let _ = clear_recent(app.clone());
                return;
            }
            // Hew ▸ About Hew. Shell-handled, so it works with any window
            // focused (M28).
            if id == "app-about" {
                let _ = open_about_window(app);
                return;
            }
            if let Some(label) = id.strip_prefix("win-focus:") {
                let _ = focus_window_by_label(app, label);
                return;
            }
            // The macOS "Check for Updates…" item runs the whole flow shell-side
            // rather than emitting to the webview (Windows/Linux reach the same
            // `check_for_updates` command from the in-app menu bar).
            #[cfg(hew_updater)]
            if id == "app-check-updates" {
                let app = app.clone();
                tauri::async_runtime::spawn(async move { updater::run_check(app, true).await });
                return;
            }
            // A Preview feature's id cannot arrive from a production menu,
            // which holds none; one that does anyway is dropped.
            if preview_menu::blocks_event(id) {
                return;
            }
            let Some(action) = menu_action_for(id) else {
                return;
            };
            emit_to_active(app, "menu-action", action);
        })
        .build(tauri::generate_context!())
        .expect("error while building Hew desktop")
        .run(|app, event| {
            // An update restart closes the document windows one by one; the
            // last one closing must not end the app before the restart or
            // the installer runs (updater.rs, "Restart"). Only the
            // last-window exit (`code: None`) is held: the restart itself
            // (RESTART_EXIT_CODE) cannot be prevented, and a fixture's
            // `exit(0)` carries a code, so both reach the arm below.
            #[cfg(hew_updater)]
            if let tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } = &event
            {
                if updater::restart_pass_active(app) {
                    api.prevent_exit();
                    return;
                }
            }
            // A quit that never routes through CloseRequested must still
            // capture the final main-window geometry. macOS Cmd+Q uses the
            // predefined Quit item's `terminate:` selector, which surfaces
            // only as RunEvent::Exit (never ExitRequested) with the windows
            // still alive — hook both.
            if matches!(
                &event,
                tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit
            ) {
                if let Some(main_window) = app.get_webview_window("main") {
                    save_window_state(app, &main_window.as_ref().window_ref(), true);
                }
                // Quitting with the update offer open is not "Remind Me
                // Later": the next launch shows it again.
                #[cfg(hew_updater)]
                updater::mark_quiet_close(app);
                // "removes it on exit" (docs/agents/HEW_API.md §11.2) — a crash
                // (no RunEvent at all) is instead cleaned up by the NEXT
                // launch's live::start sweeping stale discovery files.
                live::cleanup();
                // The developer-folder watcher's thread is stopped and
                // joined, so nothing is left polling.
                plugins::plugins::stop_watching(app);
                // What the plugin activity writer still holds is written.
                plugins::plugin_data::stop_activity_writer(app);
            }
            // macOS: intercept "open document" Apple events (warm + cold
            // start). deliver_open emits to the active document window once
            // some webview is ready, and buffers only before that — so a
            // warm open can never strand a stale path in the buffer for a
            // later File ▸ New window to swallow, and an open while the app
            // is inactive lands in one window instead of broadcasting.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Opened { urls } = &event {
                // This arm runs INSIDE tao's `application:openURLs:` objc
                // callback — an `extern "C"` frame a Rust panic cannot
                // unwind through, so any panic here aborts the whole app
                // (observed in the wild as a SIGABRT double-clicking a
                // `.hew` at cold launch). Opening a file must never be
                // able to take the app down: contain and log instead.
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    for url in urls {
                        if url.scheme() != "file" {
                            continue;
                        }
                        // Convert file:// URL to filesystem path (percent-decode).
                        let Ok(path) = url.to_file_path() else {
                            continue;
                        };
                        let path_str = path.to_string_lossy().to_string();
                        if is_package_name(&path_str) {
                            plugins::package_notice::announce(app);
                            continue;
                        }
                        if !is_document_name(&path_str) {
                            continue;
                        }
                        deliver_open(app, &path_str);
                    }
                }));
                if result.is_err() {
                    eprintln!("open-urls delivery panicked; the open was dropped");
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second launch that arrives before `setup` has managed
    /// `ActiveWindow`/`WindowMenuState` must not panic, and its .hew
    /// argument must be buffered in `PendingOpen`.
    #[test]
    fn second_launch_before_setup_buffers_open_and_does_not_panic() {
        let app = tauri::test::mock_builder()
            .manage(Mutex::new(PendingOpen(Vec::new())))
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("mock app");
        let handle = app.handle().clone();
        let args = vec!["hew".to_string(), "/tmp/second-launch.hew".to_string()];
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            handle_second_launch(&handle, &args, Path::new("/tmp"), |_| {});
        }));
        let pending = handle
            .state::<Mutex<PendingOpen>>()
            .lock()
            .unwrap()
            .0
            .first()
            .cloned();
        assert_eq!(
            pending.as_deref(),
            Some("/tmp/second-launch.hew"),
            "the .hew argument must be buffered in PendingOpen"
        );
        if let Err(e) = result {
            std::panic::resume_unwind(e);
        }
    }

    /// A cold start names its files the same way on every desktop. macOS
    /// reads its argv too: a `.hewplugin` (or `.hew`) given on the command
    /// line is queued for opening and announced like on Linux and Windows.
    #[test]
    fn cold_start_argv_means_the_same_on_every_desktop() {
        let docs = sv(&["hew", "/tmp/a.hew", "/tmp/b.skp"]);
        for os in ["linux", "windows", "macos"] {
            assert_eq!(
                cold_start_args(os, &docs),
                ColdStartArgs {
                    documents: sv(&["/tmp/a.hew", "/tmp/b.skp"]),
                    package: false,
                },
                "{os}: document paths on the command line"
            );
        }
        let pkg = sv(&["hew", "/tmp/p.hewplugin"]);
        for os in ["linux", "windows", "macos"] {
            let got = cold_start_args(os, &pkg);
            assert!(
                got.package,
                "{os}: a package on the command line is announced"
            );
            assert!(
                got.documents.is_empty(),
                "{os}: a package is not a document"
            );
        }
    }

    #[test]
    fn a_package_is_named_by_its_extension() {
        for name in ["a.hewplugin", "/x y/A.HewPlugin", "C:\\x\\a.hewplugin"] {
            assert!(is_package_name(name), "{name}");
        }
        for name in [".hewplugin", "/x/.hewplugin", "a.hewplugin.txt", "a.hew"] {
            assert!(!is_package_name(name), "{name}");
        }
    }

    /// On macOS a flag and the `-psn_...` argument that LaunchServices may
    /// add to argv are never queued, opened or announced.
    #[test]
    fn macos_flags_and_psn_arguments_are_ignored() {
        let args = sv(&[
            "Hew",
            "-psn_0_48662",
            "--dev",
            "--open=/tmp/x.hewplugin",
            "--open=/tmp/a.hew",
        ]);
        assert_eq!(
            cold_start_args("macos", &args),
            ColdStartArgs::default(),
            "no flag or -psn_ argument is a path"
        );
    }

    /// On macOS each path is queued once: a path named twice on the command
    /// line is listed once, and a path an Apple event already queued is not
    /// queued again when argv is seeded into the buffer.
    #[test]
    fn macos_cold_start_queues_each_path_once() {
        let args = sv(&[
            "Hew",
            "/tmp/a.hew",
            "/tmp/a.hew",
            "/tmp/p.hewplugin",
            "/tmp/p.hewplugin",
        ]);
        let got = cold_start_args("macos", &args);
        assert_eq!(got.documents, sv(&["/tmp/a.hew"]), "listed once");
        assert!(got.package, "named twice, announced once");
        let mut pending = PendingOpen(sv(&["/tmp/a.hew"]));
        seed_pending_open(&mut pending, got.documents);
        assert_eq!(pending.0, sv(&["/tmp/a.hew"]), "no second copy from argv");
    }

    fn pending_after_launches(launches: &[(Vec<String>, &str)]) -> Vec<String> {
        let app = tauri::test::mock_builder()
            .manage(Mutex::new(PendingOpen(Vec::new())))
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("mock app");
        let handle = app.handle().clone();
        for (args, cwd) in launches {
            handle_second_launch(&handle, args, Path::new(cwd), |_| {});
        }
        let v = handle
            .state::<Mutex<PendingOpen>>()
            .lock()
            .unwrap()
            .0
            .clone();
        v
    }

    fn sv(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    /// Two second launches before setup must both be buffered, in order.
    #[test]
    fn two_second_launches_before_setup_buffer_both_in_order() {
        let got = pending_after_launches(&[
            (sv(&["hew", "/tmp/b.hew"]), "/tmp"),
            (sv(&["hew", "/tmp/c.hew"]), "/tmp"),
        ]);
        assert_eq!(got, sv(&["/tmp/b.hew", "/tmp/c.hew"]));
    }

    /// The cold-start argv file goes first, ahead of anything buffered early.
    #[test]
    fn seed_pending_open_puts_argv_first_and_dedups() {
        let mut p = PendingOpen(sv(&["/tmp/b.hew"]));
        seed_pending_open(&mut p, vec!["/tmp/a.hew".into()]);
        assert_eq!(p.0, sv(&["/tmp/a.hew", "/tmp/b.hew"]));

        let mut p = PendingOpen(sv(&["/tmp/b.hew", "/tmp/a.hew"]));
        seed_pending_open(&mut p, vec!["/tmp/a.hew".into()]);
        assert_eq!(p.0, sv(&["/tmp/b.hew", "/tmp/a.hew"]), "no duplicate");

        let mut p = PendingOpen(sv(&["/tmp/b.hew"]));
        seed_pending_open(&mut p, Vec::new());
        assert_eq!(p.0, sv(&["/tmp/b.hew"]));

        let mut p = PendingOpen(Vec::new());
        seed_pending_open(&mut p, vec!["/tmp/a.hew".into()]);
        assert_eq!(p.0, sv(&["/tmp/a.hew"]));
    }

    /// Every document argument of one second launch is routed, in order.
    #[test]
    fn launch_document_paths_returns_all_documents_in_order() {
        let cwd = std::env::temp_dir().join("launch-cwd");
        let abs = std::env::temp_dir().join("abs").join("a.hew");
        let abs_s = abs.to_string_lossy().into_owned();
        let args = sv(&["hew", &abs_s, "--flag", "b.skp", "c.txt", "D.HEW"]);
        let want = vec![
            abs_s.clone(),
            cwd.join("b.skp").to_string_lossy().into_owned(),
            cwd.join("D.HEW").to_string_lossy().into_owned(),
        ];
        assert_eq!(launch_document_paths(&args, &cwd), want);
        // argv[0] is skipped even when it looks like a document.
        assert_eq!(
            launch_document_paths(&sv(&["x.hew", "y.hew"]), &cwd),
            vec![cwd.join("y.hew").to_string_lossy().into_owned()]
        );
        assert!(launch_document_paths(&sv(&["hew", "--f", "c.txt"]), &cwd).is_empty());
    }

    /// One second launch carrying three documents buffers all three.
    #[test]
    fn one_second_launch_with_three_documents_buffers_all_in_order() {
        let d = std::env::temp_dir();
        let p = |n: &str| d.join(n).to_string_lossy().into_owned();
        let args = vec!["hew".to_string(), p("a.hew"), p("b.skp"), p("c.hew")];
        let got = pending_after_launches(&[(args, &d.to_string_lossy())]);
        assert_eq!(got, vec![p("a.hew"), p("b.skp"), p("c.hew")]);
    }

    /// Overlapping paths across launches are de-duplicated, first wins.
    #[test]
    fn overlapping_second_launches_dedup_paths() {
        let d = std::env::temp_dir();
        let p = |n: &str| d.join(n).to_string_lossy().into_owned();
        let l1 = vec!["hew".to_string(), p("a.hew"), p("b.hew")];
        let l2 = vec!["hew".to_string(), p("b.hew"), p("c.hew"), p("a.hew")];
        let cwd = d.to_string_lossy().into_owned();
        let got = pending_after_launches(&[(l1, &cwd), (l2, &cwd)]);
        assert_eq!(got, vec![p("a.hew"), p("b.hew"), p("c.hew")]);
    }

    /// Several cold-start paths go first, in order; existing entries keep
    /// their relative order; duplicates are not re-added.
    #[test]
    fn seed_pending_open_seeds_several_paths_first() {
        let mut p = PendingOpen(sv(&["C"]));
        seed_pending_open(&mut p, sv(&["A", "B"]));
        assert_eq!(p.0, sv(&["A", "B", "C"]));

        let mut p = PendingOpen(sv(&["B", "C"]));
        seed_pending_open(&mut p, sv(&["B"]));
        assert_eq!(p.0, sv(&["B", "C"]));

        let mut p = PendingOpen(sv(&["B", "C"]));
        seed_pending_open(&mut p, Vec::new());
        assert_eq!(p.0, sv(&["B", "C"]));
    }

    /// Pre-setup, three documents all go to the queue in order and the
    /// one-window-per-file opener is never called.
    #[test]
    fn second_launch_before_setup_queues_all_and_skips_open_rest() {
        let app = tauri::test::mock_builder()
            .manage(Mutex::new(PendingOpen(Vec::new())))
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("mock app");
        let handle = app.handle().clone();
        let calls = std::cell::RefCell::new(Vec::<Vec<String>>::new());
        handle_second_launch(
            &handle,
            &sv(&["hew", "/tmp/a.hew", "/tmp/b.hew", "/tmp/c.hew"]),
            Path::new("/tmp"),
            |rest| calls.borrow_mut().push(rest),
        );
        let queue = handle
            .state::<Mutex<PendingOpen>>()
            .lock()
            .unwrap()
            .0
            .clone();
        assert_eq!(queue, sv(&["/tmp/a.hew", "/tmp/b.hew", "/tmp/c.hew"]));
        assert!(
            calls.borrow().is_empty(),
            "open_rest must not run pre-setup"
        );
    }

    /// Post-setup, three documents: only the first goes through
    /// `deliver_open`; the other two reach the opener once, in order.
    #[test]
    fn route_launch_paths_post_setup_delivers_first_and_opens_rest_once() {
        let mut delivered: Vec<String> = Vec::new();
        let mut rest_calls: Vec<Vec<String>> = Vec::new();
        route_launch_paths(
            true,
            sv(&["/tmp/a.hew", "/tmp/b.hew", "/tmp/c.hew"]),
            |p| delivered.push(p.to_string()),
            |r| rest_calls.push(r),
        );
        assert_eq!(delivered, sv(&["/tmp/a.hew"]));
        assert_eq!(rest_calls, vec![sv(&["/tmp/b.hew", "/tmp/c.hew"])]);
    }

    /// Post-setup, one document: delivered, opener not called.
    #[test]
    fn route_launch_paths_post_setup_single_path_skips_open_rest() {
        let mut delivered: Vec<String> = Vec::new();
        let mut rest_calls: Vec<Vec<String>> = Vec::new();
        route_launch_paths(
            true,
            sv(&["/tmp/a.hew"]),
            |p| delivered.push(p.to_string()),
            |r| rest_calls.push(r),
        );
        assert_eq!(delivered, sv(&["/tmp/a.hew"]));
        assert!(rest_calls.is_empty());
    }

    /// Pre-setup: every path goes through `deliver`, opener never called.
    #[test]
    fn route_launch_paths_pre_setup_delivers_all_and_skips_open_rest() {
        let mut delivered: Vec<String> = Vec::new();
        let mut rest_calls: Vec<Vec<String>> = Vec::new();
        route_launch_paths(
            false,
            sv(&["/tmp/a.hew", "/tmp/b.hew", "/tmp/c.hew"]),
            |p| delivered.push(p.to_string()),
            |r| rest_calls.push(r),
        );
        assert_eq!(delivered, sv(&["/tmp/a.hew", "/tmp/b.hew", "/tmp/c.hew"]));
        assert!(rest_calls.is_empty());
    }

    /// Setup pending: every path is buffered, in order, de-duplicated.
    #[test]
    fn buffer_if_setup_pending_buffers_all_when_setup_pending() {
        let pending = Mutex::new(PendingOpen(Vec::new()));
        let got = buffer_if_setup_pending(&pending, || false, &sv(&["a", "b", "a"]));
        assert!(got, "all paths buffered while setup is pending");
        assert_eq!(pending.lock().unwrap().0, sv(&["a", "b"]));
    }

    /// Setup done: nothing is enqueued and the caller must deliver live.
    #[test]
    fn buffer_if_setup_pending_leaves_queue_alone_when_setup_done() {
        let pending = Mutex::new(PendingOpen(sv(&["x"])));
        let got = buffer_if_setup_pending(&pending, || true, &sv(&["a", "b"]));
        assert!(!got);
        assert_eq!(pending.lock().unwrap().0, sv(&["x"]));
    }

    /// Existing entries are kept and new ones de-duplicated against them.
    #[test]
    fn buffer_if_setup_pending_preserves_and_dedups_existing_entries() {
        let pending = Mutex::new(PendingOpen(sv(&["x", "a"])));
        let got = buffer_if_setup_pending(&pending, || false, &sv(&["a", "b", "x"]));
        assert!(got);
        assert_eq!(pending.lock().unwrap().0, sv(&["x", "a", "b"]));
    }

    /// Deterministic race pin: the setup flag must be evaluated while the
    /// pending lock is HELD by the caller (that is what pairs the read with
    /// `setup`, which holds the same lock while managing its state). The
    /// racy order (read, then lock) observes the lock free and fails here
    /// every time.
    #[test]
    fn buffer_if_setup_pending_reads_flag_under_the_pending_lock() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let pending = Mutex::new(PendingOpen(Vec::new()));
        let called = AtomicBool::new(false);
        let held = AtomicBool::new(false);
        buffer_if_setup_pending(
            &pending,
            || {
                called.store(true, Ordering::SeqCst);
                held.store(pending.try_lock().is_err(), Ordering::SeqCst);
                false
            },
            &sv(&["a"]),
        );
        assert!(called.load(Ordering::SeqCst), "predicate must be evaluated");
        assert!(
            held.load(Ordering::SeqCst),
            "setup_done() was evaluated without the pending lock held"
        );
    }

    /// Interleave: setup finishes while another thread holds the pending
    /// lock (as `setup` does). A launch that evaluates the flag only after
    /// acquiring the lock sees done and enqueues nothing. The racy order
    /// may pass this by scheduling (it can read the flag before the test
    /// flips it); the lock-held test above is the deterministic pin.
    #[test]
    fn buffer_if_setup_pending_sees_setup_finish_while_lock_held() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let pending = Mutex::new(PendingOpen(Vec::new()));
        let done = AtomicBool::new(false);
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let guard = pending.lock().unwrap();
        let result = std::thread::scope(|s| {
            let h = s.spawn(|| {
                tx.send(()).unwrap();
                buffer_if_setup_pending(&pending, || done.load(Ordering::SeqCst), &sv(&["a", "b"]))
            });
            rx.recv().unwrap();
            done.store(true, Ordering::SeqCst);
            drop(guard);
            h.join().unwrap()
        });
        assert!(!result, "setup finished before the lock was released");
        assert!(pending.lock().unwrap().0.is_empty());
    }

    /// Take pops the first path and leaves the rest in order.
    #[test]
    fn take_pending_open_pops_first_and_rest_drains_in_order() {
        let mut p = PendingOpen(sv(&["A", "B", "C"]));
        assert_eq!(take_pending_open_inner(&mut p), Some("A".to_string()));
        assert_eq!(p.0, sv(&["B", "C"]), "rest stays queued in order");
        assert_eq!(take_pending_rest(&mut p), sv(&["B", "C"]));
        assert!(p.0.is_empty());
        assert_eq!(take_pending_open_inner(&mut p), None);
        assert!(take_pending_rest(&mut p).is_empty());
    }

    /// A relative path in a second launch resolves against ITS cwd.
    #[test]
    fn second_launch_resolves_relative_path_against_its_cwd() {
        let cwd = std::env::temp_dir().join("other-dir");
        let cwd_s = cwd.to_string_lossy().into_owned();
        let got = pending_after_launches(&[(sv(&["hew", "rel/x.hew"]), &cwd_s)]);
        let want = cwd.join("rel/x.hew").to_string_lossy().into_owned();
        assert_eq!(got, vec![want]);
    }

    #[test]
    fn second_launch_leaves_absolute_path_untouched() {
        let abs = std::env::temp_dir()
            .join("abs")
            .join("y.hew")
            .to_string_lossy()
            .into_owned();
        let cwd = std::env::temp_dir().join("other-dir");
        let got = pending_after_launches(&[(sv(&["hew", &abs]), &cwd.to_string_lossy())]);
        assert_eq!(got, vec![abs]);
    }

    #[test]
    fn resolve_launch_path_unit() {
        let cwd_buf = std::env::temp_dir().join("other-dir");
        let cwd = cwd_buf.as_path();
        let abs = std::env::temp_dir()
            .join("abs")
            .join("y.hew")
            .to_string_lossy()
            .into_owned();
        assert_eq!(resolve_launch_path(&abs, cwd), abs);
        assert_eq!(
            resolve_launch_path("rel/x.hew", cwd),
            cwd.join("rel/x.hew").to_string_lossy()
        );
        assert_eq!(
            resolve_launch_path("x.hew", cwd),
            cwd.join("x.hew").to_string_lossy()
        );
    }

    /// The claim step records the canonical path under the window's label,
    /// and `window_label_for_path` then finds that window for the same path.
    #[test]
    fn claim_pending_first_registers_label_for_path_lookup() {
        let app = tauri::test::mock_builder()
            .manage(Mutex::new(DocumentPaths(HashMap::new())))
            .manage(Mutex::new(PendingWindowOpen(HashMap::new())))
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("mock app");
        let handle = app.handle().clone();
        tauri::WebviewWindowBuilder::new(
            &handle,
            "main-2",
            tauri::WebviewUrl::App("index.html".into()),
        )
        .build()
        .expect("mock window");
        let path = std::env::temp_dir().join("claim-first.hew");
        let path = path.to_string_lossy().into_owned();
        claim_pending_first(&handle, "main-2", &path);
        assert_eq!(
            handle
                .state::<Mutex<DocumentPaths>>()
                .lock()
                .unwrap()
                .0
                .get("main-2"),
            Some(&canonical_document_path(&path))
        );
        assert_eq!(
            window_label_for_path(&handle, &path).as_deref(),
            Some("main-2")
        );
    }

    /// `active_document_window` is reachable before `setup` has managed
    /// `ActiveWindow`; it must answer `None`, not panic.
    #[test]
    fn active_document_window_before_setup_does_not_panic() {
        let app = tauri::test::mock_builder()
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("mock app");
        assert!(active_document_window(app.handle()).is_none());
    }

    /// Settings, the Library, About and the update window are never the
    /// window a request is brought forward in.
    #[test]
    fn active_document_window_skips_the_auxiliary_windows() {
        let app = tauri::test::mock_builder()
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("mock app");
        // Asked directly too: which window is picked from the mock's map is
        // not ordered, so the pick alone could pass by luck.
        for label in ["settings", "library", "update", "about"] {
            assert!(!is_document_window_label(label), "{label}");
        }
        for label in ["settings", "library", "update", "about", "main-2"] {
            tauri::WebviewWindowBuilder::new(&app, label, Default::default())
                .build()
                .expect("mock window");
        }
        let picked = active_document_window(app.handle()).expect("a document window");
        assert_eq!(picked.label(), "main-2");
    }

    #[test]
    fn a_new_library_window_carries_its_side_in_the_hash() {
        assert_eq!(library_window_url(None), "index.html#library");
        assert_eq!(
            library_window_url(Some("plugins")),
            "index.html#library/plugins"
        );
        // A side nobody defined is the Library, and never reaches the URL.
        for unknown in ["", "library", "Plugins", "plugins/x", "../x", "plugins#"] {
            assert_eq!(
                library_window_url(Some(unknown)),
                "index.html#library",
                "{unknown:?}"
            );
        }
    }

    #[test]
    fn an_open_library_window_is_told_only_a_known_side() {
        assert_eq!(LIBRARY_SHOW_SIDE_EVENT, "library-show-side");
        assert_eq!(
            library_side_payload(Some("plugins")),
            Some(serde_json::json!({ "side": "plugins" }))
        );
        // With no side the window is only focused: its side does not change.
        assert_eq!(library_side_payload(None), None);
        for unknown in ["", "library", "Plugins", "plugins/x"] {
            assert_eq!(library_side_payload(Some(unknown)), None, "{unknown:?}");
        }
    }

    #[test]
    fn open_library_window_takes_a_side_on_both_paths() {
        let source = include_str!("main.rs");
        let start = source
            .find("async fn open_library_window(")
            .expect("the command");
        let body = &source[start..];
        let body = &body[..body.find("\n}\n").expect("its end")];
        for needed in [
            "side: Option<String>",
            "set_focus",
            "library_side_payload(",
            "LIBRARY_SHOW_SIDE_EVENT",
            "emit_to(",
            "library_window_url(",
        ] {
            assert!(body.contains(needed), "open_library_window lacks {needed}");
        }
    }

    #[test]
    fn open_library_window_unminimizes_an_existing_window_before_focusing_it() {
        let source = include_str!("main.rs");
        let start = source
            .find("async fn open_library_window(")
            .expect("the command");
        let body = &source[start..];
        let body = &body[..body.find("\n}\n").expect("its end")];
        // `focus_window_by_label` unminimizes and then focuses.
        if body.contains("focus_window_by_label(") {
            return;
        }
        let unminimize = body
            .find(".unminimize()")
            .expect("open_library_window leaves a minimized window minimized");
        let focus = body.find(".set_focus()").expect("it focuses the window");
        assert!(unminimize < focus, "unminimize comes before set_focus");
    }

    #[test]
    fn atomic_save_keeps_original_and_cleans_temp_after_partial_write_failure() {
        use std::io::{Error, Write};
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!(
            "hew-atomic-save-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("document.hew");
        std::fs::write(&path, b"original document").unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();

        let result = write_atomic_with(&path, WriteKind::Document, open_temp, |file| {
            file.write_all(b"partial")?;
            #[cfg(unix)]
            assert_eq!(file.metadata()?.permissions().mode() & 0o777, 0o600);
            Err(Error::other("injected write failure"))
        });

        assert!(result.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"original document");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn atomic_save_through_symlink_replaces_approved_target() {
        use std::os::unix::fs::{symlink, PermissionsExt};

        let dir = std::env::temp_dir().join(format!(
            "hew-atomic-link-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let target = dir.join("model.hew");
        let link = dir.join("shortcut.hew");
        std::fs::write(&target, b"old").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();
        symlink(&target, &link).unwrap();

        let approved_target = canonical_or_synthesized(&link).unwrap();
        assert_eq!(approved_target, std::fs::canonicalize(&target).unwrap());
        write_document(&approved_target, b"new").unwrap();

        assert_eq!(std::fs::read_link(&link).unwrap(), target);
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        assert_eq!(
            std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn atomic_save_does_not_replace_dangling_symlink() {
        use std::os::unix::fs::symlink;

        let dir = std::env::temp_dir().join(format!(
            "hew-atomic-dangling-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let target = dir.join("missing.hew");
        let link = dir.join("shortcut.hew");
        symlink(&target, &link).unwrap();

        assert!(write_document(&link, b"new").is_err());
        assert_eq!(std::fs::read_link(&link).unwrap(), target);
        assert!(!target.exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn version_and_help_flags_answer_without_starting_the_app() {
        let v = |a: &[&str]| cli_flag_output(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        for flag in ["-V", "--version"] {
            assert_eq!(
                v(&[flag]),
                Some(format!("hew {}\n", crate::version::VERSION))
            );
        }
        for flag in ["-h", "--help"] {
            let help = v(&[flag]).expect("help text");
            assert!(help.contains("USAGE") && help.contains("--version"));
        }
        assert_eq!(v(&[]), None);
        assert_eq!(v(&["/tmp/a.hew"]), None);
    }

    #[test]
    fn cli_output_goes_to_a_pipe_or_file_never_past_it_to_the_console() {
        assert_eq!(cli_sink(StdoutKind::PipeOrFile), CliSink::Stdout);
        assert_eq!(cli_sink(StdoutKind::Missing), CliSink::ParentConsole);
        assert_eq!(cli_sink(StdoutKind::Other), CliSink::ParentConsole);
    }

    #[test]
    fn refused_open_with_live_opener_clears_claim_and_entry() {
        let mut openers = HashMap::from([("main-2".to_string(), "main".to_string())]);
        let mut paths = HashMap::from([("main-2".to_string(), "/a.skp".to_string())]);
        let got = settle_refused_open(&mut openers, &mut paths, "main-2", |l| l == "main");
        assert_eq!(got.as_deref(), Some("main"));
        assert!(openers.is_empty());
        assert!(paths.is_empty());
    }

    #[test]
    fn refused_open_with_opener_gone_clears_its_entry_and_claim() {
        // The window stays to show the error, but it does not hold the
        // file: a later open of the same path must not focus it.
        let mut openers = HashMap::from([("main-2".to_string(), "main".to_string())]);
        let mut paths = HashMap::from([
            ("main-2".to_string(), "/a.skp".to_string()),
            ("main-3".to_string(), "/b.hew".to_string()),
        ]);
        let got = settle_refused_open(&mut openers, &mut paths, "main-2", |_| false);
        assert_eq!(got, None);
        assert!(openers.is_empty());
        assert_eq!(
            paths,
            HashMap::from([("main-3".to_string(), "/b.hew".to_string())])
        );
    }

    #[test]
    fn refused_open_without_an_opener_entry_is_a_no_op() {
        let mut openers = HashMap::new();
        let mut paths = HashMap::from([("main-2".to_string(), "/a.skp".to_string())]);
        assert_eq!(
            settle_refused_open(&mut openers, &mut paths, "main-2", |_| true),
            None
        );
        assert_eq!(paths.len(), 1);
    }

    /// An empty scratch directory for one save test.
    fn save_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hew-save-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    #[test]
    fn new_document_gets_the_permissions_of_any_new_file() {
        use std::os::unix::fs::PermissionsExt;

        let dir = save_test_dir("new-mode");
        // A plain create shows what the umask in force leaves of 0666,
        // without touching the process-wide umask.
        let plain = dir.join("plain");
        std::fs::write(&plain, b"x").unwrap();
        let document = dir.join("model.hew");
        write_document(&document, b"model").unwrap();

        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode(&document), mode(&plain));
        assert_eq!(std::fs::read(&document).unwrap(), b"model");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn new_private_state_file_is_closed_to_other_users() {
        use std::os::unix::fs::PermissionsExt;

        let dir = save_test_dir("private-mode");
        let snapshot = dir.join("recovery.hew");
        write_atomic(&snapshot, b"snapshot").unwrap();
        write_atomic(&snapshot, b"snapshot again").unwrap();

        let mode = std::fs::metadata(&snapshot).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn writable_document_in_a_read_only_directory_still_saves() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        let dir = save_test_dir("read-only-dir");
        let path = dir.join("model.hew");
        std::fs::write(&path, b"a longer original document").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        let inode = std::fs::metadata(&path).unwrap().ino();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        // Directory modes do not bind a privileged user, who therefore gets
        // the atomic path; the injected-error test below still applies.
        let probe = dir.join("probe");
        let enforced = std::fs::File::create(&probe).is_err();

        let saved = write_document(&path, b"new");
        let private = write_atomic(&path, b"state");

        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        if enforced {
            saved.unwrap();
            // The app's own state keeps the atomic-or-nothing rule.
            assert_eq!(
                private.unwrap_err().kind(),
                std::io::ErrorKind::PermissionDenied
            );
            assert_eq!(std::fs::read(&path).unwrap(), b"new");
            let meta = std::fs::metadata(&path).unwrap();
            assert_eq!(meta.ino(), inode);
            assert_eq!(meta.permissions().mode() & 0o777, 0o640);
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_a_refused_temp_file_lets_a_document_be_rewritten_in_place() {
        use std::io::{Error, ErrorKind, Write};

        let dir = save_test_dir("temp-errors");
        let path = dir.join("model.hew");
        let save = |path: &Path, kind: WriteKind, error: ErrorKind| {
            write_atomic_with(
                path,
                kind,
                |_, _| Err(Error::from(error)),
                |file| file.write_all(b"new"),
            )
        };
        for error in [ErrorKind::PermissionDenied, ErrorKind::ReadOnlyFilesystem] {
            std::fs::write(&path, b"original document").unwrap();
            save(&path, WriteKind::Document, error).unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), b"new");

            std::fs::write(&path, b"original document").unwrap();
            let refused = save(&path, WriteKind::Private, error).unwrap_err();
            assert_eq!(refused.kind(), error);
            assert_eq!(std::fs::read(&path).unwrap(), b"original document");

            // With no file to rewrite, the error stands.
            let absent = dir.join("absent.hew");
            let refused = save(&absent, WriteKind::Document, error).unwrap_err();
            assert_eq!(refused.kind(), error);
            assert!(!absent.exists());
        }
        for error in [
            ErrorKind::StorageFull,
            ErrorKind::QuotaExceeded,
            ErrorKind::InvalidFilename,
            ErrorKind::Other,
        ] {
            let failed = save(&path, WriteKind::Document, error).unwrap_err();
            assert_eq!(failed.kind(), error);
            assert_eq!(std::fs::read(&path).unwrap(), b"original document");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_saved_document_keeps_its_extended_attributes_and_acl() {
        use std::os::unix::fs::MetadataExt;

        let dir = save_test_dir("xattrs");
        let path = dir.join("model.hew");
        std::fs::write(&path, b"original document").unwrap();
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
        write_document(&path, b"new").unwrap();
        assert_ne!(std::fs::metadata(&path).unwrap().ino(), inode);
        assert_eq!(get_xattr(&path, c"user.hew.test"), Some(b"kept".to_vec()));
        assert_eq!(get_xattr(&path, c"system.posix_acl_access"), Some(acl));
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

    #[cfg(unix)]
    #[test]
    fn documents_with_names_near_the_length_limit_save() {
        let dir = save_test_dir("long-name");
        let names = [
            format!("{}.hew", "a".repeat(241)),
            format!("{}.hew", "a".repeat(251)),
            // Three-byte characters, so the cut falls inside one.
            format!("{}.hew", "\u{3042}".repeat(83)),
        ];
        for name in &names {
            let path = dir.join(name);
            write_document(&path, b"first").unwrap();
            write_document(&path, b"second").unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), b"second");
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), names.len());
        std::fs::remove_dir_all(dir).unwrap();
    }

    // Linux only: macOS file systems refuse names that are not UTF-8.
    #[cfg(target_os = "linux")]
    #[test]
    fn document_with_a_long_non_utf8_name_saves() {
        use std::os::unix::ffi::OsStrExt;

        let dir = save_test_dir("non-utf8-name");
        let path = dir.join(std::ffi::OsStr::from_bytes(&[0xff; 250]));
        write_document(&path, b"first").unwrap();
        write_document(&path, b"second").unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn temp_file_names_are_short_unique_and_cut_between_characters() {
        let name = |n: &str, seq| temp_file_name(std::ffi::OsStr::new(n), 42, seq);
        assert_eq!(name("model.hew", 7), "model.hew.42.7.tmp");

        let long = "\u{3042}".repeat(83);
        assert_eq!(
            name(&long, 7),
            format!("{}.42.7.tmp", "\u{3042}".repeat(33))
        );
        assert_ne!(name(&long, 7), name(&long, 8));
        let widest = temp_file_name(std::ffi::OsStr::new(&"a".repeat(255)), u32::MAX, u64::MAX);
        assert!(widest.len() < 143, "{widest}");
    }

    // `write_file_bytes` itself needs a live `AppHandle` for its
    // `write_allowed` check, which a plain `#[test]` can't construct (see
    // the library_* tests below for the same limitation) — `percent_decode`
    // is the part of it that's pure and worth pinning directly. The
    // approval gate itself is exactly `write_file`'s own
    // `write_allowed_target` call.
    #[test]
    fn percent_decode_round_trips_encodeuricomponent_output() {
        let cases = [
            "/Users/kurt/Desktop/hew-bug-report-2026-01-01.json",
            "C:\\Users\\kurt\\Desktop\\report.json",
            "/tmp/héllo wörld/plus+sign/report.json",
            "/tmp/100%/report.json",
        ];
        for path in cases {
            // JS-side encoding this test stands in for: `encodeURIComponent(path)`.
            let encoded = path
                .bytes()
                .map(|b| {
                    let c = b as char;
                    if c.is_ascii_alphanumeric() || "-_.!~*'()".contains(c) {
                        c.to_string()
                    } else {
                        format!("%{b:02X}")
                    }
                })
                .collect::<String>();
            assert_eq!(
                percent_decode(&encoded).unwrap(),
                path,
                "round-trip of {path:?}"
            );
        }
    }

    #[test]
    fn percent_decode_rejects_a_truncated_or_invalid_escape() {
        assert!(percent_decode("abc%2").is_err());
        assert!(percent_decode("abc%zz").is_err());
    }

    #[test]
    fn a_claim_reports_only_a_path_it_took_away() {
        let approved = ApprovedPaths::default();
        let claim = |meta: &str| claimed_recovery_meta(Some(meta.into()), &approved).1;
        assert!(claim(r#"{"path":"/nowhere/house.hew"}"#));
        assert!(!claim(r#"{"path":null}"#));
        assert!(!claim("{}"));
        assert!(!claim("not json"));
        assert!(!claimed_recovery_meta(None, &approved).1);
    }

    #[test]
    fn recovery_metadata_cannot_authorize_a_new_write_target() {
        let dir = library_scratch_dir("recovery-authorization");
        let path = dir.join("private.txt");
        std::fs::write(&path, b"private").unwrap();
        let approved = ApprovedPaths::default();
        let meta = serde_json::json!({
            "version": 1, "savedAt": 1, "name": "Recovered", "path": path,
            "format": "hew"
        });
        let filtered = recovery_meta_for_approved_paths(Some(meta.to_string()), &approved).unwrap();
        let value: serde_json::Value = serde_json::from_str(&filtered).unwrap();
        assert!(value["path"].is_null());
        assert_eq!(value["name"], "Recovered");
        assert!(approved.write_files.is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), b"private");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_a_library_item_opened_for_edit_is_approved_for_writing() {
        let dir = library_scratch_dir("item-grant");
        for name in ["chair.hew", "table.hew"] {
            std::fs::write(dir.join(name), b"item").unwrap();
        }
        let app = tauri::test::mock_builder()
            .manage(Mutex::new(ApprovedPaths::default()))
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        let handle = app.handle();
        let chair = std::fs::canonicalize(dir.join("chair.hew")).unwrap();
        let written = || {
            let state = handle.state::<Mutex<ApprovedPaths>>();
            let approved = state.lock().unwrap();
            approved.write_files.iter().cloned().collect::<Vec<_>>()
        };

        library_item_in(handle, &dir, "chair.hew", false).unwrap();
        assert!(written().is_empty(), "Open as document only reads");
        library_item_in(handle, &dir, "chair.hew", true).unwrap();
        assert_eq!(written(), vec![chair], "Edit writes that item alone");
        assert!(library_item_in(handle, &dir, "../secret.hew", true).is_err());
        assert_eq!(written().len(), 1);
        #[cfg(unix)]
        {
            let outside = dir.join("private.txt");
            std::fs::write(&outside, b"private").unwrap();
            std::os::unix::fs::symlink(&outside, dir.join("linked.hew")).unwrap();
            library_item_in(handle, &dir, "linked.hew", true).unwrap();
            assert_eq!(written().len(), 1, "a linked item's target is not approved");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn recovery_preserves_only_a_previously_approved_write_target() {
        let dir = library_scratch_dir("recovery-approved");
        let path = dir.join("model.hew");
        std::fs::write(&path, b"model").unwrap();
        let mut approved = ApprovedPaths::default();
        approved
            .write_files
            .insert(std::fs::canonicalize(&path).unwrap());
        let meta = serde_json::json!({ "path": path, "name": "Model" }).to_string();
        assert!(!claimed_recovery_meta(Some(meta.clone()), &approved).1);
        assert_eq!(
            recovery_meta_for_approved_paths(Some(meta.clone()), &approved),
            Some(meta)
        );
        // A read-only approval (for example, an imported file) never becomes
        // permission to overwrite it just because a snapshot names it.
        approved.read_files = std::mem::take(&mut approved.write_files);
        let filtered = recovery_meta_for_approved_paths(
            Some(serde_json::json!({ "path": path }).to_string()),
            &approved,
        )
        .unwrap();
        assert!(serde_json::from_str::<serde_json::Value>(&filtered).unwrap()["path"].is_null());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn invalid_recovery_metadata_never_supplies_a_file_target() {
        let approved = ApprovedPaths::default();
        assert_eq!(recovery_meta_for_approved_paths(None, &approved), None);
        for meta in ["not json", "[]", "null", "42"] {
            assert_eq!(
                recovery_meta_for_approved_paths(Some(meta.into()), &approved),
                None
            );
        }
        for meta in [r#"{"path":42,"name":"Model"}"#, r#"{"name":"Model"}"#] {
            let filtered = recovery_meta_for_approved_paths(Some(meta.into()), &approved).unwrap();
            let value: serde_json::Value = serde_json::from_str(&filtered).unwrap();
            assert!(value["path"].is_null());
            assert_eq!(value["name"], "Model");
        }
    }

    #[test]
    fn recovery_slots_accept_only_generated_document_slot_names() {
        for slot in [
            "main",
            "main-2",
            "main-deferred",
            "main-23-deferred",
            "main-deferred-2",
            "main-23-deferred-11",
            LEGACY_SLOT,
        ] {
            assert!(valid_recovery_slot(slot), "{slot}");
        }
        for slot in [
            "",
            "../main",
            "main/../../secret",
            "main\\secret",
            "main-",
            "main-0",
            "main-2-extra",
            "main-deferred-",
            "main-deferred-1",
            "main-deferred-x",
            "main-deferred-2-3",
            "main-deferred-deferred",
            "settings",
            "main\0",
        ] {
            assert!(!valid_recovery_slot(slot), "{slot:?}");
        }
        assert_eq!(slot_of_filename("recovery-main-2-extra.hew"), None);
    }

    #[test]
    fn only_collada_picks_grant_sibling_directory_reads() {
        assert!(pick_needs_directory_reads(Path::new("/models/House.DAE")));
        for path in [
            "/models/house.hew",
            "/models/house.skp",
            "/models/house.glb",
            "/models/house.gltf",
            "/models/house.stl",
            "/models/house.dae.txt",
            "/models/house",
        ] {
            assert!(!pick_needs_directory_reads(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn adopting_a_snapshot_never_clobbers_an_undecided_one() {
        let dir = std::env::temp_dir().join(format!("hew-recovery-adopt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let write = |slot: &str, text: &str| {
            let (hew, json) = slot_paths(&dir, slot);
            std::fs::write(&hew, text).unwrap();
            std::fs::write(json, text).unwrap();
            std::fs::write(slot_source_path(&hew), text).unwrap();
        };
        let read = |slot: &str| {
            let (hew, _) = slot_paths(&dir, slot);
            std::fs::read_to_string(hew).ok()
        };

        write("main", "mine");
        write("main-2", "theirs");
        assert!(!move_snapshot(&dir, "main-2", "main", true));
        assert_eq!(read("main").as_deref(), Some("mine"));
        assert_eq!(read("main-2").as_deref(), Some("theirs"));

        assert!(move_snapshot(&dir, "main-2", "main", false));
        assert_eq!(read("main").as_deref(), Some("theirs"));
        assert_eq!(read("main-2"), None);
        let (hew, json) = slot_paths(&dir, "main");
        assert_eq!(std::fs::read_to_string(json).unwrap(), "theirs");
        assert_eq!(
            std::fs::read_to_string(slot_source_path(&hew)).unwrap(),
            "theirs"
        );

        // A slot that is gone, or already the caller's own, changes nothing.
        assert!(move_snapshot(&dir, "main-2", "main", false));
        assert!(move_snapshot(&dir, "main", "main", true));
        assert_eq!(read("main").as_deref(), Some("theirs"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_window_changes_only_the_snapshot_it_wrote_or_adopted() {
        let dir = std::env::temp_dir().join(format!("hew-recovery-owned-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let write = |slot: &str, text: &str| {
            std::fs::write(slot_paths(&dir, slot).0, text).unwrap();
        };
        let read = |slot: &str| std::fs::read_to_string(slot_paths(&dir, slot).0).ok();
        write("main", "first");
        write("main-deferred", "second");
        let mut owned = OwnedSlots::default();

        clear_owned(&dir, &mut owned, "main");
        assert_eq!(read("main").as_deref(), Some("first"));
        assert_eq!(read("main-deferred").as_deref(), Some("second"));

        let target = writing_slot(&dir, &mut owned, "main");
        assert!(valid_recovery_slot(&target), "{target}");
        assert_eq!(read(&target), None, "{target} holds someone else's work");
        write(&target, "mine");
        assert_eq!(writing_slot(&dir, &mut owned, "main"), target);
        clear_owned(&dir, &mut owned, "main");
        assert_eq!(read(&target), None);
        assert_eq!(read("main").as_deref(), Some("first"));
        assert_eq!(read("main-deferred").as_deref(), Some("second"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A slot with snapshot, sidecar and source all holding `text`.
    fn seed_slot(dir: &Path, slot: &str, text: &str) {
        let (hew, json) = slot_paths(dir, slot);
        std::fs::write(&hew, text).unwrap();
        std::fs::write(json, text).unwrap();
        std::fs::write(slot_source_path(&hew), text).unwrap();
    }

    fn slot_text(dir: &Path, slot: &str) -> Option<String> {
        std::fs::read_to_string(slot_paths(dir, slot).0).ok()
    }

    #[test]
    fn after_a_failed_recover_the_other_snapshots_are_left_alone() {
        // Both of the main window's slots were listed, neither loaded, so
        // nothing was adopted. The main window then draws, saves and closes.
        let dir = library_scratch_dir("recovery-failed-recover");
        seed_slot(&dir, "main", "first");
        seed_slot(&dir, "main-deferred", "second");
        let mut owned = OwnedSlots::default();
        let own = writing_slot(&dir, &mut owned, "main");
        assert_eq!(own, "main-deferred-2");
        assert!(valid_recovery_slot(&own));
        assert_eq!(
            slot_of_filename(&format!("recovery-{own}.hew")).as_deref(),
            Some(own.as_str())
        );
        seed_slot(&dir, &own, "new work");
        clear_owned(&dir, &mut owned, "main");
        clear_owned(&dir, &mut owned, "main");
        assert_eq!(slot_text(&dir, "main").as_deref(), Some("first"));
        assert_eq!(slot_text(&dir, "main-deferred").as_deref(), Some("second"));
        assert_eq!(slot_text(&dir, &own), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn adopting_gives_the_window_the_snapshot_and_nothing_else() {
        let dir = library_scratch_dir("recovery-adopt-owned");
        let mut owned = OwnedSlots::default();

        // The label's slot is free: the files move there.
        seed_slot(&dir, "main-4", "theirs");
        adopt_slot(&dir, &mut owned, "main-4", "main");
        assert_eq!(slot_text(&dir, "main").as_deref(), Some("theirs"));
        assert_eq!(slot_text(&dir, "main-4"), None);
        assert_eq!(writing_slot(&dir, &mut owned, "main"), "main");

        // The label's slot has an undecided snapshot: the adopted one is held
        // where it is, and the window writes there.
        seed_slot(&dir, "main-2", "undecided");
        seed_slot(&dir, "main-3-deferred", "wanted");
        adopt_slot(&dir, &mut owned, "main-3-deferred", "main-2");
        assert_eq!(slot_text(&dir, "main-2").as_deref(), Some("undecided"));
        assert_eq!(writing_slot(&dir, &mut owned, "main-2"), "main-3-deferred");

        // A snapshot that is gone, or that another window holds, changes
        // nothing: the window still writes beside the undecided one.
        seed_slot(&dir, "main-7", "undecided too");
        adopt_slot(&dir, &mut owned, "main-9", "main-7");
        adopt_slot(&dir, &mut owned, "main", "main-7");
        assert_eq!(writing_slot(&dir, &mut owned, "main-7"), "main-7-deferred");
        assert_eq!(slot_text(&dir, "main-7").as_deref(), Some("undecided too"));
        assert_eq!(slot_text(&dir, "main").as_deref(), Some("theirs"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_released_snapshot_is_left_for_recovery_and_discard_spares_held_ones() {
        let dir = library_scratch_dir("recovery-release");
        let mut owned = OwnedSlots::default();
        let held = writing_slot(&dir, &mut owned, "main-2");
        seed_slot(&dir, &held, "before the reload");
        owned.release("main-2");
        clear_owned(&dir, &mut owned, "main-2");
        assert_eq!(
            slot_text(&dir, "main-2").as_deref(),
            Some("before the reload")
        );

        let live = writing_slot(&dir, &mut owned, "main-2");
        assert_eq!(live, "main-2-deferred");
        seed_slot(&dir, &live, "open now");
        seed_slot(&dir, LEGACY_SLOT, "old");
        discard_unowned(&dir, &owned);
        assert_eq!(slot_text(&dir, "main-2"), None);
        assert_eq!(slot_text(&dir, LEGACY_SLOT), None);
        assert_eq!(slot_text(&dir, &live).as_deref(), Some("open now"));
        assert!(slot_source_path(&slot_paths(&dir, &live).0).exists());
        assert!(slot_paths(&dir, &live).1.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_dropped_source_goes_only_once_the_new_snapshot_is_in() {
        let dir = library_scratch_dir("recovery-drop-source");
        seed_slot(&dir, "main", "older");
        let (hew, json) = slot_paths(&dir, "main");
        let source = slot_source_path(&hew);

        // A directory in the snapshot's place: the new one cannot go in.
        std::fs::remove_file(&hew).unwrap();
        std::fs::create_dir(&hew).unwrap();
        assert!(store_snapshot(&hew, &json, b"meta", b"newer", true).is_err());
        assert_eq!(std::fs::read_to_string(&source).unwrap(), "older");
        std::fs::remove_dir(&hew).unwrap();

        store_snapshot(&hew, &json, b"meta", b"newer", false).unwrap();
        assert!(source.exists());
        store_snapshot(&hew, &json, b"meta", b"newest", true).unwrap();
        assert!(!source.exists());
        assert_eq!(slot_text(&dir, "main").as_deref(), Some("newest"));
        assert_eq!(std::fs::read_to_string(&json).unwrap(), "meta");
        // No source left to drop is not a failure.
        store_snapshot(&hew, &json, b"meta", b"newest", true).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn slot_paths_maps_labels_and_legacy() {
        let dir = Path::new("/cfg");
        let (hew, json) = slot_paths(dir, "main");
        assert_eq!(hew, Path::new("/cfg/recovery-main.hew"));
        assert_eq!(json, Path::new("/cfg/recovery-main.json"));
        let (hew, json) = slot_paths(dir, "main-3");
        assert_eq!(hew, Path::new("/cfg/recovery-main-3.hew"));
        assert_eq!(json, Path::new("/cfg/recovery-main-3.json"));
        let (hew, json) = slot_paths(dir, LEGACY_SLOT);
        assert_eq!(hew, Path::new("/cfg/recovery.hew"));
        assert_eq!(json, Path::new("/cfg/recovery.json"));
    }

    #[test]
    fn slot_source_path_sits_beside_the_snapshot() {
        let (hew, _) = slot_paths(Path::new("/cfg"), "main-3");
        assert_eq!(
            slot_source_path(&hew),
            Path::new("/cfg/recovery-main-3.skpsrc")
        );
        // The companion is never mistaken for a snapshot.
        assert_eq!(slot_of_filename("recovery-main-3.skpsrc"), None);
    }

    #[test]
    fn document_names_are_hew_or_skp() {
        assert!(is_document_name("/a/b/Model.hew"));
        assert!(is_document_name("C:\\x\\House.SKP"));
        assert!(!is_document_name("/a/b/Model.skb"));
        assert!(!is_document_name("/a/b/Model.skp.bak"));
    }

    #[test]
    fn slot_of_filename_recognizes_snapshots_only() {
        assert_eq!(
            slot_of_filename("recovery.hew").as_deref(),
            Some(LEGACY_SLOT)
        );
        assert_eq!(
            slot_of_filename("recovery-main.hew").as_deref(),
            Some("main")
        );
        assert_eq!(
            slot_of_filename("recovery-main-12.hew").as_deref(),
            Some("main-12")
        );
        // Sidecars, non-snapshots, and slot-name aliasing are all rejected.
        assert_eq!(slot_of_filename("recovery-main.json"), None);
        assert_eq!(slot_of_filename("recovery.json"), None);
        assert_eq!(slot_of_filename("recents.json"), None);
        assert_eq!(slot_of_filename("recovery-.hew"), None);
        assert_eq!(slot_of_filename("recovery-legacy.hew"), None);
    }

    #[test]
    fn slot_roundtrip_survives_list_then_claim() {
        // Every filename produced by slot_paths must list back to the same
        // slot — a mismatch would make a snapshot unclaimable.
        let dir = Path::new("/cfg");
        for slot in ["main", "main-2", LEGACY_SLOT] {
            let (hew, _) = slot_paths(dir, slot);
            let name = hew.file_name().unwrap().to_str().unwrap();
            assert_eq!(slot_of_filename(name).as_deref(), Some(slot));
        }
    }

    #[test]
    fn main_slot_suffix_reads_document_window_labels() {
        assert_eq!(main_slot_suffix("main"), Some(1));
        assert_eq!(main_slot_suffix("main-2"), Some(2));
        assert_eq!(main_slot_suffix("main-17"), Some(17));
        // Deferred side-slots still pin the counter past their base label.
        assert_eq!(main_slot_suffix("main-3-deferred"), Some(3));
        assert_eq!(main_slot_suffix("main-deferred"), None);
        assert_eq!(main_slot_suffix(LEGACY_SLOT), None);
        assert_eq!(main_slot_suffix("settings"), None);
        assert_eq!(main_slot_suffix("main-"), None);
    }

    #[test]
    fn overlap_measures_intersection_length() {
        assert_eq!(overlap(0, 10, 5, 20), 5);
        assert_eq!(overlap(0, 10, 10, 20), 0); // touching, not overlapping
        assert_eq!(overlap(0, 10, -5, 3), 3);
        assert_eq!(overlap(0, 10, 20, 30), 0); // disjoint clamps to 0
        assert_eq!(overlap(-10, -2, -8, -4), 4); // fully negative coords
    }

    // `resolved_window_title` is the fix for the window-title-refresh bug:
    // `window.set_title` on macOS (`tao`'s `set_title_async`) unconditionally
    // marshals the real `NSWindow.setTitle:` call through
    // `DispatchQueue::main().exec_async`, even when the caller is already on
    // the main thread — so re-reading `w.title()` in the same synchronous
    // command (`set_window_title` -> `refresh_window_list`) observes the
    // title from BEFORE the call, not the one just set. These pin the
    // override that sidesteps that race by using the just-set title
    // directly instead of asking the OS to confirm it.
    //
    // Honest scope note: these tests pin `resolved_window_title` itself —
    // the override-vs-OS-getter precedence, the per-label targeting, and the
    // formatting consistency between the two paths. They do NOT exercise
    // `set_window_title`'s one-line call into `refresh_window_list_after_retitle`
    // (that would need a live `AppHandle`, which the concrete, non-generic
    // Tauri command type can't get from a mock runtime without a much larger
    // refactor of this deadlock-sensitive menu code — considered and
    // rejected as disproportionate to a one-line wiring call). `Retitled`
    // being a named-field struct rather than a bare tuple (see its doc
    // comment) closes the argument-order half of that residual risk at the
    // type level; whether the call itself still happens is unverifiable by
    // any test in this repo and is exactly what the maintainer's real
    // desktop hand-check (already required to prove the fix at all, since
    // no automated test can drive the native NSMenu) re-confirms.

    #[test]
    fn resolved_window_title_prefers_override_for_matching_label() {
        // The retitled window's OS-reported title is stale (this is exactly
        // the race: the OS hasn't applied the real title yet) — the override
        // must win regardless.
        assert_eq!(
            resolved_window_title(
                "main",
                "Untitled — Hew",
                Some(Retitled {
                    label: "main",
                    title: "sketch.hew — Hew"
                })
            ),
            "sketch.hew"
        );
    }

    #[test]
    fn resolved_window_title_ignores_override_for_a_different_label() {
        // A sibling window's own retitle must never leak into this window's
        // entry — only an exact label match applies the override.
        assert_eq!(
            resolved_window_title(
                "main-2",
                "Untitled — Hew",
                Some(Retitled {
                    label: "main",
                    title: "sketch.hew — Hew"
                })
            ),
            "Untitled"
        );
    }

    #[test]
    fn resolved_window_title_falls_back_to_os_title_with_no_override() {
        assert_eq!(
            resolved_window_title("main", "• sketch.hew — Hew", None),
            "• sketch.hew"
        );
    }

    #[test]
    fn resolved_window_title_strips_suffix_on_both_paths_identically() {
        // The override path and the OS-getter fallback path must format
        // identically (both go through `strip_hew_suffix`) — a mismatch here
        // would make the Window-menu list's formatting depend on WHICH path
        // supplied a given entry, which is exactly the kind of inconsistency
        // this fix must not introduce.
        let via_override = resolved_window_title(
            "main",
            "ignored",
            Some(Retitled {
                label: "main",
                title: "x.hew — Hew",
            }),
        );
        let via_os = resolved_window_title("main", "x.hew — Hew", None);
        assert_eq!(via_override, via_os);
    }

    #[test]
    fn start_directory_names_only_an_existing_directory() {
        // Save PDF passes the folder of the document; the save dialog opens
        // there only when that folder is real. A missing folder, an empty
        // one, a file and no folder at all all leave the dialog where it is.
        let dir = library_scratch_dir("start-directory");
        let file = dir.join("plan.hew");
        std::fs::write(&file, b"x").unwrap();
        let dir_text = dir.to_string_lossy().into_owned();
        let file_text = file.to_string_lossy().into_owned();
        let missing_text = dir.join("missing").to_string_lossy().into_owned();

        assert_eq!(
            start_directory(Some(dir_text.as_str())),
            Some(dir.as_path())
        );
        assert_eq!(start_directory(Some(file_text.as_str())), None);
        assert_eq!(start_directory(Some(missing_text.as_str())), None);
        assert_eq!(start_directory(Some("")), None);
        assert_eq!(start_directory(None), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `std::env` is process-global; every test below that sets
    /// `HEW_LIBRARY_DIR` holds this lock for its whole scenario (`cargo
    /// test` runs a crate's tests concurrently by default).
    static LIBRARY_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn library_scratch_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hew-tauri-library-test-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_path_inside_the_library_folder_names_its_item() {
        let root = library_scratch_dir("name-for-path");
        std::fs::create_dir_all(root.join("Components")).unwrap();
        std::fs::create_dir_all(root.join(".thumbnails")).unwrap();
        for f in ["leg.hew", "Components/table.hew", ".thumbnails/x.hew"] {
            std::fs::write(root.join(f), b"x").unwrap();
        }
        let outside = library_scratch_dir("name-for-path-outside");
        std::fs::write(outside.join("leg.hew"), b"x").unwrap();
        assert_eq!(
            library_name_within(&root, &root.join("leg.hew")).as_deref(),
            Some("leg.hew")
        );
        assert_eq!(
            library_name_within(&root, &root.join("Components/table.hew")).as_deref(),
            Some("Components/table.hew")
        );
        assert_eq!(library_name_within(&root, &outside.join("leg.hew")), None);
        assert_eq!(
            library_name_within(&root, &root.join(".thumbnails/x.hew")),
            None
        );
        assert_eq!(library_name_within(&root, &root.join("missing.hew")), None);
        #[cfg(unix)]
        {
            let link = outside.join("lib-link");
            std::os::unix::fs::symlink(&root, &link).unwrap();
            assert_eq!(
                library_name_within(&root, &link.join("Components/table.hew")).as_deref(),
                Some("Components/table.hew")
            );
        }
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn library_name_within_follows_the_shells_rules_for_odd_paths() {
        let root = library_scratch_dir("name-odd");
        std::fs::create_dir_all(root.join("Components/deep")).unwrap();
        std::fs::create_dir_all(root.join(".hidden")).unwrap();
        for f in [
            "Components/table.hew",
            "Components/deep/leg.hew",
            ".hidden/a.hew",
            "notes.txt",
        ] {
            std::fs::write(root.join(f), b"x").unwrap();
        }
        // A `..` path resolves before the prefix check, both ways.
        assert_eq!(
            library_name_within(&root, &root.join("Components/../Components/table.hew")).as_deref(),
            Some("Components/table.hew")
        );
        assert_eq!(
            library_name_within(&root, &root.join("Components/../../outside.hew")),
            None
        );
        // Three segments are refused (an item is at most category/file).
        assert_eq!(
            library_name_within(&root, &root.join("Components/deep/leg.hew")),
            None
        );
        // A dot-leading folder and a non-.hew file are not items.
        assert_eq!(
            library_name_within(&root, &root.join(".hidden/a.hew")),
            None
        );
        assert_eq!(library_name_within(&root, &root.join("notes.txt")), None);
        // The folder itself is not an item.
        assert_eq!(library_name_within(&root, &root), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn library_name_within_accepts_a_symlinked_library_folder() {
        let real = library_scratch_dir("name-symlink-real");
        let holder = library_scratch_dir("name-symlink-holder");
        std::fs::create_dir_all(real.join("Components")).unwrap();
        std::fs::write(real.join("Components/table.hew"), b"x").unwrap();
        let link = holder.join("Library");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        // Root given as the link, path given by the real folder, and back.
        assert_eq!(
            library_name_within(&link, &real.join("Components/table.hew")).as_deref(),
            Some("Components/table.hew")
        );
        assert_eq!(
            library_name_within(&link, &link.join("Components/table.hew")).as_deref(),
            Some("Components/table.hew")
        );
        assert_eq!(
            library_name_within(&real, &link.join("Components/table.hew")).as_deref(),
            Some("Components/table.hew")
        );
        let _ = std::fs::remove_dir_all(&real);
        let _ = std::fs::remove_dir_all(&holder);
    }

    /// `library_list`/`library_read`/`library_write` (`main.rs`, above)
    /// are thin wrappers over `library::list`/`library::read`/
    /// `library::write` — this exercises the SAME crate-level calls those
    /// commands make, with `HEW_LIBRARY_DIR` pointed at a real scratch
    /// folder, so a regression in the delegation (a wrong argument order,
    /// a swapped path) would show up here without needing a live Tauri
    /// `AppHandle` (which a plain `#[test]` cannot construct).
    #[test]
    fn library_list_and_read_delegate_to_the_shared_crate_over_a_real_scratch_folder() {
        let _env = LIBRARY_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = library_scratch_dir("list-read");
        unsafe {
            std::env::set_var("HEW_LIBRARY_DIR", &dir);
        }

        // Nothing saved yet: an empty listing, not an error — the same
        // "missing folder lists as empty" contract `library_list` (above)
        // promises.
        assert!(library_list().unwrap().is_empty());

        let lib_dir = library::LibraryDir::resolve(None);
        assert_eq!(lib_dir.root(), dir.as_path());
        // `library_list`'s `name` field is the raw relative path
        // regardless of whether the file parses as a valid `.hew`
        // container (`ListedItem::rel_path` is set the same way on both
        // the `Ok` and `Err` arms of `crates/library::ops::list_into`),
        // so arbitrary bytes exercise the delegation this test targets
        // without this crate needing a `kernel` dependency of its own.
        let item_bytes = b"not a real .hew container, and that's fine here".to_vec();
        library::write(&lib_dir, "Models/scratch-item.hew", &item_bytes).unwrap();

        let listed = library_list().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "Models/scratch-item.hew");
        assert_eq!(listed[0].size, item_bytes.len() as u64);

        let read_back = library_read("Models/scratch-item.hew".to_string())
            .expect("library_read should find what library_list just listed");
        // `tauri::ipc::Response` doesn't expose its bytes for direct
        // comparison outside the IPC layer, but a successful `Ok` here IS
        // the delegation this test targets — `library_read`'s body is
        // exactly `library::read(&dir, &name)`, already covered byte-for-
        // byte by `crates/library`'s own `write_read_remove_round_trip`.
        let _ = read_back;

        unsafe {
            std::env::remove_var("HEW_LIBRARY_DIR");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `library_thumb_read`/`library_thumb_write` (above) delegate to
    /// `library::read_thumbnail`/`library::write_thumbnail` — the
    /// "not_found" sentinel `tauriLibraryStore.ts` specifically pattern-
    /// matches on is the one behavior worth pinning at the Tauri-command
    /// boundary (the crate's own `Option<Vec<u8>>` return doesn't carry
    /// that string at all; `library_thumb_read` is what invents it).
    #[test]
    fn library_thumb_read_and_write_delegate_and_preserve_the_not_found_sentinel() {
        let _env = LIBRARY_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = library_scratch_dir("thumb");
        unsafe {
            std::env::set_var("HEW_LIBRARY_DIR", &dir);
        }

        let key = "deadbeefcafef00d";
        let missing = library_thumb_read(key.to_string());
        // `tauri::ipc::Response` doesn't implement `Debug`, so
        // `unwrap_err()` (which needs `T: Debug` for its own panic
        // message) doesn't typecheck here — `.err().unwrap()` sidesteps
        // that without losing the assertion.
        assert_eq!(missing.err().unwrap(), "not_found");

        library_thumb_write(key.to_string(), vec![1, 2, 3, 4]).unwrap();
        assert!(library_thumb_read(key.to_string()).is_ok());

        // An invalid key is rejected before it ever reaches
        // `library::read_thumbnail`/`write_thumbnail` — `valid_thumb_key`
        // in `crates/library` is what draws this line; this just confirms
        // the Tauri command actually surfaces that refusal rather than
        // silently reading/writing something.
        assert!(library_thumb_write("not-hex!!".to_string(), vec![]).is_err());

        unsafe {
            std::env::remove_var("HEW_LIBRARY_DIR");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---- S9 oracle: sources file, source cache, notices, edit registry ----

    fn sources_entry(source: &str) -> serde_json::Value {
        serde_json::json!({
            "source": source, "kind": "github", "name": "N", "followed": false,
            "addedAt": "2026-11-23T00:00:00Z",
            "lastCheck": { "at": "2026-11-23T00:00:00Z", "ok": true, "code": null },
            "skipped": [], "kept": {}
        })
    }

    /// `library_sources_read`/`library_source_cache_read`/`..._write`
    /// delegate to the crate over `HEW_LIBRARY_DIR`, keep the `not_found`
    /// sentinel, and refuse a bad cache key.
    #[test]
    fn library_sources_and_cache_commands_delegate_and_keep_the_not_found_sentinel() {
        let _env = LIBRARY_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = library_scratch_dir("sources-cmds");
        unsafe {
            std::env::set_var("HEW_LIBRARY_DIR", &dir);
        }

        assert_eq!(library_sources_read().err().unwrap(), "not_found");
        assert_eq!(
            library_source_cache_read("catalog".into()).err().unwrap(),
            "not_found"
        );

        // The command's body is `library::write_sources` through
        // `library_sources_write_to`; the file lands in the folder root.
        let lib_dir = library::LibraryDir::resolve(None);
        library_sources_write_to(
            &lib_dir,
            "github:a/a",
            Some(&sources_entry("github:a/a")),
            &mut |_| {},
        )
        .unwrap();
        assert!(dir.join(".sources.json").is_file());
        assert!(library_sources_read().is_ok());

        library_source_cache_write("catalog".into(), vec![1, 2, 3]).unwrap();
        assert!(library_source_cache_read("catalog".into()).is_ok());
        assert_eq!(
            std::fs::read(dir.join(".sources/catalog")).unwrap(),
            vec![1, 2, 3]
        );

        library_source_cache_remove("catalog".into()).unwrap();
        assert!(!dir.join(".sources/catalog").exists());
        // Absent is fine; a bad key is not.
        library_source_cache_remove("catalog".into()).unwrap();
        assert!(library_source_cache_remove("../escape".into()).is_err());

        assert!(library_source_cache_write("../escape".into(), vec![]).is_err());
        assert!(library_source_cache_read("a/b".into()).is_err());

        unsafe {
            std::env::remove_var("HEW_LIBRARY_DIR");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sources write raises `library-sources-changed` once and never
    /// `library-changed`; a failed one raises nothing.
    #[test]
    fn a_sources_write_emits_library_sources_changed_and_not_library_changed() {
        let dir = library_scratch_dir("sources-notice");
        let lib_dir = library::LibraryDir::at(dir.clone());
        let mut emitted: Vec<String> = Vec::new();
        library_sources_write_to(
            &lib_dir,
            "github:a/a",
            Some(&sources_entry("github:a/a")),
            &mut |e| emitted.push(e.to_string()),
        )
        .unwrap();
        assert_eq!(emitted, vec!["library-sources-changed".to_string()]);
        assert_eq!(LIBRARY_SOURCES_CHANGED_EVENT, "library-sources-changed");

        // Removing an entry is also a sources change.
        emitted.clear();
        library_sources_write_to(&lib_dir, "github:a/a", None, &mut |e| {
            emitted.push(e.to_string())
        })
        .unwrap();
        assert_eq!(emitted, vec!["library-sources-changed".to_string()]);

        // A write that fails (corrupt file) emits nothing.
        std::fs::write(dir.join(".sources.json"), b"{broken").unwrap();
        emitted.clear();
        let r = library_sources_write_to(
            &lib_dir,
            "github:b/b",
            Some(&sources_entry("github:b/b")),
            &mut |e| emitted.push(e.to_string()),
        );
        assert!(r.is_err());
        assert!(emitted.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An item write still raises only `library-changed`.
    #[test]
    fn an_item_write_still_emits_only_library_changed() {
        let dir = library_scratch_dir("item-notice");
        let lib_dir = library::LibraryDir::at(dir.clone());
        let mut emitted: Vec<String> = Vec::new();
        library_write_to(&lib_dir, "Models/x-abcdef.hew", b"bytes", &mut |e| {
            emitted.push(e.to_string())
        })
        .unwrap();
        assert_eq!(emitted, vec!["library-changed".to_string()]);
        assert_eq!(LIBRARY_CHANGED_EVENT, "library-changed");
        assert!(dir.join("Models/x-abcdef.hew").is_file());

        // A refused name writes nothing and emits nothing.
        emitted.clear();
        assert!(
            library_write_to(&lib_dir, ".sources.json", b"x", &mut |e| emitted
                .push(e.to_string()))
            .is_err()
        );
        assert!(emitted.is_empty());
        assert!(!dir.join(".sources.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_edit_registry_lists_every_windows_names_sorted_without_duplicates() {
        let reg = LibraryEditRegistry::default();
        assert!(reg.names().is_empty());
        reg.register("w1", "Models/b-000001.hew").unwrap();
        reg.register("w2", "Components/a-000002.hew").unwrap();
        reg.register("w1", "Models/b-000001.hew").unwrap(); // idempotent
        reg.register("w2", "Models/b-000001.hew").unwrap(); // same item, second window
        assert_eq!(
            reg.names(),
            vec![
                "Components/a-000002.hew".to_string(),
                "Models/b-000001.hew".to_string()
            ]
        );
        reg.unregister("w1", "Models/b-000001.hew");
        // w2 still has it open.
        assert!(reg.names().contains(&"Models/b-000001.hew".to_string()));
        reg.unregister("w2", "Models/b-000001.hew");
        reg.unregister("w2", "Models/b-000001.hew"); // absent is fine
        assert_eq!(reg.names(), vec!["Components/a-000002.hew".to_string()]);
    }

    #[test]
    fn the_edit_registry_refuses_an_invalid_item_name() {
        let reg = LibraryEditRegistry::default();
        for bad in [
            "../x.hew",
            ".sources.json",
            "NotACategory/x.hew",
            "x.txt",
            "",
        ] {
            assert!(reg.register("w1", bad).is_err(), "{bad}");
        }
        assert!(reg.names().is_empty());
    }

    #[test]
    fn closing_a_window_drops_only_its_registrations() {
        let reg = LibraryEditRegistry::default();
        reg.register("w1", "Models/only-w1-000001.hew").unwrap();
        reg.register("w1", "Models/shared-000002.hew").unwrap();
        reg.register("w2", "Models/shared-000002.hew").unwrap();
        reg.register("w2", "Models/only-w2-000003.hew").unwrap();
        reg.drop_window("w1");
        assert_eq!(
            reg.names(),
            vec![
                "Models/only-w2-000003.hew".to_string(),
                "Models/shared-000002.hew".to_string()
            ]
        );
        reg.drop_window("w2");
        assert!(reg.names().is_empty());
        reg.drop_window("never-registered"); // harmless
    }

    // `valid_library_item_name` itself moved to `crates/library`
    // (`library::valid_item_name`) in the switch to a shared on-disk-layout
    // crate (docs/design/v1.1-cycle.md's Lane B) — these regression cases
    // stay here as a pin on the SHELL's expectations of that shared
    // validator (full coverage of the validator's own behavior lives in
    // `crates/library/src/naming.rs`'s own tests).
    #[test]
    fn valid_library_item_name_accepts_legacy_flat_names() {
        assert!(library::valid_item_name("chair.hew"));
        assert!(library::valid_item_name("theater-chair-3f2a.hew"));
        assert!(library::valid_item_name("UPPER.HEW"));
    }

    #[test]
    fn valid_library_item_name_accepts_the_three_category_subfolders() {
        assert!(library::valid_item_name(
            "Components/theater-chair-3f2a.hew"
        ));
        assert!(library::valid_item_name("Materials/oak.hew"));
        assert!(library::valid_item_name("Models/house.hew"));
    }

    #[test]
    fn valid_library_item_name_rejects_any_other_first_segment() {
        assert!(!library::valid_item_name("components/chair.hew")); // wrong case
        assert!(!library::valid_item_name("Textures/chair.hew"));
        assert!(!library::valid_item_name(".thumbnails/x.hew"));
    }

    #[test]
    fn valid_library_item_name_rejects_more_than_one_subfolder_segment() {
        assert!(!library::valid_item_name("Components/sub/chair.hew"));
    }

    #[test]
    fn valid_library_item_name_rejects_traversal_and_escapes() {
        assert!(!library::valid_item_name(""));
        assert!(!library::valid_item_name("../chair.hew"));
        assert!(!library::valid_item_name("Components/../chair.hew"));
        assert!(!library::valid_item_name("Components/..hew"));
        assert!(!library::valid_item_name("a\\b.hew"));
        assert!(!library::valid_item_name("Components/a\\b.hew"));
        assert!(!library::valid_item_name("C:foo.hew"));
        assert!(!library::valid_item_name("Components/C:foo.hew"));
        assert!(!library::valid_item_name(".hidden.hew"));
        assert!(!library::valid_item_name("Components/.hidden.hew"));
        assert!(!library::valid_item_name("Components/"));
        assert!(!library::valid_item_name("chair.txt"));
        assert!(!library::valid_item_name("Components//chair.hew"));
    }

    // A plugin package installs only through the Plugins pane's own picker.
    // Nothing the operating system hands the app (a double-click, an "Open
    // With", a second launch's arguments, a link) may carry one in. These
    // run in every build, so adding such a route anywhere fails here.

    #[test]
    fn a_plugin_package_is_not_a_document() {
        for name in [
            "x.hewplugin",
            "X.HEWPLUGIN",
            "/tmp/a b/x.hewplugin",
            "x.hewplugin.zip",
            "x.hew.hewplugin",
        ] {
            assert!(!is_document_name(name), "{name}");
        }
        assert!(is_document_name("x.hew"));
        // Nor is one buffered to be opened.
        let args = sv(&["hew", "/tmp/x.hewplugin", "/tmp/a.hew"]);
        assert_eq!(
            pending_after_launches(&[(args, "/tmp")]),
            sv(&["/tmp/a.hew"])
        );
        // The window is told instead, with no path to stage from: the event
        // for one that is running, the command for one that is not yet
        // listening. A real `WindowMenuState` needs a real menu, so the
        // delivery past setup is read from the source.
        let source = include_str!("main.rs");
        let shell = &source[..source.find("\nmod tests {").expect("the tests")];
        assert!(shell.contains("\"plugin-package-opened\""));
        assert!(shell.contains("take_pending_package_notice"));
    }

    #[test]
    fn the_native_more_plugin_commands_item_opens_the_palette() {
        assert_eq!(
            menu_action_for("win-more-plugin-commands"),
            Some("open-palette")
        );
    }

    #[test]
    fn no_file_association_or_link_handler_reaches_the_app_for_a_plugin() {
        let root = PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        );
        let mut configs = 0;
        for entry in std::fs::read_dir(&root).expect("the crate folder") {
            let path = entry.expect("entry").path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if !(name.starts_with("tauri") && name.ends_with(".conf.json")) {
                continue;
            }
            configs += 1;
            let text = std::fs::read_to_string(&path).expect("config");
            let config: serde_json::Value = serde_json::from_str(&text).expect("config parses");
            let associations = config["bundle"]["fileAssociations"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            for association in &associations {
                for ext in association["ext"].as_array().cloned().unwrap_or_default() {
                    let ext = ext.as_str().unwrap_or_default().to_ascii_lowercase();
                    assert!(
                        ext.trim_start_matches('.') == "hew"
                            || ext.trim_start_matches('.') == "skp",
                        "{name} associates .{ext}: only models open from the system"
                    );
                }
            }
            // No URL scheme: no deep-link plugin configuration and no
            // scheme list anywhere in the config.
            let lower = text.to_ascii_lowercase();
            for needle in [
                "deep-link",
                "deeplink",
                "schemes",
                "cfbundleurltypes",
                "hewplugin",
            ] {
                assert!(!lower.contains(needle), "{name} mentions {needle}");
            }
        }
        assert!(configs >= 2, "the Tauri configs were not found");
        let manifest = std::fs::read_to_string(root.join("Cargo.toml")).expect("Cargo.toml");
        assert!(
            !manifest.contains("deep-link"),
            "the shell must not take a deep-link plugin"
        );
        // A hand-written Info.plist could declare URL types the config does not.
        for plist in ["Info.plist", "Info.macos.plist"] {
            if let Ok(text) = std::fs::read_to_string(root.join(plist)) {
                assert!(
                    !text.contains("CFBundleURLTypes"),
                    "{plist} declares a URL scheme"
                );
                assert!(
                    !text.to_ascii_lowercase().contains("hewplugin"),
                    "{plist} names packages"
                );
            }
        }
    }
}
