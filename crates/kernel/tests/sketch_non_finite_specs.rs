//! Sketch edits refuse coordinates that are not finite numbers.
//!
//! A drawn segment already refuses a NaN or infinite endpoint
//! (`Sketch::add_segment`, `Sketch::add_segments`): a distance-to-plane test
//! cannot catch one, because nothing compares greater than a tolerance when
//! one side is not a number. The edits below go around that guard, so each
//! must refuse such input itself, with a typed error, leaving the document
//! untouched, its save loadable, and the next draw working. A file holding a
//! non-finite coordinate saves it as `null` and can never be opened again;
//! a region trace over one panics on an angle sort.
//!
//! Covered: dragging a sketch vertex, transforming a whole sketch, moving a
//! set of islands, opening a curve bracket on a center, the copy and
//! edge-move siblings of the island move, and entering a placement whose
//! pose would bake the definition's drawing to such a value. Huge but finite input that
//! overflows to infinity counts as non-finite: the result is what is stored.

use kernel::{
    CurveGeom, Document, DocumentError, NodeId, Plane, Point3, SketchCurveKind, SketchError,
    SketchId, SketchVertexId, Transform, TransformError, Vec3,
};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn ground() -> Plane {
    Plane::from_polygon(&[p(0., 0., 0.), p(1., 0., 0.), p(0., 1., 0.)]).unwrap()
}

/// A document holding one sketch: a 2x2 square on the ground.
fn square_doc() -> (Document, SketchId) {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    let c = [p(0., 0., 0.), p(2., 0., 0.), p(2., 2., 0.), p(0., 2., 0.)];
    let sk = doc.sketch_mut(s).unwrap();
    for i in 0..4 {
        sk.add_segment(c[i], c[(i + 1) % 4]).unwrap();
    }
    Document::load(&doc.save()).expect("baseline document loads");
    (doc, s)
}

fn corner(doc: &Document, s: SketchId) -> SketchVertexId {
    doc.sketch(s)
        .unwrap()
        .vertices()
        .iter()
        .find(|(_, v)| v.position.approx_eq(p(2., 2., 0.), 1e-9))
        .unwrap()
        .0
}

fn tx(x: f64) -> Transform {
    Transform::translation(Vec3::new(x, 0., 0.))
}

const NON_FINITE: [f64; 3] = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY];

/// The document is as it was, its save opens, and drawing in the sketch
/// still works (no panic in the region trace).
fn assert_intact(doc: &mut Document, s: SketchId, before: u64, what: &str) {
    assert_eq!(
        doc.state_hash(),
        before,
        "{what}: a refused edit changed the document"
    );
    let reload = Document::load(&doc.save()).map(|_| ());
    assert!(
        reload.is_ok(),
        "{what}: the saved document no longer opens: {reload:?}"
    );
    let draw = catch_unwind(AssertUnwindSafe(|| {
        doc.sketch_mut(s)
            .unwrap()
            .add_segment(p(5., 5., 0.), p(6., 5., 0.))
            .map(|_| ())
    }));
    assert!(
        matches!(draw, Ok(Ok(()))),
        "{what}: the next draw in the sketch failed or panicked: {draw:?}"
    );
}

// ------------------------------------------------------------- vertex drag

#[test]
fn moving_a_sketch_vertex_to_a_non_finite_point_is_refused() {
    let targets = [
        p(f64::NAN, 1., 0.),
        p(f64::INFINITY, 1., 0.),
        p(1., f64::NEG_INFINITY, 0.),
        p(1., 1., f64::NAN),
        p(1., 1., f64::INFINITY),
    ];
    for target in targets {
        let (mut doc, s) = square_doc();
        let v = corner(&doc, s);
        let before = doc.state_hash();
        let r = catch_unwind(AssertUnwindSafe(|| {
            doc.move_sketch_vertex(s, v, target).map(|_| ())
        }));
        assert!(
            matches!(
                r,
                Ok(Err(DocumentError::Sketch(SketchError::PointOffPlane {
                    which: 0
                })))
            ),
            "move to {target:?}: want PointOffPlane, as add_segment refuses it; got {:?}",
            r.map_err(|_| "panic")
        );
        assert_intact(&mut doc, s, before, &format!("move to {target:?}"));
    }
}

#[test]
fn sketch_move_vertex_itself_refuses_a_non_finite_point() {
    // The kernel-level entry the document and the drafting engine share.
    for target in [p(f64::NAN, 1., 0.), p(f64::INFINITY, 1., 0.)] {
        let (mut doc, s) = square_doc();
        let v = corner(&doc, s);
        let sk = doc.sketch_mut(s).unwrap();
        let r = catch_unwind(AssertUnwindSafe(|| sk.move_vertex(v, target).map(|_| ())));
        assert_eq!(
            r.map_err(|_| "panic"),
            Ok(Err(SketchError::PointOffPlane { which: 0 })),
            "Sketch::move_vertex to {target:?}"
        );
        let r = catch_unwind(AssertUnwindSafe(|| {
            sk.move_vertex_arranging(v, target).map(|_| ())
        }));
        assert_eq!(
            r.map_err(|_| "panic"),
            Ok(Err(SketchError::PointOffPlane { which: 0 })),
            "Sketch::move_vertex_arranging to {target:?}"
        );
    }
}

