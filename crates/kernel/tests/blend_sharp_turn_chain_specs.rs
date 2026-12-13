//! A chamfer or round along a picked loop that turns a sharp corner where a
//! faceted arc's rim meets a straight edge: the strip must keep its setback
//! from every edge up to the corner and miter there, as it does on a loop
//! of straight edges alone.
//!
//! The expected geometry is computed here, independently of the blend code.
//! A blend along a whole loop of a flat top with upright walls under it,
//! mitered at every corner, takes off at depth `s` the band `w(s)` wide to
//! the left of the loop, between the loop and its mitered offset by `w`:
//! area `L w - w² Σ tan(turn / 2)`. Integrated over the profile's depth that
//! is the volume removed. The loop is the faceted ring itself, so a strip
//! built on the true circle the arc's facets stand for differs by a little,
//! measured on loops the catalogue builds (the tangent slot and the rounded
//! rectangle below).

use crate::common;

use std::f64::consts::PI;

use common::curves::*;
use kernel::{BlendProfile, BlendSpec, CornerStyle, EdgeId, Object, Point3, Sketch};

const MM: f64 = 1e-3;

/// The top face at height `z`: each of its loops as its edges and corners
/// in order, the face to the left, the outer loop first.
fn top_loops(o: &Object, z: f64) -> Vec<(Vec<EdgeId>, Vec<Point3>)> {
    let tops: Vec<_> = o
        .faces()
        .values()
        .filter(|f| {
            f.plane.normal().z > 1.0 - 1e-9
                && o.loop_positions(f.outer_loop)
                    .all(|p| (p.z - z).abs() < 1e-9)
        })
        .collect();
    assert_eq!(tops.len(), 1, "one top face");
    std::iter::once(tops[0].outer_loop)
        .chain(tops[0].inner_loops.iter().copied())
        .map(|l| {
            let edges = o
                .loop_half_edges(l)
                .map(|h| o.half_edges()[h].edge)
                .collect();
            (edges, o.loop_positions(l).collect())
        })
        .collect()
}

/// Every corner of every loop of the top face at height `z`.
fn top_points(o: &Object, z: f64) -> Vec<Point3> {
    top_loops(o, z).into_iter().flat_map(|(_, p)| p).collect()
}

/// The profile as the band's width `w` at depth `s` below the top, a
/// polyline `(s, w)` from the top down: a chamfer's straight line, or a
/// round of `n` facets whose vertices lie on its circle at equal angles.
fn band(d: f64, round: Option<u32>) -> Vec<(f64, f64)> {
    match round {
        None => vec![(0.0, d), (d, 0.0)],
        Some(n) => (0..=n)
            .map(|k| {
                let th = PI / 2.0 * f64::from(k) / f64::from(n);
                (d - d * kernel::trig::cos(th), d - d * kernel::trig::sin(th))
            })
            .collect(),
    }
}

/// The volume a blend of profile `band` takes off along the whole of
/// `ring`, mitered at every corner. Checks that no edge of the deepest
/// offset (the widest band) is consumed, where the formula would stop
/// holding.
fn mitered_removal(ring: &[Point3], band: &[(f64, f64)]) -> f64 {
    let n = ring.len();
    let dir = |i: usize| (ring[(i + 1) % n] - ring[i]).normalized().unwrap();
    let half_turn_tan: Vec<f64> = (0..n)
        .map(|i| {
            let (a, b) = (dir((i + n - 1) % n), dir(i));
            kernel::trig::tan(kernel::trig::atan2(a.x * b.y - a.y * b.x, a.dot(b)) / 2.0)
        })
        .collect();
    let w_max = band.iter().map(|b| b.1).fold(0.0, f64::max);
    let mut length = 0.0;
    for i in 0..n {
        let len = (ring[(i + 1) % n] - ring[i]).length();
        let offset = len - w_max * (half_turn_tan[i] + half_turn_tan[(i + 1) % n]);
        assert!(offset > 0.0, "edge {i} of the loop is consumed: {offset}");
        length += len;
    }
    let sum: f64 = half_turn_tan.iter().sum();
    let area = |w: f64| length * w - w * w * sum;
    // The area is quadratic in `w`, and `w` linear in `s` on each piece:
    // Simpson's rule is exact.
    band.windows(2)
        .map(|p| {
            let ((s0, w0), (s1, w1)) = (p[0], p[1]);
            (s1 - s0) / 6.0 * (area(w0) + 4.0 * area((w0 + w1) / 2.0) + area(w1))
        })
        .sum()
}

