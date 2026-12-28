//! Stored blend restoration (true-curves.md §3.2, decision D-111): a blend
//! records what it replaced when it is made, so Remove, Resize and the
//! corner re-solve replay stored geometry instead of re-deriving the sharp
//! corner from the planes around the blend. The derivation
//! ([`super::restore`]) stays as the fallback for blends saved before
//! records existed.
//!
//! A record holds, for every face the blend trimmed into one piece, the
//! loop it left and the loop it replaced; every other face it replaced
//! (consumed whole, or cut into several pieces as a swept blend cuts the
//! facets it rolls across) as it was, with the untagged pieces it left of
//! them; the marks of every edge it removed; and the blend's own spec with
//! its edges as segments (decision D-228). Replaying it splices the
//! replaced loops back into the faces beside the blend's own, so an edit
//! elsewhere on such a face (a pocket pushed into it later) survives, and
//! swaps the pieces for the faces they were cut from. A later blend that
//! ran into this one is taken off with it and put back on the restored geometry, so a fillet under a later
//! fillet stays editable. A record that no longer fits the object (a
//! Push/Pull or a boolean through the blend's region) is not applied: the
//! edit falls back to the derivation, and refuses when that fails too. It
//! never edits wrongly, because the patch it builds is validated like any
//! other.

use std::collections::{BTreeMap, BTreeSet};

use super::chain::build_chains;
use super::classify::{EdgeInfo, EdgeKind, classify, info_for};
use super::edit::{CentroidGrid, EdgeCells, carried_handles, chain_length, chain_start};
use super::{
    BlendError, BlendProfile, BlendSpec, BlendStops, CornerStyle, RadiusHandle, Sided, Sides,
};
use crate::ids::{EdgeId, FaceId, VertexId};
use crate::math::{Plane, Point3};
use crate::patch::{EdgeMeta, PVert, PatchFace, PolyPatch};
use crate::tol;
use crate::topo::{BlendId, FaceAttrs, Object, WatertightState};
use crate::transform::Transform;

const PM: f64 = tol::POINT_MERGE;

/// The blend as it was asked for, with its edges as segments so they can be
/// found again on restored geometry.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredSpec {
    /// The two ends of each edge the blend was built on: the edges it was
    /// asked for and any its build reached by following them. The edges
    /// the person picked are [`StoredSpec::pick`].
    pub edges: Vec<(Point3, Point3)>,
    /// The cross-section.
    pub profile: BlendProfile,
    /// The plane of side A's face, where the blend named one. A profile
    /// with two distinct sides (an asymmetric chamfer, a custom
    /// cross-section) records the side A it was built with.
    pub primary: Option<Plane>,
    /// For a profile with two distinct sides, side A of each entry of
    /// `edges`: true where it is the face whose boundary runs the segment
    /// from its first point to its second, false where it is the other
    /// face. Winding is geometry, so this holds whatever the restored
    /// edges' numbers and storage. `None` for a mirror-image profile and
    /// for a record read without sides; such a record takes side A from
    /// `primary`, then from the edges' half-edges.
    pub(crate) sides: Option<Vec<bool>>,
    /// How three-way corners are built.
    pub corners: CornerStyle,
    /// Stopped blends: distances from each chain end.
    pub stops: Option<BlendStops>,
    /// Variable radius handles.
    pub handles: Vec<RadiusHandle>,
    /// The pick the spec was made with, as segments. `None` for a blend with
    /// no pick, and for every record written before picks were stored.
    pub pick: Option<StoredPick>,
}

/// The pick of a stored blend: its picked edges as segments, so they can be
/// found again on restored geometry. Edge ids do not survive a reload, so
/// the record keeps the segments instead.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredPick {
    /// Edges picked with following on, each as its two ends.
    pub follow: Vec<(Point3, Point3)>,
    /// Edges picked exactly, each as its two ends.
    pub exact: Vec<(Point3, Point3)>,
}

impl StoredPick {
    /// What a fresh blend's record stores of `spec.pick` on `obj`, the
    /// object the spec is applied to (D4 of the picked-edges design): ids
    /// outside `spec.edges` are ignored; a followed edge whose tangent run
    /// lies wholly inside `spec.edges` is stored as followed; one whose run
    /// the caller cut short stores the edges of its run inside `spec.edges`
    /// as exact, so following again never lengthens what the person saw; an
    /// exact edge is stored as exact. `None` without a pick, or where no
    /// picked id is inside `spec.edges`. `None` too where a followed edge's
    /// click takes another chain than its tangent run (an imported mesh's
    /// seam, [`Object::picked_edge`]): following again would ask for less
    /// than the click did, so the blend is rebuilt from its edges.
    pub(crate) fn of(obj: &Object, spec: &BlendSpec) -> Option<StoredPick> {
        let pick = spec.pick.as_ref()?;
        let inside: BTreeSet<EdgeId> = spec.edges.iter().copied().collect();
        let runs: Vec<(EdgeId, Vec<EdgeId>)> = pick
            .follow
            .iter()
            .filter(|e| inside.contains(e))
            .map(|&e| (e, obj.logical_edge(e, true)))
            .collect();
        for (e, run) in &runs {
            let click: BTreeSet<EdgeId> = obj.picked_edge(*e, true).into_iter().collect();
            if click != run.iter().copied().collect::<BTreeSet<EdgeId>>() {
                return None;
            }
        }
        let mut follow: Vec<EdgeId> = Vec::new();
        let mut exact: Vec<EdgeId> = Vec::new();
        for (e, run) in runs {
            if run.iter().all(|x| inside.contains(x)) {
                if !follow.contains(&e) {
                    follow.push(e);
                }
            } else {
                for x in std::iter::once(e).chain(run) {
                    if inside.contains(&x) && !exact.contains(&x) {
                        exact.push(x);
                    }
                }
            }
        }
        for &e in pick.exact.iter().filter(|e| inside.contains(e)) {
            if !exact.contains(&e) {
                exact.push(e);
            }
        }
        let segs = |es: &[EdgeId]| -> Option<Vec<(Point3, Point3)>> {
            es.iter().map(|&e| obj.edge_endpoints(e)).collect()
        };
        let out = StoredPick {
            follow: segs(&follow)?,
            exact: segs(&exact)?,
        };
        (!out.follow.is_empty() || !out.exact.is_empty()).then_some(out)
    }

    /// The edges of `obj` along the followed and along the exact segments,
    /// each list in segment order without repeats. A segment no edge lies
    /// along finds none and is skipped.
    pub(crate) fn locate(&self, obj: &Object) -> (Vec<EdgeId>, Vec<EdgeId>) {
        let all: Vec<(Point3, Point3)> = self.follow.iter().chain(&self.exact).copied().collect();
        let cells = EdgeCells::new(obj, &all);
        let mut seen: BTreeSet<EdgeId> = BTreeSet::new();
        let mut along = |segs: &[(Point3, Point3)]| -> Vec<EdgeId> {
            let mut out = Vec::new();
            for &seg in segs {
                for e in cells.edges_on(seg) {
                    if seen.insert(e) {
                        out.push(e);
                    }
                }
            }
            out
        };
        let exact = along(&self.exact);
        let follow = along(&self.follow);
        (follow, exact)
    }

    /// Both picks as one: the union of their segments (a corner re-solve
    /// merging two blends of one profile). `None` only when both are.
    pub(crate) fn union(a: Option<&StoredPick>, b: Option<&StoredPick>) -> Option<StoredPick> {
        let mut out = match (a, b) {
            (None, None) => return None,
            (Some(x), None) | (None, Some(x)) => return Some(x.clone()),
            (Some(x), Some(_)) => x.clone(),
        };
        let y = b.expect("both picks");
        let same = |p: &(Point3, Point3), q: &(Point3, Point3)| {
            (p.0.approx_eq(q.0, PM) && p.1.approx_eq(q.1, PM))
                || (p.0.approx_eq(q.1, PM) && p.1.approx_eq(q.0, PM))
        };
        for s in &y.follow {
            if !out.follow.iter().any(|t| same(s, t)) {
                out.follow.push(*s);
            }
        }
        for s in &y.exact {
            if !out.exact.iter().any(|t| same(s, t)) {
                out.exact.push(*s);
            }
        }
        Some(out)
    }

    fn transformed(&self, t: &Transform) -> StoredPick {
        let map = |segs: &[(Point3, Point3)]| {
            segs.iter()
                .map(|&(a, b)| (t.apply_point(a), t.apply_point(b)))
                .collect()
        };
        StoredPick {
            follow: map(&self.follow),
            exact: map(&self.exact),
        }
    }
}

/// One loop of a face the blend trimmed: the ring it left and the ring it
/// replaced.
#[derive(Debug, Clone, PartialEq)]
pub struct LoopEdit {
    /// The loop as the blend left it.
    pub after: Vec<Point3>,
    /// The loop as it was.
    pub before: Vec<Point3>,
}

/// A face the blend consumed whole.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredFace {
    /// The outer loop.
    pub outer: Vec<Point3>,
    /// The hole loops.
    pub holes: Vec<Vec<Point3>>,
    /// Material, back material, UV frame, surface claim, blend tag. The
    /// attribute slot is always [`crate::topo::AttrSlot::NONE`]: a slot
    /// names a dictionary in one Object's table only, so the dictionary
    /// itself is `dict`.
    pub attrs: FaceAttrs,
    /// The face's attribute dictionary (empty = none), by value, so the
    /// record means the same in any Object and through a file.
    pub dict: crate::attr::AttrDict,
}

/// The marks of an edge the blend removed.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredMark {
    /// One end.
    pub a: Point3,
    /// The other end.
    pub b: Point3,
    /// Its soft and crease flags and its circle and polygon claims.
    pub meta: EdgeMeta,
}

/// What one blend replaced on its object.
#[derive(Debug, Clone, PartialEq)]
pub struct BlendRecord {
    /// The order the object's blends were made in: a later blend has a
    /// larger `seq` than every blend it could have run into.
    pub seq: u32,
    /// The blend's spec.
    pub spec: StoredSpec,
    /// The loops the blend trimmed.
    pub trimmed: Vec<LoopEdit>,
    /// The faces the blend replaced other than through `trimmed`: consumed
    /// whole, or cut into the `pieces`.
    pub consumed: Vec<StoredFace>,
    /// The untagged faces the blend left that replay takes away whole: the
    /// pieces of a face it cut into several (or whose loops it changed in
    /// number), each as its rings, outer first.
    pub pieces: Vec<Vec<Vec<Point3>>>,
    /// The marks of the edges the blend removed.
    pub marks: Vec<StoredMark>,
}

/// A later blend taken off ahead of the one being restored, to be put back
/// on the restored geometry.
#[derive(Debug, Clone)]
pub(crate) struct Dependent {
    pub id: BlendId,
    pub seq: u32,
    pub spec: StoredSpec,
}

