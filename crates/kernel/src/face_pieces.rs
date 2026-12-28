//! The pieces a face's holes cut it into.
//!
//! A hole that meets its face's outline in two places, or that closes a
//! ring with other holes, leaves the face in separate pieces, which one
//! outer loop cannot bound. [`cut_rings`] traces each piece's own loops from
//! the rings: the edges two rings run opposite ways bound nothing and go,
//! and what is left is walked keeping the face on the left, taking the
//! narrowest wedge at every point, so pieces that only touch come apart.

use crate::triangulate::Pt5;
use crate::trig;
use std::collections::{BTreeMap, BTreeSet};

/// One piece of a face: its outer loop and its holes, as point indices,
/// wound as the rings they came from (outer counterclockwise, holes
/// clockwise). Every loop is simple.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Piece {
    pub outer: Vec<usize>,
    pub holes: Vec<Vec<usize>>,
}

/// The pieces of the region `rings` bound (index lists into `pts`; the
/// outer ring counterclockwise, holes clockwise), in the order of the
/// lowest edge start each has. `None` when the rings do not bound one: an
/// edge run twice the same way, a loop that crosses itself at a point, or a
/// hole in no piece. Each test of a hole against a piece costs its corners
/// out of `budget`; `None` when that runs out.
pub(crate) fn cut_rings(
    pts: &[[f64; 2]],
    rings: &[Vec<usize>],
    budget: &mut usize,
) -> Option<Vec<Piece>> {
    let mut edges: BTreeSet<(usize, usize)> = BTreeSet::new();
    for ring in rings {
        for (k, &a) in ring.iter().enumerate() {
            let b = ring[(k + 1) % ring.len()];
            if a != b && !edges.remove(&(b, a)) && !edges.insert((a, b)) {
                return None;
            }
        }
    }

    // The edges out of each point, counterclockwise.
    let mut out: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &(a, b) in &edges {
        out.entry(a).or_default().push(b);
    }
    for (&a, ends) in &mut out {
        ends.sort_by(|&x, &y| turn(pts[a], pts[x], pts[y]));
    }

    let mut loops: Vec<Vec<usize>> = Vec::new();
    let mut left = edges;
    while let Some(&first) = left.first() {
        let mut walk: Vec<usize> = Vec::new();
        let mut at: BTreeMap<usize, usize> = BTreeMap::new();
        let mut edge = first;
        loop {
            left.remove(&edge);
            let (from, here) = edge;
            // A point met again closes a simple loop of its own.
            if let Some(&k) = at.get(&from) {
                for v in &walk[k..] {
                    at.remove(v);
                }
                loops.push(walk.split_off(k));
            }
            at.insert(from, walk.len());
            walk.push(from);
            // The first edge out, clockwise from the way back.
            let ends = out.get(&here)?;
            let before = ends.partition_point(|&e| {
                turn(pts[here], pts[e], pts[from]) == std::cmp::Ordering::Less
            });
            let next = ends[(before + ends.len() - 1) % ends.len()];
            edge = (here, next);
            if edge == first {
                break;
            }
            if !left.contains(&edge) {
                return None;
            }
        }
        // The walk ends where it began, which is still its first point.
        loops.push(walk);
    }

    let mut pieces: Vec<Piece> = Vec::new();
    let mut holes: Vec<Vec<usize>> = Vec::new();
    let mut sizes: Vec<f64> = Vec::new();
    for ring in loops {
        let area = area(pts, &ring);
        if area > 0.0 {
            sizes.push(area);
            pieces.push(Piece {
                outer: ring,
                holes: Vec::new(),
            });
        } else if area < 0.0 {
            holes.push(ring);
        }
    }
    for hole in holes {
        // The middle of its longest edge: on no loop of the piece round it,
        // which the hole meets at single points at most.
        let (a, b) = (0..hole.len())
            .map(|k| (pts[hole[k]], pts[hole[(k + 1) % hole.len()]]))
            .max_by(|&(a, b), &(c, d)| distance(a, b).total_cmp(&distance(c, d)))?;
        let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let mut round: Option<usize> = None;
        for (i, piece) in pieces.iter().enumerate() {
            *budget = budget.checked_sub(piece.outer.len())?;
            if round.is_none_or(|r| sizes[i] < sizes[r]) && holds(pts, &piece.outer, mid) {
                round = Some(i);
            }
        }
        pieces[round?].holes.push(hole);
    }
    (!pieces.is_empty()).then_some(pieces)
}

