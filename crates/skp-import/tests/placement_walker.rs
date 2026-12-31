//! Specs for the importer's own walk of a file's placement graph.
//!
//! Hew reads the placements itself instead of taking the tree that
//! `skpwright::Model::scene` builds, so that:
//!
//! - a definition already on the current placement path is the repeat: it
//!   is dropped and counted, with one warning, and the file still opens;
//! - nesting has no depth cap (about a thousand levels open, with no stack
//!   overflow);
//! - placements are counted as the kernel counts them (one per node that
//!   carries geometry, none for a pure container), so a file Hew saved
//!   reopens whenever the kernel accepted the document;
//! - only a valid (acyclic) file wider than
//!   [`kernel::MAX_EXPANDED_PLACEMENTS`] is refused, with
//!   `SkpError::TooManyPlacements`, before anything is allocated for it;
//! - a placement whose weight (`transform[12]`) is not 1 opens at the size
//!   SketchUp shows it.
//!
//! Like `self_placing_definitions`, this binary caps the memory the process
//! may hold, so a run that expands a graph into an exponential tree aborts
//! on a failed allocation instead of exhausting the machine.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use kernel::{Document, MAX_EXPANDED_PLACEMENTS};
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

fn env() -> skpwright::WriteEnv {
    skpwright::WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

/// Writes `m` in the 2026 container, which keeps every placement the model
/// lists (the stream writer keeps only those its source file recorded).
fn write(m: &skpwright::Model) -> Vec<u8> {
    skpwright::Document::from_model_with(m, env())
        .and_then(|d| d.write())
        .expect("write")
}

fn identity() -> [f64; 13] {
    let mut t = [0.0; 13];
    t[0] = 1.0;
    t[4] = 1.0;
    t[8] = 1.0;
    t[12] = 1.0;
    t
}

/// What opening a file gave: the warnings and the Objects in the document.
struct Opened {
    warnings: Vec<String>,
    objects: usize,
    /// Placements the document expands to (what the kernel counts).
    expanded: usize,
    doc: Document,
}

fn open(bytes: &[u8]) -> Opened {
    let out = skp_import::import(bytes).unwrap_or_else(|e| panic!("the file was refused: {e}"));
    let warnings = out.warnings.clone();
    let mut doc = Document::new();
    let (report, _) = doc
        .ingest(out.scene, out.textures_missing)
        .unwrap_or_else(|e| panic!("the kernel refused what the importer built: {e}"));
    assert!(
        report.skipped.is_empty(),
        "the kernel skipped {} parts",
        report.skipped.len()
    );
    Opened {
        warnings,
        objects: doc.live_object_ids().len(),
        expanded: doc.expanded_total(),
        doc,
    }
}

fn self_warnings(w: &[String]) -> Vec<&String> {
    w.iter().filter(|w| w.contains("places itself")).collect()
}

/// A new definition `d` (run, definition record and link) cloned from the
/// run at `from`, holding no geometry and placing `child` once. A pure
/// container.
fn add_container(
    m: &mut skpwright::Model,
    from: usize,
    d: u32,
    name: String,
    children: &[u32],
    group: bool,
) {
    let mut run = m.geometry[from].clone();
    run.mesh = Default::default();
    run.def_index = Some(d as usize);
    run.placed = children
        .iter()
        .enumerate()
        .map(|(k, &child)| skpwright::PlacedInstance {
            pid: 6_000_000 + d * 4_000 + k as u32,
            defref: child,
            transform: identity(),
            is_group: group,
            ..skpwright::PlacedInstance::default()
        })
        .collect();
    m.geometry.push(run);
    let mut def = m.definitions[0].clone();
    def.name = name;
    def.guid = String::new();
    def.map_index = Some(d as usize);
    m.definitions.push(def);
    m.definition_links.push((d, m.definitions.len() - 1));
}

/// `box-group.skp` with its one box group wrapped in `n` more groups, each
/// holding no geometry of its own: the box sits `n + 1` levels down.
fn nested_groups(n: usize) -> Vec<u8> {
    let mut m = skpwright::Model::parse(&fixture("box-group.skp")).unwrap();
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    let mut prev = m.geometry[root].placed[0].defref;
    for k in 0..n {
        let d = 1000 + k as u32;
        add_container(&mut m, 0, d, format!("Level {k}"), &[prev], true);
        prev = d;
    }
    m.geometry[root].placed[0].defref = prev;
    write(&m)
}

/// Placements of the box component `fan` times inside its own definition.
fn self_placing_component(fan: usize) -> Vec<u8> {
    let mut m = skpwright::Model::parse(&fixture("box-component-two-instances.skp")).unwrap();
    let defref = m
        .geometry
        .iter()
        .find_map(|r| r.placed.first())
        .unwrap()
        .defref;
    let run = m
        .geometry
        .iter_mut()
        .find(|r| r.def_index == Some(defref as usize))
        .unwrap();
    for k in 0..fan {
        run.placed.push(skpwright::PlacedInstance {
            pid: 5_000_000 + k as u32,
            defref,
            transform: identity(),
            ..skpwright::PlacedInstance::default()
        });
    }
    write(&m)
}

/// A definition that places itself drops the repeat and opens, with ONE
/// warning, however many top-level placements reach it and however many
/// times it repeats. What opens is what the file holds without the repeats.
///
/// Fails now: with two self-placements the pre-count refuses the file
/// (`TooManyPlacements`).
#[test]
fn a_component_placing_itself_twice_opens_with_the_repeats_left_out() {
    let baseline = open(&self_placing_component(0));
    let got = open(&self_placing_component(2));
    assert_eq!(
        self_warnings(&got.warnings).len(),
        1,
        "exactly one warning for the self-placement: {:?}",
        got.warnings
    );
    assert!(
        self_warnings(&got.warnings)[0].contains("left out"),
        "{:?}",
        got.warnings
    );
    assert_eq!(
        got.expanded, baseline.expanded,
        "the repeating copies are left out, nothing else changes"
    );
    assert_eq!(got.objects, baseline.objects);
    assert_eq!(
        got.doc.instance_ids().len(),
        baseline.doc.instance_ids().len()
    );
}

/// The same for a group that places itself once (R-F12): the warning says
/// the repeat was left out, and it is not in the document.
///
/// Fails now: the warning is there but the repeat opens anyway (the Object
/// count grows with the 64-deep chain `scene()` builds).
#[test]
fn a_group_placing_itself_leaves_its_repeat_out_as_reported() {
    let baseline = skpwright::Model::parse(&fixture("box-group.skp")).unwrap();
    let before = open(&write(&baseline)).objects;
    let mut m = baseline;
    let defref = m
        .geometry
        .iter()
        .find_map(|r| r.placed.first())
        .unwrap()
        .defref;
    let run = m
        .geometry
        .iter_mut()
        .find(|r| r.def_index == Some(defref as usize))
        .unwrap();
    let mut t = identity();
    t[9] = 100.0;
    run.placed.push(skpwright::PlacedInstance {
        pid: 5_000_000,
        defref,
        transform: t,
        is_group: true,
        ..skpwright::PlacedInstance::default()
    });
    let got = open(&write(&m));
    assert_eq!(self_warnings(&got.warnings).len(), 1, "{:?}", got.warnings);
    assert_eq!(
        got.objects, before,
        "the repeat was reported left out, so it must not be in the document"
    );
}

/// Nesting has no depth cap: a box 71 levels down opens whole. The reader
/// used to stop at 64 and drop what lay below, with a warning.
///
/// Fails now: no Object comes back (0 of 1), with the depth warning.
#[test]
fn a_box_grouped_seventy_deep_opens_whole() {
    let got = open(&nested_groups(70));
    assert_eq!(got.objects, 1, "warnings: {:?}", got.warnings);
    assert!(
        got.warnings.iter().all(|w| !w.contains("deep")),
        "nothing is left out, so nothing is reported: {:?}",
        got.warnings
    );
}

/// About a thousand levels open too, and on the test thread's ordinary
/// stack: neither the walk nor the kernel's ingest recurses per level on
/// the stack in a way that overflows.
///
/// Fails now: no Object comes back (0 of 1).
#[test]
fn a_box_grouped_a_thousand_deep_opens_without_overflowing_the_stack() {
    let got = open(&nested_groups(1000));
    assert_eq!(got.objects, 1, "warnings: {:?}", got.warnings);
}

/// A leaf group (geometry) under a pure container, `per` containers under
/// each of `rows` top-level placements of a wide definition: the shape of
/// a Hew-saved file, where every Object is a group under an instance.
fn wide_file(rows: usize, per: usize) -> Vec<u8> {
    let mut m = skpwright::Model::parse(&fixture("box-group.skp")).unwrap();
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    let leaf = m.geometry[root].placed[0].defref; // the box group
    // X: a pure container placing the leaf once.
    add_container(&mut m, 0, 1000, "X".into(), &[leaf], true);
    // W: places X `per` times.
    add_container(&mut m, 0, 1001, "W".into(), &vec![1000; per], false);
    let mut top = m.geometry[root].placed[0].clone();
    top.defref = 1001;
    top.is_group = false;
    m.geometry[root].placed = (0..rows)
        .map(|k| {
            let mut p = top.clone();
            p.pid = 7_000_000 + k as u32;
            p
        })
        .collect();
    write(&m)
}

/// A document the kernel accepts (600,000 Objects) reopens although its
/// file holds more than a million nodes, because each Object is a group
/// under an instance (R-F6). Only nodes carrying geometry count.
///
/// Fails now: `TooManyPlacements`, from counting the pure containers.
#[test]
fn a_file_with_many_objects_reopens_when_the_kernel_accepts_it() {
    let bytes = wide_file(600, 1000);
    let out = skp_import::import(&bytes)
        .unwrap_or_else(|e| panic!("a file the kernel would accept was refused: {e}"));
    let mut d = Document::new();
    d.ingest(out.scene, out.textures_missing).unwrap();
    assert!(d.expanded_total() <= MAX_EXPANDED_PLACEMENTS);
    assert!(d.expanded_total() >= 600_000, "{}", d.expanded_total());
}

/// A valid file wider than the kernel's limit keeps its refusal (the one
/// that remains), reached before any allocation for the expansion.
///
/// Passes today and must keep passing.
#[test]
fn a_valid_file_wider_than_the_kernel_limit_is_still_refused() {
    let bytes = wide_file(1002, 1000);
    match skp_import::import(&bytes) {
        Err(skp_import::SkpError::TooManyPlacements) => {}
        Err(e) => panic!("wrong refusal: {e}"),
        Ok(_) => panic!("{} placements opened", 1002 * 1000),
    }
}

/// A placement with weight 0.5 (`transform[12]`) is twice as large (S-F18).
///
/// Fails now: the weight is ignored and the instance opens at unit size
/// (determinant 1, not 8).
#[test]
fn a_weighted_placement_opens_at_its_real_size() {
    let mut m = skpwright::Model::parse(&fixture("box-component-two-instances.skp")).unwrap();
    let pid = m.instances[0].pid;
    m.instances[0].transform[12] = 0.5;
    for r in &mut m.geometry {
        for p in &mut r.placed {
            if p.pid == pid {
                p.transform[12] = 0.5;
            }
        }
    }
    let got = open(&write(&m));
    let dets: Vec<f64> = got
        .doc
        .instance_ids()
        .into_iter()
        .map(|i| got.doc.instance_pose(i).unwrap().determinant())
        .collect();
    assert!(
        dets.iter().any(|d| (d - 8.0).abs() < 1e-6),
        "weight 0.5 (twice the size) ignored: determinants {dets:?}"
    );
}

/// In a cyclic file a placement is left out because its definition is
/// above it on its own path, not because a walk met it first. D places B
/// then C; B places C and C places B. Under D, B holds C (which would place
/// B again: that is the repeat), and C holds B (which would place C again).
///
/// Fails now: C, met first inside B, is memoized with its B left out, so
/// the second C under D holds nothing.
#[test]
fn a_repeat_is_left_out_by_its_own_path_not_by_discovery_order() {
    let mut m = skpwright::Model::parse(&fixture("box-component-two-instances.skp")).unwrap();
    let d = m
        .geometry
        .iter()
        .find_map(|r| r.placed.first())
        .unwrap()
        .defref;
    let from = m
        .geometry
        .iter()
        .position(|r| r.def_index == Some(d as usize))
        .unwrap();
    add_container(&mut m, from, 1000, "B".into(), &[1001], false);
    add_container(&mut m, from, 1001, "C".into(), &[1000], false);
    let run = m
        .geometry
        .iter_mut()
        .find(|r| r.def_index == Some(d as usize))
        .unwrap();
    for (k, defref) in [1000u32, 1001].into_iter().enumerate() {
        run.placed.push(skpwright::PlacedInstance {
            pid: 5_000_000 + k as u32,
            defref,
            transform: identity(),
            ..skpwright::PlacedInstance::default()
        });
    }
    let tree = skp_import::composed_scene(&m).expect("the file is small");
    let root = tree
        .iter()
        .find(|n| n.run == Some(from))
        .expect("a placement of D");
    let name = |n: &skpwright::Node| n.definition.clone().unwrap_or_default();
    // D -> [B, C]; B -> [C], C -> [B].
    let (b, c) = (&root.children[0], &root.children[1]);
    assert_eq!((name(b), name(c)), ("B".into(), "C".into()));
    assert_eq!(name(&b.children[0]), "C");
    assert_eq!(
        name(&b.children[0].children[0]),
        "",
        "B's C would place B again: left out"
    );
    assert_eq!(name(&c.children[0]), "B", "C holds B under D");
    assert_eq!(
        name(&c.children[0].children[0]),
        "",
        "C's B would place C again: left out"
    );
}

/// Definitions that all place each other: the paths through the cycle
/// multiply past any budget, so the repeats are left out as the walk meets
/// them. The tree composes in bounded work and memory; the file is never
/// refused (the warning is checked in the importer's own specs).
#[test]
fn definitions_all_placing_each_other_end_in_bounded_work() {
    let mut m = skpwright::Model::parse(&fixture("box-component-two-instances.skp")).unwrap();
    let d = m
        .geometry
        .iter()
        .find_map(|r| r.placed.first())
        .unwrap()
        .defref;
    let from = m
        .geometry
        .iter()
        .position(|r| r.def_index == Some(d as usize))
        .unwrap();
    let ids: Vec<u32> = (1000..1012).collect();
    for &id in &ids {
        let others: Vec<u32> = ids.iter().copied().filter(|&o| o != id).collect();
        add_container(&mut m, from, id, format!("K{id}"), &others, false);
    }
    m.geometry[from].placed.push(skpwright::PlacedInstance {
        pid: 5_000_000,
        defref: ids[0],
        transform: identity(),
        ..skpwright::PlacedInstance::default()
    });
    assert!(skp_import::composed_scene(&m).is_some());
}

/// A hidden placement opens as a live, user-hidden instance, and the
/// kernel counts it: the count the importer checks against the kernel's
/// limit includes it, so nothing is dropped before the count.
#[test]
fn a_hidden_placement_opens_and_counts_like_a_visible_one() {
    let baseline = open(&fixture("box-component-two-instances.skp"));
    let mut m = skpwright::Model::parse(&fixture("box-component-two-instances.skp")).unwrap();
    for i in m.instances.iter_mut() {
        i.hidden = Some(true);
    }
    let got = open(&write(&m));
    assert_eq!(
        got.doc.instance_ids().len(),
        baseline.doc.instance_ids().len()
    );
    assert_eq!(got.expanded, baseline.expanded);
    assert!(got.expanded > 0);
}
