//! Executable specs for offsetting a face whose boundary holds a round
//! notch or boss made by push/pull (DEVELOPMENT.md rule 3).
//!
//! The contract under test:
//! - the facets of a round wall's rim offset as the circle they are facets
//!   of, exactly as a circle that is only drawn on the face does, so a
//!   distance far past one facet's length has a result;
//! - what the preview reads ([`Document::plane_region_profile`]) and what
//!   the draft commits ([`Sketch::offset_region`]) are the same outline;
//! - the rim stays the solid's own edge: it is not listed as drawing, it
//!   carries no curve in the working sketch, and removing it is refused;
//! - a distance that already worked with the rim as straight facets gives
//!   the same outline as before;
//! - a distance the face really cannot absorb is still a typed refusal.

use kernel::trig;
use kernel::{
    CurveGeom, Document, DocumentError, FaceId, KernelOp, Material, ObjectId, OffsetError,
    OffsetLoop, Plane, Point3, Profile, Rgba8, Sketch, Vec3, offset_profile, tol,
};
use std::f64::consts::PI;

/// The notch: half a circle about the middle of the top's front edge.
const CENTER: Point3 = Point3 {
    x: 1.0,
    y: 0.0,
    z: 1.0,
};
const RADIUS: f64 = 0.3;

fn top() -> Plane {
    Plane::from_point_normal(CENTER, Vec3::new(0.0, 0.0, 1.0)).unwrap()
}

fn t(x: f64, y: f64) -> Point3 {
    Point3::new(x, y, 1.0)
}

fn ring(w: &mut Sketch, pts: &[Point3]) {
    for i in 0..pts.len() {
        w.add_segment(pts[i], pts[(i + 1) % pts.len()]).unwrap();
    }
}

/// A 2 x 2 x 1 box standing on the ground.
fn boxdoc() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let ground =
        Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let s = doc.add_sketch(ground);
    ring(
        doc.sketch_mut(s).unwrap(),
        &[(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)].map(|(x, y)| Point3::new(x, y, 0.0)),
    );
    let r = doc.extrudable_regions(s).unwrap()[0];
    let (o, _) = doc.extrude_region(s, r, 1.0).unwrap();
    (doc, o)
}

/// The half circle about `CENTER` in `n` facets, right to left.
fn half_circle(n: usize) -> Vec<Point3> {
    (0..=n)
        .map(|i| {
            let a = PI * i as f64 / n as f64;
            t(
                CENTER.x + RADIUS * trig::cos(a),
                CENTER.y + RADIUS * trig::sin(a),
            )
        })
        .collect()
}

/// Draws the half circle on the box top as one curve.
fn draw_half_circle(doc: &mut Document, o: ObjectId, n: usize) {
    doc.draft(top(), None, &[o], "Arc", |w| {
        w.begin_curve_with(CurveGeom {
            center: CENTER,
            radius: RADIUS,
        })?;
        for s in half_circle(n).windows(2) {
            w.add_segment(s[0], s[1])?;
        }
        w.end_curve();
        Ok(())
    })
    .unwrap();
}

/// The top-plane face holding (`inside`) or not holding the half disc.
fn top_face(doc: &Document, o: ObjectId, disc: bool) -> FaceId {
    let obj = doc.object(o).unwrap();
    obj.faces()
        .iter()
        .filter(|(_, f)| f.plane.normal().z > 0.9 && f.plane.signed_distance(CENTER).abs() < 1e-9)
        .find(|(_, f)| {
            let far = obj.loop_positions(f.outer_loop).any(|p| p.y > 1.0);
            far != disc
        })
        .map(|(id, _)| id)
        .expect("the face")
}

/// A box with the half disc pushed (`distance` < 0: a pocket) or pulled.
fn notched(n: usize, distance: f64) -> (Document, ObjectId) {
    let (mut doc, o) = boxdoc();
    draw_half_circle(&mut doc, o, n);
    let face = top_face(&doc, o, true);
    doc.apply_object_op(o, KernelOp::PushPull { face, distance })
        .unwrap();
    doc.object(o).unwrap().validate().unwrap();
    (doc, o)
}

