//! A blend size equal to the length of a neighbor edge either builds a valid
//! solid or refuses as the sizes just past it do, with a limit; it is never
//! reported as a broken result or as other geometry in the way. The largest
//! size reported agrees with what builds.
//!
//! Lengths are meters.

use crate::common;

use common::curves::*;
use kernel::{BlendError, BlendProfile, BlendSpec, CornerStyle, Object};

const MM: f64 = 1e-3;

/// The prism 20 mm tall on `outline` (mm), and a blend of its top edge along
/// y = 0, without propagation.
fn blend_of(outline: &[(f64, f64)], profile: BlendProfile) -> (Object, BlendSpec) {
    let pts: Vec<(f64, f64)> = outline.iter().map(|&(x, y)| (x * MM, y * MM)).collect();
    let obj = prism(&pts, 20.0 * MM);
    let edge = edge_between(
        &obj,
        p3(0.0, 0.0, 20.0 * MM),
        p3(100.0 * MM, 0.0, 20.0 * MM),
    );
    let spec = BlendSpec {
        pick: None,
        edges: vec![edge],
        profile,
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    (obj, spec)
}

fn chamfer(mm: f64) -> BlendProfile {
    BlendProfile::Chamfer {
        setback_a: mm * MM,
        setback_b: mm * MM,
    }
}

fn round(mm: f64) -> BlendProfile {
    BlendProfile::Round {
        radius: mm * MM,
        segments: 6,
    }
}

fn assert_a_size_limit(outline: &[(f64, f64)], profile: fn(f64) -> BlendProfile) {
    let (obj, beyond) = blend_of(outline, profile(10.001));
    let limit = match obj.blend_edges(&beyond).map(|_| ()) {
        Err(BlendError::RadiusTooLarge { max, .. }) => max,
        other => panic!("10.001 mm: {other:?}"),
    };
    let mut wrong = Vec::new();
    for size in [10.0, 10.0000005] {
        let (obj, spec) = blend_of(outline, profile(size));
        let max = obj.max_blend_size(&spec).expect("a limit").max;
        match obj.blend_edges(&spec) {
            Ok((out, _)) => {
                assert_valid_solid(&out);
                if max < size * MM - kernel::tol::POINT_MERGE {
                    wrong.push(format!("{size} mm builds but the largest size is {max}"));
                }
            }
            Err(BlendError::RadiusTooLarge { max: named, .. }) => {
                if !((named - limit).abs() < 1e-7 && named > 0.0) {
                    wrong.push(format!("{size} mm names {named}, beyond names {limit}"));
                }
                if max >= size * MM {
                    wrong.push(format!("{size} mm refuses but the largest size is {max}"));
                }
            }
            Err(e) => wrong.push(format!("{size} mm: {e:?}")),
        }
        let (obj, at_max) = blend_of(outline, profile(max / MM));
        match obj.blend_edges(&at_max) {
            Ok((out, _)) => assert_valid_solid(&out),
            Err(e) => wrong.push(format!("the largest size {max} refuses: {e:?}")),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The far side is two collinear segments, 10 mm behind the blended edge.
const SPLIT_BACK: [(f64, f64); 5] = [
    (0.0, 0.0),
    (100.0, 0.0),
    (100.0, 10.0),
    (50.0, 10.0),
    (0.0, 10.0),
];

/// A notch in the far side reaching to 5 mm behind the blended edge.
const DEEP_NOTCH: [(f64, f64); 7] = [
    (0.0, 0.0),
    (100.0, 0.0),
    (100.0, 10.0),
    (60.0, 20.0),
    (50.0, 5.0),
    (40.0, 20.0),
    (0.0, 10.0),
];

/// A notch in the far side whose tip is 10 mm behind the blended edge.
const TOUCHING_NOTCH: [(f64, f64); 7] = [
    (0.0, 0.0),
    (100.0, 0.0),
    (100.0, 10.0),
    (60.0, 20.0),
    (50.0, 10.0),
    (40.0, 20.0),
    (0.0, 10.0),
];

#[test]
fn a_chamfer_as_deep_as_a_split_far_side_is_built_or_limited() {
    assert_a_size_limit(&SPLIT_BACK, chamfer);
}

#[test]
fn a_round_as_deep_as_a_split_far_side_is_built_or_limited() {
    assert_a_size_limit(&SPLIT_BACK, round);
}

#[test]
fn a_chamfer_as_deep_as_the_side_edges_past_a_deep_notch_is_limited() {
    assert_a_size_limit(&DEEP_NOTCH, chamfer);
}

#[test]
fn a_chamfer_as_deep_as_the_side_edges_to_a_touching_notch_is_built_or_limited() {
    assert_a_size_limit(&TOUCHING_NOTCH, chamfer);
}
