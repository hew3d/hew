//! Overlapping hole loops in imported faces.
//!
//! A face whose holes overlap (`kernel::TopologyError::HolesOverlap`) has no
//! region between them to draw, and the kernel's import builder refuses the
//! whole mesh for it. SketchUp can hold such a face: a circle drawn twice a
//! few hundredths of a millimeter apart leaves one face with two nearly
//! identical hole loops. [`resolve_overlapping_holes`] settles each such
//! face before the mesh is built, and says what it did so the importer can
//! report it (DEVELOPMENT.md rule 4: loud, never silent):
//!
//! - two holes that trace one outline within the import tolerance
//!   ([`kernel::tol::IMPORT_PLANE_DIST`]) are one hole drawn twice: one loop
//!   is dropped, keeping the loop other faces use (the hole's walls), else
//!   the first;
//! - any other overlap leaves the face out of the mesh. Nothing is merged:
//!   a union of two near-identical outlines would be all micron edges.
//!
//! The same drawing with the roles outer and hole is settled by
//! [`join_rings_drawn_twice`], inside the repairing heal: a face whose
//! outer ring and only hole trace one outline (two coaxial cylinders of one
//! radius with their facets out of phase, joined by a face at the shared
//! rim) covers nothing. It is removed, and its two rings are spliced into
//! the faces on each side so the walls meet. No vertex moves.

use std::collections::{BTreeMap, BTreeSet};

use kernel::{Plane, Point3, tol};

/// What [`resolve_overlapping_holes`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HoleOverlaps {
    /// Hole loops dropped as a second copy of another hole of their face.
    pub duplicates_dropped: usize,
    /// Faces whose holes overlap otherwise, ascending: the caller leaves
    /// them out of the mesh.
    pub faces_left_out: Vec<usize>,
}

impl HoleOverlaps {
    /// Nothing overlapped.
    pub fn is_empty(&self) -> bool {
        self.duplicates_dropped == 0 && self.faces_left_out.is_empty()
    }
}

/// Settle every face of a mesh whose hole loops overlap: drop the second
/// copy of a hole drawn twice from `face_holes`, and list each face whose
/// holes overlap any other way (see the module docs). `faces` and
/// `face_holes` are parallel, index lists into `positions`. A dropped
/// loop's vertices may be left unused; the caller compacts
/// ([`crate::compact_unused`]) after leaving the listed faces out.
pub fn resolve_overlapping_holes(
    positions: &[Point3],
    faces: &[Vec<usize>],
    face_holes: &mut [Vec<Vec<usize>>],
) -> HoleOverlaps {
    resolve_overlapping_holes_up_to(positions, faces, face_holes, usize::MAX).0
}

/// [`resolve_overlapping_holes`], leaving each face with more than `max_holes`
/// holes as it is: settling one costs about the cube of their count. Also
/// returns how many faces were left so, for the caller to report.
pub fn resolve_overlapping_holes_up_to(
    positions: &[Point3],
    faces: &[Vec<usize>],
    face_holes: &mut [Vec<Vec<usize>>],
    max_holes: usize,
) -> (HoleOverlaps, usize) {
    let mut out = HoleOverlaps::default();
    let mut unchecked = 0;
    if !face_holes.iter().any(|h| h.len() >= 2) {
        return (out, unchecked);
    }
    let ring = |ids: &[usize]| -> Vec<Point3> {
        ids.iter()
            .filter_map(|&i| positions.get(i).copied())
            .collect()
    };
    // Which faces use each undirected edge, to tell a hole with walls from
    // a stray copy.
    let mut users: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (fi, outer) in faces.iter().enumerate() {
        let holes = face_holes.get(fi).map(Vec::as_slice).unwrap_or(&[]);
        for lp in std::iter::once(outer).chain(holes) {
            for k in 0..lp.len() {
                let (a, b) = (lp[k], lp[(k + 1) % lp.len()]);
                let list = users.entry((a.min(b), a.max(b))).or_default();
                if !list.contains(&fi) {
                    list.push(fi);
                }
            }
        }
    }
    let used_elsewhere = |fi: usize, lp: &[usize]| {
        (0..lp.len()).any(|k| {
            let (a, b) = (lp[k], lp[(k + 1) % lp.len()]);
            users
                .get(&(a.min(b), a.max(b)))
                .is_some_and(|l| l.iter().any(|&g| g != fi))
        })
    };
    for (fi, outer) in faces.iter().enumerate() {
        let Some(holes) = face_holes.get_mut(fi) else {
            continue;
        };
        if holes.len() < 2 {
            continue;
        }
        if holes.len() > max_holes {
            unchecked += 1;
            continue;
        }
        let Ok(plane) = Plane::from_polygon_import(&ring(outer)) else {
            continue; // the builder refuses the face itself
        };
        loop {
            let rings: Vec<Vec<Point3>> = holes.iter().map(|h| ring(h)).collect();
            let Some((i, j)) = kernel::first_overlapping_holes(&rings, plane.normal()) else {
                break;
            };
            // Two copies of one hole: their vertices lie on each other,
            // whatever their side counts. Dropping a copy less than the
            // tolerance out is better than losing the face.
            if !kernel::import::rings_lie_on_each_other(
                &rings[i],
                &rings[j],
                tol::IMPORT_PLANE_DIST,
            ) {
                out.faces_left_out.push(fi);
                break;
            }
            let drop = if used_elsewhere(fi, &holes[j]) && !used_elsewhere(fi, &holes[i]) {
                i
            } else {
                j
            };
            holes.remove(drop);
            out.duplicates_dropped += 1;
        }
    }
    (out, unchecked)
}

