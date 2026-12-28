// Outside the determinism-critical kernel scope (kernel / inference /
// tessellate / mesh-heal). The one transcendental here converts an exported
// color from sRGB; it writes a file and never reaches a document. The
// workspace clippy.toml ban is suppressed here deliberately.
#![allow(clippy::disallowed_methods)]

//! STL, 3MF, GLB, and USDZ writers for `hew.doc.export` (docs/agents/HEW_API.md
//! §7, `format` "stl" | "3mf" | "glb" (alias "gltf") | "usdz") — shared by
//! every host
//! that implements the command (`crates/hew-cli`'s `CliHost`,
//! `crates/wasm-api`'s `LiveHost`, and `crates/wasm-api`'s interactive
//! `Scene::export` used directly by the desktop app's File > Export),
//! since the writers themselves have nothing host-specific about them: a
//! document in, bytes out. This is now the ONLY set of mesh exporters in
//! the tree — the app's former TypeScript writers
//! (`app/src/io/exporters/{stlExport,threeMfExport,gltfExport}.ts`, which
//! ran over the live three.js scene) have been retired in its favor; their
//! test coverage lives on as this module's own tests.
//!
//! This crate deliberately does NOT depend on `crates/api`: pulling the
//! API layer in here would drag its refusal machinery, and this crate's
//! own `zip`/`serde_json` dependency chain, into places that should not
//! have them (DEVELOPMENT.md rule 1 — kernel-class crates stay clear of
//! the API layer). Instead, failures are a local [`ExportError`] that
//! exposes just what a host needs to build its own typed refusal: a
//! stable machine [`ExportError::name`] and a human
//! [`ExportError::message`]. Those names are a published protocol
//! contract (`crates/api/src/registry.rs`'s `hew.doc.export` refusal
//! inventory, docs/API_REFERENCE.gen.md) — pinned byte-identical by this
//! module's own tests.
//!
//! The 3MF and GLB writers share [`collect_export_solids`]: the same
//! traversal [`export_stl`] uses (`visible_object_ids` plus every placed
//! instance's definition members, poses baked in, winding flipped under a
//! reflected instance pose, triangles from
//! `tessellate::export_triangles_with_faces`) — kept as one named
//! [`ExportSolid`] per solid instead of STL's flattened anonymous soup,
//! since both formats keep per-part structure, and additionally carrying
//! one resolved color/material/UV per triangle (see "Materials" below).
//!
//! **Non-solid inclusion.** Every writer takes a `solids_only` flag.
//! `hew.doc.export` (the headless CLI and the live-API dispatch command)
//! always passes `true`: a non-interactive caller has no dialog to warn it
//! first, so a leaky object is dropped rather than silently handed back in
//! a file it didn't ask to review (`export_stl`'s long-standing behavior);
//! [`open_objects`] names what was dropped, for the command's result.
//! The desktop app's own `Scene::export` passes `false`, matching what its
//! retired TypeScript writers always did: the Object Info / solid-gating
//! dialog (`app/src/App.tsx`'s `collectNonSolidObjects`) WARNS about
//! non-solid objects before an STL/3MF export and never gates glTF at all,
//! but in every case the export itself has always included them — the
//! warning names the risk, it does not filter the file. Switching the app
//! onto solids-only writers here would have silently started dropping
//! geometry the app used to include.
//!
//! **Materials.** A face's effective material is its own
//! (`Face::material`) falling back to its object's
//! (`Object::default_material`), then the document's palette
//! (`Document::materials`) — the exact resolution `crates/tessellate`'s own
//! `tessellate()` uses for the live viewport, so a painted model exports
//! the same colors it renders with. A re-faceted cylinder band (true
//! curves, `segments_per_turn != 0`) has no single originating face for
//! its resampled triangles (the re-facet deliberately abandons the
//! original per-facet boundaries); those triangles take on the material of
//! the band's first face in slot order (see
//! `tessellate::export_triangles_with_faces`) — exact when a curved wall
//! is uniformly painted (the common case), an honest, documented
//! approximation when it is not. UV coordinates (for GLB textures) use the
//! same per-face `UvFrame`/planar-`world_size` projection `tessellate()`
//! uses, evaluated at each exported vertex's position — exact for stored
//! facets, approximate on a re-faceted band for the reason above.
//!
//! **Session normalization.** `Document::open_explode_session`/`open_group_
//! session` bake an entered definition's members into world-owned objects
//! for the session's duration and HIDE the entered placement (every other
//! placement stays live and renders the session's world content through
//! its own pose — ARCHITECTURE.md 2.11). `visible_object_ids`/
//! `instance_ids` (this traversal's own inputs) honor that hiding, and
//! the sibling expansion is a render-time view of baked world coordinates,
//! so exporting mid-session used to silently drop the hidden placement (and
//! every sibling, when sessions still hid them all) — a live `hew.doc.export`
//! disagreed with `hew.doc.save` about what the document even was, though
//! `save` was always correct: `Document::save_for_persistence` already
//! normalized against exactly this by writing a session-closed clone
//! instead of the live document. Every entry point below opens with
//! `Document::session_closed` for the same reason `save_for_persistence`
//! does — a live export must see what a live save sees (docs/agents/HEW_API.md:
//! "the same command produces the same file headless or live").

mod exif;

use kernel::{
    Document, FaceId, MaterialId, MaterialPalette, Object, Point3, RenderRoot, Rgba8, Transform,
    Vec3,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;

// ----------------------------------------------------------------- errors

/// Typed export failures — this crate has no host of its own to turn
/// these into a refusal, so it hands back the two things one needs: the
/// stable machine [`name`](ExportError::name) and a human
/// [`message`](ExportError::message).
#[derive(Debug)]
pub enum ExportError {
    /// No object survived the traversal (an empty document, or every
    /// object hidden or excluded by solids_only).
    NothingToExport,
    /// Re-faceting a solid failed outright.
    Failed(tessellate::TessellateError),
    /// STL cannot hold finite coordinates, or a solid's topology and volume
    /// at its millimeter f32 precision. No partial file is returned.
    StlIntegrity(&'static str),
    /// [`export`]'s format dispatch saw a `format` none of the writers
    /// recognize.
    UnsupportedFormat(String),
    /// A selection root holds more leaf placements than one occurrence
    /// walk lists (`Document::occurrences`'s cap).
    TooManyOccurrences,
}

impl ExportError {
    /// The stable machine name (§4.4's `refusal` field) — byte-identical
    /// to what `hew.doc.export`'s refusal inventory has always declared,
    /// pinned by this module's own tests.
    pub fn name(&self) -> &'static str {
        match self {
            ExportError::NothingToExport => "nothing_to_export",
            ExportError::Failed(_) => "export_failed",
            ExportError::StlIntegrity(_) => "export_failed",
            ExportError::UnsupportedFormat(_) => "host_capability_missing",
            ExportError::TooManyOccurrences => "too_many_occurrences",
        }
    }

    /// The plain-language explanation.
    pub fn message(&self) -> String {
        match self {
            ExportError::NothingToExport => {
                "This document has no faces to export. Hidden objects and open (non-watertight) objects are left out. Check the Object Info panel for open objects.".to_string()
            }
            ExportError::Failed(e) => format!("re-faceting object failed: {e}"),
            ExportError::StlIntegrity(reason) => format!(
                "STL export cannot preserve this mesh: {reason}. No file was produced. \
                 Check the geometry, move the model closer to the origin, or use a higher-precision format such as 3MF."
            ),
            ExportError::UnsupportedFormat(format) => {
                format!("Unrecognized export format \"{format}\".")
            }
            ExportError::TooManyOccurrences => {
                "That selection holds more placed parts than one export can list. Select fewer parts.".to_string()
            }
        }
    }
}

// -------------------------------------------------------------- dispatch

/// Exports `doc` to `format` (`"stl" | "3mf" | "glb" | "gltf"` (alias) |
/// "usdz"` — `hew.doc.export`'s registry entry declares exactly these,
/// every writer that implements one implementing both of an alias pair),
/// routing to the matching writer below. The one call every host makes; an
/// unrecognized `format` answers [`ExportError::UnsupportedFormat`], which
/// maps to the same `host_capability_missing` name the API surface already
/// uses for "this host can't do that."
/// `solids_only` — see the module doc's "Non-solid inclusion" section:
/// `true` for `hew.doc.export` (headless/live-API dispatch), `false` for
/// the desktop app's interactive `Scene::export`.
pub fn export(
    doc: &Document,
    format: &str,
    segments_per_turn: u32,
    solids_only: bool,
    cages: bool,
) -> Result<Vec<u8>, ExportError> {
    // Session normalization (module doc, "Session normalization"): a live
    // export must see what a live save sees.
    let normalized = doc.session_closed();
    let roots = world_roots(&normalized);
    export_roots(
        &normalized,
        &roots,
        format,
        segments_per_turn,
        solids_only,
        true,
        cages,
    )
}

/// Exports only `roots` (`hew.doc.export`'s `selection`, docs/agents/HEW_API.md
/// §7): a group root gathers its leaves, an instance root its definition's
/// leaves through its world pose, an object itself, and a definition root
/// its leaves at the identity pose. The roots are read against `doc` as
/// given — they were resolved against it — so, unlike [`export`], an open
/// session is not closed first. [`export`] is this with every world root of
/// the session-closed document. `cages` as for [`export`].
pub fn export_occurrences(
    doc: &Document,
    roots: &[RenderRoot],
    format: &str,
    segments_per_turn: u32,
    solids_only: bool,
    cages: bool,
) -> Result<Vec<u8>, ExportError> {
    export_roots(
        doc,
        roots,
        format,
        segments_per_turn,
        solids_only,
        false,
        cages,
    )
}

/// An object a `solids_only` export leaves out because it is not a closed
/// solid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenObject {
    /// The object, one per entry however often it is placed.
    pub object: kernel::ObjectId,
    /// How many of its placements the export leaves out.
    pub placements: usize,
}

/// The open objects a `solids_only` export of the same `selection` leaves
/// out, in export order: what [`export_occurrences`] skips for
/// `Some(roots)`, and what [`export`] skips for `None`. Empty when the file
/// holds everything it was asked for.
pub fn open_objects(
    doc: &Document,
    selection: Option<&[RenderRoot]>,
) -> Result<Vec<OpenObject>, ExportError> {
    let (doc, roots) = match selection {
        Some(roots) => (std::borrow::Cow::Borrowed(doc), roots.to_vec()),
        // As `export`: read with every open session closed.
        None => {
            let closed = doc.session_closed();
            let roots = world_roots(&closed);
            (closed, roots)
        }
    };
    let mut out: Vec<OpenObject> = Vec::new();
    let mut at: BTreeMap<kernel::ObjectId, usize> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for root in &roots {
        for leaf in root_leaves(&doc, root, selection.is_some().then_some(&mut seen))? {
            if doc.object(leaf.object).is_none() || doc.object_solid(leaf.object) {
                continue;
            }
            let i = *at.entry(leaf.object).or_insert_with(|| {
                out.push(OpenObject {
                    object: leaf.object,
                    placements: 0,
                });
                out.len() - 1
            });
            out[i].placements += 1;
        }
    }
    Ok(out)
}

/// The shared body of [`export`] and [`export_occurrences`]. `whole`:
/// the roots are every world root of `doc` (they never overlap), so each
/// instance takes the render walk's own expansion; otherwise every root is
/// walked as an occurrence and a leaf placement two roots reach (a group
/// and one of its members, an id named twice) is exported once.
fn export_roots(
    doc: &Document,
    roots: &[RenderRoot],
    format: &str,
    segments_per_turn: u32,
    solids_only: bool,
    whole: bool,
    cages: bool,
) -> Result<Vec<u8>, ExportError> {
    match format {
        "stl" => stl_from_roots(doc, roots, segments_per_turn, solids_only, whole, cages),
        "3mf" => {
            let solids =
                collect_export_solids(doc, roots, segments_per_turn, solids_only, whole, cages)?;
            write_3mf(&solids).ok_or(ExportError::NothingToExport)
        }
        "glb" | "gltf" => {
            let solids =
                collect_export_solids(doc, roots, segments_per_turn, solids_only, whole, cages)?;
            write_glb(&solids, doc.materials()).ok_or(ExportError::NothingToExport)
        }
        "usdz" => {
            let solids =
                collect_export_solids(doc, roots, segments_per_turn, solids_only, whole, cages)?;
            write_usdz(&solids, doc.materials()).ok_or(ExportError::NothingToExport)
        }
        other => Err(ExportError::UnsupportedFormat(other.to_string())),
    }
}

/// Every shown world root of `doc` in the whole-document traversal's order:
/// each live world object (grouped ones included, flat), then each world
/// instance. What the person has hidden is left out, by the rule the
/// viewport and renders draw by (`Document::hidden_leaves`): user-hidden
/// nodes, everything under a hidden group, and everything under a hidden tag.
fn world_roots(doc: &Document) -> Vec<RenderRoot> {
    let (hidden_objects, hidden_instances) = doc.hidden_leaves();
    let hidden_objects: BTreeSet<_> = hidden_objects.into_iter().collect();
    let hidden_instances: BTreeSet<_> = hidden_instances.into_iter().collect();
    let objects = doc
        .visible_object_ids()
        .into_iter()
        .filter(|id| !hidden_objects.contains(id))
        .map(kernel::NodeId::Object);
    let instances = doc
        .instance_ids()
        .into_iter()
        .filter(|id| !hidden_instances.contains(id))
        .map(kernel::NodeId::Instance);
    objects
        .chain(instances)
        .filter_map(|n| doc.occurrence_at(&[], n))
        .map(RenderRoot::Occurrence)
        .collect()
}

/// What one root exports: its leaf objects, each with the pose that maps it
/// to world space (`None` for a world object, whose geometry already is),
/// and the instance-style display name its part takes, if any.
struct Leaf {
    object: kernel::ObjectId,
    pose: Option<Transform>,
    /// The material the leaf inherits from the placements above it
    /// (`Document::inherited_material`).
    inherited: Option<MaterialId>,
    /// `Some` for a leaf of an instance or definition: the part is named
    /// after it the way an instance's members always were.
    placement: Option<PlacementLabel>,
}

/// The instance or definition a leaf's part is named after.
#[derive(Clone)]
struct PlacementLabel {
    name: Option<String>,
    /// The name of the placed definition, which stands in for a missing
    /// instance name in GLB.
    definition: Option<String>,
    /// Whether it exports more than one leaf, so each part's name has to
    /// say which member it is.
    multi_member: bool,
}

/// Identifies one leaf placement across roots: the definition a
/// definition root draws at identity (`None` for a placement), the
/// instances above the leaf, and the leaf object.
type LeafKey = (
    Option<kernel::ComponentId>,
    Vec<kernel::InstanceId>,
    kernel::ObjectId,
);

/// One root's leaves. With `seen` (a selection), every root is walked as
/// an occurrence and a leaf placement already exported under an earlier
/// root is skipped; without it (the whole document, whose roots never
/// overlap), a world object exports as stored and an instance takes the
/// render walk's own expansion, less the members hidden inside its
/// definition. A selection keeps hidden geometry: it names what to export. A selected group names each instance's parts after that
/// instance, as the whole-document export does by taking grouped instances
/// as roots of their own.
fn root_leaves(
    doc: &Document,
    root: &RenderRoot,
    seen: Option<&mut BTreeSet<LeafKey>>,
) -> Result<Vec<Leaf>, ExportError> {
    let definition_name = |i: kernel::InstanceId| {
        doc.instance_def(i)
            .and_then(|d| doc.component_name(d))
            .map(str::to_string)
    };
    // The root's instance or definition name, and its definition's.
    let root_name = match root {
        RenderRoot::Definition(def) => {
            let name = doc.component_name(*def).map(str::to_string);
            Some((name.clone(), name))
        }
        RenderRoot::Occurrence(occ) => match occ.node {
            kernel::NodeId::Instance(i) => {
                Some((doc.instance_name(i).map(str::to_string), definition_name(i)))
            }
            _ => None,
        },
    };
    if let Some(seen) = seen {
        let marker = match root {
            RenderRoot::Definition(def) => Some(*def),
            RenderRoot::Occurrence(_) => None,
        };
        let kept: Vec<_> = doc
            .render_root_leaves(root, true)
            .map_err(|e| match e {
                kernel::DocumentError::TooManyOccurrences => ExportError::TooManyOccurrences,
                _ => ExportError::NothingToExport,
            })?
            .into_iter()
            .filter(|(o, _, path)| seen.insert((marker, path.clone(), *o)))
            .collect();
        // The instance directly under a group root that each leaf is in.
        let grouped = |path: &[kernel::InstanceId]| match root {
            RenderRoot::Occurrence(occ) if matches!(occ.node, kernel::NodeId::Group(_)) => {
                path.get(occ.path.len()).copied()
            }
            _ => None,
        };
        let mut members: BTreeMap<kernel::InstanceId, usize> = BTreeMap::new();
        for (_, _, path) in &kept {
            if let Some(i) = grouped(path) {
                *members.entry(i).or_default() += 1;
            }
        }
        let multi_member = kept.len() > 1;
        return Ok(kept
            .into_iter()
            .map(|(object, pose, path)| Leaf {
                object,
                pose: Some(pose),
                inherited: doc.inherited_material(&path),
                placement: match grouped(&path) {
                    Some(i) => Some(PlacementLabel {
                        name: doc.instance_name(i).map(str::to_string),
                        definition: definition_name(i),
                        multi_member: members[&i] > 1,
                    }),
                    None => root_name.clone().map(|(name, definition)| PlacementLabel {
                        name,
                        definition,
                        multi_member,
                    }),
                },
            })
            .collect());
    }
    let leaves: Vec<(kernel::ObjectId, Option<Transform>, Option<MaterialId>)> = match root {
        RenderRoot::Definition(def) => doc
            .expanded_def_placements(*def)
            .into_iter()
            .zip(doc.expanded_def_placements_inherited(*def, None))
            .map(|((o, t), m)| (o, Some(t), m))
            .collect(),
        RenderRoot::Occurrence(occ) => match occ.node {
            kernel::NodeId::Object(o) => vec![(o, None, None)],
            kernel::NodeId::Instance(i) => match (doc.instance_def(i), doc.instance_pose(i)) {
                (Some(def), Some(pose)) => doc
                    .expanded_def_placements(def)
                    .into_iter()
                    .zip(doc.instance_expanded_inherited(i))
                    .zip(doc.expanded_def_placements_shown(def))
                    .filter(|&(_, shown)| shown)
                    .map(|(((o, local), m), _)| (o, Some(local.then(&pose)), m))
                    .collect(),
                _ => Vec::new(),
            },
            kernel::NodeId::Group(_) => Vec::new(),
        },
    };
    let placement = root_name.map(|(name, definition)| PlacementLabel {
        name,
        definition,
        multi_member: leaves.len() > 1,
    });
    Ok(leaves
        .into_iter()
        .map(|(object, pose, inherited)| Leaf {
            object,
            pose,
            inherited,
            placement: placement.clone(),
        })
        .collect())
}

// -------------------------------------------------------- shared collection

/// Triangles, the source face of each, and a normal per corner.
type ObjectTriangles = (Vec<f64>, Vec<FaceId>, Vec<f64>);

/// One object's export triangles (9 `f64`s each, object-local, CCW from
/// outside) with the source face of each and a normal per corner: its
/// Smooth surface when it has a Smooth level and `cages` is off (each subdivided quad split along its
/// 0–2 diagonal, closed by construction), else its own faces at
/// `segments_per_turn`. The normals are left empty unless `with_normals`.
fn object_triangles(
    doc: &Document,
    id: kernel::ObjectId,
    obj: &Object,
    segments_per_turn: u32,
    cages: bool,
    with_normals: bool,
) -> Result<ObjectTriangles, ExportError> {
    let level = doc.smooth_level(id);
    if level == 0 || cages {
        return if with_normals {
            tessellate::export_triangles_with_normals(obj, segments_per_turn)
        } else {
            tessellate::export_triangles_with_faces(obj, segments_per_turn)
                .map(|(tris, faces)| (tris, faces, Vec::new()))
        }
        .map_err(ExportError::Failed);
    }
    let m = kernel::subdiv::subdivide(obj, level)
        .map_err(|e| ExportError::Failed(tessellate::TessellateError::Subdivide(e)))?;
    // The normals `tessellate_smoothed` draws.
    let corner = with_normals.then(|| kernel::subdiv::corner_normals(&m));
    let mut tris = Vec::with_capacity(m.faces.len() * 18);
    let mut faces = Vec::with_capacity(m.faces.len() * 2);
    let mut normals = Vec::new();
    for (face, (f, &src)) in m.faces.iter().zip(&m.source).enumerate() {
        for k in 1..f.len() - 1 {
            for i in [0, k, k + 1] {
                let p = m.points[f[i] as usize];
                tris.extend([p.x, p.y, p.z]);
                if let Some(corner) = &corner {
                    let n = corner[face][i];
                    normals.extend([n.x, n.y, n.z]);
                }
            }
            faces.push(src);
        }
    }
    Ok((tris, faces, normals))
}

