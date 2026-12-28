//! COLLADA document → `ImportScene` recipe (contract).
//!
//! Walks the parsed `dae_parser::Document`:
//! - `<asset>` → unit scale + up-axis correction transform
//! - `<library_geometries>` → raw positions/faces/material bindings
//! - `<library_materials>` / `<library_effects>` → `MaterialTable`
//! - `<library_nodes>` → shared `DefRecipe`s (component definitions)
//! - `<visual_scene>` → `ImportNode` tree
//!
//! No I/O; all external data passes in through `dae_bytes` and `images`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use dae_parser::{Document as DaeDoc, Geometry, Node, ParseLibrary, Source, VisualScene};
use kernel::{ImportNode, ImportScene, MeshRecipe, Point3, Transform, UvFrame, Vec3};

use crate::heal::placement::LostPlacements;
use crate::heal::{HealOptions, Healed, heal_mesh_noted, world_transform};
use crate::limits::{Bounds, FarPieces, Limits, MAX_WALK_STEPS, Missing, too_far};
use crate::material::build_material_table;
use crate::meta::decode_meta;
use crate::uv::fit_uv_frame;
use crate::{DaeError, DaeScene, ImageMap};

// ── Url helper ────────────────────────────────────────────────────────────────

/// Extract the plain string from a `dae_parser::Url`.
/// Fragment URLs (`#foo`) return `"foo"` (without the `#`).
fn url_as_str(url: &dae_parser::Url) -> &str {
    match url {
        dae_parser::Url::Fragment(s) => s.as_str(),
        dae_parser::Url::Other(s) => s.as_str(),
    }
}

// ── Public entry ──────────────────────────────────────────────────────────────

pub fn parse_dae(
    dae_bytes: &[u8],
    images: &ImageMap,
    limits: Limits,
) -> Result<DaeScene, DaeError> {
    let doc = DaeDoc::try_from(dae_bytes).map_err(|e| DaeError::Parse(format!("{e:?}")))?;

    // User-visible conversion warnings (non-manifold splits — rule 4:
    // decomposition happens loudly, never silently).
    let mut warnings = SplitWarnings::default();

    // ── Asset: unit scale + up-axis ────────────────────────────────────────
    let mut unit_meter = doc.asset.unit.meter; // f32
    // A unit that is no length (zero, negative, infinite) would flatten or
    // mirror the whole model: read it as the default and say so.
    if !(unit_meter.is_finite() && unit_meter > 0.0) {
        warnings.messages_unit.push(format!(
            "the file gives its unit as {unit_meter} meters, which is not a usable length; \
             it was read as 1 meter"
        ));
        unit_meter = 1.0;
    }
    let up_axis = doc.asset.up_axis.to_str(); // "Y_UP" | "Z_UP" | "X_UP"
    let world_tf = world_transform(unit_meter, up_axis);

    // ── Materials ──────────────────────────────────────────────────────────
    let mat_table = build_material_table(&doc, images);
    let textures_missing = mat_table.textures_missing;
    let id_to_dense = &mat_table.id_to_dense;
    let textured = mat_table.pictured;
    warnings.grey = mat_table.grey;
    warnings.solid = mat_table.solid;

    // ── Geometry map: geometry-id → parsed positions+faces ────────────────
    // (raw, before heal; heal is applied per-node placement)
    let geom_map = build_geometry_map(&doc, &mut warnings);

    // ── Library nodes map (for instance_node references) ──────────────────
    // node-id → Node (cloned for shared access), plus the ids in document
    // order (HashMap iteration order is randomized per process).
    let (lib_node_order, lib_nodes) = build_lib_node_map(&doc, &mut warnings);
    warnings.library_ids = lib_nodes.keys().cloned().collect();
    warnings.scene_ids = scene_node_ids(&doc);
    note_duplicate_ids(&doc, &mut warnings);

    // ── Walk the visual scene ──────────────────────────────────────────────
    // A library node becomes a ComponentDef, built when the scene first
    // places it, so the budget goes to what is placed in the order the file
    // places it; any instance_node in the visual scene that references it
    // becomes an ImportNode::Instance.
    let mut builder = Builder {
        geom_map: &geom_map,
        id_to_dense,
        textured: &textured,
        lib_nodes: &lib_nodes,
        lib_pos: lib_node_order
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect(),
        lib_order: &lib_node_order,
        defs: lib_node_order.iter().map(|_| None).collect(),
        costs: HashMap::new(),
        walked_empty: HashSet::new(),
        walked: HashSet::new(),
        used_geometry: HashSet::new(),
        steps_left: MAX_WALK_STEPS,
        triangles_left: limits.triangles,
        placements_left: limits.placements,
        missing: Missing::default(),
        uncounted: false,
        far: FarPieces::default(),
        unit_meter: f64::from(unit_meter),
        world_tf,
        warnings,
    };
    let (visual_scene, named) = scene_of(&doc);
    if !named {
        builder.warnings.messages_unit.push(
            if visual_scene.is_some() {
                "the file does not say which scene to show; the first one in it was used"
            } else {
                "the file has no scene, so nothing was brought in from it"
            }
            .to_string(),
        );
    }
    let mut roots = match visual_scene {
        Some(vs) => walk_visual_scene(vs, &mut builder),
        None => Vec::new(),
    };

    // ── Library nodes the scene does not place ────────────────────────────
    let nested = nested_node_ids(&doc);
    for (pos, id) in lib_node_order.iter().enumerate() {
        if builder.defs[pos].is_none() {
            let def = builder.build_def(pos);
            // A part another library part holds is already counted there.
            if !nested.contains(id.as_str()) {
                builder.missing.add(def.missing);
            }
            builder.defs[pos] = Some(def);
        }
    }

    // Definitions come out in the order the library nodes appear in the
    // file; placements were made against that position.
    let mut defs: Vec<kernel::DefRecipe> = Vec::new();
    let mut def_index: Vec<usize> = Vec::with_capacity(lib_node_order.len());
    for def in builder.defs {
        def_index.push(defs.len());
        if let Some(recipe) = def.and_then(|d| d.recipe) {
            defs.push(recipe);
        }
    }
    renumber_instances(&mut roots, &def_index);
    let warnings = builder.warnings;
    let missing = builder.missing;
    let far = builder.far;
    let uncounted = builder.uncounted;

    let scene = ImportScene {
        materials: mat_table.materials,
        defs,
        roots,
        guides: Vec::new(),
        // COLLADA has no layer list; tags ride on nodes via __HEWMETA__.
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };

    let mut warnings = warnings;
    let left_out = warnings.left_out_messages();
    let SplitWarnings {
        messages_unit,
        messages,
        vanished_messages,
        rings_messages,
        mut stray_hole_messages,
        lost_placements,
        ..
    } = warnings;

    let mut warnings = messages;
    cap_split_warnings(&mut warnings);
    // Left-out meshes ride after the (capped) split notices, never absorbed
    // into the non-manifold aggregate.
    warnings.extend(vanished_messages);
    warnings.extend(rings_messages);
    cap_stray_hole_warnings(&mut stray_hole_messages);
    warnings.extend(stray_hole_messages);
    warnings.extend(lost_placements.warnings());
    warnings.extend(left_out);
    warnings.extend(missing.warning());
    warnings.extend(uncounted.then(|| {
        "Left out some parts that could not be counted. \
         This file holds more than Hew can build."
            .to_string()
    }));
    warnings.extend(far.warning());
    warnings.extend(messages_unit);
    warnings.extend(mesh_heal::holes::hole_repair_notes(&scene));
    Ok(DaeScene {
        scene,
        textures_missing,
        warnings,
    })
}

// ── Geometry map ─────────────────────────────────────────────────────────────

/// Raw geometry: positions + polygon lists + per-face data.
struct RawMesh {
    /// Only the points the faces use.
    positions: Vec<Point3>,
    faces: Vec<Vec<usize>>,
    face_material_symbols: Vec<String>, // parallel to faces
    /// Per-face per-corner UV coordinates. If present for a face (non-empty
    /// inner vec), then `face_corner_uvs[i].len() == faces[i].len()`. If the
    /// primitive had no TEXCOORD input the inner vec is empty.
    face_corner_uvs: Vec<Vec<[f64; 2]>>, // parallel to faces
    /// Per-face inner-loop index lists (for COLLADA `<ph>` / `<h>` holes).
    /// `face_holes[i]` is face `i`'s list of hole loops; empty = no holes.
    /// Holes carry vertex indices only (no per-corner UVs).
    face_holes: Vec<Vec<Vec<usize>>>, // parallel to faces
}

/// The faces one primitive group holds, naming points of its mesh.
#[derive(Default)]
struct RawFaces {
    faces: Vec<Vec<usize>>,
    face_material_symbols: Vec<String>,
    face_corner_uvs: Vec<Vec<[f64; 2]>>,
    face_holes: Vec<Vec<Vec<usize>>>,
}

/// Each TEXCOORD source of a mesh, read once.
type UvSources = HashMap<String, Rc<Vec<[f64; 2]>>>;

/// One `<geometry>`: its mesh, and what of it could not be read.
#[derive(Default)]
struct RawGeometry {
    meshes: Vec<RawMesh>,
    name: String,
    lost: Lost,
    /// Triangles of one copy, as the file's faces stand.
    triangles: u64,
}

/// What a geometry holds that does not come in.
#[derive(Default)]
struct Lost {
    /// Faces and holes naming a vertex the mesh does not have.
    faces: usize,
    holes: usize,
    /// Line segments and line strips.
    lines: usize,
    /// Face corners naming a texture coordinate the mesh does not have.
    picture_corners: usize,
    /// The geometry is a spline or a convex hull, not a mesh.
    not_a_mesh: bool,
}

fn build_geometry_map(doc: &DaeDoc, warnings: &mut SplitWarnings) -> HashMap<String, RawGeometry> {
    let mut map: HashMap<String, RawGeometry> = HashMap::new();

    for lib_elem in &doc.library {
        let Some(lib) = Geometry::extract_element(lib_elem) else {
            continue;
        };
        for geom in &lib.items {
            let Some(geom_id) = &geom.id else { continue };
            let mut raw = RawGeometry {
                name: geom.name.clone().unwrap_or_else(|| geom_id.clone()),
                ..Default::default()
            };
            match geom.element.as_mesh() {
                Some(mesh) => raw.meshes = extract_raw_meshes(mesh, &mut raw.lost),
                None => raw.lost.not_a_mesh = true,
            }
            raw.triangles = raw.meshes.iter().map(triangle_count).sum();
            if map.insert(geom_id.clone(), raw).is_some() {
                warnings.duplicate_ids.insert(geom_id.clone());
            }
        }
    }

    map
}

