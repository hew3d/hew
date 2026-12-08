//! Parity between the two boundary crates: every method `wasm_viewer::Scene`
//! shares with `wasm_api::Scene` answers the same for the same bytes, read
//! through the same wrapper getters.
//!
//! The corpus is every `.hew` file in the repository, plus documents built
//! here for what no committed file holds. `wasm_api` is the oracle: it is
//! asked first, and the viewer is asked the same question. A method that
//! returns a `Result` is compared where `wasm_api` answers `Ok`; a refused
//! call is never made on the viewer, because constructing a JavaScript error
//! panics natively. For the same reason only loadable bytes are loaded.
//!
//! `generation` and `epoch` keys are ignored in JSON results.
//!
//! A comparison of two empty answers proves nothing, so the run also records
//! which methods ever returned something and fails for any that never did,
//! and counts the picks that `set_hidden` and `set_pick_scope` changed. For
//! the reads that leave hidden content out ([`FILTERED`]), only an answer
//! from which something was actually left out counts. For `object_mesh`, at
//! least one compared mesh must be a Smooth surface.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use kernel::{
    Anchor, Annotation, ComponentId, DefRecipe, Document, ImageFormat, ImportNode, ImportScene,
    ImportSceneExtra, ImportSketch, ImportTag, InstanceId, Material, MeshExtra, MeshRecipe, NodeId,
    Pbr, PbrMap, Plane, Point3, Rgba8, Texture, Transform, Vec3,
};
use slotmap::{Key, KeyData};
use wasm_api::Scene as Oracle;
use wasm_viewer::Scene as Viewer;

/// Every shared method that returns something to compare
/// (docs: the viewer's method list).
const SHARED: &[&str] = &[
    // render
    "object_ids",
    "object_mesh",
    "member_mesh",
    "object_is_imported",
    "instance_ids",
    "instance_def",
    "instance_pose",
    "instance_expanded_members",
    "instance_expanded_local_poses",
    "instance_expanded_inherited",
    "instance_expanded_shown",
    "component_ids",
    "component_rendered_sketches",
    "instance_sketch_placements",
    "sketch_ids",
    "sketch_lines",
    "sketch_regions",
    "region_boundary",
    "sketch_is_imported",
    "sketch_owner_object",
    "material_info",
    "material_texture_bytes",
    "material_normal_map_bytes",
    "annotation_ids",
    "shown_annotation_ids",
    "annotation_kind",
    "annotation_detached",
    "annotation_anchor_node_kind",
    "annotation_anchor_node_id",
    "annotation_anchor_point",
    "annotation_offset",
    "annotation_plane",
    "annotation_radial_kind",
    "annotation_curve",
    "annotation_leader_dir",
    "annotation_text",
    "annotation_text_override",
    "annotation_tags",
    // pick (set_pick_scope, clear_pick_scope, set_hidden show through these)
    "pick_face",
    "pick_face_geometry",
    // structure and names
    "top_level_nodes",
    "group_members",
    "group_ids",
    "node_parent",
    "node_leaf_objects",
    "node_tags",
    "component_member_objects",
    "object_name",
    "group_name",
    "instance_name",
    "component_name",
    "user_hidden_kinds",
    "user_hidden_ids",
    "tag_meta_paths",
    "tag_meta_hidden",
    // size and view
    "part_frame_json",
    "camera_state",
];

/// The reads that leave hidden content out. A document where nothing is
/// hidden answers them the same with or without the filter, so a non-empty
/// answer is not coverage: [`Twin::compare_filters`] counts one only when
/// the unfiltered answer, taken from the kernel, holds more.
const FILTERED: &[&str] = &[
    "instance_expanded_shown",
    "component_rendered_sketches",
    "instance_sketch_placements",
    "sketch_ids",
    "shown_annotation_ids",
];

/// Ids no document holds, for the `Option` and list reads of a stale handle.
const STALE: u64 = 0x0000_00ff_0000_fff0;

/// `u64::MAX`: "no inherited material".
const NO_MATERIAL: u64 = u64::MAX;

#[derive(Default)]
struct Coverage {
    seen: BTreeSet<&'static str>,
    /// Rays whose answer `set_hidden` changed.
    hidden_changed: usize,
    /// Rays whose answer the editing scope changed.
    scope_changed: usize,
    /// Pick hits on instanced geometry.
    instance_hits: usize,
    comparisons: usize,
    /// Object meshes drawn as a Smooth surface.
    smoothed_meshes: usize,
}

/// Whether an answer says anything.
trait Telling {
    fn telling(&self) -> bool;
}
impl<T> Telling for Vec<T> {
    fn telling(&self) -> bool {
        !self.is_empty()
    }
}
impl<T: Telling> Telling for Option<T> {
    fn telling(&self) -> bool {
        self.as_ref().is_some_and(Telling::telling)
    }
}
impl Telling for bool {
    fn telling(&self) -> bool {
        *self
    }
}
impl Telling for String {
    fn telling(&self) -> bool {
        !self.is_empty()
    }
}
macro_rules! always_telling {
    ($($t:ty),*) => {$(impl Telling for $t {
        fn telling(&self) -> bool { true }
    })*};
}
always_telling!(u64, i8, f64);

/// Compare one method whose two return types are the same.
macro_rules! same {
    ($t:expr, $method:ident ( $($arg:expr),* )) => {{
        let want = $t.oracle.$method($($arg),*);
        let got = $t.viewer.$method($($arg),*);
        $t.check(stringify!($method), format!("{:?}", ($($arg,)*)), &want, &got, want.telling());
        want
    }};
}

/// Compare one method through an extractor, for the wrapper types, which each
/// crate defines for itself.
macro_rules! same_as {
    ($t:expr, $extract:ident, $method:ident ( $($arg:expr),* )) => {{
        let want = $extract!($t.oracle.$method($($arg),*));
        let got = $extract!($t.viewer.$method($($arg),*));
        $t.check(stringify!($method), format!("{:?}", ($($arg,)*)), &want, &got, want.telling());
        want
    }};
}

