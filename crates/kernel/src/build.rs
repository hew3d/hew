//! Construction of `Object`s from indexed polygon soup.
//!
//! This is the only public construction path in M0. Invalid input fails with
//! a typed [`TopologyError`]; nothing is repaired silently (DEVELOPMENT.md rule 4).

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use slotmap::SecondaryMap;

use crate::attr::AttrDict;
use crate::error::TopologyError;
use crate::ids::{EdgeId, FaceId, HalfEdgeId, VertexId};
use crate::material::{FaceMaterial, UvFrame};
use crate::math::{Plane, Point3};
use crate::tol;
use crate::topo::{
    AttrSlot, Edge, Face, HalfEdge, Loop, LoopKind, Object, Shell, SurfaceRef, Vertex,
    WatertightState,
};

/// One face for [`Object::from_faces_with_holes`]: outer indices, hole
/// index lists, plane, material, UV frame, analytic surface, and attribute
/// dictionary (empty = none).
pub(crate) type FaceSpec = (
    Vec<usize>,
    Vec<Vec<usize>>,
    Plane,
    FaceMaterial,
    Option<UvFrame>,
    Option<SurfaceRef>,
    AttrDict,
);

/// Whether a mesh built at `plane_tol` is held to the import rules: a gate
/// wider than [`tol::PLANE_DIST`], and at least one face with a plane of
/// its own. An imported mesh may carry faces below the area cutoff (Model
/// Health lists and removes them), but only beside a real face: a mesh in
/// which no face has a plane of its own is not an object, so it is refused
/// as it always was.
fn import_lenient(positions: &[Point3], faces: &[Vec<usize>], plane_tol: f64) -> bool {
    plane_tol > crate::tol::PLANE_DIST
        && faces.iter().any(|polygon| {
            let pts: Option<Vec<Point3>> =
                polygon.iter().map(|&i| positions.get(i).copied()).collect();
            pts.is_some_and(|p| p.len() >= 3 && Plane::from_polygon(&p).is_ok())
        })
}

/// The plane face `face_index` is built on at gate `plane_tol`: the one
/// planarity rule of the builder, shared with the import split
/// ([`split_warped_import_faces`]) so the two never disagree. Errors are
/// the builder's own (bad index, degenerate ring, non-planar face).
fn face_plane(
    positions: &[Point3],
    face_index: usize,
    polygon: &[usize],
    face_holes: &[Vec<usize>],
    plane_tol: f64,
    imported: bool,
) -> Result<Plane, TopologyError> {
    // Plane is fit from the outer loop.
    let pts: Vec<Point3> = polygon
        .iter()
        .map(|&i| {
            positions
                .get(i)
                .copied()
                .ok_or(TopologyError::InvalidVertexIndex {
                    face: face_index,
                    index: i,
                })
        })
        .collect::<Result<_, _>>()?;
    // An imported face may be a ring smaller than the area cutoff
    // (D-70): the plane the file format accepts for it is its plane.
    let fit = Plane::from_polygon(&pts)
        .or_else(|e| {
            if imported {
                crate::serialize::outer_ring_plane(&pts, true)
            } else {
                Err(e)
            }
        })
        .map_err(|_| TopologyError::DegenerateFace { face: face_index })?;
    // The plane a saved file recomputes for this face must exist too
    // (the validator holds every live face to it). It is the face's
    // plane whenever every point fits it, so a file need not store
    // it (HEW_FILE_FORMAT.md §3.1); else the fit in ring order, as
    // a face far from the origin can need
    // ([`crate::serialize::own_ring_plane`]).
    let refit = crate::serialize::outer_ring_plane(&pts, imported)
        .map_err(|_| TopologyError::DegenerateFace { face: face_index })?;
    let fits = |plane: &Plane| {
        pts.iter()
            .all(|&p| plane.signed_distance(p).abs() <= plane_tol)
            && face_holes.iter().flatten().all(|&i| {
                positions
                    .get(i)
                    .is_some_and(|&p| plane.signed_distance(p).abs() <= plane_tol)
            })
    };
    // Planarity is checked for the outer loop AND every hole vertex
    // (a hole must lie in the face).
    if fits(&refit) {
        Ok(refit)
    } else if fits(&fit) {
        Ok(fit)
    } else {
        Err(TopologyError::NonPlanarFace { face: face_index })
    }
}

/// The faces of an imported mesh after [`split_warped_import_faces`].
pub(crate) struct ImportSplit {
    /// The new face list: every face that passed the gate as it was, and
    /// each split face replaced, in place, by its flat pieces.
    pub faces: Vec<Vec<usize>>,
    /// Holes parallel to `faces` (a split face's pieces carry none).
    pub holes: Vec<Vec<Vec<usize>>>,
    /// For each new face, the index of the recipe face it came from.
    pub origin: Vec<usize>,
    /// The new interior edges, as position-index pairs: the seams a split
    /// added, drawn soft so the face still reads as one.
    pub diagonals: Vec<[usize; 2]>,
    /// How many recipe faces were split.
    pub split: usize,
}

/// What [`split_warped_import_faces`] did with a mesh's warped faces.
pub(crate) struct SplitOutcome {
    /// The split mesh, `None` when no face was split.
    pub split: Option<ImportSplit>,
    /// Every warped recipe face left unsplit, in face order.
    pub unsplit: Vec<usize>,
    /// Those of `unsplit` left because the mesh's work allowance
    /// ([`SplitBudget`]) refused work on them, in face order.
    pub too_complex: Vec<usize>,
    /// Work units the twin-pair searches spent ([`split_twins`]), from an
    /// allowance of their own the size of the faces' exhaustive share.
    #[cfg_attr(not(test), allow(dead_code))]
    pub pair_spent: u64,
}

/// How much work one mesh's split may do, so that no imported mesh (a
/// warped face of tens of thousands of points, or thousands of warped
/// faces) can hold up `Document::ingest`. A unit is one point-in-triangle
/// or ear test, a few nanoseconds. The allowance grows with the mesh, so
/// the split costs at most a constant per corner on top of a fixed amount.
/// The exhaustive search ([`triangulate_reuse_free`]) may spend only half
/// of it, so the cheap ear clip always has room left. What a face cannot
/// afford is left unsplit, and the mesh is skipped with its own error, as
/// before the split existed. The allowance depends on the mesh alone, so
/// the same file gives the same result every time, and
/// [`crate::MeshRecipe::check_builds`] agrees with `ingest`.
pub(crate) struct SplitBudget {
    left: u64,
    exhaustive_left: u64,
    /// Whether a [`SplitBudget::charge`] was refused since the flag was
    /// last cleared: a face whose split then fails ran out of allowance.
    short: bool,
}

impl SplitBudget {
    /// The fixed part of a mesh's allowance (some tens of milliseconds).
    const BASE: u64 = 20_000_000;
    /// The allowance per corner (face and hole ring entry) of the mesh.
    const PER_CORNER: u64 = 200;

    pub(crate) fn for_corners(corners: usize) -> Self {
        let left = Self::BASE.saturating_add((corners as u64).saturating_mul(Self::PER_CORNER));
        SplitBudget {
            left,
            exhaustive_left: left / 2,
            short: false,
        }
    }

    /// Spends `units`; `false` (spending nothing) when they are not left.
    fn charge(&mut self, units: u64) -> bool {
        if units > self.left {
            self.short = true;
            return false;
        }
        self.left -= units;
        true
    }

    /// Spends `units` when they are left, for a choice between a costly
    /// path and a cheap one: a refusal here is not a shortfall of the face
    /// (the cheap path still runs), so it does not set `short`.
    fn try_charge(&mut self, units: u64) -> bool {
        if units > self.left {
            return false;
        }
        self.left -= units;
        true
    }

    /// Spends `units` of the exhaustive search's share.
    fn charge_exhaustive(&mut self, units: u64) -> bool {
        if units > self.exhaustive_left || units > self.left {
            return false;
        }
        self.exhaustive_left -= units;
        self.left -= units;
        true
    }
}

/// The diagonals each split face added, for
/// [`split_warped_import_faces`].
#[derive(Default)]
struct SplitNotes {
    /// Per face, every edge of its split that is not one of its ring
    /// edges, in the order the outcome lists them (faces in index order,
    /// which is the order they are split in).
    diagonals: BTreeMap<usize, Vec<[usize; 2]>>,
    /// Per face, the edges its split put in use that were not in use.
    added: BTreeMap<usize, Vec<(usize, usize)>>,
    /// How many entries `diagonals` holds in all.
    total: usize,
}

impl SplitNotes {
    /// Notes face `face`'s split `tris` and puts its diagonals in `used`.
    fn record(
        &mut self,
        face: usize,
        ring: &[usize],
        ring_holes: &[Vec<usize>],
        tris: &[[usize; 3]],
        used: &mut std::collections::BTreeSet<(usize, usize)>,
    ) {
        let ring_edges = ring_edge_set(ring, ring_holes);
        let new_edges: std::collections::BTreeSet<(usize, usize)> = tris
            .iter()
            .flat_map(|t| (0..3).map(move |k| edge_key(t[k], t[(k + 1) % 3])))
            .filter(|e| !ring_edges.contains(e))
            .collect();
        let mut added = Vec::new();
        for &(a, b) in &new_edges {
            if used.insert((a, b)) {
                added.push((a, b));
            }
        }
        self.total += new_edges.len();
        self.diagonals
            .insert(face, new_edges.iter().map(|&(a, b)| [a, b]).collect());
        self.added.insert(face, added);
    }

    /// Takes out of `used` the edges face `face`'s split put in use that no
    /// other face's split also has, and returns them. The scan is charged
    /// to `budget`'s exhaustive share; `None`, changing nothing, when that
    /// cannot pay for it.
    fn release(
        &self,
        face: usize,
        used: &mut std::collections::BTreeSet<(usize, usize)>,
        budget: &mut SplitBudget,
    ) -> Option<Vec<(usize, usize)>> {
        let mine = self.added.get(&face).map_or(0, Vec::len);
        if !budget.charge_exhaustive((mine as u64).saturating_mul(self.total as u64 + 1)) {
            return None;
        }
        let freed: Vec<(usize, usize)> = self
            .added
            .get(&face)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&(a, b)| {
                !self
                    .diagonals
                    .iter()
                    .any(|(&f, d)| f != face && d.contains(&[a, b]))
            })
            .collect();
        for e in &freed {
            used.remove(e);
        }
        Some(freed)
    }

    /// Drops face `face`'s notes, before it is split again.
    fn forget(&mut self, face: usize) {
        self.total -= self.diagonals.remove(&face).map_or(0, |d| d.len());
        self.added.remove(&face);
    }
}

