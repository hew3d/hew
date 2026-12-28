// Test-only: transcendentals and disallowed methods build inputs here, never a
// document a user keeps.
#![allow(clippy::disallowed_methods)]

//! Drawn lines (sketch edges) in a line drawing: hidden by solids, left out
//! with their tag, group or placement, and never drawn twice.

mod common;

use common::*;
use hlr::drawn::{DrawnLines, instance_lines, selection_lines, without_drawn_edges, world_lines};
use hlr::{Item, Kind, LineDrawing, Options};
use kernel::{Document, EntityRef, NodeId, Plane, Point3, RenderRoot, SketchId, Transform, Vec3};
use std::collections::BTreeSet;

fn line(doc: &mut Document, a: [f64; 3], b: [f64; 3]) -> SketchId {
    let plane = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, a[2]),
        Point3::new(1.0, 0.0, a[2]),
        Point3::new(0.0, 1.0, a[2]),
    ])
    .unwrap();
    let s = doc.add_sketch(plane);
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(Point3::new(a[0], a[1], a[2]), Point3::new(b[0], b[1], b[2]))
        .unwrap();
    s
}

fn top_view(items: &[Item]) -> LineDrawing {
    let cam = parallel([0.0, 0.0, 9.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    let opts = Options {
        include_hidden: true,
        ..Options::default()
    };
    hlr::line_drawing(items, &cam, &opts).unwrap()
}

#[test]
fn a_solid_hides_the_part_of_a_drawn_line_under_it() {
    let mut doc = Document::new();
    let (_, slab) = box_mesh(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 0.1);
    let s = line(&mut doc, [0.5, 0.5, 0.0], [2.5, 0.5, 0.0]);
    let sid = doc.sid_of(&EntityRef::Sketch(s)).unwrap();
    let lines = world_lines(&doc);
    let d = top_view(&[
        Item {
            mesh: &slab,
            pose: Transform::IDENTITY,
            sid: 0,
        },
        lines[0].as_item(),
    ]);
    let len = |kind| -> f64 {
        d.segs
            .iter()
            .filter(|q| q.sid == sid && q.kind == kind)
            .map(|q| (q.b[0] - q.a[0]).abs())
            .sum()
    };
    assert!((len(Kind::Hard) - 1.5).abs() < 1e-6, "{:?}", d.segs);
    assert!((len(Kind::Hidden) - 0.5).abs() < 1e-6, "{:?}", d.segs);
}

#[test]
fn a_line_drawn_into_a_hidden_group_is_left_out() {
    let mut doc = Document::new();
    let (slab, _) = box_mesh(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 0.1);
    let s = line(&mut doc, [0.0, 2.0, 0.0], [1.0, 2.0, 0.0]);
    let (group, _) = doc.group_nodes(&[NodeId::Object(slab)]).unwrap();
    doc.set_sketch_group(s, Some(group)).unwrap();
    assert_eq!(world_lines(&doc).len(), 1);
    doc.set_node_user_hidden(NodeId::Group(group), true);
    assert!(world_lines(&doc).is_empty());
}

#[test]
fn a_line_drawn_inside_a_component_shows_at_every_shown_placement() {
    let mut doc = Document::new();
    let (slab, _) = box_mesh(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 0.1);
    let (def, first, _) = doc.make_component(&[NodeId::Object(slab)]).unwrap();
    let plane = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .unwrap();
    let (s, _) = doc.begin_sketch_on_plane_in_instance(first, plane).unwrap();
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(Point3::new(0.0, 2.0, 0.0), Point3::new(1.0, 2.0, 0.0))
        .unwrap();
    let shift = Transform::translation(Vec3::new(5.0, 0.0, 0.0));
    let (second, _) = doc.place_instance(def, shift).unwrap();
    let sid = |i| doc.sid_of(&EntityRef::Instance(i)).unwrap();

    assert!(world_lines(&doc).is_empty(), "it is no world drawing");
    let all = instance_lines(&doc, &BTreeSet::new());
    let found: Vec<(u64, f64)> = all
        .iter()
        .map(|l| (l.sid, l.pose.apply_point(Point3::ORIGIN).x))
        .collect();
    assert_eq!(found, [(sid(first), 0.0), (sid(second), 5.0)]);
    let shown = instance_lines(&doc, &BTreeSet::from([first]));
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].sid, sid(second));

    let root = RenderRoot::Occurrence(doc.occurrence_at(&[], NodeId::Instance(second)).unwrap());
    let picked = selection_lines(&doc, &[root.clone(), root], &BTreeSet::new()).unwrap();
    assert_eq!(picked.len(), 1, "a root named twice is drawn once");
    assert_eq!(picked[0].sid, sid(second));
}

#[test]
fn an_edge_a_solid_already_draws_is_not_drawn_again() {
    let mut doc = Document::new();
    let (_, slab) = box_mesh(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, 0.1);
    line(&mut doc, [0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
    line(&mut doc, [0.0, 2.0, 0.0], [1.0, 2.0, 0.0]);
    let item = Item {
        mesh: &slab,
        pose: Transform::IDENTITY,
        sid: 0,
    };
    let kept: Vec<DrawnLines> = without_drawn_edges(world_lines(&doc), &[item]);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].mesh.edge_positions[1], 2.0);
}
