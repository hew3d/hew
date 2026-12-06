//! Per-class analytic surface math for [`SurfaceRef`] (the true-curves
//! design): normals, signed distances, similarity mapping, the stamp-time
//! "claim holds" predicate, and the validator's per-class invariants.
//!
//! Every per-class formula lives here, so no other module matches on the
//! surface classes to do geometry; consumers call these methods.

use crate::math::{Plane, Point3, Vec3};
use crate::tol;
use crate::topo::SurfaceRef;
use crate::transform::Transform;
use crate::trig;

/// Unit vector, or `None` when `v` is too short to normalize
/// ([`tol::NORMALIZE_MIN_LENGTH`]).
fn unit(v: Vec3) -> Option<Vec3> {
    v.normalized().ok()
}

/// `p − origin` split into its axial coordinate along unit `axis` and the
/// radial (perpendicular) remainder.
fn axial_radial(p: Point3, origin: Point3, axis: Vec3) -> (f64, Vec3) {
    let d = p - origin;
    let t = d.dot(axis);
    (t, d - axis * t)
}

/// `|v| − 1` within [`tol::NORMAL_DIRECTION`].
fn is_unit(v: Vec3) -> bool {
    (v.length() - 1.0).abs() <= tol::NORMAL_DIRECTION
}

impl SurfaceRef {
    /// Stable class name for queries and the Hew API:
    /// `"cylinder" | "sphere" | "torus" | "cone"`.
    pub fn kind_name(&self) -> &'static str {
        match self {
            SurfaceRef::Cylinder { .. } => "cylinder",
            SurfaceRef::Sphere { .. } => "sphere",
            SurfaceRef::Torus { .. } => "torus",
            SurfaceRef::Cone { .. } => "cone",
        }
    }

    /// Constructor helper for surfaces of revolution swept by a circle:
    /// a [`SurfaceRef::Torus`] unless `|major| ≤ POINT_MERGE`, in which case
    /// the tube degenerates to a [`SurfaceRef::Sphere`] of radius `minor`
    /// about `center` (a zero-major torus is never constructed).
    ///
    /// `axis` is normalized here. Returns `None` for non-finite input, an
    /// axis too short to normalize, `major < −POINT_MERGE`, or
    /// `minor ≤ POINT_MERGE`.
    pub fn torus_or_sphere(
        center: Point3,
        axis: Vec3,
        major: f64,
        minor: f64,
    ) -> Option<SurfaceRef> {
        let finite = [
            center.x, center.y, center.z, axis.x, axis.y, axis.z, major, minor,
        ]
        .iter()
        .all(|c| c.is_finite());
        if !finite || major < -tol::POINT_MERGE || minor <= tol::POINT_MERGE {
            return None;
        }
        if major.abs() <= tol::POINT_MERGE {
            return Some(SurfaceRef::Sphere {
                center,
                radius: minor,
            });
        }
        let axis = unit(axis)?;
        Some(SurfaceRef::Torus {
            center,
            axis,
            major_radius: major,
            minor_radius: minor,
        })
    }

    /// The unit normal of the analytic surface at `p`, pointing away from
    /// the surface's interior (away from a cylinder's or cone's axis, a
    /// sphere's center, a torus's center circle). Direction only: callers
    /// orient it against a face plane. `p` need not lie on the surface; the
    /// normal of the nearest surface point is returned.
    ///
    /// `None` where undefined: `p` on a cylinder's or cone's axis or a torus's
    /// axis, at a sphere's center, on a torus's center circle.
    pub fn normal_at(&self, p: Point3) -> Option<Vec3> {
        match *self {
            SurfaceRef::Cylinder {
                axis_point, axis, ..
            } => unit(axial_radial(p, axis_point, axis).1),
            SurfaceRef::Sphere { center, .. } => unit(p - center),
            SurfaceRef::Torus {
                center,
                axis,
                major_radius,
                ..
            } => {
                let radial = unit(axial_radial(p, center, axis).1)?;
                let ring = center + radial * major_radius;
                unit(p - ring)
            }
            SurfaceRef::Cone {
                apex,
                axis,
                half_angle,
            } => {
                let u = unit(axial_radial(p, apex, axis).1)?;
                unit(u * trig::cos(half_angle) - axis * trig::sin(half_angle))
            }
        }
    }

    /// Signed distance from `p` to the surface: positive outside (along
    /// [`SurfaceRef::normal_at`]), negative inside. For a cone, the
    /// perpendicular distance to the generator line in `p`'s meridian plane.
    /// Used by claim verification ([`SurfaceRef::holds_on`]).
    pub fn distance(&self, p: Point3) -> f64 {
        match *self {
            SurfaceRef::Cylinder {
                axis_point,
                axis,
                radius,
            } => axial_radial(p, axis_point, axis).1.length() - radius,
            SurfaceRef::Sphere { center, radius } => (p - center).length() - radius,
            SurfaceRef::Torus {
                center,
                axis,
                major_radius,
                minor_radius,
            } => {
                let (t, radial) = axial_radial(p, center, axis);
                // Distance to the center circle: every circle point is
                // equidistant from an axis point, so the formula needs no
                // radial direction there.
                let rho = radial.length();
                ((rho - major_radius).powi(2) + t * t).sqrt() - minor_radius
            }
            SurfaceRef::Cone {
                apex,
                axis,
                half_angle,
            } => {
                let (t, radial) = axial_radial(p, apex, axis);
                radial.length() * trig::cos(half_angle) - t * trig::sin(half_angle)
            }
        }
    }

    /// The reference mapped by a similarity `t` of uniform scale `s`
    /// (map-or-drop's "map" half): points through `t.apply_point`,
    /// directions through `t.apply_vector` then normalized, lengths
    /// multiplied by `s`; a cone's half-angle is unchanged. `None` when a
    /// direction fails to normalize (the caller drops the claim).
    pub fn mapped(&self, t: &Transform, s: f64) -> Option<SurfaceRef> {
        let dir = |v: Vec3| unit(t.apply_vector(v));
        Some(match *self {
            SurfaceRef::Cylinder {
                axis_point,
                axis,
                radius,
            } => SurfaceRef::Cylinder {
                axis_point: t.apply_point(axis_point),
                axis: dir(axis)?,
                radius: radius * s,
            },
            SurfaceRef::Sphere { center, radius } => SurfaceRef::Sphere {
                center: t.apply_point(center),
                radius: radius * s,
            },
            SurfaceRef::Torus {
                center,
                axis,
                major_radius,
                minor_radius,
            } => SurfaceRef::Torus {
                center: t.apply_point(center),
                axis: dir(axis)?,
                major_radius: major_radius * s,
                minor_radius: minor_radius * s,
            },
            SurfaceRef::Cone {
                apex,
                axis,
                half_angle,
            } => SurfaceRef::Cone {
                apex: t.apply_point(apex),
                axis: dir(axis)?,
                half_angle,
            },
        })
    }

    /// The stamp-time "claim holds" predicate: every point lies on the
    /// surface within `tol` (`|distance| ≤ tol`), and the class invariants
    /// [`validate_face_claim`] checks against a face's plane hold for
    /// `plane`. Stamping code calls this before writing a claim (the strict
    /// half of map-or-drop); the validator's own check is the weaker,
    /// one-sided [`validate_face_claim`].
    pub fn holds_on(&self, points: &[Point3], plane: &Plane, tol: f64) -> bool {
        self.plane_invariants_hold(plane, tol)
            && points.iter().all(|&p| self.distance(p).abs() <= tol)
    }

    /// The class invariants that need no loop vertices: well-formed
    /// parameters and the face plane's relation to the surface
    /// (true-curves.md §3.1; fillets-chamfers.md §6.1).
    fn plane_invariants_hold(&self, plane: &Plane, tol: f64) -> bool {
        match *self {
            SurfaceRef::Cylinder {
                axis_point,
                axis,
                radius,
            } => {
                is_unit(axis)
                    && radius.is_finite()
                    && radius > tol::POINT_MERGE
                    && axis.dot(plane.normal()).abs() <= tol::NORMAL_DIRECTION
                    && plane.signed_distance(axis_point).abs() <= radius + tol
            }
            SurfaceRef::Sphere { center, radius } => {
                radius.is_finite()
                    && radius > tol::POINT_MERGE
                    && plane.signed_distance(center).abs() <= radius + tol
            }
            SurfaceRef::Torus {
                axis,
                major_radius,
                minor_radius,
                ..
            } => {
                is_unit(axis)
                    && major_radius.is_finite()
                    && minor_radius.is_finite()
                    && minor_radius > tol::POINT_MERGE
                    && major_radius > tol::POINT_MERGE
            }
            SurfaceRef::Cone {
                apex,
                axis,
                half_angle,
            } => {
                is_unit(axis)
                    && half_angle.is_finite()
                    && half_angle > 0.0
                    && half_angle < std::f64::consts::FRAC_PI_2
                    && plane.signed_distance(apex).abs() <= tol
            }
        }
    }
}