/// A blend taken off by its record.
pub(crate) struct Replayed {
    /// The object without the blend.
    pub object: Object,
    /// The blend's spec, its edges located in `object`.
    pub spec: Sided,
    /// The faces the blend had trimmed → their restored ids.
    pub face_map: BTreeMap<FaceId, FaceId>,
}

/// A blend taken off by its record, with every later blend that stood in
/// the way taken off too.
pub(crate) struct Unwound {
    /// The object without the blend and without `dependents`.
    pub object: Object,
    /// The blend's spec, its edges located in `object`.
    pub spec: Sided,
    /// The later blends taken off, earliest first.
    pub dependents: Vec<Dependent>,
    /// Faces of the original object re-added along the way → their ids in
    /// `object`.
    pub face_map: BTreeMap<FaceId, FaceId>,
}

/// `first` then `second`, as one map from the earliest ids to the latest.
fn compose(
    first: &BTreeMap<FaceId, FaceId>,
    second: &BTreeMap<FaceId, FaceId>,
) -> BTreeMap<FaceId, FaceId> {
    let mut out: BTreeMap<FaceId, FaceId> = first
        .iter()
        .map(|(&o, &m)| (o, second.get(&m).copied().unwrap_or(m)))
        .collect();
    let mids: BTreeSet<FaceId> = first.values().copied().collect();
    for (&m, &n) in second {
        if !mids.contains(&m) {
            out.entry(m).or_insert(n);
        }
    }
    out
}

fn same_plane(a: &Plane, b: &Plane) -> bool {
    a.normal().dot(b.normal()) >= 1.0 - tol::NORMAL_DIRECTION
        && a.signed_distance(b.point()).abs() <= tol::BLEND_VERIFY
}

/// Whether swapping a profile's two sides can change the blend: an
/// asymmetric chamfer, or a custom cross-section (which need not mirror).
pub(crate) fn has_sides(profile: &BlendProfile) -> bool {
    match profile {
        BlendProfile::Chamfer {
            setback_a,
            setback_b,
        } => (setback_a - setback_b).abs() > PM,
        BlendProfile::Custom { .. } => true,
        BlendProfile::Round { .. } | BlendProfile::Cove { .. } | BlendProfile::Bullnose { .. } => {
            false
        }
    }
}

/// The indices of `spec.edges` whose segment, as [`Object::edge_endpoints`]
/// runs, goes against the way its run's stops are measured in the blend as
/// built ([`super::chain::stops_turned`]).
fn stop_turned_edges(obj: &Object, spec: &Sided) -> Vec<usize> {
    let Ok(infos) = classify(obj, spec) else {
        return Vec::new();
    };
    let Ok(chains) = build_chains(
        obj,
        &infos,
        &obj.vertex_edges(),
        &spec.profile,
        &spec.sides,
        spec.primary,
    ) else {
        return Vec::new();
    };
    let pos = |v| obj.vertices()[v].position;
    // Each edge and the way its run's stops are measured along it.
    let mut way: BTreeMap<EdgeId, crate::math::Vec3> = BTreeMap::new();
    for c in &chains {
        let turned = super::chain::stops_turned(obj, c, &spec.ways);
        for (i, info) in c.edges.iter().enumerate() {
            let d = pos(c.verts[i + 1]) - pos(c.verts[i]);
            way.insert(info.edge, if turned { -d } else { d });
        }
    }
    spec.edges
        .iter()
        .enumerate()
        .filter(|&(_, e)| {
            way.get(e)
                .zip(obj.edge_endpoints(*e))
                .is_some_and(|(d, (p, q))| (q - p).dot(*d) < 0.0)
        })
        .map(|(k, _)| k)
        .collect()
}

/// What a record of a profile with two distinct sides stores of its sides,
/// read from the chains as built: side A of every entry of `spec.edges`,
/// true where it is the face whose half-edge the edge is stored by (which
/// [`Object::edge_endpoints`] runs along), and a `primary` plane for a
/// reader that does not read the sides. A build that reads the sides does
/// not read that plane ([`resolve_sides`]).
///
/// The plane is one chain's side A, that chain chosen by its seed (its
/// lowest-numbered edge, as [`build_chains`] seeds it): the chain whose
/// seed takes the face the blend was asked to treat as side A, else the
/// chain of the lowest-numbered edge. Unasked, a seed along a faceted
/// cylinder takes its own flat face, which a named plane beside none of
/// its faces would override; then the plane is those seeds' flat plane
/// where they share one, and none where they do not. `None` where the
/// edges do not classify or chain.
fn side_a_plane(obj: &Object, spec: &Sided) -> Option<(Option<Plane>, Vec<bool>)> {
    let infos = classify(obj, spec).ok()?;
    let chains = build_chains(
        obj,
        &infos,
        &obj.vertex_edges(),
        &spec.profile,
        &spec.sides,
        spec.primary,
    )
    .ok()?;
    let built: BTreeMap<EdgeId, FaceId> = chains
        .iter()
        .flat_map(|c| c.edges.iter().map(|i| (i.edge, i.a)))
        .collect();
    let sides = spec
        .edges
        .iter()
        .map(|&e| {
            let (fa, _) = obj.edge_faces(e)?;
            Some(built.get(&e)? == &fa)
        })
        .collect::<Option<Vec<bool>>>()?;
    // Each chain's lowest-numbered edge, with the side the chain gave it.
    let seeds: Vec<&EdgeInfo> = chains
        .iter()
        .filter_map(|c| c.edges.iter().min_by_key(|i| i.edge))
        .collect();
    let plane_of = |i: &EdgeInfo| obj.faces()[i.a].plane;
    let asked = spec
        .primary
        .filter(|&f| seeds.iter().any(|i| i.a == f))
        .and_then(|f| obj.faces().get(f));
    let plane = match asked {
        Some(face) => face.plane,
        None => match seeds.first() {
            Some(i) => plane_of(i),
            None => return Some((None, sides)),
        },
    };
    if spec.primary.is_none() {
        let flats: Vec<Plane> = seeds
            .iter()
            .filter(|i| i.kind == EdgeKind::AlongAxis)
            .map(|i| plane_of(i))
            .collect();
        if flats.iter().any(|f| !same_plane(f, &plane)) {
            let first = flats[0];
            return Some((
                flats.iter().all(|f| same_plane(f, &first)).then_some(first),
                sides,
            ));
        }
    }
    Some((Some(plane), sides))
}

/// Side A of every edge of a blend made from a record, read from the
/// record and the geometry alone, so that any numbering of the object's
/// edges and faces and any storage direction give the same answer.
///
/// `edges` are the record's edges located on `obj`, `segments` the record's
/// segments in their stored order, `recorded` the sides it stores (empty
/// where it stores none) and `plane` its `primary` plane. Each connected
/// run of `edges` (a chain as [`build_chains`] groups them) takes, in
/// order: (1) the recorded sides of its edges; (2) the face on `plane`
/// that borders one of its edges, the run's earliest such edge in segment
/// order deciding; (3) the face whose boundary runs the run's first segment
/// that is not along a faceted cylinder, from that segment's first point to
/// its second where the record's own profile has two distinct sides (its
/// stored direction is record content), or, with `lex_first` (a record of
/// a mirror-image profile resized to a sided one, whose segments run as
/// their edges happened to be stored when it was captured), from the
/// segment's end first in x, then y, then z; (4) on a run of edges along a
/// faceted cylinder alone, the
/// flat face. The rest of the run follows. Edges a put-back reaches beyond
/// the record follow their run when the chains are built.
///
/// Returns side A of every edge, empty for a profile that is its own
/// mirror image, and the face rule 2 finds on the earliest edge in segment
/// order (for any profile), never one chosen by number.
///
/// # Errors
/// `BlendModified` when the recorded sides disagree within one run: the
/// record does not fit the edges.
pub(crate) fn resolve_sides(
    obj: &Object,
    edges: &[EdgeId],
    segments: &[super::edit::Segment],
    recorded: &Sides,
    plane: Option<Plane>,
    profile: &BlendProfile,
    lex_first: bool,
) -> Result<(Sides, Option<FaceId>), BlendError> {
    let index = |e: EdgeId| -> usize {
        obj.edge_endpoints(e)
            .and_then(|(p, q)| {
                segments
                    .iter()
                    .position(|&s| super::edit::segment_holds(s, p, q))
            })
            .unwrap_or(usize::MAX)
    };
    let on_plane = |f: FaceId| {
        plane.is_some_and(|pl| {
            obj.faces()
                .get(f)
                .is_some_and(|face| same_plane(&face.plane, &pl))
        })
    };
    let face_on_plane = |e: EdgeId| -> Option<FaceId> {
        let (a, b) = obj.edge_faces(e)?;
        [a, b].into_iter().find(|&f| on_plane(f))
    };
    let mut by_order: Vec<EdgeId> = edges.to_vec();
    by_order.sort_by_key(|&e| (index(e), e));
    let primary = by_order.iter().find_map(|&e| face_on_plane(e));
    if !has_sides(profile) {
        return Ok((Sides::default(), primary));
    }
    let runs = edge_runs(obj, edges, profile);
    let mut out: Vec<(Point3, Point3)> = Vec::new();
    for run in runs {
        let mut ordered: Vec<&EdgeInfo> = run.iter().collect();
        ordered.sort_by_key(|i| (index(i.edge), i.edge));
        // Whether side A is each edge's `b` rather than its `a`.
        let mut flip: Option<bool> = None;
        for i in &ordered {
            if let Some(f) = recorded.face_a(obj, i.edge) {
                let this = f != i.a;
                if flip.is_some_and(|x| x != this) {
                    return Err(BlendError::BlendModified);
                }
                flip = Some(this);
            }
        }
        if flip.is_none() {
            flip = ordered
                .iter()
                .find_map(|i| face_on_plane(i.edge).map(|f| f == i.b));
        }
        if flip.is_none() {
            flip = ordered
                .iter()
                .filter(|i| i.kind != EdgeKind::AlongAxis)
                .find_map(|i| {
                    let &(s0, s1) = segments.get(index(i.edge))?;
                    let (from, to) = if lex_first && lex_before(s1, s0) {
                        (s1, s0)
                    } else {
                        (s0, s1)
                    };
                    let (fa, fb) = obj.edge_faces(i.edge)?;
                    // `edge_endpoints` runs along the first face's half-edge.
                    let (p, q) = obj.edge_endpoints(i.edge)?;
                    let f = if (q - p).dot(to - from) >= 0.0 {
                        fa
                    } else {
                        fb
                    };
                    Some(f == i.b)
                });
        }
        if flip.is_none() {
            flip = ordered
                .iter()
                .find(|i| i.kind == EdgeKind::AlongAxis)
                .map(|i| obj.faces()[i.a].surface.is_some());
        }
        let Some(flip) = flip else { continue };
        out.extend(run_sides(obj, &run, flip));
    }
    let n = out.len();
    Ok((Sides::of_segments(&out, &vec![true; n]), primary))
}

