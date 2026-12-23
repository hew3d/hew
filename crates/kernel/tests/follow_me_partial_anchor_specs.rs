//! Executable specs for where a partial Follow Me sweep anchors on a closed
//! loop. The anchor ladder (design §2d) may step past the crossing nearest
//! the profile when that crossing folds; a partial sweep must not then run
//! the profile along a far crossing's side, which the profile does not sit
//! on. A stop inside a corner's miter span snaps to the corner and builds;
//! it never yields a bar running straight past the corner, and never a
//! refusal.

use kernel::math::{Plane, Point3, Vec3};
use kernel::sketch::Profile;
use kernel::topo::Object;
use kernel::{Document, FollowMePath, SketchEdgeId};

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

/// An L-shaped loop on the ground; its bottom side runs along y = 0 and
/// turns at (4, 0).
fn l_loop() -> Vec<Point3> {
    vec![
        p(0., 0., 0.),
        p(4., 0., 0.),
        p(4., 2., 0.),
        p(6., 2., 0.),
        p(6., 4., 0.),
        p(0., 4., 0.),
    ]
}

fn side_plane() -> Plane {
    Plane::from_point_normal(p(2., 0., 0.), Vec3::new(1., 0., 0.)).unwrap()
}

fn profile(ring: Vec<Point3>) -> Profile {
    Profile::new(side_plane(), ring, vec![]).unwrap()
}

/// A 0.1 square on x = 2 centred on the bottom side.
fn centred() -> Vec<Point3> {
    vec![
        p(2., -0.05, 0.),
        p(2., 0.05, 0.),
        p(2., 0.05, 0.1),
        p(2., -0.05, 0.1),
    ]
}

/// A 0.2 square on x = 2 standing on the bottom side, inside the loop.
fn inward() -> Vec<Point3> {
    vec![
        p(2., 0., 0.),
        p(2., 0.2, 0.),
        p(2., 0.2, 0.2),
        p(2., 0., 0.2),
    ]
}

fn bbox(o: &Object) -> ([f64; 3], [f64; 3]) {
    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    for v in o.vertices().values() {
        let c = [v.position.x, v.position.y, v.position.z];
        for i in 0..3 {
            lo[i] = lo[i].min(c[i]);
            hi[i] = hi[i].max(c[i]);
        }
    }
    (lo, hi)
}

fn max_x(o: &Object) -> f64 {
    bbox(o).1[0]
}

fn has_xy(o: &Object, x: f64, y: f64) -> bool {
    o.vertices()
        .values()
        .any(|v| (v.position.x - x).abs() < 1e-6 && (v.position.y - y).abs() < 1e-6)
}

fn same_box(a: ([f64; 3], [f64; 3]), b: ([f64; 3], [f64; 3])) -> bool {
    (0..3).all(|i| (a.0[i] - b.0[i]).abs() < 1e-9 && (a.1[i] - b.1[i]).abs() < 1e-9)
}

/// The sweep of `stop` must build, be valid and watertight, and equal the
/// sweep that stops exactly at the corner (`corner_stop`): the stop inside a
/// corner's miter span snaps to the corner.
fn assert_snaps_to_corner(
    pr: &Profile,
    path: &[Point3],
    corner_stop: f64,
    stop: f64,
    label: &str,
) -> Object {
    let at_corner = Object::from_follow_me_to(pr, path, true, &[], corner_stop)
        .unwrap_or_else(|e| panic!("{label}: stop at the corner must build: {e:?}"));
    let o = Object::from_follow_me_to(pr, path, true, &[], stop)
        .unwrap_or_else(|e| panic!("{label}: stop {stop} inside the miter span must build: {e:?}"));
    o.validate()
        .unwrap_or_else(|e| panic!("{label}: stop {stop} not valid and watertight: {e:?}"));
    assert_eq!(
        o.faces().len(),
        at_corner.faces().len(),
        "{label}: stop {stop} face count differs from the stop at the corner"
    );
    assert!(
        same_box(bbox(&o), bbox(&at_corner)),
        "{label}: stop {stop} bbox {:?} differs from the stop at the corner {:?}",
        bbox(&o),
        bbox(&at_corner)
    );
    o
}

