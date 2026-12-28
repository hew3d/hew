// Test-only: transcendentals and disallowed methods build inputs here, never a
// document a user keeps.
#![allow(clippy::disallowed_methods)]

//! With a bitmap to fall back to, models too large for a line drawing are
//! answered before the work starts, and the walk over the acceleration grid
//! keeps to the budget. Without one (an SVG export), neither refuses.

mod common;

use common::*;
use hlr::{HlrError, Item, MAX_TRIANGLES, Options};
use kernel::Transform;
use tessellate::{MaterialGroup, RenderMesh};

/// A mesh of the given triangles and no edges.
fn triangles(positions: Vec<f32>, indices: Vec<u32>) -> RenderMesh {
    let count = indices.len() as u32;
    RenderMesh {
        positions,
        indices,
        groups: vec![MaterialGroup {
            material: None,
            back: false,
            start: 0,
            count,
        }],
        ..RenderMesh::default()
    }
}

fn item(mesh: &RenderMesh, sid: u64) -> Item<'_> {
    Item {
        mesh,
        pose: Transform::IDENTITY,
        sid,
    }
}

/// A drawing with no bitmap to fall back to has no triangle limit: a model
/// over it is drawn, and the same model with a fallback is given up.
#[test]
fn a_model_over_the_triangle_limit_is_drawn_when_there_is_no_bitmap() {
    // 1,001 rows of 1,000 small separate triangles, one hard edge each row.
    let positions = (0..1_000u16)
        .flat_map(|k| {
            let x = f32::from(k);
            [x, 0.0, 0.0, x + 0.5, 0.0, 0.0, x, 0.5, 0.0]
        })
        .collect();
    let mut mesh = triangles(positions, (0..3_000).collect());
    mesh.edge_positions = vec![0.0, 0.0, 0.0, 0.5, 0.0, 0.0];
    let items: Vec<Item> = (0..1_001u32)
        .map(|k| Item {
            mesh: &mesh,
            pose: Transform::translation(kernel::Vec3::new(0.0, f64::from(k), 0.0)),
            sid: u64::from(k),
        })
        .collect();
    let cam = parallel([500.0, 500.0, 5.0], [500.0, 500.0, 0.0], [0.0, 1.0, 0.0]);
    let draw = |bitmap_fallback| {
        let opts = Options {
            bitmap_fallback,
            ..Options::default()
        };
        hlr::line_drawing(&items, &cam, &opts)
    };
    assert_eq!(draw(false).unwrap().segs.len(), 1_001);
    assert_eq!(
        draw(true),
        Err(HlrError::TooManyTriangles {
            triangles: 1_001_000,
            limit: MAX_TRIANGLES
        })
    );
}

/// The triangles are counted over every placement.
#[test]
fn a_model_over_the_triangle_limit_is_answered_by_its_count() {
    let mesh = triangles(
        vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
        [0u32, 1, 2].repeat(1_001),
    );
    let items: Vec<Item> = (0..1_000).map(|k| item(&mesh, k)).collect();
    let cam = parallel([0.5, 0.5, 5.0], [0.5, 0.5, 0.0], [0.0, 1.0, 0.0]);
    let opts = Options {
        budget: u64::MAX,
        bitmap_fallback: true,
        ..Options::default()
    };
    assert_eq!(
        hlr::line_drawing(&items, &cam, &opts),
        Err(HlrError::TooManyTriangles {
            triangles: 1_001_000,
            limit: MAX_TRIANGLES
        })
    );
}

/// Lines across empty cells test no pair, but reading the cells is work too.
/// It counts only where a bitmap can stand in for the drawing.
#[test]
fn reading_the_grid_counts_against_the_budget() {
    // Small triangles in two far corners: a 32 x 32 grid, empty between.
    let mut positions = Vec::new();
    for k in 0..4_000u16 {
        let at = if k % 2 == 0 { 0.0 } else { 9.99 };
        positions.extend([at, at, 0.0, at + 0.01, at, 0.0, at, at + 0.01, 0.0]);
    }
    let count = positions.len() as u32 / 3;
    let corners = triangles(positions, (0..count).collect());
    let mut lines = RenderMesh::default();
    for k in 0..200u16 {
        let y = 4.0 + f32::from(k) * 0.01;
        lines.edge_positions.extend([0.0, y, 1.0, 10.0, y, 1.0]);
    }
    let items = [item(&corners, 1), item(&lines, 2)];
    let cam = parallel([5.0, 5.0, 9.0], [5.0, 5.0, 0.0], [0.0, 1.0, 0.0]);
    let draw = |budget, bitmap_fallback| {
        let opts = Options {
            budget,
            bitmap_fallback,
            ..Options::default()
        };
        hlr::line_drawing(&items, &cam, &opts)
    };
    assert_eq!(draw(100_000, true).unwrap().segs.len(), 200);
    assert!(matches!(draw(100, true), Err(HlrError::TooComplex { .. })));
    assert_eq!(draw(100, false).unwrap().segs.len(), 200);
}

