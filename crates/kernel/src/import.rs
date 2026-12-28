//! Import recipe IR and `Document::ingest`.
//!
//! `dae-import` (and future importers) parse external formats and emit an
//! `ImportScene` — a *recipe* of positions + face-index lists + dense material
//! indices — then call `Document::ingest` to materialise it into the document.
//!
//! Keeping construction in the kernel means:
//! - `FaceMaterial = Option<MaterialId>` is resolved after palette insertion.
//! - `from_polygons_with_materials` rejection/watertight tallying is automatic.
//! - The `DocAction::Imported` undo step wraps the whole import atomically.
//!
//! The recipe types carry no `serde` derives — they are in-memory only and do
//! **not** touch the file format (DEVELOPMENT.md rule).

use std::collections::{BTreeMap, BTreeSet};

use crate::attr::AttrDict;
use crate::camera::CameraState;
use crate::document::NodeId;
use crate::face_pieces::{Piece, cut_rings};
use crate::ids::{ComponentId, GroupId, InstanceId, MaterialId, ObjectId};
use crate::material::{Material, UvFrame};
use crate::math::{Plane, Point3};
use crate::scenes::{DisplayState, SectionPlaneState};
use crate::sketch::{CurveAnalytic, CurveGeom};
use crate::topo::SurfaceRef;
use crate::transform::Transform;

// ── Recipe IR ────────────────────────────────────────────────────────────────

/// One mesh recipe: deduplicated/welded positions + CCW polygon index lists,
/// plus per-face and base material as DENSE indices into `ImportScene::materials`
/// (`NO_MATERIAL` sentinel = none — reuse `crate::serialize::NO_MATERIAL`).
#[derive(Default)]
pub struct MeshRecipe {
    /// Source node/geometry id, used in diagnostics and `ImportReport`.
    pub name: String,
    /// Unique vertex positions (already in Hew world space: meters, Z-up).
    pub positions: Vec<Point3>,
    /// CCW-wound polygon index lists (from outside), indices into `positions`.
    pub faces: Vec<Vec<usize>>,
    /// Per-face dense material index, parallel to `faces`.
    /// `crate::serialize::NO_MATERIAL` means no material assigned.
    pub face_materials: Vec<u32>,
    /// Per-face affine UV frame, parallel to `faces` ( extension). `None`
    /// entries mean no frame was fitted for that face ( `world_size` fallback
    /// in the tessellator). Set by `dae-import` when TEXCOORD inputs are present.
    pub face_uv_frames: Vec<Option<UvFrame>>,
    /// Per-face inner-loop index lists (holes), parallel to `faces`. For face `i`,
    /// `face_holes[i]` is a list of hole loops (each a `Vec<usize>` of position
    /// indices). An empty entry means face `i` has no holes, which is the common
    /// case and preserves byte-identical behaviour with the no-holes path. Set by
    /// `dae-import` when COLLADA `<ph>`/`<h>` elements are present.
    pub face_holes: Vec<Vec<Vec<usize>>>,
    /// Dense material index for the object's base material, or `NO_MATERIAL`.
    pub base_material: u32,
    /// Tag paths decoded from `__HEWMETA__` (or `__HEWTAG__`) in the source
    /// node name. Root-first segment lists, e.g. `[["Structure","Roof"]]`.
    /// Set by `dae-import` (WS2); default empty until that workstream lands.
    pub tags: Vec<Vec<String>>,
    /// What the source says about the mesh beyond its faces (a `.skp`'s
    /// soft edges, welded arcs and curved surfaces) and the importer's key
    /// for it. Empty by default.
    pub extra: MeshExtra,
}

impl MeshRecipe {
    /// This recipe's Object, built the way [`crate::Document::ingest`]
    /// builds it ([`MeshRecipe::build_object_split`]), without the record
    /// of what the build split.
    pub(crate) fn build_object(
        &self,
        materials: &[crate::material::FaceMaterial],
    ) -> Result<crate::topo::Object, crate::error::TopologyError> {
        self.build_object_split(materials).map(|(obj, _)| obj)
    }

    /// This recipe's Object, built the way [`crate::Document::ingest`]
    /// builds it: the holes-aware import path at
    /// [`crate::tol::IMPORT_PLANE_DIST`], each face given the material at
    /// its index in `materials` (none past its end) and its UV frame from
    /// `face_uv_frames` (none past its end). When a face is past the
    /// planarity gate, the faces past it are split into flat pieces along
    /// their own points (no point moved or added), the new seams soft, and
    /// the mesh built from those; the returned [`BuiltSplit`] says what was
    /// split, for the import report (DEVELOPMENT.md rule 4). If the split
    /// mesh still does not build, the error is the split mesh's own, its
    /// face indices given as the recipe's faces; a face the split ran out
    /// of work allowance on is [`crate::TopologyError::SplitTooComplex`].
    ///
    /// Two loops of one face never share an edge
    /// ([`crate::TopologyError::EdgeWithinOneFace`]), so a hole running
    /// along its face's outer ring or beside another hole, on the same
    /// vertices, is settled first, and no way of settling it moves a point:
    ///
    /// - rings meeting along one unbroken run of edges, and nowhere else,
    ///   become one ring without that run: the same region. A vertex in no
    ///   loop any more is dropped;
    /// - a face its holes cut into pieces (a slot clean across it, or a hole
    ///   touching its outline at two points) becomes
    ///   one face per piece, each with the paint, texture placement and
    ///   surface of the face it was cut from: the same region again;
    /// - a face its holes cover is left out, so a mesh of nothing else is
    ///   [`crate::TopologyError::EmptyObject`];
    /// - any other such hole is built on coincident vertices of its own.
    ///   The whole mesh is, when it does not build with its rings joined, so
    ///   joining never costs a mesh, and errors name the recipe's own
    ///   faces and vertices.
    ///
    /// [`MeshRecipe::hole_repairs`] answers what was done, for an importer
    /// to report.
    pub(crate) fn build_object_split(
        &self,
        materials: &[crate::material::FaceMaterial],
    ) -> Result<(crate::topo::Object, BuiltSplit), crate::error::TopologyError> {
        let frames: Vec<Option<UvFrame>> = (0..self.faces.len())
            .map(|i| self.face_uv_frames.get(i).copied().flatten())
            .collect();
        if let Some(joined) = join_shared_hole_edges(&self.positions, &self.faces, &self.face_holes)
        {
            let mats: Vec<crate::material::FaceMaterial> = joined
                .origin
                .iter()
                .map(|&o| materials.get(o).copied().flatten())
                .collect();
            let kept_frames: Vec<Option<UvFrame>> =
                joined.origin.iter().map(|&o| frames[o]).collect();
            match build_split(
                &joined.positions,
                &joined.faces,
                &joined.holes,
                &mats,
                &kept_frames,
            ) {
                Ok((obj, mut built)) => {
                    built.origin = Some(match built.origin {
                        Some(origin) => origin.iter().map(|&i| joined.origin[i]).collect(),
                        None => joined.origin,
                    });
                    built.holes.joined = joined.joined;
                    built.holes.joined_in_cut_faces = joined.joined_in_cut_faces;
                    built.holes.faces_cut = joined.faces_cut;
                    built.holes.faces_left_out = joined.faces_left_out;
                    return Ok((obj, built));
                }
                Err(e @ crate::error::TopologyError::EmptyObject) => return Err(e),
                Err(_) => {}
            }
        }
        build_split(
            &self.positions,
            &self.faces,
            &self.face_holes,
            materials,
            &frames,
        )
    }