/// Drop from `face_holes` every hole loop that leaves its face's outer ring
/// ([`kernel::import::hole_leaves_imported_face`]), and return how many: the
/// import build accepts such a face, but a file holding it does not reopen.
/// The face itself is kept, whole where the hole was. The caller reports it
/// (DEVELOPMENT.md rule 4) and compacts ([`crate::compact_unused`]), since a
/// dropped loop's vertices may be left unused.
pub fn drop_holes_leaving_faces(
    positions: &[Point3],
    faces: &[Vec<usize>],
    face_holes: &mut [Vec<Vec<usize>>],
) -> usize {
    let ring = |ids: &[usize]| -> Vec<Point3> { ids.iter().map(|&i| positions[i]).collect() };
    let mut dropped = 0;
    for (face, holes) in faces.iter().zip(face_holes) {
        if holes.is_empty() {
            continue;
        }
        let outer = ring(face);
        let Ok(plane) = Plane::from_polygon_import(&outer) else {
            continue; // the builder refuses the face itself
        };
        let before = holes.len();
        holes.retain(|hole| {
            !kernel::import::hole_leaves_imported_face(&outer, &ring(hole), plane.normal())
        });
        dropped += before - holes.len();
    }
    dropped
}

/// A line for each thing the import build does to `scene`'s holes that run
/// along another ring of their face, or cut it into pieces
/// ([`kernel::MeshRecipe::hole_repairs`]), for the importer's warnings
/// (DEVELOPMENT.md rule 4). The holes of a face cut into pieces are told by
/// its own line alone.
pub fn hole_repair_notes(scene: &kernel::ImportScene) -> Vec<String> {
    let mut total = kernel::HoleRepairs::default();
    let mut stack: Vec<&kernel::ImportNode> = scene
        .roots
        .iter()
        .chain(scene.defs.iter().flat_map(|d| &d.children))
        .collect();
    while let Some(node) = stack.pop() {
        match node {
            kernel::ImportNode::Mesh(mesh) => {
                let did = mesh.hole_repairs();
                total.joined += did.joined;
                total.joined_in_cut_faces += did.joined_in_cut_faces;
                total.faces_cut += did.faces_cut;
                total.parted += did.parted;
                total.faces_left_out += did.faces_left_out;
            }
            kernel::ImportNode::Group { children, .. } => stack.extend(children),
            kernel::ImportNode::Instance { .. } => {}
        }
    }
    let mut notes = Vec::new();
    let n = total.joined - total.joined_in_cut_faces;
    if n > 0 {
        notes.push(format!(
            "{n} hole{} along another edge of the same face {} joined to it; the face covers the \
             same area, without the line between them",
            if n == 1 { "" } else { "s" },
            if n == 1 { "was" } else { "were" },
        ));
    }
    let n = total.faces_cut;
    if n > 0 {
        notes.push(format!(
            "{n} face{} cut into pieces by {} own holes {} made into separate faces; together \
             they cover the same area",
            if n == 1 { "" } else { "s" },
            if n == 1 { "its" } else { "their" },
            if n == 1 { "was" } else { "were" },
        ));
    }
    let n = total.parted;
    if n > 0 {
        notes.push(format!(
            "{n} hole{} along another edge of the same face; the shape may be open there",
            if n == 1 { " runs" } else { "s run" },
        ));
    }
    let n = total.faces_left_out;
    if n > 0 {
        notes.push(format!(
            "{n} face{} covered by {} own holes {} left out",
            if n == 1 { "" } else { "s" },
            if n == 1 { "its" } else { "their" },
            if n == 1 { "was" } else { "were" },
        ));
    }
    notes
}