/// The connected runs of `edges` for `profile`: the chains
/// [`build_chains`] groups them in, built with no side named, so only their
/// membership and each edge's two faces are meant to be read. Edges that
/// do not chain (the blend refuses then anyway) are each a run of their
/// own.
pub(crate) fn edge_runs(
    obj: &Object,
    edges: &[EdgeId],
    profile: &BlendProfile,
) -> Vec<Vec<EdgeInfo>> {
    let unnamed = Sided::from(BlendSpec {
        pick: None,
        edges: edges.to_vec(),
        profile: profile.clone(),
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    });
    match classify(obj, &unnamed).ok().and_then(|infos| {
        build_chains(
            obj,
            &infos,
            &obj.vertex_edges(),
            profile,
            &Sides::default(),
            None,
        )
        .ok()
    }) {
        Some(chains) => chains.into_iter().map(|c| c.edges).collect(),
        None => edges
            .iter()
            .filter_map(|&e| {
                let (a, _) = obj.edge_faces(e)?;
                info_for(obj, e, a).ok().map(|i| vec![i])
            })
            .collect(),
    }
}

/// Each edge of `run` as a segment running the way its side A's boundary
/// runs ([`Sides`]), side A each edge's `b` where `flip`, else its `a`.
pub(crate) fn run_sides(obj: &Object, run: &[EdgeInfo], flip: bool) -> Vec<(Point3, Point3)> {
    run.iter()
        .filter_map(|i| {
            let side = if flip { i.b } else { i.a };
            let (fa, _) = obj.edge_faces(i.edge)?;
            let (p, q) = obj.edge_endpoints(i.edge)?;
            Some(if side == fa { (p, q) } else { (q, p) })
        })
        .collect()
}

/// Whether `p` comes before `q` in x, then y, then z, compared exactly.
fn lex_before(p: Point3, q: Point3) -> bool {
    (p.x, p.y, p.z).partial_cmp(&(q.x, q.y, q.z)) == Some(std::cmp::Ordering::Less)
}

/// Segments for edges no record holds (a derived restoration), each
/// running from its end first in x, then y, then z, in that order of their
/// first ends: an order and directions read from the geometry alone, for
/// [`resolve_sides`]' rule 3.
pub(crate) fn canonical_segments(obj: &Object, edges: &[EdgeId]) -> Vec<super::edit::Segment> {
    let key = super::chain::lex_key;
    let mut segs: Vec<super::edit::Segment> = edges
        .iter()
        .filter_map(|&e| obj.edge_endpoints(e))
        .map(|(p, q)| if key(q) < key(p) { (q, p) } else { (p, q) })
        .collect();
    segs.sort_by(|x, y| key(x.0).cmp(&key(y.0)).then(key(x.1).cmp(&key(y.1))));
    segs
}

fn centroid(ring: &[Point3]) -> Point3 {
    let s = ring
        .iter()
        .fold(crate::math::Vec3::new(0.0, 0.0, 0.0), |a, p| a + p.to_vec())
        / ring.len().max(1) as f64;
    Point3::new(s.x, s.y, s.z)
}

/// Whether two rings are the same cycle (winding kept) within `PM`.
fn ring_eq(a: &[Point3], b: &[Point3]) -> bool {
    a.len() == b.len()
        && (0..b.len()).any(|s| {
            a.iter()
                .enumerate()
                .all(|(i, p)| p.approx_eq(b[(i + s) % b.len()], PM))
        })
}

fn same_seq(a: &[Point3], b: &[Point3]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(p, q)| p.approx_eq(*q, PM))
}

fn contains(ring: &[Point3], p: Point3) -> bool {
    ring.iter().any(|q| q.approx_eq(p, PM))
}

/// Positions two sets of rings have in common.
fn shared_count(a: &[Vec<Point3>], b: &[Vec<Point3>]) -> usize {
    a.iter()
        .flatten()
        .filter(|p| b.iter().any(|r| contains(r, **p)))
        .count()
}

/// One stretch of a loop the blend changed: the vertices between the kept
/// vertices `a` and `b` as the blend left them and as they were.
struct Run {
    a: Point3,
    after: Vec<Point3>,
    b: Point3,
    before: Vec<Point3>,
}

/// The vertices of `ring` strictly between `a` and `b` walking forward,
/// none of which may be a kept vertex (the kept vertices keep their cyclic
/// order through a blend).
fn between(ring: &[Point3], a: Point3, b: Point3, kept: &[Point3]) -> Option<Vec<Point3>> {
    let n = ring.len();
    let ia = ring.iter().position(|p| p.approx_eq(a, PM))?;
    let mut out = Vec::new();
    let mut k = (ia + 1) % n;
    loop {
        if ring[k].approx_eq(b, PM) {
            return Some(out);
        }
        if k == ia || contains(kept, ring[k]) {
            return None;
        }
        out.push(ring[k]);
        k = (k + 1) % n;
    }
}

/// The stretches of `after` that differ from `before`, between the vertices
/// the two rings share; `None` when they share none or disagree on the
/// order of the ones they share.
fn runs_of(after: &[Point3], before: &[Point3]) -> Option<Vec<Run>> {
    let n = after.len();
    let kept_flag: Vec<bool> = after.iter().map(|p| contains(before, *p)).collect();
    let kept: Vec<Point3> = after
        .iter()
        .zip(&kept_flag)
        .filter(|(_, k)| **k)
        .map(|(p, _)| *p)
        .collect();
    let start = kept_flag.iter().position(|&k| k)?;
    let mut runs = Vec::new();
    let mut i = start;
    loop {
        let mut run = Vec::new();
        let mut j = (i + 1) % n;
        while !kept_flag[j] {
            run.push(after[j]);
            j = (j + 1) % n;
        }
        let (a, b) = (after[i], after[j]);
        let brun = between(before, a, b, &kept)?;
        if !same_seq(&run, &brun) {
            runs.push(Run {
                a,
                after: run,
                b,
                before: brun,
            });
        }
        i = j;
        if i == start {
            break;
        }
    }
    Some(runs)
}

/// `ring` with the stretch `a, run.after.., b` replaced by `a, run.before.., b`.
fn replace_span(ring: &[Point3], run: &Run) -> Option<Vec<Point3>> {
    let n = ring.len();
    let m = run.after.len();
    (0..n).find_map(|ia| {
        if !ring[ia].approx_eq(run.a, PM)
            || !(0..m).all(|k| ring[(ia + 1 + k) % n].approx_eq(run.after[k], PM))
            || !ring[(ia + 1 + m) % n].approx_eq(run.b, PM)
        {
            return None;
        }
        let mut out = vec![ring[ia]];
        out.extend(run.before.iter().copied());
        let mut k = (ia + 1 + m) % n;
        while k != ia {
            out.push(ring[k]);
            k = (k + 1) % n;
        }
        Some(out)
    })
}

/// `cur` with the loop edit (`after` → `before`) applied: the whole ring
/// when `cur` is `after`, else each changed stretch spliced in and the rest
/// of `cur` kept as it is now. `None` when the edit's stretches are not in
/// `cur`.
fn splice(cur: &[Point3], after: &[Point3], before: &[Point3]) -> Option<Vec<Point3>> {
    if ring_eq(cur, after) {
        return Some(before.to_vec());
    }
    let runs = runs_of(after, before)?;
    if runs.is_empty() {
        return None;
    }
    let mut out = cur.to_vec();
    for r in &runs {
        out = replace_span(&out, r)?;
    }
    Some(out)
}

/// A vertex of the loop the edit leaves that must be on the current loop
/// for the edit to apply: one of a changed stretch, else its anchor.
fn probe_of(after: &[Point3], before: &[Point3]) -> Point3 {
    match runs_of(after, before) {
        Some(runs) if !runs.is_empty() => runs[0].after.first().copied().unwrap_or(runs[0].a),
        _ => after[0],
    }
}

/// Whether two lists of hole rings are the same rings one to one (each
/// matched once, so a list with a ring twice never matches one without).
fn holes_match(cur: &[Vec<Point3>], want: &[Vec<Point3>]) -> bool {
    if cur.len() != want.len() {
        return false;
    }
    let mut used = vec![false; cur.len()];
    want.iter().all(|h| {
        let Some(i) = (0..cur.len()).find(|&i| !used[i] && ring_eq(&cur[i], h)) else {
            return false;
        };
        used[i] = true;
        true
    })
}

/// The plane a face cut into pieces comes back on: the first of the
/// pieces' planes that holds its outer ring within [`tol::POINT_MERGE`]
/// and faces the way its winding does (a coplanar piece facing the other
/// way, the underside of a step, is not its piece; review F1); `None`
/// takes the ring's own plane.
fn consumed_plane(outer: &[Point3], planes: impl Iterator<Item = Plane>) -> Option<Plane> {
    let mut n = crate::math::Vec3::new(0.0, 0.0, 0.0);
    for i in 0..outer.len() {
        let (a, b) = (outer[i], outer[(i + 1) % outer.len()]);
        n = n + crate::math::Vec3::new(
            (a.y - b.y) * (a.z + b.z),
            (a.z - b.z) * (a.x + b.x),
            (a.x - b.x) * (a.y + b.y),
        );
    }
    let mut planes = planes;
    planes.find(|pl| {
        pl.normal().dot(n) > 0.0
            && outer
                .iter()
                .all(|&p| pl.signed_distance(p).abs() <= tol::POINT_MERGE)
    })
}

impl StoredSpec {
    /// Whether the profile has two distinct sides, so the record keeps
    /// them.
    pub(crate) fn has_sides(&self) -> bool {
        has_sides(&self.profile)
    }

    /// Whether `profile` has two distinct sides.
    pub(crate) fn profile_has_sides(profile: &BlendProfile) -> bool {
        has_sides(profile)
    }

    fn of(obj: &Object, spec: &Sided) -> Option<StoredSpec> {
        let edges = spec
            .edges
            .iter()
            .map(|&e| obj.edge_endpoints(e))
            .collect::<Option<Vec<_>>>()?;
        // Side A left to the edges follows their half-edges and ids, which
        // restored edges may not keep: a profile that is not its own mirror
        // image records the face, and each edge's side, so its sides stay
        // put.
        let (primary, mut sides) = if has_sides(&spec.profile) {
            match side_a_plane(obj, spec) {
                Some((plane, sides)) => (plane, Some(sides)),
                None => (None, None),
            }
        } else {
            (
                spec.primary
                    .and_then(|f| obj.faces().get(f))
                    .map(|face| face.plane),
                None,
            )
        };
        // Stops are measured along each run's first segment: every segment
        // of a run is written the way the run's stops were measured as
        // built, its side turned with it.
        let mut edges = edges;
        if spec.stops.is_some() {
            for k in stop_turned_edges(obj, spec) {
                let (a, b) = edges[k];
                edges[k] = (b, a);
                if let Some(s) = sides.as_mut() {
                    s[k] = !s[k];
                }
            }
        }
        Some(StoredSpec {
            // Carried, never recomputed: the build's own pick.
            pick: spec.pick.clone(),
            edges,
            profile: spec.profile.clone(),
            primary,
            sides,
            corners: spec.corners,
            stops: spec.stops,
            handles: spec.handles.clone(),
        })
    }

