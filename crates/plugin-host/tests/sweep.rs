//! The sweep at store open (`store::sweep_stranded`): the `plugin-data/`
//! tree of an id with no install record is removed and logged, and nothing
//! else ever is. It removes nothing when the store cannot be read, or while
//! an interrupted swap has left a version only in `.staging/`.
//!
//! Every case that must remove nothing then mends what it broke and sweeps
//! again, where the stranded tree does go: so none of them passes because
//! there was never anything to sweep.

#![cfg(all(hew_preview, feature = "fs"))]

mod common;

use common::*;
use plugin_host::store::{self, PluginDir};
use plugin_host::{InstallError, InstallSource, Package, read_package_zip};
use serde_json::json;
use std::path::{Path, PathBuf};

const KEPT: &str = "com.example.one";
const GONE: &str = "com.example.gone";
const TOKEN: &str = "0123456789abcdef0123456789abcdef";

/// A scratch folder removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("hew-plugin-sweep-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn store(&self) -> PluginDir {
        PluginDir::at(self.0.join("plugins"))
    }

    fn data(&self) -> PathBuf {
        self.0.join("plugin-data")
    }

    fn plugin(&self, id: &str) -> PathBuf {
        self.0.join("plugins").join(id)
    }

    fn staging(&self, name: &str) -> PathBuf {
        self.0.join("plugins").join(".staging").join(name)
    }

    /// A store with `KEPT` installed and saved data for it, and saved data
    /// for `GONE`, which has no record.
    fn seeded(tag: &str) -> Scratch {
        let scratch = Scratch::new(tag);
        install(&scratch.store(), KEPT);
        leave_data(&scratch, KEPT);
        leave_data(&scratch, GONE);
        scratch
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn package(id: &str) -> Package {
    let m = json!({
        "manifest": 1, "id": id, "name": "Fixture", "version": "1.0.0", "api": 1,
        "main": "dist/background.js", "permissions": ["model.read"]
    });
    let entries: Vec<(String, Vec<u8>)> = vec![
        ("hew-plugin.json".into(), m.to_string().into_bytes()),
        ("dist/background.js".into(), b"// empty".to_vec()),
    ];
    read_package_zip(&stored_zip(&entries)).expect("the fixture parses")
}

fn install(dir: &PluginDir, id: &str) {
    let source = InstallSource::File {
        name: "fixture.hewplugin".into(),
    };
    let running = semver::Version::new(1, 4, 0);
    let pending = store::stage(
        dir,
        package(id),
        source,
        store::Origin::default(),
        &running,
        1_000,
    )
    .unwrap();
    store::commit(dir, pending, true, 2_000).unwrap().unwrap();
}

/// What a plugin leaves in `plugin-data/<id>/`, written directly: the
/// store's own calls refuse to write for a plugin with no record.
fn leave_data(scratch: &Scratch, id: &str) {
    let tree = scratch.data().join(id);
    std::fs::create_dir_all(tree.join("documents")).unwrap();
    std::fs::write(
        tree.join("documents")
            .join("3f2c9107-5ed4-40a8-806b-1ec297405d83.json"),
        r#"{"k":"v"}"#,
    )
    .unwrap();
    std::fs::write(tree.join("console.log"), "{}\n").unwrap();
}

/// Every path under `root` with a file's bytes, links not followed.
fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let rel = e.path().strip_prefix(root).unwrap().to_path_buf();
            let kind = e.file_type().unwrap();
            if kind.is_dir() {
                out.push((rel, Vec::new()));
                stack.push(e.path());
            } else {
                out.push((rel, std::fs::read(e.path()).unwrap_or_default()));
            }
        }
    }
    out.sort();
    out
}

/// One sweep: what it answered, and what it logged.
fn sweep(dir: &PluginDir) -> (Result<Vec<String>, InstallError>, Vec<String>) {
    let mut logged = Vec::new();
    let answer = store::sweep_stranded(dir, &mut |line: &str| logged.push(line.to_string()));
    (answer, logged)
}

