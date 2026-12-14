//! glTF document → kernel [`ImportScene`].
//!
//! glTF's natural sharing unit is the **mesh** (one mesh referenced by several
//! nodes = instancing). So:
//! - a mesh referenced by ≥2 nodes becomes a [`DefRecipe`]; each referencing
//!   node becomes an [`ImportNode::Instance`] at that node's world pose;
//! - a mesh referenced once is baked into its node's world transform as an
//!   [`ImportNode::Mesh`] (a plain world Object);
//! - a node with children (with or without its own mesh) becomes an
//!   [`ImportNode::Group`] whose transform is baked into its descendants.
//!
//! glTF is right-handed, +Y up, meters; Hew is +Z up, meters. The Y-up→Z-up
//! rotation is applied as the outermost transform at every leaf (bake / pose),
//! mirroring `dae-import`'s `world_tf` handling.

use std::collections::{HashMap, HashSet};

use gltf::mesh::Mode;
use gltf::{Gltf, Mesh, Node};
use kernel::{
    DefRecipe, ImportNode, ImportScene, MeshRecipe, NO_MATERIAL, Point3, Transform, UvFrame,
};
use mesh_heal::heal_mesh_with_tol;
use mesh_heal::uv::fit_uv_frame;

use crate::GltfError;
use crate::material;

/// Raw geometry for one glTF mesh, with all primitives merged into a single
/// position/face list so the heal pass can weld + reassemble across them.
#[derive(Default)]
struct RawMesh {
    positions: Vec<Point3>,
    faces: Vec<Vec<usize>>,
    face_materials: Vec<u32>,
    face_corner_uvs: Vec<Vec<[f64; 2]>>,
    /// Triangles skipped because their index-buffer values exceeded the
    /// primitive's vertex count (corrupt input); reported loudly per mesh.
    skipped_bad_index_tris: usize,
}

/// Shared context for the node walk.
struct Ctx<'a> {
    buffers: &'a [Option<Vec<u8>>],
    /// glTF material index → dense (deduped) kernel material index.
    mat_remap: &'a [u32],
    mesh_to_def: &'a HashMap<usize, usize>,
    /// glTF mesh index → how many node references the scene holds to it.
    refcount: &'a HashMap<usize, usize>,
    world_tf: Transform,
}

/// Build the full `ImportScene`, plus any missing image URIs from materials
/// and user-visible conversion warnings (non-manifold splits).
pub fn build_scene(
    gltf: &Gltf,
    buffers: &[Option<Vec<u8>>],
) -> Result<(ImportScene, Vec<String>, Vec<String>), GltfError> {
    let mat_table = material::build(gltf, buffers);
    let world_tf = mesh_heal::y_up_to_z_up();
    let mut warnings = SplitWarnings::default();

    // Pass 1: count node references to each mesh (instancing signal).
    let mut refcount: HashMap<usize, usize> = HashMap::new();
    for node in scene_roots(gltf) {
        count_meshes(&node, &mut refcount, &mut HashSet::new());
    }

    // Pass 2: shared meshes (refcount ≥ 2) become component definitions.
    let mut defs: Vec<DefRecipe> = Vec::new();
    let mut mesh_to_def: HashMap<usize, usize> = HashMap::new();
    for mesh in gltf.document.meshes() {
        if refcount.get(&mesh.index()).copied().unwrap_or(0) < 2 {
            continue;
        }
        let raw = extract_raw_mesh(&mesh, buffers, &mat_table.remap);
        warnings.note_skipped_indices(mesh.index(), &mesh_name(&mesh), raw.skipped_bad_index_tris);
        // Definition geometry stays mesh-local (IDENTITY bake); the per-instance
        // pose carries the node world transform + Y-up→Z-up. A non-manifold
        // mesh splits into several open-shell recipes under this ONE
        // definition, so every placement keeps all its pieces.
        let recipes = build_recipes(
            &raw,
            &Transform::IDENTITY,
            mesh_name(&mesh),
            mesh.index(),
            &mut warnings,
        );
        if !recipes.is_empty() {
            mesh_to_def.insert(mesh.index(), defs.len());
            defs.push(DefRecipe::from_meshes(Some(mesh_name(&mesh)), recipes));
        }
    }

    // Pass 3: walk the node forest into world-space roots.
    let ctx = Ctx {
        buffers,
        mat_remap: &mat_table.remap,
        mesh_to_def: &mesh_to_def,
        refcount: &refcount,
        world_tf,
    };
    let mut roots: Vec<ImportNode> = Vec::new();
    for node in scene_roots(gltf) {
        if let Some(n) = ctx.convert_node(
            &node,
            &Transform::IDENTITY,
            &mut warnings,
            &mut HashSet::new(),
        ) {
            roots.push(n);
        }
    }

    let SplitWarnings {
        messages,
        index_messages,
        degenerate_messages,
        vanished_messages,
        ..
    } = warnings;
    let mut warnings = messages;
    cap_split_warnings(&mut warnings);
    // Bad-index and degenerate-drop reports ride after the (capped) split
    // notices: one line per affected mesh, never absorbed into the
    // non-manifold aggregate.
    warnings.extend(index_messages);
    warnings.extend(degenerate_messages);
    warnings.extend(vanished_messages);
    Ok((
        ImportScene {
            materials: mat_table.materials,
            defs,
            roots,
            guides: Vec::new(),
            // glTF has no layer list; no document-level tags to declare.
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        },
        mat_table.missing,
        warnings,
    ))
}