/// Stops just past the corner at x = 4, inside the corner's miter span,
/// end at the corner. Stops outside the span may pass x = 4 only by
/// turning there (carrying the outer miter vertex (4.05, −0.05)).
#[test]
fn stop_just_past_a_corner_never_runs_straight_on() {
    let pr = profile(centred());
    let path = l_loop();
    for stop in [2.01, 2.02, 2.04, 2.049] {
        let o = assert_snaps_to_corner(&pr, &path, 2.0, stop, "90 degree corner");
        // The result ends at the corner: nothing runs past it.
        assert!(max_x(&o) <= 4.0 + 1e-6, "stop {stop}: max x {}", max_x(&o));
    }
    // Outside the span the stops build as they always did, never straight on.
    for stop in [1.5, 1.98, 2.0, 2.06, 2.5] {
        let o = Object::from_follow_me_to(&pr, &path, true, &[], stop)
            .unwrap_or_else(|e| panic!("stop {stop} must build: {e:?}"));
        assert!(
            max_x(&o) <= 4.0 + 1e-6 || has_xy(&o, 4.05, -0.05),
            "stop {stop}: bar runs straight past the corner, max x {}",
            max_x(&o)
        );
    }
}

/// The same on a trapezoid loop, whose first corner turns by 45°.
#[test]
fn stop_just_past_a_shallow_corner_never_runs_straight_on() {
    let pr = profile(centred());
    let path = [p(0., 0., 0.), p(4., 0., 0.), p(6., 2., 0.), p(-1., 2., 0.)];
    // The miter span of a 45 degree turn is 0.05 * tan(22.5 deg), about 0.021.
    let o = assert_snaps_to_corner(&pr, &path, 2.0, 2.01, "45 degree corner");
    assert!(max_x(&o) <= 4.0 + 1e-6, "max x {}", max_x(&o));
}

/// A profile set back from the corner side: the full sweep stays well short
/// of x = 4, so no partial sweep of it may reach that far.
#[test]
fn partial_sweep_stays_inside_the_full_sweep() {
    let pr = profile(vec![
        p(2., 0.5, 0.),
        p(2., 0.6, 0.),
        p(2., 0.6, 0.1),
        p(2., 0.5, 0.1),
    ]);
    let path = l_loop();
    let mut bad = Vec::new();
    for stop in [1.3, 1.5, 1.9, 2.0, 2.1, 2.3, 2.55, 2.65, 3.0] {
        if let Ok(o) = Object::from_follow_me_to(&pr, &path, true, &[], stop)
            && max_x(&o) > 4.0 + 1e-6
        {
            bad.push((stop, max_x(&o)));
        }
    }
    assert!(
        bad.is_empty(),
        "solids running past the corner (stop, max x): {bad:?}"
    );
}

/// The committing document operation on a drawn L and a drawn profile.
/// A document with the drawn L and the drawn profile, and the region to sweep.
fn l_doc() -> (
    Document,
    kernel::SketchId,
    kernel::SketchRegionId,
    FollowMePath,
) {
    let mut doc = Document::new();
    let ground =
        doc.add_sketch(Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0., 0., 1.)).unwrap());
    let pts = l_loop();
    {
        let sk = doc.sketch_mut(ground).unwrap();
        for i in 0..pts.len() {
            sk.add_segment(pts[i], pts[(i + 1) % pts.len()]).unwrap();
        }
    }
    let edges: Vec<SketchEdgeId> = doc.sketch(ground).unwrap().edges().keys().collect();
    let prof = doc.add_sketch(side_plane());
    let r = centred();
    {
        let sk = doc.sketch_mut(prof).unwrap();
        for i in 0..r.len() {
            sk.add_segment(r[i], r[(i + 1) % r.len()]).unwrap();
        }
    }
    let region = doc.extrudable_regions(prof).unwrap()[0];
    let path = FollowMePath::SketchEdges {
        sketch: ground,
        edges,
    };
    (doc, prof, region, path)
}

/// The committing document operation on a drawn L and a drawn profile: a
/// stop in the miter span commits what the stop at the corner commits (the
/// reference is built in a fresh document: a commit consumes the profile).
#[test]
fn document_follow_me_to_does_not_commit_a_bar_past_the_corner() {
    let (mut doc, prof, region, path) = l_doc();
    let (id, _) = doc
        .follow_me_to(prof, region, &path, 2.02)
        .expect("a stop inside the corner's miter span builds");
    let o = doc.object(id).unwrap();
    o.validate().unwrap();
    let (faces, built) = (o.faces().len(), bbox(o));
    let (mut rdoc, rprof, rregion, rpath) = l_doc();
    let (rid, _) = rdoc.follow_me_to(rprof, rregion, &rpath, 2.0).unwrap();
    let at_corner = rdoc.object(rid).unwrap();
    assert_eq!(faces, at_corner.faces().len());
    assert!(
        same_box(built, bbox(at_corner)),
        "committed bar differs from the stop at the corner: {built:?} vs {:?}",
        bbox(at_corner)
    );
    assert!(
        built.1[0] <= 4.0 + 1e-6,
        "committed bar runs past the corner"
    );
}