/// Splits each face of an imported mesh that fails the import planarity
/// gate ([`face_plane`] at [`tol::IMPORT_PLANE_DIST`]) into triangles
/// along its own points: no point moves and none is added. A diagonal is
/// chosen, where the face allows, so that it is not an edge any other
/// face already uses (one that is would put a third and fourth face on
/// that edge); that holds for faces with holes too. When the later of two
/// hole-free faces over the same corners has no such split, the earlier
/// one is split again together with it ([`split_twins`]); a pair that
/// splits one face at a time is split as before. A face that fails for
/// any other reason is left for the builder to name, and so is a face the
/// mesh's work allowance ([`SplitBudget`]) cannot pay for; the outcome
/// lists those. No split when no face fails the gate. A change Hew makes on its own while reading a
/// file, so the caller reports it (DEVELOPMENT.md rule 4).
pub(crate) fn split_warped_import_faces(
    positions: &[Point3],
    faces: &[Vec<usize>],
    holes: &[Vec<Vec<usize>>],
) -> SplitOutcome {
    let plane_tol = tol::IMPORT_PLANE_DIST;
    let lenient = import_lenient(positions, faces, plane_tol);
    let no_holes: Vec<Vec<usize>> = Vec::new();
    let holes_of = |i: usize| holes.get(i).map(|v| v.as_slice()).unwrap_or(&no_holes);
    let warped: Vec<usize> = (0..faces.len())
        .filter(|&i| {
            faces[i].len() >= 3
                && matches!(
                    face_plane(positions, i, &faces[i], holes_of(i), plane_tol, lenient),
                    Err(TopologyError::NonPlanarFace { .. })
                )
        })
        .collect();
    let mut too_complex: Vec<usize> = Vec::new();
    let mut unsplit: Vec<usize> = Vec::new();
    if warped.is_empty() {
        return SplitOutcome {
            split: None,
            unsplit,
            too_complex,
            pair_spent: 0,
        };
    }
    let corners: usize = faces.iter().map(Vec::len).sum::<usize>()
        + holes.iter().flatten().map(Vec::len).sum::<usize>();
    let mut budget = SplitBudget::for_corners(corners);
    // The allowance of every pair search in the mesh together, the size of
    // the faces' own exhaustive share, spent and never given back.
    let mut pairs = SplitBudget::for_corners(corners);
    // Every undirected edge the mesh already has, outer rings and holes.
    let mut used: std::collections::BTreeSet<(usize, usize)> = std::collections::BTreeSet::new();
    for (i, f) in faces.iter().enumerate() {
        for ring in std::iter::once(f).chain(holes_of(i).iter()) {
            for k in 0..ring.len() {
                used.insert(edge_key(ring[k], ring[(k + 1) % ring.len()]));
            }
        }
    }
    // Two warped hole-free faces over the same corners (the coincident
    // faces of a zero-thickness pillow, say), later face to earlier. The
    // later one's split has to avoid every diagonal of the earlier one's,
    // and a split chosen for the earlier face alone can leave it none.
    let mut twin_of: BTreeMap<usize, usize> = BTreeMap::new();
    {
        let mut by_corners: BTreeMap<Vec<usize>, Vec<usize>> = BTreeMap::new();
        for &i in &warped {
            if holes_of(i).is_empty() {
                let mut key = faces[i].clone();
                key.sort_unstable();
                by_corners.entry(key).or_default().push(i);
            }
        }
        for group in by_corners.values() {
            if let [a, b] = group[..] {
                twin_of.insert(b, a);
            }
        }
    }
    let mut pieces: BTreeMap<usize, Vec<[usize; 3]>> = BTreeMap::new();
    let mut notes = SplitNotes::default();
    for &i in &warped {
        budget.short = false;
        // The later twin, its partner already split, on a ring the search
        // takes: its own split is tried as for any face (a reuse-free one,
        // else the ear clip). Only when it has no reuse-free split is the
        // partner split again together with it ([`split_twins`]), and that
        // search is paid from its own allowance (`pairs`), never from
        // `budget`, so the faces' own splits cost what they cost one at a
        // time. A failed search puts the edges in use back as they were.
        if let Some(&first) = twin_of.get(&i)
            && pieces.contains_key(&first)
            && faces[i].len() <= REUSE_FREE_MAX_RING
            && let Some((p2, _)) = project_ring(positions, &faces[i])
        {
            let mut tris = triangulate_reuse_free(&faces[i], &p2, &used, &mut budget);
            if tris.is_none()
                && let Some(freed) = notes.release(first, &mut used, &mut pairs)
            {
                if let Some((ta, tb)) =
                    split_twins(positions, &faces[first], &faces[i], &mut used, &mut pairs)
                {
                    notes.forget(first);
                    notes.record(first, &faces[first], &[], &ta, &mut used);
                    pieces.insert(first, ta);
                    tris = Some(tb);
                } else {
                    used.extend(freed);
                }
            }
            let Some(tris) = tris.or_else(|| clip_greedy(&faces[i], &p2, &used, &mut budget))
            else {
                unsplit.push(i);
                if budget.short {
                    too_complex.push(i);
                }
                continue;
            };
            notes.record(i, &faces[i], &[], &tris, &mut used);
            pieces.insert(i, tris);
            continue;
        }
        let tris = if holes_of(i).is_empty() {
            clip_avoiding(positions, &faces[i], &used, &mut budget)
        } else {
            clip_with_holes(positions, &faces[i], holes_of(i), &used, &mut budget)
        };
        let Some(tris) = tris else {
            unsplit.push(i);
            if budget.short {
                too_complex.push(i);
            }
            continue;
        };
        notes.record(i, &faces[i], holes_of(i), &tris, &mut used);
        pieces.insert(i, tris);
    }
    let diagonals: Vec<[usize; 2]> = notes.diagonals.into_values().flatten().collect();
    let pair_spent = SplitBudget::for_corners(corners).exhaustive_left - pairs.exhaustive_left;
    if pieces.is_empty() {
        return SplitOutcome {
            split: None,
            unsplit,
            too_complex,
            pair_spent,
        };
    }
    let mut out = ImportSplit {
        faces: Vec::with_capacity(faces.len() + 2 * pieces.len()),
        holes: Vec::with_capacity(faces.len() + 2 * pieces.len()),
        origin: Vec::with_capacity(faces.len() + 2 * pieces.len()),
        diagonals,
        split: pieces.len(),
    };
    for (i, f) in faces.iter().enumerate() {
        match pieces.get(&i) {
            Some(tris) => {
                for t in tris {
                    out.faces.push(t.to_vec());
                    out.holes.push(Vec::new());
                    out.origin.push(i);
                }
            }
            None => {
                out.faces.push(f.clone());
                out.holes.push(holes_of(i).to_vec());
                out.origin.push(i);
            }
        }
    }
    SplitOutcome {
        split: Some(out),
        unsplit,
        too_complex,
        pair_spent,
    }
}

/// An undirected edge as an ordered pair of position indices.
fn edge_key(a: usize, b: usize) -> (usize, usize) {
    if a < b { (a, b) } else { (b, a) }
}

/// The undirected edges of a face's outer ring and holes.
fn ring_edge_set(
    ring: &[usize],
    holes: &[Vec<usize>],
) -> std::collections::BTreeSet<(usize, usize)> {
    std::iter::once(ring)
        .chain(holes.iter().map(Vec::as_slice))
        .flat_map(|r| (0..r.len()).map(move |k| edge_key(r[k], r[(k + 1) % r.len()])))
        .collect()
}

/// Twice the signed area of the 2D triangle `a b c` (positive when CCW).
fn cross2(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// A triangle's shape: area over the sum of its squared edge lengths
/// (largest for an equilateral triangle). A sliver's plane is
/// ill-conditioned far from the origin and can miss the gate itself.
fn tri_quality(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    let d2 = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2);
    cross2(a, b, c) / (d2(a, b) + d2(b, c) + d2(c, a))
}

/// The face's projection onto the plane of its Newell normal: 2D points
/// parallel to `ring`, or `None` for a ring with no normal.
fn project_ring(
    positions: &[Point3],
    ring: &[usize],
) -> Option<(Vec<[f64; 2]>, crate::math::Vec3)> {
    let pts: Vec<Point3> = ring
        .iter()
        .map(|&i| positions.get(i).copied())
        .collect::<Option<_>>()?;
    let normal = Plane::from_polygon(&pts)
        .or_else(|_| Plane::from_polygon_import(&pts))
        .ok()?
        .normal();
    let (u, v) = crate::triangulate::plane_basis(normal);
    let o = pts[0];
    Some((
        pts.iter()
            .map(|&p| {
                let d = p - o;
                [d.dot(u), d.dot(v)]
            })
            .collect(),
        normal,
    ))
}

/// Triangulates a hole-free ring (CCW about its Newell normal) into
/// triangles of its own points. A triangulation none of whose diagonals is
/// in `used` is taken when one exists and the budget allows the search
/// ([`triangulate_reuse_free`], the best-shaped such); otherwise the ear
/// clip of [`clip_greedy`]. `None` when the ring cannot be clipped (a
/// self-crossing ring, say) or the budget runs out.
fn clip_avoiding(
    positions: &[Point3],
    ring: &[usize],
    used: &std::collections::BTreeSet<(usize, usize)>,
    budget: &mut SplitBudget,
) -> Option<Vec<[usize; 3]>> {
    let (p2, _) = project_ring(positions, ring)?;
    if let Some(tris) = triangulate_reuse_free(ring, &p2, used, budget) {
        return Some(tris);
    }
    clip_greedy(ring, &p2, used, budget)
}

/// One candidate ear in [`clip_greedy`]'s queue, ordered so the queue's
/// top is the ear the clip takes: one whose diagonal is free first, then
/// the best shaped, then the latest along the ring.
struct Ear {
    free: bool,
    quality: f64,
    at: usize,
    stamp: u32,
}

impl PartialEq for Ear {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == std::cmp::Ordering::Equal
    }
}
impl Eq for Ear {}
impl PartialOrd for Ear {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Ear {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.free
            .cmp(&other.free)
            .then(self.quality.total_cmp(&other.quality))
            .then(self.at.cmp(&other.at))
            .then(self.stamp.cmp(&other.stamp))
    }
}

/// Ear-clips a hole-free ring (2D points `p2`, CCW) into triangles of its
/// own points, each time clipping the best-shaped ear, preferring an ear
/// whose diagonal is not in `used`. The ears wait in a priority queue and
/// only the two neighbours of a clipped ear are tested again; an ear is
/// tested against the ring's non-convex points only (an ear triangle that
/// holds any point of a simple ring holds a reflex one), so the clip costs
/// about n log n for a convex ring and n times the reflex count at worst,
/// each test charged to `budget`. `None` when the ring cannot be clipped,
/// when the last triangle would have no area (a ring that is not simple),
/// or when the budget runs out.
fn clip_greedy(
    ring: &[usize],
    p2: &[[f64; 2]],
    used: &std::collections::BTreeSet<(usize, usize)>,
    budget: &mut SplitBudget,
) -> Option<Vec<[usize; 3]>> {
    let n = ring.len();
    if n < 3 || p2.len() != n {
        return None;
    }
    let mut prev: Vec<usize> = (0..n).map(|k| (k + n - 1) % n).collect();
    let mut next: Vec<usize> = (0..n).map(|k| (k + 1) % n).collect();
    let mut alive = vec![true; n];
    let mut stamp = vec![0u32; n];
    let turn = |k: usize, prev: &[usize], next: &[usize]| cross2(p2[prev[k]], p2[k], p2[next[k]]);
    // Live points that are not strictly convex: the only ones that can lie
    // in an ear triangle of a simple ring.
    let mut reflex: std::collections::BTreeSet<usize> =
        (0..n).filter(|&k| turn(k, &prev, &next) <= 0.0).collect();
    let mut added: std::collections::BTreeSet<(usize, usize)> = std::collections::BTreeSet::new();
    let mut tris = Vec::with_capacity(n.saturating_sub(2));
    // The ear at `k` as the ring stands, `Ok(None)` when it is not one,
    // `Err(())` when the budget cannot pay for the test.
    let ear = |k: usize,
               prev: &[usize],
               next: &[usize],
               reflex: &std::collections::BTreeSet<usize>,
               added: &std::collections::BTreeSet<(usize, usize)>,
               budget: &mut SplitBudget|
     -> Result<Option<(bool, f64)>, ()> {
        if !budget.charge(1 + reflex.len() as u64) {
            return Err(());
        }
        let (a, c) = (prev[k], next[k]);
        if cross2(p2[a], p2[k], p2[c]) <= 0.0 {
            return Ok(None);
        }
        let d = edge_key(ring[a], ring[c]);
        if added.contains(&d) {
            return Ok(None);
        }
        let corners = [ring[a], ring[k], ring[c]];
        let blocked = reflex.iter().any(|&m| {
            m != a
                && m != k
                && m != c
                && !corners.contains(&ring[m])
                && cross2(p2[a], p2[k], p2[m]) >= 0.0
                && cross2(p2[k], p2[c], p2[m]) >= 0.0
                && cross2(p2[c], p2[a], p2[m]) >= 0.0
        });
        if blocked {
            return Ok(None);
        }
        Ok(Some((!used.contains(&d), tri_quality(p2[a], p2[k], p2[c]))))
    };
    let mut queue = std::collections::BinaryHeap::new();
    for k in 0..n {
        if let Some((free, quality)) = ear(k, &prev, &next, &reflex, &added, budget).ok()? {
            queue.push(Ear {
                free,
                quality,
                at: k,
                stamp: 0,
            });
        }
    }
    let mut live = n;
    while live > 3 {
        let e = queue.pop()?;
        if !alive[e.at] || e.stamp != stamp[e.at] {
            continue;
        }
        let k = e.at;
        let (a, c) = (prev[k], next[k]);
        // A diagonal clipped since the ear was queued blocks it until a
        // neighbour changes (which queues it again).
        if added.contains(&edge_key(ring[a], ring[c])) {
            continue;
        }
        tris.push([ring[a], ring[k], ring[c]]);
        added.insert(edge_key(ring[a], ring[c]));
        alive[k] = false;
        reflex.remove(&k);
        next[a] = c;
        prev[c] = a;
        live -= 1;
        for x in [a, c] {
            if turn(x, &prev, &next) <= 0.0 {
                reflex.insert(x);
            } else {
                reflex.remove(&x);
            }
        }
        for x in [a, c] {
            stamp[x] += 1;
            if live > 3
                && let Some((free, quality)) = ear(x, &prev, &next, &reflex, &added, budget).ok()?
            {
                queue.push(Ear {
                    free,
                    quality,
                    at: x,
                    stamp: stamp[x],
                });
            }
        }
    }
    let k = (0..n).find(|&k| alive[k])?;
    let (a, c) = (prev[k], next[k]);
    // The last triangle is what the ring leaves; on a ring that is not
    // simple it can be flat or turned over, which is no split.
    if cross2(p2[a], p2[k], p2[c]) <= 0.0 {
        return None;
    }
    tris.push([ring[a], ring[k], ring[c]]);
    Some(tris)
}