/// The key of the big region of the top (the one reaching the back edge).
fn big_region(doc: &Document, o: ObjectId) -> u64 {
    doc.plane_units(top(), None, &[o])
        .unwrap()
        .regions
        .iter()
        .find(|r| r.outer.iter().any(|p| p.y > 1.9) && r.outer.iter().any(|p| p.y < 0.1))
        .expect("the big region")
        .key
}

fn big_profile(doc: &Document, o: ObjectId) -> Profile {
    doc.plane_region_profile(top(), None, &[o], big_region(doc, o))
        .unwrap()
}

/// The outline `d` inside the notched top: sides `d` in, notch `d` wider.
fn assert_true_offset(lp: &OffsetLoop, d: f64) {
    let r = RADIUS + d;
    let mut on_arc = 0;
    for (k, &p) in lp.points.iter().enumerate() {
        let to_center = (p - CENTER).length();
        let to_side = p.x.min(2.0 - p.x).min(p.y).min(2.0 - p.y);
        assert!(
            to_center >= r - tol::PLANE_DIST && to_side >= d - tol::PLANE_DIST,
            "offset {d}: {p:?} is closer than the distance"
        );
        assert!(
            (to_center - r).abs() <= tol::PLANE_DIST || (to_side - d).abs() <= tol::PLANE_DIST,
            "offset {d}: {p:?} is farther than the distance"
        );
        if let Some(g) = lp.curves[k] {
            assert!(g.center.approx_eq(CENTER, tol::PLANE_DIST));
            assert!((g.radius - r).abs() <= tol::PLANE_DIST);
            on_arc += 1;
        }
    }
    assert!(on_arc >= 3, "offset {d}: the notch side is a true arc");
}

/// Commits the offset as the Offset tool does, in one undo step.
fn commit(doc: &mut Document, o: ObjectId, d: f64) {
    let key = big_region(doc, o);
    let before = doc.save();
    doc.begin_draft(top(), None, &[o], "Offset").unwrap();
    let region = doc.draft_region_by_key(key).unwrap();
    doc.draft_sketch_mut()
        .unwrap()
        .offset_region(region, d)
        .unwrap_or_else(|e| panic!("commit of {d} refused: {e:?}"));
    doc.end_draft().unwrap();
    let obj = doc.object(o).unwrap();
    obj.validate().unwrap();
    let after = doc.save();
    assert_eq!(Document::load(&after).unwrap().save(), after, "reopens");
    doc.undo().unwrap();
    assert_eq!(doc.save(), before, "one undo step, exact");
    doc.redo().unwrap();
    assert_eq!(doc.save(), after, "redo exact");
}

/// Up to where the wider notch reaches the box's sides (about 0.417): from
/// there the front edges are gone from the outline, which the offset does
/// not build, for a drawn circle either.
const FAR: [f64; 6] = [0.046, 0.08, 0.1, 0.2, 0.3, 0.4];

#[test]
fn inward_offset_beside_a_round_pocket_and_a_round_boss() {
    for push in [-0.4, 0.4] {
        let (doc, o) = notched(24, push);
        let profile = big_profile(&doc, o);
        for d in FAR {
            let off = offset_profile(&profile, -d)
                .unwrap_or_else(|e| panic!("push {push}, offset {d} refused: {e:?}"));
            assert_true_offset(&off.outer, d);
            let mut doc = doc.clone();
            commit(&mut doc, o, -d);
            let drawn = doc
                .object(o)
                .unwrap()
                .edges()
                .values()
                .filter_map(|e| e.curve)
                .filter(|g| (g.radius - RADIUS - d).abs() <= tol::PLANE_DIST)
                .count();
            assert!(drawn >= 3, "push {push}, offset {d}: a true arc was drawn");
        }
    }
}

