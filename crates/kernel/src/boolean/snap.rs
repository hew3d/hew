//! Faces of the second operand that are almost, but not exactly, in the
//! plane of a face of the first ([`snap`]).
//!
//! Two faces that cross while staying within nanometers of each other are
//! neither coplanar nor cleanly crossing to the arrangement: the line where
//! they cross is known no better than rounding over the sine of the angle.
//! Before anything is arranged, such a face of the second operand is moved
//! onto the plane of the first operand's face, in the boolean's private copy
//! of the second operand, and the pair is then coplanar in fact.
//!
//! - **What moves** is a *patch*: a face with every face joined to it in one
//!   plane, so a face split by a drawn line moves whole. No face of it, nor
//!   the face it moves onto, claims a surface or belongs to a blend.
//! - **When**: the two overlap, and over the overlap their planes meet or
//!   cross and stay within [`tol::COPLANAR_SNAP`] of each other
//!   ([`Search::parting`]). Faces that stand apart, however little,
//!   are left alone.
//! - **Where to**: each corner goes to the nearest point on the planes it
//!   lies on, the new one and those of the faces around it that stay
//!   ([`place`]), so no neighbor bends.
//! - **All or nothing**: a patch with a corner that has no such point, or
//!   whose move would cost a surface or a circle its claim, stays where it
//!   was, and its pairs are answered as if it had never been looked at.

use std::collections::{BTreeMap, BTreeSet};

use tracing::info;

use super::{FacePoly, RaySolid, boxes_overlap, coplanar_planes, face_poly, loop_edges};
use crate::geom2d::{plane_axes, point_on_region};
use crate::ids::{EdgeId, FaceId, VertexId};
use crate::math::{Plane, Point3, Vec3};
use crate::sketch::CurveGeom;
use crate::tol;
use crate::topo::Object;

/// Pairs whose planes meet at this sine or more are never moved: a small
/// face can stay within the bound at a tilt that is a real one.
const SNAP_SINE: f64 = 1e-8;

/// The rounding allowed in "the planes meet over the overlap" (meters), so
/// a pair that touches along one edge of it counts.
const SNAP_MEET: f64 = 1e-12;

/// The least singular value the normals of a corner's planes may have: at
/// this floor a corner moves at most twenty times its distance to the plane.
const PLACE_FLOOR: f64 = 0.05;

/// What booleans moved in their second operands, for the callers that hold
/// segments or planes of the operand as it was. Never shown or stored: a
/// move is far below anything a person makes (`tol::MAKING`).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Snapped {
    /// Per boolean, in the order they ran, every corner moved: where it was
    /// and where it is, in the frame of the boolean's first operand.
    pub moves: Vec<Vec<(Point3, Point3)>>,
    /// The faces moved and their new planes, by the second operand's own
    /// ids: of one boolean only ([`Snapped::absorb`] leaves them behind).
    pub faces: Vec<(FaceId, Plane)>,
}

impl Snapped {
    /// Adds the moves of `other`, whose booleans ran after these.
    pub fn absorb(&mut self, other: &Snapped, to_frame: &crate::transform::Transform) {
        self.moves.extend(other.moves.iter().map(|batch| {
            batch
                .iter()
                .map(|&(p, q)| (to_frame.apply_point(p), to_frame.apply_point(q)))
                .collect()
        }));
    }

    /// The segment `(p, q)` of an operand as the booleans left it.
    pub fn follow(&self, (p, q): (Point3, Point3)) -> (Point3, Point3) {
        let end = |p: Point3| {
            self.moves.iter().fold(p, |p, batch| {
                batch
                    .iter()
                    .find(|(old, _)| old.approx_eq(p, tol::POINT_MERGE))
                    .map_or(p, |&(_, new)| new)
            })
        };
        (end(p), end(q))
    }

    /// Adds to `segments`, taken from several operands of a chain of
    /// booleans, where the moved ones went. Which operand moved is not
    /// known here, so each stays listed where it was too.
    pub fn follow_all(&self, segments: &mut Vec<(Point3, Point3)>) {
        if self.moves.is_empty() {
            return;
        }
        let moved: Vec<_> = segments
            .iter()
            .map(|&s| (s, self.follow(s)))
            .filter(|(s, t)| s != t)
            .map(|(_, t)| t)
            .collect();
        segments.extend(moved);
    }

    /// The plane the second operand's `face` was moved to, if it was.
    pub fn plane_of(&self, face: FaceId) -> Option<Plane> {
        self.faces.iter().find(|(f, _)| *f == face).map(|f| f.1)
    }
}

