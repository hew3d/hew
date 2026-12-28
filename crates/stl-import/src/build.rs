//! Raw triangle soup → `kernel::ImportScene`: weld, split into shells, heal,
//! cut residual non-manifold seams.
//!
//! # Pipeline (DESIGN §3)
//!
//! ```text
//! RawTriangles ──scale by unit_scale──> scaled positions
//!   ──mesh_heal::weld_with_tol (coarse f32 weld tol)──> welded positions,
//!       remapped faces (collapses STL's massive vertex duplication; this is
//!       what discovers connectivity)
//!   ──split_into_shells (below)──> one group per geometrically-disjoint shell
//!       — a "plate of parts" becomes N groups
//!   ──per shell──> mesh_heal::heal_mesh_with_tol (dedup, T-junction stitch,
//!       orient outward, coplanar-merge into editable n-gons) ──THEN──>
//!       mesh_heal::split::split_non_manifold (cut any residual non-manifold
//!       seam WITHIN the shell; NO re-weld after — see below)
//!   ──reconstruct_solids (below)──> group each solid with the cavities nested
//!       directly inside it (flipped inward) into ONE recipe — a hollow part
//!       becomes one watertight Object with a void
//!   ──> one kernel::MeshRecipe per assembly / open piece ──> ImportScene
//! ```
//!
//! ## Hollow / nested shells become one Object with a cavity
//!
//! A hollow single-part STL — vase-mode or explicit-wall-thickness models — is
//! an outer shell plus a fully-enclosed, vertex-disjoint inner shell, which
//! `split_into_shells` separates into two shells sharing no geometry. The
//! kernel represents a hollow as ONE watertight Object whose cavity walls wind
//! **inward** (a void in the material), so [`reconstruct_solids`] classifies
//! the clean (closed) shells by containment-nesting depth and regroups them:
//! an even-depth shell (depth 0 solid, depth 2 island inside a cavity, …) roots
//! its own Object; an odd-depth shell (a cavity) is flipped to inward winding
//! and merged into its containing solid's recipe. So a hollow part → one
//! Object with a void; a solid island floating in a cavity → its own separate
//! Object; side-by-side parts → separate Objects (unchanged).
//!
//! This is the fallback the kernel-reuse investigation pointed to rather than
//! `Object::split_solids`: that op classifies components by their *existing*
//! signed-volume sign and only regroups — it never flips winding (verified
//! empirically: two outward-wound nested shells come back as two disjoint
//! solids). STL's heal pass orients every shell outward, so the cavity shells
//! must be detected and flipped inward here regardless; once that containment
//! classification is done, grouping at the recipe level produces the correct
//! watertight hollow through the ordinary `ingest` path — routing the same
//! classification through `split_solids` would additionally require building a
//! combined `Object` and converting the split results back into recipes, with
//! no reuse benefit (the containment classification, the hard part, lives here
//! either way) and no `wasm-api`/`ingest` surface change on this side.
//!
//! ## Heal each shell BEFORE its split — never a re-weld after
//!
//! The per-shell heal and `split_non_manifold` run in this order for a
//! load-bearing reason (the gltf-import order: heal, THEN split).
//! `split_non_manifold`'s pinch/bowtie fallback severs a duplicated directed
//! edge by re-indexing one endpoint onto a fresh **exactly coincident**
//! duplicate vertex — the crack is real, the piece is honestly leaky. But
//! `heal_mesh_with_tol`'s step 2 is itself a weld, and a weld at *any*
//! tolerance ≥ 0 merges two coincident points (distance 0) straight back
//! together — recreating the non-manifold edge, collapsing the face to a
//! degenerate loop, and getting the whole piece silently skipped by
//! `Document::ingest` (a rule-4 geometry-loss violation the reviewer
//! reproduced). So heal runs BEFORE the split; the split's output is handed to
//! the kernel verbatim, never re-welded. (The coarse weld up front and the
//! per-shell heal's own weld are both idempotent on already-welded coords, so
//! neither undoes the other; only a weld placed *after* the split is the bug.)
//!
//! The coarse weld runs up front — before `split_into_shells` — rather than
//! per shell so that connectivity is decided on shared *vertices* only: two
//! parts that merely touch (a face resting on another, which the heal's
//! T-junction stitching would otherwise fuse) stay separate Objects, the
//! maker-expected result for a plate of parts. Heal (with its T-junction
//! stitching) runs only per already-separated shell.
//!
//! ## Why shell-splitting is NOT `mesh_heal::split::split_non_manifold` alone
//!
//! `split_non_manifold` fast-path returns `None` whenever the input already
//! satisfies the kernel's directed-edge precondition
//! (`!has_duplicate_directed_edge`) — and two geometrically disjoint, each
//! individually-manifold shells (the common "plate of parts" STL) satisfy
//! that precondition perfectly: no edge is shared, so none is duplicated.
//! Left to `split_non_manifold` alone, a two-part plate would heal into a
//! SINGLE `Object` holding two disconnected shells (the kernel's
//! `Object::from_polygons` has no connectivity requirement — one `Shell`
//! happily holds every face regardless of how many disjoint pieces they
//! form), not the two separate Objects a maker expects. [`split_into_shells`]
//! does the genuine geometric-connectivity split (union-find over shared
//! welded vertices) that produces one group per shell; `split_non_manifold`
//! is then applied *within* each shell to additionally decompose any
//! non-manifold seam a single physical part may still contain (a fin, an
//! internal partition) — exactly its documented job.