/// More segments used to fail sooner.
#[test]
fn a_finely_segmented_notch_offsets_as_far() {
    let (doc, o) = notched(48, -0.4);
    let profile = big_profile(&doc, o);
    for d in [0.03, 0.08, 0.3] {
        let off = offset_profile(&profile, -d).unwrap_or_else(|e| panic!("{d}: {e:?}"));
        assert_true_offset(&off.outer, d);
    }
}

/// A line drawn from the middle of a rim facet: the cut facet is still a
/// piece of the circle.
#[test]
fn a_drawn_line_cutting_a_rim_facet_does_not_stop_the_offset() {
    let (mut doc, o) = notched(24, -0.4);
    let arc = half_circle(24);
    let mid = Point3::ORIGIN + (arc[10].to_vec() + arc[11].to_vec()) * 0.5;
    doc.draft(top(), None, &[o], "Line", |w| {
        w.add_segment(mid, t(mid.x, 2.0)).map(|_| ())
    })
    .unwrap();
    let units = doc.plane_units(top(), None, &[o]).unwrap();
    assert_eq!(units.regions.len(), 2, "the line cut the top in two");
    for r in &units.regions {
        let profile = doc.plane_region_profile(top(), None, &[o], r.key).unwrap();
        let off = offset_profile(&profile, -0.08).expect("offsets");
        for p in &off.outer.points {
            assert!((*p - CENTER).length() >= RADIUS + 0.08 - tol::PLANE_DIST);
        }
        assert!(off.outer.curves.iter().any(Option::is_some));
    }
}

/// The circle between a painted face and its neighbor is the solid's own
/// edge too (the paint boundary), and offsets as a circle.
#[test]
fn a_painted_half_disc_does_not_stop_the_offset() {
    let (mut doc, o) = boxdoc();
    draw_half_circle(&mut doc, o, 24);
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30)));
    let face = top_face(&doc, o, true);
    doc.paint_face(o, face, Some(red)).unwrap();
    let off = offset_profile(&big_profile(&doc, o), -0.08).expect("offsets");
    assert_true_offset(&off.outer, 0.08);
}

#[test]
fn the_rim_stays_the_solids_own_edge() {
    let (mut doc, o) = notched(24, -0.4);
    let units = doc.plane_units(top(), None, &[o]).unwrap();
    assert!(units.units.is_empty(), "no rim facet is listed as drawing");
    // An extrusion of the region reads the same profile as before.
    let profile = big_profile(&doc, o);
    assert!((0..profile.outer().len()).all(|k| profile.outer_curve(k).is_none()));

    let before = doc.save();
    doc.begin_draft(top(), None, &[o], "Erase").unwrap();
    let w = doc.draft_sketch_mut().unwrap();
    assert!(w.edges().values().all(|e| e.curve.is_none()));
    let arc = half_circle(24);
    let e = w.edge_at_positions(arc[10], arc[11]).expect("a rim facet");
    w.remove_edge(e).unwrap();
    assert_eq!(
        doc.end_draft().err(),
        Some(DocumentError::DraftBoundaryEdgeTouched)
    );
    assert!(doc.cancel_draft());
    assert_eq!(doc.save(), before);
}

/// A distance the straight facets absorb gives the outline it always gave:
/// the offset of the bare polygon.
#[test]
fn an_offset_that_already_worked_is_unchanged() {
    for push in [-0.4, 0.4] {
        let (doc, o) = notched(24, push);
        let profile = big_profile(&doc, o);
        let bare = Profile::new(
            profile.plane(),
            profile.outer().to_vec(),
            profile.holes().to_vec(),
        )
        .unwrap();
        for d in [-0.044, -0.02, -0.001, 0.01, 0.1] {
            assert_eq!(
                offset_profile(&profile, d).unwrap(),
                offset_profile(&bare, d).unwrap(),
                "push {push}, offset {d}"
            );
        }
    }
}

#[test]
fn a_distance_the_face_cannot_absorb_is_still_refused() {
    let (doc, o) = notched(24, -0.4);
    let profile = big_profile(&doc, o);
    for d in [0.9, 1.0, 1.5] {
        assert_eq!(
            offset_profile(&profile, -d),
            Err(OffsetError::OffsetCollapsed),
            "{d}"
        );
    }
    assert_eq!(
        offset_profile(&profile, 0.0),
        Err(OffsetError::OffsetTooSmall)
    );
}

