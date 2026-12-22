//! Bounded execution shared by the fuzz tests: each case runs on its own
//! thread with a deadline, and panics are recorded even when the importer
//! catches them (a caught panic still aborts the wasm build).
//!
//! `FUZZ_DUMP=<dir>` keeps the last input of each target on disk, so an
//! abort (out of memory, stack overflow) still leaves the case behind.
//! `FUZZ_TIMEOUT_SECS` changes the deadline.
#![allow(dead_code)]

use std::cell::RefCell;
use std::sync::{Once, mpsc};
use std::time::{Duration, Instant};

thread_local! {
    static PANICS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn install_hook() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            PANICS.with(|p| p.borrow_mut().push(info.to_string()));
            previous(info);
        }));
    });
}

fn dump(label: &str, suffix: &str, input: &[u8]) {
    if let Ok(dir) = std::env::var("FUZZ_DUMP") {
        let _ = std::fs::write(format!("{dir}/{label}{suffix}.bin"), input);
    }
}

/// Run `f` on a thread with a deadline. Returns its value and every panic
/// raised on that thread; re-raises a panic that escaped.
pub fn run_bounded<T: Send + 'static>(
    label: &str,
    input: &[u8],
    f: impl FnOnce() -> T + Send + 'static,
) -> (T, Vec<String>) {
    install_hook();
    dump(label, "", input);
    let secs = std::env::var("FUZZ_TIMEOUT_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);
    let (tx, rx) = mpsc::channel();
    let start = Instant::now();
    let worker = std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(move || {
            let out = f();
            let panics = PANICS.with(|p| p.take());
            let _ = tx.send((out, panics));
        })
        .expect("spawn");
    match rx.recv_timeout(Duration::from_secs(secs)) {
        Ok(result) => {
            if start.elapsed() > Duration::from_secs(5) {
                eprintln!("SLOW {label}: {:?}", start.elapsed());
                dump(label, "-slow", input);
            }
            result
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            dump(label, "-hang", input);
            panic!("HANG {label}: no result after {secs} s");
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            dump(label, "-panic", input);
            match worker.join() {
                Err(payload) => std::panic::resume_unwind(payload),
                Ok(()) => unreachable!("worker ended without a result"),
            }
        }
    }
}

fn poses_are_finite(nodes: &[kernel::ImportNode]) -> bool {
    nodes.iter().all(|node| match node {
        kernel::ImportNode::Instance { pose, .. } => pose.to_affine().iter().all(|v| v.is_finite()),
        kernel::ImportNode::Group { children, .. } => poses_are_finite(children),
        kernel::ImportNode::Mesh(_) => true,
    })
}

/// Debug-build invariant panics that are already findings (dae-import's
/// tests/audit_repro.rs): a hole leaving its face (FZ3) and a face whose
/// plane a file cannot store (FZ4).
const KNOWN: [&str; 2] = [
    "lies outside its outer boundary",
    "the face's plane is not one a file stores",
];

/// Run `f`, letting only the [`KNOWN`] panics pass.
fn tolerate_known(f: impl FnOnce()) {
    if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        let text = payload
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_default();
        if KNOWN.iter().any(|k| text.contains(k)) {
            PANICS.with(|p| {
                p.borrow_mut()
                    .retain(|m| !KNOWN.iter().any(|k| m.contains(k)))
            });
        } else {
            std::panic::resume_unwind(payload);
        }
    }
}

/// Ingest a scene into an empty document, then undo, redo, save and reopen.
/// A typed ingest error is fine; a panic or a file that will not reopen is not.
///
/// A scene holding a non-finite instance pose is not reopened: finding FZ1
/// (tests/audit_repro.rs of dae-import and gltf-import), the document it
/// saves does not load.
pub fn ingest_and_reopen(scene: kernel::ImportScene, missing: Vec<String>) {
    let reopens =
        poses_are_finite(&scene.roots) && scene.defs.iter().all(|d| poses_are_finite(&d.children));
    tolerate_known(move || {
        let mut doc = kernel::Document::new();
        if doc.ingest(scene, missing).is_err() {
            return;
        }
        let _ = doc.undo();
        let _ = doc.redo();
        let bytes = doc.save();
        if !reopens {
            return;
        }
        if let Err(e) = kernel::Document::load(&bytes) {
            panic!("the saved document does not reopen: {e:?}");
        }
    });
}