use std::cell::OnceCell;

use kernel::{ImportNode, ImportScene, MeshRecipe, NO_MATERIAL, Point3};
use mesh_heal::nesting::{Aabb, BoxTree, ClosedShell, ShellSurface};
use mesh_heal::split::{MeshPiece, orient_pieces_outward, split_non_manifold};
use mesh_heal::{HealNotes, HealOptions};

use crate::parse::{RawTriangles, Soup};

/// Fallback base name when the caller passes no usable `name_hint` (STL has no
/// internal name of its own) — DESIGN §3's documented "no filename" case.
const FALLBACK_NAME: &str = "Imported";

/// Cap on individual split-piece diagnostic detail before the remainder is
/// folded into one aggregate line — mirrors `gltf_import::convert::SPLIT_DETAIL_CAP`'s
/// reasoning: a badly damaged plate of parts can hold dozens of pieces, and a
/// wall of near-identical per-piece strings helps nobody.
const DETAIL_CAP: usize = 8;

/// Multiplicative factor applied to a mesh's coordinate magnitude to derive
/// its weld tolerance: STL binary vertices are `f32`, so vertices coincident
/// in the authoring tool land up to `magnitude · 2.4e-7` apart after loading
/// — the same constant as the magnitude term of
/// `gltf_import::convert::gltf_weld_tol` (glTF `POSITION` is the same `f32`
/// precision). Only that is shared: STL takes the magnitude of every scaled
/// position, while the glTF rule also measures in the mesh's own frame,
/// considers only the vertices faces use, and limits the result by their span.
const STL_WELD_TOL_FACTOR: f64 = 1e-6;
/// Floor on the weld tolerance for small/degenerate meshes (below which the
/// native `kernel::tol::POINT_MERGE` scale is meaningless for f32 input).
const STL_WELD_TOL_FLOOR: f64 = 1e-7;
/// How far apart two copies of one `f32` corner can land, as a factor of the
/// coordinate magnitude: one float step (at most `2^-23` of it) on every axis,
/// rounded up. The weld tolerance never goes below this.
const STL_FLOAT_STEP_FACTOR: f64 = 2.4e-7;

/// Upper bound on how many of a candidate cavity's vertices the containment
/// test samples against its host (evenly strided across the vertex array).
/// The full O(vertices × host-faces) winding sum would stall a dense scanned
/// hollow (tens of thousands of vertices per wall); a bounded, spread sample
/// still reliably catches a straddling shell (a large fraction of its
/// vertices fall outside), which is all the merge gate needs.
const CONTAINMENT_PROBE_CAP: usize = 256;

/// Build the `ImportScene` (plus user-visible warnings) from raw parsed
/// triangles. `unit_scale` is meters-per-STL-unit (already resolved by the
/// caller — the crate itself is unit-blind).
///
/// Leaky (open-shell) pieces are NOT counted here: `Document::ingest`'s
/// `ImportReport` is the single authoritative source of the watertight/leaky
/// counts the UI shows, so the crate never emits a second, possibly-divergent
/// leaky number of its own (a skipped piece would count leaky pre-ingest but
/// show up under `report.skipped`, not `report.leaky`). The only warning this
/// crate emits is the non-manifold-decomposition one, which the `ImportReport`
/// cannot express. (Hollow/nested shells are reconstructed into one Object
/// with a cavity — correct behavior, not a warning.)
pub fn build_scene(
    raw: RawTriangles,
    unit_scale: f64,
    name_hint: Option<&str>,
) -> (ImportScene, Vec<String>) {
    build_soup(raw.into(), unit_scale, name_hint)
}