    /// The spec on `obj`: the edges along each stored segment (a segment an
    /// edge grew past finds the longer edge; one no edge lies along, the
    /// chord of a blend since removed, finds none).
    ///
    /// For a profile with two distinct sides every located edge gets its
    /// side A from [`resolve_sides`], which reads the record and the
    /// geometry only; the located `primary` is the face that resolver
    /// finds on the recorded plane, never one chosen by number.
    ///
    /// # Errors
    /// `BlendModified` when no edge lies along any segment, or when the
    /// recorded sides disagree within a run of the edges.
    pub(crate) fn locate(&self, obj: &Object) -> Result<Sided, BlendError> {
        // One grid of the object's edges for every segment, and a set
        // beside the list for membership: the list keeps the order found.
        let cells = EdgeCells::new(obj, &self.edges);
        let mut edges: Vec<EdgeId> = Vec::new();
        let mut found: BTreeSet<EdgeId> = BTreeSet::new();
        let mut seed_segment: Option<(Point3, Point3)> = None;
        for &seg in &self.edges {
            for e in cells.edges_on(seg) {
                if found.insert(e) {
                    if edges.is_empty() {
                        seed_segment = Some(seg);
                    }
                    edges.push(e);
                }
            }
        }
        if edges.is_empty() {
            return Err(BlendError::BlendModified);
        }
        let recorded = match &self.sides {
            Some(a) if a.len() == self.edges.len() && has_sides(&self.profile) => {
                Sides::of_segments(&self.edges, a)
            }
            _ => Sides::default(),
        };
        // Side A of every edge, from the record and the geometry alone.
        let (sides, primary) = resolve_sides(
            obj,
            &edges,
            &self.edges,
            &recorded,
            self.primary,
            &self.profile,
            false,
        )?;
        // The face whose winding the chain follows from the first edge:
        // side A there where the sides are resolved, else the primary face
        // where it borders that edge.
        let first_side = sides.face_a(obj, edges[0]).or_else(|| {
            primary.filter(|&f| {
                obj.edge_faces(edges[0])
                    .is_some_and(|(a, b)| a == f || b == f)
            })
        });
        // With side A named on the first edge the chain follows that face's
        // winding, which holds however the restored edge is stored. Without
        // it the chain follows the edge's half-edge, and where that now runs
        // the other way the handles, measured from the chain's start, swap
        // ends with it. Stops are measured along each run's first recorded
        // segment ([`Sided::ways`]), however the chain runs.
        let side_a_named = first_side.is_some();
        let mut handles = self.handles.clone();
        // A chain that grew or shrank since the record was made (a later
        // blend put back on an edge a re-solve had lengthened, or the
        // other way) carries its handles by their places in space, from
        // where the recorded chain started: the far end of the recorded
        // segments against the way the chain runs. That way is the named
        // face's winding, which the restored face keeps, or else the
        // recorded seed segment's.
        let len0: f64 = self.edges.iter().map(|&(a, b)| (b - a).length()).sum();
        let regrown =
            !handles.is_empty() && (chain_length(obj, &edges) - len0).abs() > tol::POINT_MERGE;
        if regrown {
            let way = if side_a_named {
                chain_start(obj, &edges, first_side).map(|(_, u)| u)
            } else {
                seed_segment.and_then(|(a, b)| (b - a).normalized().ok())
            };
            if let Some(u0) = way
                && let Some(p0) = self
                    .edges
                    .iter()
                    .flat_map(|&(a, b)| [a, b])
                    .min_by(|a, b| a.to_vec().dot(u0).total_cmp(&b.to_vec().dot(u0)))
            {
                handles = carried_handles(obj, &edges, first_side, (p0, u0, len0), &handles);
            }
        }
        if !side_a_named && !handles.is_empty() && !regrown {
            let reversed = match (seed_segment, obj.edge_endpoints(edges[0])) {
                (Some((a, b)), Some((p, q))) => (q - p).dot(b - a) < 0.0,
                _ => false,
            };
            if reversed {
                let len: f64 = edges
                    .iter()
                    .filter_map(|&e| obj.edge_endpoints(e))
                    .map(|(x, y)| (y - x).length())
                    .sum();
                for h in &mut handles {
                    h.at = (len - h.at).max(0.0);
                }
            }
        }
        let ways = if self.stops.is_some() {
            self.stop_ways(obj, &edges)
        } else {
            Vec::new()
        };
        let located = Sided {
            no_follow: Vec::new(),
            pick: self.pick.clone(),
            spec: BlendSpec {
                pick: None,
                edges,
                profile: self.profile.clone(),
                primary,
                corners: self.corners,
                stops: self.stops,
                handles,
            },
            sides,
            keep_off: Some(Vec::new()),
            put_back_later: Vec::new(),
            ways,
        };
        Ok(located)
    }

    /// The segments a stopped blend's stops are measured along
    /// ([`Sided::ways`]), `edges` being the record's edges located on
    /// `obj`. A record of a profile with two sides that stores no sides
    /// was written before stops had a direction, its segments running as
    /// the edges happened to be stored; that build measured a run of one
    /// edge the way side A's face (the face on `primary`) runs the edge,
    /// so such a run's segment is turned to run that way. Every other
    /// segment is as recorded.
    fn stop_ways(&self, obj: &Object, edges: &[EdgeId]) -> Vec<super::edit::Segment> {
        let mut ways = self.edges.clone();
        let Some(plane) = self.primary else {
            return ways;
        };
        if self.sides.is_some() || !has_sides(&self.profile) {
            return ways;
        }
        let on_plane = |f: FaceId| {
            obj.faces()
                .get(f)
                .is_some_and(|face| same_plane(&face.plane, &plane))
        };
        for run in edge_runs(obj, edges, &self.profile) {
            let [info] = run.as_slice() else { continue };
            let (Some((fa, fb)), Some((p, q))) =
                (obj.edge_faces(info.edge), obj.edge_endpoints(info.edge))
            else {
                continue;
            };
            // `edge_endpoints` runs along the first face's half-edge.
            let d = if on_plane(fa) {
                q - p
            } else if on_plane(fb) {
                p - q
            } else {
                continue;
            };
            for seg in &mut ways {
                if super::edit::segment_holds(*seg, p, q) && d.dot(seg.1 - seg.0) < 0.0 {
                    *seg = (seg.1, seg.0);
                }
            }
        }
        ways
    }

    fn transformed(&self, t: &Transform, k: f64) -> StoredSpec {
        StoredSpec {
            pick: self.pick.as_ref().map(|p| p.transformed(t)),
            edges: self
                .edges
                .iter()
                .map(|&(a, b)| (t.apply_point(a), t.apply_point(b)))
                .collect(),
            profile: self.profile.scaled(k),
            primary: self.primary.and_then(|p| transform_plane(&p, t)),
            // Records are kept only under maps that keep each face's
            // winding (a reflection drops them), so the sides stand.
            sides: self.sides.clone(),
            corners: self.corners,
            stops: self.stops.map(|s| BlendStops {
                start: s.start * k,
                end: s.end * k,
            }),
            handles: self
                .handles
                .iter()
                .map(|h| RadiusHandle {
                    at: h.at * k,
                    radius: h.radius * k,
                })
                .collect(),
        }
    }
}

fn transform_plane(p: &Plane, t: &Transform) -> Option<Plane> {
    Plane::from_point_normal(t.apply_point(p.point()), t.apply_normal(p.normal())).ok()
}

impl BlendRecord {
    /// Every corner of the rings the record holds.
    pub(crate) fn ring_points(&self) -> impl Iterator<Item = Point3> + '_ {
        let trimmed = self.trimmed.iter().flat_map(|e| [&e.after, &e.before]);
        let consumed = self
            .consumed
            .iter()
            .flat_map(|f| std::iter::once(&f.outer).chain(&f.holes));
        trimmed
            .chain(consumed)
            .chain(self.pieces.iter().flatten())
            .flatten()
            .copied()
    }

    /// The record under a similarity of scale `k` (the only maps a blend
    /// tag survives, see [`Object::apply_transform`]).
    pub(crate) fn transformed(&self, t: &Transform, k: f64) -> BlendRecord {
        let scale = Some(k);
        let ring = |r: &[Point3]| -> Vec<Point3> { r.iter().map(|&p| t.apply_point(p)).collect() };
        BlendRecord {
            seq: self.seq,
            spec: self.spec.transformed(t, k),
            trimmed: self
                .trimmed
                .iter()
                .map(|e| LoopEdit {
                    after: ring(&e.after),
                    before: ring(&e.before),
                })
                .collect(),
            consumed: self
                .consumed
                .iter()
                .map(|f| StoredFace {
                    outer: ring(&f.outer),
                    holes: f.holes.iter().map(|h| ring(h)).collect(),
                    attrs: FaceAttrs {
                        surface: crate::ops::map_surface(f.attrs.surface, t, scale),
                        ..f.attrs
                    },
                    dict: f.dict.clone(),
                })
                .collect(),
            pieces: self
                .pieces
                .iter()
                .map(|f| f.iter().map(|r| ring(r)).collect())
                .collect(),
            marks: self
                .marks
                .iter()
                .map(|m| StoredMark {
                    a: t.apply_point(m.a),
                    b: t.apply_point(m.b),
                    meta: EdgeMeta {
                        curve: crate::ops::map_curve(m.meta.curve, t, scale),
                        polygon: crate::ops::map_curve(m.meta.polygon, t, scale),
                        ..m.meta
                    },
                })
                .collect(),
        }
    }

    /// The record with every blend id in it moved up by `offset` (a boolean
    /// operand's blends behind the other operand's).
    pub(crate) fn with_ids_offset(&self, offset: u32, seq_offset: u32) -> BlendRecord {
        let mut out = self.clone();
        out.seq = out.seq.saturating_add(seq_offset);
        for f in &mut out.consumed {
            if let Some(t) = f.attrs.blend.as_mut() {
                t.id = BlendId(t.id.0.saturating_add(offset));
            }
        }
        out
    }
}

/// A face as [`pair_pieces`] sees it: the plane it lies on, where one is
/// known, and its rings, outer first.
type Ringed<'a> = (Option<Plane>, &'a [Vec<Point3>]);