/// What [`join_rings_drawn_twice`] did. Each face is named by its
/// material label (the `face_materials` entry the caller passed in), the
/// one name of a face that survives the heal's renumbering.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RingsDrawnTwice {
    /// Faces removed whose two rings were spliced into the faces around
    /// them: the walls on each side still meet.
    pub joined: Vec<u32>,
    /// Faces removed whose rings could not be joined (no closed seam would
    /// result): the shape may be open there.
    pub left_out: Vec<u32>,
}

impl RingsDrawnTwice {
    /// No face was drawn as one outline twice.
    pub fn is_empty(&self) -> bool {
        self.joined.is_empty() && self.left_out.is_empty()
    }
}

/// Remove every face whose outer ring and only hole ring trace one outline
/// within [`tol::IMPORT_PLANE_DIST`] ([`kernel::rings_trace_each_other`]),
/// or lie on each other with the hole leaving the outer ring, a face the
/// kernel cannot build ([`kernel::import::hole_leaves_imported_face`]),
/// and join its two rings: each vertex of one ring is spliced, in the other
/// faces, into the edge of the other ring it lies on, so both rims become
/// one ring holding the vertices of both. No vertex moves and none is
/// added. When the splice would not leave every edge along the rims shared
/// by exactly two faces, or no other face touches the rims at all, it is
/// not made and the face is only left out.
///
/// `faces`, `face_materials`, `face_uvs` and `face_holes` are parallel;
/// a spliced vertex in an outer loop with corner UVs takes the UV
/// interpolated along its edge. A face with two or more holes is not this
/// class and is untouched (see [`resolve_overlapping_holes`]).
#[allow(clippy::type_complexity)]
pub fn join_rings_drawn_twice(
    positions: &[Point3],
    faces: Vec<Vec<usize>>,
    face_materials: Vec<u32>,
    face_uvs: Vec<Vec<[f64; 2]>>,
    face_holes: Vec<Vec<Vec<usize>>>,
) -> (
    Vec<Vec<usize>>,
    Vec<u32>,
    Vec<Vec<[f64; 2]>>,
    Vec<Vec<Vec<usize>>>,
    RingsDrawnTwice,
) {
    let mut report = RingsDrawnTwice::default();
    let ring = |ids: &[usize]| -> Vec<Point3> {
        ids.iter()
            .filter_map(|&i| positions.get(i).copied())
            .collect()
    };
    let is_twice = |fi: usize| -> bool {
        let Some([hole]) = face_holes.get(fi).map(Vec::as_slice) else {
            return false;
        };
        let (outer, hole) = (ring(&faces[fi]), ring(hole));
        if outer.len() < 3 || hole.len() < 3 {
            return false;
        }
        if kernel::rings_trace_each_other(&outer, &hole, tol::IMPORT_PLANE_DIST) {
            return true;
        }
        // Rings that lie on each other but enclose different areas (one
        // circle drawn with two side counts, or a frame narrower than the
        // tolerance) are a real face when the kernel can build it. When
        // the hole leaves the outer ring, it cannot: the face is one
        // outline drawn twice, joined or left out like any other.
        kernel::import::rings_lie_on_each_other(&outer, &hole, tol::IMPORT_PLANE_DIST)
            && Plane::from_polygon_import(&outer).is_ok_and(|plane| {
                kernel::import::hole_leaves_imported_face(&outer, &hole, plane.normal())
            })
    };
    let found: Vec<usize> = (0..faces.len()).filter(|&fi| is_twice(fi)).collect();
    if found.is_empty() {
        return (faces, face_materials, face_uvs, face_holes, report);
    }
    let (mut faces, mut face_uvs, mut face_holes) = (faces, face_uvs, face_holes);
    let mut removed = vec![false; faces.len()];
    for &fi in &found {
        removed[fi] = true;
    }
    // Which remaining faces hold each vertex, so that a splice reads only the
    // faces at its own rims.
    let mut faces_at: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); positions.len()];
    for fi in (0..faces.len()).filter(|&fi| !removed[fi]) {
        let hs = face_holes.get(fi).map(Vec::as_slice).unwrap_or(&[]);
        for &v in std::iter::once(&faces[fi]).chain(hs).flatten() {
            faces_at[v].insert(fi);
        }
    }
    for &fi in &found {
        let a = faces[fi].clone();
        let b = face_holes[fi][0].clone();
        let label = face_materials[fi];
        let near: BTreeSet<usize> = a
            .iter()
            .chain(&b)
            .flat_map(|&v| faces_at[v].iter().copied())
            .collect();
        let trial = splice_rings(positions, &faces, &face_uvs, &face_holes, &near, &a, &b);
        match trial {
            Some(spliced) => {
                for s in spliced {
                    // A rim vertex spliced into this face is now held by it.
                    for &v in a.iter().chain(&b) {
                        if std::iter::once(&s.face)
                            .chain(&s.holes)
                            .flatten()
                            .any(|&w| w == v)
                        {
                            faces_at[v].insert(s.index);
                        }
                    }
                    faces[s.index] = s.face;
                    if let Some(uv) = s.uv {
                        face_uvs[s.index] = uv;
                    }
                    if let Some(holes) = face_holes.get_mut(s.index) {
                        *holes = s.holes;
                    }
                }
                report.joined.push(label);
            }
            None => report.left_out.push(label),
        }
    }
    let keep = |i: &usize| !removed[*i];
    let pick = |n: usize| (0..n).filter(keep);
    let out_faces = pick(faces.len()).map(|i| faces[i].clone()).collect();
    let out_mats = pick(face_materials.len())
        .map(|i| face_materials[i])
        .collect();
    let out_uvs = pick(face_uvs.len()).map(|i| face_uvs[i].clone()).collect();
    let out_holes = pick(face_holes.len())
        .map(|i| face_holes[i].clone())
        .collect();
    (out_faces, out_mats, out_uvs, out_holes, report)
}