/// Compare a `Result` method where the oracle answers `Ok`.
macro_rules! same_ok {
    ($t:expr, $method:ident ( $($arg:expr),* )) => {{
        match $t.oracle.$method($($arg),*) {
            Ok(want) => {
                let got = $t.viewer.$method($($arg),*).expect(stringify!($method));
                $t.check(stringify!($method), format!("{:?}", ($($arg,)*)), &want, &got, want.telling());
                Some(want)
            }
            Err(_) => None,
        }
    }};
}

#[derive(Debug, Clone, PartialEq)]
struct Mesh {
    positions: Vec<f32>,
    normals: Vec<f32>,
    indices: Vec<u32>,
    colors: Vec<f32>,
    uvs: Vec<f32>,
    group_material_ids: Vec<u64>,
    group_starts: Vec<u32>,
    group_counts: Vec<u32>,
    group_backs: Vec<u8>,
    edge_positions: Vec<f32>,
    soft_edge_positions: Vec<f32>,
    tangent_edge_positions: Vec<f32>,
    cage_edge_positions: Vec<f32>,
    watertight: bool,
}

macro_rules! mesh {
    ($e:expr) => {{
        let m = $e;
        Mesh {
            positions: m.positions(),
            normals: m.normals(),
            indices: m.indices(),
            colors: m.colors(),
            uvs: m.uvs(),
            group_material_ids: m.group_material_ids(),
            group_starts: m.group_starts(),
            group_counts: m.group_counts(),
            group_backs: m.group_backs(),
            edge_positions: m.edge_positions(),
            soft_edge_positions: m.soft_edge_positions(),
            tangent_edge_positions: m.tangent_edge_positions(),
            cage_edge_positions: m.cage_edge_positions(),
            watertight: m.watertight(),
        }
    }};
}

#[derive(Debug, Clone, PartialEq)]
struct MaterialFacts {
    name: String,
    rgba: [u8; 4],
    has_texture: bool,
    world: [f64; 2],
    has_pbr: bool,
    metallic: f32,
    roughness: f32,
    has_normal_map: bool,
}
always_telling!(MaterialFacts);

macro_rules! material {
    ($e:expr) => {
        $e.map(|m| MaterialFacts {
            name: m.name(),
            rgba: [m.r(), m.g(), m.b(), m.a()],
            has_texture: m.has_texture(),
            world: [m.world_w(), m.world_h()],
            has_pbr: m.has_pbr(),
            metallic: m.metallic(),
            roughness: m.roughness(),
            has_normal_map: m.has_normal_map(),
        })
    };
}

macro_rules! nodes {
    ($e:expr) => {
        $e.iter()
            .map(|n| (n.kind(), n.id()))
            .collect::<Vec<(String, u64)>>()
    };
}

/// `(object, face, instance, depth)`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Hit {
    object: u64,
    face: u64,
    instance: Option<u64>,
    depth: f64,
}
always_telling!(Hit);

impl Hit {
    /// The `(objects, instances)` lists that name this hit's world owner.
    fn owner(&self) -> (Vec<u64>, Vec<u64>) {
        match self.instance {
            Some(i) => (vec![], vec![i]),
            None => (vec![self.object], vec![]),
        }
    }
}

macro_rules! hit {
    ($e:expr) => {
        $e.map(|h| Hit {
            object: h.object(),
            face: h.face(),
            instance: h.instance(),
            depth: h.depth(),
        })
    };
}

macro_rules! sketch_placements {
    ($e:expr) => {{
        let p = $e;
        let (len, empty) = (p.len(), p.is_empty());
        assert_eq!(len == 0, empty);
        let sketches = p.sketches();
        assert_eq!(sketches.len(), len);
        (!empty).then(|| (Placed(sketches, p.poses())))
    }};
}

#[derive(Debug, Clone, PartialEq)]
struct Placed(Vec<u64>, Vec<f64>);
always_telling!(Placed);

#[derive(Debug, Clone, PartialEq)]
struct Camera {
    projection: String,
    fov_deg: f64,
    parallel_height: f64,
    eye: [f64; 3],
    target: [f64; 3],
    up: [f64; 3],
}
always_telling!(Camera);

macro_rules! camera {
    ($e:expr) => {
        $e.map(|c| Camera {
            projection: c.projection(),
            fov_deg: c.fov_deg(),
            parallel_height: c.parallel_height(),
            eye: [c.eye_x(), c.eye_y(), c.eye_z()],
            target: [c.target_x(), c.target_y(), c.target_z()],
            up: [c.up_x(), c.up_y(), c.up_z()],
        })
    };
}

fn without_clock(mut v: serde_json::Value) -> serde_json::Value {
    match &mut v {
        serde_json::Value::Object(map) => {
            map.remove("generation");
            map.remove("epoch");
            for child in map.values_mut() {
                *child = without_clock(child.take());
            }
        }
        serde_json::Value::Array(items) => {
            for child in items {
                *child = without_clock(child.take());
            }
        }
        _ => {}
    }
    v
}

type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add_scaled(a: V3, b: V3, s: f64) -> V3 {
    [a[0] + b[0] * s, a[1] + b[1] * s, a[2] + b[2] * s]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn length(a: V3) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}
fn apply(pose: &[f64], p: V3) -> V3 {
    let row = |r: usize| {
        pose[4 * r] * p[0] + pose[4 * r + 1] * p[1] + pose[4 * r + 2] * p[2] + pose[4 * r + 3]
    };
    [row(0), row(1), row(2)]
}

/// A drawn leaf: `(object, local pose, instance pose)`.
type Placement = (u64, Option<Vec<f64>>, Option<Vec<f64>>);

#[derive(Debug, Clone, Copy)]
struct Ray {
    origin: V3,
    dir: V3,
}

struct Twin {
    name: String,
    oracle: Oracle,
    viewer: Viewer,
    coverage: Coverage,
    /// The loaded document itself, read for what a filtered answer left out.
    truth: Document,
}

impl Twin {
    fn new() -> Twin {
        Twin {
            name: String::new(),
            oracle: Oracle::new(),
            viewer: Viewer::new(),
            coverage: Coverage::default(),
            truth: Document::new(),
        }
    }

