//! The plugin list on the desktop (INDEX-PLAN 2.6): the shell fetches
//! `plugin-list.json`, caches it under `plugins/.index/`, applies its
//! blocks, and fetches, verifies and stages a listed package. The page
//! passes an id and a version and nothing else.

use super::plugins::{
    self, check_id, check_manage_window, install_error, lock, refusal, PendingView, PluginState,
    ShellError, Ui,
};
use crate::remote_fetch::{fetch_bytes, FetchOpts, RemoteFetchError};
use plugin_host::index::{self as list, IndexView, InstalledState, PluginList, SourceKind};
use plugin_host::store::{self, Listed, Origin, PluginDir};
use plugin_host::{InstallError, InstallSource, Installed};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use tauri::Manager;

/// Where the list is read (I2).
pub const LIST_URL: &str = "https://raw.githubusercontent.com/hew3d/catalog/data/plugin-list.json";
/// The test override of [`LIST_URL`] (I44).
pub const LIST_URL_ENV: &str = "HEW_PLUGIN_LIST_URL";
/// The cache folder inside the plugin store (I45).
pub const CACHE_FOLDER: &str = ".index";
/// The start check fetches a cached list only when it is older than this
/// (I41).
pub const START_CHECK_AGE_MS: u64 = 6 * 60 * 60 * 1000;

const LIST_FILE: &str = "plugin-list.json";
const STATE_FILE: &str = "state.json";
const ICONS_FOLDER: &str = "icons";
/// Largest `state.json` or `installed.json` this module reads.
const MAX_SMALL_BYTES: usize = 1024 * 1024;

/// The list's address: `over` (the value of [`LIST_URL_ENV`]) when it is
/// set, else [`LIST_URL`]. Empty means the list is off (I44).
pub fn list_address(over: Option<String>) -> String {
    over.unwrap_or_else(|| LIST_URL.to_string())
}

/// The one way this module reaches the network. The app implements it with
/// [`crate::remote_fetch::fetch_bytes`]; tests stand in.
pub trait ListFetcher: Send + Sync {
    /// The body at `url`, of at most `max_bytes`.
    fn fetch(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, RemoteFetchError>;
}

/// The app's [`ListFetcher`]. It blocks, so it is called only from a
/// blocking thread, which every command here runs on.
struct RemoteList;

impl ListFetcher for RemoteList {
    fn fetch(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, RemoteFetchError> {
        tauri::async_runtime::block_on(fetch_bytes(url, max_bytes, &FetchOpts::default()))
    }
}

/// The list's state for one launch, managed by Tauri beside
/// [`PluginState`].
pub struct PluginIndex {
    /// Empty when the list is off.
    url: String,
    fetcher: Arc<dyn ListFetcher>,
    /// The last fetch could not reach the list.
    stale: AtomicBool,
    /// Step one of the start check, once it has run.
    started: OnceLock<()>,
    /// Step two has been asked for.
    refreshed: AtomicBool,
    /// One fetch of the list at a time, held across the request, the cache
    /// write and the blocks, as the web build's `hew-plugins-index` lock.
    /// Taken before the store lock, never inside it.
    fetching: Mutex<()>,
}

impl PluginIndex {
    pub fn new(url: String, fetcher: Arc<dyn ListFetcher>) -> PluginIndex {
        PluginIndex {
            url,
            fetcher,
            stale: AtomicBool::new(false),
            started: OnceLock::new(),
            refreshed: AtomicBool::new(false),
            fetching: Mutex::new(()),
        }
    }

    /// The running app's: the address from the environment, the network
    /// through [`fetch_bytes`].
    pub fn for_app() -> PluginIndex {
        let url = list_address(std::env::var(LIST_URL_ENV).ok());
        PluginIndex::new(url, Arc::new(RemoteList))
    }

    fn off(&self) -> bool {
        self.url.is_empty()
    }

    fn fetch_lock(&self) -> MutexGuard<'_, ()> {
        lock(&self.fetching)
    }
}

// ---- the cache (I45) ------------------------------------------------------

fn cache_dir(dir: &PluginDir) -> PathBuf {
    dir.root().join(CACHE_FOLDER)
}

/// At most `cap` bytes of the file at `path`; `None` when it cannot be read
/// or is longer.
fn read_capped(path: &Path, cap: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(cap as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= cap).then_some(bytes)
}

/// Writes `bytes` to `path` through a temporary file and a rename.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), ShellError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let io = |e: std::io::Error| install_error(InstallError::Io(e.to_string()));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    let tmp = path.with_extension(format!(
        "{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&tmp, bytes)
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            io(e)
        })
}

