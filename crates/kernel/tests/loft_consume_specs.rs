//! `Document::loft_with`: outline profiles from outside the document, and
//! `consume`, which takes the region profiles out of their sketches in the
//! loft's own undo step. Undo and redo are held to byte identity throughout.

use kernel::document::{LoftInput, LoftOutcome, LoftRequest, LoftSource};
use kernel::shape_error::ShapeError;
use kernel::{
    Document, DocumentError, FollowMePath, NodeId, ObjectId, Plane, Point3, Profile, SketchId,
    SketchRegionId, Vec3, WatertightState,
};
use proptest::prelude::*;

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn level(z: f64) -> Plane {
    Plane::from_point_normal(p(0.0, 0.0, z), Vec3::new(0.0, 0.0, 1.0)).unwrap()
}

/// Draws `segs` in one gesture on `sketch`.
fn draw(doc: &mut Document, sketch: SketchId, segs: &[(Point3, Point3)]) {
    doc.begin_sketch_gesture(sketch).unwrap();
    for &(a, b) in segs {
        doc.sketch_mut(sketch).unwrap().add_segment(a, b).unwrap();
    }
    doc.end_sketch_gesture(sketch).unwrap();
}

fn ring(points: &[Point3]) -> Vec<(Point3, Point3)> {
    (0..points.len())
        .map(|i| (points[i], points[(i + 1) % points.len()]))
        .collect()
}

fn rect(x0: f64, x1: f64, z: f64) -> [Point3; 4] {
    [p(x0, 0.0, z), p(x1, 0.0, z), p(x1, 1.0, z), p(x0, 1.0, z)]
}

/// A new sketch at height `z` holding a `x0..x1` by `0..1` rectangle.
fn rect_sketch(doc: &mut Document, x0: f64, x1: f64, z: f64) -> SketchId {
    let s = doc.add_sketch(level(z));
    draw(doc, s, &ring(&rect(x0, x1, z)));
    s
}

/// The region of `sketch` holding `at`.
fn region_at(doc: &Document, sketch: SketchId, at: Point3) -> SketchRegionId {
    let sk = doc.sketch(sketch).unwrap();
    doc.extrudable_regions(sketch)
        .unwrap()
        .into_iter()
        .find(|&r| sk.region_contains_point(r, at).unwrap())
        .expect("a region there")
}

fn region_input(doc: &Document, sketch: SketchId, at: Point3) -> LoftInput {
    LoftSource::Region {
        sketch,
        region: region_at(doc, sketch, at),
    }
    .into()
}

fn consuming(inputs: Vec<LoftInput>) -> LoftRequest {
    LoftRequest {
        inputs,
        consume: true,
        ..Default::default()
    }
}

/// Lofts, and checks what every loft must hold: one undo entry, a
/// watertight solid, and undo and redo that restore the bytes.
fn loft(doc: &mut Document, request: &LoftRequest) -> LoftOutcome {
    let before = doc.save();
    let depth = doc.undo_depth();
    let made = doc.loft_with(request, &mut None).expect("lofts");
    assert_eq!(doc.undo_depth(), depth + 1, "one undo entry");
    assert_eq!(
        doc.history_entries().undo.last().unwrap().label,
        "Loft",
        "the entry reads as the loft it is"
    );
    let object = doc.object(made.object).unwrap();
    assert_eq!(object.watertight(), WatertightState::Watertight);
    object.validate().unwrap();
    let after = doc.save();
    for _ in 0..2 {
        let undone = doc.undo().unwrap();
        assert_eq!(doc.save(), before, "undo is byte-identical");
        for s in &made.change.sketches_touched {
            assert!(undone.sketches_touched.contains(s), "undo names {s:?}");
        }
        doc.redo().unwrap();
        assert_eq!(doc.save(), after, "redo is byte-identical");
    }
    made
}

fn volume(doc: &Document, object: ObjectId) -> f64 {
    doc.object(object).unwrap().signed_volume()
}

// ---------------------------------------------------------------- consume