/// A drawing with no bitmap to fall back to is not refused for the tests of a
/// joint between two parts: it goes on without them, and only a pair counts.
#[test]
fn joint_tests_do_not_refuse_a_drawing_with_no_bitmap() {
    // 100 copies of a triangle on each side of x = 0, whose vertices on that
    // line do not match, and a line behind it just right of the left ones.
    let left = [0.0, -1.0, 0.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0];
    let right = [0.0, -1.1, 0.0, 1.0, 0.0, 0.0, 0.0, 1.1, 0.0];
    let positions = [left, right].concat().repeat(100);
    let panels = triangles(positions, (0..600).collect());
    let line = RenderMesh {
        edge_positions: vec![1e-7, -0.5, -1.0, 1e-7, 0.5, -1.0],
        ..RenderMesh::default()
    };
    let items = [item(&panels, 1), item(&line, 2)];
    let cam = parallel([0.0, 0.0, 5.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    let draw = |bitmap_fallback| {
        let opts = Options {
            budget: 200,
            bitmap_fallback,
            ..Options::default()
        };
        hlr::line_drawing(&items, &cam, &opts)
    };
    assert!(matches!(draw(true), Err(HlrError::TooComplex { .. })));
    assert_eq!(draw(false).unwrap().segs.len(), 0);
}

/// Drawn lines come on top of what the solids cost: with no bitmap to fall
/// back to, a budget that is just enough for the solids alone still is with
/// lines drawn, near them or far off, and the solids' own lines are the same.
#[test]
fn drawn_lines_do_not_use_up_the_budget_of_the_solids() {
    let mut panels = triangles(Vec::new(), Vec::new());
    for k in 0..400u16 {
        // Panels from 10 cm down to slivers, at three depths.
        let (x, y) = (f32::from(k % 20) * 0.1, f32::from(k / 20) * 0.1);
        let (w, z) = (0.1 / f32::from(1 + k % 7).powi(3), f32::from(k % 3));
        let t = [x, y, z, x + w, y, z, x, y + 0.15, z];
        panels.positions.extend(t);
        panels.edge_positions.extend(&t[..6]);
        panels.edge_positions.extend(&t[3..]);
    }
    panels.indices = (0..1_200).collect();
    panels.groups[0].count = 1_200;
    let mut lines = RenderMesh::default();
    for k in 0..50u16 {
        let y = f32::from(k) * 0.04 + 0.01;
        lines.edge_positions.extend([-0.5, y, -1.0, 2.5, y, -1.0]);
    }
    lines
        .edge_positions
        .extend([30.0, 0.0, 0.0, 60.0, 60.0, 0.0]);
    let alone = [item(&panels, 1)];
    let with_lines = [item(&panels, 1), item(&lines, 2)];
    let cam = parallel([1.0, 1.0, 9.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]);
    let draw = |items: &[Item], budget, bitmap_fallback| {
        let opts = Options {
            budget,
            bitmap_fallback,
            ..Options::default()
        };
        hlr::line_drawing(items, &cam, &opts)
    };
    let (mut under, mut enough) = (0u64, 1_000_000u64);
    while under + 1 < enough {
        let mid = (under + enough) / 2;
        match draw(&alone, mid, false) {
            Ok(_) => enough = mid,
            Err(_) => under = mid,
        }
    }
    let solids = draw(&alone, enough, false).unwrap().segs;
    let both = draw(&with_lines, enough, false).unwrap().segs;
    let of = |sid| both.iter().copied().filter(move |s| s.sid == sid);
    assert_eq!(of(1).collect::<Vec<_>>(), solids);
    assert!(of(2).count() > 50, "the lines are drawn, cut by the panels");
    // The solids alone still decide, and a print charges the lines too.
    assert!(draw(&with_lines, under, false).is_err());
    assert!(draw(&with_lines, enough, true).is_err());
}
