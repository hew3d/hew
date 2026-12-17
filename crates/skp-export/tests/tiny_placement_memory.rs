//! Choosing which placement of a definition to rebase its nested placements
//! through must not cost memory in proportion to the depth of the nest
//! times its size. A nest of definitions 60 deep, holding thousands of
//! pieces at the bottom, placed once very small and once at full size, must
//! read in about the memory the same file needs with both placements at
//! full size.
//!
//! The allocator of this test binary counts the peak of live bytes, so the
//! file holds this one test.
#![allow(clippy::disallowed_methods)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use kernel::{
    DefRecipe, Document, ImportNode, ImportScene, ImportSceneExtra, MeshRecipe, NO_MATERIAL,
    Point3, Transform, Vec3,
};
use skp_export::{Target, WriteEnv, export};

struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            let now = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(now, Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

const DEPTH: usize = 60;
const LEAVES: usize = 3000;

fn cube() -> MeshRecipe {
    let p = |i: f64, j: f64, k: f64| Point3::new(i * 0.01, j * 0.01, k * 0.01);
    MeshRecipe {
        name: "leaf".to_string(),
        positions: vec![
            p(0., 0., 0.),
            p(1., 0., 0.),
            p(1., 1., 0.),
            p(0., 1., 0.),
            p(0., 0., 1.),
            p(1., 0., 1.),
            p(1., 1., 1.),
            p(0., 1., 1.),
        ],
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![NO_MATERIAL; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

fn instance(def: usize, pose: Transform) -> ImportNode {
    ImportNode::Instance {
        def,
        pose,
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: None,
        material: None,
    }
}

/// "leaf" (a cube), "bottom" (LEAVES placements of it in a row), then
/// DEPTH levels each placing the one below once; the top is placed at
/// full size and then at `second`.
fn file(second: Transform) -> Vec<u8> {
    let mut defs = vec![
        DefRecipe::from_meshes(Some("leaf".to_string()), vec![cube()]),
        DefRecipe {
            name: Some("bottom".to_string()),
            children: (0..LEAVES)
                .map(|i| {
                    instance(
                        0,
                        Transform::translation(Vec3::new(0.02 * i as f64, 0.0, 0.0)),
                    )
                })
                .collect(),
            locked: false,
        },
    ];
    for level in 0..DEPTH {
        let below = defs.len() - 1;
        defs.push(DefRecipe {
            name: Some(format!("level {level}")),
            children: vec![instance(
                below,
                Transform::translation(Vec3::new(0.0, 0.1, 0.0)),
            )],
            locked: false,
        });
    }
    let top = defs.len() - 1;
    let scene = ImportScene {
        materials: Vec::new(),
        defs,
        roots: vec![instance(top, Transform::IDENTITY), instance(top, second)],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: ImportSceneExtra::default(),
    };
    let mut d = Document::new();
    d.ingest(scene, Vec::new()).unwrap();
    export(
        &d,
        Target::ByContent,
        WriteEnv {
            unix_time: 1_800_000_000,
            seed: 5,
        },
    )
    .unwrap()
    .bytes
}

/// The peak of live bytes while `bytes` is read, above what was live before.
fn import_peak(bytes: &[u8]) -> usize {
    let before = LIVE.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    let out = skp_import::import(bytes).unwrap();
    let peak = PEAK.load(Ordering::Relaxed) - before;
    drop(out);
    peak
}

#[test]
fn a_tiny_placement_of_a_deep_nest_reads_in_the_memory_of_a_full_size_one() {
    let plain = file(Transform::translation(Vec3::new(5.0, 0.0, 0.0)));
    let tiny = file(
        Transform::uniform_scale(1e-4).then(&Transform::translation(Vec3::new(5.0, 0.0, 0.0))),
    );
    let a = import_peak(&plain);
    let b = import_peak(&tiny);
    assert!(
        (b as f64) < 1.5 * a as f64,
        "full size: {} MB, with a tiny placement: {} MB",
        a >> 20,
        b >> 20
    );
}
