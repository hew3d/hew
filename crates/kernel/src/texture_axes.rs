//! Where a texture lies on a face that has no [`UvFrame`] of its own.
//!
//! Such a face takes its picture from a projection onto its own plane, one
//! tile per `world_size`. Two things decide the projection: the rule that
//! turns a plane's normal into the picture's right and up directions, and
//! the axes the rule works in.
//!
//! The rule is SketchUp's: up is `+Y` on a level face and world up laid
//! into the plane on any other, so a brick wall has level courses. Files
//! written before the rule existed used [`plane_basis`] instead, which lays
//! a picture on its side on a wall; an Object read from one keeps that rule
//! ([`TextureAxes::legacy`]) and so its look.
//!
//! The axes start as the model's own and ride with the Object, so a pattern
//! moves, turns and mirrors with its solid. They never stretch: a scaled
//! solid shows more tiles, not larger ones.

use crate::material::UvFrame;
use crate::math::{Point3, Vec3};
use crate::transform::Transform;
use crate::triangulate::plane_basis;

/// How far a plane may tilt and still count as level, as `1 - |n.z|`.
const LEVEL: f64 = 1e-9;

/// How far two unit directions may differ and still be the same one.
const SAME_DIRECTION: f64 = 1e-9;

/// The picture's right and up directions on a plane with unit normal `n`,
/// in the model's own axes.
fn upright_basis(n: Vec3) -> (Vec3, Vec3) {
    let up = if n.z.abs() > 1.0 - LEVEL {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        let raw = Vec3::new(-n.z * n.x, -n.z * n.y, 1.0 - n.z * n.z);
        raw * (1.0 / raw.length())
    };
    (up.cross(n), up)
}

/// An Object's texture axes: see the module.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextureAxes {
    legacy: bool,
    origin: Point3,
    /// The images of the model's X, Y and Z: orthonormal, left-handed
    /// after a reflection.
    axes: [Vec3; 3],
}

impl Default for TextureAxes {
    fn default() -> TextureAxes {
        TextureAxes {
            legacy: false,
            origin: Point3::new(0.0, 0.0, 0.0),
            axes: [
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ],
        }
    }
}

/// The projection of one plane: the picture's directions on it and the
/// point it is measured from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextureProjection {
    u: Vec3,
    v: Vec3,
    origin: Point3,
}

impl TextureProjection {
    /// The texture coordinate at `p` for a tile of `world_size` meters.
    pub fn uv(&self, p: Point3, world_size: [f64; 2]) -> [f64; 2] {
        let d = p - self.origin;
        [d.dot(self.u) / world_size[0], d.dot(self.v) / world_size[1]]
    }

    /// The same projection as a [`UvFrame`].
    pub fn frame(&self, world_size: [f64; 2]) -> UvFrame {
        let s = self.u * (1.0 / world_size[0]);
        let t = self.v * (1.0 / world_size[1]);
        let o = self.origin.to_vec();
        UvFrame::new(s, t, -o.dot(s), -o.dot(t))
    }

    /// Whether `other` lays a picture the same way round, wherever it
    /// starts.
    pub(crate) fn same_directions(&self, other: &TextureProjection) -> bool {
        self.u.approx_eq(other.u, SAME_DIRECTION) && self.v.approx_eq(other.v, SAME_DIRECTION)
    }
}

impl TextureAxes {
    /// The axes of an Object whose file says nothing about them: the rule
    /// files used before the axes existed, in the model's own axes.
    pub(crate) fn legacy() -> TextureAxes {
        TextureAxes {
            legacy: true,
            ..TextureAxes::default()
        }
    }

    pub(crate) fn is_legacy(&self) -> bool {
        self.legacy
    }

    /// Whether the old rule applies, the origin, and the images of X, Y, Z.
    pub(crate) fn parts(&self) -> (bool, Point3, [Vec3; 3]) {
        (self.legacy, self.origin, self.axes)
    }

