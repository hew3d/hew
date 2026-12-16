//! The sweep's comparison builds a definition's digest once
//! and shares it among the placements, so its memory does not grow with
//! placements times the definition's size.
//!
//! One test, alone in its binary: the allocator counts the whole process.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use common::sweep::compare;
use kernel::{Document, NodeId, Plane, Point3, Transform, Vec3};

struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every request goes to `System` unchanged; the counters only watch.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            let now = LIVE.fetch_add(layout.size(), SeqCst) + layout.size();
            PEAK.fetch_max(now, SeqCst);
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) };
        LIVE.fetch_sub(layout.size(), SeqCst);
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// A 200-sided prism, made a component and placed `placements` times.
fn prisms(placements: usize) -> Document {
    const SIDES: usize = 200;
    let mut doc = Document::new();
    let ground = Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let s = doc.add_sketch(ground);
    let corner = |i: usize| {
        let a = std::f64::consts::TAU * (i % SIDES) as f64 / SIDES as f64;
        Point3::new(5.0 * kernel::trig::cos(a), 5.0 * kernel::trig::sin(a), 0.0)
    };
    let sk = doc.sketch_mut(s).unwrap();
    for i in 0..SIDES {
        sk.add_segment(corner(i), corner(i + 1)).unwrap();
    }
    let region = doc.extrudable_regions(s).unwrap()[0];
    let o = doc.extrude_region(s, region, 1.0).unwrap().0;
    let (def, _, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    for i in 1..placements {
        let pose = Transform::translation(Vec3::new(20.0 * i as f64, 0.0, 0.0));
        doc.place_instance(def, pose).unwrap();
    }
    doc
}

/// The most the heap grew while comparing `doc` with a copy of itself.
fn peak_of_comparing(doc: &Document) -> usize {
    let copy = doc.clone();
    let start = LIVE.load(SeqCst);
    PEAK.store(start, SeqCst);
    let differences = compare(doc, &copy);
    assert!(differences.is_empty(), "{differences:#?}");
    PEAK.load(SeqCst) - start
}

#[test]
fn comparing_holds_one_digest_of_a_definition_however_often_it_is_placed() {
    let (few, many) = (prisms(2), prisms(100));
    let (few, many) = (peak_of_comparing(&few), peak_of_comparing(&many));
    assert!(
        many < few * 5,
        "50 times the placements took {} times the memory ({few} to {many} bytes)",
        many / few.max(1)
    );
}