/// Pairs (face of the first operand, face of the second).
pub(super) type FacePairs = BTreeSet<(FaceId, FaceId)>;

/// A patch of the second operand that qualifies.
struct Patch {
    faces: Vec<FaceId>,
    /// The plane it moves onto: the first operand's face's.
    target: Plane,
    /// Every face of the first operand it qualifies against.
    partners: Vec<FaceId>,
}

/// `b` (in `a`'s frame) with every patch that qualifies and can be moved
/// cleanly on the plane of its face of `a`; what was moved; and the pairs of
/// the patches that qualified and were not.
pub(super) fn snap(a: &Object, b: Object) -> (Object, Snapped, FacePairs) {
    if a.planarity_tol > tol::PLANE_DIST || b.planarity_tol > tol::PLANE_DIST {
        return (b, Snapped::default(), FacePairs::new());
    }
    let patches = Search::new(a, &b).patches();
    if patches.is_empty() {
        return (b, Snapped::default(), FacePairs::new());
    }
    let mut plan = Plan::new(&b, &patches);
    plan.settle();
    let (staying, corners, curves) = (plan.staying, plan.corners, plan.curves);
    let pairs = |i: usize| {
        let p: &Patch = &patches[i];
        p.partners
            .iter()
            .flat_map(|&f| p.faces.iter().map(move |&g| (f, g)))
    };
    if !staying.contains(&false) {
        return (
            b,
            Snapped::default(),
            (0..patches.len()).flat_map(pairs).collect(),
        );
    }

    let mut out = b.clone();
    let mut moves = Vec::new();
    for (&v, &to) in &corners {
        let was = out.vertices[v].position;
        if was != to {
            moves.push((was, to));
            out.vertices[v].position = to;
        }
    }
    let mut faces = Vec::new();
    for (patch, _) in patches.iter().zip(&staying).filter(|&(_, &s)| !s) {
        for &g in &patch.faces {
            let plane = facing(patch.target, &out.faces[g].plane);
            out.faces[g].plane = plane;
            faces.push((g, plane));
        }
    }
    for (e, g) in curves {
        out.edges[e].curve = Some(g);
    }
    // The net: nothing above should leave the copy invalid.
    if let Err(e) = out.validate() {
        info!(target: "kernel::op", op = "boolean_snap", refused = ?e);
        return (
            b,
            Snapped::default(),
            (0..patches.len()).flat_map(pairs).collect(),
        );
    }
    info!(
        target: "kernel::op",
        op = "boolean_snap",
        faces = faces.len(),
        corners = moves.len(),
        max_move = moves.iter().map(|(p, q)| (*q - *p).length()).fold(0.0, f64::max),
        patches_left = staying.iter().filter(|&&s| s).count(),
    );
    let left = (0..patches.len())
        .filter(|&i| staying[i])
        .flat_map(pairs)
        .collect();
    let record = Snapped {
        moves: vec![moves],
        faces,
    };
    (out, record, left)
}

/// `plane` turned to face the way `like` does.
fn facing(plane: Plane, like: &Plane) -> Plane {
    if plane.normal().dot(like.normal()) >= 0.0 {
        plane
    } else {
        plane.flipped()
    }
}

// ───────────────────────────────────────────────────────────── what qualifies

/// A face, its plane and its padded box.
type NearFace = (FaceId, Plane, (Point3, Point3));

/// The search for the patches of `b` that lie almost in a plane of `a`.
struct Search<'a> {
    a: &'a Object,
    b: &'a Object,
    /// The faces of each operand the other's box reaches, with their boxes.
    near: [Vec<NearFace>; 2],
    /// The faces read so far, of `a` and of `b`.
    polys: [BTreeMap<FaceId, FacePoly>; 2],
}

