//! Strips two faces share beside the line where they cross at a tiny angle
//! ([`Strips`]).
//!
//! Two faces that cross at a microradian stay within a nanometer of each
//! other for a millimeter beside their crossing. Where the overlap of the
//! two ends inside that millimeter, the strip between the crossing and the
//! end is one plane to the arrangement, and both operands have to cut it out
//! and call it so. Each operand measuring the strip against its own plane
//! gives two answers when its far edge is a nanometer off, give or take
//! rounding, or when only one operand has an edge ending there. So the
//! strip is measured here once, for the pair, before either operand is
//! arranged, and both read the answer.

use std::collections::BTreeMap;

use super::{
    FacePoly, SHALLOW_SEAM_SINE, Segment, boxes_overlap, edge_crossing, line_region_intervals,
    loop_edges, padded_box, seg_eq,
};
use crate::math::Point3;
use crate::tol;

/// The rounding allowed (meters) in "the strip's far edge is within
/// [`tol::PLANE_DIST`]", so an edge a nanometer off by construction has one
/// answer.
const STRIP_ROUND: f64 = 1e-12;

/// The strips of one boolean, by operand and face index.
#[derive(Debug, Default)]
pub(super) struct Strips {
    /// The edges of the other operand to imprint on a face.
    imprints: [BTreeMap<usize, Vec<Segment>>; 2],
    /// Of those, the whole edges the in-plane test would have to round.
    taken: [BTreeMap<usize, Vec<Segment>>; 2],
    /// Strip corners a nanometer off one plane, put half way between the
    /// two, so every copy of one is within tolerance of it.
    corners: Vec<Point3>,
}

/// A piece of an edge of one face of a pair over the other face.
struct Piece {
    /// The side whose face it is imprinted on.
    onto: usize,
    ends: [(Point3, f64); 2],
    /// The edge, when it lies on one side of the plane and near it whole.
    whole: Option<Segment>,
}

impl Strips {
    pub(super) fn of(polys: &[Vec<FacePoly>; 2]) -> Strips {
        let mut out = Strips::default();
        let near = |s: usize| {
            polys[s]
                .iter()
                .enumerate()
                .filter(|(_, f)| !f.far && !f.pass_through)
                .map(|(i, f)| (i, f, padded_box(f)))
                .collect::<Vec<_>>()
        };
        let (near_a, near_b) = (near(0), near(1));
        for &(i, f, fbox) in &near_a {
            for &(j, g, gbox) in &near_b {
                let sine = f.plane.normal().cross(g.plane.normal()).length();
                if boxes_overlap(fbox, gbox)
                    && sine > tol::NORMAL_DIRECTION
                    && sine < SHALLOW_SEAM_SINE
                {
                    out.add([i, j], [f, g]);
                }
            }
        }
        out
    }

    fn add(&mut self, index: [usize; 2], pair: [&FacePoly; 2]) {
        const LIMIT: f64 = tol::PLANE_DIST + STRIP_ROUND;
        let mut pieces = Vec::new();
        for onto in [0, 1] {
            pieces_over(onto, pair, &mut pieces);
        }
        for side in [1.0, -1.0] {
            let here = |p: &&Piece| (p.ends[0].1 + p.ends[1].1) * side > 0.0;
            let widest = pieces
                .iter()
                .filter(here)
                .flat_map(|p| p.ends)
                .map(|(_, h)| h.abs())
                .fold(0.0, f64::max);
            let strip = widest > tol::NORMALIZE_MIN_LENGTH && widest <= LIMIT;
            for p in pieces.iter().filter(here) {
                let widest = p.ends[0].1.abs().max(p.ends[1].1.abs());
                let rounds = widest <= LIMIT && widest > tol::PLANE_DIST - STRIP_ROUND;
                // An edge plainly in the plane is imprinted whole by the
                // arrangement itself.
                let taken = p.whole.filter(|_| rounds);
                if !(taken.is_some() || strip && p.whole.is_none()) {
                    continue;
                }
                let normal = pair[p.onto].plane.normal();
                let plane = &pair[p.onto].plane;
                let ends = p.ends.map(|(at, h)| {
                    if h.abs() <= tol::PLANE_DIST - STRIP_ROUND {
                        return at;
                    }
                    let half = at - normal * (0.5 * plane.signed_distance(at));
                    self.corner(half).unwrap_or_else(|| {
                        self.corners.push(half);
                        half
                    })
                });
                let (s, i) = (p.onto, index[p.onto]);
                self.imprints[s]
                    .entry(i)
                    .or_default()
                    .push((ends[0], ends[1]));
                if let Some(edge) = taken {
                    self.taken[s].entry(i).or_default().push(edge);
                }
            }
        }
    }