impl Ctx<'_> {
    /// Convert a node and everything under it.
    ///
    /// The walk keeps its own stack of open nodes rather than recursing, so
    /// a hierarchy nested a hundred thousand levels deep converts in memory
    /// alone.
    fn convert_node(
        &self,
        node: &Node,
        acc: &Transform,
        warnings: &mut SplitWarnings,
        // Node indices currently on the path from the root. The glTF spec
        // requires an acyclic node hierarchy, but the `gltf` crate's
        // validation never checks for cycles — a hostile/broken file can
        // declare nodes[0].children=[1], nodes[1].children=[0] and pass
        // validation, so without this guard the walk never ends. A node
        // already an ancestor of itself is dropped; legitimate reuse across
        // sibling branches is unaffected.
        visiting: &mut HashSet<usize>,
    ) -> Option<ImportNode> {
        /// A node whose children are still being converted.
        struct Open<'g> {
            index: usize,
            name: String,
            self_node: Option<ImportNode>,
            world: Transform,
            rest: gltf::scene::iter::Children<'g>,
            done: Vec<ImportNode>,
        }
        let mut stack: Vec<Open> = Vec::new();
        // The node to open next, with the accumulated transform above it.
        let mut next: Option<(Node, Transform)> = Some((node.clone(), *acc));
        loop {
            // Finished children of the top node go to its parent; a node
            // with nothing left to open closes.
            let mut finished: Option<Option<ImportNode>> = None;
            if let Some((n, above)) = next.take() {
                if visiting.insert(n.index()) {
                    let world = node_transform(&n).then(&above);
                    let self_node = self.own_node(&n, &world, warnings);
                    stack.push(Open {
                        index: n.index(),
                        name: group_name(&n),
                        self_node,
                        world,
                        rest: n.children(),
                        done: Vec::new(),
                    });
                } else {
                    finished = Some(None);
                }
            } else {
                let open = stack.last_mut().expect("a node is open");
                match open.rest.next() {
                    Some(child) => {
                        next = Some((child, open.world));
                        continue;
                    }
                    None => {
                        let open = stack.pop().expect("a node is open");
                        // Leave the path so a sibling branch may legitimately
                        // reuse this node.
                        visiting.remove(&open.index);
                        finished = Some(match (open.self_node, open.done.is_empty()) {
                            (Some(sn), true) => Some(sn),
                            (Some(sn), false) => {
                                let mut group_children = Vec::with_capacity(open.done.len() + 1);
                                group_children.push(sn);
                                group_children.extend(open.done);
                                Some(ImportNode::Group {
                                    name: open.name,
                                    children: group_children,
                                    tags: Vec::new(),
                                    hidden: false,
                                    key: None,
                                    locked: false,
                                })
                            }
                            (None, false) => Some(ImportNode::Group {
                                name: open.name,
                                children: open.done,
                                tags: Vec::new(),
                                hidden: false,
                                key: None,
                                locked: false,
                            }),
                            (None, true) => None,
                        });
                    }
                }
            }
            if let Some(result) = finished {
                match stack.last_mut() {
                    Some(parent) => parent.done.extend(result),
                    None => return result,
                }
            }
        }
    }

    /// This node's own geometry (instance of a shared def, or a baked object).
    fn own_node(
        &self,
        node: &Node,
        node_world: &Transform,
        warnings: &mut SplitWarnings,
    ) -> Option<ImportNode> {
        node.mesh().and_then(|mesh| {
            if let Some(&def) = self.mesh_to_def.get(&mesh.index()) {
                Some(ImportNode::Instance {
                    def,
                    pose: node_world.then(&self.world_tf),
                    name: node_name(node),
                    tags: Vec::new(),
                    hidden: false,
                    key: None,
                    material: None,
                })
            } else {
                let raw = extract_raw_mesh(&mesh, self.buffers, self.mat_remap);
                warnings.note_skipped_indices(
                    mesh.index(),
                    &mesh_name(&mesh),
                    raw.skipped_bad_index_tris,
                );
                let name = node_name(node).unwrap_or_else(|| mesh_name(&mesh));
                let mut recipes = build_recipes(
                    &raw,
                    &node_world.then(&self.world_tf),
                    name,
                    mesh.index(),
                    warnings,
                );
                if recipes.is_empty() && !raw.faces.is_empty() {
                    // Said here and not in the definition pass: a shared
                    // mesh that built nothing there heals again under each
                    // node's own bake.
                    // One node's mesh is named as its object would have
                    // been; a shared mesh is no one node's.
                    let shared = self.refcount.get(&mesh.index()).is_some_and(|&n| n > 1);
                    let lost = node_name(node)
                        .filter(|_| !shared)
                        .unwrap_or_else(|| mesh_name(&mesh));
                    warnings.note_vanished(mesh.index(), &lost);
                }
                match recipes.len() {
                    0 => None,
                    1 => Some(ImportNode::Mesh(recipes.pop().expect("len checked"))),
                    // A split mesh stays one scene entity: group the
                    // open-shell pieces under the node's name.
                    _ => Some(ImportNode::Group {
                        name: group_name(node),
                        children: recipes.into_iter().map(ImportNode::Mesh).collect(),
                        tags: Vec::new(),
                        hidden: false,
                        key: None,
                        locked: false,
                    }),
                }
            }
        })
    }
}