/// One document step: undoing the in-span stop removes the object and
/// restores the undo depth; redo brings the same object back.
#[test]
fn document_follow_me_to_in_a_miter_span_undoes_in_one_step() {
    let mut doc = Document::new();
    let ground =
        doc.add_sketch(Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0., 0., 1.)).unwrap());
    let pts = l_loop();
    {
        let sk = doc.sketch_mut(ground).unwrap();
        for i in 0..pts.len() {
            sk.add_segment(pts[i], pts[(i + 1) % pts.len()]).unwrap();
        }
    }
    let edges: Vec<SketchEdgeId> = doc.sketch(ground).unwrap().edges().keys().collect();
    let prof = doc.add_sketch(side_plane());
    let r = centred();
    {
        let sk = doc.sketch_mut(prof).unwrap();
        for i in 0..r.len() {
            sk.add_segment(r[i], r[(i + 1) % r.len()]).unwrap();
        }
    }
    let region = doc.extrudable_regions(prof).unwrap()[0];
    let path = FollowMePath::SketchEdges {
        sketch: ground,
        edges,
    };
    let depth = doc.undo_depth();
    let (id, _) = doc.follow_me_to(prof, region, &path, 2.02).unwrap();
    assert_eq!(doc.undo_depth(), depth + 1, "one undo step");
    let built = bbox(doc.object(id).unwrap());
    doc.undo().unwrap();
    assert_eq!(doc.undo_depth(), depth);
    assert!(doc.object(id).is_none(), "undo removes the object");
    doc.redo().unwrap();
    assert!(
        same_box(built, bbox(doc.object(id).unwrap())),
        "redo restores it"
    );
}

/// A vertex where the path runs straight on (as an imprint leaves on a
/// rim) is no corner: a partial sweep of the path with one reads the path
/// as the sweep without it does.
#[test]
fn straight_vertex_does_not_change_a_partial_sweep() {
    let pr = profile(inward());
    let clean = l_loop();
    let mut dirty = clean.clone();
    dirty.insert(1, p(3.9, 0., 0.));
    for stop in [1.0, 1.95, 2.5, 3.0, 5.0] {
        let c = Object::from_follow_me_to(&pr, &clean, true, &[], stop).unwrap();
        let d = Object::from_follow_me_to(&pr, &dirty, true, &[], stop).unwrap();
        assert!(
            same_box(bbox(&c), bbox(&d)),
            "stop {stop}: clean {:?} ({} faces), with straight vertex {:?} ({} faces)",
            bbox(&c),
            c.faces().len(),
            bbox(&d),
            d.faces().len()
        );
    }
}

/// A collinear vertex left on a rim must not change the sweep at all, not
/// only its box: the anchor ladder must not take a farther anchor because the
/// nearest one folded on the extra vertex, and the straight-vertex retry must
/// still run. Same box and same face count, built or not.
#[test]
fn collinear_vertex_gives_the_same_sweep_as_without_it() {
    for (name, ring) in [("centred", centred()), ("inward", inward())] {
        let pr = profile(ring);
        let clean = l_loop();
        for at in [3.9, 2.03, 1.0] {
            let mut dirty = clean.clone();
            dirty.insert(1, p(at, 0., 0.));
            for stop in [1.0, 1.95, 2.0, 2.02, 2.5, 3.0, 5.0] {
                let c = Object::from_follow_me_to(&pr, &clean, true, &[], stop);
                let d = Object::from_follow_me_to(&pr, &dirty, true, &[], stop);
                match (c, d) {
                    (Ok(c), Ok(d)) => {
                        d.validate().unwrap();
                        // A vertex the sweep passes splits the side faces; one it
                        // does not reach, or that lies behind the start, must not.
                        if at >= 2.0 + stop || at < 2.0 {
                            assert_eq!(
                                c.faces().len(),
                                d.faces().len(),
                                "{name}, vertex at {at}, stop {stop}: face count"
                            );
                        }
                        assert!(
                            same_box(bbox(&c), bbox(&d)),
                            "{name}, vertex at {at}, stop {stop}: {:?} vs {:?}",
                            bbox(&c),
                            bbox(&d)
                        );
                    }
                    (c, d) => panic!(
                        "{name}, vertex at {at}, stop {stop}: clean ok={}, with vertex ok={}",
                        c.is_ok(),
                        d.is_ok()
                    ),
                }
            }
        }
    }
}