    /// What the build does to holes running along another ring of their face
    /// ([`HoleRepairs`]), for an importer to report (DEVELOPMENT.md rule 4):
    /// nothing for a mesh with none, and for one that does not build, which
    /// [`ImportReport::skipped`] names. Builds the mesh only when some face
    /// has such a hole.
    pub fn hole_repairs(&self) -> HoleRepairs {
        let shared = self
            .faces
            .iter()
            .zip(&self.face_holes)
            .any(|(face, holes)| shares_a_hole_edge(face, holes) || holes_cut_face(face, holes));
        if !shared {
            return HoleRepairs::default();
        }
        self.build_object_split(&[])
            .map(|(_, built)| built.holes)
            .unwrap_or_default()
    }

    /// Whether [`crate::Document::ingest`] would build this mesh, answered
    /// without a document: `Ok` when it would, else the typed error it
    /// would skip the mesh with (an [`ImportReport::skipped`] entry's
    /// reason is that error's text). The check builds the mesh through the
    /// very path `ingest` takes; materials take no part in whether a mesh
    /// builds, so none are resolved. A host that must place a recipe whole
    /// or not at all checks it first, so a refusal changes nothing.
    pub fn check_builds(&self) -> Result<(), crate::error::TopologyError> {
        self.build_object(&[]).map(|_| ())
    }
}

/// The build of [`MeshRecipe::build_object_split`] once holes that join a
/// ring of their face have: every face past the planarity gate split flat.
fn build_split(
    positions: &[Point3],
    faces: &[Vec<usize>],
    holes: &[Vec<Vec<usize>>],
    materials: &[crate::material::FaceMaterial],
    frames: &[Option<UvFrame>],
) -> Result<(crate::topo::Object, BuiltSplit), crate::error::TopologyError> {
    let err = match build_faces(positions, faces, holes, materials, frames) {
        Ok((obj, parted)) => return Ok((obj, BuiltSplit::parted(parted))),
        Err(e @ crate::error::TopologyError::NonPlanarFace { .. }) => e,
        Err(e) => return Err(e),
    };
    let outcome = crate::build::split_warped_import_faces(positions, faces, holes);
    // Why a warped face is still not flat, whichever face the builder
    // stops on: if any face was left for a geometric reason, the first
    // such (a larger allowance would not open the mesh); only when
    // every face left was left for want of work allowance, too complex
    // to split. So the answer does not depend on which other faces
    // happened to split.
    let not_flat = {
        let geometric = outcome
            .unsplit
            .iter()
            .copied()
            .find(|f| !outcome.too_complex.contains(f));
        let budget = outcome.too_complex.first().copied();
        move |fallback: crate::error::TopologyError| match (geometric, budget) {
            (Some(face), _) => crate::error::TopologyError::NonPlanarFace { face },
            (None, Some(face)) => crate::error::TopologyError::SplitTooComplex { face },
            (None, None) => fallback,
        }
    };
    let Some(split) = outcome.split else {
        return Err(not_flat(err));
    };
    let mats: Vec<crate::material::FaceMaterial> = split
        .origin
        .iter()
        .map(|&o| materials.get(o).copied().flatten())
        .collect();
    let split_frames: Vec<Option<UvFrame>> = split.origin.iter().map(|&o| frames[o]).collect();
    let (mut obj, parted) =
        build_faces(positions, &split.faces, &split.holes, &mats, &split_frames).map_err(|e| {
            // The split mesh's own error, its face indices taken back to
            // the recipe's faces (vertex indices are the recipe's already).
            use crate::error::TopologyError as E;
            let src = |face: usize| split.origin.get(face).copied().unwrap_or(face);
            match e {
                E::InvalidVertexIndex { face, index } => E::InvalidVertexIndex {
                    face: src(face),
                    index,
                },
                E::DegenerateFace { face } => E::DegenerateFace { face: src(face) },
                E::NonPlanarFace { face } => not_flat(E::NonPlanarFace { face: src(face) }),
                E::OverlappingHoles { face, hole, other } => E::OverlappingHoles {
                    face: src(face),
                    hole,
                    other,
                },
                e => e,
            }
        })?;
    let seams = MeshExtra {
        soft_edges: split
            .diagonals
            .iter()
            .map(|&[a, b]| [positions[a], positions[b]])
            .collect(),
        ..MeshExtra::default()
    };
    // Only seams are claimed here, which `native` does not affect.
    obj.adopt_import_claims(&seams, false);
    Ok((
        obj,
        BuiltSplit {
            faces_split: split.split,
            origin: Some(split.origin),
            ..BuiltSplit::parted(parted)
        },
    ))
}

/// [`crate::topo::Object::from_polygons_with_holes_import`], for faces whose
/// own loops may share an edge ([`part_shared_hole_edges`]). Also returns how
/// many holes were built on vertices of their own.
fn build_faces(
    positions: &[Point3],
    faces: &[Vec<usize>],
    holes: &[Vec<Vec<usize>>],
    materials: &[crate::material::FaceMaterial],
    frames: &[Option<UvFrame>],
) -> Result<(crate::topo::Object, usize), crate::error::TopologyError> {
    use crate::error::TopologyError as E;
    let build = crate::topo::Object::from_polygons_with_holes_import;
    let Some(parted) = part_shared_hole_edges(positions, faces, holes) else {
        return build(positions, faces, holes, materials, frames).map(|obj| (obj, 0));
    };
    // An error names the vertex a copy was made of.
    let source = |v: usize| match v.checked_sub(positions.len()) {
        Some(copy) => parted.copied[copy],
        None => v,
    };
    match build(&parted.positions, faces, &parted.holes, materials, frames) {
        Ok(obj) => Ok((obj, parted.count)),
        Err(E::NonManifoldEdge { from, to }) => Err(E::NonManifoldEdge {
            from: source(from),
            to: source(to),
        }),
        Err(e) => Err(e),
    }
}

/// The directed edges of a ring.
fn ring_edges(ring: &[usize]) -> impl Iterator<Item = (usize, usize)> + '_ {
    (0..ring.len()).map(|k| (ring[k], ring[(k + 1) % ring.len()]))
}

/// Whether some hole of a face runs back along an edge of its outer ring or
/// of another of its holes.
fn shares_a_hole_edge(face: &[usize], holes: &[Vec<usize>]) -> bool {
    if holes.is_empty() {
        return false;
    }
    let mut seen: BTreeSet<(usize, usize)> = ring_edges(face).collect();
    holes.iter().any(|hole| {
        let shared = ring_edges(hole).any(|(a, b)| seen.contains(&(b, a)));
        seen.extend(ring_edges(hole));
        shared
    })
}