fn spec(edges: Vec<EdgeId>, d: f64, round: Option<u32>) -> BlendSpec {
    BlendSpec {
        pick: None,
        edges,
        profile: match round {
            Some(segments) => BlendProfile::Round {
                radius: d,
                segments,
            },
            None => BlendProfile::Chamfer {
                setback_a: d,
                setback_b: d,
            },
        },
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

/// Blends the top face's loops `which` at size `d` in one pick and returns
/// the result with the volume taken off and the mitered offsets' volume.
fn blend_top(
    o: &Object,
    z: f64,
    which: &[usize],
    d: f64,
    round: Option<u32>,
) -> (Object, f64, f64) {
    let loops = top_loops(o, z);
    let edges: Vec<EdgeId> = which.iter().flat_map(|&i| loops[i].0.clone()).collect();
    let want: f64 = which
        .iter()
        .map(|&i| mitered_removal(&loops[i].1, &band(d, round)))
        .sum();
    let (after, _) = o
        .blend_edges(&spec(edges, d, round))
        .expect("the blend builds");
    assert_valid_solid(&after);
    assert!(
        kernel::patch::self_intersection_for_test(&after).is_none(),
        "no self-intersection"
    );
    let got = o.volume().unwrap() - after.volume().unwrap();
    (after, got, want)
}

fn seg(s: &mut Sketch, a: (f64, f64), b: (f64, f64)) {
    s.add_segment(p3(a.0 * MM, a.1 * MM, 0.0), p3(b.0 * MM, b.1 * MM, 0.0))
        .unwrap();
}

/// A 120 × 80 × 30 mm plate with a through slot: straight sides y = 32 and
/// y = 48 mm from x = 38 to 82 mm, ends half circles of 8 mm radius (24
/// facets each) or, with `arcs` false, square. With `notch` the straight
/// side y = 32 is moved `notch` mm into the material, so a notch 44 mm wide
/// opens off the slot, and its walls x = 38 and x = 82 mm meet the round
/// ends square at y = 32. (A slot pocket in a box with that wall pushed 10
/// mm makes the same rim.)
fn slot_plate(notch: f64, arcs: bool) -> Object {
    let mut s = Sketch::on_plane(ground());
    let r = [(0.0, 0.0), (120.0, 0.0), (120.0, 80.0), (0.0, 80.0)];
    for i in 0..4 {
        seg(&mut s, r[i], r[(i + 1) % 4]);
    }
    let y0 = 32.0 - notch;
    seg(&mut s, (38.0, y0), (82.0, y0));
    if notch > 0.0 {
        seg(&mut s, (82.0, y0), (82.0, 32.0));
        seg(&mut s, (38.0, 32.0), (38.0, y0));
    }
    if arcs {
        add_arc(
            &mut s,
            p3(82.0 * MM, 40.0 * MM, 0.0),
            8.0 * MM,
            -PI / 2.0,
            PI,
            24,
        );
        add_arc(
            &mut s,
            p3(38.0 * MM, 40.0 * MM, 0.0),
            8.0 * MM,
            PI / 2.0,
            PI,
            24,
        );
    } else {
        seg(&mut s, (82.0, 32.0), (90.0, 32.0));
        seg(&mut s, (90.0, 32.0), (90.0, 48.0));
        seg(&mut s, (90.0, 48.0), (82.0, 48.0));
        seg(&mut s, (38.0, 48.0), (30.0, 48.0));
        seg(&mut s, (30.0, 48.0), (30.0, 32.0));
        seg(&mut s, (30.0, 32.0), (38.0, 32.0));
    }
    seg(&mut s, (82.0, 48.0), (38.0, 48.0));
    extrude_holed_region(&s, 30.0 * MM)
}

/// How far a 1 mm blend on a slot rim with faceted round ends may stand
/// from the mitered offsets' volume: the tangent slot's chamfer and round
/// are within 0.06 mm³ of it.
const SLOT_TOLERANCE: f64 = 0.2 * MM * MM * MM;

/// The mitered corners of the notch's floor, (37, 21) and (83, 21) mm on
/// the top: each is where the 1 mm offsets of the floor y = 22 and of a
/// notch wall cross. Every one of the three edges there is straight, so
/// the point is exact whatever the arcs' facets do.
fn assert_notch_floor_mitered(after: &Object) {
    let top = top_points(after, 30.0 * MM);
    for (x, y) in [(37.0, 21.0), (83.0, 21.0)] {
        let want = p3(x * MM, y * MM, 30.0 * MM);
        assert!(
            top.iter().any(|p| p.approx_eq(want, 1e-9)),
            "the top face has a corner at ({x}, {y}) mm; nearest {:?}",
            top.iter()
                .min_by(|a, b| (**a - want).length().total_cmp(&(**b - want).length()))
                .map(|p| (p.x / MM, p.y / MM))
        );
    }
    // Along the floor the top stops 1 mm short of it: no corner of the top
    // face lies between the floor's offset and the floor.
    for p in &top {
        let in_band = p.x > 37.0 * MM + 1e-9
            && p.x < 83.0 * MM - 1e-9
            && p.y > 21.0 * MM + 1e-9
            && p.y < 22.0 * MM;
        assert!(!in_band, "a top corner inside the floor's band: {p:?}");
    }
}

#[test]
fn reference_mitered_offsets_match_the_blends_the_catalogue_builds() {
    let d = MM;
    for round in [None, Some(4)] {
        // A notch off a square-ended slot: straight edges only, the
        // catalogue's miters, exact.
        let square = slot_plate(10.0, false);
        for which in [&[1][..], &[0, 1]] {
            let (after, got, want) = blend_top(&square, 30.0 * MM, which, d, round);
            assert!(
                (got - want).abs() < 1e-15,
                "square notch {round:?} {which:?}: {got:e} against {want:e}"
            );
            assert_notch_floor_mitered(&after);
        }
        // The tangent slot with faceted round ends.
        let tangent = slot_plate(0.0, true);
        for which in [&[1][..], &[0, 1]] {
            let (_, got, want) = blend_top(&tangent, 30.0 * MM, which, d, round);
            assert!(
                (got - want).abs() < SLOT_TOLERANCE,
                "tangent slot {round:?} {which:?}: {:.4} against {:.4} mm³",
                got / MM.powi(3),
                want / MM.powi(3)
            );
        }
        // A rounded rectangle: faceted quarter arcs, tangent.
        let rr = rounded_rect_prism(3.0, 2.0, 0.5, 1.0, 8);
        let (_, got, want) = blend_top(&rr, 1.0, &[0], 0.1, round);
        assert!(
            ((got - want) / want).abs() < 0.0025,
            "rounded rectangle {round:?}: {got:e} against {want:e}"
        );
    }
}

#[test]
fn a_chamfer_on_a_notched_slots_rim_miters_its_square_corners() {
    let (after, got, want) = blend_top(&slot_plate(10.0, true), 30.0 * MM, &[1], MM, None);
    assert_notch_floor_mitered(&after);
    assert!(
        (got - want).abs() < SLOT_TOLERANCE,
        "removed {:.4} mm³, mitered {:.4} mm³",
        got / MM.powi(3),
        want / MM.powi(3)
    );
}

#[test]
fn a_chamfer_on_both_top_loops_of_a_notched_slot_plate_miters_its_square_corners() {
    let (after, got, want) = blend_top(&slot_plate(10.0, true), 30.0 * MM, &[0, 1], MM, None);
    assert_notch_floor_mitered(&after);
    assert!(
        (got - want).abs() < SLOT_TOLERANCE,
        "removed {:.4} mm³, mitered {:.4} mm³",
        got / MM.powi(3),
        want / MM.powi(3)
    );
}

#[test]
fn a_round_on_a_notched_slots_rim_miters_its_square_corners() {
    let (after, got, want) = blend_top(&slot_plate(10.0, true), 30.0 * MM, &[1], MM, Some(4));
    assert_notch_floor_mitered(&after);
    assert!(
        (got - want).abs() < SLOT_TOLERANCE,
        "removed {:.4} mm³, mitered {:.4} mm³",
        got / MM.powi(3),
        want / MM.powi(3)
    );
}

#[test]
fn a_round_on_both_top_loops_of_a_notched_slot_plate_miters_its_square_corners() {
    let (after, got, want) = blend_top(&slot_plate(10.0, true), 30.0 * MM, &[0, 1], MM, Some(4));
    assert_notch_floor_mitered(&after);
    assert!(
        (got - want).abs() < SLOT_TOLERANCE,
        "removed {:.4} mm³, mitered {:.4} mm³",
        got / MM.powi(3),
        want / MM.powi(3)
    );
}

/// The top face of the D post (radius 1 m, 16 facets on the half circle)
/// with its outline drawn in by `w`, counterclockwise: the arc's corners
/// set in radially by `w`, as its facets' rims move, and at each end the
/// exact miter, where the end facet's moved line crosses the diameter's
/// offset x = w.
fn d_post_offset(w: f64) -> Vec<(f64, f64)> {
    let at = |i: u32| {
        let a = -PI / 2.0 + PI * f64::from(i) / 16.0;
        (
            (1.0 - w) * kernel::trig::cos(a),
            (1.0 - w) * kernel::trig::sin(a),
        )
    };
    let miter = |end: u32, next: u32| {
        let (a, b) = (at(end), at(next));
        let t = (w - a.0) / (b.0 - a.0);
        assert!(t < 1.0, "the end facet is used up at {w}");
        (w, a.1 + t * (b.1 - a.1))
    };
    std::iter::once(miter(0, 1))
        .chain((1..16).map(at))
        .chain(std::iter::once(miter(16, 15)))
        .collect()
}

fn area(ring: &[(f64, f64)]) -> f64 {
    (0..ring.len())
        .map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            (a.0 * b.1 - b.0 * a.1) / 2.0
        })
        .sum()
}