/// A sweep that must leave `plugin-data/` exactly as it was. It may refuse
/// or answer that it removed nothing.
fn sweep_removes_nothing(scratch: &Scratch, why: &str) {
    let before = snapshot(&scratch.data());
    let (answer, _) = sweep(&scratch.store());
    assert_eq!(snapshot(&scratch.data()), before, "{why}: {answer:?}");
    assert!(
        answer.as_ref().map_or(true, Vec::is_empty),
        "{why}: nothing was removed, so nothing is named: {answer:?}"
    );
}

/// The positive control: with nothing broken, `GONE` goes and `KEPT` stays.
fn sweep_removes_gone(scratch: &Scratch) {
    let kept = snapshot(&scratch.data().join(KEPT));
    let (answer, _) = sweep(&scratch.store());
    assert_eq!(answer.expect("a healthy store sweeps"), [GONE]);
    assert!(!scratch.data().join(GONE).exists());
    assert_eq!(snapshot(&scratch.data().join(KEPT)), kept);
}

#[test]
fn a_stranded_id_is_removed_and_logged_once() {
    let scratch = Scratch::seeded("removed");
    leave_data(&scratch, "com.example.also-gone");
    let kept = snapshot(&scratch.data().join(KEPT));
    let plugins = snapshot(&scratch.0.join("plugins"));

    let (answer, logged) = sweep(&scratch.store());
    assert_eq!(answer.unwrap(), ["com.example.also-gone", GONE]);
    assert!(!scratch.data().join(GONE).exists());
    assert!(!scratch.data().join("com.example.also-gone").exists());
    assert_eq!(snapshot(&scratch.data().join(KEPT)), kept);
    assert_eq!(snapshot(&scratch.0.join("plugins")), plugins);
    assert_eq!(logged.len(), 2, "one line a removal: {logged:?}");
    for id in ["com.example.also-gone", GONE] {
        assert_eq!(
            logged.iter().filter(|l| l.contains(id)).count(),
            1,
            "{logged:?}"
        );
    }

    // Nothing left to remove, nothing more said.
    let (answer, logged) = sweep(&scratch.store());
    assert_eq!(answer.unwrap(), Vec::<String>::new());
    assert!(logged.is_empty(), "{logged:?}");
}

#[test]
fn com_example_is_told_from_com_example_one() {
    let scratch = Scratch::new("neighbors");
    install(&scratch.store(), "com.example.one");
    leave_data(&scratch, "com.example.one");
    leave_data(&scratch, "com.example");
    let (answer, _) = sweep(&scratch.store());
    assert_eq!(answer.unwrap(), ["com.example"]);
    assert!(scratch.data().join("com.example.one").is_dir());
    assert!(!scratch.data().join("com.example").exists());
}

#[test]
fn what_is_not_named_by_a_plugin_id_is_left_alone() {
    let scratch = Scratch::seeded("not-ids");
    std::fs::create_dir(scratch.data().join("not an id")).unwrap();
    std::fs::create_dir(scratch.data().join("single")).unwrap();
    std::fs::write(scratch.data().join(".DS_Store"), "x").unwrap();
    sweep_removes_gone(&scratch);
    assert!(scratch.data().join("not an id").is_dir());
    assert!(scratch.data().join("single").is_dir());
    assert!(scratch.data().join(".DS_Store").is_file());
}

#[test]
fn a_record_that_cannot_be_understood_is_still_a_record() {
    for record in [r#"{"schema":99,"id":"com.example.newer"}"#, "not json"] {
        let scratch = Scratch::seeded("newer");
        let folder = scratch.plugin("com.example.newer");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("installed.json"), record).unwrap();
        leave_data(&scratch, "com.example.newer");
        let _ = sweep(&scratch.store());
        assert!(
            scratch.data().join("com.example.newer").is_dir(),
            "{record}"
        );
        // The sweep did run: what no record names is gone.
        assert!(!scratch.data().join(GONE).exists(), "{record}");
    }
}

#[test]
fn a_store_that_cannot_be_listed_deletes_nothing() {
    // The store's folder is not a folder: listing it fails, and a failed
    // listing is not an empty one.
    let scratch = Scratch::seeded("not-a-folder");
    let root = scratch.0.join("plugins");
    let aside = scratch.0.join("aside");
    std::fs::rename(&root, &aside).unwrap();
    std::fs::write(&root, "not a folder").unwrap();
    sweep_removes_nothing(&scratch, "the store is a file");
    std::fs::remove_file(&root).unwrap();
    std::fs::rename(&aside, &root).unwrap();
    sweep_removes_gone(&scratch);
}