/// One exported solid: a display name plus its world-space triangle soup
/// (meters, 9 `f64`s per triangle, CCW from outside) — pose baked in,
/// winding flipped under a mirrored (negative-determinant) instance pose —
/// plus one resolved color/material/UV-pair per triangle (module doc,
/// "Materials"): `colors` and `materials` have one entry per triangle;
/// `uvs` has one `[u, v]` per vertex (3 per triangle, same winding order as
/// `triangles`).
pub(crate) struct ExportSolid {
    pub name: String,
    /// The GLB node's name where it differs from `name`: an unnamed
    /// instance goes by its definition. 3MF and USDZ read `name` only.
    pub glb_name: Option<String>,
    /// The innermost definition the object belongs to, for GLB's `extras`.
    pub component: Option<String>,
    /// A unit normal per vertex of `triangles`, world space. GLB only.
    pub normals: Vec<f64>,
    pub triangles: Vec<f64>,
    pub colors: Vec<Rgba8>,
    pub materials: Vec<Option<MaterialId>>,
    pub uvs: Vec<[f32; 2]>,
    /// Whether the source object is a solid. An open one is drawn from both
    /// sides in Hew, so the formats that cull back faces say so for it.
    pub watertight: bool,
}

/// A face's effective material: its own, else its object's default
/// (`Object::default_material`), else what its placement passes down
/// (`inherited`) — the same fallback `tessellate_with()` uses for the live
/// viewport (crates/tessellate/src/lib.rs).
fn resolve_face_material(
    object: &Object,
    fid: FaceId,
    inherited: Option<MaterialId>,
) -> Option<MaterialId> {
    object.faces()[fid]
        .material
        .or(object.default_material())
        .or(inherited)
}

/// A material's resolved display color, falling back to
/// [`tessellate::DEFAULT_MATERIAL_RGBA`] for an unpainted face or a stale
/// id — never fabricated, the exact neutral gray the viewport itself falls
/// back to.
fn resolve_color(material_id: Option<MaterialId>, palette: &MaterialPalette) -> Rgba8 {
    material_id
        .and_then(|id| palette.get(id))
        .map(|m| m.color)
        .unwrap_or(tessellate::DEFAULT_MATERIAL_RGBA)
}

/// A point's UV under a face's own mapping: its `UvFrame` when the face has
/// one (imported texcoords), else the Object's own projection
/// (`kernel::TextureAxes`), one tile per the material's texture `world_size` (1×1 m for an untextured/unpainted
/// face) — the identical two-branch resolution `tessellate()` applies per
/// vertex (crates/tessellate/src/lib.rs), evaluated here at whatever
/// position the caller has (a stored facet's own vertex, or a re-faceted
/// band's resampled station).
fn resolve_uv(
    object: &Object,
    fid: FaceId,
    material_id: Option<MaterialId>,
    palette: &MaterialPalette,
    p: Point3,
) -> [f32; 2] {
    let face = &object.faces()[fid];
    if let Some(frame) = face.uv_frame {
        let uv = frame.apply(p);
        return [uv[0] as f32, uv[1] as f32];
    }
    let world_size = material_id
        .and_then(|id| palette.get(id))
        .and_then(|m| m.texture.as_ref())
        .map(|t| t.world_size)
        .unwrap_or([1.0, 1.0]);
    let uv = object
        .texture_axes()
        .projection(face.plane.normal())
        .uv(p, world_size);
    [uv[0] as f32, uv[1] as f32]
}

/// Resolves color/material/UV for every triangle in `raw` (9 `f64`s each,
/// object-local), given the parallel per-triangle `face_ids`
/// `tessellate::export_triangles_with_faces` returns. `vertex_order`
/// selects which of a triangle's 3 vertices to read UVs from in which
/// order — `[0, 1, 2]` normally, `[0, 2, 1]` under a mirrored instance pose
/// so the emitted UVs stay aligned with the (also-reordered) positions.
fn resolve_triangle_materials(
    object: &Object,
    palette: &MaterialPalette,
    raw: &[f64],
    face_ids: &[FaceId],
    vertex_order: [usize; 3],
    inherited: Option<MaterialId>,
) -> (Vec<Rgba8>, Vec<Option<MaterialId>>, Vec<[f32; 2]>) {
    let tri_count = face_ids.len();
    let mut colors = Vec::with_capacity(tri_count);
    let mut materials = Vec::with_capacity(tri_count);
    let mut uvs = Vec::with_capacity(tri_count * 3);
    for (t, &fid) in face_ids.iter().enumerate() {
        let mat_id = resolve_face_material(object, fid, inherited);
        colors.push(resolve_color(mat_id, palette));
        materials.push(mat_id);
        let o = t * 9;
        let verts = [
            Point3::new(raw[o], raw[o + 1], raw[o + 2]),
            Point3::new(raw[o + 3], raw[o + 4], raw[o + 5]),
            Point3::new(raw[o + 6], raw[o + 7], raw[o + 8]),
        ];
        for &i in &vertex_order {
            uvs.push(resolve_uv(object, fid, mat_id, palette, verts[i]));
        }
    }
    (colors, materials, uvs)
}

/// Walks the roots' solids exactly as [`export_stl`] does, but keeps one
/// named [`ExportSolid`] per world object and per placed instance member
/// rather than flattening everything into one soup. Display names prefer
/// the document's own object/instance names (`hew.query`'s own source,
/// `Document::object_name`/`instance_name`), falling back to a stable
/// `Object N` counter — deliberately a plain export-local ordinal rather
/// than the kernel's internal handle, which is not a meaningful label to a
/// human opening the file in another tool.
pub(crate) fn collect_export_solids(
    doc: &Document,
    roots: &[RenderRoot],
    segments_per_turn: u32,
    solids_only: bool,
    whole: bool,
    cages: bool,
) -> Result<Vec<ExportSolid>, ExportError> {
    let mut solids: Vec<ExportSolid> = Vec::new();
    let palette = doc.materials();
    let mut seen = BTreeSet::new();

    for root in roots {
        for leaf in root_leaves(doc, root, (!whole).then_some(&mut seen))? {
            let Leaf {
                object: member,
                pose,
                inherited,
                placement,
            } = leaf;
            let watertight = doc.object_solid(member);
            if solids_only && !watertight {
                continue;
            }
            let Some(obj) = doc.object(member) else {
                continue;
            };
            let flip = pose.is_some_and(|p| p.determinant() < 0.0);
            let vertex_order: [usize; 3] = if flip { [0, 2, 1] } else { [0, 1, 2] };
            let (raw, face_ids, local_normals) =
                object_triangles(doc, member, obj, segments_per_turn, cages, true)?;
            if raw.is_empty() {
                continue;
            }
            let (colors, materials, uvs) =
                resolve_triangle_materials(obj, palette, &raw, &face_ids, vertex_order, inherited);
            let mut normals = local_normals;
            if let Some(pose) = pose {
                normals = normals
                    .chunks(9)
                    .flat_map(|tri| {
                        vertex_order.map(|i| {
                            let n = Vec3::new(tri[i * 3], tri[i * 3 + 1], tri[i * 3 + 2]);
                            let n = pose.apply_normal(n);
                            n.normalized().unwrap_or(n)
                        })
                    })
                    .flat_map(|n| [n.x, n.y, n.z])
                    .collect();
            }
            let triangles = match pose {
                None => raw,
                Some(pose) => {
                    let mut triangles = Vec::with_capacity(raw.len());
                    for tri in raw.chunks(9) {
                        let verts = [
                            Point3::new(tri[0], tri[1], tri[2]),
                            Point3::new(tri[3], tri[4], tri[5]),
                            Point3::new(tri[6], tri[7], tri[8]),
                        ];
                        for &i in &vertex_order {
                            let p = pose.apply_point(verts[i]);
                            triangles.push(p.x);
                            triangles.push(p.y);
                            triangles.push(p.z);
                        }
                    }
                    triangles
                }
            };
            let member_name = doc.object_name(member).map(str::to_string);
            // Mirrors threeMfExport.ts's `collectExportParts` naming table:
            // a single-member instance is named after the instance alone; a
            // multi-member one qualifies with the member's own name (or a
            // stable ordinal if the member itself is unnamed). Anything else
            // is named after the object itself.
            let ordinal = solids.len() + 1;
            let part_name = |instance: Option<(&str, bool)>| match (instance, &member_name) {
                (Some((inst, false)), _) => inst.to_string(),
                (Some((inst, true)), Some(member_n)) => format!("{inst} · {member_n}"),
                (Some((inst, true)), None) => format!("{inst} · Object {ordinal}"),
                (_, Some(member_n)) => member_n.clone(),
                (_, None) => format!("Object {ordinal}"),
            };
            let label = placement.as_ref();
            let instance = label.and_then(|p| Some((p.name.as_deref()?, p.multi_member)));
            let name = part_name(instance);
            let glb_name = label
                .filter(|p| p.name.is_none())
                .and_then(|p| Some(part_name(Some((p.definition.as_deref()?, p.multi_member)))));
            let component = doc
                .object_owner_component(member)
                .and_then(|d| doc.component_name(d))
                .map(str::to_string);
            solids.push(ExportSolid {
                name,
                glb_name,
                component,
                normals,
                triangles,
                colors,
                materials,
                uvs,
                watertight,
            });
        }
    }

    Ok(solids)
}

// -------------------------------------------------------------------- STL

/// Builds a binary STL from the document's objects: top-level objects plus
/// every placed instance's definition members, poses baked in and winding
/// flipped under a mirrored (negative-determinant) pose — the same recipe
/// the retired `app/src/io/exporters/stlExport.ts`'s `collectKernelTriangles`
/// used (docs/design/api-kernel-map.md §6.3). When `solids_only` is set,
/// non-watertight objects are left out entirely (never a leaky STL) —
/// `hew.doc.export`'s behavior, with no dialog of its own to have warned
/// the caller first; the desktop app instead warns via its own solid-gating
/// dialog and passes `false` here (module doc, "Non-solid inclusion"),
/// exactly matching what its retired TypeScript writer always exported. If
/// nothing survives, refuses [`ExportError::NothingToExport`] rather than
/// writing an empty file.
///
/// Kept independent of [`collect_export_solids`] rather than built on top
/// of it: STL flattens every solid into one anonymous soup (no per-object
/// names, unlike 3MF/GLB, and no material either — module doc), so there is
/// nothing named or painted to collect — the traversal is duplicated, not
/// shared, deliberately mirroring `stlExport.ts`'s own flattened soup.
pub fn export_stl(
    doc: &Document,
    segments_per_turn: u32,
    solids_only: bool,
    cages: bool,
) -> Result<Vec<u8>, ExportError> {
    // Session normalization (module doc, "Session normalization"): a live
    // export must see what a live save sees.
    let normalized = doc.session_closed();
    let roots = world_roots(&normalized);
    stl_from_roots(
        &normalized,
        &roots,
        segments_per_turn,
        solids_only,
        true,
        cages,
    )
}

fn stl_from_roots(
    doc: &Document,
    roots: &[RenderRoot],
    segments_per_turn: u32,
    solids_only: bool,
    whole: bool,
    cages: bool,
) -> Result<Vec<u8>, ExportError> {
    let mut soup: Vec<f64> = Vec::new();
    // Validate each claimed solid independently: STL flattens the scene,
    // and independent objects/placements may legitimately share coordinates.
    let mut closed_ranges: Vec<std::ops::Range<usize>> = Vec::new();
    let mut any_solid = false;
    let mut seen = BTreeSet::new();
    for root in roots {
        for leaf in root_leaves(doc, root, (!whole).then_some(&mut seen))? {
            let (member, pose) = (leaf.object, leaf.pose);
            if solids_only && !doc.object_solid(member) {
                continue;
            }
            let Some(obj) = doc.object(member) else {
                continue;
            };
            let (triangles, _, _) =
                object_triangles(doc, member, obj, segments_per_turn, cages, false)?;
            any_solid = true;
            let start = soup.len() / 9;
            if let Some(pose) = pose {
                let flip = pose.determinant() < 0.0;
                for tri in triangles.chunks(9) {
                    let verts = [
                        Point3::new(tri[0], tri[1], tri[2]),
                        Point3::new(tri[3], tri[4], tri[5]),
                        Point3::new(tri[6], tri[7], tri[8]),
                    ];
                    let order: [usize; 3] = if flip { [0, 2, 1] } else { [0, 1, 2] };
                    for &i in &order {
                        let p = pose.apply_point(verts[i]);
                        soup.push(p.x);
                        soup.push(p.y);
                        soup.push(p.z);
                    }
                }
            } else {
                soup.extend(triangles);
            }
            if doc.object_solid(member) {
                closed_ranges.push(start..soup.len() / 9);
            }
        }
    }

    if !any_solid {
        return Err(ExportError::NothingToExport);
    }

    write_binary_stl(&soup, &closed_ranges)
}

/// One triangle as converted for STL: its written normal (`None` if it is a
/// sliver the file cannot hold), the `f32` corners, and the exact millimeter
/// `f64` corners it came from.
type ConvertedTriangle = (Option<[f32; 3]>, [f32; 9], [f64; 9]);

/// Millimeter-scale binary STL layout (docs/design/api-kernel-map.md §6.3;
/// mirrors `app/src/io/exporters/stlExport.ts`'s `writeBinaryStl`): an
/// 80-byte header, a `u32` triangle count, then 50 bytes per triangle (3×f32
/// normal, 3×3×f32 vertices, a zero `u16` attribute count). Every triangle
/// whose finite corners and winding survive f32 conversion is written,
/// however small; there is no area gate. A triangle that collapses or
/// flips in rounding ([`writes_forward`]) covers no area the file can
/// hold and is omitted, never written with a normal that contradicts its
/// vertices. Normals come from the serialized corners. Non-finite or
/// overflowing coordinates refuse the whole file, as does a claimed
/// solid (each range) that rounding itself damages: a topological defect
/// or a lost volume that the exact `f64` mesh did not have, judged with
/// the omitted slivers included ([`check_solid_survives_conversion`]).
/// Defects the model already had are exported as the model is. Explicit
/// open surfaces retain the interactive export's existing inclusion
/// policy.
/// `soup` is meters, 9 f64s per triangle, CCW from outside.
fn write_binary_stl(
    soup: &[f64],
    closed_ranges: &[std::ops::Range<usize>],
) -> Result<Vec<u8>, ExportError> {
    const HEADER_BYTES: usize = 80;
    const METERS_TO_MM: f64 = 1000.0;
    if !soup.len().is_multiple_of(9) {
        return Err(ExportError::StlIntegrity("incomplete triangle data"));
    }
    // Every triangle, in soup order: `Some(normal)` if it is written,
    // `None` if it is a sliver the file cannot hold. Solid ranges index
    // this list, so closure is judged on the mesh as converted, slivers
    // included: omitting one covers no area, so it cannot open a solid.
    let mut converted: Vec<ConvertedTriangle> = Vec::with_capacity(soup.len() / 9);
    for tri in soup.as_chunks::<9>().0 {
        let mm: [f64; 9] = std::array::from_fn(|i| tri[i] * METERS_TO_MM);
        let verts: [f32; 9] = std::array::from_fn(|i| mm[i] as f32);
        if mm.iter().any(|v| !v.is_finite()) || verts.iter().any(|v| !v.is_finite()) {
            return Err(ExportError::StlIntegrity(
                "non-finite or overflowing coordinates",
            ));
        }
        if !writes_forward(&mm) {
            // Collinear or flipped by rounding: it has no area the file
            // can hold, so it is left out rather than written backwards.
            converted.push((None, verts, mm));
            continue;
        }
        let point = |i: usize| {
            Point3::new(
                f64::from(verts[i]),
                f64::from(verts[i + 1]),
                f64::from(verts[i + 2]),
            )
        };
        let cross = (point(3) - point(0)).cross(point(6) - point(0));
        let length = cross.length();
        let normal = [
            (cross.x / length) as f32,
            (cross.y / length) as f32,
            (cross.z / length) as f32,
        ];
        converted.push((Some(normal), verts, mm));
    }
    for range in closed_ranges {
        check_solid_survives_conversion(&converted[range.clone()])?;
    }
    let kept: Vec<([f32; 3], [f32; 9])> = converted
        .into_iter()
        .filter_map(|(normal, verts, _)| normal.map(|n| (n, verts)))
        .collect();
    let count = u32::try_from(kept.len())
        .map_err(|_| ExportError::StlIntegrity("too many triangles for binary STL"))?;

    let version = env!("CARGO_PKG_VERSION");
    let header_text = format!("Hew {version} binary STL, millimeters");
    let mut header = [0u8; HEADER_BYTES];
    for (i, b) in header_text.bytes().take(HEADER_BYTES).enumerate() {
        header[i] = b & 0x7f;
    }

    let bytes = kept
        .len()
        .checked_mul(50)
        .and_then(|n| n.checked_add(HEADER_BYTES + 4))
        .ok_or(ExportError::StlIntegrity(
            "binary STL exceeds the addressable file size",
        ))?;
    let mut out = Vec::with_capacity(bytes);
    out.extend_from_slice(&header);
    out.extend_from_slice(&count.to_le_bytes());
    for (normal, verts) in &kept {
        for c in normal {
            out.extend_from_slice(&c.to_le_bytes());
        }
        for c in verts {
            out.extend_from_slice(&c.to_le_bytes());
        }
        out.extend_from_slice(&0u16.to_le_bytes());
    }
    Ok(out)
}

/// Refuses a claimed solid whose millimeter `f32` conversion damaged it:
/// a topological defect (unmatched, repeated or inconsistently oriented
/// edges, a pinched vertex) or a flipped or vanished volume that the
/// exact `f64` mesh did not have. A defect already present before
/// rounding is the model's own, not the file format's; it is exported as
/// the solid is, like every other writer does. Matching is by exact
/// position with signed zero canonicalized: no epsilon welding, no repair.
fn check_solid_survives_conversion(triangles: &[ConvertedTriangle]) -> Result<(), ExportError> {
    let key32 = |c: &[f32; 9], i: usize| -> [u64; 3] {
        std::array::from_fn(|j| {
            let v = c[i * 3 + j];
            if v == 0.0 { 0 } else { u64::from(v.to_bits()) }
        })
    };
    let key64 = |c: &[f64; 9], i: usize| -> [u64; 3] {
        std::array::from_fn(|j| {
            let v = c[i * 3 + j];
            if v == 0.0 { 0 } else { v.to_bits() }
        })
    };
    let after: Vec<[[u64; 3]; 3]> = triangles
        .iter()
        .map(|(_, c, _)| [key32(c, 0), key32(c, 1), key32(c, 2)])
        .collect();
    if let Some(reason) = solid_topology_defect(&after) {
        let before: Vec<[[u64; 3]; 3]> = triangles
            .iter()
            .map(|(_, _, c)| [key64(c, 0), key64(c, 1), key64(c, 2)])
            .collect();
        if solid_topology_defect(&before).is_none() {
            return Err(ExportError::StlIntegrity(reason));
        }
    }
    // A tetrahedral shell can flatten after rounding without collapsing
    // any individual triangle. Compare the oriented volume in a local
    // frame before and after: it must keep its sign and not vanish.
    let exact = six_volume(triangles.iter().map(|(_, _, c)| *c));
    let written = six_volume(
        triangles
            .iter()
            .map(|(_, c, _)| std::array::from_fn(|i| f64::from(c[i]))),
    );
    if !written.is_finite()
        || (exact != 0.0 && (written == 0.0 || written.signum() != exact.signum()))
    {
        return Err(ExportError::StlIntegrity(
            "a solid loses its volume at STL precision",
        ));
    }
    Ok(())
}

/// Six times the oriented volume of a triangle list, taken in a frame at
/// the first corner so a model far from the origin does not cancel.
fn six_volume(triangles: impl Iterator<Item = [f64; 9]>) -> f64 {
    let mut origin = None;
    let mut total = 0.0;
    for c in triangles {
        let o = *origin.get_or_insert(Point3::new(c[0], c[1], c[2]));
        let p = |i: usize| Point3::new(c[i], c[i + 1], c[i + 2]) - o;
        total += p(0).dot(p(3).cross(p(6)));
    }
    total
}