/// The order of the directions from `o` to `a` and to `b`, counterclockwise
/// from the +x axis, by exact signs.
fn turn(o: [f64; 2], a: [f64; 2], b: [f64; 2]) -> std::cmp::Ordering {
    let d = |p: [f64; 2]| [p[0] - o[0], p[1] - o[1]];
    let half = |p: [f64; 2]| u8::from(p[1] < 0.0 || (p[1] == 0.0 && p[0] < 0.0));
    let (a, b) = (d(a), d(b));
    half(a)
        .cmp(&half(b))
        .then_with(|| 0.0_f64.total_cmp(&(a[0] * b[1] - a[1] * b[0] + 0.0)))
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    trig::hypot(b[0] - a[0], b[1] - a[1])
}

/// Signed area, summed from the ring's first point so that a ring far from
/// the origin loses nothing.
fn area(pts: &[[f64; 2]], ring: &[usize]) -> f64 {
    let o = pts[ring[0]];
    let d = |i: usize| [pts[ring[i]][0] - o[0], pts[ring[i]][1] - o[1]];
    (1..ring.len().max(1) - 1)
        .map(|k| (d(k), d(k + 1)))
        .map(|(a, b)| (a[0] * b[1] - a[1] * b[0]) / 2.0)
        .sum()
}