/// Which of `faces` each of `pieces` was cut from, by index; `None` for a
/// piece on none of their planes. Every (piece, face) pair on one plane is
/// ranked, most positions in common first, then nearest, then in the order
/// given. Pairs are taken one to one first, best first; a piece left over
/// (a second piece of a cut face) goes to its best face.
///
/// Recording and replaying a blend both pair this way. Replay has only the
/// faces stored whole and their pieces, which pair among themselves as they
/// did when the others were there too: a face stored as loop edits had one
/// piece, taken one to one, and no other.
fn pair_pieces(faces: &[Ringed], pieces: &[Ringed]) -> Vec<Option<usize>> {
    let mut pairs: Vec<(usize, f64, usize, usize)> = Vec::new();
    for (pi, &(plane, rings)) in pieces.iter().enumerate() {
        let Some(plane) = plane else {
            continue;
        };
        for (fi, &(face_plane, face_rings)) in faces.iter().enumerate() {
            if !face_plane.is_some_and(|p| same_plane(&p, &plane)) {
                continue;
            }
            let shared = shared_count(face_rings, rings);
            let d = (centroid(&face_rings[0]) - centroid(&rings[0])).length();
            pairs.push((shared, d, pi, fi));
        }
    }
    pairs.sort_by(|x, y| {
        y.0.cmp(&x.0)
            .then(x.1.total_cmp(&y.1))
            .then(x.2.cmp(&y.2))
            .then(x.3.cmp(&y.3))
    });
    let mut origin: Vec<Option<usize>> = vec![None; pieces.len()];
    let mut has_piece = vec![false; faces.len()];
    for &(_, _, pi, fi) in &pairs {
        if origin[pi].is_none() && !has_piece[fi] {
            origin[pi] = Some(fi);
            has_piece[fi] = true;
        }
    }
    for &(_, _, pi, fi) in &pairs {
        if origin[pi].is_none() {
            origin[pi] = Some(fi);
        }
    }
    origin
}

/// What `after`, the result of blending `before`, replaced on it, as a
/// record; `None` when nothing was replaced or the spec's edges are gone.
///
/// The record is exact by construction: `after` is `before` less the
/// replaced faces plus the blend's own faces and the untagged faces it
/// left, so taking those away and putting the replaced faces back gives
/// `before`. Each untagged face is matched to the replaced face it came
/// from (same plane, most positions in common, then nearest); a replaced
/// face left as exactly one piece with as many loops and the same
/// attributes is stored as loop edits, so later work elsewhere on it
/// survives a replay, and every other replaced face is stored whole, its
/// pieces with it (D-228), the paint on those pieces being read again at
/// replay.
fn capture(before: &Object, after: &Object, id: BlendId, spec: &Sided) -> Option<BlendRecord> {
    let replaced: Vec<FaceId> = before
        .faces()
        .keys()
        .filter(|&f| !after.faces().contains_key(f))
        .collect();
    if replaced.is_empty() {
        return None;
    }
    let replaced_set: BTreeSet<FaceId> = replaced.iter().copied().collect();
    let rings = |o: &Object, f: FaceId| -> Vec<Vec<Point3>> {
        o.face_loops(f)
            .into_iter()
            .map(|l| o.loop_positions(l).collect())
            .collect()
    };
    let before_rings: BTreeMap<FaceId, Vec<Vec<Point3>>> =
        replaced.iter().map(|&r| (r, rings(before, r))).collect();
    let fresh: Vec<(FaceId, Vec<Vec<Point3>>)> = after
        .faces()
        .iter()
        .filter(|(c, cf)| !before.faces().contains_key(*c) && !cf.blend.is_some_and(|t| t.id == id))
        .map(|(c, _)| (c, rings(after, c)))
        .collect();
    // Which replaced face each fresh one is a piece of; one on no replaced
    // face's plane is a piece of no face in particular.
    let faces: Vec<Ringed> = replaced
        .iter()
        .map(|r| (Some(before.faces()[*r].plane), before_rings[r].as_slice()))
        .collect();
    let new_faces: Vec<Ringed> = fresh
        .iter()
        .map(|(c, c_rings)| (Some(after.faces()[*c].plane), c_rings.as_slice()))
        .collect();
    let origin: Vec<Option<FaceId>> = pair_pieces(&faces, &new_faces)
        .into_iter()
        .map(|o| o.map(|i| replaced[i]))
        .collect();
    let mut children: BTreeMap<FaceId, Vec<usize>> = BTreeMap::new();
    let mut orphans: Vec<usize> = Vec::new();
    for (ci, o) in origin.iter().enumerate() {
        match o {
            Some(r) => children.entry(*r).or_default().push(ci),
            None => orphans.push(ci),
        }
    }
    let mut trimmed: Vec<LoopEdit> = Vec::new();
    let mut whole: Vec<FaceId> = Vec::new();
    let mut pieces: Vec<Vec<Vec<Point3>>> = Vec::new();
    for &r in &replaced {
        let kids = children.get(&r).map(Vec::as_slice).unwrap_or(&[]);
        let r_rings = &before_rings[&r];
        // One piece: loop edits, unless the blend left the face with other
        // attributes (paint, claim, tag), which only storing it whole puts
        // back.
        let edits = match kids {
            [ci] if before.faces()[r].attrs() == after.faces()[fresh[*ci].0].attrs() => {
                loop_edits(r_rings, &fresh[*ci].1)
            }
            _ => None,
        };
        match edits {
            Some(e) => trimmed.extend(e),
            None => {
                whole.push(r);
                pieces.extend(kids.iter().map(|&ci| fresh[ci].1.clone()));
            }
        }
    }
    pieces.extend(orphans.iter().map(|&ci| fresh[ci].1.clone()));
    let consumed: Vec<StoredFace> = whole
        .iter()
        .map(|&r| {
            let rr = &before_rings[&r];
            StoredFace {
                outer: rr[0].clone(),
                holes: rr[1..].to_vec(),
                attrs: crate::topo::FaceAttrs {
                    attrs: crate::topo::AttrSlot::NONE,
                    ..before.faces()[r].attrs()
                },
                dict: before.face_attrs(r).cloned().unwrap_or_default(),
            }
        })
        .collect();
    // The marks of every edge of a replaced face that is gone.
    let mut marks: Vec<StoredMark> = Vec::new();
    for (e, edge) in before.edges().iter() {
        if after.edges().contains_key(e) {
            continue;
        }
        let Some((fa, fb)) = before.edge_faces(e) else {
            continue;
        };
        if !(replaced_set.contains(&fa) || replaced_set.contains(&fb)) {
            continue;
        }
        let (a, b) = before.edge_endpoints(e)?;
        marks.push(StoredMark {
            a,
            b,
            meta: EdgeMeta {
                soft: edge.soft,
                crease: edge.crease,
                curve: edge.curve,
                polygon: edge.polygon,
            },
        });
    }
    // The order is the order of application: a blend put back after a
    // restoration goes after every blend present then, as it is applied
    // on top of them.
    let seq = after
        .blend_records
        .values()
        .map(|r| r.seq.saturating_add(1))
        .max()
        .unwrap_or(0);
    Some(BlendRecord {
        seq,
        spec: StoredSpec::of(before, spec)?,
        trimmed,
        consumed,
        pieces,
        marks,
    })
}

/// The loop edits that turn the one piece `c_rings` back into the face
/// `r_rings` it was trimmed from: outer with outer, holes by positions in
/// common, then by distance; `None` when the loop counts differ.
fn loop_edits(r_rings: &[Vec<Point3>], c_rings: &[Vec<Point3>]) -> Option<Vec<LoopEdit>> {
    if r_rings.len() != c_rings.len() {
        return None;
    }
    let mut out = Vec::new();
    let mut used = vec![false; r_rings.len()];
    for (ci, cr) in c_rings.iter().enumerate() {
        let ri = if ci == 0 {
            0
        } else {
            let mut best: Option<(usize, f64, usize)> = None;
            for (ri, rr) in r_rings.iter().enumerate().skip(1) {
                if used[ri] {
                    continue;
                }
                let shared = shared_count(std::slice::from_ref(rr), std::slice::from_ref(cr));
                let d = (centroid(rr) - centroid(cr)).length();
                if best.is_none_or(|(s, bd, _)| shared > s || (shared == s && d < bd)) {
                    best = Some((shared, d, ri));
                }
            }
            best?.2
        };
        used[ri] = true;
        if !ring_eq(&r_rings[ri], cr) {
            out.push(LoopEdit {
                after: cr.clone(),
                before: r_rings[ri].clone(),
            });
        }
    }
    Some(out)
}

/// Patch vertices by position: an existing vertex where one sits at the
/// position, a new one otherwise.
struct VertIndex<'a> {
    obj: &'a Object,
    vids: Vec<VertexId>,
    grid: CentroidGrid,
    existing: BTreeMap<VertexId, usize>,
    fresh: Vec<(Point3, usize)>,
}

impl<'a> VertIndex<'a> {
    fn new(obj: &'a Object) -> Self {
        let vids: Vec<VertexId> = obj.vertices().keys().collect();
        let grid = CentroidGrid::new(vids.iter().map(|&v| obj.vertices()[v].position), PM);
        VertIndex {
            obj,
            vids,
            grid,
            existing: BTreeMap::new(),
            fresh: Vec::new(),
        }
    }

    fn vertex_at(&self, p: Point3) -> Option<VertexId> {
        self.grid
            .near(p)
            .map(|i| self.vids[i])
            .find(|&v| self.obj.vertices()[v].position.approx_eq(p, PM))
    }

    fn index(&mut self, p: Point3, patch: &mut PolyPatch) -> usize {
        if let Some(v) = self.vertex_at(p) {
            return *self.existing.entry(v).or_insert_with(|| {
                patch.verts.push(PVert::Existing(v));
                patch.verts.len() - 1
            });
        }
        if let Some(&(_, i)) = self.fresh.iter().find(|(q, _)| q.approx_eq(p, PM)) {
            return i;
        }
        patch.verts.push(PVert::New(p));
        let i = patch.verts.len() - 1;
        self.fresh.push((p, i));
        i
    }
}

impl Object {
    /// Whether blend `id` carries a record (every blend made since records
    /// exist does; one from an older file does not and restores by
    /// derivation).
    pub fn has_blend_record(&self, id: BlendId) -> bool {
        self.blend_records.contains_key(&id)
    }

    /// Test support only: forgets every record, so a spec can exercise the
    /// derivation a blend from an older file falls back to.
    #[doc(hidden)]
    pub fn drop_blend_records_for_test(&mut self) {
        self.blend_records.clear();
    }

