//! Non-manifold mesh splitting (docs/INTEROP.md): cut a mesh the kernel
//! would reject into pieces it accepts, WITHOUT repairing geometry.
//!
//! The kernel's `from_polygons` rejects any mesh where a directed edge
//! `a → b` is traversed by more than one face loop (non-manifold or
//! inconsistently wound input — see `kernel::TopologyError::NonManifoldEdge`).
//! Real-world SketchUp content routinely contains such meshes (fins, walls
//! sharing an edge with a floor, internal partitions); SketchUp's own
//! exporters sidestep the issue by decomposing on export. This pass does the
//! equivalent decomposition at import:
//!
//! 1. **Cut at non-manifold undirected edges** — an undirected edge with
//!    more than two incident face-uses, or whose uses traverse the same
//!    direction twice, stops being a connection: faces connect only across
//!    clean two-use opposite-direction edges. Connected components become
//!    separate meshes. A cut edge turns into ordinary boundary — the pieces
//!    are honestly *open* (leaky) shells, never patched shut. The exception
//!    is an edge where solids touch face to face, both faces present: each
//!    solid's own two faces stay connected across it, so the solids come
//!    apart whole.
//! 2. **Pinch fallback (vertex split)** — when both traversals of a
//!    duplicated directed edge end up in the SAME component (connected
//!    around a pinch), the later edge-use is detached by re-indexing one
//!    endpoint of that specific occurrence onto a duplicated (coincident)
//!    vertex — the minimal cut: clean paired edges elsewhere in the same
//!    ring stay connected. The crack is real and stays visible; the piece
//!    is leaky by construction.
//!
//! Geometry is never altered — no vertex moves, no face drops, no loop
//! rewinding. Every output piece satisfies the kernel's directed-edge
//! precondition (property-tested), so a caller can hand each piece to
//! `from_polygons` knowing the *only* remaining rejections are
//! non-topological (degenerate/non-planar faces).
//!
//! Callers MUST report the split loudly (DEVELOPMENT.md rule 4 — this is
//! boundary decomposition at the import seam, and the user is told).

use std::collections::BTreeMap;

use kernel::{Point3, Vec3, trig};

/// One split-off piece: the same parallel arrays `heal_mesh` produces,
/// re-indexed against its own compacted `positions`.
pub struct MeshPiece {
    pub positions: Vec<Point3>,
    pub faces: Vec<Vec<usize>>,
    pub face_materials: Vec<u32>,
    pub face_corner_uvs: Vec<Vec<[f64; 2]>>,
    pub face_holes: Vec<Vec<Vec<usize>>>,
}

/// Splits a mesh that violates the kernel's directed-edge precondition into
/// pieces that satisfy it. Returns `None` when the mesh is already clean
/// (the common case — one cheap O(edges) scan). `Some(pieces)` otherwise;
/// `pieces.len()` may be 1 when only the pinch fallback fired.
///
/// Inputs are the parallel arrays `heal_mesh` returns (positions, outer
/// rings, per-face materials / corner UVs / hole rings).
pub fn split_non_manifold(
    positions: &[Point3],
    faces: &[Vec<usize>],
    face_materials: &[u32],
    face_corner_uvs: &[Vec<[f64; 2]>],
    face_holes: &[Vec<Vec<usize>>],
) -> Option<Vec<MeshPiece>> {
    split_non_manifold_mapped(
        positions,
        faces,
        face_materials,
        face_corner_uvs,
        face_holes,
    )
    .map(|pieces| pieces.into_iter().map(|(p, _)| p).collect())
}

