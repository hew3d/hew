//! Specs for registering a `Document` into an `InferenceScene`
//! (`register_instance`, `register_solids`, `reregister_solids`,
//! `register_sketch`, `register_sketches`, `fresh_with_view_settings`) and
//! for `live_sketch_segments`.

use std::collections::BTreeSet;

use inference::{
    ApertureMode, FacePolicy, InferenceScene, PickRay, PickScope, SnapKind, SnapQuery, SnapWeights,
    live_sketch_segments,
};
use kernel::{
    CurveGeom, Document, InstanceId, NodeId, ObjectId, Plane, Point3, SketchCurveKind, SketchId,
    Transform, Vec3,
};

fn plane_at(z: f64) -> Plane {
    Plane::from_point_normal(Point3::new(0.0, 0.0, z), Vec3::new(0.0, 0.0, 1.0))
        .expect("a horizontal plane")
}

fn draw(doc: &mut Document, sketch: SketchId, corners: &[(f64, f64)], z: f64, closed: bool) {
    let n = corners.len();
    for i in 0..if closed { n } else { n - 1 } {
        let (a, b) = (corners[i], corners[(i + 1) % n]);
        doc.sketch_mut(sketch)
            .expect("live")
            .add_segment(Point3::new(a.0, a.1, z), Point3::new(b.0, b.1, z))
            .expect("segment");
    }
}

fn unit_square(doc: &mut Document, x: f64) -> SketchId {
    let s = doc.add_sketch(plane_at(0.0));
    let corners = [(x, 0.0), (x + 1.0, 0.0), (x + 1.0, 1.0), (x, 1.0)];
    draw(doc, s, &corners, 0.0, true);
    s
}

/// A unit cube at `x..x+1`.
fn cube(doc: &mut Document, x: f64) -> ObjectId {
    let s = unit_square(doc, x);
    let regions = doc.extrudable_regions(s).expect("live");
    doc.extrude_region(s, regions[0], 1.0).expect("extrude").0
}

/// A straight-down ray over `(x, 0.5)`.
fn down(x: f64) -> PickRay {
    PickRay {
        origin: Point3::new(x, 0.5, 10.0),
        direction: Vec3::new(0.0, 0.0, -1.0),
    }
}

fn hit(
    scene: &InferenceScene,
    doc: &Document,
    x: f64,
) -> Option<(ObjectId, Option<InstanceId>, f64)> {
    scene
        .pick_face_from(&down(x), &|id| doc.object(id))
        .map(|(source, depth)| (source.object, source.instance, depth))
}

/// What the cursor snaps to straight down over `(x, y)`: `(kind, point)`.
fn snap(scene: &InferenceScene, doc: &Document, x: f64, y: f64) -> Option<(SnapKind, Point3)> {
    let query = SnapQuery {
        weights: SnapWeights::default(),
        ray: PickRay {
            origin: Point3::new(x, y, 10.0),
            direction: Vec3::new(0.0, 0.0, -1.0),
        },
        anchor: None,
        lock: None,
        aperture: 0.002,
        aperture_mode: ApertureMode::Cone,
        constraint_plane: None,
        soft_axis_aperture_scale: None,
        off_plane_points: false,
        see_through_points: false,
    };
    scene
        .resolve_from(&query, &|id| doc.object(id))
        .map(|snap| (snap.kind, snap.position))
}

/// A scene whose world axes do not snap, so that over the origin and along
/// them only the document's own candidates answer.
fn without_axes() -> InferenceScene {
    let mut scene = InferenceScene::new();
    scene.set_axes_enabled(false);
    scene
}

/// A circle about `(0, 0)` (or, for `facets` short of `of`, an arc of it) of
/// radius 1, drawn as one curve chain of `kind`.
fn curve(doc: &mut Document, kind: SketchCurveKind, of: usize, facets: usize) -> SketchId {
    let s = doc.add_sketch(plane_at(0.0));
    let at = |i: usize| {
        // A test input; no document a user keeps.
        #[allow(clippy::disallowed_methods)]
        let (sin, cos) = (std::f64::consts::TAU * i as f64 / of as f64).sin_cos();
        Point3::new(cos, sin, 0.0)
    };
    let sketch = doc.sketch_mut(s).expect("live");
    sketch
        .begin_curve_with_kind(
            CurveGeom {
                center: Point3::new(0.0, 0.0, 0.0),
                radius: 1.0,
            },
            kind,
        )
        .expect("curve");
    for i in 0..facets {
        sketch.add_segment(at(i), at(i + 1)).expect("facet");
    }
    sketch.end_curve();
    s
}

