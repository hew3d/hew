//! The model viewer's WASM boundary: the read-only half of `wasm-api`
//! (docs/design/model-viewer.md D1, D4 to D7).
//!
//! It exports a `Scene` with the read and pick methods a viewer draws and
//! picks from, and no others. A method body here converts types and nothing
//! else (D5): the logic that both boundaries share lives in `inference`,
//! `tessellate` and `kernel`, and `wasm-api` calls the same functions. The
//! method names, argument types and JSON shapes match `wasm-api`, so a
//! caller that reads both sees one surface.
//!
//! Errors are [`ApiError`], a `"CODE: message"` string that becomes a
//! JavaScript value only at the boundary (`From<ApiError> for JsValue`), so
//! native specs can inspect it. Every fallible export throws a JavaScript
//! `Error` whose `message` is that string.

use std::collections::BTreeSet;

use inference::{ElementRef, InferenceScene, PickRay, PickScope, SnapSource};
use kernel::{
    Annotation, AnnotationId, ComponentId, Document, DocumentError, GroupId, InstanceId, LoadError,
    MaterialId, NodeId, ObjectId, Plane, Point3, SketchId, SketchRegionId, WatertightState,
};
use slotmap::{Key, KeyData};
use tessellate::RenderMesh;
use wasm_bindgen::prelude::*;

#[cfg(feature = "skp")]
mod skp;
#[cfg(feature = "skp")]
pub use skp::{skp_import_reason, skp_ingest_reason};

// ------------------------------------------------------------------ errors

/// Boundary error: `"CODE: message"`, the form `wasm-api` uses.
#[derive(Debug)]
pub struct ApiError(String);

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ApiError {}

impl ApiError {
    /// Builds a `"CODE: message"` error directly.
    fn new(code: &str, message: &str) -> ApiError {
        ApiError(format!("{code}: {message}"))
    }
}

impl From<ApiError> for JsValue {
    fn from(e: ApiError) -> JsValue {
        JsError::new(&e.0).into()
    }
}

/// Builds a `"CODE: message"` error where CODE is the leading identifier of
/// the error's Debug form (its variant name). Pass the innermost typed error.
fn api_err(code_source: &dyn std::fmt::Debug, message: &dyn std::fmt::Display) -> ApiError {
    let debug = format!("{code_source:?}");
    let code: String = debug
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    ApiError(format!("{code}: {message}"))
}

fn stale(code: &str, what: &str) -> ApiError {
    ApiError(format!("{code}: stale or unknown {what} handle"))
}

// ------------------------------------------------------------- id helpers

fn sketch_id(handle: u64) -> SketchId {
    SketchId::from(KeyData::from_ffi(handle))
}

fn object_id(handle: u64) -> ObjectId {
    ObjectId::from(KeyData::from_ffi(handle))
}

fn group_id(handle: u64) -> GroupId {
    GroupId::from(KeyData::from_ffi(handle))
}

fn instance_id(handle: u64) -> InstanceId {
    InstanceId::from(KeyData::from_ffi(handle))
}

fn component_id(handle: u64) -> ComponentId {
    ComponentId::from(KeyData::from_ffi(handle))
}

fn annotation_id(handle: u64) -> AnnotationId {
    AnnotationId::from(KeyData::from_ffi(handle))
}

fn material_id_opt(handle: u64) -> Option<MaterialId> {
    if handle == u64::MAX {
        None
    } else {
        Some(MaterialId::from(KeyData::from_ffi(handle)))
    }
}

/// Decodes a `(kind, id)` pair: `0` = object, `1` = group, `2` = instance.
fn node_id(kind: u8, id: u64) -> Result<NodeId, ApiError> {
    match kind {
        0 => Ok(NodeId::Object(object_id(id))),
        1 => Ok(NodeId::Group(group_id(id))),
        2 => Ok(NodeId::Instance(instance_id(id))),
        _ => Err(ApiError::new(
            "BadNodeKind",
            "node kind must be 0 (object), 1 (group), or 2 (instance)",
        )),
    }
}

fn node_js(node: NodeId) -> NodeJs {
    match node {
        NodeId::Object(id) => NodeJs {
            kind: "object".to_string(),
            id: id.data().as_ffi(),
        },
        NodeId::Group(id) => NodeJs {
            kind: "group".to_string(),
            id: id.data().as_ffi(),
        },
        NodeId::Instance(id) => NodeJs {
            kind: "instance".to_string(),
            id: id.data().as_ffi(),
        },
    }
}

fn plane_to_slice(plane: &Plane) -> Vec<f64> {
    let p = plane.point();
    let n = plane.normal();
    vec![p.x, p.y, p.z, n.x, n.y, n.z]
}

fn radial_kind_str(kind: kernel::RadialKind) -> String {
    match kind {
        kernel::RadialKind::Radius => "radius".to_string(),
        kernel::RadialKind::Diameter => "diameter".to_string(),
    }
}