/// [`split_non_manifold`], each piece with the input vertex each of its
/// positions came from (parallel to [`MeshPiece::positions`]): a vertex
/// the pinch fallback duplicated names the vertex it duplicates.
#[allow(clippy::type_complexity)]
pub fn split_non_manifold_mapped(
    positions: &[Point3],
    faces: &[Vec<usize>],
    face_materials: &[u32],
    face_corner_uvs: &[Vec<[f64; 2]>],
    face_holes: &[Vec<Vec<usize>>],
) -> Option<Vec<(MeshPiece, Vec<usize>)>> {
    if !has_duplicate_directed_edge(faces, face_holes) {
        return None;
    }

    // ── Undirected-edge incidence over ALL loops (outer + holes) ─────────
    // Uses are recorded per face; hole loops belong to their face.
    #[derive(Default)]
    struct EdgeUses {
        /// (face, forward?) — forward = (min,max) traversed as min→max.
        uses: Vec<(usize, bool)>,
    }
    let mut edges: BTreeMap<(usize, usize), EdgeUses> = BTreeMap::new();
    let record = |f: usize, ring: &[usize], edges: &mut BTreeMap<(usize, usize), EdgeUses>| {
        for k in 0..ring.len() {
            let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
            let key = (a.min(b), a.max(b));
            edges.entry(key).or_default().uses.push((f, a <= b));
        }
    };
    for (f, ring) in faces.iter().enumerate() {
        record(f, ring, &mut edges);
        for hole in &face_holes[f] {
            record(f, hole, &mut edges);
        }
    }

    // ── Union faces across CLEAN edges only ──────────────────────────────
    // Clean = exactly two uses, opposite directions, distinct faces. (Two
    // uses by the SAME face — a slit — is not a connection anyway.) Where
    // solids touch, each solid's own faces also connect.
    let mut parent: Vec<usize> = (0..faces.len()).collect();
    let normals = crate::face_normals(faces, positions);
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    for (&edge, eu) in &edges {
        if let [(f0, d0), (f1, d1)] = eu.uses[..]
            && f0 != f1
            && d0 != d1
        {
            let (r0, r1) = (find(&mut parent, f0), find(&mut parent, f1));
            parent[r0] = r1;
        } else if eu.uses.len() >= 4 {
            for (f0, f1) in contact_connections(positions, &normals, edge, &eu.uses) {
                let (r0, r1) = (find(&mut parent, f0), find(&mut parent, f1));
                parent[r0] = r1;
            }
        }
    }

    // ── Gather components (in first-face order, deterministic) ───────────
    let mut comp_of_root: BTreeMap<usize, usize> = BTreeMap::new();
    let mut comp_faces: Vec<Vec<usize>> = Vec::new();
    for f in 0..faces.len() {
        let r = find(&mut parent, f);
        let c = *comp_of_root.entry(r).or_insert_with(|| {
            comp_faces.push(Vec::new());
            comp_faces.len() - 1
        });
        comp_faces[c].push(f);
    }

    // ── Emit pieces, vertex-splitting residual pinches ────────────────────
    let mut pieces: Vec<(MeshPiece, Vec<usize>)> = Vec::with_capacity(comp_faces.len());
    for face_ids in &comp_faces {
        // Copy this component's rings (global indices, then pinch-split,
        // then compact).
        let mut rings: Vec<Vec<usize>> = face_ids.iter().map(|&f| faces[f].clone()).collect();
        let mut holes: Vec<Vec<Vec<usize>>> =
            face_ids.iter().map(|&f| face_holes[f].clone()).collect();
        let mut extra_positions: Vec<Point3> = Vec::new(); // appended past globals
        // The input vertex each duplicate in `extra_positions` copies.
        let mut extra_origins: Vec<usize> = Vec::new();

        // Pinch fallback: detach every repeat use of a directed edge within
        // the component by re-indexing ONE endpoint of that specific edge
        // occurrence onto a fresh coincident duplicate (see
        // [`detach_pinches`]: the minimal cut, one forward pass).
        detach_pinches_tracked(
            &mut rings,
            &mut holes,
            positions,
            &mut extra_positions,
            &mut extra_origins,
        );

        // Compact: global/extra indices → piece-local, keeping only
        // referenced positions, in first-use order (deterministic).
        let mut local: BTreeMap<usize, usize> = BTreeMap::new();
        let mut piece_positions: Vec<Point3> = Vec::new();
        let mut origins: Vec<usize> = Vec::new();
        let mut localize = |v: usize, piece_positions: &mut Vec<Point3>| -> usize {
            *local.entry(v).or_insert_with(|| {
                let (p, o) = if v < positions.len() {
                    (positions[v], v)
                } else {
                    let k = v - positions.len();
                    (extra_positions[k], extra_origins[k])
                };
                piece_positions.push(p);
                origins.push(o);
                piece_positions.len() - 1
            })
        };
        let piece_faces: Vec<Vec<usize>> = rings
            .iter()
            .map(|ring| {
                ring.iter()
                    .map(|&v| localize(v, &mut piece_positions))
                    .collect()
            })
            .collect();
        let piece_holes: Vec<Vec<Vec<usize>>> = holes
            .iter()
            .map(|face_holes| {
                face_holes
                    .iter()
                    .map(|hole| {
                        hole.iter()
                            .map(|&v| localize(v, &mut piece_positions))
                            .collect()
                    })
                    .collect()
            })
            .collect();

        // Re-run the winding pass on the piece: the pre-split
        // `orient_consistent` cannot propagate across the non-manifold
        // seams this pass just cut, so each side may have seeded its own
        // (opposite) orientation. Within a single piece the surviving
        // shared edges are clean two-use edges, so the flood-fill now
        // succeeds — the same well-specified normalization the main heal
        // pipeline applies, not a repair. (No `orient_outward`: an OPEN
        // shell has no defined inside; the renderer draws open shells
        // double-sided instead of guessing.)
        let piece_mats: Vec<u32> = face_ids.iter().map(|&f| face_materials[f]).collect();
        let piece_uvs: Vec<Vec<[f64; 2]>> = face_ids
            .iter()
            .map(|&f| face_corner_uvs[f].clone())
            .collect();
        let (piece_faces, piece_mats, piece_uvs, piece_holes) =
            crate::orient_consistent(&piece_faces, &piece_mats, &piece_uvs, &piece_holes);

        pieces.push((
            MeshPiece {
                positions: piece_positions,
                faces: piece_faces,
                face_materials: piece_mats,
                face_corner_uvs: piece_uvs,
                face_holes: piece_holes,
            },
            origins,
        ));
    }

    Some(pieces)
}