/// The validator's per-class invariants for a face claiming `claim`: the
/// weak necessary conditions every chord facet of that surface (and every
/// split sub-face of one) satisfies, true-curves.md §3.1 /
/// fillets-chamfers.md §6.1. `points` are the face's loop vertices (outer
/// and holes), `tol` the object's `planarity_tol`.
///
/// - Cylinder: unit axis; finite radius `> POINT_MERGE`; the plane parallel
///   to the axis; the plane within `radius + tol` of the axis; every vertex
///   within `radius + tol` of the axis line.
/// - Sphere: finite radius `> POINT_MERGE`; the plane within `radius + tol`
///   of the center; every vertex within `radius + tol` of the center.
/// - Torus: unit axis; finite radii, both `> POINT_MERGE`; every vertex
///   within `minor + σ(ρ) + tol` of the center circle, where `ρ` is the
///   vertex's distance from the axis and `σ(ρ) = ρ·(sec(π / MIN_CIRCLE_SEGMENTS) − 1)`
///   allows for a chord across the ring at the coarsest drawn density.
/// - Cone: unit axis; `0 < half_angle < π/2`; the plane through the apex
///   within `tol` (a facet between two generators contains both); every
///   vertex at axial coordinate `≥ −tol` and within `t·tan(half_angle) + tol`
///   of the axis.
pub(crate) fn validate_face_claim(
    claim: &SurfaceRef,
    plane: &Plane,
    points: &[Point3],
    tol: f64,
) -> bool {
    if !claim.plane_invariants_hold(plane, tol) {
        return false;
    }
    match *claim {
        SurfaceRef::Cylinder {
            axis_point,
            axis,
            radius,
        } => points
            .iter()
            .all(|&p| axial_radial(p, axis_point, axis).1.length() <= radius + tol),
        SurfaceRef::Sphere { center, radius } => points
            .iter()
            .all(|&p| (p - center).length() <= radius + tol),
        SurfaceRef::Torus {
            center,
            axis,
            major_radius,
            minor_radius,
        } => {
            // A chord across the ring at the coarsest drawn density sags
            // inward by ρ_v·(1 − cos α) from its endpoints' radius ρ_v; seen
            // from the chord point's own (smaller) radius ρ that is at most
            // ρ·(sec α − 1).
            let sag = 1.0
                / trig::cos(std::f64::consts::PI / crate::sketch::MIN_CIRCLE_SEGMENTS as f64)
                - 1.0;
            points.iter().all(|&p| {
                let (t, radial) = axial_radial(p, center, axis);
                let rho = radial.length();
                let delta = ((rho - major_radius).powi(2) + t * t).sqrt();
                delta <= minor_radius + rho * sag + tol
            })
        }
        SurfaceRef::Cone {
            apex,
            axis,
            half_angle,
        } => {
            let tan = trig::tan(half_angle);
            points.iter().all(|&p| {
                let (t, radial) = axial_radial(p, apex, axis);
                t >= -tol && radial.length() <= t * tan + tol
            })
        }
    }
}