    /// What blend `id`'s record asks for, in words that do not depend on
    /// where the object sits: its profile, corner style, stops and radius
    /// handles as canonical JSON; `None` when the blend has no record.
    /// Shape identity ([`Document::join_linked`](crate::Document::join_linked),
    /// the API's signature) tells two look-alikes apart by it.
    pub fn blend_record_digest(&self, id: BlendId) -> Option<String> {
        let r = self.blend_records.get(&id)?;
        serde_json::to_string(&(
            &r.spec.profile,
            &r.spec.corners,
            &r.spec.stops,
            &r.spec.handles,
        ))
        .ok()
    }

    /// Test support only: side A of each segment blend `id`'s record
    /// holds, as the segment run the way side A's boundary runs it; `None`
    /// where there is no record or it stores no sides.
    #[doc(hidden)]
    pub fn blend_record_sides_for_test(&self, id: BlendId) -> Option<Vec<(Point3, Point3)>> {
        let spec = &self.blend_records.get(&id)?.spec;
        let sides = spec.sides.as_ref()?;
        Some(
            spec.edges
                .iter()
                .zip(sides)
                .map(|(&(p, q), &runs)| if runs { (p, q) } else { (q, p) })
                .collect(),
        )
    }

    /// Test support only: the pick blend `id`'s record holds; `None` where
    /// there is no record, `Some(None)` for a record without a pick.
    #[doc(hidden)]
    pub fn blend_record_pick_for_test(&self, id: BlendId) -> Option<Option<StoredPick>> {
        self.blend_records.get(&id).map(|r| r.spec.pick.clone())
    }

    /// The stored records, by blend id.
    pub(crate) fn blend_records(&self) -> &BTreeMap<BlendId, BlendRecord> {
        &self.blend_records
    }

    /// Replaces the stored records.
    pub(crate) fn set_blend_records(&mut self, records: BTreeMap<BlendId, BlendRecord>) {
        self.blend_records = crate::shared::Shared::new(records);
        self.prune_blend_records();
    }

    /// Drops the records of blends no face carries any more.
    pub(crate) fn prune_blend_records(&mut self) {
        let present: BTreeSet<BlendId> = self
            .faces
            .values()
            .filter_map(|f| f.blend.map(|t| t.id))
            .collect();
        // The table is copy-on-write: write it only when a record goes, so a
        // prune that keeps everything does not copy a shared table.
        if self.blend_records.keys().any(|id| !present.contains(id)) {
            self.blend_records.retain(|id, _| present.contains(id));
        }
    }

    /// Makes blend `id` ordinary geometry: its faces keep their shape and
    /// surfaces but lose its tag, and its record goes with them.
    pub(crate) fn forget_blend(&mut self, id: BlendId) {
        for f in self.faces.values_mut() {
            if f.blend.is_some_and(|t| t.id == id) {
                f.blend = None;
            }
        }
        if self.blend_records.contains_key(&id) {
            self.blend_records.remove(&id);
        }
    }

    /// Records on `after`, the result of blending `self` with `spec`, what
    /// blend `id` replaced. Nothing is recorded for a change no record can
    /// hold; such a blend restores by derivation.
    pub(crate) fn record_blend(&self, after: &mut Object, id: BlendId, spec: &Sided) {
        // A record left by an earlier blend under this id (its tags dropped
        // by some later op) must not stand in for this one.
        if after.blend_records.contains_key(&id) {
            after.blend_records.remove(&id);
        }
        if let Some(rec) = capture(self, after, id, spec) {
            after.blend_records.insert(id, rec);
        }
    }

    /// Maps the records under a transform: kept and mapped under a
    /// similarity (`scale`), dropped under anything else, like the tags.
    pub(crate) fn transform_blend_records(&mut self, t: &Transform, scale: Option<f64>) {
        match scale {
            // The table is copy-on-write: an empty one is left alone, and
            // a shared one is replaced rather than copied and then rewritten.
            Some(_) | None if self.blend_records.is_empty() => {}
            Some(k) => {
                let mapped: BTreeMap<BlendId, BlendRecord> = self
                    .blend_records
                    .iter()
                    .map(|(&id, rec)| (id, rec.transformed(t, k)))
                    .collect();
                self.blend_records = crate::shared::Shared::new(mapped);
            }
            None => self.blend_records = crate::shared::Shared::new(BTreeMap::new()),
        }
    }

    /// The faces beside blend `id`'s own (sharing an edge with one), and
    /// those beside them when `two_rings`.
    fn faces_around_blend(&self, tagged: &BTreeSet<FaceId>, two_rings: bool) -> BTreeSet<FaceId> {
        let neighbours = |seed: &BTreeSet<FaceId>| -> BTreeSet<FaceId> {
            let mut out = BTreeSet::new();
            for &f in seed {
                for l in self.face_loops(f) {
                    for h in self.loop_half_edges(l) {
                        if let Some(t) = self.half_edges()[h].twin {
                            let g = self.loops()[self.half_edges()[t].loop_id].face;
                            if !tagged.contains(&g) {
                                out.insert(g);
                            }
                        }
                    }
                }
            }
            out
        };
        let mut ring = neighbours(tagged);
        if two_rings {
            let more = neighbours(&ring);
            ring.extend(more);
        }
        ring
    }

    /// Takes blend `id` off by its record alone: its faces and the faces
    /// it trimmed go, the trimmed faces come back with their replaced loops
    /// spliced in (whatever else changed on them since stays), the faces it
    /// consumed come back whole, and the edges it removed get their marks
    /// back (an edge a shortened edge grew back into takes that edge's soft
    /// and crease, as the derivation did).
    ///
    /// # Errors
    /// `UnknownBlend` without a record or a tagged face; `BlendModified`
    /// when a replaced loop no longer fits a face beside the blend or the
    /// patch does not close.
    pub(crate) fn replay_blend_record(&self, id: BlendId) -> Result<Replayed, BlendError> {
        let modified = BlendError::BlendModified;
        let rec = self
            .blend_records
            .get(&id)
            .ok_or(BlendError::UnknownBlend)?;
        let tagged: BTreeSet<FaceId> = self
            .faces()
            .iter()
            .filter(|(_, f)| f.blend.is_some_and(|t| t.id == id))
            .map(|(f, _)| f)
            .collect();
        if tagged.is_empty() {
            return Err(BlendError::UnknownBlend);
        }
        let ve = self.vertex_edges();
        // The faces at a vertex, other than the blend's own.
        let faces_at = |v: VertexId| -> Vec<FaceId> {
            let mut out: Vec<FaceId> = ve
                .get(&v)
                .into_iter()
                .flatten()
                .filter_map(|&e| self.edge_faces(e))
                .flat_map(|(a, b)| [a, b])
                .filter(|f| !tagged.contains(f))
                .collect();
            out.sort_unstable();
            out.dedup();
            out
        };
        let mut rings: BTreeMap<FaceId, Vec<Vec<Point3>>> = BTreeMap::new();
        let mut rings_of = |g: FaceId| -> Vec<Vec<Point3>> {
            rings
                .entry(g)
                .or_insert_with(|| {
                    self.face_loops(g)
                        .into_iter()
                        .map(|l| self.loop_positions(l).collect())
                        .collect()
                })
                .clone()
        };
        let mut verts = VertIndex::new(self);
        // Each piece the blend left is a face as it was left; they go whole.
        let mut piece_faces: BTreeSet<FaceId> = BTreeSet::new();
        let mut piece_order: Vec<FaceId> = Vec::new();
        for piece in &rec.pieces {
            let first = piece.first().and_then(|r| r.first()).ok_or(modified)?;
            let v = verts.vertex_at(*first).ok_or(modified)?;
            let mut hit: Option<FaceId> = None;
            for g in faces_at(v) {
                let cur = rings_of(g);
                let same = cur.len() == piece.len()
                    && ring_eq(&cur[0], &piece[0])
                    && holes_match(&cur[1..], &piece[1..]);
                if same {
                    if hit.is_some() {
                        return Err(modified);
                    }
                    hit = Some(g);
                }
            }
            let g = hit.ok_or(modified)?;
            if !piece_faces.insert(g) {
                return Err(modified);
            }
            piece_order.push(g);
        }
        // Each trimmed loop splices into exactly one loop of a face at it.
        let mut edits: BTreeMap<FaceId, Vec<Option<Vec<Point3>>>> = BTreeMap::new();
        for edit in &rec.trimmed {
            let v = verts
                .vertex_at(probe_of(&edit.after, &edit.before))
                .ok_or(modified)?;
            let mut hit: Option<(FaceId, usize, Vec<Point3>)> = None;
            for g in faces_at(v) {
                if piece_faces.contains(&g) {
                    continue;
                }
                for (li, ring) in rings_of(g).iter().enumerate() {
                    if let Some(new) = splice(ring, &edit.after, &edit.before) {
                        if hit.is_some() {
                            return Err(modified);
                        }
                        hit = Some((g, li, new));
                    }
                }
            }
            let (g, li, new) = hit.ok_or(modified)?;
            let n_loops = rings_of(g).len();
            let slots = edits.entry(g).or_insert_with(|| vec![None; n_loops]);
            if slots[li].is_some() {
                return Err(modified);
            }
            slots[li] = Some(new);
        }
        let mut patch = PolyPatch {
            expect_watertight: self.watertight == WatertightState::Watertight,
            ..Default::default()
        };
        patch.remove.extend(tagged.iter().copied());
        patch.remove.extend(piece_order.iter().copied());
        let mut edited_order: Vec<FaceId> = Vec::with_capacity(edits.len());
        for (&g, slots) in &edits {
            patch.remove.push(g);
            edited_order.push(g);
            let loops: Vec<Vec<usize>> = slots
                .iter()
                .enumerate()
                .map(|(li, s)| {
                    s.clone()
                        .unwrap_or_else(|| rings_of(g)[li].clone())
                        .iter()
                        .map(|&p| verts.index(p, &mut patch))
                        .collect()
                })
                .collect();
            patch.add.push(PatchFace {
                outer: loops[0].clone(),
                holes: loops[1..].to_vec(),
                attrs: self.faces()[g].attrs(),
                plane: Some(self.faces()[g].plane),
            });
        }
        // What a user can put on a piece (paint, texture placement, the
        // dictionary) is the piece's now, not the stored face's.
        let kept = self.kept_on_pieces(&rec.consumed, &piece_order);
        for (cf, (attrs, _)) in rec.consumed.iter().zip(&kept) {
            // A face cut into pieces comes back on its pieces' plane, the
            // plane it had (one consumed whole takes its ring's).
            let plane = consumed_plane(
                &cf.outer,
                piece_order.iter().map(|&g| self.faces()[g].plane),
            );
            let outer = cf
                .outer
                .iter()
                .map(|&p| verts.index(p, &mut patch))
                .collect();
            let holes = cf
                .holes
                .iter()
                .map(|h| h.iter().map(|&p| verts.index(p, &mut patch)).collect())
                .collect();
            patch.add.push(PatchFace {
                outer,
                holes,
                attrs: *attrs,
                plane,
            });
        }
        // Edge marks: an edge that exists keeps its own; one the restoration
        // makes takes its recorded marks, and the soft and crease of an
        // edge it grows back out of.
        let pos = |i: usize| -> Point3 {
            match patch.verts[i] {
                PVert::Existing(v) => self.vertices()[v].position,
                PVert::New(p) => p,
            }
        };
        let vid = |i: usize| -> Option<VertexId> {
            match patch.verts[i] {
                PVert::Existing(v) => Some(v),
                PVert::New(_) => None,
            }
        };
        let existing_edge = |a: VertexId, b: VertexId| -> bool {
            ve.get(&a).is_some_and(|es| {
                es.iter().any(|&e| {
                    self.edge_vertex_ids(e)
                        .is_some_and(|(x, y)| (x == a && y == b) || (x == b && y == a))
                })
            })
        };
        let grown_from = |from: Option<VertexId>, pa: Point3, pb: Point3| -> Option<EdgeId> {
            let v = from?;
            let d = (pb - pa).normalized().ok()?;
            ve.get(&v)?.iter().copied().find(|&e| {
                self.edge_endpoints(e).is_some_and(|(x, y)| {
                    let far = if x.approx_eq(pa, PM) { y } else { x };
                    (far - pa)
                        .normalized()
                        .is_ok_and(|u| u.dot(d) >= 1.0 - tol::BLEND_RAIL_PARALLEL_DEFECT)
                })
            })
        };
        let mark_of = |a: Point3, b: Point3| -> Option<EdgeMeta> {
            rec.marks
                .iter()
                .find(|m| {
                    (m.a.approx_eq(a, PM) && m.b.approx_eq(b, PM))
                        || (m.a.approx_eq(b, PM) && m.b.approx_eq(a, PM))
                })
                .map(|m| m.meta)
        };
        let mut edge_meta: BTreeMap<(usize, usize), EdgeMeta> = BTreeMap::new();
        for face in &patch.add {
            for lp in std::iter::once(&face.outer).chain(face.holes.iter()) {
                for k in 0..lp.len() {
                    let (i, j) = (lp[k], lp[(k + 1) % lp.len()]);
                    let key = (i.min(j), i.max(j));
                    if edge_meta.contains_key(&key) {
                        continue;
                    }
                    let (pi, pj) = (pos(i), pos(j));
                    let (vi, vj) = (vid(i), vid(j));
                    if let (Some(a), Some(b)) = (vi, vj)
                        && existing_edge(a, b)
                    {
                        continue;
                    }
                    let mut meta = mark_of(pi, pj).unwrap_or_default();
                    if let Some(e) = grown_from(vi, pi, pj).or_else(|| grown_from(vj, pj, pi)) {
                        meta.soft = self.edges()[e].soft;
                        meta.crease = self.edges()[e].crease;
                    }
                    edge_meta.insert(key, meta);
                }
            }
        }
        patch.edge_meta = edge_meta;
        let out = self.apply_patch(&patch).map_err(|_| modified)?;
        let face_map: BTreeMap<FaceId, FaceId> = edited_order
            .iter()
            .copied()
            .zip(out.faces.iter().copied())
            .collect();
        let mut object = out.object;
        // The consumed faces come after the edited ones in `patch.add`;
        // each takes back its dictionary, interned in this Object's table.
        for ((_, dict), &nf) in kept.into_iter().zip(&out.faces[edited_order.len()..]) {
            if !dict.is_empty() {
                object.set_face_attrs(nf, dict);
            }
        }
        object.blend_records.remove(&id);
        let spec = rec.spec.locate(&object)?;
        Ok(Replayed {
            object,
            spec,
            face_map,
        })
    }

