//! `Vec3::normalized` on vectors whose components are finite but whose
//! squares overflow, and proof that ordinary vectors normalize to exactly
//! the bits they always did.
//!
//! A finite normal such as `(1e200, 0, 0)` used to square to infinity, so
//! its length was infinite and the "unit" vector came back as `(0, 0, 0)`
//! with `Ok`. A plane built from it had no normal, and a dimension on that
//! plane saved a file that would not reopen.

use kernel::{Anchor, CapturedCurve, Document, Plane, Point3, RadialKind, Vec3, tol};

/// The formula `normalized` used before overflow handling: the reference
/// for every vector whose squared length is finite.
fn old_normalized(v: Vec3) -> Option<Vec3> {
    let len = v.length();
    if len < tol::NORMALIZE_MIN_LENGTH {
        return None;
    }
    Some(v / len)
}

fn bits(v: Vec3) -> [u64; 3] {
    [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]
}

fn assert_unit(v: Vec3) {
    assert!(
        v.x.is_finite() && v.y.is_finite() && v.z.is_finite(),
        "{v:?}"
    );
    assert!(
        (v.length() - 1.0).abs() <= 4.0 * f64::EPSILON,
        "{v:?} is not unit"
    );
}

fn anchor(x: f64) -> Anchor {
    Anchor {
        node: None,
        point: Point3::new(x, 0.0, 0.0),
    }
}

/// The repro: a linear dimension on a plane whose normal is `(1e200, 0, 0)`
/// must save a file that reopens.
#[test]
fn huge_normal_linear_dimension_saves_a_file_that_reopens() {
    let mut doc = Document::new();
    let plane = Plane::from_point_normal(Point3::ORIGIN, Vec3::new(1e200, 0.0, 0.0))
        .expect("a finite nonzero normal has a direction");
    assert_eq!(plane.normal(), Vec3::new(1.0, 0.0, 0.0));
    doc.add_linear_dimension(
        anchor(0.0),
        anchor(1.0),
        Vec3::new(0.0, 1.0, 0.0),
        plane,
        None,
    )
    .expect("dimension added");
    let bytes = doc.save();
    Document::load(&bytes).expect("the saved file reopens");
}

/// The radial path: the app's `plane_slice` decodes `[p, n]` with
/// `Plane::from_point_normal`, so a huge normal reaches a radial dimension's
/// captured curve the same way.
#[test]
fn huge_normal_radial_dimension_saves_a_file_that_reopens() {
    let mut doc = Document::new();
    let plane = Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, -3e250))
        .expect("a finite nonzero normal has a direction");
    assert_eq!(plane.normal(), Vec3::new(0.0, 0.0, -1.0));
    let curve = CapturedCurve {
        center: Point3::ORIGIN,
        radius: 1.0,
        plane,
    };
    doc.add_radial_dimension(
        Anchor {
            node: None,
            point: Point3::new(1.0, 0.0, 0.0),
        },
        RadialKind::Radius,
        curve,
        Vec3::new(1.0, 0.0, 0.0),
        None,
    )
    .expect("dimension added");
    let bytes = doc.save();
    Document::load(&bytes).expect("the saved file reopens");
}

#[test]
fn plane_from_a_huge_normal_is_the_plane_of_its_direction() {
    let p = Point3::new(2.0, 3.0, 5.0);
    let plane = Plane::from_point_normal(p, Vec3::new(1e200, 0.0, 0.0)).unwrap();
    assert_eq!(plane.normal(), Vec3::new(1.0, 0.0, 0.0));
    assert!(plane.signed_distance(p).abs() <= tol::PLANE_DIST);
    assert!((plane.signed_distance(Point3::new(3.0, 3.0, 5.0)) - 1.0).abs() <= tol::PLANE_DIST);

    let tilted = Plane::from_point_normal(p, Vec3::new(1e200, 1e200, 0.0)).unwrap();
    assert_unit(tilted.normal());
    assert!(tilted.signed_distance(p).abs() <= tol::PLANE_DIST);
}