/// The claim a merged face keeps: `survivor` when every claim in `others`
/// is [`SurfaceRef::same_claim`] with it and it passes
/// [`validate_face_claim`] on the merged face; otherwise `None`. `plane` is
/// the merged face's plane, `points` the vertices of all its loops, `tol`
/// the object's `planarity_tol`.
pub(crate) fn kept_claim(
    survivor: Option<SurfaceRef>,
    others: &[Option<SurfaceRef>],
    plane: &Plane,
    points: &[Point3],
    tol: f64,
) -> Option<SurfaceRef> {
    survivor.filter(|claim| {
        others
            .iter()
            .all(|&other| SurfaceRef::same_claim(survivor, other))
            && validate_face_claim(claim, plane, points, tol)
    })
}

/// A swept strip's rail against its strip's own turn
/// ([`Object::swept_rail_gap`]).
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RailGap {
    /// How far the strip facet's normal parts from the wall's (a chord, the
    /// larger at the rail's two ends).
    pub lean: f64,
    /// How far the strip turns from that facet to the next one in from the
    /// rail (a chord).
    pub turn: f64,
    /// Whether the turn was read one facet further in (a triangle on the
    /// rail).
    pub hop: bool,
    /// The plane normal of the facet the turn was read to.
    pub next: Vec3,
}

impl RailGap {
    /// Whether the rail reads as tangent: it leans off the wall by no more
    /// than the strip turns from one facet to the next.
    pub fn tangent(&self) -> bool {
        self.lean <= self.turn
    }
}

/// How an edge reads visually and to the Fillet tool (true-curves.md §3.3
/// rule 3). The one smoothness predicate: the tessellator, line drawings,
/// `.skp` export and edge picking all classify through
/// [`Object::edge_smoothness`] and nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeSmoothness {
    /// A real crease: drawn, flat-shaded across, pickable by Fillet.
    Hard,
    /// A facet seam of one smooth surface: both faces claim the same
    /// surface, or the edge is `soft` and is not a tangent joint.
    Seam,
    /// Two different surfaces tangent along the edge (a fillet rail, a
    /// corner patch's border, a rounded rectangle's wall-to-corner joint):
    /// the structure lines of a curved part.
    Tangent,
}

