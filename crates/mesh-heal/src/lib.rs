//! Geometry healing for mesh import (shared by `dae-import`  and
//! `gltf-import`; contract).
//!
//! UI-, I/O-, and format-free (DEVELOPMENT.md rule 1 — kernel-only dependency): the
//! caller hands in raw positions/faces/material refs already extracted from its
//! own format, and gets back welded, deduped, oriented, watertight-where-possible
//! geometry ready for a `kernel::MeshRecipe`.
//!
//! Operates per-mesh, producing the deduplicated `(positions, faces)`. Passes,
//! in order:
//!
//! 0. **Index validation** — a face loop referencing a vertex index outside
//!    the position array (corrupt or crafted import data) is foreign garbage:
//!    the face is dropped (a garbage hole loop is dropped, its face kept), so
//!    untrusted input can never panic the pipeline.
//! 1. **Unit + up-axis transform** — apply a `unit.meter` scale and rotate the
//!    source up-axis onto Hew's +Z. Positions land in meters, Z-up.
//! 2. **Weld** — bucket by quantized cell; merge positions within
//!    `tol::POINT_MERGE`; remap face indices; drop degenerate (collapsed) faces.
//! 3. **Drop zero-area faces** — collinear sliver triangles from SketchUp
//!    T-junctions are foreign artefacts; drop them (not patched).
//! 4. **Two-sided dedup** — SketchUp "Export Two-Sided Faces" emits each face
//!    twice with opposite winding. Keep one, facing as the first copy does
//!    and painted as the painted one is. Two copies where solids touch face
//!    to face are both kept: each closes its own solid.
//!
//!    4b. **One outline drawn twice** — a face whose outer ring and only
//!    hole trace one outline covers nothing: remove it and splice its two
//!    rings into the faces around them, no vertex moved
//!    (`holes::join_rings_drawn_twice`, reported by the caller).
//! 5. **T-junction healing** — splice a vertex sitting on another face's edge
//!    into that edge so half-edges pair up manifold (`split_t_junctions`),
//!    turning an otherwise-open shell into a watertight solid. A mesh that
//!    would grow out of all proportion is joined only in part, and the
//!    faces left as they were are counted for the caller to report.
//! 6. **Orientation** — flip a closed, inside-out shell to outward normals
//!    (`orient_outward`); some SketchUp source faces are reversed (invisible in
//!    SketchUp's double-sided view, but transparent + non-pushable here).
//!
//! No silent geometry repair beyond these well-specified steps: a face that
//! remains degenerate after welding is simply dropped, not patched. Degenerate
//! meshes that `from_polygons` would reject are still emitted — the kernel
//! reports them as skipped (DEVELOPMENT.md rule 4).

use kernel::{NO_MATERIAL, Plane, Point3, Transform, Vec3, tol};

use nesting::{Aabb, BoxTree, ClosedShell};

/// Faces whose hole loops overlap: a hole drawn twice loses its extra copy,
/// any other overlap leaves the face out (always reported by the caller).
pub mod holes;
/// Whether two shells' surfaces cut through each other.
pub mod nesting;
/// Placements that show nothing or cannot be saved, left out and reported.
pub mod placement;
/// Non-manifold mesh splitting: cut kernel-rejectable meshes into
/// buildable open shells (never repaired, always reported by the caller).
pub mod split;
/// Per-face affine UV-frame fitting from corner positions + corner UVs.
pub mod uv;

// ── Internal type aliases ─────────────────────────────────────────────────────

/// Per-face per-corner UV coordinate list (parallel to faces).
/// Empty inner vec = no TEXCOORD data for that face.
type FaceCornerUvs = Vec<Vec<[f64; 2]>>;

/// Per-face inner-loop (hole) index lists (parallel to faces).
/// Empty inner vec = no holes for that face.
type FaceHoles = Vec<Vec<Vec<usize>>>;

/// Where each input vertex of a pass went: its index in the pass's output
/// positions, `None` for one the output does not keep.
pub type VertexMap = Vec<Option<usize>>;

/// A healed mesh: (positions, faces, face_materials, face_corner_uvs,
/// face_holes).
pub type HealedMesh = (
    Vec<Point3>,
    Vec<Vec<usize>>,
    Vec<u32>,
    FaceCornerUvs,
    FaceHoles,
);

/// Output of the face-filtering steps: (faces, materials, corner_uvs, holes).
type FilteredFaces = (Vec<Vec<usize>>, Vec<u32>, FaceCornerUvs, FaceHoles);

/// Full output of [`heal_mesh_with_tol`]: (positions, faces, face_materials,
/// face_corner_uvs, face_holes, dropped_degenerate_count) — the final `usize`
/// is step 7a's kernel-degenerate drop count, which callers surface in their
/// import warnings (a geometry-altering drop is never silent).
type HealedMeshWithStats = (
    Vec<Point3>,
    Vec<Vec<usize>>,
    Vec<u32>,
    FaceCornerUvs,
    FaceHoles,
    usize,
);

use std::cell::OnceCell;
use std::collections::BTreeMap;

// ── Up-axis rotation ──────────────────────────────────────────────────────────

/// Rotation that maps COLLADA Y-up onto Hew +Z-up: rotate +90° about +X.
/// ( Y→Z, Z→−Y )
pub fn y_up_to_z_up() -> Transform {
    Transform::rotation(Vec3::new(1.0, 0.0, 0.0), std::f64::consts::FRAC_PI_2)
        .expect("X axis is never degenerate")
}

/// Rotation that maps COLLADA X-up onto Hew +Z-up: rotate −90° about +Y.
/// ( X→Z, Z→−X )
pub fn x_up_to_z_up() -> Transform {
    Transform::rotation(Vec3::new(0.0, 1.0, 0.0), -std::f64::consts::FRAC_PI_2)
        .expect("Y axis is never degenerate")
}

/// Build the combined world-space correction transform: uniform scale (COLLADA
/// units → meters) followed by the up-axis rotation onto +Z.
///
/// `unit_meter` is the COLLADA `<unit meter="…">` attribute value
/// (how many meters one COLLADA unit is; 1.0 = meters, 0.01 = centimetres).
/// `up_axis` is the raw COLLADA string (`"Y_UP"`, `"Z_UP"`, `"X_UP"`).
pub fn world_transform(unit_meter: f32, up_axis: &str) -> Transform {
    let scale = Transform::uniform_scale(unit_meter as f64);
    let up_rot = match up_axis {
        "Z_UP" => Transform::IDENTITY,
        "X_UP" => x_up_to_z_up(),
        _ => y_up_to_z_up(), // Y_UP is the default per spec
    };
    scale.then(&up_rot)
}

// ── Weld ──────────────────────────────────────────────────────────────────────

/// Quantize a single coordinate of a finite position to a weld bucket.
///
/// A quotient past the integer range cannot be floored into a distinct
/// bucket: saturating would pile every such coordinate into one cell. Out
/// there neighboring floats are farther apart than `weld_tol`, so only equal
/// values can weld, and the value's own bits serve as its bucket.
#[inline]
fn weld_bucket(v: f64, weld_tol: f64) -> i64 {
    /// 2^62: far beyond where an `f64`'s spacing exceeds the tolerance.
    const LIMIT: f64 = 4_611_686_018_427_387_904.0;
    if (v / weld_tol).abs() < LIMIT {
        bucket(v, weld_tol)
    } else {
        v.to_bits() as i64
    }
}

/// Quantize a single coordinate to a bucket key.
#[inline]
fn bucket(v: f64, weld_tol: f64) -> i64 {
    (v / weld_tol).floor() as i64
}

/// Weld near-coincident positions together at the kernel's native `POINT_MERGE`
/// (1 nm) tolerance — appropriate for high-precision sources (COLLADA stores
/// arbitrary-precision text). For f32-quantised sources (glTF `POSITION` is
/// float32, so coincident vertices land microns apart at metre scale) use
/// [`weld_with_tol`] with a scale-appropriate tolerance instead.
///
/// Returns `(unique_positions, old_to_new)` where `old_to_new[i]` is the index
/// in `unique_positions` that position `i` mapped to.
pub fn weld(positions: &[Point3]) -> (Vec<Point3>, Vec<usize>) {
    weld_with_tol(positions, tol::POINT_MERGE)
}

/// Weld positions, merging any two within `weld_tol` (Euclidean). See [`weld`].
///
/// Each position joins an earlier representative within the tolerance if
/// there is one, and otherwise becomes a representative itself; the unique
/// positions keep the order of their first occurrence. A position with a
/// non-finite coordinate has no distance to anything: it stays its own
/// vertex and takes no weld cell.
pub fn weld_with_tol(positions: &[Point3], weld_tol: f64) -> (Vec<Point3>, Vec<usize>) {
    // Map weld cell → its newest representative; `earlier_in_cell[i]` links
    // representative `i` to the previous one of the same cell. A cell's
    // diagonal is √3 × the tolerance, so it can hold several.
    let mut cell_to_rep = CellIndex::with_capacity(positions.len() / 3);
    let mut unique: Vec<Point3> = Vec::new();
    let mut earlier_in_cell: Vec<Option<usize>> = Vec::new();
    let mut old_to_new: Vec<usize> = Vec::with_capacity(positions.len());

    for &p in positions {
        if !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite()) {
            old_to_new.push(unique.len());
            unique.push(p);
            earlier_in_cell.push(None);
            continue;
        }
        let key = (
            weld_bucket(p.x, weld_tol),
            weld_bucket(p.y, weld_tol),
            weld_bucket(p.z, weld_tol),
        );
        // Probe the 3×3×3 neighbourhood for an existing representative within
        // tol::POINT_MERGE (Euclidean).
        let mut found = None;
        'outer: for dk0 in -1i64..=1 {
            for dk1 in -1i64..=1 {
                for dk2 in -1i64..=1 {
                    // Saturating: a bit-pattern bucket (see `weld_bucket`)
                    // can sit near i64::MAX/MIN, where +1 overflows in debug.
                    let probe = (
                        key.0.saturating_add(dk0),
                        key.1.saturating_add(dk1),
                        key.2.saturating_add(dk2),
                    );
                    let mut next = cell_to_rep.get(probe);
                    while let Some(rep_idx) = next {
                        let rep = unique[rep_idx];
                        let dx = p.x - rep.x;
                        let dy = p.y - rep.y;
                        let dz = p.z - rep.z;
                        if (dx * dx + dy * dy + dz * dz).sqrt() <= weld_tol {
                            found = Some(rep_idx);
                            break 'outer;
                        }
                        next = earlier_in_cell[rep_idx];
                    }
                }
            }
        }
        if let Some(rep_idx) = found {
            old_to_new.push(rep_idx);
        } else {
            let new_idx = unique.len();
            unique.push(p);
            earlier_in_cell.push(cell_to_rep.get(key));
            cell_to_rep.insert(key, new_idx);
            old_to_new.push(new_idx);
        }
    }

    (unique, old_to_new)
}

/// One slot of [`CellIndex`]: a cell key and its newest representative.
type CellSlot = Option<((i64, i64, i64), usize)>;

/// Cell key → newest representative index for [`weld_with_tol`]: an open-addressing
/// table with a fixed hash (no random state, nothing iterated), so lookups
/// and overwrites answer exactly as the ordered map they replace while
/// costing one probe instead of a tree walk on a dense scan's ~10⁶ cells.
struct CellIndex {
    slots: Vec<CellSlot>,
    len: usize,
}

impl CellIndex {
    fn with_capacity(n: usize) -> Self {
        let cap = (n.max(8) * 2).next_power_of_two();
        CellIndex {
            slots: vec![None; cap],
            len: 0,
        }
    }

    fn slot_of(&self, k: (i64, i64, i64)) -> usize {
        // splitmix64 finalizer folded over the three components, so keys
        // that differ only in high bits still spread across the table.
        #[inline]
        fn mix(mut z: u64) -> u64 {
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }
        let mut h = mix((k.0 as u64).wrapping_add(0x9E37_79B9_7F4A_7C15));
        h = mix(h ^ (k.1 as u64).wrapping_add(0x9E37_79B9_7F4A_7C15));
        h = mix(h ^ (k.2 as u64).wrapping_add(0x9E37_79B9_7F4A_7C15));
        (h as usize) & (self.slots.len() - 1)
    }

    fn get(&self, k: (i64, i64, i64)) -> Option<usize> {
        let mask = self.slots.len() - 1;
        let mut i = self.slot_of(k);
        loop {
            match self.slots[i] {
                None => return None,
                Some((key, v)) if key == k => return Some(v),
                Some(_) => i = (i + 1) & mask,
            }
        }
    }

    /// Inserts or overwrites (the caller keeps the link to the old value).
    fn insert(&mut self, k: (i64, i64, i64), v: usize) {
        if (self.len + 1) * 2 > self.slots.len() {
            let old = std::mem::take(&mut self.slots);
            self.slots = vec![None; old.len() * 2];
            self.len = 0;
            for (key, val) in old.into_iter().flatten() {
                self.insert(key, val);
            }
        }
        let mask = self.slots.len() - 1;
        let mut i = self.slot_of(k);
        loop {
            match self.slots[i] {
                None => {
                    self.slots[i] = Some((k, v));
                    self.len += 1;
                    return;
                }
                Some((key, _)) if key == k => {
                    self.slots[i] = Some((k, v));
                    return;
                }
                Some(_) => i = (i + 1) & mask,
            }
        }
    }
}

/// Remap face indices through `old_to_new`, dropping degenerate faces (where
/// a repeat index appears after remapping — collapsed by welding).
/// Returns `(remapped_faces, face_materials, face_corner_uvs, face_holes)` with
/// parallel arrays. When the outer loop degenerates the face AND its holes are
/// dropped. Hole loops that become degenerate after remapping (repeated index or
/// fewer than 3 distinct) are dropped, but the face is kept with the remaining
/// valid holes.
pub fn remap_faces(
    faces: &[Vec<usize>],
    face_materials: &[u32],
    face_corner_uvs: &[Vec<[f64; 2]>],
    face_holes: &[Vec<Vec<usize>>],
    old_to_new: &[usize],
) -> FilteredFaces {
    let mut out_faces: Vec<Vec<usize>> = Vec::new();
    let mut out_mats: Vec<u32> = Vec::new();
    let mut out_uvs: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut out_holes: FaceHoles = Vec::new();

    let empty_holes: Vec<Vec<usize>> = Vec::new();
    for (((face, &mat), corner_uvs), holes) in faces
        .iter()
        .zip(face_materials.iter())
        .zip(face_corner_uvs.iter())
        .zip(
            face_holes
                .iter()
                .map(Some)
                .chain(std::iter::repeat(None))
                .map(|h| h.unwrap_or(&empty_holes)),
        )
    {
        let remapped: Vec<usize> = face.iter().map(|&i| old_to_new[i]).collect();
        // Drop degenerate outer: any repeated index → collapsed by welding.
        let mut seen = std::collections::BTreeSet::new();
        if !remapped.iter().all(|i| seen.insert(*i)) || remapped.len() < 3 {
            // Outer degenerated → drop face and its holes.
            continue;
        }
        // Remap hole loops; drop degenerate holes (keep face).
        let remapped_holes: Vec<Vec<usize>> = holes
            .iter()
            .filter_map(|hole| {
                let h: Vec<usize> = hole.iter().map(|&i| old_to_new[i]).collect();
                let mut seen_h = std::collections::BTreeSet::new();
                if h.iter().all(|i| seen_h.insert(*i)) && h.len() >= 3 {
                    Some(h)
                } else {
                    None // degenerate hole → drop it, keep face
                }
            })
            .collect();
        out_faces.push(remapped);
        out_mats.push(mat);
        out_uvs.push(corner_uvs.clone());
        out_holes.push(remapped_holes);
    }

    (out_faces, out_mats, out_uvs, out_holes)
}

/// Drop faces whose outer loop references a vertex index outside the position
/// array, and hole loops likewise (the face is kept when only a hole is
/// garbage). Runs before anything else in [`heal_mesh_with_tol`] so untrusted
/// import data (a crafted glTF index buffer, a corrupt source file) can never
/// panic the pipeline with an out-of-bounds index.
///
/// This is **boundary normalization** at the import seam: an index that
/// points outside the mesh's own vertex array is foreign garbage that no
/// healing step could interpret, not kernel geometry (DEVELOPMENT.md rule 4
/// applies to kernel operations; this is pre-kernel filtering, the same
/// category as `drop_zero_area_faces`).
fn drop_out_of_range_faces(
    faces: &[Vec<usize>],
    face_materials: &[u32],
    face_corner_uvs: &[Vec<[f64; 2]>],
    face_holes: &[Vec<Vec<usize>>],
    position_count: usize,
) -> FilteredFaces {
    let mut out_faces: Vec<Vec<usize>> = Vec::with_capacity(faces.len());
    let mut out_mats: Vec<u32> = Vec::with_capacity(faces.len());
    let mut out_uvs: Vec<Vec<[f64; 2]>> = Vec::with_capacity(faces.len());
    let mut out_holes: FaceHoles = Vec::with_capacity(faces.len());

    let empty_holes: Vec<Vec<usize>> = Vec::new();
    for (((face, &mat), corner_uvs), holes) in faces
        .iter()
        .zip(face_materials.iter())
        .zip(face_corner_uvs.iter())
        .zip(
            face_holes
                .iter()
                .map(Some)
                .chain(std::iter::repeat(None))
                .map(|h| h.unwrap_or(&empty_holes)),
        )
    {
        if !face.iter().all(|&i| i < position_count) {
            continue; // garbage outer loop → drop the face (and its holes)
        }
        let valid_holes: Vec<Vec<usize>> = holes
            .iter()
            .filter(|hole| hole.iter().all(|&i| i < position_count))
            .cloned()
            .collect();
        out_faces.push(face.clone());
        out_mats.push(mat);
        out_uvs.push(corner_uvs.clone());
        out_holes.push(valid_holes);
    }

    (out_faces, out_mats, out_uvs, out_holes)
}

/// Drop positions referenced by no face and remap face indices to the compacted
/// list (preserving first-use order).
///
/// A COLLADA `<mesh>` shares one `<vertices>` source across every primitive
/// group, so it carries vertices used only by `<lines>` edges (SketchUp exports
/// standalone edges as lines, which we ignore for solid import) or by unreferenced
/// hole vertices. After healing, those positions are referenced by no emitted
/// face, and `Object::from_polygons` rejects the whole mesh with "vertex N is
/// not used by any face". Compacting them away is import boundary normalization
/// — foreign-input artefacts at the seam, not kernel geometry (DEVELOPMENT.md rule 4).
///
/// Face material / corner-UV arrays are parallel to `faces` and need no change.
/// Hole vertices are counted as referenced and remapped along with face vertices.
// Return type uses FaceHoles (Vec<Vec<Vec<usize>>>) which clippy flags as
// complex; it matches the module's canonical alias and is intentional.
#[allow(clippy::type_complexity)]
pub fn compact_unused(
    positions: &[Point3],
    faces: &[Vec<usize>],
    face_holes: &[Vec<Vec<usize>>],
) -> (Vec<Point3>, Vec<Vec<usize>>, Vec<Vec<Vec<usize>>>) {
    let (compact, out_faces, out_holes, _) = compact_unused_mapped(positions, faces, face_holes);
    (compact, out_faces, out_holes)
}

/// [`compact_unused`], also returning where each input position went: its
/// index among the kept positions, `None` for one no face references.
#[allow(clippy::type_complexity)]
pub fn compact_unused_mapped(
    positions: &[Point3],
    faces: &[Vec<usize>],
    face_holes: &[Vec<Vec<usize>>],
) -> (
    Vec<Point3>,
    Vec<Vec<usize>>,
    Vec<Vec<Vec<usize>>>,
    VertexMap,
) {
    let mut old_to_new = vec![usize::MAX; positions.len()];
    let mut compact: Vec<Point3> = Vec::new();
    let mut out_faces: Vec<Vec<usize>> = Vec::with_capacity(faces.len());
    let mut out_holes: Vec<Vec<Vec<usize>>> = Vec::with_capacity(faces.len());

    let empty_holes: Vec<Vec<usize>> = Vec::new();
    for (face, holes) in faces
        .iter()
        .zip(face_holes.iter().map(Some).chain(std::iter::repeat(None)))
    {
        let holes = holes.unwrap_or(&empty_holes);
        let mut new_face = Vec::with_capacity(face.len());
        for &vi in face {
            if old_to_new[vi] == usize::MAX {
                old_to_new[vi] = compact.len();
                compact.push(positions[vi]);
            }
            new_face.push(old_to_new[vi]);
        }
        out_faces.push(new_face);
        // Remap hole vertices (count them as referenced).
        let new_holes: Vec<Vec<usize>> = holes
            .iter()
            .map(|hole| {
                hole.iter()
                    .map(|&vi| {
                        if old_to_new[vi] == usize::MAX {
                            old_to_new[vi] = compact.len();
                            compact.push(positions[vi]);
                        }
                        old_to_new[vi]
                    })
                    .collect()
            })
            .collect();
        out_holes.push(new_holes);
    }

    let map = old_to_new
        .into_iter()
        .map(|i| (i != usize::MAX).then_some(i))
        .collect();
    (compact, out_faces, out_holes, map)
}

