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

/// `doc` is the one solid `sharp` becomes when its face is pushed as
/// ordinary geometry, `volume` mm3, with nothing left of any blend.
fn assert_is_the_sharp_push(
    doc: &Document,
    o: ObjectId,
    mut sharp: Document,
    face: FaceId,
    distance: f64,
    volume: f64,
    what: &str,
) {
    sharp
        .apply_object_op(o, kernel::KernelOp::PushPull { face, distance })
        .unwrap();
    assert_eq!(doc.visible_object_ids().len(), 1, "{what}: one solid");
    let now = doc.visible_object_ids()[0];
    let obj = doc.object(now).unwrap();
    obj.validate().unwrap();
    let got = obj.volume().unwrap() * 1e9;
    assert!((got - volume).abs() < 0.01, "{what}: volume {got} mm3");
    assert!(
        kernel::same_geometry_for_test(obj, sharp.object(o).unwrap(), 1e-9),
        "{what}: not the sharp push"
    );
    assert!(obj.faces().values().all(|f| f.blend.is_none()), "{what}");
    assert!(doc.blend_features(now).unwrap().is_empty(), "{what}");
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
        pick: None,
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

// ------------------------------------------- the slot rim, from geometry

type Vertex = (f64, f64);
type Outline = Vec<(Vertex, Option<Vertex>)>;

/// The outline of the slot of [`doc_slotted_box`] after its flat wall at
/// y = 32 mm is pushed by `d`: the wall at y = 32 mm + d, the two walls
/// x = 38 and x = 82 mm the push raises, the round ends' facets (with
/// their circle's center) and the wall y = 48 mm. Counterclockwise about
/// the slot, so the material is to the right of every edge.
fn pushed_slot_outline(d: f64) -> Outline {
    let half = std::f64::consts::PI;
    let arc = |c: (f64, f64), a0: f64, i: u32| {
        let a = a0 + half * f64::from(i) / 12.0;
        (
            c.0 + 0.008 * kernel::trig::cos(a),
            c.1 + 0.008 * kernel::trig::sin(a),
        )
    };
    let (right, left) = ((0.082, 0.040), (0.038, 0.040));
    // Each vertex with the circle of the edge that leaves it.
    let mut v = vec![
        ((0.038, 0.032 + d), None),
        ((0.082, 0.032 + d), None),
        ((0.082, 0.032), Some(right)),
    ];
    v.extend((1..12).map(|i| (arc(right, -half / 2.0, i), Some(right))));
    v.push(((0.082, 0.048), None));
    v.push(((0.038, 0.048), Some(left)));
    v.extend((1..12).map(|i| (arc(left, half / 2.0, i), Some(left))));
    v.push(((0.038, 0.032), None));
    v
}

/// The corners of `outline` moved `w` into the material and mitered: each
/// is where the moved lines of its two edges cross. A facet of a round end
/// moves with its two corners set out radially by `w`. Panics where an
/// edge would be used up.
fn offset_outline(outline: &[(Vertex, Option<Vertex>)], w: f64) -> Vec<Vertex> {
    let n = outline.len();
    let lines: Vec<((f64, f64), (f64, f64))> = (0..n)
        .map(|i| {
            let (a, circle) = outline[i];
            let b = outline[(i + 1) % n].0;
            let dir = (b.0 - a.0, b.1 - a.1);
            let from = match circle {
                Some(c) => {
                    let k = (0.008 + w) / 0.008;
                    (c.0 + (a.0 - c.0) * k, c.1 + (a.1 - c.1) * k)
                }
                None => {
                    let len = kernel::trig::hypot(dir.0, dir.1);
                    (a.0 + w * dir.1 / len, a.1 - w * dir.0 / len)
                }
            };
            (from, dir)
        })
        .collect();
    let out: Vec<(f64, f64)> = (0..n)
        .map(|i| {
            let ((p, u), (q, v)) = (lines[(i + n - 1) % n], lines[i]);
            let cross = u.0 * v.1 - u.1 * v.0;
            let t = ((q.0 - p.0) * v.1 - (q.1 - p.1) * v.0) / cross;
            (p.0 + t * u.0, p.1 + t * u.1)
        })
        .collect();
    for i in 0..n {
        let (a, b) = (out[i], out[(i + 1) % n]);
        let u = lines[i].1;
        assert!(
            (b.0 - a.0) * u.0 + (b.1 - a.1) * u.1 > 0.0,
            "edge {i} is used up at {w}"
        );
    }
    out
}

fn outline_area(p: &[(f64, f64)]) -> f64 {
    (0..p.len())
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            (a.0 * b.1 - b.0 * a.1) / 2.0
        })
        .sum()
}