impl crate::topo::Object {
    /// Classifies `edge`; first match wins:
    ///
    /// 1. no twin (boundary) → `Hard`;
    /// 2. `crease` → `Hard`;
    /// 3. both faces claimed and the claims are `same_surface` → `Seam`;
    /// 4. at least one face claimed, and at BOTH endpoints the faces'
    ///    oriented normals agree (`|n_a − n_b| ≤ NORMAL_DIRECTION`), where an
    ///    unclaimed face's normal is its plane normal and a claimed face's is
    ///    its [`SurfaceRef::normal_at`] flipped to agree with its plane normal
    ///    (the plane normal where that is undefined), and the edge is not
    ///    `soft` or both its faces belong to one blend → `Tangent` (a blend
    ///    marks the joints inside it soft, a corner patch's border among
    ///    them, and those are still joints between two surfaces; elsewhere
    ///    a soft mark is the user's Soften and hides the edge);
    /// 5. `soft` → `Seam`;
    /// 6. both faces unclaimed (and rule 7 does not apply) → `Hard`;
    /// 7. one face is a strip of a rolling-ball fillet (`BlendKind::Fillet`,
    ///    `BlendRole::Strip`) and the other belongs to no blend, and at both
    ///    endpoints: for an unclaimed (swept) strip facet, the oriented
    ///    normals differ by at most [`tol::BLEND_RAIL_NORMAL`] and, where
    ///    the other face has no surface claim and the strip's own turn can be
    ///    read ([`Object::swept_rail_gap`]), the facet leans off the face by
    ///    no more than the strip turns from one facet to the next (where it
    ///    cannot be read off the facet, the smallest turn read off a strip
    ///    facet beside it with a rail on the same face, when there is one);
    ///    for a claimed strip, its normal and the other face's plane normal,
    ///    each without its component along the edge, differ by at most
    ///    [`tol::BLEND_CLAIMED_RAIL_NORMAL`] → `Tangent` (a fillet's rail,
    ///    where facets only approximate the tangency);
    /// 8. one face is a strip of a rolling-ball fillet with no surface claim
    ///    and the other a claimed strip of a different blend (two fillets
    ///    joined where a cut cost one facet its claim): with each normal's
    ///    along-edge part removed, at both endpoints the unclaimed facet's
    ///    normal lies between the claimed surface's oriented normal and the
    ///    next strip facet's, and leans from the former by half its strip's
    ///    turn ([`Object::swept_rail_gap`]; where that cannot be read, the
    ///    smallest turn read off a strip facet beside it with a rail on the
    ///    same surface of the other blend) within
    ///    [`tol::BLEND_CLAIMED_RAIL_NORMAL`] → `Tangent`;
    /// 9. otherwise `Hard`.
    ///
    /// Two unclaimed coplanar faces (a drawn imprint edge) stay `Hard`
    /// (decision I-20): line drawings and snapshots draw only hard edges.
    /// A stale `edge` reads `Hard`.
    pub fn edge_smoothness(&self, edge: crate::ids::EdgeId) -> EdgeSmoothness {
        let Some(e) = self.edges().get(edge) else {
            return EdgeSmoothness::Hard;
        };
        let Some(twin) = e.twin_half_edge else {
            return EdgeSmoothness::Hard;
        };
        if e.crease {
            return EdgeSmoothness::Hard;
        }
        let soft = || {
            if e.soft {
                EdgeSmoothness::Seam
            } else {
                EdgeSmoothness::Hard
            }
        };
        let face_of = |h: crate::ids::HalfEdgeId| {
            let l = self.half_edges()[h].loop_id;
            &self.faces()[self.loops()[l].face]
        };
        let (fa, fb) = (face_of(e.half_edge), face_of(twin));
        // A rolling-ball fillet's strip against a face of no blend (a face
        // of another fillet, or of a later operand's blend, is not this
        // strip's side). A swept strip's flat facets get the wide allowance,
        // a claimed strip the narrow one.
        let strip = |f: &crate::topo::Face| {
            f.blend.is_some_and(|t| {
                t.kind == crate::topo::BlendKind::Fillet && t.role == crate::topo::BlendRole::Strip
            })
        };
        let rail_strip = if strip(fa) && fb.blend.is_none() {
            Some(fa)
        } else if strip(fb) && fa.blend.is_none() {
            Some(fb)
        } else {
            None
        };
        let rail = rail_strip.is_some();
        match (fa.surface, fb.surface) {
            (Some(a), Some(b)) if a.same_surface(&b) => return EdgeSmoothness::Seam,
            (None, None) if e.soft || !rail => return soft(),
            _ => {}
        }
        let Some((p, q)) = self.edge_endpoints(edge) else {
            return soft();
        };
        let oriented = |f: &crate::topo::Face, x: Point3| -> Vec3 {
            let n = f.plane.normal();
            match f.surface.and_then(|s| s.normal_at(x)) {
                Some(a) if a.dot(n) < 0.0 => -a,
                Some(a) => a,
                None => n,
            }
        };
        let within = |x: Point3| (oriented(fa, x) - oriented(fb, x)).length();
        let agree = |bound: f64| within(p) <= bound && within(q) <= bound;
        if e.soft {
            let one_blend = fa.blend.zip(fb.blend).is_some_and(|(a, b)| a.id == b.id);
            return if one_blend && agree(tol::NORMAL_DIRECTION) {
                EdgeSmoothness::Tangent
            } else {
                EdgeSmoothness::Seam
            };
        }
        let tangent = match rail_strip {
            _ if agree(tol::NORMAL_DIRECTION) => true,
            None => {
                let l = |h: crate::ids::HalfEdgeId| self.loops()[self.half_edges()[h].loop_id].face;
                self.bare_facet_meets_claimed_strip(edge, l(e.half_edge), l(twin))
            }
            Some(s) if s.surface.is_none() => {
                let (sh, wh) = if std::ptr::eq(s, fa) {
                    (e.half_edge, twin)
                } else {
                    (twin, e.half_edge)
                };
                let face_id =
                    |h: crate::ids::HalfEdgeId| self.loops()[self.half_edges()[h].loop_id].face;
                // A rail that leans off its faceted wall by more than the
                // strip turns from one facet to the next is a crease the ball
                // rode along a seam, not a tangency the facets approximate.
                // A wall with a surface claim is smooth: it has no seam to
                // ride, and its rail keeps the wide allowance.
                //
                // A facet whose own turn cannot be read (a sliver a plane
                // cut leaves along an end face) is judged by the turn of
                // the strip facets beside it on the same face.
                let (fs, fw) = (face_id(sh), face_id(wh));
                let creased = face_of(wh).surface.is_none()
                    && match self.swept_rail_gap(fs, s.plane.normal(), edge, fw) {
                        Some(g) => !g.tangent(),
                        None => self
                            .neighbor_gap(fs, edge, |w| w == fw)
                            .is_some_and(|(g, ..)| {
                                self.leans_past(s.plane.normal(), edge, fw, g.turn)
                            }),
                    };
                !creased && agree(tol::BLEND_RAIL_NORMAL)
            }
            Some(s) => {
                // Across the edge: the claimed strip against the neighbor's
                // facet plane, each normal with its along-edge part removed.
                let side = if std::ptr::eq(s, fa) { fb } else { fa };
                let Ok(d) = (q - p).normalized() else {
                    return EdgeSmoothness::Hard;
                };
                let across = |v: Vec3| (v - d * v.dot(d)).normalized();
                let meets = |x: Point3| match (across(oriented(s, x)), across(side.plane.normal()))
                {
                    (Ok(a), Ok(b)) => (a - b).length() <= tol::BLEND_CLAIMED_RAIL_NORMAL,
                    _ => false,
                };
                meets(p) && meets(q)
            }
        };
        if tangent {
            EdgeSmoothness::Tangent
        } else {
            EdgeSmoothness::Hard
        }
    }

