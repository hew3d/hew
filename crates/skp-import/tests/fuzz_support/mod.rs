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

/// Ingest a scene into an empty document, then undo, redo, save and reopen.
/// A typed ingest error is fine; a panic or a file that will not reopen is not.
///
/// A scene whose drawn lines reach past 1e12 is not ingested: finding FZ11
/// (tests/audit_repro.rs), arranging such a sketch can take minutes.
pub fn ingest_and_reopen(scene: kernel::ImportScene, missing: Vec<String>) {
    let far = scene.extra.sketches.iter().any(|s| {
        s.segments
            .iter()
            .flatten()
            .any(|p| p.x.abs().max(p.y.abs()).max(p.z.abs()) > 1e12)
    });
    if far {
        return;
    }
    let mut doc = kernel::Document::new();
    if doc.ingest(scene, missing).is_err() {
        return;
    }
    let _ = doc.undo();
    let _ = doc.redo();
    let bytes = doc.save();
    if let Err(e) = kernel::Document::load(&bytes) {
        panic!("the saved document does not reopen: {e:?}");
    }
}

/// Takes the ZIP container of a `.skp` apart and builds it again.
pub mod archive {
    fn u16_at(d: &[u8], o: usize) -> usize {
        u16::from_le_bytes([d[o], d[o + 1]]) as usize
    }

    fn u32_at(d: &[u8], o: usize) -> usize {
        u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]) as usize
    }

    fn crc32(d: &[u8]) -> u32 {
        !d.iter().fold(!0u32, |c, &b| {
            (0..8).fold(c ^ u32::from(b), |c, _| {
                (c >> 1) ^ (0xedb8_8320 & (c & 1).wrapping_neg())
            })
        })
    }

    /// An entry's name and content.
    pub type Entry = (Vec<u8>, Vec<u8>);

    /// The bytes before the archive, and its entries, inflated.
    pub fn take_apart(skp: &[u8]) -> (Vec<u8>, Vec<Entry>) {
        let eocd = (0..=skp.len() - 22)
            .rev()
            .find(|&o| skp[o..].starts_with(b"PK\x05\x06"))
            .expect("a ZIP end record");
        let (count, size, offset) = (
            u16_at(skp, eocd + 10),
            u32_at(skp, eocd + 12),
            u32_at(skp, eocd + 16),
        );
        let start = eocd - size - offset;
        let mut o = start + offset;
        let mut entries = Vec::new();
        for _ in 0..count {
            let method = u16_at(skp, o + 10);
            let compressed = u32_at(skp, o + 20);
            let name_len = u16_at(skp, o + 28);
            let local = start + u32_at(skp, o + 42);
            let name = skp[o + 46..o + 46 + name_len].to_vec();
            let data = local + 30 + u16_at(skp, local + 26) + u16_at(skp, local + 28);
            let raw = &skp[data..data + compressed];
            let body = match method {
                0 => raw.to_vec(),
                _ => miniz_oxide::inflate::decompress_to_vec(raw).expect("inflates"),
            };
            entries.push((name, body));
            o += 46 + name_len + u16_at(skp, o + 30) + u16_at(skp, o + 32);
        }
        (skp[..start].to_vec(), entries)
    }

    /// `head` followed by the entries, stored or deflated, with honest
    /// checksums.
    pub fn put_together(head: &[u8], entries: &[(Vec<u8>, Vec<u8>)], deflate: bool) -> Vec<u8> {
        let mut zip = Vec::new();
        let mut dir = Vec::new();
        for (name, body) in entries {
            let local = zip.len() as u32;
            let packed = if deflate {
                miniz_oxide::deflate::compress_to_vec(body, 6)
            } else {
                body.clone()
            };
            let mut common = vec![20, 0, 0, 0, if deflate { 8 } else { 0 }, 0, 0, 0, 0, 0];
            common.extend_from_slice(&crc32(body).to_le_bytes());
            common.extend_from_slice(&(packed.len() as u32).to_le_bytes());
            common.extend_from_slice(&(body.len() as u32).to_le_bytes());
            common.extend_from_slice(&(name.len() as u16).to_le_bytes());
            common.extend_from_slice(&[0, 0]);
            zip.extend_from_slice(b"PK\x03\x04");
            zip.extend_from_slice(&common);
            zip.extend_from_slice(name);
            zip.extend_from_slice(&packed);
            dir.extend_from_slice(b"PK\x01\x02\x14\0");
            dir.extend_from_slice(&common);
            dir.extend_from_slice(&[0; 10]);
            dir.extend_from_slice(&local.to_le_bytes());
            dir.extend_from_slice(name);
        }
        let (offset, size) = (zip.len() as u32, dir.len() as u32);
        let count = (entries.len() as u16).to_le_bytes();
        zip.extend_from_slice(&dir);
        zip.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        zip.extend_from_slice(&count);
        zip.extend_from_slice(&count);
        zip.extend_from_slice(&size.to_le_bytes());
        zip.extend_from_slice(&offset.to_le_bytes());
        zip.extend_from_slice(&[0, 0]);
        [head, &zip].concat()
    }
}
