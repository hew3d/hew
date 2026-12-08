// Test-only, and outside the determinism-critical kernel scope (kernel /
// inference / tessellate / mesh-heal): transcendentals here build the
// inputs and expectations of a native test, never a document a user keeps.
// Suppress the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! A smoothed object (Smooth level above zero) draws its outline in line
//! art: the silhouette of its curved surface, like a curved wall's. The
//! document path (`softrender::document_items`, which every line-drawing
//! caller uses) hands hlr the subdivided mesh, so the outline has to come
//! from that mesh.

mod common;

use common::*;
use hlr::{Item, Kind, LineDrawing, Options};

fn draw(items: &[softrender::DocumentItem], include_soft: bool) -> LineDrawing {
    let items: Vec<Item<'_>> = items
        .iter()
        .map(|i| Item {
            mesh: &i.mesh,
            pose: i.pose,
            sid: i.sid,
        })
        .collect();
    // Isometric, as the standard and selection line drawings use.
    let cam = parallel([10.5, -9.5, 10.5], [0.5, 0.5, 0.5], [0.0, 0.0, 1.0]);
    hlr::line_drawing(
        &items,
        &cam,
        &Options {
            include_soft,
            ..Default::default()
        },
    )
    .unwrap()
}

fn visible_len(d: &LineDrawing) -> f64 {
    total_len(d, Kind::Hard) + total_len(d, Kind::Silhouette) + total_len(d, Kind::Soft)
}

#[test]
fn a_smoothed_box_draws_its_outline() {
    for level in 1u8..=2 {
        let mut doc = kernel::Document::new();
        let (id, _) = box_mesh(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
        doc.set_smooth_level(id, level).unwrap();
        let items = softrender::document_items(&doc);
        assert_eq!(items.len(), 1);
        assert!(
            !items[0].mesh.cage_edge_positions.is_empty(),
            "the document path must hand over the smoothed mesh"
        );
        for include_soft in [false, true] {
            let d = draw(&items, include_soft);
            // The smoothed unit cube is a rounded blob a bit smaller than
            // the cube; its iso outline is a closed curve well over a
            // metre long (the cube's own iso outline is 6 × 0.816 m).
            let sil = total_len(&d, Kind::Silhouette);
            assert!(
                sil > 2.0,
                "level {level}, include_soft {include_soft}: silhouette length {sil:.3}, \
                 visible length {:.3}, {} segments",
                visible_len(&d),
                d.segs.len()
            );
        }
    }
}

/// The smoothed solid still hides what lies behind it; without an outline
/// that leaves an unexplained blank shape in the other object's lines.
#[test]
fn a_smoothed_box_in_front_of_a_slab_contributes_lines() {
    let mut doc = kernel::Document::new();
    box_mesh(&mut doc, -1.0, -1.0, 0.0, 2.0, 2.0, 0.05);
    let (cube, _) = box_mesh(&mut doc, 0.0, 0.0, 0.5, 1.0, 1.0, 1.5);
    doc.set_smooth_level(cube, 1).unwrap();
    let items = softrender::document_items(&doc);
    assert_eq!(items.len(), 2);
    let d = draw(&items, false);
    let sids: std::collections::BTreeSet<u64> = d.segs.iter().map(|s| s.sid).collect();
    assert_eq!(
        sids.len(),
        2,
        "both visible solids must contribute lines; drawn sids {sids:?}"
    );
}