    /// The projection onto a plane with unit normal `n`.
    pub fn projection(&self, n: Vec3) -> TextureProjection {
        let rule = if self.legacy {
            plane_basis
        } else {
            upright_basis
        };
        let (u, v) = if self.axes == TextureAxes::default().axes {
            rule(n)
        } else {
            let [x, y, z] = self.axes;
            let out = |d: Vec3| x * d.x + y * d.y + z * d.z;
            let (u, v) = rule(Vec3::new(n.dot(x), n.dot(y), n.dot(z)));
            (out(u), out(v))
        };
        TextureProjection {
            u,
            v,
            origin: self.origin,
        }
    }

    /// The axes after `t` has moved the Object they belong to. A turn or a
    /// reflection turns or reflects them. A plain stretch leaves them and
    /// their origin where they are; one that also turns or reflects carries
    /// the origin through the whole of `t`, like any other point.
    pub(crate) fn moved(&self, t: &Transform) -> TextureAxes {
        let m = t.to_affine();
        let linear = [
            Vec3::new(m[0], m[4], m[8]),
            Vec3::new(m[1], m[5], m[9]),
            Vec3::new(m[2], m[6], m[10]),
        ];
        let unit = TextureAxes::default().axes;
        if linear == unit {
            return TextureAxes {
                origin: t.apply_point(self.origin),
                ..*self
            }
            .settled();
        }
        let Some(turn) = nearest_orthonormal(linear) else {
            return *self;
        };
        let near = |a: &[Vec3; 3], b: &[Vec3; 3]| {
            a.iter()
                .zip(b)
                .all(|(p, q)| p.approx_eq(*q, SAME_DIRECTION))
        };
        if near(&turn, &unit) && !near(&linear, &turn) {
            return *self;
        }
        let [x, y, z] = turn;
        let turned = self.axes.map(|a| x * a.x + y * a.y + z * a.z);
        TextureAxes {
            legacy: self.legacy,
            origin: t.apply_point(self.origin),
            // Orthonormal again, so rounding never adds up over many moves.
            axes: nearest_orthonormal(turned).unwrap_or(turned),
        }
        .settled()
    }

    /// With the model's origin and axes made exact again where rounding
    /// left them a hair off, so an Object moved and moved back reads as one
    /// that never moved.
    fn settled(mut self) -> TextureAxes {
        let unit = TextureAxes::default();
        if self
            .axes
            .iter()
            .zip(&unit.axes)
            .all(|(a, b)| a.approx_eq(*b, SAME_DIRECTION))
        {
            self.axes = unit.axes;
        }
        if self.origin.approx_eq(unit.origin, SAME_DIRECTION) {
            self.origin = unit.origin;
        }
        self
    }

    /// The compact text a file holds ([`Self::parse`] reads it), or `None`
    /// for the axes an Object without the text has.
    pub(crate) fn to_text(self) -> Option<String> {
        if self == TextureAxes::legacy() {
            return None;
        }
        let mut out = serde_json::Map::new();
        if self.legacy {
            out.insert("legacy".to_string(), serde_json::json!(true));
        }
        let placed = TextureAxes {
            legacy: self.legacy,
            ..TextureAxes::default()
        };
        if self != placed {
            let list = |v: Vec3| serde_json::json!([v.x, v.y, v.z]);
            out.insert("origin".to_string(), list(self.origin.to_vec()));
            out.insert("x".to_string(), list(self.axes[0]));
            out.insert("y".to_string(), list(self.axes[1]));
            out.insert("z".to_string(), list(self.axes[2]));
        }
        Some(serde_json::Value::Object(out).to_string())
    }