/// [`build_scene`] for the triangles as the parser gives them.
pub(crate) fn build_soup(
    raw: Soup,
    unit_scale: f64,
    name_hint: Option<&str>,
) -> (ImportScene, Vec<String>) {
    let mut warnings = Vec::new();

    // 1. Scale to meters. STL carries no units; the caller (UI) decided.
    let precision = raw.precision;
    let mut scaled = raw.positions;
    for p in &mut scaled {
        *p = Point3::new(p.x * unit_scale, p.y * unit_scale, p.z * unit_scale);
    }

    // 2. Coarse weld at the f32 tolerance + remap faces. This collapses STL's
    // massive vertex duplication into a shared set and is what discovers
    // connectivity for step 3. Deliberately just the weld (not a full heal):
    // heal's T-junction stitching would fuse parts that merely touch, so it
    // runs only per already-separated shell in step 4 (see module docs).
    // A triangle with a coordinate that is not a finite number has no shape;
    // it is left out here, counted, and has no say in the tolerance.
    let unusable = drop_non_finite_triangles(&mut scaled);
    if unusable > 0 {
        warnings.push(format!(
            "{unusable} triangle{} had a coordinate that is not a number and {} left out, so a part may have gaps",
            if unusable == 1 { "" } else { "s" },
            if unusable == 1 { "was" } else { "were" },
        ));
    }
    let weld_tol = stl_weld_tol(&scaled);
    let (welded, old_to_new) = mesh_heal::weld_with_tol(&scaled, weld_tol);
    // Triangles welding collapsed are left out. For one thinner than the
    // modeling tolerance that is ordinary cleanup; losing one with real size
    // is reported.
    let mut faces: Vec<Vec<usize>> = Vec::with_capacity(old_to_new.len() / 3);
    let mut welded_away = 0usize;
    for (corners, ids) in scaled
        .as_chunks::<3>()
        .0
        .iter()
        .zip(old_to_new.as_chunks::<3>().0)
    {
        if ids[0] != ids[1] && ids[1] != ids[2] && ids[2] != ids[0] {
            faces.push(ids.to_vec());
        } else if height(corners) > kernel::tol::MAKING {
            welded_away += 1;
        }
    }
    drop((scaled, old_to_new));
    if welded_away > 0 {
        warnings.push(format!(
            "{welded_away} small face{} closed up when nearby points were joined and {} left out",
            if welded_away == 1 { "" } else { "s" },
            if welded_away == 1 { "was" } else { "were" },
        ));
    }
    if faces.is_empty() {
        return (empty_scene(), warnings);
    }

    // 3. Split into geometrically-disjoint shells (see module docs for why
    // this is not `split_non_manifold`).
    let shells = split_into_shells(welded, faces);

    // 4. Heal each shell (dedup, T-junction stitch, orient outward,
    // coplanar-merge). Heal runs BEFORE the non-manifold split so the split's
    // coincident-vertex pinch fix is never re-welded away (see module docs).
    // Kernel-degenerate slivers heal drops (faces the kernel could not build a
    // plane through — one such face used to skip a whole real-world model at
    // ingest) are counted for the warning below: dropping geometry, even
    // unbuildable geometry, is never silent. The count is accumulated BEFORE
    // empty shells are filtered out, so a shell made entirely of such slivers
    // still reports its drops instead of vanishing without a trace.
    let mut degenerate_dropped_total = 0usize;
    let mut not_joined_total = 0usize;
    let healed: Vec<Shell> = shells
        .into_iter()
        .map(|(positions, faces)| {
            let (shell, notes) = heal_shell(positions, faces, precision);
            degenerate_dropped_total += notes.dropped_degenerate;
            not_joined_total += notes.faces_not_joined;
            shell
        })
        .filter(|shell| !shell.faces.is_empty())
        .collect();

    // 5. Per healed shell: cut any residual non-manifold seam (a fin, an
    // internal partition, a pinch). NO re-weld after the cut — see module docs.
    // A CLEAN shell (split returns None) is one piece and is a candidate for
    // hollow/cavity reconstruction (§6). So is a piece of a non-manifold shell
    // that closes on its own (a box cut free of its fin), once it is turned
    // outward: the heal could not see it closed before the cut. The other
    // pieces are each their own leaky Object — an open piece is never a valid
    // cavity or host, so it is emitted directly.
    let mut clean_shells: Vec<Shell> = Vec::new();
    let mut closed_pieces: Vec<Shell> = Vec::new();
    let mut open_pieces: Vec<MeshPiece> = Vec::new();
    let mut split_piece_total = 0usize;
    let mut split_shell_count = 0usize;

    for shell in healed {
        match split_non_manifold(
            &shell.positions,
            &shell.faces,
            &shell.face_materials,
            &shell.face_corner_uvs,
            &shell.face_holes,
        ) {
            Some(pieces) => {
                split_shell_count += 1;
                split_piece_total += pieces.len();
                for piece in pieces.into_iter().filter(|p| !p.faces.is_empty()) {
                    // Alone, so a cavity turns outward too, as every clean
                    // shell does; §6 decides what is a cavity.
                    for piece in orient_pieces_outward(vec![piece]) {
                        if is_closed_shell(&piece.faces) {
                            closed_pieces.push(Shell {
                                positions: piece.positions,
                                faces: piece.faces,
                                face_materials: piece.face_materials,
                                face_corner_uvs: piece.face_corner_uvs,
                                face_holes: piece.face_holes,
                            });
                        } else {
                            open_pieces.push(piece);
                        }
                    }
                }
            }
            None => {
                if !shell.faces.is_empty() {
                    clean_shells.push(shell);
                }
            }
        }
    }

    // 6. Reconstruct hollows: group each solid with the cavities nested
    // directly inside it (flipped inward) into ONE recipe (see module docs).
    clean_shells.append(&mut closed_pieces);
    let assemblies = reconstruct_solids(clean_shells);

    let mut recipes: Vec<MeshRecipe> = Vec::with_capacity(assemblies.len() + open_pieces.len());
    for a in assemblies {
        recipes.push(recipe_from_arrays(a.positions, a.faces, a.face_holes));
    }
    for piece in open_pieces {
        recipes.push(recipe_from_arrays(
            piece.positions,
            piece.faces,
            piece.face_holes,
        ));
    }

    if split_shell_count > 0 {
        warnings.push(format!(
            "{split_shell_count} part{} came in as {split_piece_total} separate piece{} because some edges are shared by more than two faces; the shapes themselves are unchanged",
            if split_shell_count == 1 { "" } else { "s" },
            if split_piece_total == 1 { "" } else { "s" },
        ));
    }
    if degenerate_dropped_total > 0 {
        warnings.push(format!(
            "{degenerate_dropped_total} face{} too thin to build {} left out, so a part may have small gaps",
            if degenerate_dropped_total == 1 { "" } else { "s" },
            if degenerate_dropped_total == 1 { "was" } else { "were" },
        ));
    }
    if not_joined_total > 0 {
        warnings.push(format!(
            "{not_joined_total} face{} not joined to every point along {} edges because the file has too many of them, so a part may have gaps",
            if not_joined_total == 1 { " was" } else { "s were" },
            if not_joined_total == 1 { "its" } else { "their" },
        ));
    }
    cap_warnings(&mut warnings);

    // Name from the caller's hint (the file stem), falling back to "Imported"
    // when there is none or it is blank. One Object takes the bare name;
    // multiples get " (2)", " (3)", … suffixes.
    let base_name = name_hint
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(FALLBACK_NAME);
    for (i, recipe) in recipes.iter_mut().enumerate() {
        recipe.name = if i == 0 {
            base_name.to_string()
        } else {
            format!("{base_name} ({})", i + 1)
        };
    }

    let roots: Vec<ImportNode> = recipes.into_iter().map(ImportNode::Mesh).collect();
    (
        ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots,
            guides: Vec::new(),
            // STL has no document-level tag/layer concept.
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        },
        warnings,
    )
}