/// The faces around the undirected edge `(low, high)`, in turn: each group
/// holds the faces that lie on each other there, those that run the edge
/// from low to high first. `uses` are the edge's (face, runs low to high)
/// uses, `normals` every face's. `None` when a direction cannot be told.
pub(crate) fn faces_around(
    positions: &[Point3],
    normals: &[Option<Vec3>],
    (low, high): (usize, usize),
    uses: &[(usize, bool)],
) -> Option<Vec<Vec<(usize, bool)>>> {
    /// Faces nearer than this around the edge, in radians, lie on each other.
    const SAME_PLANE: f64 = 1e-3;
    let along = positions[high] - positions[low];
    // The way each face lies from the edge, square to it.
    let away: Vec<Vec3> = uses
        .iter()
        .map(|&(f, forward)| {
            let away = normals[f]?.cross(along).normalized().ok()?;
            Some(if forward { away } else { away * -1.0 })
        })
        .collect::<Option<_>>()?;
    let side = along.normalized().ok()?.cross(*away.first()?);
    let mut around: Vec<(f64, (usize, bool))> = uses
        .iter()
        .zip(&away)
        .map(|(&used, d)| {
            let turn = trig::atan2(d.dot(side), d.dot(away[0]));
            let turn = if turn < -SAME_PLANE {
                turn + std::f64::consts::TAU
            } else {
                turn
            };
            (turn, used)
        })
        .collect();
    around.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.0.cmp(&b.1.0)));
    let mut groups: Vec<Vec<(usize, bool)>> = around
        .chunk_by(|a, b| b.0 - a.0 <= SAME_PLANE)
        .map(|here| here.iter().map(|&(_, used)| used).collect())
        .collect();
    for here in &mut groups {
        here.sort_by_key(|used| !used.1);
    }
    Some(groups)
}

/// Whether a group of [`faces_around`] is where two solids may touch: faces
/// lying on each other, turned opposite ways.
pub(crate) fn is_contact(group: &[(usize, bool)]) -> bool {
    group.iter().any(|used| used.1) && group.iter().any(|used| !used.1)
}

/// Which faces connect across an undirected edge where solids touch face to
/// face: `uses` are its (face, runs low vertex to high) uses. Around such an
/// edge the faces alternate between the two directions, each solid filling
/// the wedge between one that runs back and the next that runs forward, and
/// each such two connect. Empty when the edge is not one: no two faces lie on
/// each other there, or the uses do not alternate.
pub(crate) fn contact_connections(
    positions: &[Point3],
    normals: &[Option<Vec3>],
    edge: (usize, usize),
    uses: &[(usize, bool)],
) -> Vec<(usize, usize)> {
    let forward = uses.iter().filter(|u| u.1).count();
    if 2 * forward != uses.len() {
        return Vec::new();
    }
    let Some(groups) = faces_around(positions, normals, edge, uses) else {
        return Vec::new();
    };
    // Of two faces lying on each other, the one that ends a wedge comes
    // before the one that starts the next.
    let around = groups.concat();
    let n = around.len();
    let next = |i: usize| around[(i + 1) % n];
    if !groups.iter().any(|g| is_contact(g)) || (0..n).any(|i| around[i].1 == next(i).1) {
        return Vec::new();
    }
    (0..n)
        .filter(|&i| !around[i].1)
        .map(|i| (around[i].0, next(i).0))
        .filter(|(a, b)| a != b)
        .collect()
}

/// The pinch fallback of [`split_non_manifold`]: within one component's
/// rings (outer rings, each followed by its holes, in order), detach every
/// repeat use of a directed edge by re-indexing ONE endpoint of that edge
/// occurrence onto a fresh coincident duplicate appended to `extra`
/// (numbered past `positions`).
///
/// The cut is minimal: re-labelling a ring corner necessarily also renames
/// the ONE neighbouring ring edge at that corner, so the endpoint whose
/// neighbouring edge is NOT a shared connection (a boundary edge, only this
/// use) is preferred, leaving clean paired edges elsewhere in the ring
/// untouched. Only when both neighbours are shared does one of them get
/// severed, never both, and never unrelated occurrences of the same vertex
/// ids elsewhere in the ring or its holes.
///
/// The repeats are taken in scan order, the first repeat of the current
/// state each time, exactly as re-scanning the whole component after each
/// detach would take them: a detach only renames edges to fresh ids (which
/// repeat nothing) and removes uses (which makes no earlier edge a repeat),
/// so the next repeat always lies past the one just fixed. One pass keeps
/// the directed edges seen so far and the undirected use counts current
/// instead of rebuilding both per repeat, which was quadratic in the
/// number of pinches on a large scan.
#[cfg(test)]
fn detach_pinches(
    rings: &mut [Vec<usize>],
    holes: &mut [Vec<Vec<usize>>],
    positions: &[Point3],
    extra: &mut Vec<Point3>,
) {
    detach_pinches_tracked(rings, holes, positions, extra, &mut Vec::new());
}