/// Whether the holes of a face cut it into pieces: its rings, joined where
/// they share a vertex, close a chain (a hole that meets the outer ring in two
/// places, two holes that meet each other in two, a row of holes from one side
/// to another).
fn holes_cut_face(face: &[usize], holes: &[Vec<usize>]) -> bool {
    fn root(joined: &[usize], mut r: usize) -> usize {
        while joined[r] != r {
            r = joined[r];
        }
        r
    }
    if holes.is_empty() {
        return false;
    }
    let mut joined: Vec<usize> = (0..=holes.len()).collect();
    let mut first: BTreeMap<usize, usize> = face.iter().map(|&v| (v, 0)).collect();
    for (r, hole) in holes.iter().enumerate().map(|(r, hole)| (r + 1, hole)) {
        for &v in hole {
            let met = *first.entry(v).or_insert(r);
            if met == r {
                continue;
            }
            let (a, b) = (root(&joined, met), root(&joined, r));
            if a == b {
                return true;
            }
            // Later rings under earlier ones; each ring joins from its own
            // root, so a chain stays as short as the row of holes it is.
            joined[a.max(b)] = a.min(b);
        }
    }
    false
}

/// Whether every ring names vertices the mesh has. One that does not is left
/// to the builder, which refuses it
/// ([`crate::TopologyError::InvalidVertexIndex`]).
fn indices_in_range(positions: &[Point3], faces: &[Vec<usize>], holes: &[Vec<Vec<usize>>]) -> bool {
    faces
        .iter()
        .chain(holes.iter().flatten())
        .flatten()
        .all(|&i| i < positions.len())
}

/// A mesh with the holes of [`part_shared_hole_edges`] on vertices of their
/// own.
struct Parted {
    /// The mesh's positions, then the copies.
    positions: Vec<Point3>,
    holes: Vec<Vec<Vec<usize>>>,
    /// The vertex each copy was made of.
    copied: Vec<usize>,
    /// Holes given copies.
    count: usize,
}

/// The mesh with every hole edge that runs back along an edge of an earlier
/// loop of its own face moved onto a coincident copy of one end; `None` when
/// there is none. An edge run the same way twice is left to the builder, which
/// refuses it ([`crate::TopologyError::NonManifoldEdge`]).
fn part_shared_hole_edges(
    positions: &[Point3],
    faces: &[Vec<usize>],
    holes: &[Vec<Vec<usize>>],
) -> Option<Parted> {
    if !faces
        .iter()
        .zip(holes)
        .any(|(face, holes)| shares_a_hole_edge(face, holes))
        || !indices_in_range(positions, faces, holes)
    {
        return None;
    }
    let mut out = Parted {
        positions: positions.to_vec(),
        holes: holes.to_vec(),
        copied: Vec::new(),
        count: 0,
    };
    for (face, face_holes) in faces.iter().zip(&mut out.holes) {
        if face_holes.is_empty() {
            continue;
        }
        let mut seen: BTreeSet<(usize, usize)> = ring_edges(face).collect();
        for ring in face_holes {
            let mut moved = false;
            for k in 0..ring.len() {
                let next = (k + 1) % ring.len();
                let (a, b) = (ring[k], ring[next]);
                if !seen.contains(&(b, a)) {
                    continue;
                }
                ring[next] = out.positions.len();
                out.positions.push(positions[b]);
                out.copied.push(b);
                moved = true;
            }
            seen.extend(ring_edges(ring));
            out.count += usize::from(moved);
        }
    }
    Some(out)
}

/// A mesh with the rings of [`join_shared_hole_edges`] joined.
struct Joined {
    positions: Vec<Point3>,
    faces: Vec<Vec<usize>>,
    holes: Vec<Vec<Vec<usize>>>,
    /// The recipe face each face is.
    origin: Vec<usize>,
    /// Holes joined to another ring.
    joined: usize,
    /// Of `joined`, those of the faces in `faces_cut`.
    joined_in_cut_faces: usize,
    /// Faces cut into pieces by their holes.
    faces_cut: usize,
    /// Faces left out, their holes covering them.
    faces_left_out: usize,
}

/// The mesh with every hole that meets its face's outer ring, or another hole,
/// along one unbroken run of edges joined to it, every face its holes cut into
/// pieces as one face per piece, and without the faces their holes cover;
/// `None` when there is none of these. The region of every face is what
/// it was: no point moves, and a vertex only such a run or face used is
/// dropped. A face whose holes leave it or overlap has no such region and is
/// left as it is, to the builder.
fn join_shared_hole_edges(
    positions: &[Point3],
    faces: &[Vec<usize>],
    holes: &[Vec<Vec<usize>>],
) -> Option<Joined> {
    let shared: Vec<usize> = faces
        .iter()
        .zip(holes)
        .enumerate()
        .filter(|(_, (face, holes))| shares_a_hole_edge(face, holes) || holes_cut_face(face, holes))
        .map(|(i, _)| i)
        .collect();
    if shared.is_empty() || !indices_in_range(positions, faces, holes) {
        return None;
    }
    let mut joined = 0;
    let mut joined_in_cut_faces = 0;
    let mut faces_cut = 0;
    let mut corners = JOIN_CORNERS;
    let mut settled: BTreeMap<usize, FaceRings> = BTreeMap::new();
    for i in shared {
        match join_face_rings(positions, &faces[i], &holes[i], &mut corners) {
            FaceRings::Kept => {}
            rings => {
                if let FaceRings::Joined(pieces) = &rings {
                    let left: usize = pieces.iter().map(|p| p.holes.len()).sum();
                    let gone = holes[i].len().saturating_sub(left);
                    joined += gone;
                    if pieces.len() > 1 {
                        faces_cut += 1;
                        joined_in_cut_faces += gone;
                    }
                }
                settled.insert(i, rings);
            }
        }
    }
    if settled.is_empty() {
        return None;
    }

    let mut out = Joined {
        positions: Vec::new(),
        faces: Vec::with_capacity(faces.len()),
        holes: Vec::with_capacity(faces.len()),
        origin: Vec::with_capacity(faces.len()),
        joined,
        joined_in_cut_faces,
        faces_cut,
        faces_left_out: 0,
    };
    for (i, face) in faces.iter().enumerate() {
        let pieces = match settled.remove(&i) {
            Some(FaceRings::Covered) => {
                out.faces_left_out += 1;
                continue;
            }
            Some(FaceRings::Joined(pieces)) => pieces,
            Some(FaceRings::Kept) | None => vec![Piece {
                outer: face.clone(),
                holes: holes.get(i).cloned().unwrap_or_default(),
            }],
        };
        for piece in pieces {
            out.faces.push(piece.outer);
            out.holes.push(piece.holes);
            out.origin.push(i);
        }
    }

    // Drop the vertices this left in no loop. One the recipe itself uses
    // nowhere stays, for the builder to refuse.
    let used = |faces: &[Vec<usize>], holes: &[Vec<Vec<usize>>]| {
        let mut used = vec![false; positions.len()];
        for &v in faces.iter().chain(holes.iter().flatten()).flatten() {
            used[v] = true;
        }
        used
    };
    let (before, after) = (used(faces, holes), used(&out.faces, &out.holes));
    let mut renumbered = vec![0; positions.len()];
    for (v, &p) in positions.iter().enumerate() {
        renumbered[v] = out.positions.len();
        if after[v] || !before[v] {
            out.positions.push(p);
        }
    }
    for v in out
        .faces
        .iter_mut()
        .chain(out.holes.iter_mut().flatten())
        .flatten()
    {
        *v = renumbered[*v];
    }
    Some(out)
}

