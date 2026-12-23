//! Executable specs for typed Follow Me station counts on an arc sweep
//! (audit T-F9): extra collinear stations must never land inside a
//! corner's miter span, so a typed count at zero twist builds the same
//! solid family as the automatic count instead of refusing PathTooTight.

use kernel::SweepOptions;
use kernel::math::{Plane, Point3};
use kernel::sketch::{CurveGeom, Profile};
use kernel::topo::{Object, WatertightState};
use kernel::trig;

fn sweep(stations: Option<u32>, segs: usize) -> Result<Object, kernel::ops::FollowMeError> {
    let ring = vec![
        Point3::new(2.5, 0.0, -0.1),
        Point3::new(3.5, 0.0, -0.1),
        Point3::new(3.5, 0.0, 0.1),
        Point3::new(2.5, 0.0, 0.1),
    ];
    let profile = Profile::new(Plane::from_polygon(&ring).unwrap(), ring, vec![]).unwrap();
    let path: Vec<Point3> = (0..=segs)
        .map(|i| {
            let a = std::f64::consts::FRAC_PI_2 * i as f64 / segs as f64;
            Point3::new(3.0 * trig::cos(a), 3.0 * trig::sin(a), 0.0)
        })
        .collect();
    let curves = vec![
        Some(CurveGeom {
            center: Point3::ORIGIN,
            radius: 3.0,
        });
        segs
    ];
    let opts = SweepOptions {
        twist: 0.0,
        end_scale: 1.0,
        stations,
    };
    Object::from_follow_me_with(&profile, &path, false, &curves, None, opts)
}

fn assert_builds(stations: Option<u32>, segs: usize) -> Object {
    let o = sweep(stations, segs)
        .unwrap_or_else(|e| panic!("segs={segs} stations={stations:?} must build, got {e:?}"));
    o.validate().unwrap();
    assert_eq!(o.watertight(), WatertightState::Watertight);
    o
}

#[test]
fn typed_station_counts_at_zero_twist_build_on_a_two_segment_arc() {
    for n in [16, 64] {
        assert_builds(Some(n), 2);
    }
}

#[test]
fn typed_station_counts_build_across_segment_counts() {
    for segs in [2, 3, 4] {
        for n in [4, 8, 16, 32, 64] {
            assert_builds(Some(n), segs);
        }
    }
}

#[test]
fn automatic_station_count_keeps_its_face_count() {
    assert_eq!(assert_builds(None, 2).faces().len(), 10);
}

#[test]
fn a_fine_station_count_keeps_the_same_face_count() {
    // A count that builds today (18 faces); the fix must not change it.
    let o = assert_builds(Some(GUARD_N), 2);
    assert_eq!(o.faces().len(), GUARD_FACES);
}

const GUARD_N: u32 = 2;
const GUARD_FACES: usize = 18;

// ---------------------------------------------------------------------
// AUDFIX-SPEC: audit survivor AUD-4.
// ---------------------------------------------------------------------

/// The typed count only adds collinear stations on each chord, so its solid
/// is the automatic count's solid: the same volume, to the chord error of a
/// path that is the same polyline either way. A fix that drops stations or
/// puts them off the path changes the volume.
#[test]
fn a_typed_station_count_has_the_automatic_countss_volume() {
    for segs in [2, 3, 4] {
        let auto = assert_builds(None, segs).signed_volume();
        for n in [4, 8, 16, 32, 64] {
            let typed = assert_builds(Some(n), segs).signed_volume();
            assert!(
                (typed - auto).abs() <= 1e-6 * auto.abs(),
                "segs={segs} n={n}: typed volume {typed} vs automatic {auto}"
            );
        }
    }
}

/// Pappus: the profile (area 0.2, centroid radius 3) swept a quarter turn is
/// 0.2 * 3 * pi / 2; the polyline path sits a little inside that.
#[test]
fn typed_and_automatic_volumes_agree_with_pappus() {
    let pappus = 0.2 * 3.0 * std::f64::consts::FRAC_PI_2;
    for segs in [2, 4] {
        for stations in [None, Some(16)] {
            let v = assert_builds(stations, segs).signed_volume();
            assert!(
                v <= pappus && v > 0.9 * pappus,
                "segs={segs} stations={stations:?}: volume {v}, Pappus {pappus}"
            );
        }
    }
}

/// `GUARD_N` is 2, the coarsest count, not a fine one. A typed 2 on a
/// two-segment arc keeps 18 faces, and a finer typed count has strictly more
/// faces (each extra station adds a ring of side faces).
#[test]
fn a_finer_typed_count_has_more_faces_than_the_coarse_guard_count() {
    let counts: Vec<usize> = [GUARD_N, 8, 32, 64]
        .iter()
        .map(|&n| assert_builds(Some(n), 2).faces().len())
        .collect();
    assert_eq!(counts[0], GUARD_FACES);
    assert!(
        counts.windows(2).all(|w| w[0] < w[1]),
        "faces by count: {counts:?}"
    );
}