struct World {
    doc: Document,
    /// A world cube at x 0..1.
    loose: ObjectId,
    /// A definition member at x 3..4, and its placements: one there, one
    /// moved to x 6..7.
    member: ObjectId,
    first: InstanceId,
    second: InstanceId,
}

fn world() -> World {
    let mut doc = Document::new();
    let loose = cube(&mut doc, 0.0);
    let member = cube(&mut doc, 3.0);
    let (def, first, _) = doc
        .make_component(&[NodeId::Object(member)])
        .expect("component");
    let (second, _) = doc
        .place_instance(def, Transform::translation(Vec3::new(3.0, 0.0, 0.0)))
        .expect("place");
    World {
        doc,
        loose,
        member,
        first,
        second,
    }
}

#[test]
fn register_solids_registers_world_objects_and_instances_not_members() {
    let w = world();
    let mut scene = InferenceScene::new();
    scene.register_solids(&w.doc, &BTreeSet::new(), &BTreeSet::new());
    assert_eq!(hit(&scene, &w.doc, 0.5), Some((w.loose, None, 9.0)));
    assert_eq!(
        hit(&scene, &w.doc, 3.5),
        Some((w.member, Some(w.first), 9.0))
    );
    assert_eq!(
        hit(&scene, &w.doc, 6.5),
        Some((w.member, Some(w.second), 9.0))
    );
}

#[test]
fn register_instance_adds_one_instance_and_shares_the_member_geometry() {
    let w = world();
    let mut scene = InferenceScene::new();
    scene.register_instance(&w.doc, w.second);
    assert_eq!(hit(&scene, &w.doc, 3.5), None);
    assert_eq!(
        hit(&scene, &w.doc, 6.5),
        Some((w.member, Some(w.second), 9.0))
    );
    scene.register_instance(&w.doc, w.first);
    assert!(hit(&scene, &w.doc, 3.5).is_some());
    assert!(hit(&scene, &w.doc, 6.5).is_some());
    assert_eq!(scene.def_extractions(), 1);
}

#[test]
fn register_instance_skips_stale_and_definition_owned_instances() {
    let mut w = world();
    // Folding an instance into another definition makes it a member whose
    // pose is no longer a world pose.
    let (_, outer, _) = w
        .doc
        .make_component(&[NodeId::Instance(w.second)])
        .expect("outer");
    assert!(!w.doc.instance_is_world(w.second));
    let mut scene = InferenceScene::new();
    scene.register_instance(&w.doc, w.second);
    scene.register_instance(&w.doc, InstanceId::default());
    assert_eq!(hit(&scene, &w.doc, 6.5), None);
    // It arrives through the outer instance, which the pick reports.
    scene.register_instance(&w.doc, outer);
    assert_eq!(hit(&scene, &w.doc, 6.5), Some((w.member, Some(outer), 9.0)));
}

#[test]
fn register_instance_leaves_out_a_member_hidden_in_the_definition() {
    let mut w = world();
    w.doc.set_node_user_hidden(NodeId::Object(w.member), true);
    let mut scene = InferenceScene::new();
    scene.register_instance(&w.doc, w.first);
    assert_eq!(hit(&scene, &w.doc, 3.5), None);
    // Nor its corner or its top face to snap to. A member is extracted by
    // the first query that reaches it, so none was ever offered to these.
    assert_eq!(snap(&scene, &w.doc, 4.0, 1.0), None);
    assert_eq!(snap(&scene, &w.doc, 3.3, 0.2), None);
    assert_eq!(scene.def_extractions(), 0);

    // Shown again, the same queries reach it.
    w.doc.set_node_user_hidden(NodeId::Object(w.member), false);
    scene.register_instance(&w.doc, w.first);
    assert_eq!(
        snap(&scene, &w.doc, 4.0, 1.0),
        Some((SnapKind::Endpoint, Point3::new(4.0, 1.0, 1.0)))
    );
    assert_eq!(scene.def_extractions(), 1);
}