/// The first topological defect in a triangle list given by exact corner
/// keys, or `None` if every edge is used once in each direction and every
/// vertex's fan is one connected piece. A triangle with two coincident
/// corners has collapsed to a segment and is not counted: its two
/// neighbors across the surviving edges meet each other.
fn solid_topology_defect(triangles: &[[[u64; 3]; 3]]) -> Option<&'static str> {
    type Vertex = [u64; 3];
    let mut edges = BTreeMap::<(Vertex, Vertex), (Option<usize>, Option<usize>)>::new();
    if triangles.is_empty() {
        return Some("a solid has no triangles");
    }
    for (face, vertices) in triangles.iter().enumerate() {
        if vertices[0] == vertices[1] || vertices[1] == vertices[2] || vertices[2] == vertices[0] {
            continue;
        }
        for i in 0..3 {
            let (a, b) = (vertices[i], vertices[(i + 1) % 3]);
            let (key, forward) = if a < b {
                ((a, b), true)
            } else {
                ((b, a), false)
            };
            let uses = edges.entry(key).or_default();
            let slot = if forward { &mut uses.0 } else { &mut uses.1 };
            if slot.replace(face).is_some() {
                return Some("non-manifold or inconsistently oriented edges");
            }
        }
    }
    let mut links = BTreeMap::<Vertex, Vec<(usize, usize)>>::new();
    for ((a, b), (forward, reverse)) in edges {
        let (Some(f), Some(r)) = (forward, reverse) else {
            return Some("a solid has unmatched boundary edges after conversion");
        };
        for vertex in [a, b] {
            links.entry(vertex).or_default().push((f, r));
        }
    }
    for pairs in links.values() {
        let mut neighbors = BTreeMap::<usize, Vec<usize>>::new();
        for &(a, b) in pairs {
            neighbors.entry(a).or_default().push(b);
            neighbors.entry(b).or_default().push(a);
        }
        let mut pending = vec![pairs[0].0];
        let mut visited = BTreeSet::new();
        while let Some(face) = pending.pop() {
            if visited.insert(face) {
                pending.extend(&neighbors[&face]);
            }
        }
        if visited.len() != neighbors.len() {
            return Some("non-manifold vertex contact after conversion");
        }
    }
    None
}

/// Whether a triangle (9 `f64`s, in the coordinates the writer is about to
/// round to `f32`) still winds the way its own `f64` normal says once each
/// corner is rounded — [`tessellate::winds_forward_in_f32`], the gate the
/// render buffers apply, at the writer's own scale.
///
/// The export soup is `f64`, and every triangle in it has a strictly
/// positive area; but `tessellate::export_triangles` fans a face from one
/// vertex across a hole's chain of chords, and the fan's last triangle
/// before the tangent can be thinner than the `f32` quantum of its
/// coordinates (about 2e-7 m two meters from the origin, the same at any
/// scale: 2e-4 mm at 2000 mm). STL, GLB, and USDZ all store `f32`; such a
/// sliver, written, winds backwards or collapses — an STL facet whose
/// normal contradicts its vertices, a glTF triangle facing into the solid.
/// GLB and USDZ leave it out instead: its footprint is below what the file
/// can hold, so after rounding its two neighbours already cover it between them.
/// (Its three edges are then unmatched in the file by exact endpoint, as
/// at a T-junction; the gap they bound is below the file's resolution,
/// where the written sliver would have been a fold of the same size.)
/// STL applies the same omission, but only after checking that rounding
/// did not damage a claimed solid, and without any fixed area gate.
/// Only the sign of the rounded winding decides — a triangle with any
/// representable altitude passes. GLB/USDZ retain their existing output;
/// STL derives its normal from the rounded corners it actually writes.
/// 3MF needs no such gate: it writes `f64` decimal text
/// (`format_coord`), which round-trips exactly.
///
/// The scale matters: STL rounds millimeters, GLB and USDZ meters, and
/// 1000 is not a power of two, so a sliver that inverts at one scale can
/// survive at the other. Each writer asks in its own coordinates.
fn writes_forward(tri: &[f64]) -> bool {
    let a = Point3::new(tri[0], tri[1], tri[2]);
    let b = Point3::new(tri[3], tri[4], tri[5]);
    let c = Point3::new(tri[6], tri[7], tri[8]);
    let normal = (b - a).cross(c - a);
    tessellate::winds_forward_in_f32(a, b, c, normal)
}

// -------------------------------------------------------------------- 3MF

/// The 3MF core-spec model namespace (same as `threeMfExport.ts`'s
/// `MODEL_XMLNS`).
const MODEL_3MF_XMLNS: &str = "http://schemas.microsoft.com/3dmanufacturing/core/2015/02";

/// Exports `doc` to a 3MF container (docs/agents/HEW_API.md §7): one `<object>`
/// mesh per exported solid, vertices deduplicated per object (bit-identical
/// positions only, never a tolerance), `unit="meter"` — Hew's own world
/// frame (docs/agents/HEW_API.md §4.3: "+Z up… always"), so unlike the retired
/// `threeMfExport.ts`'s millimeter convention there is no scale to bake and
/// 3MF stays natively Z-up. Colors ride core-spec `<basematerials>` — see
/// [`build_3mf_objects`] for the exact dedup/default/override rule, carried
/// over unchanged from that TypeScript writer. Refuses `nothing_to_export`
/// when nothing survives (an empty document, or every solid collapsing to
/// degenerate triangles).
pub fn export_3mf(
    doc: &Document,
    segments_per_turn: u32,
    solids_only: bool,
    cages: bool,
) -> Result<Vec<u8>, ExportError> {
    let normalized = doc.session_closed();
    let doc: &Document = &normalized;
    let solids = collect_export_solids(
        doc,
        &world_roots(doc),
        segments_per_turn,
        solids_only,
        true,
        cages,
    )?;
    write_3mf(&solids).ok_or(ExportError::NothingToExport)
}

struct Model3mfObject {
    id: u32,
    name: String,
    default_color: u32,
    vertex_lines: Vec<String>,
    triangle_lines: Vec<String>,
}

/// Format one coordinate for XML: plain decimal (Rust's `f64` `Display`
/// never emits scientific notation, unlike JS's — no exponent-expansion
/// fallback needed the way `threeMfExport.ts`'s `formatCoord` requires),
/// `-0` normalized to `0`. Vertex welding keys on this string, so the
/// formatting IS the identity.
fn format_coord(n: f64) -> String {
    let n = if n == 0.0 { 0.0 } else { n };
    format!("{n}")
}

/// `c`, or U+FFFD when it is a character XML 1.0 cannot hold in any form
/// (its `Char` production: most control characters, U+FFFE, U+FFFF).
fn text_char(c: char) -> char {
    match c {
        '\t' | '\n' | '\r' | ' '..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'.. => c,
        _ => char::REPLACEMENT_CHARACTER,
    }
}

/// Escapes `s` for a double-quoted XML attribute or element text. Tab, LF
/// and CR go out as character references, since a reader turns the raw ones
/// in an attribute into spaces.
fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match text_char(c) {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#9;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            c => out.push(c),
        }
    }
    out
}

/// A resolved color as the `#RRGGBB`/`#RRGGBBAA` hex string 3MF's
/// `<base displaycolor="…">` and the retired TypeScript writer both use —
/// uppercase, alpha channel present only when not fully opaque (mirrors
/// `threeMfExport.ts`'s `alphaHex`: `''` at alpha ≥ 1, else two hex digits).
fn color_hex(c: Rgba8) -> String {
    if c.a == 255 {
        format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)
    } else {
        format!("#{:02X}{:02X}{:02X}{:02X}", c.r, c.g, c.b, c.a)
    }
}

/// Insertion-ordered color palette: distinct colors dedupe into one
/// document-wide index (module doc, "Materials"; `threeMfExport.ts`'s
/// `paletteIndex`/`colorOf`) — a `BTreeMap` would reorder by hex string
/// instead of first-use order, so this keeps a side `Vec` for iteration.
#[derive(Default)]
struct ColorPalette {
    index: BTreeMap<String, u32>,
    order: Vec<String>,
}

impl ColorPalette {
    fn index_of(&mut self, c: Rgba8) -> u32 {
        let hex = color_hex(c);
        if let Some(&i) = self.index.get(&hex) {
            return i;
        }
        let i = self.order.len() as u32;
        self.index.insert(hex.clone(), i);
        self.order.push(hex);
        i
    }
}

/// Builds one `<object>` per solid, welding vertices within it and
/// dropping triangles a weld collapsed to fewer than 3 distinct vertices
/// (forbidden by the 3MF spec) — mirrors `writeThreeMf`'s per-part loop.
/// Also returns the document-wide [`ColorPalette`] every object's
/// `pid`/`pindex` and triangle-level `p1` override reference.
fn build_3mf_objects(solids: &[ExportSolid]) -> (Vec<Model3mfObject>, ColorPalette) {
    let mut objects = Vec::new();
    let mut palette = ColorPalette::default();
    let mut next_id = 2u32; // 1 is the basematerials group; objects follow.

    for solid in solids {
        let tri_count = solid.triangles.len() / 9;
        if tri_count == 0 {
            continue;
        }

        let mut vertex_index: BTreeMap<String, u32> = BTreeMap::new();
        let mut vertex_lines: Vec<String> = Vec::new();
        let mut triangle_lines: Vec<String> = Vec::new();
        let mut default_color: Option<u32> = None;

        let mut vertex_at = |o: usize| -> u32 {
            let x = format_coord(solid.triangles[o]);
            let y = format_coord(solid.triangles[o + 1]);
            let z = format_coord(solid.triangles[o + 2]);
            let key = format!("{x} {y} {z}");
            if let Some(&i) = vertex_index.get(&key) {
                return i;
            }
            let i = vertex_lines.len() as u32;
            vertex_index.insert(key, i);
            vertex_lines.push(format!("<vertex x=\"{x}\" y=\"{y}\" z=\"{z}\"/>"));
            i
        };

        // Slicing keeps the old indexing's panic when `colors` is short.
        for (t, &src_color) in solid.colors[..tri_count].iter().enumerate() {
            let o = t * 9;
            let v1 = vertex_at(o);
            let v2 = vertex_at(o + 3);
            let v3 = vertex_at(o + 6);
            if v1 == v2 || v2 == v3 || v1 == v3 {
                // A collapsed triangle carries no geometry — skipped, never
                // repaired (rule 4 in spirit).
                continue;
            }
            let color = palette.index_of(src_color);
            let default = *default_color.get_or_insert(color);
            let p1 = if color == default {
                String::new()
            } else {
                format!(" p1=\"{color}\"")
            };
            triangle_lines.push(format!(
                "<triangle v1=\"{v1}\" v2=\"{v2}\" v3=\"{v3}\"{p1}/>"
            ));
        }

        if triangle_lines.is_empty() {
            continue;
        }
        objects.push(Model3mfObject {
            id: next_id,
            name: solid.name.clone(),
            default_color: default_color.expect("a non-empty object saw at least one triangle"),
            vertex_lines,
            triangle_lines,
        });
        next_id += 1;
    }

    (objects, palette)
}

fn render_3mf_model(objects: &[Model3mfObject], palette: &ColorPalette, version: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    lines.push("<?xml version=\"1.0\" encoding=\"UTF-8\"?>".to_string());
    lines.push(format!(
        "<model unit=\"meter\" xml:lang=\"und\" xmlns=\"{MODEL_3MF_XMLNS}\">"
    ));
    lines.push(format!(
        " <metadata name=\"Application\">Hew {}</metadata>",
        xml_escape(version)
    ));
    lines.push(" <resources>".to_string());
    lines.push("  <basematerials id=\"1\">".to_string());
    for hex in &palette.order {
        lines.push(format!("   <base name=\"{hex}\" displaycolor=\"{hex}\"/>"));
    }
    lines.push("  </basematerials>".to_string());
    for obj in objects {
        lines.push(format!(
            "  <object id=\"{}\" type=\"model\" name=\"{}\" pid=\"1\" pindex=\"{}\">",
            obj.id,
            xml_escape(&obj.name),
            obj.default_color,
        ));
        lines.push("   <mesh>".to_string());
        lines.push("    <vertices>".to_string());
        for v in &obj.vertex_lines {
            lines.push(format!("     {v}"));
        }
        lines.push("    </vertices>".to_string());
        lines.push("    <triangles>".to_string());
        for t in &obj.triangle_lines {
            lines.push(format!("     {t}"));
        }
        lines.push("    </triangles>".to_string());
        lines.push("   </mesh>".to_string());
        lines.push("  </object>".to_string());
    }
    lines.push(" </resources>".to_string());
    lines.push(" <build>".to_string());
    for obj in objects {
        lines.push(format!("  <item objectid=\"{}\"/>", obj.id));
    }
    lines.push(" </build>".to_string());
    lines.push("</model>".to_string());
    lines.join("\n") + "\n"
}

const CONTENT_TYPES_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
    "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\n",
    " <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\n",
    " <Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\"/>\n",
    "</Types>\n"
);

const RELS_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
    "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n",
    " <Relationship Target=\"/3D/3dmodel.model\" Id=\"rel-1\"",
    " Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/>\n",
    "</Relationships>\n"
);

/// Write a single stored (uncompressed) zip entry with a fixed timestamp —
/// same recipe as `crates/kernel/src/serialize.rs`'s `zip_add_stored_entry`
/// (not shared code: that helper is private to the `.hew` container writer),
/// so the same document exports to the same bytes every time.
///
/// `align` pads the local file header's extra field (via the zip crate's
/// own `with_alignment`, the `DataStreamAlignment` field APPNOTE 4.6.11
/// defines — a real registered extra-field id, not a vendor-invented one)
/// so the entry's file DATA begins at an `align`-byte-aligned offset within
/// the archive. 3MF has no alignment requirement of its own, so its three
/// call sites pass `1` (the crate default — a complete no-op: `align > 1`
/// is the only branch that adds anything to the header, so 3MF's bytes are
/// unchanged from before this parameter existed). USDZ passes `64`: AR
/// Quick Look, and every USDZ reader downstream, requires it so a reader
/// can map an entry's bytes directly rather than copying them out.
fn zip_add_stored_entry<W: std::io::Write + std::io::Seek>(
    zip: &mut zip::ZipWriter<W>,
    name: &str,
    data: &[u8],
    align: u16,
) -> std::io::Result<()> {
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default())
        .unix_permissions(0o644)
        // Explicit for the same reason as the kernel's copy: an unset `system`
        // resolves to `cfg!(windows)` from zip 7.2 on, which would make the
        // exported bytes depend on the OS that built Hew.
        .system(zip::System::Unix)
        .with_alignment(align);
    zip.start_file(name, options)?;
    std::io::Write::write_all(zip, data)?;
    Ok(())
}

/// Assembles the minimal core-spec OPC container: `[Content_Types].xml`,
/// `_rels/.rels`, `3D/3dmodel.model` — mirrors `threeMfExport.ts`'s
/// `writeThreeMf`'s three-entry layout. Returns `None` when no solid
/// contributes a triangle (every object empty or fully degenerate).
fn write_3mf(solids: &[ExportSolid]) -> Option<Vec<u8>> {
    let (objects, palette) = build_3mf_objects(solids);
    if objects.is_empty() {
        return None;
    }
    let version = env!("CARGO_PKG_VERSION");
    let model = render_3mf_model(&objects, &palette, version);

    let out_cursor = Cursor::new(Vec::<u8>::new());
    let mut zip = zip::ZipWriter::new(out_cursor);
    zip_add_stored_entry(
        &mut zip,
        "[Content_Types].xml",
        CONTENT_TYPES_XML.as_bytes(),
        1,
    )
    .expect("zip write must not fail");
    zip_add_stored_entry(&mut zip, "_rels/.rels", RELS_XML.as_bytes(), 1)
        .expect("zip write must not fail");
    zip_add_stored_entry(&mut zip, "3D/3dmodel.model", model.as_bytes(), 1)
        .expect("zip write must not fail");
    Some(zip.finish().expect("zip finish must not fail").into_inner())
}

// -------------------------------------------------------------------- GLB

/// Exports `doc` to binary glTF 2.0 (docs/agents/HEW_API.md §7): hand-rolled, no
/// new dependency for the container itself — the retired `gltfExport.ts`
/// leaned entirely on three's `GLTFExporter`, which has no headless
/// equivalent here, so this writes the JSON + BIN chunk container directly
/// from the glTF 2.0 spec. One node + one mesh per solid, one primitive per
/// distinct material the solid uses (module doc, "Materials"): a painted
/// face's material becomes a `pbrMetallicRoughness.baseColorFactor` (sRGB
/// bytes gamma-decoded to the linear space the spec requires), and a
/// textured material's authored image bytes are embedded in the BIN chunk
/// and referenced as `baseColorTexture` alongside the same tint factor —
/// exactly the modulation `kernel::Material` itself defines. An unpainted
/// face takes an unnamed matte gray material ([`UNPAINTED_EXTRA`]), so it
/// looks in other tools as it does in Hew and comes back unpainted. A
/// reflective material writes its own metallic and roughness factors, a
/// plain one `0.0` and `0.8`, and any material that is not fully opaque
/// writes `alphaMode: "BLEND"`. Every vertex carries the NORMAL the render
/// mesh draws there. Vertices are welded per primitive on bit-identical
/// position, normal and, for a textured primitive, UV. A node from a
/// component carries `extras.hew_component`, and an unnamed instance's node
/// takes its definition's name.
///
/// Hew's world frame is +Z up (docs/agents/HEW_API.md §4.3); glTF's convention —
/// and `crates/gltf-import`'s own assumption on the way back in
/// (`mesh_heal::y_up_to_z_up`, a +90° rotation about +X) — is +Y up. This
/// writer applies that rotation's exact inverse, `(x, y, z) → (x, z, −y)`,
/// so a file this writes round-trips through Hew's own importer and reads
/// right-side-up in any conventional glTF consumer (Blender, three.js,
/// …). Winding survives untouched: it's a proper rotation (determinant
/// +1), so it can't flip a triangle's front face.
///
/// Known difference from the retired TypeScript writer: three's
/// `GLTFExporter` emits full node hierarchy and per-instance transforms
/// (an instance is a glTF node referencing shared mesh data); this writer
/// bakes every instance member's pose into world space instead, the same
/// choice 3MF makes and for the same reason (module doc predates this
/// change — core reasons: mirrored instances need winding-flip handling
/// glTF's node transforms don't express, and baking keeps one writer path
/// for both top-level objects and instance members). A file this writes is
/// therefore flatter (no reusable mesh referenced by multiple nodes) but
/// renders and round-trips identically.
pub fn export_glb(
    doc: &Document,
    segments_per_turn: u32,
    solids_only: bool,
    cages: bool,
) -> Result<Vec<u8>, ExportError> {
    let normalized = doc.session_closed();
    let doc: &Document = &normalized;
    let solids = collect_export_solids(
        doc,
        &world_roots(doc),
        segments_per_turn,
        solids_only,
        true,
        cages,
    )?;
    write_glb(&solids, doc.materials()).ok_or(ExportError::NothingToExport)
}

/// The `(metallic, roughness)` factors of a reflective material (one whose
/// `pbr` is set), or `None` for a plain material, the default gray and a
/// stale id. GLB and USDZ write these; a plain material keeps each writer's
/// own constants. Factor maps, like base textures in USDZ, are not exported.
fn reflective_factors(
    material_id: Option<MaterialId>,
    palette: &MaterialPalette,
) -> Option<(f32, f32)> {
    material_id
        .and_then(|id| palette.get(id))
        .and_then(|m| m.pbr.as_ref())
        .map(|pbr| (pbr.metallic, pbr.roughness))
}

/// One glTF material: a resolved tint plus an optional embedded texture
/// (the palette's own, with the id that says which materials share it).
/// In glTF the material says whether back faces are drawn, so a palette
/// material used on both a solid and an open surface is written twice, one
/// of them `double_sided`. Unpainted faces have a material too
/// ([`UNPAINTED_EXTRA`]): glTF's default for a primitive with none is white
/// metal.
struct GlbMaterialDef<'a> {
    /// `None` for unpainted faces.
    name: Option<String>,
    color: Rgba8,
    texture: Option<(MaterialId, &'a kernel::Texture)>,
    double_sided: bool,
    /// [`reflective_factors`].
    factors: Option<(f32, f32)>,
}

/// The material `extras` key holding a texture's tile size in meters
/// (`kernel::Texture::world_size`). glTF has no such property: the size is
/// baked into the texture coordinates. `crates/gltf-import` reads this back.
const TEXTURE_SIZE_EXTRA: &str = "hewTextureSize";