/// Cap on individual non-manifold split warnings: a badly damaged model can
/// hold hundreds of such meshes, and a wall of near-identical strings helps
/// nobody. Past the cap the remainder aggregates into one line (mirrors
/// skp-import's desync aggregation).
const SPLIT_DETAIL_CAP: usize = 8;

/// Non-manifold split warnings, deduplicated by glTF mesh index. The same
/// mesh CAN heal (and split) more than once: a shared mesh whose definition
/// build yields no recipes under the IDENTITY bake is not entered in
/// `mesh_to_def`, so each referencing node re-heals it under its own bake —
/// and because the weld tolerance and degeneracy culling are scale-dependent,
/// a per-node bake can produce faces (and a split) where the IDENTITY bake
/// produced none. Keying on the mesh index rather than the message text
/// matters because glTF mesh names need not be unique: a DISTINCT mesh whose
/// name and piece count happen to collide still gets its own mandated loud
/// report (rule 4).
#[derive(Default)]
struct SplitWarnings {
    /// glTF mesh indices that have already produced a split warning.
    warned_meshes: HashSet<usize>,
    messages: Vec<String>,
    /// glTF mesh indices that have already produced a bad-index warning
    /// (a non-def mesh is re-extracted once per referencing node).
    warned_bad_indices: HashSet<usize>,
    /// Bad-index warnings, kept apart from `messages` so the non-manifold
    /// aggregation cap never truncates or mislabels them.
    index_messages: Vec<String>,
    /// glTF mesh indices that have already produced a degenerate-drop warning
    /// (same re-extraction dedup as `warned_bad_indices`).
    warned_degenerate: HashSet<usize>,
    /// Kernel-degenerate sliver-drop warnings (heal removed faces the kernel
    /// could not build a plane through), kept apart from `messages` for the
    /// same cap reason as `index_messages`.
    degenerate_messages: Vec<String>,
    /// glTF mesh indices that have already been reported as left out whole
    /// (same re-extraction dedup as `warned_bad_indices`).
    warned_vanished: HashSet<usize>,
    /// Reports of meshes the heal pass left nothing of, kept apart from
    /// `messages` for the same cap reason as `index_messages`.
    vanished_messages: Vec<String>,
}

impl SplitWarnings {
    /// Report triangles skipped for out-of-range index-buffer values (rule 4:
    /// dropped foreign garbage is reported loudly), once per glTF mesh.
    fn note_skipped_indices(&mut self, mesh_index: usize, name: &str, skipped: usize) {
        if skipped == 0 || !self.warned_bad_indices.insert(mesh_index) {
            return;
        }
        self.index_messages.push(format!(
            "'{}' index buffer references vertices past the end of its \
             vertex array; {} triangle{} skipped",
            if name.is_empty() {
                "unnamed mesh"
            } else {
                name
            },
            skipped,
            if skipped == 1 { "" } else { "s" },
        ));
    }

    /// Report a mesh whose faces the heal pass all removed (rule 4), once
    /// per glTF mesh. Silent when the mesh already has a degenerate-drop
    /// report.
    fn note_vanished(&mut self, mesh_index: usize, name: &str) {
        if self.warned_degenerate.contains(&mesh_index) || !self.warned_vanished.insert(mesh_index)
        {
            return;
        }
        self.vanished_messages.push(format!(
            "'{}' was left out because none of its faces could be built",
            if name.is_empty() {
                "unnamed mesh"
            } else {
                name
            },
        ));
    }