fn extract_raw_meshes(mesh: &dae_parser::Mesh, lost: &mut Lost) -> Vec<RawMesh> {
    // Find the POSITION source via the vertices element.
    let positions = extract_positions(mesh);

    // SketchUp emits one <triangles> / <polylist> group per material for a
    // single solid shell. All groups share the same <vertices> source (same
    // positions array) but carry different `material` symbols.  Merging them
    // into ONE RawMesh preserves the shell topology and lets `from_polygons`
    // see a watertight solid instead of per-material fragments.
    //
    // Strategy: collect all polygon primitive groups into one merged RawMesh,
    // carrying a parallel per-face material-symbol list. <lines> groups are
    // counted and reported (unsupported for solid import).
    let mut merged = RawFaces::default();
    let mut uv_sources = UvSources::new();

    for prim in &mesh.elements {
        let raw = extract_primitive(prim, &positions, mesh, &mut uv_sources, lost);
        if let Some(r) = raw {
            merged.faces.extend(r.faces);
            merged.face_material_symbols.extend(r.face_material_symbols);
            merged.face_corner_uvs.extend(r.face_corner_uvs);
            merged.face_holes.extend(r.face_holes);
        }
    }

    if merged.faces.is_empty() {
        return Vec::new();
    }

    // Single merged RawMesh for the whole <mesh> element. Points no face
    // uses are dropped here, so placing a copy costs what it shows.
    let (positions, faces, face_holes) =
        mesh_heal::compact_unused(&positions, &merged.faces, &merged.face_holes);
    vec![RawMesh {
        positions,
        faces,
        face_material_symbols: merged.face_material_symbols,
        face_corner_uvs: merged.face_corner_uvs,
        face_holes,
    }]
}

/// How many triangles `raw`'s faces make, holes included.
fn triangle_count(raw: &RawMesh) -> u64 {
    raw.faces
        .iter()
        .enumerate()
        .map(|(i, face)| {
            let holes = raw.face_holes.get(i).map_or(&[][..], Vec::as_slice);
            let corners = face.len() + holes.iter().map(Vec::len).sum::<usize>();
            (corners + 2 * holes.len()).saturating_sub(2) as u64
        })
        .sum()
}

fn extract_positions(mesh: &dae_parser::Mesh) -> Vec<Point3> {
    // The <vertices> element points to the POSITION <source>.
    let Some(vertices) = &mesh.vertices else {
        return Vec::new();
    };
    let pos_input = vertices.position_input();

    // Resolve the source URL to an actual Source in this mesh.
    let src_url = &pos_input.source;
    // url_as_str strips '#' from Fragment URLs already.
    let src_id = url_as_str(src_url);
    let Some(source) = mesh
        .sources
        .iter()
        .find(|s| s.id.as_deref() == Some(src_id))
    else {
        return Vec::new();
    };

    extract_xyz_from_source(source)
}

fn extract_xyz_from_source(source: &Source) -> Vec<Point3> {
    let Some(arr) = &source.array else {
        return Vec::new();
    };
    let dae_parser::ArrayElement::Float(fa) = arr else {
        return Vec::new();
    };
    let stride = source.accessor.stride.max(3);
    let offset = source.accessor.offset;
    let floats = &fa.val;
    // Clamp the file-declared count to what the backing float array can
    // actually supply. `accessor.count` is attacker-controlled; trusting it for
    // `Vec::with_capacity` (or the loop bound) lets a few-KB file drive a
    // multi-gigabyte allocation / multi-billion-iteration spin — a
    // memory/CPU-amplification DoS. Clamping is behaviour-preserving for valid
    // files: `base` is strictly increasing in `i`, so any index past the array
    // never yielded a point anyway.
    let count = source.accessor.count.min(floats.len() / stride + 1);

    let mut positions = Vec::with_capacity(count);
    for i in 0..count {
        // `offset` and `stride` are the file's own numbers.
        let base = i.saturating_mul(stride).saturating_add(offset);
        if base.saturating_add(2) < floats.len() {
            positions.push(Point3::new(
                floats[base],
                floats[base + 1],
                floats[base + 2],
            ));
        } else {
            break;
        }
    }
    positions
}

/// Extract faces from a single primitive element.
///
/// `mesh` is the parent `<mesh>` element, used to resolve TEXCOORD sources.
fn extract_primitive(
    prim: &dae_parser::Primitive,
    positions: &[Point3],
    mesh: &dae_parser::Mesh,
    uv_sources: &mut UvSources,
    lost: &mut Lost,
) -> Option<RawFaces> {
    match prim {
        dae_parser::Primitive::Triangles(tris) => extract_triangles(
            tris.data.prim.as_deref()?,
            tris.count,
            &tris.inputs,
            tris.material.as_deref(),
            positions,
            mesh,
            uv_sources,
            lost,
        ),
        dae_parser::Primitive::PolyList(pl) => {
            extract_polylist(pl, positions, mesh, uv_sources, lost)
        }
        dae_parser::Primitive::Polygons(polys) => {
            extract_polygons(polys, positions, mesh, uv_sources, lost)
        }
        dae_parser::Primitive::TriStrips(strips) => extract_runs(
            &strips.data.prim,
            // Every other triangle of a strip is wound the other way.
            |i| {
                if i % 2 == 0 {
                    [i, i + 1, i + 2]
                } else {
                    [i + 1, i, i + 2]
                }
            },
            &strips.inputs,
            strips.material.as_deref(),
            positions,
            mesh,
            uv_sources,
            lost,
        ),
        dae_parser::Primitive::TriFans(fans) => extract_runs(
            &fans.data.prim,
            |i| [0, i + 1, i + 2],
            &fans.inputs,
            fans.material.as_deref(),
            positions,
            mesh,
            uv_sources,
            lost,
        ),
        dae_parser::Primitive::Lines(lines) => {
            let indices = lines.data.prim.as_ref().map_or(0, |p| p.len());
            lost.lines += indices / lines.inputs.stride.saturating_mul(2).max(1);
            None
        }
        dae_parser::Primitive::LineStrips(strips) => {
            lost.lines += strips.data.prim.len();
            None
        }
    }
}

/// Strips and fans, written out as the triangles they stand for. `corners`
/// gives triangle `i`'s three corners within one run. A triangle naming a
/// vertex twice only joins two stretches of a run and is no face.
#[allow(clippy::too_many_arguments)]
fn extract_runs(
    runs: &[Box<[u32]>],
    corners: impl Fn(usize) -> [usize; 3],
    inputs: &dae_parser::InputList,
    material: Option<&str>,
    positions: &[Point3],
    mesh: &dae_parser::Mesh,
    uv_sources: &mut UvSources,
    lost: &mut Lost,
) -> Option<RawFaces> {
    let vertex_offset = find_vertex_offset(inputs)?;
    let stride = inputs.stride;
    if stride == 0 || vertex_offset >= stride {
        return None;
    }
    let mut prim: Vec<u32> = Vec::new();
    for run in runs {
        for i in 0..(run.len() / stride).saturating_sub(2) {
            let tri = corners(i);
            let [a, b, c] = tri.map(|k| run[k * stride + vertex_offset]);
            if a == b || b == c || c == a {
                continue;
            }
            for k in tri {
                prim.extend_from_slice(&run[k * stride..(k + 1) * stride]);
            }
        }
    }
    let count = prim.len() / stride / 3;
    extract_triangles(
        &prim, count, inputs, material, positions, mesh, uv_sources, lost,
    )
}

fn find_vertex_offset(inputs: &dae_parser::InputList) -> Option<usize> {
    inputs
        .inputs
        .iter()
        .find(|i| i.semantic == dae_parser::Semantic::Vertex)
        .map(|i| i.offset as usize)
}

/// Find the TEXCOORD input offset and resolve its 2-float source array from
/// the parent mesh's source list. Returns `None` if no TEXCOORD input is
/// present, or if the source is malformed.
fn find_texcoord_source(
    inputs: &dae_parser::InputList,
    mesh: &dae_parser::Mesh,
    uv_sources: &mut UvSources,
) -> Option<(usize, Rc<Vec<[f64; 2]>>)> {
    let tc_input = inputs
        .inputs
        .iter()
        .find(|i| i.semantic == dae_parser::Semantic::TexCoord)?;
    let tc_offset = tc_input.offset as usize;
    let src_id = url_as_str(&tc_input.source);
    let uvs = match uv_sources.get(src_id) {
        Some(uvs) => uvs.clone(),
        None => {
            let source = mesh
                .sources
                .iter()
                .find(|s| s.id.as_deref() == Some(src_id))?;
            let uvs = Rc::new(extract_uv2_from_source(source));
            uv_sources.insert(src_id.to_string(), uvs.clone());
            uvs
        }
    };
    if uvs.is_empty() {
        None
    } else {
        Some((tc_offset, uvs))
    }
}

/// Extract a flat list of `[u, v]` pairs from a COLLADA float source with
/// stride ≥ 2 (ignores any extra channels beyond UV).
fn extract_uv2_from_source(source: &dae_parser::Source) -> Vec<[f64; 2]> {
    let Some(arr) = &source.array else {
        return Vec::new();
    };
    let dae_parser::ArrayElement::Float(fa) = arr else {
        return Vec::new();
    };
    let stride = source.accessor.stride.max(2);
    let offset = source.accessor.offset;
    let floats = &fa.val;
    // Clamp file-declared count to available data (see `extract_xyz_from_source`
    // for the DoS rationale). `base` is monotonic in `i`, so the early break is
    // behaviour-preserving.
    let count = source.accessor.count.min(floats.len() / stride + 1);
    let mut uvs = Vec::with_capacity(count);
    for i in 0..count {
        let base = i.saturating_mul(stride).saturating_add(offset);
        if base.saturating_add(1) < floats.len() {
            uvs.push([floats[base], floats[base + 1]]);
        } else {
            break;
        }
    }
    uvs
}