// ---- Round two: a partial open sweep just past a corner ----------------
//
// The corner snap measures the miter span on the turned, end-scaled ring;
// the advance check and the station skip measured the untwisted, unscaled
// one. Stops in the gap between the two refused although stops on either
// side built (Guiding Light: a buildable drag is never refused).

fn l_path(leg_x: f64, leg_y: f64) -> Vec<Point3> {
    vec![
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(leg_x, 0.0, 0.0),
        Point3::new(leg_x, leg_y, 0.0),
    ]
}

fn partial(
    profile_ring: Vec<Point3>,
    path: &[Point3],
    stop: f64,
    opts: SweepOptions,
) -> Result<Object, kernel::ops::FollowMeError> {
    let profile = Profile::new(
        Plane::from_polygon(&profile_ring).unwrap(),
        profile_ring,
        vec![],
    )
    .unwrap();
    Object::from_follow_me_with(&profile, path, false, &[], Some(stop), opts)
}

fn assert_partial_builds(
    ring: &[Point3],
    path: &[Point3],
    stop: f64,
    opts: SweepOptions,
    label: &str,
) {
    let o = partial(ring.to_vec(), path, stop, opts)
        .unwrap_or_else(|e| panic!("{label}: stop {stop} must build, got {e:?}"));
    o.validate()
        .unwrap_or_else(|e| panic!("{label}: stop {stop} invalid: {e:?}"));
    assert_eq!(
        o.watertight(),
        WatertightState::Watertight,
        "{label}: stop {stop} not watertight"
    );
}

/// A 2x2 square centred on the seam at the path start.
fn seam_square() -> Vec<Point3> {
    vec![
        Point3::new(0.0, -1.0, -1.0),
        Point3::new(0.0, 1.0, -1.0),
        Point3::new(0.0, 1.0, 1.0),
        Point3::new(0.0, -1.0, 1.0),
    ]
}

/// kspan-haiku-1: end scale alone, twist 0.
#[test]
fn end_scale_alone_builds_every_stop_past_a_corner() {
    let path = l_path(10.0, 10.0);
    for (end_scale, stops) in [
        (0.6, [10.7, 10.8, 10.9, 11.0]),
        (0.5, [10.6, 10.8, 10.9, 11.0]),
    ] {
        let opts = SweepOptions {
            twist: 0.0,
            end_scale,
            stations: None,
        };
        for stop in stops {
            assert_partial_builds(
                &seam_square(),
                &path,
                stop,
                opts,
                &format!("end_scale {end_scale}"),
            );
        }
    }
}

/// kspan-haiku-1: twist and end scale together.
#[test]
fn twist_with_end_scale_builds_every_stop_past_a_corner() {
    let path = l_path(10.0, 10.0);
    for stations in [None, Some(3)] {
        let opts = SweepOptions {
            twist: 1.5,
            end_scale: 0.6,
            stations,
        };
        assert_partial_builds(
            &seam_square(),
            &path,
            10.8,
            opts,
            &format!("twist 1.5 end_scale 0.6 stations {stations:?}"),
        );
    }
}

/// A 0.2 square at x = 2 standing inward of the first leg.
fn inward_square() -> Vec<Point3> {
    vec![
        Point3::new(2.0, 0.0, 0.0),
        Point3::new(2.0, 0.2, 0.0),
        Point3::new(2.0, 0.2, 0.2),
        Point3::new(2.0, 0.0, 0.2),
    ]
}

fn stops_4_3_to_5_3() -> impl Iterator<Item = f64> {
    (0..=50).map(|i| 4.3 + 0.02 * i as f64)
}

/// kspan-sonnet-2: inserted stations must stay out of the scaled, turned
/// corner ring's miter span.
#[test]
fn typed_stations_with_twist_and_growth_build_every_stop_past_a_corner() {
    let path = l_path(4.0, 10.0);
    let opts = SweepOptions {
        twist: 1.5,
        end_scale: 2.5,
        stations: Some(3),
    };
    for stop in stops_4_3_to_5_3() {
        assert_partial_builds(&inward_square(), &path, stop, opts, "stations Some(3)");
    }
}

/// kspan-sonnet-2 guard: default options build at every stop of the range.
#[test]
fn default_options_build_every_stop_past_a_corner() {
    let path = l_path(4.0, 10.0);
    let opts = SweepOptions {
        twist: 0.0,
        end_scale: 1.0,
        stations: None,
    };
    for stop in stops_4_3_to_5_3() {
        assert_partial_builds(&inward_square(), &path, stop, opts, "default options");
    }
}