/// The longest ring [`triangulate_reuse_free`] searches (its cost grows as
/// the fourth power of the ring's length). For a face with holes the ring
/// is the bridged one: the outer corners plus each hole's corners and two.
const REUSE_FREE_MAX_RING: usize = 64;

/// The triangulation of the ring (2D points `p2`, CCW) into triangles of
/// its own points that uses no diagonal in `used` and whose worst triangle
/// is as well shaped as possible (area over the squared edge lengths), by
/// an interval search over empty triangles on each span. A point that is
/// one of a triangle's corners by index (the ring of a face with its holes
/// bridged in visits a point twice) does not count as inside it. `None`
/// when no such triangulation exists, the ring is too long to search, or
/// the budget's share for the search cannot pay for it.
fn triangulate_reuse_free(
    ring: &[usize],
    p2: &[[f64; 2]],
    used: &std::collections::BTreeSet<(usize, usize)>,
    budget: &mut SplitBudget,
) -> Option<Vec<[usize; 3]>> {
    let n = ring.len();
    if !(4..=REUSE_FREE_MAX_RING).contains(&n) {
        return None;
    }
    // The search's worst case: every triple of points, each tested
    // against every point. Charged before it starts, so it never stops
    // half way.
    let cost = (n * (n - 1) * (n - 2) / 6 * n) as u64;
    if !budget.charge_exhaustive(cost) {
        return None;
    }
    let free = |a: usize, b: usize| b == a + 1 || !used.contains(&edge_key(ring[a], ring[b]));
    // best[i][j]: (worst quality, split point) of the span i..=j, if any.
    let mut best: Vec<Vec<Option<(f64, usize)>>> = vec![vec![None; n]; n];
    for i in 0..n - 1 {
        best[i][i + 1] = Some((f64::INFINITY, i));
    }
    for len in 2..n {
        for i in 0..n - len {
            let j = i + len;
            let mut pick: Option<(f64, usize)> = None;
            for k in i + 1..j {
                let (Some((q1, _)), Some((q2, _))) = (best[i][k], best[k][j]) else {
                    continue;
                };
                if !free(i, k) || !free(k, j) {
                    continue;
                }
                if cross2(p2[i], p2[k], p2[j]) <= 0.0 {
                    continue;
                }
                let corners = [ring[i], ring[k], ring[j]];
                let empty = !(0..n).any(|m| {
                    m != i
                        && m != k
                        && m != j
                        && !corners.contains(&ring[m])
                        && cross2(p2[i], p2[k], p2[m]) >= 0.0
                        && cross2(p2[k], p2[j], p2[m]) >= 0.0
                        && cross2(p2[j], p2[i], p2[m]) >= 0.0
                });
                if !empty {
                    continue;
                }
                let q = tri_quality(p2[i], p2[k], p2[j]);
                let worst = q.min(q1).min(q2);
                if pick.is_none_or(|(w, _)| worst > w) {
                    pick = Some((worst, k));
                }
            }
            best[i][j] = pick;
        }
    }
    best[0][n - 1]?;
    let mut tris = Vec::with_capacity(n - 2);
    let mut stack = vec![(0, n - 1)];
    while let Some((i, j)) = stack.pop() {
        if j == i + 1 {
            continue;
        }
        let (_, k) = best[i][j]?;
        tris.push([ring[i], ring[k], ring[j]]);
        stack.push((i, k));
        stack.push((k, j));
    }
    Some(tris)
}

/// A face's split: triangles of position indices.
type Triangles = Vec<[usize; 3]>;

/// Splits two warped hole-free faces over the same corners (`a` and `b`,
/// typically one ring and its reverse) so that no diagonal is in both
/// splits or in `used`. The same diagonal in both would carry four faces;
/// taking the mirror of `a`'s split for `b` does exactly that, so the two
/// splits must be disjoint. The best-shaped split of `a` is tried first;
/// when it leaves `b` no split, `a`'s splits are walked
/// ([`triangulation_ears`], [`walk_triangulations`], better-shaped
/// triangles first) until one leaves `b` a split, within the exhaustive
/// search's share of the budget. `used` is borrowed to try each split of
/// `a` against `b` and is left as it was found. `None` when no pair is
/// found.
fn split_twins(
    positions: &[Point3],
    a: &[usize],
    b: &[usize],
    used: &mut std::collections::BTreeSet<(usize, usize)>,
    budget: &mut SplitBudget,
) -> Option<(Triangles, Triangles)> {
    let (pa, _) = project_ring(positions, a)?;
    let (pb, _) = project_ring(positions, b)?;
    let ring_a = ring_edge_set(a, &[]);
    // `b`'s best split avoiding `used` and the diagonals of `ta`.
    let answer = |ta: &[[usize; 3]],
                  used: &mut std::collections::BTreeSet<(usize, usize)>,
                  budget: &mut SplitBudget| {
        let added: Vec<(usize, usize)> = ta
            .iter()
            .flat_map(|t| (0..3).map(move |k| edge_key(t[k], t[(k + 1) % 3])))
            .filter(|e| !ring_a.contains(e) && used.insert(*e))
            .collect();
        let tb = triangulate_reuse_free(b, &pb, used, budget);
        for e in &added {
            used.remove(e);
        }
        tb
    };
    let first = triangulate_reuse_free(a, &pa, used, budget)?;
    if let Some(tb) = answer(&first, used, budget) {
        return Some((first, tb));
    }
    let ears = triangulation_ears(a, &pa, used, budget)?;
    let mut found = None;
    let mut tris = Vec::with_capacity(a.len() - 2);
    walk_triangulations(
        a,
        &ears,
        &mut vec![(0, a.len() - 1)],
        &mut tris,
        budget,
        &mut |ta, budget| match answer(ta, used, budget) {
            Some(tb) => {
                found = Some((ta.to_vec(), tb));
                true
            }
            None => false,
        },
    );
    found
}

/// For the ring (2D points `p2`, CCW), `ears[i][j]`: the split points `k`
/// of the span `i..=j` whose triangle is one [`triangulate_reuse_free`]
/// accepts (empty, turning left, no diagonal in `used`) and whose two
/// sub-spans can be triangulated, the better-shaped triangle first. Each
/// triangulation of the ring that avoids `used` is one walk of this table
/// ([`walk_triangulations`]). `None` when the ring has no such
/// triangulation, is too long to search, or the exhaustive search's share
/// of the budget cannot pay for the table.
fn triangulation_ears(
    ring: &[usize],
    p2: &[[f64; 2]],
    used: &std::collections::BTreeSet<(usize, usize)>,
    budget: &mut SplitBudget,
) -> Option<Vec<Vec<Vec<usize>>>> {
    let n = ring.len();
    if !(4..=REUSE_FREE_MAX_RING).contains(&n) {
        return None;
    }
    let cost = (n * (n - 1) * (n - 2) / 6 * n) as u64;
    if !budget.charge_exhaustive(cost) {
        return None;
    }
    let free = |a: usize, b: usize| b == a + 1 || !used.contains(&edge_key(ring[a], ring[b]));
    let mut ears: Vec<Vec<Vec<usize>>> = vec![vec![Vec::new(); n]; n];
    let mut ok = vec![vec![false; n]; n];
    for i in 0..n - 1 {
        ok[i][i + 1] = true;
    }
    for len in 2..n {
        for i in 0..n - len {
            let j = i + len;
            let mut ks: Vec<(f64, usize)> = Vec::new();
            for k in i + 1..j {
                if !ok[i][k] || !ok[k][j] || !free(i, k) || !free(k, j) {
                    continue;
                }
                if cross2(p2[i], p2[k], p2[j]) <= 0.0 {
                    continue;
                }
                let corners = [ring[i], ring[k], ring[j]];
                let empty = !(0..n).any(|m| {
                    m != i
                        && m != k
                        && m != j
                        && !corners.contains(&ring[m])
                        && cross2(p2[i], p2[k], p2[m]) >= 0.0
                        && cross2(p2[k], p2[j], p2[m]) >= 0.0
                        && cross2(p2[j], p2[i], p2[m]) >= 0.0
                });
                if empty {
                    ks.push((tri_quality(p2[i], p2[k], p2[j]), k));
                }
            }
            ks.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)));
            ok[i][j] = !ks.is_empty();
            ears[i][j] = ks.into_iter().map(|(_, k)| k).collect();
        }
    }
    ok[0][n - 1].then_some(ears)
}

/// Calls `found` with each triangulation of the ring that the table
/// `ears` ([`triangulation_ears`]) allows, completing the spans still to
/// do (`spans`, left as it was found) each way in turn, until `found`
/// returns `true`. Each step is charged to the exhaustive search's share
/// of the budget; the walk stops when that runs out. Whether `found`
/// returned `true`.
fn walk_triangulations(
    ring: &[usize],
    ears: &[Vec<Vec<usize>>],
    spans: &mut Vec<(usize, usize)>,
    tris: &mut Vec<[usize; 3]>,
    budget: &mut SplitBudget,
    found: &mut dyn FnMut(&[[usize; 3]], &mut SplitBudget) -> bool,
) -> bool {
    let Some((i, j)) = spans.pop() else {
        return found(tris, budget);
    };
    let mut done = false;
    if j == i + 1 {
        done = walk_triangulations(ring, ears, spans, tris, budget, found);
    } else {
        for &k in &ears[i][j] {
            if !budget.charge_exhaustive(ring.len() as u64) {
                break;
            }
            tris.push([ring[i], ring[k], ring[j]]);
            spans.push((k, j));
            spans.push((i, k));
            done = walk_triangulations(ring, ears, spans, tris, budget, found);
            spans.pop();
            spans.pop();
            tris.pop();
            if done {
                break;
            }
        }
    }
    spans.push((i, j));
    done
}

/// Triangulates a warped face with holes about its Newell normal, its
/// corners mapped back to position indices. The general triangulation
/// ([`crate::triangulate::triangulate_face`]) costs about the square of
/// the face's corner count, so it runs only when the budget can pay that;
/// it is kept when none of its diagonals is in `used`. Otherwise each hole
/// is bridged into the ring along a chord no other face uses and the
/// bridged ring searched for a triangulation that avoids `used`
/// ([`bridged_reuse_free`], for bridged rings of at most
/// [`REUSE_FREE_MAX_RING`] points). When no such split is found the
/// general one is returned, and the builder names the edge it shares. A
/// face too large for the general triangulation is bridged and ear-clipped
/// within the budget instead ([`bridged_greedy`]); `None` when that fails
/// too, and the mesh is skipped with the face's own error.
fn clip_with_holes(
    positions: &[Point3],
    ring: &[usize],
    holes: &[Vec<usize>],
    used: &std::collections::BTreeSet<(usize, usize)>,
    budget: &mut SplitBudget,
) -> Option<Vec<[usize; 3]>> {
    let (_, normal) = project_ring(positions, ring)?;
    let corners = (ring.len() + holes.iter().map(Vec::len).sum::<usize>()) as u64;
    if !budget.try_charge(corners.saturating_mul(corners)) {
        return bridged_greedy(positions, ring, holes, normal, used, budget);
    }
    let pts = |r: &[usize]| -> Option<Vec<Point3>> {
        r.iter().map(|&i| positions.get(i).copied()).collect()
    };
    let outer = pts(ring)?;
    let hole_pts: Vec<Vec<Point3>> = holes.iter().map(|h| pts(h)).collect::<Option<_>>()?;
    let flat: Vec<usize> = ring.iter().chain(holes.iter().flatten()).copied().collect();
    let general: Option<Vec<[usize; 3]>> =
        crate::triangulate::triangulate_face(&outer, &hole_pts, normal)
            .ok()
            .and_then(|tris| {
                tris.into_iter()
                    .map(|t| Some([*flat.get(t[0])?, *flat.get(t[1])?, *flat.get(t[2])?]))
                    .collect()
            });
    let ring_edges = ring_edge_set(ring, holes);
    let reuses = |tris: &[[usize; 3]]| {
        tris.iter().any(|t| {
            (0..3).any(|k| {
                let e = edge_key(t[k], t[(k + 1) % 3]);
                !ring_edges.contains(&e) && used.contains(&e)
            })
        })
    };
    if general.as_deref().is_some_and(|t| !reuses(t)) {
        return general;
    }
    bridged_reuse_free(positions, ring, holes, normal, used, budget).or(general)
}