#[test]
fn reregister_solids_replaces_the_hidden_sets_and_keeps_sketches() {
    let mut w = world();
    let line = w.doc.add_sketch(plane_at(0.0));
    draw(&mut w.doc, line, &[(9.0, 0.5), (10.0, 0.5)], 0.0, false);
    let mut scene = InferenceScene::new();
    scene.register_solids(&w.doc, &BTreeSet::new(), &BTreeSet::new());
    scene.register_sketches(&w.doc);
    // The counts hold solids only, and a member's candidates only once a
    // query has read them, so pick every placement first.
    for x in [0.5, 3.5, 6.5] {
        assert!(hit(&scene, &w.doc, x).is_some());
    }
    let all = scene.candidate_counts();
    let line_end = Point3::new(10.0, 0.5, 0.0);
    assert_eq!(scene.sketch_vertices_at(line_end, 1e-6).len(), 1);

    let hidden_objects = BTreeSet::from([w.loose]);
    let hidden_instances = BTreeSet::from([w.first]);
    scene.reregister_solids(&w.doc, &hidden_objects, &hidden_instances);
    assert_eq!(hit(&scene, &w.doc, 0.5), None);
    assert_eq!(hit(&scene, &w.doc, 3.5), None);
    assert!(hit(&scene, &w.doc, 6.5).is_some());
    assert!(scene.pick_sketch(&down(9.5), 0.01).is_some());

    scene.reregister_solids(&w.doc, &BTreeSet::new(), &BTreeSet::new());
    for x in [0.5, 3.5, 6.5] {
        assert!(hit(&scene, &w.doc, x).is_some());
    }
    assert_eq!(scene.candidate_counts(), all);
    assert_eq!(scene.sketch_vertices_at(line_end, 1e-6).len(), 1);
}

#[test]
fn live_sketch_segments_lists_every_edge_with_its_world_endpoints() {
    let mut doc = Document::new();
    let s = unit_square(&mut doc, 2.0);
    let segments = live_sketch_segments(&doc, s).expect("live");
    let edges: Vec<_> = doc.sketch(s).expect("live").edges().keys().collect();
    assert_eq!(segments.iter().map(|t| t.0).collect::<Vec<_>>(), edges);
    for (eid, curve, a, b) in segments {
        let sketch = doc.sketch(s).expect("live");
        let edge = &sketch.edges()[eid];
        assert_eq!(curve, None);
        assert_eq!(a, sketch.vertices()[edge.from].position);
        assert_eq!(b, sketch.vertices()[edge.to].position);
    }
    assert!(live_sketch_segments(&doc, SketchId::default()).is_none());
}

#[test]
fn register_sketch_offers_edges_vertices_and_region_faces_and_replaces() {
    let mut doc = Document::new();
    let s = unit_square(&mut doc, 0.0);
    let at = Point3::new(1.0, 1.0, 0.0);
    // The exact face tests a snap over the region's fill takes: one more per
    // extra copy of the face registered.
    let face_tests = |scene: &InferenceScene, doc: &Document| {
        let before = scene.occlusion_face_tests();
        snap(scene, doc, 1.0, 1.0);
        scene.occlusion_face_tests() - before
    };
    let mut scene = without_axes();
    assert!(!scene.register_sketch(&doc, s));
    assert_eq!(scene.sketch_vertices_at(at, 1e-6).len(), 1);
    let once = face_tests(&scene, &doc);
    assert!(once > 0, "the snap tests the region face");
    assert!(!scene.register_sketch(&doc, s));
    assert_eq!(
        scene.sketch_vertices_at(at, 1e-6).len(),
        1,
        "registered twice, offered once"
    );
    assert_eq!(face_tests(&scene, &doc), once);

    assert_eq!(scene.pick_sketch(&down(1.0), 0.01), Some(s));
    let corner = PickRay {
        origin: Point3::new(1.0, 1.0, 10.0),
        direction: Vec3::new(0.0, 0.0, -1.0),
    };
    let (sketch, _, found) = scene.pick_sketch_vertex(&corner, 0.01).expect("vertex");
    assert_eq!((sketch, found), (s, at));
    // The region's fill is a face to snap to.
    assert_eq!(
        snap(&scene, &doc, 0.3, 0.2).map(|(kind, _)| kind),
        Some(SnapKind::OnFace)
    );

    doc.delete_sketch(s).expect("delete");
    assert!(!scene.register_sketch(&doc, s));
    assert_eq!(scene.pick_sketch(&down(1.0), 0.01), None);
    assert_eq!(scene.pick_sketch_vertex(&corner, 0.01), None);
    for p in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
        let p = Point3::new(p.0, p.1, 0.0);
        assert!(scene.sketch_vertices_at(p, 1e-6).is_empty());
    }
    assert_eq!(snap(&scene, &doc, 1.0, 1.0), None, "corner");
    assert_eq!(snap(&scene, &doc, 0.5, 0.0), None, "edge");
    assert_eq!(snap(&scene, &doc, 0.3, 0.2), None, "fill");
}