/// The node `extras` key naming the component definition a node's geometry
/// comes from.
const COMPONENT_EXTRA: &str = "hew_component";

/// The material `extras` key marking the material of unpainted faces: unnamed,
/// [`tessellate::DEFAULT_MATERIAL_RGBA`], not metallic, roughness `0.8`.
/// `crates/gltf-import` reads exactly that back as no paint.
const UNPAINTED_EXTRA: &str = "hewUnpainted";

/// Follows the version in every GLB's `asset.generator`. Earlier releases
/// wrote `Hew <version>` alone and measured texture `v` up from the image's
/// bottom edge; this writer measures it down from the top, as glTF has it.
/// `crates/gltf-import` (`VOrigin`) tells the two apart by the text after the
/// version, so there must always be some.
const GLB_UV_NOTE: &str = "(texture v from top)";

/// One primitive: a single material's triangles from one solid, welded
/// independently of every other primitive (glTF primitives own their own
/// attribute accessors, so there is no cross-material vertex sharing to
/// manage). `uvs` is empty for a primitive whose material carries no
/// texture — nothing to sample, so nothing is emitted.
struct GlbPrimitive {
    /// Index into the document-wide `GlbMaterialDef` list.
    material: usize,
    /// f32 xyz per vertex, already Y-up-converted.
    positions: Vec<f32>,
    /// f32 uv per vertex, v already measured down from the image's top edge
    /// as glTF has it (Hew's v goes up from the bottom); empty unless the
    /// primitive's material has a texture.
    uvs: Vec<f32>,
    /// f32 unit normal per vertex, Y-up like `positions`.
    normals: Vec<f32>,
    indices: Vec<u32>,
    min: [f32; 3],
    max: [f32; 3],
}

struct GlbMesh {
    name: String,
    component: Option<String>,
    primitives: Vec<GlbPrimitive>,
}

/// glTF component type / buffer-view target constants (glTF 2.0 spec §5).
const COMPONENT_TYPE_FLOAT: u32 = 5126;
const COMPONENT_TYPE_UNSIGNED_INT: u32 = 5125;
const TARGET_ARRAY_BUFFER: u32 = 34962;
const TARGET_ELEMENT_ARRAY_BUFFER: u32 = 34963;

/// `-0.0` normalized to `0.0` — keeps vertex welding and min/max stable
/// across bit-identical-but-differently-signed zeros.
fn norm_zero(x: f32) -> f32 {
    if x == 0.0 { 0.0 } else { x }
}

/// sRGB (IEC 61966-2-1) electro-optical transfer function: decodes an
/// 8-bit-per-channel display color (`kernel::Rgba8`, the same bytes the
/// viewport uploads via `THREE.SRGBColorSpace`) to the LINEAR space glTF's
/// `baseColorFactor` requires (glTF 2.0 spec §3.9.2). Applied to color
/// channels only — alpha stays linear, per spec.
fn srgb_channel_to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn base_color_factor(c: Rgba8) -> [f32; 4] {
    [
        srgb_channel_to_linear(c.r),
        srgb_channel_to_linear(c.g),
        srgb_channel_to_linear(c.b),
        f32::from(c.a) / 255.0,
    ]
}

/// Builds every solid's meshes (one primitive per distinct material) and
/// the document-wide material list they reference. A cylinder band's
/// representative-face material (module doc, "Materials") applies to every
/// triangle the band contributed, same as its resolved color.
fn build_glb_meshes<'a>(
    solids: &[ExportSolid],
    palette: &'a MaterialPalette,
) -> (Vec<GlbMesh>, Vec<GlbMaterialDef<'a>>) {
    let mut materials: Vec<GlbMaterialDef<'a>> = Vec::new();
    // Keyed by palette material (`None` for unpainted) and double-sidedness.
    let mut material_index: BTreeMap<(Option<MaterialId>, bool), usize> = BTreeMap::new();
    let mut meshes = Vec::new();

    for solid in solids {
        let tri_count = solid.triangles.len() / 9;
        if tri_count == 0 {
            continue;
        }

        // Bucket this solid's triangles by resolved material, first-seen
        // order — mirrors `tessellate()`'s own `RenderMesh::groups`.
        let mut bucket_order: Vec<usize> = Vec::new();
        let mut bucket_of_material: BTreeMap<usize, usize> = BTreeMap::new();
        let mut bucket_tris: Vec<Vec<usize>> = Vec::new();
        for t in 0..tri_count {
            let double_sided = !solid.watertight;
            let id = solid.materials[t];
            let material_idx = *material_index.entry((id, double_sided)).or_insert_with(|| {
                let mat = id.and_then(|id| palette.get(id));
                materials.push(GlbMaterialDef {
                    name: id.map(|_| {
                        mat.map(|m| m.name.clone())
                            .unwrap_or_else(|| "Material".to_string())
                    }),
                    color: solid.colors[t],
                    texture: id.zip(mat.and_then(|m| m.texture.as_ref())),
                    double_sided,
                    factors: reflective_factors(id, palette),
                });
                materials.len() - 1
            });
            let bi = *bucket_of_material.entry(material_idx).or_insert_with(|| {
                bucket_order.push(material_idx);
                bucket_tris.push(Vec::new());
                bucket_tris.len() - 1
            });
            bucket_tris[bi].push(t);
        }

        let mut primitives = Vec::new();
        for (bi, &material_idx) in bucket_order.iter().enumerate() {
            let texture = materials[material_idx].texture;
            let has_texture = texture.is_some();
            let turn = texture.and_then(|(_, t)| exif::Turn::of(t));
            let mut vertex_index: BTreeMap<[u32; 8], u32> = BTreeMap::new();
            let mut normals: Vec<f32> = Vec::new();
            let mut positions: Vec<f32> = Vec::new();
            let mut uvs: Vec<f32> = Vec::new();
            let mut indices: Vec<u32> = Vec::new();
            let mut min = [f32::MAX; 3];
            let mut max = [f32::MIN; 3];

            let mut vertex_at = |t: usize, k: usize| -> u32 {
                let o = t * 9 + k * 3;
                let x = solid.triangles[o] as f32;
                let y = solid.triangles[o + 1] as f32;
                let z = solid.triangles[o + 2] as f32;
                // Z-up (Hew) -> Y-up (glTF): (x, y, z) -> (x, z, -y).
                let gx = norm_zero(x);
                let gy = norm_zero(z);
                let gz = norm_zero(-y);
                let [uu, vv] = solid.uvs[t * 3 + k];
                // Only a textured primitive's UV participates in welding
                // (and is stored at all) — an untextured primitive dedupes
                // on position alone, unchanged from before materials.
                // glTF's v runs down from the image's top edge.
                let (wu, wv) = if has_texture {
                    let (u, v) = (uu, 1.0 - vv);
                    turn.as_ref().map_or((u, v), |turn| turn.stored(u, v))
                } else {
                    (0.0, 0.0)
                };
                let [nx, ny, nz] = [0, 1, 2].map(|i| solid.normals[o + i] as f32);
                let n = [norm_zero(nx), norm_zero(nz), norm_zero(-ny)];
                let key = [
                    gx.to_bits(),
                    gy.to_bits(),
                    gz.to_bits(),
                    n[0].to_bits(),
                    n[1].to_bits(),
                    n[2].to_bits(),
                    wu.to_bits(),
                    wv.to_bits(),
                ];
                if let Some(&i) = vertex_index.get(&key) {
                    return i;
                }
                let i = (positions.len() / 3) as u32;
                vertex_index.insert(key, i);
                positions.extend([gx, gy, gz]);
                normals.extend(n);
                if has_texture {
                    uvs.extend([wu, wv]);
                }
                min[0] = min[0].min(gx);
                min[1] = min[1].min(gy);
                min[2] = min[2].min(gz);
                max[0] = max[0].max(gx);
                max[1] = max[1].max(gy);
                max[2] = max[2].max(gz);
                i
            };

            for &t in &bucket_tris[bi] {
                // A sliver that would wind backwards once its meter
                // corners are `f32` is left out before its vertices are
                // welded in (`writes_forward`); the Z-up to Y-up swap
                // below is a rotation, so it keeps the winding's sign.
                if !writes_forward(&solid.triangles[t * 9..t * 9 + 9]) {
                    continue;
                }
                let i0 = vertex_at(t, 0);
                let i1 = vertex_at(t, 1);
                let i2 = vertex_at(t, 2);
                if i0 == i1 || i1 == i2 || i0 == i2 {
                    continue;
                }
                indices.push(i0);
                indices.push(i1);
                indices.push(i2);
            }

            if indices.is_empty() {
                continue;
            }
            primitives.push(GlbPrimitive {
                material: material_idx,
                positions,
                uvs,
                normals,
                indices,
                min,
                max,
            });
        }

        if primitives.is_empty() {
            continue;
        }
        meshes.push(GlbMesh {
            name: solid.glb_name.as_ref().unwrap_or(&solid.name).clone(),
            component: solid.component.clone(),
            primitives,
        });
    }

    (meshes, materials)
}

/// Assembles the binary container: a 12-byte header, a `JSON` chunk (glTF
/// document: asset/scene/nodes/meshes/accessors/bufferViews/buffer), then a
/// `BIN\0` chunk (positions f32 + indices u32, per mesh, back to back).
/// Each chunk is padded to a 4-byte boundary — spaces (`0x20`) for JSON,
/// zeros for BIN, per the GLB container spec. Returns `None` when no solid
/// survives welding with at least one triangle.
fn write_glb(solids: &[ExportSolid], palette: &MaterialPalette) -> Option<Vec<u8>> {
    let (meshes, materials) = build_glb_meshes(solids, palette);
    if meshes.is_empty() {
        return None;
    }
    let version = env!("CARGO_PKG_VERSION");

    let mut bin: Vec<u8> = Vec::new();
    let mut accessors: Vec<serde_json::Value> = Vec::new();
    let mut buffer_views: Vec<serde_json::Value> = Vec::new();
    let mut gltf_meshes: Vec<serde_json::Value> = Vec::new();
    let mut nodes: Vec<serde_json::Value> = Vec::new();

    for mesh in &meshes {
        let mut primitives: Vec<serde_json::Value> = Vec::new();
        for prim in &mesh.primitives {
            let pos_offset = bin.len();
            for f in &prim.positions {
                bin.extend_from_slice(&f.to_le_bytes());
            }
            let pos_len = bin.len() - pos_offset;
            let pos_bufferview = buffer_views.len();
            buffer_views.push(serde_json::json!({
                "buffer": 0,
                "byteOffset": pos_offset,
                "byteLength": pos_len,
                "target": TARGET_ARRAY_BUFFER,
            }));
            let pos_accessor = accessors.len();
            accessors.push(serde_json::json!({
                "bufferView": pos_bufferview,
                "byteOffset": 0,
                "componentType": COMPONENT_TYPE_FLOAT,
                "count": prim.positions.len() / 3,
                "type": "VEC3",
                "min": prim.min,
                "max": prim.max,
            }));

            let normal_offset = bin.len();
            for f in &prim.normals {
                bin.extend_from_slice(&f.to_le_bytes());
            }
            let normal_len = bin.len() - normal_offset;
            let normal_bufferview = buffer_views.len();
            buffer_views.push(serde_json::json!({
                "buffer": 0,
                "byteOffset": normal_offset,
                "byteLength": normal_len,
                "target": TARGET_ARRAY_BUFFER,
            }));
            let normal_accessor = accessors.len();
            accessors.push(serde_json::json!({
                "bufferView": normal_bufferview,
                "byteOffset": 0,
                "componentType": COMPONENT_TYPE_FLOAT,
                "count": prim.normals.len() / 3,
                "type": "VEC3",
            }));

            let mut attributes = serde_json::json!({
                "POSITION": pos_accessor,
                "NORMAL": normal_accessor,
            });
            if !prim.uvs.is_empty() {
                let uv_offset = bin.len();
                for f in &prim.uvs {
                    bin.extend_from_slice(&f.to_le_bytes());
                }
                let uv_len = bin.len() - uv_offset;
                let uv_bufferview = buffer_views.len();
                buffer_views.push(serde_json::json!({
                    "buffer": 0,
                    "byteOffset": uv_offset,
                    "byteLength": uv_len,
                    "target": TARGET_ARRAY_BUFFER,
                }));
                let uv_accessor = accessors.len();
                accessors.push(serde_json::json!({
                    "bufferView": uv_bufferview,
                    "byteOffset": 0,
                    "componentType": COMPONENT_TYPE_FLOAT,
                    "count": prim.uvs.len() / 2,
                    "type": "VEC2",
                }));
                attributes["TEXCOORD_0"] = serde_json::json!(uv_accessor);
            }

            let idx_offset = bin.len();
            for i in &prim.indices {
                bin.extend_from_slice(&i.to_le_bytes());
            }
            let idx_len = bin.len() - idx_offset;
            let idx_bufferview = buffer_views.len();
            buffer_views.push(serde_json::json!({
                "buffer": 0,
                "byteOffset": idx_offset,
                "byteLength": idx_len,
                "target": TARGET_ELEMENT_ARRAY_BUFFER,
            }));
            let idx_accessor = accessors.len();
            accessors.push(serde_json::json!({
                "bufferView": idx_bufferview,
                "byteOffset": 0,
                "componentType": COMPONENT_TYPE_UNSIGNED_INT,
                "count": prim.indices.len(),
                "type": "SCALAR",
            }));

            primitives.push(serde_json::json!({
                "attributes": attributes,
                "indices": idx_accessor,
                "material": prim.material,
            }));
        }

        let mesh_index = gltf_meshes.len();
        gltf_meshes.push(serde_json::json!({
            "name": mesh.name,
            "primitives": primitives,
        }));
        let mut node = serde_json::json!({
            "name": mesh.name,
            "mesh": mesh_index,
        });
        if let Some(component) = &mesh.component {
            node["extras"] = serde_json::json!({ COMPONENT_EXTRA: component });
        }
        nodes.push(node);
    }

    // Embed each material's texture (if any) as an image in the same BIN
    // chunk — one bufferView + `images[]` entry + `textures[]` entry per
    // palette material, glTF 2.0 spec §3.9 ("Images/Textures"), shared by its
    // single- and double-sided materials. A single sampler is
    // shared by every textured material (repeat wrap, auto filtering).
    let any_textured = materials.iter().any(|m| m.texture.is_some());
    let mut gltf_materials: Vec<serde_json::Value> = Vec::new();
    let mut images: Vec<serde_json::Value> = Vec::new();
    let mut textures: Vec<serde_json::Value> = Vec::new();
    let mut texture_of: BTreeMap<MaterialId, usize> = BTreeMap::new();
    for mat in &materials {
        let mut pbr = serde_json::json!({
            "baseColorFactor": base_color_factor(mat.color),
            "metallicFactor": 0.0,
            "roughnessFactor": 0.8,
        });
        if let Some((id, texture)) = mat.texture {
            let texture_idx = *texture_of.entry(id).or_insert_with(|| {
                let img_offset = bin.len();
                match exif::Turn::of(texture) {
                    Some(turn) => bin.extend_from_slice(&turn.untagged(&texture.image)),
                    None => bin.extend_from_slice(&texture.image),
                }
                let img_len = bin.len() - img_offset;
                while !bin.len().is_multiple_of(4) {
                    bin.push(0);
                }
                let bufferview_idx = buffer_views.len();
                buffer_views.push(serde_json::json!({
                    "buffer": 0,
                    "byteOffset": img_offset,
                    "byteLength": img_len,
                }));
                let image_idx = images.len();
                images.push(serde_json::json!({
                    "bufferView": bufferview_idx,
                    "mimeType": texture.format.mime(),
                }));
                textures.push(serde_json::json!({ "source": image_idx, "sampler": 0 }));
                textures.len() - 1
            });
            pbr["baseColorTexture"] = serde_json::json!({ "index": texture_idx });
        }
        if let Some((metallic, roughness)) = mat.factors {
            pbr["metallicFactor"] = serde_json::json!(metallic);
            pbr["roughnessFactor"] = serde_json::json!(roughness);
        }
        let mut material = serde_json::json!({ "pbrMetallicRoughness": pbr });
        match &mat.name {
            Some(name) => material["name"] = serde_json::json!(name),
            None => material["extras"] = serde_json::json!({ UNPAINTED_EXTRA: true }),
        }
        // glTF ignores `baseColorFactor`'s alpha under the default
        // `alphaMode`, so a translucent material has to ask for blending.
        if mat.color.a != 255 {
            material["alphaMode"] = serde_json::json!("BLEND");
        }
        if mat.double_sided {
            material["doubleSided"] = serde_json::json!(true);
        }
        if let Some((_, texture)) = mat.texture {
            material["extras"] = serde_json::json!({ TEXTURE_SIZE_EXTRA: exif::Turn::of(texture)
                .map_or(texture.world_size, |turn| turn.tile(texture.world_size)) });
        }
        gltf_materials.push(material);
    }

    let mut document = serde_json::json!({
        "asset": { "version": "2.0", "generator": format!("Hew {version} {GLB_UV_NOTE}") },
        "scene": 0,
        "scenes": [{ "nodes": (0..nodes.len()).collect::<Vec<_>>() }],
        "nodes": nodes,
        "meshes": gltf_meshes,
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{ "byteLength": bin.len() }],
    });
    // glTF does not allow an empty list.
    if !gltf_materials.is_empty() {
        document["materials"] = serde_json::json!(gltf_materials);
    }
    if any_textured {
        document["images"] = serde_json::json!(images);
        document["textures"] = serde_json::json!(textures);
        document["samplers"] = serde_json::json!([{}]);
    }

    let mut json_bytes = serde_json::to_vec(&document).expect("glTF JSON serializes");
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());

    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);

    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);

    Some(out)
}

// ------------------------------------------------------------------- USDZ

/// Exports `doc` to USDZ (docs/design/shop-mode.md §5, "USDZ export in the
/// kernel"): a plain, UNCOMPRESSED zip holding a single ASCII `usda` layer
/// (`model.usda` — the archive's only, and therefore first, entry), built
/// over the exact [`collect_export_solids`] traversal 3MF/GLB share (same
/// parts, same solids-only/visibility semantics). No binary `usdc` writer:
/// `usda` is plain text, and AR Quick Look accepts usda-in-usdz (three.js's
/// own `USDZExporter` has shipped exactly that for years) — so this needs
/// no new dependency. AR Quick Look (and every USDZ reader downstream)
/// additionally requires the entry's file DATA to start at a
/// 64-byte-aligned offset within the archive, so a reader can map it
/// directly rather than copy it out; [`zip_add_stored_entry`]'s `align`
/// parameter provides that via the zip crate's own `DataStreamAlignment`
/// extra field.
///
/// Stage metadata declares `metersPerUnit = 1` and `upAxis = "Y"`; every
/// point is rotated Z-up (Hew's frame) → Y-up with the exact `(x, y, z) →
/// (x, z, −y)` transform [`export_glb`] uses (same proper rotation, so
/// winding survives untouched). One `Xform` + `Mesh` prim per exported
/// part: a part using more than one distinct resolved color (module doc,
/// "Materials") splits its faces into `GeomSubset`s, one per USD material
/// (color, opacity, and a reflective material's metallic and roughness), each
/// bound to its own `UsdPreviewSurface` `Material`; a part painted
/// uniformly — or left entirely unpainted, which resolves to the shared
/// default gray the same way 3MF/GLB fall back — binds its `Material`
/// directly on the `Mesh`, no subset needed. Unlike GLB, no texture image
/// is embedded: a textured face's material exports as its resolved tint
/// color only, the same simplification 3MF already makes (module doc,
/// "Materials") and the design doc does not ask USDZ to go beyond.
///
/// Refuses [`ExportError::NothingToExport`] when nothing survives, same as
/// every other writer.
pub fn export_usdz(
    doc: &Document,
    segments_per_turn: u32,
    solids_only: bool,
    cages: bool,
) -> Result<Vec<u8>, ExportError> {
    let normalized = doc.session_closed();
    let doc: &Document = &normalized;
    let solids = collect_export_solids(
        doc,
        &world_roots(doc),
        segments_per_turn,
        solids_only,
        true,
        cages,
    )?;
    write_usdz(&solids, doc.materials()).ok_or(ExportError::NothingToExport)
}

/// One exported USD part: a sanitized-and-uniquified prim identifier (the
/// `Xform`'s name; its child `Mesh` is `"{xform_name}_Mesh"`) plus the
/// original display name (carried as `displayName` prim metadata), the
/// part's own welded point list (Y-up already applied) and triangle fan
/// (`faceVertexIndices`, 3 per face), and each kept triangle's index into
/// the document-wide [`UsdPalette`].
struct UsdPart {
    xform_name: String,
    display_name: String,
    points: Vec<[f32; 3]>,
    face_vertex_indices: Vec<u32>,
    face_materials: Vec<u32>,
    /// Set for an open surface, which Hew draws from both sides.
    double_sided: bool,
}