/// How many corners [`join_face_rings`] may walk for one mesh. Each join walks
/// two whole rings, so thousands of holes along one long ring would take
/// minutes; past this the rest are left to [`part_shared_hole_edges`].
const JOIN_CORNERS: usize = 2_000_000;

/// What [`join_face_rings`] made of one face.
enum FaceRings {
    /// No two of its rings join.
    Kept,
    /// Its rings with those that join joined: one piece, or the several its
    /// holes cut it into.
    Joined(Vec<Piece>),
    /// Its holes leave nothing of it.
    Covered,
}

/// Join the rings of one face wherever two meet along one unbroken run of
/// edges ([`join_rings`]), until none do or `corners` are walked. Rings that
/// then still meet in a closed chain ([`holes_cut_face`]) cut the face into
/// pieces, which [`cut_rings`] traces.
fn join_face_rings(
    positions: &[Point3],
    face: &[usize],
    holes: &[Vec<usize>],
    corners: &mut usize,
) -> FaceRings {
    let ring = |ids: &[usize]| -> Vec<Point3> { ids.iter().map(|&i| positions[i]).collect() };
    let outer = ring(face);
    let hole_rings: Vec<Vec<Point3>> = holes.iter().map(|h| ring(h)).collect();
    if hole_rings.iter().any(|h| h.len() < 3) {
        return FaceRings::Kept;
    }
    let Ok(plane) = Plane::from_polygon_import(&outer) else {
        return FaceRings::Kept;
    };
    // The region is the outer ring's less each hole's only when every hole
    // is wound against the outer ring, lies in it, and is clear of the rest.
    let normal = plane.normal();
    let index = imported_ring_index(&outer, normal);
    let areas: Vec<f64> = hole_rings
        .iter()
        .map(|h| ring_newell(h).dot(normal) / 2.0)
        .collect();
    if areas.iter().any(|&a| a >= 0.0)
        || hole_rings.iter().any(|h| hole_leaves_ring(&index, h))
        || first_overlapping_holes(&hole_rings, normal).is_some()
    {
        return FaceRings::Kept;
    }
    // Nothing is left when what is would be a strip narrower than two points
    // can be apart.
    let left = ring_newell(&outer).dot(normal) / 2.0 + areas.iter().sum::<f64>();
    let length = ring_length(&outer) + hole_rings.iter().map(|h| ring_length(h)).sum::<f64>();
    if left <= length * crate::tol::POINT_MERGE {
        return FaceRings::Covered;
    }

    // Ring 0 is the outer one. A pair can only start to join when one of the
    // two changes, so a ring is looked at again only then.
    let mut rings: Vec<Option<Vec<usize>>> = std::iter::once(face)
        .chain(holes.iter().map(Vec::as_slice))
        .map(|r| Some(r.to_vec()))
        .collect();
    let mut ring_of: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for (r, ids) in rings.iter().enumerate() {
        ring_of.extend(ring_edges(ids.as_deref().unwrap_or_default()).map(|e| (e, r)));
    }
    let mut queue: std::collections::VecDeque<usize> = (0..rings.len()).collect();
    let mut any = false;
    while let Some(r) = queue.pop_front() {
        let Some(ids) = &rings[r] else { continue };
        // The shortest first, so a row of holes joins in pairs rather than one
        // by one to an ever longer ring.
        let beside: BTreeSet<(usize, usize)> = ring_edges(ids)
            .filter_map(|(a, b)| ring_of.get(&(b, a)).copied())
            .filter(|&other| other != r)
            .map(|other| (rings[other].as_ref().map_or(0, Vec::len), other))
            .collect();
        let found = beside.into_iter().find_map(|(_, other)| {
            let (keep, gone) = (r.min(other), r.max(other));
            let (a, b) = (rings[keep].as_deref()?, rings[gone].as_deref()?);
            *corners = corners.checked_sub(a.len() + b.len())?;
            let ring = join_rings(a, b)?;
            Some((keep, gone, ring))
        });
        let Some((keep, gone, ring)) = found else {
            continue;
        };
        for e in [keep, gone]
            .iter()
            .flat_map(|&i| ring_edges(rings[i].as_deref().unwrap_or_default()))
        {
            ring_of.remove(&e);
        }
        ring_of.extend(ring_edges(&ring).map(|e| (e, keep)));
        rings[keep] = Some(ring);
        rings[gone] = None;
        queue.push_back(keep);
        any = true;
    }
    let mut rings = rings.into_iter();
    let Some(outer) = rings.next().flatten() else {
        return FaceRings::Kept;
    };
    let holes: Vec<Vec<usize>> = rings.flatten().collect();
    if *corners > 0 && holes_cut_face(&outer, &holes) {
        // The face's own points alone, so a mesh of many such faces does not
        // project every point for each.
        let mut ids: Vec<usize> = holes.iter().flatten().chain(&outer).copied().collect();
        ids.sort_unstable();
        ids.dedup();
        let (u, v) = crate::triangulate::plane_basis(normal);
        let flat: Vec<[f64; 2]> = ids
            .iter()
            .map(|&i| positions[i].to_vec())
            .map(|p| [p.dot(u), p.dot(v)])
            .collect();
        let local = |ring: &Vec<usize>| -> Vec<usize> {
            ring.iter()
                .filter_map(|v| ids.binary_search(v).ok())
                .collect()
        };
        let rings: Vec<Vec<usize>> = std::iter::once(&outer).chain(&holes).map(local).collect();
        if let Some(pieces) = cut_rings(&flat, &rings, corners) {
            let back = |ring: Vec<usize>| ring.into_iter().map(|i| ids[i]).collect();
            return FaceRings::Joined(
                pieces
                    .into_iter()
                    .map(|p| Piece {
                        outer: back(p.outer),
                        holes: p.holes.into_iter().map(back).collect(),
                    })
                    .collect(),
            );
        }
    }
    if any {
        FaceRings::Joined(vec![Piece { outer, holes }])
    } else {
        FaceRings::Kept
    }
}

/// Two rings that meet along one unbroken run of edges, run opposite ways, and
/// at no other vertex, as one ring without that run; `None` for any other two.
fn join_rings(a: &[usize], b: &[usize]) -> Option<Vec<usize>> {
    let at: BTreeMap<usize, usize> = b.iter().enumerate().map(|(k, &v)| (v, k)).collect();
    if at.len() != b.len() || a.iter().collect::<BTreeSet<_>>().len() != a.len() {
        return None;
    }
    // Whether `b` runs back along the edge of `a` from `a[k]`.
    let shared: Vec<bool> = ring_edges(a)
        .map(|(p, q)| match (at.get(&p), at.get(&q)) {
            (Some(&p), Some(&q)) => (q + 1) % b.len() == p,
            _ => false,
        })
        .collect();
    let edges = shared.iter().filter(|&&s| s).count();
    let common = a.iter().filter(|v| at.contains_key(v)).count();
    // A run of `edges` edges has one vertex more; a second run, or a vertex
    // met on its own, adds to that.
    if edges == 0 || common != edges + 1 {
        return None;
    }
    let n = a.len();
    // `a` from the run's end round to its start, then `b` between the two.
    let end = (0..n).find(|&k| !shared[k] && shared[(k + n - 1) % n])?;
    let start = (end + n - edges) % n;
    let mut ring: Vec<usize> = (0..=n - edges).map(|k| a[(end + k) % n]).collect();
    let from = at[&a[start]];
    ring.extend((1..b.len() - edges).map(|k| b[(from + k) % b.len()]));
    Some(ring)
}