impl<'a> Search<'a> {
    fn new(a: &'a Object, b: &'a Object) -> Search<'a> {
        let solids = [RaySolid::new(a), RaySolid::new(b)];
        let reach = [solids[0].bounds(), solids[1].bounds()];
        let near = [0, 1].map(|s| {
            let other = reach[1 - s];
            solids[s]
                .faces
                .iter()
                .filter(|f| other.is_some_and(|r| boxes_overlap(f.2, r)))
                .copied()
                .collect()
        });
        Search {
            a,
            b,
            near,
            polys: Default::default(),
        }
    }

    fn read(&mut self, side: usize, f: FaceId) {
        let obj = [self.a, self.b][side];
        self.polys[side]
            .entry(f)
            .or_insert_with(|| face_poly(obj, f, side as u8, 0, false));
    }

    /// Whether the pair is one the arrangement cannot take as it is: not
    /// coplanar from both sides, or coplanar with a corner of either face
    /// off the other's plane by more than the arrangement reads as on it.
    fn needs_it(&self, f: FaceId, g: FaceId) -> bool {
        let (fa, fb) = (&self.polys[0][&f], &self.polys[1][&g]);
        let strays = |x: &FacePoly, y: &FacePoly| {
            x.outer
                .iter()
                .chain(x.holes.iter().flatten())
                .any(|&p| y.plane.signed_distance(p).abs() > y.flat_tol)
        };
        !(coplanar_planes(fa, fb) && coplanar_planes(fb, fa)) || strays(fa, fb) || strays(fb, fa)
    }

    fn patches(mut self) -> Vec<Patch> {
        // The pairs near each other in place and in angle that need it, by
        // the face of `b`.
        let mut by_face: BTreeMap<FaceId, Vec<FaceId>> = BTreeMap::new();
        let near = std::mem::take(&mut self.near);
        for &(g, plane, bx) in &near[1] {
            for &(f, other, obx) in &near[0] {
                if !boxes_overlap(obx, bx)
                    || other.normal().cross(plane.normal()).length() >= SNAP_SINE
                {
                    continue;
                }
                self.read(0, f);
                self.read(1, g);
                if self.needs_it(f, g) {
                    by_face.entry(g).or_default().push(f);
                }
            }
        }

        let mut seen: BTreeSet<FaceId> = BTreeSet::new();
        let mut out = Vec::new();
        for &g in by_face.keys() {
            if seen.contains(&g) {
                continue;
            }
            let faces = self.patch_of(g);
            seen.extend(faces.iter().copied());
            let plain = |o: &Object, f: FaceId| {
                let face = &o.faces()[f];
                face.surface.is_none() && face.blend.is_none()
            };
            if !faces.iter().all(|&g| plain(self.b, g)) {
                continue;
            }
            let partners: BTreeSet<FaceId> = faces
                .iter()
                .filter_map(|g| by_face.get(g))
                .flatten()
                .copied()
                .filter(|&f| plain(self.a, f))
                .collect();
            let partings: Vec<(FaceId, f64)> = partners
                .into_iter()
                .filter_map(|f| Some((f, self.parting(f, &faces)?)))
                .collect();
            // The closest, and the first of `a` among equals.
            let Some(best) = partings
                .iter()
                .copied()
                .reduce(|best, x| if x.1 < best.1 { x } else { best })
            else {
                continue;
            };
            out.push(Patch {
                faces,
                target: self.a.faces()[best.0].plane,
                partners: partings.into_iter().map(|s| s.0).collect(),
            });
        }
        out
    }

    /// The face `g` of `b` and every face joined to it through edges whose
    /// two faces share a plane, sorted.
    fn patch_of(&mut self, g: FaceId) -> Vec<FaceId> {
        let b = self.b;
        self.read(1, g);
        let mut found = BTreeSet::from([g]);
        let mut open = vec![g];
        while let Some(g) = open.pop() {
            for l in b.face_loops(g) {
                for h in b.loop_half_edges(l) {
                    let Some(t) = b.half_edges()[h].twin else {
                        continue;
                    };
                    let next = b.loops()[b.half_edges()[t].loop_id].face;
                    if found.contains(&next) {
                        continue;
                    }
                    self.read(1, next);
                    let (x, y) = (&self.polys[1][&g], &self.polys[1][&next]);
                    if coplanar_planes(x, y) && coplanar_planes(y, x) {
                        found.insert(next);
                        open.push(next);
                    }
                }
            }
        }
        found.into_iter().collect()
    }

    /// The farthest the patch lies from the plane of `f`, over or under it,
    /// across their overlap, when they overlap, it is at most
    /// [`tol::COPLANAR_SNAP`], and the planes meet there.
    ///
    /// The overlap is read at its corners, everything seen along `f`'s
    /// normal: the corners of each face that lie on the other (its boundary
    /// included, a hole's inside not), and the points where their edges
    /// cross.
    fn parting(&self, f: FaceId, patch: &[FaceId]) -> Option<f64> {
        let fa = &self.polys[0][&f];
        let n = fa.plane.normal();
        let flat = |ring: &Vec<Point3>| -> Vec<Point3> {
            ring.iter()
                .map(|&p| p - n * fa.plane.signed_distance(p))
                .collect()
        };
        let seen = |x: &FacePoly| (flat(&x.outer), x.holes.iter().map(flat).collect::<Vec<_>>());
        let (outer, holes) = seen(fa);
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for g in patch {
            let fb = &self.polys[1][g];
            if n.cross(fb.plane.normal()).length() >= SNAP_SINE {
                return None;
            }
            let (outer_b, holes_b) = seen(fb);
            let mut points: Vec<Point3> = Vec::new();
            points.extend(
                outer_b
                    .iter()
                    .chain(holes_b.iter().flatten())
                    .filter(|&&p| point_on_region(p, &outer, &holes, n)),
            );
            points.extend(
                outer
                    .iter()
                    .chain(holes.iter().flatten())
                    .filter(|&&p| point_on_region(p, &outer_b, &holes_b, n)),
            );
            crossings((&outer, &holes), (&outer_b, &holes_b), n, &mut points);
            for p in points {
                let h = -fb.plane.signed_distance(p) / fb.plane.normal().dot(n);
                (lo, hi) = (lo.min(h), hi.max(h));
            }
        }
        let parting = hi.max(-lo);
        (lo <= hi && parting <= tol::COPLANAR_SNAP && lo <= SNAP_MEET && hi >= -SNAP_MEET)
            .then_some(parting)
    }
}

