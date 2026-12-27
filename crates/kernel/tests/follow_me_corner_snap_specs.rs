//! Executable specs for a closed Follow Me whose profile sits a hair off a
//! corner of its path.
//!
//! A difference under `tol::MAKING` (0.01 mm) does not exist for the person
//! drawing, so a profile that close to a corner sweeps as if it had been
//! drawn exactly on it: carried along its own normal onto the corner.
//! Nothing else changes: an exact profile, and one more
//! than 0.01 mm off, sweep (or refuse) bit for bit as they always have.

use kernel::{
    Document, FollowMeError, FollowMePath, Object, Plane, Point3, Profile, Vec3, WatertightState,
    tol::MAKING,
};
use proptest::prelude::*;

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

/// The rim of a box top, x and y in -1..1.
fn rim() -> Vec<Point3> {
    vec![
        p(-1., -1., 0.),
        p(1., -1., 0.),
        p(1., 1., 0.),
        p(-1., 1., 0.),
    ]
}

/// A rectangle on the plane x = `x`, spanning `y` and `z`, facing ±x.
fn section(x: f64, y: (f64, f64), z: (f64, f64), flip: bool) -> Profile {
    let mut ring = vec![
        p(x, y.0, z.0),
        p(x, y.1, z.0),
        p(x, y.1, z.1),
        p(x, y.0, z.1),
    ];
    let mut normal = Vec3::new(1., 0., 0.);
    if flip {
        ring.reverse();
        normal = -normal;
    }
    let plane = Plane::from_point_normal(ring[0], normal).unwrap();
    Profile::new(plane, ring, vec![]).unwrap()
}

/// Outside the rim, against the corner (-1, -1).
const OUTSIDE: (f64, f64) = (-1.25, -1.0);
/// Inside the rim, against the corner (-1, -1).
const INSIDE: (f64, f64) = (-1.0, -0.75);
const Z: (f64, f64) = (-0.25, 0.0);

fn sweep(pr: &Profile, path: &[Point3]) -> Result<Object, FollowMeError> {
    Object::from_follow_me(pr, path, true, &[])
}

/// FNV-1a over every vertex position's bits, in storage order, and the
/// face count: two sweeps with one fingerprint are the same bytes.
fn fingerprint(o: &Object) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    let mut eat = |v: u64| {
        for b in v.to_le_bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for v in o.vertices().values() {
        eat(v.position.x.to_bits());
        eat(v.position.y.to_bits());
        eat(v.position.z.to_bits());
    }
    eat(o.faces().len() as u64);
    h
}

fn assert_sound(o: &Object, what: &str) {
    o.validate().unwrap_or_else(|e| panic!("{what}: {e:?}"));
    assert_eq!(o.watertight(), WatertightState::Watertight, "{what}");
}

/// The same solid: every vertex of each lies on a vertex of the other
/// within rounding, and the face counts agree.
fn assert_same_solid(a: &Object, b: &Object, what: &str) {
    assert_eq!(a.faces().len(), b.faces().len(), "{what}: faces");
    assert_eq!(a.vertices().len(), b.vertices().len(), "{what}: vertices");
    for (s, t) in [(a, b), (b, a)] {
        for v in s.vertices().values() {
            assert!(
                t.vertices()
                    .values()
                    .any(|w| w.position.approx_eq(v.position, 1e-9)),
                "{what}: {:?} has no counterpart",
                v.position
            );
        }
    }
}

/// No edge shorter than the making tolerance and no face thinner than it.
fn assert_no_sliver(o: &Object, what: &str) {
    for f in o.faces().values() {
        let ring: Vec<Point3> = o.loop_positions(f.outer_loop).collect();
        let mut twice_area = Vec3::ZERO;
        let mut longest = 0.0f64;
        for i in 0..ring.len() {
            let next = ring[(i + 1) % ring.len()];
            let len = (next - ring[i]).length();
            assert!(len > MAKING, "{what}: an edge of {len} m");
            longest = longest.max(len);
            twice_area = twice_area + (ring[i] - ring[0]).cross(next - ring[0]);
        }
        let width = twice_area.length() / 2.0 / longest;
        assert!(width > MAKING, "{what}: a face {width} m wide");
    }
}

