//! The view-plane basis pages are laid out in: only the direction of the
//! camera's up vector matters, as in the line drawing itself.
#![allow(clippy::disallowed_methods)]

use headless_render::basis;
use kernel::Vec3;

const DIR: Vec3 = Vec3 {
    x: 0.0,
    y: 1.0,
    z: 0.0,
};

#[test]
fn the_length_of_the_up_vector_does_not_change_the_basis() {
    for up in [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 0.0, -1.0]] {
        let unit = basis(DIR, Vec3::new(up[0], up[1], up[2]));
        assert!((unit.0.length() - 1.0).abs() < 1e-12);
        assert!((unit.1.length() - 1.0).abs() < 1e-12);
        for l in [5e-324, 1e-300, 1e-10, 0.5, 1e3, 1e154, 1e200, f64::MAX] {
            let got = basis(DIR, Vec3::new(up[0] * l, up[1] * l, up[2] * l));
            assert_eq!(unit, got, "up {up:?} x {l:e}");
        }
    }
}

/// An up that names no direction (zero, along the view, not finite) takes the
/// fallback basis.
#[test]
fn an_up_without_a_direction_takes_the_fallback_basis() {
    let fallback = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
    for up in [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 1e200, 0.0),
        Vec3::new(0.0, 0.0, f64::INFINITY),
        Vec3::new(0.0, 0.0, f64::NAN),
    ] {
        assert_eq!(basis(DIR, up), fallback, "up {up:?}");
    }
}