/// An empty import scene (nothing survived heal). `import()` maps a
/// zero-root scene to `StlError::Empty`.
fn empty_scene() -> ImportScene {
    ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: Vec::new(),
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    }
}

fn cap_warnings(warnings: &mut Vec<String>) {
    if warnings.len() > DETAIL_CAP {
        let extra = warnings.len() - DETAIL_CAP;
        warnings.truncate(DETAIL_CAP);
        warnings.push(format!("{extra} more diagnostic message(s) omitted"));
    }
}

/// Choose a weld tolerance for f32-sourced STL positions (all finite): their
/// largest magnitude times [`STL_WELD_TOL_FACTOR`], but at most their span
/// times `1e-3`, so a small part far from the origin is not welded away. Never
/// below what float rounding alone moves a corner ([`STL_FLOAT_STEP_FACTOR`])
/// or [`STL_WELD_TOL_FLOOR`].
fn stl_weld_tol(positions: &[Point3]) -> f64 {
    let (magnitude, span) = magnitude_and_span(positions);
    (magnitude * STL_WELD_TOL_FACTOR)
        .min(span * 1e-3)
        .max(magnitude * STL_FLOAT_STEP_FACTOR)
        .max(STL_WELD_TOL_FLOOR)
}

/// The largest coordinate magnitude, and the largest extent along an axis.
fn magnitude_and_span(positions: &[Point3]) -> (f64, f64) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in positions {
        for (axis, v) in [p.x, p.y, p.z].into_iter().enumerate() {
            lo[axis] = lo[axis].min(v);
            hi[axis] = hi[axis].max(v);
        }
    }
    let largest = |v: [f64; 3]| v.into_iter().fold(0.0_f64, f64::max);
    (
        largest([0, 1, 2].map(|i| lo[i].abs().max(hi[i].abs()))),
        largest([0, 1, 2].map(|i| hi[i] - lo[i])),
    )
}

/// Leave out every triangle with a non-finite coordinate, returning how many
/// there were.
fn drop_non_finite_triangles(positions: &mut Vec<Point3>) -> usize {
    let finite = |p: &Point3| p.x.is_finite() && p.y.is_finite() && p.z.is_finite();
    if positions.iter().all(finite) {
        return 0;
    }
    let before = positions.len();
    *positions = positions
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|corners| corners.iter().all(finite))
        .flatten()
        .copied()
        .collect();
    (before - positions.len()) / 3
}