// ── Two-sided dedup ───────────────────────────────────────────────────────────

/// Detect and remove the "back" duplicate from SketchUp's two-sided export.
///
/// A face pair is two-sided if their vertex-id sets are equal (as sorted
/// tuples) but their cyclic order is the reverse of each other. One face is
/// kept for the two, in the place of the first and turned the way it is. It
/// takes its material and corner UVs from the first painted copy
/// (a material other than [`NO_MATERIAL`]), and its holes from the first copy
/// that has any.
///
/// Two solids that touch face to face hold such pairs as well, one face to
/// each solid. A patch of pairs (joined by shared edges) is taken for one of
/// those, and kept whole, when single faces close it off all round: two or
/// more meet every edge of its rim. A doubled sheet, a doubled shell, and a
/// doubled fin on a single-sided solid all have an edge where none do.
///
/// Identical windings are NOT deduplicated — only opposite-winding duplicates.
/// Deduplication is keyed on the OUTER loop only. The algorithm is idempotent.
pub fn dedup_two_sided(
    faces: &[Vec<usize>],
    face_materials: &[u32],
    face_corner_uvs: &[Vec<[f64; 2]>],
    face_holes: &[Vec<Vec<usize>>],
) -> FilteredFaces {
    dedup_two_sided_by(
        faces,
        face_materials,
        face_corner_uvs,
        face_holes,
        &|material| material != NO_MATERIAL,
    )
}

/// The faces drawn over one outer loop's vertices, in order.
struct Copies {
    faces: Vec<usize>,
    /// Whether each winds against the first.
    opposed: Vec<bool>,
}

/// [`dedup_two_sided`], with `painted` saying which materials are paint.
fn dedup_two_sided_by(
    faces: &[Vec<usize>],
    face_materials: &[u32],
    face_corner_uvs: &[Vec<[f64; 2]>],
    face_holes: &[Vec<Vec<usize>>],
    painted: &dyn Fn(u32) -> bool,
) -> FilteredFaces {
    let holes_of = |f: usize| face_holes.get(f).map(Vec::as_slice).unwrap_or(&[]);

    let mut by_outline: BTreeMap<Vec<usize>, Vec<usize>> = BTreeMap::new();
    for (f, face) in faces.iter().enumerate() {
        let mut key = face.clone();
        key.sort_unstable();
        by_outline.entry(key).or_default().push(f);
    }
    let mut pairs: Vec<Copies> = by_outline
        .into_values()
        .filter(|copies| copies.len() > 1)
        .filter_map(|copies| {
            let reversed: Vec<usize> = faces[copies[0]].iter().rev().copied().collect();
            let opposed: Vec<bool> = copies
                .iter()
                .enumerate()
                .map(|(k, &f)| k > 0 && is_cyclic_equal(&reversed, &faces[f]))
                .collect();
            opposed.contains(&true).then_some(Copies {
                faces: copies,
                opposed,
            })
        })
        .collect();
    let touching = touching_pairs(faces, face_holes, &pairs);
    let mut is_touching = touching.iter();
    pairs.retain(|_| !is_touching.next().copied().unwrap_or(false));

    let mut dropped = vec![false; faces.len()];
    // First copy → the pair it stands for.
    let mut pair_of: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, pair) in pairs.iter().enumerate() {
        pair_of.insert(pair.faces[0], i);
        for (&f, &opposed) in pair.faces.iter().zip(&pair.opposed) {
            dropped[f] = opposed;
        }
    }

    let mut out_faces: Vec<Vec<usize>> = Vec::new();
    let mut out_mats: Vec<u32> = Vec::new();
    let mut out_uvs: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut out_holes: FaceHoles = Vec::new();
    for f in (0..faces.len()).filter(|&f| !dropped[f]) {
        let (mut paint, mut holed) = (f, f);
        if let Some(&i) = pair_of.get(&f) {
            let pair = &pairs[i];
            // The face itself, then the copies it stands for.
            let copies = || {
                pair.faces
                    .iter()
                    .zip(&pair.opposed)
                    .filter(|&(&c, &opposed)| opposed || c == f)
                    .map(|(&c, _)| c)
            };
            paint = copies().find(|&c| painted(face_materials[c])).unwrap_or(f);
            holed = copies().find(|&c| !holes_of(c).is_empty()).unwrap_or(f);
        }
        let uvs = &face_corner_uvs[paint];
        out_uvs.push(if paint == f {
            uvs.clone()
        } else {
            // The same corners, listed from another start and the other way.
            let n = faces[paint].len();
            let start = faces[paint].iter().position(|&v| v == faces[f][0]);
            (0..n)
                .filter_map(|k| uvs.get((start? + n - k) % n).copied())
                .collect()
        });
        let holes = holes_of(holed).iter();
        out_holes.push(if holed == f {
            holes.cloned().collect()
        } else {
            holes.map(|h| h.iter().rev().copied().collect()).collect()
        });
        out_faces.push(faces[f].clone());
        out_mats.push(face_materials[paint]);
    }

    (out_faces, out_mats, out_uvs, out_holes)
}

/// Which of `pairs` are where solids touch face to face
/// ([`dedup_two_sided`]).
fn touching_pairs(
    faces: &[Vec<usize>],
    face_holes: &[Vec<Vec<usize>>],
    pairs: &[Copies],
) -> Vec<bool> {
    /// What meets one edge of a pair.
    #[derive(Default)]
    struct Meeting {
        pairs: Vec<usize>,
        single_faces: usize,
    }
    if pairs.is_empty() {
        return Vec::new();
    }
    let edges_of = |f: usize| {
        let holes = face_holes.get(f).map(Vec::as_slice).unwrap_or(&[]);
        std::iter::once(&faces[f]).chain(holes).flat_map(|ring| {
            (0..ring.len()).map(move |k| {
                let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
                (a.min(b), a.max(b))
            })
        })
    };
    let mut single = vec![true; faces.len()];
    let mut edges: BTreeMap<(usize, usize), Meeting> = BTreeMap::new();
    for (i, pair) in pairs.iter().enumerate() {
        for &f in &pair.faces {
            single[f] = false;
            for edge in edges_of(f) {
                let meeting = edges.entry(edge).or_default();
                if meeting.pairs.last() != Some(&i) {
                    meeting.pairs.push(i);
                }
            }
        }
    }
    for f in (0..faces.len()).filter(|&f| single[f]) {
        for edge in edges_of(f) {
            if let Some(meeting) = edges.get_mut(&edge) {
                meeting.single_faces += 1;
            }
        }
    }

    let mut patches = UnionFind::new(pairs.len());
    for meeting in edges.values() {
        for two in meeting.pairs.windows(2) {
            patches.union(two[0], two[1]);
        }
    }
    let mut has_rim = vec![false; pairs.len()];
    let mut closed_off = vec![true; pairs.len()];
    for meeting in edges.values() {
        if let [only] = meeting.pairs[..] {
            let patch = patches.find(only);
            has_rim[patch] = true;
            closed_off[patch] &= meeting.single_faces >= 2;
        }
    }
    (0..pairs.len())
        .map(|i| {
            let patch = patches.find(i);
            has_rim[patch] && closed_off[patch]
        })
        .collect()
}

/// True if `a` and `b` have the same length and `a` is a cyclic rotation of `b`.
fn is_cyclic_equal(a: &[usize], b: &[usize]) -> bool {
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let n = a.len();
    (0..n).any(|shift| (0..n).all(|i| a[i] == b[(i + shift) % n]))
}

// ── T-junction healing ────────────────────────────────────────────────────────

/// If `p` lies on the **open** segment `(a, b)` — strictly between the endpoints
/// and within `on_tol` perpendicular distance — return its parameter
/// `t ∈ (0, 1)` (so `closest = a + (b−a)·t`). Otherwise `None`.
///
/// "Strictly between" excludes points within `on_tol` of either endpoint, so
/// shared corners are never treated as T-junctions.
///
/// `on_tol` is the caller's weld tolerance: a genuine T-vertex from an
/// f32-quantised source sits off the exact edge line by the same order of
/// noise the weld pass merges, so the on-segment gate must scale with it
/// (the native `tol::POINT_MERGE` would reject every f32-sourced T-junction).
fn point_on_open_segment(p: Point3, a: Point3, b: Point3, on_tol: f64) -> Option<f64> {
    let ab = b - a;
    let len_sq = ab.length_squared();
    if len_sq <= on_tol * on_tol {
        return None; // degenerate edge
    }
    let len = len_sq.sqrt();
    let t = (p - a).dot(ab) / len_sq;
    // Reject if the foot of the perpendicular is within tol of either endpoint.
    let margin = on_tol / len;
    if t <= margin || t >= 1.0 - margin {
        return None;
    }
    let closest = a + ab * t;
    if (p - closest).length_squared() <= on_tol * on_tol {
        Some(t)
    } else {
        None
    }
}

/// Linearly interpolate two corner UVs at parameter `t`.
#[inline]
fn lerp_uv(ua: [f64; 2], ub: [f64; 2], t: f64) -> [f64; 2] {
    [ua[0] + t * (ub[0] - ua[0]), ua[1] + t * (ub[1] - ua[1])]
}

/// How many points T-junction healing may add to the faces of a mesh, for
/// each corner the mesh has. Sound meshes add far fewer than one; past this
/// the output would grow with the square of the input.
const SPLICES_PER_CORNER: usize = 8;

/// Heal T-junctions: where a vertex lies on the interior of another face's edge
/// (a "T"), splice it into that edge so the half-edges pair up manifold.
///
/// SketchUp's triangulation routinely places a vertex mid-edge of a coplanar
/// neighbour. After welding, the long edge `(v0, v2)` has no manifold twin
/// (the neighbour carries `(v2, v1)` and `(v1, v0)` instead), leaving the shell
/// open. Splitting `(v0, v2)` into `(v0, v1), (v1, v2)` restores pairing. The
/// resulting "straight" (collinear) corner is accepted by `from_polygons`
/// (`crates/kernel/src/build.rs`): it rejects repeated indices, non-planar
/// faces, and duplicate directed edges — but not collinear corners.
///
/// Runs after `dedup_two_sided` so it only touches the kept front shell.
/// Idempotent: a second pass finds no interior hits (endpoints are excluded).
///
/// A face's own vertices are never spliced into its own loop (a weakly-simple
/// polygon whose corner touches the interior of one of its other edges would
/// otherwise come out with a repeated index, which `from_polygons` rejects as
/// `DegenerateFace` — turning valid input into a skipped face).
///
/// `on_tol` is the on-segment tolerance (see [`point_on_open_segment`]):
/// callers pass the same weld tolerance the mesh was welded with, so
/// f32-quantised sources recognise T-vertices at their own precision. It is
/// floored at `tol::POINT_MERGE`, the tightest meaningful gate.
///
/// Hole loops are threaded through unchanged (conservative: hole edges are not
/// spliced). Face order and count are preserved so the parallel `face_holes`
/// array stays aligned.
///
/// Candidate lookup goes through a [`BoxTree`] of the vertices (one build per
/// call), so the cost is near-linear in mesh size, however unevenly its
/// vertices and edge lengths are spread, instead of the full scan's
/// O(edges × vertices) — with per-edge results identical to that scan (the
/// tree only prunes vertices provably beyond the on-segment tolerance;
/// see `split_t_junctions_reference` and the property test pinning identity).
///
/// At most [`SPLICES_PER_CORNER`] points are added per corner of the mesh.
/// The first face past that, and every one after it, stays as it was.
pub fn split_t_junctions(
    faces: &[Vec<usize>],
    face_materials: &[u32],
    face_corner_uvs: &[Vec<[f64; 2]>],
    face_holes: &[Vec<Vec<usize>>],
    positions: &[Point3],
    on_tol: f64,
) -> FilteredFaces {
    split_t_junctions_impl(
        faces,
        face_materials,
        face_corner_uvs,
        face_holes,
        positions,
        on_tol,
        true,
    )
    .0
}

/// Reference implementation of [`split_t_junctions`] with the vertex tree
/// bypassed — an honest linear scan of every candidate vertex per edge, kept
/// so the executable specs and property tests can assert the tree path
/// returns byte-for-byte identical results (DEVELOPMENT.md rule 3),
/// mirroring `ear_clip_reference` in crates/tessellate. Not part of the
/// supported API.
#[cfg(test)]
fn split_t_junctions_reference(
    faces: &[Vec<usize>],
    face_materials: &[u32],
    face_corner_uvs: &[Vec<[f64; 2]>],
    face_holes: &[Vec<Vec<usize>>],
    positions: &[Point3],
    on_tol: f64,
) -> FilteredFaces {
    split_t_junctions_impl(
        faces,
        face_materials,
        face_corner_uvs,
        face_holes,
        positions,
        on_tol,
        false,
    )
    .0
}

/// Shared body of `split_t_junctions`/`split_t_junctions_reference`: with
/// `use_tree` set, each edge tests only the candidates near its segment;
/// without it, every candidate is tested. Both paths take candidates in
/// ascending vertex-id order and share [`point_on_open_segment`] and the
/// stable sort by parameter `t`, so they emit identical output on any input.
///
/// Also returns how many faces have a vertex on an edge that was not spliced
/// in, the mesh being past its limit.
fn split_t_junctions_impl(
    faces: &[Vec<usize>],
    face_materials: &[u32],
    face_corner_uvs: &[Vec<[f64; 2]>],
    face_holes: &[Vec<Vec<usize>>],
    positions: &[Point3],
    on_tol: f64,
    use_tree: bool,
) -> (FilteredFaces, usize) {
    // The tightest meaningful on-segment gate is the native point-merge
    // tolerance.
    let on_tol = on_tol.max(tol::POINT_MERGE);

    // Candidate vertices: those used as a corner by some face (outer loops only).
    let mut used: Vec<bool> = vec![false; positions.len()];
    for face in faces {
        for &v in face {
            if v < used.len() {
                used[v] = true;
            }
        }
    }
    let candidates: Vec<usize> = (0..positions.len()).filter(|&i| used[i]).collect();
    let tree =
        use_tree.then(|| BoxTree::new(candidates.iter().map(|&v| Aabb::around([positions[v]]))));

    // Calls `found` with each vertex on the open edge (a, b) and its
    // parameter, until it answers true.
    let on_edge = |a: usize, b: usize, found: &mut dyn FnMut(f64, usize) -> bool| -> bool {
        let (pa, pb) = (positions[a], positions[b]);
        let mut test = |v: usize| {
            point_on_open_segment(positions[v], pa, pb, on_tol).is_some_and(|t| found(t, v))
        };
        match &tree {
            Some(tree) => {
                // Twice the gate, and room for the rounding in it.
                let size = [pa.x, pa.y, pa.z, pb.x, pb.y, pb.z]
                    .into_iter()
                    .fold(0.0_f64, |m, v| m.max(v.abs()));
                let pad = 2.0 * on_tol + 8.0 * f64::EPSILON * size;
                tree.any(|b| b.meets_segment(pa, pb, pad), |i| test(candidates[i]))
            }
            None => candidates.iter().any(|&v| test(v)),
        }
    };

    let limit = SPLICES_PER_CORNER * faces.iter().map(Vec::len).sum::<usize>();
    let mut spliced = 0usize;
    let mut full = false;
    let mut left_as_is = 0usize;

    let mut out_faces: Vec<Vec<usize>> = Vec::with_capacity(faces.len());
    let mut out_uvs: Vec<Vec<[f64; 2]>> = Vec::with_capacity(faces.len());
    let mut hits: Vec<(f64, usize)> = Vec::new();

    for (face, corner_uvs) in faces.iter().zip(face_corner_uvs.iter()) {
        let n = face.len();
        // UVs are usable only when there is one per corner.
        let has_uv = corner_uvs.len() == n && n > 0;

        // Vertices already on this face's boundary: its own corners, plus
        // any vertex spliced into one of its earlier edges. A face's own
        // vertex must never be spliced into its own loop — the repeated
        // index would make `from_polygons` reject the (otherwise valid)
        // face as `DegenerateFace`.
        let mut boundary: std::collections::BTreeSet<usize> = face.iter().copied().collect();
        let mut new_face: Vec<usize> = Vec::with_capacity(n);
        let mut new_uv: Vec<[f64; 2]> = Vec::with_capacity(if has_uv { n } else { 0 });
        let room = limit - spliced;

        for k in 0..n {
            if full {
                break;
            }
            let a = face[k];
            let b = face[(k + 1) % n];
            new_face.push(a);
            if has_uv {
                new_uv.push(corner_uvs[k]);
            }

            // Interior vertices on edge (a, b), in vertex order so equal
            // parameters sort the same however they were found.
            hits.clear();
            full = on_edge(a, b, &mut |t, v| {
                if !boundary.contains(&v) {
                    hits.push((t, v));
                }
                new_face.len() - (k + 1) + hits.len() > room
            });
            hits.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));

            for &(t, v) in &hits {
                boundary.insert(v);
                new_face.push(v);
                if has_uv {
                    new_uv.push(lerp_uv(corner_uvs[k], corner_uvs[(k + 1) % n], t));
                }
            }
        }

        if full {
            let misses_one =
                (0..n).any(|k| on_edge(face[k], face[(k + 1) % n], &mut |_, v| !face.contains(&v)));
            left_as_is += usize::from(misses_one);
            out_faces.push(face.clone());
            out_uvs.push(if has_uv {
                corner_uvs.clone()
            } else {
                Vec::new()
            });
            continue;
        }
        spliced += new_face.len() - n;
        out_faces.push(new_face);
        out_uvs.push(new_uv);
    }

    // Holes pass through unchanged (conservative — no T-junction healing on
    // hole edges). face_holes may be shorter than faces when all entries are
    // empty.
    let out_holes: FaceHoles = (0..faces.len())
        .map(|i| face_holes.get(i).cloned().unwrap_or_default())
        .collect();

    (
        (out_faces, face_materials.to_vec(), out_uvs, out_holes),
        left_as_is,
    )
}

/// Signed volume × 6 of an oriented face set (fan-triangulated). Positive when
/// the faces are wound CCW-from-outside (outward normals); negative when the
/// whole shell is inside-out. Meaningful only for a closed mesh.
///
/// Tetrahedra are summed relative to the shell's own first vertex, not the
/// world origin: for a closed shell the sum is independent of the reference
/// point, but summing from the origin makes every term O(offset³) for a shell
/// baked far from the origin, and the near-cancelling sum's rounding error
/// (O(offset³·ε)) can exceed the true O(extent³) volume and flip its sign.
fn signed_volume6(faces: &[Vec<usize>], positions: &[Point3]) -> f64 {
    let Some(reference) = faces.iter().find(|f| f.len() >= 3).map(|f| positions[f[0]]) else {
        return 0.0;
    };
    let mut v6 = 0.0;
    for face in faces {
        if face.len() < 3 {
            continue;
        }
        let p0 = positions[face[0]] - reference;
        for i in 1..face.len() - 1 {
            let p1 = positions[face[i]] - reference;
            let p2 = positions[face[i + 1]] - reference;
            v6 += p0.dot(p1.cross(p2));
        }
    }
    v6
}

/// A shell as the inside-out test reads it: its vertices, its rings, and six
/// times the volume they bound, `None` for one that is not closed.
type ShellSides<'a> = (&'a [Point3], &'a [Vec<usize>], Option<f64>);

