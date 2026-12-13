//! A round or chamfer along a loop with sharp corners where a faceted arc
//! meets a straight edge: whatever builds is mitered at every corner that
//! can miter, and the size limit the kernel names agrees with what builds.
//!
//! The expected corners are computed here from the outline's own numbers,
//! independently of the blend code. At each depth of the profile the
//! outline is drawn in by the profile's width there: straight sides move
//! square to themselves, the arc's corners move radially (as its facets'
//! rims do), and each sharp corner is where the moved straight side crosses
//! the moved facets, however many end facets that uses up.

use crate::common;

use std::f64::consts::PI;

use common::curves::*;
use kernel::trig;
use kernel::{BlendError, BlendProfile, BlendSpec, CornerStyle, EdgeId, Object, Point3, Sketch};

type P2 = (f64, f64);

/// Height of both fixtures.
const H: f64 = 1.0;

/// A 6 x 3 m plate (x -1..5, y 0..3) with a half-round bite of radius 1 m
/// (12 facets) about (2, 0) in its y = 0 side. The bite meets that side
/// square at (1, 0) and (3, 0).
fn bite_plate() -> Object {
    let mut s = Sketch::on_plane(ground());
    let at = |i: u32| {
        let a = PI - PI * f64::from(i) / 12.0;
        p3(2.0 + trig::cos(a), trig::sin(a), 0.0)
    };
    add_arc(&mut s, p3(2.0, 0.0, 0.0), 1.0, PI, -PI, 12);
    let r = [
        at(12),
        p3(5.0, 0.0, 0.0),
        p3(5.0, 3.0, 0.0),
        p3(-1.0, 3.0, 0.0),
        p3(-1.0, 0.0, 0.0),
        at(0),
    ];
    for w in r.windows(2) {
        s.add_segment(w[0], w[1]).unwrap();
    }
    extrude_only_region(&s, H)
}

/// [`bite_plate`]'s top outline drawn in by `w`.
fn bite_offset(w: f64) -> Vec<P2> {
    let arc: Vec<P2> = (0..=12)
        .map(|i| {
            let a = PI - PI * f64::from(i) / 12.0;
            (
                2.0 + (1.0 + w) * kernel::trig::cos(a),
                (1.0 + w) * kernel::trig::sin(a),
            )
        })
        .collect();
    let mut ring = vec![(-1.0 + w, w)];
    ring.extend(clip_arc(&arc, w));
    ring.extend([(5.0 - w, w), (5.0 - w, 3.0 - w), (-1.0 + w, 3.0 - w)]);
    ring
}

/// A post whose outline is a 240 degree arc of radius 1 m (16 facets)
/// closed by its chord y = -1/2.
fn segment_post() -> Object {
    let mut s = Sketch::on_plane(ground());
    let a0 = -PI / 6.0;
    let sweep = 4.0 * PI / 3.0;
    add_arc(&mut s, p3(0.0, 0.0, 0.0), 1.0, a0, sweep, 16);
    let at = |a: f64| p3(trig::cos(a), trig::sin(a), 0.0);
    s.add_segment(at(a0 + sweep), at(a0)).unwrap();
    extrude_only_region(&s, H)
}

/// [`segment_post`]'s top outline drawn in by `w`.
fn segment_offset(w: f64) -> Vec<P2> {
    let arc: Vec<P2> = (0..=16)
        .map(|i| {
            let a = -PI / 6.0 + 4.0 * PI / 3.0 * f64::from(i) / 16.0;
            (
                (1.0 - w) * kernel::trig::cos(a),
                (1.0 - w) * kernel::trig::sin(a),
            )
        })
        .collect();
    clip_arc(&arc, -0.5 + w)
}

/// [`d_post`]`(1, 1, 32)`'s top outline drawn in by `w`: the half circle
/// (16 facets) right of the diameter x = 0.
fn d_offset(w: f64) -> Vec<P2> {
    // Turned a quarter turn so the diameter is a line of constant y.
    let arc: Vec<P2> = (0..=16)
        .map(|i| {
            let a = PI * f64::from(i) / 16.0;
            (
                (1.0 - w) * kernel::trig::cos(a),
                (1.0 - w) * kernel::trig::sin(a),
            )
        })
        .collect();
    clip_arc(&arc, w)
        .into_iter()
        .map(|(x, y)| (y, -x))
        .collect()
}