/// A face's loops, outer first.
type Loops<'a> = (&'a Vec<Point3>, &'a Vec<Vec<Point3>>);

/// Adds to `out` the points where an edge of `x` crosses one of `y`, both in
/// one plane of normal `n`. Edges along each other add none: their ends are
/// corners of one face on the other's boundary.
fn crossings(x: Loops<'_>, y: Loops<'_>, n: Vec3, out: &mut Vec<Point3>) {
    let (u, w) = plane_axes(n);
    let cross = |p: Vec3, q: Vec3| p.dot(u) * q.dot(w) - p.dot(w) * q.dot(u);
    let edges = |(outer, holes): Loops<'_>| -> Vec<(Point3, Point3)> {
        loop_edges(outer)
            .chain(holes.iter().flat_map(|h| loop_edges(h)))
            .collect()
    };
    let others = edges(y);
    for (a, b) in edges(x) {
        let d = b - a;
        for &(p, q) in &others {
            let e = q - p;
            let det = cross(d, e);
            if det.abs() <= tol::NORMALIZE_MIN_LENGTH * d.length() * e.length() {
                continue;
            }
            let r = p - a;
            let (s, t) = (cross(r, e) / det, cross(r, d) / det);
            let within = |t: f64| (0.0..=1.0).contains(&t);
            if within(s) && within(t) {
                out.push(a + d * s);
            }
        }
    }
}

// ─────────────────────────────────────────────────────────── where corners go

/// Which patches move, and what moves with them.
struct Plan<'a> {
    b: &'a Object,
    patches: &'a [Patch],
    /// The patches left where they are.
    staying: Vec<bool>,
    /// The corners of each patch.
    of_patch: Vec<BTreeSet<VertexId>>,
    /// The faces around every corner of a patch.
    around: BTreeMap<VertexId, Vec<FaceId>>,
    /// Points the object's blends are stored by.
    blend_points: Vec<Point3>,
    /// Where each corner of a moving patch goes.
    corners: BTreeMap<VertexId, Point3>,
    /// The circles that move with a patch.
    curves: BTreeMap<EdgeId, CurveGeom>,
}