/// [`detach_pinches`], also recording in `extra_origins` the vertex below
/// `positions.len()` each duplicate in `extra` copies.
fn detach_pinches_tracked(
    rings: &mut [Vec<usize>],
    holes: &mut [Vec<Vec<usize>>],
    positions: &[Point3],
    extra: &mut Vec<Point3>,
    extra_origins: &mut Vec<usize>,
) {
    let edge = |r: &[usize], q: usize| (r[q], r[(q + 1) % r.len()]);
    let undirected_key = |(a, b): (usize, usize)| (a.min(b), a.max(b));
    let mut undirected: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for (lf, ring) in rings.iter().enumerate() {
        for r in std::iter::once(ring).chain(holes[lf].iter()) {
            for q in 0..r.len() {
                *undirected.entry(undirected_key(edge(r, q))).or_default() += 1;
            }
        }
    }
    let mut seen: std::collections::BTreeSet<(usize, usize)> = std::collections::BTreeSet::new();
    let mut fix_ring =
        |ring: &mut Vec<usize>,
         undirected: &mut BTreeMap<(usize, usize), usize>,
         seen: &mut std::collections::BTreeSet<(usize, usize)>| {
            let n = ring.len();
            for k in 0..n {
                let e = edge(ring, k);
                if seen.insert(e) {
                    continue;
                }
                // A repeat at position k: every position before it is unique.
                let uses = |m: &BTreeMap<(usize, usize), usize>, x: usize, y: usize| -> usize {
                    m.get(&(x.min(y), x.max(y))).copied().unwrap_or(0)
                };
                let (a, b) = e;
                let prev = ring[(k + n - 1) % n];
                let next = ring[(k + 2) % n];
                // Duplicating b renames neighbouring edge {b, next}; duplicating
                // a renames {prev, a}. Prefer the endpoint whose neighbour is a
                // boundary edge (a single use — this ring's own), so no paired
                // connection is severed as collateral.
                let (slot, old) = if uses(undirected, b, next) <= 1 || uses(undirected, prev, a) > 1
                {
                    ((k + 1) % n, b)
                } else {
                    (k, a)
                };
                let base = positions.len() + extra.len();
                let (dup_pos, origin) = if old < positions.len() {
                    (positions[old], old)
                } else {
                    let k = old - positions.len();
                    (extra[k], extra_origins[k])
                };
                extra.push(dup_pos); // coincident duplicate, not welded
                extra_origins.push(origin);
                // The two positions whose edge the rename touches.
                let mut touched = [(slot + n - 1) % n, slot];
                if touched[0] == touched[1] {
                    touched[1] = usize::MAX;
                }
                for &q in touched.iter().filter(|&&q| q != usize::MAX) {
                    let old_e = edge(ring, q);
                    if let Some(c) = undirected.get_mut(&undirected_key(old_e)) {
                        *c -= 1;
                        if *c == 0 {
                            undirected.remove(&undirected_key(old_e));
                        }
                    }
                    // Positions before k hold their edge in `seen`; position k's
                    // edge is the repeat, which `seen` holds for its first use.
                    if q < k {
                        seen.remove(&old_e);
                    }
                }
                ring[slot] = base;
                for &q in touched.iter().filter(|&&q| q != usize::MAX) {
                    let new_e = edge(ring, q);
                    *undirected.entry(undirected_key(new_e)).or_default() += 1;
                    if q <= k {
                        seen.insert(new_e);
                    }
                }
            }
        };
    for (lf, ring) in rings.iter_mut().enumerate() {
        fix_ring(ring, &mut undirected, &mut seen);
        for hole in holes[lf].iter_mut() {
            fix_ring(hole, &mut undirected, &mut seen);
        }
    }
}