/// `-1` = no node, else `0`/`1`/`2` as [`node_id`] reads them.
fn anchor_node_kind_out(node: Option<NodeId>) -> i8 {
    match node {
        None => -1,
        Some(NodeId::Object(_)) => 0,
        Some(NodeId::Group(_)) => 1,
        Some(NodeId::Instance(_)) => 2,
    }
}

fn anchor_node_id_out(node: Option<NodeId>) -> Option<u64> {
    match node {
        None => None,
        Some(NodeId::Object(id)) => Some(id.data().as_ffi()),
        Some(NodeId::Group(id)) => Some(id.data().as_ffi()),
        Some(NodeId::Instance(id)) => Some(id.data().as_ffi()),
    }
}

fn face_pick(source: SnapSource, depth: f64) -> Option<FacePickJs> {
    match source.element {
        ElementRef::Face(f) => Some(FacePickJs {
            object: source.object.data().as_ffi(),
            face: f.data().as_ffi(),
            instance: source.instance.map(|i| i.data().as_ffi()),
            occurrence: source.occurrence,
            depth,
        }),
        _ => None,
    }
}

// ------------------------------------------------------------ wrapper types

/// A node handle with its kind: `"object"`, `"group"` or `"instance"`.
#[wasm_bindgen]
#[derive(Clone, Debug)]
pub struct NodeJs {
    kind: String,
    id: u64,
}

#[wasm_bindgen]
impl NodeJs {
    #[wasm_bindgen(getter)]
    pub fn kind(&self) -> String {
        self.kind.clone()
    }
    #[wasm_bindgen(getter)]
    pub fn id(&self) -> u64 {
        self.id
    }
}

/// Flat-shaded render buffers for one Object.
#[wasm_bindgen]
pub struct MeshJs {
    mesh: RenderMesh,
    watertight: bool,
}

#[wasm_bindgen]
impl MeshJs {
    /// Triangle vertex positions, xyz per vertex, duplicated per face.
    pub fn positions(&self) -> Vec<f32> {
        self.mesh.positions.clone()
    }

    /// Per-vertex normals, constant across each face.
    pub fn normals(&self) -> Vec<f32> {
        self.mesh.normals.clone()
    }

    /// Triangle indices into `positions`, grouped by material.
    pub fn indices(&self) -> Vec<u32> {
        self.mesh.indices.clone()
    }

    /// Per-vertex RGB colors (3 floats, 0 to 1), parallel to `positions`.
    pub fn colors(&self) -> Vec<f32> {
        self.mesh.colors.clone()
    }

    /// Per-vertex UV coordinates (2 floats), parallel to `positions`.
    pub fn uvs(&self) -> Vec<f32> {
        self.mesh.uvs.clone()
    }

    /// Material handles for each index-buffer group (`u64::MAX` = default).
    pub fn group_material_ids(&self) -> Vec<u64> {
        self.mesh
            .groups
            .iter()
            .map(|g| match g.material {
                Some(id) => id.data().as_ffi(),
                None => u64::MAX,
            })
            .collect()
    }

    /// Start (index offset) of each index-buffer group.
    pub fn group_starts(&self) -> Vec<u32> {
        self.mesh.groups.iter().map(|g| g.start).collect()
    }

    /// Triangle-index count of each index-buffer group.
    pub fn group_counts(&self) -> Vec<u32> {
        self.mesh.groups.iter().map(|g| g.count).collect()
    }

    /// Whether each index-buffer group draws painted backs (1) or faces (0).
    pub fn group_backs(&self) -> Vec<u8> {
        self.mesh.groups.iter().map(|g| u8::from(g.back)).collect()
    }

    /// Line-segment endpoints (xyz pairs) of the hard edges.
    pub fn edge_positions(&self) -> Vec<f32> {
        self.mesh.edge_positions.clone()
    }

    /// Line-segment endpoints (xyz pairs) of the soft edges.
    pub fn soft_edge_positions(&self) -> Vec<f32> {
        self.mesh.soft_edge_positions.clone()
    }

    /// Line-segment endpoints (xyz pairs) of the tangent edges.
    pub fn tangent_edge_positions(&self) -> Vec<f32> {
        self.mesh.tangent_edge_positions.clone()
    }

    /// Line-segment endpoints (xyz pairs) of a smoothed object's cage edges.
    pub fn cage_edge_positions(&self) -> Vec<f32> {
        self.mesh.cage_edge_positions.clone()
    }

    /// Whether the source Object encloses a volume.
    pub fn watertight(&self) -> bool {
        self.watertight
    }
}

/// A material palette entry.
#[wasm_bindgen]
pub struct MaterialJs {
    name: String,
    r: u8,
    g: u8,
    b: u8,
    a: u8,
    has_texture: bool,
    world_w: f64,
    world_h: f64,
    metallic: f32,
    roughness: f32,
    has_pbr: bool,
    has_normal_map: bool,
}