/// Which of `shells` are closed, inside-out and free-standing: not within a
/// closed outward one, whose cavity such a shell would be. A cavity lies
/// inside with every vertex; a shell that only reaches into a solid is none.
fn free_standing_inside_out(shells: &[ShellSides]) -> Vec<bool> {
    /// How many of a shell's vertices are asked about, evenly spread.
    const PROBES: usize = 64;
    /// How far toward the shell's middle each is moved first, as a share of
    /// the way: a cavity may touch the wall around it.
    const INWARD: f64 = 1e-5;

    let outward: Vec<ShellSides> = shells
        .iter()
        .copied()
        .filter(|(_, _, volume6)| volume6.is_some_and(|v| v > 0.0))
        .collect();
    let corners = |rings: &[Vec<usize>]| -> Vec<usize> {
        let mut ids: Vec<usize> = rings.iter().flatten().copied().collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    };
    let tree =
        BoxTree::new(outward.iter().map(|(positions, rings, _)| {
            Aabb::around(rings.iter().flatten().map(|&v| positions[v]))
        }));
    let indexed: Vec<OnceCell<ClosedShell>> = outward.iter().map(|_| OnceCell::new()).collect();
    shells
        .iter()
        .map(|&(positions, rings, volume6)| {
            if volume6.is_none_or(|v| v >= 0.0) {
                return false;
            }
            let ids = corners(rings);
            let Some(&first) = ids.first() else {
                return false;
            };
            let first = positions[first];
            let sum = ids.iter().fold(Vec3::new(0.0, 0.0, 0.0), |sum, &v| {
                sum + (positions[v] - first)
            });
            let middle = first + sum * (1.0 / ids.len() as f64);
            let points: Vec<Point3> = ids
                .iter()
                .map(|&v| positions[v] + (middle - positions[v]) * INWARD)
                .collect();
            let bounds = Aabb::around(points.iter().copied());
            let stride = points.len().div_ceil(PROBES);
            let enclosed = tree.any(
                |around| around.contains(&bounds),
                |k| {
                    let shell = indexed[k].get_or_init(|| {
                        let (positions, rings, _) = outward[k];
                        ClosedShell::new(positions, rings.iter().map(Vec::as_slice))
                    });
                    points.iter().step_by(stride).all(|&p| shell.encloses(p))
                },
            );
            !enclosed
        })
        .collect()
}

/// Every ring of a face set — the outer loops, then each face's hole loops —
/// as one list. A hole loop winds opposite its face's outer loop
/// ([`normalize_hole_winding`]), so the list reads as an oriented surface in
/// which a hole's edge pairs with the wall that runs through it: the closed
/// test, signed volume and winding number all need the hole rings, or a
/// face with a hole (the annulus round a shank) leaves its hole's wall edges
/// unpaired and the whole shell reads open.
fn rings_with_holes(faces: &[Vec<usize>], face_holes: &[Vec<Vec<usize>>]) -> Vec<Vec<usize>> {
    let mut rings: Vec<Vec<usize>> = faces.to_vec();
    for holes in face_holes {
        rings.extend(holes.iter().cloned());
    }
    rings
}

/// True if every directed edge `(a, b)` of the face set has its reverse
/// `(b, a)` — i.e. the mesh is closed (manifold or not). Orientation is only
/// well-defined for a closed shell, so we gate the flip on this.
fn is_closed(faces: &[Vec<usize>]) -> bool {
    use std::collections::BTreeSet;
    let mut dir: BTreeSet<(usize, usize)> = BTreeSet::new();
    for face in faces {
        let n = face.len();
        for k in 0..n {
            dir.insert((face[k], face[(k + 1) % n]));
        }
    }
    dir.iter().all(|&(a, b)| dir.contains(&(b, a)))
}

/// Normalize each **closed** shell to outward orientation: if a shell's signed
/// volume is negative that solid is inside-out (e.g. SketchUp faces reversed in
/// the source model — invisible there because SketchUp renders double-sided,
/// but a single-sided renderer culls every face and push/pull inverts). Reverse
/// each of its faces' winding (and corner UVs) so normals point outward.
///
/// The decision is made **per connected component** (faces joined by shared
/// undirected edges — the same adjacency [`orient_consistent`]'s flood fill
/// walks): one raw mesh can carry several disjoint shells (a multi-primitive
/// glTF mesh, a SketchUp geometry run, a multi-group COLLADA `<mesh>`), and a
/// global closed/volume test would let the largest shell mask an inside-out
/// sibling — or wrongly flip a correct one.
///
/// A closed negative shell **enclosed by** a closed positive shell is left
/// alone: that is a hollow solid's cavity, and inward winding is its correct
/// orientation (the kernel's boolean subtraction emits exactly this shape —
/// cavity walls facing into the removed volume). Only free-standing
/// inside-out shells are flipped.
///
/// A closed positive shell is never flipped, even inside one that is: a
/// correct solid in a room wound inward and a hollow solid wound backwards as
/// a whole are the same geometry, and the file does not say which was meant.
///
/// When flipping, hole loops are also reversed (their winding is relative to the
/// outer loop's normal, so they must be flipped together).
///
/// Open shells are left untouched — orientation is ambiguous without a closed
/// volume, and flipping could make things worse. Import boundary normalization,
/// same category as weld / two-sided dedup / T-junction healing.
pub fn orient_outward(
    faces: &[Vec<usize>],
    face_materials: &[u32],
    face_corner_uvs: &[Vec<[f64; 2]>],
    face_holes: &[Vec<Vec<usize>>],
    positions: &[Point3],
) -> FilteredFaces {
    let n = faces.len();

    // Union faces across shared undirected edges into components. Hole rings
    // participate in adjacency too: a face filling another face's hole pairs
    // its outer edges against the hole's edges, and the two must share one
    // flip decision — flipping only one side would invert a clean pairing
    // into duplicate directed edges.
    let mut uf = UnionFind::new(n);
    let mut edge_first: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let empty_holes: Vec<Vec<usize>> = Vec::new();
    for (fi, face) in faces.iter().enumerate() {
        let holes = face_holes.get(fi).unwrap_or(&empty_holes);
        for ring in std::iter::once(face).chain(holes.iter()) {
            let m = ring.len();
            for k in 0..m {
                let (a, b) = (ring[k], ring[(k + 1) % m]);
                let key = if a < b { (a, b) } else { (b, a) };
                match edge_first.get(&key) {
                    Some(&f0) => uf.union(f0, fi),
                    None => {
                        edge_first.insert(key, fi);
                    }
                }
            }
        }
    }
    let mut components: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for fi in 0..n {
        components.entry(uf.find(fi)).or_default().push(fi);
    }

    // Classify each component once: its rings (outer loops and hole loops),
    // whether it is closed, and its signed volume. Hole loops are read
    // wound against their face's outer loop whatever the source gave.
    let holes_opposed = normalize_hole_winding(faces, face_holes, positions);
    struct Comp {
        face_ids: Vec<usize>,
        rings: Vec<Vec<usize>>,
        closed: bool,
        volume6: f64,
    }
    let comps: Vec<Comp> = components
        .into_values()
        .map(|face_ids| {
            let outers: Vec<Vec<usize>> = face_ids.iter().map(|&f| faces[f].clone()).collect();
            let holes: Vec<Vec<Vec<usize>>> = face_ids
                .iter()
                .map(|&f| holes_opposed.get(f).cloned().unwrap_or_default())
                .collect();
            let rings = rings_with_holes(&outers, &holes);
            let closed = is_closed(&rings);
            let volume6 = if closed {
                signed_volume6(&rings, positions)
            } else {
                0.0
            };
            Comp {
                face_ids,
                rings,
                closed,
                volume6,
            }
        })
        .collect();

    // Per component: only a closed, inside-out, FREE-STANDING shell is
    // flipped. A closed negative shell enclosed by a closed positive one is
    // a hollow-solid cavity whose inward winding is the kernel's own
    // convention (boolean subtraction emits cavity walls facing into the
    // removed volume) — "correcting" it would turn a hollow solid inside
    // out.
    let shells: Vec<ShellSides> = comps
        .iter()
        .map(|c| (positions, c.rings.as_slice(), c.closed.then_some(c.volume6)))
        .collect();
    let mut flip = vec![false; n];
    for (comp, turn) in comps.iter().zip(free_standing_inside_out(&shells)) {
        for &f in &comp.face_ids {
            flip[f] = turn;
        }
    }

    apply_winding_flips(&flip, faces, face_materials, face_corner_uvs, face_holes)
}

/// Emit `(faces, materials, corner_uvs, holes)` with every face whose `flip`
/// flag is set reversed (outer loop, corner UVs, and hole loops together).
/// Shared by [`orient_outward`] and [`orient_consistent`].
fn apply_winding_flips(
    flip: &[bool],
    faces: &[Vec<usize>],
    face_materials: &[u32],
    face_corner_uvs: &[Vec<[f64; 2]>],
    face_holes: &[Vec<Vec<usize>>],
) -> FilteredFaces {
    let n = faces.len();
    let mut out_faces: Vec<Vec<usize>> = Vec::with_capacity(n);
    let mut out_uvs: Vec<Vec<[f64; 2]>> = Vec::with_capacity(n);
    let mut out_holes: FaceHoles = Vec::with_capacity(n);
    for i in 0..n {
        if flip[i] {
            out_faces.push(faces[i].iter().rev().copied().collect());
            out_uvs.push(face_corner_uvs[i].iter().rev().copied().collect());
            out_holes.push(
                face_holes
                    .get(i)
                    .map(|hs| {
                        hs.iter()
                            .map(|h| h.iter().rev().copied().collect())
                            .collect()
                    })
                    .unwrap_or_default(),
            );
        } else {
            out_faces.push(faces[i].clone());
            out_uvs.push(face_corner_uvs[i].clone());
            out_holes.push(face_holes.get(i).cloned().unwrap_or_default());
        }
    }
    (out_faces, face_materials.to_vec(), out_uvs, out_holes)
}

/// Every face turned over: outer loops, corner UVs and hole loops reversed.
/// A transform with a negative determinant mirrors a mesh, which leaves each
/// loop winding about the face's back; an importer that bakes one in turns
/// the faces over first, so their fronts stay fronts.
pub fn reverse_winding(
    faces: &[Vec<usize>],
    face_corner_uvs: &[Vec<[f64; 2]>],
    face_holes: &[Vec<Vec<usize>>],
) -> (Vec<Vec<usize>>, FaceCornerUvs, FaceHoles) {
    let all = vec![true; faces.len()];
    let (faces, _, uvs, holes) = apply_winding_flips(&all, faces, &[], face_corner_uvs, face_holes);
    (faces, uvs, holes)
}

// ── Consistent orientation (flood fill) ─────────────────────────────────────────

/// True if any of `rings` (a face's outer loop, then its hole loops),
/// optionally read in reverse, traverses the directed edge `a -> b`.
fn rings_traverse(rings: &[&[usize]], reversed: bool, a: usize, b: usize) -> bool {
    rings.iter().any(|ring| {
        let m = ring.len();
        (0..m).any(|k| {
            let (mut x, mut y) = (ring[k], ring[(k + 1) % m]);
            if reversed {
                std::mem::swap(&mut x, &mut y);
            }
            x == a && y == b
        })
    })
}

/// Make adjacent faces *consistently* wound: across every interior (manifold)
/// edge the two incident faces must traverse it in OPPOSITE directions. SketchUp
/// sometimes exports a shell with a subset of faces reversed relative to their
/// neighbours — invisible in its double-sided view, but `from_polygons` rejects
/// it ("directed edge … traversed by more than one face"). A breadth-first flood
/// over edge adjacency flips faces into agreement with a per-connected-component
/// seed.
///
/// A face's hole loops are edges like its outer loop's: the wall that runs
/// through a hole shares the hole's edges, so adjacency and agreement read
/// every ring. Hole loops must already wind opposite their face's outer loop
/// ([`normalize_hole_winding`]), as they do for a face that is flipped whole.
///
/// Only edges shared by *exactly two* faces drive propagation. Boundary edges
/// (one face) and genuinely non-manifold edges (>2 faces) are skipped: a
/// non-manifold mesh therefore stays inconsistent and is still reported as
/// skipped downstream — no silent repair of non-solid input (DEVELOPMENT.md rule 4).
///
/// Idempotent on already-consistent meshes (the seed face is never flipped and
/// every neighbour already agrees, so no face is reversed). Runs before
/// [`orient_outward`], which then flips the now-consistent shell so its normals
/// point outward. Hole loops are reversed together with their face, matching
/// `orient_outward`.
pub fn orient_consistent(
    faces: &[Vec<usize>],
    face_materials: &[u32],
    face_corner_uvs: &[Vec<[f64; 2]>],
    face_holes: &[Vec<Vec<usize>>],
) -> FilteredFaces {
    use std::collections::VecDeque;

    let n = faces.len();
    let no_holes: Vec<Vec<usize>> = Vec::new();
    // A face's rings: its outer loop first, then its hole loops.
    let rings_of = |fi: usize| -> Vec<&[usize]> {
        std::iter::once(faces[fi].as_slice())
            .chain(
                face_holes
                    .get(fi)
                    .unwrap_or(&no_holes)
                    .iter()
                    .map(Vec::as_slice),
            )
            .collect()
    };

    // Undirected edge -> incident face indices (once per face, however many
    // of its rings carry the edge).
    let mut edge_faces: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for fi in 0..n {
        for ring in rings_of(fi) {
            let m = ring.len();
            for k in 0..m {
                let a = ring[k];
                let b = ring[(k + 1) % m];
                let key = if a < b { (a, b) } else { (b, a) };
                let entry = edge_faces.entry(key).or_default();
                // Faces arrive in order, so a repeat is always the last.
                if entry.last() != Some(&fi) {
                    entry.push(fi);
                }
            }
        }
    }

    let mut flip = vec![false; n];
    let mut visited = vec![false; n];

    for seed in 0..n {
        if visited[seed] {
            continue;
        }
        visited[seed] = true;
        let mut queue = VecDeque::new();
        queue.push_back(seed);
        while let Some(fi) = queue.pop_front() {
            for ring in rings_of(fi) {
                let m = ring.len();
                for k in 0..m {
                    // The directed edge this face (in its FINAL orientation) traverses.
                    let (mut a, mut b) = (ring[k], ring[(k + 1) % m]);
                    if flip[fi] {
                        std::mem::swap(&mut a, &mut b);
                    }
                    let key = if a < b { (a, b) } else { (b, a) };
                    let incident = &edge_faces[&key];
                    if incident.len() != 2 {
                        continue; // boundary or non-manifold edge: don't propagate
                    }
                    let nb = if incident[0] == fi {
                        incident[1]
                    } else {
                        incident[0]
                    };
                    if visited[nb] {
                        continue; // already decided; conflicts left for the kernel to reject
                    }
                    // The neighbour must traverse the reverse edge (b -> a). Pick the
                    // flip that makes it do so.
                    let nb_rings = rings_of(nb);
                    let need_flip = if rings_traverse(&nb_rings, false, b, a) {
                        false
                    } else if rings_traverse(&nb_rings, true, b, a) {
                        true
                    } else {
                        continue; // shared vertex pair but not a shared edge; ignore
                    };
                    visited[nb] = true;
                    flip[nb] = need_flip;
                    queue.push_back(nb);
                }
            }
        }
    }

    apply_winding_flips(&flip, faces, face_materials, face_corner_uvs, face_holes)
}

// ── Coplanar merge ────────────────────────────────────────────────────────────

/// Unit (Newell) normal of a polygon, or `None` if degenerate.
fn face_normal(face: &[usize], positions: &[Point3]) -> Option<Vec3> {
    let n = face.len();
    let mut nrm = Vec3::new(0.0, 0.0, 0.0);
    for k in 0..n {
        let a = positions[face[k]];
        let b = positions[face[(k + 1) % n]];
        nrm = nrm
            + Vec3::new(
                (a.y - b.y) * (a.z + b.z),
                (a.z - b.z) * (a.x + b.x),
                (a.x - b.x) * (a.y + b.y),
            );
    }
    nrm.normalized().ok()
}

/// Every face's [`face_normal`].
fn face_normals(faces: &[Vec<usize>], positions: &[Point3]) -> Vec<Option<Vec3>> {
    faces.iter().map(|f| face_normal(f, positions)).collect()
}

/// Reverse each hole loop that winds the SAME direction as its face's outer loop
/// so every hole ends up wound OPPOSITE the outer — Hew's native convention
/// ("outer CCW, inner CW seen from the face normal", `from_faces_with_holes`).
///
/// COLLADA `<h>` winding is unspecified, and the tessellator's ear-clip hole
/// bridging needs holes against the outer or it fills/garbles the opening.
/// Returns `face_holes` with each hole normalized; idempotent. A face with a
/// degenerate outer normal is left untouched.
pub fn normalize_hole_winding(
    faces: &[Vec<usize>],
    face_holes: &[Vec<Vec<usize>>],
    positions: &[Point3],
) -> Vec<Vec<Vec<usize>>> {
    faces
        .iter()
        .enumerate()
        .map(|(fi, outer)| {
            let holes = match face_holes.get(fi) {
                Some(h) if !h.is_empty() => h,
                _ => return Vec::new(),
            };
            let Some(outer_n) = face_normal(outer, positions) else {
                return holes.clone();
            };
            holes
                .iter()
                .map(|hole| match face_normal(hole, positions) {
                    // Same direction as the outer loop → reverse to oppose it.
                    Some(hn) if hn.dot(outer_n) > 0.0 => hole.iter().rev().copied().collect(),
                    _ => hole.clone(),
                })
                .collect()
        })
        .collect()
}

/// Whether every vertex of `loop_verts`, and every vertex in `covered`, lies
/// within `plane_tol` of the loop's best-fit (Newell normal + centroid) plane.
/// `covered` is the vertices of the faces the loop is to replace: those
/// inside the loop disappear with the merge, so they must lie in its plane
/// too. A degenerate normal → not planar (caller falls back).
fn loop_is_planar(
    loop_verts: &[usize],
    covered: impl Iterator<Item = usize>,
    positions: &[Point3],
    plane_tol: f64,
) -> bool {
    let normal = match face_normal(loop_verts, positions) {
        Some(n) => n,
        None => return false,
    };
    let n = loop_verts.len() as f64;
    let mut centroid = Vec3::new(0.0, 0.0, 0.0);
    for &v in loop_verts {
        centroid = centroid + positions[v].to_vec();
    }
    centroid = centroid / n;
    loop_verts
        .iter()
        .copied()
        .chain(covered)
        .all(|v| normal.dot(positions[v].to_vec() - centroid).abs() <= plane_tol)
}

/// Minimal union-find over `0..n`.
struct UnionFind {
    parent: Vec<usize>,
}
impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
        }
    }
    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }
    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            self.parent[ra] = rb;
        }
    }
}

/// Cosine tolerance for "same plane normal": ~0.08°. Triangles of one flat
/// SketchUp face are exactly coplanar; real edges meet at much larger angles,
/// and slightly-curved surfaces stay just under this and are left un-merged.
const COPLANAR_DOT: f64 = 1.0 - 1e-6;

/// The edges of face `f`, its holes' included, each low vertex first and with
/// whether the face runs it that way.
fn edges_of<'a>(
    faces: &'a [Vec<usize>],
    face_holes: &'a [Vec<Vec<usize>>],
    f: usize,
) -> impl Iterator<Item = ((usize, usize), bool)> + 'a {
    let holes = face_holes.get(f).map(Vec::as_slice).unwrap_or(&[]);
    std::iter::once(&faces[f]).chain(holes).flat_map(|ring| {
        (0..ring.len()).map(move |k| {
            let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
            ((a.min(b), a.max(b)), a <= b)
        })
    })
}

/// Faces that use one edge, each with whether it runs from low vertex to high.
type EdgeUses = Vec<(usize, bool)>;

