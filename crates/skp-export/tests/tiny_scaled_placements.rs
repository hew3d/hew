//! A component definition whose placement, composed through its parents, has
//! a very small uniform scale must keep its nested placements when a `.skp`
//! is read. A rotation times a scale of 1e-6 is a perfectly invertible
//! matrix, but its determinant is 1e-18.
//!
//! Hew writes each Object of a definition as a nested group placement, so an
//! export of such a definition reads back with no members at all (the case
//! in the corpus file `kossel_360_v1.skp`, "USB port (type b)").
#![allow(clippy::disallowed_methods)]

mod common;

use kernel::{
    DefRecipe, Document, ImportNode, ImportScene, ImportSceneExtra, MeshRecipe, NO_MATERIAL,
    Point3, Transform,
};
use skp_export::{WriteEnv, export};

const ENV: WriteEnv = WriteEnv {
    unix_time: 1_800_000_000,
    seed: 5,
};

/// A cube of side `s` metres with a corner at `x`.
fn cube(x: f64, s: f64) -> MeshRecipe {
    let p = |i: f64, j: f64, k: f64| Point3::new(x + i * s, j * s, k * s);
    MeshRecipe {
        name: "cube".to_string(),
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

fn instance(def: usize, scale: f64) -> ImportNode {
    ImportNode::Instance {
        def,
        pose: Transform::uniform_scale(scale),
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: None,
        material: None,
    }
}

/// "part" (two solids drawn 1000 times size) placed in "board" at `scale`,
/// and "board" placed in the model at `scale`.
fn doc(scale: f64) -> Document {
    let side = 0.001 / (scale * scale);
    let scene = ImportScene {
        materials: Vec::new(),
        defs: vec![
            DefRecipe::from_meshes(
                Some("part".to_string()),
                vec![cube(0.0, side), cube(2.0 * side, side)],
            ),
            DefRecipe {
                name: Some("board".to_string()),
                children: vec![instance(0, scale)],
                locked: false,
            },
        ],
        roots: vec![instance(1, scale)],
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
    d
}

/// The number of members of "part", or `None` when "board" or "part" is
/// no longer placed.
fn part_members(d: &Document) -> Option<usize> {
    let placed = |nodes: Vec<kernel::NodeId>| {
        nodes.into_iter().find_map(|n| match n {
            kernel::NodeId::Instance(i) => d.instance_def(i),
            _ => None,
        })
    };
    let board = placed(d.top_level_nodes())?;
    let part = placed(d.def_member_nodes(board)?)?;
    Some(d.def_member_nodes(part)?.len())
}

fn round_trip(scale: f64) {
    let d = doc(scale);
    assert_eq!(part_members(&d), Some(2), "the document as built");
    for t in common::all_targets() {
        let bytes = export(&d, t, ENV).unwrap().bytes;
        let warnings = skp_import::import(&bytes).unwrap().warnings;
        let (back, _, _) = common::sweep::open(&bytes).unwrap();
        assert_eq!(
            part_members(&back),
            Some(2),
            "{t:?} scale {scale}: {warnings:?}"
        );
    }
}

/// Control: composed scale 1e-2, determinant 1e-6.
#[test]
fn nested_members_survive_at_a_moderate_scale() {
    round_trip(0.1);
}

/// Composed scale 1e-6, determinant 1e-18.
#[test]
fn nested_members_survive_at_a_tiny_composed_scale() {
    round_trip(0.001);
}

/// The corpus file itself; skipped when the corpus is absent.
#[test]
fn kossel_usb_port_keeps_its_solids_through_an_export() {
    let Some(root) = std::env::var_os("HEW_SKP_CORPUS") else {
        return;
    };
    let path = std::path::Path::new(&root).join(
        "ia-thingiverse/thingiverse-2704002/Kossel_360__Delta_Printer__2704002.zip/files/kossel_360_v1.skp",
    );
    let Ok(bytes) = std::fs::read(path) else {
        return;
    };
    let (d, _, _) = common::sweep::open(&bytes).unwrap();
    let out = export(&d, skp_export::target_of(&bytes), ENV).unwrap();
    let dropped: Vec<String> = skp_import::import(&out.bytes)
        .unwrap()
        .warnings
        .into_iter()
        .filter(|w| w.contains("singular placement matrix"))
        .collect();
    assert!(dropped.is_empty(), "{dropped:?}");
}