/// The same through the document: a stub line touching the bottom side
/// 0.1 short of the corner splits that edge.
fn doc_sweep(stub: bool, stop: f64) -> ([f64; 3], [f64; 3]) {
    let mut doc = Document::new();
    let ground =
        doc.add_sketch(Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0., 0., 1.)).unwrap());
    let l = l_loop();
    {
        let sk = doc.sketch_mut(ground).unwrap();
        for i in 0..l.len() {
            sk.add_segment(l[i], l[(i + 1) % l.len()]).unwrap();
        }
        if stub {
            sk.add_segment(p(3.9, 0., 0.), p(3.9, -0.5, 0.)).unwrap();
        }
    }
    let edges: Vec<SketchEdgeId> = {
        let sk = doc.sketch(ground).unwrap();
        sk.edges()
            .iter()
            .filter(|(_, e)| {
                let [a, b] = [e.from, e.to].map(|v| sk.vertices()[v].position);
                a.y > -0.01 && b.y > -0.01
            })
            .map(|(id, _)| id)
            .collect()
    };
    assert_eq!(edges.len(), if stub { 7 } else { 6 });
    let ps = doc.add_sketch(side_plane());
    {
        let r = inward();
        let sk = doc.sketch_mut(ps).unwrap();
        for i in 0..4 {
            sk.add_segment(r[i], r[(i + 1) % 4]).unwrap();
        }
    }
    let region = doc.extrudable_regions(ps).unwrap()[0];
    let (id, _) = doc
        .follow_me_to(
            ps,
            region,
            &FollowMePath::SketchEdges {
                sketch: ground,
                edges,
            },
            stop,
        )
        .unwrap();
    bbox(doc.object(id).unwrap())
}

#[test]
fn document_split_edge_does_not_change_a_partial_sweep() {
    let c = doc_sweep(false, 3.0);
    let d = doc_sweep(true, 3.0);
    assert!(same_box(c, d), "clean {c:?}, split {d:?}");
}

/// Dragged the other way (a negative stop), the near corner is (0, 0):
/// stops inside its miter span end at the corner, and stops outside it may
/// pass x = 0 only by turning there (carrying the outer miter vertex
/// (−0.05, −0.05)).
#[test]
fn reversed_stop_just_past_a_corner_never_runs_straight_on() {
    let pr = profile(centred());
    let path = l_loop();
    for stop in [-2.01, -2.02, -2.04, -2.049] {
        let o = assert_snaps_to_corner(&pr, &path, -2.0, stop, "reversed corner");
        assert!(bbox(&o).0[0] >= -1e-6, "stop {stop}: past the corner");
    }
    for stop in [-1.5, -2.0, -2.06, -2.5] {
        let o = Object::from_follow_me_to(&pr, &path, true, &[], stop)
            .unwrap_or_else(|e| panic!("stop {stop} must build: {e:?}"));
        let min_x = bbox(&o).0[0];
        assert!(
            min_x >= -1e-6 || has_xy(&o, -0.05, -0.05),
            "stop {stop}: runs straight past the corner, min x {min_x}"
        );
    }
}

// ---------------------------------------------------------------------
// AUDFIX-SPEC: audit survivors AUD-1, AUD-2, AUD-5.
// ---------------------------------------------------------------------

/// A 4 x 4 square loop on the ground, seam at the profile on (2, 0).
fn square_loop() -> Vec<Point3> {
    vec![p(0., 0., 0.), p(4., 0., 0.), p(4., 4., 0.), p(0., 4., 0.)]
}

/// Whether any vertex sits below y = 0 (beyond `tol::MAKING`) with its x
/// chosen by `near`: past a corner whose last leg heads -y.
fn below_near_x(o: &Object, near: impl Fn(f64) -> bool) -> bool {
    o.vertices()
        .values()
        .any(|v| v.position.y < -1e-6 && near(v.position.x))
}