/// The reported case: a square at a corner of a box top, a micron off the
/// corner either way, facing either way, inside or outside the rim.
#[test]
fn a_profile_a_micron_off_a_box_corner_sweeps_as_on_the_corner() {
    for y in [OUTSIDE, INSIDE] {
        for flip in [false, true] {
            let exact = sweep(&section(-1., y, Z, flip), &rim()).expect("the exact corner sweeps");
            for off in [1e-6, -1e-6, 1e-7, -1e-7] {
                let what = format!("y {y:?} flip {flip} off {off}");
                let o = sweep(&section(-1. + off, y, Z, flip), &rim())
                    .unwrap_or_else(|e| panic!("{what}: {e:?}"));
                assert_sound(&o, &what);
                assert_no_sliver(&o, &what);
                assert_same_solid(&o, &exact, &what);
            }
        }
    }
}

/// Just under 0.01 mm lands on the corner, from either side.
#[test]
fn just_under_the_making_tolerance_lands_on_the_corner() {
    for y in [OUTSIDE, INSIDE] {
        let exact = sweep(&section(-1., y, Z, false), &rim()).unwrap();
        for off in [0.999 * MAKING, -0.999 * MAKING] {
            let what = format!("y {y:?} off {off}");
            let o = sweep(&section(-1. + off, y, Z, false), &rim())
                .unwrap_or_else(|e| panic!("{what}: {e:?}"));
            assert_sound(&o, &what);
            assert_same_solid(&o, &exact, &what);
        }
    }
}

/// Just over 0.01 mm is a real distance: the outcome, refusal or solid, is
/// the one the sweep gave before corners had any slack, bit for bit.
#[test]
fn just_over_the_making_tolerance_is_unchanged() {
    let run =
        |y, off: f64| sweep(&section(-1. + off, y, Z, false), &rim()).map(|o| fingerprint(&o));
    let over = 1.001 * MAKING;
    assert_eq!(
        [
            run(OUTSIDE, -over),
            run(INSIDE, -over),
            run(INSIDE, over),
            run(OUTSIDE, over),
        ],
        [
            Err(FollowMeError::PathDetachedFromProfile),
            Err(FollowMeError::PathDetachedFromProfile),
            Err(FollowMeError::PathTooTight),
            Ok(3_042_595_617_712_719_713),
        ]
    );
}

/// A profile exactly on the corner sweeps bit for bit as it always has,
/// whole and partial, also when the far corner is a hair off its plane.
#[test]
fn a_profile_exactly_on_the_corner_is_unchanged() {
    let mut skewed = rim();
    skewed[3].x += 5e-6;
    let mut got = Vec::new();
    for path in [rim(), skewed] {
        for y in [OUTSIDE, INSIDE] {
            for flip in [false, true] {
                let pr = section(-1., y, Z, flip);
                got.push(sweep(&pr, &path).map(|o| fingerprint(&o)));
                for stop in [0.5, -0.5] {
                    got.push(
                        Object::from_follow_me_to(&pr, &path, true, &[], stop)
                            .map(|o| fingerprint(&o)),
                    );
                }
            }
        }
    }
    let want: Vec<Result<u64, FollowMeError>> = vec![
        Ok(5_670_063_061_889_264_107),
        Ok(11_053_054_277_574_013_123),
        Err(FollowMeError::PathTooTight),
        Ok(2_027_586_662_688_007_947),
        Ok(17_462_263_911_457_662_403),
        Err(FollowMeError::PathTooTight),
        Ok(3_152_090_167_335_091_925),
        Ok(2_667_244_862_506_903_235),
        Err(FollowMeError::PathTooTight),
        Ok(4_934_838_787_857_733_589),
        Ok(5_946_595_877_838_036_195),
        Err(FollowMeError::PathTooTight),
        Ok(1_100_003_362_762_760_471),
        Ok(11_053_054_277_574_013_123),
        Err(FollowMeError::PathTooTight),
        Ok(11_547_512_146_912_788_771),
        Ok(17_462_263_911_457_662_403),
        Err(FollowMeError::PathTooTight),
        Ok(11_224_929_720_314_531_581),
        Ok(2_667_244_862_506_903_235),
        Err(FollowMeError::PathTooTight),
        Ok(12_991_752_315_190_767_157),
        Ok(5_946_595_877_838_036_195),
        Err(FollowMeError::PathTooTight),
    ];
    assert_eq!(got, want);
}

