//! Per-face affine UV fit for COLLADA import (ARCHITECTURE.md extension).
//!
//! Given a face's corner 3D positions (in definition-local or world space) and
//! the corresponding per-corner UV coordinates from a COLLADA `TEXCOORD` source,
//! fit the affine map `uv = s·p + u0, t·p + v0` by least squares.
//!
//! # Algorithm
//!
//! 1. Build a face-plane 2D basis `(e1, e2)` from the Newell normal and the
//!    first edge: `e1 = normalize(p1 - p0)`, `e2 = n × e1`, origin `o = p0`.
//! 2. Express every corner in 2D: `a_i = (p_i - o)·e1`, `b_i = (p_i - o)·e2`.
//! 3. Solve two independent 3-coefficient affine systems:
//!    `u = α·a + β·b + γ`   and   `v = δ·a + ε·b + ζ`
//!    via normal equations on the 2D coords (least-squares, handles n ≥ 3 corners).
//! 4. Lift back to 3D: `s = α·e1 + β·e2`, `u0 = γ − s·o` and symmetrically for t.
//! 5. Residual guard: if `max_i |frame.apply(p_i) − (u_i,v_i)|` exceeds
//!    [`UV_AFFINE_RESIDUAL_TOL`] (more for UVs too large to be stored that
//!    finely), return `None` (non-affine mapping — fall back
//!    to, don't store a bad frame).

use kernel::{Point3, UvFrame, Vec3, tol};

/// Maximum per-corner UV residual (in UV-space units) beyond which a fitted
/// frame is rejected as non-affine and `None` is returned instead of a bad frame.
///
/// SketchUp's per-face UV mapping is always exactly affine for flat faces.
/// A residual larger than this tolerance would indicate a projective mapping or
/// a floating-point breakdown; in practice this should be well below 1e-4 for
/// valid SketchUp exports.
pub const UV_AFFINE_RESIDUAL_TOL: f64 = 1e-3;

/// Compute the Newell method face normal from a polygon's vertex list.
///
/// Returns a zero vector for degenerate (collinear / fewer than 3 distinct)
/// polygons. The returned vector is NOT unit-length; the caller normalizes.
fn newell_normal(pts: &[Point3]) -> Vec3 {
    let n = pts.len();
    let mut nx = 0.0f64;
    let mut ny = 0.0f64;
    let mut nz = 0.0f64;
    for i in 0..n {
        let cur = pts[i];
        let nxt = pts[(i + 1) % n];
        nx += (cur.y - nxt.y) * (cur.z + nxt.z);
        ny += (cur.z - nxt.z) * (cur.x + nxt.x);
        nz += (cur.x - nxt.x) * (cur.y + nxt.y);
    }
    Vec3::new(nx, ny, nz)
}

/// Fit a [`UvFrame`] from corner positions and corresponding UV coordinates.
///
/// `positions` and `uvs` must be parallel slices of length ≥ 3.
/// Returns `None` if the fit is numerically degenerate (collinear corners) or
/// if the affine residual exceeds [`UV_AFFINE_RESIDUAL_TOL`], or two
/// single-precision steps at the largest UV where that is more.
pub fn fit_uv_frame(positions: &[Point3], uvs: &[[f64; 2]]) -> Option<UvFrame> {
    fit_uv_frame_approx(positions, uvs)
        .filter(|&(_, residual)| residual <= residual_tol(uvs))
        .map(|(frame, _)| frame)
}

/// Whether one frame places every corner of faces lying in one plane, whose
/// normal is `normal`.
pub(crate) fn one_frame_fits(positions: &[Point3], uvs: &[[f64; 2]], normal: Vec3) -> bool {
    fit_about(positions, uvs, normal).is_some_and(|(_, residual)| residual <= residual_tol(uvs))
}

/// The largest residual that still counts as affine for these UVs:
/// [`UV_AFFINE_RESIDUAL_TOL`], or two single-precision steps at the largest
/// of them where that is more. A texture repeated every centimeter on a wall
/// a kilometer from the origin has UVs a hundredth of a tile apart at best.
fn residual_tol(uvs: &[[f64; 2]]) -> f64 {
    let largest = uvs.iter().flatten().fold(0.0_f64, |m, v| m.max(v.abs()));
    UV_AFFINE_RESIDUAL_TOL.max(2.0 * f64::from(f32::EPSILON) * largest)
}

/// The least-squares affine frame of the corner UVs, with the largest
/// distance (in UV) between the frame and a corner's UV. A residual above
/// [`UV_AFFINE_RESIDUAL_TOL`] means the placement is not affine and the
/// frame only approximates it. `None` only when no frame exists
/// (degenerate corners or numbers that are not finite).
pub fn fit_uv_frame_approx(positions: &[Point3], uvs: &[[f64; 2]]) -> Option<(UvFrame, f64)> {
    debug_assert_eq!(
        positions.len(),
        uvs.len(),
        "positions and uvs must be parallel"
    );
    fit_about(positions, uvs, newell_normal(positions))
}