/// The slot rim's blend of size `size` after the wall is pushed by `d`
/// stands where the profile says from every wall and from the top, right up
/// to the corners, where the strips miter: at each depth of the profile its
/// vertices lie on the outline moved out by that depth's width, every
/// mitered corner of that outline is one of them, and the volume taken off
/// the sharp push is the integral of the outlines' areas. All of it comes
/// from the outline above, not from the blend code.
fn assert_slot_rim_mitered(
    doc: &Document,
    o: ObjectId,
    mut sharp: Document,
    face: FaceId,
    d: f64,
    profile: &BlendProfile,
) {
    let what = format!("{profile:?} at {d}");
    // (depth below the top, width out from the wall), top down.
    let band: Vec<(f64, f64)> = match *profile {
        BlendProfile::Chamfer { setback_a, .. } => vec![(0.0, setback_a), (setback_a, 0.0)],
        BlendProfile::Round { radius, segments } => (0..=segments)
            .map(|k| {
                let a = std::f64::consts::FRAC_PI_2 * f64::from(k) / f64::from(segments);
                (
                    radius - radius * kernel::trig::cos(a),
                    radius - radius * kernel::trig::sin(a),
                )
            })
            .collect(),
        _ => unreachable!(),
    };
    sharp
        .apply_object_op(o, kernel::KernelOp::PushPull { face, distance: d })
        .unwrap();
    let outline = pushed_slot_outline(d);
    let area = |w: f64| outline_area(&offset_outline(&outline, w));
    let sharp_volume = sharp.object(o).unwrap().volume().unwrap();
    let from_outline = 0.120 * 0.080 * 0.030 - area(0.0) * 0.012;
    assert!(
        (sharp_volume - from_outline).abs() < 1e-13,
        "{what}: the outline is not the pushed slot: {sharp_volume} {from_outline}"
    );
    let obj = doc.object(o).unwrap();
    let points: Vec<kernel::Point3> = obj
        .faces()
        .values()
        .filter(|f| f.blend.is_some())
        .flat_map(|f| obj.loop_positions(f.outer_loop).collect::<Vec<_>>())
        .collect();
    let mut stray: f64 = 0.0;
    let mut missing: f64 = 0.0;
    for &(s, w) in &band {
        let ring = offset_outline(&outline, w);
        let at: Vec<_> = points
            .iter()
            .filter(|p| (p.z - (0.030 - s)).abs() < 1e-9)
            .collect();
        for p in &at {
            let off = (0..ring.len())
                .map(|i| {
                    let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                    let u = (b.0 - a.0, b.1 - a.1);
                    let t = (((p.x - a.0) * u.0 + (p.y - a.1) * u.1) / (u.0 * u.0 + u.1 * u.1))
                        .clamp(0.0, 1.0);
                    kernel::trig::hypot(p.x - a.0 - t * u.0, p.y - a.1 - t * u.1)
                })
                .fold(f64::MAX, f64::min);
            stray = stray.max(off);
        }
        for c in &ring {
            let off = at
                .iter()
                .map(|p| kernel::trig::hypot(p.x - c.0, p.y - c.1))
                .fold(f64::MAX, f64::min);
            missing = missing.max(off);
        }
    }
    // The area is quadratic in the width and the width linear in the depth
    // on each facet of the profile, so Simpson's rule is exact.
    let want: f64 = band
        .windows(2)
        .map(|p| {
            let ((s0, w0), (s1, w1)) = (p[0], p[1]);
            let a0 = area(0.0);
            (s1 - s0) / 6.0 * (area(w0) + 4.0 * area((w0 + w1) / 2.0) + area(w1) - 6.0 * a0)
        })
        .sum();
    let got = sharp_volume - obj.volume().unwrap();
    assert!(
        points
            .iter()
            .all(|p| band.iter().any(|b| (p.z - (0.030 - b.0)).abs() < 1e-9)),
        "{what}: a blend vertex between the profile's depths"
    );
    assert!(stray < 1e-9, "{what}: a vertex {stray:e} m off its outline");
    assert!(
        missing < 1e-9,
        "{what}: a mitered corner {missing:e} m short"
    );
    assert!(
        ((got - want) / want).abs() < 1e-8,
        "{what}: removed {got:e}, mitered {want:e}"
    );
    // One face on each edge of the outline for each facet of the profile.
    assert_eq!(
        blend_face_count(doc, o),
        outline.len() * (band.len() - 1),
        "{what}"
    );
}