    /// The edges to imprint on face `index` of operand `side`.
    pub(super) fn imprints(&self, side: usize, index: usize) -> &[Segment] {
        self.imprints[side].get(&index).map_or(&[], Vec::as_slice)
    }

    /// Whether the edge `(p, q)` is imprinted on that face from here.
    pub(super) fn takes(&self, side: usize, index: usize, (p, q): Segment) -> bool {
        self.taken[side]
            .get(&index)
            .is_some_and(|list| list.iter().any(|&(a, b)| seg_eq(a, b, p, q)))
    }

    fn corner(&self, p: Point3) -> Option<Point3> {
        self.corners
            .iter()
            .copied()
            .find(|c| c.approx_eq(p, tol::POINT_MERGE))
    }

    /// `p`, or the strip corner it is a copy of.
    pub(super) fn at(&self, p: Point3) -> Point3 {
        self.corner(p).unwrap_or(p)
    }

    /// Puts the corners of a cut face on the strip corners they are copies
    /// of. `false` when nothing is left of it.
    pub(super) fn settle(&self, outer: &mut Vec<Point3>, holes: &mut Vec<Vec<Point3>>) -> bool {
        if self.corners.is_empty() {
            return true;
        }
        let ring = |ring: &mut Vec<Point3>| {
            for p in ring.iter_mut() {
                *p = self.at(*p);
            }
            ring.dedup();
            if ring.len() > 1 && ring.first() == ring.last() {
                ring.pop();
            }
            ring.len() >= 3
        };
        holes.retain_mut(ring);
        ring(outer)
    }
}

/// The pieces of the other face's edges over face `onto` of the pair, cut
/// where they cross its plane, each end with the height of the second face
/// above the first there.
fn pieces_over(onto: usize, pair: [&FacePoly; 2], out: &mut Vec<Piece>) {
    let (f, g) = (pair[onto], pair[1 - onto]);
    let up = if onto == 0 {
        1.0
    } else {
        -pair[0].plane.normal().dot(pair[1].plane.normal()).signum()
    };
    let height = |p: Point3| up * f.plane.signed_distance(p);
    for (p, q) in loop_edges(&g.outer).chain(g.holes.iter().flat_map(|h| loop_edges(h))) {
        let len = (q - p).length();
        let Ok(dir) = (q - p).normalized() else {
            continue;
        };
        let (hp, hq) = (height(p), height(q));
        let crossing = (hp * hq < 0.0)
            .then(|| edge_crossing(p, q, &f.plane))
            .flatten();
        let halves = match crossing {
            Some(c) => vec![((p, hp), (c, 0.0)), ((c, 0.0), (q, hq))],
            None => vec![((p, hp), (q, hq))],
        };
        let limit = tol::PLANE_DIST + STRIP_ROUND;
        let whole = (hp.abs() <= limit && hq.abs() <= limit).then_some((p, q));
        let over = line_region_intervals(p, dir, f);
        for (from, to) in halves {
            let (t0, t1) = ((from.0 - p).dot(dir), (to.0 - p).dot(dir).min(len));
            for ((lo, _), (hi, _)) in &over {
                if hi.min(t1) - lo.max(t0) <= tol::POINT_MERGE {
                    continue;
                }
                let end = |t: f64, own: (Point3, f64), inside: bool| {
                    if inside {
                        own
                    } else {
                        let at = p + dir * t;
                        (at, height(at))
                    }
                };
                out.push(Piece {
                    onto,
                    ends: [end(*lo, from, *lo <= t0), end(*hi, to, *hi >= t1)],
                    whole,
                });
            }
        }
    }
}