    /// Report kernel-degenerate sliver faces the heal pass removed (rule 4:
    /// a geometry-altering drop is reported loudly, never silent), once per
    /// glTF mesh.
    fn note_degenerate_drops(&mut self, mesh_index: usize, name: &str, dropped: usize) {
        if dropped == 0 || !self.warned_degenerate.insert(mesh_index) {
            return;
        }
        self.degenerate_messages.push(format!(
            "'{}': {} face{} too thin to build {} left out, so the mesh may have \
             small gaps",
            if name.is_empty() {
                "unnamed mesh"
            } else {
                name
            },
            dropped,
            if dropped == 1 { "" } else { "s" },
            if dropped == 1 { "was" } else { "were" },
        ));
    }
}

fn cap_split_warnings(warnings: &mut Vec<String>) {
    if warnings.len() > SPLIT_DETAIL_CAP {
        let extra = warnings.len() - SPLIT_DETAIL_CAP;
        warnings.truncate(SPLIT_DETAIL_CAP);
        warnings.push(format!(
            "{extra} more mesh{} came in as separate pieces for the same \
             reason",
            if extra == 1 { "" } else { "es" },
        ));
    }
}

/// Build the `MeshRecipe`s for one raw mesh: heal (welds, dedups, T-junction
/// repair, outward orientation, coplanar-triangle merge) under `bake`, then
/// fit per-face UV frames from healed corner UVs. Usually one recipe; a
/// NON-MANIFOLD mesh (which `from_polygons` would reject whole) is decomposed
/// by [`mesh_heal::split::split_non_manifold`] into several open-shell
/// recipes — loudly (a warning names the mesh and the piece count), never
/// silently (rule 4) — the same contract as skp-import. Empty if nothing
/// survives heal.
fn build_recipes(
    raw: &RawMesh,
    bake: &Transform,
    name: String,
    mesh_index: usize,
    warnings: &mut SplitWarnings,
) -> Vec<MeshRecipe> {
    let no_holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); raw.faces.len()];
    // Heal welds the baked coordinates, so the tolerance follows the bake (see
    // `gltf_weld_tol` for how far its translation counts).
    let baked: Vec<Point3> = raw.positions.iter().map(|&p| bake.apply_point(p)).collect();
    let (positions, faces, face_materials, healed_uvs, face_holes, dropped_degenerate) =
        heal_mesh_with_tol(
            &baked,
            &raw.faces,
            &raw.face_materials,
            &raw.face_corner_uvs,
            &no_holes,
            &Transform::IDENTITY,
            gltf_weld_tol(&raw.positions, &raw.faces, bake),
            // Merge coplanar triangles at the kernel's import planarity (1 mm), not
            // the 1 nm native tolerance — f32 flat surfaces sit microns off-plane,
            // so the strict gate would leave every wall/floor as triangle soup
            // (huge face count + memory; D-fix for the OOM crash).
            kernel::tol::IMPORT_PLANE_DIST,
        );
    // Report BEFORE the emptiness bail so a mesh made entirely of degenerate
    // slivers still says why it vanished instead of disappearing silently.
    warnings.note_degenerate_drops(mesh_index, &name, dropped_degenerate);
    if faces.is_empty() {
        return Vec::new();
    }

    if let Some(pieces) = mesh_heal::split::split_non_manifold(
        &positions,
        &faces,
        &face_materials,
        &healed_uvs,
        &face_holes,
    ) {
        // One loud report per glTF mesh, keyed by mesh index — never
        // suppressed by another mesh's identical message text (see
        // [`SplitWarnings`]).
        if warnings.warned_meshes.insert(mesh_index) {
            warnings.messages.push(format!(
                "'{}' came in as {} separate piece{} because some of its edges \
                 are shared by more than two faces; the shape itself is unchanged",
                if name.is_empty() {
                    "unnamed mesh"
                } else {
                    &name
                },
                pieces.len(),
                if pieces.len() == 1 { "" } else { "s" },
            ));
        }
        return pieces
            .into_iter()
            .map(|piece| {
                recipe_from_arrays(
                    name.clone(),
                    piece.positions,
                    piece.faces,
                    piece.face_materials,
                    piece.face_corner_uvs,
                    piece.face_holes,
                )
            })
            .collect();
    }

    vec![recipe_from_arrays(
        name,
        positions,
        faces,
        face_materials,
        healed_uvs,
        face_holes,
    )]
}