/// A point of a face ring with its projection: the position index and
/// `[x, y, z, u, v]` as the bridge test takes it.
type RingPoint = (usize, crate::triangulate::Pt5);

/// The face's outer ring and holes projected about `normal`, the holes
/// wound clockwise as the bridge test expects.
fn bridge_rings(
    positions: &[Point3],
    ring: &[usize],
    holes: &[Vec<usize>],
    normal: crate::math::Vec3,
) -> Option<(Vec<RingPoint>, Vec<Vec<RingPoint>>)> {
    let (u, v) = crate::triangulate::plane_basis(normal);
    let o = *positions.get(*ring.first()?)?;
    let pt5 = |i: usize| -> Option<crate::triangulate::Pt5> {
        let p = *positions.get(i)?;
        let d = p - o;
        Some([p.x, p.y, p.z, d.dot(u), d.dot(v)])
    };
    let outer: Vec<RingPoint> = ring
        .iter()
        .map(|&i| Some((i, pt5(i)?)))
        .collect::<Option<_>>()?;
    let mut hole_rings: Vec<Vec<RingPoint>> = Vec::new();
    for h in holes {
        let mut r: Vec<RingPoint> = h
            .iter()
            .map(|&i| Some((i, pt5(i)?)))
            .collect::<Option<_>>()?;
        let area: f64 = (0..r.len())
            .map(|k| {
                let (a, b) = (r[k].1, r[(k + 1) % r.len()].1);
                a[3] * b[4] - b[3] * a[4]
            })
            .sum();
        if area > 0.0 {
            r.reverse();
        }
        hole_rings.push(r);
    }
    Some((outer, hole_rings))
}

/// `ring` with `hole` spliced in along the bridge from `ring[k]` to
/// `hole[m]` (the bridge's two points each visited twice).
fn splice_hole(ring: &[RingPoint], k: usize, hole: &[RingPoint], m: usize) -> Vec<RingPoint> {
    let mut merged = Vec::with_capacity(ring.len() + hole.len() + 2);
    merged.extend_from_slice(&ring[..=k]);
    merged.extend((0..=hole.len()).map(|t| hole[(m + t) % hole.len()]));
    merged.extend_from_slice(&ring[k..]);
    merged
}

/// A split of a face with holes that uses no diagonal in `used`: each hole
/// is bridged into the ring along a chord that is not in `used` and that
/// [`crate::triangulate::bridge_is_valid`] accepts, and the bridged ring
/// is searched ([`triangulate_reuse_free`]). Every choice of bridges is
/// tried in a fixed order, as far as the budget allows. The search takes
/// bridged rings of at most [`REUSE_FREE_MAX_RING`] points (each hole adds
/// its corners and two), so a larger face is not searched. `None` when no
/// choice gives such a split.
fn bridged_reuse_free(
    positions: &[Point3],
    ring: &[usize],
    holes: &[Vec<usize>],
    normal: crate::math::Vec3,
    used: &std::collections::BTreeSet<(usize, usize)>,
    budget: &mut SplitBudget,
) -> Option<Vec<[usize; 3]>> {
    let bridged = ring.len() + holes.iter().map(|h| h.len() + 2).sum::<usize>();
    if bridged > REUSE_FREE_MAX_RING {
        return None;
    }
    let (outer, hole_rings) = bridge_rings(positions, ring, holes, normal)?;
    bridge_search(&outer, &hole_rings, used, budget)
}

/// [`bridged_reuse_free`]'s search: bridge the first of `holes` into
/// `ring` every valid way, recurse on the rest, and search the fully
/// bridged ring.
fn bridge_search(
    ring: &[RingPoint],
    holes: &[Vec<RingPoint>],
    used: &std::collections::BTreeSet<(usize, usize)>,
    budget: &mut SplitBudget,
) -> Option<Vec<[usize; 3]>> {
    let Some((hole, rest)) = holes.split_first() else {
        let idx: Vec<usize> = ring.iter().map(|&(i, _)| i).collect();
        let p2: Vec<[f64; 2]> = ring.iter().map(|&(_, p)| [p[3], p[4]]).collect();
        return triangulate_reuse_free(&idx, &p2, used, budget);
    };
    let ring5: Vec<crate::triangulate::Pt5> = ring.iter().map(|&(_, p)| p).collect();
    let hole5: Vec<crate::triangulate::Pt5> = hole.iter().map(|&(_, p)| p).collect();
    let rest5: Vec<Vec<crate::triangulate::Pt5>> = rest
        .iter()
        .map(|r| r.iter().map(|&(_, p)| p).collect())
        .collect();
    let others: usize = ring.len() + hole.len() + rest.iter().map(Vec::len).sum::<usize>();
    for k in 0..ring.len() {
        for m in 0..hole.len() {
            let (a, h) = (ring[k].0, hole[m].0);
            if a == h || used.contains(&edge_key(a, h)) {
                continue;
            }
            if [ring5[k][3], ring5[k][4]] == [hole5[m][3], hole5[m][4]] {
                continue;
            }
            if !budget.charge(others as u64) {
                return None;
            }
            if !crate::triangulate::bridge_is_valid(
                &ring5,
                k,
                &hole5,
                m,
                &rest5,
                &mut crate::triangulate::BridgeCounters::default(),
            ) {
                continue;
            }
            let merged = splice_hole(ring, k, hole, m);
            if let Some(tris) = bridge_search(&merged, rest, used, budget) {
                return Some(tris);
            }
        }
    }
    None
}

/// The split of a face with holes too large for the general
/// triangulation: each hole is bridged, in turn, along the shortest chord
/// no other face uses that [`crate::triangulate::bridge_is_valid`]
/// accepts, and the bridged ring is ear-clipped ([`clip_greedy`]). Each
/// bridge test is charged to the budget. `None` when a hole has no such
/// bridge within the budget or the clip fails.
fn bridged_greedy(
    positions: &[Point3],
    ring: &[usize],
    holes: &[Vec<usize>],
    normal: crate::math::Vec3,
    used: &std::collections::BTreeSet<(usize, usize)>,
    budget: &mut SplitBudget,
) -> Option<Vec<[usize; 3]>> {
    let (mut merged, hole_rings) = bridge_rings(positions, ring, holes, normal)?;
    for (i, hole) in hole_rings.iter().enumerate() {
        let rest = &hole_rings[i + 1..];
        let ring5: Vec<crate::triangulate::Pt5> = merged.iter().map(|&(_, p)| p).collect();
        let hole5: Vec<crate::triangulate::Pt5> = hole.iter().map(|&(_, p)| p).collect();
        let rest5: Vec<Vec<crate::triangulate::Pt5>> = rest
            .iter()
            .map(|r| r.iter().map(|&(_, p)| p).collect())
            .collect();
        let others = (merged.len() + hole.len() + rest.iter().map(Vec::len).sum::<usize>()) as u64;
        // Candidate bridges, shortest first (ties in ring order).
        if !budget.charge((merged.len() * hole.len()) as u64) {
            return None;
        }
        let d2 = |a: crate::triangulate::Pt5, b: crate::triangulate::Pt5| {
            (a[3] - b[3]).powi(2) + (a[4] - b[4]).powi(2)
        };
        let mut candidates: Vec<(f64, usize, usize)> = (0..merged.len())
            .flat_map(|k| (0..hole.len()).map(move |m| (k, m)))
            .filter(|&(k, m)| {
                let (a, h) = (merged[k].0, hole[m].0);
                a != h && !used.contains(&edge_key(a, h)) && d2(ring5[k], hole5[m]) > 0.0
            })
            .map(|(k, m)| (d2(ring5[k], hole5[m]), k, m))
            .collect();
        candidates.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
        let mut chosen = None;
        for (_, k, m) in candidates {
            if !budget.charge(others) {
                return None;
            }
            if crate::triangulate::bridge_is_valid(
                &ring5,
                k,
                &hole5,
                m,
                &rest5,
                &mut crate::triangulate::BridgeCounters::default(),
            ) {
                chosen = Some((k, m));
                break;
            }
        }
        let (k, m) = chosen?;
        merged = splice_hole(&merged, k, hole, m);
    }
    let idx: Vec<usize> = merged.iter().map(|&(i, _)| i).collect();
    let p2: Vec<[f64; 2]> = merged.iter().map(|&(_, p)| [p[3], p[4]]).collect();
    clip_greedy(&idx, &p2, used, budget)
}

impl Object {
    /// Builds an Object from positions and faces given as CCW-wound (seen
    /// from outside) index lists into `positions`.
    ///
    /// Rejects, with typed errors: empty input, out-of-range or repeated
    /// indices, degenerate or non-planar polygons, unreferenced vertices, and
    /// directed edges traversed twice (more than two faces on an edge, or
    /// inconsistent winding). Boundary edges are allowed: the result is then
    /// flagged [`WatertightState::Open`].
    pub fn from_polygons(
        positions: &[Point3],
        faces: &[Vec<usize>],
    ) -> Result<Object, TopologyError> {
        Object::from_polygons_impl(
            positions,
            faces,
            None,
            None,
            None,
            None,
            tol::PLANE_DIST,
            None,
        )
    }