    #[track_caller]
    fn check<T: PartialEq + std::fmt::Debug>(
        &mut self,
        method: &'static str,
        args: String,
        want: &T,
        got: &T,
        telling: bool,
    ) {
        self.coverage.comparisons += 1;
        if telling && !FILTERED.contains(&method) {
            self.coverage.seen.insert(method);
        }
        if want != got {
            let clip = |v: &T| format!("{v:?}").chars().take(400).collect::<String>();
            panic!(
                "{}: {method}{args} differs\n wasm_api: {}\n   viewer: {}",
                self.name,
                clip(want),
                clip(got)
            );
        }
    }

    fn load(&mut self, name: &str, bytes: &[u8]) {
        self.name = name.to_string();
        assert!(self.oracle.load(bytes).is_ok(), "{name}: wasm_api load");
        assert!(self.viewer.load(bytes).is_ok(), "{name}: viewer load");
        self.truth = Document::load(bytes).expect("kernel load");
    }

    fn cover_filter(&mut self, method: &'static str, left_something_out: bool) {
        assert!(
            FILTERED.contains(&method),
            "{method} is not a filtered read"
        );
        if left_something_out {
            self.coverage.seen.insert(method);
        }
    }

    /// Records which of the [`FILTERED`] reads this document puts to the
    /// test: those whose compared answer is shorter than (or, for the shown
    /// flags, a mix within) what the kernel holds before the filter.
    fn compare_filters(&mut self) {
        let sketches = self.oracle.sketch_ids().len();
        self.cover_filter(
            "sketch_ids",
            sketches > 0 && sketches < self.truth.sketch_ids().len(),
        );

        let shown = self.oracle.shown_annotation_ids().len();
        self.cover_filter(
            "shown_annotation_ids",
            shown > 0 && shown < self.oracle.annotation_ids().len(),
        );

        for component in self.oracle.component_ids() {
            let id = ComponentId::from(KeyData::from_ffi(component));
            let all = self
                .truth
                .def_rendered_sketches(id)
                .map_or(0, |(s, _)| s.len());
            let drawn = self.oracle.component_rendered_sketches(component).len();
            self.cover_filter("component_rendered_sketches", drawn > 0 && drawn < all);
        }

        for instance in self.oracle.instance_ids() {
            let flags = self.oracle.instance_expanded_shown(instance);
            self.cover_filter(
                "instance_expanded_shown",
                flags.contains(&0) && flags.contains(&1),
            );

            let id = InstanceId::from(KeyData::from_ffi(instance));
            let Some(def) = self.truth.instance_def(id) else {
                continue;
            };
            let placed = self.oracle.instance_sketch_placements(instance).len();
            // Only what hidden nesting leaves out: tagged sketches are not
            // counted on either side.
            let all = nested_untagged_sketches(&self.truth, def);
            self.cover_filter("instance_sketch_placements", placed > 0 && placed < all);
        }
    }

    fn part_frame(&mut self, kind: u8, id: u64) {
        let Ok(want) = self.oracle.part_frame_json(kind, id) else {
            return;
        };
        let got = self
            .viewer
            .part_frame_json(kind, id)
            .expect("part_frame_json");
        let parse =
            |s: &str| without_clock(serde_json::from_str(s).expect("part_frame_json is JSON"));
        self.check(
            "part_frame_json",
            format!("({kind}, {id})"),
            &parse(&want),
            &parse(&got),
            true,
        );
    }

    fn node(&mut self, kind: u8, id: u64) {
        same_ok!(self, node_parent(kind, id));
        same_ok!(self, node_leaf_objects(kind, id));
        same_ok!(self, node_tags(kind, id));
        self.part_frame(kind, id);
    }

    /// Every non-pick read of the loaded document.
    fn compare_reads(&mut self) {
        self.compare_filters();
        let objects = same!(self, object_ids());
        let instances = same!(self, instance_ids());
        let components = same!(self, component_ids());
        let mut sketches: BTreeSet<u64> = same!(self, sketch_ids()).into_iter().collect();
        let groups = same!(self, group_ids());
        same_as!(self, nodes, top_level_nodes());
        same!(self, user_hidden_kinds());
        same!(self, user_hidden_ids());
        same!(self, tag_meta_paths());
        same!(self, tag_meta_hidden());
        same_as!(self, camera, camera_state());

        let mut all_objects: BTreeSet<u64> = objects.iter().copied().collect();
        let mut inherited_pairs: BTreeSet<(u64, u64)> = BTreeSet::new();

        for &component in components.iter().chain([&STALE]) {
            same!(self, component_name(component));
            all_objects.extend(same!(self, component_member_objects(component)));
            sketches.extend(same!(self, component_rendered_sketches(component)));
        }
        for &instance in instances.iter().chain([&STALE]) {
            same!(self, instance_def(instance));
            same!(self, instance_pose(instance));
            same!(self, instance_name(instance));
            let leaves = same!(self, instance_expanded_members(instance));
            same!(self, instance_expanded_local_poses(instance));
            let inherited = same!(self, instance_expanded_inherited(instance));
            same!(self, instance_expanded_shown(instance));
            inherited_pairs.extend(leaves.iter().copied().zip(inherited));
            all_objects.extend(leaves);
            if let Some(placed) = same_as!(
                self,
                sketch_placements,
                instance_sketch_placements(instance)
            ) {
                sketches.extend(placed.0);
            }
            self.node(2, instance);
        }
        for &group in groups.iter().chain([&STALE]) {
            same!(self, group_name(group));
            for (kind, id) in same_as!(self, nodes, group_members(group)) {
                if kind == "object" {
                    all_objects.insert(id);
                }
            }
            self.node(1, group);
        }

        let mut materials: BTreeSet<u64> = self.oracle.material_ids().into_iter().collect();
        for &object in all_objects.iter().chain([&STALE]) {
            same!(self, object_name(object));
            same!(self, object_is_imported(object));
            self.node(0, object);
            self.mesh(object, None);
            self.mesh(object, Some(NO_MATERIAL));
        }
        for (object, inherited) in inherited_pairs {
            self.mesh(object, Some(inherited));
        }
        // A member under each palette material, so an inherited material
        // the viewer dropped shows.
        if let Some(&first) = all_objects.iter().next() {
            for &m in &materials {
                self.mesh(first, Some(m));
            }
        }
        materials.insert(STALE);
        for &m in &materials {
            same_as!(self, material, material_info(m));
            same!(self, material_texture_bytes(m));
            same!(self, material_normal_map_bytes(m));
        }

        for &sketch in sketches.iter().chain([&STALE]) {
            same!(self, sketch_is_imported(sketch));
            same!(self, sketch_owner_object(sketch));
            same_ok!(self, sketch_lines(sketch));
            for region in same_ok!(self, sketch_regions(sketch)).unwrap_or_default() {
                same_ok!(self, region_boundary(sketch, region));
            }
        }

        let mut annotations: BTreeSet<u64> = same!(self, annotation_ids()).into_iter().collect();
        annotations.extend(same!(self, shown_annotation_ids()));
        for &a in annotations.iter().chain([&STALE]) {
            same!(self, annotation_kind(a));
            same!(self, annotation_detached(a));
            for which in 0..3u8 {
                same!(self, annotation_anchor_node_kind(a, which));
                same!(self, annotation_anchor_node_id(a, which));
                same!(self, annotation_anchor_point(a, which));
            }
            same!(self, annotation_offset(a));
            same!(self, annotation_plane(a));
            same!(self, annotation_radial_kind(a));
            same!(self, annotation_curve(a));
            same!(self, annotation_leader_dir(a));
            same!(self, annotation_text(a));
            same!(self, annotation_text_override(a));
            same!(self, annotation_tags(a));
        }
    }