#[test]
fn register_sketch_offers_a_circle_and_an_arc_their_center_and_quadrants() {
    // Seven facets to the turn: no corner falls on a quadrant but the first,
    // so a snap at the others comes from the curve itself. The arc is the
    // first four facets, short of the three-quarter point.
    for facets in [7, 4] {
        let mut doc = Document::new();
        let s = curve(&mut doc, SketchCurveKind::Circle, 7, facets);
        let mut scene = without_axes();
        assert!(!scene.register_sketch(&doc, s));
        assert_eq!(
            snap(&scene, &doc, 0.0, 0.0),
            Some((SnapKind::Center, Point3::new(0.0, 0.0, 0.0))),
            "{facets} facets"
        );
        let (kind, at) = snap(&scene, &doc, 0.0, 1.0).expect("quadrant");
        assert_eq!(kind, SnapKind::Quadrant, "{facets} facets");
        assert!((at - Point3::new(0.0, 1.0, 0.0)).length() < 1e-9);
        let three_quarters = snap(&scene, &doc, 0.0, -1.0).map(|(kind, _)| kind);
        assert_eq!(
            three_quarters == Some(SnapKind::Quadrant),
            facets == 7,
            "{facets} facets: {three_quarters:?}"
        );

        doc.delete_sketch(s).expect("delete");
        assert!(!scene.register_sketch(&doc, s));
        assert_eq!(snap(&scene, &doc, 0.0, 0.0), None);
        assert_eq!(snap(&scene, &doc, 0.0, 1.0), None);
    }
}

#[test]
fn register_sketch_offers_a_polygon_its_center_and_no_quadrants() {
    let mut doc = Document::new();
    let s = curve(&mut doc, SketchCurveKind::Polygon, 7, 7);
    let mut scene = without_axes();
    assert!(!scene.register_sketch(&doc, s));
    assert_eq!(
        snap(&scene, &doc, 0.0, 0.0),
        Some((SnapKind::Center, Point3::new(0.0, 0.0, 0.0)))
    );
    assert_ne!(
        snap(&scene, &doc, 0.0, 1.0).map(|(kind, _)| kind),
        Some(SnapKind::Quadrant)
    );

    doc.delete_sketch(s).expect("delete");
    assert!(!scene.register_sketch(&doc, s));
    assert_eq!(snap(&scene, &doc, 0.0, 0.0), None);
}

#[test]
fn register_sketch_answers_true_for_a_definition_sketch_and_registers_nothing() {
    let mut w = world();
    let (s, _) = w
        .doc
        .begin_sketch_on_plane_in_instance(w.first, plane_at(2.0))
        .expect("component sketch");
    draw(&mut w.doc, s, &[(3.0, 0.5), (4.0, 0.5)], 2.0, false);
    let mut scene = InferenceScene::new();
    assert!(scene.register_sketch(&w.doc, s));
    scene.register_sketches(&w.doc);
    assert_eq!(scene.pick_sketch(&down(3.5), 0.01), None);
    for end in [(3.0, 0.5), (4.0, 0.5)] {
        let end = Point3::new(end.0, end.1, 2.0);
        assert!(scene.sketch_vertices_at(end, 1e-6).is_empty());
    }
}