/// A flat facet of a lying cylinder: its short ends claim the end caps'
/// circles, which stand across the facet's plane and are no part of its
/// outline. The facet offsets as the rectangle it is, and past half its
/// width it is refused as before.
#[test]
fn a_facet_of_a_lying_cylinder_offsets_as_a_rectangle() {
    let mut doc = Document::new();
    let wall =
        Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, -1.0, 0.0)).unwrap();
    let s = doc.add_sketch(wall);
    let n = 12;
    let at = |i: usize| {
        let a = 2.0 * PI * (i % n) as f64 / n as f64;
        Point3::new(trig::cos(a), 0.0, trig::sin(a))
    };
    let sk = doc.sketch_mut(s).unwrap();
    sk.begin_curve_with(CurveGeom {
        center: Point3::new(0.0, 0.0, 0.0),
        radius: 1.0,
    })
    .unwrap();
    for i in 0..n {
        sk.add_segment(at(i), at(i + 1)).unwrap();
    }
    sk.end_curve();
    let r = doc.extrudable_regions(s).unwrap()[0];
    let (o, _) = doc.extrude_region(s, r, 2.0).unwrap();
    let facet = doc
        .object(o)
        .unwrap()
        .faces()
        .values()
        .find(|f| f.plane.normal().y.abs() < 0.1)
        .unwrap()
        .plane;
    let key = doc.plane_units(facet, None, &[o]).unwrap().regions[0].key;
    let profile = doc.plane_region_profile(facet, None, &[o], key).unwrap();
    let width = (at(1) - at(0)).length();
    let off = offset_profile(&profile, -0.4 * width).unwrap();
    assert_eq!(off.outer.points.len(), 4);
    assert!(off.outer.curves.iter().all(Option::is_none));
    assert_eq!(
        offset_profile(&profile, -0.6 * width),
        Err(OffsetError::OffsetCollapsed)
    );
}

/// Pushing the half disc changes nothing for the offset beside it: the same
/// distances have a result, and the same ones have none.
#[test]
fn a_pushed_notch_offsets_as_far_as_a_drawn_one() {
    let (mut drawn, od) = boxdoc();
    draw_half_circle(&mut drawn, od, 24);
    let drawn = big_profile(&drawn, od);
    let (pushed, op) = notched(24, -0.4);
    let pushed = big_profile(&pushed, op);
    for d in FAR.into_iter().chain([0.41, 0.42, 0.5, 0.9]) {
        assert_eq!(
            offset_profile(&pushed, -d).is_ok(),
            offset_profile(&drawn, -d).is_ok(),
            "{d}"
        );
    }
}

// ------------------------------------------- one circle, whatever the size

/// The notched box of any height, the notch about `(cx, 0)`.
fn notched_at(height: f64, cx: f64, push: f64) -> (Document, ObjectId, Point3) {
    let mut doc = Document::new();
    let ground =
        Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let s = doc.add_sketch(ground);
    ring(
        doc.sketch_mut(s).unwrap(),
        &[(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)].map(|(x, y)| Point3::new(x, y, 0.0)),
    );
    let r = doc.extrudable_regions(s).unwrap()[0];
    let (o, _) = doc.extrude_region(s, r, height).unwrap();
    let c = Point3::new(cx, 0.0, height);
    let plane = Plane::from_point_normal(c, Vec3::new(0.0, 0.0, 1.0)).unwrap();
    doc.draft(plane, None, &[o], "Arc", |w| {
        w.begin_curve_with(CurveGeom {
            center: c,
            radius: RADIUS,
        })?;
        for s in rim(c).windows(2) {
            w.add_segment(s[0], s[1])?;
        }
        w.end_curve();
        Ok(())
    })
    .unwrap();
    let obj = doc.object(o).unwrap();
    let face = obj
        .faces()
        .iter()
        .find(|(_, f)| {
            f.plane.normal().z > 0.9 && obj.loop_positions(f.outer_loop).all(|p| p.y < 1.0)
        })
        .map(|(id, _)| id)
        .unwrap();
    doc.apply_object_op(
        o,
        KernelOp::PushPull {
            face,
            distance: push,
        },
    )
    .unwrap();
    (doc, o, c)
}