/// A path that jogs by `d` along x at y = 0, its two jog corners listed at
/// indices 0 (x = 0) and 1 (x = `d`), or the other way round.
fn jog(d: f64, near_first: bool) -> Vec<Point3> {
    let ring = vec![
        p(0., 0., 0.),
        p(d, 0., 0.),
        p(d, 4., 0.),
        p(4., 4., 0.),
        p(4., -4., 0.),
        p(0., -4., 0.),
    ];
    if near_first {
        ring
    } else {
        // Reversed, so that the corner at x = d is index 0 and x = 0 is 1.
        [1usize, 0, 5, 4, 3, 2].iter().map(|&i| ring[i]).collect()
    }
}

/// Where a partial sweep's flat start cap sits: the x that all four
/// vertices with the section's own heights and depths share.
fn start_x(o: &Object, y: (f64, f64)) -> f64 {
    let xs: Vec<f64> = o
        .vertices()
        .values()
        .map(|v| v.position)
        .filter(|q| (q.y - y.0).abs() < 1e-9 || (q.y - y.1).abs() < 1e-9)
        .map(|q| q.x)
        .collect();
    let caps: Vec<f64> = xs
        .iter()
        .copied()
        .filter(|x| xs.iter().filter(|w| (*w - x).abs() < 1e-12).count() == 4)
        .collect();
    assert_eq!(caps.len(), 4, "one flat cap at {xs:?}");
    caps[0]
}

/// Two corners closer together than twice the tolerance: the nearer one
/// wins, and an exact tie goes to the corner listed first. Offsets are
/// powers of two so that the tie is one.
#[test]
fn between_two_close_corners_the_nearest_wins_then_the_first_listed() {
    let d = 2f64.powi(-16); // 0.0153 mm
    let y = (-0.5, -0.25);
    for (x, near_first, want) in [
        (d / 4., true, 0.),
        (d / 4., false, 0.),
        (d * 0.75, true, d),
        (d * 0.75, false, d),
        (d / 2., true, 0.),
        (d / 2., false, d),
    ] {
        let what = format!("x {x} near_first {near_first}");
        let path = jog(d, near_first);
        // Facing so that the sweep leaves the winning corner along the jog.
        let flip = want == d;
        let y = if flip { (0.25, 0.5) } else { y };
        let run = |x| Object::from_follow_me_to(&section(x, y, Z, flip), &path, true, &[], 1.0);
        let o = run(x).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert_sound(&o, &what);
        assert_eq!(start_x(&o, y), want, "{what}");
        let again = run(x).unwrap();
        assert_eq!(fingerprint(&o), fingerprint(&again), "{what}");
        assert_same_solid(&o, &run(want).unwrap(), &what);
    }
}

/// A jog of `d` (under 0.01 mm) between two long straights along x, turned
/// by `yaw`, with a wide profile centered on it at x = `x`. Both jog corners
/// end a straight square to the profile, and the two straights leave
/// opposite ways.
fn turned_jog(d: f64, yaw: f64, case: usize, x: f64) -> (Profile, Vec<Point3>) {
    let (sin, cos) = kernel::trig::sin_cos(yaw);
    let turn = |q: Point3| p(q.x * cos - q.y * sin, q.x * sin + q.y * cos, q.z);
    let mut path: Vec<Point3> = [
        p(0., -1., 0.),
        p(d, 1., 0.),
        p(-3., 1., 0.),
        p(-3., -3., 0.),
        p(3., -3., 0.),
        p(3., -1., 0.),
    ]
    .map(turn)
    .to_vec();
    path.rotate_left(case % 6);
    if case % 4 >= 2 {
        path.reverse();
    }
    let ring: Vec<Point3> = [
        p(x, -0.3, -0.2),
        p(x, 0.3, -0.2),
        p(x, 0.3, 0.2),
        p(x, -0.3, 0.2),
    ]
    .map(turn)
    .to_vec();
    let plane = Plane::from_polygon(&ring).unwrap();
    (Profile::new(plane, ring, vec![]).unwrap(), path)
}