    /// The attributes and dictionary each face of `consumed` comes back
    /// with, given the faces its pieces are now (`pieces`). The surface
    /// claim and blend tag are the stored face's: a blend may take them
    /// off a piece. Paint, back paint, texture placement and the
    /// dictionary are a user's to change afterwards, so each comes from a
    /// piece of that face where one differs from what was stored. Which
    /// face a piece belongs to is as [`pair_pieces`] has it.
    fn kept_on_pieces(
        &self,
        consumed: &[StoredFace],
        pieces: &[FaceId],
    ) -> Vec<(FaceAttrs, crate::attr::AttrDict)> {
        let mut out: Vec<(FaceAttrs, crate::attr::AttrDict)> = consumed
            .iter()
            .map(|cf| (cf.attrs, cf.dict.clone()))
            .collect();
        let stored: Vec<Vec<Vec<Point3>>> = consumed
            .iter()
            .map(|cf| {
                std::iter::once(&cf.outer)
                    .chain(&cf.holes)
                    .cloned()
                    .collect()
            })
            .collect();
        let faces: Vec<Ringed> = consumed
            .iter()
            .zip(&stored)
            .map(|(cf, rings)| {
                let plane =
                    consumed_plane(&cf.outer, pieces.iter().map(|&g| self.faces()[g].plane));
                (plane, rings.as_slice())
            })
            .collect();
        let piece_rings: Vec<Vec<Vec<Point3>>> = pieces
            .iter()
            .map(|&g| {
                self.face_loops(g)
                    .into_iter()
                    .map(|l| self.loop_positions(l).collect())
                    .collect()
            })
            .collect();
        let now_pieces: Vec<Ringed> = pieces
            .iter()
            .zip(&piece_rings)
            .map(|(&g, rings)| (Some(self.faces()[g].plane), rings.as_slice()))
            .collect();
        for (&g, owner) in pieces.iter().zip(pair_pieces(&faces, &now_pieces)) {
            let Some(i) = owner else {
                continue;
            };
            let (cf, (attrs, dict)) = (&consumed[i], &mut out[i]);
            let now = self.faces()[g].attrs();
            if attrs.material == cf.attrs.material {
                attrs.material = now.material;
            }
            if attrs.back_material == cf.attrs.back_material {
                attrs.back_material = now.back_material;
            }
            if attrs.uv_frame == cf.attrs.uv_frame {
                attrs.uv_frame = now.uv_frame;
            }
            if *dict == cf.dict {
                *dict = self.face_attrs(g).cloned().unwrap_or_default();
            }
        }
        out
    }

    /// Takes blend `id` off by its record, taking off first every later
    /// blend that stands in the way (one that trimmed this blend's faces or
    /// a face beside them), latest first, each by the same rule.
    ///
    /// # Errors
    /// `UnknownBlend`; `BlendModified` when the record does not fit even
    /// with every later blend around it off.
    pub(crate) fn unwind_blend(&self, id: BlendId) -> Result<Unwound, BlendError> {
        let rec = self
            .blend_records
            .get(&id)
            .ok_or(BlendError::UnknownBlend)?;
        if let Ok(r) = self.replay_blend_record(id) {
            return Ok(Unwound {
                object: r.object,
                spec: r.spec,
                dependents: Vec::new(),
                face_map: r.face_map,
            });
        }
        // The later blends around this one's faces, on `obj`, latest first.
        let later_around = |obj: &Object| -> Result<Vec<(u32, BlendId)>, BlendError> {
            let tagged: BTreeSet<FaceId> = obj
                .faces()
                .iter()
                .filter(|(_, f)| f.blend.is_some_and(|t| t.id == id))
                .map(|(f, _)| f)
                .collect();
            if tagged.is_empty() {
                return Err(BlendError::UnknownBlend);
            }
            let mut later: Vec<(u32, BlendId)> = obj
                .faces_around_blend(&tagged, true)
                .iter()
                .filter_map(|&f| obj.faces()[f].blend.map(|t| t.id))
                .filter(|&j| j != id)
                .filter_map(|j| obj.blend_records.get(&j).map(|r| (r.seq, j)))
                .filter(|&(seq, _)| seq > rec.seq)
                .collect();
            later.sort_unstable_by(|x, y| y.cmp(x));
            later.dedup();
            Ok(later)
        };
        let mut later = later_around(self)?;
        if later.is_empty() {
            return Err(BlendError::BlendModified);
        }
        let mut cur = self.clone();
        let mut dependents: Vec<Dependent> = Vec::new();
        let mut face_map: BTreeMap<FaceId, FaceId> = BTreeMap::new();
        // With the later blends around it off, this blend borders faces
        // they covered, and a later blend beside those may have moved a
        // vertex its record splices at (a base round two blends away that
        // moved the corner of the loop it trimmed): those come off too,
        // until the record fits or no later blend is left around it.
        let r = loop {
            for (_, j) in later {
                let Some(jr) = cur.blend_records.get(&j) else {
                    continue;
                };
                if !cur
                    .faces()
                    .values()
                    .any(|f| f.blend.is_some_and(|t| t.id == j))
                {
                    continue;
                }
                let dep = Dependent {
                    id: j,
                    seq: jr.seq,
                    spec: jr.spec.clone(),
                };
                let u = cur.unwind_blend(j)?;
                cur = u.object;
                face_map = compose(&face_map, &u.face_map);
                dependents.push(dep);
                dependents.extend(u.dependents);
            }
            match cur.replay_blend_record(id) {
                Ok(r) => break r,
                Err(e) => {
                    later = later_around(&cur)?;
                    if later.is_empty() {
                        return Err(e);
                    }
                }
            }
        };
        face_map = compose(&face_map, &r.face_map);
        dependents.sort_by_key(|d| d.seq);
        dependents.dedup_by_key(|d| d.id);
        Ok(Unwound {
            object: r.object,
            spec: r.spec,
            dependents,
            face_map,
        })
    }

    /// Puts `dependents` back, earliest first, each under its own id
    /// (unless the corner re-solve merges it with an equal neighbour it
    /// runs into, into one blend under a fresh id as any merged blend) and
    /// with its edges found again on the geometry as it is now. Each takes
    /// a fresh place in the order, after every blend present: the order is
    /// the order of application.
    ///
    /// # Errors
    /// `DependentBlend` when one of them cannot be put back.
    ///
    /// None spreads onto `off`, the segments of blends that stay off while
    /// they go back, nor onto another of `dependents`.
    pub(crate) fn rewind_blends(
        &self,
        dependents: &[Dependent],
        off: &[super::edit::Segment],
    ) -> Result<Object, BlendError> {
        self.rewind_with(dependents, off, false)
    }

    /// [`Object::rewind_blends`] that leaves off, removed, each blend that
    /// cannot be put back (its edges stay sharp, its record and tags gone),
    /// as a push beside blends does: a Resize or Remove refuses only where
    /// its own blend does not build.
    pub(crate) fn rewind_blends_dropping(
        &self,
        dependents: &[Dependent],
        off: &[super::edit::Segment],
    ) -> Object {
        self.rewind_with(dependents, off, true)
            .expect("a rewind that drops what fails does not fail")
    }