/// The part of the polyline `arc` above the line y = `line`, which it
/// starts and ends on or below: the two crossings and the corners between.
fn clip_arc(arc: &[P2], line: f64) -> Vec<P2> {
    let above = |p: &P2| p.1 > line + 1e-12;
    let first = arc
        .iter()
        .position(above)
        .expect("part of the arc is above");
    let last = arc.iter().rposition(above).unwrap();
    let cross = |a: P2, b: P2| {
        let t = (line - a.1) / (b.1 - a.1);
        (a.0 + t * (b.0 - a.0), line)
    };
    std::iter::once(cross(arc[first - 1], arc[first]))
        .chain(arc[first..=last].iter().copied())
        .chain(std::iter::once(cross(arc[last], arc[last + 1])))
        .collect()
}

#[derive(Clone, Copy)]
struct Fixture {
    name: &'static str,
    solid: fn() -> Object,
    offset: fn(f64) -> Vec<P2>,
}

const BITE: Fixture = Fixture {
    name: "bite plate",
    solid: bite_plate,
    offset: bite_offset,
};

const SEGMENT: Fixture = Fixture {
    name: "240 degree segment",
    solid: segment_post,
    offset: segment_offset,
};

fn top_edges(o: &Object) -> Vec<EdgeId> {
    let tops: Vec<_> = o
        .faces()
        .values()
        .filter(|f| {
            f.plane.normal().z > 1.0 - 1e-9
                && o.loop_positions(f.outer_loop)
                    .all(|p| (p.z - H).abs() < 1e-9)
        })
        .collect();
    assert_eq!(tops.len(), 1, "one top face");
    o.loop_half_edges(tops[0].outer_loop)
        .map(|h| o.half_edges()[h].edge)
        .collect()
}

fn spec(o: &Object, d: f64, round: Option<u32>) -> BlendSpec {
    BlendSpec {
        pick: None,
        edges: top_edges(o),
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

/// The profile as `(depth below the top, width)` at its facets' corners.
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

fn width_at(band: &[(f64, f64)], s: f64) -> f64 {
    band.windows(2)
        .find(|p| s <= p[1].0 + 1e-12)
        .map_or(0.0, |p| {
            let ((s0, w0), (s1, w1)) = (p[0], p[1]);
            w0 + (w1 - w0) * ((s - s0) / (s1 - s0)).clamp(0.0, 1.0)
        })
}

fn distance_to_ring(ring: &[P2], p: P2) -> f64 {
    (0..ring.len())
        .map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            let (ux, uy) = (b.0 - a.0, b.1 - a.1);
            let t = (((p.0 - a.0) * ux + (p.1 - a.1) * uy) / (ux * ux + uy * uy)).clamp(0.0, 1.0);
            kernel::trig::hypot(p.0 - a.0 - t * ux, p.1 - a.1 - t * uy)
        })
        .fold(f64::INFINITY, f64::min)
}

/// What is wrong with `after` as the mitered blend of size `d` along the
/// whole top outline of `fixture`; `None` when nothing is.
fn miter_defect(fixture: Fixture, after: &Object, d: f64, round: Option<u32>) -> Option<String> {
    assert_valid_solid(after);
    if kernel::patch::self_intersection_for_test(after).is_some() {
        return Some("the solid intersects itself".into());
    }
    let band = band(d, round);
    let loops: Vec<Vec<Point3>> = after
        .faces()
        .values()
        .flat_map(|f| {
            std::iter::once(f.outer_loop)
                .chain(f.inner_loops.iter().copied())
                .map(|l| after.loop_positions(l).collect())
                .collect::<Vec<_>>()
        })
        .collect();
    let mut missing = Vec::new();
    for &(s, w) in &band {
        for (x, y) in (fixture.offset)(w) {
            let want = p3(x, y, H - s);
            if !loops.iter().flatten().any(|p| p.approx_eq(want, 1e-9)) {
                missing.push((x, y, H - s));
            }
        }
    }
    // No edge of the blend runs deeper than the profile: its middle is no
    // farther in from the outline than the width at its depth.
    let outline = (fixture.offset)(0.0);
    let mut deepest: Option<(f64, Point3)> = None;
    for l in &loops {
        for i in 0..l.len() {
            let (a, b) = (l[i], l[(i + 1) % l.len()]);
            if a.z < H - d - 1e-9 || b.z < H - d - 1e-9 {
                continue;
            }
            let m = a + (b - a) * 0.5;
            let over = distance_to_ring(&outline, (m.x, m.y)) - width_at(&band, H - m.z);
            if over > 1e-9 && deepest.is_none_or(|(o, _)| over > o) {
                deepest = Some((over, m));
            }
        }
    }
    if missing.is_empty() && deepest.is_none() {
        return None;
    }
    Some(format!(
        "{} mitered corners missing (first {:?}); deepest cut past the profile {:?}",
        missing.len(),
        missing.first(),
        deepest.map(|(o, m)| (o / d, m))
    ))
}