/// The jogs of the next two tests: 600 widths and turns.
fn turned_jogs() -> impl Iterator<Item = (f64, f64, usize)> {
    (0..600).map(|case| {
        let d = 1e-7 + 9.4e-6 * (case * 7 % 600) as f64 / 600.;
        (d, -3. + 6. * case as f64 / 600., case)
    })
}

/// A profile exactly on one of two corners under 0.01 mm apart does not
/// move to the other, whichever anchor rounding ranks first: each outcome,
/// solid or refusal, is bit for bit the one from before corners had slack.
#[test]
fn a_profile_on_one_of_two_corners_a_hair_apart_is_unchanged() {
    let mut outcomes = 0xcbf2_9ce4_8422_2325_u64;
    let mut built = 0;
    for (d, yaw, case) in turned_jogs() {
        for x in [0., d] {
            let (pr, path) = turned_jog(d, yaw, case, x);
            let outcome = match sweep(&pr, &path) {
                Ok(o) => {
                    built += 1;
                    fingerprint(&o)
                }
                Err(e) => format!("{e:?}").bytes().map(u64::from).sum(),
            };
            outcomes = (outcomes ^ outcome).wrapping_mul(0x0100_0000_01b3);
        }
    }
    assert_eq!((built, outcomes), (600, 7_632_826_145_058_251_044));
}

/// Between those two corners a profile moves onto one, once, and sweeps
/// wherever the nearer corner itself does. Halfway, rounding picks the
/// corner, so only a corner that refuses excuses a refusal.
#[test]
fn a_profile_between_two_corners_a_hair_apart_settles_on_one() {
    for (d, yaw, case) in turned_jogs() {
        let run = |x: f64| {
            let (pr, path) = turned_jog(d, yaw, case, x);
            sweep(&pr, &path)
        };
        let corners = [run(0.).is_ok(), run(d).is_ok()];
        for (x, corner_builds) in [
            (d * 0.25, corners[0]),
            (d * 0.5, corners[0] && corners[1]),
            (d * 0.75, corners[1]),
        ] {
            let between = run(x);
            if let Ok(o) = &between {
                assert_sound(o, "between");
            }
            assert!(
                between.is_ok() || !corner_builds,
                "case {case} x {x}: {:?}",
                between.err()
            );
        }
    }
}

/// A far corner that happens to lie a hair off the profile's plane is no
/// reason to move a profile that sits mid-run on another edge.
#[test]
fn a_far_corner_does_not_pull_a_profile_that_sits_mid_run() {
    let path = [
        p(-1., -1., 0.),
        p(1., -1., 0.),
        p(1., 1., 0.),
        p(5e-6, 1., 0.),
        p(5e-6, 2., 0.),
        p(-1., 2., 0.),
    ];
    let o = sweep(&section(0., (-1.25, -1.0), Z, false), &path).unwrap();
    assert_sound(&o, "mid-run");
    assert!(
        o.vertices()
            .values()
            .all(|v| (v.position.x - 5e-6).abs() > 1e-9 || v.position.y > 0.),
        "the profile stayed at x = 0"
    );
    assert_eq!(fingerprint(&o), 8_737_374_084_504_382_657);
}

/// Slack may not cost a sweep that already built: a drag from a hair
/// inside a corner still walks the way it is dragged, both ways, and a
/// profile that overlaps the corner by less than it is off still sweeps.
#[test]
fn placements_that_already_built_still_build_the_same_way() {
    for (x, flip) in [
        (-1. + 5e-6, false),
        (-1. + 5e-6, true),
        (1. - 5e-6, false),
        (1. - 5e-6, true),
    ] {
        for sign in [1.0, -1.0] {
            // The travel along +n or -n that stays on the long edge.
            let inward = if x < 0. { 1.0 } else { -1.0 };
            let facing = if flip { -1.0 } else { 1.0 };
            if sign * facing != inward {
                continue;
            }
            let what = format!("x {x} flip {flip} stop {sign}");
            let pr = section(x, OUTSIDE, Z, flip);
            let o = Object::from_follow_me_to(&pr, &rim(), true, &[], sign * 0.5)
                .unwrap_or_else(|e| panic!("{what}: {e:?}"));
            assert_sound(&o, &what);
            assert_eq!(o.faces().len(), 6, "{what}");
            assert!(
                o.vertices().values().all(|v| v.position.x.abs() <= 1.0),
                "{what}: stays on the edge"
            );
        }
    }
    let overlapping = section(-1. + 5e-6, (-1.25, -1. + 3e-6), Z, false);
    assert_sound(&sweep(&overlapping, &rim()).unwrap(), "overlap");
}