// ------------------------------------------------------- whole-sketch bake

#[test]
fn transforming_a_sketch_by_a_non_finite_translation_is_refused() {
    for x in NON_FINITE {
        let (mut doc, s) = square_doc();
        let before = doc.state_hash();
        let r = doc.transform_sketch(s, &tx(x));
        assert!(r.is_err(), "transform_sketch by x = {x} was accepted");
        assert_intact(&mut doc, s, before, &format!("transform_sketch x = {x}"));
    }
}

#[test]
fn transforming_a_sketch_past_the_largest_float_is_refused() {
    // Each step is a finite map; the second carries the vertices to
    // infinity.
    let (mut doc, s) = square_doc();
    doc.transform_sketch(s, &tx(1.7e308))
        .expect("a finite landing is a legal move");
    Document::load(&doc.save()).expect("the first, finite landing still opens");
    let before = doc.state_hash();
    let r = doc.transform_sketch(s, &tx(1.7e308));
    assert!(
        r.is_err(),
        "a translation overflowing to infinity was accepted"
    );
    assert_intact(&mut doc, s, before, "overflowing transform_sketch");
}

// ------------------------------------------------------------ island move

#[test]
fn moving_islands_by_a_non_finite_translation_is_refused_without_a_panic() {
    for x in NON_FINITE {
        let (mut doc, s) = square_doc();
        let ids: Vec<_> = doc.sketch(s).unwrap().islands().keys().collect();
        let before = doc.state_hash();
        let r = catch_unwind(AssertUnwindSafe(|| {
            doc.transform_sketch_islands(s, &ids, &tx(x)).map(|_| ())
        }));
        assert!(
            matches!(r, Ok(Err(_))),
            "transform_sketch_islands by x = {x}: want a typed error, got {:?}",
            r.map_err(|_| "panic")
        );
        assert_intact(
            &mut doc,
            s,
            before,
            &format!("transform_sketch_islands x = {x}"),
        );
    }
}

#[test]
fn moving_islands_past_the_largest_float_is_refused_without_a_panic() {
    let (mut doc, s) = square_doc();
    let ids: Vec<_> = doc.sketch(s).unwrap().islands().keys().collect();
    doc.transform_sketch_islands(s, &ids, &tx(1.7e308))
        .expect("a finite landing is a legal move");
    let ids: Vec<_> = doc.sketch(s).unwrap().islands().keys().collect();
    let before = doc.state_hash();
    let r = catch_unwind(AssertUnwindSafe(|| {
        doc.transform_sketch_islands(s, &ids, &tx(1.7e308))
            .map(|_| ())
    }));
    assert!(
        matches!(r, Ok(Err(_))),
        "an island move overflowing to infinity: want a typed error, got {:?}",
        r.map_err(|_| "panic")
    );
    assert_intact(&mut doc, s, before, "overflowing transform_sketch_islands");
}

// Siblings that land through the drawn-segment replay, which already
// refuses a non-finite point. Kept so a change to either path cannot open
// the hole there.

#[test]
fn copying_islands_by_a_non_finite_translation_is_refused() {
    for x in NON_FINITE {
        let (mut doc, s) = square_doc();
        let ids: Vec<_> = doc.sketch(s).unwrap().islands().keys().collect();
        let before = doc.state_hash();
        let r = catch_unwind(AssertUnwindSafe(|| {
            doc.copy_sketch_islands(s, &ids, &tx(x)).map(|_| ())
        }));
        assert!(
            matches!(r, Ok(Err(_))),
            "copy_sketch_islands by x = {x}: want a typed error, got {:?}",
            r.map_err(|_| "panic")
        );
        assert_intact(&mut doc, s, before, &format!("copy_sketch_islands x = {x}"));
    }
}

#[test]
fn moving_edges_by_a_non_finite_translation_is_refused() {
    for x in NON_FINITE {
        let (mut doc, s) = square_doc();
        let sk = doc.sketch_mut(s).unwrap();
        let edges: Vec<_> = sk.edges().keys().collect();
        let r = catch_unwind(AssertUnwindSafe(|| {
            sk.apply_transform_edges(&edges, &tx(x))
        }));
        assert!(
            matches!(r, Ok(Err(_))),
            "Sketch::apply_transform_edges by x = {x}: want a typed error, got {:?}",
            r.map_err(|_| "panic")
        );
        let before = doc.state_hash();
        assert_intact(
            &mut doc,
            s,
            before,
            &format!("apply_transform_edges x = {x}"),
        );
    }
}