/// A triangle's height over its longest edge; zero when it has no edge.
fn height(corners: &[Point3]) -> f64 {
    let (a, b, c) = (corners[0], corners[1], corners[2]);
    let longest = (b - a).length().max((c - b).length()).max((a - c).length());
    if longest > 0.0 {
        (b - a).cross(c - a).length() / longest
    } else {
        0.0
    }
}

/// Run the full heal pass on one already-separated shell (dedup two-sided,
/// T-junction stitch, orient outward, coplanar-merge into editable n-gons),
/// returning the healed shell plus what the heal did (surfaced in the import
/// warnings — a geometry-altering drop is never silent). The shell is returned EVEN when nothing survived
/// heal (empty faces): the caller filters empty shells but must still see the
/// count, or a shell made entirely of degenerate slivers would vanish with no
/// warning at all. The weld tolerance is recomputed from the shell's own
/// coordinate magnitude, matching the coarse weld's scale; the shell is
/// already welded, so this weld is idempotent and only the subsequent
/// (post-heal) non-manifold split may introduce coincident duplicates, which
/// are then never re-welded.
///
/// Triangles merge into one face only where they are flat to the file's own
/// `precision` ([`mesh_heal::flatness_tol`]), so a finely cut shallow curve
/// keeps its shape.
fn heal_shell(
    positions: Vec<Point3>,
    faces: Vec<Vec<usize>>,
    precision: f64,
) -> (Shell, HealNotes) {
    let weld_tol = stl_weld_tol(&positions);
    let (magnitude, _) = magnitude_and_span(&positions);
    let n = faces.len();
    let healed = mesh_heal::heal_mesh_noted(
        &positions,
        &faces,
        &vec![NO_MATERIAL; n],
        &vec![Vec::new(); n],
        &vec![Vec::new(); n],
        &kernel::Transform::IDENTITY,
        &HealOptions {
            weld_tol,
            merge_plane_tol: Some(mesh_heal::flatness_tol(magnitude, precision).max(weld_tol)),
            ..Default::default()
        },
    );
    let (positions, faces, face_materials, face_corner_uvs, face_holes) = healed.mesh;
    (
        Shell {
            positions,
            faces,
            face_materials,
            face_corner_uvs,
            face_holes,
        },
        healed.notes,
    )
}

/// One reconstructed solid assembly: a solid's outward shell plus the shells
/// of every cavity nested directly inside it (each flipped to inward winding),
/// merged into a single position/face/hole set so `Document::ingest` produces
/// ONE watertight Object with those voids.
struct Assembly {
    positions: Vec<Point3>,
    faces: Vec<Vec<usize>>,
    face_holes: Vec<Vec<Vec<usize>>>,
}

/// True only when `inner` is UNAMBIGUOUSLY inside the closed shell `outer`:
/// every sampled vertex of `inner` tests strictly inside `outer`
/// ([`ClosedShell::encloses`]). A shell that straddles `outer`'s
/// boundary — some vertices in, some out, i.e. the two meshes intersect — is
/// rejected (the honest, conservative result: do NOT flip-and-merge two
/// intersecting shells into a nonsense self-intersecting "watertight" solid).
/// Sampling is bounded and evenly strided ([`CONTAINMENT_PROBE_CAP`]) so a
/// dense hollow does not stall; a straddling shell still fails because a large
/// fraction of its vertices fall outside. A shell can also leave a concave
/// `outer` between its vertices (a bar whose ends sit in the two prongs of a
/// U), so the caller asks [`ShellSurface::crosses`] as well.
fn shell_strictly_inside(inner: &Shell, outer: &ClosedShell) -> bool {
    let n = inner.positions.len();
    let stride = n.div_ceil(CONTAINMENT_PROBE_CAP).max(1);
    n > 0
        && inner
            .positions
            .iter()
            .step_by(stride)
            .all(|&p| outer.encloses(p))
}