/// The half circle about `c` in 24 facets, right to left.
fn rim(c: Point3) -> Vec<Point3> {
    (0..=24)
        .map(|i| {
            let a = PI * i as f64 / 24.0;
            Point3::new(
                c.x + RADIUS * trig::cos(a),
                c.y + RADIUS * trig::sin(a),
                c.z,
            )
        })
        .collect()
}

fn to_segment(p: Point3, a: Point3, b: Point3) -> f64 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
    (a + ab * t - p).length()
}

/// What is wrong with `lp` as `profile`'s outline moved `d` inward beside
/// the notch about `c`, if anything: it must keep its distance from every
/// source edge (less what a chord of the wider arc cuts off), run along the
/// notch one way only, and take the notch as one circle.
fn fault(profile: &Profile, lp: &OffsetLoop, c: Point3, d: f64) -> Option<String> {
    let src = profile.outer();
    let sagitta = (RADIUS + d) * (1.0 - trig::cos(PI / 48.0)) + 1e-6;
    let n = lp.points.len();
    let mut circles: Vec<CurveGeom> = Vec::new();
    for k in 0..n {
        let (a, b) = (lp.points[k], lp.points[(k + 1) % n]);
        for i in 0..=8 {
            let p = a + (b - a) * (f64::from(i) / 8.0);
            let near = (0..src.len())
                .map(|j| to_segment(p, src[j], src[(j + 1) % src.len()]))
                .fold(f64::INFINITY, f64::min);
            if near < d - sagitta {
                return Some(format!("{p:?} is {near} from the source"));
            }
        }
        if let Some(g) = lp.curves[k] {
            // Material outside the notch, on the left: clockwise about it.
            let turn = (a - c).cross(b - c).z;
            if turn >= 0.0 {
                return Some(format!("{a:?} to {b:?} runs back along the arc"));
            }
            if !circles.contains(&g) {
                circles.push(g);
            }
        }
    }
    (circles.len() > 1).then(|| format!("{} circles for one notch", circles.len()))
}

/// A line drawn from the middle of any rim facet, on boxes of many sizes.
/// The cut facet's circle comes from its wall and the whole facets' from
/// the edges themselves; the two differ by rounding at some sizes and must
/// still be one circle.
#[test]
fn a_cut_rim_facet_never_makes_the_offset_double_back() {
    let mut bad: Vec<String> = Vec::new();
    let (mut arcs, mut refused) = (0, 0);
    for (height, cx, push) in [
        (0.7, 1.0, -0.4),
        (0.7, 1.0, 0.4),
        (0.6, 1.0, -0.4),
        (0.8, 0.9, -0.4),
        (0.9, 1.0, 0.4),
        (1.0, 1.0, -0.4),
        (1.1, 1.1, -0.4),
        (1.3, 1.1, 0.4),
        (1.7, 0.9, -0.4),
        (2.4, 1.0, -0.4),
    ] {
        let (doc, o, c) = notched_at(height, cx, push);
        let plane = Plane::from_point_normal(c, Vec3::new(0.0, 0.0, 1.0)).unwrap();
        let arc = rim(c);
        for facet in 0..24 {
            let mid = Point3::ORIGIN + (arc[facet].to_vec() + arc[facet + 1].to_vec()) * 0.5;
            for x in [0.4, 0.7, 1.0, 1.4, 1.7] {
                let mut doc = doc.clone();
                doc.draft(plane, None, &[o], "Line", |w| {
                    w.add_segment(mid, Point3::new(x, 2.0, height)).map(|_| ())
                })
                .unwrap();
                for r in &doc.plane_units(plane, None, &[o]).unwrap().regions {
                    let profile = doc.plane_region_profile(plane, None, &[o], r.key).unwrap();
                    for d in [0.05, 0.08, 0.12, 0.2, 0.3, 0.45, 0.6] {
                        let Ok(off) = offset_profile(&profile, -d) else {
                            refused += 1;
                            continue;
                        };
                        if off.outer.curves.iter().all(Option::is_none) {
                            continue;
                        }
                        arcs += 1;
                        if let Some(why) = fault(&profile, &off.outer, c, d) {
                            bad.push(format!(
                                "h {height} cx {cx} push {push} facet {facet} x {x} d {d}: {why}"
                            ));
                        }
                    }
                }
            }
        }
    }
    println!("{arcs} arcs, {refused} refused, {} bad", bad.len());
    assert!(arcs > 1000);
    assert!(
        bad.is_empty(),
        "{} of {arcs} wrong, first: {:#?}",
        bad.len(),
        &bad[..bad.len().min(12)]
    );
}