/// Whether `ring` winds round `p` (even-odd).
fn holds(pts: &[[f64; 2]], ring: &[usize], p: [f64; 2]) -> bool {
    (0..ring.len()).fold(false, |odd, k| {
        let (a, b) = (pts[ring[k]], pts[ring[(k + 1) % ring.len()]]);
        let crosses = (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
        odd != crosses
    })
}

/// Work one face may take to be cut: pairs of points, and of points and
/// edges, looked at to find what touches. Past it the face is left alone.
const CUT_WORK: usize = 50_000_000;

/// A [`Piece`] by its corners: the outer loop, then the holes.
pub(crate) type NearPiece = (Vec<Pt5>, Vec<Vec<Pt5>>);

/// [`cut_rings`] of rings whose points are only near each other: points
/// within `near` count as one, and a point within `near` of an edge it is
/// not an end of splits that edge. `rings` lists the corners of the outer
/// ring, then of each hole. No point moves: every corner returned is one of
/// those given.
pub(crate) fn cut_near_rings(rings: &[Vec<Pt5>], near: f64) -> Option<Vec<NearPiece>> {
    let all: Vec<Pt5> = rings.iter().flatten().copied().collect();
    let pts: Vec<[f64; 2]> = all.iter().map(|p| [p[3], p[4]]).collect();
    if pts.iter().flatten().any(|c| !c.is_finite()) {
        return None;
    }
    let mut work = CUT_WORK;
    let mut by_u: Vec<usize> = (0..pts.len()).collect();
    by_u.sort_by(|&a, &b| pts[a][0].total_cmp(&pts[b][0]).then(a.cmp(&b)));

    // One index for every run of points near each other: the lowest.
    let mut same: Vec<usize> = (0..pts.len()).collect();
    fn root(same: &mut [usize], mut i: usize) -> usize {
        while same[i] != i {
            same[i] = same[same[i]];
            i = same[i];
        }
        i
    }
    for (k, &a) in by_u.iter().enumerate() {
        for &b in &by_u[k + 1..] {
            if pts[b][0] - pts[a][0] > near {
                break;
            }
            work = work.checked_sub(1)?;
            if distance(pts[a], pts[b]) <= near {
                let (a, b) = (root(&mut same, a), root(&mut same, b));
                same[a.max(b)] = a.min(b);
            }
        }
    }
    let node: Vec<usize> = (0..pts.len()).map(|i| root(&mut same, i)).collect();
    by_u.retain(|&i| node[i] == i);

    let mut start = 0;
    let mut split: Vec<Vec<usize>> = Vec::with_capacity(rings.len());
    for ring in rings {
        let n = ring.len();
        let mut corners: Vec<usize> = Vec::with_capacity(n);
        for k in 0..n {
            let (i, j) = (node[start + k], node[start + (k + 1) % n]);
            if i == j {
                continue;
            }
            corners.push(i);
            let (a, b) = (pts[i], pts[j]);
            let (lo, hi) = (a[0].min(b[0]) - near, a[0].max(b[0]) + near);
            let from = by_u.partition_point(|&p| pts[p][0] < lo);
            let d = [b[0] - a[0], b[1] - a[1]];
            let len2 = d[0] * d[0] + d[1] * d[1];
            let mut on: Vec<(f64, usize)> = Vec::new();
            for &p in by_u[from..].iter().take_while(|&&p| pts[p][0] <= hi) {
                work = work.checked_sub(1)?;
                if p == i || p == j {
                    continue;
                }
                let e = [pts[p][0] - a[0], pts[p][1] - a[1]];
                let t = (e[0] * d[0] + e[1] * d[1]) / len2;
                let foot = [a[0] + d[0] * t, a[1] + d[1] * t];
                if t > 0.0 && t < 1.0 && distance(foot, pts[p]) <= near {
                    on.push((t, p));
                }
            }
            on.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
            corners.extend(on.into_iter().map(|(_, p)| p));
        }
        start += n;
        split.push(corners);
    }

    let of = |ring: Vec<usize>| -> Vec<Pt5> { ring.into_iter().map(|i| all[i]).collect() };
    Some(
        cut_rings(&pts, &split, &mut work)?
            .into_iter()
            .map(|p| (of(p.outer), p.holes.into_iter().map(of).collect()))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRID: usize = 6;

    fn grid() -> Vec<[f64; 2]> {
        (0..GRID * GRID)
            .map(|i| [(i % GRID) as f64, (i / GRID) as f64])
            .collect()
    }

    /// Point indices of grid corners given as (column, row).
    fn ring(at: &[(usize, usize)]) -> Vec<usize> {
        at.iter().map(|&(x, y)| y * GRID + x).collect()
    }

    fn cut(rings: &[Vec<usize>]) -> Option<Vec<Piece>> {
        cut_rings(&grid(), rings, &mut 1_000)
    }

    /// Each piece's area and hole count.
    fn shape(pieces: &[Piece]) -> Vec<(f64, usize)> {
        let g = grid();
        let mut all: Vec<(f64, usize)> = pieces
            .iter()
            .map(|p| {
                let holes: f64 = p.holes.iter().map(|h| area(&g, h)).sum();
                (area(&g, &p.outer) + holes, p.holes.len())
            })
            .collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all
    }

    const OUTER: [(usize, usize); 6] = [(0, 0), (2, 0), (4, 0), (4, 4), (2, 4), (0, 4)];

    #[test]
    fn a_ring_round_a_hole_is_one_piece() {
        let hole = ring(&[(1, 1), (1, 3), (3, 3), (3, 1)]);
        let pieces = cut(&[ring(&OUTER), hole]).expect("bounds a region");
        assert_eq!(shape(&pieces), [(12.0, 1)]);
    }

    #[test]
    fn a_hole_touching_the_outline_at_one_point_stays_a_hole() {
        let hole = ring(&[(2, 0), (1, 1), (3, 1)]);
        let pieces = cut(&[ring(&OUTER), hole]).expect("bounds a region");
        assert_eq!(shape(&pieces), [(15.0, 1)]);
    }

    #[test]
    fn a_hole_touching_the_outline_at_two_points_cuts_it_in_two() {
        let hole = ring(&[(2, 0), (1, 2), (2, 4), (3, 2)]);
        let pieces = cut(&[ring(&OUTER), hole]).expect("bounds a region");
        assert_eq!(shape(&pieces), [(6.0, 0), (6.0, 0)]);
    }

    #[test]
    fn a_hole_goes_to_the_piece_round_it() {
        // A slot along the right side's half, and a hole in the left half.
        let slot = ring(&[(4, 0), (2, 0), (2, 4), (4, 4)]);
        let hole = ring(&[(1, 1), (0, 2), (1, 3), (1, 2)]);
        // The hole touches the left side only where the outline has no
        // corner, so it stays a hole.
        let pieces = cut(&[ring(&OUTER), slot, hole]).expect("bounds a region");
        assert_eq!(shape(&pieces), [(7.0, 1)]);
    }

    #[test]
    fn two_holes_closing_a_ring_leave_an_island() {
        let outer = ring(&[(0, 0), (5, 0), (5, 5), (0, 5)]);
        let below = ring(&[(1, 1), (1, 2), (4, 2), (4, 1)]);
        let above = ring(&[(1, 2), (1, 4), (4, 4), (4, 2), (3, 3), (2, 3)]);
        let pieces = cut(&[outer, below, above]).expect("bounds a region");
        assert_eq!(shape(&pieces), [(2.0, 0), (16.0, 1)]);
    }

    #[test]
    fn two_holes_sharing_an_edge_are_one_hole() {
        let left = ring(&[(2, 1), (1, 1), (1, 3), (2, 3)]);
        let right = ring(&[(2, 1), (2, 3), (3, 3), (3, 1)]);
        let pieces = cut(&[ring(&OUTER), left, right]).expect("bounds a region");
        assert_eq!(shape(&pieces), [(12.0, 1)]);
    }

    #[test]
    fn an_edge_run_twice_the_same_way_bounds_nothing() {
        let hole = ring(&[(0, 0), (2, 0), (1, 1)]);
        assert_eq!(cut(&[ring(&OUTER), hole]), None);
    }

    #[test]
    fn the_budget_stops_the_search() {
        let hole = ring(&[(1, 1), (1, 3), (3, 3), (3, 1)]);
        assert_eq!(cut_rings(&grid(), &[ring(&OUTER), hole], &mut 3), None);
    }
}
