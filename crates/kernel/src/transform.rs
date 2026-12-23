//! Affine transforms (3x3 linear part + translation), f64 meters.
//!
//! Unlike the operation stubs around it, this module is implemented eagerly:
//! transforming planes/normals under non-uniform scale is a classic
//! correctness trap (normals map by the **inverse-transpose** of the linear
//! part, not the linear part itself), and the safest place for that knowledge
//! is one tested implementation that nothing else ever hand-rolls.
//!
//! Used by: Object placement in the Document, booleans
//! ([`crate::topo::Object`]-to-Object frame mapping), move/rotate/scale tools.

use crate::math::{Plane, Point3, Vec3};
use crate::tol;
use crate::trig;

/// Error from constructing or inverting a transform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransformError {
    /// The linear part has no inverse (determinant ≈ 0); planes and inverses
    /// are undefined.
    Singular,
    /// A rotation axis too short to define a direction
    /// (below [`tol::NORMALIZE_MIN_LENGTH`]).
    DegenerateAxis,
    /// The map would leave some face's texture frame (its
    /// [`crate::material::UvFrame`]) degenerate: an extreme stretch or
    /// squash that shrinks a gradient past what the frame can hold, or
    /// turns its two axes (near-)parallel. Refused rather than storing a
    /// frame that would smear the face's picture to a line.
    DegenerateTextureFrame,
    /// The map would leave some face's points off the face's mapped plane
    /// beyond the planarity tolerance: the rounding of coordinates far from
    /// the origin, where a face that is flat before the map cannot stay
    /// flat after it. Refused rather than committing a face that is not
    /// flat to the plane it carries. Also the answer when no such plane
    /// keeps a curved face's analytic surface (a cylinder's axis, say)
    /// consistent with it, which the validator and a file's reader would
    /// reject.
    FaceNotFlat,
}

impl std::fmt::Display for TransformError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TransformError::Singular => write!(f, "transform is singular"),
            TransformError::DegenerateAxis => {
                write!(f, "rotation axis too short to define a direction")
            }
            TransformError::DegenerateTextureFrame => {
                write!(f, "transform would squash a face's texture frame")
            }
            TransformError::FaceNotFlat => {
                write!(f, "transform would leave a face off its plane")
            }
        }
    }
}

impl std::error::Error for TransformError {}

/// An affine map `p -> L·p + t` with row-major linear part `L` and
/// translation `t`.
///
/// Covers everything the modeler needs through M2: rigid moves, rotations,
/// uniform and non-uniform scale, and their compositions. Not a projective
/// transform; there is no perspective row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    /// Row-major 3x3 linear part.
    linear: [[f64; 3]; 3],
    /// Translation applied after the linear part.
    translation: Vec3,
}

impl Transform {
    /// The identity map.
    pub const IDENTITY: Transform = Transform {
        linear: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        translation: Vec3::ZERO,
    };

    /// Pure translation by `offset`.
    pub fn translation(offset: Vec3) -> Transform {
        Transform {
            translation: offset,
            ..Transform::IDENTITY
        }
    }

    /// Uniform scale about the origin. A `factor` of 0 constructs fine but is
    /// singular: [`Transform::inverse`] and both plane maps
    /// ([`Transform::apply_plane_keeping_side`] and its winding-following
    /// twin) fail on it.
    pub fn uniform_scale(factor: f64) -> Transform {
        Transform::scale(Vec3::new(factor, factor, factor))
    }

    /// Per-axis scale about the origin.
    pub fn scale(factors: Vec3) -> Transform {
        Transform {
            linear: [
                [factors.x, 0.0, 0.0],
                [0.0, factors.y, 0.0],
                [0.0, 0.0, factors.z],
            ],
            translation: Vec3::ZERO,
        }
    }