/// What the build did to the holes of a mesh that run along another ring of
/// their face ([`MeshRecipe::hole_repairs`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HoleRepairs {
    /// Holes joined to the ring they run along: the region is the same, and
    /// the line between the two is gone.
    pub joined: usize,
    /// Holes built on coincident vertices of their own: the shape is open
    /// there.
    pub parted: usize,
    /// Of `joined`, the holes of the faces in `faces_cut`: a report of both
    /// counts leaves these out of the first.
    pub joined_in_cut_faces: usize,
    /// Faces their holes cut into pieces, each piece now a face of its own.
    pub faces_cut: usize,
    /// Faces left out, their holes covering them.
    pub faces_left_out: usize,
}

/// What [`MeshRecipe::build_object_split`] split to build a mesh.
#[derive(Debug, Clone, Default)]
pub(crate) struct BuiltSplit {
    /// Recipe faces split into flat pieces.
    pub faces_split: usize,
    /// For each built face, the recipe face it came from; `None` when the
    /// built faces are the recipe's, one for one.
    pub origin: Option<Vec<usize>>,
    /// What was done to holes running along another ring of their face.
    pub holes: HoleRepairs,
}

impl BuiltSplit {
    /// A build that did nothing but part `parted` holes.
    fn parted(parted: usize) -> Self {
        BuiltSplit {
            holes: HoleRepairs {
                parted,
                ..HoleRepairs::default()
            },
            ..BuiltSplit::default()
        }
    }
}

/// The first pair `(i, j)`, `i < j`, of one face's hole rings that overlap
/// (the rule of [`crate::TopologyError::HolesOverlap`]: a proper crossing,
/// a point of one strictly inside the other, or one outline traced twice),
/// or `None`. `normal` is the face's unit normal. A ring of fewer than
/// three points overlaps nothing (the builder refuses it as
/// [`crate::TopologyError::DegenerateFace`]). The import builder
/// refuses such a face ([`crate::TopologyError::OverlappingHoles`]); an
/// importer asks first, to resolve it loudly instead of losing the mesh.
pub fn first_overlapping_holes(
    holes: &[Vec<Point3>],
    normal: crate::math::Vec3,
) -> Option<(usize, usize)> {
    crate::geom2d::first_overlapping_holes(holes, normal)
}

/// Whether every vertex of ring `a` lies within `tol` of ring `b`'s
/// boundary, and every vertex of `b` within `tol` of `a`'s. Two holes of
/// one face that do are one hole drawn twice, whatever their side counts:
/// they cover the same opening to within `tol`. An outer ring and its hole
/// need more ([`rings_trace_each_other`]), since the face between them may
/// be real.
pub fn rings_lie_on_each_other(a: &[Point3], b: &[Point3], tol: f64) -> bool {
    let on = |p: Point3, ring: &[Point3]| {
        let n = ring.len();
        (0..n).any(|i| crate::geom2d::point_near_segment(p, ring[i], ring[(i + 1) % n], tol))
    };
    !a.is_empty() && !b.is_empty() && a.iter().all(|&p| on(p, b)) && b.iter().all(|&p| on(p, a))
}

/// Whether an imported face's hole ring `hole` leaves its outer ring
/// `outer` (`normal` is the face's unit normal): the containment rule
/// `validate` holds an imported Object's faces to
/// ([`crate::TopologyError::HoleOutsideFace`]), with an imported Object's
/// planarity tolerance ([`crate::tol::IMPORT_PLANE_DIST`]) as the graze.
/// A face for which this is true cannot be built; an importer asks first.
pub fn hole_leaves_imported_face(
    outer: &[Point3],
    hole: &[Point3],
    normal: crate::math::Vec3,
) -> bool {
    hole_leaves_ring(&imported_ring_index(outer, normal), hole)
}

/// How far a hole may graze past an imported face's outer ring.
const HOLE_GRAZE: f64 = crate::tol::IMPORT_PLANE_DIST.max(crate::tol::POINT_MERGE);

/// An imported face's outer ring, to hold its holes to
/// ([`hole_leaves_ring`]).
fn imported_ring_index(
    outer: &[Point3],
    normal: crate::math::Vec3,
) -> crate::geom2d::RingIndex<'_> {
    crate::geom2d::RingIndex::new(outer, normal, HOLE_GRAZE)
}

/// [`hole_leaves_imported_face`] for a ring indexed once for all its holes.
fn hole_leaves_ring(index: &crate::geom2d::RingIndex, hole: &[Point3]) -> bool {
    let any_inside = hole.iter().any(|&p| index.inside(p) || index.on_ring(p));
    !any_inside || index.hole_leaves(hole, HOLE_GRAZE, true)
}

/// Whether rings `a` and `b` are one outline drawn twice, a hair apart:
/// they lie on each other within `tol` ([`rings_lie_on_each_other`]), and
/// the two enclose the same area.
///
/// Vertices on each other's boundary alone are not enough: a ring that
/// shares another's corners but turns back along one of its edges, or a
/// frame narrower than `tol`, covers real area between the rings. The
/// areas agree when they differ by no more than a strip
/// [`crate::tol::MAKING`] wide along the longer ring (a difference below
/// that is never a reason to tell two outlines apart), plus a relative
/// allowance for rounding.
pub fn rings_trace_each_other(a: &[Point3], b: &[Point3], tol: f64) -> bool {
    if !rings_lie_on_each_other(a, b, tol) {
        return false;
    }
    let (area_a, len_a) = ring_area_and_length(a);
    let (area_b, len_b) = ring_area_and_length(b);
    let band = len_a.max(len_b) * crate::tol::MAKING + 1e-9 * area_a.max(area_b);
    (area_a - area_b).abs() <= band
}

/// The area a closed planar ring encloses (the length of its Newell
/// vector over two, so either winding gives the same value) and its
/// perimeter.
fn ring_area_and_length(ring: &[Point3]) -> (f64, f64) {
    (ring_newell(ring).length() / 2.0, ring_length(ring))
}

/// A closed ring's Newell vector: along its normal, twice its area long.
fn ring_newell(ring: &[Point3]) -> crate::math::Vec3 {
    let n = ring.len();
    let o = ring[0];
    (0..n).fold(crate::math::Vec3::new(0.0, 0.0, 0.0), |sum, i| {
        sum + (ring[i] - o).cross(ring[(i + 1) % n] - o)
    })
}

/// A closed ring's perimeter.
fn ring_length(ring: &[Point3]) -> f64 {
    let n = ring.len();
    (0..n).map(|i| (ring[(i + 1) % n] - ring[i]).length()).sum()
}

