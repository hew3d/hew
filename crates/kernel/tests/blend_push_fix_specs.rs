//! Executable specs for Push/Pull defects the Push/Pull outcome table
//! found next to blends: a radial wall offset that bends a neighbor off its
//! own cylinder, a blend away from the pushed face that does not survive
//! the push, a rim blend broken by the walls a push raises, and a derived
//! blend read back as a different one.

use crate::common;

use common::curves::*;
use kernel::{
    BlendProfile, BlendPush, BlendSpec, BooleanOp, CornerStyle, Document, EdgeId, FaceId, Object,
    ObjectId, PushPullError, PushSite, Transform, Vec3,
};

// ------------------------------------------------------------ fixtures

/// A 20 mm radius, 25 mm tall cylinder (48 wall facets) with one 3 mm
/// groove cut down its whole side, its axis 19.96 mm out: the groove's own
/// cylinder walls share vertices with the outer wall.
fn grooved_cylinder() -> Object {
    let body = cylinder(0.020, 0.025, 48);
    let cutter = Object::from_extrusion(
        &circle_profile(
            p3(0.019_957_178, 0.001_308_063, -0.002),
            Vec3::new(0.0, 0.0, 1.0),
            0.003,
            24,
        ),
        0.029,
    )
    .unwrap();
    Object::boolean(BooleanOp::Subtract, &body, &cutter, &Transform::IDENTITY).unwrap()
}

/// An outer wall facet of [`grooved_cylinder`] that touches the groove.
fn wall_facet_beside_groove(obj: &Object) -> FaceId {
    let groove: Vec<kernel::Point3> = obj
        .faces()
        .iter()
        .filter(|(_, f)| {
            matches!(f.surface, Some(kernel::SurfaceRef::Cylinder { radius, .. })
                if (radius - 0.003).abs() < 1e-9)
        })
        .flat_map(|(_, f)| obj.loop_positions(f.outer_loop).collect::<Vec<_>>())
        .collect();
    obj.faces()
        .iter()
        .find(|(_, f)| {
            matches!(f.surface, Some(kernel::SurfaceRef::Cylinder { radius, .. })
                if (radius - 0.020).abs() < 1e-9)
                && obj
                    .loop_positions(f.outer_loop)
                    .any(|p| groove.iter().any(|q| q.approx_eq(p, 1e-12)))
        })
        .map(|(id, _)| id)
        .expect("an outer wall facet meets the groove")
}

// ---------------------------------------------- radial offset, neighbors

/// Offsetting a cylinder wall moves vertices a groove's own cylinder walls
/// share; those walls would leave their cylinder. The offset refuses typed
/// with the object untouched, at any distance, instead of producing a face
/// whose claim no longer holds (outward, named as a bent neighbor).
#[test]
fn a_radial_offset_that_takes_a_neighbor_off_its_cylinder_refuses() {
    let obj = grooved_cylinder();
    obj.validate().expect("the fixture is valid");
    let face = wall_facet_beside_groove(&obj);
    for d in [0.0005, 0.002, 0.010, -0.0005, -0.002] {
        let mut o = obj.clone();
        let before = o.clone();
        let got = o.push_pull(face, d).map(|_| ());
        if d > 0.0 {
            assert_eq!(
                got,
                Err(PushPullError::WallNeighborNonPlanar),
                "distance {d}"
            );
        } else {
            // Inward, the groove's walls fold first: any typed refusal.
            assert!(got.is_err(), "distance {d}");
        }
        assert!(
            kernel::same_geometry_for_test(&o, &before, 0.0)
                && o.faces().len() == before.faces().len(),
            "untouched at {d}"
        );
    }
}

// ------------------------------------------------ document fixtures

/// The edges of `o` whose both ends lie at height `z`.
fn rim_at(doc: &Document, o: ObjectId, z: f64) -> Vec<EdgeId> {
    let obj = doc.object(o).unwrap();
    obj.edges()
        .keys()
        .filter(|&e| {
            obj.edge_endpoints(e)
                .is_some_and(|(a, b)| (a.z - z).abs() < 1e-9 && (b.z - z).abs() < 1e-9)
        })
        .collect()
}

