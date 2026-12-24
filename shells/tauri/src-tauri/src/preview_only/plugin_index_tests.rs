//! The shell side of the plugin list (INDEX-PLAN 2.6 and 2.8), against an
//! injected fetcher and a temporary store.

use super::super::plugins::*;
use super::*;
use plugin_host::index::{IndexView, OfferKind, ViewState, MAX_LIST_BYTES};
use plugin_host::store::{Listed, PluginDir};
use plugin_host::{InstallSource, Installed};
use serde_json::{json, Value};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{mpsc, Mutex};
use std::time::Duration;

const NOW: u64 = 1_000_000_000;
const A: &str = "com.example.alpha";
const B: &str = "com.example.beta";
const GIT: &str = "github:example/x";
const WEB: &str = "web:https://example.com/p/hew.json";
const COMMIT: &str = "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2";
const ADDRESS: &str = "https://example.com/plugin-list.json";

// ---- the fetcher ----------------------------------------------------------

#[derive(Default)]
struct Fake {
    routes: Mutex<BTreeMap<String, Result<Vec<u8>, RemoteFetchError>>>,
    calls: Mutex<Vec<(String, usize)>>,
}

impl Fake {
    fn serve(&self, url: &str, bytes: &[u8]) {
        self.routes
            .lock()
            .unwrap()
            .insert(url.to_string(), Ok(bytes.to_vec()));
    }

    fn fail(&self, url: &str, error: RemoteFetchError) {
        self.routes
            .lock()
            .unwrap()
            .insert(url.to_string(), Err(error));
    }

    fn calls(&self) -> Vec<(String, usize)> {
        self.calls.lock().unwrap().clone()
    }

