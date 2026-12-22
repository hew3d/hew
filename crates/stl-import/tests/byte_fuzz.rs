//! Fuzz (DEVELOPMENT.md rule 3): corrupted fixtures and generated triangle
//! soups must never panic or hang the importer or `Document::ingest`, and
//! what they make must save and reopen.

mod fuzz_support;

use fuzz_support::{ingest_and_reopen, run_bounded};
use proptest::prelude::*;

const FIXTURES: &[&[u8]] = &[
    include_bytes!("fixtures/cube_ascii.stl"),
    include_bytes!("fixtures/cube_binary.stl"),
    include_bytes!("fixtures/cube_in_cavity_in_cube.stl"),
    include_bytes!("fixtures/cube_open.stl"),
    include_bytes!("fixtures/nested_cubes.stl"),
    include_bytes!("fixtures/octahedron_straddle.stl"),
    include_bytes!("fixtures/open_nested_in_solid.stl"),
    include_bytes!("fixtures/sliver_degenerate.stl"),
    include_bytes!("fixtures/solid_header_binary.stl"),
    include_bytes!("fixtures/two_cubes.stl"),
    include_bytes!("fixtures/two_hollow_parts.stl"),
];

fn drive(label: &str, bytes: Vec<u8>, unit_scale: f64) {
    let input = bytes.clone();
    let ((), panics) = run_bounded(label, &input, move || {
        if let Ok(out) = stl_import::import(&bytes, unit_scale, Some("fuzz")) {
            ingest_and_reopen(out.scene, out.missing);
        }
    });
    assert!(
        panics.is_empty(),
        "{label}: {panics:?} (scale {unit_scale:?})"
    );
}

/// The scales the app offers, plus ordinary extremes a script can pass.
/// Non-finite and astronomically large scales are left out.
fn unit_scale() -> impl Strategy<Value = f64> {
    prop_oneof![
        4 => prop::sample::select(vec![1.0, 0.001, 0.01, 0.0254, 0.3048]),
        1 => prop::sample::select(vec![0.0, -1.0, 1e-9, 1e-30, 1e6]),
    ]
}

/// A coordinate: mostly a coarse grid (so triangles share vertices), then
/// ordinary floats, then the extremes a binary STL can carry.
fn coord() -> impl Strategy<Value = f32> {
    prop_oneof![
        12 => (-3i32..=3).prop_map(|i| i as f32 * 10.0),
        4 => -100.0f32..100.0,
        1 => prop::sample::select(vec![
            -0.0f32, 1e-38, -1e-38, 1e-7, 1e-4, 1e4, 1e7, 1e19, 1e38, -1e38,
            f32::MAX, f32::INFINITY, f32::NEG_INFINITY, f32::NAN,
        ]),
    ]
}

type Tri = [[f32; 3]; 3];

/// A box as twelve outward triangles.
fn box_tris(lo: [f32; 3], size: [f32; 3]) -> Vec<Tri> {
    let p = |i: usize| {
        [
            lo[0] + if i & 1 == 1 { size[0] } else { 0.0 },
            lo[1] + if i & 2 == 2 { size[1] } else { 0.0 },
            lo[2] + if i & 4 == 4 { size[2] } else { 0.0 },
        ]
    };
    [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ]
    .iter()
    .flat_map(|q| [[p(q[0]), p(q[1]), p(q[2])], [p(q[0]), p(q[2]), p(q[3])]])
    .collect()
}