pub(super) fn cached_list(dir: &PluginDir) -> Option<PluginList> {
    let bytes = read_capped(&cache_dir(dir).join(LIST_FILE), list::MAX_LIST_BYTES)?;
    list::parse_list(&bytes).ok()
}

fn cached_fetched_at(dir: &PluginDir) -> Option<u64> {
    let bytes = read_capped(&cache_dir(dir).join(STATE_FILE), MAX_SMALL_BYTES)?;
    let state: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    state.get("fetchedAt")?.as_u64()
}

// ---- what is installed ----------------------------------------------------

/// The record of the installed plugin `id` alone, for one whose manifest
/// cannot be read.
fn record_of(dir: &PluginDir, id: &str) -> Option<Installed> {
    let path = dir.root().join(id).join("installed.json");
    Installed::from_json(id, &read_capped(&path, MAX_SMALL_BYTES)?).ok()
}

fn source_kind(source: &InstallSource) -> SourceKind {
    match source {
        InstallSource::Dir { .. } => SourceKind::Dir,
        InstallSource::Index { .. } => SourceKind::Index,
        InstallSource::File { .. } | InstallSource::Git { .. } | InstallSource::Url { .. } => {
            SourceKind::File
        }
    }
}

/// The record of every installed plugin that has a readable one.
fn records(dir: &PluginDir) -> Vec<Installed> {
    store::list(dir)
        .into_iter()
        .filter_map(|row| match row {
            Listed::Installed { installed, .. } => Some(installed),
            Listed::Unreadable { id, .. } => record_of(dir, &id),
        })
        .collect()
}

fn installed_states(dir: &PluginDir) -> Vec<InstalledState> {
    store::list(dir)
        .into_iter()
        .map(|row| match row {
            Listed::Installed {
                installed,
                previous_version,
                ..
            } => InstalledState {
                source: source_kind(&installed.source),
                blocked: installed.extra.contains_key("blocked"),
                unreadable: false,
                previous_version: previous_version.and_then(|v| v.parse().ok()),
                version: Some(installed.version),
                id: installed.id,
            },
            Listed::Unreadable { id, .. } => InstalledState {
                source: record_of(dir, &id)
                    .map(|r| source_kind(&r.source))
                    .unwrap_or_default(),
                unreadable: true,
                id,
                ..InstalledState::default()
            },
        })
        .collect()
}

// ---- blocks (I43) ---------------------------------------------------------

/// Writes the list's blocks into the records and clears the ones it no
/// longer names; developer folders are left alone. Whether any record
/// changed. Called under the store lock.
fn apply_blocks(dir: &PluginDir, list: &PluginList) -> bool {
    let mut changed = false;
    for record in records(dir) {
        if matches!(record.source, InstallSource::Dir { .. }) {
            continue;
        }
        let block = list::blocks_for(list, &record.id, Some(&record.version))
            .map(list::BlockedEntry::to_record);
        match store::set_blocked(dir, &record.id, block) {
            Ok(wrote) => changed |= wrote,
            Err(e) => eprintln!(
                "hew: the plugin list's block could not be saved: {}",
                install_error(e)
            ),
        }
    }
    changed
}

/// Refuses `install_blocked` when the cached list blocks `id` at `version`.
/// For the installs and roll backs that do not read the list otherwise.
pub(super) fn check_listed_block(
    dir: &PluginDir,
    id: &str,
    version: &plugin_host::semver::Version,
) -> Result<(), ShellError> {
    match listed_block(cached_list(dir).as_ref(), id, version) {
        Some(reason) => Err(install_error(InstallError::Blocked(reason))),
        None => Ok(()),
    }
}

/// The reason `list` blocks `id` at `version`, when it does.
pub(super) fn listed_block(
    list: Option<&PluginList>,
    id: &str,
    version: &plugin_host::semver::Version,
) -> Option<String> {
    list::blocks_for(list?, id, Some(version)).map(|block| block.to_record().reason)
}

// ---- fetching -------------------------------------------------------------