impl<'a> Plan<'a> {
    fn new(b: &'a Object, patches: &'a [Patch]) -> Plan<'a> {
        let of_patch: Vec<BTreeSet<VertexId>> = patches
            .iter()
            .map(|p| {
                p.faces
                    .iter()
                    .flat_map(|&f| corners_of(b, f).map(|(v, _)| v))
                    .collect()
            })
            .collect();
        let mut around: BTreeMap<VertexId, Vec<FaceId>> =
            of_patch.iter().flatten().map(|&v| (v, vec![])).collect();
        for he in b.half_edges().values() {
            if let Some(faces) = around.get_mut(&he.origin) {
                let f = b.loops()[he.loop_id].face;
                if !faces.contains(&f) {
                    faces.push(f);
                }
            }
        }
        Plan {
            b,
            patches,
            staying: vec![false; patches.len()],
            of_patch,
            around,
            blend_points: b
                .blend_records()
                .values()
                .flat_map(|r| r.ring_points())
                .collect(),
            corners: BTreeMap::new(),
            curves: BTreeMap::new(),
        }
    }

    /// Works the patches down to the ones that all move cleanly. One left
    /// behind can strand a corner of another, so this repeats until nothing
    /// changes.
    fn settle(&mut self) {
        while self.staying.contains(&false) {
            let mut stuck = self.place_corners();
            if stuck.is_empty() {
                stuck = self.lost_claims();
            }
            if stuck.is_empty() {
                return;
            }
            for i in 0..self.patches.len() {
                if !self.of_patch[i].is_disjoint(&stuck) {
                    self.staying[i] = true;
                }
            }
        }
        self.corners.clear();
        self.curves.clear();
    }

    fn moving(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.patches.len()).filter(|&i| !self.staying[i])
    }

    /// Finds where every corner of a moving patch goes; returns the ones
    /// with nowhere to go.
    fn place_corners(&mut self) -> BTreeSet<VertexId> {
        let targets: BTreeMap<FaceId, Plane> = self
            .moving()
            .flat_map(|i| {
                let p = &self.patches[i];
                p.faces.iter().map(|&f| (f, p.target))
            })
            .collect();
        let mut stuck = BTreeSet::new();
        let mut corners = BTreeMap::new();
        let moving: BTreeSet<VertexId> = self
            .moving()
            .flat_map(|i| self.of_patch[i].iter().copied())
            .collect();
        for v in moving {
            let at = self.b.vertices()[v].position;
            let held = self
                .blend_points
                .iter()
                .any(|p| p.approx_eq(at, tol::POINT_MERGE));
            let (mut new, mut kept): (Vec<Plane>, Vec<Plane>) = (vec![], vec![]);
            for f in &self.around[&v] {
                match targets.get(f) {
                    Some(&t) => new.push(t),
                    None => kept.push(self.b.faces()[*f].plane),
                }
            }
            match place(at, &new, &kept).filter(|_| !held) {
                Some(to) => {
                    corners.insert(v, to);
                }
                None => {
                    stuck.insert(v);
                }
            }
        }
        self.corners = corners;
        stuck
    }

    fn placed(&self, v: VertexId) -> Point3 {
        self.corners
            .get(&v)
            .copied()
            .unwrap_or(self.b.vertices()[v].position)
    }

    /// Moves the circles that lie in a moving patch with it; returns the
    /// moved corners of every face whose surface claim, and every edge whose
    /// circle claim, no longer holds.
    fn lost_claims(&mut self) -> BTreeSet<VertexId> {
        let b = self.b;
        let mut lost = BTreeSet::new();
        let faces: BTreeSet<FaceId> = self
            .corners
            .keys()
            .flat_map(|v| self.around[v].iter().copied())
            .collect();
        for f in faces {
            let face = &b.faces()[f];
            let Some(claim) = face.surface else { continue };
            let corners: Vec<VertexId> = corners_of(b, f).map(|(v, _)| v).collect();
            let points: Vec<Point3> = corners.iter().map(|&v| self.placed(v)).collect();
            if !crate::surface::validate_face_claim(&claim, &face.plane, &points, b.planarity_tol) {
                lost.extend(corners.iter().filter(|&v| self.corners.contains_key(v)));
            }
        }
        let mut curves = BTreeMap::new();
        for (e, edge) in b.edges().iter() {
            let Some(mut circle) = edge.curve else {
                continue;
            };
            let Some((v, w)) = b.edge_vertex_ids(e) else {
                continue;
            };
            if !self.corners.contains_key(&v) && !self.corners.contains_key(&w) {
                continue;
            }
            let holds = |&i: &usize| self.of_patch[i].contains(&v) && self.of_patch[i].contains(&w);
            if let Some(i) = self.moving().find(holds) {
                let patch = &self.patches[i];
                let was = b.faces()[patch.faces[0]].plane;
                // A circle of a face standing on the patch, whose center is
                // elsewhere, is not the patch's to move.
                if was.signed_distance(circle.center).abs() <= tol::COPLANAR_SNAP {
                    let n = was.normal();
                    let rise = patch.target.signed_distance(circle.center);
                    circle.center = circle.center - n * (rise / patch.target.normal().dot(n));
                    curves.insert(e, circle);
                }
            }
            let ends = [self.placed(v), self.placed(w)];
            if !crate::rederive::on_circle(&circle, ends, b.planarity_tol) {
                lost.extend([v, w].iter().filter(|v| self.corners.contains_key(v)));
            }
        }
        self.curves = curves;
        lost
    }
}