    /// Reads [`Self::to_text`]'s form. `None` for anything else: another
    /// key, some of the four placement keys without the others, a value
    /// that is not finite, or axes that are not orthonormal.
    pub(crate) fn parse(raw: &str) -> Option<TextureAxes> {
        let v: serde_json::Value = serde_json::from_str(raw).ok()?;
        let obj = v.as_object()?;
        if obj
            .keys()
            .any(|k| !["legacy", "origin", "x", "y", "z"].contains(&k.as_str()))
        {
            return None;
        }
        let legacy = match obj.get("legacy") {
            Some(v) => v.as_bool()?,
            None => false,
        };
        let placed = ["origin", "x", "y", "z"].map(|k| obj.get(k));
        if placed.iter().all(Option::is_none) {
            return Some(TextureAxes {
                legacy,
                ..TextureAxes::default()
            });
        }
        let triple = |v: Option<&serde_json::Value>| -> Option<Vec3> {
            let a = v?.as_array()?;
            if a.len() != 3 {
                return None;
            }
            let v = Vec3::new(a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?);
            (v.x.is_finite() && v.y.is_finite() && v.z.is_finite()).then_some(v)
        };
        let [origin, x, y, z] = placed.map(triple);
        let (origin, axes) = (origin?, [x?, y?, z?]);
        let square = |a: Vec3, b: Vec3, want: f64| (a.dot(b) - want).abs() < 1e-6;
        let [x, y, z] = axes;
        let orthonormal = square(x, x, 1.0)
            && square(y, y, 1.0)
            && square(z, z, 1.0)
            && square(x, y, 0.0)
            && square(y, z, 0.0)
            && square(z, x, 0.0);
        orthonormal.then_some(TextureAxes {
            legacy,
            origin: Point3::new(origin.x, origin.y, origin.z),
            axes,
        })
    }
}