#[wasm_bindgen]
impl MaterialJs {
    /// Human-facing name.
    pub fn name(&self) -> String {
        self.name.clone()
    }
    /// Red channel (0 to 255).
    pub fn r(&self) -> u8 {
        self.r
    }
    /// Green channel (0 to 255).
    pub fn g(&self) -> u8 {
        self.g
    }
    /// Blue channel (0 to 255).
    pub fn b(&self) -> u8 {
        self.b
    }
    /// Alpha channel (0 to 255).
    pub fn a(&self) -> u8 {
        self.a
    }
    /// Whether this material carries an image texture.
    pub fn has_texture(&self) -> bool {
        self.has_texture
    }
    /// Texture world-size width, meters per tile (1 when untextured).
    pub fn world_w(&self) -> f64 {
        self.world_w
    }
    /// Texture world-size height, meters per tile (1 when untextured).
    pub fn world_h(&self) -> f64 {
        self.world_h
    }
    /// Whether the material has physically based properties.
    pub fn has_pbr(&self) -> bool {
        self.has_pbr
    }
    /// Metalness, 0 to 1 (0 for a plain material).
    pub fn metallic(&self) -> f32 {
        self.metallic
    }
    /// Roughness, 0 to 1 (1 for a plain material).
    pub fn roughness(&self) -> f32 {
        self.roughness
    }
    /// Whether the material carries a normal map.
    pub fn has_normal_map(&self) -> bool {
        self.has_normal_map
    }
}

/// A face picked by ray: the owning object (a world object, or the
/// definition member when `instance` is set), its face, the placing
/// instance if any, and the depth along the ray.
#[wasm_bindgen]
pub struct FacePickJs {
    object: u64,
    face: u64,
    instance: Option<u64>,
    occurrence: u32,
    depth: f64,
}

#[wasm_bindgen]
impl FacePickJs {
    /// Handle of the picked object.
    pub fn object(&self) -> u64 {
        self.object
    }
    /// Handle of the picked face within that object.
    pub fn face(&self) -> u64 {
        self.face
    }
    /// Handle of the placing component instance, if the pick hit instanced
    /// geometry; `undefined` for a world object.
    pub fn instance(&self) -> Option<u64> {
        self.instance
    }
    /// Which placement of the picked member inside `instance` was hit; 0
    /// for a world object. Mirrors the app kernel's pick.
    pub fn occurrence(&self) -> u32 {
        self.occurrence
    }
    /// Distance along the ray to the hit.
    pub fn depth(&self) -> f64 {
        self.depth
    }
}

/// The lines drawn inside one placement: one entry per sketch, with its
/// pose into the placement's frame.
#[wasm_bindgen]
#[derive(Default)]
pub struct InstanceSketchPlacementsJs {
    sketches: Vec<u64>,
    poses: Vec<f64>,
}

#[wasm_bindgen]
impl InstanceSketchPlacementsJs {
    /// How many sketches.
    pub fn len(&self) -> usize {
        self.sketches.len()
    }

    /// Whether the placement draws no line.
    pub fn is_empty(&self) -> bool {
        self.sketches.is_empty()
    }

    /// The sketch ids.
    pub fn sketches(&self) -> Vec<u64> {
        self.sketches.clone()
    }

    /// 12 floats per sketch, row-major 3x4, into the placement's frame.
    pub fn poses(&self) -> Vec<f64> {
        self.poses.clone()
    }
}

/// The camera's working view.
#[wasm_bindgen]
pub struct CameraStateJs {
    state: kernel::CameraState,
}

#[wasm_bindgen]
impl CameraStateJs {
    /// `"perspective"` or `"parallel"`.
    pub fn projection(&self) -> String {
        match self.state.projection {
            kernel::CameraProjection::Perspective => "perspective",
            kernel::CameraProjection::Parallel => "parallel",
        }
        .to_string()
    }

    /// Perspective vertical field of view, degrees.
    pub fn fov_deg(&self) -> f64 {
        self.state.fov_deg
    }

    /// The height the view spans at the target, meters.
    pub fn parallel_height(&self) -> f64 {
        self.state.parallel_height
    }

    pub fn eye_x(&self) -> f64 {
        self.state.eye.x
    }
    pub fn eye_y(&self) -> f64 {
        self.state.eye.y
    }
    pub fn eye_z(&self) -> f64 {
        self.state.eye.z
    }
    pub fn target_x(&self) -> f64 {
        self.state.target.x
    }
    pub fn target_y(&self) -> f64 {
        self.state.target.y
    }
    pub fn target_z(&self) -> f64 {
        self.state.target.z
    }
    pub fn up_x(&self) -> f64 {
        self.state.up.x
    }
    pub fn up_y(&self) -> f64 {
        self.state.up.y
    }
    pub fn up_z(&self) -> f64 {
        self.state.up.z
    }
}

// ------------------------------------------------------------------- scene

/// A read-only scene: a loaded document, and the pick scene built from it.
#[wasm_bindgen]
pub struct Scene {
    doc: Document,
    inference: InferenceScene,
    /// The instances [`Scene::set_hidden`] last hid.
    hidden_instances: BTreeSet<InstanceId>,
    /// A `.skp` import under way ([`Scene::load_skp_begin`]); the document
    /// above stays readable until it finishes.
    #[cfg(feature = "skp")]
    pending_skp: Option<skp::PendingSkpLoad>,
}

impl Default for Scene {
    fn default() -> Scene {
        Scene::new()
    }
}