/// A fetch failure under the Library's code for it.
fn fetch_error(e: RemoteFetchError) -> ShellError {
    match e {
        RemoteFetchError::NotHttps => refusal("not_https", "The address is not https."),
        RemoteFetchError::TooLarge => refusal("too_large", "The download is too large."),
        RemoteFetchError::Timeout => refusal("timeout", "The server took too long to answer."),
        RemoteFetchError::TooManyRedirects => refusal(
            "too_many_redirects",
            "The server redirected too many times.",
        ),
        RemoteFetchError::RateLimited => refusal(
            "rate_limited",
            "The server is limiting requests. Try again later.",
        ),
        RemoteFetchError::HttpStatus { code } => {
            refusal("http_status", &format!("The server answered {code}."))
                .with(serde_json::json!({ "status": code }))
        }
        RemoteFetchError::Network => refusal("network", "Hew could not reach the server."),
    }
}

fn list_invalid() -> ShellError {
    refusal("plugin_list_invalid", "Hew could not read the plugin list.")
}

fn not_on_list() -> ShellError {
    refusal(
        "install_not_on_list",
        "This version is no longer available.",
    )
}

fn hash_mismatch() -> ShellError {
    refusal(
        "install_hash_mismatch",
        "The download did not match the plugin list. Try again later.",
    )
}

fn entry_mismatch() -> ShellError {
    refusal(
        "install_entry_mismatch",
        "The plugin list has a mistake for this plugin. Try again later.",
    )
}

/// Where `rel` of a listed source is read (I3), and whether the source is a
/// git one, whose pin is the commit.
fn pinned_url(source: &str, rel: &str, commit: Option<&str>) -> Option<(String, bool)> {
    let refs = sources::parse_source_ref(source).ok()?;
    let [one] = refs.as_slice() else {
        return None;
    };
    let url = sources::file_url(one, rel, commit).ok()?;
    Some((url.to_string(), one.kind != sources::Kind::Web))
}

/// Fetches the list, caches it, applies its blocks and tells the windows
/// (`plugins-changed`), so each reads the view again: a newer list can bring
/// an update without changing a record. A failure leaves the cache as it was
/// and says nothing; one that could not reach the list marks it stale. What
/// listens must only read, never fetch. Called under `fetching`, the
/// caller's [`PluginIndex::fetch_lock`].
fn fetch_list(
    state: &PluginState,
    index: &PluginIndex,
    _fetching: &MutexGuard<'_, ()>,
    now_ms: u64,
    ui: &dyn Ui,
) -> Result<(), ShellError> {
    let dir = state.dir()?;
    let bytes = match index.fetcher.fetch(&index.url, list::MAX_LIST_BYTES) {
        Ok(bytes) => bytes,
        // An oversized list was reached; it is the list that is wrong.
        Err(RemoteFetchError::TooLarge) => return Err(list_invalid()),
        Err(e) => {
            index.stale.store(true, Ordering::Release);
            return Err(fetch_error(e));
        }
    };
    let list = list::parse_list(&bytes).map_err(|_| list_invalid())?;
    {
        let _store = state.store_lock();
        let cache = cache_dir(dir);
        write_atomic(&cache.join(LIST_FILE), &bytes)?;
        let fetched = serde_json::json!({ "fetchedAt": now_ms }).to_string();
        write_atomic(&cache.join(STATE_FILE), fetched.as_bytes())?;
        index.stale.store(false, Ordering::Release);
        apply_blocks(dir, &list);
    }
    ui.changed();
    Ok(())
}

/// The view of the cached list (I40).
fn cached_view(state: &PluginState, index: &PluginIndex) -> Result<IndexView, ShellError> {
    let dir = state.dir()?;
    let _store = state.store_lock();
    let cached = cached_list(dir);
    let mut view = list::build_view(
        cached.as_ref(),
        &installed_states(dir),
        plugins::running_version(),
    );
    if cached.is_some() {
        view.fetched_at = cached_fetched_at(dir);
        view.stale = index.stale.load(Ordering::Acquire);
    }
    Ok(view)
}

// ---- the commands' functions ----------------------------------------------

/// `plugin_index_view`: the view of the cached list; no request.
pub fn view(
    label: &str,
    state: &PluginState,
    index: &PluginIndex,
) -> Result<IndexView, ShellError> {
    check_manage_window(label)?;
    if index.off() {
        return Ok(IndexView::off());
    }
    cached_view(state, index)
}

/// `plugin_index_refresh`: fetches the list, caches it, applies its blocks
/// and returns the view. A failure is refused with its cause, a list cached
/// or not, as in the web build; one that could not reach the list leaves the
/// cached view marked stale.
pub fn refresh(
    label: &str,
    state: &PluginState,
    index: &PluginIndex,
    now_ms: u64,
    ui: &dyn Ui,
) -> Result<IndexView, ShellError> {
    check_manage_window(label)?;
    if index.off() {
        return Ok(IndexView::off());
    }
    let fetching = index.fetch_lock();
    fetch_list(state, index, &fetching, now_ms, ui)?;
    drop(fetching);
    cached_view(state, index)
}

