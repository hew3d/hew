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

use std::collections::{HashMap, HashSet};

use dae_parser::{Document as DaeDoc, Geometry, Node, ParseLibrary, Source, VisualScene};
use kernel::{ImportNode, ImportScene, MeshRecipe, Point3, Transform, UvFrame, Vec3};

use crate::heal::{heal_mesh_reported, world_transform};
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

pub fn parse_dae(dae_bytes: &[u8], images: &ImageMap) -> Result<DaeScene, DaeError> {
    let doc = DaeDoc::try_from(dae_bytes).map_err(|e| DaeError::Parse(format!("{e:?}")))?;

    // User-visible conversion warnings (non-manifold splits — rule 4:
    // decomposition happens loudly, never silently).
    let mut warnings = SplitWarnings::default();

    // ── Asset: unit scale + up-axis ────────────────────────────────────────
    let unit_meter = doc.asset.unit.meter; // f32
    let up_axis = doc.asset.up_axis.to_str(); // "Y_UP" | "Z_UP" | "X_UP"
    let world_tf = world_transform(unit_meter, up_axis);

    // ── Materials ──────────────────────────────────────────────────────────
    let mat_table = build_material_table(&doc, images);
    let textures_missing = mat_table.textures_missing;
    let id_to_dense = &mat_table.id_to_dense;

    // ── Geometry map: geometry-id → parsed positions+faces ────────────────
    // (raw, before heal; heal is applied per-node placement)
    let geom_map = build_geometry_map(&doc);

    // ── Library nodes map (for instance_node references) ──────────────────
    // node-id → Node (cloned for shared access), plus the ids in document
    // order (HashMap iteration order is randomized per process).
    let (lib_node_order, lib_nodes) = build_lib_node_map(&doc);

    // ── Build DefRecipes from library_nodes ────────────────────────────────
    // A library node becomes a ComponentDef; any instance_node in the visual
    // scene that references it becomes an ImportNode::Instance.
    let mut defs: Vec<kernel::DefRecipe> = Vec::new();
    let mut lib_node_to_def_idx: HashMap<String, usize> = HashMap::new();

    // Guarantee: defs — and the split warnings they emit — are built in the
    // order the library nodes appear in the file, so output is deterministic.
    for node_id in &lib_node_order {
        let node = lib_nodes[node_id];
        let def_idx = defs.len();
        let mut meshes: Vec<MeshRecipe> = Vec::new();
        // Def geometry is kept raw (COLLADA units). world_tf is NOT applied here;
        // it is carried in Instance.pose = acc.then(&world_tf) at the placement site.
        // `acc` seeds with this node's own local transform (mirrors the root
        // seeding in `walk_visual_scene`), then accumulates through nested
        // children and nested <instance_node> placements inside the def.
        let acc = compose_node_local(node);
        collect_meshes_from_node(
            node,
            &acc,
            &geom_map,
            id_to_dense,
            &lib_nodes,
            &mut meshes,
            &mut warnings,
            &mut HashSet::new(),
        );
        if !meshes.is_empty() {
            // The library node's `name` attribute carries the friendly component
            // name (e.g. "Counter_Base"); fall back to its id.
            // Decode HEWMETA/HEWTAG payload if present to get the real display name.
            let name = node
                .name
                .as_deref()
                .map(decode_meta)
                .and_then(|m| m.name)
                .or_else(|| node.id.clone());
            defs.push(kernel::DefRecipe::from_meshes(name, meshes));
            lib_node_to_def_idx.insert(node_id.clone(), def_idx);
        }
    }

    // ── Walk the visual scene ──────────────────────────────────────────────
    let roots = if let Some(vs) = doc.get_visual_scene() {
        walk_visual_scene(
            vs,
            &geom_map,
            id_to_dense,
            &world_tf,
            &lib_node_to_def_idx,
            &mut warnings,
        )
    } else {
        Vec::new()
    };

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

    let SplitWarnings {
        messages,
        vanished_messages,
        rings_messages,
        ..
    } = warnings;
    let mut warnings = messages;
    cap_split_warnings(&mut warnings);
    // Left-out meshes ride after the (capped) split notices, never absorbed
    // into the non-manifold aggregate.
    warnings.extend(vanished_messages);
    warnings.extend(rings_messages);
    Ok(DaeScene {
        scene,
        textures_missing,
        warnings,
    })
}