    /// Rotation by `angle` radians about `axis` through the origin
    /// (right-handed), via the Rodrigues formula.
    pub fn rotation(axis: Vec3, angle: f64) -> Result<Transform, TransformError> {
        let k = axis
            .normalized()
            .map_err(|_| TransformError::DegenerateAxis)?;
        let (sin, cos) = trig::sin_cos(angle);
        let one_c = 1.0 - cos;
        Ok(Transform {
            linear: [
                [
                    cos + k.x * k.x * one_c,
                    k.x * k.y * one_c - k.z * sin,
                    k.x * k.z * one_c + k.y * sin,
                ],
                [
                    k.y * k.x * one_c + k.z * sin,
                    cos + k.y * k.y * one_c,
                    k.y * k.z * one_c - k.x * sin,
                ],
                [
                    k.z * k.x * one_c - k.y * sin,
                    k.z * k.y * one_c + k.x * sin,
                    cos + k.z * k.z * one_c,
                ],
            ],
            translation: Vec3::ZERO,
        })
    }

    /// Reflection across the plane through `point` with normal `normal`:
    /// `p ↦ p − 2((p − point)·n)n` with `n` the unit normal. Every point of
    /// the plane stays put, the normal reverses, and the determinant is −1.
    /// `normal` need not be unit length, and any nonzero finite normal
    /// works however large or small: it is divided by its largest component
    /// before it is normalized. A zero normal is
    /// [`TransformError::Singular`] (the mirror has no plane), as is a
    /// non-finite input.
    pub fn reflection(point: Point3, normal: Vec3) -> Result<Transform, TransformError> {
        if ![point.x, point.y, point.z, normal.x, normal.y, normal.z]
            .iter()
            .all(|v| v.is_finite())
        {
            return Err(TransformError::Singular);
        }
        // Divide by the largest component first, so a normal whose squared
        // length would overflow (or underflow) still names its direction.
        let big = normal.x.abs().max(normal.y.abs()).max(normal.z.abs());
        if big == 0.0 {
            return Err(TransformError::Singular);
        }
        let n = Vec3::new(normal.x / big, normal.y / big, normal.z / big)
            .normalized()
            .map_err(|_| TransformError::Singular)?;
        let k = [n.x, n.y, n.z];
        let mut linear = [[0.0; 3]; 3];
        for (i, row) in linear.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                let id = if i == j { 1.0 } else { 0.0 };
                *cell = id - 2.0 * k[i] * k[j];
            }
        }
        let d = 2.0 * point.to_vec().dot(n);
        Ok(Transform {
            linear,
            translation: Vec3::new(d * n.x, d * n.y, d * n.z),
        })
    }

    /// Builds an affine transform from a row-major 3×4 matrix
    /// `[m00 m01 m02 tx, m10 m11 m12 ty, m20 m21 m22 tz]`: the first three
    /// entries of each row are the linear part, the fourth is the translation.
    /// The UI boundary passes transforms this way (e.g. a decomposed three.js
    /// matrix). Invertibility/orientation are checked where it is applied
    /// ([`crate::topo::Object::apply_transform`]), not here.
    pub fn from_affine(rows: &[f64; 12]) -> Transform {
        Transform {
            linear: [
                [rows[0], rows[1], rows[2]],
                [rows[4], rows[5], rows[6]],
                [rows[8], rows[9], rows[10]],
            ],
            translation: Vec3::new(rows[3], rows[7], rows[11]),
        }
    }

    /// Unpacks to a row-major 3×4 matrix `[m00 m01 m02 tx, m10 m11 m12 ty, m20
    /// m21 m22 tz]` — the inverse of [`Transform::from_affine`]. The UI boundary
    /// reads instance poses back this way (e.g. to build a three.js matrix).
    pub fn to_affine(&self) -> [f64; 12] {
        let l = &self.linear;
        let t = self.translation;
        [
            l[0][0], l[0][1], l[0][2], t.x, //
            l[1][0], l[1][1], l[1][2], t.y, //
            l[2][0], l[2][1], l[2][2], t.z,
        ]
    }

    /// The transform that applies `self` first, then `second`.
    pub fn then(&self, second: &Transform) -> Transform {
        let a = &second.linear;
        let b = &self.linear;
        let mut linear = [[0.0; 3]; 3];
        for (i, row) in linear.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                *cell = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
            }
        }
        Transform {
            linear,
            translation: second.apply_vector(self.translation) + second.translation,
        }
    }

    /// Maps a position: `L·p + t`.
    pub fn apply_point(&self, p: Point3) -> Point3 {
        Point3::ORIGIN + self.apply_vector(p.to_vec()) + self.translation
    }

    /// Maps a displacement/direction: `L·v` (no translation).
    ///
    /// NOT for surface normals — normals must go through
    /// [`Transform::apply_normal`] or
    /// [`Transform::apply_plane_keeping_side`] (inverse-transpose).
    pub fn apply_vector(&self, v: Vec3) -> Vec3 {
        let l = &self.linear;
        Vec3::new(
            l[0][0] * v.x + l[0][1] * v.y + l[0][2] * v.z,
            l[1][0] * v.x + l[1][1] * v.y + l[1][2] * v.z,
            l[2][0] * v.x + l[2][1] * v.y + l[2][2] * v.z,
        )
    }

    /// Maps a surface normal: the inverse-transpose of the linear part
    /// applied to `n` (not unit length — normalize the result). Unlike
    /// [`Transform::apply_vector`] this keeps a normal perpendicular to
    /// its surface under non-uniform scale and shear, and keeps pointing
    /// the same side of the surface under a reflection.
    pub fn apply_normal(&self, n: Vec3) -> Vec3 {
        let l = &self.linear;
        // Rows of the cofactor matrix; cofactor / det is inverse-transpose.
        let c = [
            [
                l[1][1] * l[2][2] - l[1][2] * l[2][1],
                l[1][2] * l[2][0] - l[1][0] * l[2][2],
                l[1][0] * l[2][1] - l[1][1] * l[2][0],
            ],
            [
                l[0][2] * l[2][1] - l[0][1] * l[2][2],
                l[0][0] * l[2][2] - l[0][2] * l[2][0],
                l[0][1] * l[2][0] - l[0][0] * l[2][1],
            ],
            [
                l[0][1] * l[1][2] - l[0][2] * l[1][1],
                l[0][2] * l[1][0] - l[0][0] * l[1][2],
                l[0][0] * l[1][1] - l[0][1] * l[1][0],
            ],
        ];
        // Dividing by the determinant's SIGN (the magnitude is a scale
        // the caller's normalize removes) keeps a reflection from
        // flipping the normal.
        let sign = if self.determinant() < 0.0 { -1.0 } else { 1.0 };
        Vec3::new(
            sign * (c[0][0] * n.x + c[0][1] * n.y + c[0][2] * n.z),
            sign * (c[1][0] * n.x + c[1][1] * n.y + c[1][2] * n.z),
            sign * (c[2][0] * n.x + c[2][1] * n.y + c[2][2] * n.z),
        )
    }

    /// Maps a plane so that transformed points stay on the transformed
    /// plane, with the normal following the mapped WINDING.
    ///
    /// The normal is the inverse-transpose map of the old one
    /// ([`Transform::apply_normal`], the cofactor of the linear part),
    /// normalized and turned over when the determinant is negative: under a
    /// reflection a mapped loop whose vertex order was kept winds the other
    /// way, so this normal points to the OPPOSITE side of the surface from
    /// [`Transform::apply_normal`]'s. The offset is taken through the
    /// mapped foot of the perpendicular from the origin; see
    /// [`Transform::apply_plane_following_winding_near`] for a plane whose
    /// points of interest are far from that foot.
    ///
    /// Right only where that is what the caller wants: a face plane stored
    /// next to its mapped loop that the caller then reverses (as
    /// [`crate::topo::Object::apply_transform`] does, turning plane and
    /// loop over together), or a use where the sign cancels (an unsigned
    /// distance, a projection onto the plane). A plane mapped for its
    /// normal — a sketch's up, a face's outward side, a split's positive
    /// half-space, a hit normal — must use
    /// [`Transform::apply_plane_keeping_side`] instead. The two agree when
    /// the determinant is positive.
    pub fn apply_plane_following_winding(&self, plane: &Plane) -> Result<Plane, TransformError> {
        self.apply_plane_following_winding_near(plane, plane.point())
    }

    /// [`Transform::apply_plane_following_winding`] with the offset taken
    /// through `near` projected onto the plane, mapped. The normal is the
    /// same; only the point the offset is measured through moves. Rounding
    /// in the mapped normal tilts the plane about that point, so the error
    /// it leaves at a point of the face grows with the distance between
    /// the two: a face's own vertex as `near` keeps every point of a face
    /// far from the origin on the mapped plane to the last few ulps, where
    /// the foot of the perpendicular (kilometers away for such a face)
    /// would not.
    pub(crate) fn apply_plane_following_winding_near(
        &self,
        plane: &Plane,
        near: Point3,
    ) -> Result<Plane, TransformError> {
        let det = self.determinant();
        if det.abs() < tol::NORMALIZE_MIN_LENGTH {
            return Err(TransformError::Singular);
        }
        let n = plane.normal();
        let anchor = near - n * plane.signed_distance(near);
        // `apply_normal` keeps the side; the winding turns over with a
        // reflection.
        let mapped = self.apply_normal(n);
        let mapped = if det < 0.0 { -mapped } else { mapped };
        // `mapped` is the Newell vector of a unit right triangle on the
        // plane, mapped (`L·u × L·v`), and has a direction by the face
        // rule ([`Plane::from_polygon`]): at least
        // [`tol::NORMALIZE_MIN_LENGTH`] long, or at least
        // [`tol::MIN_FACE_WIDTH`] times that triangle's half perimeter.
        let len = mapped.length();
        let has_direction = len >= tol::NORMALIZE_MIN_LENGTH
            || (len > 0.0 && {
                let (u, v) = orthonormal_basis(n);
                let (lu, lv) = (self.apply_vector(u), self.apply_vector(v));
                let half = (lu.length() + lv.length() + (lv - lu).length()) / 2.0;
                len >= tol::MIN_FACE_WIDTH * half
            });
        if !(has_direction && len.is_finite()) {
            return Err(TransformError::Singular);
        }
        let unit = mapped / len;
        Plane::from_unit_normal_offset(unit, unit.dot(self.apply_point(anchor).to_vec()))
            .map_err(|_| TransformError::Singular)
    }

    /// Maps a plane so that transformed points stay on the transformed
    /// plane, with the normal on the SAME side of the surface it was on
    /// before the map: its direction is [`Transform::apply_normal`]'s.
    ///
    /// This is the map for a plane carried for its normal: a sketch's up
    /// (the side it extrudes toward), a face's outward side, the positive
    /// half-space of a split, a hit normal handed to a caller. Under a
    /// reflection [`Transform::apply_plane_following_winding`] follows the
    /// reversed winding, so it is turned over here; the two are equal when the
    /// determinant is positive. A loop drawn on the returned plane must be
    /// reversed to stay counter-clockwise about its normal.
    pub fn apply_plane_keeping_side(&self, plane: &Plane) -> Result<Plane, TransformError> {
        let mapped = self.apply_plane_following_winding(plane)?;
        Ok(if self.determinant() < 0.0 {
            mapped.flipped()
        } else {
            mapped
        })
    }

    /// The uniform scale factor of this map when its linear part is a
    /// similarity (rotation × uniform scale), or `None` otherwise.
    ///
    /// A similarity is exactly the class of maps that keep a circle a circle
    /// (of scaled radius), which is what lets analytic curve/surface
    /// metadata map through a transform instead of being dropped
    /// (the true-curves design). Checked as `Lᵀ·L ≈ s²·I` on the column
    /// vectors, within [`tol::NORMAL_DIRECTION`] relative (dimensionless).
    pub fn similarity_scale(&self) -> Option<f64> {
        let l = &self.linear;
        let col = |j: usize| Vec3::new(l[0][j], l[1][j], l[2][j]);
        let (c0, c1, c2) = (col(0), col(1), col(2));
        let (n0, n1, n2) = (
            c0.length_squared(),
            c1.length_squared(),
            c2.length_squared(),
        );
        let s2 = (n0 + n1 + n2) / 3.0;
        if s2 < tol::NORMALIZE_MIN_LENGTH * tol::NORMALIZE_MIN_LENGTH {
            return None;
        }
        let tol_rel = tol::NORMAL_DIRECTION * s2;
        if (n0 - s2).abs() > tol_rel || (n1 - s2).abs() > tol_rel || (n2 - s2).abs() > tol_rel {
            return None;
        }
        if c0.dot(c1).abs() > tol_rel || c0.dot(c2).abs() > tol_rel || c1.dot(c2).abs() > tol_rel {
            return None;
        }
        Some(s2.sqrt())
    }

    /// Determinant of the linear part. Negative means the transform flips
    /// orientation (a reflection); zero means singular.
    pub fn determinant(&self) -> f64 {
        let l = &self.linear;
        l[0][0] * (l[1][1] * l[2][2] - l[1][2] * l[2][1])
            - l[0][1] * (l[1][0] * l[2][2] - l[1][2] * l[2][0])
            + l[0][2] * (l[1][0] * l[2][1] - l[1][1] * l[2][0])
    }

    /// The inverse map, or [`TransformError::Singular`].
    pub fn inverse(&self) -> Result<Transform, TransformError> {
        // A transform holding a NaN or infinite entry maps nothing to a
        // stored value, so it has no inverse; every transform entry that
        // validates through `inverse` is closed to it here, at the source.
        let entries_finite = self.linear.iter().flatten().all(|c| c.is_finite())
            && self.translation.x.is_finite()
            && self.translation.y.is_finite()
            && self.translation.z.is_finite();
        let det = self.determinant();
        if !entries_finite || !det.is_finite() || det.abs() < tol::NORMALIZE_MIN_LENGTH {
            return Err(TransformError::Singular);
        }
        let l = &self.linear;
        // Adjugate / determinant.
        let inv = [
            [
                (l[1][1] * l[2][2] - l[1][2] * l[2][1]) / det,
                (l[0][2] * l[2][1] - l[0][1] * l[2][2]) / det,
                (l[0][1] * l[1][2] - l[0][2] * l[1][1]) / det,
            ],
            [
                (l[1][2] * l[2][0] - l[1][0] * l[2][2]) / det,
                (l[0][0] * l[2][2] - l[0][2] * l[2][0]) / det,
                (l[0][2] * l[1][0] - l[0][0] * l[1][2]) / det,
            ],
            [
                (l[1][0] * l[2][1] - l[1][1] * l[2][0]) / det,
                (l[0][1] * l[2][0] - l[0][0] * l[2][1]) / det,
                (l[0][0] * l[1][1] - l[0][1] * l[1][0]) / det,
            ],
        ];
        let inverse = Transform {
            linear: inv,
            translation: Vec3::ZERO,
        };
        let translation = -inverse.apply_vector(self.translation);
        // A finite pose can still invert to a point past the largest
        // float (a huge translation under a small scale).
        let out_finite = inv.iter().flatten().all(|c| c.is_finite())
            && translation.x.is_finite()
            && translation.y.is_finite()
            && translation.z.is_finite();
        if !out_finite {
            return Err(TransformError::Singular);
        }
        Ok(Transform {
            linear: inv,
            translation,
        })
    }
}