/// The merged gesture on a real box: the trim run round the top from a
/// corner a hair off is added to the box, watertight, with no sliver.
#[test]
fn a_merged_sweep_from_a_hair_off_a_box_corner_has_no_sliver() {
    for off in [0.0, 4e-6, -4e-6] {
        let what = format!("off {off}");
        let mut doc = Document::new();
        let ground = Plane::from_point_normal(p(0., 0., 0.), Vec3::new(0., 0., 1.)).unwrap();
        let gs = doc.add_sketch(ground);
        let base = rim();
        for i in 0..4 {
            doc.sketch_mut(gs)
                .unwrap()
                .add_segment(base[i], base[(i + 1) % 4])
                .unwrap();
        }
        let region = doc.sketch(gs).unwrap().regions().keys().next().unwrap();
        let (cube, _) = doc.extrude_region(gs, region, 1.0).unwrap();
        let top = doc
            .object(cube)
            .unwrap()
            .faces()
            .iter()
            .find(|(_, f)| f.plane.normal().z > 0.9)
            .map(|(id, _)| id)
            .unwrap();
        let x = -1. + off;
        let ps =
            doc.add_sketch(Plane::from_point_normal(p(x, 0., 0.), Vec3::new(1., 0., 0.)).unwrap());
        let ring = [
            p(x, -1.25, 0.75),
            p(x, -1., 0.75),
            p(x, -1., 1.),
            p(x, -1.25, 1.),
        ];
        for i in 0..4 {
            doc.sketch_mut(ps)
                .unwrap()
                .add_segment(ring[i], ring[(i + 1) % 4])
                .unwrap();
        }
        let region = doc.sketch(ps).unwrap().regions().keys().next().unwrap();
        let path = FollowMePath::FaceLoop {
            object: cube,
            face: top,
        };
        let (merged, _) = doc
            .follow_me_merged(ps, region, &path, None)
            .unwrap_or_else(|e| panic!("{what}: {e:?}"));
        let o = doc.object(merged).unwrap();
        assert_sound(o, &what);
        assert_no_sliver(o, &what);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]
    /// Any offset under the making tolerance, at any corner of any box
    /// rim: the swept solid is watertight, its profile end sits exactly on
    /// the corner, and nothing in it is a sliver.
    #[test]
    fn any_offset_under_making_sweeps_from_the_corner_itself(
        off in -0.999f64..0.999,
        w in 1.0f64..4.0,
        d in 1.0f64..4.0,
        at in (-20.0f64..20.0, -20.0f64..20.0),
        size in (0.02f64..0.2, 0.02f64..0.2),
        gap in prop_oneof![Just(0.0), 0.001f64..0.1],
        inside in any::<bool>(),
        far_x in any::<bool>(),
        flip in any::<bool>(),
        start in 0usize..4,
        backward in any::<bool>(),
    ) {
        let (x0, y0) = at;
        let mut path = vec![
            p(x0, y0, 0.),
            p(x0 + w, y0, 0.),
            p(x0 + w, y0 + d, 0.),
            p(x0, y0 + d, 0.),
        ];
        path.rotate_left(start);
        if backward {
            path.reverse();
        }
        let corner_x = if far_x { x0 + w } else { x0 };
        let y = if inside {
            (y0 + gap, y0 + gap + size.0)
        } else {
            (y0 - gap - size.0, y0 - gap)
        };
        let z = (-size.1, 0.0);
        let o = sweep(&section(corner_x + off * MAKING, y, z, flip), &path);
        prop_assert!(o.is_ok(), "refused: {:?}", o.err());
        let o = o.unwrap();
        assert_sound(&o, "offset sweep");
        assert_no_sliver(&o, "offset sweep");
        let exact = sweep(&section(corner_x, y, z, flip), &path).unwrap();
        assert_same_solid(&o, &exact, "offset sweep");
        // The sweep's own ring at the corner: a profile outside the loop
        // leaves its flat seam ring on the corner's plane; one inside is
        // carried onto the corner's miter, so there the exact sweep above
        // is the whole statement.
        if !inside {
            for (yy, zz) in [(y.0, z.0), (y.1, z.0), (y.1, z.1), (y.0, z.1)] {
                let want = p(corner_x, yy, zz);
                prop_assert!(
                    o.vertices().values().any(|v| v.position.approx_eq(want, 1e-9)),
                    "no profile corner at {want:?}"
                );
            }
        }
    }
}