    /// Whether `edge`, between faces `a` and `b`, is a joint of two
    /// fillets where one side has lost its claim (a strip facet a cut gave a
    /// corner off its surface) and still reads tangent. Each normal is taken
    /// without its component along the edge. A flat facet of a strip tangent
    /// to the other fillet's surface is a chord of its own strip, so at both
    /// ends its normal lies between that surface's and the next strip
    /// facet's, and leans off the surface by half the strip's turn, within
    /// [`tol::BLEND_CLAIMED_RAIL_NORMAL`]. `false` for any other pair of
    /// faces, and where no turn can be read.
    fn bare_facet_meets_claimed_strip(
        &self,
        edge: crate::ids::EdgeId,
        a: crate::ids::FaceId,
        b: crate::ids::FaceId,
    ) -> bool {
        let (bare, claimed) = if self.faces()[a].surface.is_none() {
            (a, b)
        } else {
            (b, a)
        };
        let (f, other) = (&self.faces()[bare], &self.faces()[claimed]);
        let (Some(tag), Some(across)) = (f.blend, other.blend) else {
            return false;
        };
        let strips = tag.id != across.id
            && tag.kind == crate::topo::BlendKind::Fillet
            && tag.role == crate::topo::BlendRole::Strip
            && across.role == crate::topo::BlendRole::Strip;
        let (true, None, Some(surface)) = (strips, f.surface, other.surface) else {
            return false;
        };
        let n = f.plane.normal();
        let (g, of, rail) = match self.swept_rail_gap(bare, n, edge, claimed) {
            Some(g) => (g, bare, edge),
            None => {
                // The facet's own turn cannot be read (a sliver the cut
                // leaves): borrowed from a facet beside it with a rail on
                // the same surface of the other fillet.
                let same_wall = |w: crate::ids::FaceId| {
                    let w = &self.faces()[w];
                    w.blend.is_some_and(|t| t.id == across.id)
                        && w.surface.is_some_and(|s| s.same_surface(&surface))
                };
                let Some(found) = self.neighbor_gap(bare, edge, same_wall) else {
                    return false;
                };
                found
            }
        };
        let flat = |v: Vec3, along: crate::ids::EdgeId| {
            let (p, q) = self.edge_endpoints(along)?;
            let d = unit(q - p)?;
            unit(v - d * v.dot(d))
        };
        // The turn is that of the facet it was read from, across its own rail.
        let own = flat(self.faces()[of].plane.normal(), rail);
        let (Some(own), Some(next)) = (own, flat(g.next, rail)) else {
            return false;
        };
        let half_turn = (next - own).length() / 2.0;
        let (Some((p, q)), Some(n), Some(m)) =
            (self.edge_endpoints(edge), flat(n, edge), flat(g.next, edge))
        else {
            return false;
        };
        [p, q].into_iter().all(|x| {
            self.oriented_normal(claimed, x)
                .and_then(|a| flat(a, edge))
                .is_some_and(|a| {
                    (a - n).dot(m - n) <= 0.0
                        && ((a - n).length() - half_turn).abs() <= tol::BLEND_CLAIMED_RAIL_NORMAL
                })
        })
    }