#[allow(clippy::too_many_arguments)]
fn extract_triangles(
    prim_data: &[u32],
    declared: usize,
    inputs: &dae_parser::InputList,
    material: Option<&str>,
    positions: &[Point3],
    mesh: &dae_parser::Mesh,
    uv_sources: &mut UvSources,
    lost: &mut Lost,
) -> Option<RawFaces> {
    let vertex_offset = find_vertex_offset(inputs)?;
    let stride = inputs.stride;
    let mat_symbol = material.unwrap_or_default().to_string();

    // Optional TEXCOORD source.
    let tc_info = find_texcoord_source(inputs, mesh, uv_sources);

    let mut faces = Vec::new();
    let mut face_mat_syms = Vec::new();
    let mut face_corner_uvs: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut face_holes: Vec<Vec<Vec<usize>>> = Vec::new();
    // Clamp the file-declared triangle count to what the index array can
    // supply. `tris.count` is attacker-controlled; an inflated value drives a
    // multi-billion-iteration loop (and, when `stride` is degenerate, unbounded
    // duplicate-face growth) — a CPU/memory-amplification DoS. Valid files
    // declare a count that matches the data, so this never drops real faces.
    let num_tris = declared.min(prim_data.len() / stride.max(1).saturating_mul(3) + 1);

    for t in 0..num_tris {
        // The stride is the file's own number, and `usize` is 32 bits on wasm.
        let base = t.saturating_mul(3).saturating_mul(stride);
        let mut face = Vec::with_capacity(3);
        let mut corner_uvs: Vec<[f64; 2]> = Vec::new();
        let mut ok = true;
        for v in 0..3usize {
            let corner = base.saturating_add(v.saturating_mul(stride));
            let idx = corner.saturating_add(vertex_offset);
            if idx < prim_data.len() {
                let vi = prim_data[idx] as usize;
                if vi < positions.len() {
                    face.push(vi);
                    // Extract texcoord for this corner.
                    if let Some((tc_offset, ref tc_data)) = tc_info {
                        let tc_idx = corner.saturating_add(tc_offset);
                        if tc_idx < prim_data.len() {
                            let tci = prim_data[tc_idx] as usize;
                            if tci < tc_data.len() {
                                corner_uvs.push(tc_data[tci]);
                            } else {
                                lost.picture_corners += 1;
                            }
                        } else {
                            lost.picture_corners += 1;
                        }
                    }
                } else {
                    lost.faces += 1;
                    ok = false;
                    break;
                }
            } else {
                ok = false;
                break;
            }
        }
        if ok && face.len() == 3 {
            faces.push(face);
            face_mat_syms.push(mat_symbol.clone());
            // Only include UV data if we successfully collected all corners.
            if tc_info.is_some() && corner_uvs.len() == 3 {
                face_corner_uvs.push(corner_uvs);
            } else {
                face_corner_uvs.push(Vec::new());
            }
            // Triangles never have holes.
            face_holes.push(Vec::new());
        }
    }

    Some(RawFaces {
        faces,
        face_material_symbols: face_mat_syms,
        face_corner_uvs,
        face_holes,
    })
}

fn extract_polylist(
    pl: &dae_parser::PolyList,
    positions: &[Point3],
    mesh: &dae_parser::Mesh,
    uv_sources: &mut UvSources,
    lost: &mut Lost,
) -> Option<RawFaces> {
    let vertex_offset = find_vertex_offset(&pl.inputs)?;
    let stride = pl.inputs.stride;
    let mat_symbol = pl.material.clone().unwrap_or_default();
    let prim_data = &pl.data.prim;
    let vcount = &pl.data.vcount;

    // Optional TEXCOORD source.
    let tc_info = find_texcoord_source(&pl.inputs, mesh, uv_sources);

    let mut faces = Vec::new();
    let mut face_mat_syms = Vec::new();
    let mut face_corner_uvs: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut face_holes: Vec<Vec<Vec<usize>>> = Vec::new();
    let mut prim_idx = 0usize;

    for &vc in vcount.iter() {
        // Clamp the file-declared per-face vertex count to the index data still
        // available. A single `<vcount>` entry is attacker-controlled; an
        // inflated value both drives `Vec::with_capacity` into a multi-gigabyte
        // allocation and spins the inner loop billions of times (it doesn't
        // break on out-of-range indices) — a memory/CPU-amplification DoS.
        // Valid files stay within the data, so no real vertices are dropped.
        let remaining = prim_data.len().saturating_sub(prim_idx);
        let vc = (vc as usize).min(remaining / stride.max(1) + 1);
        let mut face = Vec::with_capacity(vc);
        let mut corner_uvs: Vec<[f64; 2]> = Vec::new();
        let mut ok = true;
        let mut past_the_vertices = false;
        for _ in 0..vc {
            let idx = prim_idx.saturating_add(vertex_offset);
            if idx < prim_data.len() {
                let vi = prim_data[idx] as usize;
                if vi < positions.len() {
                    face.push(vi);
                    // Extract texcoord for this corner.
                    if let Some((tc_offset, ref tc_data)) = tc_info {
                        let tc_idx = prim_idx.saturating_add(tc_offset);
                        if tc_idx < prim_data.len() {
                            let tci = prim_data[tc_idx] as usize;
                            if tci < tc_data.len() {
                                corner_uvs.push(tc_data[tci]);
                            } else {
                                lost.picture_corners += 1;
                            }
                        } else {
                            lost.picture_corners += 1;
                        }
                    }
                } else {
                    past_the_vertices = true;
                    ok = false;
                }
            } else {
                ok = false;
            }
            prim_idx = prim_idx.saturating_add(stride);
        }
        lost.faces += usize::from(past_the_vertices);
        if ok && face.len() >= 3 {
            faces.push(face);
            face_mat_syms.push(mat_symbol.clone());
            // Only include UV data if we successfully collected all corners.
            if tc_info.is_some() && corner_uvs.len() == vc {
                face_corner_uvs.push(corner_uvs);
            } else {
                face_corner_uvs.push(Vec::new());
            }
            // Polylist never has holes.
            face_holes.push(Vec::new());
        }
    }

    Some(RawFaces {
        faces,
        face_material_symbols: face_mat_syms,
        face_corner_uvs,
        face_holes,
    })
}

fn extract_polygons(
    polys: &dae_parser::Polygons,
    positions: &[Point3],
    mesh: &dae_parser::Mesh,
    uv_sources: &mut UvSources,
    lost: &mut Lost,
) -> Option<RawFaces> {
    let vertex_offset = find_vertex_offset(&polys.inputs)?;
    let stride = polys.inputs.stride;
    let mat_symbol = polys.material.clone().unwrap_or_default();

    // Optional TEXCOORD source.
    let tc_info = find_texcoord_source(&polys.inputs, mesh, uv_sources);

    let mut faces = Vec::new();
    let mut face_mat_syms = Vec::new();
    let mut face_corner_uvs: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut face_holes: Vec<Vec<Vec<usize>>> = Vec::new();

    // polys.data is PolygonGeom which Derefs to Vec<PolygonHole>.
    // Each PolygonHole has:
    //   .verts: Box<[u32]>        — outer loop index data
    //   .hole: Vec<Box<[u32]>>   — inner hole loops (one per <h> element)
    for poly_hole in polys.data.iter() {
        let prim = &poly_hole.verts;
        let mut face = Vec::new();
        let mut corner_uvs: Vec<[f64; 2]> = Vec::new();
        let mut ok = true;
        let num_verts = prim.len() / stride;
        for v in 0..num_verts {
            let base = v * stride;
            let idx = base + vertex_offset;
            if idx < prim.len() {
                let vi = prim[idx] as usize;
                if vi < positions.len() {
                    face.push(vi);
                    // Extract texcoord for this corner.
                    if let Some((tc_offset, ref tc_data)) = tc_info {
                        let tc_idx = base.saturating_add(tc_offset);
                        if tc_idx < prim.len() {
                            let tci = prim[tc_idx] as usize;
                            if tci < tc_data.len() {
                                corner_uvs.push(tc_data[tci]);
                            } else {
                                lost.picture_corners += 1;
                            }
                        } else {
                            lost.picture_corners += 1;
                        }
                    }
                } else {
                    lost.faces += 1;
                    ok = false;
                    break;
                }
            }
        }
        if ok && face.len() >= 3 {
            // Only include UV data if we successfully collected all corners.
            if tc_info.is_some() && corner_uvs.len() == face.len() {
                face_corner_uvs.push(corner_uvs);
            } else {
                face_corner_uvs.push(Vec::new());
            }
            faces.push(face);
            face_mat_syms.push(mat_symbol.clone());

            // Read inner hole loops from <h> elements. Each <h> is a flat
            // index array with the same stride as the outer loop; we only
            // extract vertex indices (holes carry no per-corner UVs in the
            // recipe). Skip a hole loop that resolves to fewer than 3 valid
            // vertex indices.
            let mut this_face_holes: Vec<Vec<usize>> = Vec::new();
            for hole_data in &poly_hole.hole {
                let hole_num_verts = hole_data.len() / stride;
                let mut hole_loop: Vec<usize> = Vec::with_capacity(hole_num_verts);
                let mut hole_ok = true;
                for v in 0..hole_num_verts {
                    let base = v * stride;
                    let idx = base + vertex_offset;
                    if idx < hole_data.len() {
                        let vi = hole_data[idx] as usize;
                        if vi < positions.len() {
                            hole_loop.push(vi);
                        } else {
                            lost.holes += 1;
                            hole_ok = false;
                            break;
                        }
                    } else {
                        hole_ok = false;
                        break;
                    }
                }
                if hole_ok && hole_loop.len() >= 3 {
                    this_face_holes.push(hole_loop);
                }
                // Holes with < 3 valid indices are silently skipped (degenerate).
            }
            face_holes.push(this_face_holes);
        }
    }

    Some(RawFaces {
        faces,
        face_material_symbols: face_mat_syms,
        face_corner_uvs,
        face_holes,
    })
}

// ── Library nodes ─────────────────────────────────────────────────────────────

