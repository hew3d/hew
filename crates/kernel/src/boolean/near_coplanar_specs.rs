//! What the treatment of almost coplanar faces must leave alone, each held
//! against the same boolean with it turned off ([`NEAR_COPLANAR_OFF`]):
//! the bytes of every result where no face moves and no pair is answered
//! two ways, a patch that cannot be moved cleanly, and imported operands.

use super::*;
use crate::{BlendProfile, BlendSpec, Document, ObjectId};
use proptest::prelude::*;

const OPS: [BooleanOp; 3] = [BooleanOp::Union, BooleanOp::Subtract, BooleanOp::Intersect];

fn poses() -> [Transform; 5] {
    [
        ((0.3, 0.5, 0.8), 2.1, (0., 0., 0.)),
        ((0.3, 0.5, 0.8), 0.7, (3.7, -1.2, 0.4)),
        ((1.0, 0.0, 0.0), 0.7, (0., 0., 0.)),
        ((-0.6, 0.2, 0.75), 1.3, (-12.5, 40.25, 7.0)),
        ((0.1, -0.9, 0.4), 4.0, (0.25, 0.5, -3.0)),
    ]
    .map(|((ax, ay, az), angle, (ox, oy, oz))| {
        Transform::rotation(Vec3::new(ax, ay, az), angle)
            .unwrap()
            .then(&Transform::translation(Vec3::new(ox, oy, oz)))
    })
}