// ----------------------------------------------------------- curve center

#[test]
fn a_curve_bracket_on_a_non_finite_center_is_refused() {
    let centers = [
        p(f64::NAN, 0., 0.),
        p(f64::INFINITY, 0., 0.),
        p(0., f64::NEG_INFINITY, 0.),
        p(0., 0., f64::NAN),
    ];
    for kind in [SketchCurveKind::Circle, SketchCurveKind::Polygon] {
        for center in centers {
            let (mut doc, s) = square_doc();
            let sk = doc.sketch_mut(s).unwrap();
            let r = sk.begin_curve_with_kind(
                CurveGeom {
                    center,
                    radius: 1.0,
                },
                kind,
            );
            assert_eq!(
                r.map(|_| ()),
                Err(SketchError::PointOffPlane { which: 0 }),
                "{kind:?} bracket on center {center:?}"
            );
            // No bracket opened: what is drawn next belongs to no curve,
            // and the document still saves to a file that opens.
            let added = sk.add_segment(p(1., 0., 0.), p(0., 1., 0.)).unwrap();
            for e in added.new_edges {
                assert!(
                    sk.edges()[e].curve.is_none(),
                    "{kind:?} on {center:?}: a refused bracket captured a drawn edge"
                );
            }
            sk.end_curve();
            let reload = Document::load(&doc.save()).map(|_| ());
            assert!(
                reload.is_ok(),
                "{kind:?} on {center:?}: the saved document no longer opens: {reload:?}"
            );
        }
    }
}

// ---------------------------------------------------- entering a component

/// Moving `instance`, already at `x`, by `x` again would pass the largest
/// float: refused as `Singular`, with the document as it was and its save
/// still opening.
fn assert_second_far_move_refused(doc: &mut Document, instance: kernel::InstanceId, x: f64) {
    let before = (doc.state_hash(), doc.save());
    let r = doc.transform_instance(instance, &tx(x)).map(|_| ());
    assert_eq!(
        r,
        Err(DocumentError::Transform(TransformError::Singular)),
        "a second move by {x}"
    );
    assert!(
        (doc.state_hash(), doc.save()) == before,
        "a refused move by {x} changed the document"
    );
    Document::load(&doc.save()).expect("the save still opens after a refused move");
}

#[test]
fn entering_a_placement_that_would_bake_a_non_finite_sketch_is_refused() {
    // A definition left holding only drawing, so no member solid refuses the
    // pose first.
    // A pose that is not finite never gets stored, so the pose reaching the
    // open is finite with an inverse, and only the check of the definition's
    // drawing can refuse: one segment stands far enough out to pass the
    // largest float under it.
    {
        let x = 1e308;
        let (mut doc, s) = square_doc();
        let region = doc.extrudable_regions(s).unwrap()[0];
        let (solid, _) = doc.extrude_region(s, region, 1.0).unwrap();
        let (_, instance, _) = doc.make_component(&[NodeId::Object(solid)]).unwrap();
        let (drawing, _) = doc
            .begin_sketch_on_plane_in_instance(instance, ground())
            .unwrap();
        doc.sketch_mut(drawing)
            .unwrap()
            .add_segment(p(8., 0., 0.), p(9., 0., 0.))
            .unwrap();
        doc.sketch_mut(drawing)
            .unwrap()
            .add_segment(p(1e300, 0., 0.), p(1e300, 1., 0.))
            .unwrap();
        doc.open_explode_session(instance).unwrap();
        doc.delete_node(NodeId::Object(solid)).unwrap();
        doc.close_explode_session().unwrap();
        doc.transform_instance(instance, &tx(x)).unwrap();
        assert_second_far_move_refused(&mut doc, instance, x);
        // The pose itself is as far as a finite one goes; the drawing baked
        // through it is what overflows.
        doc.transform_instance(instance, &tx(f64::MAX - x)).unwrap();
        let before = doc.state_hash();
        let r = catch_unwind(AssertUnwindSafe(|| {
            doc.open_explode_session(instance).map(|_| ())
        }));
        assert!(
            matches!(r, Ok(Err(DocumentError::Transform(_)))),
            "enter a placement at x = {x}: want a typed error, got {:?}",
            r.map_err(|_| "panic")
        );
        assert_eq!(doc.state_hash(), before, "a refused entry changed x = {x}");
    }
}

// ---- Non-finite instance poses and the explode-session close ----

