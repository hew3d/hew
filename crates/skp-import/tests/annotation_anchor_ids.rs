//! A SketchUp file can hold one persistent id in two geometry lists. A
//! dimension's anchor that names such an id, with no path, is resolved in
//! the list the dimension itself belongs to (where SketchUp resolves it,
//! and where a save writes it); when that list does not hold the id, the
//! anchor stays unresolved and the dimension is left in the file.

use skpwright::{Anchor, Dimension, Model, Release, StreamDocument};

fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
    .join("tests/fixtures")
    .join(name);
    std::fs::read(path).unwrap()
}

fn edge_anchor(pid: u32) -> Anchor {
    Anchor {
        kind: 4,
        entity: Some(pid),
        ..Default::default()
    }
}

/// The writer keeps an id only while it is free, so a file that holds one
/// id in two lists is made by giving each holder its own marker id and
/// patching the markers' bytes to the shared id afterward.
const SHARED: u32 = 0x00ab_cde0;
const MARK_1: u32 = 0x00ab_cde1;
const MARK_2: u32 = 0x00ab_cde2;

/// box-component.skp with a dimension in the box component's definition
/// from the midpoint of one of its edges to the midpoint of another, whose
/// id, `SHARED`, the other component's list also holds.
fn with_shared_id() -> Vec<u8> {
    let mut m = Model::parse(&fixture("box-component.skp")).unwrap();
    let own = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_some() && r.mesh.edges.len() == 12)
        .unwrap();
    let other = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_some() && r.mesh.edges.len() > 12)
        .unwrap();
    let start = m.geometry[own].mesh.edges[0].pid;
    m.geometry[own].mesh.edges[1].pid = MARK_1;
    m.geometry[other].mesh.edges[0].pid = MARK_2;
    m.texts.clear();
    m.dimensions = vec![Dimension {
        def_index: m.geometry[own].def_index,
        start: edge_anchor(start),
        end: edge_anchor(MARK_1),
        normal: [0.0, 0.0, 1.0],
        x_axis: [1.0, 0.0, 0.0],
        offset_m: 0.1,
        variant: 0,
        ..Default::default()
    }];
    let mut bytes = StreamDocument::from_model(&m, Release::R2017)
        .unwrap()
        .write();
    for mark in [MARK_1, MARK_2] {
        let (from, to) = (mark.to_le_bytes(), SHARED.to_le_bytes());
        let mut hits = 0;
        for i in 0..bytes.len().saturating_sub(3) {
            if bytes[i..i + 4] == from {
                bytes[i..i + 4].copy_from_slice(&to);
                hits += 1;
            }
        }
        assert!(hits >= 1, "the marker id {mark:#x} is in the bytes");
    }
    bytes
}

fn made_and_left(bytes: &[u8]) -> (usize, bool) {
    let out = skp_import::import(bytes).unwrap();
    let made = out
        .scene
        .extra
        .annotations
        .iter()
        .filter(|a| matches!(a, kernel::Annotation::LinearDimension { .. }))
        .count();
    let left = out.warnings.iter().any(|w| w.contains("left out"));
    (made, left)
}

fn holders(bytes: &[u8]) -> usize {
    Model::parse(bytes)
        .unwrap()
        .geometry
        .iter()
        .filter(|r| r.mesh.edges.iter().any(|e| e.pid == SHARED))
        .count()
}

#[test]
fn an_anchor_id_held_by_two_lists_resolves_in_the_dimensions_own() {
    let bytes = with_shared_id();
    assert_eq!(
        holders(&bytes),
        2,
        "the id is in the box's list and another"
    );
    assert_eq!(made_and_left(&bytes), (1, false), "the dimension is made");
}