/// Returns the library-node ids in document order alongside the id → Node
/// map. The ordered list drives def building so imported defs (and their
/// split warnings) come out in the order the nodes appear in the file rather
/// than in randomized `HashMap` iteration order.
///
/// A node nested inside a library node can be placed by name too; it gets a
/// definition only when an `<instance_node>` asks for it.
fn build_lib_node_map<'d>(
    doc: &'d DaeDoc,
    warnings: &mut SplitWarnings,
) -> (Vec<String>, HashMap<String, &'d Node>) {
    let mut order = Vec::new();
    let mut map = HashMap::new();
    for lib_elem in &doc.library {
        let Some(lib) = dae_parser::Node::extract_element(lib_elem) else {
            continue;
        };
        for node in &lib.items {
            if let Some(id) = &node.id {
                if map.insert(id.clone(), node).is_none() {
                    order.push(id.clone());
                } else {
                    warnings.duplicate_ids.insert(id.clone());
                }
            }
        }
    }

    let placed = placed_node_ids(doc);
    let mut open: Vec<&Node> = Vec::new();
    for lib_elem in &doc.library {
        if let Some(lib) = dae_parser::Node::extract_element(lib_elem) {
            open.extend(lib.items.iter().rev().flat_map(|n| n.children.iter().rev()));
        }
    }
    while let Some(node) = open.pop() {
        if let Some(id) = &node.id
            && placed.contains(id.as_str())
            && !map.contains_key(id)
        {
            map.insert(id.clone(), node);
            order.push(id.clone());
        }
        open.extend(node.children.iter().rev());
    }
    (order, map)
}

/// The visual scene to bring in, and whether the file named it. A file with
/// no `<scene>` element still has its first visual scene brought in.
fn scene_of(doc: &DaeDoc) -> (Option<&VisualScene>, bool) {
    if let Some(vs) = doc.get_visual_scene() {
        return (Some(vs), true);
    }
    let first = doc
        .library
        .iter()
        .filter_map(VisualScene::extract_element)
        .flat_map(|lib| &lib.items)
        .next();
    (first, false)
}

/// Ids that two materials, effects or images share.
fn note_duplicate_ids(doc: &DaeDoc, warnings: &mut SplitWarnings) {
    let (mut materials, mut effects, mut images) = (HashSet::new(), HashSet::new(), HashSet::new());
    for elem in &doc.library {
        if let Some(lib) = dae_parser::Material::extract_element(elem) {
            for id in lib.items.iter().filter_map(|m| m.id.as_ref()) {
                if !materials.insert(id.as_str()) {
                    warnings.duplicate_ids.insert(id.clone());
                }
            }
        }
        if let Some(lib) = dae_parser::Effect::extract_element(elem) {
            for item in &lib.items {
                if !effects.insert(item.id.as_str()) {
                    warnings.duplicate_ids.insert(item.id.clone());
                }
            }
        }
        if let Some(lib) = dae_parser::Image::extract_element(elem) {
            for id in lib.items.iter().filter_map(|m| m.id.as_ref()) {
                if !images.insert(id.as_str()) {
                    warnings.duplicate_ids.insert(id.clone());
                }
            }
        }
    }
}

/// Every node id an `<instance_node>` inside the library names.
fn nested_node_ids(doc: &DaeDoc) -> HashSet<&str> {
    let mut open: Vec<&Node> = Vec::new();
    for lib_elem in &doc.library {
        if let Some(lib) = dae_parser::Node::extract_element(lib_elem) {
            open.extend(lib.items.iter());
        }
    }
    let mut placed = HashSet::new();
    while let Some(node) = open.pop() {
        placed.extend(node.instance_node.iter().map(|i| url_as_str(&i.url)));
        open.extend(node.children.iter());
    }
    placed
}

/// Turn each placement's library position into its definition's index.
fn renumber_instances(roots: &mut [ImportNode], def_index: &[usize]) {
    let mut open: Vec<&mut ImportNode> = roots.iter_mut().collect();
    while let Some(node) = open.pop() {
        match node {
            ImportNode::Instance { def, .. } => *def = def_index[*def],
            ImportNode::Group { children, .. } => open.extend(children.iter_mut()),
            ImportNode::Mesh(_) => {}
        }
    }
}

/// The id of every node in the visual scene.
fn scene_node_ids(doc: &DaeDoc) -> HashSet<String> {
    let mut open: Vec<&Node> = scene_of(doc)
        .0
        .map(|vs| vs.nodes.iter().collect())
        .unwrap_or_default();
    let mut ids = HashSet::new();
    while let Some(node) = open.pop() {
        ids.extend(node.id.clone());
        open.extend(node.children.iter());
    }
    ids
}

/// Every node id an `<instance_node>` anywhere in the file names.
fn placed_node_ids(doc: &DaeDoc) -> HashSet<&str> {
    let mut open: Vec<&Node> = Vec::new();
    for lib_elem in &doc.library {
        if let Some(lib) = dae_parser::Node::extract_element(lib_elem) {
            open.extend(lib.items.iter());
        }
    }
    if let Some(vs) = scene_of(doc).0 {
        open.extend(vs.nodes.iter());
    }
    let mut placed = HashSet::new();
    while let Some(node) = open.pop() {
        placed.extend(node.instance_node.iter().map(|i| url_as_str(&i.url)));
        open.extend(node.children.iter());
    }
    placed
}

// ── Non-manifold split (shared by world meshes and def meshes) ───────────────

/// Cap on individual non-manifold split warnings: a badly damaged model can
/// hold hundreds of such meshes, and a wall of near-identical strings helps
/// nobody. Past the cap the remainder aggregates into one line (mirrors
/// skp-import's desync aggregation).
const SPLIT_DETAIL_CAP: usize = 8;

/// The most holes one face may have for overlaps among them to be settled.
/// Settling costs about the cube of the count; a face past this is left as it
/// is, and reported.
const MAX_HOLES_TO_SETTLE: usize = 512;

/// Non-manifold split warnings, deduplicated by COLLADA geometry id: the same
/// geometry heals (and splits) once per placement — per `<instance_geometry>`
/// node, and again wherever a nested `<instance_node>` flattens it into
/// another def — and must not say so N times. Keying on the geometry id
/// rather than the message text matters because display names need not be
/// unique: a DISTINCT geometry whose name and piece count happen to collide
/// still gets its own mandated loud report (rule 4).
#[derive(Default)]
struct SplitWarnings {
    /// Geometry ids that have already produced a split warning.
    warned_geoms: HashSet<String>,
    messages: Vec<String>,
    /// Geometry ids already reported as left out whole.
    warned_vanished: HashSet<String>,
    /// Reports of geometries the heal pass left nothing of.
    vanished_messages: Vec<String>,
    /// Geometry ids already reported for a face drawn twice as one outline.
    warned_rings: HashSet<String>,
    /// Reports of faces removed as one outline drawn twice (same wording as
    /// the `.skp` import).
    rings_messages: Vec<String>,
    /// Geometry ids already reported for a hole reaching outside its face.
    warned_stray_holes: HashSet<String>,
    /// Geometry ids already reported for overlapping holes.
    warned_overlaps: HashSet<String>,
    /// Geometry ids already reported for a face with too many holes to check.
    warned_unchecked: HashSet<String>,
    /// Reports of those holes.
    stray_hole_messages: Vec<String>,
    /// Component placements left out for a pose nothing can use.
    lost_placements: LostPlacements,
    /// The unit, when the file's was unusable.
    messages_unit: Vec<String>,
    /// Ids of the library nodes that can be placed.
    library_ids: HashSet<String>,
    /// Ids of the visual scene's own nodes.
    scene_ids: HashSet<String>,
    /// Scene nodes an `<instance_node>` asked to have placed again.
    unrepeated: BTreeSet<String>,
    /// Nodes with a `<lookat>` or `<skew>`, which are not applied.
    unapplied: BTreeSet<String>,
    /// Library parts that place themselves.
    self_placing: BTreeSet<String>,
    /// Ids two elements of one kind share.
    duplicate_ids: BTreeSet<String>,
    /// Materials made gray for want of anything readable.
    grey: Vec<String>,
    /// Materials whose see-through picture was not used.
    solid: Vec<String>,
    /// Geometry ids already reported for a picture that could not be placed.
    warned_pictures: HashSet<String>,
    /// Geometry ids already looked at for what they lose.
    seen_geoms: HashSet<String>,
    /// Faces too small to build, per geometry id already reported.
    warned_tiny: HashSet<String>,
    /// Geometry ids already reported for faces left apart from points on
    /// their edges.
    warned_not_joined: HashSet<String>,
    /// Per geometry: what it holds that did not come in.
    lost_messages: Vec<String>,
    lines: usize,
    /// Referenced names that lead nowhere, and controllers, sorted.
    missing: BTreeSet<String>,
    not_meshes: BTreeSet<String>,
    controllers: BTreeSet<String>,
}

impl SplitWarnings {
    /// Report what a placed geometry holds that does not come in, once per
    /// geometry id.
    fn note_geometry(&mut self, geom_id: &str, geom: &RawGeometry) {
        if !self.seen_geoms.insert(geom_id.to_string()) {
            return;
        }
        let Lost {
            faces,
            holes,
            lines,
            picture_corners,
            not_a_mesh,
        } = geom.lost;
        let name = &geom.name;
        self.lines = self.lines.saturating_add(lines);
        if not_a_mesh {
            self.not_meshes.insert(name.clone());
        }
        if faces > 0 {
            self.lost_messages.push(format!(
                "'{name}' had {faces} face{} naming points the file does not hold; {} left out",
                if faces == 1 { "" } else { "s" },
                if faces == 1 { "it was" } else { "they were" },
            ));
        }
        if holes > 0 {
            self.lost_messages.push(format!(
                "'{name}' had {holes} hole{} naming points the file does not hold; {} left \
                 out, so the face is solid there",
                if holes == 1 { "" } else { "s" },
                if holes == 1 { "it was" } else { "they were" },
            ));
        }
        if picture_corners > 0 {
            self.lost_messages.push(format!(
                "'{name}' had {picture_corners} corner{} naming picture positions the file does \
                 not hold; the picture is placed by default on the face{} concerned",
                if picture_corners == 1 { "" } else { "s" },
                if picture_corners == 1 { "" } else { "s" },
            ));
        }
    }

    /// Report faces whose picture placement cannot be reproduced, once per
    /// geometry id.
    fn note_unmapped_pictures(&mut self, geom_id: &str, name: &str, faces: usize) {
        if faces == 0 || !self.warned_pictures.insert(geom_id.to_string()) {
            return;
        }
        self.lost_messages.push(format!(
            "'{name}' had {faces} face{} with a stretched or warped picture Hew cannot reproduce; \
             the picture is placed by default there",
            if faces == 1 { "" } else { "s" },
        ));
    }

    /// Report the faces the heal pass dropped for having no area to speak of,
    /// once per geometry id.
    fn note_tiny_faces(&mut self, geom_id: &str, name: &str, dropped: usize) {
        if dropped == 0 || !self.warned_tiny.insert(geom_id.to_string()) {
            return;
        }
        self.lost_messages.push(format!(
            "'{name}' had {dropped} face{} too small to build; {} left out",
            if dropped == 1 { "" } else { "s" },
            if dropped == 1 { "it was" } else { "they were" },
        ));
    }