// ── Geometry map ─────────────────────────────────────────────────────────────

/// Raw geometry: positions + polygon lists + per-face data.
struct RawMesh {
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

fn build_geometry_map(doc: &DaeDoc) -> HashMap<String, Vec<RawMesh>> {
    let mut map: HashMap<String, Vec<RawMesh>> = HashMap::new();

    for lib_elem in &doc.library {
        let Some(lib) = Geometry::extract_element(lib_elem) else {
            continue;
        };
        for geom in &lib.items {
            let Some(geom_id) = &geom.id else { continue };
            let Some(mesh) = geom.element.as_mesh() else {
                continue;
            };

            let raw_meshes = extract_raw_meshes(mesh);
            map.insert(geom_id.clone(), raw_meshes);
        }
    }

    map
}

fn extract_raw_meshes(mesh: &dae_parser::Mesh) -> Vec<RawMesh> {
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
    // ignored (unsupported for solid import).
    let mut merged_faces: Vec<Vec<usize>> = Vec::new();
    let mut merged_face_mat_syms: Vec<String> = Vec::new();
    let mut merged_face_corner_uvs: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut merged_face_holes: Vec<Vec<Vec<usize>>> = Vec::new();

    for prim in &mesh.elements {
        let raw = extract_primitive(prim, &positions, mesh);
        if let Some(r) = raw {
            merged_faces.extend(r.faces);
            merged_face_mat_syms.extend(r.face_material_symbols);
            merged_face_corner_uvs.extend(r.face_corner_uvs);
            merged_face_holes.extend(r.face_holes);
        }
    }

    if merged_faces.is_empty() {
        return Vec::new();
    }

    // Single merged RawMesh for the whole <mesh> element.
    vec![RawMesh {
        positions,
        faces: merged_faces,
        face_material_symbols: merged_face_mat_syms,
        face_corner_uvs: merged_face_corner_uvs,
        face_holes: merged_face_holes,
    }]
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
        let base = offset + i * stride;
        if base + 2 < floats.len() {
            positions.push(Point3::new(
                floats[base] as f64,
                floats[base + 1] as f64,
                floats[base + 2] as f64,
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
) -> Option<RawMesh> {
    match prim {
        dae_parser::Primitive::Triangles(tris) => extract_triangles(tris, positions, mesh),
        dae_parser::Primitive::PolyList(pl) => extract_polylist(pl, positions, mesh),
        dae_parser::Primitive::Polygons(polys) => extract_polygons(polys, positions, mesh),
        _ => None, // Lines, strips, fans etc. — unsupported for solid import
    }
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
) -> Option<(usize, Vec<[f64; 2]>)> {
    let tc_input = inputs
        .inputs
        .iter()
        .find(|i| i.semantic == dae_parser::Semantic::TexCoord)?;
    let tc_offset = tc_input.offset as usize;
    let src_id = url_as_str(&tc_input.source);
    let source = mesh
        .sources
        .iter()
        .find(|s| s.id.as_deref() == Some(src_id))?;
    let uvs = extract_uv2_from_source(source);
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
        let base = offset + i * stride;
        if base + 1 < floats.len() {
            uvs.push([floats[base] as f64, floats[base + 1] as f64]);
        } else {
            break;
        }
    }
    uvs
}

fn extract_triangles(
    tris: &dae_parser::Triangles,
    positions: &[Point3],
    mesh: &dae_parser::Mesh,
) -> Option<RawMesh> {
    let prim_data = tris.data.prim.as_deref()?;
    let vertex_offset = find_vertex_offset(&tris.inputs)?;
    let stride = tris.inputs.stride;
    let mat_symbol = tris.material.clone().unwrap_or_default();

    // Optional TEXCOORD source.
    let tc_info = find_texcoord_source(&tris.inputs, mesh);

    let mut faces = Vec::new();
    let mut face_mat_syms = Vec::new();
    let mut face_corner_uvs: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut face_holes: Vec<Vec<Vec<usize>>> = Vec::new();
    // Clamp the file-declared triangle count to what the index array can
    // supply. `tris.count` is attacker-controlled; an inflated value drives a
    // multi-billion-iteration loop (and, when `stride` is degenerate, unbounded
    // duplicate-face growth) — a CPU/memory-amplification DoS. Valid files
    // declare a count that matches the data, so this never drops real faces.
    let num_tris = tris.count.min(prim_data.len() / (3 * stride.max(1)) + 1);

    for t in 0..num_tris {
        let base = t * 3 * stride;
        let mut face = Vec::with_capacity(3);
        let mut corner_uvs: Vec<[f64; 2]> = Vec::new();
        let mut ok = true;
        for v in 0..3 {
            let idx = base + v * stride + vertex_offset;
            if idx < prim_data.len() {
                let vi = prim_data[idx] as usize;
                if vi < positions.len() {
                    face.push(vi);
                    // Extract texcoord for this corner.
                    if let Some((tc_offset, ref tc_data)) = tc_info {
                        let tc_idx = base + v * stride + tc_offset;
                        if tc_idx < prim_data.len() {
                            let tci = prim_data[tc_idx] as usize;
                            if tci < tc_data.len() {
                                corner_uvs.push(tc_data[tci]);
                            } else {
                                corner_uvs.push([0.0, 0.0]);
                            }
                        } else {
                            corner_uvs.push([0.0, 0.0]);
                        }
                    }
                } else {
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

    Some(RawMesh {
        positions: positions.to_vec(),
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
) -> Option<RawMesh> {
    let vertex_offset = find_vertex_offset(&pl.inputs)?;
    let stride = pl.inputs.stride;
    let mat_symbol = pl.material.clone().unwrap_or_default();
    let prim_data = &pl.data.prim;
    let vcount = &pl.data.vcount;

    // Optional TEXCOORD source.
    let tc_info = find_texcoord_source(&pl.inputs, mesh);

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
        for _ in 0..vc {
            let idx = prim_idx + vertex_offset;
            if idx < prim_data.len() {
                let vi = prim_data[idx] as usize;
                if vi < positions.len() {
                    face.push(vi);
                    // Extract texcoord for this corner.
                    if let Some((tc_offset, ref tc_data)) = tc_info {
                        let tc_idx = prim_idx + tc_offset;
                        if tc_idx < prim_data.len() {
                            let tci = prim_data[tc_idx] as usize;
                            if tci < tc_data.len() {
                                corner_uvs.push(tc_data[tci]);
                            } else {
                                corner_uvs.push([0.0, 0.0]);
                            }
                        } else {
                            corner_uvs.push([0.0, 0.0]);
                        }
                    }
                } else {
                    ok = false;
                }
            } else {
                ok = false;
            }
            prim_idx += stride;
        }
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

    Some(RawMesh {
        positions: positions.to_vec(),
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
) -> Option<RawMesh> {
    let vertex_offset = find_vertex_offset(&polys.inputs)?;
    let stride = polys.inputs.stride;
    let mat_symbol = polys.material.clone().unwrap_or_default();

    // Optional TEXCOORD source.
    let tc_info = find_texcoord_source(&polys.inputs, mesh);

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
                        let tc_idx = base + tc_offset;
                        if tc_idx < prim.len() {
                            let tci = prim[tc_idx] as usize;
                            if tci < tc_data.len() {
                                corner_uvs.push(tc_data[tci]);
                            } else {
                                corner_uvs.push([0.0, 0.0]);
                            }
                        } else {
                            corner_uvs.push([0.0, 0.0]);
                        }
                    }
                } else {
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

    Some(RawMesh {
        positions: positions.to_vec(),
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
fn build_lib_node_map(doc: &DaeDoc) -> (Vec<String>, HashMap<String, &Node>) {
    let mut order = Vec::new();
    let mut map = HashMap::new();
    for lib_elem in &doc.library {
        let Some(lib) = dae_parser::Node::extract_element(lib_elem) else {
            continue;
        };
        for node in &lib.items {
            if let Some(id) = &node.id
                && map.insert(id.clone(), node).is_none()
            {
                order.push(id.clone());
            }
        }
    }
    (order, map)
}

// ── Non-manifold split (shared by world meshes and def meshes) ───────────────

/// Cap on individual non-manifold split warnings: a badly damaged model can
/// hold hundreds of such meshes, and a wall of near-identical strings helps
/// nobody. Past the cap the remainder aggregates into one line (mirrors
/// skp-import's desync aggregation).
const SPLIT_DETAIL_CAP: usize = 8;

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
}

impl SplitWarnings {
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

/// Healed (or split-piece) parallel arrays -> a `MeshRecipe`, fitting the
/// per-face affine UV frames from the corner UVs.
fn recipe_from_arrays(
    name: String,
    positions: Vec<Point3>,
    faces: Vec<Vec<usize>>,
    face_materials: Vec<u32>,
    corner_uvs: Vec<Vec<[f64; 2]>>,
    face_holes: Vec<Vec<Vec<usize>>>,
    tags: Vec<Vec<String>>,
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
        base_material: kernel::NO_MATERIAL,
        tags,
        extra: Default::default(),
    }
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
    face_materials: Vec<u32>,
    corner_uvs: Vec<Vec<[f64; 2]>>,
    face_holes: Vec<Vec<Vec<usize>>>,
    tags: Vec<Vec<String>>,
    warnings: &mut SplitWarnings,
) -> Vec<MeshRecipe> {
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
                    tags.clone(),
                )
            })
            .collect();
    }

    vec![recipe_from_arrays(
        name,
        positions,
        faces,
        face_materials,
        corner_uvs,
        face_holes,
        tags,
    )]
}

// ── Visual scene walker ───────────────────────────────────────────────────────

fn walk_visual_scene(
    vs: &VisualScene,
    geom_map: &HashMap<String, Vec<RawMesh>>,
    id_to_dense: &HashMap<String, u32>,
    world_tf: &Transform,
    lib_node_to_def_idx: &HashMap<String, usize>,
    warnings: &mut SplitWarnings,
) -> Vec<ImportNode> {
    let mut roots = Vec::new();
    for node in &vs.nodes {
        // Root node accumulation: pure COLLADA-unit transform (no world_tf yet).
        let acc = compose_node_local(node);
        if let Some(import_node) = convert_node(
            node,
            &acc,
            world_tf,
            geom_map,
            id_to_dense,
            lib_node_to_def_idx,
            warnings,
        ) {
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
                c[0] as f64,
                c[1] as f64,
                c[2] as f64,
                c[3] as f64,
                c[4] as f64,
                c[5] as f64,
                c[6] as f64,
                c[7] as f64,
                c[8] as f64,
                c[9] as f64,
                c[10] as f64,
                c[11] as f64,
            ])
        }
        dae_parser::Transform::Translate(tr) => {
            let t = &tr.0;
            Transform::translation(Vec3::new(t[0] as f64, t[1] as f64, t[2] as f64))
        }
        dae_parser::Transform::Scale(s) => {
            let v = &s.0;
            Transform::scale(Vec3::new(v[0] as f64, v[1] as f64, v[2] as f64))
        }
        dae_parser::Transform::Rotate(r) => {
            let v = &r.0;
            // [axis_x, axis_y, axis_z, angle_degrees]
            let axis = Vec3::new(v[0] as f64, v[1] as f64, v[2] as f64);
            let angle_deg = v[3] as f64;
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
    world_tf: &Transform,
    geom_map: &HashMap<String, Vec<RawMesh>>,
    id_to_dense: &HashMap<String, u32>,
    lib_node_to_def_idx: &HashMap<String, usize>,
    warnings: &mut SplitWarnings,
) -> Option<ImportNode> {
    let open = |node: &'_ Node, acc: Transform, warnings: &mut SplitWarnings| {
        let own = own_nodes(
            node,
            &acc,
            world_tf,
            geom_map,
            id_to_dense,
            lib_node_to_def_idx,
            warnings,
        );
        (own, acc)
    };
    let (own, own_acc) = open(node, *acc, warnings);
    let mut stack = vec![OpenNode::new(node, own_acc, own)];
    loop {
        let top = stack.last_mut().expect("a node is open");
        if let Some(child) = top.rest.next() {
            // Child accumulation: child-local is innermost (applied first to p),
            // parent acc is outermost (applied second).
            // child_acc(p) = acc(child_local(p)) = child_local.then(&acc)(p).
            let child_acc = compose_node_local(child).then(&top.acc);
            let (own, child_acc) = open(child, child_acc, warnings);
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

/// A node's own geometry and placed components: its world meshes, then its
/// `<instance_node>` instances.
fn own_nodes(
    node: &Node,
    acc: &Transform,
    world_tf: &Transform,
    geom_map: &HashMap<String, Vec<RawMesh>>,
    id_to_dense: &HashMap<String, u32>,
    lib_node_to_def_idx: &HashMap<String, usize>,
    warnings: &mut SplitWarnings,
) -> Vec<ImportNode> {
    // Case 1: instance_geometry → world mesh(es)
    // Case 2: instance_node → Instance referencing a DefRecipe
    // Case 3: child nodes → Group

    // World transform = COLLADA-unit placement composed with unit/up-axis correction.
    let world_bake = acc.then(world_tf);

    // Collect geometry instances into direct mesh nodes.
    let mut mesh_nodes: Vec<ImportNode> = Vec::new();

    for ig in &node.instance_geometry {
        let geom_id = url_as_str(&ig.url).to_string();
        if let Some(raw_meshes) = geom_map.get(&geom_id) {
            // Build material symbol → dense index map from this instance's bind_material.
            let sym_to_dense = build_sym_to_dense(ig, id_to_dense);

            for raw in raw_meshes {
                // World meshes: bake `acc.then(&world_tf)` into positions so they
                // land in meters, Z-up world space.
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

                let (positions, faces, healed_mats, healed_uvs, healed_holes, twice) =
                    heal_mesh_reported(
                        &raw.positions,
                        &raw.faces,
                        &face_mats,
                        &raw.face_corner_uvs,
                        &raw.face_holes,
                        &world_bake,
                    );

                // Decode HEWMETA/HEWTAG payload to recover real name + tags.
                let node_meta = node.name.as_deref().map(decode_meta);
                let name = node_meta
                    .as_ref()
                    .and_then(|m| m.name.clone())
                    .or_else(|| node.id.clone())
                    .unwrap_or_else(|| geom_id.clone());
                warnings.note_rings_drawn_twice(&geom_id, &name, &twice);

                if faces.is_empty() {
                    warnings.note_vanished(&geom_id, node);
                } else {
                    let tags = node_meta.map(|m| m.tags).unwrap_or_default();
                    // Usually one recipe; a non-manifold mesh splits into
                    // several open-shell recipes, recorded in `warnings`.
                    for recipe in recipes_from_healed(
                        name,
                        &geom_id,
                        positions,
                        faces,
                        healed_mats,
                        healed_uvs,
                        healed_holes,
                        tags,
                        warnings,
                    ) {
                        mesh_nodes.push(ImportNode::Mesh(recipe));
                    }
                }
            }
        }
    }

    // Collect instance_node references → ImportNode::Instance.
    // Decode the placing node's name to get instance-level tags (the Ruby script
    // encodes the component instance's name + tags onto the node that contains the
    // <instance_node> reference).
    let inst_meta = node.name.as_deref().map(decode_meta);
    let inst_name = inst_meta.as_ref().and_then(|m| m.name.clone());
    let inst_tags = inst_meta.map(|m| m.tags).unwrap_or_default();
    let mut instance_nodes: Vec<ImportNode> = Vec::new();
    for inst_node in &node.instance_node {
        let node_ref_id = url_as_str(&inst_node.url);
        if let Some(&def_idx) = lib_node_to_def_idx.get(node_ref_id) {
            // Pose = acc.then(&world_tf): def-local (raw COLLADA inches) → world meters.
            // The def geometry is built raw (IDENTITY), so the pose carries everything.
            instance_nodes.push(ImportNode::Instance {
                def: def_idx,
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
    }

    mesh_nodes.into_iter().chain(instance_nodes).collect()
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

/// Collect meshes from a library node (def-local space).
///
/// Def geometry is kept in raw COLLADA units (e.g. inches) because the
/// Instance.pose = `acc.then(&world_tf)` already carries the full unit-scale +
/// up-axis correction. Baking `world_tf` here would double-apply it.
///
/// `acc` is the accumulated def-local (no `world_tf`) transform from the def's
/// root down to `node` — mirrors `convert_node`'s `acc` for the visual-scene
/// tree. It captures nested `<node>` placements (child transforms) and nested
/// `<instance_node>` placements (components nested inside a component, e.g. a
/// door handle inside a door) so their geometry lands correctly relative to
/// the rest of the def. `DefRecipe` has no nested-`Instance` concept, so a
/// nested `<instance_node>` is flattened here rather than represented as its
/// own `ImportNode::Instance`.
#[allow(clippy::too_many_arguments)] // internal collector; a params struct would obscure it
fn collect_meshes_from_node(
    node: &Node,
    acc: &Transform,
    geom_map: &HashMap<String, Vec<RawMesh>>,
    id_to_dense: &HashMap<String, u32>,
    lib_nodes: &HashMap<String, &Node>,
    meshes: &mut Vec<MeshRecipe>,
    warnings: &mut SplitWarnings,
    // <instance_node> ids currently on the path from the root. A hostile or
    // broken .dae can make library nodes reference each other cyclically
    // (A → B → A); without this guard the walk never terminates. Legitimate
    // diamond reuse (two branches placing the same def) still works — an id
    // is only blocked while it is an ancestor of itself. Mirrors the skp
    // importer's own cycle guard.
    visiting: &mut HashSet<String>,
) {
    // The walk keeps its own stack of work rather than recursing, so a
    // definition nested (or chained through `<instance_node>`) thousands of
    // levels deep collects in memory alone. Work pops in the order a
    // recursive walk would visit it: a node's own geometry, then each
    // placed component, then each child.
    enum Work<'n> {
        /// Collect a node's geometry, then queue its placements and children.
        Visit(&'n Node, Transform),
        /// Place the component an `<instance_node>` names, under `acc`.
        Place(&'n str, Transform),
        /// Leave a component: it is no longer an ancestor of what follows.
        Leave(String),
    }
    let mut work = vec![Work::Visit(node, *acc)];
    while let Some(item) = work.pop() {
        let (node, acc) = match item {
            Work::Visit(node, acc) => (node, acc),
            Work::Place(id, acc) => {
                if let Some(&target) = lib_nodes.get(id) {
                    // Skip a reference that is already an ancestor of itself.
                    if visiting.insert(id.to_string()) {
                        let target_acc = compose_node_local(target).then(&acc);
                        work.push(Work::Leave(id.to_string()));
                        work.push(Work::Visit(target, target_acc));
                    }
                }
                continue;
            }
            Work::Leave(id) => {
                visiting.remove(&id);
                continue;
            }
        };
        let acc = &acc;
        for ig in &node.instance_geometry {
            let geom_id = url_as_str(&ig.url).to_string();
            if let Some(raw_meshes) = geom_map.get(&geom_id) {
                let sym_to_dense = build_sym_to_dense(ig, id_to_dense);

                for raw in raw_meshes {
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

                    // Def positions stay in COLLADA units (raw); `acc` carries only
                    // this node's def-local placement, never `world_tf`.
                    let (positions, faces, healed_mats, healed_uvs, healed_holes, twice) =
                        heal_mesh_reported(
                            &raw.positions,
                            &raw.faces,
                            &face_mats,
                            &raw.face_corner_uvs,
                            &raw.face_holes,
                            acc,
                        );

                    // Decode HEWMETA/HEWTAG payload to recover real name + tags.
                    let def_meta = node.name.as_deref().map(decode_meta);
                    let name = def_meta
                        .as_ref()
                        .and_then(|m| m.name.clone())
                        .or_else(|| node.id.clone())
                        .unwrap_or_else(|| geom_id.clone());
                    warnings.note_rings_drawn_twice(&geom_id, &name, &twice);

                    if faces.is_empty() {
                        warnings.note_vanished(&geom_id, node);
                    } else {
                        let tags = def_meta.map(|m| m.tags).unwrap_or_default();
                        // A non-manifold mesh splits into several open-shell
                        // recipes under this ONE definition, so every placement
                        // keeps all its pieces (recorded in `warnings`).
                        meshes.extend(recipes_from_healed(
                            name,
                            &geom_id,
                            positions,
                            faces,
                            healed_mats,
                            healed_uvs,
                            healed_holes,
                            tags,
                            warnings,
                        ));
                    }
                }
            }
        }

        // Children of the library node compose their own local transform the
        // same way `convert_node` does for the visual-scene tree (child-local
        // innermost, `acc` outermost). Pushed first so the placements pop
        // before them.
        for child in node.children.iter().rev() {
            work.push(Work::Visit(child, compose_node_local(child).then(acc)));
        }
        // Nested components: a def can place another def via <instance_node>
        // (e.g. a door handle nested inside a door). Flatten the referenced
        // def's meshes into this one, baking the placement transform — the
        // same element `convert_node` turns into `ImportNode::Instance` in
        // the visual-scene tree, but `DefRecipe` has no nested-Instance slot
        // to hold it, so flattening is the only way to preserve the geometry.
        for inst_node in node.instance_node.iter().rev() {
            work.push(Work::Place(url_as_str(&inst_node.url), *acc));
        }
    }
}