/// The orthonormal axes nearest to `m` (its columns): the turn, and the
/// reflection if there is one, that is left when the stretch is taken out
/// of a linear map. `None` for a map too flat to have one.
fn nearest_orthonormal(m: [Vec3; 3]) -> Option<[Vec3; 3]> {
    // Newton's iteration for the polar factor: average the map with the
    // inverse of its transpose until nothing moves.
    let mut m = m;
    for _ in 0..200 {
        let [x, y, z] = m;
        let det = x.dot(y.cross(z));
        if !det.is_finite() || det == 0.0 {
            return None;
        }
        let k = 1.0 / det;
        let next = [
            (x + y.cross(z) * k) * 0.5,
            (y + z.cross(x) * k) * 0.5,
            (z + x.cross(y) * k) * 0.5,
        ];
        let step = (0..3).fold(0.0_f64, |a, i| a.max((next[i] - m[i]).length()));
        m = next;
        if !step.is_finite() {
            return None;
        }
        if step < 1e-15 {
            break;
        }
    }
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) -> bool {
        a.approx_eq(b, 1e-12)
    }

    #[test]
    fn the_rule_is_sketchups_on_every_axis_plane() {
        let (x, y, z) = (
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        for (n, u, v) in [
            (z, x, y),
            (-z, -x, y),
            (x, y, z),
            (-x, -y, z),
            (y, -x, z),
            (-y, x, z),
        ] {
            let p = TextureAxes::default().projection(n);
            assert!(close(p.u, u) && close(p.v, v), "{n:?}: {p:?}");
        }
    }

    #[test]
    fn a_roof_has_its_picture_run_up_the_slope() {
        let n = Vec3::new(0.0, -1.0, 1.0).normalized().unwrap();
        let p = TextureAxes::default().projection(n);
        assert!(close(p.u, Vec3::new(1.0, 0.0, 0.0)));
        assert!(p.v.z > 0.7 && p.v.y > 0.7 && p.v.dot(n).abs() < 1e-12);
    }

    #[test]
    fn rigid_moves_and_reflections_carry_every_texture_coordinate() {
        let n = Vec3::new(0.3, -0.8, 0.2).normalized().unwrap();
        let on = Point3::new(1.0, 2.0, 3.0);
        for t in [
            Transform::translation(Vec3::new(4.0, -5.0, 6.0)),
            Transform::rotation(Vec3::new(1.0, 2.0, 3.0), 0.7)
                .unwrap()
                .then(&Transform::translation(Vec3::new(4.0, -5.0, 6.0))),
            Transform::reflection(Point3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 0.0)).unwrap(),
        ] {
            for axes in [TextureAxes::default(), TextureAxes::legacy()] {
                let before = axes.projection(n).uv(on, [0.5, 0.25]);
                let normal = t.apply_vector(n);
                let after = axes
                    .moved(&t)
                    .projection(normal)
                    .uv(t.apply_point(on), [0.5, 0.25]);
                assert!((before[0] - after[0]).abs() < 1e-9, "{before:?} {after:?}");
                assert!((before[1] - after[1]).abs() < 1e-9, "{before:?} {after:?}");
            }
        }
    }

    #[test]
    fn a_stretch_keeps_the_tile_size_and_the_place() {
        let axes = TextureAxes::default().moved(&Transform::translation(Vec3::new(1.0, 2.0, 3.0)));
        let stretched = axes.moved(&Transform::scale(Vec3::new(3.0, 0.5, 2.0)));
        assert_eq!(axes, stretched);
        // A stretch with a turn keeps only the turn.
        let turn = Transform::rotation(Vec3::new(0.0, 0.0, 1.0), 0.4).unwrap();
        let both = axes.moved(&Transform::uniform_scale(3.0).then(&turn));
        let only = axes.moved(&turn);
        for i in 0..3 {
            assert!(close(both.axes[i], only.axes[i]));
        }
    }

    #[test]
    fn turning_back_leaves_the_models_own_axes_exactly() {
        let turn = Transform::rotation(Vec3::new(1.0, 1.0, 0.3), 0.7).unwrap();
        let back = turn.inverse().unwrap();
        let axes = TextureAxes::legacy().moved(&turn).moved(&back);
        assert_eq!(axes, TextureAxes::legacy());
    }

    #[test]
    fn the_axes_stay_orthonormal_over_many_moves() {
        let turn = Transform::rotation(Vec3::new(1.0, 1.0, 0.3), 0.11).unwrap();
        let mut a = TextureAxes::default();
        for _ in 0..10_000 {
            a = a.moved(&turn);
        }
        let [x, y, z] = a.axes;
        for d in [
            x.length() - 1.0,
            y.length() - 1.0,
            z.length() - 1.0,
            x.dot(y),
            y.dot(z),
        ] {
            assert!(d.abs() < 1e-14, "{a:?}");
        }
    }

    #[test]
    fn the_projection_and_its_frame_agree() {
        let axes = TextureAxes::default()
            .moved(&Transform::rotation(Vec3::new(1.0, 0.0, 0.0), 0.3).unwrap())
            .moved(&Transform::translation(Vec3::new(1.0, 2.0, 3.0)));
        let p = axes.projection(Vec3::new(0.0, 1.0, 0.0));
        let at = Point3::new(4.0, 5.0, 6.0);
        let (a, b) = (p.uv(at, [0.4, 0.8]), p.frame([0.4, 0.8]).apply(at));
        assert!((a[0] - b[0]).abs() < 1e-12 && (a[1] - b[1]).abs() < 1e-12);
    }

    #[test]
    fn the_text_reads_back_and_nothing_else_does() {
        let moved = Transform::rotation(Vec3::new(1.0, 2.0, 3.0), 0.7)
            .unwrap()
            .then(&Transform::translation(Vec3::new(0.1, 0.2, 0.3)));
        assert_eq!(TextureAxes::legacy().to_text(), None);
        assert_eq!(TextureAxes::default().to_text().as_deref(), Some("{}"));
        for a in [
            TextureAxes::default(),
            TextureAxes::default().moved(&moved),
            TextureAxes::legacy().moved(&moved),
        ] {
            assert_eq!(TextureAxes::parse(&a.to_text().unwrap()), Some(a));
        }
        for bad in [
            "[]",
            "null",
            r#"{"other":1}"#,
            r#"{"legacy":1}"#,
            r#"{"origin":[0,0,0]}"#,
            r#"{"origin":[0,0],"x":[1,0,0],"y":[0,1,0],"z":[0,0,1]}"#,
            r#"{"origin":[0,0,0],"x":[2,0,0],"y":[0,1,0],"z":[0,0,1]}"#,
            r#"{"origin":[0,0,0],"x":[1,0,0],"y":[1,0,0],"z":[0,0,1]}"#,
        ] {
            assert_eq!(TextureAxes::parse(bad), None, "{bad}");
        }
    }
}