/// One `Material` prim: its identifier and what its shader is written from.
struct UsdMaterial {
    name: String,
    color: Rgba8,
    /// [`reflective_factors`].
    factors: Option<(f32, f32)>,
}

/// USDZ's own material list, in first-use order, one entry per distinct
/// color, opacity and reflective factors. Separate from [`ColorPalette`]
/// because 3MF has no surface properties to tell two same-color materials
/// apart. The prim name encodes that whole key, so it doubles as the dedup
/// key.
#[derive(Default)]
struct UsdPalette {
    index: BTreeMap<String, u32>,
    order: Vec<UsdMaterial>,
}

impl UsdPalette {
    fn index_of(&mut self, color: Rgba8, factors: Option<(f32, f32)>) -> u32 {
        let name = material_name(color, factors);
        if let Some(&i) = self.index.get(&name) {
            return i;
        }
        let i = self.order.len() as u32;
        self.index.insert(name.clone(), i);
        self.order.push(UsdMaterial {
            name,
            color,
            factors,
        });
        i
    }
}

/// Uniquifies a base identifier against every name handed out so far,
/// appending `_2`, `_3`, … on collision — the same ordinal-suffix shape
/// [`ExportSolid`]'s own naming already uses for unnamed objects.
#[derive(Default)]
struct UniqueNamer {
    used: BTreeSet<String>,
}

impl UniqueNamer {
    fn unique(&mut self, base: &str) -> String {
        if self.used.insert(base.to_string()) {
            return base.to_string();
        }
        let mut n = 2u32;
        loop {
            let candidate = format!("{base}_{n}");
            if self.used.insert(candidate.clone()) {
                return candidate;
            }
            n += 1;
        }
    }
}

/// Sanitizes `name` into a valid USD prim identifier: ASCII
/// alphanumeric/underscore only (everything else, including any non-ASCII
/// character, becomes `_`), never starting with a digit (prefixed with an
/// extra `_` instead), never empty (falls back to `"Part"`). The original
/// name is kept as the prim's `displayName` metadata, except that each
/// character no text format here can hold, such as most control characters,
/// becomes U+FFFD there ([`usda_escape_string`]).
fn sanitize_usd_identifier(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        return "Part".to_string();
    }
    if out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

/// Escapes a Rust string for embedding as a double-quoted `usda` string
/// literal (backslash, double-quote, tab, LF and CR). The other control
/// characters are replaced, as in 3MF ([`text_char`]).
fn usda_escape_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(text_char(c)),
        }
    }
    out
}

/// Format one `f32` component for `usda`: plain decimal (like
/// [`format_coord`], Rust's `f32` `Display` never emits scientific
/// notation), `-0` normalized to `0`.
fn format_usd_float(n: f32) -> String {
    let n = if n == 0.0 { 0.0 } else { n };
    format!("{n}")
}

/// A `Material` prim identifier: `Color_RRGGBB` (`Color_RRGGBBAA` when not
/// opaque) for a plain material, with `_M<metallic>_R<roughness>` appended
/// for a reflective one, the decimal point written `p` (`Color_FF0000_M1_R0p25`).
/// Factors are finite and in 0..=1 (`kernel::Pbr::is_valid`), so their
/// shortest decimal form holds no sign or exponent, and two different values
/// never print alike.
fn material_name(color: Rgba8, factors: Option<(f32, f32)>) -> String {
    let hex = color_hex(color);
    let mut name = format!("Color_{}", hex.trim_start_matches('#'));
    if let Some((metallic, roughness)) = factors {
        let factor = |v: f32| format_usd_float(v).replace('.', "p");
        name.push_str(&format!("_M{}_R{}", factor(metallic), factor(roughness)));
    }
    name
}

/// Builds one [`UsdPart`] per solid with at least one surviving triangle,
/// welding its points independently of every other part (bit-identical
/// positions only, never a tolerance — same rule 3MF's own vertex welding
/// uses) and dropping a triangle a weld collapsed to fewer than 3 distinct
/// vertices, exactly like [`build_3mf_objects`]. Also returns the
/// document-wide [`UsdPalette`] every part's triangles index into.
///
/// Welding happens once per whole part rather than once per material
/// bucket (unlike [`build_glb_meshes`]'s per-primitive welding): USDZ keeps
/// one `Mesh` per part regardless of how many materials it uses, and
/// `GeomSubset` binds materials by face index, not by a separate vertex
/// stream — so there is nothing to gain from welding more narrowly, and
/// welding once keeps the point list smaller.
fn build_usdz_parts(
    solids: &[ExportSolid],
    materials: &MaterialPalette,
) -> (Vec<UsdPart>, UsdPalette) {
    let mut parts = Vec::new();
    let mut palette = UsdPalette::default();
    let mut namer = UniqueNamer::default();
    // The materials' own scope sits beside the parts.
    namer.unique("Materials");

    for solid in solids {
        let tri_count = solid.triangles.len() / 9;
        if tri_count == 0 {
            continue;
        }

        let mut vertex_index: BTreeMap<(u32, u32, u32), u32> = BTreeMap::new();
        let mut points: Vec<[f32; 3]> = Vec::new();
        let mut face_vertex_indices: Vec<u32> = Vec::new();
        let mut face_materials: Vec<u32> = Vec::new();

        let mut vertex_at = |o: usize| -> u32 {
            let x = solid.triangles[o] as f32;
            let y = solid.triangles[o + 1] as f32;
            let z = solid.triangles[o + 2] as f32;
            // Z-up (Hew) -> Y-up (USD): (x, y, z) -> (x, z, -y), same as
            // export_glb's own conversion.
            let gx = norm_zero(x);
            let gy = norm_zero(z);
            let gz = norm_zero(-y);
            let key = (gx.to_bits(), gy.to_bits(), gz.to_bits());
            if let Some(&i) = vertex_index.get(&key) {
                return i;
            }
            let i = points.len() as u32;
            vertex_index.insert(key, i);
            points.push([gx, gy, gz]);
            i
        };

        for t in 0..tri_count {
            let o = t * 9;
            // A sliver that would wind backwards once its meter corners
            // are `f32` is left out before its points are welded in
            // (`writes_forward`), as in GLB; the Y-up swap is a rotation.
            if !writes_forward(&solid.triangles[o..o + 9]) {
                continue;
            }
            let v1 = vertex_at(o);
            let v2 = vertex_at(o + 3);
            let v3 = vertex_at(o + 6);
            if v1 == v2 || v2 == v3 || v1 == v3 {
                // A collapsed triangle carries no geometry — skipped, never
                // repaired (rule 4 in spirit), same as 3MF.
                continue;
            }
            face_vertex_indices.push(v1);
            face_vertex_indices.push(v2);
            face_vertex_indices.push(v3);
            let factors = reflective_factors(solid.materials[t], materials);
            face_materials.push(palette.index_of(solid.colors[t], factors));
        }

        if face_materials.is_empty() {
            continue;
        }

        let base = sanitize_usd_identifier(&solid.name);
        let xform_name = namer.unique(&base);
        parts.push(UsdPart {
            xform_name,
            display_name: solid.name.clone(),
            points,
            face_vertex_indices,
            face_materials,
            double_sided: !solid.watertight,
        });
    }

    (parts, palette)
}

/// Renders the `usda` text layer: stage metadata, one `Xform`/`Mesh` pair
/// per part under `def Xform "Root"`, then one `Material`/`Shader` pair per
/// palette entry under `def Scope "Materials"` inside it, so whatever
/// references the default prim gets the materials too. `UsdPreviewSurface`'s color
/// inputs are linear (OpenUSD's default working color space is Linear
/// Rec.709), so `diffuseColor` gamma-decodes the resolved sRGB byte color
/// the same way [`base_color_factor`] does for GLB's `baseColorFactor` —
/// pure sRGB red/blue (as the module's own tests use) round-trips to exact
/// `0`/`1` linear values, so this needs no floating-point tolerance to
/// pin in a test.
fn render_usda(parts: &[UsdPart], palette: &UsdPalette, version: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    lines.push("#usda 1.0".to_string());
    lines.push("(".to_string());
    lines.push("    defaultPrim = \"Root\"".to_string());
    lines.push("    upAxis = \"Y\"".to_string());
    lines.push("    metersPerUnit = 1".to_string());
    lines.push(format!("    doc = \"Hew {}\"", usda_escape_string(version)));
    lines.push(")".to_string());
    lines.push(String::new());

    lines.push("def Xform \"Root\"".to_string());
    lines.push("{".to_string());
    for part in parts {
        lines.push(format!("    def Xform \"{}\" (", part.xform_name));
        lines.push(format!(
            "        displayName = \"{}\"",
            usda_escape_string(&part.display_name)
        ));
        lines.push("    )".to_string());
        lines.push("    {".to_string());

        let mut distinct: Vec<u32> = part.face_materials.clone();
        distinct.sort_unstable();
        distinct.dedup();

        // A single-material part binds its Material directly on the Mesh, so
        // the Mesh itself needs `MaterialBindingAPI` applied (the applied
        // API schema `rel material:binding` belongs to — usdchecker's
        // `--arkit` pass, the same check AR Quick Look runs, refuses a
        // binding without it); a multi-material part instead binds per
        // `GeomSubset` below, each carrying its own `MaterialBindingAPI`.
        if distinct.len() <= 1 {
            lines.push(format!("        def Mesh \"{}_Mesh\" (", part.xform_name));
            lines.push("            prepend apiSchemas = [\"MaterialBindingAPI\"]".to_string());
            lines.push("        )".to_string());
        } else {
            lines.push(format!("        def Mesh \"{}_Mesh\"", part.xform_name));
        }
        lines.push("        {".to_string());
        lines.push(format!(
            "            uniform bool doubleSided = {}",
            part.double_sided
        ));
        lines.push("            uniform token subdivisionScheme = \"none\"".to_string());

        let face_count = part.face_vertex_indices.len() / 3;
        let counts = vec!["3"; face_count].join(", ");
        lines.push(format!("            int[] faceVertexCounts = [{counts}]"));

        let idx: Vec<String> = part
            .face_vertex_indices
            .iter()
            .map(u32::to_string)
            .collect();
        lines.push(format!(
            "            int[] faceVertexIndices = [{}]",
            idx.join(", ")
        ));

        let pts: Vec<String> = part
            .points
            .iter()
            .map(|p| {
                format!(
                    "({}, {}, {})",
                    format_usd_float(p[0]),
                    format_usd_float(p[1]),
                    format_usd_float(p[2])
                )
            })
            .collect();
        lines.push(format!(
            "            point3f[] points = [{}]",
            pts.join(", ")
        ));

        if distinct.len() <= 1 {
            let mname = &palette.order[part.face_materials[0] as usize].name;
            lines.push(format!(
                "            rel material:binding = </Root/Materials/{mname}>"
            ));
        } else {
            lines.push(
                "            uniform token subsetFamily:materialBind:familyType = \"partition\""
                    .to_string(),
            );
            for &material_idx in &distinct {
                let mname = &palette.order[material_idx as usize].name;
                let face_indices: Vec<String> = part
                    .face_materials
                    .iter()
                    .enumerate()
                    .filter(|&(_, &m)| m == material_idx)
                    .map(|(i, _)| i.to_string())
                    .collect();
                lines.push(format!("            def GeomSubset \"{mname}_faces\" ("));
                lines.push(
                    "                prepend apiSchemas = [\"MaterialBindingAPI\"]".to_string(),
                );
                lines.push("            )".to_string());
                lines.push("            {".to_string());
                lines.push("                uniform token elementType = \"face\"".to_string());
                lines.push(
                    "                uniform token familyName = \"materialBind\"".to_string(),
                );
                lines.push(format!(
                    "                int[] indices = [{}]",
                    face_indices.join(", ")
                ));
                lines.push(format!(
                    "                rel material:binding = </Root/Materials/{mname}>"
                ));
                lines.push("            }".to_string());
            }
        }

        lines.push("        }".to_string());
        lines.push("    }".to_string());
    }
    lines.push(String::new());

    lines.push("    def Scope \"Materials\"".to_string());
    lines.push("    {".to_string());
    for material in &palette.order {
        let color = material.color;
        let mname = &material.name;
        lines.push(format!("        def Material \"{mname}\""));
        lines.push("        {".to_string());
        lines.push(format!(
            "            token outputs:surface.connect = </Root/Materials/{mname}/PreviewSurface.outputs:surface>"
        ));
        lines.push(String::new());
        lines.push("            def Shader \"PreviewSurface\"".to_string());
        lines.push("            {".to_string());
        lines.push("                uniform token info:id = \"UsdPreviewSurface\"".to_string());
        lines.push(format!(
            "                color3f inputs:diffuseColor = ({}, {}, {})",
            format_usd_float(srgb_channel_to_linear(color.r)),
            format_usd_float(srgb_channel_to_linear(color.g)),
            format_usd_float(srgb_channel_to_linear(color.b)),
        ));
        let (metallic, roughness) = material.factors.unwrap_or((0.0, 0.8));
        lines.push(format!(
            "                float inputs:metallic = {}",
            format_usd_float(metallic)
        ));
        lines.push(format!(
            "                float inputs:roughness = {}",
            format_usd_float(roughness)
        ));
        if color.a != 255 {
            lines.push(format!(
                "                float inputs:opacity = {}",
                format_usd_float(f32::from(color.a) / 255.0)
            ));
        }
        lines.push("                token outputs:surface".to_string());
        lines.push("            }".to_string());
        lines.push("        }".to_string());
    }
    lines.push("    }".to_string());
    lines.push("}".to_string());

    lines.join("\n") + "\n"
}

/// Assembles the USDZ container: a single 64-byte-aligned, stored
/// `model.usda` entry. Returns `None` when no solid contributes a triangle
/// (every part empty or fully degenerate), matching [`write_3mf`]/
/// [`write_glb`]'s own "nothing survived" contract.
fn write_usdz(solids: &[ExportSolid], materials: &MaterialPalette) -> Option<Vec<u8>> {
    let (parts, palette) = build_usdz_parts(solids, materials);
    if parts.is_empty() {
        return None;
    }
    let version = env!("CARGO_PKG_VERSION");
    let usda = render_usda(&parts, &palette, version);

    let out_cursor = Cursor::new(Vec::<u8>::new());
    let mut zip = zip::ZipWriter::new(out_cursor);
    zip_add_stored_entry(&mut zip, "model.usda", usda.as_bytes(), 64)
        .expect("zip write must not fail");
    Some(zip.finish().expect("zip finish must not fail").into_inner())
}