/// The pinch fallback as first written: re-scan the whole component after
/// every detach. Kept as the reference [`detach_pinches`] must match
/// exactly (the property test below).
#[cfg(test)]
fn detach_pinches_reference(
    rings: &mut [Vec<usize>],
    holes: &mut [Vec<Vec<usize>>],
    positions: &[Point3],
    extra_positions: &mut Vec<Point3>,
) {
    loop {
        let mut seen: std::collections::BTreeSet<(usize, usize)> =
            std::collections::BTreeSet::new();
        // Undirected use counts decide which neighbouring edge is safe
        // to rename (count 1 = boundary, nothing else uses it).
        let mut undirected: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        // First duplicate found: (local face, hole index, corner slot).
        let mut dup: Option<(usize, Option<usize>, usize)> = None;
        for (lf, ring) in rings.iter().enumerate() {
            for k in 0..ring.len() {
                let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
                *undirected.entry((a.min(b), a.max(b))).or_default() += 1;
                if !seen.insert((a, b)) && dup.is_none() {
                    dup = Some((lf, None, k));
                }
            }
            for (hi, hole) in holes[lf].iter().enumerate() {
                for k in 0..hole.len() {
                    let (a, b) = (hole[k], hole[(k + 1) % hole.len()]);
                    *undirected.entry((a.min(b), a.max(b))).or_default() += 1;
                    if !seen.insert((a, b)) && dup.is_none() {
                        dup = Some((lf, Some(hi), k));
                    }
                }
            }
        }
        let Some((lf, hole_idx, k)) = dup else {
            break;
        };
        let uses = |x: usize, y: usize| -> usize {
            undirected.get(&(x.min(y), x.max(y))).copied().unwrap_or(0)
        };
        let ring: &mut Vec<usize> = match hole_idx {
            None => &mut rings[lf],
            Some(hi) => &mut holes[lf][hi],
        };
        let n = ring.len();
        let (a, b) = (ring[k], ring[(k + 1) % n]);
        let prev = ring[(k + n - 1) % n];
        let next = ring[(k + 2) % n];
        // Duplicating b renames neighbouring edge {b, next}; duplicating
        // a renames {prev, a}. Prefer the endpoint whose neighbour is a
        // boundary edge (a single use — this ring's own), so no paired
        // connection is severed as collateral.
        let (slot, old) = if uses(b, next) <= 1 || uses(prev, a) > 1 {
            ((k + 1) % n, b)
        } else {
            (k, a)
        };
        let base = positions.len() + extra_positions.len();
        let dup_pos = if old < positions.len() {
            positions[old]
        } else {
            extra_positions[old - positions.len()]
        };
        extra_positions.push(dup_pos); // coincident duplicate, not welded
        ring[slot] = base;
    }
}

/// One cheap scan: does any directed edge (over outer rings AND hole rings)
/// repeat? This is exactly the kernel's `NonManifoldEdge` precondition.
fn has_duplicate_directed_edge(faces: &[Vec<usize>], face_holes: &[Vec<Vec<usize>>]) -> bool {
    let mut seen: std::collections::BTreeSet<(usize, usize)> = std::collections::BTreeSet::new();
    let mut check = |ring: &[usize]| -> bool {
        for k in 0..ring.len() {
            let e = (ring[k], ring[(k + 1) % ring.len()]);
            if !seen.insert(e) {
                return true;
            }
        }
        false
    };
    for (f, ring) in faces.iter().enumerate() {
        if check(ring) {
            return true;
        }
        for hole in &face_holes[f] {
            if check(hole) {
                return true;
            }
        }
    }
    false
}

/// Each closed, inside-out piece of a split turned outward — unless a
/// closed outward piece encloses it: a hollow solid's cavity, inward by
/// convention, as [`crate::orient_outward`] judges a whole mesh (whose
/// closed-shell test could not see the pieces until the split).
pub fn orient_pieces_outward(pieces: Vec<MeshPiece>) -> Vec<MeshPiece> {
    // Each piece's rings (outer loops, then hole loops wound against them):
    // the closed test, the volume and the enclosure test all read the whole
    // surface, so a plate's bore is not solid to a piece sitting in it.
    let rings: Vec<Vec<Vec<usize>>> = pieces
        .iter()
        .map(|p| {
            let holes = crate::normalize_hole_winding(&p.faces, &p.face_holes, &p.positions);
            crate::rings_with_holes(&p.faces, &holes)
        })
        .collect();
    let shells: Vec<_> = pieces
        .iter()
        .zip(&rings)
        .map(|(p, rings)| {
            let volume6 =
                crate::is_closed(rings).then(|| crate::signed_volume6(rings, &p.positions));
            (p.positions.as_slice(), rings.as_slice(), volume6)
        })
        .collect();
    let flip = crate::free_standing_inside_out(&shells);
    pieces
        .into_iter()
        .zip(flip)
        .map(|(p, flip)| {
            if !flip {
                return p;
            }
            let all = vec![true; p.faces.len()];
            let (faces, face_materials, face_corner_uvs, face_holes) = crate::apply_winding_flips(
                &all,
                &p.faces,
                &p.face_materials,
                &p.face_corner_uvs,
                &p.face_holes,
            );
            MeshPiece {
                positions: p.positions,
                faces,
                face_materials,
                face_corner_uvs,
                face_holes,
            }
        })
        .collect()
}