/// Source claims about a mesh's edges and faces, applied by `ingest` to the
/// built Object wherever they hold — claims are metadata, never geometry,
/// so one the built Object contradicts is dropped (the map-or-drop
/// contract of [`SurfaceRef`] and [`crate::topo::Edge::curve`]), never
/// forced. Positions name edges, since healing may renumber vertices; an
/// endpoint matches the built vertex within the Object's planarity
/// tolerance.
#[derive(Debug, Clone, Default)]
pub struct MeshExtra {
    /// The importer's identity for this mesh's Object (see
    /// [`ImportNode::Group::key`]); reported back in [`ImportReport::keys`].
    pub key: Option<u64>,
    /// Edges drawn soft in the source: the seams of a curved surface.
    /// Applied to interior edges only (a soft edge has two faces).
    pub soft_edges: Vec<[Point3; 2]>,
    /// Edges that are chords of a circle (a welded arc in the source).
    pub edge_curves: Vec<([Point3; 2], CurveGeom)>,
    /// Curved surfaces the mesh's faces may be facets of: each face whose
    /// plane and vertices fit one becomes its chord facet.
    pub surfaces: Vec<SurfaceRef>,
    /// USER-hidden in the source (a hidden `.skp` group standing for one
    /// solid): imported, registered hidden-by-default, never dropped.
    pub hidden: bool,
    /// Per-face dense back paint, parallel to [`MeshRecipe::faces`]
    /// (`NO_MATERIAL` for none; empty for a mesh with none): a `.skp`
    /// face painted on its back (see [`crate::topo::Face::back_material`]).
    pub face_back_materials: Vec<u32>,
    /// Locked in the source (a locked `.skp` group standing for one
    /// solid): the Object is built locked ([`crate::Document::node_locked`]).
    pub locked: bool,
    /// In a native import ([`ImportSceneExtra::native`]: a `.skp` Hew
    /// wrote), the mesh is still a foreign file's solid the user had not
    /// drawn on when Hew saved it, and its Object is marked imported again
    /// ([`crate::Document::object_is_imported`]). A foreign import marks
    /// every Object whatever this says.
    pub imported: bool,
    /// Whether the mesh is geometry Hew built and wrote itself, which
    /// decides the bound its circle claims are held to: the validator's
    /// own for Hew's, that less a margin for every other (see
    /// `Object::adopt_import_claims`). `None` takes the import's
    /// ([`ImportSceneExtra::native`]); an importer that knows its runs
    /// apart says so per mesh (`skp-import`: a run a save back carried
    /// from a foreign file is not Hew's, in a file Hew wrote).
    pub native: Option<bool>,
}

/// A drawn, unextruded sketch carried by an import: one planar set of
/// segments, with its welded curves.
#[derive(Debug, Clone)]
pub struct ImportSketch {
    /// The sketch plane (world frame, or the owning definition's frame).
    pub plane: Plane,
    /// Dense index into [`ImportScene::defs`] of the owning definition;
    /// `None` for a world sketch.
    pub def: Option<usize>,
    /// The key ([`ImportNode::Group::key`]) of the group the sketch is
    /// drawn in (a `.skp` group of edges), `None` for one in no group. The
    /// group must lie in the sketch's frame (`def`); one that does not is
    /// ignored and the sketch stays free. A key that names no such group
    /// but an Object of the sketch's frame ([`MeshExtra::key`]) with a face
    /// on the sketch's plane makes the sketch that Object's own drawing
    /// ([`crate::Document::sketch_owner_object`]).
    pub group: Option<u64>,
    /// Segment endpoints, in drawing order. Each must lie on `plane`.
    pub segments: Vec<[Point3; 2]>,
    /// Welded curves: the segment indices of each chain, and the circle it
    /// was drawn from when it has one.
    pub curves: Vec<(Vec<usize>, Option<CurveAnalytic>)>,
    /// The outer rings of the faces the source drew on these segments (a
    /// `.skp` Hew wrote holds each filled region as a face on its edges).
    /// A closed region whose outer ring coincides with one of them — the
    /// same corners within [`tol::POINT_MERGE`](crate::tol::POINT_MERGE),
    /// from any start, in either direction — keeps its face; every other
    /// region is a loop of edges alone ([`crate::SketchRegion::faceless`]).
    /// A ring matching no region changes nothing. Empty for bare edges,
    /// the drawing a foreign file brings (its faces arrive as solids).
    pub filled: Vec<Vec<Point3>>,
    /// Tag paths the sketch carries (a `.skp` edge's layer), root-first:
    /// it is not shown while one of them, or a tag above one, is hidden.
    /// Empty for none. An import declares the tags it uses
    /// ([`ImportScene::tags`]).
    pub tags: Vec<Vec<String>>,
    /// In a native import ([`ImportSceneExtra::native`]: a `.skp` Hew
    /// wrote), the sketch is still a foreign file's drawing the user had
    /// not drawn in when Hew saved it, and is marked imported again
    /// ([`crate::Sketch::imported`]). A foreign import marks every sketch
    /// whatever this says.
    pub imported: bool,
}

/// What an imported attribute dictionary hangs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportAttrTarget {
    /// The document itself.
    Document,
    /// Every node built from the import node with this key.
    Node(u64),
    /// A definition, by dense index into [`ImportScene::defs`].
    Def(usize),
    /// A palette material, by dense index into [`ImportScene::materials`].
    Material(usize),
    /// A declared tag, by path.
    Tag(Vec<String>),
}

/// The parts of an import beyond the node tree: sketches and attribute
/// dictionaries. Empty by default.
#[derive(Debug, Clone, Default)]
pub struct ImportSceneExtra {
    /// Drawn sketches, created inside the import's undo step.
    pub sketches: Vec<ImportSketch>,
    /// Attribute dictionaries to set, in order (a later one for the same
    /// target replaces an earlier one's namespaces of the same name).
    pub attrs: Vec<(ImportAttrTarget, AttrDict)>,
    /// Dimensions and leader texts, with free anchors (an import cannot
    /// name nodes it is still building). Created inside the import's undo
    /// step.
    pub annotations: Vec<crate::annotation::Annotation>,
    /// Each annotation's tag paths, parallel to `annotations` (empty, or
    /// short, for none).
    pub annotation_tags: Vec<Vec<Vec<String>>>,
    /// The import is Hew's own work, not a foreign file's: a `.skp` Hew
    /// wrote (its `hew` dictionary says so) or a picture Hew placed. Its
    /// objects and sketches are the user's, so it marks imported only the
    /// ones its recipes say still are ([`MeshExtra::imported`],
    /// [`ImportSketch::imported`]). `false` (the default) for a foreign
    /// file: every object and sketch it builds is marked
    /// ([`crate::Document::object_is_imported`], [`crate::Sketch::imported`])
    /// until the user draws on it.
    pub native: bool,
}

/// A shared definition recipe: a subtree in definition-local coords.
pub struct DefRecipe {
    /// Source name for the definition (e.g. a SketchUp component name), used as
    /// the display name for its instances. `None` falls back to a positional
    /// label in the UI.
    pub name: Option<String>,
    /// The definition's member subtree. Meshes and groups build
    /// definition-owned content; an [`ImportNode::Instance`] member nests
    /// another definition (its `def` index must not reach this definition
    /// back through the recipe graph — `ingest` refuses cyclic scenes with a
    /// typed error, never repairs them).
    pub children: Vec<ImportNode>,
    /// The definition is built locked. A lock belongs to the shared shape,
    /// so every placement of it is locked; an importer whose source locks
    /// one copy at a time decides how its copies combine (`skp-import`:
    /// any locked copy locks the shape). A linked set's root member never
    /// carries a lock of its own: `ingest` hoists one onto the definition.
    pub locked: bool,
}