/// The edges where solids touch face to face, each with the faces that
/// connect across it, two of the same solid at a time
/// ([`split::contact_connections`]).
///
/// The two sides of a contact are found by where they lie, not by their
/// outlines: each solid's side may be cut into triangles its own way. As in
/// [`touching_pairs`], the faces that lie on each other form patches, and a
/// patch is a contact only when two or more other faces meet every edge of
/// its rim. A sheet drawn from both sides has an edge where none do.
fn contact_edges(
    faces: &[Vec<usize>],
    face_holes: &[Vec<Vec<usize>>],
    positions: &[Point3],
    normals: &[Option<Vec3>],
    edge_faces: &BTreeMap<(usize, usize), Vec<usize>>,
) -> BTreeMap<(usize, usize), Vec<(usize, usize)>> {
    // At the rim of a contact four faces share the edge.
    let mut uses: BTreeMap<(usize, usize), Vec<(usize, bool)>> = edge_faces
        .iter()
        .filter(|(_, sharing)| sharing.len() > 2)
        .map(|(&edge, _)| (edge, Vec::new()))
        .collect();
    if uses.is_empty() {
        return BTreeMap::new();
    }
    for f in 0..faces.len() {
        for (edge, forward) in edges_of(faces, face_holes, f) {
            if let Some(uses) = uses.get_mut(&edge) {
                uses.push((f, forward));
            }
        }
    }

    let mut patches = UnionFind::new(faces.len());
    // Of each edge where faces lie on each other, those groups of them.
    let mut met: BTreeMap<(usize, usize), Vec<EdgeUses>> = BTreeMap::new();
    // Faces of the patches that are not closed off.
    let mut bare = Vec::new();
    for (&edge, uses) in &uses {
        let mut groups = split::faces_around(positions, normals, edge, uses).unwrap_or_default();
        groups.retain(|g| split::is_contact(g));
        if groups.is_empty() {
            continue;
        }
        for group in &groups {
            for two in group.windows(2) {
                patches.union(two[0].0, two[1].0);
            }
        }
        // Two or more other faces make the edge a rim that is closed off,
        // for each group by itself: a sheet may stand on the rim of a
        // contact. With fewer, the groups go on into each other, and one
        // alone ends here, open.
        if uses.len() - groups.iter().map(Vec::len).sum::<usize>() < 2 {
            for two in groups.windows(2) {
                patches.union(two[0][0].0, two[1][0].0);
            }
            if let [only] = &groups[..] {
                bare.push(only[0].0);
            }
        }
        met.insert(edge, groups);
    }
    if met.is_empty() {
        return BTreeMap::new();
    }

    // The triangles of one flat side belong to one patch. A side with a piece
    // missing is not closed off, nor is a sheet at an edge where only its own
    // two sides meet.
    for (edge, sharing) in edge_faces {
        match sharing[..] {
            _ if met.contains_key(edge) => {}
            [f] => bare.push(f),
            [fa, fb] => match normals[fa].zip(normals[fb]).map(|(a, b)| a.dot(b)) {
                Some(dot) if dot >= COPLANAR_DOT => patches.union(fa, fb),
                Some(dot) if dot <= -COPLANAR_DOT => bare.extend([fa, fb]),
                _ => {}
            },
            _ => {}
        }
    }
    let mut open = vec![false; faces.len()];
    for f in bare {
        open[patches.find(f)] = true;
    }
    met.into_iter()
        .filter_map(|(edge, groups)| {
            let sheets: std::collections::BTreeSet<(usize, bool)> = groups
                .iter()
                .filter(|g| open[patches.find(g[0].0)])
                .flatten()
                .copied()
                .collect();
            if groups.iter().flatten().all(|used| sheets.contains(used)) {
                return None;
            }
            // A sheet standing here belongs to neither solid.
            let mut solid = uses[&edge].clone();
            solid.retain(|used| !sheets.contains(used));
            let connected = split::contact_connections(positions, normals, edge, &solid);
            Some((edge, connected))
        })
        .collect()
}

/// Merge coplanar, edge-adjacent, same-material faces back into single polygons.
///
/// COLLADA always triangulates, so a flat face the user drew in SketchUp arrives
/// as a triangle fan. This rebuilds the original polygon so push/pull, selection,
/// and inference treat it as one face.
///
/// **Non-regressive by construction:** faces are only merged when their union
/// has a boundary that chains into exactly one simple loop (every boundary
/// vertex has a single successor and one walk covers all boundary edges). A
/// group with holes, pinch points, or a split boundary is left as its original
/// triangles — never producing a polygon `from_polygons` would reject. Adjacency
/// requires a shared edge + (near-)identical normal + same material, so the
/// merged polygon is planar and keeps the constituent triangles' outward winding.
///
/// **Texture placement is kept:** faces with corner UVs are merged only when
/// one placement fits them all, and never with a face that has none.
///
/// **Touching solids stay two:** around the rim of a contact between solids
/// (`contact_edges`), only faces of the same solid are merged.
///
/// **Holed faces are never unioned:** a face with any holes is forced to stay a
/// singleton (passed through via `keep_original` with its holes intact). Merged
/// triangle clusters always emit an empty holes entry. This keeps `face_holes`
/// correctly aligned with `out_faces` after the merge.
pub fn merge_coplanar(
    faces: &[Vec<usize>],
    face_materials: &[u32],
    face_corner_uvs: &[Vec<[f64; 2]>],
    face_holes: &[Vec<Vec<usize>>],
    positions: &[Point3],
    plane_tol: f64,
) -> FilteredFaces {
    let nf = faces.len();
    if nf == 0 {
        return (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    }

    // Per-face normals; faces with a degenerate normal never merge.
    let normals = face_normals(faces, positions);

    // True when face fi has at least one hole (prevents it from being unioned).
    let has_holes: Vec<bool> = (0..nf)
        .map(|fi| face_holes.get(fi).map(|h| !h.is_empty()).unwrap_or(false))
        .collect();

    // Map each undirected edge → the faces touching it (for adjacency).
    let mut edge_faces: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for fi in 0..nf {
        for (key, _) in edges_of(faces, face_holes, fi) {
            edge_faces.entry(key).or_default().push(fi);
        }
    }

    let contacts = contact_edges(faces, face_holes, positions, &normals, &edge_faces);

    // Union faces that share an edge, same material, (near-)identical normal,
    // one texture placement, AND neither face has holes (holed faces stay
    // singletons).
    let mut uf = UnionFind::new(nf);
    let mapped = |f: usize| !faces[f].is_empty() && face_corner_uvs[f].len() == faces[f].len();
    let one_placement = |fa: usize, fb: usize, normal: Vec3| match (mapped(fa), mapped(fb)) {
        (false, false) => true,
        (true, true) => {
            let corners: Vec<Point3> = [fa, fb]
                .iter()
                .flat_map(|&f| faces[f].iter().map(|&v| positions[v]))
                .collect();
            let uvs = [face_corner_uvs[fa].as_slice(), &face_corner_uvs[fb]].concat();
            uv::one_frame_fits(&corners, &uvs, normal)
        }
        _ => false,
    };
    /// How many differently mapped faces on one edge are compared with each
    /// other; any more stay as they are.
    const MAPPED_ON_EDGE: usize = 32;
    // Many copies of one face stay linear: a face with exactly the material,
    // normal and mapping of an earlier one on the edge matches whatever that
    // one does, so it joins that one and is compared with nothing else.
    for (edge, sharing) in &edge_faces {
        if let Some(connected) = contacts.get(edge) {
            for &(fa, fb) in connected {
                if !has_holes[fa]
                    && !has_holes[fb]
                    && face_materials[fa] == face_materials[fb]
                    && let (Some(na), Some(nb)) = (normals[fa], normals[fb])
                    && na.dot(nb) >= COPLANAR_DOT
                    && one_placement(fa, fb, na)
                {
                    uf.union(fa, fb);
                }
            }
            continue;
        }
        let mut distinct: Vec<(usize, Vec3)> = Vec::new();
        let mut mapped_here = 0usize;
        for &fb in sharing {
            // Never union a face that has holes.
            if has_holes[fb] {
                continue;
            }
            let Some(nb) = normals[fb] else { continue };
            let same = |&&(fa, na): &&(usize, Vec3)| {
                face_materials[fa] == face_materials[fb]
                    && na == nb
                    && (!mapped(fa) && !mapped(fb)
                        || faces[fa] == faces[fb] && face_corner_uvs[fa] == face_corner_uvs[fb])
            };
            if let Some(&(fa, _)) = distinct.iter().find(same) {
                uf.union(fa, fb);
                continue;
            }
            if mapped(fb) {
                mapped_here += 1;
                if mapped_here > MAPPED_ON_EDGE {
                    continue;
                }
            }
            for &(fa, na) in &distinct {
                if face_materials[fa] == face_materials[fb]
                    && na.dot(nb) >= COPLANAR_DOT
                    && one_placement(fa, fb, na)
                {
                    uf.union(fa, fb);
                }
            }
            distinct.push((fb, nb));
        }
    }

    // Bucket faces by cluster root.
    let mut clusters: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for fi in 0..nf {
        clusters.entry(uf.find(fi)).or_default().push(fi);
    }

    let mut out_faces: Vec<Vec<usize>> = Vec::with_capacity(nf);
    let mut out_mats: Vec<u32> = Vec::new();
    let mut out_uvs: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut out_holes: FaceHoles = Vec::new();

    // Deterministic order: process clusters by their smallest face index.
    let mut roots: Vec<usize> = clusters.keys().copied().collect();
    roots.sort_by_key(|r| clusters[r].iter().copied().min().unwrap());

    for root in roots {
        let group = &clusters[&root];
        let keep_original = |out_faces: &mut Vec<Vec<usize>>,
                             out_mats: &mut Vec<u32>,
                             out_uvs: &mut Vec<Vec<[f64; 2]>>,
                             out_holes: &mut FaceHoles| {
            for &fi in group {
                out_faces.push(faces[fi].clone());
                out_mats.push(face_materials[fi]);
                out_uvs.push(face_corner_uvs[fi].clone());
                out_holes.push(face_holes.get(fi).cloned().unwrap_or_default());
            }
        };

        if group.len() == 1 {
            keep_original(&mut out_faces, &mut out_mats, &mut out_uvs, &mut out_holes);
            continue;
        }

        // Boundary = directed edges of the group whose reverse is NOT in the
        // group. Record the (source vertex → (dest, uv-at-source)) successor.
        let mut dir: std::collections::BTreeSet<(usize, usize)> = std::collections::BTreeSet::new();
        for &fi in group {
            let face = &faces[fi];
            let n = face.len();
            for k in 0..n {
                dir.insert((face[k], face[(k + 1) % n]));
            }
        }
        // succ: vertex a → (b, uv_at_a). Reject (fallback) if a vertex has >1
        // outgoing boundary edge (pinch / non-simple boundary). A BTreeMap, not
        // a HashMap: the loop walk below seeds at `succ.keys().next()`, so the
        // merged polygon's start vertex (hence its winding rotation) must be the
        // deterministic smallest id, not a hash-seed-dependent one.
        let mut succ: BTreeMap<usize, (usize, Option<[f64; 2]>)> = BTreeMap::new();
        let mut boundary_count = 0usize;
        let mut simple = true;
        for &fi in group {
            let face = &faces[fi];
            let uvs = &face_corner_uvs[fi];
            let has_uv = uvs.len() == face.len();
            let n = face.len();
            for k in 0..n {
                let a = face[k];
                let b = face[(k + 1) % n];
                if dir.contains(&(b, a)) {
                    continue; // internal edge
                }
                boundary_count += 1;
                let uv = if has_uv { Some(uvs[k]) } else { None };
                if succ.insert(a, (b, uv)).is_some() {
                    simple = false;
                }
            }
        }

        if !simple || boundary_count == 0 {
            keep_original(&mut out_faces, &mut out_mats, &mut out_uvs, &mut out_holes);
            continue;
        }

        // Walk the successor chain into one loop; must cover every boundary edge.
        let start = *succ.keys().next().unwrap();
        let mut loop_verts: Vec<usize> = Vec::with_capacity(boundary_count);
        let mut loop_uvs: Vec<[f64; 2]> = Vec::with_capacity(boundary_count);
        let mut any_uv_missing = false;
        let mut cur = start;
        for _ in 0..boundary_count {
            let (next, uv) = match succ.get(&cur) {
                Some(&x) => x,
                None => break,
            };
            loop_verts.push(cur);
            match uv {
                Some(u) => loop_uvs.push(u),
                None => any_uv_missing = true,
            }
            cur = next;
            if cur == start {
                break;
            }
        }

        let single_loop = cur == start && loop_verts.len() == boundary_count;
        // A clean polygon needs ≥3 distinct vertices and no repeats.
        let distinct: std::collections::BTreeSet<usize> = loop_verts.iter().copied().collect();
        if !single_loop || loop_verts.len() < 3 || distinct.len() != loop_verts.len() {
            keep_original(&mut out_faces, &mut out_mats, &mut out_uvs, &mut out_holes);
            continue;
        }

        // Planarity gate: a single triangle is always exactly planar, but a
        // merged polygon off an angled face may not be. The vertices the merge
        // would swallow are held to the same plane: a shallow fan or dome with
        // a flat rim would otherwise come in flattened. `plane_tol` must match
        // what the kernel will accept for this source: 1 nm (`PLANE_DIST`) for
        // exact f64 (COLLADA text), but ~1 mm (`IMPORT_PLANE_DIST`) for f32
        // (glTF) where coincident-plane vertices land microns off — otherwise
        // every flat surface falls back to triangles, exploding face count and
        // memory. Falling back to triangles is always safe (never trades an
        // importable mesh for a skipped one).
        let covered = group.iter().flat_map(|&fi| faces[fi].iter().copied());
        if !loop_is_planar(&loop_verts, covered, positions, plane_tol) {
            keep_original(&mut out_faces, &mut out_mats, &mut out_uvs, &mut out_holes);
            continue;
        }

        // Each two neighbors share a placement; the whole must as well.
        let mapped = !loop_uvs.is_empty();
        let corners = || -> Vec<Point3> { loop_verts.iter().map(|&v| positions[v]).collect() };
        if mapped && (any_uv_missing || uv::fit_uv_frame(&corners(), &loop_uvs).is_none()) {
            keep_original(&mut out_faces, &mut out_mats, &mut out_uvs, &mut out_holes);
            continue;
        }

        // Accept the merged polygon (no holes — merged triangles never have holes).
        out_faces.push(loop_verts);
        out_mats.push(face_materials[group[0]]);
        out_uvs.push(loop_uvs);
        out_holes.push(Vec::new()); // merged clusters have no holes
    }

    (out_faces, out_mats, out_uvs, out_holes)
}

// ── Full heal pipeline ────────────────────────────────────────────────────────

/// Apply the full heal pipeline to one mesh's raw positions and faces.
///
/// `bake_tf` is the combined transform to apply to positions: for world meshes
/// it is `acc.then(&world_tf)` (COLLADA placement + unit/up-axis); for def
/// geometry it is `Transform::IDENTITY` (positions stay in COLLADA units so
/// the instance pose can apply the correction once at placement time).
///
/// Returns `(healed_positions, healed_faces, healed_face_materials,
/// healed_face_corner_uvs, healed_face_holes)`.  `healed_face_corner_uvs` and
/// `healed_face_holes` are parallel to `healed_faces`.
///
/// NOTE: this wrapper discards what the heal did ([`HealNotes`]). No
/// production code calls it.
pub fn heal_mesh(
    raw_positions: &[Point3],
    raw_faces: &[Vec<usize>],
    raw_face_materials: &[u32],
    raw_face_corner_uvs: &[Vec<[f64; 2]>],
    raw_face_holes: &[Vec<Vec<usize>>],
    bake_tf: &Transform,
) -> (
    Vec<Point3>,
    Vec<Vec<usize>>,
    Vec<u32>,
    FaceCornerUvs,
    FaceHoles,
) {
    let (positions, faces, mats, uvs, holes, _dropped_degenerate) = heal_mesh_with_tol(
        raw_positions,
        raw_faces,
        raw_face_materials,
        raw_face_corner_uvs,
        raw_face_holes,
        bake_tf,
        tol::POINT_MERGE,
        tol::PLANE_DIST,
    );
    (positions, faces, mats, uvs, holes)
}

/// [`heal_mesh`], also returning the faces it removed as one outline drawn
/// twice ([`holes::join_rings_drawn_twice`]), named by their
/// `raw_face_materials` label, for the caller to report (DEVELOPMENT.md
/// rule 4). The same heal as `heal_mesh`.
///
/// The last value is the number of faces removed as kernel-degenerate (too
/// small to build), for the caller to report. [`heal_mesh_noted`] says more.
#[allow(clippy::type_complexity)]
pub fn heal_mesh_reported(
    raw_positions: &[Point3],
    raw_faces: &[Vec<usize>],
    raw_face_materials: &[u32],
    raw_face_corner_uvs: &[Vec<[f64; 2]>],
    raw_face_holes: &[Vec<Vec<usize>>],
    bake_tf: &Transform,
) -> (
    Vec<Point3>,
    Vec<Vec<usize>>,
    Vec<u32>,
    FaceCornerUvs,
    FaceHoles,
    holes::RingsDrawnTwice,
    usize,
) {
    let healed = heal_mesh_noted(
        raw_positions,
        raw_faces,
        raw_face_materials,
        raw_face_corner_uvs,
        raw_face_holes,
        bake_tf,
        &HealOptions {
            merge_plane_tol: Some(tol::PLANE_DIST),
            ..Default::default()
        },
    );
    let (positions, faces, mats, uvs, holes) = healed.mesh;
    let notes = healed.notes;
    (
        positions,
        faces,
        mats,
        uvs,
        holes,
        notes.rings_drawn_twice,
        notes.dropped_degenerate,
    )
}

/// Like [`heal_mesh`] but with explicit tolerances for f32-quantised sources
/// (glTF `POSITION` is float32, so coincident vertices land microns apart at
/// metre scale):
/// - `weld_tol`: vertices within this distance merge. The native 1 nm
///   `POINT_MERGE` is far too tight for f32 and leaves every shared edge split
///   (a "leaky" shell).
/// - `merge_plane_tol`: a merged coplanar polygon must be planar to this. The
///   native 1 nm `PLANE_DIST` rejects every f32 flat surface, so coplanar
///   triangles never coalesce — exploding face count and memory. Pass what
///   the source's own precision allows ([`flatness_tol`]).
///
/// The final `usize` is the number of faces step 7a removed as
/// kernel-degenerate ([`drop_kernel_degenerate_faces`]) — callers surface it
/// in their import warnings so a geometry-altering drop is never silent.
#[allow(clippy::too_many_arguments)]
pub fn heal_mesh_with_tol(
    raw_positions: &[Point3],
    raw_faces: &[Vec<usize>],
    raw_face_materials: &[u32],
    raw_face_corner_uvs: &[Vec<[f64; 2]>],
    raw_face_holes: &[Vec<Vec<usize>>],
    bake_tf: &Transform,
    weld_tol: f64,
    merge_plane_tol: f64,
) -> HealedMeshWithStats {
    let healed = heal_mesh_noted(
        raw_positions,
        raw_faces,
        raw_face_materials,
        raw_face_corner_uvs,
        raw_face_holes,
        bake_tf,
        &HealOptions {
            weld_tol,
            merge_plane_tol: Some(merge_plane_tol),
            ..Default::default()
        },
    );
    let (positions, faces, mats, uvs, holes) = healed.mesh;
    (
        positions,
        faces,
        mats,
        uvs,
        holes,
        healed.notes.dropped_degenerate,
    )
}

/// [`heal_mesh`] for a source whose faces are already the polygons the
/// user drew — a native `.skp`: every pass but step 7's coplanar merge.
/// Two coplanar faces sharing an edge there are two faces on purpose (a
/// line drawn across a face, a soft diagonal), and merging them would
/// lose that edge, and change the document each time the file is read
/// back after Hew wrote it.
pub fn heal_mesh_keeping_faces(
    raw_positions: &[Point3],
    raw_faces: &[Vec<usize>],
    raw_face_materials: &[u32],
    raw_face_corner_uvs: &[Vec<[f64; 2]>],
    raw_face_holes: &[Vec<Vec<usize>>],
    bake_tf: &Transform,
) -> (
    Vec<Point3>,
    Vec<Vec<usize>>,
    Vec<u32>,
    FaceCornerUvs,
    FaceHoles,
) {
    let (positions, faces, mats, uvs, holes, _) = heal_mesh_keeping_faces_reported(
        raw_positions,
        raw_faces,
        raw_face_materials,
        raw_face_corner_uvs,
        raw_face_holes,
        bake_tf,
    );
    (positions, faces, mats, uvs, holes)
}

/// [`heal_mesh_keeping_faces`], also returning the faces it removed as one
/// outline drawn twice ([`holes::join_rings_drawn_twice`]), named by their
/// `raw_face_materials` label, for the caller to report (DEVELOPMENT.md
/// rule 4).
#[allow(clippy::type_complexity)]
pub fn heal_mesh_keeping_faces_reported(
    raw_positions: &[Point3],
    raw_faces: &[Vec<usize>],
    raw_face_materials: &[u32],
    raw_face_corner_uvs: &[Vec<[f64; 2]>],
    raw_face_holes: &[Vec<Vec<usize>>],
    bake_tf: &Transform,
) -> (
    Vec<Point3>,
    Vec<Vec<usize>>,
    Vec<u32>,
    FaceCornerUvs,
    FaceHoles,
    holes::RingsDrawnTwice,
) {
    let (healed, rings, _) = heal_mesh_keeping_faces_mapped(
        raw_positions,
        raw_faces,
        raw_face_materials,
        raw_face_corner_uvs,
        raw_face_holes,
        bake_tf,
    );
    let (positions, faces, mats, uvs, holes) = healed;
    (positions, faces, mats, uvs, holes, rings)
}

/// [`heal_mesh_keeping_faces_reported`], also returning where each raw
/// vertex went ([`VertexMap`]), so a caller can follow a source edge by its
/// two vertices through the heal.
#[allow(clippy::type_complexity)]
pub fn heal_mesh_keeping_faces_mapped(
    raw_positions: &[Point3],
    raw_faces: &[Vec<usize>],
    raw_face_materials: &[u32],
    raw_face_corner_uvs: &[Vec<[f64; 2]>],
    raw_face_holes: &[Vec<Vec<usize>>],
    bake_tf: &Transform,
) -> (HealedMesh, holes::RingsDrawnTwice, VertexMap) {
    let healed = heal_mesh_noted(
        raw_positions,
        raw_faces,
        raw_face_materials,
        raw_face_corner_uvs,
        raw_face_holes,
        bake_tf,
        &HealOptions::default(),
    );
    (
        healed.mesh,
        healed.notes.rings_drawn_twice,
        healed.vertex_map,
    )
}

/// [`heal_mesh_keeping_faces`] for a mesh Hew itself wrote: welded, with
/// degenerate faces dropped, but not repaired — no two-sided dedup,
/// T-junction splicing or re-orientation of any shell, closed or open — so
/// it reads back as the faces Hew wrote, each turned the way it was. A
/// closed inward shell stays inward: Hew writes a hollow solid's cavity
/// that way, in a run of its own.
pub fn heal_mesh_as_written(
    raw_positions: &[Point3],
    raw_faces: &[Vec<usize>],
    raw_face_materials: &[u32],
    raw_face_corner_uvs: &[Vec<[f64; 2]>],
    raw_face_holes: &[Vec<Vec<usize>>],
    bake_tf: &Transform,
) -> (
    Vec<Point3>,
    Vec<Vec<usize>>,
    Vec<u32>,
    FaceCornerUvs,
    FaceHoles,
) {
    heal_mesh_as_written_mapped(
        raw_positions,
        raw_faces,
        raw_face_materials,
        raw_face_corner_uvs,
        raw_face_holes,
        bake_tf,
    )
    .0
}

/// [`heal_mesh_as_written`], also returning where each raw vertex went
/// ([`VertexMap`]).
pub fn heal_mesh_as_written_mapped(
    raw_positions: &[Point3],
    raw_faces: &[Vec<usize>],
    raw_face_materials: &[u32],
    raw_face_corner_uvs: &[Vec<[f64; 2]>],
    raw_face_holes: &[Vec<Vec<usize>>],
    bake_tf: &Transform,
) -> (HealedMesh, VertexMap) {
    let healed = heal_mesh_noted(
        raw_positions,
        raw_faces,
        raw_face_materials,
        raw_face_corner_uvs,
        raw_face_holes,
        bake_tf,
        &HealOptions {
            repair: false,
            ..Default::default()
        },
    );
    (healed.mesh, healed.vertex_map)
}

/// How [`heal_mesh_noted`] treats a mesh. The default is [`heal_mesh_keeping_faces`]'s.
pub struct HealOptions<'a> {
    /// Vertices within this distance merge.
    pub weld_tol: f64,
    /// How far off its plane a merged face's corner may lie, or `None` to
    /// merge no faces.
    pub merge_plane_tol: Option<f64>,
    /// Off for a mesh Hew itself wrote ([`heal_mesh_as_written`]).
    pub repair: bool,
    /// Which of the caller's face materials are paint, for choosing between
    /// the two copies of a double-sided face. `None`: all but
    /// [`NO_MATERIAL`].
    pub painted: Option<&'a dyn Fn(u32) -> bool>,
}