/// At every size of `sizes` the round either builds mitered or is refused
/// as too large, naming a smaller size; the sizes up to `must_build` build.
fn rounds_miter_or_refuse(fixture: Fixture, sizes: &[f64], must_build: f64) {
    let o = (fixture.solid)();
    let mut wrong = Vec::new();
    for &d in sizes {
        match o.blend_edges(&spec(&o, d, Some(4))) {
            Ok((after, _)) => {
                if let Some(why) = miter_defect(fixture, &after, d, Some(4)) {
                    wrong.push(format!("{d}: {why}"));
                }
            }
            Err(BlendError::RadiusTooLarge { max, .. }) if d > must_build && max < d => {}
            Err(e) => wrong.push(format!("{d}: refused {e:?}")),
        }
    }
    assert!(wrong.is_empty(), "{}:\n{}", fixture.name, wrong.join("\n"));
}

#[test]
fn a_round_on_a_bitten_plates_top_miters_every_corner_or_is_refused() {
    rounds_miter_or_refuse(
        BITE,
        &[0.30, 0.34, 0.349, 0.35, 0.36, 0.38, 0.40, 0.42, 0.45, 0.47],
        0.349,
    );
}

#[test]
fn a_round_on_a_240_degree_posts_top_miters_every_corner_or_is_refused() {
    rounds_miter_or_refuse(
        SEGMENT,
        &[0.30, 0.32, 0.325, 0.33, 0.36, 0.40, 0.45, 0.48],
        0.32,
    );
}

/// How far a size may stand above a named maximum and still count as at it.
const NEAR: f64 = 0.005;

/// The largest round the kernel names builds, no size well above it builds,
/// and a refusal's maximum says the same.
fn the_named_maximum_agrees(fixture: Fixture, sizes: &[f64]) {
    let o = (fixture.solid)();
    let max = o
        .max_blend_size(&spec(&o, 0.6, Some(4)))
        .expect("a limit")
        .max;
    let mut wrong = Vec::new();
    match o.blend_edges(&spec(&o, max, Some(4))) {
        Ok((after, _)) => {
            if let Some(why) = miter_defect(fixture, &after, max, Some(4)) {
                wrong.push(format!("at the maximum {max}: {why}"));
            }
        }
        Err(e) => wrong.push(format!("the maximum {max} is refused: {e:?}")),
    }
    for &d in sizes {
        match o.blend_edges(&spec(&o, d, Some(4))) {
            Ok(_) => {
                if d > max + NEAR {
                    wrong.push(format!("{d} builds above the maximum {max}"));
                }
                match o.max_blend_size(&spec(&o, d, Some(4))) {
                    Ok(l) if l.max >= d - 1e-6 => {}
                    other => wrong.push(format!("{d} builds but its limit is {other:?}")),
                }
            }
            Err(BlendError::RadiusTooLarge { max: named, .. }) => {
                if (named - max).abs() > NEAR {
                    wrong.push(format!(
                        "{d} is refused naming {named}, the maximum is {max}"
                    ));
                }
            }
            Err(e) => wrong.push(format!("{d}: refused {e:?}")),
        }
    }
    assert!(wrong.is_empty(), "{}:\n{}", fixture.name, wrong.join("\n"));
}

#[test]
fn a_bitten_plates_largest_round_agrees_with_what_builds() {
    the_named_maximum_agrees(BITE, &[0.30, 0.35, 0.38, 0.40, 0.42, 0.45, 0.47, 0.50]);
}

#[test]
fn a_240_degree_posts_largest_round_agrees_with_what_builds() {
    the_named_maximum_agrees(SEGMENT, &[0.30, 0.33, 0.36, 0.40, 0.45, 0.48, 0.50]);
}

/// A D-shaped post's top blended 0.2 m, wider than the first facet beside
/// each end of the diameter reaches (about 0.163 m): the strip uses that
/// facet up and miters against the next one.
fn d_post_past_one_facet(round: Option<u32>) {
    let fixture = Fixture {
        name: "D post",
        solid: || d_post(1.0, H, 32),
        offset: d_offset,
    };
    let o = (fixture.solid)();
    let (after, _) = o
        .blend_edges(&spec(&o, 0.2, round))
        .expect("the blend builds");
    if let Some(why) = miter_defect(fixture, &after, 0.2, round) {
        panic!("{why}");
    }
}

#[test]
#[ignore = "open defect: a blend at a sharp arc-to-straight corner cannot use up the facet beside it"]
fn a_chamfer_wider_than_the_facet_beside_a_sharp_corner_miters_on_the_next() {
    d_post_past_one_facet(None);
}

#[test]
#[ignore = "open defect: a blend at a sharp arc-to-straight corner cannot use up the facet beside it"]
fn a_round_wider_than_the_facet_beside_a_sharp_corner_miters_on_the_next() {
    d_post_past_one_facet(Some(4));
}