impl DefRecipe {
    /// A flat, meshes-only definition — the shape every pre-nesting importer
    /// emits.
    pub fn from_meshes(name: Option<String>, meshes: Vec<MeshRecipe>) -> Self {
        DefRecipe {
            name,
            children: meshes.into_iter().map(ImportNode::Mesh).collect(),
            locked: false,
        }
    }

    /// Every mesh recipe in this definition's own subtree, depth-first —
    /// groups descended, nested `Instance` members NOT followed (their
    /// meshes belong to the referenced definition). Diagnostics and tests
    /// inspect definitions through this.
    pub fn mesh_recipes(&self) -> impl Iterator<Item = &MeshRecipe> {
        // Depth-first in document order, on an explicit stack of open
        // groups: depth is bounded by memory, not by the call stack.
        let mut out = Vec::new();
        let mut stack = vec![self.children.iter()];
        while let Some(top) = stack.last_mut() {
            match top.next() {
                None => {
                    stack.pop();
                }
                Some(ImportNode::Mesh(m)) => out.push(m),
                Some(ImportNode::Group { children, .. }) => stack.push(children.iter()),
                Some(ImportNode::Instance { .. }) => {}
            }
        }
        out.into_iter()
    }
}

/// A node in the imported scene tree.
///
/// Dropping a tree walks it on the heap: a hierarchy nested a hundred
/// thousand levels deep drops without recursing.
pub enum ImportNode {
    /// A mesh that becomes a world-space `Object`.
    Mesh(MeshRecipe),
    /// A non-destructive container (becomes a `Group`).
    Group {
        /// Display name for the group.
        name: String,
        /// Child nodes of this group.
        children: Vec<ImportNode>,
        /// Tag paths for this group node (from `__HEWMETA__` decode, WS2).
        tags: Vec<Vec<String>>,
        /// USER-hidden in the source (a `.skp` hidden group): imported,
        /// registered hidden-by-default (manifest v6), never dropped.
        hidden: bool,
        /// Locked in the source (a locked `.skp` group): the Group is
        /// built locked. (An [`ImportNode::Instance`] carries no lock: a
        /// placement is locked when its definition is,
        /// [`DefRecipe::locked`].)
        locked: bool,
        /// The importer's own identity for this node (a `.skp` archive
        /// slot), so an [`ImportSceneRecipe`]'s hidden-node list can name
        /// it before the node exists. `None` when no scene refers to it.
        key: Option<u64>,
    },
    /// An instance of a shared definition (index into `ImportScene::defs`).
    Instance {
        /// Dense index into `ImportScene::defs`.
        def: usize,
        /// Pose (definition-local → world) for this placement.
        pose: Transform,
        /// The placement's OWN display name (`.skp` carries instance
        /// names natively — "Front Wall" on one placement of "Wall"). `None`
        /// falls back to the definition's name, as before.
        name: Option<String>,
        /// Tag paths for this instance node (from `__HEWMETA__` decode, WS2).
        tags: Vec<Vec<String>>,
        /// USER-hidden in the source (a `.skp` hidden component instance).
        hidden: bool,
        /// The importer's own identity for this node (see
        /// [`ImportNode::Group::key`]).
        key: Option<u64>,
        /// The placement's own paint: a dense index into
        /// [`ImportScene::materials`], or `None` when unpainted. It becomes
        /// the instance's material, which the definition's members resolve
        /// to where neither their face nor their Object's base is painted,
        /// so differently painted copies share one definition.
        material: Option<u32>,
    },
}

impl Drop for ImportNode {
    fn drop(&mut self) {
        let ImportNode::Group { children, .. } = self else {
            return;
        };
        if children.is_empty() {
            return;
        }
        let mut stack = std::mem::take(children);
        while let Some(mut n) = stack.pop() {
            if let ImportNode::Group { children, .. } = &mut n {
                stack.append(children);
            }
        }
    }
}

/// A saved view (a `.skp` scene) carried by an import: created by `ingest`
/// after the geometry, so its hidden sets can name the nodes and tags the
/// same import creates. Each `Option` is a captured property (`None` = the
/// scene does not capture it); a captured hidden set is a FULL set, as
/// `Scene` stores it.
pub struct ImportSceneRecipe {
    /// Display name; made unique against the document's existing scenes.
    pub name: String,
    pub description: String,
    pub camera: Option<CameraState>,
    /// Keys (see [`ImportNode::Group::key`]) of the nodes hidden in this
    /// scene. Keys that no imported node carries (source entities Hew has
    /// no node for, such as individual faces) are ignored.
    pub hidden_keys: Option<Vec<u64>>,
    /// Tag paths hidden in this scene (`.skp` layers), each declared in
    /// [`ImportScene::tags`].
    pub hidden_tags: Option<Vec<Vec<String>>>,
    /// The section plane active in this scene (world frame), when the
    /// scene captures one; `Some(None)` captures "no section cut".
    pub section: Option<Option<SectionPlaneState>>,
    /// The editor display toggles the scene captures, when it captures
    /// them (a `.skp` Hew wrote carries them).
    pub display: Option<DisplayState>,
    /// The look the scene captures (a `.skp` scene's saved style:
    /// backdrop and axes), when it captures one.
    pub view_style: Option<crate::style::ViewStyle>,
    /// The scene's own transition time in seconds; `None` is the
    /// document's own.
    pub transition_s: Option<f64>,
    /// The scene's own delay in seconds; `None` is the document's own.
    pub delay_s: Option<f64>,
}

/// A construction guide carried by an import (`.skp` guides).
/// Ingested inside the same `DocAction::Imported` step as the geometry, so
/// one undo removes the whole import, guides included.
pub enum ImportGuide {
    /// A construction line: a point on it + a direction, over a stretch.
    Line {
        /// A point the line passes through (meters, world space).
        origin: Point3,
        /// Line direction; normalized by `ingest` (degenerate → skipped, reported).
        direction: crate::math::Vec3,
        /// The stretch that exists, in meters along the NORMALIZED
        /// direction from `origin` ([`crate::GuideSpan::INFINITE`] for the
        /// whole line; one of no length → skipped, reported).
        span: crate::guide::GuideSpan,
        /// How the line is drawn (a `.skp` guide's stipple mask).
        dash: crate::guide::GuideDash,
        /// Tag paths, root-first (a `.skp` guide's layer, then each
        /// container's above it); the guide hides with them.
        tags: Vec<Vec<String>>,
    },
    /// A construction point.
    Point {
        /// Position (meters, world space).
        position: Point3,
        /// Tag paths, as for a line.
        tags: Vec<Vec<String>>,
    },
}

/// A tag the source document DECLARES (a `.skp` layer), independent of
/// whether any imported node carries it. Registered in the document's tag
/// metadata by `ingest` so the full source layer list survives import —
/// including empty layers — with its visibility. Content tagged with a
/// `hidden` tag imports normally and is hidden by default in the UI.
pub struct ImportTag {
    /// Root-first tag path (a `.skp` layer maps to a single segment).
    pub path: Vec<String>,
    /// Hidden in the source document → hidden by default in Hew.
    pub hidden: bool,
}

