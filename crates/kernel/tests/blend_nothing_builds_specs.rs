//! Executable specs for the refusals of sizes far beyond what fits.
//!
//! A size far too large is still only too large: the refusal says so and
//! names the largest size that fits, the same size any smaller oversize
//! names. And where a Push/Pull beside a blend cannot put the blend back,
//! the blend's refusal is the one a user hears if the plain push refuses
//! too.
//!
//! Lengths are meters.

use crate::common;

use common::curves::*;
use kernel::{
    BlendError, BlendProfile, BlendPush, BlendSpec, CornerStyle, Document, EdgeId, FaceId,
    LimitFeature, Object, ObjectId, Vec3,
};

fn spec(edges: Vec<EdgeId>, profile: BlendProfile) -> BlendSpec {
    BlendSpec {
        pick: None,
        edges,
        profile,
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

fn round(radius: f64) -> BlendProfile {
    BlendProfile::Round {
        radius,
        segments: 6,
    }
}

fn chamfer(d: f64) -> BlendProfile {
    BlendProfile::Chamfer {
        setback_a: d,
        setback_b: d,
    }
}

// ------------------------------------------------------ very oversized

/// A cube of side `side`, one top edge, asked for a profile of each size in
/// `asked`: every ask names the cube's side as the largest size that fits,
/// and, where `feature` is given, what limits it there.
fn names_the_side(
    side: f64,
    profile: fn(f64) -> BlendProfile,
    feature: Option<LimitFeature>,
    asked: &[f64],
) {
    let obj: Object = box_xyz(side, side, side);
    let edge = edge_between(&obj, p3(0.0, 0.0, side), p3(side, 0.0, side));
    let fits = |max: f64, limited_by: LimitFeature| {
        (max - side).abs() <= 1e-6 * side && feature.is_none_or(|f| f == limited_by)
    };
    let mut wrong = Vec::new();
    for &size in asked {
        let s = spec(vec![edge], profile(size));
        match obj.max_blend_size(&s) {
            Ok(l) if fits(l.max, l.limited_by) => {}
            other => wrong.push(format!("max_blend_size at {size}: {other:?}")),
        }
        match obj.blend_edges(&s).map(|_| ()) {
            Err(BlendError::RadiusTooLarge { max, limited_by }) if fits(max, limited_by) => {}
            other => wrong.push(format!("blend_edges at {size}: {other:?}")),
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// A round's limit here is the neighboring edge. A chamfer's limiting
/// feature is not pinned: only the size it names is.
const ROUND_LIMIT: Option<LimitFeature> = Some(LimitFeature::NeighborEdge);

#[test]
fn reference_an_oversized_blend_names_the_cubes_side() {
    names_the_side(1.0, round, ROUND_LIMIT, &[2.0, 1e3, 1e5]);
    names_the_side(0.01, round, ROUND_LIMIT, &[0.02, 10.0, 1e3]);
    names_the_side(1.0, chamfer, None, &[2.0, 1e3, 1e5]);
}

#[test]
fn a_round_millions_of_times_too_large_still_names_the_cubes_side() {
    names_the_side(1.0, round, ROUND_LIMIT, &[3e6, 1e9]);
}

#[test]
fn a_round_millions_of_times_too_large_on_a_small_cube_names_its_side() {
    names_the_side(0.01, round, ROUND_LIMIT, &[3e4, 1e7]);
}

#[test]
fn a_chamfer_millions_of_times_too_large_still_names_the_cubes_side() {
    names_the_side(1.0, chamfer, None, &[3e6, 1e9]);
}

// ------------------------------------------------- a push beside a blend

/// A regular octagonal prism, circumradius 20 mm, 30 mm tall, a vertex on
/// the +x axis, with a 1 mm round on every top edge but the first.
fn octagon_open_rim() -> (Document, ObjectId) {
    let p = |i: usize, z: f64| {
        let a = std::f64::consts::TAU * (i % 8) as f64 / 8.0;
        p3(
            0.020 * kernel::trig::cos(a),
            0.020 * kernel::trig::sin(a),
            z,
        )
    };
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        for i in 0..8 {
            sk.add_segment(p(i, 0.0), p(i + 1, 0.0)).unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    let o = doc.extrude_region(s, r, 0.030).unwrap().0;
    let edges: Vec<EdgeId> = (1..8)
        .map(|i| edge_between(doc.object(o).unwrap(), p(i, 0.030), p(i + 1, 0.030)))
        .collect();
    doc.blend_edges(o, &spec(edges, round(0.001))).unwrap();
    (doc, o)
}

/// The side face under the unrounded top edge.
fn open_side(doc: &Document, o: ObjectId) -> FaceId {
    let obj = doc.object(o).unwrap();
    let a = std::f64::consts::FRAC_PI_8;
    let n = Vec3::new(kernel::trig::cos(a), kernel::trig::sin(a), 0.0);
    obj.faces()
        .iter()
        .find(|(_, f)| f.blend.is_none() && f.plane.normal().approx_eq(n, 1e-9))
        .map(|(id, _)| id)
        .expect("the side face")
}

/// Pushing the side under the open edge outward raises walls where the
/// round ends, and no round of any size fits those edges there. If the
/// blend cannot follow, its reason is about this move, so it stands in for
/// the plain push's refusal whenever that refuses too.
#[test]
fn a_blend_that_fits_at_no_size_after_a_push_is_the_reason_the_user_hears() {
    for d in [0.010, 0.002] {
        let (mut doc, o) = octagon_open_rim();
        let side = open_side(&doc, o);
        match doc
            .push_pull_near_blend(kernel::PushSite::World, o, side, d)
            .unwrap()
        {
            BlendPush::Carried(_) => {}
            BlendPush::Fallback(cause) => assert!(
                cause.replaces_plain_push_refusal(),
                "at {d}: {cause:?} would be dropped for the plain push's refusal"
            ),
            other => panic!("at {d}: {other:?}"),
        }
    }
}