/// Healed (or split-piece) parallel arrays -> a `MeshRecipe`, fitting the
/// per-face affine UV frames from the corner UVs.
fn recipe_from_arrays(
    name: String,
    positions: Vec<Point3>,
    faces: Vec<Vec<usize>>,
    face_materials: Vec<u32>,
    corner_uvs: Vec<Vec<[f64; 2]>>,
    face_holes: Vec<Vec<Vec<usize>>>,
) -> MeshRecipe {
    let face_uv_frames: Vec<Option<UvFrame>> = faces
        .iter()
        .zip(corner_uvs.iter())
        .map(|(face, uvs)| {
            if uvs.len() == face.len() && uvs.len() >= 3 {
                let corner_pos: Vec<Point3> = face.iter().map(|&vi| positions[vi]).collect();
                fit_uv_frame(&corner_pos, uvs)
            } else {
                None
            }
        })
        .collect();

    MeshRecipe {
        name,
        positions,
        faces,
        face_materials,
        face_uv_frames,
        face_holes,
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

/// Choose a weld tolerance for f32-sourced glTF positions.
///
/// glTF `POSITION` is float32, so separately encoded vertices that were
/// coincident in the authoring tool can land apart after rounding. The kernel's
/// native 1 nm `POINT_MERGE` is far too tight and would leave shared edges
/// split. Only the vertices the faces use are measured (an unused vertex has
/// no say), and two measures bound the tolerance:
///
/// - their coordinate magnitude, times `1e-6`. This is the smaller of the
///   largest magnitude in the mesh's own frame, where the positions were
///   rounded to float32 and the rounding gap grows with the magnitude, and
///   the largest magnitude after the whole bake. So node translation can lower
///   the tolerance but never raise it above what the mesh's own frame gives:
///   a mesh placed far from the origin is not welded more coarsely for it,
///   and one authored at large coordinates and translated back is not welded
///   at the scale of those coordinates;
/// - their span, so a small mesh authored far from its own origin is not
///   welded away by that magnitude: at most `span · 1e-3`.
///
/// The result is never below 0.1 µm. The mesh-frame magnitude and the span
/// pass through the absolute value of the bake's linear part, taking the
/// largest row of each, so they follow node scale and rotation. Translation
/// does not enter the span. Non-finite positions are ignored.
///
/// Seams that differ only by float32 rounding can still stay open:
///
/// - when a mesh sits more than a few thousand times its own size from its
///   mesh origin, because the rounding gap there can exceed the span limit.
///   This covers ordinary cases such as small hardware 100 m to 1 km out, not
///   only extreme distances;
/// - when a node translation brings a mesh with large mesh-frame coordinates
///   back near the origin, because the magnitude after the bake then sets a
///   tolerance below the rounding gap of those coordinates.
fn gltf_weld_tol(positions: &[Point3], faces: &[Vec<usize>], bake: &Transform) -> f64 {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut world_magnitude = 0.0_f64;
    for p in faces.iter().flatten().filter_map(|&i| positions.get(i)) {
        let c = [p.x, p.y, p.z];
        if c.iter().all(|v| v.is_finite()) {
            for axis in 0..3 {
                lo[axis] = lo[axis].min(c[axis]);
                hi[axis] = hi[axis].max(c[axis]);
            }
            let w = bake.apply_point(*p);
            world_magnitude = world_magnitude.max(w.x.abs()).max(w.y.abs()).max(w.z.abs());
        }
    }
    // No face uses a finite position: the bounds were never narrowed.
    if lo[0] > hi[0] {
        return 1e-7;
    }
    let local_magnitude = [0, 1, 2].map(|i| lo[i].abs().max(hi[i].abs()));
    let local_span = [0, 1, 2].map(|i| hi[i] - lo[i]);
    let matrix = bake.to_affine();
    let largest_row = |v: [f64; 3]| {
        [0, 4, 8]
            .into_iter()
            .map(|r| {
                matrix[r].abs() * v[0] + matrix[r + 1].abs() * v[1] + matrix[r + 2].abs() * v[2]
            })
            .fold(0.0_f64, f64::max)
    };
    let magnitude = largest_row(local_magnitude).min(world_magnitude);
    (magnitude * 1e-6)
        .min(largest_row(local_span) * 1e-3)
        .max(1e-7)
}

/// Merge every triangle primitive of a glTF mesh into one raw position/face list.
fn extract_raw_mesh(mesh: &Mesh, buffers: &[Option<Vec<u8>>], mat_remap: &[u32]) -> RawMesh {
    let mut rm = RawMesh::default();
    for prim in mesh.primitives() {
        if prim.mode() != Mode::Triangles {
            continue; // v1 imports triangle meshes only ( — no curves).
        }
        let reader = prim.reader(|b| buffers.get(b.index()).and_then(|o| o.as_deref()));
        let Some(positions) = reader.read_positions() else {
            continue;
        };
        let base = rm.positions.len();
        let prim_positions: Vec<Point3> = positions
            .map(|[x, y, z]| Point3::new(x as f64, y as f64, z as f64))
            .collect();
        let count = prim_positions.len();
        rm.positions.extend(prim_positions);

        let uvs: Option<Vec<[f64; 2]>> = reader.read_tex_coords(0).map(|tc| {
            tc.into_f32()
                .map(|[u, v]| [u as f64, v as f64])
                .collect::<Vec<_>>()
        });

        let mat = prim
            .material()
            .index()
            .and_then(|i| mat_remap.get(i).copied())
            .unwrap_or(NO_MATERIAL);

        let indices: Vec<u32> = match reader.read_indices() {
            Some(ri) => ri.into_u32().collect(),
            None => (0..count as u32).collect(),
        };

        for tri in indices.as_chunks::<3>().0 {
            let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            // An index buffer can carry values past the primitive's POSITION
            // count (corrupt or crafted input — the gltf crate validates JSON
            // references, never buffer values). Such a triangle is foreign
            // garbage: skip it, mirroring dae-import's per-index bound guards
            // and mesh-heal's own entry validation.
            if a >= count || b >= count || c >= count {
                rm.skipped_bad_index_tris += 1;
                continue;
            }
            rm.faces.push(vec![base + a, base + b, base + c]);
            rm.face_materials.push(mat);
            rm.face_corner_uvs.push(match &uvs {
                Some(u) if a < u.len() && b < u.len() && c < u.len() => vec![u[a], u[b], u[c]],
                _ => Vec::new(),
            });
        }
    }
    rm
}

/// Root nodes of the default scene (or the first scene if none is marked).
fn scene_roots(gltf: &Gltf) -> Vec<Node<'_>> {
    let scene = gltf
        .document
        .default_scene()
        .or_else(|| gltf.document.scenes().next());
    match scene {
        Some(s) => s.nodes().collect(),
        None => Vec::new(),
    }
}

fn count_meshes(node: &Node, map: &mut HashMap<usize, usize>, visiting: &mut HashSet<usize>) {
    // Same cycle guard as convert_node: the glTF node graph may be cyclic
    // (the `gltf` crate does not validate against it), and this mesh-refcount
    // pre-pass descends through children too, so it needs the same protection
    // against unbounded descent. The walk keeps its own stack of open nodes,
    // so depth is bounded by memory, not by the call stack.
    if !visiting.insert(node.index()) {
        return;
    }
    if let Some(mesh) = node.mesh() {
        *map.entry(mesh.index()).or_default() += 1;
    }
    let mut stack: Vec<(usize, gltf::scene::iter::Children<'_>)> =
        vec![(node.index(), node.children())];
    while let Some((_, kids)) = stack.last_mut() {
        match kids.next() {
            None => {
                let (idx, _) = stack.pop().expect("non-empty");
                visiting.remove(&idx);
            }
            Some(child) => {
                if !visiting.insert(child.index()) {
                    continue;
                }
                if let Some(mesh) = child.mesh() {
                    *map.entry(mesh.index()).or_default() += 1;
                }
                stack.push((child.index(), child.children()));
            }
        }
    }
}

/// Build a kernel `Transform` from a glTF node's column-major 4×4 local matrix.
fn node_transform(node: &Node) -> Transform {
    let m = node.transform().matrix(); // [[f32;4];4], m[col][row]
    Transform::from_affine(&[
        m[0][0] as f64,
        m[1][0] as f64,
        m[2][0] as f64,
        m[3][0] as f64,
        m[0][1] as f64,
        m[1][1] as f64,
        m[2][1] as f64,
        m[3][1] as f64,
        m[0][2] as f64,
        m[1][2] as f64,
        m[2][2] as f64,
        m[3][2] as f64,
    ])
}

fn node_name(node: &Node) -> Option<String> {
    node.name().map(str::to_string)
}

fn group_name(node: &Node) -> String {
    node_name(node).unwrap_or_else(|| format!("node_{}", node.index()))
}

fn mesh_name(mesh: &Mesh) -> String {
    mesh.name()
        .map(str::to_string)
        .unwrap_or_else(|| format!("mesh_{}", mesh.index()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box from `lo` to `hi`, as the positions of two faces that between
    /// them reference both extremes.
    fn spanning(lo: [f64; 3], hi: [f64; 3]) -> (Vec<Point3>, Vec<Vec<usize>>) {
        let positions = vec![
            Point3::new(lo[0], lo[1], lo[2]),
            Point3::new(hi[0], lo[1], lo[2]),
            Point3::new(hi[0], hi[1], lo[2]),
            Point3::new(hi[0], hi[1], hi[2]),
        ];
        (positions, vec![vec![0, 1, 2], vec![0, 2, 3]])
    }

    fn assert_tol(got: f64, want: f64) {
        assert!(
            (got - want).abs() <= want * 1e-9,
            "got {got:e}, want {want:e}"
        );
    }

    #[test]
    fn weld_tol_takes_magnitude_until_the_span_limits_it() {
        let (p, f) = spanning([100.0, 0.0, 0.0], [101.0, 1.0, 1.0]);
        assert_tol(gltf_weld_tol(&p, &f, &Transform::IDENTITY), 101.0e-6);
        let (p, f) = spanning([-5000.0, 0.0, 0.0], [-4999.0, 1.0, 1.0]);
        assert_tol(gltf_weld_tol(&p, &f, &Transform::IDENTITY), 1e-3);
    }

    /// `rows` as the linear part of a bake that also translates every axis by
    /// `shift`.
    fn bake(rows: [[f64; 3]; 3], shift: f64) -> Transform {
        let [x, y, z] = rows;
        Transform::from_affine(&[
            x[0], x[1], x[2], shift, //
            y[0], y[1], y[2], shift, //
            z[0], z[1], z[2], shift,
        ])
    }

    /// Far enough that the magnitude after the bake never decides, which
    /// leaves the mesh-frame magnitude and the span to be measured.
    const FAR: f64 = 1e9;

    fn linear_tol(lo: [f64; 3], hi: [f64; 3], rows: [[f64; 3]; 3]) -> f64 {
        let (p, f) = spanning(lo, hi);
        gltf_weld_tol(&p, &f, &bake(rows, FAR))
    }

    const IDENTITY_ROWS: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

    #[test]
    fn weld_tol_translation_never_raises_it() {
        let (lo, hi) = ([10.0, 0.0, 0.0], [11.0, 2.0, 3.0]);
        assert_tol(linear_tol(lo, hi, IDENTITY_ROWS), 11.0e-6);
        let (p, f) = spanning(lo, hi);
        assert_tol(gltf_weld_tol(&p, &f, &Transform::IDENTITY), 11.0e-6);
    }

    #[test]
    fn weld_tol_translation_toward_the_origin_lowers_it() {
        let (p, f) = spanning([10000.0, 0.0, 0.0], [10100.0, 1.0, 1.0]);
        let recentre = |x: f64| {
            Transform::from_affine(&[
                1.0, 0.0, 0.0, x, //
                0.0, 1.0, 0.0, 0.0, //
                0.0, 0.0, 1.0, 0.0,
            ])
        };
        assert_tol(gltf_weld_tol(&p, &f, &recentre(-10050.0)), 50.0e-6);
        // The largest magnitude may be on the negative side after the bake.
        assert_tol(gltf_weld_tol(&p, &f, &recentre(-10150.0)), 150.0e-6);
        // And it may be on any axis.
        let (p, f) = spanning([10000.0, 0.0, 70.0], [10100.0, 1.0, 71.0]);
        assert_tol(gltf_weld_tol(&p, &f, &recentre(-10050.0)), 71.0e-6);
    }

    #[test]
    fn weld_tol_uses_matrix_rows() {
        // The absolute matrix is not symmetric: rows sum 3·10 + 2·1 at most,
        // columns would give 3·10 + 1·10.
        let rows = [[3.0, 2.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 1.0]];
        let got = linear_tol([9.0, 0.0, 0.0], [10.0, 1.0, 1.0], rows);
        assert_tol(got, 32.0e-6);
    }

    #[test]
    fn weld_tol_takes_every_matrix_entry_as_its_absolute_value() {
        // One dominant negative entry per column, as an axis mirror has.
        for axis in 0..3 {
            let mut rows = IDENTITY_ROWS;
            rows[axis][axis] = -50.0;
            let mut lo = [0.0; 3];
            let mut hi = [1.0; 3];
            (lo[axis], hi[axis]) = (10.0, 11.0);
            assert_tol(linear_tol(lo, hi, rows), 550.0e-6);
        }
        // A 135 degree turn about Z, X then stretched fivefold: both entries
        // of the dominant row are negative, so a signed sum would go negative
        // and lose to a smaller row. By size it is 5·c·(11 + 2).
        let c = std::f64::consts::FRAC_1_SQRT_2;
        let rows = [[-5.0 * c, -5.0 * c, 0.0], [c, -c, 0.0], [0.0, 0.0, 1.0]];
        let got = linear_tol([10.0, 0.0, 0.0], [11.0, 2.0, 3.0], rows);
        assert_tol(got, 65.0 * c * 1e-6);
    }

    #[test]
    fn weld_tol_magnitude_counts_the_negative_side() {
        let got = linear_tol([-101.0, 0.0, 0.0], [-100.0, 1.0, 1.0], IDENTITY_ROWS);
        assert_tol(got, 101.0e-6);
    }

    #[test]
    fn weld_tol_measures_the_z_axis() {
        // Magnitude decides.
        let got = linear_tol([0.0, 0.0, 100.0], [1.0, 1.0, 101.0], IDENTITY_ROWS);
        assert_tol(got, 101.0e-6);
        // Span decides: only Z is wide enough to allow 1 mm.
        let got = linear_tol([0.0, 0.0, -5000.0], [0.1, 0.1, -4999.0], IDENTITY_ROWS);
        assert_tol(got, 1e-3);
    }

    #[test]
    fn weld_tol_span_ignores_translation() {
        let got = linear_tol([100.0, 0.0, 0.0], [100.01, 0.01, 0.01], IDENTITY_ROWS);
        assert_tol(got, (100.01 - 100.0) * 1e-3);
    }

    #[test]
    fn weld_tol_span_reads_only_finite_positions_that_faces_use() {
        // A small mesh far from its origin, where the span decides.
        let (mut p, mut f) = spanning([100.0, 0.0, 0.0], [100.01, 0.01, 0.01]);
        let want = (100.01 - 100.0) * 1e-3;
        p.push(Point3::new(1e7, 1e7, 1e7));
        assert_tol(gltf_weld_tol(&p, &f, &Transform::IDENTITY), want);
        // A position with any non-finite coordinate is ignored whole.
        p.push(Point3::new(f64::NAN, 1e9, 0.0));
        f.push(vec![0, 1, 5]);
        assert_tol(gltf_weld_tol(&p, &f, &Transform::IDENTITY), want);
    }

    #[test]
    fn weld_tol_reads_only_finite_positions_that_faces_use() {
        let (mut p, mut f) = spanning([100.0, 0.0, 0.0], [101.0, 1.0, 1.0]);
        // Unused, however distant.
        p.push(Point3::new(1e30, -1e30, 1e30));
        assert_tol(gltf_weld_tol(&p, &f, &Transform::IDENTITY), 101.0e-6);
        // Used but non-finite, and an index past the end.
        p.push(Point3::new(f64::NAN, 0.0, 0.0));
        p.push(Point3::new(f64::INFINITY, f64::NEG_INFINITY, f64::NAN));
        f.push(vec![5, 6, 99]);
        assert_tol(gltf_weld_tol(&p, &f, &Transform::IDENTITY), 101.0e-6);
    }

    proptest::proptest! {
        /// The result is never coarser than a tolerance taken from the
        /// largest world coordinate of the positions faces use, and so never
        /// coarser than one taken over every position; and no translation
        /// makes it coarser than one that leaves the bake term out.
        #[test]
        fn weld_tol_never_exceeds_the_world_magnitude_bound(
            // A cluster of any width around a point that may be far from
            // the mesh origin.
            at in proptest::array::uniform3(-1e4..1e4f64),
            width in 1e-3..1e3f64,
            cloud in proptest::collection::vec(proptest::array::uniform3(-1.0..1.0f64), 3..12),
            linear in proptest::array::uniform9(-100.0..100.0f64),
            shift in proptest::array::uniform3(-1e6..1e6f64),
            recentre in proptest::bool::ANY,
            unused in proptest::array::uniform3(-1e8..1e8f64),
        ) {
            let mut positions: Vec<Point3> = cloud
                .iter()
                .map(|c| {
                    let [x, y, z] = [0, 1, 2].map(|i| at[i] + width * c[i]);
                    Point3::new(x, y, z)
                })
                .collect();
            let faces: Vec<Vec<usize>> = vec![(0..positions.len()).collect()];
            positions.push(Point3::new(unused[0], unused[1], unused[2]));
            let affine = |t: [f64; 3]| {
                let m = linear;
                Transform::from_affine(&[
                    m[0], m[1], m[2], t[0], //
                    m[3], m[4], m[5], t[1], //
                    m[6], m[7], m[8], t[2],
                ])
            };
            // Half the cases move the first position onto the origin, where
            // the magnitude after the bake decides.
            let shift = if recentre {
                let at = affine([0.0; 3]).apply_point(positions[0]);
                [-at.x, -at.y, -at.z]
            } else {
                shift
            };
            let bake = affine(shift);
            let got = gltf_weld_tol(&positions, &faces, &bake);

            // The last position is the unused one.
            let world = positions[..positions.len() - 1]
                .iter()
                .map(|&p| bake.apply_point(p))
                .flat_map(|p| [p.x.abs(), p.y.abs(), p.z.abs()])
                .fold(0.0_f64, f64::max);
            proptest::prop_assert!(got <= (world * 1e-6).max(1e-7), "{got:e} over {world:e}");
            let far = gltf_weld_tol(&positions, &faces, &affine([1e15; 3]));
            proptest::prop_assert!(got <= far, "{got:e} over {far:e}");
        }
    }

    #[test]
    fn weld_tol_floors_when_there_is_nothing_to_measure() {
        let identity = Transform::IDENTITY;
        assert_eq!(gltf_weld_tol(&[], &[], &identity), 1e-7);
        let unused = [Point3::new(5.0, 5.0, 5.0)];
        assert_eq!(gltf_weld_tol(&unused, &[], &identity), 1e-7);
        let nan = [Point3::new(f64::NAN, f64::NAN, f64::NAN)];
        assert_eq!(gltf_weld_tol(&nan, &[vec![0, 0, 0]], &identity), 1e-7);
        // One point: no span.
        assert_eq!(gltf_weld_tol(&unused, &[vec![0, 0, 0]], &identity), 1e-7);
    }
}