/// Classify the clean (already non-manifold-split) shells by containment
/// nesting and regroup them so a hollow single-part STL becomes ONE watertight
/// Object with a cavity (see module docs). Each EVEN-depth shell (depth-0
/// solid, depth-2 island inside a cavity, …) roots its own [`Assembly`] with
/// its outward faces; each ODD-depth shell (a cavity) is flipped to inward
/// winding and merged into its containing solid's assembly.
///
/// Containment gates the geometry mutation, so it is deliberately strict — a
/// false "contained" would flip a shell inward and fuse it into another,
/// silently corrupting a good solid. A shell `i` is contained in `j` only when
/// BOTH are closed (winding is meaningful, and an open shell is never a valid
/// cavity) AND *every* sampled vertex of `i` tests strictly inside `j`
/// ([`shell_strictly_inside`]) — a single-probe test would merge a shell that
/// merely STRADDLES a curved container's boundary (the shells actually
/// intersect) into a nonsense self-intersecting "watertight" mesh — and the two
/// surfaces do not cross ([`ShellSurface::crosses`]). Ambiguous
/// (partly-in, partly-out) or open shells are left as their own standalone
/// Objects — the conservative, honest result. Only shells whose bounding boxes
/// hold this one's are asked, found through a [`BoxTree`], so disjoint parts
/// never pay for it, and a shell's parent is the SMALLEST-volume such
/// container (its immediate host).
fn reconstruct_solids(shells: Vec<Shell>) -> Vec<Assembly> {
    let closed: Vec<bool> = shells.iter().map(|s| is_closed_shell(&s.faces)).collect();
    let bboxes: Vec<Aabb> = shells
        .iter()
        .map(|s| Aabb::around(s.positions.iter().copied()))
        .collect();
    let by_place = BoxTree::new(bboxes.iter().copied());
    // |6× signed volume| — the tiebreak that picks the SMALLEST containing
    // shell (the immediate parent) among all that contain a given shell.
    let abs_vol6: Vec<f64> = shells
        .iter()
        .map(|s| shell_signed_volume6(s).abs())
        .collect();

    let surfaces: Vec<OnceCell<ShellSurface>> = shells.iter().map(|_| OnceCell::new()).collect();
    let surface = |i: usize| {
        surfaces[i].get_or_init(|| {
            let s = &shells[i];
            ShellSurface::new(
                &s.positions,
                s.faces.iter().enumerate().map(|(f, outer)| {
                    let holes = s.face_holes.get(f).map(Vec::as_slice).unwrap_or(&[]);
                    (outer.as_slice(), holes)
                }),
            )
        })
    };

    let interiors: Vec<OnceCell<ClosedShell>> = shells.iter().map(|_| OnceCell::new()).collect();
    let interior = |i: usize| {
        interiors[i].get_or_init(|| {
            let s = &shells[i];
            ClosedShell::new(&s.positions, s.faces.iter().map(Vec::as_slice))
        })
    };

    // parent[i] = the smallest closed shell strictly containing shell i, else None.
    let parent: Vec<Option<usize>> = (0..shells.len())
        .map(|i| {
            // An OPEN shell is never a cavity — it can't be a watertight void,
            // and flipping+merging a leaky shell would corrupt its host and
            // hide the actually-broken part. Force it to depth 0 (its own
            // standalone, correctly-leaky Object).
            if !closed[i] {
                return None;
            }
            let mut around = by_place.containing(&bboxes[i]);
            around.retain(|&j| j != i && closed[j]);
            around.sort_by(|&a, &b| abs_vol6[a].total_cmp(&abs_vol6[b]));
            around.into_iter().find(|&j| {
                shell_strictly_inside(&shells[i], interior(j)) && !surface(i).crosses(surface(j))
            })
        })
        .collect();
    drop((surfaces, interiors));

    // depth[i] = ancestor count in the nesting forest. Even = solid/island,
    // odd = cavity. The forest is acyclic (a strict container is strictly
    // larger), but a guard bounds the walk defensively.
    let depth: Vec<usize> = (0..shells.len())
        .map(|i| {
            let mut d = 0usize;
            let mut cur = parent[i];
            while let Some(p) = cur {
                d += 1;
                if d > shells.len() {
                    break;
                }
                cur = parent[p];
            }
            d
        })
        .collect();

    // Pass 1: each even-depth shell roots an assembly with its outward faces.
    let count = shells.len();
    let mut asm_of_shell: Vec<Option<usize>> = vec![None; count];
    let mut assemblies: Vec<Assembly> = Vec::new();
    let mut cavities: Vec<(usize, Shell)> = Vec::new();
    for (i, shell) in shells.into_iter().enumerate() {
        if depth[i].is_multiple_of(2) {
            asm_of_shell[i] = Some(assemblies.len());
            assemblies.push(assembly_from_shell(shell));
        } else {
            cavities.push((i, shell));
        }
    }
    // Pass 2: each odd-depth (cavity) shell is flipped inward and merged into
    // its containing solid's assembly (its parent is even-depth, so already
    // rooted an assembly in pass 1).
    for (i, shell) in cavities {
        match parent[i].and_then(|p| asm_of_shell[p]) {
            Some(ai) => merge_cavity_into(&mut assemblies[ai], &shell),
            // Unreachable (an odd-depth shell always has an even-depth
            // parent), but never drop geometry (rule 4): emit it as its
            // own solid instead.
            None => assemblies.push(assembly_from_shell(shell)),
        }
    }
    assemblies
}