#[test]
fn consumed_outlines_go_with_their_sketches_and_come_back() {
    let mut doc = Document::new();
    let sketches: Vec<SketchId> = (0..3)
        .map(|k| rect_sketch(&mut doc, 0.0, 1.0, k as f64))
        .collect();
    let inputs: Vec<LoftInput> = (0..3)
        .map(|k| region_input(&doc, sketches[k], p(0.5, 0.5, k as f64)))
        .collect();
    let regions: Vec<_> = sketches
        .iter()
        .map(|&s| doc.extrudable_regions(s).unwrap())
        .collect();

    let made = loft(&mut doc, &consuming(inputs));
    assert!(made.kept.is_empty());
    assert!(doc.sketch_ids().is_empty(), "emptied sketches go away");
    for s in &sketches {
        assert!(made.change.sketches_touched.contains(s));
    }
    doc.undo().unwrap();
    assert_eq!(doc.sketch_ids().len(), 3);
    for (s, r) in sketches.iter().zip(regions) {
        assert_eq!(doc.extrudable_regions(*s).unwrap(), r, "same handles");
    }
}

#[test]
fn without_consume_the_outlines_stay() {
    let mut doc = Document::new();
    let a = rect_sketch(&mut doc, 0.0, 1.0, 0.0);
    let b = rect_sketch(&mut doc, 0.0, 1.0, 1.0);
    let inputs = vec![
        region_input(&doc, a, p(0.5, 0.5, 0.0)),
        region_input(&doc, b, p(0.5, 0.5, 1.0)),
    ];
    let made = loft(
        &mut doc,
        &LoftRequest {
            inputs,
            ..Default::default()
        },
    );
    assert!(made.kept.is_empty());
    assert!(made.change.sketches_touched.is_empty());
    assert_eq!(doc.sketch_ids().len(), 2);
    assert_eq!(doc.sketch(a).unwrap().edges().len(), 4);
}

#[test]
fn an_edge_shared_with_a_region_that_is_no_profile_stays() {
    let mut doc = Document::new();
    let a = rect_sketch(&mut doc, 0.0, 2.0, 0.0);
    draw(&mut doc, a, &[(p(1.0, 0.0, 0.0), p(1.0, 1.0, 0.0))]);
    let b = rect_sketch(&mut doc, 0.0, 1.0, 1.0);
    let neighbor = region_at(&doc, a, p(1.5, 0.5, 0.0));
    let inputs = vec![
        region_input(&doc, a, p(0.5, 0.5, 0.0)),
        region_input(&doc, b, p(0.5, 0.5, 1.0)),
    ];
    loft(&mut doc, &consuming(inputs));
    assert_eq!(doc.sketch_ids(), vec![a]);
    assert_eq!(doc.extrudable_regions(a).unwrap(), vec![neighbor]);
    assert_eq!(doc.sketch(a).unwrap().edges().len(), 4);
}

#[test]
fn two_profiles_in_one_sketch_both_go_and_the_rest_stays() {
    // An arch: two feet on the ground, the crown a rectangle standing on
    // the plane between them. A loose line in the ground sketch stays.
    let mut doc = Document::new();
    let ground = doc.add_sketch(level(0.0));
    draw(&mut doc, ground, &ring(&rect(-2.0, -1.0, 0.0)));
    draw(&mut doc, ground, &ring(&rect(1.0, 2.0, 0.0)));
    draw(&mut doc, ground, &[(p(5.0, 0.0, 0.0), p(6.0, 0.0, 0.0))]);
    let up = Plane::from_point_normal(p(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)).unwrap();
    let crown = doc.add_sketch(up);
    let c = [
        p(0.0, 0.0, 2.0),
        p(0.0, 1.0, 2.0),
        p(0.0, 1.0, 3.0),
        p(0.0, 0.0, 3.0),
    ];
    draw(&mut doc, crown, &ring(&c));
    let inputs = vec![
        region_input(&doc, ground, p(-1.5, 0.5, 0.0)),
        region_input(&doc, crown, p(0.0, 0.5, 2.5)),
        region_input(&doc, ground, p(1.5, 0.5, 0.0)),
    ];
    loft(&mut doc, &consuming(inputs));
    assert_eq!(doc.sketch_ids(), vec![ground]);
    assert_eq!(doc.sketch(ground).unwrap().edges().len(), 1);
}