fn boxed_instance() -> (Document, kernel::InstanceId) {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    let c = [p(0., 0., 0.), p(1., 0., 0.), p(1., 1., 0.), p(0., 1., 0.)];
    let sk = doc.sketch_mut(s).unwrap();
    for i in 0..4 {
        sk.add_segment(c[i], c[(i + 1) % 4]).unwrap();
    }
    let r = doc.extrudable_regions(s).unwrap()[0];
    let a = doc.extrude_region(s, r, 1.0).unwrap().0;
    let (_, inst, _) = doc.make_component(&[NodeId::Object(a)]).unwrap();
    (doc, inst)
}

/// A non-finite transform has no inverse; the transform entries rely on it.
#[test]
fn a_non_finite_transform_has_no_inverse() {
    for bad in NON_FINITE {
        assert!(tx(bad).inverse().is_err(), "{bad}");
        let t =
            Transform::uniform_scale(2.0).then(&Transform::translation(Vec3::new(0.0, bad, 0.0)));
        assert!(t.inverse().is_err(), "{bad}");
    }
}

#[test]
fn a_non_finite_instance_pose_leaves_a_loadable_save() {
    for bad in NON_FINITE {
        let (mut doc, inst) = boxed_instance();
        let _ = doc.transform_instance(inst, &tx(bad));
        let r = doc.transform_selection(&[NodeId::Instance(inst)], &[], &tx(bad));
        let _ = r;
        Document::load(&doc.save()).unwrap_or_else(|e| panic!("{bad}: unloadable save: {e}"));
    }
}

fn explode_doc_with_overflowing_sketch() -> Document {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    let c = [
        p(0., 0., 0.),
        p(100., 0., 0.),
        p(100., 100., 0.),
        p(0., 100., 0.),
    ];
    let sk = doc.sketch_mut(s).unwrap();
    for i in 0..4 {
        sk.add_segment(c[i], c[(i + 1) % 4]).unwrap();
    }
    let r = doc.extrudable_regions(s).unwrap()[0];
    let a = doc.extrude_region(s, r, 100.0).unwrap().0;
    let (_, inst, _) = doc.make_component(&[NodeId::Object(a)]).unwrap();
    doc.transform_instance(inst, &Transform::uniform_scale(0.001))
        .unwrap();
    doc.open_explode_session(inst).unwrap();
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).unwrap();
    let _ = doc
        .sketch_mut(s)
        .unwrap()
        .add_segment(p(1e306, 0., 0.), p(1e306, 1e300, 0.));
    let _ = doc.end_sketch_gesture(s);
    doc
}

#[test]
fn closing_an_explode_session_over_an_overflowing_sketch_does_not_panic() {
    let mut doc = explode_doc_with_overflowing_sketch();
    let r = catch_unwind(AssertUnwindSafe(|| doc.close_explode_session().map(|_| ())));
    assert!(r.is_ok(), "close_explode_session panicked");
}

#[test]
fn saving_during_an_explode_session_over_an_overflowing_sketch_does_not_panic() {
    let doc = explode_doc_with_overflowing_sketch();
    let r = catch_unwind(AssertUnwindSafe(|| doc.save_for_persistence().len()));
    assert!(r.is_ok(), "save_for_persistence panicked");
}

#[test]
fn a_pose_whose_inverse_overflows_has_no_inverse() {
    // Finite entries, but the inverse translation is past the largest float.
    let t = Transform::uniform_scale(0.01).then(&Transform::translation(Vec3::new(1e307, 0., 0.)));
    assert!(t.inverse().is_err());
}

#[test]
fn opening_a_component_with_only_a_nested_instance_at_an_overflowing_pose_is_typed() {
    let (mut doc, s) = square_doc();
    let region = doc.extrudable_regions(s).unwrap()[0];
    let (solid, _) = doc.extrude_region(s, region, 1.0).unwrap();
    let (_, inner, _) = doc.make_component(&[NodeId::Object(solid)]).unwrap();
    let (_, outer, _) = doc.make_component(&[NodeId::Instance(inner)]).unwrap();
    doc.transform_instance(outer, &tx(1e308)).unwrap();
    assert_second_far_move_refused(&mut doc, outer, 1e308);
    // A pose with finite entries whose inverse overflows is one the moves
    // still allow: back home, shrink, and move out again.
    doc.transform_instance(outer, &tx(-1e308)).unwrap();
    doc.transform_instance(outer, &Transform::uniform_scale(0.01))
        .unwrap();
    doc.transform_instance(outer, &tx(1e307)).unwrap();
    let before = doc.state_hash();
    let r = catch_unwind(AssertUnwindSafe(|| {
        doc.open_explode_session(outer).map(|_| ())
    }));
    assert!(
        matches!(r, Ok(Err(DocumentError::Transform(_)))),
        "want a typed error, got {:?}",
        r.map_err(|_| "panic")
    );
    assert_eq!(doc.state_hash(), before, "a refused entry changed it");
}