impl Scene {
    /// Makes `doc` the scene's document: its axes frame, its pick scene and
    /// no hidden set (what [`Scene::load`] and a finished stepped `.skp`
    /// load both leave behind).
    fn install_document(&mut self, doc: Document) {
        let mut inference = InferenceScene::new();
        inference.set_axes_frame(doc.axes());
        let (no_objects, no_instances) =
            (BTreeSet::<ObjectId>::new(), BTreeSet::<InstanceId>::new());
        inference.register_solids(&doc, &no_objects, &no_instances);
        inference.register_sketches(&doc);
        self.doc = doc;
        self.inference = inference;
        self.hidden_instances.clear();
    }
}

#[wasm_bindgen]
impl Scene {
    /// An empty scene.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Scene {
        Scene {
            doc: Document::new(),
            inference: InferenceScene::new(),
            hidden_instances: BTreeSet::new(),
            #[cfg(feature = "skp")]
            pending_skp: None,
        }
    }

    /// Replaces the scene with a loaded `.hew` file. Fails whole: on error
    /// the scene is unchanged. Any hidden set and pick scope are cleared.
    ///
    /// # Errors
    /// `"CODE: message"`, where CODE is the [`LoadError`] variant name.
    pub fn load(&mut self, bytes: &[u8]) -> Result<(), ApiError> {
        // A load of any kind replaces a stepped import, so it is dropped
        // first: a refused file must not leave one to finish later.
        #[cfg(feature = "skp")]
        {
            self.pending_skp = None;
        }
        let doc = Document::load(bytes).map_err(|e: LoadError| api_err(&e, &e))?;
        self.install_document(doc);
        Ok(())
    }

    /// Handles of all currently visible Objects.
    pub fn object_ids(&self) -> Vec<u64> {
        self.doc
            .visible_object_ids()
            .iter()
            .map(|id| id.data().as_ffi())
            .collect()
    }

    /// Render buffers for one Object, with its Smooth surface at the level
    /// the document gives it.
    pub fn object_mesh(&mut self, object: u64) -> Result<MeshJs, ApiError> {
        let id = object_id(object);
        let object = self
            .doc
            .object(id)
            .ok_or_else(|| stale("UnknownObject", "object"))?;
        let mesh = tessellate::render_mesh(&self.doc, id, object).map_err(|e| api_err(&e, &e))?;
        let watertight = object.watertight() == WatertightState::Watertight;
        Ok(MeshJs { mesh, watertight })
    }

    /// Render buffers for a definition member drawn through placements whose
    /// inherited material is `inherited` (`u64::MAX` = none): the mesh
    /// [`Scene::object_mesh`] draws, Smooth surface included, with that
    /// material filling what neither a face nor the Object's base paints.
    pub fn member_mesh(&mut self, object: u64, inherited: u64) -> Result<MeshJs, ApiError> {
        let id = object_id(object);
        let object = self
            .doc
            .object(id)
            .ok_or_else(|| stale("UnknownObject", "object"))?;
        let mesh = tessellate::render_mesh_with(&self.doc, id, object, material_id_opt(inherited))
            .map_err(|e| api_err(&e, &e))?;
        let watertight = object.watertight() == WatertightState::Watertight;
        Ok(MeshJs { mesh, watertight })
    }

    /// Whether `object` was built from a foreign file's mesh and has not been
    /// drawn on since.
    pub fn object_is_imported(&self, object: u64) -> bool {
        self.doc.object_is_imported(object_id(object))
    }

    /// Handles of all currently visible component instances.
    pub fn instance_ids(&self) -> Vec<u64> {
        self.doc
            .instance_ids()
            .iter()
            .map(|i| i.data().as_ffi())
            .collect()
    }

    /// The definition an instance places, or `undefined` if stale or hidden.
    pub fn instance_def(&self, instance: u64) -> Option<u64> {
        self.doc
            .instance_def(instance_id(instance))
            .map(|c| c.data().as_ffi())
    }

    /// An instance's pose as a row-major 3x4 affine (12 floats).
    pub fn instance_pose(&self, instance: u64) -> Option<Vec<f64>> {
        self.doc
            .instance_pose(instance_id(instance))
            .map(|t| t.to_affine().to_vec())
    }

    /// The leaf object of each expanded placement of an instance's definition.
    pub fn instance_expanded_members(&self, instance: u64) -> Vec<u64> {
        let Some(def) = self.doc.instance_def(instance_id(instance)) else {
            return Vec::new();
        };
        self.doc
            .expanded_def_placements(def)
            .iter()
            .map(|(o, _)| o.data().as_ffi())
            .collect()
    }

    /// The def-local pose of each expanded placement, 12 floats per entry.
    pub fn instance_expanded_local_poses(&self, instance: u64) -> Vec<f64> {
        let Some(def) = self.doc.instance_def(instance_id(instance)) else {
            return Vec::new();
        };
        self.doc
            .expanded_def_placements(def)
            .iter()
            .flat_map(|(_, local)| local.to_affine().to_vec())
            .collect()
    }

    /// The material each expanded placement inherits (`u64::MAX` = none).
    pub fn instance_expanded_inherited(&self, instance: u64) -> Vec<u64> {
        self.doc
            .instance_expanded_inherited(instance_id(instance))
            .into_iter()
            .map(|m| m.map_or(u64::MAX, |m| m.data().as_ffi()))
            .collect()
    }

    /// Whether each expanded placement is shown, 1 or 0 per entry.
    pub fn instance_expanded_shown(&self, instance: u64) -> Vec<u8> {
        let Some(def) = self.doc.instance_def(instance_id(instance)) else {
            return Vec::new();
        };
        self.doc
            .expanded_def_placements_shown(def)
            .into_iter()
            .map(u8::from)
            .collect()
    }

    /// Handles of all currently live component definitions.
    pub fn component_ids(&self) -> Vec<u64> {
        self.doc
            .component_ids()
            .iter()
            .map(|id| id.data().as_ffi())
            .collect()
    }

    /// The live sketches a definition draws, in definition-local coordinates.
    pub fn component_rendered_sketches(&self, component: u64) -> Vec<u64> {
        self.doc
            .shown_def_rendered_sketches(component_id(component))
            .iter()
            .map(|s| s.data().as_ffi())
            .collect()
    }

    /// The lines drawn inside one placement, with their poses.
    pub fn instance_sketch_placements(&self, instance: u64) -> InstanceSketchPlacementsJs {
        let mut out = InstanceSketchPlacementsJs::default();
        let Some(def) = self.doc.instance_def(instance_id(instance)) else {
            return out;
        };
        for (sid, to_def) in self.doc.expanded_def_sketch_placements(def) {
            out.sketches.push(sid.data().as_ffi());
            out.poses.extend(to_def.to_affine());
        }
        out
    }

    /// Handles of every shown sketch in the document.
    pub fn sketch_ids(&self) -> Vec<u64> {
        self.doc
            .visible_sketch_ids()
            .iter()
            .map(|id| id.data().as_ffi())
            .collect()
    }

    /// All sketch edges as xyz line-segment endpoint pairs.
    pub fn sketch_lines(&self, sketch: u64) -> Result<Vec<f32>, ApiError> {
        let segments = inference::live_sketch_segments(&self.doc, sketch_id(sketch))
            .ok_or_else(|| stale("UnknownSketch", "sketch"))?;
        let mut out = Vec::with_capacity(segments.len() * 6);
        for (_eid, _cid, a, b) in segments {
            out.extend([a.x as f32, a.y as f32, a.z as f32]);
            out.extend([b.x as f32, b.y as f32, b.z as f32]);
        }
        Ok(out)
    }

    /// Handles of the sketch's closed regions, each of which extrudes.
    pub fn sketch_regions(&self, sketch: u64) -> Result<Vec<u64>, ApiError> {
        let regions = self
            .doc
            .extrudable_regions(sketch_id(sketch))
            .map_err(|_| stale("UnknownSketch", "sketch"))?;
        Ok(regions.iter().map(|r| r.data().as_ffi()).collect())
    }

    /// World-space outer-loop vertices (flat xyz) of a sketch region.
    pub fn region_boundary(&self, sketch: u64, region: u64) -> Result<Vec<f32>, ApiError> {
        let s = self
            .doc
            .sketch(sketch_id(sketch))
            .ok_or_else(|| stale("UnknownSketch", "sketch"))?;
        let rid = SketchRegionId::from(KeyData::from_ffi(region));
        let ring = s
            .region_fill_ring(rid)
            .ok_or_else(|| stale("UnknownRegion", "region"))?;
        let mut out = Vec::with_capacity(ring.len() * 3);
        for p in ring {
            out.extend([p.x as f32, p.y as f32, p.z as f32]);
        }
        Ok(out)
    }

    /// Whether a sketch was built from a foreign file and not drawn on since.
    pub fn sketch_is_imported(&self, sketch: u64) -> bool {
        self.doc.sketch_is_imported(sketch_id(sketch))
    }

    /// The Object that owns `sketch`'s edges, or `undefined` when unowned.
    pub fn sketch_owner_object(&self, sketch: u64) -> Option<u64> {
        self.doc
            .sketch_owner_object(sketch_id(sketch))
            .map(|o| o.data().as_ffi())
    }

    /// One material's information, or `undefined` if the handle is stale.
    pub fn material_info(&self, id: u64) -> Option<MaterialJs> {
        let mid = MaterialId::from(KeyData::from_ffi(id));
        let mat = self.doc.material(mid)?;
        let (world_w, world_h) = mat
            .texture
            .as_ref()
            .map(|t| (t.world_size[0], t.world_size[1]))
            .unwrap_or((1.0, 1.0));
        let plain = kernel::Pbr::PLAIN;
        let pbr = mat.pbr.as_ref().unwrap_or(&plain);
        Some(MaterialJs {
            name: mat.name.clone(),
            r: mat.color.r,
            g: mat.color.g,
            b: mat.color.b,
            a: mat.color.a,
            has_texture: mat.has_texture(),
            world_w,
            world_h,
            metallic: pbr.metallic,
            roughness: pbr.roughness,
            has_pbr: mat.pbr.is_some(),
            has_normal_map: pbr.normal_map.is_some(),
        })
    }

    /// The raw encoded bytes of a material's normal map, if it has one.
    pub fn material_normal_map_bytes(&self, id: u64) -> Option<Vec<u8>> {
        let mid = MaterialId::from(KeyData::from_ffi(id));
        let mat = self.doc.material(mid)?;
        mat.pbr
            .as_ref()?
            .normal_map
            .as_ref()
            .map(|m| m.image.clone())
    }

    /// The raw encoded image bytes of a textured material.
    pub fn material_texture_bytes(&self, id: u64) -> Option<Vec<u8>> {
        let mid = MaterialId::from(KeyData::from_ffi(id));
        let mat = self.doc.material(mid)?;
        mat.texture.as_ref().map(|t| t.image.clone())
    }

    /// Handles of every currently live (visible) annotation.
    pub fn annotation_ids(&self) -> Vec<u64> {
        self.doc
            .annotation_ids()
            .iter()
            .map(|id| id.data().as_ffi())
            .collect()
    }

    /// The live annotations the viewer draws: those none of whose tags is
    /// hidden.
    pub fn shown_annotation_ids(&self) -> Vec<u64> {
        self.doc
            .shown_annotation_ids()
            .iter()
            .map(|id| id.data().as_ffi())
            .collect()
    }

    /// `"linear"`, `"radial"` or `"leader"`, or `undefined` if stale or hidden.
    pub fn annotation_kind(&self, id: u64) -> Option<String> {
        match self.doc.annotation(annotation_id(id))? {
            Annotation::LinearDimension { .. } => Some("linear".to_string()),
            Annotation::RadialDimension { .. } => Some("radial".to_string()),
            Annotation::LeaderText { .. } => Some("leader".to_string()),
        }
    }

    /// Whether a live annotation is detached.
    pub fn annotation_detached(&self, id: u64) -> Option<bool> {
        self.doc.annotation_detached(annotation_id(id))
    }

    /// The `which`-th anchor's node-kind tag (`-1` = free anchor).
    pub fn annotation_anchor_node_kind(&self, id: u64, which: u8) -> Option<i8> {
        let node = self.doc.annotation(annotation_id(id))?.anchor(which)?.node;
        Some(anchor_node_kind_out(node))
    }

    /// The `which`-th anchor's node handle, or `undefined` when it is free.
    pub fn annotation_anchor_node_id(&self, id: u64, which: u8) -> Option<u64> {
        let node = self.doc.annotation(annotation_id(id))?.anchor(which)?.node;
        anchor_node_id_out(node)
    }

    /// The `which`-th anchor's world-space point `[x, y, z]`.
    pub fn annotation_anchor_point(&self, id: u64, which: u8) -> Option<Vec<f64>> {
        let p = self.doc.annotation(annotation_id(id))?.anchor(which)?.point;
        Some(vec![p.x, p.y, p.z])
    }

    /// A linear dimension's or leader text's placement offset `[x, y, z]`.
    pub fn annotation_offset(&self, id: u64) -> Option<Vec<f64>> {
        match self.doc.annotation(annotation_id(id))? {
            Annotation::LinearDimension { offset, .. } | Annotation::LeaderText { offset, .. } => {
                Some(vec![offset.x, offset.y, offset.z])
            }
            Annotation::RadialDimension { .. } => None,
        }
    }

    /// A linear dimension's plane, `[px, py, pz, nx, ny, nz]`.
    pub fn annotation_plane(&self, id: u64) -> Option<Vec<f64>> {
        match self.doc.annotation(annotation_id(id))? {
            Annotation::LinearDimension { plane, .. } => Some(plane_to_slice(plane)),
            _ => None,
        }
    }

    /// A radial dimension's presentation, `"radius"` or `"diameter"`.
    pub fn annotation_radial_kind(&self, id: u64) -> Option<String> {
        match self.doc.annotation(annotation_id(id))? {
            Annotation::RadialDimension { kind, .. } => Some(radial_kind_str(*kind)),
            _ => None,
        }
    }

    /// A radial dimension's captured circle or arc, `[cx, cy, cz, radius,
    /// px, py, pz, nx, ny, nz]`.
    pub fn annotation_curve(&self, id: u64) -> Option<Vec<f64>> {
        match self.doc.annotation(annotation_id(id))? {
            Annotation::RadialDimension { curve, .. } => {
                let mut out = vec![curve.center.x, curve.center.y, curve.center.z, curve.radius];
                out.extend(plane_to_slice(&curve.plane));
                Some(out)
            }
            _ => None,
        }
    }

    /// A radial dimension's leader-line direction `[x, y, z]`.
    pub fn annotation_leader_dir(&self, id: u64) -> Option<Vec<f64>> {
        match self.doc.annotation(annotation_id(id))? {
            Annotation::RadialDimension { leader_dir, .. } => {
                Some(vec![leader_dir.x, leader_dir.y, leader_dir.z])
            }
            _ => None,
        }
    }

    /// A leader-text annotation's text.
    pub fn annotation_text(&self, id: u64) -> Option<String> {
        match self.doc.annotation(annotation_id(id))? {
            Annotation::LeaderText { text, .. } => Some(text.clone()),
            _ => None,
        }
    }

    /// A linear or radial dimension's text override, if set.
    pub fn annotation_text_override(&self, id: u64) -> Option<String> {
        match self.doc.annotation(annotation_id(id))? {
            Annotation::LinearDimension { text_override, .. }
            | Annotation::RadialDimension { text_override, .. } => text_override.clone(),
            Annotation::LeaderText { .. } => None,
        }
    }

    /// An annotation's tag paths, each `/`-joined. Empty for a stale id.
    pub fn annotation_tags(&self, id: u64) -> Vec<String> {
        self.doc
            .annotation_tags(annotation_id(id))
            .iter()
            .map(|segments| segments.join("/"))
            .collect()
    }

    /// Picks the nearest Object face the ray passes through, within the pick
    /// scope when one is set. Definition members are picked through their
    /// instances, which is why this reads objects through the document.
    pub fn pick_face(
        &self,
        ox: f64,
        oy: f64,
        oz: f64,
        dx: f64,
        dy: f64,
        dz: f64,
    ) -> Option<FacePickJs> {
        let ray = PickRay {
            origin: Point3::new(ox, oy, oz),
            direction: kernel::Vec3::new(dx, dy, dz),
        };
        let (source, depth) = self
            .inference
            .pick_face_from(&ray, &|id| self.doc.object(id))?;
        face_pick(source, depth)
    }

    /// The nearest face the ray passes through, ignoring the pick scope.
    pub fn pick_face_geometry(
        &self,
        ox: f64,
        oy: f64,
        oz: f64,
        dx: f64,
        dy: f64,
        dz: f64,
    ) -> Option<FacePickJs> {
        let ray = PickRay {
            origin: Point3::new(ox, oy, oz),
            direction: kernel::Vec3::new(dx, dy, dz),
        };
        let (source, depth) = self
            .inference
            .pick_face_geometry_from(&ray, &|id| self.doc.object(id))?;
        face_pick(source, depth)
    }

    /// Sets the user-hidden objects and instances. This replaces the previous
    /// sets, and hidden geometry is neither picked nor drawn by the caller.
    pub fn set_hidden(&mut self, object_ids: &[u64], instance_ids: &[u64]) {
        let objects: BTreeSet<ObjectId> = object_ids.iter().map(|&h| object_id(h)).collect();
        let instances: BTreeSet<InstanceId> =
            instance_ids.iter().map(|&h| instance_id(h)).collect();
        self.inference
            .reregister_solids(&self.doc, &objects, &instances);
        self.hidden_instances = instances;
    }

    /// Restricts picks to the given objects and instances. An empty scope is
    /// still a scope. A stale id is harmless. The viewer has no editing
    /// session, so the sketch flag has no effect here.
    pub fn set_pick_scope(
        &mut self,
        objects: Vec<u64>,
        instances: Vec<u64>,
        _frame_sketches: bool,
    ) {
        let scope = PickScope {
            objects: objects.iter().map(|&o| object_id(o)).collect(),
            instances: instances.iter().map(|&i| instance_id(i)).collect(),
        };
        self.inference.set_pick_scope(Some(scope));
    }

    /// Clears the pick scope.
    pub fn clear_pick_scope(&mut self) {
        self.inference.set_pick_scope(None);
    }

    /// The visible top-level nodes.
    pub fn top_level_nodes(&self) -> Vec<NodeJs> {
        self.doc
            .top_level_nodes()
            .into_iter()
            .map(node_js)
            .collect()
    }

    /// Handles of all currently visible groups.
    pub fn group_ids(&self) -> Vec<u64> {
        self.doc
            .group_ids()
            .iter()
            .map(|id| id.data().as_ffi())
            .collect()
    }

    /// The direct members of a visible group, in order.
    pub fn group_members(&self, group: u64) -> Vec<NodeJs> {
        self.doc
            .group_members(group_id(group))
            .unwrap_or_default()
            .into_iter()
            .map(node_js)
            .collect()
    }

    /// The containing group of a node, or `None` if it is top-level.
    pub fn node_parent(&self, kind: u8, id: u64) -> Result<Option<u64>, ApiError> {
        let node = node_id(kind, id)?;
        Ok(self.doc.node_parent(node).map(|g| g.data().as_ffi()))
    }

    /// Every visible leaf Object beneath a node, recursively.
    pub fn node_leaf_objects(&self, kind: u8, id: u64) -> Result<Vec<u64>, ApiError> {
        let node = node_id(kind, id)?;
        Ok(self
            .doc
            .leaf_objects_under(node)
            .iter()
            .map(|o| o.data().as_ffi())
            .collect())
    }

    /// A node's tags, each `/`-joined.
    pub fn node_tags(&self, kind: u8, id: u64) -> Result<Vec<String>, ApiError> {
        let node = node_id(kind, id)?;
        let tags = self
            .doc
            .node_tags(node)
            .iter()
            .map(|segments| segments.join("/"))
            .collect();
        Ok(tags)
    }

    /// Every known component definition's member objects that are live.
    pub fn component_member_objects(&self, component: u64) -> Vec<u64> {
        self.doc
            .live_def_members(component_id(component))
            .iter()
            .map(|o| o.data().as_ffi())
            .collect()
    }

    /// A visible object's display name, if it has one.
    pub fn object_name(&self, object: u64) -> Option<String> {
        self.doc.object_name(object_id(object)).map(str::to_string)
    }

    /// A visible group's display name, if it has one.
    pub fn group_name(&self, group: u64) -> Option<String> {
        self.doc.group_name(group_id(group)).map(str::to_string)
    }

    /// An instance's own display name, if it has one.
    pub fn instance_name(&self, instance: u64) -> Option<String> {
        self.doc
            .instance_name(instance_id(instance))
            .map(str::to_string)
    }

    /// A component definition's display name, if it has one.
    pub fn component_name(&self, component: u64) -> Option<String> {
        self.doc
            .component_name(component_id(component))
            .map(str::to_string)
    }

    /// The kinds of every user-hidden node: `0` object, `1` group, `2` instance.
    pub fn user_hidden_kinds(&self) -> Vec<u8> {
        self.doc
            .user_hidden_nodes()
            .iter()
            .map(|n| match n {
                NodeId::Object(_) => 0,
                NodeId::Group(_) => 1,
                NodeId::Instance(_) => 2,
            })
            .collect()
    }

    /// The ids parallel to [`Scene::user_hidden_kinds`].
    pub fn user_hidden_ids(&self) -> Vec<u64> {
        self.doc
            .user_hidden_nodes()
            .iter()
            .map(|n| match n {
                NodeId::Object(id) => id.data().as_ffi(),
                NodeId::Group(id) => id.data().as_ffi(),
                NodeId::Instance(id) => id.data().as_ffi(),
            })
            .collect()
    }

    /// Every known tag path, `/`-joined and sorted.
    pub fn tag_meta_paths(&self) -> Vec<String> {
        self.doc
            .tag_meta()
            .map(|(segments, _)| segments.join("/"))
            .collect()
    }

    /// Hidden-by-default flags parallel to [`Scene::tag_meta_paths`].
    pub fn tag_meta_hidden(&self) -> Vec<u8> {
        self.doc
            .tag_meta()
            .map(|(_, hidden)| u8::from(hidden))
            .collect()
    }

    /// A world node measured along its own axes: `{generation, epoch, origin,
    /// x, y, z, extents, source, mirrored}`.
    ///
    /// # Errors
    /// - `NotPlaced`: the handle is stale, hidden, or not a world node.
    /// - `NoPartFrame`: the node holds no faces to measure.
    pub fn part_frame_json(&self, kind: u8, id: u64) -> Result<String, ApiError> {
        let node = node_id(kind, id)?;
        let occ = self
            .doc
            .occurrence_at(&[], node)
            .ok_or_else(|| ApiError::new("NotPlaced", "no world placement for that node"))?;
        self.frame_json(&occ)
    }

    /// The true size of one part inside a world component instance: the part
    /// frame of the first drawn placement, in the kernel's occurrence order,
    /// of `object` under `instance`, or of the first one at all when none is
    /// drawn ([`Document::drawn_occurrence_under`]; [`Scene::set_hidden`]
    /// says whether the instance is). Same JSON shape as
    /// [`Scene::part_frame_json`].
    ///
    /// # Errors
    /// - `NotPlaced`: `object` is not under the world instance `instance`.
    /// - `NoPartFrame`: the part holds no faces to measure.
    pub fn member_part_frame_json(&self, instance: u64, object: u64) -> Result<String, ApiError> {
        let not_placed = || {
            ApiError::new(
                "NotPlaced",
                "that part is not under that instance in the world",
            )
        };
        let instance = instance_id(instance);
        let drawn = !self.hidden_instances.contains(&instance);
        let row = self
            .doc
            .drawn_occurrence_under(instance, object_id(object), drawn)
            .map_err(|e| match e {
                DocumentError::UnknownInstance => not_placed(),
                other => api_err(&other, &other),
            })?
            .ok_or_else(not_placed)?;
        self.frame_json(&row)
    }

    /// The part frame of one placement, as JSON stamped with the generation
    /// and epoch.
    fn frame_json(&self, occ: &kernel::Occurrence) -> Result<String, ApiError> {
        let mut v = api::commands::parts::part_frame_result(&self.doc, occ)
            .map_err(|e| api_err(&e, &e))?
            .ok_or_else(|| ApiError::new("NoPartFrame", "that node holds no faces to measure"))?;
        v["generation"] = serde_json::json!(self.doc.history_generation());
        v["epoch"] = serde_json::json!(self.doc.document_epoch());
        Ok(v.to_string())
    }

    /// The saved camera, or `undefined` when the document has none.
    pub fn camera_state(&self) -> Option<CameraStateJs> {
        self.doc.camera_state().map(|state| CameraStateJs { state })
    }
}