/// A solid shell's outward faces as a fresh [`Assembly`] root.
fn assembly_from_shell(shell: Shell) -> Assembly {
    Assembly {
        positions: shell.positions,
        faces: shell.faces,
        face_holes: shell.face_holes,
    }
}

/// Append a cavity shell to a solid assembly, flipping every loop (outer +
/// holes) to inward winding so the kernel reads it as a void in the material.
/// Vertex indices are offset past the assembly's existing positions.
fn merge_cavity_into(asm: &mut Assembly, cavity: &Shell) {
    let base = asm.positions.len();
    asm.positions.extend(cavity.positions.iter().copied());
    for (fi, face) in cavity.faces.iter().enumerate() {
        asm.faces
            .push(face.iter().rev().map(|&v| v + base).collect());
        let holes = cavity.face_holes.get(fi).cloned().unwrap_or_default();
        asm.face_holes.push(
            holes
                .iter()
                .map(|h| h.iter().rev().map(|&v| v + base).collect())
                .collect(),
        );
    }
}

/// Six times the signed volume of a shell (divergence-theorem sum over its
/// faces, fan-triangulated). Sign follows winding: positive for an
/// outward-wound closed shell. Hole loops (from heal's coplanar merge) wind
/// opposite their face and subtract correctly, so they are included — omitting
/// them over-estimates the volume and can mis-order two near-equal shells,
/// picking the wrong immediate parent (and hence the wrong depth parity).
/// Only the magnitude is used (to order shells by size when picking a cavity's
/// immediate host).
fn shell_signed_volume6(shell: &Shell) -> f64 {
    let empty: Vec<Vec<usize>> = Vec::new();
    let mut v6 = 0.0;
    for (fi, face) in shell.faces.iter().enumerate() {
        let holes = shell.face_holes.get(fi).unwrap_or(&empty);
        for loop_ in std::iter::once(face).chain(holes.iter()) {
            for i in 1..loop_.len().saturating_sub(1) {
                let a = shell.positions[loop_[0]].to_vec();
                let b = shell.positions[loop_[i]].to_vec();
                let c = shell.positions[loop_[i + 1]].to_vec();
                v6 += a.dot(b.cross(c));
            }
        }
    }
    v6
}