impl Default for HealOptions<'_> {
    fn default() -> Self {
        HealOptions {
            weld_tol: tol::POINT_MERGE,
            merge_plane_tol: None,
            repair: true,
            painted: None,
        }
    }
}

/// What a heal did that the import notice has to say (DEVELOPMENT.md rule 4).
#[derive(Debug, Clone, Default)]
pub struct HealNotes {
    /// Faces removed as too small to build.
    pub dropped_degenerate: usize,
    /// Faces removed as one outline drawn twice, named by their material.
    pub rings_drawn_twice: holes::RingsDrawnTwice,
    /// Faces with points along an edge that were not joined to them, the
    /// mesh having too many such points ([`split_t_junctions`]).
    pub faces_not_joined: usize,
}

/// A healed mesh, what the heal did, and where each raw vertex went.
pub struct Healed {
    /// (positions, faces, face_materials, face_corner_uvs, face_holes)
    pub mesh: HealedMesh,
    pub notes: HealNotes,
    pub vertex_map: VertexMap,
}

/// How far off a plane the corners of a flat face can lie when the source
/// gives coordinates to a relative precision of `precision` and none is
/// larger than `magnitude`: the `merge_plane_tol` for that source. Never
/// more than the kernel's import planarity (`IMPORT_PLANE_DIST`, 1 mm).
///
/// For single-precision sources pass [`F32_PRECISION`].
pub fn flatness_tol(magnitude: f64, precision: f64) -> f64 {
    (magnitude * precision).clamp(tol::PLANE_DIST, tol::IMPORT_PLANE_DIST)
}

/// Relative precision of coordinates worked out and stored as `f32`: some
/// hundred float steps, for a writer that has carried them through a few
/// single-precision transforms.
pub const F32_PRECISION: f64 = 1e-5;

/// The heal pipeline, with every choice and every note it makes.
pub fn heal_mesh_noted(
    raw_positions: &[Point3],
    raw_faces: &[Vec<usize>],
    raw_face_materials: &[u32],
    raw_face_corner_uvs: &[Vec<[f64; 2]>],
    raw_face_holes: &[Vec<Vec<usize>>],
    bake_tf: &Transform,
    options: &HealOptions,
) -> Healed {
    let weld_tol = options.weld_tol;
    let mut notes = HealNotes::default();
    // 0. Validate face/hole vertex indices against the position array:
    //    untrusted import data (crafted glTF index buffers, corrupt sources)
    //    must be dropped here, never panic a later unchecked index.
    // Each step frees the mesh it was given.
    let mut mesh = drop_out_of_range_faces(
        raw_faces,
        raw_face_materials,
        raw_face_corner_uvs,
        raw_face_holes,
        raw_positions.len(),
    );

    // 1. Apply bake transform (unit + up-axis for world meshes; identity for defs).
    let transformed: Vec<Point3> = raw_positions
        .iter()
        .map(|&p| bake_tf.apply_point(p))
        .collect();

    // 2. Weld.
    let (unique_positions, old_to_new) = weld_with_tol(&transformed, weld_tol);
    drop(transformed);
    mesh = remap_faces(&mesh.0, &mesh.1, &mesh.2, &mesh.3, &old_to_new);

    // 3. Drop zero-area faces (collinear T-junction slivers from SketchUp).
    //    The sliver gate is on effective height at `weld_tol` — the source's
    //    own precision — never on raw size.
    //    This is boundary normalization at the import seam: these are foreign
    //    input artefacts, not kernel invariant violations (DEVELOPMENT.md rule 4).
    mesh = drop_zero_area_faces(
        &mesh.0,
        &mesh.1,
        &mesh.2,
        &mesh.3,
        &unique_positions,
        weld_tol,
    );

    // Steps 4–6 repair a foreign mesh; one Hew wrote (`repair` off) is
    // already what Hew built and keeps every face turned the way the file
    // holds it. Step 6 is skipped too: a run Hew wrote holds one Object, so
    // a closed inward shell alone in its run is a hollow solid's cavity
    // whose enclosing shell sits in another run, out of the enclosure
    // test's sight.
    if options.repair {
        // 4. Two-sided dedup.
        let is_paint = |material: u32| material != NO_MATERIAL;
        mesh = dedup_two_sided_by(
            &mesh.0,
            &mesh.1,
            &mesh.2,
            &mesh.3,
            options.painted.unwrap_or(&is_paint),
        );

        // 4b. A face whose outer ring and only hole are one outline drawn
        //    twice covers nothing: it is removed and its two rings are
        //    spliced into the faces around them, no vertex moved (see
        //    `holes::join_rings_drawn_twice`). Reported by the caller.
        let (faces, mats, uvs, holes, rings_report) =
            holes::join_rings_drawn_twice(&unique_positions, mesh.0, mesh.1, mesh.2, mesh.3);
        mesh = (faces, mats, uvs, holes);
        notes.rings_drawn_twice = rings_report;

        // 5. T-junction healing: splice mid-edge vertices into the faces whose edges
        //    they sit on, so half-edges pair up manifold (SketchUp triangulation
        //    leaves coplanar T-junctions that otherwise read as an open shell).
        //    The on-segment gate scales with `weld_tol`: an f32-quantised source's
        //    T-vertices sit off the exact edge line by weld-scale noise, which the
        //    native 1 nm gate would reject wholesale.
        //    Hole loops are threaded through unchanged (conservative).
        (mesh, notes.faces_not_joined) = split_t_junctions_impl(
            &mesh.0,
            &mesh.1,
            &mesh.2,
            &mesh.3,
            &unique_positions,
            weld_tol,
            true,
        );

        // 5b. Consistent orientation: flood-fill so adjacent faces agree across every
        //    manifold edge. SketchUp occasionally reverses a subset of a shell's
        //    faces (invisible in its double-sided view), which otherwise reads as
        //    "directed edge traversed by more than one face" and gets the whole mesh
        //    skipped. Non-manifold meshes are left inconsistent (still skipped).
        //    Hole loops are first wound against their outer loops, so a face and
        //    the wall through its hole agree on the shared edge's direction.
        mesh.3 = normalize_hole_winding(&mesh.0, &mesh.3, &unique_positions);
        mesh = orient_consistent(&mesh.0, &mesh.1, &mesh.2, &mesh.3);

        // 6. Orientation: flip a closed, inside-out shell to outward normals (some
        //    SketchUp source faces are reversed — invisible there, transparent +
        //    non-pushable here). Hole loops are reversed together with the outer.
        mesh = orient_outward(&mesh.0, &mesh.1, &mesh.2, &mesh.3, &unique_positions);
    }

    // 7. Coplanar merge: COLLADA always triangulates, so a flat SketchUp face
    //    arrives as a fan of triangles. Merge coplanar, edge-connected,
    //    same-material triangles back into one polygon face so push/pull and
    //    selection treat them as the single face the user drew. Non-regressive:
    //    a group that wouldn't form a clean simple-loop polygon is left as-is.
    //    Faces with holes are never merged — they stay as singletons.
    if let Some(tol) = options.merge_plane_tol {
        mesh = merge_coplanar(&mesh.0, &mesh.1, &mesh.2, &mesh.3, &unique_positions, tol);
    }

    // 7a. Drop any face the KERNEL would reject as degenerate. `drop_zero_area_faces`
    //    (step 3) gates on effective HEIGHT relative to `weld_tol` — the source's
    //    coincidence precision — but `Object::from_polygons`'s degeneracy gate is
    //    `Plane::from_polygon`, which fails when the Newell normal magnitude (= 2×
    //    area) falls below the ABSOLUTE floor `tol::NORMALIZE_MIN_LENGTH` and the
    //    face is also under `tol::MIN_FACE_WIDTH` wide. A small sliver can clear
    //    the height gate yet trip that, and because `Document::ingest` builds
    //    each object all-or-nothing, ONE such face out of ~110k skips the ENTIRE
    //    model (as a 3DBenchy-class real-world STL routinely does). Filter here
    //    with `Plane::from_polygon_import`, the import boundary's own floor (the
    //    area floor alone, about 5e-13 m²): it rejects every face the kernel's
    //    predicate rejects and more, so the healer's output is buildable by
    //    construction (a face too large for its Newell length to be finite
    //    excepted: it passes, and the kernel refuses the mesh typed, a
    //    reported skip), and a file heals to the same face set it always has. This is
    //    import-boundary normalization (foreign-input artefact), not silent kernel
    //    repair; a dropped face may open the shell, and the object then arrives
    //    honestly LEAKY rather than skipped. The count is returned so callers put
    //    the drop in their import warnings — never silent.
    //    Placement is invariant for this face class: `merge_coplanar` can neither
    //    absorb nor produce one (its adjacency test requires `face_normal` — the
    //    same Newell criterion — to succeed on both sides), so filtering before or
    //    after step 7 yields the same result; after keeps the pipeline's
    //    drop-passes-last shape.
    let before = mesh.0.len();
    mesh = drop_kernel_degenerate_faces(&mesh.0, &mesh.1, &mesh.2, &mesh.3, &unique_positions);
    notes.dropped_degenerate = before - mesh.0.len();

    // 7b. Normalize hole winding so every inner loop winds OPPOSITE its outer
    //    loop (Hew's native convention; see `Object::from_faces_with_holes`).
    //    COLLADA does not guarantee `<h>` winding, and the ear-clipping
    //    tessellator's hole bridging fills/garbles a hole wound with the outer.
    mesh.3 = normalize_hole_winding(&mesh.0, &mesh.3, &unique_positions);

    // 8. Compact: drop positions referenced by no surviving face (the shared
    //    <vertices> source includes edge-only / hole-only vertices that
    //    `from_polygons` would reject). Runs last so the final face set defines
    //    what's referenced. Hole vertices are counted as referenced.
    let (faces, mats, uvs, holes) = mesh;
    let (positions, faces, holes, compacted) =
        compact_unused_mapped(&unique_positions, &faces, &holes);
    // No pass between the weld and the compaction adds or moves a vertex.
    let vertex_map = old_to_new.iter().map(|&w| compacted[w]).collect();

    Healed {
        mesh: (positions, faces, mats, uvs, holes),
        notes,
        vertex_map,
    }
}

/// Drop degenerate sliver faces: those whose effective height (relative to
/// their longest edge) is at or below `weld_tol`.
///
/// Triangles from SketchUp can include collinear slivers (three points on a
/// line, zero cross-product). The general polygon case is handled by testing
/// the fan-triangulation area sum. Only triangles degenerate in this way in
/// practice (SketchUp always emits triangles); the fan check is correct for
/// all convex polygons.
///
/// The gate is on sliver HEIGHT, not raw area — a raw-area floor is
/// dimensionally wrong (the fan sum is m⁴, a tolerance floor m²) and turns
/// into a shape-blind size cull at f32-scale tolerances, dropping well-formed
/// small triangles. A face is a sliver when its total fan area `A` satisfies
/// `2A ≤ longest_edge · weld_tol`, i.e. its effective height
/// `2A / longest_edge` is within the source's own coincidence precision
/// (`weld_tol`, the native `tol::POINT_MERGE` for f64 sources): every point
/// of the face is within weld-noise of its longest edge's line, degenerate at
/// that source's precision regardless of how long the face is.
///
/// This is **boundary normalization** at the import seam: zero-area sliver
/// triangles from SketchUp T-junction collinear vertices are foreign input
/// artefacts, not kernel invariant violations. Dropping them here is safe and
/// explicitly documented (DEVELOPMENT.md rule 4 applies to kernel operations;
/// this is pre-kernel filtering).
///
/// This runs AFTER welding so positions are already in their final (potentially
/// meter-scale) coordinates. Holes are carried parallel to faces; they are
/// dropped together with their (degenerate) face.
fn drop_zero_area_faces(
    faces: &[Vec<usize>],
    face_materials: &[u32],
    face_corner_uvs: &[Vec<[f64; 2]>],
    face_holes: &[Vec<Vec<usize>>],
    positions: &[Point3],
    weld_tol: f64,
) -> FilteredFaces {
    let mut out_faces = Vec::new();
    let mut out_mats = Vec::new();
    let mut out_uvs: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut out_holes: FaceHoles = Vec::new();

    let empty_holes: Vec<Vec<usize>> = Vec::new();
    for (((face, &mat), corner_uvs), holes) in faces
        .iter()
        .zip(face_materials.iter())
        .zip(face_corner_uvs.iter())
        .zip(
            face_holes
                .iter()
                .map(Some)
                .chain(std::iter::repeat(None))
                .map(|h| h.unwrap_or(&empty_holes)),
        )
    {
        if face.len() < 3 {
            continue; // already filtered by remap_faces, but be safe
        }
        // Fan-triangulate from face[0] and accumulate cross-product
        // magnitudes: Σ|cross| = Σ 2·triangle_area = 2·A (total fan area).
        let p0 = positions[face[0]];
        let mut area2 = 0.0_f64; // 2 × total fan area
        for i in 1..(face.len() - 1) {
            let p1 = positions[face[i]];
            let p2 = positions[face[i + 1]];
            let v1 = p1 - p0;
            let v2 = p2 - p0;
            area2 += v1.cross(v2).length();
        }
        // Longest outer-loop edge (squared — compared squared to avoid the
        // sqrt): the base the effective height is measured against.
        let m = face.len();
        let mut longest_edge_sq = 0.0_f64;
        for k in 0..m {
            let e = positions[face[(k + 1) % m]] - positions[face[k]];
            longest_edge_sq = longest_edge_sq.max(e.length_squared());
        }
        // Keep iff effective height 2A/longest_edge exceeds weld_tol,
        // i.e. (2A)² > longest_edge² · weld_tol². A face so large that both
        // sides overflow (a scale-relative weld tolerance on a mesh some
        // 1e80 m across) cannot be measured here and is no sliver: it is
        // kept, so the kernel refuses the mesh typed (its plane fit
        // overflows too) rather than the mesh vanishing without a word.
        let (height_sq, gate_sq) = (area2 * area2, longest_edge_sq * weld_tol * weld_tol);
        if height_sq > gate_sq || (height_sq == f64::INFINITY && gate_sq == f64::INFINITY) {
            out_faces.push(face.clone());
            out_mats.push(mat);
            out_uvs.push(corner_uvs.clone());
            out_holes.push(holes.clone());
        }
        // Faces at or below the height gate are collinear slivers;
        // drop silently (import boundary normalization, not silent repair).
    }

    (out_faces, out_mats, out_uvs, out_holes)
}