fn chamfer(size: f64) -> BlendProfile {
    BlendProfile::Chamfer {
        setback_a: size,
        setback_b: size,
    }
}

fn round(size: f64) -> BlendProfile {
    BlendProfile::Round {
        radius: size,
        segments: 6,
    }
}

fn blend(doc: &mut Document, o: ObjectId, edges: Vec<EdgeId>, profile: BlendProfile) {
    let s = BlendSpec {
        edges,
        profile,
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    doc.blend_edges(o, &s).unwrap();
}

/// (size, intact) of every blend, smallest first.
fn blend_sizes(doc: &Document, o: ObjectId) -> Vec<(f64, bool)> {
    let mut v: Vec<(f64, bool)> = doc
        .blend_features(o)
        .unwrap()
        .iter()
        .map(|f| (f.size.unwrap_or(-1.0), f.intact))
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v
}

// ------------------------------------------- rims broken by raised walls

/// A regular octagonal prism, circumradius 20 mm, 30 mm tall, a vertex on
/// the +x axis, drawn and extruded with plain segments.
fn doc_octagon(doc: &mut Document) -> ObjectId {
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let p = |i: usize| {
            let a = std::f64::consts::TAU * (i % 8) as f64 / 8.0;
            p3(
                0.020 * kernel::trig::cos(a),
                0.020 * kernel::trig::sin(a),
                0.0,
            )
        };
        for i in 0..8 {
            sk.add_segment(p(i), p(i + 1)).unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, 0.030).unwrap().0
}

/// The side face of the octagon between its vertices at 0 and 45 degrees.
fn octagon_side(doc: &Document, o: ObjectId) -> FaceId {
    let obj = doc.object(o).unwrap();
    let a = std::f64::consts::FRAC_PI_8;
    let n = Vec3::new(kernel::trig::cos(a), kernel::trig::sin(a), 0.0);
    obj.faces()
        .iter()
        .find(|(_, f)| f.blend.is_none() && f.plane.normal().approx_eq(n, 1e-9))
        .map(|(id, _)| id)
        .expect("the side face")
}

/// Pushing a side of an octagonal prism raises walls at its slanted
/// neighbors, so the top's outline gains a step at each end of the pushed
/// side. The 1 mm rim blend around the top follows the step and comes
/// through closed, intact and at its size, out and in.
#[test]
fn a_rim_blend_follows_the_steps_a_side_push_raises() {
    for profile in [round(0.001), chamfer(0.001)] {
        for d in [0.010, 0.002, -0.002] {
            let mut doc = Document::new();
            let o = doc_octagon(&mut doc);
            let rim = rim_at(&doc, o, 0.030);
            assert_eq!(rim.len(), 8);
            blend(&mut doc, o, rim, profile.clone());
            let side = octagon_side(&doc, o);
            let out = doc
                .push_pull_near_blend(PushSite::World, o, side, d)
                .unwrap();
            assert!(
                matches!(out, BlendPush::Carried(_)),
                "{profile:?} at {d}: {out:?}"
            );
            let after = blend_sizes(&doc, o);
            assert_eq!(after.len(), 1, "{profile:?} at {d}");
            assert!(after[0].1, "{profile:?} at {d}: {after:?}");
            assert!(
                (after[0].0 - 0.001).abs() < 1e-9,
                "{profile:?} at {d}: {after:?}"
            );
            // The rim now runs round eight edges and the two steps: ten
            // edges of the outline, a round's six faces or a chamfer's one
            // each, and the object stays a closed solid.
            let per_edge = if matches!(profile, BlendProfile::Round { .. }) {
                6
            } else {
                1
            };
            assert_eq!(
                blend_face_count(&doc, o),
                10 * per_edge,
                "{profile:?} at {d}"
            );
            assert_eq!(
                doc.object(o).unwrap().edges().len(),
                if per_edge == 6 { 150 } else { 50 },
                "{profile:?} at {d}"
            );
            doc.object(o).unwrap().validate().unwrap();
        }
    }
}

/// A 120 x 80 x 30 mm box with a 44 mm slot, 16 mm wide with round ends,
/// cut 12 mm deep into its top, as the curves corpus builds it.
fn doc_slotted_box(doc: &mut Document) -> ObjectId {
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let c = [(0.0, 0.0), (0.120, 0.0), (0.120, 0.080), (0.0, 0.080)];
        for i in 0..4 {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            sk.add_segment(p3(a.0, a.1, 0.0), p3(b.0, b.1, 0.0))
                .unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    let body = doc.extrude_region(s, r, 0.030).unwrap().0;
    let z = 0.018;
    let plane =
        kernel::Plane::from_point_normal(p3(0.0, 0.0, z), Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let s = doc.add_sketch(plane);
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let half = std::f64::consts::PI;
        sk.add_segment(p3(0.038, 0.032, z), p3(0.082, 0.032, z))
            .unwrap();
        add_arc(sk, p3(0.082, 0.040, z), 0.008, -half / 2.0, half, 12);
        sk.add_segment(p3(0.082, 0.048, z), p3(0.038, 0.048, z))
            .unwrap();
        add_arc(sk, p3(0.038, 0.040, z), 0.008, half / 2.0, half, 12);
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    let cutter = doc.extrude_region(s, r, 0.014).unwrap().0;
    doc.boolean(BooleanOp::Subtract, body, cutter).unwrap().0
}

/// The slot's rim on the top: edges at 30 mm inside the slot's outline.
fn slot_rim(doc: &Document, o: ObjectId) -> Vec<EdgeId> {
    let obj = doc.object(o).unwrap();
    let inside = |p: kernel::Point3| p.x > 0.029 && p.x < 0.091 && p.y > 0.031 && p.y < 0.049;
    rim_at(doc, o, 0.030)
        .into_iter()
        .filter(|&e| {
            obj.edge_endpoints(e)
                .is_some_and(|(a, b)| inside(a) && inside(b))
        })
        .collect()
}

/// The slot's flat wall at y = 32 mm meets the slot's round ends at
/// slanted facets, so a push of it raises walls there and steps the top's
/// outline. The 1 mm rim blend round the slot follows, out and in.
///
/// The round pushed 0.5 mm in comes through with about 3700 facets, not
/// about 280: the swept round, built fresh on the same pushed solid round
/// the same 28 edges, makes the very same object (facet for facet, same
/// volume). Its steps are shorter than the round, and the sweep then
/// stations the whole rim finely (no facet longer than 0.8 mm). The
/// object is valid and loses what a 1 mm round should; the count is the
/// builder's, not the carry's.
#[test]
fn a_slot_rim_blend_follows_the_steps_a_slot_wall_push_raises() {
    for profile in [round(0.001), chamfer(0.001)] {
        for d in [0.010, 0.002, 0.0005, -0.0005, -0.002, -0.010] {
            let mut doc = Document::new();
            let o = doc_slotted_box(&mut doc);
            let rim = slot_rim(&doc, o);
            assert_eq!(rim.len(), 26);
            blend(&mut doc, o, rim, profile.clone());
            let wall = {
                let obj = doc.object(o).unwrap();
                obj.faces()
                    .iter()
                    .find(|(_, f)| {
                        f.blend.is_none()
                            && f.plane.normal().approx_eq(Vec3::new(0.0, 1.0, 0.0), 1e-9)
                            && obj
                                .loop_positions(f.outer_loop)
                                .all(|p| (p.y - 0.032).abs() < 1e-9)
                    })
                    .map(|(id, _)| id)
                    .expect("the slot wall")
            };
            let hash = doc.state_hash();
            let out = doc
                .push_pull_near_blend(PushSite::World, o, wall, d)
                .unwrap();
            // A 1 mm round fresh on the rim of the slot pushed 2 mm in
            // refuses at the step's foot, where the round end's first facet
            // meets the raised wall: the carried round can do no better.
            if let BlendPush::Fallback(kernel::DocumentError::Blend(
                kernel::BlendError::UnsupportedVertex { .. },
            )) = out
                && matches!(profile, BlendProfile::Round { .. })
                && d == 0.002
            {
                assert_eq!(doc.state_hash(), hash);
                continue;
            }
            assert!(
                matches!(out, BlendPush::Carried(_)),
                "{profile:?} at {d}: {out:?}"
            );
            let after = blend_sizes(&doc, o);
            assert_eq!(after.len(), 1, "{profile:?} at {d}");
            assert!(after[0].1, "{profile:?} at {d}: {after:?}");
            assert!(
                (after[0].0 - 0.001).abs() < 1e-9,
                "{profile:?} at {d}: {after:?}"
            );
            // The 26 rim edges gain the steps the push raises: a chamfer
            // adds eight faces, a round's count follows its facets. A
            // 0.5 mm push in with a round is left unpinned: it builds
            // thousands of faces (reported, not specified here).
            let faces = blend_face_count(&doc, o);
            match (&profile, d) {
                (BlendProfile::Chamfer { .. }, _) => assert_eq!(faces, 34, "at {d}"),
                (_, -0.0005) => {}
                (_, 0.0005) => assert_eq!(faces, 268, "at {d}"),
                _ => assert_eq!(faces, 286, "at {d}"),
            }
            doc.object(o).unwrap().validate().unwrap();
        }
    }
}

// ------------------------------------------- a derivation that disagrees

/// The trapezoid prism of the curves corpus: base 80 mm, top 40 mm, 30 mm
/// deep, 25 mm tall.
fn doc_trapezoid(doc: &mut Document) -> ObjectId {
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let c = [(0.0, 0.0), (0.080, 0.0), (0.060, 0.030), (0.020, 0.030)];
        for i in 0..4 {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            sk.add_segment(p3(a.0, a.1, 0.0), p3(b.0, b.1, 0.0))
                .unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, 0.025).unwrap().0
}

/// A plain push of the face beside a 5 mm chamfer on the trapezoid's obtuse
/// vertical edge takes the chamfer's record off its geometry. What is left
/// may read as a chamfer of another size on another corner; it is never
/// called the same blend, intact, at that other size.
#[test]
fn a_blend_whose_record_does_not_fit_is_not_read_as_another_blend() {
    for d in [-0.010, -0.002, -0.0005, 0.0005, 0.002, 0.010] {
        let mut doc = Document::new();
        let o = doc_trapezoid(&mut doc);
        let edge = edge_between(
            doc.object(o).unwrap(),
            p3(0.020, 0.030, 0.0),
            p3(0.020, 0.030, 0.025),
        );
        blend(&mut doc, o, vec![edge], chamfer(0.005));
        let id = doc.blend_features(o).unwrap()[0].id;
        assert!(
            doc.object(o).unwrap().blend_record_digest(id).is_some(),
            "the fresh blend carries its record"
        );
        let back = {
            let obj = doc.object(o).unwrap();
            obj.faces()
                .iter()
                .find(|(_, f)| {
                    f.blend.is_none() && f.plane.normal().approx_eq(Vec3::new(0.0, 1.0, 0.0), 1e-9)
                })
                .map(|(id, _)| id)
                .expect("the back face")
        };
        doc.apply_object_op(
            o,
            kernel::KernelOp::PushPull {
                face: back,
                distance: d,
            },
        )
        .unwrap();
        let after = blend_sizes(&doc, o);
        assert_eq!(after.len(), 1, "at {d}: the one feature stays: {after:?}");
        for (size, intact) in after {
            assert!(
                !intact || (size - 0.005).abs() < 1e-9,
                "at {d}: read intact at {size}"
            );
            // The misfit path ran: the record no longer replays on the
            // geometry, so the blend reads as not intact and removal refuses.
            assert!(!intact, "at {d}: a record that does not fit replayed");
        }
        assert!(
            doc.object(o).unwrap().remove_blend_for_test(id).is_err(),
            "at {d}: removal of a misfit blend must refuse"
        );
    }
}

// ------------------------------------- a tapered round whose record moved

/// A plain push of the back or bottom face of a unit box takes the record
/// of a tapered round on its front-top edge off its geometry (the edge
/// grows or shrinks). The derivation still finds a round; a handled round's
/// `radius` is not its size, so it is the same blend by kind and restores,
/// as it does with no record at all.
#[test]
fn a_tapered_round_whose_record_does_not_fit_still_restores() {
    let handled = |radius: f64, h: (f64, f64)| {
        let obj = unit_box();
        let edge = edge_between(&obj, p3(0.0, 0.0, 1.0), p3(1.0, 0.0, 1.0));
        let s = BlendSpec {
            edges: vec![edge],
            profile: round(radius),
            primary: None,
            corners: CornerStyle::Default,
            stops: None,
            handles: vec![
                kernel::RadiusHandle {
                    at: 0.0,
                    radius: h.0,
                },
                kernel::RadiusHandle {
                    at: 1.0,
                    radius: h.1,
                },
            ],
        };
        obj.blend_edges(&s).unwrap()
    };
    for (radius, h) in [(0.05, (0.05, 0.1)), (0.2, (0.05, 0.1)), (0.3, (0.1, 0.05))] {
        for n in [Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, -1.0)] {
            for d in [0.1, -0.1] {
                let (mut obj, report) = handled(radius, h);
                let id = report.blends[0];
                let face = face_with_normal(&obj, n);
                obj.push_pull(face, d).unwrap();
                let mut derived_only = obj.clone();
                derived_only.drop_blend_records_for_test();
                assert!(
                    derived_only.remove_blend_for_test(id).is_ok(),
                    "derivation alone, radius {radius} {h:?} {n:?} at {d}"
                );
                let got = obj.remove_blend_for_test(id).map(|_| ());
                assert_eq!(got, Ok(()), "radius {radius} {h:?} {n:?} at {d}");
            }
        }
    }
}

// ------------------------------- an open rim carried past a raised wall

/// The top edge of [`doc_octagon`] between its vertices `i` and `i + 1`.
fn octagon_top_edge(doc: &Document, o: ObjectId, i: usize) -> EdgeId {
    let p = |i: usize| {
        let a = std::f64::consts::TAU * (i % 8) as f64 / 8.0;
        p3(
            0.020 * kernel::trig::cos(a),
            0.020 * kernel::trig::sin(a),
            0.030,
        )
    };
    edge_between(doc.object(o).unwrap(), p(i), p(i + 1))
}

/// The side face of [`doc_octagon`] under its top edge `i`.
fn octagon_side_at(doc: &Document, o: ObjectId, i: usize) -> FaceId {
    let obj = doc.object(o).unwrap();
    let a = std::f64::consts::FRAC_PI_8 * (2 * i + 1) as f64;
    let n = Vec3::new(kernel::trig::cos(a), kernel::trig::sin(a), 0.0);
    obj.faces()
        .iter()
        .find(|(_, f)| f.blend.is_none() && f.plane.normal().approx_eq(n, 1e-9))
        .map(|(id, _)| id)
        .expect("the side face")
}

/// The octagon with a 1 mm round on every top edge but `skip`.
fn octagon_open_rim(skip: usize) -> (Document, ObjectId) {
    let mut doc = Document::new();
    let o = doc_octagon(&mut doc);
    let edges: Vec<EdgeId> = (0..8)
        .filter(|&i| i != skip)
        .map(|i| octagon_top_edge(&doc, o, i))
        .collect();
    blend(&mut doc, o, edges, round(0.001));
    (doc, o)
}

/// The blend faces of `o`.
fn blend_face_count(doc: &Document, o: ObjectId) -> usize {
    doc.object(o)
        .unwrap()
        .faces()
        .values()
        .filter(|f| f.blend.is_some())
        .count()
}

/// A rim round open at one top edge of the octagon ends at that edge's
/// two corners. Pushing the side under the open edge raises walls at
/// those corners; the round did not run through them, so it never grows
/// across the steps: the push is carried on its own seven edges (42
/// facets, intact, at its size), or, outward, falls back with the
/// document unchanged. Outward it falls back today: the walls stand where
/// the round ends and a fresh round of those seven edges refuses too.
#[test]
fn an_open_rim_is_not_extended_across_a_step_at_its_ends() {
    for d in [0.010, 0.002, -0.002] {
        let (mut doc, o) = octagon_open_rim(0);
        assert_eq!(blend_face_count(&doc, o), 42);
        let side = octagon_side_at(&doc, o, 0);
        let hash = doc.state_hash();
        let out = doc
            .push_pull_near_blend(PushSite::World, o, side, d)
            .unwrap();
        match out {
            BlendPush::Carried(_) => {}
            BlendPush::Fallback(kernel::DocumentError::Blend(
                kernel::BlendError::RadiusTooLarge { .. },
            )) if d > 0.0 => {
                assert_eq!(doc.state_hash(), hash, "at {d}");
                continue;
            }
            other => panic!("at {d}: {other:?}"),
        }
        assert_eq!(blend_face_count(&doc, o), 42, "at {d}");
        let after = blend_sizes(&doc, o);
        assert_eq!(after.len(), 1, "at {d}: {after:?}");
        assert!(after[0].1, "at {d}: {after:?}");
        assert!((after[0].0 - 0.001).abs() < 1e-9, "at {d}: {after:?}");
        doc.object(o).unwrap().validate().unwrap();
    }
}

/// The same open rim, pushed at a side whose top edge it rounds, away from
/// its open edge: the round ran through both corners of that side, so it
/// follows the steps the push raises there, as a closed rim does.
#[test]
fn an_open_rim_follows_the_steps_at_corners_it_ran_through() {
    for d in [0.010, 0.002, -0.002] {
        let (mut doc, o) = octagon_open_rim(4);
        let side = octagon_side_at(&doc, o, 0);
        let out = doc
            .push_pull_near_blend(PushSite::World, o, side, d)
            .unwrap();
        assert!(matches!(out, BlendPush::Carried(_)), "at {d}: {out:?}");
        // Seven edges and the two steps.
        assert_eq!(blend_face_count(&doc, o), 54, "at {d}");
        let after = blend_sizes(&doc, o);
        assert_eq!(after.len(), 1, "at {d}: {after:?}");
        assert!(after[0].1, "at {d}: {after:?}");
        assert!((after[0].0 - 0.001).abs() < 1e-9, "at {d}: {after:?}");
        doc.object(o).unwrap().validate().unwrap();
    }
}

// ------------------------- a chain through a corner of the pushed face

/// The vertical edge of [`doc_octagon`] at its vertex `i`.
fn octagon_vertical_edge(doc: &Document, o: ObjectId, i: usize) -> EdgeId {
    let a = std::f64::consts::TAU * (i % 8) as f64 / 8.0;
    let (x, y) = (0.020 * kernel::trig::cos(a), 0.020 * kernel::trig::sin(a));
    edge_between(doc.object(o).unwrap(), p3(x, y, 0.0), p3(x, y, 0.030))
}

/// A round chain over the corners of the octagon's side 0 (its top edge
/// and the verticals at either end). Pushing side 0 out raises walls at
/// both its ends, and a vertical round there no longer has its edge: the
/// round turns down the step instead, at a corner of the pushed face the
/// chain ran through. The carry either keeps every part of the chain or
/// falls back with nothing changed; it never comes through with less.
#[test]
fn a_chain_through_a_corner_of_the_pushed_face_is_never_carried_short() {
    type Pick = fn(&Document, ObjectId) -> Vec<EdgeId>;
    let chains: [(&str, Pick, usize); 3] = [
        (
            "top 0 + vertical 1",
            |d, o| vec![octagon_top_edge(d, o, 0), octagon_vertical_edge(d, o, 1)],
            12,
        ),
        (
            "vertical 0 + top 0",
            |d, o| vec![octagon_vertical_edge(d, o, 0), octagon_top_edge(d, o, 0)],
            12,
        ),
        (
            "vertical 0 + top 0 + vertical 1",
            |d, o| {
                vec![
                    octagon_vertical_edge(d, o, 0),
                    octagon_top_edge(d, o, 0),
                    octagon_vertical_edge(d, o, 1),
                ]
            },
            18,
        ),
    ];
    for (name, pick, faces) in chains {
        for d in [0.010, 0.002, -0.002] {
            let mut doc = Document::new();
            let o = doc_octagon(&mut doc);
            let edges = pick(&doc, o);
            blend(&mut doc, o, edges, round(0.001));
            assert_eq!(blend_face_count(&doc, o), faces, "{name}");
            let side = octagon_side_at(&doc, o, 0);
            let hash = doc.state_hash();
            let out = doc
                .push_pull_near_blend(PushSite::World, o, side, d)
                .unwrap();
            match out {
                BlendPush::Carried(_) => {}
                // In, the round cannot turn the corner the push moved, by
                // the wall it raises there: it falls back, naming it.
                BlendPush::Fallback(kernel::DocumentError::Blend(
                    kernel::BlendError::UnsupportedVertex { at },
                )) if d < 0.0 => {
                    // At the corner the push moved: a pushed-face corner of
                    // the chain, gone 2 mm in, at the top.
                    assert!((at.z - 0.030).abs() < 1e-9, "{name} at {d}: {at:?}");
                    assert!(
                        [0usize, 1].iter().any(|&i| {
                            let a = std::f64::consts::TAU * i as f64 / 8.0;
                            let n = std::f64::consts::FRAC_PI_8;
                            let x = 0.020 * kernel::trig::cos(a) + d * kernel::trig::cos(n);
                            let y = 0.020 * kernel::trig::sin(a) + d * kernel::trig::sin(n);
                            (at.x - x).abs() < 1e-9 && (at.y - y).abs() < 1e-9
                        }),
                        "{name} at {d}: {at:?}"
                    );
                    assert_eq!(doc.state_hash(), hash, "{name} at {d}");
                    continue;
                }
                other => panic!("{name} at {d}: {other:?}"),
            }
            assert_eq!(blend_face_count(&doc, o), faces, "{name} at {d}");
            let after = blend_sizes(&doc, o);
            assert_eq!(after.len(), 1, "{name} at {d}: {after:?}");
            assert!(after[0].1, "{name} at {d}: {after:?}");
            assert!(
                (after[0].0 - 0.001).abs() < 1e-9,
                "{name} at {d}: {after:?}"
            );
            doc.object(o).unwrap().validate().unwrap();
        }
    }
}

/// A rim round on two or three top edges of the octagon, one of them the
/// pushed side's. In, the end of the chain on the pushed side goes in with
/// it, where the wall the push raises stands across it: the round takes
/// the step back to where it ended, and comes through ending there. Out,
/// it ends where the pushed edge went (a convex corner). Through a corner
/// on the pushed side it always follows the step.
#[test]
fn a_rim_round_ending_on_the_pushed_side_is_carried_with_its_steps() {
    let cases: [(&[usize], f64, usize, usize); 9] = [
        (&[7, 0], -0.002, 12, 24),
        (&[7, 0], 0.002, 12, 18),
        (&[7, 0], 0.010, 12, 18),
        (&[0, 1], -0.002, 12, 24),
        (&[0, 1], 0.002, 12, 18),
        (&[0, 1], 0.010, 12, 18),
        (&[0, 1, 2], -0.002, 18, 30),
        (&[0, 1, 2], 0.002, 18, 24),
        (&[0, 1, 2], 0.010, 18, 24),
    ];
    for (chain, d, before, faces) in cases {
        let mut doc = Document::new();
        let o = doc_octagon(&mut doc);
        let edges: Vec<EdgeId> = chain
            .iter()
            .map(|&i| octagon_top_edge(&doc, o, i))
            .collect();
        blend(&mut doc, o, edges, round(0.001));
        assert_eq!(blend_face_count(&doc, o), before, "{chain:?}");
        let side = octagon_side_at(&doc, o, 0);
        let out = doc
            .push_pull_near_blend(PushSite::World, o, side, d)
            .unwrap();
        assert!(
            matches!(out, BlendPush::Carried(_)),
            "{chain:?} at {d}: {out:?}"
        );
        assert_eq!(blend_face_count(&doc, o), faces, "{chain:?} at {d}");
        let after = blend_sizes(&doc, o);
        assert_eq!(after.len(), 1, "{chain:?} at {d}: {after:?}");
        assert!(after[0].1, "{chain:?} at {d}: {after:?}");
        assert!(
            (after[0].0 - 0.001).abs() < 1e-9,
            "{chain:?} at {d}: {after:?}"
        );
        doc.object(o).unwrap().validate().unwrap();
    }
}