    fn mesh(&mut self, object: u64, inherited: Option<u64>) {
        let (method, want, got) = match inherited {
            None => {
                let Ok(want) = self.oracle.object_mesh(object) else {
                    return;
                };
                let got = self.viewer.object_mesh(object).expect("object_mesh");
                ("object_mesh", mesh!(want), mesh!(got))
            }
            Some(m) => {
                let Ok(want) = self.oracle.member_mesh(object, m) else {
                    return;
                };
                let got = self.viewer.member_mesh(object, m).expect("member_mesh");
                ("member_mesh", mesh!(want), mesh!(got))
            }
        };
        let telling = !want.positions.is_empty();
        if inherited.is_none() && !want.cage_edge_positions.is_empty() {
            self.coverage.smoothed_meshes += 1;
        }
        self.check(
            method,
            format!("({object}, {inherited:?})"),
            &want,
            &got,
            telling,
        );
    }

    /// Rays aimed at what the oracle draws: head on and at a slant through
    /// sample triangles of every placement, and through the centers of
    /// every pair of placements, so many cross more than one owner.
    fn rays(&mut self) -> Vec<Ray> {
        let mut placements: Vec<Placement> = Vec::new();
        for o in self.oracle.object_ids() {
            placements.push((o, None, None));
        }
        for i in self.oracle.instance_ids() {
            let pose = self.oracle.instance_pose(i);
            let leaves = self.oracle.instance_expanded_members(i);
            let locals = self.oracle.instance_expanded_local_poses(i);
            for (k, leaf) in leaves.into_iter().enumerate() {
                placements.push((
                    leaf,
                    Some(locals[12 * k..12 * k + 12].to_vec()),
                    pose.clone(),
                ));
            }
        }
        // Enough for every owner in a hand-sized file; a large one is sampled.
        let stride = placements.len().div_ceil(24).max(1);

        let mut rays = Vec::new();
        let mut centers: Vec<V3> = Vec::new();
        let mut reach = 1.0_f64;
        for (object, local, pose) in placements.into_iter().step_by(stride) {
            let Ok(m) = self.oracle.object_mesh(object) else {
                continue;
            };
            let (positions, indices) = (m.positions(), m.indices());
            let world: Vec<V3> = positions
                .as_chunks::<3>()
                .0
                .iter()
                .map(|c| {
                    let mut p = [f64::from(c[0]), f64::from(c[1]), f64::from(c[2])];
                    if let Some(l) = &local {
                        p = apply(l, p);
                    }
                    if let Some(w) = &pose {
                        p = apply(w, p);
                    }
                    p
                })
                .collect();
            if world.is_empty() {
                continue;
            }
            let mut lo = world[0];
            let mut hi = world[0];
            for p in &world {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
            reach = reach.max(2.0 * length(sub(hi, lo)));
            centers.push(add_scaled(lo, sub(hi, lo), 0.5));
            let triangles = indices.len() / 3;
            for n in 0..triangles.min(6) {
                let t = n * triangles / triangles.min(6);
                let [a, b, c] = [0, 1, 2].map(|k| world[indices[3 * t + k] as usize]);
                let normal = cross(sub(b, a), sub(c, a));
                if length(normal) < 1e-12 {
                    continue;
                }
                let normal = add_scaled([0.0; 3], normal, 1.0 / length(normal));
                let mid = [0, 1, 2].map(|k| (a[k] + b[k] + c[k]) / 3.0);
                let slant = add_scaled(normal, [0.31, -0.17, 0.23], 1.0);
                for toward in [normal, slant] {
                    rays.push(Ray {
                        origin: add_scaled(mid, toward, 0.05 * reach),
                        dir: add_scaled([0.0; 3], toward, -1.0),
                    });
                }
            }
        }
        for (i, &a) in centers.iter().enumerate() {
            for &b in &centers[i + 1..] {
                let d = sub(b, a);
                if length(d) < 1e-9 {
                    continue;
                }
                let d = add_scaled([0.0; 3], d, 1.0 / length(d));
                rays.push(Ray {
                    origin: add_scaled(a, d, -4.0 * reach),
                    dir: d,
                });
                rays.push(Ray {
                    origin: add_scaled(b, d, 4.0 * reach),
                    dir: add_scaled([0.0; 3], d, -1.0),
                });
            }
        }
        for &c in &centers {
            for axis in 0..3 {
                for sign in [-1.0, 1.0] {
                    let mut dir = [0.0; 3];
                    dir[axis] = sign;
                    rays.push(Ray {
                        origin: add_scaled(c, dir, -4.0 * reach),
                        dir,
                    });
                }
            }
        }
        // And one that hits nothing.
        rays.push(Ray {
            origin: [0.0, 0.0, 1.0e6],
            dir: [0.0, 0.0, 1.0],
        });
        rays
    }

    fn pick(&mut self, r: Ray) -> (Option<Hit>, Option<Hit>) {
        let ([ox, oy, oz], [dx, dy, dz]) = (r.origin, r.dir);
        let face = same_as!(self, hit, pick_face(ox, oy, oz, dx, dy, dz));
        let geometry = same_as!(self, hit, pick_face_geometry(ox, oy, oz, dx, dy, dz));
        (face, geometry)
    }

    fn picks(&mut self, rays: &[Ray]) -> Vec<(Option<Hit>, Option<Hit>)> {
        rays.iter().map(|&r| self.pick(r)).collect()
    }

    fn set_hidden(&mut self, objects: &[u64], instances: &[u64]) {
        self.oracle.set_hidden(objects, instances);
        self.viewer.set_hidden(objects, instances);
    }

    fn set_scope(&mut self, objects: &[u64], instances: &[u64], frame_sketches: bool) {
        self.oracle
            .set_pick_scope(objects.to_vec(), instances.to_vec(), frame_sketches);
        self.viewer
            .set_pick_scope(objects.to_vec(), instances.to_vec(), frame_sketches);
    }

    fn clear_scope(&mut self) {
        self.oracle.clear_pick_scope();
        self.viewer.clear_pick_scope();
    }

    /// Picks as loaded, with owners hidden, and under editing scopes.
    /// Returns a scope that changed some pick, if the document has one.
    fn compare_picks(&mut self) -> Option<(Vec<u64>, Vec<u64>)> {
        let rays = self.rays();
        let base = self.picks(&rays);
        self.coverage.instance_hits += base
            .iter()
            .filter(|(f, _)| f.is_some_and(|h| h.instance.is_some()))
            .count();

        // Every owner some ray reaches first.
        let mut owners: BTreeMap<(Vec<u64>, Vec<u64>), usize> = BTreeMap::new();
        for (i, (face, _)) in base.iter().enumerate() {
            if let Some(h) = face {
                owners.entry(h.owner()).or_insert(i);
            }
        }
        let all_objects: Vec<u64> = owners.keys().flat_map(|(o, _)| o.clone()).collect();
        let all_instances: Vec<u64> = owners.keys().flat_map(|(_, i)| i.clone()).collect();

        let half = |ids: &[u64]| ids.iter().copied().step_by(2).collect::<Vec<_>>();
        self.set_hidden(&half(&all_objects), &half(&all_instances));
        let after = self.picks(&rays);
        self.coverage.hidden_changed += base.iter().zip(&after).filter(|(a, b)| a != b).count();
        // Hiding changes nothing the renderer reads, in either crate.
        self.compare_reads();
        self.set_hidden(&all_objects, &all_instances);
        self.picks(&rays);
        // The set is replaced, not accumulated, and clears.
        self.set_hidden(&[STALE], &[STALE]);
        assert_eq!(self.picks(&rays), base, "{}: unhidden picks", self.name);
        self.set_hidden(&[], &[]);
        assert_eq!(self.picks(&rays), base, "{}: unhidden picks", self.name);

        // For a few owners: hide the first one on a ray to learn what lies
        // behind it, then scope the pick to that, so the scope has to win
        // over a nearer face.
        let mut scoped = 0;
        let mut telling = None;
        for ((objects, instances), &i) in &owners {
            if scoped == 8 {
                break;
            }
            self.set_hidden(objects, instances);
            let behind = self.pick(rays[i]).0;
            self.set_hidden(&[], &[]);
            let Some(behind) = behind else { continue };
            let (objects, instances) = behind.owner();
            for frame_sketches in [false, true] {
                self.set_scope(&objects, &instances, frame_sketches);
                let got = self.picks(&rays);
                let changed = base.iter().zip(&got).filter(|(a, b)| a.0 != b.0).count();
                self.coverage.scope_changed += changed;
                if changed > 0 {
                    telling = Some((objects.clone(), instances.clone()));
                }
            }
            // A scope together with hidden owners.
            self.set_hidden(&half(&all_objects), &half(&all_instances));
            self.picks(&rays);
            self.set_hidden(&[], &[]);
            scoped += 1;
        }
        // An empty scope is a scope; an unknown id is harmless.
        self.set_scope(&[], &[], false);
        self.picks(&rays);
        self.set_scope(&[STALE], &[STALE], false);
        self.picks(&rays);
        self.set_scope(&all_objects, &all_instances, false);
        self.picks(&rays);
        // Cleared from a scope that shows, so a clear that does nothing does
        // too.
        if let Some((objects, instances)) = &telling {
            self.set_scope(objects, instances, false);
            self.picks(&rays);
        }
        self.clear_scope();
        assert_eq!(self.picks(&rays), base, "{}: cleared scope", self.name);
        telling
    }

    /// Leaves hidden owners and a scope in place, so the next load has to
    /// drop them.
    fn leave_state_behind(&mut self, scope: Option<(Vec<u64>, Vec<u64>)>) {
        let objects: Vec<u64> = self.oracle.object_ids();
        let instances: Vec<u64> = self.oracle.instance_ids();
        self.set_hidden(&objects, &instances);
        let (objects, instances) = scope.unwrap_or((objects, instances));
        self.set_scope(&objects, &instances, false);
    }
}

/// The drawn sketches of `def` and of every definition nested in it,
/// whether or not the member that nests it is hidden.
fn nested_untagged_sketches(doc: &Document, def: ComponentId) -> usize {
    fn node(doc: &Document, n: NodeId) -> usize {
        match n {
            NodeId::Object(_) => 0,
            NodeId::Group(g) => doc
                .group_members(g)
                .unwrap_or_default()
                .into_iter()
                .map(|n| node(doc, n))
                .sum(),
            NodeId::Instance(i) => doc
                .instance_def(i)
                .map_or(0, |d| nested_untagged_sketches(doc, d)),
        }
    }
    let own = doc.def_rendered_sketches(def).map_or(0, |(sketches, _)| {
        sketches
            .into_iter()
            .filter(|&s| doc.sketch(s).is_some() && !doc.sketch_tags_hidden(s))
            .count()
    });
    let nested: usize = doc
        .def_member_nodes(def)
        .unwrap_or_default()
        .into_iter()
        .map(|n| node(doc, n))
        .sum();
    own + nested
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every `.hew` file under `app/` and `crates/`.
fn corpus() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read_dir") {
            let path = entry.expect("entry").path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if path.is_dir() {
                if !matches!(
                    name,
                    "node_modules"
                        | "target"
                        | "dist"
                        | "test-results"
                        | "pkg"
                        | "pkg-viewer"
                        // Generated, untracked E2E fixtures, among them files
                        // that are refused on purpose.
                        | ".generated"
                ) {
                    walk(&path, out);
                }
            } else if path.extension().is_some_and(|e| e == "hew") {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(&repo_root().join("app"), &mut out);
    walk(&repo_root().join("crates"), &mut out);
    out.sort();
    out
}

// --------------------------------------------------- built documents

fn square(scene: &mut Oracle, min: V3, side: f64) -> u64 {
    let [x, y, z] = min;
    let sketch = scene
        .begin_sketch_on_plane(0.0, 0.0, z, 0.0, 0.0, 1.0)
        .expect("sketch");
    let c = [(x, y), (x + side, y), (x + side, y + side), (x, y + side)];
    for i in 0..4 {
        let ((ax, ay), (bx, by)) = (c[i], c[(i + 1) % 4]);
        scene
            .sketch_add_segment(sketch, ax, ay, z, bx, by, z)
            .expect("segment");
    }
    sketch
}

fn cube(scene: &mut Oracle, min: V3, side: f64) -> u64 {
    let sketch = square(scene, min, side);
    let region = scene.sketch_regions(sketch).expect("regions")[0];
    scene.extrude_region(sketch, region, side).expect("extrude")
}

/// What no committed file is sure to hold: a loose sketch, a line drawn on a
/// face (an object-owned sketch), a drawing inside a component, every
/// annotation kind (overridden and detached too), PBR and textured
/// materials, inherited materials, hidden parts, nested groups, and parts
/// stacked along a ray.
fn built_document() -> Vec<u8> {
    let mut s = Oracle::new();
    let a = cube(&mut s, [0.0, 0.0, 0.0], 1.0);
    let b = cube(&mut s, [0.0, 0.0, 2.0], 1.0);
    let c = cube(&mut s, [0.0, 0.0, 4.0], 1.0);
    s.set_node_name(0, a, Some("A".into())).expect("name");

    let png = include_bytes!("../../../app/public/samples/cafe-table.hew");
    let image = stored_entry(png, "textures/tex_0.jpg");
    let textured = s
        .add_texture_material("Wood".into(), 255, 255, 255, 255, &image, 1, 0.5, 0.25)
        .expect("texture");
    let shiny = s
        .add_material("Brass".into(), 200, 170, 80, 255)
        .expect("material");
    s.set_material_pbr(shiny, 0.9, 0.2).expect("pbr");
    s.set_object_material(a, textured).expect("paint object");

    // An open line on the top face of the cube at z = 4..5: it splits
    // nothing, so the cube keeps it as a sketch it owns.
    let top = s
        .pick_face_geometry(0.5, 0.5, 9.0, 0.0, 0.0, -1.0)
        .expect("top face");
    assert_eq!(top.object(), c);
    let draft = s.draft_begin_face(c, top.face(), "Line").expect("draft");
    s.draft_add_segment(draft, 0.2, 0.5, 5.0, 0.8, 0.5, 5.0)
        .expect("line on face");
    s.draft_end(draft).expect("draft end");

    // A loose sketch, and a nested group.
    square(&mut s, [3.0, 3.0, 0.0], 0.5);
    let d = cube(&mut s, [5.0, 0.0, 0.0], 0.5);
    let e = cube(&mut s, [6.0, 0.0, 0.0], 0.5);
    let f = cube(&mut s, [7.0, 0.0, 0.0], 0.5);
    let inner = s.group_nodes(&[0, 0], &[d, e]).expect("inner group");
    let outer = s.group_nodes(&[1, 0], &[inner, f]).expect("outer group");
    s.set_node_name(1, outer, Some("Outer".into()))
        .expect("name");

    // A definition with two solids, placed twice, one placement painted.
    let m = cube(&mut s, [10.0, 0.0, 0.0], 1.0);
    let n = cube(&mut s, [10.0, 0.0, 2.0], 1.0);
    let instance = s.make_component(&[0, 0], &[m, n]).expect("component");
    let def = s.instance_def(instance).expect("def");
    s.set_component_name(def, Some("Pair".into()))
        .expect("name");
    let other = s
        .place_instance(def, &[1., 0., 0., 0., 0., 1., 0., 3., 0., 0., 1., 0.])
        .expect("place");
    s.set_instance_material(other, shiny).expect("paint");
    // Lines drawn inside the component.
    let drawing = s
        .begin_sketch_on_plane_in_instance(instance, 0.0, 0.0, 5.0, 0.0, 0.0, 1.0)
        .expect("component sketch");
    let corners = [(10.0, 0.0), (11.0, 0.0), (11.0, 1.0)];
    for i in 0..3 {
        let ((ax, ay), (bx, by)) = (corners[i], corners[(i + 1) % 3]);
        s.sketch_add_segment(drawing, ax, ay, 5.0, bx, by, 5.0)
            .expect("segment");
    }

    let plane = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    s.add_linear_dimension(
        0,
        a,
        &[0.0, 0.0, 1.0],
        0,
        b,
        &[0.0, 0.0, 2.0],
        &[-0.5, 0.0, 0.0],
        &[0.0, 0.0, 1.0, 0.0, 1.0, 0.0],
        Some("gap".into()),
    )
    .expect("linear");
    s.add_radial_dimension(
        0,
        a,
        &[1.0, 0.5, 1.0],
        "radius",
        &[0.5, 0.5, 1.0],
        0.5,
        &plane,
        &[1.0, 0.0, 0.0],
        None,
    )
    .expect("radial");
    s.add_leader_text(0, c, &[0.0, 0.0, 5.0], &[0.0, 0.5, 0.5], "top".into())
        .expect("leader");
    // Deleting an anchor's object detaches the annotation.
    let doomed = cube(&mut s, [12.0, 0.0, 0.0], 0.3);
    s.add_leader_text(
        0,
        doomed,
        &[12.0, 0.0, 0.3],
        &[0.0, 0.0, 0.5],
        "gone".into(),
    )
    .expect("leader");
    s.delete_node(0, doomed).expect("delete");

    s.add_node_tag(0, c, vec!["Top".into()]).expect("tag");
    s.add_node_tag(2, other, vec!["Spare".into(), "Copy".into()])
        .expect("tag");
    s.set_tag_hidden("Top".into(), true).expect("hide tag");
    s.set_node_user_hidden(0, e, true).expect("hide");
    s.set_camera_state(
        "parallel",
        45.0,
        3.5,
        Box::new([5.0, -5.0, 5.0]),
        Box::new([0.0, 0.0, 1.0]),
        Box::new([0.0, 0.0, 1.0]),
    )
    .expect("camera");

    // A Smooth surface, which `object_mesh` draws and the cage does not.
    let mut doc = Document::load(&s.save()).expect("reload");
    let smoothed = doc
        .visible_object_ids()
        .into_iter()
        .find(|&o| doc.object_name(o) == Some("A"))
        .expect("A");
    assert_eq!(smoothed.data().as_ffi(), a);
    doc.set_smooth_level(smoothed, 2).expect("smooth");
    doc.save()
}

/// What only an import brings: a mesh and a drawing still marked imported, a
/// material with a normal map, and annotations carrying tags.
fn imported_document() -> Vec<u8> {
    let png = include_bytes!("../../../app/public/samples/cafe-table.hew");
    let image = stored_entry(png, "textures/tex_0.jpg");
    let map = PbrMap {
        image: image.clone(),
        format: ImageFormat::Jpeg,
    };
    let material = Material {
        name: "Bumpy".into(),
        color: Rgba8 {
            r: 200,
            g: 200,
            b: 200,
            a: 128,
        },
        texture: Some(Texture {
            image,
            format: ImageFormat::Jpeg,
            world_size: [0.5, 0.25],
        }),
        pbr: Some(Pbr {
            metallic: 0.5,
            roughness: 0.4,
            normal_map: Some(map),
            ..Pbr::PLAIN
        }),
    };
    let p = Point3::new;
    // A unit tetrahedron, faces wound outward.
    let mesh = MeshRecipe {
        name: "tetra".into(),
        positions: vec![
            p(0.0, 0.0, 0.0),
            p(1.0, 0.0, 0.0),
            p(0.0, 1.0, 0.0),
            p(0.0, 0.0, 1.0),
        ],
        faces: vec![vec![0, 2, 1], vec![0, 1, 3], vec![1, 2, 3], vec![0, 3, 2]],
        face_materials: vec![0, u32::MAX, u32::MAX, u32::MAX],
        face_uv_frames: vec![None; 4],
        face_holes: vec![Vec::new(); 4],
        base_material: u32::MAX,
        tags: Vec::new(),
        extra: MeshExtra::default(),
    };
    let floor =
        Plane::from_point_normal(p(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).expect("plane");
    let note = Annotation::LeaderText {
        anchor: Anchor {
            node: None,
            point: p(0.0, 0.0, 1.0),
        },
        offset: Vec3::new(0.0, 0.0, 0.5),
        text: "note".into(),
    };
    let scene = ImportScene {
        materials: vec![material],
        defs: Vec::new(),
        roots: vec![ImportNode::Mesh(mesh)],
        guides: Vec::new(),
        tags: vec![ImportTag {
            path: vec!["Notes".into()],
            hidden: false,
        }],
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: ImportSceneExtra {
            sketches: vec![ImportSketch {
                plane: floor,
                def: None,
                group: None,
                segments: vec![[p(2.0, 0.0, 0.0), p(3.0, 0.0, 0.0)]],
                curves: Vec::new(),
                filled: Vec::new(),
                tags: Vec::new(),
                imported: false,
            }],
            attrs: Vec::new(),
            annotations: vec![note],
            annotation_tags: vec![vec![vec!["Notes".into()]]],
            native: false,
        },
    };
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, Vec::new()).expect("ingest");
    assert!(report.skipped.is_empty(), "the recipe builds whole");
    doc.save()
}

/// Hidden content that reaches each of the [`FILTERED`] reads, beside shown
/// content of the same kind: in a definition, a tagged part and sketch, and
/// nested placements hidden by eye and by tag, each holding a drawing; in
/// the world, a user-hidden and a tag-hidden group holding a sketch, and a
/// tagged sketch and annotation. Built as an import, the one way a sketch or
/// an annotation gets a tag.
fn hidden_document() -> Vec<u8> {
    let p = Point3::new;
    let secret = || vec![vec!["Secret".to_string()]];
    let tetra = |name: &str, x: f64, tags: Vec<Vec<String>>| MeshRecipe {
        name: name.into(),
        positions: vec![
            p(x, 0.0, 0.0),
            p(x + 1.0, 0.0, 0.0),
            p(x, 1.0, 0.0),
            p(x, 0.0, 1.0),
        ],
        faces: vec![vec![0, 2, 1], vec![0, 1, 3], vec![1, 2, 3], vec![0, 3, 2]],
        face_materials: vec![u32::MAX; 4],
        face_uv_frames: vec![None; 4],
        face_holes: vec![Vec::new(); 4],
        base_material: u32::MAX,
        tags,
        extra: MeshExtra::default(),
    };
    let floor =
        Plane::from_point_normal(p(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).expect("plane");
    let line =
        |x: f64, def: Option<usize>, group: Option<u64>, tags: Vec<Vec<String>>| ImportSketch {
            plane: floor,
            def,
            group,
            segments: vec![[p(x, 2.0, 0.0), p(x + 1.0, 2.0, 0.0)]],
            curves: Vec::new(),
            filled: Vec::new(),
            tags,
            imported: false,
        };
    let nested = |x: f64, hidden: bool, tags: Vec<Vec<String>>| ImportNode::Instance {
        def: 0,
        pose: Transform::translation(Vec3::new(x, 0.0, 0.0)),
        name: None,
        tags,
        hidden,
        key: None,
        material: None,
    };
    let group = |key: u64, x: f64, hidden: bool, tags: Vec<Vec<String>>| ImportNode::Group {
        name: format!("group {key}"),
        children: vec![ImportNode::Mesh(tetra("grouped", x, Vec::new()))],
        tags,
        hidden,
        locked: false,
        key: Some(key),
    };
    let note = |x: f64| Annotation::LeaderText {
        anchor: Anchor {
            node: None,
            point: p(x, 0.0, 1.0),
        },
        offset: Vec3::new(0.0, 0.0, 0.5),
        text: format!("note {x}"),
    };
    let scene = ImportScene {
        materials: Vec::new(),
        defs: vec![
            DefRecipe::from_meshes(Some("Inner".into()), vec![tetra("inner", 0.0, Vec::new())]),
            DefRecipe {
                name: Some("Outer".into()),
                children: vec![
                    ImportNode::Mesh(tetra("shown part", 0.0, Vec::new())),
                    ImportNode::Mesh(tetra("tagged part", 2.0, secret())),
                    nested(4.0, false, Vec::new()),
                    nested(6.0, true, Vec::new()),
                    nested(8.0, false, secret()),
                ],
                locked: false,
            },
        ],
        roots: vec![
            ImportNode::Instance {
                def: 1,
                pose: Transform::translation(Vec3::new(0.0, 5.0, 0.0)),
                name: None,
                tags: Vec::new(),
                hidden: false,
                key: None,
                material: None,
            },
            group(1, 0.0, true, Vec::new()),
            group(2, 2.0, false, secret()),
        ],
        guides: Vec::new(),
        tags: vec![ImportTag {
            path: vec!["Secret".into()],
            hidden: true,
        }],
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: ImportSceneExtra {
            sketches: vec![
                line(0.0, Some(0), None, Vec::new()),
                line(0.0, Some(1), None, Vec::new()),
                line(2.0, Some(1), None, secret()),
                line(0.0, None, None, Vec::new()),
                line(2.0, None, Some(1), Vec::new()),
                line(4.0, None, Some(2), Vec::new()),
                line(6.0, None, None, secret()),
            ],
            attrs: Vec::new(),
            annotations: vec![note(0.0), note(2.0)],
            annotation_tags: vec![Vec::new(), secret()],
            native: false,
        },
    };
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, Vec::new()).expect("ingest");
    assert!(report.skipped.is_empty(), "the recipe builds whole");
    // What the recipe is for, so a change in `ingest` cannot quietly empty it.
    assert_eq!(doc.sketch_ids().len(), 4, "world sketches");
    assert_eq!(doc.visible_sketch_ids().len(), 1, "shown world sketches");
    assert_eq!(doc.annotation_ids().len(), 2);
    assert_eq!(doc.shown_annotation_ids().len(), 1);
    doc.save()
}

/// The bytes of one entry of a stored zip.
fn stored_entry(zip: &[u8], name: &str) -> Vec<u8> {
    let le = |at: usize, n: usize| {
        zip[at..at + n]
            .iter()
            .rev()
            .fold(0usize, |v, &b| (v << 8) | usize::from(b))
    };
    let mut at = 0;
    while at + 30 <= zip.len() && le(at, 4) == 0x0403_4b50 {
        let (size, name_len, extra) = (le(at + 18, 4), le(at + 26, 2), le(at + 28, 2));
        let data = at + 30 + name_len + extra;
        if &zip[at + 30..at + 30 + name_len] == name.as_bytes() {
            return zip[data..data + size].to_vec();
        }
        at = data + size;
    }
    panic!("no stored entry {name}");
}

// ------------------------------------------------------------- the spec

#[test]
fn every_shared_method_answers_alike_over_the_corpus() {
    let files = corpus();
    assert!(files.len() >= 46, "corpus shrank: {} files", files.len());
    assert!(
        files
            .iter()
            .any(|p| p.ends_with("app/e2e/fixtures/viewer-parts.hew"))
    );

    let mut twin = Twin::new();
    // An empty scene before any load.
    twin.name = "new()".into();
    twin.compare_reads();

    let mut documents: Vec<(String, Vec<u8>)> = files
        .iter()
        .map(|p| {
            (
                p.display().to_string(),
                std::fs::read(p).expect("read fixture"),
            )
        })
        .collect();
    documents.push(("built in parity.rs".into(), built_document()));
    documents.push(("imported in parity.rs".into(), imported_document()));
    documents.push(("hidden content in parity.rs".into(), hidden_document()));

    // One pair of scenes for the whole run: every load after the first
    // replaces a document that had hidden owners and a scope.
    for (name, bytes) in &documents {
        twin.load(name, bytes);
        twin.compare_reads();
        let scope = twin.compare_picks();
        twin.leave_state_behind(scope);
    }

    let c = &twin.coverage;
    let silent: Vec<&str> = SHARED
        .iter()
        .copied()
        .filter(|m| !c.seen.contains(m))
        .collect();
    assert!(
        silent.is_empty(),
        "never compared on an answer that says something: {silent:?}"
    );
    assert!(c.smoothed_meshes > 0, "no compared mesh was smoothed");
    assert!(
        c.hidden_changed > 50,
        "set_hidden changed {} picks",
        c.hidden_changed
    );
    assert!(
        c.scope_changed > 50,
        "the scope changed {} picks",
        c.scope_changed
    );
    assert!(c.instance_hits > 20, "{} instanced hits", c.instance_hits);
    eprintln!(
        "{} documents, {} comparisons; set_hidden changed {} picks, scope {}, {} instanced hits",
        documents.len(),
        c.comparisons,
        c.hidden_changed,
        c.scope_changed,
        c.instance_hits
    );
}
