//! The faceted plinth's top rim, rounded by the facet walk alone, with the
//! solve against the side surfaces turned off.
//!
//! The blend commands are Preview features, so the whole file is compiled
//! into a preview build only.
#![cfg(hew_preview)]

use kernel::topo::Object;

mod common;
use common::edge_reading::check_edge_classes;
use common::*;

/// How many edges the top rim has.
const RIM_EDGES: usize = 48;
/// How many facets the section of the round is drawn with.
const SEGMENTS: u32 = 6;

/// The plinth on its plate, before any round.
fn plinth() -> Object {
    let text = std::fs::read_to_string(corpus_dir().join("faceted-plinth-seam.json")).unwrap();
    let model: Model = serde_json::from_str(&text).unwrap();
    let s = Session::build(&model, "faceted-plinth-seam");
    let id = s
        .object(s.labels["joined"]["result"].as_str().unwrap())
        .expect("the plinth on its plate");
    s.doc.object(id).expect("the plinth").clone()
}

/// Asserts that the facet walk rounds the top rim at `radius` (meters) into
/// a valid solid whose every edge reads correct.
fn the_walk_rounds_the_rim(radius: f64) {
    let before = plinth();
    let top = |z: f64| (z - 0.0054).abs() < 1e-7;
    let edges: Vec<_> = before
        .edges()
        .keys()
        .filter(|&e| {
            let (p, q) = before.edge_endpoints(e).expect("a live edge");
            top(p.z) && top(q.z)
        })
        .collect();
    assert_eq!(edges.len(), RIM_EDGES, "rim edges");
    let spec = kernel::BlendSpec {
        edges,
        profile: kernel::BlendProfile::Round {
            radius,
            segments: SEGMENTS,
        },
        primary: None,
        corners: kernel::CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
        pick: None,
    };
    let after = match before.blend_edges_walk_only_for_test(&spec) {
        Ok((after, _)) => after,
        Err(e) => panic!("refused {e:?}"),
    };
    after.validate().expect("a valid solid");
    assert_eq!(
        check_edge_classes(&after, Some(&before), Some(radius)),
        None
    );
}

#[test]
#[ignore = "the facet walk refuses this rim: at a rim vertex with two valleys on one side \
            the station solve holds one valley pair and misses the third wall facet, and \
            two stations a few nanometers apart are not merged; \
            curves-fillet-followups, K9A"]
fn the_walk_rounds_the_rim_at_0_2mm() {
    the_walk_rounds_the_rim(0.0002);
}

#[test]
#[ignore = "the facet walk refuses this rim: at a rim vertex with two valleys on one side \
            the station solve holds one valley pair and misses the third wall facet, and \
            two stations a few nanometers apart are not merged; \
            curves-fillet-followups, K9A"]
fn the_walk_rounds_the_rim_at_0_5mm() {
    the_walk_rounds_the_rim(0.0005);
}

#[test]
#[ignore = "the facet walk refuses this rim: at a rim vertex with two valleys on one side \
            the station solve holds one valley pair and misses the third wall facet, and \
            two stations a few nanometers apart are not merged; \
            curves-fillet-followups, K9A"]
fn the_walk_rounds_the_rim_at_1mm() {
    the_walk_rounds_the_rim(0.001);
}