// ------------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use kernel::{Document, ImageFormat, ImportNode, ImportScene, Material, MeshRecipe, Texture};

    /// A unit-cube mesh recipe (CCW-from-outside faces) — same fixture
    /// `crates/hew-cli/src/host.rs`'s own tests use.
    fn unit_box_mesh(name: &str) -> MeshRecipe {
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
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ];
        let face_count = faces.len();
        MeshRecipe {
            name: name.to_string(),
            positions,
            faces,
            face_materials: vec![kernel::serialize::NO_MATERIAL; face_count],
            face_uv_frames: vec![None; face_count],
            face_holes: vec![Vec::new(); face_count],
            base_material: kernel::serialize::NO_MATERIAL,
            tags: Vec::new(),
            extra: Default::default(),
        }
    }

    fn box_document() -> Document {
        let mut doc = Document::new();
        let scene = ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots: vec![ImportNode::Mesh(unit_box_mesh("Box"))],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        };
        doc.ingest(scene, Vec::new()).expect("ingest a plain box");
        doc
    }

    /// A unit box with face 0 painted red, face 1 painted blue, and faces
    /// 2–5 left unpainted (falling back to the default gray) — the fixture
    /// every materials/color test below builds on. Returns the document
    /// plus the two painted `MaterialId`s in dense-index order.
    fn painted_box_document() -> (Document, MaterialId, MaterialId) {
        let mut doc = Document::new();
        let mut mesh = unit_box_mesh("Box");
        mesh.face_materials[0] = 0;
        mesh.face_materials[1] = 1;
        let scene = ImportScene {
            materials: vec![
                Material::solid("Red", Rgba8::rgb(0xff, 0x00, 0x00)),
                Material::solid("Blue", Rgba8::rgb(0x00, 0x00, 0xff)),
            ],
            defs: Vec::new(),
            roots: vec![ImportNode::Mesh(mesh)],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        };
        doc.ingest(scene, Vec::new()).expect("ingest a painted box");
        let ids = doc.material_ids();
        (doc, ids[0], ids[1])
    }

    /// A unit box with face 0 painted with a textured material (a tiny fake
    /// "PNG" — the kernel never decodes image bytes, so any opaque blob
    /// stands in) and the rest left unpainted.
    fn textured_box_document() -> Document {
        let mut doc = Document::new();
        let mut mesh = unit_box_mesh("Box");
        mesh.face_materials[0] = 0;
        let texture = Texture {
            image: b"not a real png, just an opaque authored blob".to_vec(),
            format: ImageFormat::Png,
            world_size: [0.5, 0.5],
        };
        let scene = ImportScene {
            materials: vec![Material::textured(
                "Brick",
                Rgba8::rgb(0x20, 0x40, 0x60),
                texture,
            )],
            defs: Vec::new(),
            roots: vec![ImportNode::Mesh(mesh)],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        };
        doc.ingest(scene, Vec::new())
            .expect("ingest a textured box");
        doc
    }

    /// A single open (non-watertight) quad face — one boundary edge with no
    /// twin, so `Document::object_solid` reports `false`. Used to prove
    /// `solids_only` toggles inclusion the way the module doc promises.
    fn open_quad_document() -> Document {
        let mut doc = Document::new();
        let mesh = MeshRecipe {
            name: "OpenQuad".to_string(),
            positions: vec![
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(1.0, 1.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
            ],
            faces: vec![vec![0, 1, 2, 3]],
            face_materials: vec![kernel::serialize::NO_MATERIAL],
            face_uv_frames: vec![None],
            face_holes: vec![Vec::new()],
            base_material: kernel::serialize::NO_MATERIAL,
            tags: Vec::new(),
            extra: Default::default(),
        };
        let scene = ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots: vec![ImportNode::Mesh(mesh)],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        };
        doc.ingest(scene, Vec::new()).expect("ingest an open quad");
        doc
    }

    // ---------------------------------------------------------------- STL

    #[test]
    fn smoothed_stl_differs_from_cage_and_cages_flag_restores_it() {
        let mut doc = box_document();
        let cage = export_stl(&doc, 0, true, false).unwrap();
        let id = doc.visible_object_ids()[0];
        doc.set_smooth_level(id, 1).unwrap();
        let smooth = export_stl(&doc, 0, true, false).unwrap();
        assert_ne!(smooth, cage, "a smoothed object exports its Smooth surface");
        let count = |b: &[u8]| u32::from_le_bytes([b[80], b[81], b[82], b[83]]);
        assert_eq!(count(&smooth), 48, "24 quads, two triangles each");
        assert_eq!(
            export_stl(&doc, 0, true, true).unwrap(),
            cage,
            "cages restores the cage"
        );
        // The named formats follow the same switch.
        assert_ne!(
            export_3mf(&doc, 0, true, false).unwrap(),
            export_3mf(&doc, 0, true, true).unwrap()
        );
    }

    #[test]
    fn export_stl_produces_a_well_formed_binary_stl_with_twelve_triangles() {
        let doc = box_document();
        let bytes = export_stl(&doc, 0, true, false).expect("a solid box exports");
        // Version-agnostic: the header is "Hew <version> binary STL…", so
        // assert the stable signature prefix, not a version digit (a version
        // bump must not break this).
        assert_eq!(&bytes[0..4], b"Hew ");
        let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap());
        assert_eq!(count, 12, "a box triangulates to 12 triangles (2 per face)");
        assert_eq!(bytes.len(), 80 + 4 + 12 * 50);
    }

    #[test]
    fn export_stl_refuses_nothing_to_export_on_an_empty_document() {
        let doc = Document::new();
        let err = export_stl(&doc, 0, true, false).unwrap_err();
        assert_eq!(err.name(), "nothing_to_export");
    }

    /// A collinear, zero-area facet has no area the file can hold, so it
    /// is left out (covering nothing, it cannot open a solid); the real
    /// triangle beside it is written. Real models routinely tessellate
    /// into such slivers where a face has a vertex along a straight edge.
    #[test]
    fn write_binary_stl_omits_degenerate_triangles() {
        #[rustfmt::skip]
        let soup = [
            // One real triangle in the XY plane (unit right triangle).
            0.0, 0.0, 0.0,  1.0, 0.0, 0.0,  0.0, 1.0, 0.0,
            // One degenerate (collinear, zero-area) triangle.
            0.0, 0.0, 0.0,  1.0, 0.0, 0.0,  2.0, 0.0, 0.0,
        ];
        let bytes = write_binary_stl(&soup, &[]).unwrap();
        let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap());
        assert_eq!(count, 1, "the degenerate triangle is omitted, not repaired");
    }

    fn tetra_soup(points: [Point3; 4]) -> Vec<f64> {
        [[0, 2, 1], [0, 3, 2], [0, 1, 3], [1, 2, 3]]
            .into_iter()
            .flat_map(|face| {
                face.into_iter().flat_map(|i| {
                    let p = points[i];
                    [p.x, p.y, p.z]
                })
            })
            .collect()
    }

    fn decoded_closed_stl_volume(bytes: &[u8]) -> f64 {
        let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
        assert_eq!(bytes.len(), 84 + count * 50);
        let mut edges = BTreeMap::new();
        let mut six_volume = 0.0;
        for triangle in bytes[84..].as_chunks::<50>().0 {
            let read = |i| f64::from(f32::from_le_bytes(triangle[i..i + 4].try_into().unwrap()));
            let point = |i| Point3::new(read(i), read(i + 4), read(i + 8));
            let normal = point(0).to_vec();
            let vertices = [point(12), point(24), point(36)];
            let cross = (vertices[1] - vertices[0]).cross(vertices[2] - vertices[0]);
            assert!(cross.length() > 0.0 && cross.dot(normal) > 0.0);
            six_volume += vertices[0]
                .to_vec()
                .dot(vertices[1].to_vec().cross(vertices[2].to_vec()));
            let key = |p: Point3| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()];
            for i in 0..3 {
                *edges
                    .entry((key(vertices[i]), key(vertices[(i + 1) % 3])))
                    .or_insert(0) += 1;
            }
        }
        for ((a, b), uses) in &edges {
            assert_eq!(*uses, 1);
            assert_eq!(edges.get(&(*b, *a)), Some(&1));
        }
        six_volume / 6.0 / 1e9 // mm³ to m³
    }

    #[test]
    fn stl_preserves_a_closed_tetrahedron_of_small_valid_triangles() {
        // Every facet was below the old fixed area threshold. All are
        // representable, including their normals and exact shared corners.
        let side = 1e-7;
        let soup = tetra_soup([
            Point3::ORIGIN,
            Point3::new(side, 0.0, 0.0),
            Point3::new(0.0, side, 0.0),
            Point3::new(0.0, 0.0, side),
        ]);
        let bytes = write_binary_stl(&soup, std::slice::from_ref(&(0..4))).unwrap();
        assert_eq!(u32::from_le_bytes(bytes[80..84].try_into().unwrap()), 4);
        let actual = decoded_closed_stl_volume(&bytes);
        let expected = side * side * side / 6.0;
        assert!((actual - expected).abs() <= expected * 8.0 * f64::from(f32::EPSILON));
    }

    #[test]
    fn stl_refuses_nonfinite_and_overflowing_coordinates() {
        for coordinate in [f64::NAN, f64::INFINITY, f64::MAX, 1e38] {
            let soup = [coordinate, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
            assert!(matches!(
                write_binary_stl(&soup, &[]),
                Err(ExportError::StlIntegrity(_))
            ));
        }
        // At 100 km, mm-f32 cannot distinguish these 1 mm offsets.
        let soup = [
            100_000.0,
            100_000.0,
            0.0,
            100_000.001,
            100_000.0,
            0.0,
            100_000.0,
            100_000.001,
            0.0,
        ];
        // On its own it is omitted like any sliver the file cannot hold.
        let bytes = write_binary_stl(&soup, &[]).unwrap();
        assert_eq!(u32::from_le_bytes(bytes[80..84].try_into().unwrap()), 0);
    }

    #[test]
    fn stl_omits_a_triangle_whose_winding_flips_after_rounding() {
        // At 1000 mm one f32 ULP is 1/16384 mm. The original signed
        // area is positive (1.3 - 2*0.6 ULP); rounded it is negative
        // (1 - 2*1 ULP). This is not a zero-area input triangle.
        let ulp = 1.0 / 16384.0;
        let soup = [
            1.0,
            1.0,
            0.0,
            1.001,
            (1000.0 + 0.6 * ulp) / 1000.0,
            0.0,
            1.002,
            (1000.0 + 1.3 * ulp) / 1000.0,
            0.0,
        ];
        let mm: Vec<_> = soup.iter().map(|v| v * 1000.0).collect();
        let signed = |p: &[f64]| (p[3] - p[0]) * (p[7] - p[1]) - (p[4] - p[1]) * (p[6] - p[0]);
        assert!(signed(&mm) > 0.0);
        let rounded: Vec<_> = mm.iter().map(|v| f64::from(*v as f32)).collect();
        assert!(signed(&rounded) < 0.0);
        // Written backwards its stored normal would contradict its
        // vertices, so it is omitted instead.
        let bytes = write_binary_stl(&soup, &[]).unwrap();
        assert_eq!(u32::from_le_bytes(bytes[80..84].try_into().unwrap()), 0);
    }

    #[test]
    fn stl_refuses_a_vertex_pinch_that_only_rounding_creates() {
        // Two tetrahedra whose apexes differ by 1e-12 m (1e-9 mm) at
        // 1000 mm: distinct in f64, the same f32 position in the file, so
        // the one solid would pinch at a vertex the model does not have.
        let apex = |x: f64| Point3::new(x, 1.0, 1.0);
        let a = tetra_soup([
            apex(1.0),
            Point3::new(2.0, 1.0, 1.0),
            Point3::new(1.0, 2.0, 1.0),
            Point3::new(1.0, 1.0, 2.0),
        ]);
        let b = tetra_soup([
            apex(1.0 + 1e-12),
            Point3::new(0.0, 1.0, 1.0),
            Point3::new(1.0, 0.0, 1.0),
            Point3::new(1.0, 1.0, 0.0),
        ]);
        let both: Vec<_> = a.iter().copied().chain(b).collect();
        let error = write_binary_stl(&both, std::slice::from_ref(&(0..8))).unwrap_err();
        assert!(error.message().contains("vertex"));
        // Separate objects are independent even at coincident positions.
        let duplicate: Vec<_> = a.iter().chain(&a).copied().collect();
        write_binary_stl(&duplicate, &[0..4, 4..8]).unwrap();
    }

    #[test]
    fn stl_exports_a_defect_the_model_already_had_unchanged() {
        // A tetrahedron missing a face is open before any rounding: that
        // is the model's own state, not damage done by the file format.
        let soup = tetra_soup([
            Point3::ORIGIN,
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(0.0, 0.0, 1.0),
        ]);
        let bytes = write_binary_stl(&soup[..27], std::slice::from_ref(&(0..3))).unwrap();
        assert_eq!(u32::from_le_bytes(bytes[80..84].try_into().unwrap()), 3);
        // An inside-out closed shell keeps its orientation too.
        let inverted: Vec<f64> = soup
            .chunks(9)
            .flat_map(|t| [t[0], t[1], t[2], t[6], t[7], t[8], t[3], t[4], t[5]])
            .collect();
        let bytes = write_binary_stl(&inverted, std::slice::from_ref(&(0..4))).unwrap();
        assert_eq!(u32::from_le_bytes(bytes[80..84].try_into().unwrap()), 4);
    }

    #[test]
    fn stl_refuses_a_shell_that_flattens_without_degenerate_triangles() {
        let soup = tetra_soup([
            Point3::new(0.0, 0.0, 100_000.0),
            Point3::new(1.0, 0.0, 100_000.0),
            Point3::new(0.0, 1.0, 100_000.0),
            Point3::new(0.25, 0.25, 100_000.001),
        ]);
        let error = write_binary_stl(&soup, std::slice::from_ref(&(0..4))).unwrap_err();
        assert!(error.message().contains("volume"));
    }

    #[test]
    fn unsafe_stl_failure_propagates_through_the_public_dispatch() {
        let mut doc = box_document();
        let id = doc.visible_object_ids()[0];
        doc.transform_object(id, &kernel::Transform::uniform_scale(0.001))
            .unwrap();
        doc.transform_object(
            id,
            &kernel::Transform::translation(kernel::Vec3::new(100_000.0, 100_000.0, 100_000.0)),
        )
        .unwrap();
        let before = doc.save();
        for error in [
            export_stl(&doc, 0, true, false).unwrap_err(),
            export(&doc, "stl", 0, true, false).unwrap_err(),
        ] {
            assert!(matches!(error, ExportError::StlIntegrity(_)));
            assert_eq!(error.name(), "export_failed");
            assert!(error.message().contains("No file was produced"));
        }
        assert_eq!(doc.save(), before);
    }

    /// A mirrored (negative-determinant) instance pose flips triangle
    /// winding under `collect_export_solids` — the same recipe
    /// `stlExport.ts`'s retired `collectKernelTriangles` used, now
    /// exercised through the material-aware traversal (module doc):
    /// per-triangle color/UV must stay aligned with the flipped vertex
    /// order rather than panicking or silently misindexing. Two instances
    /// of the same one-object component (identity + mirror pose) export as
    /// 2 separate 3MF objects, each the box's usual 8 vertices/12
    /// triangles.
    #[test]
    fn export_3mf_handles_a_mirrored_instance_without_corrupting_materials() {
        let mut doc = box_document();
        let obj_id = doc.visible_object_ids()[0];
        let (component, _first_instance, _change) = doc
            .make_component(&[kernel::NodeId::Object(obj_id)])
            .expect("make a component from the box");
        let mirrored = kernel::Transform::scale(kernel::Vec3::new(-1.0, 1.0, 1.0));
        doc.place_instance(component, mirrored)
            .expect("place a mirrored second instance");

        let bytes = export_3mf(&doc, 0, true, false).expect("both instances export");
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("a valid zip");
        let mut model = String::new();
        std::io::Read::read_to_string(
            &mut zip
                .by_name("3D/3dmodel.model")
                .expect("model entry present"),
            &mut model,
        )
        .unwrap();
        assert_eq!(model.matches("<object ").count(), 2, "{model}");
        assert_eq!(
            model.matches("<vertex ").count(),
            16,
            "8 per instance: {model}"
        );
        assert_eq!(
            model.matches("<triangle ").count(),
            24,
            "12 per instance: {model}"
        );
    }

    /// The session-normalization defect this fixes (module doc, "Session
    /// normalization"): a component placed twice exports both instances;
    /// opening a component-edit session on ONE of them used to make the
    /// other's export silently vanish (`open_explode_session` hides every
    /// sibling placement for the session's duration, and the traversal
    /// honored that hiding) even though `hew.doc.save` was never fooled.
    /// Export must see what save sees — same triangle count before and
    /// during the session.
    #[test]
    fn export_sees_the_same_document_a_session_normalized_save_would() {
        let mut doc = box_document();
        let obj_id = doc.visible_object_ids()[0];
        let (component, first_instance, _change) = doc
            .make_component(&[kernel::NodeId::Object(obj_id)])
            .expect("make a component from the box");
        let translated = kernel::Transform::translation(kernel::Vec3::new(2.0, 0.0, 0.0));
        doc.place_instance(component, translated)
            .expect("place a second instance");

        let before = export_stl(&doc, 0, true, false).expect("both instances export");
        let count_before = u32::from_le_bytes(before[80..84].try_into().unwrap());
        assert_eq!(count_before, 24, "two box instances, 12 triangles each");

        doc.open_explode_session(first_instance)
            .expect("open a session on the first instance");

        let after = export_stl(&doc, 0, true, false).expect("still exports mid-session");
        let count_after = u32::from_le_bytes(after[80..84].try_into().unwrap());
        assert_eq!(
            count_after, count_before,
            "a live export mid-session must see what a live save sees — \
             the sibling instance must not silently vanish"
        );
    }

    /// A painted, multi-object, instanced model — the acceptance scenario
    /// this whole effort was checked against (compared by hand against the
    /// retired TypeScript writers over an equivalent hand-built scene; see
    /// this effort's final report for that comparison). Two top-level
    /// objects (one painted, one plain) plus a plain component placed
    /// twice: 4 parts, 4×8 = 32 vertices, 4×12 = 48 triangles, exactly 2
    /// distinct colors (the painted face's red, and the default gray every
    /// unpainted face and instance shares).
    #[test]
    fn export_3mf_handles_a_painted_multi_object_instanced_model() {
        let mut doc = box_document(); // "Box": one object, all faces default.
        let mut painted_mesh = unit_box_mesh("Painted");
        painted_mesh.face_materials[0] = 0;
        let scene = ImportScene {
            materials: vec![Material::solid("Red", Rgba8::rgb(0xff, 0x00, 0x00))],
            defs: Vec::new(),
            roots: vec![ImportNode::Mesh(painted_mesh)],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        };
        doc.ingest(scene, Vec::new())
            .expect("ingest a second, painted box");

        // A plain (unpainted) third box becomes a component, placed twice —
        // the instanced half of the scenario.
        let scene = ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots: vec![ImportNode::Mesh(unit_box_mesh("LegSrc"))],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        };
        doc.ingest(scene, Vec::new())
            .expect("ingest the component source box");
        let leg_src_id = *doc
            .visible_object_ids()
            .iter()
            .find(|&&id| doc.object_name(id) == Some("LegSrc"))
            .expect("the component source object is present");
        let (component, _first_instance, _change) = doc
            .make_component(&[kernel::NodeId::Object(leg_src_id)])
            .expect("make a component from the plain box");
        doc.place_instance(
            component,
            kernel::Transform::translation(kernel::Vec3::new(4.0, 0.0, 0.0)),
        )
        .expect("place a second instance");

        let bytes = export_3mf(&doc, 0, true, false).expect("the whole scene exports");
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("a valid zip");
        let mut model = String::new();
        std::io::Read::read_to_string(
            &mut zip
                .by_name("3D/3dmodel.model")
                .expect("model entry present"),
            &mut model,
        )
        .unwrap();

        // 4 parts total: 2 top-level objects (Box, Painted) + 2 placed
        // instances of the LegSrc component.
        assert_eq!(model.matches("<object ").count(), 4, "{model}");
        assert_eq!(model.matches("<vertex ").count(), 32, "{model}");
        assert_eq!(model.matches("<triangle ").count(), 48, "{model}");
        assert_eq!(
            model.matches("<base ").count(),
            2,
            "red + default gray: {model}"
        );
        assert!(model.contains("#FF0000"), "{model}");
        assert!(model.contains("#CCCCCC"), "{model}");

        let stl = export_stl(&doc, 0, true, false).expect("the whole scene exports to stl too");
        let count = u32::from_le_bytes(stl[80..84].try_into().unwrap());
        assert_eq!(count, 48, "4 boxes, 12 triangles each");
    }

    /// A painted placement exports in its own material: an unpainted member
    /// face resolves through the instance (docs/dev/HEW_FILE_FORMAT.md
    /// §4.4), whole-document and selection exports alike.
    #[test]
    fn a_painted_instance_exports_its_material_on_unpainted_member_faces() {
        let mut doc = box_document();
        let src = doc.visible_object_ids()[0];
        let (component, first, _) = doc
            .make_component(&[kernel::NodeId::Object(src)])
            .expect("make a component from the box");
        let (second, _) = doc
            .place_instance(
                component,
                kernel::Transform::translation(kernel::Vec3::new(4.0, 0.0, 0.0)),
            )
            .expect("place a second instance");
        let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(0x00, 0x00, 0xff)));
        doc.set_instance_material(second, Some(blue)).unwrap();

        let solids = collect_export_solids(&doc, &world_roots(&doc), 0, true, true, false).unwrap();
        assert_eq!(solids.len(), 2);
        let blue_parts = solids
            .iter()
            .filter(|s| s.materials.iter().all(|&m| m == Some(blue)))
            .count();
        assert_eq!(blue_parts, 1, "only the painted placement is blue");

        let only_first = vec![RenderRoot::Occurrence(
            doc.occurrence_at(&[], kernel::NodeId::Instance(first))
                .unwrap(),
        )];
        let solids = collect_export_solids(&doc, &only_first, 0, true, false, false).unwrap();
        assert!(solids[0].materials.iter().all(|&m| m.is_none()));
        let only_second = vec![RenderRoot::Occurrence(
            doc.occurrence_at(&[], kernel::NodeId::Instance(second))
                .unwrap(),
        )];
        let solids = collect_export_solids(&doc, &only_second, 0, true, false, false).unwrap();
        assert!(solids[0].materials.iter().all(|&m| m == Some(blue)));
    }

    // ------------------------------------------------------------- dispatch

    /// [`export`]'s format dispatch reaches the same writer the direct
    /// per-format entry point does — pinned on STL since it is cheapest to
    /// assert byte-for-byte.
    #[test]
    fn export_dispatches_by_format() {
        let doc = box_document();
        let direct = export_stl(&doc, 0, true, false).unwrap();
        let dispatched = export(&doc, "stl", 0, true, false).unwrap();
        assert_eq!(direct, dispatched);
    }

    #[test]
    fn export_refuses_host_capability_missing_for_an_unrecognized_format() {
        let doc = box_document();
        let err = export(&doc, "obj", 0, true, false).unwrap_err();
        assert_eq!(err.name(), "host_capability_missing");
        assert_eq!(err.message(), "Unrecognized export format \"obj\".");
    }

    /// `hew.doc.export`'s refusal inventory (`crates/api/src/registry.rs`)
    /// and docs/API_REFERENCE.gen.md publish these three names verbatim —
    /// a changed name here is a breaking protocol change, so it is pinned
    /// directly rather than left to drift with a rename.
    #[test]
    fn export_error_names_are_pinned() {
        assert_eq!(ExportError::NothingToExport.name(), "nothing_to_export");
        assert_eq!(
            ExportError::StlIntegrity("unsafe mesh").name(),
            "export_failed"
        );
        assert_eq!(
            ExportError::Failed(tessellate::TessellateError::DegenerateFace {
                face: kernel::FaceId::default()
            })
            .name(),
            "export_failed"
        );
        assert_eq!(
            ExportError::UnsupportedFormat("obj".to_string()).name(),
            "host_capability_missing"
        );
    }

    // ---------------------------------------------------------------- 3MF

    /// A box exports as one 3MF `<object>` with 8 welded vertices and 12
    /// triangles (2 per face) — unzips the real container and greps the
    /// model XML rather than trusting the writer's own counters.
    #[test]
    fn export_3mf_produces_one_object_with_eight_vertices_and_twelve_triangles() {
        let doc = box_document();
        let bytes = export_3mf(&doc, 0, true, false).expect("a solid box exports to 3mf");

        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("a valid zip");
        assert!(zip.by_name("[Content_Types].xml").is_ok());
        assert!(zip.by_name("_rels/.rels").is_ok());
        let mut model = String::new();
        std::io::Read::read_to_string(
            &mut zip
                .by_name("3D/3dmodel.model")
                .expect("model entry present"),
            &mut model,
        )
        .unwrap();

        assert!(model.contains("unit=\"meter\""), "{model}");
        assert_eq!(model.matches("<object ").count(), 1, "{model}");
        assert_eq!(model.matches("<vertex ").count(), 8, "{model}");
        assert_eq!(model.matches("<triangle ").count(), 12, "{model}");
        assert_eq!(model.matches("<item ").count(), 1, "{model}");
    }

    #[test]
    fn export_3mf_refuses_nothing_to_export_on_an_empty_document() {
        let doc = Document::new();
        let err = export_3mf(&doc, 0, true, false).unwrap_err();
        assert_eq!(err.name(), "nothing_to_export");
    }

    #[test]
    fn export_3mf_is_byte_identical_across_two_exports() {
        let doc = box_document();
        let a = export_3mf(&doc, 0, true, false).unwrap();
        let b = export_3mf(&doc, 0, true, false).unwrap();
        assert_eq!(a, b, "3MF export must be deterministic");
    }

    /// The defect this whole effort fixes: a painted document now exports
    /// colors. Two painted faces plus four default-gray ones dedupe into
    /// exactly 3 `<base>` entries (module doc, "Materials"); the object
    /// declares one of them as its `pindex` default, and at least one
    /// triangle needs a `p1` override for the colors that differ from it.
    #[test]
    fn export_3mf_encodes_face_colors_via_basematerials() {
        let (doc, _red, _blue) = painted_box_document();
        let bytes = export_3mf(&doc, 0, true, false).expect("a painted box exports to 3mf");

        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("a valid zip");
        let mut model = String::new();
        std::io::Read::read_to_string(
            &mut zip
                .by_name("3D/3dmodel.model")
                .expect("model entry present"),
            &mut model,
        )
        .unwrap();

        assert!(model.contains("<basematerials id=\"1\">"), "{model}");
        assert!(
            model.contains("<base name=\"#FF0000\" displaycolor=\"#FF0000\"/>"),
            "{model}"
        );
        assert!(
            model.contains("<base name=\"#0000FF\" displaycolor=\"#0000FF\"/>"),
            "{model}"
        );
        assert!(
            model.contains("<base name=\"#CCCCCC\" displaycolor=\"#CCCCCC\"/>"),
            "{model}"
        );
        assert_eq!(
            model.matches("<base ").count(),
            3,
            "3 distinct colors: {model}"
        );
        assert!(model.contains("pid=\"1\" pindex="), "{model}");
        assert!(
            model.contains(" p1=\""),
            "at least one triangle overrides the object default: {model}"
        );
    }

    /// A textured face has no core-3MF representation, so it exports as its
    /// material's TINT color (module doc, "Materials") — the same rule the
    /// retired TypeScript writer's doc comment specified. No image bytes of
    /// any kind end up in the container.
    #[test]
    fn export_3mf_renders_a_textured_face_as_its_tint_color() {
        let doc = textured_box_document();
        let bytes = export_3mf(&doc, 0, true, false).expect("a textured box exports to 3mf");

        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("a valid zip");
        let mut model = String::new();
        std::io::Read::read_to_string(
            &mut zip
                .by_name("3D/3dmodel.model")
                .expect("model entry present"),
            &mut model,
        )
        .unwrap();
        assert!(
            model.contains("<base name=\"#204060\" displaycolor=\"#204060\"/>"),
            "{model}"
        );
        assert!(
            !model.to_lowercase().contains("texture") && !model.to_lowercase().contains("image"),
            "core 3MF carries no texture data: {model}"
        );
    }

    /// Ported from the retired `threeMfExport.test.ts`'s "skips triangles
    /// whose welded indices collapse, and counts them": a triangle with
    /// three coincident corners welds to fewer than 3 distinct vertices
    /// (forbidden by the 3MF spec) and is dropped — before its color ever
    /// reaches the palette, not after. Exercises [`build_3mf_objects`]
    /// directly over a hand-built [`ExportSolid`], the pure-writer level
    /// the retired test worked at (no kernel document needed).
    #[test]
    fn build_3mf_objects_skips_a_collapsed_triangle_before_its_color_enters_the_palette() {
        #[rustfmt::skip]
        let triangles = vec![
            // Collapsed: two corners coincide.
            3.0, 3.0, 3.0,  3.0, 3.0, 3.0,  4.0, 4.0, 4.0,
            // Real.
            0.0, 0.0, 0.0,  1.0, 0.0, 0.0,  0.0, 1.0, 0.0,
        ];
        let solid = ExportSolid {
            name: "Part".to_string(),
            glb_name: None,
            component: None,
            normals: Vec::new(),
            triangles,
            colors: vec![Rgba8::rgb(0x00, 0x00, 0xff), Rgba8::rgb(0xff, 0x00, 0x00)],
            materials: vec![None, None],
            uvs: vec![[0.0; 2]; 6],
            watertight: true,
        };
        let (objects, palette) = build_3mf_objects(&[solid]);
        assert_eq!(objects.len(), 1);
        assert_eq!(
            objects[0].triangle_lines.len(),
            1,
            "the collapsed triangle is dropped"
        );
        assert_eq!(
            palette.order,
            vec!["#FF0000".to_string()],
            "the dropped triangle's blue never entered the palette"
        );
    }

    /// Ported from the retired `threeMfExport.test.ts`'s "escapes XML
    /// metacharacters in part names".
    #[test]
    fn render_3mf_model_escapes_xml_metacharacters_in_names() {
        let solid = ExportSolid {
            name: "A<B & \"C\"".to_string(),
            glb_name: None,
            component: None,
            normals: Vec::new(),
            triangles: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            colors: vec![Rgba8::rgb(0xff, 0x00, 0x00)],
            materials: vec![None],
            uvs: vec![[0.0; 2]; 3],
            watertight: true,
        };
        let (objects, palette) = build_3mf_objects(&[solid]);
        let model = render_3mf_model(&objects, &palette, "1.2.3");
        assert!(
            model.contains("name=\"A&lt;B &amp; &quot;C&quot;\""),
            "{model}"
        );
    }

    // -------------------------------------------------------- solids_only

    /// `solids_only=true` (the headless/live-API default) drops a non-solid
    /// object entirely — nothing survives an all-open document. `false`
    /// (the interactive app's own `Scene::export`) includes it, matching
    /// what the retired TypeScript writers always exported (module doc,
    /// "Non-solid inclusion").
    #[test]
    fn solids_only_toggles_non_solid_inclusion() {
        let doc = open_quad_document();
        assert!(
            export_stl(&doc, 0, true, false).is_err(),
            "solids-only drops the open quad"
        );
        assert!(export_3mf(&doc, 0, true, false).is_err());
        assert!(export_glb(&doc, 0, true, false).is_err());

        let stl = export_stl(&doc, 0, false, false).expect("permissive mode includes it");
        let count = u32::from_le_bytes(stl[80..84].try_into().unwrap());
        assert_eq!(count, 2, "one quad triangulates to 2 triangles");

        let glb = export_glb(&doc, 0, false, false).expect("permissive mode includes it");
        let (json, _bin) = glb_chunks(&glb);
        assert_eq!(json["meshes"].as_array().unwrap().len(), 1);
    }

    // ----------------------------------------------------------------- GLB

    fn glb_chunks(bytes: &[u8]) -> (serde_json::Value, Vec<u8>) {
        assert_eq!(&bytes[0..4], b"glTF", "GLB magic");
        let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        assert_eq!(version, 2, "glTF version");
        let total_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        assert_eq!(total_len, bytes.len(), "declared length matches the file");

        let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        assert_eq!(&bytes[16..20], b"JSON");
        let json_start = 20;
        let json_bytes = &bytes[json_start..json_start + json_len];
        let json: serde_json::Value = serde_json::from_slice(json_bytes).expect("valid JSON chunk");

        let bin_header = json_start + json_len;
        let bin_len =
            u32::from_le_bytes(bytes[bin_header..bin_header + 4].try_into().unwrap()) as usize;
        assert_eq!(&bytes[bin_header + 4..bin_header + 8], b"BIN\0");
        let bin_start = bin_header + 8;
        let bin_bytes = bytes[bin_start..bin_start + bin_len].to_vec();
        assert_eq!(bin_start + bin_len, bytes.len(), "no trailing garbage");

        (json, bin_bytes)
    }

    /// A box exports as one GLB node/mesh: 24 welded vertices (each
    /// corner split by its three face normals), 12 triangles (36 indices) — parses the container headers and the JSON chunk by
    /// hand rather than trusting a glTF library.
    #[test]
    fn export_glb_produces_a_well_formed_container_with_one_mesh() {
        let doc = box_document();
        let bytes = export_glb(&doc, 0, true, false).expect("a solid box exports to glb");
        let (json, bin) = glb_chunks(&bytes);

        assert_eq!(json["asset"]["version"], "2.0");
        assert_eq!(json["nodes"].as_array().unwrap().len(), 1);
        assert_eq!(json["meshes"].as_array().unwrap().len(), 1);
        let materials = json["materials"].as_array().unwrap();
        assert_eq!(materials.len(), 1, "unpainted: {json}");
        assert_eq!(materials[0]["extras"]["hewUnpainted"], true);

        let accessors = json["accessors"].as_array().unwrap();
        assert_eq!(accessors.len(), 3, "POSITION, NORMAL and indices accessors");
        let attributes = &json["meshes"][0]["primitives"][0]["attributes"];
        assert_eq!(attributes["POSITION"], 0);
        assert_eq!(attributes["NORMAL"], 1);
        assert_eq!(json["meshes"][0]["primitives"][0]["indices"], 2);
        let pos_accessor = &accessors[0];
        assert_eq!(pos_accessor["type"], "VEC3");
        assert_eq!(pos_accessor["componentType"], 5126);
        assert_eq!(pos_accessor["count"], 24, "24 welded box vertices");
        assert!(pos_accessor["min"].is_array(), "min is required by spec");
        assert!(pos_accessor["max"].is_array(), "max is required by spec");

        let normal_accessor = &accessors[1];
        assert_eq!(normal_accessor["type"], "VEC3");
        assert_eq!(normal_accessor["componentType"], 5126);
        assert_eq!(normal_accessor["count"], 24, "one normal per vertex");

        let idx_accessor = &accessors[2];
        assert_eq!(idx_accessor["type"], "SCALAR");
        assert_eq!(idx_accessor["componentType"], 5125);
        assert_eq!(idx_accessor["count"], 36, "12 triangles * 3 indices");

        let buffer_views = json["bufferViews"].as_array().unwrap();
        assert_eq!(buffer_views.len(), 3);
        let pos_bv = &buffer_views[0];
        assert_eq!(pos_bv["byteLength"], 24 * 3 * 4, "24 vertices * vec3 * f32");
        let normal_bv = &buffer_views[1];
        assert_eq!(
            normal_bv["byteLength"],
            24 * 3 * 4,
            "24 normals * vec3 * f32"
        );
        let idx_bv = &buffer_views[2];
        assert_eq!(idx_bv["byteLength"], 36 * 4, "36 indices * u32");

        let declared_buffer_len = json["buffers"][0]["byteLength"].as_u64().unwrap() as usize;
        assert_eq!(
            declared_buffer_len,
            bin.len(),
            "BIN chunk matches the declared buffer length"
        );
    }

    #[test]
    fn export_glb_refuses_nothing_to_export_on_an_empty_document() {
        let doc = Document::new();
        let err = export_glb(&doc, 0, true, false).unwrap_err();
        assert_eq!(err.name(), "nothing_to_export");
    }

    #[test]
    fn export_glb_is_byte_identical_across_two_exports() {
        let doc = box_document();
        let a = export_glb(&doc, 0, true, false).unwrap();
        let b = export_glb(&doc, 0, true, false).unwrap();
        assert_eq!(a, b, "GLB export must be deterministic");
    }

    #[test]
    fn export_glb_chunks_are_four_byte_aligned() {
        let doc = box_document();
        let bytes = export_glb(&doc, 0, true, false).unwrap();
        let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
        assert_eq!(json_len % 4, 0, "JSON chunk length must be 4-byte aligned");
        let bin_header = 20 + json_len as usize;
        let bin_len = u32::from_le_bytes(bytes[bin_header..bin_header + 4].try_into().unwrap());
        assert_eq!(bin_len % 4, 0, "BIN chunk length must be 4-byte aligned");
    }

    /// The defect this whole effort fixes, GLB side: a painted document
    /// gets one PBR material per distinct color it uses (module doc,
    /// "Materials") — here Red (face 0) and Blue (face 1), with the
    /// unpainted faces 2–5 sharing one unnamed
    /// material — one mesh split into 3 primitives,
    /// 12 triangles total across them.
    #[test]
    fn export_glb_encodes_face_colors_as_distinct_materials() {
        let (doc, _red, _blue) = painted_box_document();
        let bytes = export_glb(&doc, 0, true, false).expect("a painted box exports to glb");
        let (json, _bin) = glb_chunks(&bytes);

        let materials = json["materials"].as_array().unwrap();
        assert_eq!(materials.len(), 3, "Red + Blue + unpainted: {json}");

        let names: Vec<&str> = materials
            .iter()
            .filter_map(|m| m["name"].as_str())
            .collect();
        assert!(names.contains(&"Red"));
        assert!(names.contains(&"Blue"));

        let red = materials.iter().find(|m| m["name"] == "Red").unwrap();
        let factor = red["pbrMetallicRoughness"]["baseColorFactor"]
            .as_array()
            .unwrap();
        // Pure sRGB red (255,0,0) decodes to linear (1.0, 0.0, 0.0, 1.0) —
        // the one point on the sRGB curve exact in both spaces, so this
        // pins the gamma-decode direction without a tolerance comparison.
        assert_eq!(factor[0].as_f64().unwrap(), 1.0);
        assert_eq!(factor[1].as_f64().unwrap(), 0.0);
        assert_eq!(factor[2].as_f64().unwrap(), 0.0);
        assert_eq!(factor[3].as_f64().unwrap(), 1.0);

        let meshes = json["meshes"].as_array().unwrap();
        assert_eq!(meshes.len(), 1);
        let primitives = meshes[0]["primitives"].as_array().unwrap();
        assert_eq!(
            primitives.len(),
            3,
            "one primitive per distinct material: {json}"
        );
        let accessors = json["accessors"].as_array().unwrap();
        let total_indices: u64 = primitives
            .iter()
            .map(|p| {
                accessors[p["indices"].as_u64().unwrap() as usize]["count"]
                    .as_u64()
                    .unwrap()
            })
            .sum();
        assert_eq!(
            total_indices, 36,
            "12 triangles * 3 indices, split across primitives"
        );
    }

    /// A textured material embeds its authored image bytes in the BIN chunk
    /// (glTF 2.0 §3.9), referenced by an `images`/`textures` entry and the
    /// material's `baseColorTexture` — the round-trip capability the retired
    /// TypeScript writer had via three's `GLTFExporter` and the old
    /// hand-rolled Rust writer did not.
    #[test]
    fn export_glb_embeds_a_textured_materials_image_bytes() {
        let doc = textured_box_document();
        let bytes = export_glb(&doc, 0, true, false).expect("a textured box exports to glb");
        let (json, bin) = glb_chunks(&bytes);

        let materials = json["materials"].as_array().unwrap();
        let brick = materials
            .iter()
            .find(|m| m["name"] == "Brick")
            .expect("Brick material present");
        let tex_index = brick["pbrMetallicRoughness"]["baseColorTexture"]["index"]
            .as_u64()
            .expect("baseColorTexture set") as usize;
        let textures = json["textures"].as_array().unwrap();
        let image_index = textures[tex_index]["source"].as_u64().unwrap() as usize;
        let images = json["images"].as_array().unwrap();
        let image = &images[image_index];
        assert_eq!(image["mimeType"], "image/png");

        let bv_index = image["bufferView"].as_u64().unwrap() as usize;
        let bv = &json["bufferViews"].as_array().unwrap()[bv_index];
        let offset = bv["byteOffset"].as_u64().unwrap() as usize;
        let len = bv["byteLength"].as_u64().unwrap() as usize;
        assert_eq!(
            &bin[offset..offset + len],
            b"not a real png, just an opaque authored blob",
            "authored image bytes round-trip verbatim into the BIN chunk"
        );

        // The textured primitive carries UVs; a same-mesh untextured
        // primitive (the box's other 5 faces, unpainted)
        // does not need them.
        let primitives = json["meshes"][0]["primitives"].as_array().unwrap();
        let any_has_uv = primitives
            .iter()
            .any(|p| p["attributes"].get("TEXCOORD_0").is_some());
        assert!(
            any_has_uv,
            "the textured primitive carries TEXCOORD_0: {json}"
        );
    }

    // ---------------------------------------------------------------- USDZ

    /// Reads `model.usda` out of a USDZ archive as a `String` — every USDZ
    /// test below's first move.
    fn usda_layer(bytes: Vec<u8>) -> String {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("a valid zip");
        let mut usda = String::new();
        std::io::Read::read_to_string(
            &mut zip.by_name("model.usda").expect("model.usda entry present"),
            &mut usda,
        )
        .unwrap();
        usda
    }

    /// Total triangle count a `usda` layer's `faceVertexIndices` arrays
    /// declare, summed across every `Mesh` — parses each array's bracketed
    /// integer list by hand rather than pulling in a USD parser, the same
    /// text-level approach [`glb_chunks`] takes with real JSON.
    fn usda_total_triangles(usda: &str) -> usize {
        let mut total_indices = 0usize;
        for chunk in usda.split("faceVertexIndices = [").skip(1) {
            let end = chunk.find(']').expect("closing bracket");
            let list = chunk[..end].trim();
            if list.is_empty() {
                continue;
            }
            total_indices += list.split(',').count();
        }
        assert_eq!(
            total_indices % 3,
            0,
            "faceVertexIndices is triangles: {usda}"
        );
        total_indices / 3
    }

    /// Total point count a `usda` layer's `points` arrays declare, summed
    /// across every `Mesh` — counts top-level `(x, y, z)` tuples by
    /// bracket-depth rather than a naive comma count (a tuple's own commas
    /// would otherwise be double-counted).
    fn usda_total_points(usda: &str) -> usize {
        let mut total = 0usize;
        for chunk in usda.split("point3f[] points = [").skip(1) {
            let end = chunk.find(']').expect("closing bracket");
            total += chunk[..end].matches('(').count();
        }
        total
    }

    /// A box exports as one USDZ archive holding exactly one 64-byte-aligned
    /// stored `model.usda` entry, declaring the required stage metadata,
    /// one `Mesh` with the box's usual 8 welded points/12 triangles, bound
    /// directly (single color, no `GeomSubset` needed for an all-default-gray
    /// box).
    #[test]
    fn export_usdz_produces_one_mesh_with_eight_points_and_twelve_triangles() {
        let doc = box_document();
        let bytes = export_usdz(&doc, 0, true, false).expect("a solid box exports to usdz");

        let mut zip = zip::ZipArchive::new(Cursor::new(bytes.clone())).expect("a valid zip");
        assert_eq!(zip.len(), 1, "a single usda layer entry");
        let entry = zip.by_index(0).unwrap();
        assert_eq!(entry.name().unwrap(), "model.usda");
        drop(entry);

        let usda = usda_layer(bytes);
        assert!(usda.starts_with("#usda 1.0"), "{usda}");
        assert!(usda.contains("upAxis = \"Y\""), "{usda}");
        assert!(usda.contains("metersPerUnit = 1"), "{usda}");
        assert_eq!(usda.matches("def Mesh \"").count(), 1, "{usda}");
        assert_eq!(
            usda.matches("def GeomSubset \"").count(),
            0,
            "one shared color needs no subset: {usda}"
        );
        assert!(
            usda.contains("subdivisionScheme = \"none\""),
            "a hard-surface mesh must not be smoothed: {usda}"
        );
        assert_eq!(usda_total_triangles(&usda), 12, "{usda}");
        assert_eq!(usda_total_points(&usda), 8, "{usda}");
    }

    #[test]
    fn export_usdz_refuses_nothing_to_export_on_an_empty_document() {
        let doc = Document::new();
        let err = export_usdz(&doc, 0, true, false).unwrap_err();
        assert_eq!(err.name(), "nothing_to_export");
    }

    #[test]
    fn export_usdz_is_byte_identical_across_two_exports() {
        let doc = box_document();
        let a = export_usdz(&doc, 0, true, false).unwrap();
        let b = export_usdz(&doc, 0, true, false).unwrap();
        assert_eq!(a, b, "USDZ export must be deterministic");
    }

    #[test]
    fn export_dispatches_usdz_format() {
        let doc = box_document();
        let direct = export_usdz(&doc, 0, true, false).unwrap();
        let dispatched = export(&doc, "usdz", 0, true, false).unwrap();
        assert_eq!(direct, dispatched);
    }

    /// A painted box (module doc's own fixture: face 0 red, face 1 blue,
    /// faces 2-5 default gray) has 3 distinct colors on one part, so it
    /// must split into 3 `GeomSubset`s, one per color, each bound to its
    /// own `UsdPreviewSurface` `Material`. Pure sRGB red/blue are exact in
    /// linear space too (the same fact [`export_glb_encodes_face_colors_
    /// as_distinct_materials`] pins for GLB's `baseColorFactor`), so the
    /// `diffuseColor` values are asserted exactly, no tolerance needed.
    #[test]
    fn export_usdz_splits_a_multi_colored_part_into_geom_subsets_bound_to_preview_surface_materials()
     {
        let (doc, _red, _blue) = painted_box_document();
        let bytes = export_usdz(&doc, 0, true, false).expect("a painted box exports to usdz");
        let usda = usda_layer(bytes);

        assert_eq!(usda.matches("def GeomSubset \"").count(), 3, "{usda}");
        assert_eq!(
            usda.matches("def Material \"").count(),
            3,
            "Red + Blue + default gray: {usda}"
        );
        assert_eq!(
            usda.matches("prepend apiSchemas = [\"MaterialBindingAPI\"]")
                .count(),
            3,
            "one per GeomSubset (the Mesh itself binds nothing directly): {usda}"
        );
        assert!(
            usda.contains("uniform token info:id = \"UsdPreviewSurface\""),
            "{usda}"
        );
        assert!(
            usda.contains("color3f inputs:diffuseColor = (1, 0, 0)"),
            "pure sRGB red decodes to exact linear (1, 0, 0): {usda}"
        );
        assert!(
            usda.contains("color3f inputs:diffuseColor = (0, 0, 1)"),
            "pure sRGB blue decodes to exact linear (0, 0, 1): {usda}"
        );
        assert_eq!(usda_total_triangles(&usda), 12, "{usda}");
    }

    /// A textured face has no `UsdPreviewSurface` texture connection here
    /// (the design doc scopes USDZ to tint colors, matching 3MF's own
    /// simplification — module doc, "Materials"): it exports as its
    /// material's resolved tint color only, and no image bytes of any kind
    /// end up in the archive.
    #[test]
    fn export_usdz_renders_a_textured_face_as_its_tint_color_with_no_embedded_image() {
        let doc = textured_box_document();
        let bytes = export_usdz(&doc, 0, true, false).expect("a textured box exports to usdz");
        let usda = usda_layer(bytes);
        assert!(
            usda.contains("color3f inputs:diffuseColor"),
            "the tint still becomes a diffuseColor: {usda}"
        );
        assert!(
            !usda.to_lowercase().contains("texture") && !usda.to_lowercase().contains("image"),
            "no texture data of any kind: {usda}"
        );
    }

    /// Sanitizing never loses the original name: an object named with
    /// spaces, XML/USD-hostile punctuation, and a leading digit gets a
    /// valid, unique `Xform` identifier while its exact original name
    /// survives verbatim as `displayName` metadata.
    #[test]
    fn export_usdz_sanitizes_the_identifier_but_keeps_the_original_display_name() {
        let mut doc = Document::new();
        let mesh = unit_box_mesh("3 Legs & \"Stuff\"");
        let scene = ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots: vec![ImportNode::Mesh(mesh)],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        };
        doc.ingest(scene, Vec::new())
            .expect("ingest an awkwardly named box");

        let bytes = export_usdz(&doc, 0, true, false).expect("exports despite the name");
        let usda = usda_layer(bytes);

        let expected_id = sanitize_usd_identifier("3 Legs & \"Stuff\"");
        assert!(
            expected_id
                .chars()
                .next()
                .is_some_and(|c| !c.is_ascii_digit()),
            "a leading digit must be prefixed away: {expected_id}"
        );
        assert!(
            usda.contains(&format!("def Xform \"{expected_id}\" (")),
            "sanitized identifier {expected_id} present: {usda}"
        );
        assert!(
            usda.contains("displayName = \"3 Legs & \\\"Stuff\\\"\""),
            "original name escaped verbatim into displayName: {usda}"
        );
    }

    /// Two distinctly named objects that sanitize to the same identifier
    /// (punctuation-only difference) must not collide — [`UniqueNamer`]
    /// suffixes the second.
    #[test]
    fn export_usdz_uniquifies_colliding_sanitized_identifiers() {
        let mut doc = Document::new();
        let scene = ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots: vec![
                ImportNode::Mesh(unit_box_mesh("Leg#1")),
                ImportNode::Mesh(unit_box_mesh("Leg 1")),
            ],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        };
        doc.ingest(scene, Vec::new())
            .expect("ingest two colliding-sanitized boxes");

        let bytes = export_usdz(&doc, 0, true, false).expect("both boxes export");
        let usda = usda_layer(bytes);
        assert_eq!(usda.matches("def Xform \"Leg_1\" (").count(), 1, "{usda}");
        assert_eq!(usda.matches("def Xform \"Leg_1_2\" (").count(), 1, "{usda}");
    }

    /// Property (a): every zip entry USDZ writes is stored (method 0, never
    /// compressed — AR Quick Look and every other USDZ reader require an
    /// uncompressed container) and its file DATA begins at a
    /// 64-byte-aligned offset within the archive.
    #[test]
    fn export_usdz_every_entry_is_stored_and_sixty_four_byte_aligned() {
        let (doc, _red, _blue) = painted_box_document();
        let bytes = export_usdz(&doc, 0, true, false).expect("a painted box exports to usdz");

        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("a valid zip");
        assert!(!zip.is_empty(), "at least one entry");
        for i in 0..zip.len() {
            let file = zip.by_index(i).expect("entry readable");
            assert_eq!(
                file.compression(),
                zip::CompressionMethod::Stored,
                "entry {} must be stored, not compressed",
                file.name().unwrap()
            );
            let offset = file
                .data_start()
                .expect("data_start known once the entry has been read");
            assert_eq!(
                offset % 64,
                0,
                "entry {}'s data must start 64-byte aligned, got offset {offset}",
                file.name().unwrap()
            );
        }
    }

    /// Property (b): the archive's central directory parses and matches
    /// every entry's local file header — re-parses the local header by hand
    /// at the offset the central directory declares (rather than trusting
    /// the zip crate's own cross-checking), confirming the signature, the
    /// stored-method byte, and the filename agree, and that the data offset
    /// this test derives independently matches both the library's own
    /// [`data_start`](zip::read::ZipFile::data_start) and the 64-byte
    /// alignment requirement.
    #[test]
    fn export_usdz_central_directory_matches_local_headers() {
        let (doc, _red, _blue) = painted_box_document();
        let bytes = export_usdz(&doc, 0, true, false).expect("a painted box exports to usdz");

        let mut zip = zip::ZipArchive::new(Cursor::new(bytes.clone())).expect("a valid zip");
        assert!(!zip.is_empty());
        for i in 0..zip.len() {
            let file = zip.by_index(i).expect("entry readable");
            let name = file.name().unwrap().to_string();
            let header_start = file.header_start() as usize;
            let data_start = file.data_start().expect("data_start known") as usize;
            drop(file);

            assert_eq!(
                &bytes[header_start..header_start + 4],
                &0x0403_4b50u32.to_le_bytes(),
                "local file header signature at the central directory's declared offset"
            );
            let method = u16::from_le_bytes(
                bytes[header_start + 8..header_start + 10]
                    .try_into()
                    .unwrap(),
            );
            assert_eq!(method, 0, "local header compression method must be Stored");
            let name_len = u16::from_le_bytes(
                bytes[header_start + 26..header_start + 28]
                    .try_into()
                    .unwrap(),
            ) as usize;
            let extra_len = u16::from_le_bytes(
                bytes[header_start + 28..header_start + 30]
                    .try_into()
                    .unwrap(),
            ) as usize;
            let name_start = header_start + 30;
            let local_name =
                std::str::from_utf8(&bytes[name_start..name_start + name_len]).unwrap();
            assert_eq!(
                local_name, name,
                "local header filename matches the central directory"
            );
            let computed_data_start = name_start + name_len + extra_len;
            assert_eq!(
                computed_data_start, data_start,
                "the offset this test computes by hand matches the library's own"
            );
            assert_eq!(computed_data_start % 64, 0, "data starts 64-byte aligned");
        }
    }

    /// Property (c): the `usda` layer contains exactly one `Mesh` per
    /// expected part, with a total triangle count matching the GLB export
    /// of the identical document exactly (both writers apply the same
    /// degenerate-triangle test to the same raw triangles, so the kept
    /// count cannot differ) — a painted, multi-object, instanced model, the
    /// same acceptance scenario 3MF/GLB check themselves against (module
    /// doc). Point counts are NOT asserted equal to GLB's: USDZ welds once
    /// per whole part while GLB welds once per material-bucket primitive
    /// (`build_glb_meshes`'s own doc comment), so the two can legitimately
    /// differ; a sane bound (nonzero, never more than 3 per triangle) is
    /// asserted instead.
    #[test]
    fn export_usdz_usda_layer_has_one_mesh_per_part_with_triangle_counts_matching_glb() {
        let mut doc = box_document(); // "Box": one object, all faces default.
        let mut painted_mesh = unit_box_mesh("Painted");
        painted_mesh.face_materials[0] = 0;
        let scene = ImportScene {
            materials: vec![Material::solid("Red", Rgba8::rgb(0xff, 0x00, 0x00))],
            defs: Vec::new(),
            roots: vec![ImportNode::Mesh(painted_mesh)],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        };
        doc.ingest(scene, Vec::new())
            .expect("ingest a second, painted box");

        let scene = ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots: vec![ImportNode::Mesh(unit_box_mesh("LegSrc"))],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        };
        doc.ingest(scene, Vec::new())
            .expect("ingest the component source box");
        let leg_src_id = *doc
            .visible_object_ids()
            .iter()
            .find(|&&id| doc.object_name(id) == Some("LegSrc"))
            .expect("the component source object is present");
        let (component, _first_instance, _change) = doc
            .make_component(&[kernel::NodeId::Object(leg_src_id)])
            .expect("make a component from the plain box");
        doc.place_instance(
            component,
            kernel::Transform::translation(kernel::Vec3::new(4.0, 0.0, 0.0)),
        )
        .expect("place a second instance");

        let usda_bytes =
            export_usdz(&doc, 0, true, false).expect("the whole scene exports to usdz");
        let usda = usda_layer(usda_bytes);
        let glb = export_glb(&doc, 0, true, false).expect("the whole scene exports to glb too");
        let (json, _bin) = glb_chunks(&glb);

        let glb_meshes = json["meshes"].as_array().unwrap();
        assert_eq!(
            usda.matches("def Mesh \"").count(),
            glb_meshes.len(),
            "one Mesh per part, same traversal as GLB: {usda}"
        );

        let glb_total_triangles: u64 = glb_meshes
            .iter()
            .flat_map(|m| m["primitives"].as_array().unwrap())
            .map(|p| {
                json["accessors"][p["indices"].as_u64().unwrap() as usize]["count"]
                    .as_u64()
                    .unwrap()
                    / 3
            })
            .sum();
        let usda_triangles = usda_total_triangles(&usda) as u64;
        assert_eq!(
            usda_triangles, glb_total_triangles,
            "usda triangle count must match GLB's exactly: {usda}"
        );

        let usda_points = usda_total_points(&usda);
        assert!(
            usda_points > 0 && usda_points <= usda_triangles as usize * 3,
            "point count must be sane relative to the triangle count: {usda_points} points, \
             {usda_triangles} triangles"
        );
    }

    /// Property (d): `solids_only` toggles non-solid inclusion for USDZ the
    /// same way it does for STL/3MF/GLB (module doc, "Non-solid
    /// inclusion") — extends [`solids_only_toggles_non_solid_inclusion`]'s
    /// own open-quad fixture rather than duplicating it.
    #[test]
    fn export_usdz_solids_only_toggles_non_solid_inclusion() {
        let doc = open_quad_document();
        assert!(
            export_usdz(&doc, 0, true, false).is_err(),
            "solids-only drops the open quad"
        );

        let bytes = export_usdz(&doc, 0, false, false).expect("permissive mode includes it");
        let usda = usda_layer(bytes);
        assert_eq!(usda.matches("def Mesh \"").count(), 1, "{usda}");
        assert_eq!(
            usda_total_triangles(&usda),
            2,
            "one quad triangulates to 2 triangles: {usda}"
        );
    }
}