/// The L loop's last corner on a closed path is (0, 0), at arc length 18
/// from the seam at (2, 0). A stop inside its miter span snaps to it and
/// builds; it never refuses and never passes the corner (AUD-1).
#[test]
fn stop_in_the_span_of_the_last_corner_of_a_closed_path_snaps() {
    let pr = profile(centred());
    let path = l_loop();
    for stop in [18.01, 18.02, 18.04, 18.049] {
        let o = assert_snaps_to_corner(&pr, &path, 18.0, stop, "L loop, last corner");
        // The last leg heads -y into the corner and the cap lies in y = 0. A
        // bar running straight on would carry vertices below y = 0 near the
        // corner (the start profile at x = 2 is the only other low part).
        assert!(
            !below_near_x(&o, |x| x < 1.0),
            "stop {stop}: past the corner"
        );
    }
}

/// The other way round the L loop the last corner is (4, 0), at -18.
#[test]
fn reversed_stop_in_the_span_of_the_last_corner_of_a_closed_path_snaps() {
    let pr = profile(centred());
    let path = l_loop();
    for stop in [-18.01, -18.02, -18.04, -18.049] {
        let o = assert_snaps_to_corner(&pr, &path, -18.0, stop, "L loop, reversed last corner");
        // The last leg heads -y into the corner and the cap lies in y = 0. A
        // bar running straight on would carry vertices below y = 0 near the
        // corner (the start profile at x = 2 is the only other low part).
        assert!(
            !below_near_x(&o, |x| x > 3.0),
            "stop {stop}: past the corner"
        );
    }
}

/// The square loop's last corner is (0, 0), at arc length 14.
#[test]
fn stop_in_the_span_of_the_last_corner_of_a_square_loop_snaps() {
    let pr = profile(centred());
    let path = square_loop();
    for stop in [14.02, 14.04] {
        let o = assert_snaps_to_corner(&pr, &path, 14.0, stop, "square loop, last corner");
        // The last leg heads -y into the corner and the cap lies in y = 0. A
        // bar running straight on would carry vertices below y = 0 near the
        // corner (the start profile at x = 2 is the only other low part).
        assert!(
            !below_near_x(&o, |x| x < 1.0),
            "stop {stop}: past the corner"
        );
    }
}

/// A stop at exactly the miter span (the set-back profile has span 0.6 at
/// the first corner), and within `tol::MAKING` either side of it, snaps to
/// the corner and builds the same sweep (AUD-2). Typed round numbers land
/// on a profile edge, and a float hair must not decide between a body and
/// a refusal.
#[test]
fn stop_at_exactly_the_miter_span_builds_like_the_corner() {
    let pr = profile(vec![
        p(2., 0.5, 0.),
        p(2., 0.6, 0.),
        p(2., 0.6, 0.1),
        p(2., 0.5, 0.1),
    ]);
    let path = l_loop();
    for stop in [
        2.6,
        2.6 - 1e-9,
        2.6 + 1e-9,
        2.6 - kernel::tol::MAKING,
        2.6 + 0.5 * kernel::tol::MAKING,
    ] {
        assert_snaps_to_corner(&pr, &path, 2.0, stop, "set-back profile at the span");
    }
}

/// The same at the centred profile's span of 0.05 (AUD-2).
#[test]
fn stop_at_exactly_the_centred_span_builds_like_the_corner() {
    let pr = profile(centred());
    let path = l_loop();
    for stop in [
        2.05,
        2.05 - 1e-9,
        2.05 + 1e-9,
        2.05 + 0.5 * kernel::tol::MAKING,
    ] {
        assert_snaps_to_corner(&pr, &path, 2.0, stop, "centred profile at the span");
    }
}

/// An open path whose profile sits at its start: the second and later
/// corners snap as the first does (AUD-5). The ring has been carried
/// through the earlier miters by then.
#[test]
fn stops_in_the_span_of_a_later_corner_of_an_open_path_snap() {
    let pr = profile(centred());
    let path = [
        p(2., 0., 0.),
        p(4., 0., 0.),
        p(4., 2., 0.),
        p(6., 2., 0.),
        p(6., 4., 0.),
        p(0., 4., 0.),
    ];
    for corner in [4.0, 6.0, 8.0] {
        for off in [0.01, 0.04] {
            let at_corner = Object::from_follow_me_to(&pr, &path, false, &[], corner)
                .unwrap_or_else(|e| panic!("corner {corner}: {e:?}"));
            let o = Object::from_follow_me_to(&pr, &path, false, &[], corner + off)
                .unwrap_or_else(|e| panic!("corner {corner} + {off} must build: {e:?}"));
            o.validate().unwrap();
            assert_eq!(
                o.faces().len(),
                at_corner.faces().len(),
                "corner {corner} + {off}"
            );
            assert!(
                same_box(bbox(&o), bbox(&at_corner)),
                "corner {corner} + {off}: {:?} vs {:?}",
                bbox(&o),
                bbox(&at_corner)
            );
        }
    }
}