/// Step one of `plugin_index_start_check` (I41): applies the cached list's
/// blocks, once per launch. A caller that arrives while another is applying
/// them returns only when they are applied.
pub fn start_check(
    label: &str,
    state: &PluginState,
    index: &PluginIndex,
    ui: &dyn Ui,
) -> Result<(), ShellError> {
    check_manage_window(label)?;
    if index.off() {
        return Ok(());
    }
    let dir = state.dir()?;
    index.started.get_or_init(|| {
        let changed = {
            let _store = state.store_lock();
            cached_list(dir).is_some_and(|list| apply_blocks(dir, &list))
        };
        if changed {
            ui.changed();
        }
    });
    Ok(())
}

/// Step two of the start check, which the command runs in the background
/// after step one: one request for the list when `allowed`, an installed
/// plugin came from the index and the cache is older than
/// [`START_CHECK_AGE_MS`]; then the blocks again. Once per launch.
pub fn start_refresh(
    state: &PluginState,
    index: &PluginIndex,
    allowed: bool,
    now_ms: u64,
    ui: &dyn Ui,
) {
    if index.off() || index.refreshed.swap(true, Ordering::AcqRel) || !allowed {
        return;
    }
    let Ok(dir) = state.dir() else {
        return;
    };
    // Held from the age check through the fetch: a refresh that ran
    // meanwhile has made the cache fresh.
    let fetching = index.fetch_lock();
    let wanted = {
        let _store = state.store_lock();
        let from_index = records(dir)
            .iter()
            .any(|r| matches!(r.source, InstallSource::Index { .. }));
        // No cache counts as older than any age, and so does one fetched
        // later than now, by a clock that has since been set back.
        let fresh = cached_list(dir).is_some()
            && cached_fetched_at(dir)
                .is_some_and(|at| at <= now_ms && now_ms - at <= START_CHECK_AGE_MS);
        from_index && !fresh
    };
    if wanted {
        if let Err(e) = fetch_list(state, index, &fetching, now_ms, ui) {
            // The refusal alone: it never holds the address.
            eprintln!("hew: the plugin list was not checked: {e}");
        }
    }
}

/// `plugin_index_icon`: the listed plugin's icon, from the cache or, when
/// `fetch` (the check-sources setting, or a pressed Refresh; I42), fetched and
/// verified. `None` when there is none to be had.
pub fn icon(
    label: &str,
    state: &PluginState,
    index: &PluginIndex,
    id: &str,
    fetch: bool,
) -> Result<Option<Vec<u8>>, ShellError> {
    check_manage_window(label)?;
    check_id(id)?;
    let dir = state.dir()?;
    if index.off() {
        return Ok(None);
    }
    let found = {
        let _store = state.store_lock();
        cached_list(dir).and_then(|list| {
            let plugin = list.plugins.into_iter().find(|p| p.id == id)?;
            Some((plugin.source, plugin.icon?))
        })
    };
    let Some((source, icon)) = found else {
        return Ok(None);
    };
    // The parser holds the hash to 64 hex digits, so it is a file name.
    let file = cache_dir(dir)
        .join(ICONS_FOLDER)
        .join(format!("{}.png", icon.sha256));
    let listed = |bytes: &[u8]| {
        bytes.len() as u64 == icon.bytes && plugin_host::package_sha256(bytes) == icon.sha256
    };
    let cap = usize::try_from(icon.bytes).map_err(|_| entry_mismatch())?;
    if let Some(bytes) = read_capped(&file, cap).filter(|b| listed(b)) {
        return Ok(Some(bytes));
    }
    if !fetch {
        return Ok(None);
    }
    let Some((url, _)) = pinned_url(&source, &icon.path, icon.commit.as_deref()) else {
        return Ok(None);
    };
    let bytes = index.fetcher.fetch(&url, cap).map_err(fetch_error)?;
    if !listed(&bytes) {
        return Ok(None);
    }
    // A cache that cannot be written costs only the next fetch.
    if let Err(e) = write_atomic(&file, &bytes) {
        eprintln!("hew: a plugin icon could not be cached: {e}");
    }
    Ok(Some(bytes))
}