#[test]
fn finite_components_whose_squares_overflow_normalize_to_a_unit_vector() {
    let cases = [
        (Vec3::new(1e200, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)),
        (Vec3::new(0.0, -1e200, 0.0), Vec3::new(0.0, -1.0, 0.0)),
        (Vec3::new(0.0, 0.0, f64::MAX), Vec3::new(0.0, 0.0, 1.0)),
        (Vec3::new(3e200, 4e200, 0.0), Vec3::new(0.6, 0.8, 0.0)),
        (
            Vec3::new(f64::MAX, f64::MAX, f64::MAX),
            Vec3::new(1.0, 1.0, 1.0) / 3f64.sqrt(),
        ),
        (
            Vec3::new(-1e300, 2e300, -2e300),
            Vec3::new(-1.0, 2.0, -2.0) / 3.0,
        ),
        // Each square is finite, the sum is not.
        (
            Vec3::new(1e154, 1e154, 1e154),
            Vec3::new(1.0, 1.0, 1.0) / 3f64.sqrt(),
        ),
        // One huge component beside ordinary ones.
        (Vec3::new(1e200, 1.0, -1.0), Vec3::new(1.0, 1e-200, -1e-200)),
    ];
    for (v, want) in cases {
        let got = v.normalized().unwrap_or_else(|e| panic!("{v:?}: {e}"));
        assert_unit(got);
        assert!(
            got.approx_eq(want, 4.0 * f64::EPSILON),
            "{v:?} -> {got:?}, want {want:?}"
        );
        // The direction is the input's, sign for sign.
        for (g, c) in [(got.x, v.x), (got.y, v.y), (got.z, v.z)] {
            assert_eq!(g == 0.0, c == 0.0, "{v:?} -> {got:?}");
            if c != 0.0 {
                assert_eq!(
                    g.is_sign_negative(),
                    c.is_sign_negative(),
                    "{v:?} -> {got:?}"
                );
            }
        }
    }
}

/// A deterministic spread of vectors whose squared length is finite:
/// magnitudes from well under `NORMALIZE_MIN_LENGTH` up to the edge of
/// overflow, every sign, zero components, and subnormals. Each must give
/// exactly the old result: the same bits on `Ok`, `Err` where it was `None`.
#[test]
fn ordinary_and_tiny_vectors_normalize_to_the_same_bits_as_before() {
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut vectors = Vec::new();
    for _ in 0..20_000 {
        let mut c = [0.0f64; 3];
        // A shared exponent so the components are of comparable size, and
        // per-component jitter so some are much smaller than the rest.
        let base = (next() % 330) as i32 - 330 + 150; // 1e-180 ..= 1e149
        for slot in &mut c {
            let r = next();
            if r % 11 == 0 {
                continue; // a zero component
            }
            let mantissa = 1.0 + (r >> 11) as f64 / (1u64 << 53) as f64 * 8.999;
            let jitter = ((r >> 3) % 9) as i32 - 6;
            let mut x = mantissa * 10f64.powi(base + jitter);
            if r & 1 == 1 {
                x = -x;
            }
            *slot = x;
        }
        vectors.push(Vec3::new(c[0], c[1], c[2]));
    }
    vectors.extend([
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 0.0, 3.0),
        Vec3::new(1.0, 2.0, 3.0),
        Vec3::new(-0.3, 0.1, 1e-9),
        Vec3::new(1e-12, 0.0, 0.0),
        Vec3::new(9.99e-13, 0.0, 0.0),
        Vec3::new(1e-13, 1e-13, 1e-13),
        Vec3::new(6e-13, 6e-13, 6e-13),
        Vec3::new(1e-200, 0.0, 0.0),
        Vec3::new(5e-324, 0.0, 0.0),
        Vec3::new(f64::MIN_POSITIVE, -f64::MIN_POSITIVE, 0.0),
        Vec3::new(1e154, 0.0, 0.0),
        Vec3::new(1e154, 1e154, 0.0),
        Vec3::ZERO,
    ]);
    let mut oks = 0;
    let mut errs = 0;
    for v in vectors {
        if !v.length_squared().is_finite() {
            continue;
        }
        match (old_normalized(v), v.normalized()) {
            (Some(want), Ok(got)) => {
                assert_eq!(bits(got), bits(want), "{v:?}: {got:?} vs {want:?}");
                oks += 1;
            }
            (None, Err(_)) => errs += 1,
            (want, got) => panic!("{v:?}: old {want:?}, new {got:?}"),
        }
    }
    // The spread exercises both outcomes in earnest.
    assert!(oks > 5_000 && errs > 5_000, "oks {oks}, errs {errs}");
}