/// A partial sweep the corner refuses still builds from where the profile
/// is drawn, exactly as it did before corners had any slack: here the
/// nearest corner is a hair off the profile and another run of the path
/// passes through it.
#[test]
fn a_partial_sweep_the_corner_refuses_still_builds_as_drawn() {
    // An L outline with corners at (0, 0) and (0, 1), both on x = 0.
    let ell = |far: f64, near: f64| {
        vec![
            p(0., 0., 0.),
            p(2., 0., 0.),
            p(2., 2., 0.),
            p(far, 2., 0.),
            p(near, 1., 0.),
            p(0., 1., 0.),
        ]
    };
    let even = ell(-1., -1.);
    // The far side a few microns out of true: refused on the corner for
    // crossing itself rather than for the fold.
    let skewed = ell(-0.999_999, -0.999_992);
    let cases = [
        (
            &even,
            -5e-6,
            (-0.25, 0.1),
            (-0.15, 0.),
            -0.5,
            6_859_870_719_542_148_359,
        ),
        (
            &even,
            -5e-6,
            (-0.25, 0.1),
            (-0.15, 0.),
            -2.,
            3_866_627_287_460_528_839,
        ),
        (
            &skewed,
            5.4e-6,
            (-1.7, -0.6),
            (-0.15, 0.02),
            9.708,
            8_424_120_329_655_237_855_u64,
        ),
    ];
    for (path, off, y, z, stop, want) in cases {
        let what = format!("off {off} stop {stop}");
        let run =
            |x: f64| Object::from_follow_me_to(&section(x, y, z, false), path, true, &[], stop);
        assert!(run(0.).is_err(), "{what}: the corner itself refuses");
        let o = run(off).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert_sound(&o, &what);
        assert_eq!(fingerprint(&o), want, "{what}: not as drawn");
    }
}

/// A partial sweep whose corner refusal sends the walk on to the path's
/// real corners alone still builds: here the path carries a vertex where it
/// runs straight on, and the profile sits a hair off a corner.
#[test]
fn a_partial_sweep_beside_a_straight_through_vertex_still_builds() {
    let path = [
        p(0., 0., 0.),
        p(2.2076439404271238, 0., 0.),
        p(2.2076439404271238, 1.748200707627023, 0.),
        p(1.9482760125180005, 1.748200707627023, 0.),
        p(1.9482760125180005, 3.23713341372568, 0.),
        p(0., 3.23713341372568, 0.),
        p(0., 0.24350613022321133, 0.),
        p(0., 0.03152487269673854, 0.),
    ];
    let x = 1.9482676079389458;
    let ring = vec![
        p(x, 3.4951617380208404, -0.3714276176592483),
        p(x, 3.079133369927788, -0.3714276176592483),
        p(x, 3.079133369927788, 0.),
        p(x, 3.4951617380208404, 0.),
    ];
    let plane = Plane::from_point_normal(ring[0], Vec3::new(-1., 0., 0.)).unwrap();
    let profile = Profile::new(plane, ring, vec![]).unwrap();
    let o = Object::from_follow_me_to(&profile, &path, true, &[], 10.165861221246127)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_sound(&o, "straight-through vertex");
}