    /// Like [`Object::from_polygons`], but assigns each face the material,
    /// per-face [`UvFrame`], analytic surface and attribute dictionary at
    /// the same index in the parallel slices (`attrs` empty = none, interned
    /// into the new Object's own table), at planarity gate `plane_tol`
    /// (never below [`tol::PLANE_DIST`]), recorded as the built object's
    /// planarity tolerance: the boolean assembler builds a result at its
    /// loosest operand's tolerance, so sub-faces of an imported face (flat
    /// only to [`tol::IMPORT_PLANE_DIST`]) are not refused as non-planar.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_polygons_with_attrs_tol(
        positions: &[Point3],
        faces: &[Vec<usize>],
        materials: &[FaceMaterial],
        uv_frames: &[Option<UvFrame>],
        surfaces: &[Option<SurfaceRef>],
        attrs: &[AttrDict],
        plane_tol: f64,
    ) -> Result<Object, TopologyError> {
        Object::from_polygons_impl(
            positions,
            faces,
            Some(materials),
            Some(uv_frames),
            Some(surfaces),
            Some(attrs),
            plane_tol.max(tol::PLANE_DIST),
            None,
        )
    }

    /// Like [`Object::from_polygons_with_attrs_tol`], but for
    /// *imported* foreign geometry: uses the wider [`tol::IMPORT_PLANE_DIST`]
    /// planarity gate so f32-quantized SketchUp/COLLADA faces (flat to ~0.1 mm
    /// but past the nanometer [`tol::PLANE_DIST`]) are accepted as the single
    /// planar polygon they represent instead of being skipped. Used by
    /// [`crate::document::Document::ingest`]. All other validation is identical.
    #[allow(dead_code)] // retained as a no-holes import convenience; superseded by
    // from_polygons_with_holes_import for the active ingest path
    pub(crate) fn from_polygons_with_materials_and_frames_import(
        positions: &[Point3],
        faces: &[Vec<usize>],
        materials: &[FaceMaterial],
        uv_frames: &[Option<UvFrame>],
    ) -> Result<Object, TopologyError> {
        Object::from_polygons_impl(
            positions,
            faces,
            Some(materials),
            Some(uv_frames),
            None,
            None,
            tol::IMPORT_PLANE_DIST,
            None,
        )
    }

    /// [`Object::from_polygons_with_holes_import`] with no holes, materials
    /// or UV frames, for the executable specs (an imported mesh built at
    /// [`tol::IMPORT_PLANE_DIST`]). Test support only.
    #[doc(hidden)]
    pub fn from_polygons_import_for_test(
        positions: &[Point3],
        faces: &[Vec<usize>],
    ) -> Result<Object, TopologyError> {
        let n = faces.len();
        Object::from_polygons_with_holes_import(
            positions,
            faces,
            &vec![Vec::new(); n],
            &vec![None; n],
            &vec![None; n],
        )
    }

    /// [`Object::from_polygons_with_holes_import`] with no materials or UV
    /// frames, for the executable specs (an imported mesh with holed faces,
    /// built at [`tol::IMPORT_PLANE_DIST`]). Test support only.
    #[doc(hidden)]
    pub fn from_polygons_with_holes_import_for_test(
        positions: &[Point3],
        faces: &[Vec<usize>],
        holes: &[Vec<Vec<usize>>],
    ) -> Result<Object, TopologyError> {
        let n = faces.len();
        Object::from_polygons_with_holes_import(
            positions,
            faces,
            holes,
            &vec![None; n],
            &vec![None; n],
        )
    }

    /// Import path for faces that may carry holes: `holes[i]` is face `i`'s list
    /// of inner-loop index lists (empty = no holes). Validated exactly like the
    /// hole-free import path (manifold edges incl. hole edges, planarity of outer
    /// + hole vertices, no unreferenced vertices) and built at
    ///
    /// `tol::IMPORT_PLANE_DIST`. Used by `crate::document::Document::ingest`.
    pub(crate) fn from_polygons_with_holes_import(
        positions: &[Point3],
        faces: &[Vec<usize>],
        holes: &[Vec<Vec<usize>>],
        materials: &[FaceMaterial],
        uv_frames: &[Option<UvFrame>],
    ) -> Result<Object, TopologyError> {
        Object::from_polygons_impl(
            positions,
            faces,
            Some(materials),
            Some(uv_frames),
            None,
            None,
            tol::IMPORT_PLANE_DIST,
            Some(holes),
        )
    }

    /// Native faces with holes at the strict [`tol::PLANE_DIST`] gate:
    /// `holes[i]` is face `i`'s inner-loop index lists, wound against its
    /// outer loop. Validated exactly like [`Object::from_polygons`]. Used
    /// by the cells search (wireframe faces §5.3), whose faces are drawn,
    /// not imported.
    pub(crate) fn from_polygons_with_holes(
        positions: &[Point3],
        faces: &[Vec<usize>],
        holes: &[Vec<Vec<usize>>],
    ) -> Result<Object, TopologyError> {
        Object::from_polygons_impl(
            positions,
            faces,
            None,
            None,
            None,
            None,
            tol::PLANE_DIST,
            Some(holes),
        )
    }

    /// The builder with every column and a caller-chosen planarity gate:
    /// what Mend rebuilds an object's polygon soup through
    /// (`repair::mend`), at the object's own `planarity_tol`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_polygons_full(
        positions: &[Point3],
        faces: &[Vec<usize>],
        holes: &[Vec<Vec<usize>>],
        materials: &[FaceMaterial],
        uv_frames: &[Option<UvFrame>],
        surfaces: &[Option<SurfaceRef>],
        plane_tol: f64,
    ) -> Result<Object, TopologyError> {
        Object::from_polygons_impl(
            positions,
            faces,
            Some(materials),
            Some(uv_frames),
            Some(surfaces),
            None,
            plane_tol,
            Some(holes),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn from_polygons_impl(
        positions: &[Point3],
        faces: &[Vec<usize>],
        materials: Option<&[FaceMaterial]>,
        uv_frames: Option<&[Option<UvFrame>]>,
        surfaces: Option<&[Option<SurfaceRef>]>,
        attrs: Option<&[AttrDict]>,
        plane_tol: f64,
        holes: Option<&[Vec<Vec<usize>>]>,
    ) -> Result<Object, TopologyError> {
        if faces.is_empty() || positions.is_empty() {
            return Err(TopologyError::EmptyObject);
        }

        let mut obj = Object::empty();
        // Record the planarity gate this object was built at, so the validator
        // (run on every later mutation and on load) holds it to the same bar —
        // strict for native, wider for imports.
        obj.planarity_tol = plane_tol;
        // Storage sized to the recipe up front: an element map that grew by
        // doubling would end up to twice the size its elements need, and
        // an imported document holds millions of them.
        let rings: usize = faces.iter().map(Vec::len).sum::<usize>()
            + holes
                .map(|h| h.iter().flatten().map(Vec::len).sum::<usize>())
                .unwrap_or(0);
        let inner: usize = holes.map(|h| h.iter().map(Vec::len).sum()).unwrap_or(0);
        obj.vertices.reserve(positions.len());
        obj.half_edges.reserve(rings);
        obj.loops.reserve(faces.len() + inner);
        obj.faces.reserve(faces.len());

        let vertex_ids: Vec<VertexId> = positions
            .iter()
            .map(|&p| {
                obj.vertices.insert(Vertex {
                    position: p,
                    outgoing: HalfEdgeId::default(),
                })
            })
            .collect();
        let mut used = vec![false; positions.len()];

        // Directed edge (origin, dest) -> the half-edge traversing it. A
        // BTreeMap (sorted by vertex-id pair), never a HashMap: its iteration
        // order (used to insert edges during twin-pairing below) must be
        // reproducible run-to-run for bit-for-bit determinism.
        let mut directed: BTreeMap<(VertexId, VertexId), HalfEdgeId> = BTreeMap::new();

        let no_holes: Vec<Vec<usize>> = Vec::new();
        // Import rules ([`import_lenient`]).
        let lenient = import_lenient(positions, faces, plane_tol);
        for (face_index, polygon) in faces.iter().enumerate() {
            if polygon.len() < 3 {
                return Err(TopologyError::DegenerateFace { face: face_index });
            }
            let face_holes: &[Vec<usize>] = holes
                .and_then(|h| h.get(face_index))
                .map(|v| v.as_slice())
                .unwrap_or(&no_holes);

            let plane = face_plane(
                positions, face_index, polygon, face_holes, plane_tol, lenient,
            )?;
            // Holes are disjoint (`TopologyError::HolesOverlap`): checked
            // here, always, so an import carrying overlapping holes is
            // refused typed, never built (the validator holds only native
            // objects to it, so old documents keep opening).
            if face_holes.len() >= 2 {
                let rings: Vec<Vec<Point3>> = face_holes
                    .iter()
                    .map(|h| {
                        h.iter()
                            .filter_map(|&i| positions.get(i).copied())
                            .collect()
                    })
                    .collect();
                if let Some((hole, other)) =
                    crate::geom2d::first_overlapping_holes(&rings, plane.normal())
                {
                    return Err(TopologyError::OverlappingHoles {
                        face: face_index,
                        hole,
                        other,
                    });
                }
            }

            // Create the face + its outer loop, then build outer and inner loops.
            let outer_loop_id = obj.loops.insert(Loop {
                face: FaceId::default(),
                first_half_edge: HalfEdgeId::default(),
                kind: LoopKind::Outer,
            });
            let face_id = obj.faces.insert(Face {
                outer_loop: outer_loop_id,
                inner_loops: Vec::new(),
                plane,
                material: materials.and_then(|m| m.get(face_index).copied()).flatten(),
                back_material: None,
                uv_frame: uv_frames.and_then(|f| f.get(face_index).copied()).flatten(),
                surface: surfaces.and_then(|s| s.get(face_index).copied()).flatten(),
                blend: None,
                attrs: AttrSlot::NONE,
            });
            if let Some(dict) = attrs.and_then(|a| a.get(face_index)) {
                let slot = obj.intern_attrs(dict.clone());
                obj.faces[face_id].attrs = slot;
            }
            obj.loops[outer_loop_id].face = face_id;
            build_validated_loop(
                &mut obj,
                &vertex_ids,
                polygon,
                outer_loop_id,
                &mut used,
                &mut directed,
                face_index,
            )?;

            for hole in face_holes {
                let inner_loop_id = obj.loops.insert(Loop {
                    face: face_id,
                    first_half_edge: HalfEdgeId::default(),
                    kind: LoopKind::Inner,
                });
                obj.faces[face_id].inner_loops.push(inner_loop_id);
                build_validated_loop(
                    &mut obj,
                    &vertex_ids,
                    hole,
                    inner_loop_id,
                    &mut used,
                    &mut directed,
                    face_index,
                )?;
            }
        }

        if let Some(index) = used.iter().position(|&u| !u) {
            return Err(TopologyError::UnreferencedVertex { index });
        }

        // Pair twins: the directed edge (a, b) matches (b, a) on the
        // neighbouring face. Unpaired half-edges sit on the mesh boundary.
        // One edge per unordered pair: a twinned pair counts once.
        obj.edges.reserve(
            directed
                .keys()
                .filter(|&&(a, b)| a < b || !directed.contains_key(&(b, a)))
                .count(),
        );
        for (&(a, b), &h) in &directed {
            match directed.get(&(b, a)) {
                Some(&t) => {
                    // Each unordered pair is processed once.
                    if a < b {
                        let edge = obj.edges.insert(Edge {
                            half_edge: h,
                            twin_half_edge: Some(t),
                            curve: None,
                            soft: false,
                            crease: false,
                            polygon: None,
                            attrs: AttrSlot::NONE,
                        });
                        obj.half_edges[h].edge = edge;
                        obj.half_edges[t].edge = edge;
                        obj.half_edges[h].twin = Some(t);
                        obj.half_edges[t].twin = Some(h);
                    }
                }
                None => {
                    let edge = obj.edges.insert(Edge {
                        half_edge: h,
                        twin_half_edge: None,
                        curve: None,
                        soft: false,
                        crease: false,
                        polygon: None,
                        attrs: AttrSlot::NONE,
                    });
                    obj.half_edges[h].edge = edge;
                }
            }
        }

        let all_faces: Vec<FaceId> = obj.faces.keys().collect();
        obj.shells.insert(Shell { faces: all_faces });

        obj.watertight = if obj.half_edges.values().all(|he| he.twin.is_some()) {
            WatertightState::Watertight
        } else {
            WatertightState::Open
        };

        obj.check_invariants();
        Ok(obj)
    }

    /// Paints the backs of a freshly built object's faces, in the order
    /// they were built (a fresh object's faces iterate in insertion order).
    pub(crate) fn set_built_back_materials(&mut self, backs: &[FaceMaterial]) {
        for ((_, f), &b) in self.faces.iter_mut().zip(backs) {
            f.back_material = b;
        }
    }

    /// Assigns blend tags to a freshly built object's faces, in build order
    /// (the order of the builder's `faces` input; a fresh slotmap iterates in
    /// insertion order). The builders take no blend column, exactly as with
    /// back materials ([`Object::set_built_back_materials`]).
    pub(crate) fn set_built_blends(&mut self, blends: &[Option<crate::topo::BlendTag>]) {
        for ((_, f), &b) in self.faces.iter_mut().zip(blends) {
            f.blend = b;
        }
    }

    /// Crate-internal construction path that supports faces with inner loops
    /// (holes). Used by [`Object::from_extrusion`].
    ///
    /// `faces` is a list of `(outer_indices, inner_loops, plane, material,
    /// uv_frame, surface, attrs)` tuples ([`FaceSpec`]) where
    /// `outer_indices` and each inner-loop list are index lists into
    /// `positions`. All winding must be consistent
    /// (outer CCW, inner CW seen from the face normal) — this function does
    /// not validate; callers are responsible. `material` is the face's
    /// material (`None` = default). `uv_frame` is the per-face affine UV
    /// frame ( ext.; `None` =  `world_size` fallback). `surface` is the
    /// face's analytic surface reference (`None` = plain planar face).
    /// `attrs` is the face's attribute dictionary (empty = none), interned
    /// into the new Object's table; every edge starts without one.
    ///
    /// The public signature/behaviour of [`Object::from_polygons`] is
    /// unchanged; this function is a separate, internal path.
    pub(crate) fn from_faces_with_holes(positions: &[Point3], faces: &[FaceSpec]) -> Object {
        let mut obj = Object::empty();

        // Insert all vertices.
        let vertex_ids: Vec<VertexId> = positions
            .iter()
            .map(|&p| {
                obj.vertices.insert(Vertex {
                    position: p,
                    // Will be set below.
                    outgoing: HalfEdgeId::default(),
                })
            })
            .collect();

        // Directed half-edge map for twin pairing: (origin, dest) -> HalfEdgeId.
        // BTreeMap (not HashMap) so the twin-pairing iteration below — which
        // assigns edge ids — is deterministic run-to-run.
        let mut directed: BTreeMap<(VertexId, VertexId), HalfEdgeId> = BTreeMap::new();
        let mut all_face_ids: Vec<FaceId> = Vec::new();

        for (outer_indices, hole_index_lists, plane, material, uv_frame, surface, attrs) in faces {
            // ---- outer loop ----
            let outer_loop_id = obj.loops.insert(Loop {
                face: FaceId::default(),
                first_half_edge: HalfEdgeId::default(),
                kind: LoopKind::Outer,
            });

            let face_id = obj.faces.insert(Face {
                outer_loop: outer_loop_id,
                inner_loops: Vec::new(),
                plane: *plane,
                material: *material,
                back_material: None,
                uv_frame: *uv_frame,
                surface: *surface,
                blend: None,
                attrs: AttrSlot::NONE,
            });
            if !attrs.is_empty() {
                let slot = obj.intern_attrs(attrs.clone());
                obj.faces[face_id].attrs = slot;
            }
            obj.loops[outer_loop_id].face = face_id;
            all_face_ids.push(face_id);

            build_loop(
                &mut obj,
                &vertex_ids,
                outer_indices,
                outer_loop_id,
                &mut directed,
            );

            // ---- inner loops (holes) ----
            for hole_indices in hole_index_lists {
                let inner_loop_id = obj.loops.insert(Loop {
                    face: face_id,
                    first_half_edge: HalfEdgeId::default(),
                    kind: LoopKind::Inner,
                });
                obj.faces[face_id].inner_loops.push(inner_loop_id);

                build_loop(
                    &mut obj,
                    &vertex_ids,
                    hole_indices,
                    inner_loop_id,
                    &mut directed,
                );
            }
        }

        // Pair twins.
        for (&(a, b), &h) in &directed {
            match directed.get(&(b, a)) {
                Some(&t) => {
                    if a < b {
                        let edge = obj.edges.insert(Edge {
                            half_edge: h,
                            twin_half_edge: Some(t),
                            curve: None,
                            soft: false,
                            crease: false,
                            polygon: None,
                            attrs: AttrSlot::NONE,
                        });
                        obj.half_edges[h].edge = edge;
                        obj.half_edges[t].edge = edge;
                        obj.half_edges[h].twin = Some(t);
                        obj.half_edges[t].twin = Some(h);
                    }
                }
                None => {
                    let edge = obj.edges.insert(Edge {
                        half_edge: h,
                        twin_half_edge: None,
                        curve: None,
                        soft: false,
                        crease: false,
                        polygon: None,
                        attrs: AttrSlot::NONE,
                    });
                    obj.half_edges[h].edge = edge;
                }
            }
        }

        // Update vertex outgoing pointers to any half-edge originating there.
        // Iterate the half-edge slotmap in its deterministic insertion order so
        // a vertex's cached `outgoing` is reproducible run-to-run; a
        // seed-dependent assignment here previously surfaced as a flaky
        // split_boundary_edge crash.
        for (h, he) in obj.half_edges.iter() {
            obj.vertices[he.origin].outgoing = h;
        }

        obj.shells.insert(Shell {
            faces: all_face_ids,
        });

        obj.watertight = if obj.half_edges.values().all(|he| he.twin.is_some()) {
            WatertightState::Watertight
        } else {
            WatertightState::Open
        };

        obj
    }

    /// Drop any per-edge circle claim ([`crate::topo::Edge::curve`]) that no
    /// longer describes its (possibly moved) endpoints — the map-or-drop
    /// discipline for `Edge::curve`, mirroring how `Face::surface` is dropped
    /// when a face leaves its chord plane (the true-curves design §4.2).
    ///
    /// Call at the tail of every op that moves a SUBSET of vertices, BEFORE
    /// validation: a subset move can carry a claim's endpoints off its stored
    /// circle (endpoints now `sqrt(r² + d²)` from the fixed center), and a
    /// stale claim panics `check_invariants` in debug or false-refuses at the
    /// release `validate` backstop — a spurious failure of an operation that
    /// has nothing to do with the circle. Dropping degrades gracefully to
    /// flat facets; a stale claim is never kept. The predicate is exactly the
    /// validator's edge-curve check, so anything kept here passes validation.
    /// The map half of map-or-drop for [`Edge::curve`](crate::topo::Edge::curve)
    /// under a rigid translate of a vertex subset: an edge whose endpoints were
    /// both carried by `sweep` is a chord of the same circle moved by `sweep`,
    /// so its claim moves with it. "Carried" is proven per endpoint, not
    /// inferred: the vertex is in `moved`, existed in `before` (the object
    /// prior to the op), and now sits at its `before` position plus `sweep`.
    /// A vertex the op left behind (a wall's bottom edge keeps the moved
    /// face's original ids at their original positions) or re-created fails
    /// the proof. The translated circle must also hold for both endpoints.
    /// Anything not mapped is left for
    /// [`drop_stale_edge_curves`](Object::drop_stale_edge_curves) to judge, so
    /// this never writes a claim the validator would reject.
    pub(crate) fn map_translated_edge_curves(
        &mut self,
        before: &Object,
        moved: &std::collections::BTreeSet<VertexId>,
        sweep: crate::math::Vec3,
    ) {
        let tol = self.planarity_tol;
        let mapped: Vec<(EdgeId, crate::sketch::CurveGeom)> = self
            .edges
            .iter()
            .filter_map(|(id, edge)| {
                let g = edge.curve?;
                let h = self.half_edges[edge.half_edge];
                let (va, vb) = (h.origin, self.half_edges[h.next].origin);
                let carried = |v: VertexId| {
                    moved.contains(&v)
                        && before.vertices.get(v).is_some_and(|b| {
                            (self.vertices[v].position - (b.position + sweep)).length() <= tol
                        })
                };
                if !(carried(va) && carried(vb)) {
                    return None;
                }
                let center = g.center + sweep;
                let on = |v: VertexId| {
                    ((self.vertices[v].position - center).length() - g.radius).abs() <= tol
                };
                (on(va) && on(vb)).then_some((
                    id,
                    crate::sketch::CurveGeom {
                        center,
                        radius: g.radius,
                    },
                ))
            })
            .collect();
        for (id, g) in mapped {
            self.edges[id].curve = Some(g);
        }
        // A regular polygon's side carried with the sweep keeps its mark,
        // moved with it (its pieces need not end on the circumcircle).
        let polys: Vec<(EdgeId, crate::sketch::CurveGeom)> = self
            .edges
            .iter()
            .filter_map(|(id, edge)| {
                let g = edge.polygon?;
                let h = self.half_edges[edge.half_edge];
                let (va, vb) = (h.origin, self.half_edges[h.next].origin);
                let carried = |v: VertexId| {
                    moved.contains(&v)
                        && before.vertices.get(v).is_some_and(|b| {
                            (self.vertices[v].position - (b.position + sweep)).length() <= tol
                        })
                };
                (carried(va) && carried(vb)).then_some((
                    id,
                    crate::sketch::CurveGeom {
                        center: g.center + sweep,
                        radius: g.radius,
                    },
                ))
            })
            .collect();
        for (id, g) in polys {
            self.edges[id].polygon = Some(g);
        }
    }

    pub(crate) fn drop_stale_edge_curves(&mut self) {
        let tol = self.planarity_tol;
        let stale: Vec<crate::ids::EdgeId> = self
            .edges
            .iter()
            .filter_map(|(id, edge)| {
                let g = edge.curve?;
                let h = self.half_edges[edge.half_edge];
                let a = self.vertices[h.origin].position;
                let b = self.vertices[self.half_edges[h.next].origin].position;
                let holds = g.radius.is_finite()
                    && g.radius > crate::tol::POINT_MERGE
                    && ((a - g.center).length() - g.radius).abs() <= tol
                    && ((b - g.center).length() - g.radius).abs() <= tol;
                (!holds).then_some(id)
            })
            .collect();
        for id in stale {
            self.edges[id].curve = None;
        }
        // A polygon side (or a piece of one) still lies along a regular
        // polygon's side of its circumcircle.
        let stale: Vec<crate::ids::EdgeId> = self
            .edges
            .iter()
            .filter_map(|(id, edge)| {
                let g = edge.polygon?;
                let h = self.half_edges[edge.half_edge];
                let a = self.vertices[h.origin].position;
                let b = self.vertices[self.half_edges[h.next].origin].position;
                g.polygon_side_count(a, b).is_none().then_some(id)
            })
            .collect();
        for id in stale {
            self.edges[id].polygon = None;
        }
    }

    /// Exports the mesh back to indexed polygon soup (outer loops only; the
    /// M0 builder never creates holes).
    pub fn to_polygons(&self) -> (Vec<Point3>, Vec<Vec<usize>>) {
        let mut index_of: SecondaryMap<VertexId, usize> = SecondaryMap::new();
        let mut positions = Vec::with_capacity(self.vertices.len());
        for (vid, vertex) in &self.vertices {
            index_of.insert(vid, positions.len());
            positions.push(vertex.position);
        }
        let mut polygons = Vec::with_capacity(self.faces.len());
        for shell in self.shells.values() {
            for &face in &shell.faces {
                let outer = self.faces[face].outer_loop;
                polygons.push(
                    self.loop_half_edges(outer)
                        .map(|h| index_of[self.half_edges[h].origin])
                        .collect(),
                );
            }
        }
        (positions, polygons)
    }

    /// A single unit right triangle in the XY plane: the smallest valid open
    /// Object.
    pub fn triangle() -> Object {
        Object::from_polygons(
            &[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
            ],
            &[vec![0, 1, 2]],
        )
        .expect("unit triangle is valid by construction")
    }

    /// A unit corner tetrahedron: the smallest watertight Object.
    pub fn tetrahedron() -> Object {
        Object::from_polygons(
            &[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(0.0, 0.0, 1.0),
            ],
            &[
                vec![0, 2, 1], // bottom, outward -z
                vec![0, 3, 2], // outward -x
                vec![0, 1, 3], // outward -y
                vec![1, 2, 3], // slanted, outward (1,1,1)
            ],
        )
        .expect("unit tetrahedron is valid by construction")
    }
}

/// Inserts half-edges for `indices` into `loop_id`, wiring next/prev, and
/// records (origin, dest) → HalfEdgeId in `directed`.  Edge IDs and twins are
/// set by the caller after all faces have been processed.
fn build_loop(
    obj: &mut Object,
    vertex_ids: &[VertexId],
    indices: &[usize],
    loop_id: crate::ids::LoopId,
    directed: &mut BTreeMap<(VertexId, VertexId), HalfEdgeId>,
) {
    let ids: Vec<VertexId> = indices.iter().map(|&i| vertex_ids[i]).collect();
    let n = ids.len();
    let he_ids: Vec<HalfEdgeId> = ids
        .iter()
        .map(|&origin| {
            obj.half_edges.insert(HalfEdge {
                origin,
                twin: None,
                next: HalfEdgeId::default(),
                prev: HalfEdgeId::default(),
                edge: EdgeId::default(),
                loop_id,
            })
        })
        .collect();
    for k in 0..n {
        let h = he_ids[k];
        obj.half_edges[h].next = he_ids[(k + 1) % n];
        obj.half_edges[h].prev = he_ids[(k + n - 1) % n];
    }
    obj.loops[loop_id].first_half_edge = he_ids[0];
    for k in 0..n {
        directed.insert((ids[k], ids[(k + 1) % n]), he_ids[k]);
    }
}

/// Build one validated loop (outer or inner) for [`Object::from_polygons_impl`]:
/// resolves + range-checks indices, rejects a repeated index (`DegenerateFace`),
/// marks vertices used, wires the half-edge ring (next/prev/outgoing + the loop's
/// first half-edge), and registers each directed edge — returning
/// `NonManifoldEdge` if one is already taken. `loop_id`'s `Loop` and the owning
/// `Face` must already exist. Shared by the outer loop and every hole loop so
/// holes get identical validation (decision: import holes, Stage 2).
fn build_validated_loop(
    obj: &mut Object,
    vertex_ids: &[VertexId],
    indices: &[usize],
    loop_id: crate::ids::LoopId,
    used: &mut [bool],
    directed: &mut BTreeMap<(VertexId, VertexId), HalfEdgeId>,
    face_index: usize,
) -> Result<(), TopologyError> {
    if indices.len() < 3 {
        return Err(TopologyError::DegenerateFace { face: face_index });
    }
    let mut ids = Vec::with_capacity(indices.len());
    for &index in indices {
        let &vid = vertex_ids
            .get(index)
            .ok_or(TopologyError::InvalidVertexIndex {
                face: face_index,
                index,
            })?;
        ids.push(vid);
        used[index] = true;
    }
    let mut deduped = indices.to_vec();
    deduped.sort_unstable();
    deduped.dedup();
    if deduped.len() != indices.len() {
        return Err(TopologyError::DegenerateFace { face: face_index });
    }

    let he_ids: Vec<HalfEdgeId> = ids
        .iter()
        .map(|&origin| {
            obj.half_edges.insert(HalfEdge {
                origin,
                twin: None,
                next: HalfEdgeId::default(),
                prev: HalfEdgeId::default(),
                edge: EdgeId::default(),
                loop_id,
            })
        })
        .collect();
    let n = he_ids.len();
    for k in 0..n {
        let h = he_ids[k];
        obj.half_edges[h].next = he_ids[(k + 1) % n];
        obj.half_edges[h].prev = he_ids[(k + n - 1) % n];
        obj.vertices[ids[k]].outgoing = h;
    }
    obj.loops[loop_id].first_half_edge = he_ids[0];

    for k in 0..n {
        let key = (ids[k], ids[(k + 1) % n]);
        match directed.entry(key) {
            Entry::Occupied(_) => {
                return Err(TopologyError::NonManifoldEdge {
                    from: indices[k],
                    to: indices[(k + 1) % n],
                });
            }
            Entry::Vacant(slot) => {
                slot.insert(he_ids[k]);
            }
        }
    }
    Ok(())
}

impl Object {
    /// Adopt an importer's claims about this freshly built Object's edges
    /// and faces ([`crate::import::MeshExtra`]) wherever they hold, by the
    /// same predicates the validator enforces — a claim the geometry
    /// contradicts is dropped (claims are metadata; dropping one is not
    /// geometry repair). Endpoints match vertices within the Object's
    /// planarity tolerance. `native` is true for an import of Hew's own
    /// ([`crate::import::ImportSceneExtra::native`]), unless the mesh says
    /// otherwise ([`crate::import::MeshExtra::native`]); a run that is not
    /// Hew's has its circle claims enter only with a margin below the
    /// bound. Returns how many claims did not hold.
    pub(crate) fn adopt_import_claims(
        &mut self,
        extra: &crate::import::MeshExtra,
        native: bool,
    ) -> ClaimsHeld {
        let mut held = ClaimsHeld::default();
        if extra.soft_edges.is_empty() && extra.edge_curves.is_empty() && extra.surfaces.is_empty()
        {
            return held;
        }
        let native = extra.native.unwrap_or(native);
        let tol = self.planarity_tol;
        // Undirected edge by its two vertices.
        let mut by_pair: std::collections::BTreeMap<(VertexId, VertexId), EdgeId> =
            std::collections::BTreeMap::new();
        for (eid, e) in &self.edges {
            let he = &self.half_edges[e.half_edge];
            let a = he.origin;
            let b = self.half_edges[he.next].origin;
            by_pair.insert(if a < b { (a, b) } else { (b, a) }, eid);
        }
        // Vertices bucketed on a grid of the tolerance, so a lookup checks
        // its own and the neighboring cells.
        let cell = |p: Point3| -> [i64; 3] {
            // Clamped so a neighboring cell of an absurd coordinate can
            // still be named without overflowing.
            [p.x, p.y, p.z].map(|c| (c / tol.max(1e-12)).floor().clamp(-1e15, 1e15) as i64)
        };
        let mut grid: std::collections::BTreeMap<[i64; 3], Vec<VertexId>> =
            std::collections::BTreeMap::new();
        for (vid, v) in &self.vertices {
            grid.entry(cell(v.position)).or_default().push(vid);
        }
        let find = |p: Point3| -> Option<VertexId> {
            let c = cell(p);
            let mut best: Option<(f64, VertexId)> = None;
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        for &v in grid
                            .get(&[c[0] + dx, c[1] + dy, c[2] + dz])
                            .into_iter()
                            .flatten()
                        {
                            let d = (self.vertices[v].position - p).length();
                            if d <= tol && best.is_none_or(|(bd, _)| d < bd) {
                                best = Some((d, v));
                            }
                        }
                    }
                }
            }
            best.map(|(_, v)| v)
        };
        let edge_of = |[p, q]: [Point3; 2]| -> Option<EdgeId> {
            let (a, b) = (find(p)?, find(q)?);
            by_pair.get(&if a < b { (a, b) } else { (b, a) }).copied()
        };
        for &pair in &extra.soft_edges {
            match edge_of(pair) {
                // A soft edge is a seam between two faces.
                Some(e) if self.edges[e].twin_half_edge.is_some() => self.edges[e].soft = true,
                _ => held.dropped += 1,
            }
        }
        // A claim is tested on the vertices it will sit on, not on the
        // source's own end points: matching may pair an end with a vertex
        // up to `tol` away, and the validator and every later read test
        // the vertex. A foreign run must also leave the validator's bound
        // a margin of `POINT_MERGE`, so the rounding of a write and a
        // read (a unit conversion moves the center by an ULP) cannot tip
        // a claim adopted once out on the next open. A run Hew wrote held
        // its claims to the validator's bound already.
        let curve_tol = if native {
            tol
        } else {
            tol - crate::tol::POINT_MERGE
        };
        for &(pair, g) in &extra.edge_curves {
            let on = |v: VertexId| {
                ((self.vertices[v].position - g.center).length() - g.radius).abs() <= curve_tol
            };
            let Some(e) = edge_of(pair) else {
                held.dropped += 1;
                continue;
            };
            let he = &self.half_edges[self.edges[e].half_edge];
            if g.radius > crate::tol::POINT_MERGE
                && on(he.origin)
                && on(self.half_edges[he.next].origin)
            {
                self.edges[e].curve = Some(g);
            } else {
                held.dropped += 1;
                held.curves_off_circle += 1;
            }
        }
        if !extra.surfaces.is_empty() {
            let fids: Vec<FaceId> = self.faces.keys().collect();
            for f in fids {
                let fits = |s: &SurfaceRef| -> bool {
                    // Import extras carry cylinders only.
                    let SurfaceRef::Cylinder {
                        axis_point,
                        axis,
                        radius,
                    } = *s
                    else {
                        return false;
                    };
                    let face = &self.faces[f];
                    if (axis.length() - 1.0).abs() > crate::tol::NORMAL_DIRECTION
                        || radius <= crate::tol::POINT_MERGE
                        || axis.dot(face.plane.normal()).abs() > crate::tol::NORMAL_DIRECTION
                    {
                        return false;
                    }
                    let dist = |p: Point3| {
                        let d = p - axis_point;
                        (d - axis * d.dot(axis)).length()
                    };
                    // A chord facet's corners lie ON the cylinder, not just
                    // inside it: stricter than the validator's bound, so a
                    // flat face that happens to fit inside is not claimed.
                    std::iter::once(face.outer_loop)
                        .chain(face.inner_loops.iter().copied())
                        .flat_map(|l| self.loop_positions(l).collect::<Vec<_>>())
                        .all(|p| (dist(p) - radius).abs() <= tol)
                };
                if let Some(s) = extra.surfaces.iter().find(|s| fits(s)) {
                    self.faces[f].surface = Some(*s);
                }
            }
        }
        held
    }
}