/// One face after [`splice_rings`].
struct Spliced {
    index: usize,
    face: Vec<usize>,
    /// The new corner UVs; `None` where the face has none to replace.
    uv: Option<Vec<[f64; 2]>>,
    holes: Vec<Vec<usize>>,
}

/// Splice rings `a` and `b` into each other in the faces `near` them: every
/// face not being removed that holds a vertex of either ring
/// (see [`join_rings_drawn_twice`]); `None` when the result would leave an
/// edge between two rim vertices used by other than two loops.
fn splice_rings(
    positions: &[Point3],
    faces: &[Vec<usize>],
    face_uvs: &[Vec<[f64; 2]>],
    face_holes: &[Vec<Vec<usize>>],
    near: &BTreeSet<usize>,
    a: &[usize],
    b: &[usize],
) -> Option<Vec<Spliced>> {
    // Undirected edge (lo, hi) -> vertices to insert, with their parameter
    // measured from lo toward hi.
    let mut inserts: BTreeMap<(usize, usize), Vec<(f64, usize)>> = BTreeMap::new();
    let mut assign = |onto: &[usize], from: &[usize]| {
        for &v in from {
            if onto.contains(&v) {
                continue; // a corner both rings share
            }
            let p = positions[v];
            let mut best: Option<(f64, (usize, usize), f64)> = None;
            for k in 0..onto.len() {
                let (s, e) = (onto[k], onto[(k + 1) % onto.len()]);
                if s == e {
                    continue;
                }
                let (lo, hi) = (s.min(e), s.max(e));
                let (pa, pb) = (positions[lo], positions[hi]);
                let ab = pb - pa;
                let len_sq = ab.length_squared();
                if len_sq == 0.0 {
                    continue;
                }
                let t = (p - pa).dot(ab) / len_sq;
                let foot = pa + ab * t.clamp(0.0, 1.0);
                let d = (p - foot).length();
                if best.is_none_or(|(bd, _, _)| d < bd) {
                    best = Some((d, (lo, hi), t));
                }
            }
            if let Some((d, key, t)) = best
                && d <= tol::IMPORT_PLANE_DIST
            {
                inserts.entry(key).or_default().push((t, v));
            }
        }
    };
    assign(a, b);
    assign(b, a);
    for list in inserts.values_mut() {
        list.sort_by(|x, y| x.0.total_cmp(&y.0));
    }

    let splice_loop = |lp: &[usize], uvs: Option<&[[f64; 2]]>| {
        let mut out = Vec::with_capacity(lp.len());
        let mut out_uv = Vec::new();
        for k in 0..lp.len() {
            let (s, e) = (lp[k], lp[(k + 1) % lp.len()]);
            out.push(s);
            if let Some(u) = uvs {
                out_uv.push(u[k]);
            }
            let Some(list) = inserts.get(&(s.min(e), s.max(e))) else {
                continue;
            };
            let forward = s < e;
            let ordered: Vec<(f64, usize)> = if forward {
                list.clone()
            } else {
                list.iter().rev().map(|&(t, v)| (1.0 - t, v)).collect()
            };
            for (t, v) in ordered {
                out.push(v);
                if let Some(u) = uvs {
                    out_uv.push(crate::lerp_uv(
                        u[k],
                        u[(k + 1) % lp.len()],
                        t.clamp(0.0, 1.0),
                    ));
                }
            }
        }
        (out, out_uv)
    };

    let spliced: Vec<Spliced> = near
        .iter()
        .map(|&fi| {
            let uvs = face_uvs
                .get(fi)
                .filter(|u| !u.is_empty() && u.len() == faces[fi].len())
                .map(Vec::as_slice);
            let (face, uv) = splice_loop(&faces[fi], uvs);
            let holes = face_holes.get(fi).map(Vec::as_slice).unwrap_or(&[]);
            Spliced {
                index: fi,
                face,
                uv: uvs.is_some().then_some(uv),
                holes: holes.iter().map(|h| splice_loop(h, None).0).collect(),
            }
        })
        .collect();

    // The seam closes when every edge between two rim vertices is used by
    // exactly two loops of the faces that remain.
    let rim: BTreeSet<usize> = a.iter().chain(b).copied().collect();
    let mut uses: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for face in &spliced {
        for lp in std::iter::once(&face.face).chain(&face.holes) {
            for k in 0..lp.len() {
                let (s, e) = (lp[k], lp[(k + 1) % lp.len()]);
                if s != e && rim.contains(&s) && rim.contains(&e) {
                    *uses.entry((s.min(e), s.max(e))).or_default() += 1;
                }
            }
        }
    }
    // No remaining face touching the rims means nothing was spliced: the
    // face is left out, not joined.
    if !uses.is_empty() && uses.values().all(|&n| n == 2) {
        Some(spliced)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel::trig;

    /// A 20 x 20 square face at z = 0 (CCW from +Z) and `rings` as its holes
    /// (each CW from +Z); returns positions, faces and holes.
    #[allow(clippy::type_complexity)]
    fn face(rings: &[Vec<(f64, f64)>]) -> (Vec<Point3>, Vec<Vec<usize>>, Vec<Vec<Vec<usize>>>) {
        let mut positions = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(20.0, 0.0, 0.0),
            Point3::new(20.0, 20.0, 0.0),
            Point3::new(0.0, 20.0, 0.0),
        ];
        let mut holes = Vec::new();
        for r in rings {
            let base = positions.len();
            positions.extend(r.iter().map(|&(x, y)| Point3::new(x, y, 0.0)));
            holes.push((base..base + r.len()).collect::<Vec<_>>());
        }
        (positions, vec![vec![0, 1, 2, 3]], vec![holes])
    }

    fn circle(cx: f64, cy: f64, r: f64, phase: f64) -> Vec<(f64, f64)> {
        (0..24)
            .map(|i| {
                let a = -std::f64::consts::TAU * (i as f64 / 24.0 + phase);
                (cx + r * trig::cos(a), cy + r * trig::sin(a))
            })
            .collect()
    }

    fn square(x0: f64, y0: f64, s: f64) -> Vec<(f64, f64)> {
        vec![(x0, y0), (x0, y0 + s), (x0 + s, y0 + s), (x0 + s, y0)]
    }

    /// The points a 20 x 20 face has from index 4 up, and its holes.
    type Holed = (&'static [(f64, f64)], &'static [&'static [usize]]);

    /// The notes for a scene of these meshes.
    fn notes(meshes: &[Holed]) -> Vec<String> {
        let mesh = |&(extra, holes): &Holed| {
            let (mut positions, faces, _) = face(&[]);
            positions.extend(extra.iter().map(|&(x, y)| Point3::new(x, y, 0.0)));
            kernel::ImportNode::Mesh(kernel::MeshRecipe {
                positions,
                faces,
                face_holes: vec![holes.iter().map(|h| h.to_vec()).collect()],
                ..Default::default()
            })
        };
        hole_repair_notes(&kernel::ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots: meshes.iter().map(mesh).collect(),
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        })
    }

    const BAND: Holed = (&[(5.0, 10.0), (15.0, 10.0)], &[&[1, 0, 4, 3, 2, 5]]);
    const TOOTH: Holed = (&[(10.0, 5.0)], &[&[1, 0, 4]]);

    #[test]
    fn a_face_its_hole_cuts_is_told_once_and_not_as_joined() {
        let one = "1 face cut into pieces by its own holes was made into separate faces; \
                   together they cover the same area";
        assert_eq!(notes(&[BAND]), [one]);
        // Touching the outline at two points and along no edge.
        let corners: Holed = (&[(10.0, 5.0), (5.0, 10.0)], &[&[0, 5, 2, 4]]);
        assert_eq!(notes(&[corners]), [one]);
        assert_eq!(
            notes(&[BAND, corners]),
            [
                "2 faces cut into pieces by their own holes were made into separate faces; \
              together they cover the same area"
            ]
        );
    }

    #[test]
    fn a_joined_hole_beside_a_cut_face_is_counted_alone() {
        let joined = "1 hole along another edge of the same face was joined to it; the face \
                      covers the same area, without the line between them";
        assert_eq!(notes(&[TOOTH]), [joined]);
        assert_eq!(
            notes(&[BAND, TOOTH]),
            [
                joined,
                "1 face cut into pieces by its own holes was made into separate faces; \
                 together they cover the same area"
            ]
        );
        assert_eq!(
            notes(&[TOOTH, TOOTH]),
            [
                "2 holes along another edge of the same face were joined to it; the face \
              covers the same area, without the line between them"
            ]
        );
    }

    #[test]
    fn a_hole_drawn_twice_keeps_the_first_copy() {
        let (positions, faces, mut holes) = face(&[
            circle(10.0, 10.0, 0.004, 0.0),
            circle(10.0 + 3e-5, 10.0, 0.004, 0.3),
        ]);
        let first = holes[0][0].clone();
        let out = resolve_overlapping_holes(&positions, &faces, &mut holes);
        assert_eq!(
            out,
            HoleOverlaps {
                duplicates_dropped: 1,
                faces_left_out: Vec::new()
            }
        );
        assert_eq!(holes[0], vec![first]);
    }

    #[test]
    fn a_hole_drawn_twice_keeps_the_copy_its_walls_use() {
        let (mut positions, mut faces, mut holes) = face(&[
            circle(10.0, 10.0, 0.004, 0.0),
            circle(10.0 + 3e-5, 10.0, 0.004, 0.3),
        ]);
        // A wall quad below the second copy's first edge.
        let walled = holes[0][1].clone();
        let (a, b) = (walled[0], walled[1]);
        let base = positions.len();
        positions.push(positions[a] + kernel::Vec3::new(0.0, 0.0, -1.0));
        positions.push(positions[b] + kernel::Vec3::new(0.0, 0.0, -1.0));
        faces.push(vec![b, a, base, base + 1]);
        holes.push(Vec::new());
        let out = resolve_overlapping_holes(&positions, &faces, &mut holes);
        assert_eq!(out.duplicates_dropped, 1);
        assert!(out.faces_left_out.is_empty());
        assert_eq!(holes[0], vec![walled]);
    }

    #[test]
    fn holes_crossing_each_other_leave_the_face_out() {
        let (positions, faces, mut holes) = face(&[square(5.0, 5.0, 4.0), square(7.0, 7.0, 4.0)]);
        let before = holes.clone();
        let out = resolve_overlapping_holes(&positions, &faces, &mut holes);
        assert_eq!(
            out,
            HoleOverlaps {
                duplicates_dropped: 0,
                faces_left_out: vec![0]
            }
        );
        assert_eq!(holes, before, "a face left out keeps its loops");
    }

    #[test]
    fn disjoint_holes_are_untouched() {
        let (positions, faces, mut holes) = face(&[
            square(2.0, 2.0, 3.0),
            square(5.0, 5.0, 3.0),
            square(12.0, 2.0, 3.0),
        ]);
        let before = holes.clone();
        let out = resolve_overlapping_holes(&positions, &faces, &mut holes);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(holes, before);
    }

    #[test]
    fn an_empty_hole_loop_beside_a_valid_one_is_left_to_the_builder() {
        // An empty loop survives index filtering; it bounds nothing, so it
        // overlaps nothing here, and the builder refuses it typed.
        let (positions, faces, mut holes) = face(&[Vec::new(), square(2.0, 2.0, 3.0)]);
        let before = holes.clone();
        let out = resolve_overlapping_holes(&positions, &faces, &mut holes);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(holes, before);
        let recipe = kernel::MeshRecipe {
            name: "plate".into(),
            positions,
            face_materials: vec![kernel::NO_MATERIAL; faces.len()],
            face_uv_frames: vec![None; faces.len()],
            faces,
            face_holes: holes,
            base_material: kernel::NO_MATERIAL,
            tags: Vec::new(),
            extra: kernel::MeshExtra::default(),
        };
        assert_eq!(
            recipe.check_builds(),
            Err(kernel::TopologyError::DegenerateFace { face: 0 })
        );
        // And beside a real overlap, the overlap is still found.
        let (positions, faces, mut holes) = face(&[
            Vec::new(),
            square(5.0, 5.0, 4.0),
            vec![(1.0, 1.0), (2.0, 2.0)],
            square(7.0, 7.0, 4.0),
        ]);
        let out = resolve_overlapping_holes(&positions, &faces, &mut holes);
        assert_eq!(out.faces_left_out, vec![0]);
    }

    #[test]
    fn a_resolved_face_builds() {
        let (positions, faces, mut holes) = face(&[
            circle(10.0, 10.0, 0.004, 0.0),
            circle(10.0 + 3e-5, 10.0, 0.004, 0.3),
            square(2.0, 2.0, 3.0),
        ]);
        let recipe = |positions: &[Point3], faces: &[Vec<usize>], holes: &[Vec<Vec<usize>>]| {
            kernel::MeshRecipe {
                name: "plate".into(),
                positions: positions.to_vec(),
                face_materials: vec![kernel::NO_MATERIAL; faces.len()],
                face_uv_frames: vec![None; faces.len()],
                faces: faces.to_vec(),
                face_holes: holes.to_vec(),
                base_material: kernel::NO_MATERIAL,
                tags: Vec::new(),
                extra: kernel::MeshExtra::default(),
            }
        };
        assert_eq!(
            recipe(&positions, &faces, &holes).check_builds(),
            Err(kernel::TopologyError::OverlappingHoles {
                face: 0,
                hole: 0,
                other: 1
            })
        );
        let out = resolve_overlapping_holes(&positions, &faces, &mut holes);
        assert_eq!(out.duplicates_dropped, 1);
        let (positions, faces, holes) = crate::compact_unused(&positions, &faces, &holes);
        assert_eq!(recipe(&positions, &faces, &holes).check_builds(), Ok(()));
    }
}