/// USDZ material decisions (D27 of docs/design/reflective-materials.md in
/// the Hew repository). These call `write_usdz` with the palette, the way
/// `write_glb` receives it, so they fail to compile until that signature
/// lands.
#[cfg(test)]
mod reflective_usdz_tests {
    use super::*;
    use kernel::{ImportNode, ImportScene, Material, MeshRecipe, Pbr, serialize::NO_MATERIAL};
    use std::io::Read;

    /// A unit-cube mesh recipe (CCW from outside), the same shape the in-file
    /// tests above use.
    fn unit_box_mesh(name: &str) -> MeshRecipe {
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
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ];
        let face_count = faces.len();
        MeshRecipe {
            name: name.to_string(),
            positions,
            faces,
            face_materials: vec![NO_MATERIAL; face_count],
            face_uv_frames: vec![None; face_count],
            face_holes: vec![Vec::new(); face_count],
            base_material: NO_MATERIAL,
            tags: Vec::new(),
            extra: Default::default(),
        }
    }

    /// A box with the given palette and `(face, palette index)` paintings.
    fn box_document(materials: Vec<Material>, painted: &[(usize, u32)]) -> Document {
        let mut doc = Document::new();
        let mut mesh = unit_box_mesh("Box");
        for &(face, material) in painted {
            mesh.face_materials[face] = material;
        }
        let scene = ImportScene {
            materials,
            defs: Vec::new(),
            roots: vec![ImportNode::Mesh(mesh)],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        };
        doc.ingest(scene, Vec::new()).expect("ingest a box");
        doc
    }

    /// Paints all six faces with one palette index, so the box is a single
    /// material and no default-gray material joins the layer.
    fn all_faces(index: u32) -> Vec<(usize, u32)> {
        (0..6).map(|f| (f, index)).collect()
    }

    /// A palette material with physically based factors set and no maps.
    fn with_factors(mut material: Material, metallic: f32, roughness: f32) -> Material {
        material.pbr = Some(Pbr {
            metallic,
            roughness,
            ..Pbr::PLAIN
        });
        material
    }

    /// The document's USDZ export through the new `write_usdz(solids,
    /// palette)` signature.
    fn write_usdz_for(doc: &Document) -> Vec<u8> {
        let normalized = doc.session_closed();
        let doc: &Document = &normalized;
        let solids = collect_export_solids(doc, &world_roots(doc), 0, true, true, false)
            .expect("the box has solids");
        write_usdz(&solids, doc.materials()).expect("the box writes usdz")
    }

    fn usda_text(bytes: Vec<u8>) -> String {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("a valid zip");
        let mut usda = String::new();
        zip.by_name("model.usda")
            .expect("model.usda entry present")
            .read_to_string(&mut usda)
            .unwrap();
        usda
    }

    /// The `def Material "<name>"` block: from its header to the closing brace
    /// at the same indent.
    fn material_block<'a>(usda: &'a str, name: &str) -> &'a str {
        let header = format!("        def Material \"{name}\"");
        let start = usda
            .find(&header)
            .unwrap_or_else(|| panic!("no Material {name}: {usda}"));
        let rest = &usda[start..];
        let end = rest.find("\n        }\n").expect("the block closes") + "\n        }\n".len();
        &rest[..end]
    }

    /// Every `Material` prim name the layer defines, in order.
    fn material_names(usda: &str) -> Vec<String> {
        usda.lines()
            .filter_map(|l| l.strip_prefix("        def Material \""))
            .map(|rest| rest.split('"').next().unwrap_or_default().to_string())
            .collect()
    }

    /// A plain material keeps the prim name `Color_<hex>` and the values
    /// metallic 0 and roughness 0.8, with no opacity input when opaque.
    #[test]
    fn export_usdz_plain_material_keeps_prim_name_and_values() {
        let doc = box_document(
            vec![Material::solid("Red", Rgba8::rgb(0xff, 0x00, 0x00))],
            &all_faces(0),
        );
        let usda = usda_text(write_usdz_for(&doc));

        let block = material_block(&usda, "Color_FF0000");
        assert!(
            block.contains("float inputs:metallic = 0\n"),
            "plain metallic is 0: {block}"
        );
        assert!(
            block.contains("float inputs:roughness = 0.8\n"),
            "plain roughness is 0.8: {block}"
        );
        assert!(
            !block.contains("inputs:opacity"),
            "an opaque plain material writes no opacity: {block}"
        );
    }

    /// A reflective material gets a prim name other than `Color_<hex>`, and
    /// its block writes its real metallic and roughness.
    #[test]
    fn export_usdz_reflective_material_gets_a_distinct_prim_with_real_inputs() {
        let doc = box_document(
            vec![with_factors(
                Material::solid("Mirror", Rgba8::rgb(0xff, 0x00, 0x00)),
                1.0,
                0.0,
            )],
            &all_faces(0),
        );
        let bytes = write_usdz_for(&doc);
        let usda = usda_text(bytes.clone());

        let names = material_names(&usda);
        assert_eq!(names.len(), 1, "one reflective material, one prim: {usda}");
        assert_ne!(
            names[0], "Color_FF0000",
            "a reflective prim is not named like the plain prim of its color"
        );

        let block = material_block(&usda, &names[0]);
        assert!(
            block.contains("float inputs:metallic = 1\n"),
            "reflective metallic is written: {block}"
        );
        assert!(
            block.contains("float inputs:roughness = 0\n"),
            "reflective roughness is written: {block}"
        );

        let binding = format!("rel material:binding = </Root/Materials/{}>", names[0]);
        assert!(
            usda.contains(&binding),
            "the part binds the prim it defines: {usda}"
        );

        assert_eq!(
            write_usdz_for(&doc),
            bytes,
            "the reflective prim name is stable across exports"
        );
    }

    /// Same color, different factors: three palette materials, three prims. A
    /// plain one and two reflective ones with different roughness.
    #[test]
    fn export_usdz_same_color_different_factors_get_separate_prims() {
        let doc = box_document(
            vec![
                with_factors(
                    Material::solid("Mirror", Rgba8::rgb(0xff, 0x00, 0x00)),
                    1.0,
                    0.0,
                ),
                with_factors(
                    Material::solid("Polished", Rgba8::rgb(0xff, 0x00, 0x00)),
                    1.0,
                    0.25,
                ),
                Material::solid("Plain", Rgba8::rgb(0xff, 0x00, 0x00)),
            ],
            &[(0, 0), (1, 0), (2, 1), (3, 1), (4, 2), (5, 2)],
        );
        let usda = usda_text(write_usdz_for(&doc));

        let names = material_names(&usda);
        assert_eq!(names.len(), 3, "three factor sets, three prims: {usda}");
        let mut unique = names.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), 3, "the three prim names differ: {names:?}");

        let blocks: Vec<&str> = names.iter().map(|n| material_block(&usda, n)).collect();
        assert_eq!(
            blocks
                .iter()
                .filter(|b| b.contains("float inputs:roughness = 0.25\n"))
                .count(),
            1,
            "the polished prim writes roughness 0.25: {usda}"
        );
        assert_eq!(
            blocks
                .iter()
                .filter(|b| b.contains("float inputs:roughness = 0\n"))
                .count(),
            1,
            "the mirror prim writes roughness 0: {usda}"
        );
        assert_eq!(
            blocks
                .iter()
                .filter(|b| b.contains("float inputs:roughness = 0.8\n"))
                .count(),
            1,
            "the plain prim keeps roughness 0.8: {usda}"
        );
    }

    /// Same color, different opacity: two prims. The translucent one carries
    /// an opacity input, the opaque one does not.
    #[test]
    fn export_usdz_same_color_different_opacity_get_separate_prims() {
        let doc = box_document(
            vec![
                Material::solid("Red", Rgba8::rgb(0xff, 0x00, 0x00)),
                Material::solid("RedGlass", Rgba8::rgba(0xff, 0x00, 0x00, 128)),
            ],
            &[(0, 0), (1, 0), (2, 0), (3, 1), (4, 1), (5, 1)],
        );
        let usda = usda_text(write_usdz_for(&doc));

        let names = material_names(&usda);
        assert_eq!(names.len(), 2, "two opacities, two prims: {usda}");
        assert!(
            names.iter().any(|n| n == "Color_FF0000"),
            "the opaque prim keeps its plain name: {names:?}"
        );
        let translucent = names
            .iter()
            .find(|n| *n != "Color_FF0000")
            .expect("a second prim");
        assert!(
            material_block(&usda, translucent).contains("inputs:opacity"),
            "the translucent prim writes its opacity: {usda}"
        );
    }

    /// Glass (alpha 64, metallic 0, roughness 0): its prim is not the plain
    /// translucent name, and it writes opacity with zero factors.
    #[test]
    fn export_usdz_glass_material_writes_opacity_and_zero_factors() {
        let doc = box_document(
            vec![with_factors(
                Material::solid("Glass", Rgba8::rgba(0xff, 0xff, 0xff, 64)),
                0.0,
                0.0,
            )],
            &all_faces(0),
        );
        let usda = usda_text(write_usdz_for(&doc));

        let names = material_names(&usda);
        assert_eq!(names.len(), 1, "{usda}");
        assert_ne!(
            names[0], "Color_FFFFFF40",
            "a reflective translucent prim is not the plain translucent name"
        );
        let block = material_block(&usda, &names[0]);
        assert!(block.contains("float inputs:metallic = 0\n"), "{block}");
        assert!(block.contains("float inputs:roughness = 0\n"), "{block}");
        assert!(block.contains("inputs:opacity"), "{block}");
    }
}