/// A D-shaped post (radius 1 m, 16 facets on the half circle, 1 m tall),
/// its top loop blended 0.1 m: the diameter x = 0 meets the arc square at
/// (0, ±1). At each depth of the profile the blend's corners are those of
/// [`d_post_offset`] at that depth's width, mitered at the two ends of the
/// diameter, and the volume taken off is the integral of the area between
/// the post's outline and the offsets. The reference is on the same facets
/// as the solid, so only rounding separates them.
fn d_post_top(round: Option<u32>) {
    let post = d_post(1.0, 1.0, 32);
    let loops = top_loops(&post, 1.0);
    let (after, _) = post
        .blend_edges(&spec(loops[0].0.clone(), 0.1, round))
        .expect("the blend builds");
    assert_valid_solid(&after);
    assert!(
        kernel::patch::self_intersection_for_test(&after).is_none(),
        "no self-intersection"
    );
    let top = top_points(&after, 1.0);
    for p in &top {
        assert!(
            p.x > 0.1 - 1e-9,
            "a top corner inside the diameter's band: {p:?}"
        );
    }
    let on_rail = top.iter().filter(|p| (p.x - 0.1).abs() <= 1e-9).count();
    assert!(on_rail >= 2, "the top's corners on x = 0.1: {on_rail}");
    let band = band(0.1, round);
    let corners: Vec<Point3> = after
        .faces()
        .values()
        .flat_map(|f| after.loop_positions(f.outer_loop).collect::<Vec<_>>())
        .collect();
    for &(s, w) in &band {
        for (x, y) in d_post_offset(w) {
            let want = p3(x, y, 1.0 - s);
            assert!(
                corners.iter().any(|p| p.approx_eq(want, 1e-9)),
                "no corner at {want:?}"
            );
        }
    }
    // The area is quadratic in the width and the width linear in the depth
    // on each facet of the profile: Simpson's rule is exact.
    let full = area(&d_post_offset(0.0));
    let cut = |w: f64| full - area(&d_post_offset(w));
    let want: f64 = band
        .windows(2)
        .map(|p| {
            let ((s0, w0), (s1, w1)) = (p[0], p[1]);
            (s1 - s0) / 6.0 * (cut(w0) + 4.0 * cut((w0 + w1) / 2.0) + cut(w1))
        })
        .sum();
    let got = post.volume().unwrap() - after.volume().unwrap();
    assert!(
        ((got - want) / want).abs() < 1e-9,
        "removed {got:e}, mitered {want:e}"
    );
}

#[test]
fn a_chamfer_on_a_d_posts_top_miters_where_the_arc_meets_the_diameter() {
    d_post_top(None);
}

#[test]
fn a_round_on_a_d_posts_top_miters_where_the_arc_meets_the_diameter() {
    d_post_top(Some(4));
}