/// Any two unit vectors completing `n` (assumed unit length) to a
/// right-handed orthonormal frame, with `u × v = n`.
fn orthonormal_basis(n: Vec3) -> (Vec3, Vec3) {
    let helper = if n.x.abs() < 0.9 {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let u = helper
        .cross(n)
        .normalized()
        .expect("helper is never parallel to a unit n");
    let v = n.cross(u);
    (u, v)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Test-only roundtrip slack; kernel geometric tolerances live in
    /// `crate::tol`.
    const TEST_EPS: f64 = 1e-9;

    fn sample_points() -> Vec<Point3> {
        vec![
            Point3::ORIGIN,
            Point3::new(1.0, 2.0, 3.0),
            Point3::new(-4.5, 0.25, 7.0),
            Point3::new(100.0, -50.0, 0.001),
        ]
    }

    #[test]
    fn from_affine_packs_rows_as_linear_plus_translation() {
        // A row-major 3x4: scale-by-2 on the diagonal + translation (7,8,9).
        let t = Transform::from_affine(&[
            2.0, 0.0, 0.0, 7.0, //
            0.0, 2.0, 0.0, 8.0, //
            0.0, 0.0, 2.0, 9.0,
        ]);
        let mapped = t.apply_point(Point3::new(1.0, 1.0, 1.0));
        assert!(mapped.approx_eq(Point3::new(9.0, 10.0, 11.0), TEST_EPS));
        assert!((t.determinant() - 8.0).abs() < TEST_EPS);
    }

    #[test]
    fn to_affine_is_the_inverse_of_from_affine() {
        let rows = [
            2.0, 0.5, 0.0, 7.0, //
            0.0, 3.0, 1.0, 8.0, //
            0.0, 0.0, 0.5, 9.0,
        ];
        assert_eq!(Transform::from_affine(&rows).to_affine(), rows);
    }

    #[test]
    fn inverse_roundtrips_points() {
        let t = Transform::translation(Vec3::new(3.0, -1.0, 2.0))
            .then(&Transform::rotation(Vec3::new(1.0, 2.0, 0.5), 1.1).unwrap())
            .then(&Transform::scale(Vec3::new(2.0, 3.0, 0.5)));
        let inv = t.inverse().unwrap();
        for p in sample_points() {
            let back = inv.apply_point(t.apply_point(p));
            assert!(back.approx_eq(p, TEST_EPS), "{p:?} -> {back:?}");
        }
    }

    #[test]
    fn composition_applies_in_order() {
        let scale_then_move =
            Transform::uniform_scale(2.0).then(&Transform::translation(Vec3::new(1.0, 0.0, 0.0)));
        let p = scale_then_move.apply_point(Point3::new(1.0, 1.0, 1.0));
        assert!(p.approx_eq(Point3::new(3.0, 2.0, 2.0), TEST_EPS), "{p:?}");
    }

    #[test]
    fn rotation_is_rigid() {
        let r = Transform::rotation(Vec3::new(0.3, -1.0, 2.0), 0.7).unwrap();
        let v = Vec3::new(1.0, 2.0, 3.0);
        assert!((r.apply_vector(v).length() - v.length()).abs() < TEST_EPS);
        assert!((r.determinant() - 1.0).abs() < TEST_EPS);
    }

    #[test]
    fn degenerate_axis_is_rejected() {
        assert_eq!(
            Transform::rotation(Vec3::ZERO, 1.0).unwrap_err(),
            TransformError::DegenerateAxis
        );
    }

    #[test]
    fn singular_transform_has_no_inverse() {
        assert_eq!(
            Transform::uniform_scale(0.0).inverse().unwrap_err(),
            TransformError::Singular
        );
    }

    /// The trap this module exists for: under non-uniform scale, the naive
    /// "transform the normal like a vector" answer is wrong; points must stay
    /// on the transformed plane.
    #[test]
    fn plane_transform_survives_non_uniform_scale() {
        let polygon = [
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(0.0, 0.0, 1.0),
        ];
        let plane = Plane::from_polygon(&polygon).unwrap();
        let t = Transform::scale(Vec3::new(1.0, 2.0, 4.0))
            .then(&Transform::translation(Vec3::new(0.5, 0.0, -3.0)));
        let mapped = t.apply_plane_following_winding(&plane).unwrap();
        for p in polygon {
            let d = mapped.signed_distance(t.apply_point(p));
            assert!(d.abs() < TEST_EPS, "point left its plane by {d}");
        }
        // Orientation is preserved: a point on the normal side stays there.
        let above = Point3::new(1.0, 1.0, 1.0);
        assert!(plane.signed_distance(above) > 0.0);
        assert!(mapped.signed_distance(t.apply_point(above)) > 0.0);
    }

    /// A plane mapped through a point of its face keeps that face's mapped
    /// points on it to rounding at the face's own scale, however far the
    /// face is from the origin: a centimeter square 10 km out, on a tilted
    /// plane, turned about its corner and moved, stays within 1e-10 m (the
    /// error the foot-of-perpendicular anchor leaves grows with the square
    /// of the distance).
    #[test]
    fn a_plane_mapped_near_its_face_keeps_the_face_on_it_far_out() {
        let n = Vec3::new(0.3, -0.7, 0.4).normalized().unwrap();
        let u = n.cross(Vec3::new(0.0, 0.0, 1.0)).normalized().unwrap();
        let v = n.cross(u);
        let corner = Point3::new(10_000.25, 3_500.5, 12.75);
        let square = [
            corner,
            corner + u * 0.01,
            corner + u * 0.01 + v * 0.01,
            corner + v * 0.01,
        ];
        let plane = Plane::from_polygon(&square).unwrap();
        let turn = Transform::translation(Point3::ORIGIN - corner)
            .then(&Transform::rotation(Vec3::new(0.2, 0.9, -0.4), 2.9).unwrap())
            .then(&Transform::translation(corner - Point3::ORIGIN))
            .then(&Transform::translation(Vec3::new(-3_100.0, 4_250.5, 900.0)));
        let mapped = turn
            .apply_plane_following_winding_near(&plane, square[0])
            .unwrap();
        for p in square {
            let d = mapped.signed_distance(turn.apply_point(p));
            assert!(d.abs() < 1e-10, "a point left its plane by {d}");
        }
        // The normal is the foot-anchored map's, and a reflection turns it
        // with the winding.
        let foot = turn.apply_plane_following_winding(&plane).unwrap();
        assert_eq!(foot.normal(), mapped.normal());
        let mirror = Transform::scale(Vec3::new(-1.0, 1.0, 1.0));
        let flipped = mirror
            .apply_plane_following_winding_near(&plane, square[0])
            .unwrap();
        let side = mirror.apply_plane_keeping_side(&plane).unwrap();
        assert!(flipped.normal().dot(side.normal()) < 0.0);
    }

    #[test]
    fn plane_transform_rejects_singular() {
        let plane = Plane::from_polygon(&[
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(0.0, 0.0, 1.0),
        ])
        .unwrap();
        let squash = Transform::scale(Vec3::new(1.0, 1.0, 0.0));
        assert_eq!(
            squash.apply_plane_keeping_side(&plane).unwrap_err(),
            TransformError::Singular
        );
    }

    #[test]
    fn a_normal_stays_perpendicular_under_non_uniform_scale() {
        // A 45° face of the plane x + z = 0, scaled 3x along x: its tangent
        // (1, 0, -1) becomes (3, 0, -1); the mapped normal must still be
        // perpendicular to that, which `apply_vector` would not give.
        let t = Transform::scale(Vec3::new(3.0, 1.0, 1.0));
        let tangent = t.apply_vector(Vec3::new(1.0, 0.0, -1.0));
        let normal = t.apply_normal(Vec3::new(1.0, 0.0, 1.0));
        assert!(tangent.dot(normal).abs() < 1e-12, "{tangent:?} {normal:?}");
        // A mirror must not flip a normal to the other side of its surface:
        // reflecting x leaves a +z face's normal +z.
        let mirror = Transform::scale(Vec3::new(-1.0, 1.0, 1.0));
        let n = mirror.apply_normal(Vec3::new(0.0, 0.0, 1.0));
        assert!(n.z > 0.0, "{n:?}");
    }
}
