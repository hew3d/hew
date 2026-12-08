// Test-only, and outside the determinism-critical kernel scope (kernel /
// inference / tessellate / mesh-heal): transcendentals here build the
// inputs and expectations of a native test, never a document a user keeps.
// Suppress the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! In an isometric view of a cube the three hidden edges project exactly
//! onto the front faces' triangulation diagonals. Each must still be hidden
//! by the two coplanar triangles that share that diagonal, whatever the
//! rounding of the cube's position and size.

mod common;

use common::*;
use hlr::{Item, Kind, Options};
use kernel::Transform;

/// Visible and hidden length of an iso cube, in edge lengths.
fn iso(x: f64, y: f64, z: f64, s: f64) -> (f64, f64) {
    let mut doc = kernel::Document::new();
    let (_, m) = box_mesh(&mut doc, x, y, z, x + s, y + s, z + s);
    let c = [x + s / 2.0, y + s / 2.0, z + s / 2.0];
    let cam = parallel([c[0] + 10.0, c[1] - 10.0, c[2] + 10.0], c, [0.0, 0.0, 1.0]);
    let d = hlr::line_drawing(
        &[Item {
            mesh: &m,
            pose: Transform::IDENTITY,
            sid: 1,
        }],
        &cam,
        &Options {
            include_hidden: true,
            ..Default::default()
        },
    )
    .unwrap();
    let u = s * (2.0f64 / 3.0).sqrt();
    (
        total_len(&d, Kind::Hard) / u,
        total_len(&d, Kind::Hidden) / u,
    )
}

#[test]
fn an_iso_cube_hides_its_three_rear_edges_at_an_awkward_position() {
    let (v, h) = iso(-0.5316999999999998, -1.6048, 2.33961, 0.45941000000000004);
    assert!(
        (v - 9.0).abs() < 0.01 && (h - 3.0).abs() < 0.01,
        "visible {v} hidden {h} edge lengths, expected 9 and 3"
    );
}

/// Millimetre-rounded cubes, as users dimension them.
#[test]
fn iso_cubes_of_ordinary_dimensions_hide_three_rear_edges() {
    let mut rng: u64 = 987654321;
    let mut r = |n: u64| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng % n
    };
    let mut bad = Vec::new();
    for _ in 0..500 {
        let x = (r(10000) as f64 - 5000.0) / 1000.0;
        let y = (r(10000) as f64 - 5000.0) / 1000.0;
        let z = r(3000) as f64 / 1000.0;
        let s = (r(3000) + 50) as f64 / 1000.0;
        let (v, h) = iso(x, y, z, s);
        if (v - 9.0).abs() > 0.01 || (h - 3.0).abs() > 0.01 {
            bad.push(format!("x {x} y {y} z {z} s {s}: visible {v} hidden {h}"));
        }
    }
    assert!(
        bad.is_empty(),
        "{} of 500 wrong:\n{}",
        bad.len(),
        bad.join("\n")
    );
}