// ---------------------------------------------------------------------
// REVFIX-SPEC: review survivors snap-sonnet-1 and snap-haiku-1. The corner
// snap's span must count the carried ring as the sweep builds it: scaled by
// the end scale and turned by the twist at the corner. A stop inside that
// span snaps to the corner and builds; it is never a refusal.
// ---------------------------------------------------------------------

use kernel::SweepOptions;

/// A profile on x = 0 centered on the path start, `w` wide in y and `h`
/// high in z.
fn centered_on_x0(w: f64, h: f64) -> Profile {
    let plane = Plane::from_point_normal(p(0., 0., 0.), Vec3::new(1., 0., 0.)).unwrap();
    Profile::new(
        plane,
        vec![
            p(0., -w / 2., -h / 2.),
            p(0., w / 2., -h / 2.),
            p(0., w / 2., h / 2.),
            p(0., -w / 2., h / 2.),
        ],
        vec![],
    )
    .unwrap()
}

fn open_sweep(
    pr: &Profile,
    path: &[Point3],
    stop: f64,
    twist: f64,
    end_scale: f64,
) -> Result<Object, kernel::FollowMeError> {
    Object::from_follow_me_with(
        pr,
        path,
        false,
        &[],
        Some(stop),
        SweepOptions {
            twist,
            end_scale,
            stations: None,
        },
    )
}

/// snap-sonnet-1: with end_scale > 1 the ring at the corner is larger, so
/// the span is larger; a stop inside it must snap and build.
#[test]
fn end_scale_stop_inside_the_scaled_miter_span_snaps_and_builds() {
    let pr = centered_on_x0(1.0, 0.4);
    let path = [p(0., 0., 0.), p(4., 0., 0.), p(4., 6., 0.)];
    for end_scale in [1.0, 3.0, 8.0] {
        for stop in [4.2, 4.5, 4.6, 5.0, 5.6] {
            let r = open_sweep(&pr, &path, stop, 0.0, end_scale);
            let o = r.unwrap_or_else(|e| {
                panic!("end_scale {end_scale}, stop {stop} must build, got {e:?}")
            });
            o.validate()
                .unwrap_or_else(|e| panic!("end_scale {end_scale}, stop {stop}: {e:?}"));
        }
    }
}

/// snap-haiku-1: twist turns the corner ring, so a square reaches up to
/// 0.707 past the corner, not 0.5. Stops in that reach build, valid and
/// watertight, and never run farther than the stop at the corner would.
#[test]
fn twisted_stop_just_past_a_corner_builds_and_does_not_pass_the_corner() {
    let pr = centered_on_x0(1.0, 1.0);
    let path = [p(0., 0., 0.), p(5., 0., 0.), p(5., 5., 0.)];
    for twist in [0.5, 0.9, 1.5, 3.0] {
        let at_corner = open_sweep(&pr, &path, 5.0, twist, 1.0)
            .unwrap_or_else(|e| panic!("twist {twist}: stop at the corner must build: {e:?}"));
        for stop in [5.55, 5.6, 5.65] {
            let o = open_sweep(&pr, &path, stop, twist, 1.0)
                .unwrap_or_else(|e| panic!("twist {twist}, stop {stop} must build: {e:?}"));
            o.validate()
                .unwrap_or_else(|e| panic!("twist {twist}, stop {stop}: {e:?}"));
            assert_eq!(
                o.watertight(),
                kernel::WatertightState::Watertight,
                "twist {twist}, stop {stop}"
            );
            // A stop inside the corner's reach may end at the corner or a
            // bit beyond it, but never farther than where it stopped.
            let (_, hi_stop) = bbox(&o);
            let (_, hi_corner) = bbox(&at_corner);
            assert!(
                hi_stop[1] <= hi_corner[1] + (stop - 5.0) + 1e-6,
                "twist {twist}, stop {stop}: y reaches {} past the corner body {}",
                hi_stop[1],
                hi_corner[1]
            );
        }
    }
}