    fn rewind_with(
        &self,
        dependents: &[Dependent],
        off: &[super::edit::Segment],
        drop_failed: bool,
    ) -> Result<Object, BlendError> {
        let _reserved = super::ReservedBlendIds::new(dependents.iter().map(|d| d.id));
        // A blend left off stays sharp, so the ones put back are put back
        // again without it: a chain that stopped against its edge, expecting
        // it to be blended, may no longer end there.
        let mut off = off.to_vec();
        let mut kept: Vec<&Dependent> = dependents.iter().collect();
        loop {
            // One that fails after an earlier one went back by its pick (a
            // form below 4) may go back where they all go back as before
            // picks: the rewind is made once more so before failing.
            let out = match self.rewind_once(&kept, &off) {
                Err((_, true)) => super::without_pick_forms(|| self.rewind_once(&kept, &off)),
                out => out,
            };
            match out {
                Ok(cur) => return Ok(cur),
                Err(_) if !drop_failed => return Err(BlendError::DependentBlend),
                Err((i, _)) => {
                    off.extend(kept[i].spec.edges.iter().copied());
                    kept.remove(i);
                }
            }
        }
    }

    /// One pass of [`Object::rewind_blends`] over `dependents`, or the
    /// index of the first that cannot be put back, with whether one before
    /// it went back by a form of its pick (1 to 3).
    fn rewind_once(
        &self,
        dependents: &[&Dependent],
        off: &[super::edit::Segment],
    ) -> Result<Object, (usize, bool)> {
        let mut cur = self.clone();
        let mut by_pick = false;
        let by_pick_forms = || {
            let n = super::edit::blend_put_back_forms_for_test();
            n[0] + n[1] + n[2]
        };
        for (i, d) in dependents.iter().enumerate() {
            let mut spec = d.spec.locate(&cur).map_err(|_| (i, by_pick))?;
            spec.keep_off = Some(
                off.iter()
                    .copied()
                    .chain(
                        dependents
                            .iter()
                            .filter(|o| o.id != d.id)
                            .flat_map(|o| o.spec.edges.iter().copied()),
                    )
                    .collect(),
            );
            spec.put_back_later = dependents[i + 1..]
                .iter()
                .flat_map(|o| o.spec.edges.iter().copied())
                .collect();
            let before = by_pick_forms();
            cur = super::with_forced_blend_id(Some(d.id), || cur.put_back_by_pick(&spec))
                .map_err(|_| (i, by_pick))?
                .0;
            by_pick |= by_pick_forms() != before;
        }
        Ok(cur)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::MaterialId;

    fn square(z: f64, up: bool) -> Vec<Point3> {
        let mut r = vec![
            Point3::new(0.0, 0.0, z),
            Point3::new(1.0, 0.0, z),
            Point3::new(1.0, 1.0, z),
            Point3::new(0.0, 1.0, z),
        ];
        if !up {
            r.reverse();
        }
        r
    }

    /// A coplanar piece facing the other way does not lend its plane
    /// (review F1): an up-facing face takes the up-facing plane only.
    #[test]
    fn a_consumed_face_takes_a_plane_facing_its_way() {
        let up = Plane::from_polygon(&square(1.0, true)).unwrap();
        let down = Plane::from_polygon(&square(1.0, false)).unwrap();
        assert!(up.normal().z > 0.0 && down.normal().z < 0.0);
        let got = consumed_plane(&square(1.0, true), [down, up].into_iter()).unwrap();
        assert!(got.normal().z > 0.0);
        assert!(consumed_plane(&square(1.0, true), [down].into_iter()).is_none());
        assert!(
            consumed_plane(&square(1.0, false), [up, down].into_iter())
                .unwrap()
                .normal()
                .z
                < 0.0
        );
    }

    /// A face the blend rebuilt with its rings as they were but other
    /// attributes is stored whole with its piece, so a replay puts its
    /// attributes back (review F6).
    #[test]
    fn a_face_rebuilt_with_new_attributes_is_stored_whole() {
        let pts = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(0.0, 0.0, 1.0),
            Point3::new(1.0, 0.0, 1.0),
            Point3::new(1.0, 1.0, 1.0),
            Point3::new(0.0, 1.0, 1.0),
        ];
        let quads = vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ];
        let before = Object::from_polygons(&pts, &quads).unwrap();
        let top = before
            .faces()
            .keys()
            .find(|&f| before.faces()[f].plane.normal().z > 0.5)
            .unwrap();
        let ring: Vec<VertexId> = before
            .loop_half_edges(before.faces()[top].outer_loop)
            .map(|h| before.half_edges()[h].origin)
            .collect();
        let mut attrs = before.faces()[top].attrs();
        attrs.uv_frame = Some(crate::material::UvFrame {
            s: crate::math::Vec3::new(1.0, 0.0, 0.0),
            t: crate::math::Vec3::new(0.0, 1.0, 0.0),
            u0: 0.25,
            v0: 0.0,
        });
        let patch = PolyPatch {
            verts: ring.iter().map(|&v| PVert::Existing(v)).collect(),
            remove: vec![top],
            add: vec![PatchFace {
                outer: (0..ring.len()).collect(),
                holes: Vec::new(),
                attrs,
                plane: Some(before.faces()[top].plane),
            }],
            edge_meta: BTreeMap::new(),
            expect_watertight: true,
        };
        let after = before.apply_patch(&patch).unwrap().object;
        let edge = before.edges().keys().next().unwrap();
        let spec = BlendSpec {
            pick: None,
            edges: vec![edge],
            profile: BlendProfile::Round {
                radius: 0.1,
                segments: 4,
            },
            primary: None,
            corners: CornerStyle::Default,
            stops: None,
            handles: Vec::new(),
        };
        let rec = capture(&before, &after, BlendId(1), &spec.into()).unwrap();
        assert!(rec.trimmed.is_empty());
        assert_eq!(rec.consumed.len(), 1);
        assert_eq!(rec.consumed[0].attrs, before.faces()[top].attrs());
        assert_eq!(rec.pieces.len(), 1);
    }

    /// Replay pairs pieces with the stored faces as capture does, one to
    /// one first: where two faces on one plane are stored whole and both
    /// pieces lie nearer one of them, each face still takes its own
    /// piece's paint and dictionary.
    #[test]
    fn two_coplanar_whole_faces_each_keep_their_own_pieces_paint() {
        // A box 5 long whose top is cut at x = 0.5, 1 and 1.5.
        let xs = [0.0, 0.5, 1.0, 1.5, 5.0];
        let mut pts = Vec::new();
        for z in [0.0, 1.0] {
            for y in [0.0, 1.0] {
                pts.extend(xs.iter().map(|&x| Point3::new(x, y, z)));
            }
        }
        let at = |x: usize, y: usize, z: usize| z * 10 + y * 5 + x;
        let mut quads = Vec::new();
        for i in 0..4 {
            quads.push(vec![
                at(i, 0, 1),
                at(i + 1, 0, 1),
                at(i + 1, 1, 1),
                at(i, 1, 1),
            ]);
        }
        let mut bottom: Vec<usize> = (0..5).map(|x| at(x, 1, 0)).collect();
        bottom.extend((0..5).rev().map(|x| at(x, 0, 0)));
        quads.push(bottom);
        for (y, forward) in [(0, true), (1, false)] {
            let mut low: Vec<usize> = (0..5).map(|x| at(x, y, 0)).collect();
            let mut high: Vec<usize> = (0..5).rev().map(|x| at(x, y, 1)).collect();
            low.append(&mut high);
            if !forward {
                low.reverse();
            }
            quads.push(low);
        }
        quads.push(vec![at(0, 0, 0), at(0, 0, 1), at(0, 1, 1), at(0, 1, 0)]);
        quads.push(vec![at(4, 0, 0), at(4, 1, 0), at(4, 1, 1), at(4, 0, 1)]);
        let mut obj = Object::from_polygons(&pts, &quads).unwrap();
        let top_from = |obj: &Object, x: f64| {
            obj.faces()
                .iter()
                .find(|(f, face)| {
                    face.plane.normal().z > 0.5
                        && obj
                            .loop_positions(obj.faces()[*f].outer_loop)
                            .map(|p| p.x)
                            .fold(f64::INFINITY, f64::min)
                            == x
                })
                .map(|(f, _)| f)
                .unwrap()
        };
        // The pieces left of the face over 0..1 and of the face over 1..5,
        // each painted afterwards.
        let (first, second) = (top_from(&obj, 0.0), top_from(&obj, 1.0));
        let paint = |n: u64| MaterialId::from(slotmap::KeyData::from_ffi((1 << 32) | n));
        for (f, n) in [(first, 1), (second, 2)] {
            obj.faces[f].material = Some(paint(n));
            let mut dict = crate::attr::AttrDict::default();
            dict.insert(
                "piece".into(),
                [("n".into(), crate::attr::AttrValue::Int(n as i64))].into(),
            );
            obj.set_face_attrs(f, dict);
        }
        let stored = |x0: f64, x1: f64| StoredFace {
            outer: vec![
                Point3::new(x0, 0.0, 1.0),
                Point3::new(x1, 0.0, 1.0),
                Point3::new(x1, 1.0, 1.0),
                Point3::new(x0, 1.0, 1.0),
            ],
            holes: Vec::new(),
            attrs: FaceAttrs {
                material: None,
                back_material: None,
                uv_frame: None,
                surface: None,
                blend: None,
                attrs: crate::topo::AttrSlot::NONE,
            },
            dict: Default::default(),
        };
        let consumed = [stored(0.0, 1.0), stored(1.0, 5.0)];
        for order in [[first, second], [second, first]] {
            let kept = obj.kept_on_pieces(&consumed, &order);
            let got: Vec<_> = kept.iter().map(|(a, d)| (a.material, d.clone())).collect();
            let want: Vec<_> = [first, second]
                .iter()
                .map(|&f| (obj.faces()[f].material, obj.face_attrs(f).cloned().unwrap()))
                .collect();
            assert_eq!(got, want, "pieces in the order {order:?}");
        }
    }

    /// Holes match one to one (review F19): a piece listing one hole twice
    /// never matches a face with two different holes.
    #[test]
    fn holes_match_one_to_one() {
        let h = square(0.0, false);
        let k: Vec<Point3> = h.iter().map(|p| Point3::new(p.x + 5.0, p.y, p.z)).collect();
        assert!(holes_match(
            &[h.clone(), k.clone()],
            &[k.clone(), h.clone()]
        ));
        assert!(!holes_match(
            &[h.clone(), k.clone()],
            &[h.clone(), h.clone()]
        ));
        assert!(!holes_match(
            std::slice::from_ref(&h),
            &[h.clone(), h.clone()]
        ));
    }
}