/// The complete import recipe: produced by `dae-import`, consumed by
/// `Document::ingest`.
pub struct ImportScene {
    /// Materials to add to the palette; face dense indices refer here.
    pub materials: Vec<Material>,
    /// Component definitions (shared geometry library entries).
    pub defs: Vec<DefRecipe>,
    /// Top-level world tree nodes to splice in.
    pub roots: Vec<ImportNode>,
    /// Construction guides to add. Undone with the import.
    pub guides: Vec<ImportGuide>,
    /// The source document's declared tag list (`.skp` layers) with their
    /// visibility. Registered by `ingest`; unregistered on undo.
    pub tags: Vec<ImportTag>,
    /// The source document's saved view. Adopted as the working camera
    /// only when the import lands in an EMPTY document (a fresh open of a
    /// `.skp`); an import into existing work keeps the user's view.
    pub camera: Option<CameraState>,
    /// The source document's saved views (`.skp` scenes), created after
    /// the geometry in source order. Like palette materials, scenes are
    /// not removed by undoing the import.
    pub scenes: Vec<ImportSceneRecipe>,
    /// The section cut active in the source's saved view, adopted under
    /// the same empty-document rule as [`ImportScene::camera`].
    pub section: Option<SectionPlaneState>,
    /// How the source document is shown (`style.rs`), adopted under the
    /// same empty-document rule as [`ImportScene::camera`].
    pub view_style: Option<crate::style::ViewStyle>,
    /// The source document's coordinate reference system, adopted under
    /// the same empty-document rule as [`ImportScene::camera`]. A record
    /// that fails [`crate::GeoReference::validate`] is not adopted.
    pub geo: Option<crate::GeoReference>,
    /// Sketches and attribute dictionaries.
    pub extra: ImportSceneExtra,
}

// ── Report ───────────────────────────────────────────────────────────────────

/// A mesh that `from_polygons_with_materials` rejected.
pub struct SkippedMesh {
    /// Mesh name (from the recipe).
    pub name: String,
    /// `TopologyError::to_string()` explaining the rejection.
    pub reason: String,
    /// What kind of failure skipped the mesh, so a host can say it in its
    /// own words: one of [`SKIP_NON_MANIFOLD_EDGE`],
    /// [`SKIP_SPLIT_TOO_COMPLEX`] and [`SKIP_NON_PLANAR_FACE`] (see
    /// [`skip_code`]). Empty for any other cause, whose `reason` is the
    /// only text.
    pub code: &'static str,
}

/// [`SkippedMesh::code`] of a mesh whose faces do not close into a shell
/// (an edge more than two faces use, or two faces wound against each
/// other).
pub const SKIP_NON_MANIFOLD_EDGE: &str = "non_manifold_edge";
/// [`SkippedMesh::code`] of a mesh with a face past the import planarity
/// gate that the split ran out of work allowance on
/// ([`crate::TopologyError::SplitTooComplex`]).
pub const SKIP_SPLIT_TOO_COMPLEX: &str = "split_too_complex";
/// [`SkippedMesh::code`] of a mesh with a face past the import planarity
/// gate that no split along its own points makes flat.
pub const SKIP_NON_PLANAR_FACE: &str = "non_planar_face";

/// The [`SkippedMesh::code`] for a mesh skipped with `e`: a closed set of
/// three; empty for any other error.
pub fn skip_code(e: &crate::error::TopologyError) -> &'static str {
    use crate::error::TopologyError as E;
    match e {
        E::NonManifoldEdge { .. } => SKIP_NON_MANIFOLD_EDGE,
        E::SplitTooComplex { .. } => SKIP_SPLIT_TOO_COMPLEX,
        E::NonPlanarFace { .. } => SKIP_NON_PLANAR_FACE,
        _ => "",
    }
}

/// Summary returned by `Document::ingest`.
pub struct ImportReport {
    /// Total `Object`s created (world objects + definition members).
    pub objects_created: usize,
    /// Drawing segments built: the edges of every sketch the import made
    /// (lines that bound no face in the source), so an open that brought
    /// in lines alone can say so.
    pub lines_added: usize,
    /// How many of the created objects are watertight.
    pub watertight: usize,
    /// How many of the created objects have open (non-watertight) shells —
    /// surfaces included ([`ImportReport::health`] tells them apart).
    pub leaky: usize,
    /// Circle claims ([`MeshExtra::edge_curves`]) whose edge was built but
    /// whose vertices do not lie on the claimed circle: each came in as a
    /// plain edge. A claim whose edge was not built is not counted.
    pub curve_claims_off_circle: usize,
    /// The created objects by what they are (`crate::health`): solids,
    /// surfaces, and the open ones that need attention, plus the seam
    /// families the importer's splits left. A definition member counts
    /// once, however many times it is placed.
    pub health: crate::health::HealthCounts,
    /// Meshes that `from_polygons_with_materials` rejected — reported but not
    /// repaired (DEVELOPMENT.md rule 4).
    pub skipped: Vec<SkippedMesh>,
    /// Faces past the import planarity gate that the build split into
    /// flat pieces along their own points (no point moved or added, the
    /// new seams soft) so the mesh could be built: a change Hew made on
    /// its own while reading, so it is reported (DEVELOPMENT.md rule 4).
    pub faces_split: usize,
    /// Image URIs that the importer could not resolve from the `ImageMap`
    /// (populated by `dae-import`, passed through `ingest` unchanged).
    pub textures_missing: Vec<String>,
    /// Importer keys -> the nodes built from them. One key can name several
    /// nodes: a shared definition's members are rebuilt per material
    /// variant of the definition.
    pub keys: BTreeMap<u64, Vec<NodeId>>,
    /// Each recipe definition's component, by dense index (`None` when
    /// every member was rejected).
    pub defs: Vec<Option<ComponentId>>,
    /// The sketches created, in [`ImportSceneExtra::sketches`] order
    /// (`None` for one that could not be built — reported in `skipped`).
    pub sketches: Vec<Option<crate::ids::SketchId>>,
    /// The annotations created, in [`ImportSceneExtra::annotations`] order
    /// (`None` for one that was skipped — reported in `skipped`).
    pub annotations: Vec<Option<crate::ids::AnnotationId>>,
    /// The stable id of each scene created, in [`ImportScene::scenes`]
    /// order (`None` for one that could not be added).
    pub scenes: Vec<Option<u64>>,
}

// ── DocAction::Imported + ingest ──────────────────────────────────────────────
// (These are defined on Document in document.rs; the types live here so callers
//  can depend on them without pulling in all of document.rs.)

/// The stable handles created by one `Document::ingest` call, stored in
/// `DocAction::Imported` for undo/redo.
pub struct ImportedHandles {
    /// Top-level created node ids (for ordering/cleanup).
    pub roots: Vec<crate::document::NodeId>,
    /// ALL created `ObjectId`s — world objects and definition members.
    pub objects: Vec<ObjectId>,
    /// Created `ComponentId`s (shared definitions).
    pub components: Vec<ComponentId>,
    /// Created `InstanceId`s.
    pub instances: Vec<InstanceId>,
    /// Created `GroupId`s.
    pub groups: Vec<GroupId>,
    /// Material ids added to the palette (used to undo material palette entries
    /// if we ever need it; currently kept for completeness).
    pub materials: Vec<MaterialId>,
}
