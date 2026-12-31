// Test-only: inputs are built with plain arithmetic, never a document a
// user keeps.
#![allow(clippy::disallowed_methods)]

//! The sketch regroup after an unchanged save (from a corpus run,
//! group "Sketch plane or sketch regroup": BC3_pipe_connector,
//! Starwars_Empire_case, Easy_Magnetic_Extruder_Access_Mod,
//! Step_Box_without_stand).
//!
//! A save back carries the file's loose edges with their coordinates
//! unchanged but in another order. What the importer builds from a
//! foreign list's loose edges (`free_edge_sketches` in `convert.rs`)
//! depends on that order, because
//!
//! * a welded curve takes the plane `fit_plane` builds from its first
//!   point, the point farthest from it and the point farthest from their
//!   line, and the curve counts as one planar sketch only if every point
//!   is then within `DRAWING_ON_PLANE` (1e-7 m) of that plane: a curve
//!   whose points wander by a little over 1e-7 m is one sketch in one
//!   order and one sketch per edge in another;
//! * any other edge joins "the first sketch holding both its ends within
//!   1e-7 m", so a chain whose height drifts by a few 1e-8 m per edge is
//!   cut into sketches at points that depend on which edge came first.
//!
//! The invariant: what a list's loose edges open as is a function of the
//! set of edges, not of their order in the file.

use kernel::Document;
use skp_import::skpwright::{Curve, Mesh, MeshEdge, Model, Release, StreamDocument};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("tests/fixtures")
        .join(name),
    )
    .unwrap()
}

/// A file whose root list is the given loose edges (vertex index pairs
/// into `vertices`, in that order), welded as one curve when `welded`.
fn file(vertices: &[[f64; 3]], edges: &[(u32, u32)], welded: bool) -> Vec<u8> {
    let mut m = Model::parse(&fixture("box.skp")).unwrap();
    let run = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    m.geometry[run].mesh = Mesh {
        vertices: vertices.to_vec(),
        edges: edges
            .iter()
            .map(|&(a, b)| MeshEdge {
                v0: a,
                v1: b,
                curve: welded.then_some(0),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    m.geometry[run].curves = if welded {
        vec![Curve {
            pid: 1,
            members: edges.len() as u32,
            arc: None,
        }]
    } else {
        Vec::new()
    };
    StreamDocument::from_model(&m, Release::R2017)
        .unwrap()
        .write()
}

/// The drawing a file opens as, order-free: each sketch as its sorted
/// segments (ends rounded to a nanometer, each segment's ends sorted).
fn opened(bytes: &[u8]) -> Vec<Vec<String>> {
    let out = skp_import::import(bytes).unwrap();
    let mut doc = Document::new();
    doc.ingest(out.scene, out.textures_missing).unwrap();
    let r = |x: f64| (x * 1e9).round() as i64;
    let mut sketches: Vec<Vec<String>> = doc
        .sketch_ids()
        .into_iter()
        .map(|id| {
            let sk = doc.sketch(id).unwrap();
            let mut segs: Vec<String> = sk
                .edges()
                .iter()
                .map(|(_, e)| {
                    let a = sk.vertices()[e.from].position;
                    let b = sk.vertices()[e.to].position;
                    let mut ends = [(r(a.x), r(a.y), r(a.z)), (r(b.x), r(b.y), r(b.z))];
                    ends.sort();
                    format!("{ends:?}")
                })
                .collect();
            segs.sort();
            segs
        })
        .collect();
    sketches.sort();
    sketches
}

/// The seven points of BC3_pipe_connector.skp's welded 6-edge arc (meters,
/// as the file has them). The arc is planar to 8.9e-8 m when its points are
/// taken from the end that makes `fit_plane` use 177, 225 and 90, and to
/// 1.5e-7 m when the file lists them from 225, 226 and 177.
const ARC: [[f64; 3]; 7] = [
    [
        0.002003058918123297,
        0.0020001129248958796,
        0.002006101114478662,
    ], // 0 (vertex 177)
    [
        0.0014854236785825598,
        0.0020682612835190533,
        0.0020043773678713847,
    ], // 1 (225)
    [
        0.001003063961325857,
        0.0022680621273698225,
        0.002002923383191286,
    ], // 2 (226)
    [
        0.0005888522478050975,
        0.0025858993707227125,
        0.0020016859556469735,
    ], // 3 (227)
    [
        0.00027101638177949887,
        0.003000112930694104,
        0.0020007494138806455,
    ], // 4 (228)
    [
        7.121635227010345e-5,
        0.0034824748376922196,
        0.002000177581665969,
    ], // 5 (229)
    [0.0, 0.0040000000000000036, 0.002], // 6 (90)
];

/// BC3_pipe_connector.skp: the source lists the arc's edges as 1-2, 0-1,
/// 2-3, ..., 5-6; the file Hew saves lists them 0-1, 1-2, ..., 5-6. The
/// source opens as six one-edge sketches and the save reopens as one
/// sketch of six edges.
#[test]
fn a_welded_arc_opens_the_same_in_any_edge_order() {
    let source = [(1, 2), (0, 1), (2, 3), (3, 4), (4, 5), (5, 6)];
    let saved = [(0, 1), (1, 2), (2, 3), (3, 4), (4, 5), (5, 6)];
    let a = opened(&file(&ARC, &source, true));
    let b = opened(&file(&ARC, &saved, true));
    assert_eq!(
        a.len(),
        b.len(),
        "the arc is {} sketch(es) in the source's order and {} in the saved order",
        a.len(),
        b.len()
    );
    assert_eq!(a, b);
}

/// Starwars_Empire_case.skp and Easy_Magnetic_Extruder_Access_Mod: an
/// unwelded run of edges whose height drifts 4e-8 m per edge (under the
/// 1e-7 m tolerance edge by edge, over it across the run) is cut into
/// sketches where the first edge listed puts the cuts.
#[test]
fn a_drifting_chain_opens_the_same_in_any_edge_order() {
    let vertices: Vec<[f64; 3]> = (0..8)
        .map(|i| [i as f64 * 1e-3, i as f64 * 0.3e-3, 6e-4 + i as f64 * 4e-8])
        .collect();
    let forward: Vec<(u32, u32)> = (0..7).map(|i| (i, i + 1)).collect();
    // From the middle outwards, as a save back lists a sketch's members.
    let middle = [(3, 4), (2, 3), (4, 5), (1, 2), (5, 6), (0, 1), (6, 7)];
    let a = opened(&file(&vertices, &forward, false));
    let b = opened(&file(&vertices, &middle, false));
    assert_eq!(
        a.len(),
        b.len(),
        "{} sketch(es) listed forward, {} listed from the middle",
        a.len(),
        b.len()
    );
    assert_eq!(a, b);
}
