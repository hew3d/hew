//! A `.skp` whose component definition places itself.
//!
//! SketchUp cannot make such a file, so one only arrives damaged or
//! hostile. Opening it must end, in bounded memory, with the repeating
//! placements left out and reported once; it is never refused.
//!
//! This test binary caps the memory the process may hold, so a run that
//! expands the self-placement into an exponential tree aborts with a
//! failed allocation instead of exhausting the machine. The cap is far
//! above what opening any of the fixtures here needs.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use kernel::Document;
use skp_import::skpwright;

/// Live heap bytes the process may hold.
const CAP: usize = 1 << 30;

struct Capped;

static LIVE: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Capped {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size() > CAP {
            LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
            return std::ptr::null_mut();
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Capped = Capped;

fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
    .join("tests/fixtures")
    .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("fixture {} unreadable: {e}", path.display()))
}

/// `box-component-two-instances.skp` with `fan` more placements of its
/// component inside the component's own definition, in the 2026 container.
fn self_placing(fan: usize) -> Vec<u8> {
    let mut m = skpwright::Model::parse(&fixture("box-component-two-instances.skp")).unwrap();
    let defref = m
        .geometry
        .iter()
        .filter(|r| r.def_index.is_none())
        .flat_map(|r| r.placed.iter())
        .map(|p| p.defref)
        .chain(m.instances.iter().map(|i| i.defref))
        .next()
        .expect("the fixture places its component");
    let run = m
        .geometry
        .iter_mut()
        .find(|r| r.def_index == Some(defref as usize))
        .expect("the component's definition run");
    for k in 0..fan {
        let mut t = [0.0; 13];
        t[0] = 1.0;
        t[4] = 1.0;
        t[8] = 1.0;
        t[9] = 100.0 * (k as f64 + 1.0);
        t[12] = 1.0;
        run.placed.push(skpwright::PlacedInstance {
            pid: 5_000_000 + k as u32,
            defref,
            transform: t,
            ..skpwright::PlacedInstance::default()
        });
    }
    let env = skpwright::WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    };
    // The 2026 container: the stream writer leaves placements it does not
    // find in the source file's own records out.
    let bytes = skpwright::Document::from_model_with(&m, env)
        .and_then(|d| d.write())
        .expect("write");
    // The self-placements survive the write and read back.
    let back = skpwright::Model::parse(&bytes).expect("reparse");
    let selfs: usize = back
        .geometry
        .iter()
        .map(|r| {
            r.placed
                .iter()
                .filter(|p| r.def_index == Some(p.defref as usize))
                .count()
        })
        .sum();
    assert_eq!(selfs, fan, "the written file keeps the self-placements");
    bytes
}

/// Opening a self-placing file is not refused: the repeats (a definition
/// already on the placement path) are left out, with one warning that
/// says so, and the document expands to what the file holds without them.
fn opens_with_the_repeats_left_out(fan: usize) {
    let baseline = {
        let out = skp_import::import(&self_placing(0)).expect("the file without repeats opens");
        let mut d = Document::new();
        d.ingest(out.scene, out.textures_missing).unwrap();
        d.expanded_total()
    };
    let out = skp_import::import(&self_placing(fan))
        .unwrap_or_else(|e| panic!("fan {fan}: a self-placing file was refused: {e}"));
    let warnings = out.warnings.clone();
    let mut d = Document::new();
    d.ingest(out.scene, out.textures_missing).unwrap();
    let said: Vec<&String> = warnings
        .iter()
        .filter(|w| w.contains("places itself"))
        .collect();
    assert_eq!(
        said.len(),
        1,
        "fan {fan}: one warning expected: {warnings:?}"
    );
    assert!(said[0].contains("left out"), "{said:?}");
    assert_eq!(
        d.expanded_total(),
        baseline,
        "fan {fan}: the repeats were reported left out, so they must not be in the document"
    );
}

#[test]
fn a_definition_placing_itself_twice_opens_in_bounded_memory() {
    opens_with_the_repeats_left_out(2);
}

#[test]
fn a_definition_placing_itself_once_is_reported() {
    opens_with_the_repeats_left_out(1);
}