/// Ground square, a diamond standing at x = 3, and a ground line that runs
/// along the first one's edge and on to the second: a rail that lies partly
/// on a profile in its own sketch.
fn rail_along_a_profile_edge() -> (Document, SketchId, LoftRequest) {
    let mut doc = Document::new();
    let ground = doc.add_sketch(level(0.0));
    // From the corner the rail leaves by, so the loft starts there.
    let square = [
        p(1.0, 0.0, 0.0),
        p(1.0, 1.0, 0.0),
        p(0.0, 1.0, 0.0),
        p(0.0, 0.0, 0.0),
    ];
    draw(&mut doc, ground, &ring(&square));
    draw(&mut doc, ground, &[(p(1.0, 0.0, 0.0), p(3.0, 0.0, 0.0))]);
    let up = Plane::from_point_normal(p(3.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)).unwrap();
    let wall = doc.add_sketch(up);
    let c = [
        p(3.0, 0.0, 0.0),
        p(3.0, 1.0, 1.0),
        p(3.0, 0.0, 2.0),
        p(3.0, -1.0, 1.0),
    ];
    draw(&mut doc, wall, &ring(&c));
    let edges = doc
        .sketch(ground)
        .unwrap()
        .edges()
        .iter()
        .filter(|(_, e)| {
            let v = doc.sketch(ground).unwrap().vertices();
            v[e.from].position.y.abs() < 1e-9 && v[e.to].position.y.abs() < 1e-9
        })
        .map(|(id, _)| id)
        .collect::<Vec<_>>();
    assert_eq!(edges.len(), 2);
    let request = LoftRequest {
        inputs: vec![
            region_input(&doc, ground, p(0.5, 0.5, 0.0)),
            region_input(&doc, wall, p(3.0, 0.0, 1.0)),
        ],
        rails: vec![FollowMePath::SketchEdges {
            sketch: ground,
            edges,
        }],
        consume: true,
        ..Default::default()
    };
    (doc, ground, request)
}

#[test]
fn a_rail_in_a_profiles_sketch_is_never_used_up() {
    let (mut doc, ground, request) = rail_along_a_profile_edge();
    let made = loft(&mut doc, &request);
    assert!(made.kept.is_empty(), "a kept rail is not a kept profile");
    assert_eq!(doc.sketch_ids(), vec![ground]);
    let sk = doc.sketch(ground).unwrap();
    let FollowMePath::SketchEdges { edges, .. } = &request.rails[0] else {
        unreachable!()
    };
    let left: Vec<_> = sk.edges().keys().collect();
    assert_eq!(left.len(), 2, "the rail alone is left");
    assert!(edges.iter().all(|e| left.contains(e)));
}

#[test]
fn a_frozen_sketch_keeps_its_outline_and_the_loft_succeeds() {
    // The outline on a box's top, owned by the box, the box locked.
    let mut doc = Document::new();
    let base = rect_sketch(&mut doc, 0.0, 1.0, 0.0);
    let r = region_at(&doc, base, p(0.5, 0.5, 0.0));
    let (block, _) = doc.extrude_region(base, r, 1.0).unwrap();
    let top = doc.add_sketch(level(1.0));
    let inner = [
        p(0.2, 0.2, 1.0),
        p(0.8, 0.2, 1.0),
        p(0.8, 0.8, 1.0),
        p(0.2, 0.8, 1.0),
    ];
    draw(&mut doc, top, &ring(&inner));
    doc.set_sketch_object_owner(top, Some(block)).unwrap();
    doc.set_nodes_locked(&[NodeId::Object(block)], true)
        .unwrap();
    let mid = rect_sketch(&mut doc, 0.0, 1.0, 2.0);
    let high = rect_sketch(&mut doc, 0.0, 1.0, 3.0);
    let inputs = vec![
        region_input(&doc, mid, p(0.5, 0.5, 2.0)),
        region_input(&doc, top, p(0.5, 0.5, 1.0)),
    ];
    let made = loft(&mut doc, &consuming(inputs));
    assert_eq!(made.kept, vec![1], "the locked box's outline is named");
    assert!(!made.change.sketches_touched.contains(&top));
    assert_eq!(doc.sketch(top).unwrap().edges().len(), 4);
    assert!(doc.sketch(mid).is_none(), "the free one is used up");

    // Every profile frozen or loose: nothing to take, still a loft.
    let outline = Profile::new(level(5.0), rect(0.0, 1.0, 5.0).to_vec(), vec![]).unwrap();
    let inputs = vec![
        region_input(&doc, top, p(0.5, 0.5, 1.0)),
        LoftInput::Outline(outline),
    ];
    let made = loft(&mut doc, &consuming(inputs));
    assert_eq!(made.kept, vec![0]);
    assert!(made.change.sketches_touched.is_empty());
    assert!(
        doc.sketch(high).is_some(),
        "a sketch not lofted is untouched"
    );
}