/// Build a `MeshRecipe` from bare position/face/hole arrays. STL carries no
/// materials or UVs, so every face gets `NO_MATERIAL` and no UV frame. The
/// name is assigned by the caller once the final Object order is known.
fn recipe_from_arrays(
    positions: Vec<Point3>,
    faces: Vec<Vec<usize>>,
    face_holes: Vec<Vec<Vec<usize>>>,
) -> MeshRecipe {
    let n = faces.len();
    MeshRecipe {
        name: String::new(),
        positions,
        faces,
        face_materials: vec![NO_MATERIAL; n],
        // An empty frame list means every face falls back to the tessellator's
        // world_size UV.
        face_uv_frames: Vec::new(),
        face_holes,
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

/// True if every directed edge of `faces` has its reverse present too — the
/// same "fully paired half-edges" test `kernel::topo::Object::watertight`
/// applies. Used by [`reconstruct_solids`] to gate cavity classification on
/// closed shells only: an open shell is never a valid cavity, and only a
/// closed shell can host one (winding is meaningful only for a closed
/// surface). `Document::ingest` remains the authoritative source of the
/// `ImportReport::leaky` count the UI displays.
fn is_closed_shell(faces: &[Vec<usize>]) -> bool {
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

/// One geometrically-connected group of faces (positions compacted/local).
struct Shell {
    positions: Vec<Point3>,
    faces: Vec<Vec<usize>>,
    face_materials: Vec<u32>,
    face_corner_uvs: Vec<Vec<[f64; 2]>>,
    face_holes: Vec<Vec<Vec<usize>>>,
}

/// Partition welded faces into connected components by shared vertex id
/// (union-find), returning each component's compacted positions and faces in
/// first-face order (deterministic). Two faces are in the same shell iff
/// there is a chain of faces between them each sharing at least one welded
/// vertex with the next — i.e. genuine geometric touching, not merely
/// "close" — which is exactly what turns a downloaded multi-part plate into
/// one Object per part.
fn split_into_shells(
    positions: Vec<Point3>,
    mut faces: Vec<Vec<usize>>,
) -> Vec<(Vec<Point3>, Vec<Vec<usize>>)> {
    let mut uf = UnionFind::new(positions.len());
    for face in &faces {
        if let [first, rest @ ..] = face.as_slice() {
            for &v in rest {
                uf.union(*first, v);
            }
        }
    }

    let mut comp_of_root: std::collections::BTreeMap<usize, usize> =
        std::collections::BTreeMap::new();
    let mut comp_face_ids: Vec<Vec<usize>> = Vec::new();
    for (fi, face) in faces.iter().enumerate() {
        let Some(&v0) = face.first() else { continue };
        let root = uf.find(v0);
        let c = *comp_of_root.entry(root).or_insert_with(|| {
            comp_face_ids.push(Vec::new());
            comp_face_ids.len() - 1
        });
        comp_face_ids[c].push(fi);
    }

    // One vertex map shared by every shell and reset after each, so the
    // split stays linear however many shells there are.
    let mut local_id = vec![usize::MAX; positions.len()];
    comp_face_ids
        .into_iter()
        .map(|face_ids| {
            let mut kept = Vec::new();
            let mut used = Vec::new();
            let own_faces: Vec<Vec<usize>> = face_ids
                .into_iter()
                .map(|f| {
                    let mut face = std::mem::take(&mut faces[f]);
                    for v in &mut face {
                        if local_id[*v] == usize::MAX {
                            local_id[*v] = kept.len();
                            kept.push(positions[*v]);
                            used.push(*v);
                        }
                        *v = local_id[*v];
                    }
                    face
                })
                .collect();
            for v in used {
                local_id[v] = usize::MAX;
            }
            (kept, own_faces)
        })
        .collect()
}

/// Minimal union-find (path halving + union by size) over vertex indices,
/// local to shell-splitting. Both walks are loops: the vertex count comes
/// from the file, so nothing here may recurse once per vertex. Which index
/// ends up as a set's root carries no meaning (shells are ordered by first
/// face). Not shared with `mesh-heal`'s internal (private) union-find used
/// by `orient_outward` — that one is scoped to face indices within a single
/// already-connected shell, a different problem.
struct UnionFind {
    parent: Vec<usize>,
    size: Vec<usize>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        UnionFind {
            parent: (0..n).collect(),
            size: vec![1; n],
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
        let (mut ra, mut rb) = (self.find(a), self.find(b));
        if ra == rb {
            return;
        }
        if self.size[ra] > self.size[rb] {
            std::mem::swap(&mut ra, &mut rb);
        }
        self.parent[ra] = rb;
        self.size[rb] += self.size[ra];
    }
}

#[cfg(test)]
mod specs {
    use super::*;

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    /// Two triangles sharing an edge (a quad split diagonally) are one shell.
    #[test]
    fn touching_triangles_are_one_shell() {
        let positions = vec![p(0., 0., 0.), p(1., 0., 0.), p(1., 1., 0.), p(0., 1., 0.)];
        let faces = vec![vec![0, 1, 2], vec![0, 2, 3]];
        let shells = split_into_shells(positions, faces);
        assert_eq!(shells.len(), 1);
        assert_eq!(shells[0].1.len(), 2);
    }

    /// Two triangles with no shared vertex are two separate shells.
    #[test]
    fn disjoint_triangles_are_two_shells() {
        let positions = vec![
            p(0., 0., 0.),
            p(1., 0., 0.),
            p(0., 1., 0.),
            p(10., 10., 10.),
            p(11., 10., 10.),
            p(10., 11., 10.),
        ];
        let faces = vec![vec![0, 1, 2], vec![3, 4, 5]];
        let shells = split_into_shells(positions, faces);
        assert_eq!(shells.len(), 2);
        for (positions, faces) in &shells {
            assert_eq!(faces.len(), 1);
            assert_eq!(positions.len(), 3);
        }
    }

    #[test]
    fn closed_tetrahedron_is_closed() {
        // A tetrahedron: 4 faces, every edge shared by exactly two faces in
        // opposite directions.
        let faces = vec![vec![0, 2, 1], vec![0, 1, 3], vec![1, 2, 3], vec![2, 0, 3]];
        assert!(is_closed_shell(&faces));
    }

    #[test]
    fn open_triangle_is_not_closed() {
        let faces = vec![vec![0usize, 1, 2]];
        assert!(!is_closed_shell(&faces));
    }

    /// The span limit gives way to float rounding, and both to the floor.
    #[test]
    fn the_weld_tolerance_never_goes_below_float_rounding_or_the_floor() {
        // Half a millimeter, a kilometer out: the span allows 5e-7, but
        // neighboring f32 values are 6e-5 apart.
        let far = stl_weld_tol(&[p(1000., 0., 0.), p(1000.0005, 0.0005, 0.)]);
        let step = f64::from(1000f32.next_up()) - 1000.0;
        assert!(far > step, "{far} is under one float step ({step})");
        assert!(far < 0.0005, "{far} would weld the part away");
        // A speck at the origin: every relative limit is far smaller.
        assert_eq!(stl_weld_tol(&[p(0., 0., 0.), p(1e-6, 0., 0.)]), 1e-7);
        // An ordinary part keeps the magnitude rule.
        assert_eq!(stl_weld_tol(&[p(0., 0., 0.), p(1., 1., 1.)]), 1e-6);
    }
}