/// What [`Object::adopt_import_claims`] could not adopt.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ClaimsHeld {
    /// Claims that did not hold, of every kind.
    pub dropped: usize,
    /// Of those, circle claims whose edge exists but whose vertices are
    /// not on the claimed circle.
    pub curves_off_circle: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ring with a spike (out to (2, 0) and back to (1, 0) along the
    /// same line) is not simple: once the one ear is clipped, the three
    /// points left are on one line. The clip gives no split rather than a
    /// flat last triangle.
    #[test]
    fn greedy_clip_never_ends_on_a_flat_triangle() {
        let p2 = [[0.0, 0.0], [2.0, 0.0], [1.0, 0.0], [1.0, 1.0]];
        let used = std::collections::BTreeSet::new();
        let mut budget = SplitBudget::for_corners(4);
        assert_eq!(
            clip_greedy(&[10, 11, 12, 13], &p2, &used, &mut budget),
            None
        );
    }

    /// The greedy clip of a convex ring is a triangulation of it: n - 2
    /// triangles, each turning the ring's way.
    #[test]
    fn greedy_clip_triangulates_a_convex_ring() {
        let n = 200;
        let p2: Vec<[f64; 2]> = (0..n)
            .map(|k| {
                let t = std::f64::consts::TAU * k as f64 / n as f64;
                [crate::trig::cos(t), crate::trig::sin(t)]
            })
            .collect();
        let ring: Vec<usize> = (100..100 + n).collect();
        let used = std::collections::BTreeSet::new();
        let mut budget = SplitBudget::for_corners(n);
        let tris = clip_greedy(&ring, &p2, &used, &mut budget).expect("convex ring clips");
        assert_eq!(tris.len(), n - 2);
        for t in &tris {
            let [a, b, c] = t.map(|i| p2[i - 100]);
            assert!(cross2(a, b, c) > 0.0);
        }
    }

    /// A convex ring of 20,000 points is split, not left for want of
    /// allowance: the clip tests an ear against non-convex points only.
    #[test]
    fn greedy_clip_splits_a_large_convex_ring_within_its_allowance() {
        let n = 20_000;
        let p2: Vec<[f64; 2]> = (0..n)
            .map(|k| {
                let t = std::f64::consts::TAU * k as f64 / n as f64;
                [10.0 * crate::trig::cos(t), 10.0 * crate::trig::sin(t)]
            })
            .collect();
        let ring: Vec<usize> = (0..n).collect();
        let used = std::collections::BTreeSet::new();
        let mut budget = SplitBudget::for_corners(n);
        let tris = clip_greedy(&ring, &p2, &used, &mut budget).expect("splits");
        assert_eq!(tris.len(), n - 2);
    }

    /// An `n`-corner outer ring (radius 10, CCW from +z) around a 4-corner
    /// clockwise hole, as positions, outer indices and hole indices.
    fn holed(n: usize) -> (Vec<Point3>, Vec<usize>, Vec<Vec<usize>>) {
        let mut pos: Vec<Point3> = (0..n)
            .map(|k| {
                let t = std::f64::consts::TAU * k as f64 / n as f64;
                Point3::new(10.0 * crate::trig::cos(t), 10.0 * crate::trig::sin(t), 0.0)
            })
            .collect();
        pos.extend([
            Point3::new(-1.0, -1.0, 0.0),
            Point3::new(-1.0, 1.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(1.0, -1.0, 0.0),
        ]);
        (pos, (0..n).collect(), vec![(n..n + 4).collect()])
    }

    /// The reuse-free search of a face with holes takes bridged rings of
    /// at most 64 points: 58 outer corners and a 4-corner hole bridge to
    /// 64 and are searched; 59 bridge to 65 and are not.
    #[test]
    fn bridged_reuse_free_search_stops_at_64_bridged_points() {
        let used = std::collections::BTreeSet::new();
        let z = crate::math::Vec3::new(0.0, 0.0, 1.0);
        let (pos, ring, holes) = holed(58);
        let mut budget = SplitBudget::for_corners(62);
        let tris = bridged_reuse_free(&pos, &ring, &holes, z, &used, &mut budget)
            .expect("a 64-point bridged ring is searched");
        assert_eq!(tris.len(), 58 + 4);
        let (pos, ring, holes) = holed(59);
        let mut budget = SplitBudget::for_corners(63);
        assert_eq!(
            bridged_reuse_free(&pos, &ring, &holes, z, &used, &mut budget),
            None
        );
    }

    /// A face with a hole too large for the general triangulation is
    /// still split, by bridging and the ear clip, within its allowance.
    #[test]
    fn large_holed_face_is_bridged_and_clipped() {
        let used = std::collections::BTreeSet::new();
        let (pos, ring, holes) = holed(20_000);
        let mut budget = SplitBudget::for_corners(20_004);
        let tris = clip_with_holes(&pos, &ring, &holes, &used, &mut budget).expect("splits");
        assert_eq!(tris.len(), 20_000 + 4);
    }

    /// A ring the allowance cannot pay for is left unsplit.
    #[test]
    fn greedy_clip_stops_when_the_budget_is_spent() {
        let p2 = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [-0.5, 0.5]];
        let used = std::collections::BTreeSet::new();
        let mut budget = SplitBudget {
            left: 2,
            exhaustive_left: 0,
            short: false,
        };
        assert_eq!(clip_greedy(&[0, 1, 2, 3, 4], &p2, &used, &mut budget), None);
    }

    fn unit_box() -> (Vec<Point3>, Vec<Vec<usize>>) {
        let positions = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(0.0, 0.0, 1.0),
            Point3::new(1.0, 0.0, 1.0),
            Point3::new(1.0, 1.0, 1.0),
            Point3::new(0.0, 1.0, 1.0),
        ];
        let faces = vec![
            vec![0, 3, 2, 1], // bottom, -z
            vec![4, 5, 6, 7], // top, +z
            vec![0, 1, 5, 4], // -y
            vec![1, 2, 6, 5], // +x
            vec![2, 3, 7, 6], // +y
            vec![3, 0, 4, 7], // -x
        ];
        (positions, faces)
    }

    #[test]
    fn triangle_is_valid_and_open() {
        let tri = Object::triangle();
        tri.validate().unwrap();
        assert_eq!(tri.watertight(), WatertightState::Open);
        assert_eq!(tri.vertices().len(), 3);
        assert_eq!(tri.half_edges().len(), 3);
        assert_eq!(tri.edges().len(), 3);
        assert_eq!(tri.faces().len(), 1);
    }

    #[test]
    fn tetrahedron_is_watertight() {
        let tet = Object::tetrahedron();
        tet.validate().unwrap();
        assert_eq!(tet.watertight(), WatertightState::Watertight);
        assert_eq!(tet.vertices().len(), 4);
        assert_eq!(tet.edges().len(), 6);
        assert_eq!(tet.faces().len(), 4);
        assert_eq!(tet.half_edges().len(), 12);
        // Euler characteristic of a sphere-like solid: V - E + F = 2.
        let euler =
            tet.vertices().len() as i64 - tet.edges().len() as i64 + tet.faces().len() as i64;
        assert_eq!(euler, 2);
    }

    #[test]
    fn box_with_quad_faces_is_watertight() {
        let (positions, faces) = unit_box();
        let cube = Object::from_polygons(&positions, &faces).unwrap();
        cube.validate().unwrap();
        assert_eq!(cube.watertight(), WatertightState::Watertight);
        assert_eq!(cube.vertices().len(), 8);
        assert_eq!(cube.edges().len(), 12);
        assert_eq!(cube.faces().len(), 6);
    }

    #[test]
    fn missing_face_yields_open_object() {
        let (positions, mut faces) = unit_box();
        faces.pop();
        let open = Object::from_polygons(&positions, &faces).unwrap();
        open.validate().unwrap();
        assert_eq!(open.watertight(), WatertightState::Open);
    }

    #[test]
    fn duplicate_face_is_rejected_as_non_manifold() {
        let (positions, mut faces) = unit_box();
        faces.push(faces[0].clone());
        let err = Object::from_polygons(&positions, &faces).unwrap_err();
        assert!(
            matches!(err, TopologyError::NonManifoldEdge { .. }),
            "got {err:?}"
        );
    }

    #[test]
    fn flipped_winding_is_rejected() {
        let (positions, mut faces) = unit_box();
        faces[1].reverse();
        let err = Object::from_polygons(&positions, &faces).unwrap_err();
        assert!(
            matches!(err, TopologyError::NonManifoldEdge { .. }),
            "got {err:?}"
        );
    }

    #[test]
    fn non_planar_face_is_rejected() {
        let (mut positions, faces) = unit_box();
        positions[6] = Point3::new(1.0, 1.0, 1.5); // bend the top quad
        let err = Object::from_polygons(&positions, &faces).unwrap_err();
        assert!(
            matches!(err, TopologyError::NonPlanarFace { .. }),
            "got {err:?}"
        );
    }

    /// A face flat within `IMPORT_PLANE_DIST` but past `PLANE_DIST` (f32-noise
    /// scale) is rejected by the strict native path but accepted by the import
    /// path, which records the wider tolerance so the validator agrees (#35).
    #[test]
    fn near_planar_face_strict_rejects_import_accepts() {
        let (mut positions, faces) = unit_box();
        // Bend the top quad by 1e-5 m: >> PLANE_DIST (1e-9), << IMPORT_PLANE_DIST (1e-3).
        positions[6] = Point3::new(1.0, 1.0, 1.0 + 1e-5);

        // Strict native construction rejects it.
        let err = Object::from_polygons(&positions, &faces).unwrap_err();
        assert!(
            matches!(err, TopologyError::NonPlanarFace { .. }),
            "strict path must reject, got {err:?}"
        );

        // Import construction accepts it and carries the wider tolerance.
        let mats = vec![None; faces.len()];
        let frames = vec![None; faces.len()];
        let obj = Object::from_polygons_with_materials_and_frames_import(
            &positions, &faces, &mats, &frames,
        )
        .expect("import path accepts a near-planar face");
        assert_eq!(obj.planarity_tol, crate::tol::IMPORT_PLANE_DIST);
        // The validator agrees (would panic in debug otherwise).
        obj.validate()
            .expect("import object validates at its own tolerance");
    }

    /// A face with a hole builds one Face carrying one inner loop; all hole
    /// vertices count as used; the single face is an open shell (Stage 2 holes).
    #[test]
    fn import_face_with_hole_builds_inner_loop() {
        // 4×4 quad in z=0 with a centered 2×2 square hole.
        let positions = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(4.0, 4.0, 0.0),
            Point3::new(0.0, 4.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(3.0, 1.0, 0.0),
            Point3::new(3.0, 3.0, 0.0),
            Point3::new(1.0, 3.0, 0.0),
        ];
        let faces = vec![vec![0, 1, 2, 3]];
        let holes = vec![vec![vec![4, 7, 6, 5]]]; // inner wound opposite the outer
        let obj =
            Object::from_polygons_with_holes_import(&positions, &faces, &holes, &[None], &[None])
                .expect("holed face builds");
        assert_eq!(obj.faces().len(), 1);
        let face = obj.faces().values().next().unwrap();
        assert_eq!(face.inner_loops.len(), 1, "one hole");
        obj.validate().expect("validates"); // no UnreferencedVertex ⇒ hole verts used
        assert_eq!(obj.watertight(), WatertightState::Open);
    }

    /// A square face with a triangular hole whose first vertex sits `off`
    /// outside the outer ring's left edge (negative: inside), at edge
    /// length `k`; the rest of the hole is well inside.
    fn square_with_poking_hole(k: f64, off: f64) -> Result<Object, TopologyError> {
        let positions = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(k, 0.0, 0.0),
            Point3::new(k, k, 0.0),
            Point3::new(0.0, k, 0.0),
            Point3::new(-off, 0.5 * k, 0.0),
            Point3::new(0.4 * k, 0.2 * k, 0.0),
            Point3::new(0.4 * k, 0.8 * k, 0.0),
        ];
        // Outer is counter-clockwise; the hole winds the other way.
        let mut obj = Object::from_polygons_with_holes_import(
            &positions,
            &[vec![0, 1, 2, 3]],
            &[vec![vec![4, 6, 5]]],
            &[None],
            &[None],
        )?;
        // Judged as native geometry: an import's planarity tolerance admits a
        // hole that grazes its ring by that much (`geom2d::hole_leaves_outer`),
        // which would hide the nanometre-scale rule these cases pin.
        obj.planarity_tol = crate::tol::PLANE_DIST;
        obj.validate()?;
        Ok(obj)
    }

    /// A hole vertex 10 nm outside a 1 mm outer edge leaves the face: the
    /// hole edges cross the ring beyond `POINT_MERGE`. (The crossing test
    /// once measured square metres against a metre tolerance, so at this
    /// size a 1 um dead band accepted it.)
    #[test]
    fn hole_vertex_ten_nanometres_outside_a_millimetre_edge_is_refused() {
        let err = square_with_poking_hole(1e-3, 1e-8).unwrap_err();
        assert!(
            matches!(err, TopologyError::HoleOutsideFace { .. }),
            "got {err:?}"
        );
    }

    /// A micron outside the same edge is refused too, and a hole vertex
    /// exactly on the edge is a touch and loads.
    #[test]
    fn hole_vertex_a_micron_outside_is_refused_and_one_on_the_edge_loads() {
        let err = square_with_poking_hole(1e-3, 1e-6).unwrap_err();
        assert!(
            matches!(err, TopologyError::HoleOutsideFace { .. }),
            "got {err:?}"
        );
        square_with_poking_hole(1e-3, 0.0).expect("a vertex on the edge is a touch");
    }

    /// The same vertex half a nanometre outside a 100 m edge is a touch
    /// (within `POINT_MERGE`), not a crossing, and loads.
    #[test]
    fn hole_vertex_half_a_nanometre_outside_a_long_edge_is_a_touch() {
        square_with_poking_hole(100.0, 0.5e-9).expect("a touch is not a crossing");
    }

    /// A hole vertex off the face plane is rejected like any non-planar face.
    #[test]
    fn import_hole_vertex_off_plane_is_rejected() {
        let mut positions = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(4.0, 4.0, 0.0),
            Point3::new(0.0, 4.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(3.0, 1.0, 0.0),
            Point3::new(3.0, 3.0, 0.0),
            Point3::new(1.0, 3.0, 0.0),
        ];
        positions[4] = Point3::new(1.0, 1.0, 0.5); // lift a hole vertex off-plane
        let err = Object::from_polygons_with_holes_import(
            &positions,
            &[vec![0, 1, 2, 3]],
            &[vec![vec![4, 7, 6, 5]]],
            &[None],
            &[None],
        )
        .unwrap_err();
        assert!(
            matches!(err, TopologyError::NonPlanarFace { .. }),
            "got {err:?}"
        );
    }

    #[test]
    fn out_of_range_index_is_rejected() {
        let err = Object::from_polygons(
            &[
                Point3::ORIGIN,
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
            ],
            &[vec![0, 1, 9]],
        )
        .unwrap_err();
        assert_eq!(err, TopologyError::InvalidVertexIndex { face: 0, index: 9 });
    }

    #[test]
    fn unreferenced_vertex_is_rejected() {
        let err = Object::from_polygons(
            &[
                Point3::ORIGIN,
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(5.0, 5.0, 5.0),
            ],
            &[vec![0, 1, 2]],
        )
        .unwrap_err();
        assert_eq!(err, TopologyError::UnreferencedVertex { index: 3 });
    }

    #[test]
    fn empty_input_is_rejected() {
        let err = Object::from_polygons(&[], &[]).unwrap_err();
        assert_eq!(err, TopologyError::EmptyObject);
    }

    #[test]
    fn to_polygons_roundtrips() {
        let (positions, faces) = unit_box();
        let cube = Object::from_polygons(&positions, &faces).unwrap();
        let (out_positions, out_faces) = cube.to_polygons();
        let rebuilt = Object::from_polygons(&out_positions, &out_faces).unwrap();
        rebuilt.validate().unwrap();
        assert_eq!(rebuilt.watertight(), cube.watertight());
        assert_eq!(rebuilt.vertices().len(), cube.vertices().len());
        assert_eq!(rebuilt.edges().len(), cube.edges().len());
        assert_eq!(rebuilt.faces().len(), cube.faces().len());
    }
}

#[cfg(test)]
#[path = "build_twin_tests.rs"]
mod twin_tests;