    /// How a swept strip's rail `rail`, between its facet `f` (taken with
    /// normal `n`) and `wall`, leans against the strip's own turn: the
    /// reading the kernel's smoothness and the curves scoreboard both judge
    /// a swept rail by, so the two cannot disagree on where tangency ends.
    ///
    /// The turn is the smallest gap (a chord) between `n` and the plane
    /// normal of a facet of the same strip across an edge of `f` that
    /// touches neither end of `rail`; where `f` has none (a triangle, every
    /// edge of which touches the rail), the same taken one facet on, through
    /// each facet of the strip beside `f` that has no rail of its own. The
    /// lean is the larger gap (a chord), at the rail's two ends, between `n`
    /// and `wall`'s oriented normal. `None` when no turn can be read: a strip
    /// of one segment, or no strip at all.
    ///
    /// The kernel reads a rail Hard by lean against turn only on a wall
    /// without a surface claim; a rail on a claimed wall keeps the
    /// [`tol::BLEND_RAIL_NORMAL`] rule. The curves scoreboard judges every
    /// rail by lean against turn, so on a claimed wall the two disagree where
    /// the lean lies past the turn but within `BLEND_RAIL_NORMAL` (the kernel
    /// reads it tangent, the scoreboard wrong), and where it lies within the
    /// turn but past `BLEND_RAIL_NORMAL` (the kernel hard, the scoreboard
    /// tangent).
    #[doc(hidden)]
    pub fn swept_rail_gap(
        &self,
        f: crate::ids::FaceId,
        n: Vec3,
        rail: crate::ids::EdgeId,
        wall: crate::ids::FaceId,
    ) -> Option<RailGap> {
        let hes = self.half_edges();
        let dest = |h: crate::ids::HalfEdgeId| hes[hes[h].next].origin;
        let rh = self.edges().get(rail)?.half_edge;
        let ends = [hes[rh].origin, dest(rh)];
        let tag = self.faces().get(f)?.blend?;
        let face_of = |h: crate::ids::HalfEdgeId| self.loops()[hes[h].loop_id].face;
        let strip = |g: crate::ids::FaceId| {
            self.faces()[g]
                .blend
                .is_some_and(|b| b.id == tag.id && b.role == crate::topo::BlendRole::Strip)
        };
        // The faces across each edge of `g`, with whether the edge touches
        // the rail's ends.
        let across = |g: crate::ids::FaceId| -> Vec<(crate::ids::FaceId, bool)> {
            self.loop_half_edges(self.faces()[g].outer_loop)
                .filter_map(|h| {
                    let twin = hes[h].twin?;
                    let touches = [hes[h].origin, dest(h)].iter().any(|v| ends.contains(v));
                    Some((face_of(twin), touches))
                })
                .collect()
        };
        let smallest = |c: &mut dyn Iterator<Item = crate::ids::FaceId>| {
            c.map(|g| {
                let m = self.faces()[g].plane.normal();
                ((m - n).length(), m)
            })
            .reduce(|a, b| if b.0 < a.0 { b } else { a })
        };
        let direct = smallest(
            &mut across(f)
                .into_iter()
                .filter(|&(g, touches)| !touches && strip(g))
                .map(|(g, _)| g),
        );
        let (turn, hop, next) = match direct {
            Some((t, m)) => (t, false, m),
            None => {
                let mut hop = Vec::new();
                for (g, _) in across(f) {
                    if !strip(g)
                        || across(g)
                            .iter()
                            .any(|&(w, _)| self.faces()[w].blend.is_none())
                    {
                        continue;
                    }
                    hop.extend(
                        across(g)
                            .into_iter()
                            .filter(|&(h, touches)| !touches && h != f && strip(h))
                            .map(|(h, _)| h),
                    );
                }
                let (t, m) = smallest(&mut hop.into_iter())?;
                (t, true, m)
            }
        };
        let lean = ends
            .into_iter()
            .filter_map(|v| {
                let x = self.vertices().get(v)?.position;
                Some((self.oriented_normal(wall, x)? - n).length())
            })
            .fold(0.0, f64::max);
        Some(RailGap {
            lean,
            turn,
            hop,
            next,
        })
    }

    /// The strip's turn at the facets beside strip facet `f`: those across
    /// an edge of `f` that touches an end of `rail`, of the same strip, with
    /// a rail of their own on a face `is_wall` accepts whose turn can be read
    /// ([`Object::swept_rail_gap`]). The gap with the smallest such turn, so
    /// a doubtful rail reads a crease, with the facet and rail it was read
    /// at. `None` when no neighbor's turn can be read.
    fn neighbor_gap(
        &self,
        f: crate::ids::FaceId,
        rail: crate::ids::EdgeId,
        is_wall: impl Fn(crate::ids::FaceId) -> bool,
    ) -> Option<(RailGap, crate::ids::FaceId, crate::ids::EdgeId)> {
        let hes = self.half_edges();
        let dest = |h: crate::ids::HalfEdgeId| hes[hes[h].next].origin;
        let face_of = |h: crate::ids::HalfEdgeId| self.loops()[hes[h].loop_id].face;
        let e = self.edges().get(rail)?;
        let ends = [hes[e.half_edge].origin, dest(e.half_edge)];
        let tag = self.faces().get(f)?.blend?;
        let same_strip = |g: crate::ids::FaceId| {
            self.faces()[g]
                .blend
                .is_some_and(|b| b.id == tag.id && b.role == crate::topo::BlendRole::Strip)
        };
        let mut best: Option<(RailGap, crate::ids::FaceId, crate::ids::EdgeId)> = None;
        for h in self.loop_half_edges(self.faces()[f].outer_loop) {
            if hes[h].edge == rail || ![hes[h].origin, dest(h)].iter().any(|v| ends.contains(v)) {
                continue;
            }
            let Some(twin) = hes[h].twin else {
                continue;
            };
            let g = face_of(twin);
            if g == f || !same_strip(g) {
                continue;
            }
            let gn = self.faces()[g].plane.normal();
            for k in self.loop_half_edges(self.faces()[g].outer_loop) {
                let Some(kt) = hes[k].twin else {
                    continue;
                };
                let wall = face_of(kt);
                if !is_wall(wall) {
                    continue;
                }
                if let Some(gap) = self.swept_rail_gap(g, gn, hes[k].edge, wall)
                    && best.is_none_or(|(b, ..)| gap.turn < b.turn)
                {
                    best = Some((gap, g, hes[k].edge));
                }
            }
        }
        best
    }