    fn count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

impl ListFetcher for Fake {
    fn fetch(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, RemoteFetchError> {
        self.calls
            .lock()
            .unwrap()
            .push((url.to_string(), max_bytes));
        self.routes
            .lock()
            .unwrap()
            .get(url)
            .cloned()
            .unwrap_or(Err(RemoteFetchError::HttpStatus { code: 404 }))
    }
}

// ---- the Ui ---------------------------------------------------------------

struct Stub {
    asked: Cell<usize>,
    changed: Cell<usize>,
}

impl Stub {
    fn new() -> Stub {
        Stub {
            asked: Cell::new(0),
            changed: Cell::new(0),
        }
    }
}

impl Ui for Stub {
    fn confirm(&self, _: &str, _: &str, _: &str) -> bool {
        self.asked.set(self.asked.get() + 1);
        true
    }
    fn changed(&self) {
        self.changed.set(self.changed.get() + 1);
    }
    fn storage_changed(&self, _: StorageChanged) {}
    fn dev_changed(&self, _: DevChanged) {}
}

// ---- packages -------------------------------------------------------------

fn manifest(id: &str, version: &str) -> String {
    json!({
        "manifest": 1,
        "id": id,
        "name": "Test Plugin",
        "version": version,
        "api": 1,
        "main": "main.js",
        "permissions": ["model.read"],
        "optionalPermissions": ["model.write"],
    })
    .to_string()
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// A stored zip written by hand, so the tests need no zip writer.
fn stored_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        let name_len = name.len() as u16;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&[0; 4]); // flags, stored
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0x21u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&[0; 6]); // flags, method, time
        central.extend_from_slice(&0x21u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&[0; 12]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let central_offset = out.len() as u32;
    let central_size = central.len() as u32;
    let count = files.len() as u16;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn package_bytes(id: &str, version: &str) -> Vec<u8> {
    stored_zip(&[
        ("hew-plugin.json", manifest(id, version).as_bytes()),
        ("main.js", b"// nothing\n"),
        ("icon.svg", b"<svg/>"),
    ])
}

// ---- list entries ---------------------------------------------------------

fn file_name(id: &str, version: &str) -> String {
    format!("{id}-{version}.hewplugin")
}

/// The record of `bytes` as version `version` of `id`.
fn record(id: &str, version: &str, bytes: &[u8]) -> Value {
    json!({
        "version": version, "commit": COMMIT, "package": file_name(id, version),
        "sha256": plugin_host::package_sha256(bytes), "bytes": bytes.len(), "api": 1,
        "permissions": ["model.read"], "optionalPermissions": ["model.write"],
        "startup": false, "windows": false, "requires": [],
        "authority": {
            "permissions": ["model.read"], "optionalPermissions": ["model.write"],
            "startup": false, "windows": false, "name": "Test Plugin",
            "activationReason": null, "commands": [], "contributes": []
        },
        "status": "ok", "seen": "2026-12-01T00:00:00Z"
    })
}

fn rec(id: &str, version: &str) -> Value {
    record(id, version, &package_bytes(id, version))
}

fn listed(id: &str, source: &str, versions: Vec<Value>) -> Value {
    let highest = versions
        .first()
        .map_or(json!("0.0.0"), |v| v["version"].clone());
    json!({
        "id": id, "source": source, "listed": true, "name": "Test Plugin",
        "description": "Does a thing.", "author": { "name": "Example Author" },
        "license": "MIT", "shop": false, "highest": highest, "versions": versions
    })
}

fn block_id(id: &str) -> Value {
    json!({ "id": id, "reason": "It deletes work.", "link": "https://example.com/why" })
}

fn block_version(id: &str, version: &str) -> Value {
    json!({ "id": id, "version": version, "reason": "It is broken." })
}

fn list_bytes(plugins: Vec<Value>, blocked: Vec<Value>) -> Vec<u8> {
    json!({
        "hew": 1, "built": "2026-12-10T00:00:00Z", "plugins": plugins, "blocked": blocked
    })
    .to_string()
    .into_bytes()
}

// ---- the world ------------------------------------------------------------

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "hew-shell-index-{}-{name}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp folder");
        Temp(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct World {
    temp: Temp,
    state: PluginState,
    fake: Arc<Fake>,
    index: PluginIndex,
}

impl World {
    fn new(name: &str) -> World {
        let temp = Temp::new(name);
        let state = PluginState::new(Some(PluginDir::at(temp.0.join("store"))));
        set_dev_mode("main", &state, true, &Stub::new()).expect("developer mode");
        let fake = Arc::new(Fake::default());
        let index = PluginIndex::new(ADDRESS.to_string(), fake.clone());
        World {
            temp,
            state,
            fake,
            index,
        }
    }

    /// What a new run of the app has: nothing remembered but the disk.
    fn relaunch(&self) -> PluginIndex {
        PluginIndex::new(ADDRESS.to_string(), self.fake.clone())
    }

    fn cache(&self) -> PathBuf {
        self.temp.0.join("store").join(CACHE_FOLDER)
    }

    fn cached_list(&self) -> Vec<u8> {
        std::fs::read(self.cache().join("plugin-list.json")).expect("a cached list")
    }

    fn fetched_at(&self) -> u64 {
        let text = std::fs::read(self.cache().join("state.json")).expect("state.json");
        let value: Value = serde_json::from_slice(&text).unwrap();
        value["fetchedAt"].as_u64().expect("fetchedAt")
    }

    /// Writes the cache as an earlier launch would have left it.
    fn seed_cache(&self, list: &[u8]) {
        std::fs::create_dir_all(self.cache()).unwrap();
        std::fs::write(self.cache().join("plugin-list.json"), list).unwrap();
        std::fs::write(
            self.cache().join("state.json"),
            json!({ "fetchedAt": NOW }).to_string(),
        )
        .unwrap();
    }

    fn publish(&self, plugins: Vec<Value>, blocked: Vec<Value>) -> Vec<u8> {
        let bytes = list_bytes(plugins, blocked);
        self.fake.serve(ADDRESS, &bytes);
        bytes
    }

    fn refresh(&self, now: u64) -> IndexView {
        refresh("main", &self.state, &self.index, now, &Stub::new()).expect("refresh")
    }

    /// Publishes `bytes` where a git source pins `id`'s `version`.
    fn host_package(&self, source: &str, id: &str, version: &str, bytes: &[u8]) -> String {
        let url = url_of(source, &file_name(id, version), Some(COMMIT));
        self.fake.serve(&url, bytes);
        url
    }

    fn stage(&self, id: &str, version: &str) -> Result<PendingView, ShellError> {
        stage_index("main", &self.state, &self.index, id, version, NOW)
    }

    fn accept(&self, token: &str) -> Installed {
        commit("main", &self.state, token, true, &Stub::new(), NOW)
            .expect("commit")
            .expect("installed")
    }

    /// Publishes `id` at `version` alone and installs it from the list.
    fn install_listed(&self, id: &str, version: &str) -> Installed {
        self.publish(vec![listed(id, GIT, vec![rec(id, version)])], vec![]);
        self.refresh(NOW);
        self.host_package(GIT, id, version, &package_bytes(id, version));
        let view = self.stage(id, version).expect("stage");
        self.accept(&view.token)
    }

    fn pick(&self, id: &str, version: &str) -> String {
        let path = self.temp.0.join(file_name(id, version));
        std::fs::write(&path, package_bytes(id, version)).unwrap();
        record_pick(&self.state, &path, PickKind::Package).unwrap()
    }

    fn install_file(&self, id: &str, version: &str) -> Installed {
        let picked = self.pick(id, version);
        let view = stage_file("main", &self.state, &picked, NOW).expect("stage");
        self.accept(&view.token)
    }

    fn folder_pick(&self, id: &str, version: &str) -> String {
        let dir = self.temp.0.join(format!("src-{id}-{version}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("hew-plugin.json"), manifest(id, version)).unwrap();
        std::fs::write(dir.join("main.js"), "// nothing\n").unwrap();
        record_pick(&self.state, &dir, PickKind::Folder).unwrap()
    }

    fn record(&self, id: &str) -> Installed {
        let rows = list("main", &self.state, &Stub::new()).unwrap();
        rows.into_iter()
            .find_map(|row| match row {
                Listed::Installed { installed, .. } if installed.id == id => Some(installed),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{id} is not installed"))
    }

    fn blocked(&self, id: &str) -> Option<Value> {
        self.record(id).extra.get("blocked").cloned()
    }

    fn installed_nothing(&self) -> bool {
        list("main", &self.state, &Stub::new()).unwrap().is_empty()
    }
}

fn url_of(source: &str, rel: &str, commit: Option<&str>) -> String {
    let refs = sources::parse_source_ref(source).expect("a source reference");
    sources::file_url(&refs[0], rel, commit)
        .expect("a file URL")
        .to_string()
}

fn name_of(e: &str) -> &str {
    e.split(':').next().unwrap_or(e)
}

fn offer_kind(view: &IndexView, id: &str) -> Option<OfferKind> {
    view.plugins
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.offer.kind)
}

fn refused<T: std::fmt::Debug>(result: Result<T, ShellError>) -> String {
    result.expect_err("refused").to_string()
}

// ---- registration and address ---------------------------------------------

#[test]
fn the_five_commands_are_registered_behind_the_wall() {
    let registry: Value =
        serde_json::from_str(include_str!("../../../../../preview-features.json")).unwrap();
    let text = registry.to_string();
    let main = include_str!("../main.rs");
    for command in [
        "plugin_index_view",
        "plugin_index_refresh",
        "plugin_index_start_check",
        "plugin_index_icon",
        "plugin_stage_index",
    ] {
        assert!(
            text.contains(&format!("\"{command}\"")),
            "{command} is not in preview-features.json"
        );
        assert!(
            main.contains(&format!("::{command},")),
            "{command} is not in generate_handler!"
        );
    }
}

#[test]
fn the_address_is_the_catalog_unless_overridden_and_empty_is_off() {
    assert_eq!(list_address(None), LIST_URL);
    assert_eq!(
        list_address(Some("https://localhost:8443/l.json".into())),
        "https://localhost:8443/l.json"
    );
    assert_eq!(list_address(Some(String::new())), "");
}

#[test]
fn every_command_refuses_another_window_and_asks_for_nothing() {
    let w = World::new("label");
    w.publish(vec![listed(A, GIT, vec![rec(A, "1.0.0")])], vec![]);
    let ui = Stub::new();
    for label in ["Library", "library-2", "plugin-x", ""] {
        let errors = [
            refused(view(label, &w.state, &w.index)),
            refused(refresh(label, &w.state, &w.index, NOW, &ui)),
            refused(start_check(label, &w.state, &w.index, &ui)),
            refused(icon(label, &w.state, &w.index, A, true)),
            refused(stage_index(label, &w.state, &w.index, A, "1.0.0", NOW)),
        ];
        for e in errors {
            assert_eq!(name_of(&e), "window_not_allowed", "{label:?}: {e}");
        }
    }
    assert_eq!(w.fake.count(), 0);
    assert_eq!(ui.changed.get(), 0);
}

#[test]
fn the_library_window_may_use_every_list_command() {
    let w = World::new("library");
    w.publish(vec![listed(A, GIT, vec![rec(A, "1.0.0")])], vec![]);
    w.host_package(GIT, A, "1.0.0", &package_bytes(A, "1.0.0"));
    let ui = Stub::new();
    refresh("library", &w.state, &w.index, NOW, &ui).expect("refresh");
    let seen = view("library", &w.state, &w.index).expect("view");
    assert!(seen.plugins.iter().any(|p| p.id == A));
    start_check("library", &w.state, &w.index, &ui).expect("start check");
    icon("library", &w.state, &w.index, A, true).expect("icon");
    let staged =
        stage_index("library", &w.state, &w.index, A, "1.0.0", NOW).expect("stage from the list");
    commit("library", &w.state, &staged.token, true, &ui, NOW)
        .expect("commit")
        .expect("installed");
    assert_eq!(ui.asked.get(), 1, "the native confirmation stays");
}

#[test]
fn a_bad_id_is_refused_before_any_request() {
    let w = World::new("bad-id");
    for bad in ["../x", "a", "A.b", "hew.x", "", "a..b"] {
        for e in [
            refused(icon("main", &w.state, &w.index, bad, true)),
            refused(stage_index("main", &w.state, &w.index, bad, "1.0.0", NOW)),
        ] {
            assert!(
                matches!(
                    name_of(&e),
                    "invalid_plugin_id" | "reserved_plugin_id" | "device_plugin_id"
                ),
                "{bad:?}: {e}"
            );
        }
    }
    assert_eq!(w.fake.count(), 0);
}

// ---- the cache and the view -----------------------------------------------

#[test]
fn with_no_cache_the_view_is_none_and_nothing_is_fetched() {
    let w = World::new("none");
    w.publish(vec![listed(A, GIT, vec![rec(A, "1.0.0")])], vec![]);
    let seen = view("settings", &w.state, &w.index).unwrap();
    assert_eq!(seen.state, ViewState::None);
    assert_eq!(seen.fetched_at, None);
    assert!(!seen.stale);
    assert!(seen.plugins.is_empty());
    assert_eq!(w.fake.count(), 0);
}

#[test]
fn a_refresh_makes_one_capped_request_and_caches_the_list() {
    let w = World::new("refresh");
    let bytes = w.publish(vec![listed(A, GIT, vec![rec(A, "1.0.0")])], vec![]);
    let seen = w.refresh(NOW);
    assert_eq!(w.fake.calls(), [(ADDRESS.to_string(), MAX_LIST_BYTES)]);
    assert_eq!(seen.state, ViewState::Ready);
    assert_eq!(seen.fetched_at, Some(NOW));
    assert!(!seen.stale);
    assert_eq!(offer_kind(&seen, A), Some(OfferKind::Install));
    assert_eq!(w.cached_list(), bytes);
    assert_eq!(w.fetched_at(), NOW);

    assert_eq!(view("main", &w.state, &w.index).unwrap(), seen);
    // A later launch reads the same from disk.
    assert_eq!(view("main", &w.state, &w.relaunch()).unwrap(), seen);
    assert_eq!(w.fake.count(), 1);
}

#[test]
fn a_failed_first_fetch_says_why_and_caches_nothing() {
    for (error, code) in [
        (RemoteFetchError::Network, "network"),
        (RemoteFetchError::RateLimited, "rate_limited"),
        (RemoteFetchError::Timeout, "timeout"),
    ] {
        let w = World::new("first-fail");
        w.fake.fail(ADDRESS, error);
        let e = refused(refresh("main", &w.state, &w.index, NOW, &Stub::new()));
        assert_eq!(name_of(&e), code, "{e}");
        let seen = view("main", &w.state, &w.index).unwrap();
        assert_eq!(seen.state, ViewState::None);
        assert!(!w.cache().join("plugin-list.json").exists());
    }
}

#[test]
fn a_failed_fetch_keeps_the_cache_and_marks_it_stale() {
    let w = World::new("stale");
    let bytes = w.publish(vec![listed(A, GIT, vec![rec(A, "1.0.0")])], vec![]);
    w.refresh(NOW);
    w.fake.fail(ADDRESS, RemoteFetchError::Network);
    let e = refused(refresh(
        "main",
        &w.state,
        &w.index,
        NOW + 700_000,
        &Stub::new(),
    ));
    assert_eq!(name_of(&e), "network", "{e}");
    let seen = view("main", &w.state, &w.index).unwrap();
    assert!(seen.stale);
    assert_eq!(seen.state, ViewState::Ready);
    assert_eq!(seen.fetched_at, Some(NOW));
    assert_eq!(offer_kind(&seen, A), Some(OfferKind::Install));
    assert!(view("main", &w.state, &w.index).unwrap().stale);
    assert_eq!(w.cached_list(), bytes);
    assert_eq!(w.fetched_at(), NOW);

    w.fake.serve(ADDRESS, &bytes);
    let fresh = w.refresh(NOW + 800_000);
    assert!(!fresh.stale);
    assert_eq!(fresh.fetched_at, Some(NOW + 800_000));
}

#[test]
fn a_failed_refresh_with_a_cached_list_says_why_and_marks_it_stale() {
    for (error, code, text) in [
        (
            RemoteFetchError::Network,
            "network",
            "Hew could not reach the server.",
        ),
        (
            RemoteFetchError::RateLimited,
            "rate_limited",
            "The server is limiting requests. Try again later.",
        ),
        (
            RemoteFetchError::Timeout,
            "timeout",
            "The server took too long to answer.",
        ),
        (
            RemoteFetchError::HttpStatus { code: 503 },
            "http_status",
            "The server answered 503.",
        ),
    ] {
        let w = World::new("stale-why");
        let bytes = w.publish(vec![listed(A, GIT, vec![rec(A, "1.0.0")])], vec![]);
        w.refresh(NOW);
        w.fake.fail(ADDRESS, error);
        let e = refused(refresh(
            "main",
            &w.state,
            &w.index,
            NOW + 700_000,
            &Stub::new(),
        ));
        assert_eq!(name_of(&e), code, "{e}");
        assert!(e.contains(text), "{e}");
        let seen = view("main", &w.state, &w.index).unwrap();
        assert!(seen.stale);
        assert_eq!(seen.state, ViewState::Ready);
        assert_eq!(seen.fetched_at, Some(NOW));
        assert_eq!(w.cached_list(), bytes);
    }
}

/// A fetcher whose first request waits until it is released and then fails
/// with `error`; every later one is `inner`'s.
struct Gated {
    inner: Arc<Fake>,
    first: Mutex<Option<Gate>>,
}

/// Where the first request says it has begun, what releases it, and how it
/// then fails.
type Gate = (mpsc::Sender<()>, mpsc::Receiver<()>, RemoteFetchError);

impl ListFetcher for Gated {
    fn fetch(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, RemoteFetchError> {
        let first = self.first.lock().unwrap().take();
        if let Some((entered, release, error)) = first {
            entered.send(()).unwrap();
            let _ = release.recv_timeout(Duration::from_secs(10));
            return Err(error);
        }
        self.inner.fetch(url, max_bytes)
    }
}

#[test]
fn a_request_that_ends_late_does_not_mark_a_newer_list_stale() {
    let w = World::new("serial");
    w.install_listed(A, "1.0.0");
    let (entered_tx, entered) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    let gated = Gated {
        inner: w.fake.clone(),
        first: Mutex::new(Some((entered_tx, release_rx, RemoteFetchError::Timeout))),
    };
    let index = PluginIndex::new(ADDRESS.to_string(), Arc::new(gated));
    let later = NOW + START_CHECK_AGE_MS + 1;
    // The start check's request hangs; the person's refresh meanwhile
    // reaches the list; then the first request times out.
    let answer = std::thread::scope(|s| {
        let (state, index) = (&w.state, &index);
        s.spawn(move || start_refresh(state, index, true, later, &Stub::new()));
        entered.recv().unwrap();
        let (done_tx, done) = mpsc::channel();
        s.spawn(move || {
            let answer = refresh("main", state, index, later + 1, &Stub::new());
            done_tx.send(answer).unwrap();
        });
        let early = done.recv_timeout(Duration::from_millis(500));
        release.send(()).unwrap();
        early.unwrap_or_else(|_| done.recv().unwrap())
    });
    assert!(!answer.expect("refresh").stale);
    let seen = view("main", &w.state, &index).unwrap();
    assert!(!seen.stale, "the newer list is shown as stale");
    assert_eq!(seen.fetched_at, Some(later + 1));
}

#[test]
fn a_list_that_does_not_parse_is_refused_and_the_cached_one_stays() {
    let w = World::new("invalid");
    let bytes = w.publish(vec![listed(A, GIT, vec![rec(A, "1.0.0")])], vec![]);
    w.refresh(NOW);
    let bad: [&[u8]; 3] = [
        b"<html>",
        br#"{"hew":2,"plugins":[]}"#,
        br#"{"hew":1,"plugins":[],"blocked":{}}"#,
    ];
    for body in bad {
        w.fake.serve(ADDRESS, body);
        let e = refused(refresh("main", &w.state, &w.index, NOW + 5, &Stub::new()));
        assert_eq!(name_of(&e), "plugin_list_invalid", "{e}");
    }
    // A list over the cap, which the fetcher cuts off.
    w.fake.fail(ADDRESS, RemoteFetchError::TooLarge);
    let e = refused(refresh("main", &w.state, &w.index, NOW + 5, &Stub::new()));
    assert_eq!(name_of(&e), "plugin_list_invalid", "{e}");

    assert_eq!(w.cached_list(), bytes);
    assert_eq!(w.fetched_at(), NOW);
    let seen = view("main", &w.state, &w.index).unwrap();
    assert_eq!(seen.state, ViewState::Ready);
    assert_eq!(offer_kind(&seen, A), Some(OfferKind::Install));
}

#[test]
fn the_cache_folder_is_not_a_plugin_and_no_sweep_takes_it() {
    let w = World::new("cache-folder");
    w.publish(vec![], vec![]);
    w.refresh(NOW);
    let rows = list_rows("main", &w.state, &Stub::new()).unwrap();
    assert!(rows.is_empty(), "{rows:?}");
    assert!(w.cache().join("plugin-list.json").is_file());
}

#[test]
fn an_empty_address_turns_the_list_off() {
    let w = World::new("off");
    let off = PluginIndex::new(String::new(), w.fake.clone());
    let ui = Stub::new();
    assert_eq!(view("main", &w.state, &off).unwrap(), IndexView::off());
    let seen = refresh("main", &w.state, &off, NOW, &ui).unwrap();
    assert_eq!(seen, IndexView::off());
    start_check("main", &w.state, &off, &ui).unwrap();
    start_refresh(&w.state, &off, true, NOW, &ui);
    assert!(!matches!(
        icon("main", &w.state, &off, A, true),
        Ok(Some(_))
    ));
    let e = refused(stage_index("main", &w.state, &off, A, "1.0.0", NOW));
    assert_eq!(name_of(&e), "install_not_on_list");
    assert_eq!(w.fake.count(), 0);
}

#[test]
fn the_view_carries_what_is_installed() {
    let w = World::new("view-installed");
    w.install_file(A, "1.0.0");
    w.install_file(A, "1.1.0");
    let dir = w.folder_pick(B, "1.0.0");
    let staged = stage_dir("main", &w.state, &dir, NOW).unwrap();
    w.accept(&staged.token);
    w.publish(
        vec![
            listed(A, GIT, vec![rec(A, "1.2.0")]),
            listed(B, GIT, vec![rec(B, "2.0.0")]),
        ],
        vec![block_version(A, "1.0.0")],
    );
    let seen = w.refresh(NOW);
    assert_eq!(seen.installed.len(), 1, "a developer folder is left out");
    assert_eq!(seen.installed[0].id, A);
    assert_eq!(seen.installed[0].offer.kind, OfferKind::Update);
    assert!(seen.installed[0].previous_blocked);
    assert_eq!(seen.updates, 1);
    // Its listed row stays, saying where the copy is from, and offers nothing.
    assert_eq!(offer_kind(&seen, B), Some(OfferKind::Folder));
}

// ---- blocks (I43, I37, I48) -----------------------------------------------

#[test]
fn a_refresh_writes_and_clears_blocks_and_says_so() {
    let w = World::new("apply");
    w.install_file(A, "1.0.0");
    w.publish(vec![], vec![block_id(A)]);
    let ui = Stub::new();
    refresh("main", &w.state, &w.index, NOW, &ui).unwrap();
    assert!(ui.changed.get() >= 1);
    assert_eq!(
        w.blocked(A),
        Some(json!({ "reason": "It deletes work.", "link": "https://example.com/why" }))
    );

    let again = Stub::new();
    refresh("main", &w.state, &w.index, NOW + 1, &again).unwrap();
    assert_eq!(again.changed.get(), 1, "every fetched list is announced");

    w.publish(vec![], vec![]);
    let lifted = Stub::new();
    refresh("main", &w.state, &w.index, NOW + 2, &lifted).unwrap();
    assert!(lifted.changed.get() >= 1);
    assert_eq!(w.blocked(A), None);
}

#[test]
fn every_fetched_list_is_announced_and_a_failed_fetch_is_not() {
    let w = World::new("announce");
    w.install_listed(A, "1.0.0");
    // No record changes: a newer version alone must still reach the windows.
    w.publish(vec![listed(A, GIT, vec![rec(A, "1.1.0")])], vec![]);
    let ui = Stub::new();
    refresh("main", &w.state, &w.index, NOW, &ui).unwrap();
    assert_eq!(ui.changed.get(), 1);

    let later = NOW + START_CHECK_AGE_MS + 1;
    let ui = Stub::new();
    start_refresh(&w.state, &w.relaunch(), true, later, &ui);
    assert_eq!(ui.changed.get(), 1, "the start check's fetch too");

    let ui = Stub::new();
    w.fake.serve(ADDRESS, b"<html>");
    refresh("main", &w.state, &w.index, later + 1, &ui).unwrap_err();
    w.fake.fail(ADDRESS, RemoteFetchError::Network);
    refresh("main", &w.state, &w.index, later + 2, &ui).unwrap_err();
    start_refresh(
        &w.state,
        &w.relaunch(),
        true,
        later + 2 * START_CHECK_AGE_MS,
        &ui,
    );
    assert_eq!(ui.changed.get(), 0);
}

#[test]
fn a_version_block_names_only_that_version() {
    let w = World::new("apply-version");
    w.install_file(A, "1.0.0");
    w.install_file(B, "1.0.0");
    w.publish(
        vec![],
        vec![block_version(A, "1.0.0"), block_version(B, "2.0.0")],
    );
    w.refresh(NOW);
    assert_eq!(
        w.blocked(A),
        Some(json!({ "reason": "It is broken.", "version": "1.0.0" }))
    );
    assert_eq!(w.blocked(B), None);
}

#[test]
fn a_stored_block_is_cleaned_cut_and_keeps_only_an_https_link() {
    let w = World::new("apply-clean");
    w.install_file(A, "1.0.0");
    let reason = format!("bad\u{202e}\u{7}{}", "x".repeat(900));
    w.publish(
        vec![],
        vec![json!({ "id": A, "reason": reason, "link": "javascript:alert(1)" })],
    );
    w.refresh(NOW);
    let block = w.blocked(A).expect("blocked");
    let stored = block["reason"].as_str().unwrap();
    assert!(stored.chars().count() <= 500, "{}", stored.chars().count());
    assert!(!stored.contains(['\u{202e}', '\u{7}']), "{stored:?}");
    assert_eq!(block.get("link"), None);
}

#[test]
fn a_developer_folder_is_never_blocked() {
    let w = World::new("apply-dir");
    let dir = w.folder_pick(A, "1.0.0");
    let staged = stage_dir("main", &w.state, &dir, NOW).unwrap();
    w.accept(&staged.token);
    w.publish(vec![], vec![block_id(A)]);
    w.refresh(NOW);
    assert_eq!(w.blocked(A), None);
    // Nor is staging one checked.
    let dir = w.folder_pick(A, "1.1.0");
    stage_dir("main", &w.state, &dir, NOW).expect("a folder is not checked");
}

#[test]
fn a_plugin_whose_manifest_cannot_be_read_is_blocked_too() {
    let w = World::new("apply-unreadable");
    w.install_file(A, "1.0.0");
    let folder = w.temp.0.join("store").join(A);
    std::fs::write(folder.join("hew-plugin.json"), "{}").unwrap();
    w.publish(vec![], vec![block_id(A)]);
    w.refresh(NOW);
    let record: Value =
        serde_json::from_slice(&std::fs::read(folder.join("installed.json")).unwrap()).unwrap();
    assert!(record.get("blocked").is_some(), "{record}");
}

#[test]
fn a_blocked_plugin_is_refused_before_any_question_and_can_still_be_turned_off() {
    let w = World::new("blocked-controls");
    w.install_file(A, "1.0.0");
    w.publish(vec![], vec![block_id(A)]);
    w.refresh(NOW);
    let ui = Stub::new();
    set_enabled("main", &w.state, A, false, &ui).expect("off is allowed");
    let e = refused(set_enabled("main", &w.state, A, true, &ui));
    assert_eq!(name_of(&e), "install_blocked", "{e}");
    for optional in [vec!["model.write".to_string()], vec![]] {
        let e = refused(set_grant(
            "main",
            &w.state,
            A,
            &["model.read".to_string()],
            &optional,
            &ui,
        ));
        assert_eq!(name_of(&e), "install_blocked", "{e}");
    }
    assert_eq!(ui.asked.get(), 0);
    uninstall("main", &w.state, A, &ui).expect("removal is allowed");
}

#[test]
fn the_live_list_says_blocked() {
    let w = World::new("bus");
    w.install_file(A, "1.0.0");
    w.install_file(B, "1.0.0");
    set_enabled("main", &w.state, B, false, &Stub::new()).unwrap();
    w.publish(vec![], vec![block_id(A), block_id(B)]);
    w.refresh(NOW);
    let answer = bus_list(&w.state, NOW, &|_| true).unwrap();
    let rows = answer["plugins"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        assert_eq!(row["state"], "blocked", "{row}");
    }
}

#[test]
fn a_file_pick_of_a_blocked_id_or_version_is_refused() {
    let w = World::new("file-block");
    w.seed_cache(&list_bytes(
        vec![],
        vec![block_id(A), block_version(B, "1.0.0")],
    ));
    for (id, version, reason) in [
        (A, "1.0.0", "It deletes work."),
        (B, "1.0.0", "It is broken."),
    ] {
        let picked = w.pick(id, version);
        let e = refused(stage_file("main", &w.state, &picked, NOW));
        assert_eq!(name_of(&e), "install_blocked", "{e}");
        assert!(e.contains(reason), "{e}");
    }
    assert!(w.installed_nothing());
    let picked = w.pick(B, "1.1.0");
    stage_file("main", &w.state, &picked, NOW).expect("another version is not blocked");
}

#[test]
fn an_install_staged_before_its_block_completes_and_is_blocked_at_the_next_apply() {
    let w = World::new("staged-then-blocked");
    w.install_file(A, "1.0.0");
    let picked = w.pick(A, "1.1.0");
    let staged = stage_file("main", &w.state, &picked, NOW).unwrap();
    w.publish(vec![], vec![block_id(A)]);
    w.refresh(NOW);
    let installed = w.accept(&staged.token);
    assert!(!installed.extra.contains_key("blocked"));
    w.refresh(NOW + 1);
    assert!(w.blocked(A).is_some());
}

#[test]
fn a_roll_back_to_a_blocked_version_is_refused_before_asking() {
    let w = World::new("rollback-blocked");
    w.install_file(A, "1.0.0");
    w.install_file(A, "1.1.0");
    w.publish(vec![], vec![block_version(A, "1.0.0")]);
    w.refresh(NOW);
    let ui = Stub::new();
    let e = refused(rollback("main", &w.state, A, &ui));
    assert_eq!(name_of(&e), "install_blocked", "{e}");
    assert_eq!(ui.asked.get(), 0);
    assert_eq!(w.record(A).version.to_string(), "1.1.0");
}

#[test]
fn a_row_says_the_version_a_roll_back_would_bring_is_blocked() {
    let w = World::new("rollback-row-blocked");
    w.install_file(A, "1.0.0");
    w.install_file(A, "1.1.0");
    let reason =
        || list_rows("main", &w.state, &Stub::new()).expect("lists")[0]["rollback_block"].clone();
    assert!(reason().is_null());
    w.publish(vec![], vec![block_version(A, "1.0.0")]);
    w.refresh(NOW);
    assert_eq!(reason(), json!({ "reason": "blocked" }));
    // The block is lifted.
    w.publish(vec![], vec![]);
    w.refresh(NOW + 1);
    assert!(reason().is_null());
}

#[test]
fn a_blocked_plugin_rolls_back_to_a_version_that_is_not() {
    let w = World::new("rollback-clean");
    w.install_file(A, "1.0.0");
    w.install_file(A, "1.1.0");
    w.publish(vec![], vec![block_version(A, "1.1.0")]);
    w.refresh(NOW);
    let record = rollback("main", &w.state, A, &Stub::new()).expect("rolled back");
    assert_eq!(record.version.to_string(), "1.0.0");
    assert!(!record.extra.contains_key("blocked"));
}

// ---- the start check (I41) ------------------------------------------------

#[test]
fn step_one_applies_the_cached_blocks_without_a_request() {
    let w = World::new("start-one");
    w.install_file(A, "1.0.0");
    w.seed_cache(&list_bytes(vec![], vec![block_id(A)]));
    let ui = Stub::new();
    start_check("main", &w.state, &w.index, &ui).unwrap();
    assert!(w.blocked(A).is_some());
    assert!(ui.changed.get() >= 1);
    assert_eq!(w.fake.count(), 0);
}

#[test]
fn step_one_runs_once_per_launch() {
    let w = World::new("start-once");
    w.install_file(A, "1.0.0");
    w.seed_cache(&list_bytes(vec![], vec![]));
    start_check("main", &w.state, &w.index, &Stub::new()).unwrap();
    w.seed_cache(&list_bytes(vec![], vec![block_id(A)]));
    start_check("main-2", &w.state, &w.index, &Stub::new()).unwrap();
    assert_eq!(w.blocked(A), None);
    start_check("main", &w.state, &w.relaunch(), &Stub::new()).unwrap();
    assert!(w.blocked(A).is_some());
}

#[test]
fn step_two_fetches_a_cache_over_six_hours_old_and_applies_it() {
    let w = World::new("start-two");
    w.install_listed(A, "1.0.0");
    w.publish(vec![], vec![block_id(A)]);
    let before = w.fake.count();
    let index = w.relaunch();
    let later = NOW + START_CHECK_AGE_MS + 1;
    let ui = Stub::new();
    start_check("main", &w.state, &index, &ui).unwrap();
    start_refresh(&w.state, &index, true, later, &ui);
    assert_eq!(w.fake.count(), before + 1);
    assert_eq!(w.fake.calls()[before].0, ADDRESS);
    assert!(w.blocked(A).is_some());
    assert!(ui.changed.get() >= 1);
    assert_eq!(w.fetched_at(), later);
}

#[test]
fn step_two_asks_for_nothing_unless_every_condition_holds() {
    let w = World::new("start-conditions");
    let ui = Stub::new();
    let old = NOW + START_CHECK_AGE_MS + 1;
    // No plugin from the index.
    w.install_file(B, "1.0.0");
    w.seed_cache(&list_bytes(vec![], vec![]));
    start_refresh(&w.state, &w.relaunch(), true, old, &ui);
    assert_eq!(w.fake.count(), 0);

    w.install_listed(A, "1.0.0");
    let before = w.fake.count();
    // The setting is off.
    start_refresh(&w.state, &w.relaunch(), false, old, &ui);
    // The cache is six hours old and no older.
    start_refresh(&w.state, &w.relaunch(), true, NOW + START_CHECK_AGE_MS, &ui);
    assert_eq!(w.fake.count(), before);
}

#[test]
fn step_two_with_no_cache_fetches_for_an_index_install() {
    let w = World::new("start-no-cache");
    w.install_listed(A, "1.0.0");
    std::fs::remove_dir_all(w.cache()).unwrap();
    let before = w.fake.count();
    start_refresh(&w.state, &w.relaunch(), true, NOW, &Stub::new());
    assert_eq!(w.fake.count(), before + 1);
}

#[test]
fn step_two_fetches_a_cache_fetched_in_the_future() {
    let w = World::new("start-future");
    w.install_listed(A, "1.0.0");
    // The clock was three hours ahead at the fetch and has been set back.
    std::fs::write(
        w.cache().join("state.json"),
        json!({ "fetchedAt": NOW + 3 * 60 * 60 * 1000 }).to_string(),
    )
    .unwrap();
    let before = w.fake.count();
    start_refresh(&w.state, &w.relaunch(), true, NOW, &Stub::new());
    assert_eq!(w.fake.count(), before + 1);
    assert_eq!(w.fetched_at(), NOW);
}

#[test]
fn step_two_runs_once_per_launch_for_every_caller() {
    let w = World::new("start-callers");
    w.install_listed(A, "1.0.0");
    let before = w.fake.count();
    let index = w.relaunch();
    // A failed request is not made again by the next window either.
    w.fake.fail(ADDRESS, RemoteFetchError::Network);
    let later = NOW + START_CHECK_AGE_MS + 1;
    std::thread::scope(|s| {
        for label in ["main", "main-2", "main-3"] {
            let (state, index) = (&w.state, &index);
            s.spawn(move || {
                let ui = Stub::new();
                start_check(label, state, index, &ui).unwrap();
                start_refresh(state, index, true, later, &ui);
            });
        }
    });
    start_refresh(&w.state, &index, true, later + 1, &Stub::new());
    assert_eq!(w.fake.count(), before + 1);
    assert!(view("main", &w.state, &index).unwrap().stale);
}

// ---- icons ----------------------------------------------------------------

fn with_icon(w: &World, png: &[u8]) -> String {
    let mut plugin = listed(A, GIT, vec![rec(A, "1.0.0")]);
    plugin["icon"] = json!({
        "path": "icons/a.png", "commit": COMMIT,
        "sha256": plugin_host::package_sha256(png), "bytes": png.len()
    });
    w.publish(vec![plugin, listed(B, GIT, vec![rec(B, "1.0.0")])], vec![]);
    w.refresh(NOW);
    url_of(GIT, "icons/a.png", Some(COMMIT))
}

#[test]
fn an_icon_is_fetched_from_its_pin_once_and_cached_by_its_hash() {
    let w = World::new("icon");
    let png = b"\x89PNG\r\n\x1a\nnot much of one";
    let url = with_icon(&w, png);
    w.fake.serve(&url, png);
    let before = w.fake.count();
    let got = icon("main", &w.state, &w.index, A, true).unwrap();
    assert_eq!(got.as_deref(), Some(&png[..]));
    assert_eq!(w.fake.calls()[before], (url, png.len()));
    let file = w
        .cache()
        .join("icons")
        .join(format!("{}.png", plugin_host::package_sha256(png)));
    assert_eq!(std::fs::read(file).unwrap(), png);
    let again = icon("main", &w.state, &w.relaunch(), A, true).unwrap();
    assert_eq!(again.as_deref(), Some(&png[..]));
    assert_eq!(w.fake.count(), before + 1);
}

#[test]
fn an_icon_that_is_not_the_listed_one_is_neither_returned_nor_cached() {
    let w = World::new("icon-bad");
    let url = with_icon(&w, b"the listed bytes");
    w.fake.serve(&url, b"other bytes here");
    assert!(!matches!(
        icon("main", &w.state, &w.index, A, true),
        Ok(Some(_))
    ));
    let cached = std::fs::read_dir(w.cache().join("icons")).map_or(0, Iterator::count);
    assert_eq!(cached, 0);
    // No icon listed, and no such plugin.
    let before = w.fake.count();
    for id in [B, "com.example.gone"] {
        assert_eq!(icon("main", &w.state, &w.index, id, true).unwrap(), None);
    }
    assert_eq!(w.fake.count(), before);
}

#[test]
fn an_uncached_icon_is_not_fetched_without_leave_and_a_cached_one_still_shows() {
    let w = World::new("icon-off");
    let png = b"\x89PNG\r\n\x1a\nnot much of one";
    let url = with_icon(&w, png);
    w.fake.serve(&url, png);
    let before = w.fake.count();
    assert_eq!(icon("main", &w.state, &w.index, A, false).unwrap(), None);
    assert_eq!(w.fake.count(), before);
    assert!(icon("main", &w.state, &w.index, A, true).unwrap().is_some());
    let cached = icon("main", &w.state, &w.relaunch(), A, false).unwrap();
    assert_eq!(cached.as_deref(), Some(&png[..]));
    assert_eq!(w.fake.count(), before + 1);
}

// ---- staging (I31, I4, I3) ------------------------------------------------

#[test]
fn a_git_package_is_fetched_at_its_pin_and_installed_with_its_origin() {
    let w = World::new("stage-git");
    let bytes = package_bytes(A, "1.0.0");
    w.publish(vec![listed(A, GIT, vec![rec(A, "1.0.0")])], vec![]);
    w.refresh(NOW);
    let url = w.host_package(GIT, A, "1.0.0", &bytes);
    assert_eq!(
        url,
        format!(
            "https://raw.githubusercontent.com/example/x/{COMMIT}/{}",
            file_name(A, "1.0.0")
        )
    );
    let before = w.fake.count();
    let staged = w.stage(A, "1.0.0").expect("stage");
    assert_eq!(w.fake.calls()[before..], [(url, bytes.len())]);
    assert_eq!(staged.consent.listed.as_deref(), Some(GIT));
    assert!(!staged.consent.unsigned);

    let installed = w.accept(&staged.token);
    assert_eq!(
        installed.source,
        InstallSource::Index {
            id: A.to_string(),
            url: GIT.to_string()
        }
    );
    assert_eq!(
        installed.extra.get("package_sha256"),
        Some(&json!(plugin_host::package_sha256(&bytes)))
    );
    assert_eq!(installed.extra.get("index_commit"), Some(&json!(COMMIT)));
}

#[test]
fn a_web_package_is_fetched_beside_its_index_with_no_commit() {
    let w = World::new("stage-web");
    let bytes = package_bytes(A, "1.0.0");
    let mut version = rec(A, "1.0.0");
    version.as_object_mut().unwrap().remove("commit");
    w.publish(vec![listed(A, WEB, vec![version])], vec![]);
    w.refresh(NOW);
    let url = url_of(WEB, &file_name(A, "1.0.0"), None);
    w.fake.serve(&url, &bytes);
    let staged = w.stage(A, "1.0.0").expect("stage");
    assert_eq!(w.fake.calls().last().unwrap().0, url);
    let installed = w.accept(&staged.token);
    assert!(!installed.extra.contains_key("index_commit"));
    assert!(installed.extra.contains_key("package_sha256"));
}

#[test]
fn a_click_on_a_row_that_moved_on_stages_what_is_offered_now() {
    let w = World::new("stage-adapt");
    w.install_listed(A, "1.0.0");
    w.publish(
        vec![listed(A, GIT, vec![rec(A, "1.2.0"), rec(A, "1.0.0")])],
        vec![],
    );
    w.refresh(NOW);
    w.host_package(GIT, A, "1.2.0", &package_bytes(A, "1.2.0"));
    let staged = w.stage(A, "1.1.0").expect("stage");
    assert_eq!(staged.consent.version, "1.2.0");
    assert_eq!(w.accept(&staged.token).version.to_string(), "1.2.0");
}

#[test]
fn a_blocked_version_is_replaced_and_the_new_record_is_not_blocked() {
    let w = World::new("stage-replace");
    w.install_listed(A, "1.1.0");
    w.publish(
        vec![listed(A, GIT, vec![rec(A, "1.1.0"), rec(A, "1.0.0")])],
        vec![block_version(A, "1.1.0")],
    );
    w.refresh(NOW);
    assert!(w.blocked(A).is_some());
    w.host_package(GIT, A, "1.0.0", &package_bytes(A, "1.0.0"));
    let staged = w.stage(A, "1.0.0").expect("replace");
    let installed = w.accept(&staged.token);
    assert_eq!(installed.version.to_string(), "1.0.0");
    assert!(!installed.extra.contains_key("blocked"));
}

#[test]
fn a_blocked_id_is_refused_without_a_request() {
    let w = World::new("stage-blocked");
    w.publish(
        vec![listed(A, GIT, vec![rec(A, "1.0.0")])],
        vec![block_id(A)],
    );
    w.refresh(NOW);
    let before = w.fake.count();
    let e = refused(w.stage(A, "1.0.0"));
    assert_eq!(name_of(&e), "install_blocked", "{e}");
    assert!(e.contains("It deletes work."), "{e}");
    assert_eq!(w.fake.count(), before);
}

#[test]
fn with_nothing_left_to_install_it_is_not_on_the_list() {
    let w = World::new("stage-nothing");
    // No cached list at all.
    let e = refused(w.stage(A, "1.0.0"));
    assert_eq!(name_of(&e), "install_not_on_list", "{e}");
    assert_eq!(w.fake.count(), 0);

    w.install_file(A, "1.0.0");
    let mut needs_hew = rec("com.example.hew", "1.0.0");
    needs_hew["hewRange"] = json!(">=99");
    let mut needs_plugin = rec("com.example.needs", "1.0.0");
    needs_plugin["requires"] = json!([{ "id": B, "range": ">=1" }]);
    w.publish(
        vec![
            listed(A, GIT, vec![rec(A, "1.0.0")]),
            listed("com.example.hew", GIT, vec![needs_hew]),
            listed("com.example.needs", GIT, vec![needs_plugin]),
        ],
        vec![],
    );
    w.refresh(NOW);
    let before = w.fake.count();
    for id in [
        A,
        "com.example.hew",
        "com.example.needs",
        "com.example.gone",
    ] {
        let e = refused(w.stage(id, "1.0.0"));
        assert_eq!(name_of(&e), "install_not_on_list", "{id}: {e}");
    }
    assert_eq!(w.fake.count(), before);
}

#[test]
fn a_download_that_differs_from_the_record_is_a_hash_mismatch() {
    let w = World::new("stage-hash");
    let good = package_bytes(A, "1.0.0");
    w.publish(vec![listed(A, GIT, vec![rec(A, "1.0.0")])], vec![]);
    w.refresh(NOW);
    let mut flipped = good.clone();
    *flipped.last_mut().unwrap() ^= 1;
    let short = good[..good.len() - 1].to_vec();
    let url = url_of(GIT, &file_name(A, "1.0.0"), Some(COMMIT));
    for body in [flipped, short] {
        w.fake.serve(&url, &body);
        let e = refused(w.stage(A, "1.0.0"));
        assert_eq!(name_of(&e), "install_hash_mismatch", "{e}");
    }
    // Over the cap, which the fetcher cuts off.
    w.fake.fail(&url, RemoteFetchError::TooLarge);
    let e = refused(w.stage(A, "1.0.0"));
    assert_eq!(name_of(&e), "install_hash_mismatch", "{e}");
    assert!(w.installed_nothing());
}

#[test]
fn a_package_that_cannot_be_fetched_says_why() {
    let w = World::new("stage-fetch");
    w.publish(vec![listed(A, GIT, vec![rec(A, "1.0.0")])], vec![]);
    w.refresh(NOW);
    let url = url_of(GIT, &file_name(A, "1.0.0"), Some(COMMIT));
    for (error, code) in [
        (
            RemoteFetchError::HttpStatus { code: 404 },
            "install_not_on_list",
        ),
        (
            RemoteFetchError::HttpStatus { code: 410 },
            "install_not_on_list",
        ),
        (RemoteFetchError::HttpStatus { code: 500 }, "http_status"),
        (RemoteFetchError::Network, "network"),
        (RemoteFetchError::RateLimited, "rate_limited"),
    ] {
        w.fake.fail(&url, error.clone());
        let e = refused(w.stage(A, "1.0.0"));
        assert_eq!(name_of(&e), code, "{error:?}: {e}");
    }
    assert!(w.installed_nothing());
}

#[test]
fn a_manifest_that_is_not_the_records_is_an_entry_mismatch() {
    for (name, id, version) in [("entry-id", B, "1.0.0"), ("entry-version", A, "9.0.0")] {
        let w = World::new(name);
        let bytes = package_bytes(id, version);
        // The record's hash and size are those of the wrong package.
        let mut entry = record(A, "1.0.0", &bytes);
        entry["package"] = json!(file_name(A, "1.0.0"));
        w.publish(vec![listed(A, GIT, vec![entry])], vec![]);
        w.refresh(NOW);
        w.host_package(GIT, A, "1.0.0", &bytes);
        let e = refused(w.stage(A, "1.0.0"));
        assert_eq!(name_of(&e), "install_entry_mismatch", "{e}");
        assert!(w.installed_nothing());
    }
}

#[test]
fn a_listed_file_that_is_no_package_gets_the_package_refusal() {
    let w = World::new("stage-junk");
    let junk = b"this is not a zip";
    w.publish(vec![listed(A, GIT, vec![record(A, "1.0.0", junk)])], vec![]);
    w.refresh(NOW);
    w.host_package(GIT, A, "1.0.0", junk);
    let e = refused(w.stage(A, "1.0.0"));
    assert!(name_of(&e).starts_with("package_"), "{e}");
}

#[test]
fn a_second_stage_replaces_the_one_waiting() {
    let w = World::new("stage-twice");
    w.publish(vec![listed(A, GIT, vec![rec(A, "1.0.0")])], vec![]);
    w.refresh(NOW);
    w.host_package(GIT, A, "1.0.0", &package_bytes(A, "1.0.0"));
    let first = w.stage(A, "1.0.0").unwrap();
    let second = w.stage(A, "1.0.0").unwrap();
    let e = refused(commit(
        "main",
        &w.state,
        &first.token,
        true,
        &Stub::new(),
        NOW,
    ));
    assert_eq!(name_of(&e), "pending_unknown", "{e}");
    w.accept(&second.token);
}

#[test]
fn a_fetch_refusal_carries_the_status() {
    let v = serde_json::to_value(fetch_error(RemoteFetchError::HttpStatus { code: 503 })).unwrap();
    assert_eq!(
        v,
        json!({
            "name": "http_status",
            "args": { "status": 503 },
            "detail": "The server answered 503.",
        })
    );
}

#[test]
fn a_row_says_the_kept_newer_version_is_blocked() {
    let w = World::new("kept-row-blocked");
    w.install_file(A, "1.0.0");
    w.install_file(A, "1.1.0");
    rollback("main", &w.state, A, &Stub::new()).expect("rolls back");
    let row = || list_rows("main", &w.state, &Stub::new()).expect("lists")[0].clone();
    assert_eq!(row()["kept_newer_version"], "1.1.0");
    assert!(row()["rollback_block"].is_null());
    w.publish(vec![], vec![block_version(A, "1.1.0")]);
    w.refresh(NOW);
    assert_eq!(row()["kept_newer_version"], "1.1.0");
    assert_eq!(row()["rollback_block"], json!({ "reason": "blocked" }));
    let ui = Stub::new();
    let e = refused(rollback("main", &w.state, A, &ui));
    assert_eq!(name_of(&e), "install_blocked", "{e}");
    assert_eq!(ui.asked.get(), 0);
}