#[test]
fn fresh_with_view_settings_keeps_the_settings_and_no_candidates() {
    let mut w = world();
    let line = w.doc.add_sketch(plane_at(0.0));
    draw(&mut w.doc, line, &[(9.0, 0.5), (10.0, 0.5)], 0.0, false);
    let mut scene = InferenceScene::new();
    scene.register_solids(&w.doc, &BTreeSet::new(), &BTreeSet::new());
    scene.register_sketches(&w.doc);
    scene.set_guides_enabled(false);
    scene.set_axes_enabled(false);
    scene.set_face_policy(FacePolicy::SeeThrough);
    let scope = PickScope {
        objects: BTreeSet::from([w.loose]),
        instances: BTreeSet::from([w.second]),
    };
    scene.set_pick_scope(Some(scope.clone()));

    let mut fresh = scene.fresh_with_view_settings();
    assert!(!fresh.guides_enabled());
    assert!(!fresh.axes_enabled());
    assert_eq!(fresh.face_policy(), FacePolicy::SeeThrough);
    assert_eq!(fresh.pick_scope(), Some(&scope));
    // No world solid, no placement (the counts leave out an unread member,
    // so pick through them), no sketch.
    fresh.set_pick_scope(None);
    for x in [0.5, 3.5, 6.5] {
        assert_eq!(hit(&fresh, &w.doc, x), None);
    }
    assert_eq!(fresh.pick_sketch(&down(9.5), 0.01), None);
    assert!(
        fresh
            .sketch_vertices_at(Point3::new(10.0, 0.5, 0.0), 1e-6)
            .is_empty()
    );
    assert_eq!(fresh.candidate_counts(), (0, 0, 0));
}

/// A table of four legs: one cube definition placed at x = 0, 3, 6, 9
/// inside a table definition, the table placed once in the world. Returns
/// the document, the table instance and the four leg instances in order.
fn table() -> (Document, InstanceId, Vec<InstanceId>) {
    let mut doc = Document::new();
    let leg = cube(&mut doc, 0.0);
    let (def, first, _) = doc
        .make_component(&[NodeId::Object(leg)])
        .expect("leg component");
    let mut legs = vec![first];
    for k in 1..4 {
        let (i, _) = doc
            .place_instance(
                def,
                Transform::translation(Vec3::new(3.0 * k as f64, 0.0, 0.0)),
            )
            .expect("place leg");
        legs.push(i);
    }
    let nodes: Vec<NodeId> = legs.iter().map(|i| NodeId::Instance(*i)).collect();
    let (_, table, _) = doc.make_component(&nodes).expect("table component");
    (doc, table, legs)
}

fn occurrence_at(scene: &InferenceScene, doc: &Document, x: f64) -> Option<u32> {
    scene
        .pick_face_from(&down(x), &|id| doc.object(id))
        .map(|(source, _)| source.occurrence)
}

#[test]
fn a_pick_reports_which_placement_of_a_repeated_member_was_hit() {
    let (doc, table, _) = table();
    let mut scene = InferenceScene::new();
    scene.register_instance(&doc, table);
    // The third leg, at x 6..7, is occurrence 2 of the leg member.
    assert_eq!(occurrence_at(&scene, &doc, 6.5), Some(2));
    for k in 0..4 {
        assert_eq!(occurrence_at(&scene, &doc, 3.0 * k as f64 + 0.5), Some(k));
    }
}

#[test]
fn a_hidden_placement_keeps_its_index_so_the_others_do_not_renumber() {
    let (mut doc, table, legs) = table();
    doc.open_explode_session(table).expect("enter the table");
    doc.set_node_user_hidden(NodeId::Instance(legs[1]), true);
    doc.close_explode_session().expect("leave the table");
    let mut scene = InferenceScene::new();
    scene.register_instance(&doc, table);
    assert_eq!(
        occurrence_at(&scene, &doc, 3.5),
        None,
        "the hidden leg is not picked"
    );
    assert_eq!(occurrence_at(&scene, &doc, 6.5), Some(2));
    assert_eq!(occurrence_at(&scene, &doc, 9.5), Some(3));
}