    /// Report the `n` faces the heal left apart from points along their
    /// edges, the mesh having too many such points to join them all.
    fn note_not_joined(&mut self, geom_id: &str, name: &str, n: usize) {
        if n == 0 || !self.warned_not_joined.insert(geom_id.to_string()) {
            return;
        }
        let mesh = if name.is_empty() {
            "unnamed mesh"
        } else {
            name
        };
        self.lost_messages.push(if n == 1 {
            format!(
                "'{mesh}' had 1 face that was not joined to every point along its edges \
                 because there are too many of them, so the shape may have gaps there"
            )
        } else {
            format!(
                "'{mesh}' had {n} faces that were not joined to every point along their \
                 edges because there are too many of them, so the shape may have gaps there"
            )
        });
    }

    /// Settle faces whose holes overlap, which would otherwise cost the whole
    /// mesh: a hole drawn twice keeps one copy, any other overlap leaves the
    /// face out. The same treatment, and words, as the `.skp` import.
    #[allow(clippy::too_many_arguments)]
    fn settle_overlapping_holes(
        &mut self,
        geom_id: &str,
        name: &str,
        positions: &[Point3],
        faces: &mut Vec<Vec<usize>>,
        face_materials: &mut Vec<u32>,
        corner_uvs: &mut Vec<Vec<[f64; 2]>>,
        face_holes: &mut Vec<Vec<Vec<usize>>>,
    ) -> bool {
        let (out, unchecked) = mesh_heal::holes::resolve_overlapping_holes_up_to(
            positions,
            faces,
            face_holes,
            MAX_HOLES_TO_SETTLE,
        );
        let mesh = if name.is_empty() {
            "unnamed mesh"
        } else {
            name
        };
        if unchecked > 0 && self.warned_unchecked.insert(geom_id.to_string()) {
            self.lost_messages.push(format!(
                "'{mesh}' had {unchecked} face{} with more than {MAX_HOLES_TO_SETTLE} holes, \
                 which were not checked for holes that overlap",
                if unchecked == 1 { "" } else { "s" },
            ));
        }
        if out.is_empty() {
            return false;
        }
        for &i in out.faces_left_out.iter().rev() {
            faces.remove(i);
            face_materials.remove(i);
            corner_uvs.remove(i);
            face_holes.remove(i);
        }
        if self.warned_overlaps.insert(geom_id.to_string()) {
            let n = out.duplicates_dropped;
            if n > 0 {
                self.lost_messages.push(format!(
                    "'{mesh}' had {n} hole{} drawn twice, a hair apart, in the same face; \
                     the extra cop{} left out",
                    if n == 1 { "" } else { "s" },
                    if n == 1 { "y was" } else { "ies were" },
                ));
            }
            let n = out.faces_left_out.len();
            if n > 0 {
                self.lost_messages.push(format!(
                    "'{mesh}' had {n} face{} whose holes overlap each other; {} left out, \
                     so the shape may be open there",
                    if n == 1 { "" } else { "s" },
                    if n == 1 { "it was" } else { "they were" },
                ));
            }
        }
        true
    }

    /// Everything left out that is reported in a line per geometry or kind.
    fn left_out_messages(&mut self) -> Vec<String> {
        let mut out = std::mem::take(&mut self.lost_messages);
        if out.len() > SPLIT_DETAIL_CAP {
            let extra = out.len() - SPLIT_DETAIL_CAP;
            out.truncate(SPLIT_DETAIL_CAP);
            out.push(format!("{extra} more notes like these were not listed"));
        }
        if self.lines > 0 {
            out.push(format!(
                "{} line{} not part of any face {} left out",
                self.lines,
                if self.lines == 1 { "" } else { "s" },
                if self.lines == 1 { "was" } else { "were" },
            ));
        }
        let some = |set: &BTreeSet<String>| {
            let quoted: Vec<String> = set.iter().take(3).map(|n| format!("'{n}'")).collect();
            let mut names = quoted.join(", ");
            if set.len() > 3 {
                names.push_str(", ...");
            }
            names
        };
        if !self.missing.is_empty() {
            out.push(format!(
                "parts the file refers to but does not hold were left out: {}",
                some(&self.missing)
            ));
        }
        if !self.unrepeated.is_empty() {
            out.push(format!(
                "repeats of parts of the scene itself were left out: {}; only parts in the \
                 file's component library can be placed again",
                some(&self.unrepeated)
            ));
        }
        if !self.not_meshes.is_empty() {
            out.push(format!(
                "shapes that are not meshes (curves or hulls) were left out: {}",
                some(&self.not_meshes)
            ));
        }
        if !self.controllers.is_empty() {
            out.push(format!(
                "rigged or morphed meshes were left out: {}; export them with the pose \
                 applied to bring them in",
                some(&self.controllers)
            ));
        }
        if !self.unapplied.is_empty() {
            out.push(format!(
                "skew and look-at transforms were not applied: {}",
                some(&self.unapplied)
            ));
        }
        if !self.self_placing.is_empty() {
            out.push(format!(
                "parts that place themselves were placed once: {}",
                some(&self.self_placing)
            ));
        }
        if !self.duplicate_ids.is_empty() {
            out.push(format!(
                "the file gives one id to more than one thing: {}; only one of each was used",
                some(&self.duplicate_ids)
            ));
        }
        let listed = |names: &[String]| {
            let set: BTreeSet<String> = names.iter().cloned().collect();
            some(&set)
        };
        if !self.grey.is_empty() {
            out.push(format!(
                "materials that could not be read were made gray: {}",
                listed(&self.grey)
            ));
        }
        if !self.solid.is_empty() {
            out.push(format!(
                "see-through pictures Hew cannot use were left out, so these materials are \
                 solid: {}",
                listed(&self.solid)
            ));
        }
        out
    }

    /// Record an `<instance_node>` naming a node that cannot be placed.
    fn note_unplaceable(&mut self, id: &str) {
        if self.scene_ids.contains(id) {
            self.unrepeated.insert(id.to_string());
        } else {
            self.missing.insert(id.to_string());
        }
    }

    /// Report what a node asks for that Hew does not do.
    fn note_node(&mut self, node: &Node) {
        let unapplied = node.transforms.iter().any(|t| {
            matches!(
                t,
                dae_parser::Transform::LookAt(_) | dae_parser::Transform::Skew(_)
            )
        });
        if unapplied {
            let name = node
                .name
                .as_deref()
                .and_then(|n| decode_meta(n).name)
                .or_else(|| node.id.clone())
                .unwrap_or_else(|| "unnamed part".to_string());
            self.unapplied.insert(name);
        }
        for c in &node.instance_controller {
            self.controllers.insert(url_as_str(&c.url).to_string());
        }
    }
    /// Report the holes left out for reaching outside their faces (rule 4),
    /// once per geometry id.
    fn note_stray_holes(&mut self, geom_id: &str, name: &str, dropped: usize) {
        if dropped == 0 || !self.warned_stray_holes.insert(geom_id.to_string()) {
            return;
        }
        let mesh = if name.is_empty() {
            "unnamed mesh"
        } else {
            name
        };
        self.stray_hole_messages.push(if dropped == 1 {
            format!(
                "'{mesh}' had 1 hole reaching outside its face; the hole was left out, \
                 so the face is solid there"
            )
        } else {
            format!(
                "'{mesh}' had {dropped} holes reaching outside their faces; the holes were \
                 left out, so the faces are solid there"
            )
        });
    }

    /// Report the faces the heal pass removed as one outline drawn twice
    /// (rule 4), once per geometry id, in the words the `.skp` import uses.
    fn note_rings_drawn_twice(
        &mut self,
        geom_id: &str,
        name: &str,
        twice: &mesh_heal::holes::RingsDrawnTwice,
    ) {
        if twice.is_empty() || !self.warned_rings.insert(geom_id.to_string()) {
            return;
        }
        let mesh = if name.is_empty() {
            "unnamed mesh"
        } else {
            name
        };
        if !twice.joined.is_empty() {
            let n = twice.joined.len();
            self.rings_messages.push(if n == 1 {
                format!(
                    "'{mesh}' had 1 face with one outline drawn twice, a hair apart, as both \
                     its outer edge and its hole; it covered nothing and was left out, and \
                     the faces on each side were joined"
                )
            } else {
                format!(
                    "'{mesh}' had {n} faces with one outline drawn twice, a hair apart, as \
                     both their outer edge and their hole; they covered nothing and were left \
                     out, and the faces on each side were joined"
                )
            });
        }
        if !twice.left_out.is_empty() {
            let n = twice.left_out.len();
            self.rings_messages.push(if n == 1 {
                format!(
                    "'{mesh}' had 1 face with one outline drawn twice, a hair apart, as both \
                     its outer edge and its hole; it was left out, so the shape may be open \
                     there"
                )
            } else {
                format!(
                    "'{mesh}' had {n} faces with one outline drawn twice, a hair apart, as \
                     both their outer edge and their hole; they were left out, so the shape \
                     may be open there"
                )
            });
        }
    }