/// The same drawing on boxes of two heights offsets the same way: the
/// height changes nothing in the plane.
#[test]
fn the_box_height_does_not_change_the_offset() {
    let outlines = |height: f64| -> Vec<Option<usize>> {
        let (mut doc, o, c) = notched_at(height, 1.0, -0.4);
        let plane = Plane::from_point_normal(c, Vec3::new(0.0, 0.0, 1.0)).unwrap();
        let arc = rim(c);
        let mid = Point3::ORIGIN + (arc[4].to_vec() + arc[5].to_vec()) * 0.5;
        doc.draft(plane, None, &[o], "Line", |w| {
            w.add_segment(mid, Point3::new(1.0, 2.0, height))
                .map(|_| ())
        })
        .unwrap();
        let mut regions = doc.plane_units(plane, None, &[o]).unwrap().regions;
        regions.sort_by_key(|r| r.outer.len());
        regions
            .iter()
            .flat_map(|r| {
                let p = doc.plane_region_profile(plane, None, &[o], r.key).unwrap();
                [0.05, 0.08, 0.12, 0.2].map(|d| {
                    offset_profile(&p, -d)
                        .ok()
                        .map(|off| off.outer.points.len())
                })
            })
            .collect()
    };
    let want = outlines(1.0);
    for h in [0.6, 0.7, 0.8, 1.3, 2.4] {
        assert_eq!(outlines(h), want, "height {h}");
    }
}

/// A round solid standing with one facet flush against the box's straight
/// side lends that side no arc: the side is the box's.
#[test]
fn another_solids_round_wall_gives_a_straight_side_no_arc() {
    let (mut doc, o) = notched(24, -0.4);
    let (n, r) = (24usize, 0.3);
    let c = Point3::new(2.0 + r * trig::cos(PI / n as f64), 1.0, 0.0);
    let ground = Plane::from_point_normal(c, Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let s = doc.add_sketch(ground);
    let pts: Vec<Point3> = (0..n)
        .map(|i| {
            let a = PI * (2 * i + 1) as f64 / n as f64;
            Point3::new(c.x + r * trig::cos(a), c.y + r * trig::sin(a), 0.0)
        })
        .collect();
    let sk = doc.sketch_mut(s).unwrap();
    sk.begin_curve_with(CurveGeom {
        center: c,
        radius: r,
    })
    .unwrap();
    ring(sk, &pts);
    sk.end_curve();
    let region = doc.extrudable_regions(s).unwrap()[0];
    let (round, _) = doc.extrude_region(s, region, 1.0).unwrap();
    for objs in [[o, round], [round, o]] {
        let units = doc.plane_units(top(), None, &objs).unwrap();
        let key = units
            .regions
            .iter()
            .find(|r| r.outer.iter().any(|p| p.x < 0.1))
            .unwrap()
            .key;
        let profile = doc.plane_region_profile(top(), None, &objs, key).unwrap();
        for d in [0.1, 0.2] {
            let off = offset_profile(&profile, -d).unwrap();
            assert_true_offset(&off.outer, d);
        }
    }
}