/// The slot's flat wall at y = 32 mm meets the slot's round ends at
/// slanted facets, so a push of it raises walls there and steps the top's
/// outline. The 1 mm rim blend round the slot follows, out and in, over
/// steps shorter than itself too, and miters at every corner of the new
/// outline.
#[test]
fn a_slot_rim_blend_follows_the_steps_a_slot_wall_push_raises() {
    for profile in [round(0.001), chamfer(0.001)] {
        for d in [0.010, 0.002, 0.0005, -0.0005, -0.002, -0.010] {
            let mut doc = Document::new();
            let o = doc_slotted_box(&mut doc);
            let rim = slot_rim(&doc, o);
            assert_eq!(rim.len(), 26);
            let sharp = doc.clone();
            blend(&mut doc, o, rim, profile.clone());
            let slot_wall = |doc: &Document| {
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
            let wall = slot_wall(&doc);
            let out = doc
                .push_pull_near_blend(PushSite::World, o, wall, d)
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
            doc.object(o).unwrap().validate().unwrap();
            // The 26 rim edges gain the two walls the push raises.
            let face = slot_wall(&sharp);
            assert_slot_rim_mitered(&doc, o, sharp, face, d, &profile);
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
            pick: None,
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
/// the round ends, and a fresh round of those seven edges builds at no size
/// there, so the edges are refused as ones that cannot be filleted.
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
                kernel::BlendError::UnsupportedEdge,
            )) if d > 0.0 => {
                assert_eq!(doc.state_hash(), hash, "at {d}");
                continue;
            }
            BlendPush::Fallback(kernel::DocumentError::Blend(
                kernel::BlendError::RadiusTooLarge { max, .. },
            )) if d > 0.0 && max > 0.0 => {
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
/// chain ran through. The carry either keeps every part of the chain or,
/// where it cannot, removes the whole round with the sharp push; it never
/// comes through with less.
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
            let sharp = doc.clone();
            let edges = pick(&doc, o);
            blend(&mut doc, o, edges, round(0.001));
            assert_eq!(blend_face_count(&doc, o), faces, "{name}");
            let side = octagon_side_at(&doc, o, 0);
            let out = doc
                .push_pull_near_blend(PushSite::World, o, side, d)
                .unwrap();
            assert!(
                matches!(out, BlendPush::Carried(_)),
                "{name} at {d}: {out:?}"
            );
            // In, the round cannot turn the corner the push moved, by the
            // wall it raises there, and the plain push of the rounded prism
            // leaves more behind than the round ever took.
            if d < 0.0 && blend_sizes(&doc, o).is_empty() {
                let face = octagon_side_at(&sharp, o, 0);
                assert_is_the_sharp_push(&doc, o, sharp, face, d, 33_022.685, name);
                continue;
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