fn p3(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

/// The prism along y over the (x, z) ring, from `y0` to `y1`, placed by `t`.
fn xz_prism(t: &Transform, ring: &[(f64, f64)], y0: f64, y1: f64) -> Object {
    let pts: Vec<Point3> = ring
        .iter()
        .map(|&(x, z)| t.apply_point(p3(x, y0, z)))
        .collect();
    let n = t.apply_vector(Vec3::new(0., -1., 0.));
    let plane = Plane::from_point_normal(pts[0], n).unwrap();
    let profile = crate::Profile::new(plane, pts, vec![]).unwrap();
    Object::from_extrusion(&profile, -(y1 - y0)).unwrap()
}

/// The 10 x 10 x 1 m slab -5..5 x -5..5 x -1..0, placed by `t`.
fn slab(t: &Transform) -> Object {
    xz_prism(t, &[(-5., -1.), (5., -1.), (5., 0.), (-5., 0.)], -5., 5.)
}

/// Footprint x -2.5..2.5, y -2.5..2.7, bottom z = -0.5, top z = c - th x.
fn cutter(t: &Transform, th: f64, c: f64) -> Object {
    let ring = [
        (-2.5, -0.5),
        (2.5, -0.5),
        (2.5, c - 2.5 * th),
        (-2.5, c + 2.5 * th),
    ];
    xz_prism(t, &ring, -2.5, 2.7)
}

type Outcome = Result<Object, BooleanError>;

fn run(op: BooleanOp, a: &Object, b: &Object, t: &Transform) -> Outcome {
    execute(op, a, b, t, &mut BooleanTidy::default())
}

/// Turns the treatment off until it is dropped, a panic included.
struct Off;

impl Off {
    fn new() -> Off {
        NEAR_COPLANAR_OFF.with(|c| c.set(true));
        Off
    }
}

impl Drop for Off {
    fn drop(&mut self) {
        NEAR_COPLANAR_OFF.with(|c| c.set(false));
    }
}

/// The same boolean with almost coplanar faces treated as they always were.
fn run_off(op: BooleanOp, a: &Object, b: &Object, t: &Transform) -> Outcome {
    let _off = Off::new();
    run(op, a, b, t)
}

fn bytes(r: &Outcome) -> Result<Vec<u8>, BooleanError> {
    r.as_ref().map(|o| o.encode(&|_| 0)).map_err(|e| *e)
}

/// Whether some pair of faces near each other in angle and place is taken as
/// coplanar from one side and not from the other.
fn has_two_way_pair(a: &Object, b: &Object, t: &Transform) -> bool {
    let b = transformed_object(b, t).unwrap();
    let polys = |o: &Object, side: u8| -> Vec<FacePoly> {
        o.faces()
            .keys()
            .map(|f| face_poly(o, f, side, 0, false))
            .collect()
    };
    let (a, b) = (polys(a, 0), polys(&b, 1));
    a.iter().any(|fa| {
        b.iter().any(|fb| {
            fa.plane.normal().cross(fb.plane.normal()).length() < 1e-4
                && boxes_overlap(padded_box(fa), padded_box(fb))
                && coplanar_planes(fa, fb) != coplanar_planes(fb, fa)
        })
    })
}

/// Holds the outcomes with the treatment on against those without, on a pair
/// with nothing to move, and returns how many ops were held. A boolean that
/// the arrangement refuses without it may commit with it (a point imprinted
/// off its face is projected): such a commit is held to be a valid solid of
/// the volume in `want`, where there is one.
fn held(
    bad: &mut Vec<String>,
    tag: &str,
    a: &Object,
    b: &Object,
    t: &Transform,
    want: Option<[f64; 3]>,
) -> usize {
    if has_two_way_pair(a, b, t) {
        return 0;
    }
    let mut count = 0;
    for (k, op) in OPS.into_iter().enumerate() {
        let off = run_off(op, a, b, t);
        let on = run(op, a, b, t);
        if off.as_ref().err() == Some(&BooleanError::ArrangementFailed) {
            let Ok(on) = on else {
                continue;
            };
            count += 1;
            let wrong = want.is_some_and(|w| (on.volume().unwrap() - w[k]).abs() > 1e-5);
            if wrong || on.validate().is_err() || on.watertight() != WatertightState::Watertight {
                bad.push(format!("{tag} {op:?}: commits wrong"));
            }
            continue;
        }
        count += 1;
        if bytes(&on) != bytes(&off) {
            bad.push(format!("{tag} {op:?}"));
        }
    }
    count
}

/// Near misses built on purpose keep their bytes: parallel faces offset by
/// nothing, by the plane tolerance, and past the bound; tilted faces whose
/// planes do not meet; crossing faces that stray past the bound; and faces
/// coplanar as they stand.
#[test]
fn near_misses_are_byte_identical_with_the_treatment_off() {
    const FAMILIES: [&str; 4] = ["offset", "apart", "past the bound", "coplanar as it is"];
    let mut compared = [0usize; 4];
    let mut bad = Vec::new();
    for (pi, t) in poses().iter().enumerate() {
        let a = slab(t);
        // (family, tilt, height of the top over the slab's at x = 0)
        let mut cells = Vec::new();
        for c in [0.0, 1e-9, 1.1e-8, 1e-7] {
            for c in [c, -c] {
                cells.push((0, 0.0, c));
            }
        }
        // The planes meet at x = 5, outside the prism.
        for th in [2e-10, 5e-10, 8e-10, 3e-9] {
            cells.push((1, th, 5.0 * th));
        }
        // Tilted past the parallel sine, in the band, 1e-9 to 7e-9 above.
        cells.push((1, 1.2e-9, 4e-9));
        // 1.1e-8 each way over the prism's 5 m.
        cells.push((2, 4.4e-9, 0.0));
        cells.push((3, 5e-11, 0.0));
        for (family, th, c) in cells {
            let b = cutter(t, th, c);
            let below = 26.0 * (0.5 + c.min(0.0));
            let want = [100.0 + 26.0 * c.max(0.0), 100.0 - below, below];
            let tag = format!("pose {pi} {} {th:e} {c:e}", FAMILIES[family]);
            let id = &Transform::IDENTITY;
            compared[family] += held(&mut bad, &tag, &a, &b, id, Some(want));
        }
    }
    for (family, n) in FAMILIES.iter().zip(compared) {
        println!("{family}: {n} compared");
        assert!(n > 0, "no {family} cell was compared");
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

thread_local! {
    static BOXES_HELD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(
        std::env::var("PROPTEST_CASES").ok().and_then(|s| s.parse().ok()).unwrap_or(96) // wasm-guard: native test only
    ))]

    fn turned_boxes_hold(
        (ax, ay, az) in (0.0f64..1.0, 0.0f64..1.0, 0.0f64..1.0),
        (bx, by, bz) in (0.0f64..1.5, 0.0f64..1.5, 0.0f64..1.5),
        (sx, sy, sz) in (0.2f64..1.5, 0.2f64..1.5, 0.2f64..1.5),
        turn in -0.3f64..0.3,
    ) {
        let cube = |x: f64, y: f64, z: f64, w: f64, d: f64, h: f64| {
            xz_prism(
                &Transform::IDENTITY,
                &[(x, z), (x + w, z), (x + w, z + h), (x, z + h)],
                y,
                y + d,
            )
        };
        let a = cube(ax, ay, az, 1.0, 1.0, 1.0);
        let b = cube(bx, by, bz, sx, sy, sz);
        let t = Transform::rotation(Vec3::new(0.3, -0.2, 1.0), turn).unwrap();
        let mut bad = Vec::new();
        let n = held(&mut bad, "boxes", &a, &b, &t, None);
        BOXES_HELD.with(|c| c.set(c.get() + n));
        prop_assert!(bad.is_empty(), "{bad:?}");
    }
}

/// Boxes turned by up to 0.3 rad keep their bytes.
#[test]
fn turned_boxes_are_byte_identical_with_the_treatment_off() {
    turned_boxes_hold();
    assert!(
        BOXES_HELD.with(std::cell::Cell::get) > 0,
        "no box pair was held"
    );
}

/// The grid's slab: extruded upward from its bottom ring, so that its top
/// face is listed as the grid's is. [`slab`]'s is the same solid listed
/// another way.
fn grid_slab(t: &Transform) -> Object {
    let pts: Vec<Point3> = [(-5., -5.), (5., -5.), (5., 5.), (-5., 5.)]
        .map(|(x, y)| t.apply_point(p3(x, y, -1.)))
        .to_vec();
    let n = t.apply_vector(Vec3::new(0., 0., 1.));
    let plane = Plane::from_point_normal(pts[0], n).unwrap();
    let profile = crate::Profile::new(plane, pts, vec![]).unwrap();
    Object::from_extrusion(&profile, 1.0).unwrap()
}

/// The grid's cells off the midline with the prism's top wholly above the
/// slab's (x0 = 5): the two sides answer the pair differently and it refuses
/// without the table; with it the boolean commits.
#[test]
fn the_switch_turns_off_the_pair_table() {
    let mut refused = 0;
    let mut bad = Vec::new();
    let id = &Transform::IDENTITY;
    for (pi, t) in poses().iter().enumerate() {
        let a = grid_slab(t);
        for th in [2e-10, 3e-10] {
            let b = cutter(t, th, 5.0 * th);
            for op in OPS {
                if run_off(op, &a, &b, id).is_ok() {
                    continue;
                }
                refused += 1;
                if let Err(e) = run(op, &a, &b, id) {
                    bad.push(format!("pose {pi} {th:e} {op:?}: {e:?}"));
                }
            }
        }
    }
    println!("{refused} cells refuse with the treatment off");
    assert!(refused > 0, "no cell refuses with the treatment off");
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Holds each commit of `b` without the treatment to the same volume with
/// it, for a two-way pair; counts the pairs and the committing cells.
fn hunt(
    bad: &mut Vec<String>,
    tag: &str,
    a: &Object,
    b: &Object,
    (two_way, committing): (&mut usize, &mut usize),
) {
    let id = &Transform::IDENTITY;
    if !has_two_way_pair(a, b, id) {
        return;
    }
    *two_way += 1;
    for op in OPS {
        let Ok(off) = run_off(op, a, b, id) else {
            continue;
        };
        *committing += 1;
        match run(op, a, b, id) {
            Ok(on) => {
                let d = (on.volume().unwrap() - off.volume().unwrap()).abs();
                if on.validate().is_err()
                    || on.watertight() != WatertightState::Watertight
                    || d > 1e-9
                {
                    bad.push(format!("{tag} {op:?}: volume moved {d:e} or invalid"));
                }
            }
            Err(e) => bad.push(format!("{tag} {op:?}: {e:?}")),
        }
    }
}

/// Pairs whose planes do not meet, answered two ways, that commit without
/// the treatment: each still commits, with the volume it had. The second
/// operand's face that lies beside the slab's top is the top of a prism
/// sunk in the slab, or the top or bottom of one clear of it.
#[test]
fn a_two_way_pair_whose_planes_do_not_meet_keeps_committing() {
    let (mut two_way, mut committing) = (0, 0);
    let mut bad = Vec::new();
    for (pi, t) in poses().iter().enumerate() {
        let a = slab(t);
        for th in [5e-11, 2e-10, 4e-10, 8e-10] {
            for gap in [1e-11, 3e-10, 8e-10, 1e-9, 2e-9, 4e-9] {
                // The bottom of a prism hovering over the slab.
                let z = |x: f64| gap + 2.5 * th - th * x;
                let ring = [(-2.5, z(-2.5)), (2.5, z(2.5)), (2.5, 0.5), (-2.5, 0.5)];
                let seconds = [
                    cutter(t, th, 2.5 * th + gap),
                    cutter(t, th, -(2.5 * th + gap)),
                    xz_prism(t, &ring, -2.5, 2.7),
                ];
                for (k, b) in seconds.iter().enumerate() {
                    let tag = format!("pose {pi} th {th:e} gap {gap:e} second {k}");
                    hunt(&mut bad, &tag, &a, b, (&mut two_way, &mut committing));
                }
            }
        }
    }
    println!("two-way pairs {two_way}, committing cells {committing}");
    assert!(two_way > 0, "the hunt found no two-way pair");
    assert!(bad.is_empty(), "{bad:#?}");
}

/// The same where the two faces do not lie over each other: the first solid
/// has a notch in its top, the second's top lies over the notch, level with
/// the first's, and the two meet lower down.
#[test]
fn a_two_way_pair_of_faces_apart_in_place_keeps_committing() {
    let (mut two_way, mut committing) = (0, 0);
    let mut bad = Vec::new();
    for (pi, t) in poses().iter().enumerate() {
        let a = xz_prism(
            t,
            &[
                (-5., -1.),
                (5., -1.),
                (5., -0.5),
                (0., -0.5),
                (0., 0.),
                (-5., 0.),
            ],
            -5.,
            5.,
        );
        for th in [5e-11, 2e-10, 4e-10, 8e-10] {
            for c in [0.0, 3e-10, 8e-10, 2e-9, -3e-10, -8e-10, -2e-9] {
                let z = |x: f64| c - th * x;
                let ring = [(0.5, -0.7), (3., -0.7), (3., z(3.)), (0.5, z(0.5))];
                let b = xz_prism(t, &ring, -2.5, 2.7);
                let tag = format!("pose {pi} th {th:e} c {c:e}");
                hunt(&mut bad, &tag, &a, &b, (&mut two_way, &mut committing));
            }
        }
    }
    println!("two-way pairs {two_way}, committing cells {committing}");
    assert!(committing > 0, "{two_way} two-way pairs, none committing");
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A circle moved with its face has its center moved onto the plane the face
/// goes to, its radius kept (D7). Held on the second operand's working copy:
/// a boolean's result reads its circles from the walls again, and a circle
/// with no wall does not outlast a Union at any tilt.
#[test]
fn a_circle_on_a_moved_face_is_re_seated() {
    const SIDES: usize = 24;
    let mut bad = Vec::new();
    for (pi, t) in poses().iter().enumerate() {
        let a = slab(t);
        let up = t.apply_vector(Vec3::new(0., 0., 1.));
        let top = a
            .faces()
            .values()
            .find(|f| f.plane.normal().dot(up) > 0.9)
            .unwrap()
            .plane;
        for th in [1e-9, 3e-9] {
            let mut b = cutter(t, th, 0.0);
            let at = |x: f64, y: f64| t.apply_point(p3(x, y, -th * x));
            // The center is off the line the top turns about, so the move
            // carries it.
            let ring: Vec<Point3> = (0..SIDES)
                .map(|k| {
                    let an = k as f64 * 2.0 * std::f64::consts::PI / SIDES as f64;
                    at(0.5 + crate::trig::cos(an), crate::trig::sin(an))
                })
                .collect();
            let lid = b
                .faces()
                .iter()
                .find(|(_, f)| f.plane.normal().dot(up) > 0.9)
                .map(|(id, _)| id)
                .unwrap();
            let circle = crate::sketch::CurveGeom {
                center: at(0.5, 0.0),
                radius: 1.0,
            };
            b.split_face_inner_with_curve(lid, &ring, Some(circle))
                .unwrap();
            let moved = snap::snap(&a, b).0;
            let circles: Vec<_> = moved.edges().values().filter_map(|e| e.curve).collect();
            let off = circles
                .iter()
                .filter(|g| {
                    top.signed_distance(g.center).abs() > 1e-11 || (g.radius - 1.0).abs() > 1e-12
                })
                .count();
            if circles.len() != SIDES || off > 0 {
                bad.push(format!(
                    "pose {pi} {th:e}: {} circle edges, {off} off the face",
                    circles.len()
                ));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// The prism with the edge of its tilted top at x = -2.5 rounded.
fn filleted_cutter(th: f64) -> Object {
    let mut doc = Document::new();
    let ring = [
        p3(-2.5, -2.5, -0.5),
        p3(2.5, -2.5, -0.5),
        p3(2.5, -2.5, -2.5 * th),
        p3(-2.5, -2.5, 2.5 * th),
    ];
    let plane = Plane::from_point_normal(ring[0], Vec3::new(0., -1., 0.)).unwrap();
    let s = doc.add_sketch(plane);
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        for k in 0..4 {
            sk.add_segment(ring[k], ring[(k + 1) % 4]).unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let region = doc.extrudable_regions(s).unwrap()[0];
    let id: ObjectId = doc.extrude_region(s, region, -5.2).unwrap().0;
    let at = |p: Point3| p.x < -2.4 && p.z > -0.1;
    let o = doc.object(id).unwrap();
    let edge = o
        .edges()
        .keys()
        .find(|&e| o.edge_endpoints(e).is_some_and(|(p, q)| at(p) && at(q)))
        .expect("the top's edge at x = -2.5");
    doc.blend_edges(
        id,
        &BlendSpec {
            edges: vec![edge],
            profile: BlendProfile::Round {
                radius: 0.2,
                segments: 4,
            },
            primary: None,
            corners: Default::default(),
            stops: None,
            handles: Vec::new(),
            pick: None,
        },
    )
    .unwrap();
    doc.object(id).unwrap().clone()
}

/// A prism whose snapping top has a corner where four faces meet: its front
/// is two triangles, one of them leaning out from the bottom.
fn four_face_corner(t: &Transform, th: f64, lean: f64) -> Object {
    let p = |x: f64, y: f64, z: f64| t.apply_point(p3(x, y, z));
    let v = [
        p(-2.5, -2.5 - lean, -0.5),
        p(2.5, -2.5, -0.5),
        p(2.5, 2.7, -0.5),
        p(-2.5, 2.7, -0.5),
        p(-2.5, -2.5, 2.5 * th),
        p(2.5, -2.5, -2.5 * th),
        p(2.5, 2.7, -2.5 * th),
        p(-2.5, 2.7, 2.5 * th),
    ];
    let mut faces = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ];
    if lean == 0.0 {
        faces.push(vec![0, 1, 5, 4]);
    } else {
        faces.push(vec![0, 1, 4]);
        faces.push(vec![1, 5, 4]);
    }
    Object::from_polygons(&v, &faces).unwrap()
}

/// Every op of `b` against the slab has today's outcome.
fn keeps_todays_outcome(bad: &mut Vec<String>, tag: &str, a: &Object, b: &Object, t: &Transform) {
    for op in OPS {
        if bytes(&run(op, a, b, t)) != bytes(&run_off(op, a, b, t)) {
            bad.push(format!("{tag} {op:?}"));
        }
    }
}

#[test]
fn a_fillet_beside_the_snapping_face_withdraws_it() {
    let mut bad = Vec::new();
    let mut plain_refused = 0;
    for th in [2e-10, 5e-10, 8e-10] {
        let b = filleted_cutter(th);
        assert!(!b.blend_records.is_empty(), "a fillet to carry");
        for (pi, t) in poses().iter().enumerate() {
            let a = slab(t);
            keeps_todays_outcome(&mut bad, &format!("pose {pi} {th:e}"), &a, &b, t);
            for op in OPS {
                let records = |r: Outcome| r.ok().map(|o| format!("{:?}", o.blend_records));
                if records(run(op, &a, &b, t)) != records(run_off(op, &a, &b, t)) {
                    bad.push(format!("pose {pi} {th:e} {op:?}: blend records"));
                }
            }
            let plain = cutter(&Transform::IDENTITY, th, 0.0);
            plain_refused += u32::from(run_off(BooleanOp::Union, &a, &plain, t).is_err());
        }
    }
    assert!(plain_refused > 0, "no cell is in the window");
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn a_corner_of_four_faces_withdraws_its_face() {
    let mut bad = Vec::new();
    let mut plain_refused = 0;
    // At these tilts the face that leans out is over the plane tolerance
    // from the moved corner, and the unfolded prism still refuses.
    for th in [5e-10, 6e-10] {
        for (pi, t) in poses().iter().enumerate() {
            let a = slab(t);
            let b = four_face_corner(t, th, 2.0);
            let id = &Transform::IDENTITY;
            keeps_todays_outcome(&mut bad, &format!("pose {pi} {th:e}"), &a, &b, id);
            let plain = four_face_corner(t, th, 0.0);
            plain_refused += u32::from(run_off(BooleanOp::Union, &a, &plain, id).is_err());
        }
    }
    assert!(plain_refused > 0, "no cell is in the window");
    assert!(bad.is_empty(), "{bad:#?}");
}

/// `o` as an import would build it.
fn imported(o: &Object) -> Object {
    let ids: Vec<_> = o.vertices().keys().collect();
    let pts: Vec<Point3> = o.vertices().values().map(|v| v.position).collect();
    let faces: Vec<Vec<usize>> = o
        .faces()
        .values()
        .map(|f| {
            o.loop_half_edges(f.outer_loop)
                .map(|h| {
                    let origin = o.half_edges()[h].origin;
                    ids.iter().position(|&v| v == origin).unwrap()
                })
                .collect()
        })
        .collect();
    let out = Object::from_polygons_import_for_test(&pts, &faces).unwrap();
    assert!(out.planarity_tol > tol::PLANE_DIST);
    out
}

#[test]
fn an_imported_operand_is_left_as_it_is() {
    let mut bad = Vec::new();
    let id = &Transform::IDENTITY;
    for (pi, t) in poses().iter().enumerate() {
        for th in [2e-10, 5e-10, 8e-10, 3e-9] {
            let (a, b) = (slab(t), cutter(t, th, 0.0));
            let tag = format!("pose {pi} {th:e}");
            keeps_todays_outcome(&mut bad, &format!("{tag} B"), &a, &imported(&b), id);
            keeps_todays_outcome(&mut bad, &format!("{tag} A"), &imported(&a), &b, id);
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