/// Takes every permission from `path`, runs `check` if that made it
/// unreadable (it does not for root), and puts the permissions back.
#[cfg(unix)]
fn while_unreadable(path: &Path, check: impl FnOnce()) {
    use std::os::unix::fs::PermissionsExt;
    let before = std::fs::metadata(path).unwrap().permissions();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o000)).unwrap();
    let denied = if before.mode() & 0o040000 != 0 {
        std::fs::read_dir(path).is_err()
    } else {
        std::fs::read(path).is_err()
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if denied {
            check();
        }
    }));
    std::fs::set_permissions(path, before).unwrap();
    if let Err(panic) = result {
        std::panic::resume_unwind(panic);
    }
}

#[cfg(unix)]
#[test]
fn a_read_error_deletes_nothing() {
    for target in ["the store", "a plugin's folder", "a record"] {
        let scratch = Scratch::seeded("denied");
        let path = match target {
            "the store" => scratch.0.join("plugins"),
            "a plugin's folder" => scratch.plugin(KEPT),
            _ => scratch.plugin(KEPT).join("installed.json"),
        };
        while_unreadable(&path, || sweep_removes_nothing(&scratch, target));
        sweep_removes_gone(&scratch);
    }
}

#[test]
fn an_update_that_left_the_installed_version_only_in_staging_deletes_nothing() {
    // An update stopped after moving the current version into the new
    // copy's `previous/`: for now `KEPT` has no `plugins/<id>/`.
    let scratch = Scratch::seeded("swap-update");
    let fresh = scratch.staging(&format!("{KEPT}-{TOKEN}"));
    std::fs::create_dir_all(&fresh).unwrap();
    std::fs::rename(scratch.plugin(KEPT), fresh.join("previous")).unwrap();
    sweep_removes_nothing(&scratch, "an update cut short");
    std::fs::rename(fresh.join("previous"), scratch.plugin(KEPT)).unwrap();
    sweep_removes_gone(&scratch);
}

#[test]
fn a_rollback_that_left_the_plugin_only_in_staging_deletes_nothing() {
    // A rollback whose `.old` entry holds the version before, with the
    // installed one moved into it too.
    let scratch = Scratch::seeded("swap-rollback");
    let old = scratch.staging(&format!("{KEPT}-{TOKEN}.old"));
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::rename(scratch.plugin(KEPT), &old).unwrap();
    sweep_removes_nothing(&scratch, "a rollback cut short");
    std::fs::rename(&old, scratch.plugin(KEPT)).unwrap();
    sweep_removes_gone(&scratch);
}

#[test]
fn an_abandoned_staging_folder_does_not_hold_the_sweep_back() {
    // An install that was staged and never moved anything.
    let scratch = Scratch::seeded("abandoned");
    std::fs::create_dir_all(scratch.staging(&format!("{KEPT}-{TOKEN}"))).unwrap();
    sweep_removes_gone(&scratch);
}

#[cfg(unix)]
#[test]
fn a_link_is_never_followed() {
    use std::os::unix::fs::symlink;
    // A link in the tree, named like a stranded id: what it points at stays.
    let scratch = Scratch::seeded("link");
    let outside = scratch.0.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("keep.txt"), "keep").unwrap();
    symlink(&outside, scratch.data().join("com.example.linked")).unwrap();
    let _ = sweep(&scratch.store());
    assert_eq!(
        std::fs::read_to_string(outside.join("keep.txt")).unwrap(),
        "keep"
    );
    assert!(!scratch.data().join(GONE).exists());

    // `plugin-data` itself a link: nothing under what it names is removed.
    let scratch = Scratch::new("linked-root");
    install(&scratch.store(), KEPT);
    let elsewhere = scratch.0.join("elsewhere");
    std::fs::create_dir_all(elsewhere.join("com.example.theirs")).unwrap();
    std::fs::write(elsewhere.join("com.example.theirs").join("f"), "f").unwrap();
    symlink(&elsewhere, scratch.data()).unwrap();
    let _ = sweep(&scratch.store());
    assert!(elsewhere.join("com.example.theirs").join("f").is_file());
}