#[test]
fn a_face_profile_has_nothing_to_use_up() {
    let mut doc = Document::new();
    let base = rect_sketch(&mut doc, 0.0, 1.0, 0.0);
    let r = region_at(&doc, base, p(0.5, 0.5, 0.0));
    let (block, _) = doc.extrude_region(base, r, 1.0).unwrap();
    let face = doc
        .object(block)
        .unwrap()
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.9)
        .unwrap()
        .0;
    let faces = doc.object(block).unwrap().faces().len();
    let high = rect_sketch(&mut doc, 0.0, 1.0, 3.0);
    let inputs = vec![
        LoftSource::Face {
            object: block,
            face,
        }
        .into(),
        region_input(&doc, high, p(0.5, 0.5, 3.0)),
    ];
    let made = loft(&mut doc, &consuming(inputs));
    assert!(made.kept.is_empty());
    assert_eq!(doc.object(block).unwrap().faces().len(), faces);
    assert!(doc.sketch_ids().is_empty());
}

#[test]
fn a_refused_loft_takes_nothing() {
    let mut doc = Document::new();
    let a = rect_sketch(&mut doc, 0.0, 1.0, 0.0);
    let inputs = vec![region_input(&doc, a, p(0.5, 0.5, 0.0))];
    let before = doc.save();
    let depth = doc.undo_depth();
    let err = doc
        .loft_with(&consuming(inputs), &mut None)
        .expect_err("one profile");
    assert_eq!(err, DocumentError::Shape(ShapeError::LoftNeedsTwoProfiles));
    assert_eq!(doc.save(), before);
    assert_eq!(doc.undo_depth(), depth);
}

#[test]
fn a_component_session_folds_a_consuming_loft_and_undoes_it() {
    let mut doc = Document::new();
    let (block, _) = doc.insert_generated_object(
        kernel::Object::from_extrusion(
            &Profile::new(level(0.0), rect(-3.0, -2.0, 0.0).to_vec(), vec![]).unwrap(),
            1.0,
        )
        .unwrap(),
        "Extrude",
    );
    doc.make_component(&[NodeId::Object(block)]).unwrap();
    let instance = doc.instance_ids()[0];
    let component = doc.component_ids()[0];
    doc.open_explode_session(instance).unwrap();
    let a = rect_sketch(&mut doc, 0.0, 1.0, 0.0);
    let b = rect_sketch(&mut doc, 0.0, 1.0, 1.0);
    let inputs = vec![
        region_input(&doc, a, p(0.5, 0.5, 0.0)),
        region_input(&doc, b, p(0.5, 0.5, 1.0)),
    ];
    loft(&mut doc, &consuming(inputs));
    doc.close_explode_session().unwrap();
    assert_eq!(doc.def_member_nodes(component).unwrap().len(), 2);
    assert!(doc.sketch_ids().is_empty(), "no used-up outline folds in");
    let closed = doc.save();
    while doc.undo().is_ok() {}
    while doc.redo().is_ok() {}
    assert_eq!(doc.save(), closed);
}

// --------------------------------------------------------------- outlines

#[test]
fn outlines_loft_without_a_sketch() {
    let mut doc = Document::new();
    let empty = doc.save();
    let inputs = [0.0, 1.0, 2.0]
        .map(|z| {
            LoftInput::Outline(
                Profile::new(level(z), rect(0.0, 1.0 + z, z).to_vec(), vec![]).unwrap(),
            )
        })
        .to_vec();
    let made = loft(&mut doc, &consuming(inputs));
    assert!(made.kept.is_empty());
    assert!(doc.sketch_ids().is_empty());
    doc.undo().unwrap();
    assert_eq!(doc.save(), empty);
}

#[test]
fn an_outline_lofts_as_the_same_region_does() {
    let build = |outline: bool| {
        let mut doc = Document::new();
        let a = rect_sketch(&mut doc, 0.0, 1.0, 0.0);
        let b = rect_sketch(&mut doc, 0.0, 2.0, 1.0);
        let second = if outline {
            LoftInput::Outline(
                Profile::new(level(1.0), rect(0.0, 2.0, 1.0).to_vec(), vec![]).unwrap(),
            )
        } else {
            region_input(&doc, b, p(0.5, 0.5, 1.0))
        };
        let request = LoftRequest {
            inputs: vec![region_input(&doc, a, p(0.5, 0.5, 0.0)), second],
            ..Default::default()
        };
        let made = loft(&mut doc, &request);
        (
            volume(&doc, made.object),
            doc.object(made.object).unwrap().faces().len(),
        )
    };
    let (v, faces) = build(true);
    let (w, same) = build(false);
    assert!((v - w).abs() < 1e-9, "{v} vs {w}");
    assert!((v - 1.5).abs() < 1e-9, "{v}");
    assert_eq!(faces, same);
}