    /// Report a geometry whose faces the heal pass all removed (rule 4),
    /// once per geometry id.
    fn note_vanished(&mut self, geom_id: &str, node: &Node) {
        if !self.warned_vanished.insert(geom_id.to_string()) {
            return;
        }
        let name = node
            .name
            .as_deref()
            .and_then(|n| decode_meta(n).name)
            .or_else(|| node.id.clone())
            .unwrap_or_else(|| geom_id.to_string());
        self.vanished_messages.push(format!(
            "'{}' was left out because none of its faces could be built",
            if name.is_empty() {
                "unnamed mesh"
            } else {
                &name
            },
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

fn cap_stray_hole_warnings(warnings: &mut Vec<String>) {
    if warnings.len() > SPLIT_DETAIL_CAP {
        let extra = warnings.len() - SPLIT_DETAIL_CAP;
        warnings.truncate(SPLIT_DETAIL_CAP);
        warnings.push(format!(
            "{extra} more mesh{} had holes reaching outside their faces left out",
            if extra == 1 { "" } else { "es" },
        ));
    }
}

/// Healed (or split-piece) parallel arrays -> a `MeshRecipe`, fitting the
/// per-face affine UV frames from the corner UVs.
#[allow(clippy::too_many_arguments)]
fn recipe_from_arrays(
    name: String,
    positions: Vec<Point3>,
    faces: Vec<Vec<usize>>,
    face_materials: Vec<u32>,
    corner_uvs: Vec<Vec<[f64; 2]>>,
    face_holes: Vec<Vec<Vec<usize>>>,
    tags: Vec<Vec<String>>,
    unmapped: &mut usize,
) -> MeshRecipe {
    let face_uv_frames: Vec<Option<UvFrame>> = faces
        .iter()
        .zip(corner_uvs.iter())
        .map(|(face, uvs)| {
            if uvs.len() == face.len() && uvs.len() >= 3 {
                let corner_pos: Vec<Point3> = face.iter().map(|&vi| positions[vi]).collect();
                let frame = fit_uv_frame(&corner_pos, uvs);
                // One position for every corner is no placement at all.
                if frame.is_none() && uvs.iter().any(|uv| *uv != uvs[0]) {
                    *unmapped += 1;
                }
                frame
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
        base_material: kernel::NO_MATERIAL,
        tags,
        extra: Default::default(),
    }
}

/// How many faces of `raw` with no material have corner UVs that no
/// placement fits.
fn unbound_unmappable(raw: &RawMesh, face_mats: &[u32]) -> usize {
    raw.faces
        .iter()
        .zip(&raw.face_corner_uvs)
        .zip(face_mats)
        .filter(|((face, uvs), m)| {
            **m == kernel::NO_MATERIAL
                && uvs.len() == face.len()
                && uvs.len() >= 3
                && uvs.iter().any(|uv| *uv != uvs[0])
                && {
                    let corners: Vec<Point3> = face.iter().map(|&v| raw.positions[v]).collect();
                    fit_uv_frame(&corners, uvs).is_none()
                }
        })
        .count()
}

/// Heal one mesh under the transform baked into it. A mirroring transform
/// leaves every loop winding about its face's back, so the faces are turned
/// over first and their fronts stay fronts.
///
/// A face whose material names no picture hands over no corner UVs: they
/// place nothing, and would keep coplanar faces from merging.
fn heal_placed(raw: &RawMesh, face_mats: &[u32], textured: &[bool], bake: &Transform) -> Healed {
    let uvs: Vec<Vec<[f64; 2]>> = raw
        .face_corner_uvs
        .iter()
        .zip(face_mats)
        .map(|(uvs, &m)| {
            if textured.get(m as usize) == Some(&true) {
                uvs.clone()
            } else {
                Vec::new()
            }
        })
        .collect();
    let turned = (bake.determinant() < 0.0)
        .then(|| mesh_heal::reverse_winding(&raw.faces, &uvs, &raw.face_holes));
    let (faces, uvs, holes) = match &turned {
        Some((faces, uvs, holes)) => (faces, uvs, holes),
        None => (&raw.faces, &uvs, &raw.face_holes),
    };
    heal_mesh_noted(
        &raw.positions,
        faces,
        face_mats,
        uvs,
        holes,
        bake,
        &HealOptions {
            merge_plane_tol: Some(kernel::tol::PLANE_DIST),
            ..Default::default()
        },
    )
}

/// Healed arrays -> one or more `MeshRecipe`s. Usually one. A NON-MANIFOLD
/// mesh (which `from_polygons` would reject whole) is decomposed by
/// [`mesh_heal::split::split_non_manifold`] into several open-shell recipes —
/// loudly (a warning names the mesh and the piece count), never silently
/// (rule 4) — the same contract as skp-import. The warning is deduplicated by
/// `geom_id` (see [`SplitWarnings`]): geometry instanced N times heals (and
/// splits) once per placement and must not say so N times.
#[allow(clippy::too_many_arguments)]
fn recipes_from_healed(
    name: String,
    geom_id: &str,
    positions: Vec<Point3>,
    faces: Vec<Vec<usize>>,
    mut face_materials: Vec<u32>,
    mut corner_uvs: Vec<Vec<[f64; 2]>>,
    mut face_holes: Vec<Vec<Vec<usize>>>,
    tags: Vec<Vec<String>>,
    warnings: &mut SplitWarnings,
) -> Vec<MeshRecipe> {
    let mut faces = faces;
    // A hole reaching outside its face builds, but the saved document does
    // not reopen: the hole goes, the face stays.
    let stray = mesh_heal::holes::drop_holes_leaving_faces(&positions, &faces, &mut face_holes);
    warnings.note_stray_holes(geom_id, &name, stray);
    let overlapped = warnings.settle_overlapping_holes(
        geom_id,
        &name,
        &positions,
        &mut faces,
        &mut face_materials,
        &mut corner_uvs,
        &mut face_holes,
    );
    let (positions, faces, face_holes) = if stray > 0 || overlapped {
        mesh_heal::compact_unused(&positions, &faces, &face_holes)
    } else {
        (positions, faces, face_holes)
    };
    // Every face left out for its holes: the hole report has said so, and an
    // empty recipe would only be counted again as a skipped object.
    if faces.is_empty() {
        return Vec::new();
    }

    if let Some(pieces) = mesh_heal::split::split_non_manifold(
        &positions,
        &faces,
        &face_materials,
        &corner_uvs,
        &face_holes,
    ) {
        // One loud report per source geometry, keyed by id — never suppressed
        // by another geometry's identical message text.
        if warnings.warned_geoms.insert(geom_id.to_string()) {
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
        // A piece that closes on its own faces outward, as a whole mesh that
        // closes does: the heal could not see it closed before the cut.
        let mut unmapped = 0;
        let recipes = mesh_heal::split::orient_pieces_outward(pieces)
            .into_iter()
            .map(|piece| {
                recipe_from_arrays(
                    name.clone(),
                    piece.positions,
                    piece.faces,
                    piece.face_materials,
                    piece.face_corner_uvs,
                    piece.face_holes,
                    tags.clone(),
                    &mut unmapped,
                )
            })
            .collect();
        warnings.note_unmapped_pictures(geom_id, &name, unmapped);
        return recipes;
    }

    let mut unmapped = 0;
    let recipe = recipe_from_arrays(
        name.clone(),
        positions,
        faces,
        face_materials,
        corner_uvs,
        face_holes,
        tags,
        &mut unmapped,
    );
    warnings.note_unmapped_pictures(geom_id, &name, unmapped);
    vec![recipe]
}

// ── Visual scene walker ───────────────────────────────────────────────────────

/// Everything the walk builds with, and what is left of the budget.
struct Builder<'a> {
    geom_map: &'a HashMap<String, RawGeometry>,
    id_to_dense: &'a HashMap<String, u32>,
    /// Whether each material, by dense index, names a picture, found or not.
    textured: &'a [bool],
    lib_nodes: &'a HashMap<String, &'a Node>,
    lib_order: &'a [String],
    lib_pos: HashMap<&'a str, usize>,
    /// Definitions by library position; `None` is not built yet.
    defs: Vec<Option<Def>>,
    /// What one copy of a library node holds, counted as asked for.
    costs: HashMap<&'a str, Cost>,
    /// Library nodes holding no geometry that have been walked once.
    walked_empty: HashSet<&'a str>,
    /// Library nodes walked to the end once: every geometry under them has
    /// been used.
    walked: HashSet<&'a str>,
    /// Geometries built at least once.
    used_geometry: HashSet<String>,
    steps_left: usize,
    triangles_left: u64,
    placements_left: usize,
    /// Copies the model is short of.
    missing: Missing,
    /// The walk budget ran out on a part whose copies were never counted.
    uncounted: bool,
    far: FarPieces,
    unit_meter: f64,
    world_tf: Transform,
    warnings: SplitWarnings,
}

/// One built library node.
struct Def {
    /// `None` when nothing of it was built.
    recipe: Option<kernel::DefRecipe>,
    /// Meshes one placement shows.
    leaves: usize,
    triangles: u64,
    /// What did not fit; every placement is short of it.
    missing: Missing,
    bounds: Option<Bounds>,
}

/// What one copy of a library node holds, everything it places included.
#[derive(Clone, Copy)]
struct Cost {
    total: Missing,
    /// Triangles of the smallest single copy in it.
    smallest: u64,
}

fn walk_visual_scene(vs: &VisualScene, builder: &mut Builder<'_>) -> Vec<ImportNode> {
    let mut roots = Vec::new();
    for node in &vs.nodes {
        // Root node accumulation: pure COLLADA-unit transform (no world_tf yet).
        let acc = compose_node_local(node);
        if let Some(import_node) = convert_node(node, &acc, builder) {
            roots.push(import_node);
        }
    }
    roots
}

fn dae_to_kernel_transform(t: &dae_parser::Transform) -> Transform {
    match t {
        dae_parser::Transform::Matrix(m) => {
            // COLLADA <matrix> is ROW-MAJOR 4×4:
            //   c[0..4]  = row 0: [m00, m01, m02, tx]
            //   c[4..8]  = row 1: [m10, m11, m12, ty]
            //   c[8..12] = row 2: [m20, m21, m22, tz]
            //   c[12..16]= row 3: [0,   0,   0,   1 ] (ignored)
            // from_affine expects the same row-major 3×4 layout, so pass
            // the first 12 elements straight through.
            let c = &m.0;
            Transform::from_affine(&[
                c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7], c[8], c[9], c[10], c[11],
            ])
        }
        dae_parser::Transform::Translate(tr) => {
            let t = &tr.0;
            Transform::translation(Vec3::new(t[0], t[1], t[2]))
        }
        dae_parser::Transform::Scale(s) => {
            let v = &s.0;
            Transform::scale(Vec3::new(v[0], v[1], v[2]))
        }
        dae_parser::Transform::Rotate(r) => {
            let v = &r.0;
            // [axis_x, axis_y, axis_z, angle_degrees]
            let axis = Vec3::new(v[0], v[1], v[2]);
            let angle_deg = v[3];
            let angle_rad = angle_deg.to_radians();
            Transform::rotation(axis, angle_rad).unwrap_or(Transform::IDENTITY)
        }
        dae_parser::Transform::LookAt(_) | dae_parser::Transform::Skew(_) => {
            Transform::IDENTITY // not supported for solid geometry
        }
    }
}

/// Convert one COLLADA `Node` to an `ImportNode`.
///
/// `acc` is the accumulated COLLADA-unit transform from the root down to this
/// node (no `world_tf` baked in yet). `world_tf` is applied only when
/// producing final positions (world meshes) or instance poses.
///
/// Transform composition rules (kernel: `a.then(&b)` = apply a first, then b):
///   - child accumulation: `child_local.then(&acc)` → child-local is innermost,
///     parent accumulation is outermost → `acc(child_local(p))`.
///   - world mesh bake:    `acc.then(&world_tf)`     → COLLADA units first, unit-scale last.
///   - instance pose:      `acc.then(&world_tf)`     → same; def geometry stays raw (inches).
///
/// The hierarchy is walked on an explicit stack of open nodes rather than by
/// recursion, so a file nested thousands of levels deep converts in memory
/// alone.
fn convert_node(
    node: &Node,
    acc: &Transform, // accumulated COLLADA-unit transform (no world_tf)
    builder: &mut Builder<'_>,
) -> Option<ImportNode> {
    let own = builder.own_nodes(node, acc);
    let mut stack = vec![OpenNode::new(node, *acc, own)];
    loop {
        let top = stack.last_mut().expect("a node is open");
        if let Some(child) = top.rest.next() {
            // Child accumulation: child-local is innermost (applied first to p),
            // parent acc is outermost (applied second).
            // child_acc(p) = acc(child_local(p)) = child_local.then(&acc)(p).
            let child_acc = compose_node_local(child).then(&top.acc);
            let own = builder.own_nodes(child, &child_acc);
            stack.push(OpenNode::new(child, child_acc, own));
            continue;
        }
        let done = stack.pop().expect("a node is open");
        let all: Vec<ImportNode> = done.own.into_iter().chain(done.children).collect();
        let result = match all.len() {
            0 => None,
            1 => Some(all.into_iter().next().unwrap()),
            _ => {
                // Wrap in a group. Decode HEWMETA/HEWTAG payload for real name + tags.
                let group_meta = done.node.name.as_deref().map(decode_meta);
                let name = group_meta
                    .as_ref()
                    .and_then(|m| m.name.clone())
                    .or_else(|| done.node.id.clone())
                    .unwrap_or_default();
                let tags = group_meta.map(|m| m.tags).unwrap_or_default();
                Some(ImportNode::Group {
                    name,
                    children: all,
                    tags,
                    hidden: false,
                    key: None,
                    locked: false,
                })
            }
        };
        match stack.last_mut() {
            Some(parent) => parent.children.extend(result),
            None => return result,
        }
    }
}

/// A node whose children are still being converted.
struct OpenNode<'n> {
    node: &'n Node,
    acc: Transform,
    /// This node's own meshes, then its instances.
    own: Vec<ImportNode>,
    rest: std::slice::Iter<'n, Node>,
    children: Vec<ImportNode>,
}

impl<'n> OpenNode<'n> {
    fn new(node: &'n Node, acc: Transform, own: Vec<ImportNode>) -> Self {
        Self {
            node,
            acc,
            own,
            rest: node.children.iter(),
            children: Vec::new(),
        }
    }
}

impl<'a> Builder<'a> {
    /// A node's own geometry and placed components: its world meshes, then
    /// its `<instance_node>` instances.
    fn own_nodes(&mut self, node: &Node, acc: &Transform) -> Vec<ImportNode> {
        // World transform = COLLADA-unit placement composed with unit/up-axis
        // correction.
        let world_bake = acc.then(&self.world_tf);

        // Collect geometry instances into direct mesh nodes.
        let mut mesh_nodes: Vec<ImportNode> = Vec::new();

        self.warnings.note_node(node);
        for ig in &node.instance_geometry {
            let geom_id = url_as_str(&ig.url);
            let geom_map = self.geom_map;
            let Some(geom) = geom_map.get(geom_id) else {
                self.warnings.missing.insert(geom_id.to_string());
                continue;
            };
            self.warnings.note_geometry(geom_id, geom);
            if geom.meshes.is_empty() {
                continue;
            }
            let unspent = self.triangles_left;
            if self.placements_left == 0 || !self.take_triangles(geom_id, geom.triangles) {
                self.missing.add(Missing {
                    copies: 1,
                    triangles: geom.triangles,
                });
                continue;
            }
            // World meshes: bake `acc.then(&world_tf)` into positions so they
            // land in meters, Z-up world space.
            let mut near = Vec::new();
            for recipe in self.place_geometry(node, ig, geom_id, geom, &world_bake) {
                if recipe.positions.iter().any(|&p| too_far(p, 1.0)) {
                    self.far.note(&recipe.name);
                } else {
                    near.push(recipe);
                }
            }
            // A copy can split into several pieces: it comes in whole or not.
            if near.len() > self.placements_left {
                self.triangles_left = unspent;
                self.missing.add(Missing {
                    copies: 1,
                    triangles: geom.triangles,
                });
                continue;
            }
            self.placements_left -= near.len();
            mesh_nodes.extend(near.into_iter().map(ImportNode::Mesh));
        }

        // Collect instance_node references → ImportNode::Instance.
        // Decode the placing node's name to get instance-level tags (the Ruby
        // script encodes the component instance's name + tags onto the node
        // that contains the <instance_node> reference).
        let inst_meta = node.name.as_deref().map(decode_meta);
        let inst_name = inst_meta.as_ref().and_then(|m| m.name.clone());
        let inst_tags = inst_meta.map(|m| m.tags).unwrap_or_default();
        let mut instance_nodes: Vec<ImportNode> = Vec::new();
        for inst_node in &node.instance_node {
            let node_ref_id = url_as_str(&inst_node.url);
            if !self.warnings.library_ids.contains(node_ref_id) {
                self.warnings.note_unplaceable(node_ref_id);
            }
            let Some(&pos) = self.lib_pos.get(node_ref_id) else {
                continue;
            };
            if self.defs[pos].is_none() {
                let def = self.build_def(pos);
                self.defs[pos] = Some(def);
            }
            let def = self.defs[pos].as_ref().expect("just built");
            let Some(recipe) = &def.recipe else {
                self.missing.add(def.missing);
                continue;
            };
            if !self.warnings.lost_placements.keeps(&world_bake) {
                continue;
            }
            if def.leaves > self.placements_left {
                self.missing.add(Missing {
                    copies: def.leaves as u64,
                    triangles: def.triangles,
                });
                self.missing.add(def.missing);
                continue;
            }
            if def.bounds.is_some_and(|b| b.placed_too_far(&world_bake)) {
                let name = inst_name.as_ref().or(recipe.name.as_ref());
                self.far.note(name.map_or(node_ref_id, String::as_str));
                continue;
            }
            self.placements_left -= def.leaves;
            self.missing.add(def.missing);
            // Pose = acc.then(&world_tf): def-local (raw COLLADA inches) → world meters.
            // The def geometry is built raw (IDENTITY), so the pose carries everything.
            instance_nodes.push(ImportNode::Instance {
                def: pos,
                pose: world_bake,
                // The placing node's decoded HEWMETA name is the instance's own
                // name (the Ruby exporter writes it there); None -> def name.
                name: inst_name.clone(),
                tags: inst_tags.clone(),
                hidden: false,
                key: None,
                material: None,
            });
        }

        mesh_nodes.into_iter().chain(instance_nodes).collect()
    }

    /// Spend the triangles of one more copy of a geometry. The first copy is
    /// always built; a further one only if it fits in what is left.
    fn take_triangles(&mut self, geom_id: &str, triangles: u64) -> bool {
        if self.used_geometry.contains(geom_id) {
            if triangles > self.triangles_left {
                return false;
            }
        } else {
            self.used_geometry.insert(geom_id.to_string());
        }
        self.triangles_left = self.triangles_left.saturating_sub(triangles);
        true
    }

    /// One copy of a geometry under `bake`, healed, as recipes. `node` names it.
    fn place_geometry(
        &mut self,
        node: &Node,
        ig: &dae_parser::Instance<Geometry>,
        geom_id: &str,
        geom: &RawGeometry,
        bake: &Transform,
    ) -> Vec<MeshRecipe> {
        // Build material symbol → dense index map from this instance's bind_material.
        let sym_to_dense = build_sym_to_dense(ig, self.id_to_dense);
        let mut out = Vec::new();
        for raw in &geom.meshes {
            let face_mats: Vec<u32> = raw
                .face_material_symbols
                .iter()
                .map(|sym| {
                    sym_to_dense
                        .get(sym)
                        .copied()
                        .unwrap_or(kernel::NO_MATERIAL)
                })
                .collect();

            let healed = heal_placed(raw, &face_mats, self.textured, bake);
            let (positions, faces, healed_mats, healed_uvs, healed_holes) = healed.mesh;
            let notes = healed.notes;

            // Decode HEWMETA/HEWTAG payload to recover real name + tags.
            let node_meta = node.name.as_deref().map(decode_meta);
            let name = node_meta
                .as_ref()
                .and_then(|m| m.name.clone())
                .or_else(|| node.id.clone())
                .unwrap_or_else(|| geom_id.to_string());
            self.warnings
                .note_rings_drawn_twice(geom_id, &name, &notes.rings_drawn_twice);
            self.warnings
                .note_tiny_faces(geom_id, &name, notes.dropped_degenerate);
            self.warnings
                .note_not_joined(geom_id, &name, notes.faces_not_joined);
            // A face with no material at all hands the heal no corner UVs
            // either; one whose UVs no placement fits is still reported.
            self.warnings.note_unmapped_pictures(
                geom_id,
                &name,
                unbound_unmappable(raw, &face_mats),
            );

            if faces.is_empty() {
                self.warnings.note_vanished(geom_id, node);
            } else {
                let tags = node_meta.map(|m| m.tags).unwrap_or_default();
                // Usually one recipe; a non-manifold mesh splits into several
                // open-shell recipes, recorded in `warnings`.
                out.extend(recipes_from_healed(
                    name,
                    geom_id,
                    positions,
                    faces,
                    healed_mats,
                    healed_uvs,
                    healed_holes,
                    tags,
                    &mut self.warnings,
                ));
            }
        }
        out
    }

    /// What one copy of library node `id` holds, counted without building
    /// it. A part that places itself, directly or in a ring, is counted once.
    fn cost(&mut self, id: &'a str) -> Cost {
        enum Step<'n> {
            Enter(&'n str),
            Exit(&'n str, Cost, Vec<&'n str>),
        }
        const NOTHING: Cost = Cost {
            total: Missing {
                copies: 0,
                triangles: 0,
            },
            smallest: u64::MAX,
        };
        let mut open: HashSet<&str> = HashSet::new();
        let mut steps = vec![Step::Enter(id)];
        while let Some(step) = steps.pop() {
            match step {
                Step::Enter(id) => {
                    if self.costs.contains_key(id) || !open.insert(id) {
                        continue;
                    }
                    let mut own = NOTHING;
                    let mut places = Vec::new();
                    let lib_nodes = self.lib_nodes;
                    let mut nodes: Vec<&Node> = lib_nodes.get(id).copied().into_iter().collect();
                    while let Some(node) = nodes.pop() {
                        self.steps_left = self.steps_left.saturating_sub(1);
                        if self.steps_left == 0 {
                            break;
                        }
                        for ig in &node.instance_geometry {
                            if let Some(geom) = self.geom_map.get(url_as_str(&ig.url))
                                && !geom.meshes.is_empty()
                            {
                                own.total.add(Missing {
                                    copies: 1,
                                    triangles: geom.triangles,
                                });
                                own.smallest = own.smallest.min(geom.triangles);
                            }
                        }
                        places.extend(node.instance_node.iter().map(|i| url_as_str(&i.url)));
                        nodes.extend(node.children.iter());
                    }
                    let targets: Vec<&'a str> = places
                        .iter()
                        .filter_map(|&p| lib_nodes.get_key_value(p))
                        .map(|(k, _)| k.as_str())
                        .collect();
                    steps.push(Step::Exit(id, own, targets.clone()));
                    steps.extend(targets.into_iter().map(Step::Enter));
                }
                Step::Exit(id, mut cost, places) => {
                    for place in places {
                        // Absent only for a part still open: a ring.
                        if let Some(c) = self.costs.get(place) {
                            cost.total.add(c.total);
                            cost.smallest = cost.smallest.min(c.smallest);
                        }
                    }
                    open.remove(id);
                    // A count the walk budget cut short is not kept.
                    if self.steps_left > 0 {
                        self.costs.insert(id, cost);
                    }
                }
            }
        }
        self.costs.get(id).copied().unwrap_or(NOTHING)
    }

    /// Build the definition of the library node at `pos` (def-local space).
    ///
    /// Def geometry is kept in raw COLLADA units (e.g. inches) because the
    /// Instance.pose = `acc.then(&world_tf)` already carries the full
    /// unit-scale + up-axis correction. Baking `world_tf` here would
    /// double-apply it.
    ///
    /// `acc` is the accumulated def-local (no `world_tf`) transform from the
    /// def's root down to `node` — mirrors `convert_node`'s `acc` for the
    /// visual-scene tree. It captures nested `<node>` placements (child
    /// transforms) and nested `<instance_node>` placements (components nested
    /// inside a component, e.g. a door handle inside a door) so their geometry
    /// lands correctly relative to the rest of the def. `DefRecipe` has no
    /// nested-`Instance` concept here, so a nested `<instance_node>` is
    /// flattened rather than represented as its own `ImportNode::Instance`.
    fn build_def(&mut self, pos: usize) -> Def {
        // The walk keeps its own stack of work rather than recursing, so a
        // definition nested (or chained through `<instance_node>`) thousands
        // of levels deep collects in memory alone. Work pops in the order a
        // recursive walk would visit it: a node's own geometry, then each
        // placed component, then each child.
        enum Work<'n> {
            /// Collect a node's geometry, then queue its placements and children.
            Visit(&'n Node, Transform),
            /// Place the component an `<instance_node>` names, under `acc`.
            Place(&'n str, Transform),
            /// Leave a component: it is no longer an ancestor of what follows.
            Leave(&'n str),
        }
        let lib_nodes = self.lib_nodes;
        let lib_order = self.lib_order;
        let own_id: &'a str = &lib_order[pos];
        let node: &'a Node = lib_nodes[own_id];
        let mut meshes: Vec<MeshRecipe> = Vec::new();
        let mut triangles = 0u64;
        let mut missing = Missing::default();
        // <instance_node> ids currently on the path from the root. A hostile or
        // broken .dae can make library nodes reference each other cyclically
        // (A → B → A); without this guard the walk never terminates. Legitimate
        // diamond reuse (two branches placing the same def) still works — an id
        // is only blocked while it is an ancestor of itself. Mirrors the skp
        // importer's own cycle guard.
        let mut visiting: HashSet<&str> = HashSet::new();
        // The library node being expanded, innermost last: a node naming
        // itself adds nothing but a second copy on top of the first.
        let mut path: Vec<&str> = vec![own_id];
        let mut work = vec![Work::Visit(node, compose_node_local(node))];
        while let Some(item) = work.pop() {
            let (node, acc) = match item {
                Work::Visit(node, acc) => (node, acc),
                Work::Place(id, acc) => {
                    let Some((id, &target)) = lib_nodes.get_key_value(id) else {
                        self.warnings.note_unplaceable(id);
                        continue;
                    };
                    let id: &'a str = id;
                    if visiting.contains(id) || path.last() == Some(&id) {
                        self.warnings.self_placing.insert(id.to_string());
                        continue;
                    }
                    let cost = self.cost(id);
                    // A part not walked yet may hold a geometry not used
                    // yet, which comes in whatever is left.
                    let none_fits = cost.total.copies > 0
                        && (meshes.len() >= self.placements_left
                            || (self.walked.contains(id) && cost.smallest > self.triangles_left));
                    if none_fits || self.steps_left == 0 {
                        // Cut short by the walk budget, what it holds is
                        // not known, so no count can name it.
                        if self.steps_left == 0 && !self.costs.contains_key(id) {
                            self.uncounted = true;
                        }
                        missing.add(cost.total);
                        continue;
                    }
                    // A part with no geometry says what it has to say once.
                    if cost.total.copies == 0 && !self.walked_empty.insert(id) {
                        continue;
                    }
                    visiting.insert(id);
                    path.push(id);
                    let target_acc = compose_node_local(target).then(&acc);
                    work.push(Work::Leave(id));
                    work.push(Work::Visit(target, target_acc));
                    continue;
                }
                Work::Leave(id) => {
                    visiting.remove(id);
                    self.walked.insert(id);
                    path.pop();
                    continue;
                }
            };
            self.steps_left = self.steps_left.saturating_sub(1);
            let acc = &acc;
            self.warnings.note_node(node);
            for ig in &node.instance_geometry {
                let geom_id = url_as_str(&ig.url);
                let geom_map = self.geom_map;
                let Some(geom) = geom_map.get(geom_id) else {
                    self.warnings.missing.insert(geom_id.to_string());
                    continue;
                };
                self.warnings.note_geometry(geom_id, geom);
                if geom.meshes.is_empty() {
                    continue;
                }
                let unspent = self.triangles_left;
                if meshes.len() >= self.placements_left
                    || !self.take_triangles(geom_id, geom.triangles)
                {
                    missing.add(Missing {
                        copies: 1,
                        triangles: geom.triangles,
                    });
                    continue;
                }
                // Def positions stay in COLLADA units (raw); `acc` carries
                // only this node's def-local placement, never `world_tf`.
                let mut near = Vec::new();
                for recipe in self.place_geometry(node, ig, geom_id, geom, acc) {
                    if recipe
                        .positions
                        .iter()
                        .any(|&p| too_far(p, self.unit_meter))
                    {
                        self.far.note(&recipe.name);
                    } else {
                        near.push(recipe);
                    }
                }
                // As in `own_nodes`: a copy comes in whole or not.
                if meshes.len() + near.len() > self.placements_left {
                    self.triangles_left = unspent;
                    missing.add(Missing {
                        copies: 1,
                        triangles: geom.triangles,
                    });
                    continue;
                }
                triangles = triangles.saturating_add(geom.triangles);
                // A non-manifold mesh splits into several open-shell recipes
                // under this ONE definition, so every placement keeps all its
                // pieces.
                meshes.append(&mut near);
            }

            // Children of the library node compose their own local transform
            // the same way `convert_node` does for the visual-scene tree
            // (child-local innermost, `acc` outermost). Pushed first so the
            // placements pop before them.
            for child in node.children.iter().rev() {
                work.push(Work::Visit(child, compose_node_local(child).then(acc)));
            }
            // Nested components: a def can place another def via
            // <instance_node> (e.g. a door handle nested inside a door).
            // Flatten the referenced def's meshes into this one, baking the
            // placement transform — the same element `convert_node` turns into
            // `ImportNode::Instance` in the visual-scene tree.
            for inst_node in node.instance_node.iter().rev() {
                work.push(Work::Place(url_as_str(&inst_node.url), *acc));
            }
        }

        let bounds = Bounds::of(meshes.iter().flat_map(|m| &m.positions));
        let leaves = meshes.len();
        // The library node's `name` attribute carries the friendly component
        // name (e.g. "Counter_Base"); fall back to its id.
        // Decode HEWMETA/HEWTAG payload if present to get the real display name.
        let recipe = (!meshes.is_empty()).then(|| {
            let name = node
                .name
                .as_deref()
                .map(decode_meta)
                .and_then(|m| m.name)
                .or_else(|| node.id.clone());
            kernel::DefRecipe::from_meshes(name, meshes)
        });
        Def {
            recipe,
            leaves,
            triangles,
            missing,
            bounds,
        }
    }
}

/// Compose just the local transforms of a node (without world_tf).
///
/// COLLADA spec: the first listed transform is outermost, i.e. the combined
/// matrix is `T0 · T1 · … · Tn` applied to a column vector (`T0` multiplied
/// last). With the kernel convention where `a.then(&b)` means "apply `a`
/// first, then `b`", outermost = applied last = rightmost in `.then()` chains.
/// We prepend each new transform so T0 ends up outermost:
///   - after T0: mat = T0
///   - after T1: mat = T1.then(&T0)  →  T0·T1·p  ✓
///   - after Tn: mat = Tn.then(&…).then(&T0)
fn compose_node_local(node: &Node) -> Transform {
    let mut mat = Transform::IDENTITY;
    for t in &node.transforms {
        let k = dae_to_kernel_transform(t);
        // Prepend: k is applied FIRST (innermost), current mat SECOND (outermost).
        mat = k.then(&mat);
    }
    mat
}

/// Build symbol → dense_index from an `Instance<Geometry>`.
fn build_sym_to_dense(
    ig: &dae_parser::Instance<Geometry>,
    id_to_dense: &HashMap<String, u32>,
) -> HashMap<String, u32> {
    let mut sym_map: HashMap<String, u32> = HashMap::new();
    for im in ig.instance_materials() {
        let mat_id = url_as_str(&im.target);
        if let Some(&dense) = id_to_dense.get(mat_id) {
            sym_map.insert(im.symbol.clone(), dense);
        }
    }
    sym_map
}