/// The corners of `f`, all its loops, with their positions.
fn corners_of(o: &Object, f: FaceId) -> impl Iterator<Item = (VertexId, Point3)> + '_ {
    o.face_loops(f)
        .into_iter()
        .flat_map(|l| o.loop_half_edges(l))
        .map(|h| {
            let v = o.half_edges()[h].origin;
            (v, o.vertices()[v].position)
        })
}

/// Whether the two planes are one to the arrangement, seen at `at`.
fn one_plane(p: &Plane, q: &Plane, at: Point3) -> bool {
    let q = facing(*q, p);
    p.normal().cross(q.normal()).length() <= tol::NORMAL_DIRECTION
        && (p.signed_distance(at) - q.signed_distance(at)).abs() <= tol::PLANE_DIST
}

/// Where the corner at `at` goes: the nearest point on the planes `new` its
/// moving faces go to and `kept` its other faces stay on.
///
/// With more than three different planes, the point three of them share: the
/// new ones first, then those that meet at the widest angle. `None` when the
/// planes meet at too small an angle to fix the point, when it is off a
/// plane it should be on by more than [`tol::PLANE_DIST`], or when it is
/// farther than [`tol::TIDY_REACH`].
fn place(at: Point3, new: &[Plane], kept: &[Plane]) -> Option<Point3> {
    let mut planes: Vec<Plane> = Vec::new();
    let mut firm = 0;
    for (i, p) in new.iter().chain(kept).enumerate() {
        if !planes.iter().any(|q| one_plane(p, q, at)) {
            planes.push(*p);
            if i < new.len() {
                firm = planes.len();
            }
        }
    }
    if planes.len() > 3 {
        planes = widest_three(&planes, firm);
    }
    if !well_conditioned(&planes) {
        return None;
    }
    // Twice: the second pass takes off what the first left to rounding.
    let to = nearest_on(nearest_on(at, &planes), &planes);
    let on_all = new
        .iter()
        .chain(kept)
        .all(|p| p.signed_distance(to).abs() <= tol::PLANE_DIST);
    (on_all && (to - at).length() <= tol::TIDY_REACH).then_some(to)
}

/// Three of `planes` with the largest triple product, holding the first
/// `firm` of them (or three of those, when they are more).
fn widest_three(planes: &[Plane], firm: usize) -> Vec<Plane> {
    let n = if firm > 3 { firm } else { planes.len() };
    let mut best = (-1.0, [0, 1, 2]);
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                let held = [i, j, k].iter().filter(|&&x| x < firm).count();
                if held < firm.min(3) {
                    continue;
                }
                let [p, q, r] = [i, j, k].map(|x| planes[x].normal());
                let volume = p.dot(q.cross(r)).abs();
                if volume > best.0 {
                    best = (volume, [i, j, k]);
                }
            }
        }
    }
    best.1.map(|i| planes[i]).to_vec()
}

/// Whether the least singular value of the (one to three) normals reaches
/// [`PLACE_FLOOR`]: their Gram matrix less its square stays positive
/// definite.
fn well_conditioned(planes: &[Plane]) -> bool {
    let n: Vec<Vec3> = planes.iter().map(Plane::normal).collect();
    let d = 1.0 - PLACE_FLOOR * PLACE_FLOOR;
    match n.as_slice() {
        [_] => true,
        [a, b] => a.dot(*b).abs() <= d,
        [a, b, c] => {
            let (x, y, z) = (a.dot(*b), b.dot(*c), a.dot(*c));
            d * d - x * x >= 0.0
                && d * (d * d - y * y) - x * (x * d - y * z) + z * (x * y - d * z) >= 0.0
        }
        _ => false,
    }
}

/// The point nearest `at` on all of one to three well-conditioned planes.
fn nearest_on(at: Point3, planes: &[Plane]) -> Point3 {
    let off = |p: &Plane| -p.signed_distance(at);
    match planes {
        [p] => at + p.normal() * off(p),
        [p, q] => {
            let (m, n) = (p.normal(), q.normal());
            let u = m.cross(n);
            at + (n.cross(u) * off(p) + u.cross(m) * off(q)) / u.dot(u)
        }
        [p, q, r] => {
            let (l, m, n) = (p.normal(), q.normal(), r.normal());
            at + (m.cross(n) * off(p) + n.cross(l) * off(q) + l.cross(m) * off(r))
                / l.dot(m.cross(n))
        }
        _ => at,
    }
}