/// Random triangles over a small vertex pool (shared edges, fins, repeats,
/// degenerates) plus boxes that nest, touch, overlap, flip and lose faces.
fn soup() -> impl Strategy<Value = Vec<Tri>> {
    let pool = prop::collection::vec(prop::array::uniform3(coord()), 3..10);
    let loose = (
        pool,
        prop::collection::vec(prop::array::uniform3(any::<u8>()), 0..24),
    )
        .prop_map(|(pool, idx)| {
            idx.iter()
                .map(|t| t.map(|i| pool[i as usize % pool.len()]))
                .collect::<Vec<Tri>>()
        });
    let cube = (
        prop::array::uniform3((-3i32..=3).prop_map(|i| i as f32 * 5.0)),
        prop::array::uniform3(prop::sample::select(vec![
            5.0f32, 10.0, 20.0, 40.0, 0.001, 1e-5, -10.0, 0.0,
        ])),
        any::<bool>(),
        prop::collection::vec(any::<u8>(), 0..3),
    )
        .prop_map(|(lo, size, flip, edits)| {
            let mut t = box_tris(lo, size);
            if flip {
                for tri in &mut t {
                    tri.swap(1, 2);
                }
            }
            for e in edits {
                let i = (e as usize / 4) % t.len();
                match e % 4 {
                    0 => {
                        t.remove(i);
                    }
                    1 => t.push(t[i]),
                    2 => t[i].swap(0, 1),
                    _ => t[i][0] = t[i][1],
                }
            }
            t
        });
    // Concentric shells with free windings, and copies sharing an edge or a
    // face, which the importer splits into pieces.
    let nest = (
        prop::collection::vec((0u8..20, any::<bool>()), 0..5),
        prop::collection::vec(prop::array::uniform3(-1i8..=1), 0..4),
    )
        .prop_map(|(shells, shifts)| {
            let mut out = Vec::new();
            for (inset, flip) in shells {
                let d = inset as f32;
                let mut t = box_tris([d, d, d], [40.0 - 2.0 * d; 3]);
                if flip {
                    for tri in &mut t {
                        tri.swap(1, 2);
                    }
                }
                out.extend(t);
            }
            for s in shifts {
                let lo = s.map(|v| 40.0 + 10.0 * f32::from(v));
                out.extend(box_tris(lo, [10.0; 3]));
            }
            out
        });
    (prop::collection::vec(cube, 0..5), loose, nest).prop_map(|(cubes, loose, nest)| {
        cubes
            .into_iter()
            .flatten()
            .chain(loose)
            .chain(nest)
            .collect()
    })
}

fn binary_stl(tris: &[Tri], declared: u32) -> Vec<u8> {
    let mut out = vec![0u8; 80];
    out.extend_from_slice(&declared.to_le_bytes());
    for t in tris {
        out.extend_from_slice(&[0u8; 12]);
        for v in t {
            for c in v {
                out.extend_from_slice(&c.to_le_bytes());
            }
        }
        out.extend_from_slice(&[0u8; 2]);
    }
    out
}

fn ascii_stl(tris: &[Tri]) -> Vec<u8> {
    let mut s = String::from("solid fuzz\n");
    for t in tris {
        s.push_str("facet normal 0 0 0\nouter loop\n");
        for v in t {
            s.push_str(&format!("vertex {:e} {:e} {:e}\n", v[0], v[1], v[2]));
        }
        s.push_str("endloop\nendfacet\n");
    }
    s.push_str("endsolid fuzz\n");
    s.into_bytes()
}

proptest! {
    #[test]
    fn mutated_stl_never_panics(
        seed in 0..FIXTURES.len(),
        mutations in prop::collection::vec((any::<usize>(), any::<u8>()), 1..48),
        truncate in prop::option::of(any::<usize>()),
        unit_scale in unit_scale(),
    ) {
        let mut bytes = FIXTURES[seed].to_vec();
        for &(pos, val) in &mutations {
            let i = pos % bytes.len();
            bytes[i] = val;
        }
        if let Some(t) = truncate {
            bytes.truncate(t % (bytes.len() + 1));
        }
        drive("stl-mutated", bytes, unit_scale);
    }

    #[test]
    fn triangle_soup_never_panics(
        tris in soup(),
        ascii in any::<bool>(),
        declared in prop::option::weighted(0.1, any::<u32>()),
        unit_scale in unit_scale(),
    ) {
        let bytes = if ascii {
            ascii_stl(&tris)
        } else {
            binary_stl(&tris, declared.unwrap_or(tris.len() as u32))
        };
        drive("stl-soup", bytes, unit_scale);
    }
}