#[test]
fn an_outline_with_a_hole_refuses() {
    let mut doc = Document::new();
    let hole = vec![
        p(0.2, 0.2, 0.0),
        p(0.2, 0.8, 0.0),
        p(0.8, 0.8, 0.0),
        p(0.8, 0.2, 0.0),
    ];
    let holed = Profile::new(level(0.0), rect(0.0, 1.0, 0.0).to_vec(), vec![hole]).unwrap();
    let plain = Profile::new(level(1.0), rect(0.0, 1.0, 1.0).to_vec(), vec![]).unwrap();
    let request = consuming(vec![LoftInput::Outline(holed), LoftInput::Outline(plain)]);
    assert_eq!(
        doc.loft_with(&request, &mut None).unwrap_err(),
        DocumentError::Shape(ShapeError::LoftProfileHasHole)
    );
}

// ------------------------------------------------------------- properties

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Two strips of touching rectangles, one above the other, lofted cell
    /// by cell in any order. After each loft every sketch holds exactly the
    /// boundaries of the cells not used yet (a wall between two cells goes
    /// with the second of them), and undoing it all, then redoing it all,
    /// passes through the same bytes.
    #[test]
    fn strips_are_used_up_cell_by_cell(
        widths in prop::collection::vec(0.3..2.0f64, 1..5),
        height in 0.5..3.0f64,
        order in Just((0..4usize).collect::<Vec<_>>()).prop_shuffle(),
        take in 1..5usize,
        loose in any::<bool>(),
    ) {
        let n = widths.len();
        let mut xs = vec![0.0];
        for w in &widths {
            xs.push(xs[xs.len() - 1] + w);
        }
        let mut doc = Document::new();
        let sketches: Vec<SketchId> = [0.0, height].iter().map(|&z| {
            let s = doc.add_sketch(level(z));
            for i in 0..n {
                draw(&mut doc, s, &ring(&rect(xs[i], xs[i + 1], z)));
            }
            if loose {
                draw(&mut doc, s, &[(p(-2.0, 0.0, z), p(-1.0, 0.0, z))]);
            }
            s
        }).collect();
        let mid = |i: usize, z: f64| p((xs[i] + xs[i + 1]) / 2.0, 0.5, z);

        let mut states = vec![doc.save()];
        let mut left: Vec<usize> = (0..n).collect();
        for &i in order.iter().filter(|&&i| i < n).take(take) {
            let inputs = vec![
                region_input(&doc, sketches[0], mid(i, 0.0)),
                region_input(&doc, sketches[1], mid(i, height)),
            ];
            let made = doc.loft_with(&consuming(inputs), &mut None).unwrap();
            prop_assert!(made.kept.is_empty());
            let v = volume(&doc, made.object);
            prop_assert!((v - widths[i] * height).abs() < 1e-9, "{v}");
            left.retain(|&k| k != i);
            // Two sides per cell left, and each wall some cell left has.
            let walls = (0..=n)
                .filter(|&w| left.iter().any(|&k| k == w || k + 1 == w))
                .count();
            let want = 2 * left.len() + walls + usize::from(loose);
            for (&s, z) in sketches.iter().zip([0.0, height]) {
                if want == 0 {
                    prop_assert!(doc.sketch(s).is_none());
                    continue;
                }
                prop_assert_eq!(doc.sketch(s).unwrap().edges().len(), want);
                prop_assert_eq!(doc.extrudable_regions(s).unwrap().len(), left.len());
                for &k in &left {
                    region_at(&doc, s, mid(k, z));
                }
            }
            states.push(doc.save());
        }
        for want in states.iter().rev().skip(1) {
            doc.undo().unwrap();
            prop_assert!(&doc.save() == want, "undo is byte-identical");
        }
        for want in states.iter().skip(1) {
            doc.redo().unwrap();
            prop_assert!(&doc.save() == want, "redo is byte-identical");
        }
    }
}