/// [`fit_uv_frame_approx`] for corners in a plane with normal `raw_normal`,
/// of any length and whichever faces they belong to.
fn fit_about(positions: &[Point3], uvs: &[[f64; 2]], raw_normal: Vec3) -> Option<(UvFrame, f64)> {
    if positions.len() < 3 || uvs.len() < 3 {
        return None;
    }

    // Reject non-finite input outright: a single NaN corner poisons the
    // normal-equation sums, and every residual computed from a NaN-carrying
    // frame is itself NaN — which compares FALSE against the residual guard
    // (IEEE-754), so the guard would silently pass a poisoned frame through.
    if positions
        .iter()
        .any(|p| !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite()))
        || uvs
            .iter()
            .any(|uv| !(uv[0].is_finite() && uv[1].is_finite()))
    {
        return None;
    }

    // ── Step 1: face-plane orthonormal basis ───────────────────────────────────
    // Work about the corner centroid `c`: centered sums keep the
    // conditioning of the fit at that of the corner layout itself.
    let m = positions.len();
    let inv_m = 1.0 / m as f64;
    let c = Vec3::new(
        positions.iter().map(|p| p.x).sum::<f64>() * inv_m,
        positions.iter().map(|p| p.y).sum::<f64>() * inv_m,
        positions.iter().map(|p| p.z).sum::<f64>() * inv_m,
    );
    let raw_len = raw_normal.length();
    if raw_len < tol::NORMALIZE_MIN_LENGTH {
        return None; // degenerate face
    }
    let n = raw_normal * (1.0 / raw_len);

    // e1: the in-plane direction of the corner farthest from the centroid
    // (the normal component removed, so the basis lies in the face plane
    // even when the corners are slightly off planar).
    let mut far = Vec3::new(0.0, 0.0, 0.0);
    let mut far_len = 0.0f64;
    for p in positions {
        let d = Vec3::new(p.x - c.x, p.y - c.y, p.z - c.z);
        let d = d - n * d.dot(n);
        let l = d.length();
        if l > far_len {
            far_len = l;
            far = d;
        }
    }
    if far_len < tol::NORMALIZE_MIN_LENGTH {
        return None; // all corners on the normal line: degenerate
    }
    let e1 = far * (1.0 / far_len);
    let e2_raw = n.cross(e1);
    let e2_len = e2_raw.length();
    if e2_len < tol::NORMALIZE_MIN_LENGTH {
        return None;
    }
    let e2 = e2_raw * (1.0 / e2_len);

    // ── Step 2: centered in-plane coordinates and UVs ──────────────────────────
    let mean_u = uvs.iter().map(|q| q[0]).sum::<f64>() * inv_m;
    let mean_v = uvs.iter().map(|q| q[1]).sum::<f64>() * inv_m;
    let mut a_col = Vec::with_capacity(m);
    let mut b_col = Vec::with_capacity(m);
    for p in positions {
        let d = Vec3::new(p.x - c.x, p.y - c.y, p.z - c.z);
        a_col.push(d.dot(e1));
        b_col.push(d.dot(e2));
    }

    // ── Step 3: least squares by QR (Gram-Schmidt, twice for orthogonality) ────
    // Solve [a b]·(x, y) = q for the u-map and the v-map. QR keeps the
    // condition number at that of the layout, not its square, so a sliver
    // triangle is solved exactly.
    let a_len = a_col.iter().map(|x| x * x).sum::<f64>().sqrt();
    if a_len < tol::NORMALIZE_MIN_LENGTH {
        return None;
    }
    let q1: Vec<f64> = a_col.iter().map(|x| x / a_len).collect();
    let mut r12 = 0.0;
    let mut b_res = b_col.clone();
    for _ in 0..2 {
        let d: f64 = q1.iter().zip(&b_res).map(|(q, x)| q * x).sum();
        for (x, q) in b_res.iter_mut().zip(&q1) {
            *x -= d * q;
        }
        r12 += d;
    }
    let r22 = b_res.iter().map(|x| x * x).sum::<f64>().sqrt();
    // Collinear corners: the second column adds nothing.
    if r22 < 1e-12 * a_len.max(b_col.iter().map(|x| x * x).sum::<f64>().sqrt()) || r22 == 0.0 {
        return None;
    }
    let q2: Vec<f64> = b_res.iter().map(|x| x / r22).collect();
    let solve = |vals: &dyn Fn(usize) -> f64| -> (f64, f64) {
        let y1: f64 = (0..m).map(|i| q1[i] * vals(i)).sum();
        let y2: f64 = (0..m).map(|i| q2[i] * vals(i)).sum();
        let y = y2 / r22;
        let x = (y1 - r12 * y) / a_len;
        (x, y)
    };
    let (alpha, beta) = solve(&|i| uvs[i][0] - mean_u);
    let (delta, epsilon) = solve(&|i| uvs[i][1] - mean_v);

    // ── Step 4: lift back to 3D gradient vectors ───────────────────────────────
    let s = e1 * alpha + e2 * beta;
    let t = e1 * delta + e2 * epsilon;
    let u0 = mean_u - s.dot(c);
    let v0 = mean_v - t.dot(c);

    let frame = UvFrame::new(s, t, u0, v0);

    // ── Step 5: residual guard ─────────────────────────────────────────────────
    let mut max_residual = 0.0f64;
    for i in 0..m {
        let fitted = frame.apply(positions[i]);
        let du = fitted[0] - uvs[i][0];
        let dv = fitted[1] - uvs[i][1];
        let r = (du * du + dv * dv).sqrt();
        // A non-finite residual (numerical breakdown despite the input checks
        // above, e.g. overflow to inf) must reject the frame. It cannot be
        // left to the max/threshold comparisons: NaN compares false against
        // both, so it would silently pass the guard.
        if !r.is_finite() {
            return None;
        }
        if r > max_residual {
            max_residual = r;
        }
    }

    Some((frame, max_residual))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel::Point3;

    /// A known-affine mapping with 4 corners should recover the frame exactly.
    #[test]
    fn fit_known_affine_quad() {
        // XY plane, z=0.  Define a simple affine UV map:
        //   u = 2·x + 0·y + 0·z + 0.5   (s = (2,0,0), u0 = 0.5)
        //   v = 0·x + 3·y + 0·z - 1.0   (t = (0,3,0), v0 = -1.0)
        let pts = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ];
        let uvs: Vec<[f64; 2]> = pts
            .iter()
            .map(|p| [2.0 * p.x + 0.5, 3.0 * p.y - 1.0])
            .collect();

        let frame = fit_uv_frame(&pts, &uvs).expect("should fit affine mapping");

        // Each corner should reproduce the source UV within tight tolerance.
        for (p, uv) in pts.iter().zip(uvs.iter()) {
            let fitted = frame.apply(*p);
            assert!(
                (fitted[0] - uv[0]).abs() < 1e-9,
                "u residual at {p:?}: {} vs {}",
                fitted[0],
                uv[0]
            );
            assert!(
                (fitted[1] - uv[1]).abs() < 1e-9,
                "v residual at {p:?}: {} vs {}",
                fitted[1],
                uv[1]
            );
        }
    }

    /// Collinear corners should return None (degenerate system).
    #[test]
    fn fit_collinear_returns_none() {
        let pts = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(2.0, 0.0, 0.0),
        ];
        let uvs: Vec<[f64; 2]> = vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]];
        let result = fit_uv_frame(&pts, &uvs);
        assert!(result.is_none(), "collinear corners must return None");
    }

    /// A non-finite UV (or position) must yield `None`, never a poisoned
    /// frame: NaN residuals compare false against the residual guard, so
    /// without an explicit finiteness check a NaN-carrying frame is
    /// returned as `Some` and corrupts the stored material mapping.
    #[test]
    fn fit_rejects_non_finite_input() {
        let pts = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ];
        let good: Vec<[f64; 2]> = pts
            .iter()
            .map(|p| [2.0 * p.x + 0.5, 3.0 * p.y - 1.0])
            .collect();

        let mut nan_uv = good.clone();
        nan_uv[2][0] = f64::NAN;
        assert!(
            fit_uv_frame(&pts, &nan_uv).is_none(),
            "NaN corner UV must be rejected"
        );

        let mut inf_uv = good.clone();
        inf_uv[1][1] = f64::INFINITY;
        assert!(
            fit_uv_frame(&pts, &inf_uv).is_none(),
            "infinite corner UV must be rejected"
        );

        let mut nan_pos = pts.clone();
        nan_pos[1] = Point3::new(f64::NAN, 0.0, 0.0);
        assert!(
            fit_uv_frame(&nan_pos, &good).is_none(),
            "NaN corner position must be rejected"
        );
    }

    /// Frame on a tilted plane should also work.
    #[test]
    fn fit_tilted_triangle() {
        // Triangle in the plane z = x (45° tilt around Y).
        let pts = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 1.0),
            Point3::new(0.0, 1.0, 0.0),
        ];
        // Identity UV map: u = x, v = y (after projection).
        let uvs: Vec<[f64; 2]> = vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        let frame = fit_uv_frame(&pts, &uvs).expect("should fit tilted triangle");
        for (p, uv) in pts.iter().zip(uvs.iter()) {
            let fitted = frame.apply(*p);
            assert!(
                (fitted[0] - uv[0]).abs() < 1e-9,
                "u residual: {} vs {}",
                fitted[0],
                uv[0]
            );
            assert!(
                (fitted[1] - uv[1]).abs() < 1e-9,
                "v residual: {} vs {}",
                fitted[1],
                uv[1]
            );
        }
    }
}