/// Drop any face whose outer loop is under the import boundary's area floor:
/// `Plane::from_polygon_import` cannot fit a plane through it (Newell normal
/// magnitude below the ABSOLUTE floor `tol::NORMALIZE_MIN_LENGTH`, about
/// 5e-13 m² of area). The kernel's own predicate, `Plane::from_polygon`,
/// also keeps faces under that floor that are at least `tol::MIN_FACE_WIDTH`
/// wide; the import boundary keeps a floor of its own so a file heals to the
/// same face set it always has, and every face kept here builds, because the
/// kernel's rule accepts everything this one does, except a face so large its
/// Newell vector overflows its length: this keeps it, on a zero normal, and
/// the kernel refuses its mesh typed, so the import reports the mesh skipped
/// with a reason instead of dropping its faces. A near-degenerate
/// sliver that clears `drop_zero_area_faces`'s scale-relative height gate but
/// trips the absolute one is removed HERE, at the import boundary,
/// instead of skipping the whole object at ingest (which is all-or-nothing per
/// object — one bad face out of a real STL's ~110k would drop the entire
/// model).
///
/// Only the OUTER loop is tested (that is what the kernel's plane fit uses in
/// `from_polygons_impl`); hole loops ride with their face. A dropped face may
/// open the shell — the object then arrives honestly leaky, never patched or
/// silently repaired (DEVELOPMENT.md rule 4 governs kernel operations; this is
/// pre-kernel boundary filtering, the same category as `drop_zero_area_faces`).
///
/// CAVEAT — this predicate matches the kernel's `DegenerateFace` only in
/// combination with the upstream pipeline: the kernel ALSO raises
/// `DegenerateFace` for a repeated vertex index within a loop
/// (`build_validated_loop`), which a plane fit cannot detect (a self-revisiting
/// loop can have a nonzero Newell normal). That trigger cannot fire here today
/// because every path into step 7a guarantees repeat-free loops —
/// `remap_faces` drops post-weld repeats, `merge_coplanar` re-checks
/// distinctness, and `split_t_junctions` never splices a face's own vertex
/// back into its loop. Any new step inserted between the weld and 7a (or a
/// caller bypassing `remap_faces`) must preserve that invariant, or a repeat
/// face will pass this filter and reopen the whole-object ingest skip.
fn drop_kernel_degenerate_faces(
    faces: &[Vec<usize>],
    face_materials: &[u32],
    face_corner_uvs: &[Vec<[f64; 2]>],
    face_holes: &[Vec<Vec<usize>>],
    positions: &[Point3],
) -> FilteredFaces {
    let mut out_faces = Vec::with_capacity(faces.len());
    let mut out_mats = Vec::with_capacity(faces.len());
    let mut out_uvs: Vec<Vec<[f64; 2]>> = Vec::with_capacity(faces.len());
    let mut out_holes: FaceHoles = Vec::with_capacity(faces.len());

    let empty_holes: Vec<Vec<usize>> = Vec::new();
    for (((face, &mat), corner_uvs), holes) in faces
        .iter()
        .zip(face_materials.iter())
        .zip(face_corner_uvs.iter())
        .zip(
            face_holes
                .iter()
                .map(Some)
                .chain(std::iter::repeat(None))
                .map(|h| h.unwrap_or(&empty_holes)),
        )
    {
        let pts: Vec<Point3> = face.iter().map(|&i| positions[i]).collect();
        // Keep iff the outer loop clears the import boundary's area floor, a
        // stricter test than the kernel's `from_polygons` DegenerateFace one.
        if Plane::from_polygon_import(&pts).is_ok() {
            out_faces.push(face.clone());
            out_mats.push(mat);
            out_uvs.push(corner_uvs.clone());
            out_holes.push(holes.clone());
        }
    }

    (out_faces, out_mats, out_uvs, out_holes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// glTF positions are f32, so vertices coincident in the source land
    /// microns apart at metre scale. The native 1 nm weld must NOT merge such a
    /// gap (it can't, by design), but `weld_with_tol` at a scale-appropriate
    /// tolerance must — otherwise the shell reads as "leaky". Guards.
    #[test]
    fn weld_with_tol_merges_f32_scale_gap() {
        // ~3 µm apart at 30 m — representative of an f32 round-trip gap.
        let a = Point3::new(30.0, 0.0, 0.0);
        let b = Point3::new(30.0 + 3e-6, 0.0, 0.0);

        let (tight, _) = weld(&[a, b]);
        assert_eq!(tight.len(), 2, "1 nm weld must not merge a 3 µm gap");

        let (coarse, map) = weld_with_tol(&[a, b], 1e-5);
        assert_eq!(coarse.len(), 1, "10 µm weld merges the f32-scale gap");
        assert_eq!(map[0], map[1]);
    }

    /// A NaN position must not hide an earlier representative from later
    /// points. `bucket` maps NaN to cell 0, the NaN point never welds (its
    /// distance is NaN), and `CellIndex::insert` then overwrites the cell's
    /// representative, so a later copy of the first point no longer finds it.
    #[test]
    fn weld_nan_does_not_overwrite_cell_representative() {
        let p = Point3::new(1e-10, 1e-10, 1e-10); // cell (0, 0, 0) at 1 nm
        let nan = Point3::new(f64::NAN, f64::NAN, f64::NAN);
        let (unique, map) = weld(&[p, nan, p]);
        assert_eq!(
            map[0], map[2],
            "two copies of one point must weld despite a NaN between them: {unique:?}"
        );
    }

    /// The same overwrite without any NaN: two points in one cell farther
    /// apart than the tolerance (a cell's diagonal is √3 × tol) leave only
    /// the second as the cell's representative, so a third point within
    /// tolerance of the first, in the neighboring cell, misses it.
    #[test]
    fn weld_finds_first_point_after_same_cell_overwrite() {
        let t = 1.0e-3;
        let p1 = Point3::new(0.05 * t, 0.05 * t, 0.05 * t);
        let p2 = Point3::new(0.95 * t, 0.95 * t, 0.95 * t); // same cell, 1.56 t away
        let p3 = Point3::new(-0.05 * t, 0.05 * t, 0.05 * t); // 0.1 t from p1
        let (unique, map) = weld_with_tol(&[p1, p2, p3], t);
        assert_ne!(
            map[0], map[1],
            "p1 and p2 are farther apart than the tolerance"
        );
        assert_eq!(
            map[2], map[0],
            "p3 is within tolerance of p1 and must weld to it: {unique:?}"
        );
    }

    /// Weld is idempotent: running it twice gives the same result.
    #[test]
    fn weld_idempotent() {
        let pts = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            // Near-duplicate of index 0.
            Point3::new(tol::POINT_MERGE * 0.4, 0.0, 0.0),
        ];
        let (u1, map1) = weld(&pts);
        // Remap the unique set through itself.
        let (u2, _) = weld(&u1);
        assert_eq!(
            u1.len(),
            u2.len(),
            "weld of already-welded set must be unchanged"
        );
        // The near-duplicate should have merged.
        assert!(u1.len() < pts.len(), "near-duplicate merged");
        assert_eq!(
            map1[0], map1[3],
            "near-duplicate maps to same representative"
        );
    }

    /// Two-sided dedup is idempotent.
    #[test]
    fn dedup_two_sided_idempotent() {
        let faces = vec![
            vec![0usize, 1, 2, 3],
            vec![3usize, 2, 1, 0], // opposite winding duplicate
        ];
        let mats = vec![0u32, 0u32];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(), Vec::new()];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(), Vec::new()];
        let (f1, m1, u1, h1) = dedup_two_sided(&faces, &mats, &uvs, &holes);
        let (f2, m2, _, _) = dedup_two_sided(&f1, &m1, &u1, &h1);
        assert_eq!(f1, f2);
        assert_eq!(m1, m2);
        assert_eq!(f1.len(), 1, "back face removed");
    }

    /// Coordinates whose quotient by the tolerance is past the integer range
    /// weld only when equal, and distinct ones do not share one cell (which
    /// would make welding them quadratic).
    #[test]
    fn weld_far_coordinates_weld_only_equal_values() {
        let mut points: Vec<Point3> = (0..20_000)
            .map(|i| Point3::new(1e30 * (1.0 + f64::from(i)), -1e30, 0.5))
            .collect();
        points.push(points[7]);
        let (unique, map) = weld(&points);
        assert_eq!(unique.len(), 20_000);
        assert_eq!(map[20_000], map[7]);
        let cells: std::collections::BTreeSet<i64> = points[..20_000]
            .iter()
            .map(|p| weld_bucket(p.x, tol::POINT_MERGE))
            .collect();
        assert_eq!(cells.len(), 20_000);
    }

    proptest::proptest! {
        /// The weld against its definition, on points dense enough to put
        /// several representatives in one cell, with non-finite ones mixed
        /// in: every position lands within the tolerance of the vertex it
        /// maps to, a new vertex appears only where no earlier one is within
        /// the tolerance, vertices keep first-occurrence order, and a second
        /// run answers the same.
        #[test]
        fn weld_matches_its_definition(
            raw in proptest::collection::vec(
                (proptest::array::uniform3(-3.0..3.0f64), 0u8..12),
                0..60,
            ),
        ) {
            let t = 1.0e-3;
            let points: Vec<Point3> = raw
                .iter()
                .map(|&([x, y, z], kind)| match kind {
                    0 => Point3::new(f64::NAN, y * t, z * t),
                    1 => Point3::new(x * t, f64::INFINITY, z * t),
                    _ => Point3::new(x * t, y * t, z * t),
                })
                .collect();
            let finite = |p: Point3| p.x.is_finite() && p.y.is_finite() && p.z.is_finite();
            let (unique, map) = weld_with_tol(&points, t);
            proptest::prop_assert_eq!(map.len(), points.len());
            let mut made = 0usize;
            for (&p, &to) in points.iter().zip(&map) {
                let near = |r: &Point3| (p - *r).length() <= t;
                if to == made {
                    proptest::prop_assert!(!unique[..made].iter().any(near));
                    proptest::prop_assert_eq!(unique[to].x.to_bits(), p.x.to_bits());
                    proptest::prop_assert_eq!(unique[to].y.to_bits(), p.y.to_bits());
                    proptest::prop_assert_eq!(unique[to].z.to_bits(), p.z.to_bits());
                    made += 1;
                } else {
                    proptest::prop_assert!(to < made);
                    proptest::prop_assert!(finite(p) && near(&unique[to]));
                }
            }
            proptest::prop_assert_eq!(made, unique.len());
            proptest::prop_assert_eq!(weld_with_tol(&points, t).1, map);
        }
    }

    /// Compaction drops positions referenced by no face and remaps indices.
    #[test]
    fn compact_unused_drops_orphans() {
        // 4 positions; vertex 1 is an orphan (e.g. an edge-only / hole-only vert).
        let positions = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(9.0, 9.0, 9.0), // orphan — used by no face
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ];
        let faces = vec![vec![0usize, 2, 3]];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new()];
        let (compact, out_faces, _) = compact_unused(&positions, &faces, &holes);

        assert_eq!(compact.len(), 3, "orphan dropped");
        assert!(
            !compact.iter().any(|p| p.x == 9.0),
            "the orphan position is gone"
        );
        // Face reindexed to the compacted list, same geometry.
        let remapped: Vec<Point3> = out_faces[0].iter().map(|&i| compact[i]).collect();
        assert_eq!(
            remapped,
            vec![positions[0], positions[2], positions[3]],
            "face still references the same three points"
        );
    }

    /// A hole wound the same direction as its outer loop is reversed to oppose
    /// it; the result is idempotent.
    #[test]
    fn normalize_hole_winding_reverses_same_winding() {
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
        let faces = vec![vec![0usize, 1, 2, 3]]; // outer CCW (normal +z)
        let holes = vec![vec![vec![4usize, 5, 6, 7]]]; // hole CCW — same as outer
        let out = normalize_hole_winding(&faces, &holes, &positions);
        assert_eq!(out[0][0], vec![7, 6, 5, 4], "reversed to oppose the outer");
        let out2 = normalize_hole_winding(&faces, &out, &positions);
        assert_eq!(out2[0][0], vec![7, 6, 5, 4], "idempotent");
    }

    /// Compaction is a no-op (identity) when every position is referenced.
    #[test]
    fn compact_unused_noop_when_all_referenced() {
        let positions = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ];
        let faces = vec![vec![0usize, 1, 2]];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new()];
        let (compact, out_faces, _) = compact_unused(&positions, &faces, &holes);
        assert_eq!(compact, positions);
        assert_eq!(out_faces, faces);
    }

    /// Two faces with same winding are NOT deduplicated.
    #[test]
    fn dedup_same_winding_kept() {
        let faces = vec![
            vec![0usize, 1, 2, 3],
            vec![0usize, 1, 2, 3], // same winding
        ];
        let mats = vec![0u32, 0u32];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(), Vec::new()];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(), Vec::new()];
        let (f, _, _, _) = dedup_two_sided(&faces, &mats, &uvs, &holes);
        assert_eq!(f.len(), 2, "same-winding duplicates are kept");
    }

    /// A vertex sitting on the interior of another face's edge is spliced in,
    /// and its corner UV is the linear interpolation of the edge's endpoints.
    #[test]
    fn split_t_junctions_splices_mid_edge_vertex() {
        // Quad [0,1,2,3] with vertex 4 = (1,0,0) on its bottom edge (0→1).
        // Vertex 4 is "used" by the second face, so it's a healing candidate.
        let positions = vec![
            Point3::new(0.0, 0.0, 0.0), // 0
            Point3::new(2.0, 0.0, 0.0), // 1
            Point3::new(2.0, 1.0, 0.0), // 2
            Point3::new(0.0, 1.0, 0.0), // 3
            Point3::new(1.0, 0.0, 0.0), // 4 — midpoint of edge (0,1)
        ];
        let faces = vec![vec![0usize, 1, 2, 3], vec![0usize, 4, 3]];
        let mats = vec![7u32, 9u32];
        let uvs: Vec<Vec<[f64; 2]>> = vec![
            vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            Vec::new(),
        ];

        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(), Vec::new()];
        let (out_faces, out_mats, out_uvs, _) =
            split_t_junctions(&faces, &mats, &uvs, &holes, &positions, tol::POINT_MERGE);

        // Vertex 4 spliced into the quad's first edge; the triangle is untouched.
        assert_eq!(
            out_faces[0],
            vec![0, 4, 1, 2, 3],
            "mid-edge vertex spliced in"
        );
        assert_eq!(out_faces[1], vec![0, 4, 3], "triangle unchanged");
        // Materials preserved per face.
        assert_eq!(out_mats, mats);
        // The spliced corner UV is the lerp at t=0.5 of [0,0]→[1,0].
        assert_eq!(
            out_faces[0].len(),
            out_uvs[0].len(),
            "UVs stay parallel to corners"
        );
        assert_eq!(out_uvs[0][1], [0.5, 0.0], "interpolated corner UV");
        assert!(out_uvs[1].is_empty(), "UV-less face stays UV-less");
    }

    /// Vertices sitting EXACTLY on candidate-grid cell boundaries are still
    /// found, and the grid path matches the full-scan reference byte for
    /// byte. The mesh is built so the mean edge length — hence the cell
    /// size — is exactly 1.0 m: 6 + 4 unit-sum quad edges plus two
    /// zero-length edges from a degenerate 2-gon ring (10 m over 10 edges),
    /// which puts every integer-coordinate vertex exactly on a cell
    /// boundary in all three axes and exercises degenerate (a == b within
    /// tolerance) edges at the same time.
    #[test]
    fn split_t_junctions_grid_matches_reference_on_cell_boundaries() {
        let positions = vec![
            Point3::new(0.0, 0.0, 0.0), // 0
            Point3::new(2.0, 0.0, 0.0), // 1
            Point3::new(2.0, 1.0, 0.0), // 2
            Point3::new(0.0, 1.0, 0.0), // 3
            Point3::new(1.0, 0.0, 0.0), // 4 — midpoint of edge (0,1)
            Point3::new(1.0, 1.0, 0.0), // 5 — midpoint of edge (2,3)
            Point3::new(5.0, 5.0, 0.0), // 6 — degenerate 2-gon vertex
        ];
        let faces = vec![
            vec![0usize, 1, 2, 3], // edges of length 2, 1, 2, 1
            vec![0usize, 4, 5, 3], // edges of length 1, 1, 1, 1
            vec![6usize, 6],       // two zero-length edges (degenerate ring)
        ];
        let mats = vec![0u32, 1, 2];
        let uvs: Vec<Vec<[f64; 2]>> = vec![
            vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            Vec::new(),
            Vec::new(),
        ];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); 3];

        let grid = split_t_junctions(&faces, &mats, &uvs, &holes, &positions, tol::POINT_MERGE);
        let reference =
            split_t_junctions_reference(&faces, &mats, &uvs, &holes, &positions, tol::POINT_MERGE);
        assert_eq!(grid, reference, "grid path must equal the full scan");
        assert_eq!(
            grid.0[0],
            vec![0, 4, 1, 2, 5, 3],
            "both boundary-sitting mid-edge vertices spliced in"
        );
        assert_eq!(grid.0[2], vec![6, 6], "degenerate ring passes through");
    }

    /// Grid ≡ reference on a mesh stressing the gather walk: an edge long
    /// enough to span many grid cells (and to trip the full-scan cost-cap
    /// fallback), plus candidates a hair inside and a hair outside the
    /// on-segment tolerance — the borderline hits/misses must be decided
    /// identically by both paths.
    #[test]
    fn split_t_junctions_grid_matches_reference_on_long_edges_and_tol_probes() {
        let mut positions = vec![
            Point3::new(0.0, 0.0, 0.0),    // 0
            Point3::new(1000.0, 0.0, 0.0), // 1
            Point3::new(1000.0, 1.0, 0.0), // 2
            Point3::new(0.0, 1.0, 0.0),    // 3
            // On the long bottom edge, 0.4·tol off-axis → within tolerance.
            Point3::new(250.0, 0.4 * tol::POINT_MERGE, 0.0), // 4
            // 2·tol off-axis → outside tolerance, must NOT be spliced.
            Point3::new(500.0, 2.0 * tol::POINT_MERGE, 0.0), // 5
            // Exactly on the long edge.
            Point3::new(750.0, 0.0, 0.0), // 6
            // Mid-length quad: a 100 m edge crosses several cells without
            // tripping the fallback, with a probe halfway along it.
            Point3::new(0.0, 30.0, 0.0),   // 7
            Point3::new(100.0, 30.0, 0.0), // 8
            Point3::new(100.0, 31.0, 0.0), // 9
            Point3::new(0.0, 31.0, 0.0),   // 10
            Point3::new(50.0, 30.0, 0.0),  // 11 — on edge (7,8)
        ];
        let mut faces = vec![vec![0usize, 1, 2, 3], vec![7usize, 8, 9, 10]];
        // Tiny triangles make each probe a used vertex (a candidate).
        for &probe in &[4usize, 5, 6, 11] {
            let p = positions[probe];
            let base = positions.len();
            positions.push(Point3::new(p.x + 0.5, p.y + 2.0, p.z));
            positions.push(Point3::new(p.x - 0.5, p.y + 2.0, p.z));
            faces.push(vec![probe, base, base + 1]);
        }
        // Many short edges drag the mean edge length (the cell size) far
        // below the 1000 m edge, so that edge spans many more cells than the
        // grid holds and takes the fallback.
        for i in 0..30 {
            let base = positions.len();
            let x = -10.0 - i as f64 * 3.0;
            positions.push(Point3::new(x, 0.0, 0.0));
            positions.push(Point3::new(x + 1.0, 0.0, 0.0));
            positions.push(Point3::new(x + 1.0, 1.0, 0.0));
            faces.push(vec![base, base + 1, base + 2]);
        }
        let mats: Vec<u32> = (0..faces.len() as u32).collect();
        let uvs: Vec<Vec<[f64; 2]>> = faces
            .iter()
            .map(|f| f.iter().map(|&v| [v as f64, 0.0]).collect())
            .collect();
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); faces.len()];

        let grid = split_t_junctions(&faces, &mats, &uvs, &holes, &positions, tol::POINT_MERGE);
        let reference =
            split_t_junctions_reference(&faces, &mats, &uvs, &holes, &positions, tol::POINT_MERGE);
        assert_eq!(grid, reference, "grid path must equal the full scan");
        assert_eq!(
            grid.0[0],
            vec![0, 4, 6, 1, 2, 3],
            "in-tolerance probes spliced in t-order; out-of-tolerance probe excluded"
        );
        assert_eq!(
            grid.0[1],
            vec![7, 11, 8, 9, 10],
            "mid-walk probe on the 100 m edge spliced in"
        );
    }

    /// T-junction healing is idempotent: a second pass finds nothing to splice.
    #[test]
    fn split_t_junctions_idempotent() {
        let positions = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(2.0, 0.0, 0.0),
            Point3::new(2.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
        ];
        let faces = vec![vec![0usize, 1, 2, 3], vec![0usize, 4, 3]];
        let mats = vec![0u32, 0u32];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(), Vec::new()];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(), Vec::new()];

        let (f1, m1, u1, h1) =
            split_t_junctions(&faces, &mats, &uvs, &holes, &positions, tol::POINT_MERGE);
        let (f2, m2, _, _) = split_t_junctions(&f1, &m1, &u1, &h1, &positions, tol::POINT_MERGE);
        assert_eq!(f1, f2, "second pass must change nothing");
        assert_eq!(m1, m2);
    }

    /// An inside-out closed cube (negative signed volume) is flipped to outward;
    /// an already-outward cube and an open shell are left unchanged.
    #[test]
    fn orient_outward_flips_inverted_closed_shell() {
        // Unit cube, outward-wound (CCW from outside) → positive volume.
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
        let outward = vec![
            vec![0usize, 3, 2, 1], // bottom (−Z)
            vec![4usize, 5, 6, 7], // top    (+Z)
            vec![0usize, 1, 5, 4], // front  (−Y)
            vec![1usize, 2, 6, 5], // right  (+X)
            vec![2usize, 3, 7, 6], // back   (+Y)
            vec![3usize, 0, 4, 7], // left   (−X)
        ];
        assert!(signed_volume6(&outward, &positions) > 0.0);

        // Reverse every face → inside-out (negative volume).
        let inverted: Vec<Vec<usize>> = outward
            .iter()
            .map(|f| f.iter().rev().copied().collect())
            .collect();
        assert!(signed_volume6(&inverted, &positions) < 0.0);

        let mats = vec![0u32; 6];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); 6];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); 6];

        // Inverted → flipped back to outward.
        let (f, _, _, _) = orient_outward(&inverted, &mats, &uvs, &holes, &positions);
        assert!(
            signed_volume6(&f, &positions) > 0.0,
            "inside-out shell must be flipped outward"
        );

        // Already outward → unchanged.
        let (f2, _, _, _) = orient_outward(&outward, &mats, &uvs, &holes, &positions);
        assert_eq!(f2, outward, "outward shell left as-is");

        // Open shell (drop the top) → never flipped, even if negative.
        let open: Vec<Vec<usize>> = inverted[1..].to_vec();
        let open_mats = [0u32; 5];
        let open_uvs: [Vec<[f64; 2]>; 5] = Default::default();
        let open_holes: [Vec<Vec<usize>>; 5] = Default::default();
        let (f3, _, _, _) = orient_outward(&open, &open_mats, &open_uvs, &open_holes, &positions);
        assert_eq!(f3, open, "open shell orientation is left untouched");
    }

    /// A square slab 0..4 x 0..4 x 0..1 with a square through-hole 1..3,
    /// wound outward: annular top and bottom (hole loops against their
    /// outer loops), four outer walls, four walls facing into the hole.
    #[allow(clippy::type_complexity)]
    fn annular_slab() -> (Vec<Point3>, Vec<Vec<usize>>, Vec<Vec<Vec<usize>>>) {
        let mut positions = Vec::new();
        for z in [0.0, 1.0] {
            for (x, y) in [(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)] {
                positions.push(Point3::new(x, y, z));
            }
        }
        for z in [0.0, 1.0] {
            for (x, y) in [(1.0, 1.0), (3.0, 1.0), (3.0, 3.0), (1.0, 3.0)] {
                positions.push(Point3::new(x, y, z));
            }
        }
        // Outward-wound: bottom/top annuli (outer CCW from outside, hole CW),
        // four outer walls, four inner walls facing into the hole.
        let mut faces: Vec<Vec<usize>> = vec![vec![0, 3, 2, 1], vec![4, 5, 6, 7]];
        let mut holes: Vec<Vec<Vec<usize>>> =
            vec![vec![vec![8, 9, 10, 11]], vec![vec![12, 15, 14, 13]]];
        for k in 0..4 {
            let n = (k + 1) % 4;
            faces.push(vec![k, n, 4 + n, 4 + k]); // outer wall
            holes.push(Vec::new());
            faces.push(vec![8 + n, 8 + k, 12 + k, 12 + n]); // inner wall
            holes.push(Vec::new());
        }
        (positions, faces, holes)
    }

    /// A closed shell whose top is an annulus (a face with a hole — the
    /// ring round a shank, as in a knob) was never judged closed, so an
    /// inside-out one stayed inside-out and a renderer that culls back
    /// faces showed its far walls through the cap. The hole's edges pair
    /// with the wall running through it; a flipped subset is consistent
    /// again by the flood fill, and the whole turns outward.
    #[test]
    fn annular_face_shell_orients_consistent_then_outward() {
        let (positions, faces, holes) = annular_slab();
        let outer_rings = |f: &[Vec<usize>], h: &[Vec<Vec<usize>>]| rings_with_holes(f, h);
        assert!(is_closed(&outer_rings(&faces, &holes)));
        assert!(signed_volume6(&outer_rings(&faces, &holes), &positions) > 0.0);

        // Every face reversed: inside-out, still consistent.
        let rev = |f: &Vec<Vec<usize>>| -> Vec<Vec<usize>> {
            f.iter()
                .map(|r| r.iter().rev().copied().collect())
                .collect()
        };
        let inv_faces = rev(&faces);
        let inv_holes: Vec<Vec<Vec<usize>>> = holes.iter().map(rev).collect();
        let mats = vec![0u32; faces.len()];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); faces.len()];
        let (f, _, _, h) = orient_outward(&inv_faces, &mats, &uvs, &inv_holes, &positions);
        assert!(
            signed_volume6(&rings_with_holes(&f, &h), &positions) > 0.0,
            "an inside-out shell with an annular face turns outward"
        );

        // Two walls reversed on their own: the flood fill brings them back
        // across the hole's edges as well as the outer ones.
        let mut mixed_faces = faces.clone();
        let mut mixed_holes = holes.clone();
        for i in [2usize, 3] {
            mixed_faces[i].reverse();
        }
        mixed_faces[1].reverse(); // the top annulus, hole and all
        mixed_holes[1] = rev(&mixed_holes[1]);
        let (f, _, _, h) = orient_consistent(&mixed_faces, &mats, &uvs, &mixed_holes);
        let rings = rings_with_holes(&f, &h);
        assert_eq!(dup_directed_edges(&rings), 0, "agrees across every ring");
    }

    /// Hole loops wound the SAME way as their outer loop (what a source may
    /// give: COLLADA `<h>` winding is unspecified) are read against it before
    /// the shell is judged, so an inside-out annular shell still turns outward.
    #[test]
    fn orient_outward_reads_same_wound_holes_against_their_outer() {
        let (positions, faces, holes) = annular_slab();
        // Inside-out, with every hole loop also turned to wind with its outer.
        let inv_faces: Vec<Vec<usize>> = faces
            .iter()
            .map(|r| r.iter().rev().copied().collect())
            .collect();
        let same_wound: Vec<Vec<Vec<usize>>> = holes
            .iter()
            .zip(&inv_faces)
            .map(|(hs, outer)| {
                hs.iter()
                    .map(|h| {
                        let n_outer = face_normal(outer, &positions).unwrap();
                        let n_hole = face_normal(h, &positions).unwrap();
                        if n_hole.dot(n_outer) > 0.0 {
                            h.clone()
                        } else {
                            h.iter().rev().copied().collect()
                        }
                    })
                    .collect()
            })
            .collect();
        let mats = vec![0u32; faces.len()];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); faces.len()];
        let (f, _, _, h) = orient_outward(&inv_faces, &mats, &uvs, &same_wound, &positions);
        let opposed = normalize_hole_winding(&f, &h, &positions);
        assert!(
            signed_volume6(&rings_with_holes(&f, &opposed), &positions) > 0.0,
            "the shell turns outward whatever winding its holes arrived with"
        );
    }

    /// A free-standing inside-out post in a plate's bore is not enclosed by
    /// the plate: the bore is open air, so the post turns outward. (The
    /// plate's outer loops alone read as a solid slab round it.)
    #[test]
    fn orient_pieces_outward_flips_a_post_in_a_bore() {
        let (plate_positions, plate_faces, plate_holes) = annular_slab();
        let plate = split::MeshPiece {
            face_materials: vec![0; plate_faces.len()],
            face_corner_uvs: vec![Vec::new(); plate_faces.len()],
            positions: plate_positions,
            faces: plate_faces,
            face_holes: plate_holes,
        };
        // A small inside-out cube centred at (2, 2, 0.5), clear of the walls.
        let c = Point3::new(2.0, 2.0, 0.5);
        let h = 0.2;
        let corners: Vec<Point3> = [
            (-1.0, -1.0, -1.0),
            (1.0, -1.0, -1.0),
            (1.0, 1.0, -1.0),
            (-1.0, 1.0, -1.0),
            (-1.0, -1.0, 1.0),
            (1.0, -1.0, 1.0),
            (1.0, 1.0, 1.0),
            (-1.0, 1.0, 1.0),
        ]
        .iter()
        .map(|(x, y, z)| Point3::new(c.x + x * h, c.y + y * h, c.z + z * h))
        .collect();
        let outward = [
            vec![0usize, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ];
        let inside_out: Vec<Vec<usize>> = outward
            .iter()
            .map(|r| r.iter().rev().copied().collect())
            .collect();
        let post = split::MeshPiece {
            face_materials: vec![0; 6],
            face_corner_uvs: vec![Vec::new(); 6],
            face_holes: vec![Vec::new(); 6],
            positions: corners,
            faces: inside_out,
        };
        let out = split::orient_pieces_outward(vec![plate, post]);
        assert!(
            signed_volume6(&out[1].faces, &out[1].positions) > 0.0,
            "a post standing in a bore is a solid, not a cavity"
        );
    }

    /// Count directed edges traversed by more than one face — the exact condition
    /// `from_polygons` rejects ("non-manifold or inconsistent winding").
    fn dup_directed_edges(faces: &[Vec<usize>]) -> usize {
        let mut dir: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        for f in faces {
            let n = f.len();
            for k in 0..n {
                *dir.entry((f[k], f[(k + 1) % n])).or_default() += 1;
            }
        }
        dir.values().filter(|&&c| c > 1).count()
    }

    /// A closed cube with a subset of its faces reversed (inconsistent winding —
    /// what SketchUp sometimes exports) is flood-filled back to a single
    /// consistent orientation, so no directed edge is traversed twice. An
    /// already-consistent mesh is returned unchanged (idempotent).
    #[test]
    fn orient_consistent_repairs_mixed_winding_cube() {
        // Topology-only: cube connectivity, no positions needed.
        let outward = vec![
            vec![0usize, 3, 2, 1], // bottom (−Z)
            vec![4usize, 5, 6, 7], // top    (+Z)
            vec![0usize, 1, 5, 4], // front  (−Y)
            vec![1usize, 2, 6, 5], // right  (+X)
            vec![2usize, 3, 7, 6], // back   (+Y)
            vec![3usize, 0, 4, 7], // left   (−X)
        ];
        assert_eq!(
            dup_directed_edges(&outward),
            0,
            "a consistently-wound cube has no duplicate directed edges"
        );

        // Reverse three of the six faces → mixed winding (some shared edges now
        // traversed the same way by both incident faces).
        let mut mixed = outward.clone();
        for i in [1usize, 3, 5] {
            mixed[i].reverse();
        }
        assert!(
            dup_directed_edges(&mixed) > 0,
            "reversing a subset breaks winding consistency"
        );

        let mats = vec![0u32; 6];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); 6];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); 6];

        let (fixed, _, _, _) = orient_consistent(&mixed, &mats, &uvs, &holes);
        assert_eq!(
            dup_directed_edges(&fixed),
            0,
            "flood fill removes every duplicate directed edge"
        );

        // Idempotent on an already-consistent mesh: the seed is never flipped and
        // every neighbour already agrees, so the output equals the input.
        let (again, _, _, _) = orient_consistent(&outward, &mats, &uvs, &holes);
        assert_eq!(again, outward, "consistent mesh is left untouched");
    }

    /// A non-manifold edge (shared by 3 faces) is excluded from propagation, so
    /// `orient_consistent` cannot — and must not — make it consistent. The mesh
    /// stays rejectable, which is correct: solids-first kernel refuses non-solids
    /// rather than silently deleting a face (DEVELOPMENT.md rule 4).
    #[test]
    fn orient_consistent_leaves_nonmanifold_unrepaired() {
        // Three faces all sharing the undirected edge {0,1} (vertices 2,3,4 are
        // the three distinct apexes). `orient_consistent` is purely topological,
        // so no positions are needed.
        let faces = vec![vec![0usize, 1, 2], vec![0usize, 1, 3], vec![0usize, 1, 4]];
        let mats = vec![0u32; 3];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); 3];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); 3];
        let (out, _, _, _) = orient_consistent(&faces, &mats, &uvs, &holes);
        assert!(
            dup_directed_edges(&out) > 0,
            "a genuinely non-manifold edge can never be made consistent"
        );
    }

    /// Eight cube corners (outward-wound quads available below).
    fn cube_positions() -> Vec<Point3> {
        vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(0.0, 0.0, 1.0),
            Point3::new(1.0, 0.0, 1.0),
            Point3::new(1.0, 1.0, 1.0),
            Point3::new(0.0, 1.0, 1.0),
        ]
    }

    /// A triangulated cube (12 triangles) merges back to 6 quad faces.
    #[test]
    fn merge_coplanar_reassembles_triangulated_cube() {
        let positions = cube_positions();
        let quads = [
            [0usize, 3, 2, 1],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [1, 2, 6, 5],
            [2, 3, 7, 6],
            [3, 0, 4, 7],
        ];
        // Fan-triangulate each quad.
        let mut tris: Vec<Vec<usize>> = Vec::new();
        for q in &quads {
            tris.push(vec![q[0], q[1], q[2]]);
            tris.push(vec![q[0], q[2], q[3]]);
        }
        let mats = vec![0u32; tris.len()];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); tris.len()];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); tris.len()];

        let (f, m, _, _) = merge_coplanar(&tris, &mats, &uvs, &holes, &positions, tol::PLANE_DIST);
        assert_eq!(f.len(), 6, "cube merges to 6 faces");
        assert!(
            f.iter().all(|face| face.len() == 4),
            "each merged face is a quad"
        );
        assert_eq!(m.len(), 6);
    }

    /// Faces that are NOT coplanar (a folded pair sharing an edge) are kept
    /// separate, even though they're adjacent and same-material.
    #[test]
    fn merge_coplanar_keeps_non_coplanar_faces_separate() {
        // Two triangles sharing edge (0,1) but in different planes (a fold).
        let positions = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0), // +Z plane
            Point3::new(0.0, 0.0, 1.0), // bends up into +Y plane
        ];
        let tris = vec![vec![0usize, 1, 2], vec![1, 0, 3]];
        let mats = vec![0u32; 2];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); 2];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); 2];

        let (f, _, _, _) = merge_coplanar(&tris, &mats, &uvs, &holes, &positions, tol::PLANE_DIST);
        assert_eq!(f.len(), 2, "non-coplanar faces are not merged");
    }

    /// Two adjacent triangles whose normals are within the coplanar tolerance
    /// but whose union is *not* planar to `tol::PLANE_DIST` fall back to the
    /// original triangles — never emit a polygon the kernel would reject.
    #[test]
    fn merge_coplanar_rejects_non_planar_union() {
        // Quad [0,1,2,3] with vertex 3 lifted off the z=0 plane by 1e-4: small
        // enough that the two triangles' normals are within COPLANAR_DOT, large
        // enough that the merged quad exceeds tol::PLANE_DIST (1e-9).
        let positions = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 1e-4),
        ];
        let tris = vec![vec![0usize, 1, 2], vec![0, 2, 3]];
        let mats = vec![0u32; 2];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); 2];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); 2];

        let (f, _, _, _) = merge_coplanar(&tris, &mats, &uvs, &holes, &positions, tol::PLANE_DIST);
        assert_eq!(
            f.len(),
            2,
            "non-planar union must fall back to its triangles"
        );
    }

    /// A slightly folded three-face cap: an equilateral triangle 20 m on a
    /// side, fanned from an interior vertex lifted 3.2 mm off its plane.
    /// Returns `(positions, cap_faces)`; the apex is index 3. Each fan
    /// triangle tilts ~5.5e-4 rad, so every pair of adjacent normals passes
    /// `COPLANAR_DOT`, while the apex sits 3.2 mm off the plane of the
    /// cap's boundary — far outside both `PLANE_DIST` and
    /// `IMPORT_PLANE_DIST`.
    fn folded_cap() -> (Vec<Point3>, Vec<Vec<usize>>) {
        let h = 17.320_508_075_688_775; // 20 · √3 / 2
        let positions = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(20.0, 0.0, 0.0),
            Point3::new(10.0, h, 0.0),
            Point3::new(10.0, h / 3.0, 0.0032),
        ];
        let cap = vec![vec![0usize, 1, 3], vec![1, 2, 3], vec![2, 0, 3]];
        (positions, cap)
    }

    /// The cap's faces really are "coplanar" by the normal test, so the
    /// merge tests below exercise the planarity gate, not the adjacency
    /// test.
    #[test]
    fn folded_cap_normals_pass_coplanar_dot() {
        let (positions, cap) = folded_cap();
        let normals: Vec<Vec3> = cap
            .iter()
            .map(|f| face_normal(f, &positions).expect("non-degenerate"))
            .collect();
        for i in 0..normals.len() {
            for j in (i + 1)..normals.len() {
                assert!(
                    normals[i].dot(normals[j]) >= COPLANAR_DOT,
                    "cap faces {i} and {j} must pass COPLANAR_DOT"
                );
            }
        }
    }

    /// A cluster whose boundary loop is planar but whose INTERIOR vertex is
    /// off the plane must not merge: merging would silently drop the
    /// interior vertex (3.2 mm of real geometry). Checked at both the
    /// native and the import plane tolerance.
    #[test]
    fn merge_coplanar_keeps_off_plane_interior_vertex() {
        let (positions, cap) = folded_cap();
        let n = cap.len();
        let mats = vec![0u32; n];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); n];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); n];

        for plane_tol in [tol::PLANE_DIST, tol::IMPORT_PLANE_DIST] {
            let (f, _, _, _) = merge_coplanar(&cap, &mats, &uvs, &holes, &positions, plane_tol);
            assert!(
                f.iter().any(|face| face.contains(&3)),
                "interior vertex 3.2 mm off the plane was dropped by the merge \
                 (plane_tol {plane_tol}): {f:?}"
            );
            assert_eq!(
                f.len(),
                3,
                "a non-planar fan must fall back to its triangles (plane_tol {plane_tol})"
            );
        }
    }

    /// The same cap closed by its base is a near-flat tetrahedron (a real
    /// solid, ~0.55 m³). Healing must keep all four vertices and four
    /// faces, not collapse the cap onto the base as a doubled zero-volume
    /// triangle.
    #[test]
    fn heal_keeps_near_flat_tetrahedron() {
        let (positions, mut faces) = folded_cap();
        faces.push(vec![0, 2, 1]); // base, facing -Z
        let n = faces.len();
        let mats = vec![0u32; n];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); n];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); n];

        let (p, f, _, _, _) = heal_mesh(
            &positions,
            &faces,
            &mats,
            &uvs,
            &holes,
            &Transform::IDENTITY,
        );
        assert_eq!(p.len(), 4, "all four tetrahedron vertices survive: {p:?}");
        assert_eq!(f.len(), 4, "all four tetrahedron faces survive: {f:?}");

        let (p, f, _, _, _, dropped) = heal_mesh_with_tol(
            &positions,
            &faces,
            &mats,
            &uvs,
            &holes,
            &Transform::IDENTITY,
            tol::POINT_MERGE,
            tol::IMPORT_PLANE_DIST,
        );
        assert_eq!(dropped, 0);
        assert_eq!(
            p.len(),
            4,
            "import tolerance: all four vertices survive: {p:?}"
        );
        assert_eq!(
            f.len(),
            4,
            "import tolerance: all four faces survive: {f:?}"
        );
    }

    /// Coplanar but different-material triangles stay separate (don't blend a
    /// textured face into a colored one).
    #[test]
    fn merge_coplanar_respects_material_boundaries() {
        let positions = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ];
        // Two coplanar triangles of one quad, but different materials.
        let tris = vec![vec![0usize, 1, 2], vec![0, 2, 3]];
        let mats = vec![0u32, 1u32];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); 2];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); 2];

        let (f, _, _, _) = merge_coplanar(&tris, &mats, &uvs, &holes, &positions, tol::PLANE_DIST);
        assert_eq!(f.len(), 2, "different materials are not merged");
    }

    /// A point within tol of an endpoint is NOT a T-junction (no false splice).
    #[test]
    fn point_on_open_segment_excludes_endpoints() {
        let a = Point3::new(0.0, 0.0, 0.0);
        let b = Point3::new(1.0, 0.0, 0.0);
        assert!(
            point_on_open_segment(Point3::new(0.5, 0.0, 0.0), a, b, tol::POINT_MERGE).is_some()
        );
        assert!(
            point_on_open_segment(a, a, b, tol::POINT_MERGE).is_none(),
            "endpoint a"
        );
        assert!(
            point_on_open_segment(b, a, b, tol::POINT_MERGE).is_none(),
            "endpoint b"
        );
        // Off the segment (perpendicular distance too large).
        assert!(
            point_on_open_segment(Point3::new(0.5, 0.5, 0.0), a, b, tol::POINT_MERGE).is_none()
        );
    }

    /// Y-up → Z-up transform: point (0,1,0) in Y-up lands at (0,0,1) in Z-up.
    #[test]
    fn y_up_to_z_up_maps_correctly() {
        let tf = y_up_to_z_up();
        let p = tf.apply_point(Point3::new(0.0, 1.0, 0.0));
        assert!((p.x).abs() < 1e-9);
        assert!((p.y).abs() < 1e-9);
        assert!((p.z - 1.0).abs() < 1e-9, "Y→Z: z={}", p.z);
    }

    /// Unit scale: 100 cm units → 1 m.
    #[test]
    fn unit_scale_centimeters() {
        let tf = world_transform(0.01, "Z_UP");
        let p = tf.apply_point(Point3::new(100.0, 0.0, 0.0));
        // unit_meter is f32 (0.01f32); f32→f64 precision loss is ~1e-8.
        assert!((p.x - 1.0).abs() < 1e-6, "100 cm → 1 m: x={}", p.x);
    }

    /// Foreign input with face/hole vertex indices outside the position
    /// array must be dropped at the heal entry point, not panic the import
    /// (a crafted glTF index buffer reaches `heal_mesh` unvalidated).
    #[test]
    fn heal_mesh_drops_out_of_range_face_indices() {
        let positions = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ];
        // Outer loop references vertex 99 (>= positions.len()) → face dropped.
        let faces = vec![vec![0usize, 1, 99]];
        let mats = vec![0u32];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new()];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new()];
        let (_, out_faces, _, _, _) = heal_mesh(
            &positions,
            &faces,
            &mats,
            &uvs,
            &holes,
            &Transform::IDENTITY,
        );
        assert!(out_faces.is_empty(), "out-of-range face dropped, no panic");

        // A hole loop with an out-of-range index is dropped; its face is kept.
        let faces = vec![vec![0usize, 1, 2]];
        let holes = vec![vec![vec![0usize, 1, 99]]];
        let (_, out_faces, _, _, out_holes) = heal_mesh(
            &positions,
            &faces,
            &mats,
            &uvs,
            &holes,
            &Transform::IDENTITY,
        );
        assert_eq!(out_faces.len(), 1, "face with a garbage hole is kept");
        assert!(out_holes[0].is_empty(), "the garbage hole is dropped");
    }

    /// A face's own vertex must never be spliced into its own loop: a
    /// weakly-simple polygon (notch apex E touching the interior of its own
    /// edge (A,B)) would otherwise come out with a repeated index —
    /// `[0, 4, 1, 2, 3, 4, 5, 6]` — which `from_polygons` rejects as
    /// `DegenerateFace`, turning valid input into a skipped face.
    #[test]
    fn t_junction_never_splices_a_faces_own_vertex() {
        // Rectangle with a triangular notch cut from the top; the notch apex
        // E = index 4 touches the bottom edge (A,B) at its interior.
        let positions = vec![
            Point3::new(0.0, 0.0, 0.0),   // 0 A
            Point3::new(10.0, 0.0, 0.0),  // 1 B
            Point3::new(10.0, 10.0, 0.0), // 2 C
            Point3::new(6.0, 10.0, 0.0),  // 3 D
            Point3::new(5.0, 0.0, 0.0),   // 4 E — on edge (A,B)
            Point3::new(4.0, 10.0, 0.0),  // 5 F
            Point3::new(0.0, 10.0, 0.0),  // 6 G
        ];
        let faces = vec![vec![0usize, 1, 2, 3, 4, 5, 6]];
        let mats = vec![0u32];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new()];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new()];
        let (_, out_faces, _, _, _) = heal_mesh(
            &positions,
            &faces,
            &mats,
            &uvs,
            &holes,
            &Transform::IDENTITY,
        );
        for face in &out_faces {
            let mut seen = std::collections::BTreeSet::new();
            assert!(
                face.iter().all(|v| seen.insert(*v)),
                "face repeats a vertex index: {face:?}"
            );
        }
    }

    /// The T-junction on-segment test must scale with the caller's
    /// `weld_tol`: an f32-quantised (glTF) source leaves a genuine T-vertex
    /// microns off the exact edge line, far outside the native 1 nm gate but
    /// well inside the scale-appropriate weld tolerance.
    #[test]
    fn t_junction_tolerance_scales_with_weld_tol() {
        let positions = vec![
            Point3::new(0.0, 0.0, 0.0),   // 0
            Point3::new(20.0, 0.0, 0.0),  // 1
            Point3::new(20.0, 10.0, 0.0), // 2
            Point3::new(0.0, 10.0, 0.0),  // 3
            // 2 µm off edge (0,1) — f32 noise at this scale.
            Point3::new(10.0, 2e-6, 0.0), // 4
            Point3::new(10.0, 5.0, 1.0),  // 5
            Point3::new(11.0, 5.0, 1.0),  // 6
        ];
        // The distant triangle makes vertex 4 a used (candidate) vertex.
        let faces = vec![vec![0usize, 1, 2, 3], vec![4usize, 5, 6]];
        let mats = vec![0u32, 1u32];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(), Vec::new()];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(), Vec::new()];

        // At a 10 µm weld tolerance the T-vertex must be spliced in.
        let (_, out_faces, _, _, _, _) = heal_mesh_with_tol(
            &positions,
            &faces,
            &mats,
            &uvs,
            &holes,
            &Transform::IDENTITY,
            1e-5,
            tol::PLANE_DIST,
        );
        assert_eq!(
            out_faces[0].len(),
            5,
            "T-vertex 2 µm off the edge is spliced at weld_tol=1e-5, got {:?}",
            out_faces[0]
        );

        // At the native 1 nm tolerance it must NOT be (2 µm is a real gap).
        let (_, out_faces, _, _, _) = heal_mesh(
            &positions,
            &faces,
            &mats,
            &uvs,
            &holes,
            &Transform::IDENTITY,
        );
        assert_eq!(
            out_faces[0].len(),
            4,
            "native tolerance leaves the off-edge vertex alone"
        );
    }

    /// The zero-area sliver filter must scale with the caller's `weld_tol`:
    /// a collinear sliver whose height is f32 quantization noise (1 µm) is
    /// zero-area at glTF precision, but sits far above the native
    /// `POINT_MERGE²` floor.
    #[test]
    fn sliver_filter_scales_with_weld_tol() {
        let positions = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.5, 1e-6, 0.0), // 1 µm off the base line
        ];
        let faces = vec![vec![0usize, 1, 2]];
        let mats = vec![0u32];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new()];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new()];

        let (_, coarse_faces, _, _, _, _) = heal_mesh_with_tol(
            &positions,
            &faces,
            &mats,
            &uvs,
            &holes,
            &Transform::IDENTITY,
            1e-5,
            tol::PLANE_DIST,
        );
        assert!(
            coarse_faces.is_empty(),
            "1 µm-high sliver is dropped at weld_tol=1e-5"
        );

        let (_, native_faces, _, _, _) = heal_mesh(
            &positions,
            &faces,
            &mats,
            &uvs,
            &holes,
            &Transform::IDENTITY,
        );
        assert_eq!(
            native_faces.len(),
            1,
            "at native precision the same triangle is real geometry"
        );
    }

    /// The sliver filter gates on effective HEIGHT (2·area / longest edge),
    /// not raw area: a raw-area floor of `weld_tol²` is dimensionally wrong
    /// (area² is m⁴, the floor m²) and becomes a shape-blind size cull at
    /// glTF tolerances — a well-formed 9 mm right triangle must survive a
    /// 0.1 mm weld tolerance, while a genuine weld-scale-height sliver with
    /// long edges must still be dropped.
    #[test]
    fn sliver_filter_gates_on_height_not_size() {
        let mats = vec![0u32];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new()];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new()];

        // Well-formed right triangle, 9 mm legs: keep at weld_tol = 1e-4.
        let small = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(9e-3, 0.0, 0.0),
            Point3::new(0.0, 9e-3, 0.0),
        ];
        let faces = vec![vec![0usize, 1, 2]];
        let (_, kept, _, _, _, _) = heal_mesh_with_tol(
            &small,
            &faces,
            &mats,
            &uvs,
            &holes,
            &Transform::IDENTITY,
            1e-4,
            tol::PLANE_DIST,
        );
        assert_eq!(
            kept.len(),
            1,
            "a well-formed 9 mm triangle is real geometry at weld_tol=1e-4"
        );

        // Genuine sliver: 1 m base, 50 µm height — below the 100 µm weld
        // tolerance, so it is quantization noise regardless of its length.
        let sliver = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.5, 5e-5, 0.0),
        ];
        let (_, dropped, _, _, _, _) = heal_mesh_with_tol(
            &sliver,
            &faces,
            &mats,
            &uvs,
            &holes,
            &Transform::IDENTITY,
            1e-4,
            tol::PLANE_DIST,
        );
        assert!(
            dropped.is_empty(),
            "a 50 µm-high sliver is noise at weld_tol=1e-4, whatever its length"
        );
    }

    /// A closed inward-wound shell nested INSIDE a closed outward shell is a
    /// hollow-solid cavity — the kernel's own convention (boolean subtraction
    /// emits cavity walls facing into the removed volume). It must NOT be
    /// "corrected" to outward; only free-standing inside-out shells flip.
    #[test]
    fn split_pieces_turn_outward_but_a_cavity_stays_inward() {
        // Pieces of a split: a 2 m cube wound outward, a 1 m cavity inside
        // it wound inward, and a lone 1 m cube elsewhere wound inward.
        let scaled = |k: f64, off: f64| -> Vec<Point3> {
            cube_positions()
                .iter()
                .map(|p| Point3::new(p.x * k + off, p.y * k + off, p.z * k + off))
                .collect()
        };
        let outward: Vec<Vec<usize>> = vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ];
        let inward: Vec<Vec<usize>> = outward
            .iter()
            .map(|f| f.iter().rev().copied().collect())
            .collect();
        let piece = |positions: Vec<Point3>, faces: &Vec<Vec<usize>>| split::MeshPiece {
            positions,
            face_materials: vec![0; faces.len()],
            face_corner_uvs: vec![Vec::new(); faces.len()],
            face_holes: vec![Vec::new(); faces.len()],
            faces: faces.clone(),
        };
        let pieces = vec![
            piece(scaled(2.0, 0.0), &outward),
            piece(scaled(1.0, 0.5), &inward),
            piece(scaled(1.0, 10.0), &inward),
        ];
        let out = split::orient_pieces_outward(pieces);
        let vol = |p: &split::MeshPiece| signed_volume6(&p.faces, &p.positions);
        assert!(vol(&out[0]) > 0.0, "outer stays outward");
        assert!(vol(&out[1]) < 0.0, "the enclosed cavity stays inward");
        assert!(vol(&out[2]) > 0.0, "the lone inside-out cube turns outward");
    }

    #[test]
    fn orient_outward_preserves_enclosed_cavity() {
        // Outer 2×2×2 cube (0..2) wound outward; inner 1×1×1 cube (0.5..1.5)
        // wound inward (a cavity).
        let mut positions: Vec<Point3> = cube_positions()
            .iter()
            .map(|p| Point3::new(p.x * 2.0, p.y * 2.0, p.z * 2.0))
            .collect();
        positions.extend(
            cube_positions()
                .iter()
                .map(|p| Point3::new(p.x + 0.5, p.y + 0.5, p.z + 0.5)),
        );
        let outward = |off: usize| -> Vec<Vec<usize>> {
            vec![
                vec![off, off + 3, off + 2, off + 1],
                vec![off + 4, off + 5, off + 6, off + 7],
                vec![off, off + 1, off + 5, off + 4],
                vec![off + 1, off + 2, off + 6, off + 5],
                vec![off + 2, off + 3, off + 7, off + 6],
                vec![off + 3, off, off + 4, off + 7],
            ]
        };
        let mut faces = outward(0);
        faces.extend(
            outward(8)
                .iter()
                .map(|f| f.iter().rev().copied().collect::<Vec<_>>()),
        );
        assert!(
            signed_volume6(&faces[6..], &positions) < 0.0,
            "cavity setup"
        );

        let mats = vec![0u32; 12];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); 12];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); 12];
        let (out, _, _, _) = orient_outward(&faces, &mats, &uvs, &holes, &positions);
        assert!(
            signed_volume6(&out[..6], &positions) > 0.0,
            "outer shell stays outward"
        );
        assert!(
            signed_volume6(&out[6..], &positions) < 0.0,
            "enclosed cavity must keep its inward winding"
        );
    }

    /// Two disjoint closed shells in one raw mesh must each get their own
    /// outward-orientation decision: a global signed-volume sum lets the
    /// larger correct shell mask the smaller inside-out one (or a dominant
    /// inverted shell wrongly flip a correct one).
    #[test]
    fn orient_outward_orients_each_disjoint_shell() {
        // Shell A: 2×2×2 cube at the origin (volume 8). Shell B: unit cube
        // at (5,0,0) (volume 1).
        let mut positions: Vec<Point3> = cube_positions()
            .iter()
            .map(|p| Point3::new(p.x * 2.0, p.y * 2.0, p.z * 2.0))
            .collect();
        positions.extend(
            cube_positions()
                .iter()
                .map(|p| Point3::new(p.x + 5.0, p.y, p.z)),
        );
        let outward = |off: usize| -> Vec<Vec<usize>> {
            vec![
                vec![off, off + 3, off + 2, off + 1],
                vec![off + 4, off + 5, off + 6, off + 7],
                vec![off, off + 1, off + 5, off + 4],
                vec![off + 1, off + 2, off + 6, off + 5],
                vec![off + 2, off + 3, off + 7, off + 6],
                vec![off + 3, off, off + 4, off + 7],
            ]
        };
        let invert = |faces: &[Vec<usize>]| -> Vec<Vec<usize>> {
            faces
                .iter()
                .map(|f| f.iter().rev().copied().collect())
                .collect()
        };
        let mats = vec![0u32; 12];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); 12];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); 12];

        // Case 1: big shell correct, small shell inverted (combined volume
        // positive — the global gate would skip the needed flip).
        let mut faces = outward(0);
        faces.extend(invert(&outward(8)));
        let (out, _, _, _) = orient_outward(&faces, &mats, &uvs, &holes, &positions);
        assert!(
            signed_volume6(&out[..6], &positions) > 0.0,
            "correct big shell stays outward"
        );
        assert!(
            signed_volume6(&out[6..], &positions) > 0.0,
            "inverted small shell is flipped outward"
        );

        // Case 2: big shell inverted, small shell correct (combined volume
        // negative — the global gate would flip BOTH, corrupting B).
        let mut faces = invert(&outward(0));
        faces.extend(outward(8));
        let (out, _, _, _) = orient_outward(&faces, &mats, &uvs, &holes, &positions);
        assert!(
            signed_volume6(&out[..6], &positions) > 0.0,
            "inverted big shell is flipped outward"
        );
        assert!(
            signed_volume6(&out[6..], &positions) > 0.0,
            "correct small shell is left alone"
        );
    }

    /// Signed volume must be computed relative to a local reference point:
    /// summing tetrahedra from the world origin loses the whole signal to
    /// cancellation for a shell far from the origin (offset³·ε ≫ extent³),
    /// flipping the orientation decision.
    #[test]
    fn orient_outward_is_exact_far_from_origin() {
        // Unit cube at (1e8, 1e8, 1e8): with origin-based tetrahedra the
        // fan-sum for the INVERTED cube comes out ≈ +2e8 (true value −6),
        // so the flip is skipped.
        let positions: Vec<Point3> = cube_positions()
            .iter()
            .map(|p| Point3::new(p.x + 1e8, p.y + 1e8, p.z + 1e8))
            .collect();
        let outward = vec![
            vec![0usize, 3, 2, 1],
            vec![4usize, 5, 6, 7],
            vec![0usize, 1, 5, 4],
            vec![1usize, 2, 6, 5],
            vec![2usize, 3, 7, 6],
            vec![3usize, 0, 4, 7],
        ];
        let inverted: Vec<Vec<usize>> = outward
            .iter()
            .map(|f| f.iter().rev().copied().collect())
            .collect();
        let mats = vec![0u32; 6];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); 6];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); 6];

        let (flipped, _, _, _) = orient_outward(&inverted, &mats, &uvs, &holes, &positions);
        assert_eq!(
            flipped, outward,
            "far-from-origin inside-out cube must still be flipped outward"
        );

        let (kept, _, _, _) = orient_outward(&outward, &mats, &uvs, &holes, &positions);
        assert_eq!(kept, outward, "far-from-origin outward cube left as-is");
    }

    /// THE identity (property): the grid-accelerated [`split_t_junctions`]
    /// emits byte-identical output to the full-scan reference on arbitrary
    /// meshes (DEVELOPMENT.md rule 3). The lattice positions force exact
    /// collinear/T-junction configurations; per-coordinate jitter of
    /// ±0.4·POINT_MERGE / ±2·POINT_MERGE probes both sides of the on-segment
    /// tolerance (and both sides of grid cell boundaries); the scale factor
    /// varies the cell size across six orders of magnitude; rings of length
    /// 1–6 with repeats include degenerate and zero-length edges.
    #[test]
    fn property_grid_split_equals_reference() {
        use proptest::prelude::*;
        // 24 lattice points on a 4×3×2 grid — dense enough that random faces
        // share collinear runs and mid-edge vertices.
        let ring = proptest::collection::vec(0usize..24, 1..7);
        let mesh = proptest::collection::vec(ring, 0..14);
        let jitter = proptest::collection::vec(-2i8..=2, 72);
        let scale = prop_oneof![Just(0.001), Just(1.0), Just(1000.0)];
        proptest!(
            ProptestConfig::with_cases(512),
            |(faces in mesh, jit in jitter, s in scale)| {
                let off = |j: i8| {
                    f64::from(j) * if j.abs() == 1 { 0.4 } else { 1.0 } * tol::POINT_MERGE
                };
                let positions: Vec<Point3> = (0..24usize)
                    .map(|i| {
                        Point3::new(
                            (i % 4) as f64 * s + off(jit[3 * i]),
                            ((i / 4) % 3) as f64 * s + off(jit[3 * i + 1]),
                            (i / 12) as f64 * s + off(jit[3 * i + 2]),
                        )
                    })
                    .collect();
                let mats: Vec<u32> = (0..faces.len() as u32).collect();
                // Corner UVs on every face so spliced-in UV lerping is compared too.
                let uvs: Vec<Vec<[f64; 2]>> = faces
                    .iter()
                    .map(|f| {
                        f.iter()
                            .enumerate()
                            .map(|(k, &v)| [v as f64, k as f64])
                            .collect()
                    })
                    .collect();
                let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); faces.len()];
                prop_assert_eq!(
                    split_t_junctions(&faces, &mats, &uvs, &holes, &positions, tol::POINT_MERGE),
                    split_t_junctions_reference(&faces, &mats, &uvs, &holes, &positions, tol::POINT_MERGE)
                );
            }
        );
    }

    /// `drop_kernel_degenerate_faces` removes exactly the faces under the
    /// import floor, `Plane::from_polygon_import` (Newell normal below
    /// `tol::NORMALIZE_MIN_LENGTH`), keeping well-formed faces — so no face the
    /// kernel calls `DegenerateFace` ever reaches `from_polygons`.
    #[test]
    fn drop_kernel_degenerate_faces_matches_the_kernel_gate() {
        let positions = vec![
            // A well-formed triangle (2·area = 1, far above the floor).
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            // A near-degenerate sliver: base 1e-5, height 1e-8 → 2·area = 1e-13,
            // below NORMALIZE_MIN_LENGTH (1e-12), so Plane::from_polygon_import fails.
            Point3::new(0.0, 0.0, 1.0),
            Point3::new(1e-5, 0.0, 1.0),
            Point3::new(5e-6, 1e-8, 1.0),
        ];
        let faces = vec![vec![0usize, 1, 2], vec![3usize, 4, 5]];
        let mats = vec![7u32, 9u32];
        let uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(), Vec::new()];
        let holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(), Vec::new()];

        // The sliver really is kernel-degenerate; the good triangle is not.
        assert!(Plane::from_polygon_import(&[positions[0], positions[1], positions[2]]).is_ok());
        assert!(Plane::from_polygon_import(&[positions[3], positions[4], positions[5]]).is_err());

        let (out_faces, out_mats, _uvs, _holes) =
            drop_kernel_degenerate_faces(&faces, &mats, &uvs, &holes, &positions);
        assert_eq!(
            out_faces,
            vec![vec![0usize, 1, 2]],
            "only the sliver is dropped"
        );
        assert_eq!(
            out_mats,
            vec![7u32],
            "per-face payloads follow the surviving face"
        );
    }
}