    /// Whether the normal `n` parts from `wall`'s oriented normal by more
    /// than `turn` (a chord) at either end of `rail`.
    fn leans_past(
        &self,
        n: Vec3,
        rail: crate::ids::EdgeId,
        wall: crate::ids::FaceId,
        turn: f64,
    ) -> bool {
        self.edge_endpoints(rail).is_some_and(|(p, q)| {
            [p, q].into_iter().any(|x| {
                self.oriented_normal(wall, x)
                    .is_some_and(|w| (w - n).length() > turn)
            })
        })
    }

    /// The shading normal of `face` at point `p` of its own boundary: its
    /// claim's normal there, turned to the side the face's plane faces, or
    /// the plane normal when it has no claim.
    pub(crate) fn oriented_normal(&self, face: crate::ids::FaceId, p: Point3) -> Option<Vec3> {
        let f = self.faces().get(face)?;
        let n = f.plane.normal();
        Some(match f.surface.and_then(|s| s.normal_at(p)) {
            Some(a) if a.dot(n) < 0.0 => -a,
            Some(a) => a,
            None => n,
        })
    }

    /// Smooth shading normals for the corners of a blend face (a strip, a
    /// corner or a runout facet): `(position, normal)` for each distinct
    /// corner of `face` whose normal is not simply the face's own. Pure;
    /// normals only, never a vertex moved. Empty for a face of no blend.
    ///
    /// At a corner, the fan of faces around the vertex is walked outward
    /// from `face` across every edge that is not a `crease` and whose two
    /// faces carry the same blend (the strip's facets along and across, a
    /// corner's sphere fan, two strips meeting in a ridge at a rim-only
    /// corner). Where the fan stops at an edge to a face of no blend that
    /// is not [`EdgeSmoothness::Hard`] (a rail, tangent to the strip), that
    /// face's true normal at the corner is an anchor. With anchors the
    /// normal is their mean, so a swept strip's rail shades exactly as the
    /// face it meets; otherwise it is the mean of the fan's normals. An edge
    /// the fan does not cross and no anchor reads (a cut through the fillet,
    /// a strip's end cap, a seam to another blend) stays a crease: the faces
    /// on either side shade apart.
    pub fn blend_shading_normals(&self, face: crate::ids::FaceId) -> Vec<(Point3, Vec3)> {
        let Some(f) = self.faces().get(face) else {
            return Vec::new();
        };
        let Some(tag) = f.blend else {
            return Vec::new();
        };
        let hes = self.half_edges();
        let face_of = |h: crate::ids::HalfEdgeId| self.loops()[hes[h].loop_id].face;
        // Crossing `edge` from this fan: `Some(true)` to walk on, `Some(false)`
        // for an anchor, `None` for a crease.
        let across = |edge: crate::ids::EdgeId, other: crate::ids::FaceId| -> Option<bool> {
            let e = self.edges().get(edge)?;
            if e.crease {
                return None;
            }
            match self.faces().get(other)?.blend {
                Some(t) if t.id == tag.id => Some(true),
                Some(_) => None,
                None => (self.edge_smoothness(edge) != EdgeSmoothness::Hard).then_some(false),
            }
        };
        let mut out: Vec<(Point3, Vec3)> = Vec::new();
        let mut loops = vec![f.outer_loop];
        loops.extend(f.inner_loops.iter().copied());
        for l in loops {
            let first = self.loops()[l].first_half_edge;
            let mut h0 = first;
            loop {
                let v = self.vertices()[hes[h0].origin].position;
                let mut sum = self
                    .oriented_normal(face, v)
                    .unwrap_or(Vec3::new(0.0, 0.0, 0.0));
                let mut anchors = Vec3::new(0.0, 0.0, 0.0);
                let mut count = 1usize;
                let mut anchored = 0usize;
                // Forward around the vertex, across the outgoing edge; then
                // backward, across the incoming one. The fan's own faces are
                // bounded by the slot count, a guard against a bad twin.
                let limit = self.faces().len() + 2;
                let mut closed = false;
                for backward in [false, true] {
                    if closed {
                        break;
                    }
                    let mut cur = h0;
                    for _ in 0..limit {
                        let step = if backward { hes[cur].prev } else { cur };
                        let Some(twin) = hes[step].twin else { break };
                        let other = face_of(twin);
                        match across(hes[step].edge, other) {
                            Some(true) => {
                                cur = if backward { twin } else { hes[twin].next };
                                if cur == h0 {
                                    closed = true;
                                    break;
                                }
                                if let Some(n) = self.oriented_normal(face_of(cur), v) {
                                    sum = sum + n;
                                    count += 1;
                                }
                            }
                            Some(false) => {
                                if let Some(n) = self.oriented_normal(other, v) {
                                    anchors = anchors + n;
                                    anchored += 1;
                                }
                                break;
                            }
                            None => break,
                        }
                    }
                }
                let pick = if anchored > 0 {
                    Some(anchors)
                } else if count > 1 {
                    Some(sum)
                } else {
                    None
                };
                if let Some(n) = pick.and_then(unit) {
                    out.push((v, n));
                }
                h0 = hes[h0].next;
                if h0 == first {
                    break;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cylinder(axis_point: Point3, radius: f64) -> SurfaceRef {
        SurfaceRef::Cylinder {
            axis_point,
            axis: Vec3::new(0.0, 0.0, 1.0),
            radius,
        }
    }

    /// The chord facet of the unit cylinder about +Z between the angles
    /// `∓half`, from `z = 0` to `z = 1`, and its plane.
    fn facet() -> (Plane, Vec<Point3>) {
        let half = std::f64::consts::PI / 8.0;
        let (c, s) = (trig::cos(half), trig::sin(half));
        let points = vec![
            Point3::new(c, -s, 0.0),
            Point3::new(c, s, 0.0),
            Point3::new(c, s, 1.0),
            Point3::new(c, -s, 1.0),
        ];
        let plane = Plane::from_polygon(&points).expect("facet plane");
        (plane, points)
    }

    #[test]
    fn kept_claim_keeps_the_survivor_only_where_every_claim_and_vertex_agree() {
        let tol = tol::PLANE_DIST;
        let (plane, points) = facet();
        let own = cylinder(Point3::ORIGIN, 1.0);
        let shifted = cylinder(Point3::new(0.0, 0.0, 0.7), 1.0);
        let wider = cylinder(Point3::ORIGIN, 1.5);
        assert_ne!(own, shifted, "the pair differs bit for bit");
        assert!(own.same_surface(&shifted), "and is one wall");
        assert!(!own.same_surface(&wider));
        for claim in [own, shifted, wider] {
            assert!(validate_face_claim(&claim, &plane, &points, tol));
        }

        // A claim of another wall among the others drops the claim.
        assert_eq!(
            kept_claim(Some(own), &[Some(wider)], &plane, &points, tol),
            None,
            "one other claim is a different wall"
        );
        assert_eq!(
            kept_claim(Some(own), &[Some(own), Some(wider)], &plane, &points, tol),
            None,
            "one claim of several is a different wall"
        );

        // `None` follows `same_claim`: it agrees with `None` only.
        assert_eq!(kept_claim(None, &[None], &plane, &points, tol), None);
        assert_eq!(kept_claim(None, &[Some(own)], &plane, &points, tol), None);
        assert_eq!(kept_claim(Some(own), &[None], &plane, &points, tol), None);

        // The same wall, every vertex satisfying the survivor: the
        // survivor's own claim, unchanged, whichever of the two it is.
        assert_eq!(
            kept_claim(Some(own), &[Some(shifted)], &plane, &points, tol),
            Some(own),
            "same-wall claims that differ in axis point keep the survivor's"
        );
        assert_eq!(
            kept_claim(Some(shifted), &[Some(own)], &plane, &points, tol),
            Some(shifted),
            "the survivor's own bits, not the other's"
        );

        // A vertex of the merged face outside the survivor's cylinder by
        // more than the tolerance drops the claim, same wall or not.
        let mut outside = points.clone();
        outside[1] = Point3::new(points[1].x, 0.6, 0.0);
        assert!(!validate_face_claim(&own, &plane, &outside, tol));
        for other in [own, shifted] {
            assert_eq!(
                kept_claim(Some(own), &[Some(other)], &plane, &outside, tol),
                None,
                "the survivor no longer holds on the merged face"
            );
        }
    }

    /// `same_surface` is not symmetric at the edge of the point tolerance:
    /// it measures the other's axis point against this axis line. Here
    /// `b`'s axis point lies on `a`'s axis line, but `a`'s axis point is
    /// about 3e-5 off `b`'s axis line, outside `POINT_MERGE` though `b`'s
    /// direction is within `NORMAL_DIRECTION` of `a`'s. The comparison order
    /// that `kept_claim` uses (`same_claim(survivor, other)`) decides the
    /// merge.
    #[test]
    fn kept_claim_compares_the_survivor_against_the_other_in_that_order() {
        let tol = tol::PLANE_DIST;
        let tilt = 3e-5;
        let a = cylinder(Point3::ORIGIN, 1.0);
        let b = SurfaceRef::Cylinder {
            axis_point: Point3::new(0.0, 0.0, 1.0),
            axis: Vec3::new(trig::sin(tilt), 0.0, trig::cos(tilt)),
            radius: 1.0,
        };
        assert!(a.same_surface(&b), "b's axis point is on a's axis line");
        assert!(!b.same_surface(&a), "a's axis point is off b's axis line");

        // Facet points at x = ±1, y = 0, on z = 1 and z = 1 − 1e-6. The
        // plane y = 0 is parallel to both axes, which lie in the xz plane,
        // and the points sit on a's cylinder and within the planarity
        // tolerance of b's (the lower row is close to z = 1, where the
        // tilt moves b's surface least).
        let (top, low) = (1.0, 1.0 - 1e-6);
        let points = vec![
            Point3::new(1.0, 0.0, top),
            Point3::new(-1.0, 0.0, top),
            Point3::new(-1.0, 0.0, low),
            Point3::new(1.0, 0.0, low),
        ];
        let plane = Plane::from_polygon(&points).expect("facet plane");
        assert!(a.holds_on(&points, &plane, tol));
        assert!(b.holds_on(&points, &plane, tol));

        assert_eq!(
            kept_claim(Some(a), &[Some(b)], &plane, &points, tol),
            Some(a),
            "a's claim is the survivor, and b's wall is a's wall"
        );
        assert_eq!(
            kept_claim(Some(b), &[Some(a)], &plane, &points, tol),
            None,
            "b's claim is not the survivor's wall: a's axis point is off b's line"
        );
    }
}
