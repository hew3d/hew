//! Whether a triangle list is a valid triangulation of a face on z = 0,
//! judged against the face's own loops and nothing else: no reference
//! triangulation. Used where there is no reference to compare with.

use kernel::{tol, trig};

type P = [f64; 2];

fn cross(o: P, a: P, b: P) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

fn shoelace(ring: &[P]) -> f64 {
    // A fan from the first vertex, so the error does not grow with the
    // ring's distance from the origin.
    (1..ring.len().saturating_sub(1))
        .map(|k| 0.5 * cross(ring[0], ring[k], ring[k + 1]))
        .sum()
}

/// Even-odd test; `bbox` is the ring's, to skip the walk.
fn inside(ring: &[P], bbox: [f64; 4], p: P) -> bool {
    if p[0] < bbox[0] || p[0] > bbox[2] || p[1] < bbox[1] || p[1] > bbox[3] {
        return false;
    }
    let mut inside = false;
    let mut j = ring.len() - 1;
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[j]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < b[0] + (p[1] - b[1]) * (a[0] - b[0]) / (a[1] - b[1])
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn bounds(points: &[P]) -> [f64; 4] {
    points.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |b, p| {
            [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ]
        },
    )
}

/// True if the interiors of two CCW triangles overlap by more than
/// [`tol::POINT_MERGE`]: no side of either separates them.
fn overlap(s: &[P; 3], t: &[P; 3]) -> bool {
    let separates = |a: &[P; 3], b: &[P; 3]| {
        (0..3).any(|k| {
            let (o, e) = (a[k], a[(k + 1) % 3]);
            let slack = tol::POINT_MERGE * trig::hypot(e[0] - o[0], e[1] - o[1]);
            b.iter().all(|&p| cross(o, e, p) <= slack)
        })
    };
    !separates(s, t) && !separates(t, s)
}

/// Checks `triangles` against the face `outer` (CCW) with `holes` (CW):
///
/// 1. no triangle faces backwards (beyond a degenerate one's rounding);
/// 2. the signed areas sum to the region's area (1e-9 relative);
/// 3. every non-degenerate triangle has its centroid inside the outer ring
///    and outside every hole;
/// 4. no two non-degenerate triangles overlap (so an overlap cannot hide
///    behind a gap of the same area).
///
/// A triangle is degenerate when its apex is within [`tol::POINT_MERGE`] of
/// its longest side.
pub fn check(
    outer: &[[f64; 3]],
    holes: &[Vec<[f64; 3]>],
    triangles: &[[[f64; 2]; 3]],
) -> Result<(), String> {
    let flat = |r: &[[f64; 3]]| -> Vec<P> { r.iter().map(|p| [p[0], p[1]]).collect() };
    let outer = flat(outer);
    let holes: Vec<(Vec<P>, [f64; 4])> = holes
        .iter()
        .map(|h| {
            let h = flat(h);
            let b = bounds(&h);
            (h, b)
        })
        .collect();
    let outer_bounds = bounds(&outer);
    let want = shoelace(&outer) + holes.iter().map(|(h, _)| shoelace(h)).sum::<f64>();

    let mut sum = 0.0;
    // Non-degenerate triangles with their bounds.
    let mut solid: Vec<([f64; 4], usize)> = Vec::with_capacity(triangles.len());
    for (i, t) in triangles.iter().enumerate() {
        let area = 0.5 * cross(t[0], t[1], t[2]);
        let longest = (0..3)
            .map(|k| trig::hypot(t[(k + 1) % 3][0] - t[k][0], t[(k + 1) % 3][1] - t[k][1]))
            .fold(0.0, f64::max);
        let degenerate = area.abs() <= 0.5 * tol::POINT_MERGE * longest;
        sum += area;
        if degenerate {
            continue;
        }
        if area < 0.0 {
            return Err(format!("triangle {i} {t:?} faces backwards: area {area}"));
        }
        let mid = [
            (t[0][0] + t[1][0] + t[2][0]) / 3.0,
            (t[0][1] + t[1][1] + t[2][1]) / 3.0,
        ];
        if !inside(&outer, outer_bounds, mid) {
            return Err(format!("triangle {i} {t:?} is outside the outer ring"));
        }
        if let Some(h) = holes.iter().position(|(h, b)| inside(h, *b, mid)) {
            return Err(format!("triangle {i} {t:?} covers hole {h}"));
        }
        solid.push((bounds(t), i));
    }
    if (sum - want).abs() > 1e-9 * want.abs() {
        return Err(format!("areas sum to {sum}, the region is {want}"));
    }
    // Sweep on x.
    solid.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    for (k, &(a, i)) in solid.iter().enumerate() {
        for &(b, j) in solid[k + 1..].iter() {
            if b[0] >= a[2] {
                break;
            }
            if b[1] < a[3] && a[1] < b[3] && overlap(&triangles[i], &triangles[j]) {
                return Err(format!(
                    "triangles {i} {:?} and {j} {:?} overlap",
                    triangles[i], triangles[j]
                ));
            }
        }
    }
    Ok(())
}
