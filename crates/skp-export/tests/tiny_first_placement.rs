//! A definition placed both very small and at full size is read from one
//! recipe shared by every placement. Its nested placements are rebased into
//! the definition's frame through the inverse of one placement's world pose,
//! and through a tiny one that inverse magnifies the rounding of world
//! coordinates by the inverse of the scale. The full-size placement's
//! contents must come back where the file has them whichever placement the
//! file lists first, and a placement that cannot be inverted at all must not
//! take the full-size one's contents with it.
#![allow(clippy::disallowed_methods)]

mod common;

use kernel::{
    DefRecipe, Document, ImportNode, ImportScene, ImportSceneExtra, MeshRecipe, NO_MATERIAL,
    NodeId, Point3, Transform, Vec3,
};
use skp_export::{Target, WriteEnv, export};

const ENV: WriteEnv = WriteEnv {
    unix_time: 1_800_000_000,
    seed: 5,
};

/// Where the full-size placement sits: a kilometre out, so world
/// coordinates round at about 1e-13 m.
const AT: f64 = 1000.0;

/// A cube of side 0.2 m with its low corner at `x`.
fn cube(x: f64) -> MeshRecipe {
    let s = 0.2;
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

/// The full-size pose.
fn full() -> Transform {
    Transform::translation(Vec3::new(AT, 0.0, 0.0))
}

/// "board": a cube of its own at x 0.3 and "part" (a cube at the origin)
/// placed at x 0.6. "board" is placed at `first`, then at full size.
fn doc(first: Transform) -> Document {
    let scene = ImportScene {
        materials: Vec::new(),
        defs: vec![
            DefRecipe::from_meshes(Some("part".to_string()), vec![cube(0.0)]),
            DefRecipe {
                name: Some("board".to_string()),
                children: vec![
                    ImportNode::Mesh(cube(0.3)),
                    instance(0, Transform::translation(Vec3::new(0.6, 0.0, 0.0))),
                ],
                locked: false,
            },
        ],
        roots: vec![instance(1, first), instance(1, full())],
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

/// The top-level placement whose pose keeps the unit x axis at length 1.
fn full_size_node(d: &Document) -> Option<NodeId> {
    d.top_level_nodes().into_iter().find(|&n| match n {
        NodeId::Instance(i) => d.instance_pose(i).is_some_and(|p| {
            (p.apply_vector(Vec3::new(1.0, 0.0, 0.0)).length() - 1.0).abs() < 1e-9
        }),
        _ => false,
    })
}

/// Rewrite the file's placements of "board" in the opposite order, so the
/// full-size one is listed first.
fn reversed(bytes: &[u8]) -> Vec<u8> {
    let mut m = skpwright::Model::parse(bytes).unwrap();
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    m.geometry[root].placed.reverse();
    write26(&m)
}

/// The run of the definition named `name`.
fn run_of(m: &skpwright::Model, name: &str) -> usize {
    let map = m
        .definitions
        .iter()
        .find(|d| d.name == name)
        .unwrap_or_else(|| panic!("no definition {name}"))
        .map_index;
    m.geometry.iter().position(|r| r.def_index == map).unwrap()
}

/// Drop Hew's own record from the file, so it reads as a foreign one, and
/// give "board" faces of its own (a copy of its cube's, which it also
/// keeps as a group), as a SketchUp component draws them.
fn foreign(bytes: &[u8]) -> Vec<u8> {
    let mut m = skpwright::Model::parse(bytes).unwrap();
    for a in &mut m.dictionaries {
        if a.owner == skpwright::Owner::Model {
            a.dictionaries.retain(|d| d.name != "hew");
        }
    }
    let board = run_of(&m, "board");
    let own = m.geometry[board]
        .placed
        .iter()
        .map(|p| p.defref as usize)
        .find_map(|map| {
            let ri = m.geometry.iter().position(|r| r.def_index == Some(map))?;
            let x = m.geometry[ri]
                .mesh
                .vertices
                .iter()
                .map(|v| v[0])
                .fold(f64::INFINITY, f64::min);
            (m.geometry[ri].mesh.faces.len() == 6 && x > 0.0).then_some(ri)
        })
        .expect("board's own cube");
    m.geometry[board].mesh = m.geometry[own].mesh.clone();
    write26(&m)
}

fn write26(m: &skpwright::Model) -> Vec<u8> {
    skpwright::Document::from_model_with(
        m,
        skpwright::WriteEnv {
            unix_time: 1_800_000_000,
            seed: 3,
        },
    )
    .unwrap()
    .write()
    .unwrap()
}

/// The world bounds of the full-size placement of "board" read back from
/// `bytes`, with the reader's warnings.
fn full_size_bounds(bytes: &[u8]) -> (Option<(Point3, Point3)>, Vec<String>) {
    let warnings = skp_import::import(bytes).unwrap().warnings;
    let (d, _, _) = common::sweep::open(bytes).unwrap();
    let b = full_size_node(&d).and_then(|n| d.world_bounds(&[n]));
    (b, warnings)
}

/// Why the full-size placement read from `bytes` is not where the file
/// has it, if it is not.
fn misplaced(bytes: &[u8], case: &str) -> Option<String> {
    let (b, warnings) = full_size_bounds(bytes);
    let Some((lo, hi)) = b else {
        return Some(format!("{case}: no full-size board: {warnings:?}"));
    };
    let want = (
        Point3::new(AT + 0.3, 0.0, 0.0),
        Point3::new(AT + 0.8, 0.2, 0.2),
    );
    ((lo - want.0).length() >= 1e-6 || (hi - want.1).length() >= 1e-6)
        .then(|| format!("{case}: full-size board at {lo:?}..{hi:?}, want {want:?}; {warnings:?}"))
}

/// "board" placed at uniform scale `s` a kilometre out, then at full size.
fn tiny_then_full(s: f64) -> Vec<u8> {
    let d = doc(Transform::uniform_scale(s).then(&full()));
    export(&d, Target::ByContent, ENV).unwrap().bytes
}

/// Every order and both kinds of file: the file as Hew writes it, with the
/// tiny placement listed first and last, and as a foreign file.
fn every_shape(bytes: &[u8], case: &str) -> Vec<String> {
    let f = foreign(bytes);
    [
        misplaced(bytes, &format!("{case}, tiny first")),
        misplaced(&reversed(bytes), &format!("{case}, full size first")),
        misplaced(&f, &format!("{case}, foreign, tiny first")),
        misplaced(&reversed(&f), &format!("{case}, foreign, full size first")),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Control: a scale the kernel inverts.
#[test]
fn a_small_first_placement_leaves_the_full_size_one_in_place() {
    let wrong = every_shape(&tiny_then_full(1e-3), "1e-3");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_tiny_first_placement_leaves_the_full_size_one_in_place() {
    let wrong: Vec<String> = [1e-9, 1e-11, 1e-12, 1e-14]
        .into_iter()
        .flat_map(|s| every_shape(&tiny_then_full(s), &format!("{s:e}")))
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A first placement flattened past inverting, (0.5, 0.5, 1e-13): the
/// full-size placement still has every nested piece, and nothing is
/// reported dropped, since the shared definition holds them all.
#[test]
fn a_singular_first_placement_leaves_the_full_size_one_whole() {
    let d = doc(Transform::scale(Vec3::new(0.5, 0.5, 1e-13)).then(&full()));
    let bytes = export(&d, Target::ByContent, ENV).unwrap().bytes;
    let mut wrong = every_shape(&bytes, "flattened");
    for b in [bytes.clone(), foreign(&bytes)] {
        let (_, warnings) = full_size_bounds(&b);
        if warnings
            .iter()
            .any(|w| w.contains("singular placement matrix"))
        {
            wrong.push(format!("reported dropped: {warnings:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