/// `plugin_stage_index` (I31, I4): fetches the offered package, verifies it
/// and holds it for consent. `version` is what the row showed.
pub fn stage_index(
    label: &str,
    state: &PluginState,
    index: &PluginIndex,
    id: &str,
    version: &str,
    now_ms: u64,
) -> Result<PendingView, ShellError> {
    check_manage_window(label)?;
    check_id(id)?;
    let dir = state.dir()?;
    if index.off() {
        return Err(not_on_list());
    }
    let (plugin_id, source, record) = {
        let _store = state.store_lock();
        let list = cached_list(dir).ok_or_else(not_on_list)?;
        let (plugin, record) = list::stage_target(
            &list,
            id,
            version,
            plugins::running_version(),
            &installed_states(dir),
        )
        .map_err(|e| match e {
            list::StageError::Blocked(reason) => install_error(InstallError::Blocked(reason)),
            list::StageError::NotOnList => not_on_list(),
        })?;
        (plugin.id.clone(), plugin.source.clone(), record.clone())
    };
    let (url, git) = pinned_url(&source, &record.package, record.commit.as_deref())
        .ok_or_else(entry_mismatch)?;
    let cap = usize::try_from(record.bytes).map_err(|_| entry_mismatch())?;
    let bytes = index.fetcher.fetch(&url, cap).map_err(|e| match e {
        RemoteFetchError::TooLarge => hash_mismatch(),
        RemoteFetchError::HttpStatus { code: 404 | 410 } => not_on_list(),
        other => fetch_error(other),
    })?;
    list::verify_package(&bytes, &record).map_err(|_| hash_mismatch())?;
    let package = plugin_host::read_package_zip(&bytes).map_err(install_error)?;
    list::verify_entry(&package, &plugin_id, &record).map_err(|_| entry_mismatch())?;
    let origin = Origin {
        package_sha256: Some(record.sha256.clone()),
        index_commit: record.commit.filter(|_| git),
    };
    plugins::hold_from(
        state,
        package,
        InstallSource::Index {
            id: plugin_id,
            url: source,
        },
        origin,
        now_ms,
        state.dev_epoch(),
    )
}

// ---- the commands (I38) ---------------------------------------------------

#[tauri::command]
pub async fn plugin_index_view(window: tauri::WebviewWindow) -> Result<IndexView, ShellError> {
    let app = window.app_handle().clone();
    plugins::off_main(window, move |label, state, _| {
        view(label, state, &app.state::<PluginIndex>())
    })
    .await
}

#[tauri::command]
pub async fn plugin_index_refresh(window: tauri::WebviewWindow) -> Result<IndexView, ShellError> {
    let app = window.app_handle().clone();
    let now = plugins::now_ms();
    plugins::off_main(window, move |label, state, ui| {
        refresh(label, state, &app.state::<PluginIndex>(), now, ui)
    })
    .await
}

/// Answers once step one is done; step two goes on by itself.
#[tauri::command]
pub async fn plugin_index_start_check(
    window: tauri::WebviewWindow,
    allowed: bool,
) -> Result<(), ShellError> {
    let app = window.app_handle().clone();
    let first = app.clone();
    plugins::off_main(window, move |label, state, ui| {
        start_check(label, state, &first.state::<PluginIndex>(), ui)
    })
    .await?;
    let now = plugins::now_ms();
    tauri::async_runtime::spawn_blocking(move || {
        start_refresh(
            &app.state::<PluginState>(),
            &app.state::<PluginIndex>(),
            allowed,
            now,
            &plugins::app_events(&app),
        );
    });
    Ok(())
}

#[tauri::command]
pub async fn plugin_index_icon(
    window: tauri::WebviewWindow,
    id: String,
    fetch: bool,
) -> Result<Option<Vec<u8>>, ShellError> {
    let app = window.app_handle().clone();
    plugins::off_main(window, move |label, state, _| {
        icon(label, state, &app.state::<PluginIndex>(), &id, fetch)
    })
    .await
}

#[tauri::command]
pub async fn plugin_stage_index(
    window: tauri::WebviewWindow,
    id: String,
    version: String,
) -> Result<PendingView, ShellError> {
    let app = window.app_handle().clone();
    let now = plugins::now_ms();
    plugins::off_main(window, move |label, state, ui| {
        let view = stage_index(
            label,
            state,
            &app.state::<PluginIndex>(),
            &id,
            &version,
            now,
        );
        plugins::tell_dropped(state, ui);
        view
    })
    .await
}

#[cfg(test)]
#[path = "plugin_index_tests.rs"]
mod tests;