#[cfg(test)]
mod specs {
    use super::*;

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    /// No-hole, no-UV convenience caller.
    fn split(positions: &[Point3], faces: &[Vec<usize>]) -> Option<Vec<MeshPiece>> {
        let mats = vec![0u32; faces.len()];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); faces.len()];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); faces.len()];
        split_non_manifold(positions, faces, &mats, &uvs, &holes)
    }

    fn assert_clean(piece: &MeshPiece) {
        assert!(
            !has_duplicate_directed_edge(&piece.faces, &piece.face_holes),
            "piece still violates the directed-edge precondition"
        );
        // Every index in range.
        for ring in piece.faces.iter().chain(piece.face_holes.iter().flatten()) {
            for &v in ring {
                assert!(v < piece.positions.len());
            }
        }
    }

    /// A clean quad → None (fast path).
    #[test]
    fn clean_mesh_returns_none() {
        let pos = [p(0., 0., 0.), p(1., 0., 0.), p(1., 1., 0.), p(0., 1., 0.)];
        let faces = vec![vec![0, 1, 2, 3]];
        assert!(split(&pos, &faces).is_none());
    }

    /// Two triangles traversing the SAME directed edge (inconsistent
    /// winding, no other connection) → two single-face pieces.
    #[test]
    fn same_direction_pair_splits_into_two() {
        let pos = [p(0., 0., 0.), p(1., 0., 0.), p(0., 1., 0.), p(1., 1., 1.)];
        // Both traverse 0→1.
        let faces = vec![vec![0, 1, 2], vec![0, 1, 3]];
        let pieces = split(&pos, &faces).expect("must split");
        assert_eq!(pieces.len(), 2);
        for piece in &pieces {
            assert_eq!(piece.faces.len(), 1);
            assert_clean(piece);
        }
    }

    /// Three faces sharing one undirected edge (a fin): the edge is
    /// non-manifold → three pieces.
    #[test]
    fn three_face_fin_splits_into_three() {
        let pos = [
            p(0., 0., 0.),
            p(0., 0., 1.),
            p(1., 0., 0.),
            p(-1., 0., 0.),
            p(0., 1., 0.),
        ];
        // Shared edge 0-1; windings alternate so two of them oppose.
        let faces = vec![vec![0, 1, 2], vec![1, 0, 3], vec![0, 1, 4]];
        let pieces = split(&pos, &faces).expect("must split");
        assert_eq!(pieces.len(), 3);
        for piece in &pieces {
            assert_clean(piece);
        }
    }

    /// Two closed cubes sharing ONE edge (4 uses): cut there → each cube
    /// comes out whole, and each piece is directed-edge-clean with every
    /// edge paired (watertight-shaped).
    #[test]
    fn two_cubes_sharing_an_edge_split_into_watertight_pieces() {
        // Cube A on [0,1]^3, cube B on [1,2]x[0,1]x... sharing the edge
        // x=1,y=0? Simpler: build both cubes explicitly, sharing vertices
        // 1 (1,0,0) and 5 (1,0,1).
        let pos = [
            // cube A 0..8
            p(0., 0., 0.),
            p(1., 0., 0.),
            p(1., 1., 0.),
            p(0., 1., 0.),
            p(0., 0., 1.),
            p(1., 0., 1.),
            p(1., 1., 1.),
            p(0., 1., 1.),
            // cube B extra 8..14 (shares 1 and 5; spans y in [-1,0])
            p(2., 0., 0.),
            p(2., -1., 0.),
            p(1., -1., 0.),
            p(2., 0., 1.),
            p(2., -1., 1.),
            p(1., -1., 1.),
        ];
        let cube = |v: [usize; 8]| -> Vec<Vec<usize>> {
            vec![
                vec![v[0], v[3], v[2], v[1]], // bottom (z-)
                vec![v[4], v[5], v[6], v[7]], // top (z+)
                vec![v[0], v[1], v[5], v[4]], // front
                vec![v[2], v[3], v[7], v[6]], // back
                vec![v[1], v[2], v[6], v[5]], // right
                vec![v[3], v[0], v[4], v[7]], // left
            ]
        };
        let mut faces = cube([0, 1, 2, 3, 4, 5, 6, 7]);
        // Cube B reuses vertices 1 (as its 0-corner) and 5 (its 4-corner):
        // corners: 0:(1,0,0)=1, 1:(2,0,0)=8, 2:(2,-1,0)=9, 3:(1,-1,0)=10,
        //          4:(1,0,1)=5, 5:(2,0,1)=11, 6:(2,-1,1)=12, 7:(1,-1,1)=13
        faces.extend(cube([1, 8, 9, 10, 5, 11, 12, 13]));
        let pieces = split(&pos, &faces).expect("must split");
        assert_eq!(pieces.len(), 2);
        for piece in &pieces {
            assert_eq!(piece.faces.len(), 6);
            assert_clean(piece);
            // Fully paired: every directed edge has its reverse (the cut
            // edge kept both of this cube's own opposite uses).
            let mut set = std::collections::BTreeSet::new();
            for ring in &piece.faces {
                for k in 0..ring.len() {
                    set.insert((ring[k], ring[(k + 1) % ring.len()]));
                }
            }
            for &(a, b) in set.iter() {
                assert!(set.contains(&(b, a)), "unpaired edge {a}->{b}");
            }
        }
    }

    /// A pinch: the two faces share BOTH a clean opposite-direction edge
    /// ({0,1}: 0→1 vs 1→0 — a real connection the cut keeps) and a
    /// same-direction duplicate (2→3 in both). Cutting cannot separate
    /// them, so the vertex-split fallback must fire: one piece, clean,
    /// with the repeat face re-indexed onto duplicated coincident
    /// vertices, and no face lost.
    #[test]
    fn pinch_falls_back_to_vertex_split() {
        let pos = [p(0., 0., 0.), p(1., 0., 0.), p(1., 1., 0.), p(0., 1., 0.)];
        let faces = vec![vec![0, 1, 2, 3], vec![1, 0, 2, 3]];
        let pieces = split(&pos, &faces).expect("must split");
        assert_eq!(pieces.len(), 1, "the clean shared edge keeps them together");
        let piece = &pieces[0];
        assert_clean(piece);
        assert_eq!(piece.faces.len(), 2);
        // Exactly one endpoint of the offending edge use is duplicated
        // (coincident, not welded) — the minimal cut.
        assert_eq!(piece.positions.len(), 5);
    }

    /// Count directed edges of a piece whose reverse is also present —
    /// i.e. edges that survived as real two-sided connections.
    fn paired_directed_edges(piece: &MeshPiece) -> usize {
        let mut set = std::collections::BTreeSet::new();
        for ring in &piece.faces {
            for k in 0..ring.len() {
                set.insert((ring[k], ring[(k + 1) % ring.len()]));
            }
        }
        set.iter().filter(|&&(a, b)| set.contains(&(b, a))).count()
    }

    /// The pinch vertex-split must cut ONLY the offending duplicated edge
    /// pair: clean two-use opposite-direction edges elsewhere in the same
    /// face's ring must remain paired. Here F0–F2 share clean edge {0,2}
    /// and F0–F1 share clean edge {3,4}, while F1 and F2 both traverse the
    /// directed edge 0→1 (the pinch). Detaching the pinch by re-indexing
    /// EVERY occurrence of its endpoints in the ring would sever the clean
    /// {0,2} connection as collateral damage.
    #[test]
    fn pinch_split_preserves_unrelated_clean_edges() {
        let pos = [
            p(0., 0., 0.),
            p(1., 0., 0.),
            p(0., 1., 0.),
            p(1., 1., 0.),
            p(2., 1., 0.),
            p(9., 9., 9.), // unused
            p(2., 0., 0.),
        ];
        let faces = vec![
            vec![0, 2, 4, 3], // F0
            vec![0, 1, 3, 4], // F1
            vec![2, 0, 1, 6], // F2
        ];
        let pieces = split(&pos, &faces).expect("must split (pinch)");
        assert_eq!(pieces.len(), 1, "clean edges keep all three faces together");
        let piece = &pieces[0];
        assert_clean(piece);
        assert_eq!(piece.faces.len(), 3, "no face lost");
        // Both pre-existing clean pairs ({0,2} and {3,4}) must survive:
        // 2 undirected pairs = 4 paired directed edges.
        assert_eq!(
            paired_directed_edges(piece),
            4,
            "both clean shared edges stay paired; only the pinch is cut"
        );
        // Exactly one duplicated endpoint: 6 referenced globals + 1 copy.
        assert_eq!(piece.positions.len(), 7);
    }

    /// THE invariant (property): for arbitrary index soups, every piece
    /// `split_non_manifold` returns satisfies the kernel's directed-edge
    /// precondition, no face is lost, and all indices are in range.
    #[test]
    fn property_every_piece_is_directed_edge_clean() {
        use proptest::prelude::*;
        let ring = proptest::collection::vec(0usize..8, 3..6).prop_filter(
            "ring must not repeat a vertex (degenerate rings are the \
             welder's problem, not the splitter's)",
            |r| {
                let mut s = r.clone();
                s.sort_unstable();
                s.windows(2).all(|w| w[0] != w[1])
            },
        );
        let mesh = proptest::collection::vec(ring, 1..12);
        proptest!(ProptestConfig::with_cases(512), |(faces in mesh)| {
            let positions: Vec<Point3> = (0..8)
                .map(|i| p(f64::from(i as u8), f64::from((i * i) as u8), 0.0))
                .collect();
            if let Some(pieces) = split(&positions, &faces) {
                let total: usize = pieces.iter().map(|pc| pc.faces.len()).sum();
                prop_assert_eq!(total, faces.len(), "no face may be lost");
                for piece in &pieces {
                    prop_assert!(!has_duplicate_directed_edge(
                        &piece.faces,
                        &piece.face_holes
                    ));
                    for ring in &piece.faces {
                        for &v in ring {
                            prop_assert!(v < piece.positions.len());
                        }
                    }
                }
            } else {
                // None must mean already clean.
                let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); faces.len()];
                prop_assert!(!has_duplicate_directed_edge(&faces, &holes));
            }
        });
    }

    /// The one-pass pinch detach takes exactly the cuts the re-scan-per-
    /// repeat reference takes, on arbitrary soups with holes (property).
    #[test]
    fn property_one_pass_detach_matches_rescan() {
        use proptest::prelude::*;
        let ring = proptest::collection::vec(0usize..7, 1..6);
        let face = (ring.clone(), proptest::collection::vec(ring, 0..2));
        let mesh = proptest::collection::vec(face, 1..10);
        proptest!(ProptestConfig::with_cases(2048), |(faces in mesh)| {
            let positions: Vec<Point3> = (0..7).map(|i| p(i as f64, 0.0, 0.0)).collect();
            let mut rings: Vec<Vec<usize>> = faces.iter().map(|f| f.0.clone()).collect();
            let mut holes: Vec<Vec<Vec<usize>>> = faces.iter().map(|f| f.1.clone()).collect();
            let (mut rings_ref, mut holes_ref) = (rings.clone(), holes.clone());
            let (mut extra, mut extra_ref) = (Vec::new(), Vec::new());
            detach_pinches(&mut rings, &mut holes, &positions, &mut extra);
            detach_pinches_reference(&mut rings_ref, &mut holes_ref, &positions, &mut extra_ref);
            prop_assert_eq!(rings, rings_ref);
            prop_assert_eq!(holes, holes_ref);
            prop_assert_eq!(extra.len(), extra_ref.len());
        });
    }

    /// Every emitted piece is internally consistently wound: no clean
    /// two-use shared edge is traversed the same direction twice — the
    /// per-piece `orient_consistent` re-run must have fixed what the
    /// pre-split pass could not reach across the non-manifold seam.
    #[test]
    fn pieces_come_out_consistently_wound() {
        // Two quads sharing edge 1-2 with the SAME direction (1→2 in both:
        // inconsistent winding) plus a fin at 0-1 making the mesh
        // non-manifold so the splitter engages.
        let pos = [
            p(0., 0., 0.),
            p(1., 0., 0.),
            p(1., 1., 0.),
            p(0., 1., 0.),
            p(2., 0., 0.),
            p(2., 1., 0.),
            p(0., 0., 1.),
        ];
        let faces = vec![
            vec![0, 1, 2, 3],
            vec![4, 5, 2, 1], // traverses 2→1? edges 4→5,5→2,2→1,1→4 — flip:
            vec![1, 2, 5, 4], // SAME direction 1→2 as f0 → inconsistent pair
            vec![0, 1, 6],    // fin sharing 0-1 (0→1 dup with f0) → non-manifold
        ];
        let _ = faces; // (use the inconsistent construction below)
        let faces = vec![vec![0, 1, 2, 3], vec![1, 2, 5, 4], vec![0, 1, 6]];
        let pieces = split(&pos, &faces).expect("must split");
        for piece in &pieces {
            assert_clean(piece);
            // consistency: every shared two-use undirected edge is used in
            // OPPOSITE directions.
            let mut dir: BTreeMap<(usize, usize), Vec<bool>> = BTreeMap::new();
            for ring in &piece.faces {
                for k in 0..ring.len() {
                    let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
                    dir.entry((a.min(b), a.max(b))).or_default().push(a <= b);
                }
            }
            for (_, uses) in dir {
                if uses.len() == 2 {
                    assert_ne!(uses[0], uses[1], "shared edge wound same way twice");
                }
            }
        }
    }

    /// Materials / UVs / holes ride along with their faces.
    #[test]
    fn per_face_payloads_follow_their_faces() {
        let pos = [p(0., 0., 0.), p(1., 0., 0.), p(0., 1., 0.), p(1., 1., 1.)];
        let faces = vec![vec![0, 1, 2], vec![0, 1, 3]];
        let mats = vec![7u32, 9u32];
        let uvs = vec![vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]], Vec::new()];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(), Vec::new()];
        let pieces = split_non_manifold(&pos, &faces, &mats, &uvs, &holes).expect("split");
        assert_eq!(pieces.len(), 2);
        let with7 = pieces
            .iter()
            .find(|pc| pc.face_materials == [7])
            .expect("piece with material 7");
        assert_eq!(with7.face_corner_uvs[0].len(), 3);
        let with9 = pieces
            .iter()
            .find(|pc| pc.face_materials == [9])
            .expect("piece with material 9");
        assert!(with9.face_corner_uvs[0].is_empty());
    }
}
