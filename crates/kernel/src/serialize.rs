//! Versioned binary geometry encoding and document-level save/load — the
//! kernel's half of the native file format (ARCHITECTURE.md).
//!
//! The kernel is I/O-free (DEVELOPMENT.md rule 1): bytes in, bytes out. `Document`
//! owns the whole zip container including the JSON manifest; this module owns
//! the geometry buffer codec, the manifest DTO structs, and the zip framing
//! helpers used by `Document::save`/`load` in `document.rs`.
//!
//! See `docs/dev/HEW_FILE_FORMAT.md` for the authoritative spec. Every constant and
//! layout here must match that document; the spec is updated in the SAME commit
//! as any serialization change (docs/dev/DEVELOPMENT.md file-format rule).

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Seek, Write};

use serde::{Deserialize, Serialize};
use slotmap::SecondaryMap;

use crate::annotation::{Anchor, Annotation, CapturedCurve, RadialKind};
use crate::axes::AxesFrame;
use crate::camera::{CameraProjection, CameraState};
use crate::error::TopologyError;
use crate::guide::Guide;
use crate::ids::{
    AnnotationId, ComponentId, FaceId, GroupId, GuideId, InstanceId, MaterialId, ObjectId, SketchId,
};
use crate::material::{ImageFormat, Material, Texture, UvFrame};
use crate::math::{Plane, Point3, Vec3};
use crate::sketch::{
    Sketch, SketchCurveId, SketchEdge, SketchRegion, SketchVertex, SketchVertexId,
};
use crate::topo::Object;
use crate::transform::Transform;

/// The baseline geometry buffer version: what the writer emits for an
/// object with no blocks, and what `manifest.geometry_version` names in
/// every file. It no longer rises. An addition to an object's geometry is
/// a tagged block in a version-12 buffer, declared as a feature
/// (`docs/dev/DEVELOPMENT.md` rule 8); the reader's
/// bound is [`GEOMETRY_MAX_READ`]. The history below is how the baseline
/// got here.
///
/// v1 → v2: per-face optional `UvFrame` added after the material u32
/// (`u8` flag + 8×f64 when present; absent in v1 files → all `uv_frame = None`).
/// v2 → v3 (): a `u8` "imported" flag added to the buffer header after
/// the base-material u32. `1` → the object's faces are validated
/// at the wider [`crate::tol::IMPORT_PLANE_DIST`]; absent (v1/v2) or `0` → strict
/// [`crate::tol::PLANE_DIST`].
/// v3 → v4: per-face optional analytic [`crate::topo::SurfaceRef`] added
/// after the UV-frame block (`u8` flag + 7×f64 — axis point, unit axis,
/// radius — when present; absent in v1-v3 files → all `surface = None`).
/// The extruded side walls of arc/circle profiles carry it
/// (the true-curves design).
/// v4 → v5: per-face optional edge-curve claims ([`crate::topo::Edge::curve`])
/// appended AFTER each face's hole loops — a `u8` "any" flag (0 = no edge of
/// this face carries a circle, the common case, one byte; 1 = per-loop-edge
/// arrays follow: for every outer edge then every hole edge, a `u8` flag +
/// 4×f64 center xyz + radius when present). Absent in v1-v4 files → all
/// `Edge::curve = None`. An imprinted circle awaiting its push-through
/// persists its identity here (the true-curves design, playtest fix C3).
/// v5 → v6: per-face optional SOFT flags ([`crate::topo::Edge::soft`])
/// appended after each face's hole loops and BEFORE the edge-curve block —
/// a `u8` "any" flag (0 = no soft edge on this face; 1 = one `u8` per outer
/// edge then per hole edge follows). A shared edge's two flags are OR'd on
/// load. Absent in v1-v5 files → no soft edges. Sweep facet seams persist
/// here.
/// v6 → v7: per-face optional regular-polygon claims
/// ([`crate::topo::Edge::polygon`]) appended AFTER each face's edge-curve
/// block, in the same shape (a `u8` "any" flag; when 1, for every outer
/// edge then every hole edge, a `u8` flag + 4×f64 circumcircle center xyz +
/// radius when present). Absent in v1-v6 files → all `Edge::polygon =
/// None`. A polygon drawn on a face keeps its identity here (unified
/// drafting).
/// v7 → v8: per-face back paint ([`crate::topo::Face::back_material`]),
/// appended AFTER each face's polygon-claim block: a `u8` flag, and when 1
/// the dense material id (`u32`). A face without back paint grows by the
/// one flag byte. Absent in
/// v1-v7 buffers → all `Face::back_material = None`.
/// v8 → v9: per-face and per-edge attribute dictionaries
/// ([`crate::topo::Face::attrs`], [`crate::topo::Edge::attrs`]), appended
/// AFTER each face's back-paint block: a `u8` flag and, when 1, a `u32`
/// byte length and the face's dictionary as UTF-8 JSON (namespace → key →
/// value, the manifest `attrs` shape); then a `u8` "any" flag for the
/// face's edges and, when 1, one (flag + optional length + JSON) entry per
/// outer edge then per hole edge. A face without dictionaries grows by the
/// two flag bytes. Absent in v1-v8 buffers → no dictionaries.
/// v9 → v10: three more analytic surface classes, the blend tag and the
/// crease flag (the true-curves design). The per-face surface byte becomes a
/// kind (0 none, 1 cylinder, 2 sphere + 4×f64 center xyz radius, 3 torus +
/// 8×f64 center xyz axis xyz major minor, 4 cone + 7×f64 apex xyz axis xyz
/// half-angle); after the dictionary blocks each face appends its CREASE
/// flags (the soft block's shape: a `u8` "any" flag, then a `u8` per outer
/// edge then per hole edge) and its blend tag (`u8` flag, then `u32` id,
/// `u8` kind 0 fillet / 1 chamfer / 2 profile, `u8` role 0 strip / 1 corner
/// / 2 runout). A face carrying neither grows by two zero bytes. A shared
/// edge's two crease flags must agree. Absent in v1-v9 buffers → no
/// creases, no blend tags, and only cylinder claims.
/// v10 → v11: each face's plane ([`crate::topo::Face::plane`]), right after
/// its hole loops: a `u8` flag, and when 1 the unit normal and offset
/// (4×f64). 0 means the face's plane is the loader's refit from the outer
/// ring ([`outer_ring_plane`]); 1 means it is the stored plane. The writer
/// omits a plane the refit gives bit for bit, and one the reader would
/// refuse (so that face reopens as v10 refit it). Only an invalid state
/// carries such a plane: [`Object::validate`] rejects a face off its plane
/// (`FaceGeometryNotPlanar`) and one whose plane fails
/// [`stored_plane_fault`] against its outer ring's refit
/// (`FacePlaneInvalid`), so no operation commits one. The reader uses the
/// stored plane, so a face reopens on exactly the plane it was validated
/// against. Absent in v1-v10 buffers → the refit, with the fixed fallback
/// list of [`legacy_face_plane`] for a face whose points stray from it.
pub const GEOMETRY_FORMAT_VERSION: u32 = 11;

/// The geometry buffer version at which each face's plane is stored.
pub(crate) const FACE_PLANE_GEOMETRY_VERSION: u32 = 11;

/// The geometry buffer version [`Document::state_hash`](crate::Document::state_hash)
/// encodes an Object with when that Object carries no face or edge
/// dictionary and no v10 curve data (and the manifest's `geometry_version`
/// it hashes): the [`HASHED_FORMAT_VERSION`] rule applied to the geometry
/// buffer, so the v9 and v10 bumps move only the hashes of documents whose
/// solids carry what those versions added. An Object that carries a
/// dictionary hashes as v9, one that carries curve data as v10.
pub(crate) const HASHED_GEOMETRY_VERSION: u32 = 8;

/// The geometry buffer version at which face and edge attribute
/// dictionaries were introduced.
pub(crate) const ELEMENT_ATTRS_GEOMETRY_VERSION: u32 = 9;

/// The geometry buffer version at which sphere, torus and cone surface
/// claims, crease flags and blend tags were introduced.
pub(crate) const CURVES_GEOMETRY_VERSION: u32 = 10;

/// The baseline `.hew` container: the `format_version` the writer emits
/// for output that holds nothing beyond the baseline, byte for byte what
/// 1.5.0 writes. It no longer rises. A manifest addition is declared as a
/// feature and written in a container-34 file (`docs/dev/DEVELOPMENT.md`
/// rule 8, `docs/dev/HEW_FILE_FORMAT.md` §2, Container 34); the reader's
/// bound is [`MANIFEST_MAX_READ`]. The history below is how the baseline
/// got here.
///
/// v2 (): added optional `name` fields to object/group/component/
/// instance entries. The fields are `#[serde(default)]`, so v1 files still load
/// (names default to `None`) — see the version gate in `decode_document_raw`.
///
/// v3 (): added optional `tags: Vec<Vec<String>>` to object/group/
/// instance entries (not component — tags ride on instances, not definitions).
/// The field is `#[serde(default, skip_serializing_if = "Vec::is_empty")]`, so
/// v1/v2 files still load (tags default to empty) — back-compatible.
///
/// v4 (): added an optional top-level `guides: Vec<GuideDto>` —
/// construction lines + points. The field is
/// `#[serde(default, skip_serializing_if = "Vec::is_empty")]`, so v1-v3 files
/// still load (guides default to empty) — back-compatible. The geometry buffer
/// is unchanged by this bump (`GEOMETRY_FORMAT_VERSION` stays 3).
///
/// v5: added an optional top-level `tags: Vec<TagDto>` — the tag metadata
/// registry (known tag paths + hidden-by-default flags; a `.skp` import
/// registers the source layer list here, hidden layers included). The field
/// is `#[serde(default, skip_serializing_if = "Vec::is_empty")]`, so v1-v4
/// files still load (registry defaults to empty, node-carried tags all
/// visible) — back-compatible. The geometry buffer is unchanged
/// (`GEOMETRY_FORMAT_VERSION` stays 3).
///
/// v6: added optional `hidden: bool` to object/group/instance entries —
/// the USER-hidden (view-state) flag, distinct from tag hiding. The field
/// is `#[serde(default, skip_serializing_if ...)]`, so v1-v5 files still
/// load (nothing user-hidden) — back-compatible. The geometry buffer is
/// unchanged (`GEOMETRY_FORMAT_VERSION` stays 3).
///
/// v7: added optional `curve: u32` to sketch edge entries — the dense
/// per-sketch id of the curve chain the edge belongs to (an arc's or
/// circle's facets, selected/deleted as one unit). The field is
/// `#[serde(default, skip_serializing_if = "Option::is_none")]`, so v1-v6
/// files still load (every edge a plain line) — back-compatible. The
/// geometry buffer is unchanged (`GEOMETRY_FORMAT_VERSION` stays 3).
///
/// v8: added optional `source: [u32; 2]` to object entries — the dense
/// (sketch, region) footprint the object was extruded from. Absent for
/// boolean results, slice pieces, imports, and all pre-v8 files —
/// back-compatible (provenance degrades to `None`). Retired at v11
/// (ignored on load). Geometry buffer unchanged
/// (`GEOMETRY_FORMAT_VERSION` stays 3).
///
/// v9: replaced v8's `source` region handle with optional `footprints` on
/// object entries — the sketch-plane loops (outer + holes, world
/// coordinates) the solid stands on, frozen at extrusion; boolean/slice/
/// push-through results inherited their operands' entries, and the
/// then-current consumed set was derived from these polygons. Retired at
/// v11 (ignored on load). v9 writers no longer emit
/// `source`; v8 files still load (each `source` pair resolves to its
/// region, whose loops at load time equal the loops at extrusion time).
/// Both fields are `#[serde(default, skip_serializing_if = ...)]` —
/// back-compatible. Geometry buffer unchanged (`GEOMETRY_FORMAT_VERSION`
/// stays 3).
///
/// v10: added optional `curves` to sketch entries — the analytic definition
/// (`center`, `radius`) of each curve chain that has one, keyed by the same
/// dense per-sketch curve id v7's `edges[].curve` references. Chains without
/// geometry (drawn before capture existed) simply have no entry. The field
/// is `#[serde(default, skip_serializing_if = "Vec::is_empty")]`, so v1-v9
/// files still load (every chain identity-only) — back-compatible. Geometry
/// buffer unchanged (`GEOMETRY_FORMAT_VERSION` stays 3).
///
/// v11: removed the stored sketch–solid claim data — the top-level
/// `consumed` pairs and the per-object `footprints` (v9/v10) and `source`
/// (v8) fields. Re-extruding occupied ground is simply allowed (Model D,
/// the sketch-solid-model design — solids interpenetrate freely), so
/// nothing needs storing: v11 writers emit none of these fields, and
/// readers of any older version ignore them entirely. Geometry the older
/// versions kept hidden under a standing solid loads visible. Geometry
/// buffer unchanged (`GEOMETRY_FORMAT_VERSION` stays 4).
/// v12: `sketches[].curves[].kind` — what a chain's analytic circle claims
/// about it. Absent (the only thing v10/v11 writers emit) means `"circle"`,
/// the pre-existing meaning, so older files load unchanged and a document
/// with no polygon still writes a byte-identical `curves[]`. `"polygon"` says
/// the chain's edges ARE the geometry and the circle is only their
/// circumcircle, supplying a center and nothing else. Back-compatible in the
/// read direction; a v11 reader given a v12 file loses only the distinction
/// (it would read a polygon as a circle), which is why the version moves.
/// Geometry buffer unchanged (`GEOMETRY_FORMAT_VERSION` stays 5).
/// v13: a shared landing spot — four riders in flight at the same time
/// (component-edit, camera, tool-parity, dimensions-text) each bumped
/// `MANIFEST_FORMAT_VERSION` 12→13 for their own additive fields; all land
/// together here rather than splitting into 13/14/15/16.
///
/// - `sketches[].owner` (component-edit-parity.md phase K1) — the
///   `SketchOwner`: absent means world-owned (the only possibility before
///   this phase, so every pre-v13 file loads unchanged); present names the
///   dense id of the owning [`ComponentDto`].
/// - an optional top-level `camera` block — `{projection, fov_deg, eye,
///   target, up}`, the working view at last save (docs/design/camera.md §5;
///   see `CameraDto`). Absent in v1-v12 files (and in any v13 document that
///   never called `Document::set_camera_state`) → the app falls back to
///   today's home framing, exactly as before this version existed. NOT
///   undoable (`camera.rs`'s module doc) — this is view state, not a
///   document edit, mirroring the tag-visibility registry (v5) and
///   user-hidden-node flags (v6) already on this list.
/// - `axes` (tool-parity design §4) — the document-level movable drawing
///   axes frame, `{ origin: [f64;3], x: [f64;3], y: [f64;3] }` (`z = x×y`,
///   never stored — HEW_FILE_FORMAT.md). Absent means world identity (every
///   pre-v13 file, and any v13+ file whose axes were never moved), so old
///   files load unchanged and an unmoved document still writes a
///   byte-identical manifest with no `axes` key.
/// - an optional top-level `annotations: Vec<AnnotationDto>` — dimension and
///   leader-text entities (docs/design/dimensions-text.md), a guides-style
///   side collection outside the node tree. The field is
///   `#[serde(default, skip_serializing_if = "Vec::is_empty")]`, so v1-v12
///   files still load (no annotations) — back-compatible. See
///   `docs/dev/HEW_FILE_FORMAT.md` §4.8 for the DTO shape.
///
/// Geometry buffer unchanged by any of these fields (`GEOMETRY_FORMAT_VERSION`
/// stays 6).
///
/// A version may be shared by sibling branches bumping independently for
/// their own additive fields — expect this constant and its doc comment to
/// conflict at rebase. Reconcile the prose; keep exactly ONE
/// `pub const MANIFEST_FORMAT_VERSION` declaration. Each field stays
/// independently gated by its own `_MIN_VERSION` constant (see
/// `SKETCH_OWNER_MIN_VERSION`/`CAMERA_MANIFEST_VERSION`/`AXES_MIN_VERSION`/
/// `ANNOTATIONS_MANIFEST_VERSION` below), never by the shared manifest
/// version alone, so multiple fields coexisting under one version number is
/// intentional, not a collision to design around.
/// **v14** (stable ids, docs/agents/HEW_API.md §5.1): every serialized entity —
/// materials, objects, sketches, guides, components, instances, groups,
/// and tag registry entries — carries a persistent `sid: u64`, the
/// identity that survives save/load where dense ids do not
/// (HEW_FILE_FORMAT.md §4.2). Required at v14 (a missing or duplicate
/// `sid` is a malformed manifest); rejected as smuggled below it. The
/// mint counter is deliberately NOT serialized — loaders resume at
/// max(sid)+1. Geometry buffer unchanged (`GEOMETRY_FORMAT_VERSION`
/// stays 6).
/// **v16** (docs/design/scenes.md): two optional top-level view-state
/// fields — `section_plane` (`{origin, normal, active}`, the document's one
/// clipping plane, design §4) and `scenes` (saved views, design §3.2: each
/// `{sid, name, description, camera?, hidden_nodes?, hidden_tags?,
/// section?, display?}` where an absent property means "not captured").
/// Both are outside undo history like `camera`; both are omitted when
/// empty/absent so an untouched document's manifest is byte-identical to
/// v15 output. Gated both ways by [`SCENES_MIN_VERSION`]. Scene sids share
/// the entity counter (a duplicate against any entity sid is malformed);
/// hidden node/tag sids must name live entities (the writer prunes dead
/// ones; a reader rejects a dangling one). Geometry buffer unchanged
/// (`GEOMETRY_FORMAT_VERSION` stays 6).
/// **v17** (unified drafting): `sketches[].owner_object` — the dense
/// `objects[]` id of the Object a sketch belongs to (an object-owned sketch:
/// drawing over that object's faces that is not face topology, riding with
/// it). Optional and omitted when absent, so a document with no
/// object-owned sketch writes the same manifest as v16 apart from the
/// version. Gated both ways by [`OBJECT_SKETCH_OWNER_MIN_VERSION`]; a
/// reader rejects an out-of-range id, and a sketch whose `owner` disagrees
/// with its owner object's definition. Geometry buffer unchanged
/// (`GEOMETRY_FORMAT_VERSION` stays 6).
/// **v18**: `annotations[].tags` — the tag paths an annotation carries (a
/// `.skp` dimension or text on a layer), hiding it with them. Optional and
/// omitted when empty, so a document with no tagged annotation writes the
/// same manifest as v17 apart from the version. Gated both ways by
/// [`ANNOTATION_TAGS_MIN_VERSION`]. Geometry buffer v8 (per-face back
/// paint).
/// **v20**: `sketches[].tags` — the tag paths a sketch carries (a `.skp`
/// edge's layer), hiding it with them the way `annotations[].tags` hides
/// an annotation. Optional and omitted when empty, so a document with no
/// tagged sketch writes the same manifest as v19 apart from the version.
/// Gated by [`SKETCH_TAGS_MIN_VERSION`]. Geometry buffer unchanged.
/// **v21**: `sketches[].regions[].faceless` — a closed loop of edges with
/// no face (`sketch.rs` rule 6: what SketchUp has where a face was erased
/// or edges alone were drawn), not filled, picked or extruded; and
/// `guides[].tags` — the tag paths a guide carries (a `.skp` guide's
/// layer), hiding it with them as `sketches[].tags` hides a sketch. Both
/// optional and omitted when false/empty, so a document with neither
/// writes the same manifest as v20 apart from the version. Gated by
/// [`FACELESS_REGION_MIN_VERSION`] and [`GUIDE_TAGS_MIN_VERSION`].
/// Geometry buffer unchanged.
/// **v22**: `guides[].from` / `guides[].to` — the stretch of a guide line
/// that exists, in meters along its direction from `p` (a `.skp` guide
/// segment or ray, which SketchUp shows only over that stretch); an end
/// left out runs on forever. Optional and omitted for a whole line, so a
/// document whose guides are all whole lines writes the same manifest as
/// v21 apart from the version. Gated by [`GUIDE_SPAN_MIN_VERSION`].
/// Geometry buffer unchanged.
/// **v23**: `sketches[].detached` — the sketch is a detached shape
/// (`Sketch::detached`): drawing that takes part in no plane arrangement,
/// never object-owned. Optional and omitted when false, so a document with
/// no detached sketch writes the same manifest as v22 apart from the
/// version. Gated by [`DETACHED_SKETCH_MIN_VERSION`]; a reader also rejects
/// `detached` together with `owner_object`. Geometry buffer unchanged.
/// **v24**: `guides[].dash` (a guide line's 16-bit stipple mask, omitted
/// at the default `0x3333`); `camera.image_width` and `camera.aspect_ratio`
/// (a Match Photo camera's image width in meters and held ratio, top-level
/// and in `scenes[].camera`); and the section and guide settings of a
/// `view_style` (`section_cut_color`, `section_cut_width`, `section_fill`,
/// `section_fill_color`, `active_section_color`, `guides_color`,
/// `guides_hidden`). Each is optional and omitted when unset, so a
/// document using none of them writes the same manifest as v23 apart from
/// the version. Gated by [`GUIDE_DASH_MIN_VERSION`],
/// [`CAMERA_IMAGE_MIN_VERSION`] and [`VIEW_STYLE_SECTION_MIN_VERSION`].
/// Geometry buffer unchanged.
/// **v25**: `geo` — the document's coordinate reference system (name,
/// origin easting/northing/height, x axis, scale, datum, projection, zone,
/// unit and the file's registry and calibration ids). Optional and omitted
/// when the model has none, so a document without one writes the same
/// manifest as v24 apart from the version. Gated by [`GEO_MIN_VERSION`].
/// Geometry buffer unchanged.
/// **v26**: `materials[].pbr` — a material's physically based properties
/// (metallic and roughness factors, normal and occlusion strengths, and up
/// to four map images stored as `textures/pbr_<material>_<slot>.<ext>`).
/// Optional and omitted for a plain material, so a document without one
/// writes the same manifest as v25 apart from the version. Gated by
/// [`PBR_MIN_VERSION`]. Geometry buffer unchanged.
/// **v27**: `instances[].material` — a placement's own material (dense
/// `materials[]` id), which a member face shows when neither the face nor
/// its Object's base is painted, the nearest painted placement winning
/// (HEW_FILE_FORMAT.md §4.4). Optional and omitted when absent, so a
/// document with no painted placement writes the same manifest as v26
/// apart from the version. Gated by [`INSTANCE_MATERIAL_MIN_VERSION`].
/// Geometry buffer unchanged.
/// **v28**: geometry buffer v9 (per-face and per-edge attribute
/// dictionaries, HEW_FILE_FORMAT.md §3). The manifest shape is unchanged
/// apart from `format_version` and `geometry_version`.
/// **v29**: `document_id` — a UUID (lowercase, hyphenated) that identifies
/// the document across saves, minted from host randomness on the first
/// save and never changed after (HEW_FILE_FORMAT.md §2). Optional and
/// omitted when absent, so a document that was never given one writes the
/// same manifest as v28 apart from the version. Gated by
/// [`DOCUMENT_ID_MIN_VERSION`]; `Document::state_hash` never writes it.
/// Geometry buffer unchanged.
/// **v30**: `sketches[].curves[].kind = "smooth"` — an entry with no
/// `center` and no `radius` for a chain drawn as a circle or arc that lost
/// its circle to a non-similarity transform and still shades smooth when
/// extruded or swept (E1, the true-curves design). Every other entry keeps
/// its center and radius, so a document with no such chain writes the same
/// manifest as v29 apart from the version. Gated by
/// [`SMOOTH_CHAIN_MIN_VERSION`]. Geometry buffer v10 (surface kinds 2–4,
/// crease flags, blend tags).
/// **v31**: `objects[].blends[]` — what each blend on the object replaced
/// ([`crate::blend::BlendRecord`]: the blend's spec with its edges as
/// segments, the loops it trimmed as the ring it left and the ring it
/// replaced, the faces it consumed, the untagged pieces it left that replay
/// takes away whole, the marks of the edges it removed), so Remove and
/// Resize replay stored geometry. Omitted for an object with no blend, so
/// such a document writes the same manifest as v30 apart from the version.
/// Gated by [`BLEND_RECORDS_MIN_VERSION`]. Geometry buffer unchanged.
/// **v32**: `objects[].imported` and `sketches[].imported` — the object
/// was built from a foreign file's mesh, or the sketch is a foreign file's
/// drawing, and the user has not drawn on it since: a viewer shows its
/// lines as the source's, not as drawing made in Hew. Optional and omitted
/// when false, so a document with nothing imported writes the same manifest
/// as v31 apart from the version; a file older than v32 loads with nothing
/// marked (no retroactive marking). Gated by [`IMPORTED_MIN_VERSION`].
/// The same version also marks geometry buffer v11 (each face's plane
/// stored, HEW_FILE_FORMAT.md §3), introduced with it: a v32 manifest
/// names `geometry_version` 11.
/// **v33**: `objects[].locked`, `groups[].locked` and
/// `components[].locked` (OW-1) — the person locked the Object, the
/// group, or the shape every copy of a component places: nothing changes
/// on it until it is unlocked. An instance has no lock of its own; it is
/// locked when its definition is. Optional and omitted when false, so a
/// document with nothing locked writes the same manifest as v32 apart
/// from the version (and hashes as before, [`HASHED_FORMAT_VERSION`]); a
/// file older than v33 loads with nothing locked. Gated by
/// [`LOCKED_MIN_VERSION`]. Geometry buffer unchanged.
pub const MANIFEST_FORMAT_VERSION: u32 = 33;

/// The highest container this build reads (D4). [`MANIFEST_FORMAT_VERSION`]
/// is the baseline, which the writer still emits whenever the output holds
/// nothing carried; 34 is the baseline plus extensions (D2: a `features`
/// table, `needs_hew`, unknown keys, opaque guide and annotation entries,
/// claimed zip entries, version-12 geometry buffers), written only when a
/// save carries data from a newer build (D3). A `format_version` above it
/// means the container changed and is refused with
/// [`LoadError::UnsupportedVersion`] before the manifest is parsed (D6).
pub const MANIFEST_MAX_READ: u32 = 34;

/// The highest geometry buffer layout this build reads (D4). A buffer
/// above it is a container change: [`Object::decode`] refuses it with
/// [`DecodeError::UnsupportedVersion`], which a load reports as
/// [`LoadError::UnsupportedVersion`] with no `needs_hew` (D6).
pub const GEOMETRY_MAX_READ: u32 = 12;

/// The `needs_hew` every container-34 file carries (D5): the oldest
/// release that reads container 34. A literal, not derived from the
/// workspace version or from the file's features.
pub const NEEDS_HEW_CONTAINER_34: &str = "1.5.1";

/// The geometry buffer version that adds the block list (D11): the
/// version-11 body, then a little-endian `u32` count and, per block, a
/// 4-byte tag, a little-endian `u64` length and the payload. Tags are
/// unique and ascending; nothing follows the last block.
pub(crate) const BLOCKS_GEOMETRY_VERSION: u32 = 12;

/// One skippable block of a version-12 geometry buffer (D11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeometryBlock {
    /// Four ASCII bytes naming the block.
    pub tag: [u8; 4],
    /// The payload, opaque to this build.
    pub bytes: Vec<u8>,
}

impl Object {
    /// [`Object::decode`] that also returns the block list of a version-12
    /// buffer (D11); a buffer of an older version has none. Enforces the
    /// layout: a count, length, order, duplicate-tag or trailing-byte fault
    /// is [`DecodeError::Truncated`]. An empty list (count 0) is accepted.
    pub fn decode_with_blocks(
        bytes: &[u8],
        dense_material: &impl Fn(u32) -> Option<MaterialId>,
    ) -> Result<(Object, Vec<GeometryBlock>), DecodeError> {
        Self::decode_parts(bytes, dense_material)
    }

    /// [`Object::encode_version`] followed by a block list (D11). With no
    /// blocks this is `encode_version` at `version`, capped at
    /// [`GEOMETRY_FORMAT_VERSION`]: the writer never emits an empty list.
    /// With blocks the buffer is version 12, the version-11 body followed by
    /// the blocks in ascending tag order. Tags must be unique.
    pub fn encode_with_blocks(
        &self,
        material_dense: &impl Fn(MaterialId) -> u32,
        version: u32,
        blocks: &[GeometryBlock],
    ) -> Vec<u8> {
        if blocks.is_empty() {
            return self.encode_version(material_dense, version.min(GEOMETRY_FORMAT_VERSION));
        }
        // Version 12's body is version 11's: every body field is gated by
        // `version >= N`, so the header alone differs.
        let mut buf = self.encode_version(material_dense, BLOCKS_GEOMETRY_VERSION);
        let mut sorted: Vec<&GeometryBlock> = blocks.iter().collect();
        sorted.sort_by_key(|b| b.tag);
        debug_assert!(
            sorted.windows(2).all(|w| w[0].tag != w[1].tag),
            "geometry block tags must be unique"
        );
        buf.extend_from_slice(&(sorted.len() as u32).to_le_bytes());
        for block in sorted {
            buf.extend_from_slice(&block.tag);
            buf.extend_from_slice(&(block.bytes.len() as u64).to_le_bytes());
            buf.extend_from_slice(&block.bytes);
        }
        buf
    }
}

/// The manifest version at which `objects[].locked`, `groups[].locked`
/// and `components[].locked` were introduced. A file declaring an older
/// version that sets any of them is rejected (reject-not-repair).
pub(crate) const LOCKED_MIN_VERSION: u32 = 33;

/// The manifest version at which `objects[].imported` and
/// `sketches[].imported` were introduced. A file declaring an older version
/// that sets either is rejected (reject-not-repair).
pub(crate) const IMPORTED_MIN_VERSION: u32 = 32;

/// The manifest version at which `materials[].pbr` was introduced. A file
/// declaring an older version that carries one is rejected
/// (reject-not-repair).
pub(crate) const PBR_MIN_VERSION: u32 = 26;

/// The manifest version at which `geo` was introduced. A file declaring an
/// older version that carries one is rejected (reject-not-repair).
pub(crate) const GEO_MIN_VERSION: u32 = 25;

/// The manifest version at which `camera.image_width` and
/// `camera.aspect_ratio` (top-level and in `scenes[].camera`) were
/// introduced. A file declaring an older version that carries either is
/// malformed for its own declared version and rejected.
pub(crate) const CAMERA_IMAGE_MIN_VERSION: u32 = 24;

/// The manifest version at which the section and guide fields of a
/// `view_style` (`section_*`, `active_section_color`, `guides_*`) were
/// introduced. A file declaring an older version that carries one is
/// malformed for its own declared version and rejected.
pub(crate) const VIEW_STYLE_SECTION_MIN_VERSION: u32 = 24;

/// The manifest version at which `guides[].dash` was introduced. A file
/// declaring an older version that carries it is malformed for its own
/// declared version and rejected (reject-not-repair).
pub(crate) const GUIDE_DASH_MIN_VERSION: u32 = 24;

/// The manifest version at which `sketches[].detached` was introduced. A
/// file declaring an older version that sets it is malformed for its own
/// declared version and rejected (reject-not-repair).
pub(crate) const DETACHED_SKETCH_MIN_VERSION: u32 = 23;

/// The `format_version` `Document::state_hash` encodes with, whatever the
/// writer's own version: the hash is a digest of the document's state,
/// frozen into replay fixtures and bug-report recordings, so a format bump
/// that adds an optional field changes the hash only of a document that
/// uses the field. Pinned at the version current when this rule began. The
/// pin moves only on a non-additive change to an existing field, and then
/// the replay fixtures are regenerated deliberately in a commit that says
/// so; an additive optional field never moves it, so the hashed bytes may
/// claim v22 while carrying a later field, which is harmless (they are
/// hashed, never loaded).
pub(crate) const HASHED_FORMAT_VERSION: u32 = 22;

/// The manifest version at which the top-level `document_id` was
/// introduced. A file declaring an older version that carries one is
/// malformed for its own declared version and rejected (reject-not-repair).
pub(crate) const DOCUMENT_ID_MIN_VERSION: u32 = 29;

/// Deserializes a member that is present in the JSON, `null` included, as
/// `Some(..)`; with `#[serde(default)]` an absent member stays `None`.
fn deserialize_present<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer).map(Some)
}

/// A document id as manifest text: lowercase hyphenated `8-4-4-4-12` hex.
pub(crate) fn document_id_text(id: &[u8; 16]) -> String {
    let mut s = String::with_capacity(36);
    for (i, b) in id.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            s.push('-');
        }
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// Parses manifest `document_id` text: exactly 36 characters, `8-4-4-4-12`
/// lowercase hex. Anything else is `None` (the caller rejects the file).
pub(crate) fn parse_document_id(text: &str) -> Option<[u8; 16]> {
    let b = text.as_bytes();
    if b.len() != 36 {
        return None;
    }
    let mut out = [0u8; 16];
    let mut nibbles = 0usize;
    for (i, &c) in b.iter().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            if c != b'-' {
                return None;
            }
            continue;
        }
        let v = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => return None,
        };
        out[nibbles / 2] |= if nibbles.is_multiple_of(2) { v << 4 } else { v };
        nibbles += 1;
    }
    Some(out)
}

/// The manifest version at which `instances[].material` was introduced. A
/// file declaring an older version that carries one is malformed for its
/// own declared version and rejected (reject-not-repair).
pub(crate) const INSTANCE_MATERIAL_MIN_VERSION: u32 = 27;

/// The manifest version at which `sketches[].tags` was introduced. A file
/// declaring an older version that carries one is malformed for its own
/// declared version and rejected (reject-not-repair).
pub(crate) const SKETCH_TAGS_MIN_VERSION: u32 = 20;

/// The manifest version at which `sketches[].regions[].faceless` was
/// introduced. A file declaring an older version that sets it is malformed
/// for its own declared version and rejected (reject-not-repair).
pub(crate) const FACELESS_REGION_MIN_VERSION: u32 = 21;

/// The manifest version at which `guides[].tags` was introduced. A file
/// declaring an older version that carries one is malformed for its own
/// declared version and rejected (reject-not-repair).
pub(crate) const GUIDE_TAGS_MIN_VERSION: u32 = 21;

/// The manifest version at which `guides[].from` / `guides[].to` were
/// introduced. A file declaring an older version that carries either is
/// malformed for its own declared version and rejected (reject-not-repair).
pub(crate) const GUIDE_SPAN_MIN_VERSION: u32 = 22;
/// First manifest version whose `sketches[].curves[]` may hold a
/// `kind: "smooth"` entry (no center, no radius): a chain drawn as a circle
/// or arc that lost its circle to a non-similarity transform and still
/// shades smooth when extruded (E1, the true-curves design).
pub(crate) const SMOOTH_CHAIN_MIN_VERSION: u32 = 30;
/// First manifest version whose `objects[]` entries may carry `blends[]`
/// (the stored restoration of each blend). A file declaring an older
/// version that carries one is malformed for its own declared version and
/// rejected (reject-not-repair).
pub(crate) const BLEND_RECORDS_MIN_VERSION: u32 = 31;
/// The largest `seq` a blend record may carry in a file (2^30): the order
/// counter has room for every later blend and every boolean's offset
/// without reaching `u32::MAX`.
pub(crate) const MAX_BLEND_SEQ: u32 = 1 << 30;

/// The manifest version at which `camera.parallel_height` (the height a
/// parallel view spans at its target, `camera.rs`), the top-level
/// `view_style` block (`style.rs`) and `annotations[].sid` were introduced.
/// Each is version-gated like every sibling field: a file declaring an
/// OLDER version that carries one is malformed for its own declared
/// version and rejected (reject-not-repair). `annotations[].sid` is gated
/// both ways like `sid` elsewhere: required at this version and above.
pub(crate) const VIEW_MIN_VERSION: u32 = 19;

/// The manifest version at which `annotations[].tags` was introduced. A
/// file declaring an older version that carries one is malformed for its
/// own declared version and rejected (reject-not-repair).
pub(crate) const ANNOTATION_TAGS_MIN_VERSION: u32 = 18;

/// The manifest version at which `sketches[].owner_object` (unified
/// drafting) was introduced. Version-gated like every sibling field: a file
/// declaring an OLDER version that carries it is malformed for its own
/// declared version and rejected (reject-not-repair).
pub(crate) const OBJECT_SKETCH_OWNER_MIN_VERSION: u32 = 17;

/// The manifest version at which `section_plane` and `scenes`
/// (docs/design/scenes.md) were introduced. Version-gated like every
/// sibling field: a file declaring an OLDER version that carries either is
/// malformed for its own declared version and rejected (reject-not-repair).
pub(crate) const SCENES_MIN_VERSION: u32 = 16;

/// The manifest version at which per-entity stable ids (`sid`) were
/// introduced (docs/agents/HEW_API.md §5.1). Version-gated both ways: a file
/// declaring an OLDER version that carries any `sid` field is malformed
/// for its own declared version and rejected (reject-not-repair, the
/// [`SKETCH_OWNER_MIN_VERSION`] posture), and a file AT or above it must
/// carry a distinct `sid` on every entity — absence or duplication is
/// [`LoadError::MalformedManifest`], never silently re-minted.
pub(crate) const SID_MIN_VERSION: u32 = 14;

/// Manifest v15 (nested-components design): `components[].members` becomes
/// a list of `NodeRef`s (objects, groups, instances) instead of bare object
/// dense ids, and `groups[]`/`instances[]` entries gain an optional `owner`
/// naming the definition whose subtree owns them (the
/// [`SKETCH_OWNER_MIN_VERSION`] posture applied to tree nodes). Gated in
/// BOTH directions: a pre-v15 file carrying either new shape is malformed
/// for its declared version, and a v15+ file carrying a bare-int member is
/// a nonconforming writer's output — rejected, never guessed at.
pub(crate) const NESTED_MEMBERS_MIN_VERSION: u32 = 15;

/// The manifest version at which attribute dictionaries (`attrs` — on
/// entities and at the manifest top level; docs/agents/HEW_API.md §8) were
/// introduced. Version-gated like every sibling field: presence below
/// this version is a smuggled field and rejected. Unlike `sid`, `attrs`
/// is OPTIONAL at v14+ — absence simply means "no dictionaries", which
/// keeps an attribute-free document's manifest byte-identical to one
/// written before the field existed.
pub(crate) const ATTRS_MIN_VERSION: u32 = 14;

/// The manifest version at which the stored sketch–solid claim fields
/// (`consumed`, `objects[].footprints`, `objects[].source`) were retired.
/// Files declaring an OLDER version get their `consumed` index honored one
/// final time on load (retroactive consumption); a file declaring this
/// version or newer that still carries `consumed` is malformed for its own
/// declared version and is rejected (reject-not-repair).
pub(crate) const MANIFEST_CLAIMS_RETIRED_VERSION: u32 = 11;

/// The manifest version at which `sketches[].owner` (`SketchOwner`,
/// component-edit-parity.md phase K1) was introduced. Version-gated, not
/// presence-gated, the mirror image of [`MANIFEST_CLAIMS_RETIRED_VERSION`]:
/// a file declaring an OLDER version that still carries an `owner` field is
/// malformed for its own declared version and is rejected, never silently
/// honored (reject-not-repair).
pub(crate) const SKETCH_OWNER_MIN_VERSION: u32 = 13;

/// The manifest version at which the top-level `camera` block was
/// introduced (docs/design/camera.md §5). A file declaring an OLDER version
/// that still carries a `camera` block is malformed for its own declared
/// version and is rejected (reject-not-repair) — no legitimate pre-v13
/// writer ever emitted one, so its presence means a hand-edited or smuggled
/// field, not a real older camera.
pub(crate) const CAMERA_MANIFEST_VERSION: u32 = 13;

/// The manifest version at which `axes` (tool-parity design §4) was
/// introduced. Version-gated, not presence-gated, the mirror image of
/// [`MANIFEST_CLAIMS_RETIRED_VERSION`]: a file declaring an OLDER version
/// that still carries an `axes` field is malformed for its own declared
/// version and is rejected, never silently honored (reject-not-repair).
pub(crate) const AXES_MIN_VERSION: u32 = 13;

/// The manifest version at which the top-level `annotations` field was
/// introduced (dimension and leader-text entities). Presence is
/// version-gated, not merely field-optional: a file declaring an OLDER
/// version has no business carrying this field at all — same
/// reject-not-repair posture as [`MANIFEST_CLAIMS_RETIRED_VERSION`], just in
/// the opposite direction (a field introduced at this version, rather than
/// one retired at it). A file that smuggles `annotations` under an older
/// declared version is malformed for its own declared version and is
/// rejected rather than silently loaded.
pub(crate) const ANNOTATIONS_MANIFEST_VERSION: u32 = 13;

/// The `attrs` wire shape (manifest v14+): namespace → key → JSON value,
/// `BTreeMap` end to end so serialization order is deterministic.
pub(crate) type AttrsDto = BTreeMap<String, BTreeMap<String, serde_json::Value>>;

/// Encodes an in-memory dictionary for the manifest. Total: stored values
/// were validated finite at the mutation boundary.
fn attrs_to_dto(dict: &crate::attr::AttrDict) -> AttrsDto {
    dict.iter()
        .map(|(ns, entries)| {
            (
                ns.clone(),
                entries
                    .iter()
                    .map(|(k, v)| (k.clone(), v.to_json()))
                    .collect(),
            )
        })
        .collect()
}

/// Decodes a manifest dictionary, enforcing what [`crate::Document::attr_set`]
/// enforces live: non-empty names, representable finite numbers. A
/// violation is a malformed manifest — reject-not-repair.
fn attrs_from_dto(dto: &AttrsDto, what: &str) -> Result<crate::attr::AttrDict, LoadError> {
    let mut dict = crate::attr::AttrDict::new();
    for (ns, entries) in dto {
        if ns.is_empty() {
            return Err(LoadError::MalformedManifest {
                what: format!("{what}: empty attribute namespace"),
            });
        }
        let mut out = BTreeMap::new();
        for (key, value) in entries {
            if key.is_empty() {
                return Err(LoadError::MalformedManifest {
                    what: format!("{what}: empty attribute key in namespace '{ns}'"),
                });
            }
            let parsed = crate::attr::AttrValue::from_json(value).map_err(|e| {
                LoadError::MalformedManifest {
                    what: format!("{what}: attribute '{ns}':'{key}': {e}"),
                }
            })?;
            out.insert(key.clone(), parsed);
        }
        // A key-less namespace holds nothing addressable; the live table
        // never stores one (apply_attr_remove tidies), so don't let a
        // hand-written file introduce it either.
        if !out.is_empty() {
            dict.insert(ns.clone(), out);
        }
    }
    Ok(dict)
}

/// A face or edge dictionary's v9 geometry-buffer bytes: the manifest
/// `attrs` JSON shape, compact. Deterministic (`BTreeMap` order end to
/// end), so equal dictionaries always write equal bytes.
fn attr_dict_json(dict: &crate::attr::AttrDict) -> Vec<u8> {
    serde_json::to_vec(&attrs_to_dto(dict)).expect("a validated dictionary serializes")
}

/// Reads one v9 dictionary entry (`u8` flag, then `u32` length and UTF-8
/// JSON when the flag is 1). Validated as strictly as a live write: every
/// namespace and key non-empty, every namespace holding a key, every value
/// representable ([`crate::attr::AttrValue::from_json`]). A present entry
/// with no namespace is malformed (the writer never emits one).
fn read_attr_dict(r: &mut ByteReader<'_>) -> Result<Option<crate::attr::AttrDict>, DecodeError> {
    match r.read_u8()? {
        0 => return Ok(None),
        1 => {}
        _ => {
            return Err(DecodeError::Corrupt {
                offset: r.pos - 1,
                what: "attribute dictionary flag must be 0 or 1",
            });
        }
    }
    let len = r.read_u32()? as usize;
    let start = r.pos;
    let bytes = r.read_slice(len)?;
    let corrupt = |what: &'static str| DecodeError::Corrupt {
        offset: start,
        what,
    };
    let dto: AttrsDto = serde_json::from_slice(bytes)
        .map_err(|_| corrupt("attribute dictionary is not valid JSON"))?;
    if dto.is_empty() {
        return Err(corrupt("attribute dictionary is empty"));
    }
    let mut dict = crate::attr::AttrDict::new();
    for (ns, entries) in dto {
        if ns.is_empty() {
            return Err(corrupt("attribute dictionary has an empty namespace"));
        }
        if entries.is_empty() {
            return Err(corrupt("attribute namespace holds no key"));
        }
        let mut out = BTreeMap::new();
        for (key, value) in entries {
            if key.is_empty() {
                return Err(corrupt("attribute dictionary has an empty key"));
            }
            let parsed = crate::attr::AttrValue::from_json(&value)
                .map_err(|_| corrupt("attribute value is not representable"))?;
            out.insert(key, parsed);
        }
        dict.insert(ns, out);
    }
    Ok(Some(dict))
}

/// Sentinel `u32` standing in for `None` wherever a material id is written in a
/// geometry buffer (HEW_FILE_FORMAT.md/). Dense material ids never reach it.
pub const NO_MATERIAL: u32 = u32::MAX;

/// Magic bytes at the start of every geometry buffer.
const GEOMETRY_MAGIC: &[u8; 4] = b"HEWG";

// ════════════════════════════════════════════════════════════════════════════
// Error types
// ════════════════════════════════════════════════════════════════════════════

/// Typed failures of [`Object::decode`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// The buffer announces a version this build does not read.
    UnsupportedVersion {
        /// The version found in the header.
        found: u32,
    },
    /// The buffer ends before its announced contents do.
    Truncated,
    /// A structurally unreadable buffer (bad magic, impossible counts,
    /// out-of-range indices).
    Corrupt {
        /// Byte offset of the first inconsistency.
        offset: usize,
        /// What was wrong there.
        what: &'static str,
    },
    /// The buffer parsed, but the geometry it describes fails the topology
    /// validator. Surfaced verbatim; nothing is repaired.
    InvalidTopology(TopologyError),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::UnsupportedVersion { found } => {
                write!(
                    f,
                    "geometry buffer version {found} is not supported \
                     (this build reads up to {GEOMETRY_MAX_READ})"
                )
            }
            DecodeError::Truncated => write!(f, "geometry buffer is truncated"),
            DecodeError::Corrupt { offset, what } => {
                write!(f, "geometry buffer corrupt at byte {offset}: {what}")
            }
            DecodeError::InvalidTopology(e) => {
                write!(f, "decoded geometry is invalid: {e}")
            }
        }
    }
}

impl std::error::Error for DecodeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            DecodeError::InvalidTopology(e) => Some(e),
            _ => None,
        }
    }
}

/// Typed failures of [`crate::document::Document::load`] (HEW_FILE_FORMAT.md).
/// A corrupt, truncated, or hand-tampered file produces one of these — never a
/// panic and never a quietly-broken document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    /// Not a readable `.hew` container (bad zip, missing `manifest.json`).
    NotAContainer,
    /// A zip that starts like a `.hew` container but has lost its end (the
    /// central directory a zip keeps last): a file cut short, most often by
    /// a download or copy that did not finish.
    Incomplete,
    /// The manifest announces a `format_version` this build does not read.
    UnsupportedVersion {
        /// The version found in the manifest.
        found: u32,
        /// The oldest release that reads this container, when the file
        /// names one (D5): the manifest's `needs_hew` for a container above
        /// [`MANIFEST_MAX_READ`], a feature's `since` for a rule this build
        /// does not know (D10), `None` for a geometry buffer above
        /// [`GEOMETRY_MAX_READ`] or a malformed value.
        needs_hew: Option<String>,
    },
    /// `manifest.json` is missing a required field or is otherwise malformed.
    MalformedManifest {
        /// A human-readable description of what was wrong.
        what: String,
    },
    /// A definition, or the document as a whole, expands beyond
    /// `MAX_EXPANDED_PLACEMENTS`
    /// leaf placements (HEW_FILE_FORMAT.md, "leaf placement").
    TooManyPlacements {
        /// What expands, as the message names it: `"definitions expand"`
        /// for one definition past the bound, `"the document expands"` for
        /// the world's sum.
        what: &'static str,
    },
    /// Definitions nest beyond
    /// [`MAX_COMPONENT_DEPTH`](crate::MAX_COMPONENT_DEPTH) levels.
    NestingTooDeep,
    /// A manifest reference (member, def, base material, consumed pair, …)
    /// points at a dense id with no corresponding entry.
    DanglingReference {
        /// A human-readable description of the broken reference.
        what: String,
    },
    /// A referenced container entry (a geometry buffer or texture asset) is
    /// missing from the zip.
    MissingAsset {
        /// The entry path that was referenced but not found.
        path: String,
    },
    /// A geometry buffer failed to decode or validate. Surfaced verbatim.
    Geometry(DecodeError),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::NotAContainer => write!(f, "not a readable .hew container"),
            LoadError::Incomplete => write!(f, "the .hew container is cut short or damaged"),
            // The app reads the release from the `(needs Hew X)` tail (D23).
            // Without one the version may be the manifest's or a geometry
            // buffer's, so the text names neither.
            LoadError::UnsupportedVersion {
                found,
                needs_hew: Some(release),
            } => write!(
                f,
                "this file uses format version {found}, newer than this build reads \
                 (needs Hew {release})"
            ),
            LoadError::UnsupportedVersion {
                found,
                needs_hew: None,
            } => write!(
                f,
                "this file uses format version {found}, newer than this build reads"
            ),
            LoadError::MalformedManifest { what } => write!(f, "malformed manifest: {what}"),
            LoadError::TooManyPlacements { what } => write!(
                f,
                "{what} beyond {} placements",
                crate::document::MAX_EXPANDED_PLACEMENTS
            ),
            LoadError::NestingTooDeep => write!(
                f,
                "definitions nest beyond {} levels",
                crate::MAX_COMPONENT_DEPTH
            ),
            LoadError::DanglingReference { what } => write!(f, "dangling reference: {what}"),
            LoadError::MissingAsset { path } => write!(f, "missing container entry: {path}"),
            LoadError::Geometry(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LoadError::Geometry(e) => Some(e),
            _ => None,
        }
    }
}

impl From<DecodeError> for LoadError {
    /// A buffer above [`GEOMETRY_MAX_READ`] is a container change, not
    /// damage (D6): it becomes [`LoadError::UnsupportedVersion`] with no
    /// `needs_hew`. Every other decode failure, version 0 included, is
    /// [`LoadError::Geometry`].
    fn from(e: DecodeError) -> LoadError {
        match e {
            DecodeError::UnsupportedVersion { found } if found > GEOMETRY_MAX_READ => {
                LoadError::UnsupportedVersion {
                    found,
                    needs_hew: None,
                }
            }
            e => LoadError::Geometry(e),
        }
    }
}

// ════════════════════════════════════════════════════════════════════════════
// Geometry buffer codec (HEW_FILE_FORMAT.md)
// ════════════════════════════════════════════════════════════════════════════

/// Total order on positions by coordinate bits (`total_cmp`), for the
/// canonical geometry writer. Bit-exact comparison is deliberate: the kernel
/// is bit-for-bit deterministic (DEVELOPMENT.md §7), so identical replayed
/// geometry carries identical bits and canonical order must not quantize.
fn pos_cmp(a: Point3, b: Point3) -> std::cmp::Ordering {
    a.x.total_cmp(&b.x)
        .then_with(|| a.y.total_cmp(&b.y))
        .then_with(|| a.z.total_cmp(&b.z))
}

/// Lexicographic order on position sequences (element-wise, then by length).
fn ring_cmp(a: &[Point3], b: &[Point3]) -> std::cmp::Ordering {
    for (p, q) in a.iter().zip(b) {
        let c = pos_cmp(*p, *q);
        if c != std::cmp::Ordering::Equal {
            return c;
        }
    }
    a.len().cmp(&b.len())
}

/// Total order on optional UV frames for the canonical face sort: frameless
/// faces first, then frames compared elementwise (`s`, `t`, `u0`, `v0`) by
/// `total_cmp` — the same bit-exact order positions use, so `-0.0`/`0.0` and
/// NaN payloads cannot make the sort non-total.
/// A surface claim as the geometry buffer writes it (v10 face block): the
/// kind byte (1 cylinder, 2 sphere, 3 torus, 4 cone) and the payload f64s in
/// wire order. One table, shared by the encoder and the canonical sort.
fn surface_wire(s: &crate::topo::SurfaceRef) -> (u8, Vec<f64>) {
    use crate::topo::SurfaceRef;
    match *s {
        SurfaceRef::Cylinder {
            axis_point: p,
            axis: a,
            radius,
        } => (1, vec![p.x, p.y, p.z, a.x, a.y, a.z, radius]),
        SurfaceRef::Sphere { center: c, radius } => (2, vec![c.x, c.y, c.z, radius]),
        SurfaceRef::Torus {
            center: c,
            axis: a,
            major_radius,
            minor_radius,
        } => (
            3,
            vec![c.x, c.y, c.z, a.x, a.y, a.z, major_radius, minor_radius],
        ),
        SurfaceRef::Cone {
            apex: p,
            axis: a,
            half_angle,
        } => (4, vec![p.x, p.y, p.z, a.x, a.y, a.z, half_angle]),
    }
}

/// Number of payload f64s a surface kind byte carries (v10), `None` for a
/// kind outside 1..=4.
fn surface_payload_len(kind: u8) -> Option<usize> {
    match kind {
        1 => Some(7),
        2 => Some(4),
        3 => Some(8),
        4 => Some(7),
        _ => None,
    }
}

/// Rebuilds and checks a decoded surface claim from its kind byte and
/// payload: the parameter invariants that need no geometry (unit axes within
/// [`tol::NORMAL_DIRECTION`], finite radii, sphere radius and both torus
/// radii `> POINT_MERGE`, cone half-angle in `(0, π/2)`). The face-level
/// invariants run in `validate()` after the rebuild.
fn surface_from_wire(kind: u8, c: &[f64]) -> Result<crate::topo::SurfaceRef, &'static str> {
    use crate::topo::SurfaceRef;
    let unit = |x: f64, y: f64, z: f64| {
        let v = Vec3::new(x, y, z);
        ((v.length() - 1.0).abs() <= crate::tol::NORMAL_DIRECTION).then_some(v)
    };
    match kind {
        1 => Ok(SurfaceRef::Cylinder {
            axis_point: Point3::new(c[0], c[1], c[2]),
            axis: Vec3::new(c[3], c[4], c[5]),
            radius: c[6],
        }),
        2 => {
            if !(c[3].is_finite() && c[3] > crate::tol::POINT_MERGE) {
                return Err("sphere radius out of range");
            }
            Ok(SurfaceRef::Sphere {
                center: Point3::new(c[0], c[1], c[2]),
                radius: c[3],
            })
        }
        3 => {
            let axis = unit(c[3], c[4], c[5]).ok_or("torus axis is not a unit vector")?;
            if !(c[6].is_finite() && c[6] > crate::tol::POINT_MERGE) {
                return Err("torus major radius out of range");
            }
            if !(c[7].is_finite() && c[7] > crate::tol::POINT_MERGE) {
                return Err("torus minor radius out of range");
            }
            Ok(SurfaceRef::Torus {
                center: Point3::new(c[0], c[1], c[2]),
                axis,
                major_radius: c[6],
                minor_radius: c[7],
            })
        }
        4 => {
            let axis = unit(c[3], c[4], c[5]).ok_or("cone axis is not a unit vector")?;
            if !(c[6] > 0.0 && c[6] < std::f64::consts::FRAC_PI_2) {
                return Err("cone half-angle out of range");
            }
            Ok(SurfaceRef::Cone {
                apex: Point3::new(c[0], c[1], c[2]),
                axis,
                half_angle: c[6],
            })
        }
        _ => Err("surface kind out of range"),
    }
}

/// Wire value of a [`crate::topo::BlendKind`] (v10).
fn blend_kind_wire(k: crate::topo::BlendKind) -> u8 {
    match k {
        crate::topo::BlendKind::Fillet => 0,
        crate::topo::BlendKind::Chamfer => 1,
        crate::topo::BlendKind::Profile => 2,
    }
}

/// Wire value of a [`crate::topo::BlendRole`] (v10).
fn blend_role_wire(r: crate::topo::BlendRole) -> u8 {
    match r {
        crate::topo::BlendRole::Strip => 0,
        crate::topo::BlendRole::Corner => 1,
        crate::topo::BlendRole::Runout => 2,
    }
}

fn uv_frame_cmp(a: &Option<UvFrame>, b: &Option<UvFrame>) -> std::cmp::Ordering {
    fn key(f: &UvFrame) -> [f64; 8] {
        [f.s.x, f.s.y, f.s.z, f.t.x, f.t.y, f.t.z, f.u0, f.v0]
    }
    match (a, b) {
        (None, None) => std::cmp::Ordering::Equal,
        (None, Some(_)) => std::cmp::Ordering::Less,
        (Some(_), None) => std::cmp::Ordering::Greater,
        (Some(fa), Some(fb)) => key(fa)
            .iter()
            .zip(key(fb))
            .map(|(x, y)| x.total_cmp(&y))
            .find(|o| *o != std::cmp::Ordering::Equal)
            .unwrap_or(std::cmp::Ordering::Equal),
    }
}

/// The rotation start that makes `ring` lexicographically smallest under
/// [`ring_cmp`]. Winding is preserved — only the starting vertex of the
/// (implicitly closed) loop is canonicalized. Among equal smallest
/// rotations (a ring that repeats itself) the earliest start wins.
///
/// Linear in the ring's length: the two-pointer minimum-rotation scan.
/// Two candidate starts `i` and `j` are compared `k` positions deep; on a
/// difference at depth `k` the larger candidate, and every start up to `k`
/// past it, cannot be the smallest rotation, so it jumps past them. Each
/// comparison advances `i + j + k`, which never exceeds `3n`.
fn canonical_rotation(ring: &[Point3]) -> usize {
    use std::cmp::Ordering;
    let n = ring.len();
    let (mut i, mut j, mut k) = (0usize, 1usize, 0usize);
    while i < n && j < n && k < n {
        match pos_cmp(ring[(i + k) % n], ring[(j + k) % n]) {
            Ordering::Equal => k += 1,
            Ordering::Greater => {
                i += k + 1;
                if i == j {
                    i += 1;
                }
                k = 0;
            }
            Ordering::Less => {
                j += k + 1;
                if i == j {
                    j += 1;
                }
                k = 0;
            }
        }
    }
    i.min(j)
}

/// The rotation [`canonical_rotation`] computed by comparing every
/// candidate start with the best so far: quadratic, kept as the reference
/// its property test holds the linear scan to.
#[cfg(test)]
fn canonical_rotation_quadratic(ring: &[Point3]) -> usize {
    let n = ring.len();
    let mut best = 0usize;
    for cand in 1..n {
        let mut ord = std::cmp::Ordering::Equal;
        for k in 0..n {
            ord = pos_cmp(ring[(cand + k) % n], ring[(best + k) % n]);
            if ord != std::cmp::Ordering::Equal {
                break;
            }
        }
        if ord == std::cmp::Ordering::Less {
            best = cand;
        }
    }
    best
}

/// The plane a face's outer loop refits to when a file is opened: Newell's
/// best-fit plane ([`Plane::from_polygon`]) through the ring in the order
/// the writer emits it (rotated to its canonical start). The Newell vector
/// `n` is twice the enclosed area; the ring spans a plane when `|n|` is at
/// least [`crate::tol::NORMALIZE_MIN_LENGTH`] m², or when its width (`|n|`
/// over half its perimeter) is at least [`crate::tol::MIN_FACE_WIDTH`], or,
/// on an `imported` object (one held to the import planarity tolerance),
/// for a smaller ring when every edge is at least
/// [`crate::tol::SMALL_RING_MIN_EDGE`] and `n`, taken about the ring's first
/// vertex, is at least [`crate::tol::SMALL_RING_MIN_SHAPE`] times the
/// perimeter squared. Every test reads the ring's own shape, so moving a
/// face never changes the verdict beyond rounding. (A boolean cutting a
/// dense scan's facets can leave a sub-micron triangle whose normal is
/// perfectly well defined. On native geometry the area and width floors
/// stand: a drawn corner that small stays drawing.)
/// The loader refits every face with it (the plane of a face whose file
/// omits it, and the winding a stored plane must face with) and
/// [`Object::validate`] requires every live face to pass it, so one
/// predicate decides both and no committed state can be one the file
/// format cannot reopen.
pub(crate) fn outer_ring_plane(
    ring: &[Point3],
    imported: bool,
) -> Result<Plane, crate::math::MathError> {
    let rotated = canonical_ring(ring);
    Plane::from_polygon(&rotated).or_else(|e| {
        if imported {
            small_ring_plane(&rotated).ok_or(e)
        } else {
            Err(e)
        }
    })
}

/// [`outer_ring_plane`] without the width and small-ring allowances: the
/// plane only when the ring encloses at least the area cutoff. The blend
/// planner uses it to judge a shrinking cap collapsed to a point (closed by
/// a pole), which is a question of size, not of what a file can reopen.
pub(crate) fn outer_ring_area_plane(ring: &[Point3]) -> Result<Plane, crate::math::MathError> {
    Plane::from_polygon_import(&canonical_ring(ring))
}

/// The plane to give a face fit from its own outer ring `outer`, whose
/// other boundary points (its holes') are `holes`: the plane a file refits
/// from that ring ([`outer_ring_plane`], with the imported allowance when
/// `tol` is the import tolerance) when every point lies within `tol` of it,
/// so a file need not store the plane; otherwise Newell's fit over the ring
/// in its own order ([`Plane::from_polygon`]), the plane such a face always
/// had. Far from the origin the two can differ by more than the tolerance,
/// and either may be the one the face's points fit.
pub(crate) fn own_ring_plane(
    outer: &[Point3],
    holes: &[Point3],
    tol: f64,
) -> Result<Plane, crate::math::MathError> {
    let refit = outer_ring_plane(outer, tol > crate::tol::PLANE_DIST);
    match refit {
        Ok(refit)
            if outer
                .iter()
                .chain(holes)
                .all(|&p| refit.signed_distance(p).abs() <= tol) =>
        {
            Ok(refit)
        }
        // A ring only the imported allowance gives a plane keeps that one.
        _ => Plane::from_polygon(outer).or_else(|e| refit.map_err(|_| e)),
    }
}

/// `ring` rotated to its canonical start ([`canonical_rotation`]).
fn canonical_ring(ring: &[Point3]) -> Vec<Point3> {
    let start = canonical_rotation(ring);
    let n = ring.len();
    (0..n).map(|k| ring[(start + k) % n]).collect()
}

/// [`outer_ring_plane`]'s plane for a ring under the area cutoff, when its
/// edges and shape allow one (Newell's accumulation as in
/// [`Plane::from_polygon`], about the first vertex, scaled before
/// normalizing).
fn small_ring_plane(ring: &[Point3]) -> Option<Plane> {
    if ring.len() < 3 {
        return None;
    }
    let o = ring[0];
    let mut nv = crate::math::Vec3::ZERO;
    let mut centroid = crate::math::Vec3::ZERO;
    let mut perimeter = 0.0;
    for (i, &p) in ring.iter().enumerate() {
        let q = ring[(i + 1) % ring.len()];
        let edge = (q - p).length();
        if edge.is_nan() || edge < crate::tol::SMALL_RING_MIN_EDGE {
            return None;
        }
        let (a, b) = (p - o, q - o);
        nv.x += (a.y - b.y) * (a.z + b.z);
        nv.y += (a.z - b.z) * (a.x + b.x);
        nv.z += (a.x - b.x) * (a.y + b.y);
        centroid = centroid + a;
        perimeter += edge;
    }
    let len = nv.length();
    if len.is_nan() || len < crate::tol::SMALL_RING_MIN_SHAPE * perimeter * perimeter {
        return None;
    }
    let largest = nv.x.abs().max(nv.y.abs()).max(nv.z.abs());
    let centroid = o + centroid / (ring.len() as f64);
    Plane::from_point_normal(centroid, nv / largest).ok()
}

/// What is wrong with `plane` as the stored plane of a face whose outer
/// ring refits to `refit` ([`outer_ring_plane`]), or `None` when nothing
/// is: the normal and offset are finite, the normal is unit length within
/// [`crate::tol::NORMAL_DIRECTION`], and it lies on the same side as the
/// ring's Newell vector (the face's winding) whenever that refit is finite.
/// The v11 reader rejects a stored plane that fails this, and the writer
/// stores none that does: a face carrying such a plane is written for the
/// refit, so it reopens as a v10 file refit it.
pub(crate) fn stored_plane_fault(plane: &Plane, refit: &Plane) -> Option<&'static str> {
    let n = plane.normal();
    if !(n.x.is_finite() && n.y.is_finite() && n.z.is_finite() && plane.offset().is_finite()) {
        return Some("stored face plane is not finite");
    }
    if (n.length() - 1.0).abs() > crate::tol::NORMAL_DIRECTION {
        return Some("stored face plane normal is not a unit vector");
    }
    // A ring so large its Newell vector overflows its length has no refit
    // (`Plane::from_polygon` refuses it), so it never reaches here. Only a
    // refit with a non-finite normal is skipped.
    let w = refit.normal();
    if w.x.is_finite() && w.y.is_finite() && w.z.is_finite() && n.dot(w) <= 0.0 {
        return Some("stored face plane faces against its outer loop's winding");
    }
    None
}

/// Whether a face whose outer ring refits to `refit` ([`outer_ring_plane`])
/// and whose boundary points (outer ring and holes) are `points` reopens on
/// `plane` when a file stores it: the reader accepts it
/// ([`stored_plane_fault`]) and every point lies within `tol` of it. The
/// writer stores a plane only when this holds, a pre-v11 reader takes a
/// fallback plane only when it does, and a transform maps a face onto one
/// only when it does, so the three agree on which planes a file keeps.
pub(crate) fn face_plane_reopens(
    plane: &Plane,
    refit: &Plane,
    points: impl IntoIterator<Item = Point3>,
    tol: f64,
) -> bool {
    stored_plane_fault(plane, refit).is_none()
        && points
            .into_iter()
            .all(|p| plane.signed_distance(p).abs() <= tol)
}

/// The most vertices a ring may have for the largest-triple candidate of
/// [`legacy_face_plane`]: the search is cubic in the ring's length, and a
/// crafted file of many long rings that all miss the refit would otherwise
/// hang the reader (64 vertices is about 42,000 triples a face; 512 was
/// about 22 million), so a longer ring skips that candidate.
const LEGACY_TRIPLE_MAX_RING: usize = 64;

/// The plane a face of a pre-v11 buffer reopens on. Those buffers do not
/// store planes, so the reader refits one from the outer ring (`refit`,
/// [`outer_ring_plane`]). When some boundary point (`points`: the outer
/// ring's and every hole's) strays from it beyond `tol`, the file never
/// said which plane the face had, so a fixed, ordered list of other
/// candidates is tried: the least-squares plane through the outer ring,
/// then the plane through the ring's largest-area vertex triple. The first
/// that holds every point within `tol`, oriented with the ring's winding,
/// is the face's plane. No point moves. When none fits, `refit` comes
/// back and the validator rejects the face as not flat, as it always has.
pub(crate) fn legacy_face_plane(
    refit: Plane,
    outer: &[Point3],
    points: &[Point3],
    tol: f64,
) -> Plane {
    let fits = |plane: &Plane| {
        points
            .iter()
            .all(|&p| plane.signed_distance(p).abs() <= tol)
    };
    if fits(&refit) {
        return refit;
    }
    let ring = canonical_ring(outer);
    let winding = refit.normal();
    // A candidate normal turned to the winding's side, through `at`.
    let oriented = |normal: Vec3, at: Vec3| -> Option<Plane> {
        let len = normal.length();
        if !(len.is_finite() && len > 0.0) {
            return None;
        }
        let unit = normal / len;
        let side = unit.dot(winding);
        let unit = if side > 0.0 {
            unit
        } else if side < 0.0 {
            -unit
        } else {
            return None;
        };
        Plane::from_unit_normal_offset(unit, unit.dot(at)).ok()
    };
    [
        least_squares_normal(&ring, winding),
        largest_triple_normal(&ring),
    ]
    .into_iter()
    .flatten()
    .filter_map(|(normal, at)| oriented(normal, at))
    .find(|plane| face_plane_reopens(plane, &refit, points.iter().copied(), tol))
    .unwrap_or(refit)
}

/// The least-squares plane through `ring` as `(normal, a point on it)`:
/// heights along `axis` (the ring's Newell normal) fitted as a linear
/// function of the two in-plane coordinates about the ring's centroid.
/// `None` when the fit is singular.
fn least_squares_normal(ring: &[Point3], axis: Vec3) -> Option<(Vec3, Vec3)> {
    // An in-plane frame: the world axis least aligned with `axis`, crossed.
    let (ax, ay, az) = (axis.x.abs(), axis.y.abs(), axis.z.abs());
    let pick = if ax <= ay && ax <= az {
        Vec3::new(1.0, 0.0, 0.0)
    } else if ay <= az {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        Vec3::new(0.0, 0.0, 1.0)
    };
    let u = axis.cross(pick).normalized().ok()?;
    let v = axis.cross(u);
    let count = ring.len() as f64;
    let centroid = ring
        .iter()
        .fold(Vec3::new(0.0, 0.0, 0.0), |s, p| s + p.to_vec())
        / count;
    let (mut sxx, mut sxy, mut syy, mut sx, mut sy) = (0.0, 0.0, 0.0, 0.0, 0.0);
    let (mut sxh, mut syh, mut sh) = (0.0, 0.0, 0.0);
    for p in ring {
        let q = p.to_vec() - centroid;
        let (x, y, h) = (q.dot(u), q.dot(v), q.dot(axis));
        sxx += x * x;
        sxy += x * y;
        syy += y * y;
        sx += x;
        sy += y;
        sxh += x * h;
        syh += y * h;
        sh += h;
    }
    // [sxx sxy sx; sxy syy sy; sx sy n] [a b d]ᵀ = [sxh syh sh]ᵀ, by Cramer.
    let det3 = |m: [[f64; 3]; 3]| {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let m = [[sxx, sxy, sx], [sxy, syy, sy], [sx, sy, count]];
    let rhs = [sxh, syh, sh];
    let det = det3(m);
    if !(det.is_finite() && det != 0.0) {
        return None;
    }
    let with = |col: usize| {
        let mut c = m;
        for (row, r) in c.iter_mut().zip(rhs) {
            row[col] = r;
        }
        det3(c) / det
    };
    let (a, b, d) = (with(0), with(1), with(2));
    let normal = axis - u * a - v * b;
    Some((normal, centroid + axis * d))
}

/// The normal of the vertex triple of `ring` spanning the largest area,
/// as `(normal, one of its vertices)`: the first such triple in ring order
/// on a tie. `None` for a ring longer than [`LEGACY_TRIPLE_MAX_RING`] or
/// one whose triples span no area.
fn largest_triple_normal(ring: &[Point3]) -> Option<(Vec3, Vec3)> {
    let n = ring.len();
    if n > LEGACY_TRIPLE_MAX_RING {
        return None;
    }
    let mut best: Option<(f64, Vec3, Vec3)> = None;
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                let cross = (ring[j] - ring[i]).cross(ring[k] - ring[i]);
                let area = cross.length_squared();
                if area > best.map_or(0.0, |b| b.0) {
                    best = Some((area, cross, ring[i].to_vec()));
                }
            }
        }
    }
    best.map(|(_, normal, at)| (normal, at))
}

impl Object {
    /// Encodes this Object's geometry as a versioned, deterministic binary
    /// buffer (HEW_FILE_FORMAT.md; see module docs for the obligations).
    ///
    /// Per-face and base materials are written as the document's **dense**
    /// material ids: `material_dense` maps a live [`MaterialId`] to its dense id
    /// (the same id space the manifest uses). For a material-free object the
    /// closure is never invoked. `None` materials are written as [`NO_MATERIAL`].
    pub fn encode(&self, material_dense: &impl Fn(MaterialId) -> u32) -> Vec<u8> {
        self.encode_version(material_dense, GEOMETRY_FORMAT_VERSION)
    }

    /// True when the Object carries anything only a v10 buffer can hold: a
    /// sphere, torus or cone claim, a crease flag, or a blend tag. Such an
    /// Object is always written at v10 or later, so nothing is ever dropped.
    fn has_curve_geometry(&self) -> bool {
        self.faces.values().any(|f| {
            f.blend.is_some()
                || matches!(
                    f.surface,
                    Some(
                        crate::topo::SurfaceRef::Sphere { .. }
                            | crate::topo::SurfaceRef::Torus { .. }
                            | crate::topo::SurfaceRef::Cone { .. }
                    )
                )
        }) || self.edges.values().any(|e| e.crease)
    }

    /// [`Object::encode`] at a given buffer `version`: the current one for a
    /// save, or [`HASHED_GEOMETRY_VERSION`] for a `state_hash` of an Object
    /// without dictionaries or curve data (the v8 layout is the v9 layout
    /// without the dictionary blocks, and v9 is v10 without the crease and
    /// blend blocks). An Object that carries a dictionary is always written
    /// at v9 or later, and one that carries curve data at v10 or later, so
    /// nothing is ever dropped. Face planes (v11) are not part of a hash:
    /// the v8 to v10 layouts omit them.
    pub(crate) fn encode_version(
        &self,
        material_dense: &impl Fn(MaterialId) -> u32,
        version: u32,
    ) -> Vec<u8> {
        // The reader rebuilds each edge from the directed vertex pair its
        // loops traverse, so a pair two half-edges share would write a
        // buffer that never reopens. Fail here, at the save, in tests and
        // fuzzers, naming the pair, rather than at the next load.
        #[cfg(debug_assertions)]
        {
            let mut pairs: Vec<(crate::ids::VertexId, crate::ids::VertexId)> = self
                .half_edges
                .values()
                .map(|he| (he.origin, self.half_edges[he.next].origin))
                .collect();
            pairs.sort_unstable();
            if let Some(w) = pairs.windows(2).find(|w| w[0] == w[1]) {
                let (a, b) = w[0];
                panic!(
                    "encode: two half-edges run {a:?} -> {b:?} ({:?} -> {:?}); \
                     the buffer would not reopen",
                    self.vertices[a].position, self.vertices[b].position
                );
            }
        }
        let version = if self.has_curve_geometry() {
            version.max(CURVES_GEOMETRY_VERSION)
        } else if self.has_element_attrs() {
            version.max(ELEMENT_ATTRS_GEOMETRY_VERSION)
        } else {
            version
        };
        let mut buf = Vec::new();

        // --- header ---
        buf.extend_from_slice(GEOMETRY_MAGIC);
        buf.extend_from_slice(&version.to_le_bytes());

        // watertight byte
        let wt_byte: u8 = match self.watertight {
            crate::topo::WatertightState::Watertight => 1,
            crate::topo::WatertightState::Open => 0,
        };
        buf.push(wt_byte);

        // base material
        let base_mat_id: u32 = match self.default_material {
            Some(m) => material_dense(m),
            None => NO_MATERIAL,
        };
        buf.extend_from_slice(&base_mat_id.to_le_bytes());

        // imported flag (v3): 1 when this object carries the wider import
        // planarity tolerance, 0 for strict native geometry.
        let imported: u8 = u8::from(self.planarity_tol > crate::tol::PLANE_DIST);
        buf.push(imported);

        // --- canonical emission order ---
        // Slotmap iteration is deterministic for one live object, but slot
        // ASSIGNMENT is a function of the object's mutation history, not its
        // geometry: undo/redo cycles route reallocation through the slot
        // free-list, so two semantically identical objects (the same ops
        // replayed after a full unwind) can hold the same geometry in
        // different slots — and a slot-ordered writer would emit different
        // bytes for them (`tests/doc_replay_diverge_repro.rs`). Vertices and
        // faces are therefore emitted in a topology-derived canonical order:
        // every loop is rotated to start at its lexicographically smallest
        // position, a face's hole loops are sorted among themselves, faces
        // are sorted by their canonicalized rings, and vertices are indexed
        // by first appearance in that face walk. Positions are compared by
        // `total_cmp` (bit-exact), which is sound because the kernel itself
        // is bit-for-bit deterministic (DEVELOPMENT.md §7).
        let ring_positions = |hes: &[crate::ids::HalfEdgeId]| -> Vec<Point3> {
            hes.iter()
                .map(|&h| self.vertices[self.half_edges[h].origin].position)
                .collect()
        };
        let canonical_loop =
            |loop_id: crate::ids::LoopId| -> (Vec<crate::ids::VertexId>, Vec<Point3>) {
                let hes: Vec<crate::ids::HalfEdgeId> = self.loop_half_edges(loop_id).collect();
                let ring = ring_positions(&hes);
                let start = canonical_rotation(&ring);
                let n = hes.len();
                let verts = (0..n)
                    .map(|k| self.half_edges[hes[(start + k) % n]].origin)
                    .collect();
                let ring = (0..n).map(|k| ring[(start + k) % n]).collect();
                (verts, ring)
            };

        struct CanonicalFace {
            outer_verts: Vec<crate::ids::VertexId>,
            outer_ring: Vec<Point3>,
            holes: Vec<(Vec<crate::ids::VertexId>, Vec<Point3>)>,
            mat_id: u32,
            /// The back paint (v8), `NO_MATERIAL` for none. Emitted per
            /// face, so it participates in the sort key.
            back_mat_id: u32,
            uv_frame: Option<UvFrame>,
            /// Analytic surface claim (v4) — emitted per face, so it also
            /// participates in the sort key below.
            surface: Option<crate::topo::SurfaceRef>,
            /// Per-outer-edge circle claims (v5) in canonical vertex order:
            /// entry `k` is the claim on the loop edge originating at
            /// `outer_verts[k]`. Emitted per face, so it participates in the key.
            outer_curves: Vec<Option<crate::sketch::CurveGeom>>,
            /// Per-hole-edge circle claims (v5), one list per hole in the
            /// same sorted order as `holes`.
            hole_curves: Vec<Vec<Option<crate::sketch::CurveGeom>>>,
            /// Per-outer-edge polygon claims (v7), canonical order as
            /// `outer_curves`. Participates in the sort key.
            outer_polys: Vec<Option<crate::sketch::CurveGeom>>,
            /// Per-hole-edge polygon claims (v7), paired like `hole_curves`.
            hole_polys: Vec<Vec<Option<crate::sketch::CurveGeom>>>,
            /// Per-outer-edge SOFT flags (v6), canonical order as
            /// `outer_curves`. Participates in the sort key.
            outer_soft: Vec<bool>,
            /// Per-hole-edge SOFT flags (v6), paired like `hole_curves`.
            hole_soft: Vec<Vec<bool>>,
            /// The face's attribute dictionary as its emitted JSON bytes
            /// (v9), `None` for none. Participates in the sort key.
            attrs: Option<Vec<u8>>,
            /// Per-outer-edge dictionaries (v9) as emitted JSON, canonical
            /// order as `outer_curves`. Participates in the sort key.
            outer_attrs: Vec<Option<Vec<u8>>>,
            /// Per-hole-edge dictionaries (v9), paired like `hole_curves`.
            hole_attrs: Vec<Vec<Option<Vec<u8>>>>,
            /// Per-outer-edge CREASE flags (v10), canonical order as
            /// `outer_soft`. Participates in the sort key (appended last).
            outer_crease: Vec<bool>,
            /// Per-hole-edge CREASE flags (v10), paired like `hole_soft`.
            hole_crease: Vec<Vec<bool>>,
            /// The blend tag (v10). Participates in the sort key (last).
            blend: Option<crate::topo::BlendTag>,
            /// The face's plane when it is stored (v11): `None` when the
            /// loader's refit from the outer ring gives it bit for bit, and
            /// always `None` below v11. Participates in the sort key (after
            /// the v10 payloads).
            plane: Option<Plane>,
            /// Ordinal of the owning connected component (derived from twin
            /// adjacency, NOT the stored shell list, which may lump
            /// disconnected components together); replaced by the
            /// component's canonical RANK before the face sort below.
            shell: usize,
        }

        // Ordering over an analytic surface claim (present sorts after absent,
        // then by the wire kind byte, then the payload f64s in wire order) —
        // another emitted payload, so a coincident face differing only in its
        // surface must not tie. Cylinders compare exactly as before v9.
        fn surface_cmp(
            a: &Option<crate::topo::SurfaceRef>,
            b: &Option<crate::topo::SurfaceRef>,
        ) -> std::cmp::Ordering {
            match (a, b) {
                (None, None) => std::cmp::Ordering::Equal,
                (None, Some(_)) => std::cmp::Ordering::Less,
                (Some(_), None) => std::cmp::Ordering::Greater,
                (Some(sa), Some(sb)) => {
                    let (ka, pa) = surface_wire(sa);
                    let (kb, pb) = surface_wire(sb);
                    ka.cmp(&kb).then_with(|| {
                        pa.iter()
                            .zip(&pb)
                            .map(|(x, y)| x.total_cmp(y))
                            .find(|o| *o != std::cmp::Ordering::Equal)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                }
            }
        }
        // Ordering over a blend tag: absent first, then id, kind, role.
        fn blend_cmp(
            a: &Option<crate::topo::BlendTag>,
            b: &Option<crate::topo::BlendTag>,
        ) -> std::cmp::Ordering {
            let key = |t: &Option<crate::topo::BlendTag>| {
                t.map(|t| (t.id.0, blend_kind_wire(t.kind), blend_role_wire(t.role)))
            };
            key(a).cmp(&key(b))
        }
        // Ordering over a per-edge circle-claim sequence: length, then each
        // entry (present sorts after absent, then center xyz, radius).
        fn curve_seq_cmp(
            a: &[Option<crate::sketch::CurveGeom>],
            b: &[Option<crate::sketch::CurveGeom>],
        ) -> std::cmp::Ordering {
            a.len().cmp(&b.len()).then_with(|| {
                for (ca, cb) in a.iter().zip(b) {
                    let c = match (ca, cb) {
                        (None, None) => std::cmp::Ordering::Equal,
                        (None, Some(_)) => std::cmp::Ordering::Less,
                        (Some(_), None) => std::cmp::Ordering::Greater,
                        (Some(ga), Some(gb)) => [ga.center.x, ga.center.y, ga.center.z, ga.radius]
                            .iter()
                            .zip([gb.center.x, gb.center.y, gb.center.z, gb.radius])
                            .map(|(x, y)| x.total_cmp(&y))
                            .find(|o| *o != std::cmp::Ordering::Equal)
                            .unwrap_or(std::cmp::Ordering::Equal),
                    };
                    if c != std::cmp::Ordering::Equal {
                        return c;
                    }
                }
                std::cmp::Ordering::Equal
            })
        }
        // The full per-face key: every payload the record emits participates
        // (ring, holes, material, UV frame, analytic surface, edge-curve
        // claims), so two faces compare Equal only when their emitted bytes
        // would be identical.
        fn face_key_cmp(a: &CanonicalFace, b: &CanonicalFace) -> std::cmp::Ordering {
            ring_cmp(&a.outer_ring, &b.outer_ring)
                .then_with(|| a.holes.len().cmp(&b.holes.len()))
                .then_with(|| {
                    for (ha, hb) in a.holes.iter().zip(&b.holes) {
                        let c = ring_cmp(&ha.1, &hb.1);
                        if c != std::cmp::Ordering::Equal {
                            return c;
                        }
                    }
                    std::cmp::Ordering::Equal
                })
                .then_with(|| a.mat_id.cmp(&b.mat_id))
                .then_with(|| a.back_mat_id.cmp(&b.back_mat_id))
                // Coincident faces (disjoint shells sharing positions) can
                // tie on geometry and material alone; the UV frame, analytic
                // surface, and edge-curve claims are the remaining
                // distinguishing payloads, and leaving any out of the key
                // would let such faces fall back to slot order — the drift
                // class this canonical order exists to remove.
                .then_with(|| uv_frame_cmp(&a.uv_frame, &b.uv_frame))
                .then_with(|| surface_cmp(&a.surface, &b.surface))
                .then_with(|| curve_seq_cmp(&a.outer_curves, &b.outer_curves))
                .then_with(|| a.outer_soft.cmp(&b.outer_soft))
                .then_with(|| a.hole_soft.cmp(&b.hole_soft))
                .then_with(|| {
                    for (ha, hb) in a.hole_curves.iter().zip(&b.hole_curves) {
                        let c = curve_seq_cmp(ha, hb);
                        if c != std::cmp::Ordering::Equal {
                            return c;
                        }
                    }
                    std::cmp::Ordering::Equal
                })
                .then_with(|| curve_seq_cmp(&a.outer_polys, &b.outer_polys))
                .then_with(|| {
                    for (ha, hb) in a.hole_polys.iter().zip(&b.hole_polys) {
                        let c = curve_seq_cmp(ha, hb);
                        if c != std::cmp::Ordering::Equal {
                            return c;
                        }
                    }
                    std::cmp::Ordering::Equal
                })
                // Dictionaries (v9): the face's bytes, then its edges'
                // byte sequences (absent sorts before present, present
                // compares lexicographically).
                .then_with(|| a.attrs.cmp(&b.attrs))
                .then_with(|| a.outer_attrs.cmp(&b.outer_attrs))
                .then_with(|| a.hole_attrs.cmp(&b.hole_attrs))
                // v10 payloads, appended at the END of the key so every v9
                // buffer sorts exactly as it did.
                .then_with(|| a.outer_crease.cmp(&b.outer_crease))
                .then_with(|| a.hole_crease.cmp(&b.hole_crease))
                .then_with(|| blend_cmp(&a.blend, &b.blend))
                // The stored plane (v11): omitted before stored, stored by
                // normal then offset. Last, so below v11 (always omitted)
                // the order is the v10 order.
                .then_with(|| plane_cmp(&a.plane, &b.plane))
        }
        fn plane_cmp(a: &Option<Plane>, b: &Option<Plane>) -> std::cmp::Ordering {
            let key = |p: &Plane| {
                let n = p.normal();
                [n.x, n.y, n.z, p.offset()]
            };
            match (a, b) {
                (None, None) => std::cmp::Ordering::Equal,
                (None, Some(_)) => std::cmp::Ordering::Less,
                (Some(_), None) => std::cmp::Ordering::Greater,
                (Some(pa), Some(pb)) => key(pa)
                    .iter()
                    .zip(key(pb))
                    .map(|(x, y)| x.total_cmp(&y))
                    .find(|o| *o != std::cmp::Ordering::Equal)
                    .unwrap_or(std::cmp::Ordering::Equal),
            }
        }

        // Connected components over faces, via twin adjacency (union-find).
        // Content-derived on purpose: the stored shell list is bookkeeping
        // that can hold several disconnected components in one shell (a
        // freshly decoded object does), and the tie-break below needs the
        // actual geometric grouping.
        let component_ordinal: SecondaryMap<crate::ids::FaceId, usize> = {
            let face_ids: Vec<crate::ids::FaceId> = self.faces.keys().collect();
            let index_of: SecondaryMap<crate::ids::FaceId, usize> =
                face_ids.iter().enumerate().map(|(i, &f)| (f, i)).collect();
            let mut parent: Vec<usize> = (0..face_ids.len()).collect();
            fn find(parent: &mut [usize], x: usize) -> usize {
                let mut root = x;
                while parent[root] != root {
                    root = parent[root];
                }
                let mut cur = x;
                while parent[cur] != root {
                    let next = parent[cur];
                    parent[cur] = root;
                    cur = next;
                }
                root
            }
            for he in self.half_edges.values() {
                if let Some(t) = he.twin {
                    let fa = index_of[self.loops[he.loop_id].face];
                    let fb = index_of[self.loops[self.half_edges[t].loop_id].face];
                    let (ra, rb) = (find(&mut parent, fa), find(&mut parent, fb));
                    if ra != rb {
                        parent[ra] = rb;
                    }
                }
            }
            // Compress roots to dense ordinals in face-iteration order.
            let mut ordinal_of_root: std::collections::BTreeMap<usize, usize> =
                std::collections::BTreeMap::new();
            face_ids
                .iter()
                .enumerate()
                .map(|(i, &f)| {
                    let root = find(&mut parent, i);
                    let next = ordinal_of_root.len();
                    (f, *ordinal_of_root.entry(root).or_insert(next))
                })
                .collect()
        };
        let component_count = component_ordinal
            .values()
            .copied()
            .max()
            .map_or(0, |m| m + 1);

        // A loop's per-edge circle claims in CANONICAL vertex order: entry `k`
        // is the claim on the loop edge originating at `verts[k]`. Keyed off
        // the canonical vertex order (a rotation of the raw loop) rather than
        // raw half-edge/slot order, so the bytes stay stable across undo/redo
        // slot reallocation — the whole point of the canonical writer. Decode
        // re-attaches by the same rule (edge `k` originates at stored vertex
        // `k`).
        let loop_edge_curves = |loop_id: crate::ids::LoopId,
                                verts: &[crate::ids::VertexId]|
         -> Vec<Option<crate::sketch::CurveGeom>> {
            verts
                .iter()
                .map(|&v| {
                    self.loop_half_edges(loop_id)
                        .find(|&h| self.half_edges[h].origin == v)
                        .and_then(|h| self.edges[self.half_edges[h].edge].curve)
                })
                .collect()
        };
        let loop_edge_polys = |loop_id: crate::ids::LoopId,
                               verts: &[crate::ids::VertexId]|
         -> Vec<Option<crate::sketch::CurveGeom>> {
            verts
                .iter()
                .map(|&v| {
                    self.loop_half_edges(loop_id)
                        .find(|&h| self.half_edges[h].origin == v)
                        .and_then(|h| self.edges[self.half_edges[h].edge].polygon)
                })
                .collect()
        };
        let loop_edge_attrs =
            |loop_id: crate::ids::LoopId, verts: &[crate::ids::VertexId]| -> Vec<Option<Vec<u8>>> {
                verts
                    .iter()
                    .map(|&v| {
                        self.loop_half_edges(loop_id)
                            .find(|&h| self.half_edges[h].origin == v)
                            .and_then(|h| self.attr_dict(self.edges[self.half_edges[h].edge].attrs))
                            .map(attr_dict_json)
                    })
                    .collect()
            };
        let loop_edge_soft =
            |loop_id: crate::ids::LoopId, verts: &[crate::ids::VertexId]| -> Vec<bool> {
                verts
                    .iter()
                    .map(|&v| {
                        self.loop_half_edges(loop_id)
                            .find(|&h| self.half_edges[h].origin == v)
                            .is_some_and(|h| self.edges[self.half_edges[h].edge].soft)
                    })
                    .collect()
            };
        let loop_edge_crease =
            |loop_id: crate::ids::LoopId, verts: &[crate::ids::VertexId]| -> Vec<bool> {
                verts
                    .iter()
                    .map(|&v| {
                        self.loop_half_edges(loop_id)
                            .find(|&h| self.half_edges[h].origin == v)
                            .is_some_and(|h| self.edges[self.half_edges[h].edge].crease)
                    })
                    .collect()
            };

        // The planarity tolerance the reader gives this Object: the buffer
        // stores only whether it is imported.
        let reopen_tol = if self.planarity_tol > crate::tol::PLANE_DIST {
            crate::tol::IMPORT_PLANE_DIST
        } else {
            crate::tol::PLANE_DIST
        };
        // Faces written for the refit though they carry another plane, or
        // without the analytic-surface claim they carry, because the reader
        // would refuse it: only an invalid state has one (reported once
        // below).
        let left_to_refit = std::cell::Cell::new(0usize);
        let mut canonical_faces: Vec<CanonicalFace> = self
            .faces
            .iter()
            .map(|(fid, face)| {
                let (outer_verts, outer_ring) = canonical_loop(face.outer_loop);
                let outer_curves = loop_edge_curves(face.outer_loop, &outer_verts);
                let outer_soft = loop_edge_soft(face.outer_loop, &outer_verts);
                let outer_polys = loop_edge_polys(face.outer_loop, &outer_verts);
                let outer_crease = loop_edge_crease(face.outer_loop, &outer_verts);
                let outer_attrs = loop_edge_attrs(face.outer_loop, &outer_verts);
                // Build each hole with its edge-curves, then sort the whole
                // triple by ring so the curves stay paired with their hole.
                type HoleFull = (
                    Vec<crate::ids::VertexId>,
                    Vec<Point3>,
                    Vec<Option<crate::sketch::CurveGeom>>,
                    Vec<bool>,
                    Vec<Option<crate::sketch::CurveGeom>>,
                    Vec<bool>,
                    Vec<Option<Vec<u8>>>,
                );
                let mut holes_full: Vec<HoleFull> = face
                    .inner_loops
                    .iter()
                    .map(|&il| {
                        let (hv, hr) = canonical_loop(il);
                        let hc = loop_edge_curves(il, &hv);
                        let hs = loop_edge_soft(il, &hv);
                        let hp = loop_edge_polys(il, &hv);
                        let hk = loop_edge_crease(il, &hv);
                        let ha = loop_edge_attrs(il, &hv);
                        (hv, hr, hc, hs, hp, hk, ha)
                    })
                    .collect();
                holes_full.sort_by(|a, b| ring_cmp(&a.1, &b.1));
                let holes: Vec<(Vec<crate::ids::VertexId>, Vec<Point3>)> = holes_full
                    .iter()
                    .map(|(v, r, ..)| (v.clone(), r.clone()))
                    .collect();
                let hole_curves: Vec<Vec<Option<crate::sketch::CurveGeom>>> =
                    holes_full.iter().map(|(_, _, c, ..)| c.clone()).collect();
                let hole_polys: Vec<Vec<Option<crate::sketch::CurveGeom>>> = holes_full
                    .iter()
                    .map(|(_, _, _, _, p, ..)| p.clone())
                    .collect();
                let hole_crease: Vec<Vec<bool>> = holes_full
                    .iter()
                    .map(|(_, _, _, _, _, k, _)| k.clone())
                    .collect();
                let hole_attrs: Vec<Vec<Option<Vec<u8>>>> =
                    holes_full.iter().map(|(.., a)| a.clone()).collect();
                let hole_soft: Vec<Vec<bool>> = holes_full
                    .into_iter()
                    .map(|(_, _, _, sflags, ..)| sflags)
                    .collect();
                // Stored unless the loader's refit gives it bit for bit, and
                // only when the reader accepts it: a plane its own points
                // stray from (a state the validator rejects) is left to the
                // refit, which reopens such a face as a v10 file always has.
                // A ring with no refit fails the reader either way.
                let mut written_short = false;
                let boundary = || {
                    outer_ring
                        .iter()
                        .chain(holes.iter().flat_map(|(_, ring)| ring))
                        .copied()
                };
                let (plane, reopen_plane) = if version < FACE_PLANE_GEOMETRY_VERSION {
                    (None, None)
                } else {
                    match outer_ring_plane(&outer_ring, reopen_tol > crate::tol::PLANE_DIST) {
                        Ok(refit) if refit.same_bits(&face.plane) => (None, Some(refit)),
                        Ok(refit)
                            if !face_plane_reopens(&face.plane, &refit, boundary(), reopen_tol) =>
                        {
                            written_short = true;
                            (None, Some(refit))
                        }
                        _ => (Some(face.plane), Some(face.plane)),
                    }
                };
                // An analytic-surface claim is written only when the reader's
                // validator accepts it on the plane the face reopens on
                // (`surface::validate_face_claim`, the check it runs on each
                // face's claim alone): a claim its geometry has drifted from
                // (an invalid state, e.g. a rotation far from the origin) is
                // dropped, so the face reopens as a plain facet instead of
                // making the whole file unreadable. Faces without a claim
                // (every imported mesh face) skip the check.
                let surface = match (face.surface, reopen_plane) {
                    (Some(claim), Some(on)) => {
                        let points: Vec<Point3> = boundary().collect();
                        if crate::surface::validate_face_claim(&claim, &on, &points, reopen_tol) {
                            Some(claim)
                        } else {
                            written_short = true;
                            None
                        }
                    }
                    (claim, _) => claim,
                };
                if written_short {
                    left_to_refit.set(left_to_refit.get() + 1);
                }
                CanonicalFace {
                    plane,
                    outer_verts,
                    outer_ring,
                    holes,
                    mat_id: match face.material {
                        Some(m) => material_dense(m),
                        None => NO_MATERIAL,
                    },
                    back_mat_id: match face.back_material {
                        Some(m) => material_dense(m),
                        None => NO_MATERIAL,
                    },
                    uv_frame: face.uv_frame,
                    surface,
                    outer_curves,
                    hole_curves,
                    outer_polys,
                    hole_polys,
                    outer_soft,
                    hole_soft,
                    outer_crease,
                    hole_crease,
                    blend: face.blend,
                    attrs: self.attr_dict(face.attrs).map(attr_dict_json),
                    outer_attrs,
                    hole_attrs,
                    shell: component_ordinal[fid],
                }
            })
            .collect();
        if left_to_refit.get() > 0 {
            tracing::warn!(
                target: "kernel::save",
                faces = left_to_refit.get(),
                "faces written without their plane or surface claim: it is not one \
                 the reader accepts (a point strays from it, it fails the stored-plane \
                 checks, or the face's geometry disagrees with its claimed surface)"
            );
        }

        // Faces on DIFFERENT components can tie on the full face key
        // (coincident components), and resolving such ties per-face would
        // leak storage order through the shared-vertex index assignment of
        // every OTHER face of the same components. Resolve them per-
        // COMPONENT instead: rank components by their sorted lists of face
        // keys and give a tied face its component's rank, so the whole
        // component moves in one consistent direction. Components whose
        // entire key lists tie are byte-for-byte interchangeable, so
        // whichever relative order they keep yields identical output.
        let component_rank: Vec<usize> = {
            let mut per_component: Vec<Vec<&CanonicalFace>> = vec![Vec::new(); component_count];
            for cf in &canonical_faces {
                per_component[cf.shell].push(cf);
            }
            for faces in &mut per_component {
                faces.sort_by(|a, b| face_key_cmp(a, b));
            }
            let mut order: Vec<usize> = (0..per_component.len()).collect();
            order.sort_by(|&x, &y| {
                let (sx, sy) = (&per_component[x], &per_component[y]);
                for (fa, fb) in sx.iter().zip(sy.iter()) {
                    let c = face_key_cmp(fa, fb);
                    if c != std::cmp::Ordering::Equal {
                        return c;
                    }
                }
                sx.len().cmp(&sy.len())
            });
            let mut rank = vec![0usize; per_component.len()];
            for (r, &ordinal) in order.iter().enumerate() {
                rank[ordinal] = r;
            }
            rank
        };
        for cf in &mut canonical_faces {
            cf.shell = component_rank[cf.shell];
        }

        // Sorted by index, then moved into place once: a face's record is
        // large, and a sort that moves records costs more than the
        // comparisons on a mesh of half a million faces. The sort is
        // stable, so ties keep their order exactly as sorting the records
        // would.
        let mut order: Vec<usize> = (0..canonical_faces.len()).collect();
        order.sort_by(|&i, &j| {
            let (a, b) = (&canonical_faces[i], &canonical_faces[j]);
            face_key_cmp(a, b).then_with(|| a.shell.cmp(&b.shell))
        });
        let mut slots: Vec<Option<CanonicalFace>> = canonical_faces.into_iter().map(Some).collect();
        let canonical_faces: Vec<CanonicalFace> = order
            .into_iter()
            .map(|i| slots[i].take().expect("each index once"))
            .collect();

        // Vertex order: first appearance in the canonical face walk. Valid
        // topology references every vertex from some loop; any vertex that
        // is somehow unreferenced still gets a (position-sorted) slot at the
        // end rather than being dropped (rule 4: never repair, and never
        // lose data either).
        let mut vertex_index: SecondaryMap<crate::ids::VertexId, u32> = SecondaryMap::new();
        let mut ordered_vertices: Vec<crate::ids::VertexId> =
            Vec::with_capacity(self.vertices.len());
        {
            let assign = |vid: crate::ids::VertexId,
                          vertex_index: &mut SecondaryMap<crate::ids::VertexId, u32>,
                          ordered: &mut Vec<crate::ids::VertexId>| {
                if !vertex_index.contains_key(vid) {
                    vertex_index.insert(vid, ordered.len() as u32);
                    ordered.push(vid);
                }
            };
            for cf in &canonical_faces {
                for &vid in &cf.outer_verts {
                    assign(vid, &mut vertex_index, &mut ordered_vertices);
                }
                for (hole_verts, _) in &cf.holes {
                    for &vid in hole_verts {
                        assign(vid, &mut vertex_index, &mut ordered_vertices);
                    }
                }
            }
            let mut leftovers: Vec<crate::ids::VertexId> = self
                .vertices
                .keys()
                .filter(|&vid| !vertex_index.contains_key(vid))
                .collect();
            leftovers
                .sort_by(|&a, &b| pos_cmp(self.vertices[a].position, self.vertices[b].position));
            for vid in leftovers {
                assign(vid, &mut vertex_index, &mut ordered_vertices);
            }
        }

        // --- vertices (canonical order) ---
        let vertex_count = self.vertices.len() as u32;
        buf.extend_from_slice(&vertex_count.to_le_bytes());
        for &vid in &ordered_vertices {
            let v = &self.vertices[vid];
            buf.extend_from_slice(&v.position.x.to_le_bytes());
            buf.extend_from_slice(&v.position.y.to_le_bytes());
            buf.extend_from_slice(&v.position.z.to_le_bytes());
        }

        // --- faces (canonical order) ---
        let face_count = self.faces.len() as u32;
        buf.extend_from_slice(&face_count.to_le_bytes());

        for cf in &canonical_faces {
            // per-face material
            buf.extend_from_slice(&cf.mat_id.to_le_bytes());

            // per-face UV frame (v2): u8 flag (0=none, 1=present) + 8×f64 LE
            match cf.uv_frame {
                None => buf.push(0u8),
                Some(f) => {
                    buf.push(1u8);
                    buf.extend_from_slice(&f.s.x.to_le_bytes());
                    buf.extend_from_slice(&f.s.y.to_le_bytes());
                    buf.extend_from_slice(&f.s.z.to_le_bytes());
                    buf.extend_from_slice(&f.t.x.to_le_bytes());
                    buf.extend_from_slice(&f.t.y.to_le_bytes());
                    buf.extend_from_slice(&f.t.z.to_le_bytes());
                    buf.extend_from_slice(&f.u0.to_le_bytes());
                    buf.extend_from_slice(&f.v0.to_le_bytes());
                }
            }

            // per-face analytic surface (v4; kinds 2–4 v10): u8 kind
            // (0 none, 1 cylinder, 2 sphere, 3 torus, 4 cone) + the class's
            // f64 payload, LE, in `surface_wire` order.
            match cf.surface {
                None => buf.push(0u8),
                Some(sr) => {
                    let (kind, payload) = surface_wire(&sr);
                    buf.push(kind);
                    for c in payload {
                        buf.extend_from_slice(&c.to_le_bytes());
                    }
                }
            }

            // outer loop
            let outer_count = cf.outer_verts.len() as u32;
            buf.extend_from_slice(&outer_count.to_le_bytes());
            for &vid in &cf.outer_verts {
                buf.extend_from_slice(&vertex_index[vid].to_le_bytes());
            }

            // hole loops
            let hole_count = cf.holes.len() as u32;
            buf.extend_from_slice(&hole_count.to_le_bytes());
            for (hole_verts, _) in &cf.holes {
                let hole_vertex_count = hole_verts.len() as u32;
                buf.extend_from_slice(&hole_vertex_count.to_le_bytes());
                for &vid in hole_verts {
                    buf.extend_from_slice(&vertex_index[vid].to_le_bytes());
                }
            }

            // per-face plane (v11): u8 flag (0 = the loader's refit from
            // the outer ring is the plane bit for bit, 1 = stored) + the
            // unit normal xyz and offset as 4×f64 LE.
            if version >= FACE_PLANE_GEOMETRY_VERSION {
                match cf.plane {
                    None => buf.push(0u8),
                    Some(p) => {
                        buf.push(1u8);
                        let n = p.normal();
                        for c in [n.x, n.y, n.z, p.offset()] {
                            buf.extend_from_slice(&c.to_le_bytes());
                        }
                    }
                }
            }

            // per-face edge-curve claims (v5): a u8 "any" flag; when 1, an
            // (flag + optional 4×f64) entry per outer edge then per hole edge,
            // in CANONICAL loop order — entry k is the edge originating at the
            // k-th canonical vertex emitted above, captured on `cf`. Decode
            // re-attaches by the same rule against the rebuilt loop.
            // per-face SOFT flags (v6): a u8 "any" flag; when 1, one u8
            // per outer edge then per hole edge, same canonical order as
            // the edge-curve block below. Written FIRST so decode order is
            // version-monotonic (v5 readers never see it — they refuse the
            // v6 buffer outright).
            let any_soft = cf
                .outer_soft
                .iter()
                .chain(cf.hole_soft.iter().flatten())
                .any(|&f| f);
            if !any_soft {
                buf.push(0u8);
            } else {
                buf.push(1u8);
                for &f in &cf.outer_soft {
                    buf.push(u8::from(f));
                }
                for hole in &cf.hole_soft {
                    for &f in hole {
                        buf.push(u8::from(f));
                    }
                }
            }

            let any = cf
                .outer_curves
                .iter()
                .chain(cf.hole_curves.iter().flatten())
                .any(Option::is_some);
            if !any {
                buf.push(0u8);
            } else {
                buf.push(1u8);
                let mut write_edge = |c: &Option<crate::sketch::CurveGeom>| match c {
                    None => buf.push(0u8),
                    Some(g) => {
                        buf.push(1u8);
                        buf.extend_from_slice(&g.center.x.to_le_bytes());
                        buf.extend_from_slice(&g.center.y.to_le_bytes());
                        buf.extend_from_slice(&g.center.z.to_le_bytes());
                        buf.extend_from_slice(&g.radius.to_le_bytes());
                    }
                };
                for c in &cf.outer_curves {
                    write_edge(c);
                }
                for hole in &cf.hole_curves {
                    for c in hole {
                        write_edge(c);
                    }
                }
            }

            // per-face polygon claims (v7): the edge-curve block's shape, for
            // [`crate::topo::Edge::polygon`], written after it.
            let any_poly = cf
                .outer_polys
                .iter()
                .chain(cf.hole_polys.iter().flatten())
                .any(Option::is_some);
            if !any_poly {
                buf.push(0u8);
            } else {
                buf.push(1u8);
                let mut write_edge = |c: &Option<crate::sketch::CurveGeom>| match c {
                    None => buf.push(0u8),
                    Some(g) => {
                        buf.push(1u8);
                        buf.extend_from_slice(&g.center.x.to_le_bytes());
                        buf.extend_from_slice(&g.center.y.to_le_bytes());
                        buf.extend_from_slice(&g.center.z.to_le_bytes());
                        buf.extend_from_slice(&g.radius.to_le_bytes());
                    }
                };
                for c in &cf.outer_polys {
                    write_edge(c);
                }
                for hole in &cf.hole_polys {
                    for c in hole {
                        write_edge(c);
                    }
                }
            }

            // per-face back paint (v8): u8 flag (0 = none, 1 = present) +
            // the dense material id, after the polygon claims.
            if cf.back_mat_id == NO_MATERIAL {
                buf.push(0u8);
            } else {
                buf.push(1u8);
                buf.extend_from_slice(&cf.back_mat_id.to_le_bytes());
            }

            if version < ELEMENT_ATTRS_GEOMETRY_VERSION {
                continue;
            }
            // per-face attribute dictionary (v9): u8 flag + u32 length +
            // UTF-8 JSON, after the back paint.
            let write_dict = |buf: &mut Vec<u8>, d: &Option<Vec<u8>>| match d {
                None => buf.push(0u8),
                Some(bytes) => {
                    buf.push(1u8);
                    buf.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
                    buf.extend_from_slice(bytes);
                }
            };
            write_dict(&mut buf, &cf.attrs);
            // per-edge dictionaries (v9): a u8 "any" flag; when 1, one
            // dictionary entry per outer edge then per hole edge, in the
            // canonical order the other per-edge blocks use.
            let any_attrs = cf
                .outer_attrs
                .iter()
                .chain(cf.hole_attrs.iter().flatten())
                .any(Option::is_some);
            if !any_attrs {
                buf.push(0u8);
            } else {
                buf.push(1u8);
                for d in cf.outer_attrs.iter().chain(cf.hole_attrs.iter().flatten()) {
                    write_dict(&mut buf, d);
                }
            }

            if version < CURVES_GEOMETRY_VERSION {
                continue;
            }
            // per-face CREASE flags (v10): the soft block's shape — a u8
            // "any" flag, and when 1 one u8 per outer edge then per hole edge.
            let any_crease = cf
                .outer_crease
                .iter()
                .chain(cf.hole_crease.iter().flatten())
                .any(|&f| f);
            if !any_crease {
                buf.push(0u8);
            } else {
                buf.push(1u8);
                for &f in cf
                    .outer_crease
                    .iter()
                    .chain(cf.hole_crease.iter().flatten())
                {
                    buf.push(u8::from(f));
                }
            }

            // per-face blend tag (v10): u8 flag, and when 1 the u32 id, u8
            // kind, u8 role.
            match cf.blend {
                None => buf.push(0u8),
                Some(t) => {
                    buf.push(1u8);
                    buf.extend_from_slice(&t.id.0.to_le_bytes());
                    buf.push(blend_kind_wire(t.kind));
                    buf.push(blend_role_wire(t.role));
                }
            }
        }

        buf
    }

    /// Decodes a buffer produced by [`Object::encode`] (any supported version),
    /// rebuilding topology via [`Object::from_faces_with_holes`] and running the
    /// full validator before returning (rule 4: validate, never repair).
    ///
    /// `dense_material` maps a dense material id back to the live [`MaterialId`]
    /// the loader inserted into the palette; [`NO_MATERIAL`] / an absent mapping
    /// becomes `None`.
    ///
    /// Roundtrip property (see `tests/serialize_specs.rs`):
    /// `decode(encode(o))` equals `o` topologically and geometrically, and
    /// `encode` is deterministic.
    ///
    /// A version-12 buffer's block list is checked and discarded (D11); use
    /// [`Object::decode_with_blocks`] to keep it.
    pub fn decode(
        bytes: &[u8],
        dense_material: &impl Fn(u32) -> Option<MaterialId>,
    ) -> Result<Object, DecodeError> {
        Self::decode_parts(bytes, dense_material).map(|(obj, _)| obj)
    }

    /// The decoder behind [`Object::decode`] and
    /// [`Object::decode_with_blocks`]: the body of any supported version,
    /// then, from [`BLOCKS_GEOMETRY_VERSION`] on, the block list.
    fn decode_parts(
        bytes: &[u8],
        dense_material: &impl Fn(u32) -> Option<MaterialId>,
    ) -> Result<(Object, Vec<GeometryBlock>), DecodeError> {
        let mut r = ByteReader::new(bytes);

        // --- header ---
        let magic = r.read_bytes::<4>()?;
        if &magic != GEOMETRY_MAGIC {
            return Err(DecodeError::Corrupt {
                offset: 0,
                what: "bad magic (not HEWG)",
            });
        }

        let version = r.read_u32()?;
        if version > GEOMETRY_MAX_READ || version == 0 {
            return Err(DecodeError::UnsupportedVersion { found: version });
        }

        let wt_byte = r.read_u8()?;
        if wt_byte > 1 {
            return Err(DecodeError::Corrupt {
                offset: r.pos - 1,
                what: "watertight byte must be 0 or 1",
            });
        }
        let stored_watertight = wt_byte == 1;

        let base_mat_raw = r.read_u32()?;
        let base_material = if base_mat_raw == NO_MATERIAL {
            None
        } else {
            Some(dense_material(base_mat_raw).ok_or(DecodeError::Corrupt {
                offset: r.pos - 4,
                what: "base material id out of range",
            })?)
        };

        // imported flag (v3): selects the object's planarity invariant tolerance.
        // Absent in v1/v2 → strict native default.
        let planarity_tol = if version >= 3 {
            let flag = r.read_u8()?;
            if flag > 1 {
                return Err(DecodeError::Corrupt {
                    offset: r.pos - 1,
                    what: "imported flag must be 0 or 1",
                });
            }
            if flag == 1 {
                crate::tol::IMPORT_PLANE_DIST
            } else {
                crate::tol::PLANE_DIST
            }
        } else {
            crate::tol::PLANE_DIST
        };

        // --- vertices ---
        let vertex_count = r.read_u32()? as usize;
        r.require_items(vertex_count, 24)?;
        let mut positions = r.allocate_vec(vertex_count)?;
        for _ in 0..vertex_count {
            let x = r.read_f64()?;
            let y = r.read_f64()?;
            let z = r.read_f64()?;
            positions.push(Point3::new(x, y, z));
        }

        // --- faces ---
        use crate::build::FaceSpec;
        let face_count = r.read_u32()? as usize;
        // Even v1 needs a material id, an outer count, three indices and a
        // hole count per face. Later versions only add fields to that minimum.
        r.require_items(face_count, 24)?;
        let mut face_specs: Vec<FaceSpec> = r.allocate_vec(face_count)?;
        // v9 per-edge dictionaries, parallel to `face_specs`: `(outer,
        // per-hole)`, empty lists when the face's edges carry none.
        type FaceDicts = (
            Vec<Option<crate::attr::AttrDict>>,
            Vec<Vec<Option<crate::attr::AttrDict>>>,
        );
        let mut edge_dicts: Vec<FaceDicts> = r.allocate_vec(face_count)?;
        // v5 per-face edge-curve claims, parallel to `face_specs` (in the same
        // face order `from_faces_with_holes` rebuilds them, so a positional zip
        // stamps them back after the build). `(outer_edge_curves, per-hole
        // edge_curves)`.
        #[allow(clippy::type_complexity)]
        /// Per-face `(outer, per-hole)` decode collectors.
        type FaceFlags = (Vec<bool>, Vec<Vec<bool>>);
        type FaceCurves = (
            Vec<Option<crate::sketch::CurveGeom>>,
            Vec<Vec<Option<crate::sketch::CurveGeom>>>,
        );
        let mut edge_soft: Vec<FaceFlags> = r.allocate_vec(face_count)?;
        let mut edge_curves: Vec<FaceCurves> = r.allocate_vec(face_count)?;
        let mut edge_polys: Vec<FaceCurves> = r.allocate_vec(face_count)?;
        let mut backs: Vec<crate::material::FaceMaterial> = r.allocate_vec(face_count)?;
        // v10 per-face crease flags and blend tags, parallel to `face_specs`.
        let mut edge_crease: Vec<FaceFlags> = r.allocate_vec(face_count)?;
        let mut blends: Vec<Option<crate::topo::BlendTag>> = r.allocate_vec(face_count)?;

        for _ in 0..face_count {
            let mat_raw = r.read_u32()?;
            let face_material: crate::material::FaceMaterial = if mat_raw == NO_MATERIAL {
                None
            } else {
                Some(dense_material(mat_raw).ok_or(DecodeError::Corrupt {
                    offset: r.pos - 4,
                    what: "face material id out of range",
                })?)
            };

            // v2: per-face UV frame (flag + optional 8×f64). v1: absent → None.
            let uv_frame: Option<UvFrame> = if version >= 2 {
                let flag = r.read_u8()?;
                if flag == 1 {
                    let sx = r.read_f64()?;
                    let sy = r.read_f64()?;
                    let sz = r.read_f64()?;
                    let tx = r.read_f64()?;
                    let ty = r.read_f64()?;
                    let tz = r.read_f64()?;
                    let u0 = r.read_f64()?;
                    let v0 = r.read_f64()?;
                    Some(UvFrame::new(
                        Vec3::new(sx, sy, sz),
                        Vec3::new(tx, ty, tz),
                        u0,
                        v0,
                    ))
                } else if flag == 0 {
                    None
                } else {
                    return Err(DecodeError::Corrupt {
                        offset: r.pos - 1,
                        what: "uv_frame flag must be 0 or 1",
                    });
                }
            } else {
                None // v1 files: all faces have no UV frame
            };

            // v4: per-face analytic surface (flag + optional 7×f64).
            // v1-v3: absent -> None.
            let surface: Option<crate::topo::SurfaceRef> = if version >= 4 {
                let flag = r.read_u8()?;
                if flag == 1 {
                    let px = r.read_f64()?;
                    let py = r.read_f64()?;
                    let pz = r.read_f64()?;
                    let ax = r.read_f64()?;
                    let ay = r.read_f64()?;
                    let az = r.read_f64()?;
                    let radius = r.read_f64()?;
                    let axis = Vec3::new(ax, ay, az);
                    if (axis.length() - 1.0).abs() > crate::tol::NORMAL_DIRECTION {
                        return Err(DecodeError::Corrupt {
                            offset: r.pos - 32,
                            what: "surface axis is not a unit vector",
                        });
                    }
                    if !radius.is_finite() || radius <= crate::tol::POINT_MERGE {
                        return Err(DecodeError::Corrupt {
                            offset: r.pos - 8,
                            what: "surface radius must be finite and positive",
                        });
                    }
                    Some(crate::topo::SurfaceRef::Cylinder {
                        axis_point: Point3::new(px, py, pz),
                        axis,
                        radius,
                    })
                } else if flag == 0 {
                    None
                } else if version >= CURVES_GEOMETRY_VERSION {
                    // v10: kinds 2–4 (sphere, torus, cone).
                    let len = surface_payload_len(flag).ok_or(DecodeError::Corrupt {
                        offset: r.pos - 1,
                        what: "surface kind out of range",
                    })?;
                    let start = r.pos;
                    let mut payload = Vec::with_capacity(len);
                    for _ in 0..len {
                        payload.push(r.read_f64()?);
                    }
                    Some(surface_from_wire(flag, &payload).map_err(|what| {
                        DecodeError::Corrupt {
                            offset: start,
                            what,
                        }
                    })?)
                } else {
                    return Err(DecodeError::Corrupt {
                        offset: r.pos - 1,
                        what: "surface flag must be 0 or 1",
                    });
                }
            } else {
                None // pre-v4 files: no analytic surfaces
            };

            let outer_count = r.read_u32()? as usize;
            if outer_count < 3 {
                return Err(DecodeError::Corrupt {
                    offset: r.pos - 4,
                    what: "outer_count < 3 (degenerate face)",
                });
            }
            r.require_items(outer_count, 4)?;
            let mut outer = r.allocate_vec(outer_count)?;
            for _ in 0..outer_count {
                let vi = r.read_u32()? as usize;
                if vi >= vertex_count {
                    return Err(DecodeError::Corrupt {
                        offset: r.pos - 4,
                        what: "vertex index out of range",
                    });
                }
                outer.push(vi);
            }

            // Refit the face plane from the outer-loop vertices
            // (HEW_FILE_FORMAT.md): the plane of a pre-v11 face, and of a v11
            // face that does not store one; its winding is the side a stored
            // plane must face.
            let mut outer_pts: Vec<Point3> = r.allocate_vec(outer.len())?;
            outer_pts.extend(outer.iter().map(|&i| positions[i]));
            let refit = outer_ring_plane(&outer_pts, planarity_tol > crate::tol::PLANE_DIST)
                .map_err(|_| DecodeError::Corrupt {
                    offset: r.pos,
                    what: "outer loop vertices do not span a plane",
                })?;

            let hole_count = r.read_u32()? as usize;
            // Each hole needs its own count and at least three indices.
            r.require_items(hole_count, 16)?;
            let mut holes = r.allocate_vec(hole_count)?;
            for _ in 0..hole_count {
                let hole_vc = r.read_u32()? as usize;
                if hole_vc < 3 {
                    return Err(DecodeError::Corrupt {
                        offset: r.pos - 4,
                        what: "hole_vertex_count < 3 (degenerate hole)",
                    });
                }
                r.require_items(hole_vc, 4)?;
                let mut hole = r.allocate_vec(hole_vc)?;
                for _ in 0..hole_vc {
                    let vi = r.read_u32()? as usize;
                    if vi >= vertex_count {
                        return Err(DecodeError::Corrupt {
                            offset: r.pos - 4,
                            what: "hole vertex index out of range",
                        });
                    }
                    hole.push(vi);
                }
                holes.push(hole);
            }

            // v11: the face's plane (flag + optional unit normal and
            // offset), right after the hole loops. Before v11 the refit,
            // or the first of the fixed fallbacks that fits the face.
            let plane = if version >= FACE_PLANE_GEOMETRY_VERSION {
                match r.read_u8()? {
                    0 => refit,
                    1 => {
                        let at = r.pos;
                        let (nx, ny, nz) = (r.read_f64()?, r.read_f64()?, r.read_f64()?);
                        let offset = r.read_f64()?;
                        let normal = Vec3::new(nx, ny, nz);
                        let corrupt = |what| DecodeError::Corrupt { offset: at, what };
                        let plane =
                            Plane::from_unit_normal_offset(normal, offset).map_err(|_| {
                                corrupt("stored face plane normal is not a unit vector")
                            })?;
                        if let Some(what) = stored_plane_fault(&plane, &refit) {
                            return Err(corrupt(what));
                        }
                        plane
                    }
                    _ => {
                        return Err(DecodeError::Corrupt {
                            offset: r.pos - 1,
                            what: "face plane flag must be 0 or 1",
                        });
                    }
                }
            } else {
                let points: Vec<Point3> = outer
                    .iter()
                    .chain(holes.iter().flatten())
                    .map(|&i| positions[i])
                    .collect();
                legacy_face_plane(refit, &outer_pts, &points, planarity_tol)
            };

            // v6: per-face SOFT flags, appended after the hole loops and
            // BEFORE the edge-curve block (write order). A u8 "any" flag;
            // when 1, one u8 per outer edge then per hole edge.
            let (outer_soft, hole_soft) = if version >= 6 {
                let any = r.read_u8()?;
                if any == 0 {
                    (Vec::new(), Vec::new())
                } else if any == 1 {
                    let read_flag = |r: &mut ByteReader<'_>| -> Result<bool, DecodeError> {
                        match r.read_u8()? {
                            0 => Ok(false),
                            1 => Ok(true),
                            _ => Err(DecodeError::Corrupt {
                                offset: r.pos - 1,
                                what: "soft edge flag must be 0 or 1",
                            }),
                        }
                    };
                    r.require_items(outer.len(), 1)?;
                    let mut os = r.allocate_vec(outer.len())?;
                    for _ in 0..outer.len() {
                        os.push(read_flag(&mut r)?);
                    }
                    let mut hs = r.allocate_vec(holes.len())?;
                    for hole in &holes {
                        r.require_items(hole.len(), 1)?;
                        let mut this = r.allocate_vec(hole.len())?;
                        for _ in 0..hole.len() {
                            this.push(read_flag(&mut r)?);
                        }
                        hs.push(this);
                    }
                    (os, hs)
                } else {
                    return Err(DecodeError::Corrupt {
                        offset: r.pos - 1,
                        what: "soft-edges flag must be 0 or 1",
                    });
                }
            } else {
                (Vec::new(), Vec::new()) // pre-v6: nothing soft
            };
            edge_soft.push((outer_soft, hole_soft));

            // v5: per-face edge-curve claims, appended after the hole loops.
            // A u8 "any" flag; when 1, one (flag + optional 4×f64) entry per
            // outer edge then per hole edge, matching the loop vertex counts.
            let (outer_curves, hole_curves) = if version >= 5 {
                let any = r.read_u8()?;
                if any == 0 {
                    (Vec::new(), Vec::new())
                } else if any == 1 {
                    let read_edge = |r: &mut ByteReader<'_>| -> Result<
                        Option<crate::sketch::CurveGeom>,
                        DecodeError,
                    > {
                        let flag = r.read_u8()?;
                        match flag {
                            0 => Ok(None),
                            1 => {
                                let cx = r.read_f64()?;
                                let cy = r.read_f64()?;
                                let cz = r.read_f64()?;
                                let radius = r.read_f64()?;
                                if !radius.is_finite() || radius <= crate::tol::POINT_MERGE {
                                    return Err(DecodeError::Corrupt {
                                        offset: r.pos - 8,
                                        what: "edge curve radius must be finite and positive",
                                    });
                                }
                                Ok(Some(crate::sketch::CurveGeom {
                                    center: Point3::new(cx, cy, cz),
                                    radius,
                                }))
                            }
                            _ => Err(DecodeError::Corrupt {
                                offset: r.pos - 1,
                                what: "edge curve flag must be 0 or 1",
                            }),
                        }
                    };
                    r.require_items(outer.len(), 1)?;
                    let mut oc = r.allocate_vec(outer.len())?;
                    for _ in 0..outer.len() {
                        oc.push(read_edge(&mut r)?);
                    }
                    let mut hc = r.allocate_vec(holes.len())?;
                    for hole in &holes {
                        r.require_items(hole.len(), 1)?;
                        let mut this = r.allocate_vec(hole.len())?;
                        for _ in 0..hole.len() {
                            this.push(read_edge(&mut r)?);
                        }
                        hc.push(this);
                    }
                    (oc, hc)
                } else {
                    return Err(DecodeError::Corrupt {
                        offset: r.pos - 1,
                        what: "edge-curves flag must be 0 or 1",
                    });
                }
            } else {
                (Vec::new(), Vec::new()) // pre-v5: no edge-curve claims
            };
            edge_curves.push((outer_curves, hole_curves));

            // v7: per-face polygon claims, the edge-curve block's shape.
            let polys = if version >= 7 {
                read_claim_block(&mut r, outer.len(), &holes, "polygon")?
            } else {
                (Vec::new(), Vec::new()) // pre-v7: no polygon claims
            };
            edge_polys.push(polys);

            // v8: per-face back paint (flag + dense id).
            let back = match if version >= 8 { r.read_u8()? } else { 0 } {
                0 => None,
                1 => {
                    let raw = r.read_u32()?;
                    Some(dense_material(raw).ok_or(DecodeError::Corrupt {
                        offset: r.pos - 4,
                        what: "face back material id out of range",
                    })?)
                }
                _ => {
                    return Err(DecodeError::Corrupt {
                        offset: r.pos - 1,
                        what: "face back paint flag is neither 0 nor 1",
                    });
                }
            };
            backs.push(back);

            // v9: the face's dictionary, then its edges'.
            let (face_dict, dicts) = if version >= ELEMENT_ATTRS_GEOMETRY_VERSION {
                let face_dict = read_attr_dict(&mut r)?;
                let any = r.read_u8()?;
                let dicts: FaceDicts = match any {
                    0 => (Vec::new(), Vec::new()),
                    1 => {
                        // An absent entry is its one flag byte, so each edge
                        // needs at least one byte of what remains.
                        r.require_items(outer.len(), 1)?;
                        let mut oa = r.allocate_vec(outer.len())?;
                        for _ in 0..outer.len() {
                            oa.push(read_attr_dict(&mut r)?);
                        }
                        let mut ha = r.allocate_vec(holes.len())?;
                        for hole in &holes {
                            r.require_items(hole.len(), 1)?;
                            let mut this = r.allocate_vec(hole.len())?;
                            for _ in 0..hole.len() {
                                this.push(read_attr_dict(&mut r)?);
                            }
                            ha.push(this);
                        }
                        (oa, ha)
                    }
                    _ => {
                        return Err(DecodeError::Corrupt {
                            offset: r.pos - 1,
                            what: "edge dictionaries flag must be 0 or 1",
                        });
                    }
                };
                (face_dict.unwrap_or_default(), dicts)
            } else {
                (crate::attr::AttrDict::new(), (Vec::new(), Vec::new()))
            };
            edge_dicts.push(dicts);

            // v10: per-face CREASE flags (the soft block's shape) then the
            // blend tag (u8 flag [+ u32 id, u8 kind, u8 role]).
            let (outer_crease, hole_crease) = if version >= CURVES_GEOMETRY_VERSION {
                let any = r.read_u8()?;
                if any == 0 {
                    (Vec::new(), Vec::new())
                } else if any == 1 {
                    let read_flag = |r: &mut ByteReader<'_>| -> Result<bool, DecodeError> {
                        match r.read_u8()? {
                            0 => Ok(false),
                            1 => Ok(true),
                            _ => Err(DecodeError::Corrupt {
                                offset: r.pos - 1,
                                what: "crease flag must be 0 or 1",
                            }),
                        }
                    };
                    r.require_items(outer.len(), 1)?;
                    let mut os = r.allocate_vec(outer.len())?;
                    for _ in 0..outer.len() {
                        os.push(read_flag(&mut r)?);
                    }
                    let mut hs = r.allocate_vec(holes.len())?;
                    for hole in &holes {
                        r.require_items(hole.len(), 1)?;
                        let mut this = r.allocate_vec(hole.len())?;
                        for _ in 0..hole.len() {
                            this.push(read_flag(&mut r)?);
                        }
                        hs.push(this);
                    }
                    (os, hs)
                } else {
                    return Err(DecodeError::Corrupt {
                        offset: r.pos - 1,
                        what: "crease flag must be 0 or 1",
                    });
                }
            } else {
                (Vec::new(), Vec::new())
            };
            edge_crease.push((outer_crease, hole_crease));
            let blend = if version >= CURVES_GEOMETRY_VERSION {
                match r.read_u8()? {
                    0 => None,
                    1 => {
                        let id = r.read_u32()?;
                        let kind = match r.read_u8()? {
                            0 => crate::topo::BlendKind::Fillet,
                            1 => crate::topo::BlendKind::Chamfer,
                            2 => crate::topo::BlendKind::Profile,
                            _ => {
                                return Err(DecodeError::Corrupt {
                                    offset: r.pos - 1,
                                    what: "blend kind out of range",
                                });
                            }
                        };
                        let role = match r.read_u8()? {
                            0 => crate::topo::BlendRole::Strip,
                            1 => crate::topo::BlendRole::Corner,
                            2 => crate::topo::BlendRole::Runout,
                            _ => {
                                return Err(DecodeError::Corrupt {
                                    offset: r.pos - 1,
                                    what: "blend role out of range",
                                });
                            }
                        };
                        Some(crate::topo::BlendTag {
                            id: crate::topo::BlendId(id),
                            kind,
                            role,
                        })
                    }
                    _ => {
                        return Err(DecodeError::Corrupt {
                            offset: r.pos - 1,
                            what: "blend flag must be 0 or 1",
                        });
                    }
                }
            } else {
                None
            };
            blends.push(blend);

            face_specs.push((
                outer,
                holes,
                plane,
                face_material,
                uv_frame,
                surface,
                face_dict,
            ));
        }

        // The block list (v12, D11) follows the last face. Read before the
        // topology is rebuilt, so a framing fault is reported as such. Older
        // versions stop here and keep tolerating trailing bytes.
        let blocks = if version >= BLOCKS_GEOMETRY_VERSION {
            r.read_block_list()?
        } else {
            Vec::new()
        };

        // The builder trusts its caller to hand it a manifold-consistent
        // set of loops: every directed edge (one loop's step from a vertex
        // to the next) appears once, and none runs from a vertex to
        // itself. A repeated one would leave a half-edge with no edge for
        // the restore passes below to index, so the decoder checks it here
        // and refuses the buffer instead.
        {
            let mut directed: std::collections::BTreeSet<(usize, usize)> =
                std::collections::BTreeSet::new();
            for (outer, holes, ..) in &face_specs {
                for ring in std::iter::once(outer).chain(holes) {
                    let n = ring.len();
                    for k in 0..n {
                        let (a, b) = (ring[k], ring[(k + 1) % n]);
                        if a == b {
                            return Err(DecodeError::Corrupt {
                                offset: r.pos,
                                what: "an edge runs from a vertex to itself",
                            });
                        }
                        if !directed.insert((a, b)) {
                            return Err(DecodeError::Corrupt {
                                offset: r.pos,
                                what: "a directed edge is used twice",
                            });
                        }
                    }
                }
            }
        }

        // Rebuild topology via the existing builder path.
        let mut obj = Object::from_faces_with_holes(&positions, &face_specs);
        obj.set_built_back_materials(&backs);
        obj.set_built_blends(&blends);
        obj.default_material = base_material;
        // Restore the per-object planarity gate before validating, so an imported
        // object's near-planar faces are held to IMPORT_PLANE_DIST, not the
        // strict default.
        obj.planarity_tol = planarity_tol;

        // Restore per-edge circle claims (v5). Faces rebuild in `face_specs`
        // order, so the face slotmap iterates in that same order and this
        // positional zip re-attaches each face's loop-edge claims. The two
        // incident faces of a shared edge each stored the claim; a VALIDATING
        // loader requires they AGREE within tolerance and rejects a tampered
        // file whose faces disagree — never silent last-writer-wins. Runs
        // before validation, so a stale stored claim also fails
        // (`EdgeCurveMismatch`).
        let face_ids: Vec<FaceId> = obj.faces.keys().collect();
        for (fid, (outer_curves, hole_curves)) in face_ids.iter().copied().zip(&edge_curves) {
            let outer_loop = obj.faces[fid].outer_loop;
            let inner_loops = obj.faces[fid].inner_loops.clone();
            let loops = std::iter::once((outer_loop, outer_curves))
                .chain(inner_loops.iter().copied().zip(hole_curves.iter()));
            for (loop_id, curves) in loops {
                let hes: Vec<_> = obj.loop_half_edges(loop_id).collect();
                for (k, h) in hes.into_iter().enumerate() {
                    let Some(g) = curves.get(k).copied().flatten() else {
                        continue;
                    };
                    let e = obj.half_edges[h].edge;
                    if let Some(existing) = obj.edges[e].curve {
                        let agree = existing.center.approx_eq(g.center, crate::tol::POINT_MERGE)
                            && (existing.radius - g.radius).abs() <= crate::tol::POINT_MERGE;
                        if !agree {
                            return Err(DecodeError::Corrupt {
                                offset: r.pos,
                                what: "shared edge has disagreeing analytic circle claims",
                            });
                        }
                    }
                    obj.edges[e].curve = Some(g);
                }
            }
        }

        // Restore per-edge polygon claims (v7), positionally like the curve
        // claims above; a shared edge's two faces must agree.
        for (fid, (outer_polys, hole_polys)) in face_ids.iter().copied().zip(&edge_polys) {
            let outer_loop = obj.faces[fid].outer_loop;
            let inner_loops = obj.faces[fid].inner_loops.clone();
            let loops = std::iter::once((outer_loop, outer_polys))
                .chain(inner_loops.iter().copied().zip(hole_polys.iter()));
            for (loop_id, polys) in loops {
                let hes: Vec<_> = obj.loop_half_edges(loop_id).collect();
                for (k, h) in hes.into_iter().enumerate() {
                    let Some(g) = polys.get(k).copied().flatten() else {
                        continue;
                    };
                    let e = obj.half_edges[h].edge;
                    if let Some(existing) = obj.edges[e].polygon {
                        let agree = existing.center.approx_eq(g.center, crate::tol::POINT_MERGE)
                            && (existing.radius - g.radius).abs() <= crate::tol::POINT_MERGE;
                        if !agree {
                            return Err(DecodeError::Corrupt {
                                offset: r.pos,
                                what: "shared edge has disagreeing polygon claims",
                            });
                        }
                    }
                    obj.edges[e].polygon = Some(g);
                }
            }
        }

        // Restore per-edge SOFT flags (v6), positionally like the curve
        // claims above. Shared edges were written by both faces; both
        // carried the same flag at save (one edge record), so simply OR —
        // a disagreement can only make an edge soft that one face claimed,
        // which the validator's twin gate still bounds.
        for (fid, (outer_soft, hole_soft)) in face_ids.iter().copied().zip(&edge_soft) {
            let outer_loop = obj.faces[fid].outer_loop;
            let inner_loops = obj.faces[fid].inner_loops.clone();
            let loops = std::iter::once((outer_loop, outer_soft))
                .chain(inner_loops.iter().copied().zip(hole_soft.iter()));
            for (loop_id, flags) in loops {
                let hes: Vec<_> = obj.loop_half_edges(loop_id).collect();
                for (k, h) in hes.into_iter().enumerate() {
                    if flags.get(k).copied().unwrap_or(false) {
                        let e = obj.half_edges[h].edge;
                        obj.edges[e].soft = true;
                    }
                }
            }
        }

        // Restore per-edge dictionaries (v9), positionally like the claims
        // above. Every loop edge is written by each face it bounds, so a
        // shared edge is read twice and the two entries must agree exactly
        // (both absent, or equal dictionaries); anything else is a tampered
        // file, rejected rather than resolved by write order.
        if version >= ELEMENT_ATTRS_GEOMETRY_VERSION {
            let mut seen: SecondaryMap<crate::ids::EdgeId, Option<crate::attr::AttrDict>> =
                SecondaryMap::new();
            for (fid, (outer_dicts, hole_dicts)) in face_ids.iter().copied().zip(&edge_dicts) {
                let outer_loop = obj.faces[fid].outer_loop;
                let inner_loops = obj.faces[fid].inner_loops.clone();
                let loops = std::iter::once((outer_loop, outer_dicts))
                    .chain(inner_loops.iter().copied().zip(hole_dicts.iter()));
                for (loop_id, dicts) in loops {
                    let hes: Vec<_> = obj.loop_half_edges(loop_id).collect();
                    for (k, h) in hes.into_iter().enumerate() {
                        let d = dicts.get(k).cloned().flatten();
                        let e = obj.half_edges[h].edge;
                        match seen.get(e) {
                            Some(prior) if *prior != d => {
                                return Err(DecodeError::Corrupt {
                                    offset: r.pos,
                                    what: "shared edge has disagreeing attribute dictionaries",
                                });
                            }
                            Some(_) => {}
                            None => {
                                seen.insert(e, d);
                            }
                        }
                    }
                }
            }
            for (e, d) in seen {
                if let Some(d) = d {
                    obj.set_edge_attrs(e, d);
                }
            }
        }

        // Restore per-edge CREASE flags (v10), positionally. Unlike soft (OR'd
        // for compatibility), the two faces of a shared edge must agree: a
        // face with no crease block states "no crease" for each of its edges.
        if version >= CURVES_GEOMETRY_VERSION {
            let mut seen: SecondaryMap<crate::ids::EdgeId, bool> = SecondaryMap::new();
            for (fid, (outer_crease, hole_crease)) in face_ids.iter().copied().zip(&edge_crease) {
                let outer_loop = obj.faces[fid].outer_loop;
                let inner_loops = obj.faces[fid].inner_loops.clone();
                let empty: Vec<bool> = Vec::new();
                let loops = std::iter::once((outer_loop, outer_crease)).chain(
                    inner_loops
                        .iter()
                        .copied()
                        .enumerate()
                        .map(|(i, l)| (l, hole_crease.get(i).unwrap_or(&empty))),
                );
                for (loop_id, flags) in loops {
                    let hes: Vec<_> = obj.loop_half_edges(loop_id).collect();
                    for (k, h) in hes.into_iter().enumerate() {
                        let flag = flags.get(k).copied().unwrap_or(false);
                        let e = obj.half_edges[h].edge;
                        if let Some(&prior) = seen.get(e) {
                            if prior != flag {
                                return Err(DecodeError::Corrupt {
                                    offset: r.pos,
                                    what: "shared edge has disagreeing crease flags",
                                });
                            }
                        } else {
                            seen.insert(e, flag);
                        }
                        if flag {
                            obj.edges[e].crease = true;
                        }
                    }
                }
            }
        }

        // Validate the rebuilt topology (rule 4: validate, never repair).
        obj.validate().map_err(DecodeError::InvalidTopology)?;

        // Cross-check watertightness (cheap tamper detection).
        let rebuilt_wt = obj.watertight == crate::topo::WatertightState::Watertight;
        if rebuilt_wt != stored_watertight {
            return Err(DecodeError::Corrupt {
                offset: 8,
                what: "watertight byte disagrees with rebuilt topology",
            });
        }

        Ok((obj, blocks))
    }
}

// ════════════════════════════════════════════════════════════════════════════
// Manifest DTO structs (HEW_FILE_FORMAT.md)
// ════════════════════════════════════════════════════════════════════════════

/// Top-level JSON manifest.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Manifest {
    pub format_version: u32,
    pub geometry_version: u32,
    pub app: String,
    pub app_version: String,
    /// A UUID (lowercase, hyphenated) that identifies this document across
    /// saves (manifest v29+). Absent (outer `None`) → the document has no id
    /// yet (every pre-v29 file). A member that is present but `null`
    /// (`Some(None)`) is kept distinct from an absent one so decode rejects
    /// it: only a valid id may appear.
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub document_id: Option<Option<String>>,
    pub materials: Vec<MaterialDto>,
    pub objects: Vec<ObjectDto>,
    pub groups: Vec<GroupDto>,
    pub components: Vec<ComponentDto>,
    pub instances: Vec<InstanceDto>,
    pub sketches: Vec<SketchDto>,
    pub roots: Vec<NodeRefDto>,
    /// Pre-v11 stored consumed `(sketch, region)` dense-id pairs. Read so
    /// the loader can honor them one final time by deleting the consumed
    /// scaffolding (the sketch-solid-model design §6); NEVER written —
    /// a v11 document has nothing consumed to list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub consumed: Vec<[u32; 2]>,
    /// Construction guides (manifest v4+). Absent/empty in v1-v3 files →
    /// no guides.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guides: Vec<GuideDto>,
    /// Tag metadata registry (manifest v5+): known tag paths with their
    /// hidden-by-default flags, sorted by path. Absent/empty in v1-v4
    /// files → empty registry (all node-carried tags visible).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<TagDto>,
    /// The working camera view at last save (manifest v13+; docs/design/
    /// camera.md §5). Absent → the app falls back to today's home framing:
    /// always in a v1-v12 file, and in a v13+ document that never called
    /// `Document::set_camera_state`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<CameraDto>,
    /// How the document asks to be shown (manifest v19+; `style.rs`).
    /// Absent → Hew's own look, the only possibility before this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_style: Option<ViewStyleDto>,
    /// Movable drawing axes (manifest v13+, tool-parity design §4). Absent
    /// means world identity — the only possibility before this field
    /// existed, so every pre-v13 file loads unchanged, and a document whose
    /// axes were never moved from identity still writes a byte-identical
    /// manifest with no `axes` key ([`encode_document`] only emits it when
    /// the frame differs from [`AxesFrame::IDENTITY`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axes: Option<AxesFrameDto>,
    /// The document's coordinate reference system (manifest v25+;
    /// `geo.rs`). Absent → the model has no place on a map, the only
    /// possibility before this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geo: Option<GeoReferenceDto>,
    /// Dimension/leader-text annotations (manifest v13+). Absent/empty in
    /// v1-v12 files → no annotations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<AnnotationDto>,
    /// The DOCUMENT's own attribute dictionaries (manifest v14+,
    /// docs/agents/HEW_API.md §8) — same shape and gating as the per-entity
    /// `attrs` fields.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
    /// The document's section plane (manifest v16+, docs/design/scenes.md
    /// §4). Absent → no plane placed. View state, not undoable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_plane: Option<SectionPlaneDto>,
    /// Saved views (manifest v16+, docs/design/scenes.md §3.2), in tab
    /// order. Absent/empty → no Scenes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scenes: Vec<SceneDto>,
}

/// The document's section plane (manifest v16+; docs/design/scenes.md §4).
/// `normal` is unit length and points at the side the cut removes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SectionPlaneDto {
    pub origin: [f64; 3],
    pub normal: [f64; 3],
    pub active: bool,
}

/// The editor display toggles a Scene captures (docs/design/scenes.md §2).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct DisplayDto {
    pub grid: bool,
    pub axes: bool,
    pub guides: bool,
}

/// A saved view (manifest v16+; docs/design/scenes.md §3.2). Every
/// captured property is present; an ABSENT key means "not captured, do not
/// touch on apply". `section` uses `null` for "captured, no plane" and an
/// object for a captured plane — the one field where JSON `null` and
/// absence mean different things, hence the double `Option` and the
/// `deserialize_with` below.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SceneDto {
    pub sid: u64,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<CameraDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden_nodes: Option<Vec<u64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden_tags: Option<Vec<u64>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_double_option"
    )]
    pub section: Option<Option<SectionPlaneDto>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<DisplayDto>,
    /// The look the Scene captures (manifest v19+; §4.15's shape).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_style: Option<ViewStyleDto>,
    /// The Scene's own transition time and delay in seconds; absent = the
    /// document's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay_s: Option<f64>,
}

/// serde's default `Option<Option<T>>` handling collapses an explicit
/// `null` into `None`; this keeps `null` as `Some(None)` (captured, no
/// plane) and only ABSENCE as `None` (not captured).
fn deserialize_double_option<'de, D, T>(de: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Some(Option::<T>::deserialize(de)?))
}

/// A document-level movable drawing axes frame (manifest v13+). `z` is not
/// stored — it is always `x × y` ([`AxesFrame::z`]), so a persisted frame can
/// never itself disagree with its own blue axis.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct AxesFrameDto {
    pub origin: [f64; 3],
    pub x: [f64; 3],
    pub y: [f64; 3],
}

/// A document-level geo-reference (manifest v25+; `geo.rs`). Empty text
/// fields and an absent unit factor are omitted.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct GeoReferenceDto {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub easting: f64,
    pub northing: f64,
    pub height: f64,
    pub x_axis: [f64; 2],
    pub scale: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub geodetic_datum: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub vertical_datum: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub map_projection: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub map_zone: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub map_unit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_unit_metres: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tgl_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub calibration_file_name: String,
}

fn encode_geo(g: &crate::geo::GeoReference) -> GeoReferenceDto {
    GeoReferenceDto {
        name: g.name.clone(),
        description: g.description.clone(),
        easting: g.easting,
        northing: g.northing,
        height: g.height,
        x_axis: g.x_axis,
        scale: g.scale,
        geodetic_datum: g.geodetic_datum.clone(),
        vertical_datum: g.vertical_datum.clone(),
        map_projection: g.map_projection.clone(),
        map_zone: g.map_zone.clone(),
        map_unit: g.map_unit.clone(),
        map_unit_metres: g.map_unit_metres,
        tgl_id: g.tgl_id.clone(),
        calibration_file_name: g.calibration_file_name.clone(),
    }
}

/// Decodes the manifest's `geo`, rejecting (never repairing) a record
/// whose numbers fail [`crate::geo::GeoReference::validate`].
fn decode_geo(dto: &GeoReferenceDto) -> Result<crate::geo::GeoReference, LoadError> {
    let g = crate::geo::GeoReference {
        name: dto.name.clone(),
        description: dto.description.clone(),
        easting: dto.easting,
        northing: dto.northing,
        height: dto.height,
        x_axis: dto.x_axis,
        scale: dto.scale,
        geodetic_datum: dto.geodetic_datum.clone(),
        vertical_datum: dto.vertical_datum.clone(),
        map_projection: dto.map_projection.clone(),
        map_zone: dto.map_zone.clone(),
        map_unit: dto.map_unit.clone(),
        map_unit_metres: dto.map_unit_metres,
        tgl_id: dto.tgl_id.clone(),
        calibration_file_name: dto.calibration_file_name.clone(),
    };
    g.validate().map_err(|e| LoadError::MalformedManifest {
        what: format!("geo: {e}"),
    })?;
    Ok(g)
}

/// The working camera view (manifest v13+; docs/design/camera.md §5). NOT
/// undoable (`camera.rs`'s module doc) — saved on document save, applied on
/// load, never touching `Document::undo`/`redo`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct CameraDto {
    /// `"perspective"` | `"parallel"`.
    pub projection: String,
    /// Perspective vertical field of view, degrees (meaningless but still
    /// stored under `"parallel"` — see [`crate::camera::CameraState`]).
    pub fov_deg: f64,
    /// The height the view spans at `target`, meters (manifest v19+; see
    /// [`crate::camera::CameraState::parallel_height`]). Absent in an
    /// older file: the loader derives it from the eye distance and fov.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parallel_height: Option<f64>,
    pub eye: [f64; 3],
    pub target: [f64; 3],
    pub up: [f64; 3],
    /// The Match Photo image width in meters (manifest v24+); omitted when
    /// unset. See [`crate::camera::CameraState::image_width`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_width: Option<f64>,
    /// The held width-to-height ratio (manifest v24+); omitted when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aspect_ratio: Option<f64>,
}

/// How the document asks to be shown (manifest v19+; `style.rs`): the
/// backdrop and the axes. Absent → Hew's own look.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ViewStyleDto {
    pub background: [u8; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sky: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<[u8; 3]>,
    pub axes: bool,
    /// The section cut's outline color (manifest v24+); each of the
    /// fields below is optional and omitted when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_cut_color: Option<[u8; 3]>,
    /// The cut outline's width in pixels (v24+).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_cut_width: Option<u32>,
    /// Whether a cut face is filled (v24+).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_fill: Option<bool>,
    /// The fill's color (v24+).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_fill_color: Option<[u8; 3]>,
    /// The color of the plane that is cutting (v24+).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_section_color: Option<[u8; 3]>,
    /// The guides' color (v24+).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guides_color: Option<[u8; 3]>,
    /// Whether the style hides guides (v24+).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guides_hidden: Option<bool>,
}

impl ViewStyleDto {
    /// Whether the style says anything a v24 manifest introduced.
    fn has_v24_fields(&self) -> bool {
        self.section_cut_color.is_some()
            || self.section_cut_width.is_some()
            || self.section_fill.is_some()
            || self.section_fill_color.is_some()
            || self.active_section_color.is_some()
            || self.guides_color.is_some()
            || self.guides_hidden.is_some()
    }
}

/// Rejects (never drops) a style field a manifest's own version predates.
fn check_view_style_version(
    dto: &ViewStyleDto,
    format_version: u32,
    whose: &str,
) -> Result<(), LoadError> {
    if format_version < VIEW_STYLE_SECTION_MIN_VERSION && dto.has_v24_fields() {
        return Err(LoadError::MalformedManifest {
            what: format!(
                "{whose} view_style carries section or guide settings in a v{format_version} manifest (introduced at v{VIEW_STYLE_SECTION_MIN_VERSION})"
            ),
        });
    }
    Ok(())
}

fn encode_view_style(v: crate::style::ViewStyle) -> ViewStyleDto {
    ViewStyleDto {
        background: v.background,
        sky: v.sky,
        ground: v.ground,
        axes: v.axes,
        section_cut_color: v.section.cut_color,
        section_cut_width: v.section.cut_width,
        section_fill: v.section.fill,
        section_fill_color: v.section.fill_color,
        active_section_color: v.section.active_color,
        guides_color: v.guides_color,
        guides_hidden: v.guides_hidden,
    }
}

fn decode_view_style(v: &ViewStyleDto) -> crate::style::ViewStyle {
    crate::style::ViewStyle {
        background: v.background,
        sky: v.sky,
        ground: v.ground,
        axes: v.axes,
        section: crate::style::SectionLook {
            cut_color: v.section_cut_color,
            cut_width: v.section_cut_width,
            fill: v.section_fill,
            fill_color: v.section_fill_color,
            active_color: v.active_section_color,
        },
        guides_color: v.guides_color,
        guides_hidden: v.guides_hidden,
    }
}

/// The [`CameraDto::projection`] token for [`CameraProjection::Perspective`].
pub(crate) const CAMERA_PROJECTION_PERSPECTIVE: &str = "perspective";
/// The [`CameraDto::projection`] token for [`CameraProjection::Parallel`].
pub(crate) const CAMERA_PROJECTION_PARALLEL: &str = "parallel";

/// A tag metadata entry (manifest v5+).
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct TagDto {
    /// Root-first tag path segments.
    pub path: Vec<String>,
    /// Persistent stable id (manifest v14+, docs/agents/HEW_API.md §5.1): the
    /// identity that survives save/load, unlike the dense `id` above.
    /// Required at v14+ (absence is a malformed manifest); its presence in
    /// an older file is a smuggled field and rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sid: Option<u64>,
    /// Attribute dictionaries (manifest v14+, docs/agents/HEW_API.md §8):
    /// namespace → key → JSON value. Absent/empty means none — an
    /// attribute-free entity writes no key at all. Presence in a pre-v14
    /// file is a smuggled field and rejected.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
    /// Hidden by default (seeds the UI's tag visibility on load).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

/// A construction-geometry guide entry.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct GuideDto {
    pub id: u32,
    /// Persistent stable id (manifest v14+, docs/agents/HEW_API.md §5.1): the
    /// identity that survives save/load, unlike the dense `id` above.
    /// Required at v14+ (absence is a malformed manifest); its presence in
    /// an older file is a smuggled field and rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sid: Option<u64>,
    /// Attribute dictionaries (manifest v14+, docs/agents/HEW_API.md §8):
    /// namespace → key → JSON value. Absent/empty means none — an
    /// attribute-free entity writes no key at all. Presence in a pre-v14
    /// file is a smuggled field and rejected.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
    /// `"line"` | `"point"`.
    pub kind: String,
    /// line: origin; point: position.
    pub p: [f64; 3],
    /// line only: unit direction (omitted for points).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<[f64; 3]>,
    /// The tag paths the guide carries (manifest v21+, root-first like a
    /// node's), hiding it with them. Omitted when empty; presence in an
    /// older file is a smuggled field and rejected.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<Vec<String>>,
    /// line only (manifest v22+): where the line starts, in meters along
    /// `dir` from `p`; omitted when it runs on forever that way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<f64>,
    /// line only (manifest v22+): where the line ends, as `from`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<f64>,
    /// line only (manifest v24+): the stipple mask, bit 0 first along the
    /// line; omitted for the default dashed `0x3333`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dash: Option<u16>,
}

/// A dimension/leader-text annotation entry (manifest v13+, HEW_FILE_FORMAT.md
/// §4.8). One flat DTO shared by all three [`Annotation`] kinds, following
/// [`GuideDto`]'s convention: `kind` selects which of the optional
/// kind-specific fields are populated, the rest are absent.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct AnnotationDto {
    pub id: u32,
    /// Persistent stable id (manifest v19+, docs/agents/HEW_API.md §5.1):
    /// required at v19+, a smuggled field below it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sid: Option<u64>,
    /// `"linear"` | `"radial"` | `"leader"`.
    pub kind: String,
    /// linear: the dimension's first endpoint. radial/leader: the single
    /// anchor (the circle/arc point, or the leader's target point).
    pub a: AnchorDto,
    /// linear only: the dimension's second endpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b: Option<AnchorDto>,
    /// linear/leader: placement offset (dimension-line offset, or leader
    /// text offset), in world space.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<[f64; 3]>,
    /// linear only: [nx, ny, nz, offset] — the dimension/extension-line
    /// plane.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<[f64; 4]>,
    /// radial only: `"radius"` | `"diameter"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radial_kind: Option<String>,
    /// radial only: the captured analytic circle/arc.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<CapturedCurveDto>,
    /// radial only: leader-line direction from `a`, in world space.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leader_dir: Option<[f64; 3]>,
    /// leader only: the text content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// linear/radial: replaces the computed measurement text when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_override: Option<String>,
    /// Whether re-anchoring currently considers this annotation detached
    /// (docs/design/dimensions-text.md) — stored, not derived (see
    /// `annotation.rs`'s module doc comment for why).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub detached: bool,
    /// The tag paths the annotation carries (manifest v18+), root-first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<Vec<String>>,
}

/// One annotation anchor: the node it tracks (absent = a free-floating
/// point, never re-anchored), plus its world-space point.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct AnchorDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeRefDto>,
    pub p: [f64; 3],
}

/// A [`Annotation::RadialDimension`]'s captured analytic circle/arc.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct CapturedCurveDto {
    pub center: [f64; 3],
    pub radius: f64,
    /// [nx, ny, nz, offset].
    pub plane: [f64; 4],
}

/// [`AnnotationDto::kind`] token for [`Annotation::LinearDimension`].
pub(crate) const ANNOTATION_KIND_LINEAR: &str = "linear";
/// [`AnnotationDto::kind`] token for [`Annotation::RadialDimension`].
pub(crate) const ANNOTATION_KIND_RADIAL: &str = "radial";
/// [`AnnotationDto::kind`] token for [`Annotation::LeaderText`].
pub(crate) const ANNOTATION_KIND_LEADER: &str = "leader";
/// [`AnnotationDto::radial_kind`] token for [`RadialKind::Radius`].
pub(crate) const RADIAL_KIND_RADIUS: &str = "radius";
/// [`AnnotationDto::radial_kind`] token for [`RadialKind::Diameter`].
pub(crate) const RADIAL_KIND_DIAMETER: &str = "diameter";

/// A material palette entry.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct MaterialDto {
    pub id: u32,
    /// Persistent stable id (manifest v14+, docs/agents/HEW_API.md §5.1): the
    /// identity that survives save/load, unlike the dense `id` above.
    /// Required at v14+ (absence is a malformed manifest); its presence in
    /// an older file is a smuggled field and rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sid: Option<u64>,
    /// Attribute dictionaries (manifest v14+, docs/agents/HEW_API.md §8):
    /// namespace → key → JSON value. Absent/empty means none — an
    /// attribute-free entity writes no key at all. Presence in a pre-v14
    /// file is a smuggled field and rejected.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
    pub name: String,
    /// [r, g, b, a], 0–255 each.
    pub color: [u8; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texture: Option<TextureDto>,
    /// Physically based properties (manifest v26+); omitted when plain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pbr: Option<PbrDto>,
}

/// A material's physically based properties (manifest v26+).
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct PbrDto {
    pub metallic: f32,
    pub roughness: f32,
    pub normal_scale: f32,
    pub occlusion_strength: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metallic_map: Option<PbrMapDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roughness_map: Option<PbrMapDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_map: Option<PbrMapDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occlusion_map: Option<PbrMapDto>,
}

/// One physically based map: the zip path of its verbatim image bytes and
/// their codec (`"png"` or `"jpg"`).
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct PbrMapDto {
    pub asset: String,
    pub format: String,
}

/// The file extension and manifest token of an image codec.
fn image_ext(f: ImageFormat) -> &'static str {
    match f {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
    }
}

fn parse_image_format(token: &str) -> Option<ImageFormat> {
    match token {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        _ => None,
    }
}

/// Encodes a material's properties, pushing each map's bytes onto `assets`.
fn encode_pbr(
    p: &crate::material::Pbr,
    index: usize,
    assets: &mut Vec<(String, Vec<u8>)>,
) -> PbrDto {
    let mut map = |slot: &str, m: &Option<crate::material::PbrMap>| {
        m.as_ref().map(|m| {
            let ext = image_ext(m.format);
            let path = format!("textures/pbr_{index}_{slot}.{ext}");
            assets.push((path.clone(), m.image.clone()));
            PbrMapDto {
                asset: path,
                format: ext.to_string(),
            }
        })
    };
    PbrDto {
        metallic: p.metallic,
        roughness: p.roughness,
        normal_scale: p.normal_scale,
        occlusion_strength: p.occlusion_strength,
        metallic_map: map("metallic", &p.metallic_map),
        roughness_map: map("roughness", &p.roughness_map),
        normal_map: map("normal", &p.normal_map),
        occlusion_map: map("occlusion", &p.occlusion_map),
    }
}

/// Decodes a material's properties, reading each map through `read`.
/// Rejects numbers [`Pbr::is_valid`](crate::material::Pbr::is_valid) refuses
/// and an unknown codec, never repairing them.
fn decode_pbr(
    dto: &PbrDto,
    mut read: impl FnMut(&str) -> Result<Vec<u8>, LoadError>,
) -> Result<crate::material::Pbr, LoadError> {
    let mut map = |m: &Option<PbrMapDto>| -> Result<Option<crate::material::PbrMap>, LoadError> {
        let Some(m) = m else { return Ok(None) };
        let format = parse_image_format(&m.format).ok_or_else(|| LoadError::MalformedManifest {
            what: format!("unknown pbr map format '{}'", m.format),
        })?;
        Ok(Some(crate::material::PbrMap {
            image: read(&m.asset)?,
            format,
        }))
    };
    let p = crate::material::Pbr {
        metallic: dto.metallic,
        roughness: dto.roughness,
        normal_scale: dto.normal_scale,
        occlusion_strength: dto.occlusion_strength,
        metallic_map: map(&dto.metallic_map)?,
        roughness_map: map(&dto.roughness_map)?,
        normal_map: map(&dto.normal_map)?,
        occlusion_map: map(&dto.occlusion_map)?,
    };
    if !p.is_valid() {
        return Err(LoadError::MalformedManifest {
            what: "a material's pbr values are out of range".to_string(),
        });
    }
    Ok(p)
}

/// A texture entry inside a material.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct TextureDto {
    /// Path inside the zip (e.g. `textures/tex_0.png`).
    pub asset: String,
    /// `"png"` or `"jpg"`.
    pub format: String,
    /// Meters per image tile [w, h].
    pub world_size: [f64; 2],
}

/// A live object entry.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct ObjectDto {
    pub id: u32,
    /// Persistent stable id (manifest v14+, docs/agents/HEW_API.md §5.1): the
    /// identity that survives save/load, unlike the dense `id` above.
    /// Required at v14+ (absence is a malformed manifest); its presence in
    /// an older file is a smuggled field and rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sid: Option<u64>,
    /// Attribute dictionaries (manifest v14+, docs/agents/HEW_API.md §8):
    /// namespace → key → JSON value. Absent/empty means none — an
    /// attribute-free entity writes no key at all. Presence in a pre-v14
    /// file is a smuggled field and rejected.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
    /// Path of the geometry buffer inside the zip.
    pub geometry: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_material: Option<u32>,
    /// Optional display name (manifest v2+). Absent in v1 files → `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Per-node tag paths (manifest v3+). Absent in v1/v2 files → empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<Vec<String>>,
    /// USER-hidden view state (manifest v6+). Absent in v1-v5 → visible.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// What each blend on the object replaced (manifest v31+), ascending
    /// blend id. Absent/empty → every blend restores by derivation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blends: Vec<BlendRecordDto>,
    /// Built from a foreign file's mesh and not drawn on since (manifest
    /// v32+). Omitted when false; `true` in an older file is rejected.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub imported: bool,
    /// Locked by the person (manifest v33+, OW-1). Omitted when false;
    /// `true` in an older file is rejected.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
}

/// What one blend replaced on its object (`objects[].blends[]`, manifest
/// v31+; [`crate::blend::BlendRecord`]). Lengths are meters, points are
/// `[x, y, z]` in the object's frame.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct BlendRecordDto {
    /// The blend id its faces carry in the geometry buffer.
    pub id: u32,
    /// The order the object's blends were made in.
    pub seq: u32,
    /// The blend as it was asked for.
    pub spec: StoredSpecDto,
    /// The loops the blend trimmed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trimmed: Vec<LoopEditDto>,
    /// The faces the blend replaced whole (consumed, or cut into `pieces`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub consumed: Vec<StoredFaceDto>,
    /// The untagged faces the blend left that replay takes away whole, each
    /// as its rings, outer first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pieces: Vec<Vec<Vec<[f64; 3]>>>,
    /// The marks of the edges the blend removed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<MarkDto>,
}

/// A blend's spec with its edges as segments.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct StoredSpecDto {
    /// Each edge the blend was built on, as its two ends (the edges a
    /// person picked are `objects[].blend_picks`, when they differ).
    pub edges: Vec<[[f64; 3]; 2]>,
    /// The cross-section, as the Hew API spells it.
    pub profile: crate::blend::BlendProfile,
    /// The plane of an asymmetric chamfer's primary face.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<PlaneDto>,
    /// How three-way corners are built.
    #[serde(default)]
    pub corners: crate::blend::CornerStyle,
    /// Stopped blends: distances from each chain end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stops: Option<crate::blend::BlendStops>,
    /// Variable radius handles.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub handles: Vec<crate::blend::RadiusHandle>,
}

/// A plane as its unit normal and offset (`normal · p = offset` on it),
/// the kernel's own representation, so it round-trips exactly.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PlaneDto {
    pub normal: [f64; 3],
    pub offset: f64,
}

/// One loop a blend trimmed: the ring it left and the ring it replaced.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct LoopEditDto {
    pub after: Vec<[f64; 3]>,
    pub before: Vec<[f64; 3]>,
}

/// A face a blend consumed whole, with the attributes it had.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct StoredFaceDto {
    pub outer: Vec<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<[f64; 3]>>,
    /// Dense material id, as `base_material`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back_material: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uv_frame: Option<UvFrameDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<SurfaceDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend: Option<BlendTagDto>,
    /// The face's attribute dictionary (namespace → key → value, the
    /// shape of `objects[].attrs`); omitted for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attrs: Option<AttrsDto>,
}

/// A face's UV frame (§3.1's `uv_frame`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct UvFrameDto {
    pub s: [f64; 3],
    pub t: [f64; 3],
    pub u0: f64,
    pub v0: f64,
}

/// An analytic surface claim (§3.1's `surface`), by kind.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SurfaceDto {
    Cylinder {
        axis_point: [f64; 3],
        axis: [f64; 3],
        radius: f64,
    },
    Sphere {
        center: [f64; 3],
        radius: f64,
    },
    Torus {
        center: [f64; 3],
        axis: [f64; 3],
        major_radius: f64,
        minor_radius: f64,
    },
    Cone {
        apex: [f64; 3],
        axis: [f64; 3],
        half_angle: f64,
    },
}

/// A blend tag (§3.1): `kind` is `fillet`, `chamfer` or `profile`; `role`
/// is `strip`, `corner` or `runout`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct BlendTagDto {
    pub id: u32,
    pub kind: String,
    pub role: String,
}

/// The marks of one edge a blend removed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct MarkDto {
    pub a: [f64; 3],
    pub b: [f64; 3],
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub soft: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub crease: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<CircleDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub polygon: Option<CircleDto>,
}

/// A circle claim: center and radius.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct CircleDto {
    pub center: [f64; 3],
    pub radius: f64,
}

fn arr(p: Point3) -> [f64; 3] {
    [p.x, p.y, p.z]
}

fn varr(v: Vec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

fn pt(a: [f64; 3]) -> Point3 {
    Point3::new(a[0], a[1], a[2])
}

fn surface_to_dto(s: &crate::topo::SurfaceRef) -> SurfaceDto {
    use crate::topo::SurfaceRef;
    match *s {
        SurfaceRef::Cylinder {
            axis_point,
            axis,
            radius,
        } => SurfaceDto::Cylinder {
            axis_point: arr(axis_point),
            axis: varr(axis),
            radius,
        },
        SurfaceRef::Sphere { center, radius } => SurfaceDto::Sphere {
            center: arr(center),
            radius,
        },
        SurfaceRef::Torus {
            center,
            axis,
            major_radius,
            minor_radius,
        } => SurfaceDto::Torus {
            center: arr(center),
            axis: varr(axis),
            major_radius,
            minor_radius,
        },
        SurfaceRef::Cone {
            apex,
            axis,
            half_angle,
        } => SurfaceDto::Cone {
            apex: arr(apex),
            axis: varr(axis),
            half_angle,
        },
    }
}

/// The surface's kind byte and payload in wire order, so the decode checks
/// of the geometry buffer (`surface_from_wire`) apply to the manifest's
/// copy too.
fn surface_dto_wire(s: &SurfaceDto) -> (u8, Vec<f64>) {
    match *s {
        SurfaceDto::Cylinder {
            axis_point: p,
            axis: a,
            radius,
        } => (1, vec![p[0], p[1], p[2], a[0], a[1], a[2], radius]),
        SurfaceDto::Sphere { center: c, radius } => (2, vec![c[0], c[1], c[2], radius]),
        SurfaceDto::Torus {
            center: c,
            axis: a,
            major_radius,
            minor_radius,
        } => (
            3,
            vec![
                c[0],
                c[1],
                c[2],
                a[0],
                a[1],
                a[2],
                major_radius,
                minor_radius,
            ],
        ),
        SurfaceDto::Cone {
            apex: p,
            axis: a,
            half_angle,
        } => (4, vec![p[0], p[1], p[2], a[0], a[1], a[2], half_angle]),
    }
}

fn blend_kind_name(k: crate::topo::BlendKind) -> &'static str {
    match k {
        crate::topo::BlendKind::Fillet => "fillet",
        crate::topo::BlendKind::Chamfer => "chamfer",
        crate::topo::BlendKind::Profile => "profile",
    }
}

fn blend_role_name(r: crate::topo::BlendRole) -> &'static str {
    match r {
        crate::topo::BlendRole::Strip => "strip",
        crate::topo::BlendRole::Corner => "corner",
        crate::topo::BlendRole::Runout => "runout",
    }
}

fn circle_to_dto(c: &crate::sketch::CurveGeom) -> CircleDto {
    CircleDto {
        center: arr(c.center),
        radius: c.radius,
    }
}

/// The records of the blends `obj`'s faces carry, ascending id, as manifest
/// entries; `material_dense` maps a live material id to its dense id.
pub(crate) fn blend_records_to_dtos(
    obj: &Object,
    material_dense: &impl Fn(MaterialId) -> u32,
) -> Vec<BlendRecordDto> {
    let present: std::collections::BTreeSet<crate::topo::BlendId> = obj
        .faces()
        .values()
        .filter_map(|f| f.blend.map(|t| t.id))
        .collect();
    let dense = |m: crate::material::FaceMaterial| m.map(material_dense);
    obj.blend_records()
        .iter()
        .filter(|(id, _)| present.contains(id))
        .map(|(id, rec)| BlendRecordDto {
            id: id.0,
            seq: rec.seq,
            spec: StoredSpecDto {
                edges: rec
                    .spec
                    .edges
                    .iter()
                    .map(|&(a, b)| [arr(a), arr(b)])
                    .collect(),
                profile: rec.spec.profile.clone(),
                primary: rec.spec.primary.map(|p| PlaneDto {
                    normal: varr(p.normal()),
                    offset: p.offset(),
                }),
                corners: rec.spec.corners,
                stops: rec.spec.stops,
                handles: rec.spec.handles.clone(),
            },
            trimmed: rec
                .trimmed
                .iter()
                .map(|e| LoopEditDto {
                    after: e.after.iter().copied().map(arr).collect(),
                    before: e.before.iter().copied().map(arr).collect(),
                })
                .collect(),
            consumed: rec
                .consumed
                .iter()
                .map(|f| StoredFaceDto {
                    outer: f.outer.iter().copied().map(arr).collect(),
                    holes: f
                        .holes
                        .iter()
                        .map(|h| h.iter().copied().map(arr).collect())
                        .collect(),
                    material: dense(f.attrs.material),
                    back_material: dense(f.attrs.back_material),
                    uv_frame: f.attrs.uv_frame.map(|u| UvFrameDto {
                        s: varr(u.s),
                        t: varr(u.t),
                        u0: u.u0,
                        v0: u.v0,
                    }),
                    surface: f.attrs.surface.as_ref().map(surface_to_dto),
                    blend: f.attrs.blend.map(|t| BlendTagDto {
                        id: t.id.0,
                        kind: blend_kind_name(t.kind).to_string(),
                        role: blend_role_name(t.role).to_string(),
                    }),
                    attrs: (!f.dict.is_empty()).then(|| attrs_to_dto(&f.dict)),
                })
                .collect(),
            pieces: rec
                .pieces
                .iter()
                .map(|f| {
                    f.iter()
                        .map(|r| r.iter().copied().map(arr).collect())
                        .collect()
                })
                .collect(),
            marks: rec
                .marks
                .iter()
                .map(|m| MarkDto {
                    a: arr(m.a),
                    b: arr(m.b),
                    soft: m.meta.soft,
                    crease: m.meta.crease,
                    curve: m.meta.curve.as_ref().map(circle_to_dto),
                    polygon: m.meta.polygon.as_ref().map(circle_to_dto),
                })
                .collect(),
        })
        .collect()
}

/// Checks one manifest blend record for `object` against its own shape:
/// finite numbers, loops of three points or more, at least one edge,
/// sizes that are positive, material ids inside the palette, a surface that
/// passes the geometry buffer's own checks, tag names that exist. Whether
/// the record still fits its geometry is decided when it is used.
fn check_blend_record_dto(
    object: u32,
    dto: &BlendRecordDto,
    mat_count: usize,
) -> Result<(), LoadError> {
    let bad = |what: String| LoadError::MalformedManifest {
        what: format!("object {object} blend {}: {what}", dto.id),
    };
    let finite3 = |a: &[f64; 3]| a.iter().all(|x| x.is_finite());
    let ring = |r: &[[f64; 3]], name: &str| -> Result<(), LoadError> {
        if r.len() < 3 {
            return Err(bad(format!("{name} has fewer than 3 points")));
        }
        if !r.iter().all(finite3) {
            return Err(bad(format!("{name} has a non-finite coordinate")));
        }
        Ok(())
    };
    let len = |x: f64, name: &str| -> Result<(), LoadError> {
        if !(x.is_finite() && x > 0.0) {
            return Err(bad(format!("{name} is not a positive finite length")));
        }
        Ok(())
    };
    let mat = |m: Option<u32>, name: &str| -> Result<(), LoadError> {
        if let Some(m) = m
            && m as usize >= mat_count
        {
            return Err(bad(format!("{name} id {m} out of range")));
        }
        Ok(())
    };
    // Room for every later blend and every boolean's offset.
    if dto.seq > MAX_BLEND_SEQ {
        return Err(bad(format!("seq {} is past {MAX_BLEND_SEQ}", dto.seq)));
    }
    if dto.spec.edges.is_empty() {
        return Err(bad("spec names no edges".to_string()));
    }
    if !dto.spec.edges.iter().all(|[a, b]| finite3(a) && finite3(b)) {
        return Err(bad("spec edge has a non-finite coordinate".to_string()));
    }
    {
        use crate::blend::{BlendProfile, ProfileSeg};
        let facets = |n: u32, lo: u32, name: &str| -> Result<(), LoadError> {
            if !(lo..=96).contains(&n) {
                return Err(bad(format!("{name} {n} outside {lo} to 96")));
            }
            Ok(())
        };
        match &dto.spec.profile {
            BlendProfile::Round { radius, segments } | BlendProfile::Cove { radius, segments } => {
                len(*radius, "radius")?;
                facets(*segments, 2, "segments")?;
            }
            BlendProfile::Chamfer {
                setback_a,
                setback_b,
            } => {
                len(*setback_a, "setback_a")?;
                len(*setback_b, "setback_b")?;
            }
            BlendProfile::Bullnose { segments } => facets(*segments, 2, "segments")?,
            BlendProfile::Custom {
                shape,
                width,
                arc_segments,
            } => {
                len(*width, "width")?;
                facets(*arc_segments, 1, "arc_segments")?;
                len(shape.b, "profile b")?;
                for seg in &shape.segs {
                    let ok = match seg {
                        ProfileSeg::Line { to } => to.iter().all(|x| x.is_finite()),
                        ProfileSeg::Arc { to, center, .. } => {
                            to.iter().chain(center.iter()).all(|x| x.is_finite())
                        }
                    };
                    if !ok {
                        return Err(bad(
                            "profile segment has a non-finite coordinate".to_string()
                        ));
                    }
                }
            }
        }
    }
    if let Some(p) = &dto.spec.primary
        && !(finite3(&p.normal)
            && p.offset.is_finite()
            && (Vec3::new(p.normal[0], p.normal[1], p.normal[2]).length() - 1.0).abs()
                <= crate::tol::NORMAL_DIRECTION)
    {
        return Err(bad(
            "primary plane needs a unit normal and a finite offset".to_string()
        ));
    }
    if let Some(s) = &dto.spec.stops
        && !(s.start.is_finite() && s.start >= 0.0 && s.end.is_finite() && s.end >= 0.0)
    {
        return Err(bad("stops are not finite and non-negative".to_string()));
    }
    for h in &dto.spec.handles {
        if !(h.at.is_finite() && h.at >= 0.0) {
            return Err(bad(
                "handle position is not finite and non-negative".to_string()
            ));
        }
        len(h.radius, "handle radius")?;
    }
    for e in &dto.trimmed {
        ring(&e.after, "trimmed loop (after)")?;
        ring(&e.before, "trimmed loop (before)")?;
    }
    for f in &dto.consumed {
        ring(&f.outer, "consumed face outer loop")?;
        for h in &f.holes {
            ring(h, "consumed face hole")?;
        }
        mat(f.material, "consumed face material")?;
        mat(f.back_material, "consumed face back material")?;
        if let Some(u) = &f.uv_frame
            && !(finite3(&u.s) && finite3(&u.t) && u.u0.is_finite() && u.v0.is_finite())
        {
            return Err(bad("consumed face uv_frame is not finite".to_string()));
        }
        if let Some(s) = &f.surface {
            let (kind, payload) = surface_dto_wire(s);
            if !payload.iter().all(|x| x.is_finite()) {
                return Err(bad("consumed face surface is not finite".to_string()));
            }
            surface_from_wire(kind, &payload)
                .map_err(|what| bad(format!("consumed face surface: {what}")))?;
        }
        if let Some(t) = &f.blend {
            if !matches!(t.kind.as_str(), "fillet" | "chamfer" | "profile") {
                return Err(bad(format!("consumed face blend kind {:?}", t.kind)));
            }
            if !matches!(t.role.as_str(), "strip" | "corner" | "runout") {
                return Err(bad(format!("consumed face blend role {:?}", t.role)));
            }
        }
    }
    for f in &dto.pieces {
        if f.is_empty() {
            return Err(bad("piece has no loops".to_string()));
        }
        for r in f {
            ring(r, "piece loop")?;
        }
    }
    for m in &dto.marks {
        if !(finite3(&m.a) && finite3(&m.b)) {
            return Err(bad("mark has a non-finite coordinate".to_string()));
        }
        for (c, name) in [(&m.curve, "mark curve"), (&m.polygon, "mark polygon")] {
            if let Some(c) = c {
                if !finite3(&c.center) {
                    return Err(bad(format!("{name} center is not finite")));
                }
                if !(c.radius.is_finite() && c.radius > crate::tol::POINT_MERGE) {
                    return Err(bad(format!("{name} radius out of range")));
                }
            }
        }
    }
    Ok(())
}

/// The manifest's blend records for one object as the kernel's, with live
/// material ids; `dense_material` maps a dense id back to the live one.
///
/// # Errors
/// `MalformedManifest` for a material id the palette lacks or a duplicate
/// blend id (the shape checks ran at decode).
pub(crate) fn blend_records_from_dtos(
    object: u32,
    dtos: &[BlendRecordDto],
    dense_material: &impl Fn(u32) -> Option<MaterialId>,
) -> Result<BTreeMap<crate::topo::BlendId, crate::blend::BlendRecord>, LoadError> {
    use crate::blend::{BlendRecord, LoopEdit, StoredFace, StoredMark, StoredSpec};
    use crate::topo::{BlendId, BlendKind, BlendRole, BlendTag, FaceAttrs, SurfaceRef};
    let mut out = BTreeMap::new();
    for dto in dtos {
        let bad = |what: String| LoadError::MalformedManifest {
            what: format!("object {object} blend {}: {what}", dto.id),
        };
        let mat = |m: Option<u32>| -> Result<crate::material::FaceMaterial, LoadError> {
            match m {
                None => Ok(None),
                Some(d) => dense_material(d)
                    .map(Some)
                    .ok_or_else(|| bad(format!("material id {d} out of range"))),
            }
        };
        let circle = |c: &Option<CircleDto>| {
            c.as_ref().map(|c| crate::sketch::CurveGeom {
                center: pt(c.center),
                radius: c.radius,
            })
        };
        let surface = |s: &SurfaceDto| -> Result<SurfaceRef, LoadError> {
            let (kind, payload) = surface_dto_wire(s);
            surface_from_wire(kind, &payload).map_err(|what| bad(what.to_string()))
        };
        let primary = match &dto.spec.primary {
            None => None,
            Some(p) => Some(
                Plane::from_unit_normal_offset(
                    Vec3::new(p.normal[0], p.normal[1], p.normal[2]),
                    p.offset,
                )
                .map_err(|_| bad("primary plane normal is not a unit vector".to_string()))?,
            ),
        };
        let mut consumed = Vec::with_capacity(dto.consumed.len());
        for f in &dto.consumed {
            let blend = match &f.blend {
                None => None,
                Some(t) => Some(BlendTag {
                    id: BlendId(t.id),
                    kind: match t.kind.as_str() {
                        "fillet" => BlendKind::Fillet,
                        "chamfer" => BlendKind::Chamfer,
                        "profile" => BlendKind::Profile,
                        other => return Err(bad(format!("blend kind {other:?}"))),
                    },
                    role: match t.role.as_str() {
                        "strip" => BlendRole::Strip,
                        "corner" => BlendRole::Corner,
                        "runout" => BlendRole::Runout,
                        other => return Err(bad(format!("blend role {other:?}"))),
                    },
                }),
            };
            // A present dictionary holds something: the writer omits an
            // empty one (reject-not-repair).
            let dict = match &f.attrs {
                None => crate::attr::AttrDict::new(),
                Some(d) => {
                    let dict = attrs_from_dto(d, &format!("object {object} blend {}", dto.id))?;
                    if dict.is_empty() || d.values().any(|e| e.is_empty()) {
                        return Err(bad("consumed face attrs holds no key".to_string()));
                    }
                    dict
                }
            };
            consumed.push(StoredFace {
                outer: f.outer.iter().copied().map(pt).collect(),
                holes: f
                    .holes
                    .iter()
                    .map(|h| h.iter().copied().map(pt).collect())
                    .collect(),
                attrs: FaceAttrs {
                    material: mat(f.material)?,
                    back_material: mat(f.back_material)?,
                    uv_frame: f.uv_frame.as_ref().map(|u| UvFrame {
                        s: Vec3::new(u.s[0], u.s[1], u.s[2]),
                        t: Vec3::new(u.t[0], u.t[1], u.t[2]),
                        u0: u.u0,
                        v0: u.v0,
                    }),
                    surface: f.surface.as_ref().map(&surface).transpose()?,
                    blend,
                    // The dictionary rides by value in `dict`.
                    attrs: crate::topo::AttrSlot::NONE,
                },
                dict,
            });
        }
        let rec = BlendRecord {
            seq: dto.seq,
            spec: StoredSpec {
                // Read from `objects[].blend_picks` once the model is built.
                pick: None,
                edges: dto
                    .spec
                    .edges
                    .iter()
                    .map(|[a, b]| (pt(*a), pt(*b)))
                    .collect(),
                profile: dto.spec.profile.clone(),
                primary,
                // Read from `objects[].blend_sides` once the model is built.
                sides: None,
                corners: dto.spec.corners,
                stops: dto.spec.stops,
                handles: dto.spec.handles.clone(),
            },
            trimmed: dto
                .trimmed
                .iter()
                .map(|e| LoopEdit {
                    after: e.after.iter().copied().map(pt).collect(),
                    before: e.before.iter().copied().map(pt).collect(),
                })
                .collect(),
            consumed,
            pieces: dto
                .pieces
                .iter()
                .map(|f| {
                    f.iter()
                        .map(|r| r.iter().copied().map(pt).collect())
                        .collect()
                })
                .collect(),
            marks: dto
                .marks
                .iter()
                .map(|m| StoredMark {
                    a: pt(m.a),
                    b: pt(m.b),
                    meta: crate::patch::EdgeMeta {
                        soft: m.soft,
                        crease: m.crease,
                        curve: circle(&m.curve),
                        polygon: circle(&m.polygon),
                    },
                })
                .collect(),
        };
        if out.insert(BlendId(dto.id), rec).is_some() {
            return Err(bad("duplicate blend id".to_string()));
        }
    }
    Ok(out)
}

/// A merge group entry.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct GroupDto {
    pub id: u32,
    /// Persistent stable id (manifest v14+, docs/agents/HEW_API.md §5.1): the
    /// identity that survives save/load, unlike the dense `id` above.
    /// Required at v14+ (absence is a malformed manifest); its presence in
    /// an older file is a smuggled field and rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sid: Option<u64>,
    /// Attribute dictionaries (manifest v14+, docs/agents/HEW_API.md §8):
    /// namespace → key → JSON value. Absent/empty means none — an
    /// attribute-free entity writes no key at all. Presence in a pre-v14
    /// file is a smuggled field and rejected.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
    pub members: Vec<NodeRefDto>,
    /// Optional display name (manifest v2+). Absent in v1 files → `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Per-node tag paths (manifest v3+). Absent in v1/v2 files → empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<Vec<String>>,
    /// USER-hidden view state (manifest v6+). Absent in v1-v5 → visible.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// v15+ (nested components): the dense `components[]` id of the
    /// definition whose subtree owns this node — absent means world-owned,
    /// the only possibility before v15. Presence in a pre-v15 file is a
    /// smuggled field and rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<u32>,
    /// Locked by the person (manifest v33+, OW-1): everything inside is
    /// frozen with it. Omitted when false; `true` in an older file is
    /// rejected.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
}

/// A component definition.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct ComponentDto {
    pub id: u32,
    /// Persistent stable id (manifest v14+, docs/agents/HEW_API.md §5.1): the
    /// identity that survives save/load, unlike the dense `id` above.
    /// Required at v14+ (absence is a malformed manifest); its presence in
    /// an older file is a smuggled field and rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sid: Option<u64>,
    /// Attribute dictionaries (manifest v14+, docs/agents/HEW_API.md §8):
    /// namespace → key → JSON value. Absent/empty means none — an
    /// attribute-free entity writes no key at all. Presence in a pre-v14
    /// file is a smuggled field and rejected.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
    /// The definition's members. v15+: `NodeRef`s (`{"kind","id"}`), the
    /// same vocabulary as `groups[].members`. v14 and older: bare object
    /// dense ids — [`MemberDto::Legacy`], the only member kind that
    /// existed. Which shapes are legal is decided by the DECLARED
    /// `format_version` ([`NESTED_MEMBERS_MIN_VERSION`]), never by what
    /// happens to parse.
    pub members: Vec<MemberDto>,
    /// Optional definition name (manifest v2+). Absent in v1 files → `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The shape is locked (manifest v33+, OW-1): every instance of it is
    /// locked, and its contents are frozen everywhere it is placed. An
    /// instance carries no lock of its own. Omitted when false; `true` in
    /// an older file is rejected.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
}

/// A component instance.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct InstanceDto {
    pub id: u32,
    /// Persistent stable id (manifest v14+, docs/agents/HEW_API.md §5.1): the
    /// identity that survives save/load, unlike the dense `id` above.
    /// Required at v14+ (absence is a malformed manifest); its presence in
    /// an older file is a smuggled field and rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sid: Option<u64>,
    /// Attribute dictionaries (manifest v14+, docs/agents/HEW_API.md §8):
    /// namespace → key → JSON value. Absent/empty means none — an
    /// attribute-free entity writes no key at all. Presence in a pre-v14
    /// file is a smuggled field and rejected.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
    pub def: u32,
    /// Row-major 3×4 affine: [m00,m01,m02,tx, m10,m11,m12,ty, m20,m21,m22,tz].
    pub pose: [f64; 12],
    /// Optional per-instance display name (manifest v2+). Absent in v1 → `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Per-node tag paths (manifest v3+). Absent in v1/v2 files → empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<Vec<String>>,
    /// USER-hidden view state (manifest v6+). Absent in v1-v5 → visible.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// v15+ (nested components): the dense `components[]` id of the
    /// definition whose subtree owns this node — absent means world-owned,
    /// the only possibility before v15. Presence in a pre-v15 file is a
    /// smuggled field and rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<u32>,
    /// The placement's own material (manifest v27+): a dense material id.
    /// Absent → none. Presence in a pre-v27 file is a smuggled field and
    /// rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<u32>,
}

/// A first-class sketch.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SketchDto {
    pub id: u32,
    /// Persistent stable id (manifest v14+, docs/agents/HEW_API.md §5.1): the
    /// identity that survives save/load, unlike the dense `id` above.
    /// Required at v14+ (absence is a malformed manifest); its presence in
    /// an older file is a smuggled field and rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sid: Option<u64>,
    /// Attribute dictionaries (manifest v14+, docs/agents/HEW_API.md §8):
    /// namespace → key → JSON value. Absent/empty means none — an
    /// attribute-free entity writes no key at all. Presence in a pre-v14
    /// file is a smuggled field and rejected.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
    /// [nx, ny, nz, offset] — unit normal + plane offset.
    pub plane: [f64; 4],
    pub vertices: Vec<SketchVertexDto>,
    pub edges: Vec<SketchEdgeDto>,
    pub regions: Vec<SketchRegionDto>,
    /// Analytic curve-chain definitions (manifest v10+), keyed by the dense
    /// curve id `edges[].curve` references. Sparse: chains without geometry
    /// have no entry. Absent in v1-v9 files → every chain identity-only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curves: Vec<SketchCurveDto>,
    /// The `SketchOwner` (manifest v13+, component-edit-parity.md phase K1):
    /// the dense id of the [`ComponentDto`] whose shared geometry this
    /// sketch belongs to. Absent means world-owned — the only possibility in
    /// v1-v12 files, so they load unchanged, and a document with no
    /// def-owned sketch still writes byte-identical output to v12.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<u32>,
    /// The OBJECT owner (manifest v17+, unified drafting): the dense
    /// `objects[]` id of the Object whose faces this sketch's edges lie
    /// over; the sketch rides with it and lives exactly while it does. A
    /// sketch owned by a definition member also carries that definition in
    /// `owner` (the sketch is in the member's frame). Absent means not
    /// object-owned — every sketch before v17.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_object: Option<u32>,
    /// A detached shape (manifest v23+, `Sketch::detached`): drawing that
    /// takes part in no plane arrangement. Omitted when false; `true` in an
    /// older file, or together with `owner_object`, is rejected.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub detached: bool,
    /// A foreign file's drawing the user has not drawn in since (manifest
    /// v32+, `Sketch::imported`). Omitted when false; `true` in an older
    /// file is rejected.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub imported: bool,
    /// The GROUP the sketch is drawn in (manifest v19+): the dense
    /// `groups[]` id of the group that holds it — a `.skp` group of edges,
    /// or lines drawn while editing a group. The sketch keeps its frame
    /// (a group inside a definition also carries that definition in
    /// `owner`); it hides with the group and goes with its deletion.
    /// Absent means in no group — every sketch before v19.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_group: Option<u32>,
    /// The tag paths the sketch carries (manifest v20+), root-first, as a
    /// node's `tags`: a `.skp` edge's layer. It is not shown while one of
    /// them (or a tag above one) is hidden. Omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<Vec<String>>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SketchVertexDto {
    pub id: u32,
    pub p: [f64; 3],
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SketchEdgeDto {
    pub id: u32,
    pub from: u32,
    pub to: u32,
    /// Dense per-sketch curve-chain id, or absent for a plain line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SketchRegionDto {
    pub id: u32,
    pub outer: Vec<u32>,
    pub holes: Vec<Vec<u32>>,
    /// A loop of edges with no face (manifest v21+, `sketch.rs` rule 6):
    /// not filled, picked or extruded. Omitted when false; `true` in an
    /// older file is a smuggled field and rejected.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub faceless: bool,
}

/// The analytic definition of one curve chain (manifest v10+): the exact
/// circle whose facets the chain's edges are. `id` is the dense per-sketch
/// curve id used by `SketchEdgeDto::curve`.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SketchCurveDto {
    pub id: u32,
    /// Circle center, on the sketch plane. Absent exactly for a `"smooth"`
    /// entry (manifest v30).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub center: Option<[f64; 3]>,
    /// Circle radius in meters (> 0). Absent exactly for a `"smooth"` entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    /// What the circle claims about the chain (manifest v12+): absent or
    /// `"circle"` — the chain's edges are chord facets approximating it — or
    /// `"polygon"` — the edges ARE the geometry and the circle is only their
    /// circumcircle, contributing a center and nothing else. Absent in
    /// v10/v11 files, which predate a polygon carrying a center at all, so
    /// the default is exactly right for them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

/// The `SketchCurveDto::kind` token for [`crate::sketch::SketchCurveKind::Polygon`].
/// Circles write no token at all, so v12 files are byte-identical to v11 for
/// every document that contains no polygon.
pub(crate) const CURVE_KIND_POLYGON: &str = "polygon";
/// The `SketchCurveDto::kind` token for a chain with no analytic record that
/// shades smooth (E1, manifest v30): drawn as a circle or arc, it lost its
/// circle to a non-similarity transform. Carries no center and no radius.
pub(crate) const CURVE_KIND_SMOOTH: &str = "smooth";
/// The explicit token for [`crate::sketch::SketchCurveKind::Circle`]. Never
/// written (absence means circle), but accepted on load so a hand-written or
/// third-party manifest can be explicit.
pub(crate) const CURVE_KIND_CIRCLE: &str = "circle";

/// A reference to a node in the document tree.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct NodeRefDto {
    pub kind: String,
    pub id: u32,
}

/// One `components[].members` entry across the v15 shape change: a full
/// `NodeRef` (v15+) or a bare object dense id (v14 and older). `untagged`
/// tries the object shape first, so a NodeRef can never mis-parse as a
/// number; version legality is enforced AFTER parse against the declared
/// format version.
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum MemberDto {
    Node(NodeRefDto),
    Legacy(u32),
}

// ════════════════════════════════════════════════════════════════════════════
// Zip container helpers (HEW_FILE_FORMAT.md)
// ════════════════════════════════════════════════════════════════════════════

/// Write a single stored (uncompressed) entry into a zip writer with zeroed
/// timestamps and external attributes for determinism.
fn zip_add_stored_entry<W: Write + Seek>(
    zip: &mut zip::ZipWriter<W>,
    name: &str,
    data: &[u8],
) -> std::io::Result<()> {
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default())
        .unix_permissions(0o644)
        // Stated, not inherited. The zip crate hardcoded Unix here until 7.2;
        // since then an unset `system` resolves to `cfg!(windows)`, which would
        // make the container's "version made by" byte depend on which OS built
        // Hew — the same document saved from the Windows build and the macOS
        // build would differ by that byte. Nothing in Hew reads the field, but
        // "the same input produces the same output on every machine" is a
        // kernel requirement (DEVELOPMENT.md §7), and an invariant that holds
        // only by a dependency's accident is one bump away from not holding.
        .system(zip::System::Unix);
    zip.start_file(name, options)?;
    zip.write_all(data)?;
    Ok(())
}

/// Upper bound on the decompressed size of any single `.hew` container entry.
/// Zip entries carry an attacker-controlled compression ratio, so an entry that
/// is a few KB on disk can inflate to gigabytes in `read_to_end` — a classic
/// decompression-bomb DoS. Hew writes every entry `Stored` (uncompressed), so a
/// legitimate file never approaches this cap; it exists purely to reject
/// hostile/tampered containers. 1 GiB is far above any real model's per-buffer
/// footprint while still bounding a load to a survivable allocation.
const MAX_ENTRY_BYTES: u64 = 1024 * 1024 * 1024;

/// Read a named entry from a zip archive, returning its bytes. Generic over
/// the archive's underlying reader — an in-memory `Cursor<&[u8]>` for every
/// full load/save, or a plain `Read + Seek` (a `std::fs::File`, say) for
/// [`read_item_summary_from_reader`], which wants to read ONLY the entries
/// a summary needs without first loading a whole multi-megabyte item into
/// memory just to list it.
pub(crate) fn zip_read_entry<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    name: &str,
) -> Result<Vec<u8>, LoadError> {
    let entry = zip.by_name(name).map_err(|_| LoadError::MissingAsset {
        path: name.to_string(),
    })?;
    // Cap the read at MAX_ENTRY_BYTES + 1: if the entry yields more than the cap
    // it's a decompression bomb (or corrupt) and the container is rejected. We
    // read via `take` rather than trusting the header's declared size, which is
    // itself attacker-controlled.
    let mut buf = Vec::new();
    let mut limited = entry.take(MAX_ENTRY_BYTES + 1);
    limited
        .read_to_end(&mut buf)
        .map_err(|_| LoadError::MissingAsset {
            path: name.to_string(),
        })?;
    if buf.len() as u64 > MAX_ENTRY_BYTES {
        return Err(LoadError::NotAContainer);
    }
    Ok(buf)
}

// ════════════════════════════════════════════════════════════════════════════
// Document save/load orchestration
// Called from document.rs which owns the private fields.
// ════════════════════════════════════════════════════════════════════════════

/// Serialization row for a merge group:
/// (id, members, name, tags, owner definition — v15 nested components).
pub(crate) type GroupSaveRow = (
    GroupId,
    Vec<crate::document::NodeId>,
    Option<String>,
    Vec<Vec<String>>,
    Option<ComponentId>,
);

/// Serialization row for an instance:
/// (id, def, pose, name, tags, owner definition — v15 nested components,
/// own material — v27).
pub(crate) type InstanceSaveRow = (
    InstanceId,
    ComponentId,
    Transform,
    Option<String>,
    Vec<Vec<String>>,
    Option<ComponentId>,
    Option<MaterialId>,
);

/// Data that document.rs extracts from its private fields and hands off to
/// `encode_document` for serialization into zip bytes.
pub(crate) struct DocSaveData {
    /// The manifest's `app_version`: the writing release for a real save, a
    /// fixed placeholder for `Document::state_hash`.
    pub app_version: &'static str,
    /// The manifest's `format_version`: [`MANIFEST_FORMAT_VERSION`] for a
    /// real save, a fixed placeholder for `Document::state_hash`
    /// ([`HASHED_FORMAT_VERSION`]).
    pub format_version: u32,
    /// The geometry buffer version: [`GEOMETRY_FORMAT_VERSION`] for a real
    /// save, [`HASHED_GEOMETRY_VERSION`] for `Document::state_hash` (each
    /// Object with dictionaries still encodes at the version that carries
    /// them, [`Object::encode_version`]).
    pub geometry_version: u32,
    /// The manifest's `document_id` (manifest v29+): the document's id for
    /// a real save, always `None` for `Document::state_hash`.
    pub document_id: Option<[u8; 16]>,
    pub materials: Vec<(MaterialId, Material)>,
    pub world_objects: Vec<(ObjectId, Object)>,
    pub def_objects: Vec<(ObjectId, Object, ComponentId)>,
    pub groups: Vec<GroupSaveRow>,
    pub components: Vec<(ComponentId, Vec<crate::document::NodeId>, Option<String>)>,
    pub instances: Vec<InstanceSaveRow>,
    pub sketches: Vec<(SketchId, Sketch)>,
    /// The `SketchOwner` of each DEFINITION-owned sketch in `sketches`
    /// (manifest v13+, component-edit-parity.md phase K1). A sketch absent
    /// from this map is world-owned. Keyed the same way as `obj_names`/
    /// `obj_tags`.
    pub sketch_owner: std::collections::BTreeMap<SketchId, ComponentId>,
    /// The OBJECT owner of each object-owned sketch in `sketches` (manifest
    /// v17+). Every owner is a saved (live) object.
    pub sketch_owner_object: std::collections::BTreeMap<SketchId, ObjectId>,
    /// The group of each GROUP-held live sketch (manifest v19+).
    pub sketch_owner_group: std::collections::BTreeMap<SketchId, GroupId>,
    /// The tag paths of each sketch in `sketches` that carries any
    /// (manifest v20+).
    pub sketch_tags: std::collections::BTreeMap<SketchId, Vec<Vec<String>>>,
    /// Construction guides, in slotmap key order.
    pub guides: Vec<(GuideId, Guide)>,
    /// Each guide's tag paths, parallel to `guides` (manifest v21+).
    pub guide_tags: Vec<Vec<Vec<String>>>,
    /// Each guide's dash (manifest v24+), parallel to `guides`.
    pub guide_dashes: Vec<crate::guide::GuideDash>,
    /// Live annotations, in slotmap key order: `(id, value, detached)`.
    pub annotations: Vec<(AnnotationId, Annotation, bool)>,
    /// Each annotation's tag paths, parallel to `annotations`.
    pub annotation_tags: Vec<Vec<Vec<String>>>,
    /// Per-object display name, keyed by id (covers world + def members).
    pub obj_names: std::collections::BTreeMap<ObjectId, Option<String>>,
    /// Per-object tag list, keyed by id (covers world + def members).
    pub obj_tags: std::collections::BTreeMap<ObjectId, Vec<Vec<String>>>,
    /// All live world roots (objects/groups/instances with no parent).
    pub roots: Vec<crate::document::NodeId>,
    /// Tag metadata registry (path → hidden), sorted by path (manifest v5).
    pub tag_meta: Vec<(Vec<String>, bool)>,
    /// USER-hidden flags keyed by id (manifest v6), same key spaces as the
    /// name/tag maps.
    pub obj_hidden: std::collections::BTreeSet<ObjectId>,
    /// Objects built from a foreign file's mesh and not drawn on since
    /// (manifest v32+), same key space as `obj_hidden`.
    pub obj_imported: std::collections::BTreeSet<ObjectId>,
    /// Locked objects (manifest v33+, OW-1), same key space as
    /// `obj_hidden`. Only live rows are looked up, so a tombstone's flag
    /// never serializes.
    pub obj_locked: std::collections::BTreeSet<ObjectId>,
    pub group_hidden: std::collections::BTreeSet<GroupId>,
    /// Locked groups (manifest v33+).
    pub group_locked: std::collections::BTreeSet<GroupId>,
    /// Locked component definitions (manifest v33+). An instance has no
    /// lock of its own: it is locked when its definition is.
    pub component_locked: std::collections::BTreeSet<ComponentId>,
    pub instance_hidden: std::collections::BTreeSet<InstanceId>,
    /// The working camera view at last save (manifest v13+; docs/design/
    /// camera.md §5), or `None` if none was ever set — NOT undoable (see
    /// `camera.rs`), same posture as the tag/hidden fields above.
    pub camera: Option<CameraState>,
    /// How the document asks to be shown (manifest v19+; `style.rs`), or
    /// `None` for Hew's own look — view state like `camera`.
    pub view_style: Option<crate::style::ViewStyle>,
    /// Movable drawing axes (manifest v13+, tool-parity design §4).
    pub axes: AxesFrame,
    /// The coordinate reference system (manifest v25+; `geo.rs`).
    pub geo: Option<crate::geo::GeoReference>,
    /// Per-entity stable ids (manifest v14+, docs/agents/HEW_API.md §5.1) — the
    /// document's whole table; `encode_document` looks up only the live
    /// rows above, so tombstoned/orphaned entries never serialize.
    pub sids: std::collections::BTreeMap<crate::document::EntityRef, u64>,
    /// Attribute dictionaries (manifest v14+, docs/agents/HEW_API.md §8) — the
    /// whole table, same live-rows-only lookup posture as `sids`.
    pub attrs: std::collections::BTreeMap<crate::document::AttrTarget, crate::attr::AttrDict>,
    /// Saved views (manifest v16+, docs/design/scenes.md). Encoding PRUNES
    /// each Scene's hidden node/tag sids to the live rows above, so a
    /// reference to a deleted entity never reaches the file.
    pub scenes: Vec<crate::scenes::Scene>,
    /// The document's section plane (manifest v16+), or `None`.
    pub section_plane: Option<crate::scenes::SectionPlaneState>,
}

/// Encodes a complete document into `.hew` zip bytes (HEW_FILE_FORMAT.md):
/// the baseline writer, with nothing carried. Called by `Document::save`
/// (through `Document::save_carrying` when nothing is carried) and by
/// `Document::state_hash`.
pub(crate) fn encode_document(data: DocSaveData) -> Vec<u8> {
    let built = build_document(&data);
    let manifest_json =
        serde_json::to_vec_pretty(&built.manifest).expect("manifest serialization must not fail");
    write_container(
        &manifest_json,
        &built.geometry_buffers,
        &built.texture_entries,
        &[],
    )
}

/// A document as the writer lays it out, before the container is
/// assembled: the typed manifest (dense ids assigned), one geometry buffer
/// per `objects[]` entry in dense order, and the texture and PBR map
/// entries. The carrying writer (`carry::write_document`) and the
/// fingerprints (D13) start from this.
pub(crate) struct BuiltDocument {
    pub manifest: Manifest,
    pub geometry_buffers: Vec<Vec<u8>>,
    pub texture_entries: Vec<(String, Vec<u8>)>,
}

/// Assembles the zip (HEW_FILE_FORMAT.md fixed entry order): the manifest,
/// the geometry buffers, the texture entries, then `extra` (claimed zip
/// entries a save carries, already in path order, D12).
pub(crate) fn write_container(
    manifest_json: &[u8],
    geometry_buffers: &[Vec<u8>],
    texture_entries: &[(String, Vec<u8>)],
    extra: &[(String, Vec<u8>)],
) -> Vec<u8> {
    let out_cursor = Cursor::new(Vec::<u8>::new());
    let mut zip = zip::ZipWriter::new(out_cursor);

    zip_add_stored_entry(&mut zip, "manifest.json", manifest_json)
        .expect("zip write must not fail");

    for (i, geom_buf) in geometry_buffers.iter().enumerate() {
        let name = format!("geometry/obj_{i}.bin");
        zip_add_stored_entry(&mut zip, &name, geom_buf).expect("zip write must not fail");
    }

    for (path, bytes) in texture_entries.iter().chain(extra) {
        zip_add_stored_entry(&mut zip, path, bytes).expect("zip write must not fail");
    }

    zip.finish().expect("zip finish must not fail").into_inner()
}

/// Lays out a complete document (steps 1 to 4 of the writer): assigns
/// dense ids, encodes the geometry buffers and builds the manifest.
pub(crate) fn build_document(data: &DocSaveData) -> BuiltDocument {
    // ── 1. Assign dense ids ───────────────────────────────────────────────
    // Materials: iteration order of the slotmap (stable ascending slot).
    let mut mat_to_dense: BTreeMap<MaterialId, u32> = BTreeMap::new();
    for (i, (mid, _)) in data.materials.iter().enumerate() {
        mat_to_dense.insert(*mid, i as u32);
    }

    // Objects (world + def): assign in the order provided (slotmap order from
    // document.rs). We collect all objects and assign dense ids.
    let mut obj_to_dense: BTreeMap<ObjectId, u32> = BTreeMap::new();
    let mut all_objects: Vec<(ObjectId, &Object)> = Vec::new();
    for (oid, obj) in &data.world_objects {
        obj_to_dense.insert(*oid, all_objects.len() as u32);
        all_objects.push((*oid, obj));
    }
    for (oid, obj, _) in &data.def_objects {
        obj_to_dense.insert(*oid, all_objects.len() as u32);
        all_objects.push((*oid, obj));
    }

    let mut grp_to_dense: BTreeMap<GroupId, u32> = BTreeMap::new();
    for (i, (gid, ..)) in data.groups.iter().enumerate() {
        grp_to_dense.insert(*gid, i as u32);
    }

    let mut comp_to_dense: BTreeMap<ComponentId, u32> = BTreeMap::new();
    for (i, (cid, ..)) in data.components.iter().enumerate() {
        comp_to_dense.insert(*cid, i as u32);
    }

    let mut inst_to_dense: BTreeMap<InstanceId, u32> = BTreeMap::new();
    for (i, (iid, ..)) in data.instances.iter().enumerate() {
        inst_to_dense.insert(*iid, i as u32);
    }

    let mut sketch_to_dense: BTreeMap<SketchId, u32> = BTreeMap::new();
    for (i, (sid, _)) in data.sketches.iter().enumerate() {
        sketch_to_dense.insert(*sid, i as u32);
    }

    let material_dense = |mid: MaterialId| -> u32 { *mat_to_dense.get(&mid).unwrap() };
    // A live entity without a stable id is a kernel bug the debug validator
    // (`debug_validate_sids`, rule 2) exists to catch before it gets here.
    let sid_for = |e: crate::document::EntityRef| -> Option<u64> {
        Some(
            *data
                .sids
                .get(&e)
                .expect("live entity without a stable id — kernel bug"),
        )
    };
    let attrs_for = |e: crate::document::EntityRef| -> AttrsDto {
        data.attrs
            .get(&crate::document::AttrTarget::Entity(e))
            .map(attrs_to_dto)
            .unwrap_or_default()
    };
    let node_to_dto = |n: &crate::document::NodeId| -> NodeRefDto {
        match n {
            crate::document::NodeId::Object(oid) => NodeRefDto {
                kind: "object".to_string(),
                id: obj_to_dense[oid],
            },
            crate::document::NodeId::Group(gid) => NodeRefDto {
                kind: "group".to_string(),
                id: grp_to_dense[gid],
            },
            crate::document::NodeId::Instance(iid) => NodeRefDto {
                kind: "instance".to_string(),
                id: inst_to_dense[iid],
            },
        }
    };

    // ── 2. Build geometry buffers ─────────────────────────────────────────
    // One buffer per object (world + def), in ascending dense id order.
    let mut geometry_buffers: Vec<Vec<u8>> = Vec::with_capacity(all_objects.len());
    for (_, obj) in &all_objects {
        geometry_buffers.push(obj.encode_version(&material_dense, data.geometry_version));
    }

    // ── 3. Collect texture assets ─────────────────────────────────────────
    // Textures in ascending material dense id order.
    let mut texture_entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut mat_dtos: Vec<MaterialDto> = Vec::new();
    for (i, (mid, mat)) in data.materials.iter().enumerate() {
        let tex_dto = if let Some(tex) = &mat.texture {
            let ext = match tex.format {
                ImageFormat::Png => "png",
                ImageFormat::Jpeg => "jpg",
            };
            let path = format!("textures/tex_{i}.{ext}");
            texture_entries.push((path.clone(), tex.image.clone()));
            Some(TextureDto {
                asset: path,
                format: ext.to_string(),
                world_size: tex.world_size,
            })
        } else {
            None
        };
        mat_dtos.push(MaterialDto {
            id: i as u32,
            sid: sid_for(crate::document::EntityRef::Material(*mid)),
            attrs: attrs_for(crate::document::EntityRef::Material(*mid)),
            name: mat.name.clone(),
            color: [mat.color.r, mat.color.g, mat.color.b, mat.color.a],
            texture: tex_dto,
            pbr: mat
                .pbr
                .as_ref()
                .map(|p| encode_pbr(p, i, &mut texture_entries)),
        });
    }

    // ── 4. Build manifest ─────────────────────────────────────────────────
    let obj_dtos: Vec<ObjectDto> = all_objects
        .iter()
        .enumerate()
        .map(|(i, (oid, obj))| {
            // Find base_material: check world_objects first, then def_objects.
            let base_mat = data
                .world_objects
                .iter()
                .find(|(o, _)| o == oid)
                .map(|(_, obj)| obj.default_material)
                .or_else(|| {
                    data.def_objects
                        .iter()
                        .find(|(o, _, _)| o == oid)
                        .map(|(_, obj, _)| obj.default_material)
                })
                .unwrap_or(None);
            ObjectDto {
                id: i as u32,
                sid: sid_for(crate::document::EntityRef::Object(*oid)),
                attrs: attrs_for(crate::document::EntityRef::Object(*oid)),
                geometry: format!("geometry/obj_{i}.bin"),
                base_material: base_mat.map(&material_dense),
                name: data.obj_names.get(oid).cloned().flatten(),
                tags: data.obj_tags.get(oid).cloned().unwrap_or_default(),
                hidden: data.obj_hidden.contains(oid),
                blends: blend_records_to_dtos(obj, &material_dense),
                imported: data.obj_imported.contains(oid),
                locked: data.obj_locked.contains(oid),
            }
        })
        .collect();

    let group_dtos: Vec<GroupDto> = data
        .groups
        .iter()
        .enumerate()
        .map(|(i, (gid, members, name, tags, owner_def))| GroupDto {
            id: i as u32,
            sid: sid_for(crate::document::EntityRef::Group(*gid)),
            attrs: attrs_for(crate::document::EntityRef::Group(*gid)),
            members: members.iter().map(&node_to_dto).collect(),
            name: name.clone(),
            tags: tags.clone(),
            hidden: data.group_hidden.contains(gid),
            owner: owner_def.as_ref().map(|cid| comp_to_dense[cid]),
            locked: data.group_locked.contains(gid),
        })
        .collect();

    let component_dtos: Vec<ComponentDto> = data
        .components
        .iter()
        .enumerate()
        .map(|(i, (cid, members, name))| ComponentDto {
            id: i as u32,
            sid: sid_for(crate::document::EntityRef::Component(*cid)),
            attrs: attrs_for(crate::document::EntityRef::Component(*cid)),
            // v15: every member is a full NodeRef — pure-object definitions
            // included (one shape, no dual encoding).
            members: members
                .iter()
                .map(|m| MemberDto::Node(node_to_dto(m)))
                .collect(),
            name: name.clone(),
            locked: data.component_locked.contains(cid),
        })
        .collect();

    let instance_dtos: Vec<InstanceDto> = data
        .instances
        .iter()
        .enumerate()
        .map(
            |(i, (iid, def, pose, name, tags, owner_def, material))| InstanceDto {
                id: i as u32,
                sid: sid_for(crate::document::EntityRef::Instance(*iid)),
                attrs: attrs_for(crate::document::EntityRef::Instance(*iid)),
                def: comp_to_dense[def],
                pose: pose.to_affine(),
                name: name.clone(),
                tags: tags.clone(),
                hidden: data.instance_hidden.contains(iid),
                owner: owner_def.as_ref().map(|cid| comp_to_dense[cid]),
                material: material.map(material_dense),
            },
        )
        .collect();

    let sketch_dtos: Vec<SketchDto> = data
        .sketches
        .iter()
        .map(|(_, sk)| encode_sketch(sk))
        .collect();
    // Patch the ids to be dense (encode_sketch uses slotmap-iteration indices)
    // and the owner (manifest v13+): a sketch absent from `sketch_owner` is
    // world-owned (`None`); one present names its definition's dense id.
    let sketch_dtos: Vec<SketchDto> = sketch_dtos
        .into_iter()
        .zip(data.sketches.iter())
        .enumerate()
        .map(|(i, (mut dto, (sk_id, _)))| {
            dto.id = i as u32;
            dto.sid = sid_for(crate::document::EntityRef::Sketch(*sk_id));
            dto.attrs = attrs_for(crate::document::EntityRef::Sketch(*sk_id));
            dto.owner = data.sketch_owner.get(sk_id).map(|cid| comp_to_dense[cid]);
            dto.owner_object = data
                .sketch_owner_object
                .get(sk_id)
                .map(|oid| obj_to_dense[oid]);
            dto.owner_group = data
                .sketch_owner_group
                .get(sk_id)
                .and_then(|gid| grp_to_dense.get(gid).copied());
            dto.tags = data.sketch_tags.get(sk_id).cloned().unwrap_or_default();
            dto
        })
        .collect();

    // Guides: dense ids in enumerate order (their own slotmap-derived
    // order from `Document::save`).
    let guide_dtos: Vec<GuideDto> = data
        .guides
        .iter()
        .enumerate()
        .map(|(i, (gid, guide))| match guide {
            Guide::Line {
                origin,
                direction,
                span,
            } => GuideDto {
                id: i as u32,
                sid: sid_for(crate::document::EntityRef::Guide(*gid)),
                attrs: attrs_for(crate::document::EntityRef::Guide(*gid)),
                kind: "line".to_string(),
                p: [origin.x, origin.y, origin.z],
                dir: Some([direction.x, direction.y, direction.z]),
                tags: data.guide_tags.get(i).cloned().unwrap_or_default(),
                from: span.from,
                to: span.to,
                dash: data
                    .guide_dashes
                    .get(i)
                    .filter(|d| !d.is_default())
                    .map(|d| d.mask()),
            },
            Guide::Point { position } => GuideDto {
                id: i as u32,
                sid: sid_for(crate::document::EntityRef::Guide(*gid)),
                attrs: attrs_for(crate::document::EntityRef::Guide(*gid)),
                kind: "point".to_string(),
                p: [position.x, position.y, position.z],
                dir: None,
                tags: data.guide_tags.get(i).cloned().unwrap_or_default(),
                from: None,
                to: None,
                dash: None,
            },
        })
        .collect();

    // Annotations: dense ids in enumerate order (their own slotmap-derived
    // order from `Document::save`). Anchor node refs resolve through the
    // SAME dense object/group/instance ids `roots`/`groups` use — but
    // CHECKED, unlike `node_to_dto`: an annotation can be `detached`
    // (docs/design/dimensions-text.md) with its anchor still naming a node
    // that is hidden/deleted and therefore absent from THIS save (hidden
    // entities are tombstones, never serialized). Such an anchor degrades to
    // `node: None` on save — the node genuinely does not exist in the file,
    // so there is nothing valid to reference. No silent repair, though: if
    // the stored `detached` flag is somehow still `false` here (every
    // consuming op is expected to have already flagged it at the moment of
    // consumption — see `Document::reevaluate_liveness_recorded` — but this
    // is the save-time backstop), a dead anchor forces `detached: true` on
    // the written DTO. Without this, a node-consuming op this build doesn't
    // yet cover would round-trip its orphaned annotation as a
    // healthy-looking free anchor — never distinguishable from one the user
    // actually created free-floating.
    let anchor_node_to_dto = |n: crate::document::NodeId| -> Option<NodeRefDto> {
        match n {
            crate::document::NodeId::Object(oid) => obj_to_dense.get(&oid).map(|&id| NodeRefDto {
                kind: "object".to_string(),
                id,
            }),
            crate::document::NodeId::Group(gid) => grp_to_dense.get(&gid).map(|&id| NodeRefDto {
                kind: "group".to_string(),
                id,
            }),
            crate::document::NodeId::Instance(iid) => {
                inst_to_dense.get(&iid).map(|&id| NodeRefDto {
                    kind: "instance".to_string(),
                    id,
                })
            }
        }
    };
    let anchor_to_dto = |a: &Anchor| AnchorDto {
        node: a.node.and_then(anchor_node_to_dto),
        p: [a.point.x, a.point.y, a.point.z],
    };
    let annotation_dtos: Vec<AnnotationDto> = data
        .annotations
        .iter()
        .enumerate()
        .map(|(i, (id, annotation, detached))| {
            let dead_anchor = annotation
                .anchored_nodes()
                .into_iter()
                .any(|n| anchor_node_to_dto(n).is_none());
            AnnotationDto {
                tags: data.annotation_tags.get(i).cloned().unwrap_or_default(),
                sid: sid_for(crate::document::EntityRef::Annotation(*id)),
                ..encode_annotation(
                    i as u32,
                    annotation,
                    *detached || dead_anchor,
                    &anchor_to_dto,
                )
            }
        })
        .collect();

    let root_dtos: Vec<NodeRefDto> = data.roots.iter().map(&node_to_dto).collect();

    let manifest = Manifest {
        format_version: data.format_version,
        consumed: Vec::new(),
        geometry_version: data.geometry_version,
        app: "hew".to_string(),
        app_version: data.app_version.to_string(),
        document_id: data
            .document_id
            .as_ref()
            .map(|id| Some(document_id_text(id))),
        materials: mat_dtos,
        objects: obj_dtos,
        groups: group_dtos,
        components: component_dtos,
        instances: instance_dtos,
        sketches: sketch_dtos,
        roots: root_dtos,
        guides: guide_dtos,
        annotations: annotation_dtos,
        tags: data
            .tag_meta
            .iter()
            .map(|(path, hidden)| TagDto {
                path: path.clone(),
                sid: sid_for(crate::document::EntityRef::Tag(path.clone())),
                attrs: attrs_for(crate::document::EntityRef::Tag(path.clone())),
                hidden: *hidden,
            })
            .collect(),
        attrs: data
            .attrs
            .get(&crate::document::AttrTarget::Document)
            .map(attrs_to_dto)
            .unwrap_or_default(),
        camera: data.camera.map(encode_camera),
        view_style: data.view_style.map(encode_view_style),
        axes: if data.axes == AxesFrame::IDENTITY {
            None
        } else {
            Some(AxesFrameDto {
                origin: [data.axes.origin.x, data.axes.origin.y, data.axes.origin.z],
                x: [data.axes.x.x, data.axes.x.y, data.axes.x.z],
                y: [data.axes.y.x, data.axes.y.y, data.axes.y.z],
            })
        },
        geo: data.geo.as_ref().map(encode_geo),
        section_plane: data.section_plane.map(encode_section_plane),
        scenes: encode_scenes(data),
    };

    BuiltDocument {
        manifest,
        geometry_buffers,
        texture_entries,
    }
}

/// Encode a sketch's internal structure into a SketchDto, assigning dense ids
/// for vertices, edges, and regions in slotmap iteration order.
fn encode_sketch(sk: &Sketch) -> SketchDto {
    let plane = sk.plane();
    let n = plane.normal();
    // offset = n · p for any point p on the plane. Recover via
    // signed_distance(origin) = n·origin - offset = -offset.
    let offset = -plane.signed_distance(Point3::ORIGIN);
    let plane_arr = [n.x, n.y, n.z, offset];

    // Map vertex ids to dense indices.
    let mut vert_to_dense: SecondaryMap<SketchVertexId, u32> = SecondaryMap::new();
    let mut vert_dtos = Vec::new();
    for (vid, v) in sk.vertices() {
        let idx = vert_dtos.len() as u32;
        vert_to_dense.insert(vid, idx);
        vert_dtos.push(SketchVertexDto {
            id: idx,
            p: [v.position.x, v.position.y, v.position.z],
        });
    }

    let mut edge_dtos = Vec::new();
    // Dense curve ids by first appearance in edge slotmap order —
    // deterministic for a deterministically built sketch.
    let mut curve_to_dense: BTreeMap<SketchCurveId, u32> = BTreeMap::new();
    for (_, e) in sk.edges() {
        let eid = edge_dtos.len() as u32;
        let curve = e.curve.map(|c| {
            let next = curve_to_dense.len() as u32;
            *curve_to_dense.entry(c).or_insert(next)
        });
        edge_dtos.push(SketchEdgeDto {
            id: eid,
            from: vert_to_dense[e.from],
            to: vert_to_dense[e.to],
            curve,
        });
    }

    let mut region_dtos = Vec::new();
    for (_, r) in sk.regions() {
        let rid = region_dtos.len() as u32;
        let outer: Vec<u32> = r.outer.iter().map(|v| vert_to_dense[*v]).collect();
        let holes: Vec<Vec<u32>> = r
            .holes
            .iter()
            .map(|h| h.iter().map(|v| vert_to_dense[*v]).collect())
            .collect();
        region_dtos.push(SketchRegionDto {
            id: rid,
            outer,
            holes,
            faceless: r.faceless,
        });
    }

    // Analytic curve definitions (manifest v10+): one sparse entry per
    // referenced chain that has geometry, in ascending dense-id order (the
    // BTreeMap iterates by SketchCurveId, but dense ids were assigned by
    // first appearance, so sort explicitly by the dense id).
    let mut curve_dtos: Vec<SketchCurveDto> = curve_to_dense
        .iter()
        .filter_map(|(&cid, &dense)| {
            // `curve_analytic`, NOT `curve_geom`: the latter is circle-only
            // by contract, and a polygon's center is exactly what this record
            // has to carry across a save/load.
            match sk.curve_analytic(cid) {
                Some(a) => Some(SketchCurveDto {
                    id: dense,
                    center: Some([a.geom.center.x, a.geom.center.y, a.geom.center.z]),
                    radius: Some(a.geom.radius),
                    kind: match a.kind {
                        crate::sketch::SketchCurveKind::Circle => None,
                        crate::sketch::SketchCurveKind::Polygon => {
                            Some(CURVE_KIND_POLYGON.to_string())
                        }
                    },
                }),
                // An analytic-less chain marked smooth (E1, manifest v30).
                None if sk.curve_is_smooth(cid) => Some(SketchCurveDto {
                    id: dense,
                    center: None,
                    radius: None,
                    kind: Some(CURVE_KIND_SMOOTH.to_string()),
                }),
                None => None,
            }
        })
        .collect();
    curve_dtos.sort_by_key(|c| c.id);

    SketchDto {
        id: 0,                  // patched by caller
        sid: None,              // patched by the caller, like `id`
        attrs: BTreeMap::new(), // patched by the caller, like `id`
        plane: plane_arr,
        vertices: vert_dtos,
        edges: edge_dtos,
        regions: region_dtos,
        curves: curve_dtos,
        owner: None,
        owner_object: None, // patched by the caller (`encode_document`), like `id`
        detached: sk.detached(),
        imported: sk.imported(),
        owner_group: None, // patched by the caller, like `owner_object`
        tags: Vec::new(),  // likewise
    }
}

/// Encodes a [`Plane`] as `[nx, ny, nz, offset]` — the same convention
/// `encode_sketch` uses for a sketch plane.
fn encode_plane(plane: &Plane) -> [f64; 4] {
    let n = plane.normal();
    let offset = -plane.signed_distance(Point3::ORIGIN);
    [n.x, n.y, n.z, offset]
}

/// Encodes one [`Annotation`] into an [`AnnotationDto`], routing anchor node
/// references through `node_to_dto` (the same dense-id closure `roots`/
/// `groups` use).
fn encode_annotation(
    id: u32,
    annotation: &Annotation,
    detached: bool,
    anchor_to_dto: &impl Fn(&Anchor) -> AnchorDto,
) -> AnnotationDto {
    let base = AnnotationDto {
        id,
        sid: None,
        kind: String::new(),
        a: AnchorDto {
            node: None,
            p: [0.0; 3],
        },
        b: None,
        offset: None,
        plane: None,
        radial_kind: None,
        curve: None,
        leader_dir: None,
        text: None,
        text_override: None,
        detached,
        tags: Vec::new(),
    };
    match annotation {
        Annotation::LinearDimension {
            a,
            b,
            offset,
            plane,
            text_override,
        } => AnnotationDto {
            kind: ANNOTATION_KIND_LINEAR.to_string(),
            a: anchor_to_dto(a),
            b: Some(anchor_to_dto(b)),
            offset: Some([offset.x, offset.y, offset.z]),
            plane: Some(encode_plane(plane)),
            text_override: text_override.clone(),
            ..base
        },
        Annotation::RadialDimension {
            anchor,
            kind,
            curve,
            leader_dir,
            text_override,
        } => AnnotationDto {
            kind: ANNOTATION_KIND_RADIAL.to_string(),
            a: anchor_to_dto(anchor),
            radial_kind: Some(
                match kind {
                    RadialKind::Radius => RADIAL_KIND_RADIUS,
                    RadialKind::Diameter => RADIAL_KIND_DIAMETER,
                }
                .to_string(),
            ),
            curve: Some(CapturedCurveDto {
                center: [curve.center.x, curve.center.y, curve.center.z],
                radius: curve.radius,
                plane: encode_plane(&curve.plane),
            }),
            leader_dir: Some([leader_dir.x, leader_dir.y, leader_dir.z]),
            text_override: text_override.clone(),
            ..base
        },
        Annotation::LeaderText {
            anchor,
            offset,
            text,
        } => AnnotationDto {
            kind: ANNOTATION_KIND_LEADER.to_string(),
            a: anchor_to_dto(anchor),
            offset: Some([offset.x, offset.y, offset.z]),
            text: Some(text.clone()),
            ..base
        },
    }
}

// ════════════════════════════════════════════════════════════════════════════
// Document load orchestration
// ════════════════════════════════════════════════════════════════════════════

/// One [`Anchor`] as decoded from an [`AnchorDto`]: `node` stays a dense,
/// unresolved [`NodeRefDto`] until `Document::load` maps it to a live
/// [`crate::document::NodeId`] via `resolve_node` (objects/groups/instances
/// must all exist first).
pub(crate) struct RawAnchor {
    pub node: Option<NodeRefDto>,
    pub point: Point3,
}

/// One [`Annotation`] as decoded from an [`AnnotationDto`], with every anchor
/// still carrying a dense, unresolved node reference (see [`RawAnchor`]).
pub(crate) enum RawAnnotation {
    /// See [`Annotation::LinearDimension`].
    Linear {
        a: RawAnchor,
        b: RawAnchor,
        offset: Vec3,
        plane: Plane,
        text_override: Option<String>,
    },
    /// See [`Annotation::RadialDimension`].
    Radial {
        anchor: RawAnchor,
        kind: RadialKind,
        curve: CapturedCurve,
        leader_dir: Vec3,
        text_override: Option<String>,
    },
    /// See [`Annotation::LeaderText`].
    Leader {
        anchor: RawAnchor,
        offset: Vec3,
        text: String,
    },
}

/// Raw data decoded from a `.hew` zip container. `Document::load` inserts
/// materials first (to get live MaterialIds), then calls `Object::decode` for
/// each geometry buffer with the reverse dense→MaterialId closure.
pub(crate) struct DocLoadRaw {
    /// The manifest's declared `format_version` — gates version-specific
    /// load behavior (the pre-v11 retroactive consumption).
    pub format_version: u32,
    /// The document's id (manifest v29+; `None` for older files or a
    /// document never given one). Shape-validated by decode.
    pub document_id: Option<[u8; 16]>,
    pub materials: Vec<Material>,
    pub geom_buffers: Vec<Vec<u8>>,
    /// base_material dense id for each object (None = no base material).
    pub obj_base_materials: Vec<Option<u32>>,
    /// Each object's blend records (manifest v31+), parallel to
    /// `geom_buffers`; empty for an object with none or a pre-v31 file.
    pub obj_blends: Vec<Vec<BlendRecordDto>>,
    pub groups: Vec<Vec<NodeRefDto>>,
    /// v15+: full member NodeRefs per definition (validated shapes; a
    /// pre-v15 file's bare-int members arrive here as object refs — the
    /// only member kind that existed).
    pub components: Vec<Vec<NodeRefDto>>,
    pub instances: Vec<(u32, Transform)>,
    /// v15+ (nested components): per-GROUP owning definition dense id
    /// (parallel to `groups`), `None` = world.
    pub group_owners: Vec<Option<u32>>,
    /// v15+ (nested components): per-INSTANCE owning definition dense id
    /// (parallel to `instances`), `None` = world.
    pub instance_owners: Vec<Option<u32>>,
    pub sketches: Vec<Sketch>,
    /// Each sketch's `SketchOwner` (manifest v13+): the dense component id it
    /// belongs to, or `None` for world-owned — parallel to `sketches`, in the
    /// same dense sketch-id order. All `None` for pre-v13 files.
    pub sketch_owner: Vec<Option<u32>>,
    /// Each sketch's object owner (manifest v17+): the dense object id, or
    /// `None` — parallel to `sketches`. All `None` for pre-v17 files.
    pub sketch_owner_object: Vec<Option<u32>>,
    /// Each sketch's group dense id (manifest v19+), parallel to `sketches`.
    pub sketch_owner_group: Vec<Option<u32>>,
    /// Each sketch's tag paths (manifest v20+), parallel to `sketches`;
    /// empty for none.
    pub sketch_tags: Vec<Vec<Vec<String>>>,
    /// Construction guides (manifest v4+), in manifest dense-id order.
    pub guides: Vec<Guide>,
    /// Each guide's tag paths (manifest v21+), parallel to `guides`; empty
    /// for none.
    pub guide_tags: Vec<Vec<Vec<String>>>,
    /// Each guide's dash (manifest v24+), parallel to `guides`.
    pub guide_dashes: Vec<crate::guide::GuideDash>,
    /// Annotations (manifest v13+), in manifest dense-id order, with
    /// `detached`. Anchor node references stay dense (`RawAnchor::node`,
    /// unresolved) until `Document::load` maps them to live ids — the same
    /// two-phase resolution `groups`/`roots` already use via `resolve_node`.
    pub annotations: Vec<(RawAnnotation, bool)>,
    /// Each annotation's tag paths, parallel to `annotations`.
    pub annotation_tags: Vec<Vec<Vec<String>>>,
    /// Pre-v11 stored consumed pairs (dense sketch id, dense region id),
    /// for the loader's one-time retroactive consumption. Empty for v11+.
    pub consumed: Vec<[u32; 2]>,
    /// For each object dense id: is it a definition member? (and which component dense id)
    /// Optional display name per object/group/component/instance, in dense order
    /// (manifest v2+; all `None` for v1 files).
    pub obj_names: Vec<Option<String>>,
    pub group_names: Vec<Option<String>>,
    pub component_names: Vec<Option<String>>,
    pub instance_names: Vec<Option<String>>,
    /// Each instance's own material (manifest v27+), a dense material id,
    /// in dense order; `None` for none (and for every older file).
    pub instance_materials: Vec<Option<u32>>,
    /// Tag lists per object/group/instance, in dense order (manifest v3+; empty
    /// for v1/v2 files — `#[serde(default)]` fills them in).
    pub obj_tags: Vec<Vec<Vec<String>>>,
    pub group_tags: Vec<Vec<Vec<String>>>,
    pub instance_tags: Vec<Vec<Vec<String>>>,
    /// Tag metadata registry (manifest v5+; empty for v1–v4 files).
    pub tag_meta: Vec<(Vec<String>, bool)>,
    /// USER-hidden flags per object/group/instance dense id (manifest v6+;
    /// all false for older files).
    pub obj_hidden: Vec<bool>,
    /// Imported flags per object dense id (manifest v32+; all false for
    /// older files).
    pub obj_imported: Vec<bool>,
    /// Lock flags per object, group and component dense id (manifest
    /// v33+; all false for older files).
    pub obj_locked: Vec<bool>,
    pub group_locked: Vec<bool>,
    pub component_locked: Vec<bool>,
    pub group_hidden: Vec<bool>,
    pub instance_hidden: Vec<bool>,
    /// The working camera view at last save (manifest v13+; `None` for
    /// older files or a v13+ document that never saved one).
    pub camera: Option<CameraState>,
    /// How the document asks to be shown (manifest v19+; `None` for older
    /// files or Hew's own look).
    pub view_style: Option<crate::style::ViewStyle>,
    /// Movable drawing axes (manifest v13+; [`AxesFrame::IDENTITY`] for
    /// older files or a v13+ file that never moved them).
    pub axes: AxesFrame,
    /// The coordinate reference system (manifest v25+; `None` for older
    /// files or a model with no place on a map).
    pub geo: Option<crate::geo::GeoReference>,
    /// Per-entity stable ids (manifest v14+, docs/agents/HEW_API.md §5.1), each
    /// vector parallel to its entity collection in dense order; tag sids
    /// parallel to `tag_meta`. ALL EMPTY for pre-v14 files (the loader
    /// mints dense-order ids instead); at v14+ decode has already enforced
    /// presence and global uniqueness.
    pub material_sids: Vec<u64>,
    pub obj_sids: Vec<u64>,
    pub group_sids: Vec<u64>,
    pub component_sids: Vec<u64>,
    pub instance_sids: Vec<u64>,
    pub sketch_sids: Vec<u64>,
    pub guide_sids: Vec<u64>,
    pub tag_sids: Vec<u64>,
    /// Annotation sids (manifest v19+), parallel to `annotations`.
    pub annotation_sids: Vec<u64>,
    /// Attribute dictionaries (manifest v14+), parallel to each entity
    /// collection in dense order (empty dict = none stored), plus the
    /// document's own. All empty for pre-v14 files.
    pub material_attrs: Vec<crate::attr::AttrDict>,
    pub obj_attrs: Vec<crate::attr::AttrDict>,
    pub group_attrs: Vec<crate::attr::AttrDict>,
    pub component_attrs: Vec<crate::attr::AttrDict>,
    pub instance_attrs: Vec<crate::attr::AttrDict>,
    pub sketch_attrs: Vec<crate::attr::AttrDict>,
    pub guide_attrs: Vec<crate::attr::AttrDict>,
    pub tag_attrs: Vec<crate::attr::AttrDict>,
    pub doc_attrs: crate::attr::AttrDict,
    /// The section plane (manifest v16+; `None` for older files or none
    /// placed). Shape-validated by decode; unit normal, finite.
    pub section_plane: Option<crate::scenes::SectionPlaneState>,
    /// Saved views (manifest v16+), shape-validated by decode. Reference
    /// validation (hidden sids name live entities, unique names/sids)
    /// happens in `Document::load`, which owns the restored sid table.
    pub scenes: Vec<crate::scenes::Scene>,
    /// What a container-34 manifest carries (D7 to D9, D14); `None` below
    /// 34. `Document::load` adds each object's geometry blocks to it and
    /// installs it as the document's carry table.
    pub carry: Option<crate::carry::CarryLoad>,
}

/// Why `bytes` did not open as a zip: [`LoadError::Incomplete`] when they
/// start with a zip entry header (a container whose end is missing), else
/// [`LoadError::NotAContainer`].
fn container_error(bytes: &[u8]) -> LoadError {
    if bytes.starts_with(b"PK\x03\x04") {
        LoadError::Incomplete
    } else {
        LoadError::NotAContainer
    }
}

pub(crate) fn decode_document_raw(bytes: &[u8]) -> Result<DocLoadRaw, LoadError> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| container_error(bytes))?;

    // Read manifest.
    let manifest_bytes = zip_read_entry(&mut zip, "manifest.json")?;
    // The container is peeked before the manifest is parsed (D6): 0 is
    // invalid, anything above MANIFEST_MAX_READ is refused naming the
    // file's `needs_hew`. Older versions (e.g. v1 without node names) still
    // load — the missing fields default to `None`. Container 34 also
    // yields what it carries (D7 to D9).
    let (manifest, mut carry) = crate::carry::parse_manifest(&manifest_bytes)?;
    // Claimed zip entries (D8): every entry the manifest does not name
    // whose path starts with a claimed prefix.
    if let Some(carry) = carry.as_mut() {
        let mut named: std::collections::BTreeSet<String> = manifest
            .objects
            .iter()
            .map(|o| o.geometry.clone())
            .collect();
        for m in &manifest.materials {
            named.extend(m.texture.as_ref().map(|t| t.asset.clone()));
            if let Some(p) = &m.pbr {
                for map in [
                    &p.metallic_map,
                    &p.roughness_map,
                    &p.normal_map,
                    &p.occlusion_map,
                ]
                .into_iter()
                .flatten()
                {
                    named.insert(map.asset.clone());
                }
            }
        }
        carry.collect_zip_entries(&mut zip, &named)?;
    }

    // The document id (manifest v29+): a smuggled one below its version is
    // rejected like every other gated field, and a present one must be
    // UUID text exactly as the writer emits it.
    let document_id = match &manifest.document_id {
        None => None,
        Some(_) if manifest.format_version < DOCUMENT_ID_MIN_VERSION => {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "a v{} manifest must not carry document_id (introduced at v{})",
                    manifest.format_version, DOCUMENT_ID_MIN_VERSION
                ),
            });
        }
        Some(None) => {
            return Err(LoadError::MalformedManifest {
                what: "document_id is not a UUID".to_string(),
            });
        }
        Some(Some(text)) => {
            Some(
                parse_document_id(text).ok_or_else(|| LoadError::MalformedManifest {
                    what: "document_id is not a UUID".to_string(),
                })?,
            )
        }
    };

    let obj_count = manifest.objects.len();
    let mat_count = materials_count_validate(&manifest)?;

    // Rebuild materials (with texture image bytes).
    let mut materials: Vec<Material> = Vec::with_capacity(mat_count);
    for mat_dto in &manifest.materials {
        let texture = if let Some(tex_dto) = &mat_dto.texture {
            let image = zip_read_entry(&mut zip, &tex_dto.asset)?;
            let format = match tex_dto.format.as_str() {
                "png" => ImageFormat::Png,
                "jpg" | "jpeg" => ImageFormat::Jpeg,
                _ => {
                    return Err(LoadError::MalformedManifest {
                        what: format!("unknown texture format '{}'", tex_dto.format),
                    });
                }
            };
            Some(Texture {
                image,
                format,
                world_size: tex_dto.world_size,
            })
        } else {
            None
        };
        let pbr = match &mat_dto.pbr {
            Some(dto) => {
                if manifest.format_version < PBR_MIN_VERSION {
                    return Err(LoadError::MalformedManifest {
                        what: format!(
                            "material '{}' carries pbr in a v{} manifest (introduced at v{})",
                            mat_dto.name, manifest.format_version, PBR_MIN_VERSION
                        ),
                    });
                }
                Some(decode_pbr(dto, |path| zip_read_entry(&mut zip, path))?)
            }
            None => None,
        };
        let c = mat_dto.color;
        materials.push(Material {
            name: mat_dto.name.clone(),
            color: crate::material::Rgba8::rgba(c[0], c[1], c[2], c[3]),
            texture,
            pbr,
        });
    }

    // Read geometry buffers.
    let mut geom_buffers: Vec<Vec<u8>> = Vec::with_capacity(obj_count);
    let mut obj_base_materials: Vec<Option<u32>> = Vec::with_capacity(obj_count);
    let mut obj_names: Vec<Option<String>> = Vec::with_capacity(obj_count);
    let mut obj_blends: Vec<Vec<BlendRecordDto>> = Vec::with_capacity(obj_count);
    for obj_dto in &manifest.objects {
        let buf = zip_read_entry(&mut zip, &obj_dto.geometry)?;
        geom_buffers.push(buf);
        obj_base_materials.push(obj_dto.base_material);
        obj_names.push(obj_dto.name.clone());
        // Blend records (manifest v31+): version-gated like every sibling
        // field, and checked for shape here; whether a record still fits
        // its geometry is decided when it is used, never at load.
        if !obj_dto.blends.is_empty() && manifest.format_version < BLEND_RECORDS_MIN_VERSION {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "object {} carries blend records in a v{} manifest (introduced at v{})",
                    obj_dto.id, manifest.format_version, BLEND_RECORDS_MIN_VERSION
                ),
            });
        }
        let mut ids = std::collections::BTreeSet::new();
        for rec in &obj_dto.blends {
            check_blend_record_dto(obj_dto.id, rec, mat_count)?;
            if !ids.insert(rec.id) {
                return Err(LoadError::MalformedManifest {
                    what: format!("object {} blend {}: duplicate blend id", obj_dto.id, rec.id),
                });
            }
        }
        obj_blends.push(obj_dto.blends.clone());
    }

    // Decode sketches.
    let mut sketches: Vec<Sketch> = Vec::with_capacity(manifest.sketches.len());
    for sk_dto in &manifest.sketches {
        let sk = decode_sketch(sk_dto, mat_count, manifest.format_version)?;
        sketches.push(sk);
    }
    // `SketchOwner` (manifest v13+; absent/`None` in older files → world).
    let sketch_owner: Vec<Option<u32>> = manifest.sketches.iter().map(|s| s.owner).collect();
    // Object owner (manifest v17+; absent/`None` in older files).
    let sketch_owner_object: Vec<Option<u32>> =
        manifest.sketches.iter().map(|s| s.owner_object).collect();
    let sketch_owner_group: Vec<Option<u32>> =
        manifest.sketches.iter().map(|s| s.owner_group).collect();
    // Sketch tags (manifest v20+; gated and checked in
    // `validate_manifest_references`).
    let sketch_tags: Vec<Vec<Vec<String>>> =
        manifest.sketches.iter().map(|s| s.tags.clone()).collect();

    // Decode guides (manifest v4+; absent in v1-v3 files → empty).
    let mut guides: Vec<Guide> = Vec::with_capacity(manifest.guides.len());
    let mut guide_tags: Vec<Vec<Vec<String>>> = Vec::with_capacity(manifest.guides.len());
    let mut guide_dashes: Vec<crate::guide::GuideDash> = Vec::with_capacity(manifest.guides.len());
    for guide_dto in &manifest.guides {
        // A guide's dash (manifest v24+): version-gated, line-only.
        if guide_dto.dash.is_some() {
            if manifest.format_version < GUIDE_DASH_MIN_VERSION {
                return Err(LoadError::MalformedManifest {
                    what: format!(
                        "guide {} carries a dash in a v{} manifest (introduced at v{})",
                        guide_dto.id, manifest.format_version, GUIDE_DASH_MIN_VERSION
                    ),
                });
            }
            if guide_dto.kind != "line" {
                return Err(LoadError::MalformedManifest {
                    what: format!("guide {} is not a line but carries a dash", guide_dto.id),
                });
            }
        }
        guide_dashes.push(
            guide_dto
                .dash
                .map_or_else(crate::guide::GuideDash::default, crate::guide::GuideDash),
        );
        // A guide's stretch (manifest v22+): version-gated like its tags.
        if (guide_dto.from.is_some() || guide_dto.to.is_some())
            && manifest.format_version < GUIDE_SPAN_MIN_VERSION
        {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "guide {} carries a stretch in a v{} manifest (introduced at v{})",
                    guide_dto.id, manifest.format_version, GUIDE_SPAN_MIN_VERSION
                ),
            });
        }
        guides.push(decode_guide(guide_dto)?);
        // Guide tags (manifest v21+): version-gated like a sketch's, and a
        // path or segment that is empty names nothing.
        if !guide_dto.tags.is_empty() && manifest.format_version < GUIDE_TAGS_MIN_VERSION {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "guide {} carries tags in a v{} manifest (introduced at v{})",
                    guide_dto.id, manifest.format_version, GUIDE_TAGS_MIN_VERSION
                ),
            });
        }
        if guide_dto
            .tags
            .iter()
            .any(|t| t.is_empty() || t.iter().any(|seg| seg.is_empty()))
        {
            return Err(LoadError::MalformedManifest {
                what: format!("guide {} has an empty tag path", guide_dto.id),
            });
        }
        guide_tags.push(guide_dto.tags.clone());
    }

    // Decode annotations (manifest v13+; absent in v1-v12 files → empty).
    // Anchor node refs stay dense/unresolved (`RawAnchor`) — validated for
    // range below, resolved to live ids by `Document::load`.
    //
    // Presence is version-gated, not merely field-optional: a file
    // declaring an older version has no business carrying this field at
    // all (a smuggled/hand-edited `annotations` array under a stale
    // declared version), and silently loading it would be exactly the kind
    // of un-attributable state this format's version gates exist to
    // prevent — same posture as `MANIFEST_CLAIMS_RETIRED_VERSION` rejecting
    // a `consumed` list on a too-NEW declared version, just the mirror
    // case: a field rejected on a too-OLD one.
    if manifest.format_version < ANNOTATIONS_MANIFEST_VERSION && !manifest.annotations.is_empty() {
        return Err(LoadError::MalformedManifest {
            what: format!(
                "a v{} manifest must not carry annotations (introduced at v{})",
                manifest.format_version, ANNOTATIONS_MANIFEST_VERSION
            ),
        });
    }
    let mut annotations: Vec<(RawAnnotation, bool)> =
        Vec::with_capacity(manifest.annotations.len());
    let mut annotation_tags: Vec<Vec<Vec<String>>> = Vec::with_capacity(manifest.annotations.len());
    for annotation_dto in &manifest.annotations {
        annotations.push(decode_annotation(annotation_dto)?);
        if !annotation_dto.tags.is_empty() && manifest.format_version < ANNOTATION_TAGS_MIN_VERSION
        {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "a v{} manifest must not carry annotation tags (introduced at v{})",
                    manifest.format_version, ANNOTATION_TAGS_MIN_VERSION
                ),
            });
        }
        if annotation_dto
            .tags
            .iter()
            .any(|t| t.is_empty() || t.iter().any(|seg| seg.is_empty()))
        {
            return Err(LoadError::MalformedManifest {
                what: format!("annotation {} has an empty tag path", annotation_dto.id),
            });
        }
        annotation_tags.push(annotation_dto.tags.clone());
    }

    // Validate manifest references.
    validate_manifest_references(&manifest, obj_count, mat_count)?;
    let axes = decode_axes(&manifest)?;
    let geo = manifest.geo.as_ref().map(decode_geo).transpose()?;

    // Decode the camera block (manifest v13+; already confirmed absent for
    // older declared versions by `validate_manifest_references`).
    let camera = manifest
        .camera
        .as_ref()
        .map(|c| decode_camera(c, manifest.format_version))
        .transpose()?;
    // The view style (manifest v19+): the version gate ran in
    // `validate_manifest_references`; the shape is three colors and a flag.
    let view_style = manifest.view_style.as_ref().map(decode_view_style);

    // Section plane + Scenes (manifest v16+; docs/design/scenes.md). The
    // version gate ran in `validate_manifest_references`; shapes decode here,
    // references resolve in `Document::load`.
    let section_plane = manifest
        .section_plane
        .as_ref()
        .map(decode_section_plane)
        .transpose()?;
    let scenes = manifest
        .scenes
        .iter()
        .map(|dto| decode_scene(dto, manifest.format_version))
        .collect::<Result<Vec<_>, _>>()?;

    // Normalize member shapes against the DECLARED version (nested-
    // components, v15): pre-v15 files carry bare object ids (the only
    // member kind that existed) — a NodeRef there is a smuggled field.
    // v15+ files carry NodeRefs only — a bare int is a nonconforming
    // writer's output. Reject-not-repair in both directions.
    let nested_legal = manifest.format_version >= NESTED_MEMBERS_MIN_VERSION;
    let mut component_members: Vec<Vec<NodeRefDto>> = Vec::with_capacity(manifest.components.len());
    for comp in &manifest.components {
        let mut refs = Vec::with_capacity(comp.members.len());
        for m in &comp.members {
            match m {
                MemberDto::Legacy(oid) => {
                    if nested_legal {
                        return Err(LoadError::MalformedManifest {
                            what: format!(
                                "component {} carries a bare-integer member at format v{} (v15+ members are NodeRefs)",
                                comp.id, manifest.format_version
                            ),
                        });
                    }
                    refs.push(NodeRefDto {
                        kind: "object".to_string(),
                        id: *oid,
                    });
                }
                MemberDto::Node(node) => {
                    if !nested_legal {
                        return Err(LoadError::MalformedManifest {
                            what: format!(
                                "component {} carries a NodeRef member but declares format v{} (introduced at v15)",
                                comp.id, manifest.format_version
                            ),
                        });
                    }
                    refs.push(NodeRefDto {
                        kind: node.kind.clone(),
                        id: node.id,
                    });
                }
            }
        }
        component_members.push(refs);
    }
    // Owner fields are v15-gated the same way.
    if !nested_legal {
        if let Some(g) = manifest.groups.iter().find(|g| g.owner.is_some()) {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "group {} carries an owner field but declares format v{} (introduced at v15)",
                    g.id, manifest.format_version
                ),
            });
        }
        if let Some(i) = manifest.instances.iter().find(|i| i.owner.is_some()) {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "instance {} carries an owner field but declares format v{} (introduced at v15)",
                    i.id, manifest.format_version
                ),
            });
        }
    }

    if manifest.format_version < LOCKED_MIN_VERSION {
        let locked = manifest
            .objects
            .iter()
            .find(|o| o.locked)
            .map(|o| format!("object {}", o.id))
            .or_else(|| {
                manifest
                    .groups
                    .iter()
                    .find(|g| g.locked)
                    .map(|g| format!("group {}", g.id))
            })
            .or_else(|| {
                manifest
                    .components
                    .iter()
                    .find(|c| c.locked)
                    .map(|c| format!("component {}", c.id))
            });
        if let Some(what) = locked {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "{what} is locked in a v{} manifest (introduced at v{})",
                    manifest.format_version, LOCKED_MIN_VERSION
                ),
            });
        }
    }

    if manifest.format_version < IMPORTED_MIN_VERSION
        && let Some(o) = manifest.objects.iter().find(|o| o.imported)
    {
        return Err(LoadError::MalformedManifest {
            what: format!(
                "object {} is imported in a v{} manifest (introduced at v{})",
                o.id, manifest.format_version, IMPORTED_MIN_VERSION
            ),
        });
    }

    let group_names = manifest.groups.iter().map(|g| g.name.clone()).collect();
    let component_names = manifest.components.iter().map(|c| c.name.clone()).collect();
    let instance_names = manifest.instances.iter().map(|i| i.name.clone()).collect();
    // Instance materials (v27+): gated like every sibling field.
    if manifest.format_version < INSTANCE_MATERIAL_MIN_VERSION
        && let Some(i) = manifest.instances.iter().find(|i| i.material.is_some())
    {
        return Err(LoadError::MalformedManifest {
            what: format!(
                "instance {} carries a material but declares format v{} (introduced at v{INSTANCE_MATERIAL_MIN_VERSION})",
                i.id, manifest.format_version
            ),
        });
    }
    let instance_materials = manifest.instances.iter().map(|i| i.material).collect();
    let obj_tags: Vec<Vec<Vec<String>>> = manifest.objects.iter().map(|o| o.tags.clone()).collect();
    let group_tags: Vec<Vec<Vec<String>>> =
        manifest.groups.iter().map(|g| g.tags.clone()).collect();
    let instance_tags: Vec<Vec<Vec<String>>> =
        manifest.instances.iter().map(|i| i.tags.clone()).collect();

    // Stable ids (manifest v14+, docs/agents/HEW_API.md §5.1) are version-gated
    // both ways: smuggled below SID_MIN_VERSION is rejected exactly like a
    // smuggled sketch owner, and at v14+ every entity must carry a globally
    // unique sid — absence or a duplicate is a malformed manifest, never
    // silently re-minted (reject-not-repair).
    let mut seen_sids: BTreeMap<u64, String> = BTreeMap::new();
    let mut take_sid =
        |kind: &str, dense: usize, sid: Option<u64>| -> Result<Option<u64>, LoadError> {
            match sid {
                Some(_) if manifest.format_version < SID_MIN_VERSION => {
                    Err(LoadError::MalformedManifest {
                        what: format!(
                            "{kind} {dense} carries a sid in a v{} manifest (introduced at v{})",
                            manifest.format_version, SID_MIN_VERSION
                        ),
                    })
                }
                None if manifest.format_version >= SID_MIN_VERSION => {
                    Err(LoadError::MalformedManifest {
                        what: format!(
                            "{kind} {dense} is missing its sid (required at v{}+)",
                            SID_MIN_VERSION
                        ),
                    })
                }
                Some(s) => {
                    if let Some(prev) = seen_sids.insert(s, format!("{kind} {dense}")) {
                        return Err(LoadError::MalformedManifest {
                            what: format!("duplicate sid {s} ({prev} and {kind} {dense})"),
                        });
                    }
                    Ok(Some(s))
                }
                None => Ok(None),
            }
        };
    let mut material_sids = Vec::new();
    for (i, m) in manifest.materials.iter().enumerate() {
        material_sids.extend(take_sid("material", i, m.sid)?);
    }
    let mut obj_sids = Vec::new();
    for (i, o) in manifest.objects.iter().enumerate() {
        obj_sids.extend(take_sid("object", i, o.sid)?);
    }
    let mut group_sids = Vec::new();
    for (i, g) in manifest.groups.iter().enumerate() {
        group_sids.extend(take_sid("group", i, g.sid)?);
    }
    let mut component_sids = Vec::new();
    for (i, c) in manifest.components.iter().enumerate() {
        component_sids.extend(take_sid("component", i, c.sid)?);
    }
    let mut instance_sids = Vec::new();
    for (i, inst) in manifest.instances.iter().enumerate() {
        instance_sids.extend(take_sid("instance", i, inst.sid)?);
    }
    let mut sketch_sids = Vec::new();
    for (i, sk) in manifest.sketches.iter().enumerate() {
        sketch_sids.extend(take_sid("sketch", i, sk.sid)?);
    }
    let mut guide_sids = Vec::new();
    for (i, g) in manifest.guides.iter().enumerate() {
        guide_sids.extend(take_sid("guide", i, g.sid)?);
    }
    // The tag registry is keyed by path (HEW_FILE_FORMAT.md §4.10): a
    // duplicate path is structurally invalid — loading it last-wins would
    // silently drop one entry's identity and merge two dictionaries — and
    // at v14+ an empty path would consume a stable id nothing can ever
    // address. Reject, never repair.
    {
        let mut seen_paths: std::collections::BTreeSet<&Vec<String>> =
            std::collections::BTreeSet::new();
        for (i, t) in manifest.tags.iter().enumerate() {
            if !seen_paths.insert(&t.path) {
                return Err(LoadError::MalformedManifest {
                    what: format!("duplicate tag path at tags[{i}]: {:?}", t.path),
                });
            }
            if t.path.is_empty() && manifest.format_version >= SID_MIN_VERSION {
                return Err(LoadError::MalformedManifest {
                    what: format!("empty tag path at tags[{i}] (invalid at v14+)"),
                });
            }
        }
    }
    let mut tag_sids = Vec::new();
    for (i, t) in manifest.tags.iter().enumerate() {
        tag_sids.extend(take_sid("tag", i, t.sid)?);
    }
    // Annotations joined the stable-id table at v19 (HEW_FILE_FORMAT.md
    // §4.8): the same both-ways gate as every other kind, at its own
    // version.
    let mut annotation_sids = Vec::new();
    for (i, a) in manifest.annotations.iter().enumerate() {
        match a.sid {
            Some(_) if manifest.format_version < VIEW_MIN_VERSION => {
                return Err(LoadError::MalformedManifest {
                    what: format!(
                        "annotation {i} carries a sid in a v{} manifest (introduced at v{VIEW_MIN_VERSION})",
                        manifest.format_version
                    ),
                });
            }
            None if manifest.format_version >= VIEW_MIN_VERSION => {
                return Err(LoadError::MalformedManifest {
                    what: format!(
                        "annotation {i} is missing its sid (required at v{VIEW_MIN_VERSION}+)"
                    ),
                });
            }
            Some(sid) => {
                if let Some(other) = seen_sids.insert(sid, format!("annotation {i}")) {
                    return Err(LoadError::MalformedManifest {
                        what: format!("duplicate sid {sid} on annotation {i} and {other}"),
                    });
                }
                annotation_sids.push(sid);
            }
            None => {}
        }
    }
    // An opaque guide or annotation entry's sid counts toward the
    // duplicate check like any other (D8).
    if let Some(carry) = &carry {
        for &sid in carry.opaque_sids() {
            if let Some(other) = seen_sids.insert(sid, "an opaque entry".to_string()) {
                return Err(LoadError::MalformedManifest {
                    what: format!("duplicate sid {sid} on an opaque entry and {other}"),
                });
            }
        }
    }

    // Attribute dictionaries (manifest v14+, docs/agents/HEW_API.md §8):
    // smuggled below ATTRS_MIN_VERSION is rejected like every other
    // version-gated field; at v14+ they are optional, validated to the
    // same rules the live mutation path enforces.
    let take_attrs =
        |kind: &str, dense: usize, dto: &AttrsDto| -> Result<crate::attr::AttrDict, LoadError> {
            if dto.is_empty() {
                return Ok(crate::attr::AttrDict::new());
            }
            if manifest.format_version < ATTRS_MIN_VERSION {
                return Err(LoadError::MalformedManifest {
                    what: format!(
                        "{kind} {dense} carries attrs in a v{} manifest (introduced at v{})",
                        manifest.format_version, ATTRS_MIN_VERSION
                    ),
                });
            }
            attrs_from_dto(dto, &format!("{kind} {dense}"))
        };
    let mut material_attrs = Vec::new();
    for (i, m) in manifest.materials.iter().enumerate() {
        material_attrs.push(take_attrs("material", i, &m.attrs)?);
    }
    let mut obj_attrs = Vec::new();
    for (i, o) in manifest.objects.iter().enumerate() {
        obj_attrs.push(take_attrs("object", i, &o.attrs)?);
    }
    let mut group_attrs = Vec::new();
    for (i, g) in manifest.groups.iter().enumerate() {
        group_attrs.push(take_attrs("group", i, &g.attrs)?);
    }
    let mut component_attrs = Vec::new();
    for (i, c) in manifest.components.iter().enumerate() {
        component_attrs.push(take_attrs("component", i, &c.attrs)?);
    }
    let mut instance_attrs = Vec::new();
    for (i, inst) in manifest.instances.iter().enumerate() {
        instance_attrs.push(take_attrs("instance", i, &inst.attrs)?);
    }
    let mut sketch_attrs = Vec::new();
    for (i, sk) in manifest.sketches.iter().enumerate() {
        sketch_attrs.push(take_attrs("sketch", i, &sk.attrs)?);
    }
    let mut guide_attrs = Vec::new();
    for (i, g) in manifest.guides.iter().enumerate() {
        guide_attrs.push(take_attrs("guide", i, &g.attrs)?);
    }
    let mut tag_attrs = Vec::new();
    for (i, t) in manifest.tags.iter().enumerate() {
        tag_attrs.push(take_attrs("tag", i, &t.attrs)?);
    }
    let doc_attrs = take_attrs("document", 0, &manifest.attrs)?;

    Ok(DocLoadRaw {
        obj_blends,
        format_version: manifest.format_version,
        document_id,
        materials,
        geom_buffers,
        obj_base_materials,
        groups: manifest.groups.iter().map(|g| g.members.clone()).collect(),
        components: component_members,
        instances: manifest
            .instances
            .iter()
            .map(|i| (i.def, Transform::from_affine(&i.pose)))
            .collect(),
        group_owners: manifest.groups.iter().map(|g| g.owner).collect(),
        instance_owners: manifest.instances.iter().map(|i| i.owner).collect(),
        sketches,
        sketch_owner,
        sketch_owner_object,
        sketch_owner_group,
        sketch_tags,
        guides,
        guide_tags,
        guide_dashes,
        annotations,
        annotation_tags,
        consumed: manifest.consumed.clone(),
        obj_names,
        group_names,
        component_names,
        instance_names,
        instance_materials,
        obj_tags,
        group_tags,
        instance_tags,
        tag_meta: manifest
            .tags
            .iter()
            .map(|t| (t.path.clone(), t.hidden))
            .collect(),
        obj_hidden: manifest.objects.iter().map(|o| o.hidden).collect(),
        obj_imported: manifest.objects.iter().map(|o| o.imported).collect(),
        obj_locked: manifest.objects.iter().map(|o| o.locked).collect(),
        group_locked: manifest.groups.iter().map(|g| g.locked).collect(),
        component_locked: manifest.components.iter().map(|c| c.locked).collect(),
        group_hidden: manifest.groups.iter().map(|g| g.hidden).collect(),
        instance_hidden: manifest.instances.iter().map(|i| i.hidden).collect(),
        camera,
        view_style,
        axes,
        geo,
        material_sids,
        obj_sids,
        group_sids,
        component_sids,
        instance_sids,
        sketch_sids,
        guide_sids,
        tag_sids,
        annotation_sids,
        material_attrs,
        obj_attrs,
        group_attrs,
        component_attrs,
        instance_attrs,
        sketch_attrs,
        guide_attrs,
        tag_attrs,
        doc_attrs,
        section_plane,
        scenes,
        carry,
    })
}

/// Validate all cross-references in the manifest.
fn validate_manifest_references(
    manifest: &Manifest,
    obj_count: usize,
    mat_count: usize,
) -> Result<(), LoadError> {
    for grp in &manifest.groups {
        for m in &grp.members {
            match m.kind.as_str() {
                "object" => {
                    if m.id as usize >= obj_count {
                        return Err(LoadError::DanglingReference {
                            what: format!(
                                "group {} member object id {} out of range",
                                grp.id, m.id
                            ),
                        });
                    }
                }
                "group" => {
                    if m.id as usize >= manifest.groups.len() {
                        return Err(LoadError::DanglingReference {
                            what: format!("group {} member group id {} out of range", grp.id, m.id),
                        });
                    }
                }
                "instance" => {
                    if m.id as usize >= manifest.instances.len() {
                        return Err(LoadError::DanglingReference {
                            what: format!(
                                "group {} member instance id {} out of range",
                                grp.id, m.id
                            ),
                        });
                    }
                }
                _ => {
                    return Err(LoadError::MalformedManifest {
                        what: format!("unknown node kind '{}'", m.kind),
                    });
                }
            }
        }
    }

    for (ci, comp) in manifest.components.iter().enumerate() {
        for m in &comp.members {
            let (kind, id) = match m {
                MemberDto::Legacy(oid) => ("object", *oid),
                MemberDto::Node(n) => (n.kind.as_str(), n.id),
            };
            let (bound, what) = match kind {
                "object" => (obj_count, "object"),
                "group" => (manifest.groups.len(), "group"),
                "instance" => (manifest.instances.len(), "instance"),
                other => {
                    return Err(LoadError::MalformedManifest {
                        what: format!("component {} member has unknown kind '{other}'", comp.id),
                    });
                }
            };
            if id as usize >= bound {
                return Err(LoadError::DanglingReference {
                    what: format!("component {} member {what} id {id} out of range", comp.id),
                });
            }
            // Forward consistency: a DIRECT group/instance member must
            // declare this very definition as owner. (Nodes nested BELOW a
            // member group derive their ownership from tree position — the
            // loader validates those against the declared owners after the
            // real structures exist.)
            let declared = match kind {
                "group" => Some(manifest.groups[id as usize].owner),
                "instance" => Some(manifest.instances[id as usize].owner),
                _ => None,
            };
            if let Some(owner) = declared
                && owner != Some(ci as u32)
            {
                return Err(LoadError::MalformedManifest {
                    what: format!(
                        "component {} lists member {what} {id} whose owner disagrees",
                        comp.id
                    ),
                });
            }
        }
    }
    for inst in &manifest.instances {
        if inst.def as usize >= manifest.components.len() {
            return Err(LoadError::DanglingReference {
                what: format!("instance {} def id {} out of range", inst.id, inst.def),
            });
        }
    }

    // `SketchOwner` is VERSION-gated, not presence-gated, exactly like the
    // pre-v11 `consumed` claims list above: it is meaningful only in a
    // manifest declaring format v13+. A file declaring an older version that
    // still carries an `owner` field is malformed for its own declared
    // version (hand-edited or a broken writer) — a smuggled owner would
    // otherwise be silently honored, attaching a sketch to a definition no
    // pre-v13 writer could ever have produced.
    for sk in &manifest.sketches {
        if sk.owner.is_some() && manifest.format_version < SKETCH_OWNER_MIN_VERSION {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "sketch {} carries an owner in a v{} manifest (introduced at v{})",
                    sk.id, manifest.format_version, SKETCH_OWNER_MIN_VERSION
                ),
            });
        }
        if let Some(owner) = sk.owner
            && owner as usize >= manifest.components.len()
        {
            return Err(LoadError::DanglingReference {
                what: format!("sketch {} owner component id {} out of range", sk.id, owner),
            });
        }
        if sk.owner_object.is_some() && manifest.format_version < OBJECT_SKETCH_OWNER_MIN_VERSION {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "sketch {} carries an owner_object in a v{} manifest (introduced at v{})",
                    sk.id, manifest.format_version, OBJECT_SKETCH_OWNER_MIN_VERSION
                ),
            });
        }
        if let Some(owner) = sk.owner_object
            && owner as usize >= manifest.objects.len()
        {
            return Err(LoadError::DanglingReference {
                what: format!("sketch {} owner object id {} out of range", sk.id, owner),
            });
        }
        if sk.imported && manifest.format_version < IMPORTED_MIN_VERSION {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "sketch {} is imported in a v{} manifest (introduced at v{})",
                    sk.id, manifest.format_version, IMPORTED_MIN_VERSION
                ),
            });
        }
        if sk.detached && manifest.format_version < DETACHED_SKETCH_MIN_VERSION {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "sketch {} is detached in a v{} manifest (introduced at v{})",
                    sk.id, manifest.format_version, DETACHED_SKETCH_MIN_VERSION
                ),
            });
        }
        // A detached sketch is never object-owned (invariant I9): a file
        // claiming both is malformed, never resolved by dropping either.
        if sk.detached && sk.owner_object.is_some() {
            return Err(LoadError::MalformedManifest {
                what: format!("sketch {} is both detached and owned by an object", sk.id),
            });
        }
        if sk.owner_group.is_some() && manifest.format_version < VIEW_MIN_VERSION {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "sketch {} carries an owner_group in a v{} manifest (introduced at v{})",
                    sk.id, manifest.format_version, VIEW_MIN_VERSION
                ),
            });
        }
        if let Some(group) = sk.owner_group
            && group as usize >= manifest.groups.len()
        {
            return Err(LoadError::DanglingReference {
                what: format!("sketch {} owner group id {} out of range", sk.id, group),
            });
        }
        if !sk.tags.is_empty() && manifest.format_version < SKETCH_TAGS_MIN_VERSION {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "sketch {} carries tags in a v{} manifest (introduced at v{})",
                    sk.id, manifest.format_version, SKETCH_TAGS_MIN_VERSION
                ),
            });
        }
        if sk
            .tags
            .iter()
            .any(|t| t.is_empty() || t.iter().any(|seg| seg.is_empty()))
        {
            return Err(LoadError::MalformedManifest {
                what: format!("sketch {} has an empty tag path", sk.id),
            });
        }
        if manifest.format_version < FACELESS_REGION_MIN_VERSION
            && let Some(r) = sk.regions.iter().find(|r| r.faceless)
        {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "sketch {} region {} is faceless in a v{} manifest (introduced at v{})",
                    sk.id, r.id, manifest.format_version, FACELESS_REGION_MIN_VERSION
                ),
            });
        }
    }

    for root in &manifest.roots {
        match root.kind.as_str() {
            "object" => {
                if root.id as usize >= obj_count {
                    return Err(LoadError::DanglingReference {
                        what: format!("root object id {} out of range", root.id),
                    });
                }
            }
            "group" => {
                if root.id as usize >= manifest.groups.len() {
                    return Err(LoadError::DanglingReference {
                        what: format!("root group id {} out of range", root.id),
                    });
                }
            }
            "instance" => {
                if root.id as usize >= manifest.instances.len() {
                    return Err(LoadError::DanglingReference {
                        what: format!("root instance id {} out of range", root.id),
                    });
                }
            }
            _ => {
                return Err(LoadError::MalformedManifest {
                    what: format!("unknown node kind '{}' in roots", root.kind),
                });
            }
        }
    }

    for obj_dto in &manifest.objects {
        if let Some(bm) = obj_dto.base_material
            && bm as usize >= mat_count
        {
            return Err(LoadError::DanglingReference {
                what: format!("object {} base_material id {} out of range", obj_dto.id, bm),
            });
        }
    }

    for ann in &manifest.annotations {
        for anchor in [Some(&ann.a), ann.b.as_ref()].into_iter().flatten() {
            let Some(node) = &anchor.node else { continue };
            match node.kind.as_str() {
                "object" => {
                    if node.id as usize >= obj_count {
                        return Err(LoadError::DanglingReference {
                            what: format!(
                                "annotation {} anchor object id {} out of range",
                                ann.id, node.id
                            ),
                        });
                    }
                }
                "group" => {
                    if node.id as usize >= manifest.groups.len() {
                        return Err(LoadError::DanglingReference {
                            what: format!(
                                "annotation {} anchor group id {} out of range",
                                ann.id, node.id
                            ),
                        });
                    }
                }
                "instance" => {
                    if node.id as usize >= manifest.instances.len() {
                        return Err(LoadError::DanglingReference {
                            what: format!(
                                "annotation {} anchor instance id {} out of range",
                                ann.id, node.id
                            ),
                        });
                    }
                }
                _ => {
                    return Err(LoadError::MalformedManifest {
                        what: format!("unknown node kind '{}' in annotation anchor", node.kind),
                    });
                }
            }
        }
    }

    // The stored claim index is a pre-v11 concept: a file declaring the
    // retired version or newer that still carries `consumed` is malformed
    // for its own declared version (hand-edited or a broken writer) and is
    // rejected — never silently "repaired" by deleting sketch geometry no
    // standing solid claims.
    if manifest.format_version >= MANIFEST_CLAIMS_RETIRED_VERSION && !manifest.consumed.is_empty() {
        return Err(LoadError::MalformedManifest {
            what: format!(
                "a v{} manifest must not carry a consumed list (retired at v{})",
                manifest.format_version, MANIFEST_CLAIMS_RETIRED_VERSION
            ),
        });
    }

    // A `camera` block predates its own introduced version: a file
    // declaring an older format that still carries one is malformed for its
    // declared version (hand-edited or a broken/smuggled writer), never
    // silently accepted as "an early camera block" (reject-not-repair,
    // mirroring the `consumed`-list check just above).
    if manifest.format_version < CAMERA_MANIFEST_VERSION && manifest.camera.is_some() {
        return Err(LoadError::MalformedManifest {
            what: format!(
                "a v{} manifest must not carry a camera block (introduced at v{})",
                manifest.format_version, CAMERA_MANIFEST_VERSION
            ),
        });
    }

    // Pre-v11 stored consumed pairs must resolve like any other dense
    // reference — the loader is about to act on them (one-time retroactive
    // consumption), and acting on a dangling pair would be a guess.
    for [sid, rid] in &manifest.consumed {
        if *sid as usize >= manifest.sketches.len() {
            return Err(LoadError::DanglingReference {
                what: format!("consumed sketch id {sid} out of range"),
            });
        }
        let sk_dto = &manifest.sketches[*sid as usize];
        if *rid as usize >= sk_dto.regions.len() {
            return Err(LoadError::DanglingReference {
                what: format!("consumed region id {rid} in sketch {sid} out of range"),
            });
        }
    }

    // `axes` is a v13+ concept: a file declaring an older version that still
    // carries one is malformed for its own declared version (hand-edited or
    // a broken writer) and is rejected — never silently honored.
    if manifest.axes.is_some() && manifest.format_version < AXES_MIN_VERSION {
        return Err(LoadError::MalformedManifest {
            what: format!(
                "a v{} manifest must not carry axes (introduced at v{})",
                manifest.format_version, AXES_MIN_VERSION
            ),
        });
    }

    // `geo` is a v25+ concept (`geo.rs`): same both-directions posture.
    if manifest.geo.is_some() && manifest.format_version < GEO_MIN_VERSION {
        return Err(LoadError::MalformedManifest {
            what: format!(
                "a v{} manifest must not carry geo (introduced at v{})",
                manifest.format_version, GEO_MIN_VERSION
            ),
        });
    }

    // `section_plane` / `scenes` are v16+ concepts (docs/design/scenes.md):
    // same both-directions posture — a pre-v16 file carrying either is
    // malformed for its own declared version, never honored.
    if manifest.format_version < SCENES_MIN_VERSION
        && (manifest.section_plane.is_some() || !manifest.scenes.is_empty())
    {
        return Err(LoadError::MalformedManifest {
            what: format!(
                "a v{} manifest must not carry section_plane/scenes (introduced at v{})",
                manifest.format_version, SCENES_MIN_VERSION
            ),
        });
    }

    // `view_style` is a v19+ concept (`style.rs`): a pre-v19 file carrying
    // one is malformed for its own declared version, never honored.
    if manifest.format_version < VIEW_MIN_VERSION && manifest.view_style.is_some() {
        return Err(LoadError::MalformedManifest {
            what: format!(
                "a v{} manifest must not carry view_style (introduced at v{})",
                manifest.format_version, VIEW_MIN_VERSION
            ),
        });
    }

    if let Some(style) = &manifest.view_style {
        check_view_style_version(style, manifest.format_version, "the document's")?;
    }

    let _ = mat_count; // used above
    Ok(())
}

/// Decodes the manifest's optional `axes` field into an [`AxesFrame`],
/// defaulting to [`AxesFrame::IDENTITY`] when absent (pre-v13 files, or a
/// v13+ file whose axes were never moved). Rejects rather than repairs a
/// present-but-invalid frame (a hand-edited non-orthonormal basis, say) —
/// the same reject-not-repair posture as every other manifest validation.
fn decode_axes(manifest: &Manifest) -> Result<AxesFrame, LoadError> {
    let Some(dto) = &manifest.axes else {
        return Ok(AxesFrame::IDENTITY);
    };
    let origin = Point3::new(dto.origin[0], dto.origin[1], dto.origin[2]);
    let x = Vec3::new(dto.x[0], dto.x[1], dto.x[2]);
    let y = Vec3::new(dto.y[0], dto.y[1], dto.y[2]);
    AxesFrame::new(origin, x, y).map_err(|e| LoadError::MalformedManifest {
        what: format!("axes: {e}"),
    })
}

fn materials_count_validate(manifest: &Manifest) -> Result<usize, LoadError> {
    Ok(manifest.materials.len())
}

// ════════════════════════════════════════════════════════════════════════════
// Sketch reconstruction
// ════════════════════════════════════════════════════════════════════════════

/// Structural sketch reconstruction: inserts vertices, edges, and regions
/// directly without re-tracing the geometry (which would churn region ids
/// and break the `consumed` mapping).
pub(crate) fn decode_sketch(
    dto: &SketchDto,
    _mat_count: usize,
    format_version: u32,
) -> Result<Sketch, LoadError> {
    let [nx, ny, nz, offset] = dto.plane;
    let normal = Vec3::new(nx, ny, nz);
    // Reconstructed verbatim (not via `from_point_normal`, which renormalizes
    // and recomputes the offset through a derived point — a few ULPs of
    // drift on a normal that isn't bit-exactly unit, which a composed
    // rotation transform routinely produces, and which would otherwise break
    // the exact `state_hash` round-trip `save`/`load` promises).
    let plane = Plane::from_unit_normal_offset(normal, offset).map_err(|_| {
        LoadError::MalformedManifest {
            what: format!("sketch {} has degenerate plane normal", dto.id),
        }
    })?;

    let mut sk = Sketch::reconstruct(plane, dto.detached);
    sk.set_imported(dto.imported);

    // Insert vertices in dense id order.
    let mut vert_ids: Vec<SketchVertexId> = Vec::with_capacity(dto.vertices.len());
    for v in &dto.vertices {
        let id = sk.insert_vertex_raw(SketchVertex {
            position: Point3::new(v.p[0], v.p[1], v.p[2]),
        });
        vert_ids.push(id);
    }

    // Analytic curve definitions (manifest v10+), keyed by dense curve id.
    // Validated up front: a non-positive radius, or an entry for a dense id
    // no edge references (checked after the edge pass), is a malformed file.
    // A `"smooth"` entry (v30) carries no geometry: the chain inserts with
    // no analytic record and joins the sketch's smooth set (E1).
    let mut curve_geoms: std::collections::BTreeMap<u32, crate::sketch::CurveAnalytic> =
        std::collections::BTreeMap::new();
    let mut smooth_ids: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();
    for c in &dto.curves {
        if c.kind.as_deref() == Some(CURVE_KIND_SMOOTH) {
            if format_version < SMOOTH_CHAIN_MIN_VERSION {
                return Err(LoadError::MalformedManifest {
                    what: format!(
                        "sketch {} curve {}: smooth curve entry in a pre-v30 manifest",
                        dto.id, c.id
                    ),
                });
            }
            if c.center.is_some() || c.radius.is_some() {
                return Err(LoadError::MalformedManifest {
                    what: format!(
                        "sketch {} curve {}: a smooth curve entry carries no center or radius",
                        dto.id, c.id
                    ),
                });
            }
            if curve_geoms.contains_key(&c.id) || !smooth_ids.insert(c.id) {
                return Err(LoadError::MalformedManifest {
                    what: format!("sketch {} curve {} appears twice", dto.id, c.id),
                });
            }
            continue;
        }
        let (Some(center), Some(radius)) = (c.center, c.radius) else {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "sketch {} curve {} is missing its center or radius",
                    dto.id, c.id
                ),
            });
        };
        if !radius.is_finite() || radius <= crate::tol::POINT_MERGE {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "sketch {} curve {} has degenerate radius {}",
                    dto.id, c.id, radius
                ),
            });
        }
        // An unrecognized `kind` is a malformed manifest, not a silent
        // fallback to circle: guessing here would stamp a polygon as a curve
        // and hand it quadrants, tangents and a swept cylinder it has no
        // claim to (the very substitution `SketchCurveKind` exists to
        // prevent).
        let kind = match c.kind.as_deref() {
            None | Some(CURVE_KIND_CIRCLE) => crate::sketch::SketchCurveKind::Circle,
            Some(CURVE_KIND_POLYGON) => crate::sketch::SketchCurveKind::Polygon,
            Some(other) => {
                return Err(LoadError::MalformedManifest {
                    what: format!(
                        "sketch {} curve {} has unknown kind {:?}",
                        dto.id, c.id, other
                    ),
                });
            }
        };
        if smooth_ids.contains(&c.id)
            || curve_geoms
                .insert(
                    c.id,
                    crate::sketch::CurveAnalytic {
                        geom: crate::sketch::CurveGeom {
                            center: Point3::new(center[0], center[1], center[2]),
                            radius,
                        },
                        kind,
                    },
                )
                .is_some()
        {
            return Err(LoadError::MalformedManifest {
                what: format!("sketch {} curve {} appears twice", dto.id, c.id),
            });
        }
    }

    // Insert edges in dense id order, minting one SketchCurveId per dense
    // curve index, carrying the chain's analytic definition when the
    // manifest supplies one. Writers assign curve ids densely in first
    // appearance order over the edge list (HEW_FILE_FORMAT.md), and the
    // reader HOLDS files to that: a first appearance that skips ahead is a
    // malformed manifest, never silently gap-filled with phantom chains —
    // gap-filling would also defeat the dangling-entry check below, letting
    // a tampered `curves[]` definition load silently.
    let mut curve_ids: Vec<SketchCurveId> = Vec::new();
    for e in &dto.edges {
        let from_idx = e.from as usize;
        let to_idx = e.to as usize;
        if from_idx >= vert_ids.len() || to_idx >= vert_ids.len() {
            return Err(LoadError::DanglingReference {
                what: format!(
                    "sketch {} edge {} references out-of-range vertex",
                    dto.id, e.id
                ),
            });
        }
        let curve = match e.curve {
            None => None,
            Some(ci) => {
                let ci = ci as usize;
                if ci > curve_ids.len() {
                    return Err(LoadError::MalformedManifest {
                        what: format!(
                            "sketch {} edge {} curve index {} is not dense in first \
                             appearance order (next unseen index is {})",
                            dto.id,
                            e.id,
                            ci,
                            curve_ids.len()
                        ),
                    });
                }
                if ci == curve_ids.len() {
                    let geom = curve_geoms.get(&(ci as u32)).copied();
                    let cid = sk.insert_curve_raw(geom);
                    if smooth_ids.contains(&(ci as u32)) {
                        sk.mark_curve_smooth(cid);
                    }
                    curve_ids.push(cid);
                }
                Some(curve_ids[ci])
            }
        };
        sk.insert_edge_raw(SketchEdge {
            from: vert_ids[from_idx],
            to: vert_ids[to_idx],
            curve,
        });
    }

    // Every curves[] entry must name a chain some edge references — a
    // dangling definition is rejected like any other dangling id. Exact,
    // because the density check above rules out gap indices: the referenced
    // ids are precisely 0..curve_ids.len().
    if let Some(dangling) = curve_geoms
        .keys()
        .chain(smooth_ids.iter())
        .copied()
        .find(|&id| id as usize >= curve_ids.len())
    {
        return Err(LoadError::DanglingReference {
            what: format!(
                "sketch {} curve {} is referenced by no edge",
                dto.id, dangling
            ),
        });
    }

    // Insert regions in dense id order.
    for r in &dto.regions {
        let outer: Vec<SketchVertexId> = r
            .outer
            .iter()
            .map(|&vi| {
                let i = vi as usize;
                if i < vert_ids.len() {
                    Ok(vert_ids[i])
                } else {
                    Err(LoadError::DanglingReference {
                        what: format!(
                            "sketch {} region {} outer vertex id {} out of range",
                            dto.id, r.id, vi
                        ),
                    })
                }
            })
            .collect::<Result<_, _>>()?;
        let holes: Vec<Vec<SketchVertexId>> = r
            .holes
            .iter()
            .map(|h| {
                h.iter()
                    .map(|&vi| {
                        let i = vi as usize;
                        if i < vert_ids.len() {
                            Ok(vert_ids[i])
                        } else {
                            Err(LoadError::DanglingReference {
                                what: format!(
                                    "sketch {} region {} hole vertex id {} out of range",
                                    dto.id, r.id, vi
                                ),
                            })
                        }
                    })
                    .collect::<Result<_, _>>()
            })
            .collect::<Result<_, _>>()?;
        sk.insert_region_raw(SketchRegion {
            outer,
            holes,
            faceless: r.faceless,
        });
    }

    // Islands are derived, never serialized — compute them from the
    // reconstructed edge graph.
    sk.recompute_islands();

    Ok(sk)
}

// ════════════════════════════════════════════════════════════════════════════
// Guide reconstruction
// ════════════════════════════════════════════════════════════════════════════

/// Decodes one [`GuideDto`] into a [`Guide`], rejecting (never repairing) a
/// malformed entry: an unknown `kind`, a non-finite coordinate, or a `"line"`
/// with a missing/non-unit-normalizable `dir`.
fn decode_guide(dto: &GuideDto) -> Result<Guide, LoadError> {
    let p = Point3::new(dto.p[0], dto.p[1], dto.p[2]);
    if !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite() {
        return Err(LoadError::MalformedManifest {
            what: format!("guide {} has a non-finite coordinate", dto.id),
        });
    }
    match dto.kind.as_str() {
        "line" => {
            let dir = dto.dir.ok_or_else(|| LoadError::MalformedManifest {
                what: format!("guide {} is a line but has no direction", dto.id),
            })?;
            let direction = Vec3::new(dir[0], dir[1], dir[2]);
            if !direction.x.is_finite() || !direction.y.is_finite() || !direction.z.is_finite() {
                return Err(LoadError::MalformedManifest {
                    what: format!("guide {} has a non-finite direction", dto.id),
                });
            }
            // Taken verbatim, not renormalized: `add_guide_line` normalizes
            // exactly once at creation and encodes the result as-is, so
            // renormalizing here would flip low mantissa bits on a direction
            // that isn't bit-exactly unit (a composed rotation transform
            // routinely produces such a value) — a few ULPs of drift that
            // would otherwise break the exact `state_hash` round-trip
            // `save`/`load` promises. Mirrors the sketch-plane and
            // cylinder-axis decode paths.
            if (direction.length() - 1.0).abs() > crate::tol::NORMAL_DIRECTION {
                return Err(LoadError::MalformedManifest {
                    what: format!("guide {} direction is not a unit vector", dto.id),
                });
            }
            let span = crate::guide::GuideSpan {
                from: dto.from,
                to: dto.to,
            };
            if !span.is_valid() {
                return Err(LoadError::MalformedManifest {
                    what: format!(
                        "guide {} has a stretch that is not a number or has no length",
                        dto.id
                    ),
                });
            }
            Ok(Guide::Line {
                origin: p,
                direction,
                span,
            })
        }
        "point" if dto.from.is_some() || dto.to.is_some() => Err(LoadError::MalformedManifest {
            what: format!("guide {} is a point but carries a stretch", dto.id),
        }),
        "point" => Ok(Guide::Point { position: p }),
        other => Err(LoadError::MalformedManifest {
            what: format!("guide {} has unknown kind '{other}'", dto.id),
        }),
    }
}

// ════════════════════════════════════════════════════════════════════════════
// Camera view-state reconstruction (manifest v13+; docs/design/camera.md §5)
// ════════════════════════════════════════════════════════════════════════════

/// Encodes a [`CameraState`] into its [`CameraDto`] wire form.
fn encode_camera(state: CameraState) -> CameraDto {
    let projection = match state.projection {
        CameraProjection::Perspective => CAMERA_PROJECTION_PERSPECTIVE,
        CameraProjection::Parallel => CAMERA_PROJECTION_PARALLEL,
    }
    .to_string();
    CameraDto {
        projection,
        fov_deg: state.fov_deg,
        parallel_height: Some(state.parallel_height),
        eye: [state.eye.x, state.eye.y, state.eye.z],
        target: [state.target.x, state.target.y, state.target.z],
        up: [state.up.x, state.up.y, state.up.z],
        image_width: state.image_width,
        aspect_ratio: state.aspect_ratio,
    }
}

/// Decodes a [`CameraDto`] into a [`CameraState`], rejecting (never
/// repairing) a malformed entry: an unknown `projection` token or a
/// non-finite coordinate/fov.
fn decode_camera(dto: &CameraDto, format_version: u32) -> Result<CameraState, LoadError> {
    let projection = match dto.projection.as_str() {
        CAMERA_PROJECTION_PERSPECTIVE => CameraProjection::Perspective,
        CAMERA_PROJECTION_PARALLEL => CameraProjection::Parallel,
        other => {
            return Err(LoadError::MalformedManifest {
                what: format!("camera has unknown projection '{other}'"),
            });
        }
    };
    let eye = Point3::new(dto.eye[0], dto.eye[1], dto.eye[2]);
    let target = Point3::new(dto.target[0], dto.target[1], dto.target[2]);
    let up = Vec3::new(dto.up[0], dto.up[1], dto.up[2]);
    if !dto.fov_deg.is_finite()
        || !eye.x.is_finite()
        || !eye.y.is_finite()
        || !eye.z.is_finite()
        || !target.x.is_finite()
        || !target.y.is_finite()
        || !target.z.is_finite()
        || !up.x.is_finite()
        || !up.y.is_finite()
        || !up.z.is_finite()
    {
        return Err(LoadError::MalformedManifest {
            what: "camera has a non-finite fov or coordinate".to_string(),
        });
    }
    // The parallel height (v19+): a smuggled one below its version is
    // rejected; an older file's camera takes the height its perspective
    // view spans at the target, which is what the app showed it as.
    let parallel_height = match dto.parallel_height {
        Some(_) if format_version < VIEW_MIN_VERSION => {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "a v{format_version} manifest must not carry camera.parallel_height (introduced at v{VIEW_MIN_VERSION})"
                ),
            });
        }
        Some(h) if !h.is_finite() || h <= 0.0 => {
            return Err(LoadError::MalformedManifest {
                what: "camera.parallel_height must be finite and positive".to_string(),
            });
        }
        Some(h) => h,
        None => CameraState::height_at_target(eye, target, dto.fov_deg),
    };
    // The image width and ratio (v24+): version-gated, finite and positive.
    for (name, v) in [
        ("image_width", dto.image_width),
        ("aspect_ratio", dto.aspect_ratio),
    ] {
        let Some(v) = v else { continue };
        if format_version < CAMERA_IMAGE_MIN_VERSION {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "a v{format_version} manifest must not carry camera.{name} (introduced at v{CAMERA_IMAGE_MIN_VERSION})"
                ),
            });
        }
        if !v.is_finite() || v <= 0.0 {
            return Err(LoadError::MalformedManifest {
                what: format!("camera.{name} must be finite and positive"),
            });
        }
    }
    Ok(CameraState {
        projection,
        fov_deg: dto.fov_deg,
        parallel_height,
        eye,
        target,
        up,
        image_width: dto.image_width,
        aspect_ratio: dto.aspect_ratio,
    })
}

// ════════════════════════════════════════════════════════════════════════════
// Section plane + Scenes (manifest v16+; docs/design/scenes.md §3.2, §4)
// ════════════════════════════════════════════════════════════════════════════

fn encode_section_plane(p: crate::scenes::SectionPlaneState) -> SectionPlaneDto {
    SectionPlaneDto {
        origin: [p.origin.x, p.origin.y, p.origin.z],
        normal: [p.normal.x, p.normal.y, p.normal.z],
        active: p.active,
    }
}

/// Decodes a section plane, refusing a non-unit or non-finite normal
/// (reject-not-repair, like `axes`).
fn decode_section_plane(
    dto: &SectionPlaneDto,
) -> Result<crate::scenes::SectionPlaneState, LoadError> {
    let plane = crate::scenes::SectionPlaneState {
        origin: Point3::new(dto.origin[0], dto.origin[1], dto.origin[2]),
        normal: Vec3::new(dto.normal[0], dto.normal[1], dto.normal[2]),
        active: dto.active,
    };
    crate::scenes::validate_section_plane(&plane).map_err(|_| LoadError::MalformedManifest {
        what: "section_plane normal must be unit length and finite".to_string(),
    })?;
    Ok(plane)
}

/// Encodes every Scene, pruning hidden node/tag sids to entities that are
/// live in this save (design §3.1: a Scene keeps a deleted entity's sid in
/// memory so an undo re-links it; the FILE never carries a dangling one).
/// Deterministic: sets are sorted, filtered by membership.
fn encode_scenes(data: &DocSaveData) -> Vec<SceneDto> {
    use crate::document::EntityRef;
    if data.scenes.is_empty() {
        return Vec::new();
    }
    let sid_of = |e: EntityRef| data.sids.get(&e).copied();
    let mut live_node_sids: std::collections::BTreeSet<u64> = std::collections::BTreeSet::new();
    for (oid, _) in &data.world_objects {
        live_node_sids.extend(sid_of(EntityRef::Object(*oid)));
    }
    for (oid, _, _) in &data.def_objects {
        live_node_sids.extend(sid_of(EntityRef::Object(*oid)));
    }
    for row in &data.groups {
        live_node_sids.extend(sid_of(EntityRef::Group(row.0)));
    }
    for row in &data.instances {
        live_node_sids.extend(sid_of(EntityRef::Instance(row.0)));
    }
    let live_tag_sids: std::collections::BTreeSet<u64> = data
        .tag_meta
        .iter()
        .filter_map(|(path, _)| sid_of(EntityRef::Tag(path.clone())))
        .collect();

    data.scenes
        .iter()
        .map(|scene| SceneDto {
            sid: scene.sid,
            name: scene.name.clone(),
            description: scene.description.clone(),
            camera: scene.camera.map(encode_camera),
            hidden_nodes: scene.hidden_nodes.as_ref().map(|set| {
                set.iter()
                    .copied()
                    .filter(|s| live_node_sids.contains(s))
                    .collect()
            }),
            hidden_tags: scene.hidden_tags.as_ref().map(|set| {
                set.iter()
                    .copied()
                    .filter(|s| live_tag_sids.contains(s))
                    .collect()
            }),
            section: scene.section.map(|inner| inner.map(encode_section_plane)),
            display: scene.display.map(|d| DisplayDto {
                grid: d.grid,
                axes: d.axes,
                guides: d.guides,
            }),
            view_style: scene.view_style.map(encode_view_style),
            transition_s: scene.transition_s,
            delay_s: scene.delay_s,
        })
        .collect()
}

/// Decodes one Scene's shape: name non-empty, camera/section well-formed.
/// Reference resolution (do the sids name live entities? are names/sids
/// unique?) is `Document::load`'s job.
fn decode_scene(dto: &SceneDto, format_version: u32) -> Result<crate::scenes::Scene, LoadError> {
    if dto.name.trim().is_empty() {
        return Err(LoadError::MalformedManifest {
            what: format!("scene {} has an empty name", dto.sid),
        });
    }
    let camera = dto
        .camera
        .as_ref()
        .map(|c| decode_camera(c, format_version))
        .transpose()?;
    let section = match &dto.section {
        None => None,
        Some(None) => Some(None),
        Some(Some(p)) => Some(Some(decode_section_plane(p)?)),
    };
    // A scene's view style (v19+): one smuggled in below its version is
    // rejected like the document's.
    if dto.view_style.is_some() && format_version < VIEW_MIN_VERSION {
        return Err(LoadError::MalformedManifest {
            what: format!(
                "scene '{}' in a v{format_version} manifest carries view_style (introduced at v{VIEW_MIN_VERSION})",
                dto.name
            ),
        });
    }
    if let Some(style) = &dto.view_style {
        check_view_style_version(style, format_version, &format!("scene '{}'s", dto.name))?;
    }
    // Timing is finite and not negative (HEW_FILE_FORMAT.md): the setters
    // and the import path hold it, so a manifest that says otherwise is
    // hand-edited, not repaired.
    for (field, value) in [("transition_s", dto.transition_s), ("delay_s", dto.delay_s)] {
        if let Some(v) = value
            && !(v.is_finite() && v >= 0.0)
        {
            return Err(LoadError::MalformedManifest {
                what: format!(
                    "scene '{}' has {field} {v}, which is not a finite, non-negative number of seconds",
                    dto.name
                ),
            });
        }
    }
    Ok(crate::scenes::Scene {
        sid: dto.sid,
        name: dto.name.clone(),
        description: dto.description.clone(),
        camera,
        hidden_nodes: dto
            .hidden_nodes
            .as_ref()
            .map(|v| v.iter().copied().collect()),
        hidden_tags: dto
            .hidden_tags
            .as_ref()
            .map(|v| v.iter().copied().collect()),
        section,
        display: dto.display.as_ref().map(|d| crate::scenes::DisplayState {
            grid: d.grid,
            axes: d.axes,
            guides: d.guides,
        }),
        view_style: dto.view_style.as_ref().map(decode_view_style),
        transition_s: dto.transition_s,
        delay_s: dto.delay_s,
    })
}

#[cfg(test)]
mod camera_manifest_tests {
    use super::*;

    /// A scene's timing must be finite and not negative, as documented: a
    /// manifest carrying anything else is refused typed, and valid timing
    /// (zero included) decodes.
    #[test]
    fn scene_timing_that_is_negative_or_not_finite_refuses_typed() {
        let scene = |extra: &str| -> SceneDto {
            serde_json::from_str(&format!(r#"{{"sid":1,"name":"A"{extra}}}"#)).unwrap()
        };
        for bad in [r#","transition_s":-5.0"#, r#","delay_s":-2.0"#] {
            match decode_scene(&scene(bad), 20) {
                Err(LoadError::MalformedManifest { what }) => {
                    assert!(what.contains("seconds"), "wrong reason: {what}");
                }
                other => panic!("{bad}: expected MalformedManifest, got {other:?}"),
            }
        }
        for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut dto = scene("");
            dto.transition_s = Some(v);
            assert!(matches!(
                decode_scene(&dto, 20),
                Err(LoadError::MalformedManifest { .. })
            ));
        }
        let ok = decode_scene(&scene(r#","transition_s":0.0,"delay_s":2.5"#), 20).unwrap();
        assert_eq!((ok.transition_s, ok.delay_s), (Some(0.0), Some(2.5)));
    }

    fn empty_manifest(format_version: u32, camera: Option<CameraDto>) -> Manifest {
        Manifest {
            format_version,
            geometry_version: GEOMETRY_FORMAT_VERSION,
            app: "hew".to_string(),
            app_version: "0.1.0".to_string(),
            document_id: None,
            materials: Vec::new(),
            objects: Vec::new(),
            groups: Vec::new(),
            components: Vec::new(),
            instances: Vec::new(),
            sketches: Vec::new(),
            roots: Vec::new(),
            consumed: Vec::new(),
            guides: Vec::new(),
            tags: Vec::new(),
            camera,
            view_style: None,
            axes: None,
            geo: None,
            annotations: Vec::new(),
            attrs: BTreeMap::new(),
            section_plane: None,
            scenes: Vec::new(),
        }
    }

    fn a_camera_dto() -> CameraDto {
        CameraDto {
            projection: CAMERA_PROJECTION_PERSPECTIVE.to_string(),
            fov_deg: 45.0,
            parallel_height: None,
            eye: [0.0, 0.0, 5.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            image_width: None,
            aspect_ratio: None,
        }
    }

    /// A manifest declaring a version BEFORE `camera` existed
    /// (`CAMERA_MANIFEST_VERSION`) that still carries a `camera` block is
    /// malformed for its own declared version — a hand-edited or smuggled
    /// field, never silently accepted as "an early camera" (reject-not-repair,
    /// mirroring the `consumed`-list check this test sits beside).
    #[test]
    fn smuggled_camera_block_on_a_pre_v13_manifest_refuses_typed() {
        let manifest = empty_manifest(CAMERA_MANIFEST_VERSION - 1, Some(a_camera_dto()));
        match validate_manifest_references(&manifest, 0, 0) {
            Err(LoadError::MalformedManifest { what }) => {
                assert!(
                    what.contains("camera"),
                    "rejected for the wrong reason: {what}"
                );
            }
            other => panic!("expected a typed MalformedManifest error, got {other:?}"),
        }
    }

    /// The same manifest version WITHOUT a camera block is fine — the check
    /// only fires on the smuggled block itself, not on every old version.
    #[test]
    fn pre_v13_manifest_without_a_camera_block_is_accepted() {
        let manifest = empty_manifest(CAMERA_MANIFEST_VERSION - 1, None);
        assert!(validate_manifest_references(&manifest, 0, 0).is_ok());
    }

    /// A v13+ manifest WITH a camera block is fine — this is the ordinary,
    /// legitimate case the version was introduced for.
    #[test]
    fn v13_manifest_with_a_camera_block_is_accepted() {
        let manifest = empty_manifest(CAMERA_MANIFEST_VERSION, Some(a_camera_dto()));
        assert!(validate_manifest_references(&manifest, 0, 0).is_ok());
    }

    /// `decode_camera` round-trips every field through `encode_camera`,
    /// including the `"parallel"` projection token.
    #[test]
    fn camera_encode_decode_round_trips_both_projections() {
        for projection in [CameraProjection::Perspective, CameraProjection::Parallel] {
            let state = CameraState {
                projection,
                fov_deg: 62.5,
                parallel_height: 2.5,
                eye: Point3::new(1.0, 2.0, 3.0),
                target: Point3::new(-1.0, 0.5, 0.0),
                up: Vec3::new(0.0, 0.0, 1.0),
                image_width: None,
                aspect_ratio: None,
            };
            let dto = encode_camera(state);
            let decoded = decode_camera(&dto, MANIFEST_FORMAT_VERSION)
                .expect("a well-formed CameraDto decodes");
            assert_eq!(decoded, state);
        }
    }

    /// A camera from before `parallel_height` existed takes the height its
    /// perspective view spans at the target; a smuggled one is rejected.
    #[test]
    fn a_camera_without_a_parallel_height_takes_the_perspective_views() {
        let dto = a_camera_dto();
        let decoded = decode_camera(&dto, VIEW_MIN_VERSION - 1).expect("decodes");
        let expected = CameraState::height_at_target(
            Point3::new(0.0, 0.0, 5.0),
            Point3::new(0.0, 0.0, 0.0),
            45.0,
        );
        assert!((decoded.parallel_height - expected).abs() < 1e-12);
        let mut smuggled = a_camera_dto();
        smuggled.parallel_height = Some(2.0);
        assert!(matches!(
            decode_camera(&smuggled, VIEW_MIN_VERSION - 1),
            Err(LoadError::MalformedManifest { .. })
        ));
        let mut bad = a_camera_dto();
        bad.parallel_height = Some(0.0);
        assert!(matches!(
            decode_camera(&bad, MANIFEST_FORMAT_VERSION),
            Err(LoadError::MalformedManifest { .. })
        ));
    }

    /// An unknown `projection` token is rejected typed, not defaulted.
    #[test]
    fn decode_camera_rejects_an_unknown_projection_token() {
        let mut dto = a_camera_dto();
        dto.projection = "isometric".to_string();
        match decode_camera(&dto, MANIFEST_FORMAT_VERSION) {
            Err(LoadError::MalformedManifest { what }) => {
                assert!(what.contains("isometric"));
            }
            other => panic!("expected a typed MalformedManifest error, got {other:?}"),
        }
    }

    /// A non-finite coordinate is rejected typed, not silently accepted.
    #[test]
    fn decode_camera_rejects_a_non_finite_coordinate() {
        let mut dto = a_camera_dto();
        dto.eye[1] = f64::NAN;
        assert!(matches!(
            decode_camera(&dto, MANIFEST_FORMAT_VERSION),
            Err(LoadError::MalformedManifest { .. })
        ));
    }
}

// ════════════════════════════════════════════════════════════════════════════
// Annotation reconstruction
// ════════════════════════════════════════════════════════════════════════════

/// Decodes `[nx, ny, nz, offset]` into a [`Plane`]: a unit normal verbatim,
/// another finite normal renormalized, a non-finite or zero one rejected.
fn decode_plane(arr: [f64; 4], what: &str) -> Result<Plane, LoadError> {
    let n = Vec3::new(arr[0], arr[1], arr[2]);
    if !n.x.is_finite() || !n.y.is_finite() || !n.z.is_finite() || !arr[3].is_finite() {
        return Err(LoadError::MalformedManifest {
            what: format!("{what} has a non-finite plane"),
        });
    }
    // A unit normal is kept verbatim, like a sketch plane's: renormalizing
    // it would move an oblique plane by a few ULPs on every reopen. Any
    // other finite, non-zero normal is renormalized, as every reader
    // always has; only a zero normal has no direction to keep.
    if let Ok(plane) = Plane::from_unit_normal_offset(n, arr[3]) {
        return Ok(plane);
    }
    // The stored plane is `n . p = d` with a non-unit `n`, so the unit
    // plane's offset is `d / |n|`; the point `u * (d / |n|)` lies on it.
    let degenerate = || LoadError::MalformedManifest {
        what: format!("{what} has a degenerate plane normal"),
    };
    let unit = n.normalized().map_err(|_| degenerate())?;
    let scale = arr[3] / n.length();
    let point = Point3::new(unit.x * scale, unit.y * scale, unit.z * scale);
    Plane::from_point_normal(point, unit).map_err(|_| degenerate())
}

/// Decodes one [`AnchorDto`] into a [`RawAnchor`] — the node reference stays
/// dense/unresolved (see [`RawAnchor`]'s doc comment). Rejects a non-finite
/// point.
fn decode_anchor(dto: &AnchorDto, what: &str) -> Result<RawAnchor, LoadError> {
    let p = Point3::new(dto.p[0], dto.p[1], dto.p[2]);
    if !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite() {
        return Err(LoadError::MalformedManifest {
            what: format!("{what} has a non-finite anchor point"),
        });
    }
    Ok(RawAnchor {
        node: dto.node.clone(),
        point: p,
    })
}

/// Decodes one [`AnnotationDto`] into a [`RawAnnotation`] plus its `detached`
/// flag, rejecting (never repairing) a malformed entry: an unknown `kind`, a
/// missing kind-specific field, a non-finite coordinate, coincident linear-
/// dimension anchors, or a non-positive radial-dimension radius — the same
/// invariants [`crate::document::Document::add_linear_dimension`] /
/// `add_radial_dimension` enforce on a fresh `add_*` call, re-checked here
/// against a hand-tampered or foreign-written file.
fn decode_annotation(dto: &AnnotationDto) -> Result<(RawAnnotation, bool), LoadError> {
    let missing = |field: &str| LoadError::MalformedManifest {
        what: format!("annotation {} ({}) is missing '{field}'", dto.id, dto.kind),
    };
    let a = decode_anchor(&dto.a, &format!("annotation {}", dto.id))?;
    let raw = match dto.kind.as_str() {
        ANNOTATION_KIND_LINEAR => {
            let b = dto.b.as_ref().ok_or_else(|| missing("b"))?;
            let b = decode_anchor(b, &format!("annotation {}", dto.id))?;
            let offset = dto.offset.ok_or_else(|| missing("offset"))?;
            let offset = Vec3::new(offset[0], offset[1], offset[2]);
            if !offset.x.is_finite() || !offset.y.is_finite() || !offset.z.is_finite() {
                return Err(LoadError::MalformedManifest {
                    what: format!("annotation {} has a non-finite offset", dto.id),
                });
            }
            let plane = dto.plane.ok_or_else(|| missing("plane"))?;
            let plane = decode_plane(plane, &format!("annotation {}", dto.id))?;
            if a.point.approx_eq(b.point, crate::tol::POINT_MERGE) {
                return Err(LoadError::MalformedManifest {
                    what: format!("annotation {} has coincident dimension anchors", dto.id),
                });
            }
            RawAnnotation::Linear {
                a,
                b,
                offset,
                plane,
                text_override: dto.text_override.clone(),
            }
        }
        ANNOTATION_KIND_RADIAL => {
            let kind = match dto.radial_kind.as_deref() {
                Some(RADIAL_KIND_RADIUS) => RadialKind::Radius,
                Some(RADIAL_KIND_DIAMETER) => RadialKind::Diameter,
                Some(other) => {
                    return Err(LoadError::MalformedManifest {
                        what: format!("annotation {} has unknown radial kind '{other}'", dto.id),
                    });
                }
                None => return Err(missing("radial_kind")),
            };
            let curve = dto.curve.as_ref().ok_or_else(|| missing("curve"))?;
            let center = Point3::new(curve.center[0], curve.center[1], curve.center[2]);
            if !center.x.is_finite() || !center.y.is_finite() || !center.z.is_finite() {
                return Err(LoadError::MalformedManifest {
                    what: format!("annotation {} has a non-finite curve center", dto.id),
                });
            }
            if !curve.radius.is_finite() || curve.radius <= 0.0 {
                return Err(LoadError::MalformedManifest {
                    what: format!("annotation {} has a non-positive curve radius", dto.id),
                });
            }
            let plane = decode_plane(curve.plane, &format!("annotation {}", dto.id))?;
            let leader_dir = dto.leader_dir.ok_or_else(|| missing("leader_dir"))?;
            let leader_dir = Vec3::new(leader_dir[0], leader_dir[1], leader_dir[2]);
            if !leader_dir.x.is_finite() || !leader_dir.y.is_finite() || !leader_dir.z.is_finite() {
                return Err(LoadError::MalformedManifest {
                    what: format!("annotation {} has a non-finite leader direction", dto.id),
                });
            }
            RawAnnotation::Radial {
                anchor: a,
                kind,
                curve: CapturedCurve {
                    center,
                    radius: curve.radius,
                    plane,
                },
                leader_dir,
                text_override: dto.text_override.clone(),
            }
        }
        ANNOTATION_KIND_LEADER => {
            let offset = dto.offset.ok_or_else(|| missing("offset"))?;
            let offset = Vec3::new(offset[0], offset[1], offset[2]);
            if !offset.x.is_finite() || !offset.y.is_finite() || !offset.z.is_finite() {
                return Err(LoadError::MalformedManifest {
                    what: format!("annotation {} has a non-finite offset", dto.id),
                });
            }
            let text = dto.text.clone().ok_or_else(|| missing("text"))?;
            RawAnnotation::Leader {
                anchor: a,
                offset,
                text,
            }
        }
        other => {
            return Err(LoadError::MalformedManifest {
                what: format!("annotation {} has unknown kind '{other}'", dto.id),
            });
        }
    };
    Ok((raw, dto.detached))
}

// ════════════════════════════════════════════════════════════════════════════
// Low-level byte reader
// ════════════════════════════════════════════════════════════════════════════

struct ByteReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ByteReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        ByteReader { data, pos: 0 }
    }

    /// Refuse impossible counts before allocating. Division avoids overflowing
    /// a multiplication of the untrusted count, including on wasm32.
    fn require_items(&self, count: usize, minimum_item_bytes: usize) -> Result<(), DecodeError> {
        if count > (self.data.len() - self.pos) / minimum_item_bytes {
            return Err(DecodeError::Truncated);
        }
        Ok(())
    }

    fn allocate_vec<T>(&self, capacity: usize) -> Result<Vec<T>, DecodeError> {
        let mut values = Vec::new();
        values
            .try_reserve_exact(capacity)
            .map_err(|_| DecodeError::Corrupt {
                offset: self.pos,
                what: "geometry collection allocation failed",
            })?;
        Ok(values)
    }

    fn read_bytes<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        if self.pos + N > self.data.len() {
            return Err(DecodeError::Truncated);
        }
        let arr: [u8; N] = self.data[self.pos..self.pos + N].try_into().unwrap();
        self.pos += N;
        Ok(arr)
    }

    fn read_u8(&mut self) -> Result<u8, DecodeError> {
        if self.pos >= self.data.len() {
            return Err(DecodeError::Truncated);
        }
        let v = self.data[self.pos];
        self.pos += 1;
        Ok(v)
    }

    fn read_slice(&mut self, len: usize) -> Result<&'a [u8], DecodeError> {
        let end = self.pos.checked_add(len).ok_or(DecodeError::Truncated)?;
        if end > self.data.len() {
            return Err(DecodeError::Truncated);
        }
        let out = &self.data[self.pos..end];
        self.pos = end;
        Ok(out)
    }

    fn read_u32(&mut self) -> Result<u32, DecodeError> {
        let bytes = self.read_bytes::<4>()?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn read_f64(&mut self) -> Result<f64, DecodeError> {
        let bytes = self.read_bytes::<8>()?;
        Ok(f64::from_le_bytes(bytes))
    }

    /// The version-12 block list (D11), which must end the buffer: a `u32`
    /// count, then per block a 4-byte tag, a `u64` length and the payload.
    /// Tags are unique and ascending. Every framing fault (a short or
    /// overrunning count or length, tags out of order or repeated, bytes
    /// after the last block) is [`DecodeError::Truncated`]. A count of 0 is
    /// accepted; the writer never emits one.
    fn read_block_list(&mut self) -> Result<Vec<GeometryBlock>, DecodeError> {
        let count = self.read_u32()? as usize;
        // A block is at least its tag and its length.
        self.require_items(count, 12)?;
        let mut blocks: Vec<GeometryBlock> = self.allocate_vec(count)?;
        for _ in 0..count {
            let tag = self.read_bytes::<4>()?;
            if blocks.last().is_some_and(|prev| prev.tag >= tag) {
                return Err(DecodeError::Truncated);
            }
            let len = u64::from_le_bytes(self.read_bytes::<8>()?);
            let len = usize::try_from(len).map_err(|_| DecodeError::Truncated)?;
            let bytes = self.read_slice(len)?.to_vec();
            blocks.push(GeometryBlock { tag, bytes });
        }
        if self.pos != self.data.len() {
            return Err(DecodeError::Truncated);
        }
        Ok(blocks)
    }
}

#[cfg(test)]
mod geometry_allocation_tests {
    use super::{ByteReader, DecodeError};

    #[test]
    fn allocation_capacity_overflow_returns_a_typed_error() {
        // This overflows the layout before an allocator is called, so the
        // error path is exercised without requesting an enormous allocation.
        assert!(matches!(
            ByteReader::new(&[]).allocate_vec::<u64>(usize::MAX),
            Err(DecodeError::Corrupt { .. })
        ));
    }
}

// ════════════════════════════════════════════════════════════════════════════
// Manifest-only item summary (the library browser's listing read)

/// One material's summary row in an [`ItemSummary`]: what a library browser
/// needs to paint a swatch and its sub-line without decoding anything. The
/// texture image itself is NOT included — fetch it on demand with
/// [`read_item_asset`].
#[derive(Debug, Clone, Serialize)]
pub struct MaterialSummary {
    pub name: String,
    /// RGBA, 0–255 (alpha is the material's opacity).
    pub color: [u8; 4],
    /// The zip path of the verbatim texture image bytes, when textured.
    pub texture_asset: Option<String>,
    /// `"png"` or `"jpg"`, when textured.
    pub texture_format: Option<String>,
    /// Meters per image tile `[w, h]`, when textured.
    pub texture_world_size: Option<[f64; 2]>,
    /// [`crate::material_content_hash`] of the material, as a DECIMAL
    /// string (u64 loses precision as a JS number) — the cross-window
    /// "in palette" comparison key. Computing it for a textured material
    /// reads that texture's image entry (small, verbatim bytes; geometry
    /// buffers stay untouched — the summary's contract). `None` when the
    /// texture entry is missing/unreadable or its declared format is one
    /// the loader would refuse — the summary itself still succeeds (a
    /// listing must not die on one bad swatch); the honest failure
    /// surfaces at open/insert.
    pub content_hash: Option<String>,
}

/// A cheap, manifest-only summary of a `.hew` file: entity counts, the
/// document's attribute dictionaries (where `hew.library` item metadata
/// lives), and material swatch data. Parses `manifest.json` alone — a
/// library folder scan MUST be able to list hundreds of items without
/// opening a single geometry buffer or texture asset, and this is the read
/// that guarantees it.
///
/// This is a summary, not a load: no cross-reference validation runs, so a
/// file this accepts can still fail [`Document::load`] — the browser shows
/// the typed load error at open/insert time (reject-not-repair, reported at
/// the moment it matters).
#[derive(Debug, Clone, Serialize)]
pub struct ItemSummary {
    pub format_version: u32,
    pub objects: usize,
    pub materials: usize,
    pub components: usize,
    pub instances: usize,
    pub groups: usize,
    /// World-owned (loose) sketches — the content a library insert reports
    /// as skipped.
    pub world_sketches: usize,
    pub annotations: usize,
    pub guides: usize,
    /// The first component definition's name, if any — the natural display
    /// name of a component item, and the fallback title for a file whose
    /// `hew.library` metadata has none.
    pub first_component_name: Option<String>,
    /// The first component definition's STABLE id, as a decimal string.
    /// It names one definition only: a save links each of its definitions
    /// to its own id through `Document::library_save_def_sids`.
    pub first_component_sid: Option<String>,
    /// The first root node's display name, if any — the title fallback for
    /// group- and model-shaped items.
    pub first_root_name: Option<String>,
    /// The document's own attribute dictionaries, verbatim as JSON.
    /// `hew.library` metadata (id, name, category, keywords, collection)
    /// lives under its namespace here.
    pub doc_attrs: serde_json::Value,
    /// Per-material swatch rows, in manifest (dense-id) order.
    pub material_entries: Vec<MaterialSummary>,
    /// The file is a profile: exactly one world sketch with no regions
    /// whose edges form one open chain (every interior vertex of degree 2,
    /// two ends of degree 1). Drives the `profile` library category.
    pub profile_chain_only: bool,
}

/// Reads an [`ItemSummary`] from `.hew` bytes — `manifest.json` (plus, for
/// each material's swatch, its texture asset entry) only, never geometry
/// buffers. Applies the same container and version gates as a full load
/// ([`LoadError::NotAContainer`] / [`LoadError::Incomplete`] /
/// [`LoadError::UnsupportedVersion`] /
/// [`LoadError::MalformedManifest`]).
pub fn read_item_summary(bytes: &[u8]) -> Result<ItemSummary, LoadError> {
    let zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| container_error(bytes))?;
    read_item_summary_impl(zip)
}

/// [`read_item_summary`], generic over the archive's reader — a caller that
/// already has a seekable stream OTHER than an in-memory byte slice (a
/// `std::fs::File`, notably: `crates/library`'s `list()`, which lists many
/// items and does not want to load each one's full geometry/texture
/// payload into memory just to summarize it) can hand that in directly
/// instead of reading the whole file first. `zip`'s own lazy central-
/// directory reads mean only `manifest.json` and each referenced texture
/// asset are actually pulled off `reader` — never anything else in the
/// container.
pub fn read_item_summary_from_reader<R: Read + Seek>(reader: R) -> Result<ItemSummary, LoadError> {
    let zip = zip::ZipArchive::new(reader).map_err(|_| LoadError::NotAContainer)?;
    read_item_summary_impl(zip)
}

fn read_item_summary_impl<R: Read + Seek>(
    mut zip: zip::ZipArchive<R>,
) -> Result<ItemSummary, LoadError> {
    let manifest_bytes = zip_read_entry(&mut zip, "manifest.json")?;
    // The same peek and gates as a full load (D6); carried data plays no
    // part in a summary.
    let (manifest, _) = crate::carry::parse_manifest(&manifest_bytes)?;

    let first_root_name = manifest.roots.first().and_then(|r| match r.kind.as_str() {
        "object" => manifest
            .objects
            .get(r.id as usize)
            .and_then(|o| o.name.clone()),
        "group" => manifest
            .groups
            .get(r.id as usize)
            .and_then(|g| g.name.clone()),
        "instance" => {
            let inst = manifest.instances.get(r.id as usize)?;
            inst.name.clone().or_else(|| {
                manifest
                    .components
                    .get(inst.def as usize)
                    .and_then(|c| c.name.clone())
            })
        }
        _ => None,
    });

    // Per-material swatch rows. The content hash rebuilds each material's
    // full identity — image bytes included, read verbatim from the
    // container — so it agrees exactly with `material_content_hash` over a
    // live palette entry. Format mapping MIRRORS the loader's (jpg/jpeg →
    // Jpeg, png → Png, anything else refuses at load) — a divergent
    // mapping here would hash the same material differently on the two
    // sides. A material whose texture entry cannot be read (or whose
    // format the loader would refuse) degrades to `content_hash: None`
    // rather than failing the WHOLE summary: the listing keeps working,
    // only that material's "in palette" badge goes dark, and the full
    // load reports the real error at open/insert time.
    let material_entries: Vec<MaterialSummary> = manifest
        .materials
        .iter()
        .map(|m| {
            let texture: Result<Option<crate::material::Texture>, ()> = match &m.texture {
                None => Ok(None),
                Some(t) => {
                    let format = match t.format.as_str() {
                        "png" => Ok(crate::material::ImageFormat::Png),
                        "jpg" | "jpeg" => Ok(crate::material::ImageFormat::Jpeg),
                        _ => Err(()),
                    };
                    match (format, zip_read_entry(&mut zip, &t.asset)) {
                        (Ok(format), Ok(image)) => Ok(Some(crate::material::Texture {
                            image,
                            format,
                            world_size: t.world_size,
                        })),
                        _ => Err(()),
                    }
                }
            };
            // A material whose properties cannot be read also loses its badge.
            let pbr: Result<Option<crate::material::Pbr>, ()> = match &m.pbr {
                None => Ok(None),
                Some(dto) => decode_pbr(dto, |path| zip_read_entry(&mut zip, path))
                    .map(Some)
                    .map_err(|_| ()),
            };
            let content_hash = texture.ok().zip(pbr.ok()).map(|(texture, pbr)| {
                let mat = crate::material::Material {
                    name: m.name.clone(),
                    color: crate::material::Rgba8::rgba(
                        m.color[0], m.color[1], m.color[2], m.color[3],
                    ),
                    texture,
                    pbr,
                };
                crate::material::material_content_hash(&mat).to_string()
            });
            MaterialSummary {
                name: m.name.clone(),
                color: m.color,
                texture_asset: m.texture.as_ref().map(|t| t.asset.clone()),
                texture_format: m.texture.as_ref().map(|t| t.format.clone()),
                texture_world_size: m.texture.as_ref().map(|t| t.world_size),
                content_hash,
            }
        })
        .collect();

    let profile_chain_only = manifest_is_profile_chain(&manifest);
    Ok(ItemSummary {
        format_version: manifest.format_version,
        objects: manifest.objects.len(),
        materials: manifest.materials.len(),
        components: manifest.components.len(),
        instances: manifest.instances.len(),
        groups: manifest.groups.len(),
        world_sketches: manifest
            .sketches
            .iter()
            .filter(|s| s.owner.is_none() && s.owner_object.is_none())
            .count(),
        annotations: manifest.annotations.len(),
        guides: manifest.guides.len(),
        first_component_name: manifest.components.first().and_then(|c| c.name.clone()),
        first_component_sid: manifest
            .components
            .first()
            .and_then(|c| c.sid)
            .map(|sid| sid.to_string()),
        first_root_name,
        doc_attrs: serde_json::to_value(&manifest.attrs)
            .expect("attribute dictionaries are JSON by construction"),
        material_entries,
        profile_chain_only,
    })
}

/// Whether the manifest holds exactly one world sketch, with no regions,
/// whose edges make one open chain.
fn manifest_is_profile_chain(m: &Manifest) -> bool {
    let mut world = m
        .sketches
        .iter()
        .filter(|s| s.owner.is_none() && s.owner_object.is_none() && s.owner_group.is_none());
    let (Some(sk), None) = (world.next(), world.next()) else {
        return false;
    };
    // Nothing else in the file: no objects, components, instances, groups,
    // guides or annotations.
    if !m.objects.is_empty()
        || !m.components.is_empty()
        || !m.instances.is_empty()
        || !m.groups.is_empty()
        || !m.guides.is_empty()
        || !m.annotations.is_empty()
    {
        return false;
    }
    if !sk.regions.is_empty() || sk.edges.is_empty() {
        return false;
    }
    let mut degree: std::collections::BTreeMap<u32, u32> = std::collections::BTreeMap::new();
    // Each vertex's incident edges, in edge order: the chain walk below
    // looks the next edge up here rather than rescanning every edge.
    let mut incident: std::collections::BTreeMap<u32, Vec<usize>> =
        std::collections::BTreeMap::new();
    for (i, e) in sk.edges.iter().enumerate() {
        if e.from == e.to {
            return false;
        }
        *degree.entry(e.from).or_default() += 1;
        *degree.entry(e.to).or_default() += 1;
        incident.entry(e.from).or_default().push(i);
        incident.entry(e.to).or_default().push(i);
    }
    let ends = degree.values().filter(|&&d| d == 1).count();
    if ends != 2 || degree.values().any(|&d| d > 2) {
        return false;
    }
    // One connected chain: walking from an end reaches every edge.
    let start = *degree
        .iter()
        .find(|&(_, &d)| d == 1)
        .map(|(v, _)| v)
        .unwrap_or(&0);
    let mut seen = std::collections::BTreeSet::new();
    let mut at = start;
    let mut used = std::collections::BTreeSet::new();
    seen.insert(at);
    loop {
        let next = incident
            .get(&at)
            .into_iter()
            .flatten()
            .find(|i| !used.contains(*i))
            .map(|&i| {
                let e = &sk.edges[i];
                (i, if e.from == at { e.to } else { e.from })
            });
        let Some((i, to)) = next else { break };
        used.insert(i);
        at = to;
        seen.insert(at);
    }
    used.len() == sk.edges.len()
}

/// Reads one named zip entry from `.hew` bytes verbatim — the on-demand
/// fetch for an [`ItemSummary`]'s `texture_asset` paths (a material item's
/// swatch image), with the same size cap every container read applies.
pub fn read_item_asset(bytes: &[u8], path: &str) -> Result<Vec<u8>, LoadError> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| container_error(bytes))?;
    zip_read_entry(&mut zip, path)
}

#[cfg(test)]
mod name_compat_tests {
    use super::{ComponentDto, GroupDto, InstanceDto, ObjectDto};

    /// v1 manifests have no `name` field on tree entries. The `#[serde(default)]`
    /// attributes must let them deserialize, defaulting the name to `None`, so
    /// pre-naming `.hew` files keep loading after the v2 bump.
    #[test]
    fn dtos_default_name_to_none_for_v1_manifests() {
        let obj: ObjectDto =
            serde_json::from_str(r#"{"id":0,"geometry":"geometry/obj_0.bin"}"#).unwrap();
        assert!(obj.name.is_none());

        let grp: GroupDto = serde_json::from_str(r#"{"id":0,"members":[]}"#).unwrap();
        assert!(grp.name.is_none());

        let comp: ComponentDto = serde_json::from_str(r#"{"id":0,"members":[]}"#).unwrap();
        assert!(comp.name.is_none());

        let inst: InstanceDto =
            serde_json::from_str(r#"{"id":0,"def":0,"pose":[1,0,0,0,0,1,0,0,0,0,1,0]}"#).unwrap();
        assert!(inst.name.is_none());
    }

    /// A present `name` round-trips through serde.
    #[test]
    fn dto_name_round_trips() {
        let obj: ObjectDto =
            serde_json::from_str(r#"{"id":0,"geometry":"g.bin","name":"Counter_Base"}"#).unwrap();
        assert_eq!(obj.name.as_deref(), Some("Counter_Base"));
    }
}

#[cfg(test)]
mod planarity_flag_tests {
    use crate::topo::Object;
    use crate::{Point3, tol};

    /// The v3 geometry buffer round-trips an imported object's wider planarity
    /// tolerance, so a near-planar face still validates after load (#35). A
    /// strict native object round-trips at `PLANE_DIST`.
    #[test]
    fn imported_planarity_tol_round_trips() {
        // Unit box with the top quad bent 1e-5 m (>PLANE_DIST, <IMPORT_PLANE_DIST).
        let positions = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(0.0, 0.0, 1.0),
            Point3::new(1.0, 0.0, 1.0),
            Point3::new(1.0, 1.0, 1.0 + 1e-5),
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
        let mats = vec![None; faces.len()];
        let frames = vec![None; faces.len()];
        let imported = Object::from_polygons_with_materials_and_frames_import(
            &positions, &faces, &mats, &frames,
        )
        .expect("import build");
        assert_eq!(imported.planarity_tol, tol::IMPORT_PLANE_DIST);

        let bytes = imported.encode(&|_| 0);
        let decoded = Object::decode(&bytes, &|_| None).expect("decode v3 import buffer");
        assert_eq!(
            decoded.planarity_tol,
            tol::IMPORT_PLANE_DIST,
            "imported flag must survive save/load"
        );
        decoded
            .validate()
            .expect("decoded import object validates at its restored tolerance");

        // A strict native object round-trips at PLANE_DIST (flag = 0).
        let native = Object::tetrahedron();
        assert_eq!(native.planarity_tol, tol::PLANE_DIST);
        let nb = native.encode(&|_| 0);
        let nd = Object::decode(&nb, &|_| None).unwrap();
        assert_eq!(nd.planarity_tol, tol::PLANE_DIST);
    }
}

/// One face's per-edge claims: the outer loop's, then each hole's.
type ClaimLists = (
    Vec<Option<crate::sketch::CurveGeom>>,
    Vec<Vec<Option<crate::sketch::CurveGeom>>>,
);

/// Reads one per-face claim block (the v5 edge-curve shape: a `u8` "any"
/// flag; when 1, a `u8` flag + optional 4×f64 entry per outer edge then per
/// hole edge). `what` names the claim in error messages.
fn read_claim_block(
    r: &mut ByteReader<'_>,
    outer_len: usize,
    holes: &[Vec<usize>],
    what: &'static str,
) -> Result<ClaimLists, DecodeError> {
    let any = r.read_u8()?;
    if any == 0 {
        return Ok((Vec::new(), Vec::new()));
    }
    if any != 1 {
        return Err(DecodeError::Corrupt {
            offset: r.pos - 1,
            what: if what == "polygon" {
                "polygon-claims flag must be 0 or 1"
            } else {
                "claims flag must be 0 or 1"
            },
        });
    }
    let read_edge =
        |r: &mut ByteReader<'_>| -> Result<Option<crate::sketch::CurveGeom>, DecodeError> {
            match r.read_u8()? {
                0 => Ok(None),
                1 => {
                    let cx = r.read_f64()?;
                    let cy = r.read_f64()?;
                    let cz = r.read_f64()?;
                    let radius = r.read_f64()?;
                    if !radius.is_finite() || radius <= crate::tol::POINT_MERGE {
                        return Err(DecodeError::Corrupt {
                            offset: r.pos - 8,
                            what: "claim radius must be finite and positive",
                        });
                    }
                    Ok(Some(crate::sketch::CurveGeom {
                        center: Point3::new(cx, cy, cz),
                        radius,
                    }))
                }
                _ => Err(DecodeError::Corrupt {
                    offset: r.pos - 1,
                    what: "claim flag must be 0 or 1",
                }),
            }
        };
    r.require_items(outer_len, 1)?;
    let mut oc = r.allocate_vec(outer_len)?;
    for _ in 0..outer_len {
        oc.push(read_edge(r)?);
    }
    let mut hc = r.allocate_vec(holes.len())?;
    for hole in holes {
        r.require_items(hole.len(), 1)?;
        let mut this = r.allocate_vec(hole.len())?;
        for _ in 0..hole.len() {
            this.push(read_edge(r)?);
        }
        hc.push(this);
    }
    Ok((oc, hc))
}

#[cfg(test)]
mod small_ring_tests {
    use super::*;

    fn tri(o: [f64; 3], s: f64) -> Vec<Point3> {
        vec![
            Point3::new(o[0], o[1], o[2]),
            Point3::new(o[0] + s, o[1], o[2]),
            Point3::new(o[0], o[1] + 2.0 * s, o[2] + 0.5 * s),
        ]
    }

    #[test]
    fn a_sub_micron_triangle_spans_a_plane() {
        let ring = tri([0.0127, 0.0126, 0.0045], 4e-7);
        let p = outer_ring_plane(&ring, true).expect("well defined");
        for q in &ring {
            assert!(p.signed_distance(*q).abs() <= crate::tol::PLANE_DIST);
        }
        let expect = Plane::from_polygon(&tri([0.0, 0.0, 0.0], 1.0)).unwrap();
        assert!((p.normal() - expect.normal()).length() < 1e-6);
    }

    #[test]
    fn a_collinear_ring_does_not() {
        let ring = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1e-7, 0.0, 0.0),
            Point3::new(3e-7, 0.0, 0.0),
        ];
        assert!(outer_ring_plane(&ring, true).is_err());
    }

    #[test]
    fn moving_a_small_ring_keeps_its_verdict() {
        for s in [4e-7, 2e-8] {
            assert!(outer_ring_plane(&tri([0.0127, 0.0126, 0.0045], s), true).is_ok());
            assert!(outer_ring_plane(&tri([1700.0, -2300.0, 900.0], s), true).is_ok());
        }
        for s in [3e-9, 5e-10] {
            assert!(outer_ring_plane(&tri([0.0127, 0.0126, 0.0045], s), true).is_err());
            assert!(outer_ring_plane(&tri([1700.0, -2300.0, 900.0], s), true).is_err());
        }
    }

    /// Native geometry has no small-ring allowance: a ring under the area
    /// floor keeps a plane only by the width floor
    /// ([`crate::tol::MIN_FACE_WIDTH`]), which the 0.4 µm triangle (about
    /// 0.3 µm wide) clears. A sliver with long enough edges and shape for
    /// the imported allowance but narrower than 10 nm has none natively.
    #[test]
    fn native_geometry_keeps_the_area_and_width_floors() {
        assert!(outer_ring_plane(&tri([0.0127, 0.0126, 0.0045], 4e-7), false).is_ok());
        assert!(outer_ring_plane(&tri([0.0127, 0.0126, 0.0045], 2e-6), false).is_ok());
        let sliver = vec![
            Point3::new(0.0127, 0.0126, 0.0045),
            Point3::new(0.0127 + 1e-6, 0.0126, 0.0045),
            Point3::new(0.0127 + 5e-7, 0.0126 + 5e-9, 0.0045),
        ];
        assert!(outer_ring_plane(&sliver, true).is_ok());
        assert!(outer_ring_plane(&sliver, false).is_err());
    }

    #[test]
    fn a_small_sliver_does_not_span_a_plane() {
        let ring = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1e-6, 0.0, 0.0),
            Point3::new(5e-7, 1e-13, 0.0),
        ];
        assert!(outer_ring_plane(&ring, true).is_err());
    }
}

#[cfg(test)]
mod face_plane_writer_tests {
    use crate::math::{Plane, Point3, Vec3};
    use crate::topo::Object;

    fn cube() -> Object {
        let positions: Vec<Point3> = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [0.0, 1.0, 1.0],
        ]
        .into_iter()
        .map(|[x, y, z]| Point3::new(x, y, z))
        .collect();
        let faces: Vec<Vec<usize>> = vec![
            vec![4, 5, 6, 7],
            vec![0, 3, 2, 1],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ];
        Object::from_polygons(&positions, &faces).unwrap()
    }

    /// A face carrying a plane the reader would refuse (its points 10 nm
    /// off it, or the plane facing against its loop's winding: states only
    /// an invalid object has) is written for the refit, flag 0, as if it
    /// carried the refit: the buffer is the plain cube's bytes, it reopens
    /// valid, and it saves to the same bytes again.
    #[test]
    fn a_plane_the_reader_would_refuse_is_written_as_the_refit() {
        let plain = cube().encode(&|_| 0);
        let mut obj = cube();
        let ids: Vec<_> = obj.faces.keys().collect();
        let top = ids
            .iter()
            .copied()
            .find(|&f| obj.faces[f].plane.normal().z > 0.5)
            .unwrap();
        let bottom = ids
            .iter()
            .copied()
            .find(|&f| obj.faces[f].plane.normal().z < -0.5)
            .unwrap();
        obj.faces[top].plane =
            Plane::from_unit_normal_offset(Vec3::new(0.0, 0.0, 1.0), 1.0 + 1e-8).unwrap();
        obj.faces[bottom].plane = obj.faces[bottom].plane.flipped();
        assert!(obj.validate().is_err(), "the state is invalid");
        let bytes = obj.encode(&|_| 0);
        assert_eq!(bytes, plain, "both faces written as flag 0");
        let back = Object::decode(&bytes, &|_| None).unwrap();
        back.validate().unwrap();
        assert_eq!(back.encode(&|_| 0), bytes, "re-saves to the same bytes");
    }

    /// A face carrying an analytic-surface claim its geometry disagrees
    /// with (a state only an invalid object has, e.g. after a rotation far
    /// from the origin) is written without the claim: the buffer is the
    /// plain cube's bytes, it reopens valid instead of refusing the whole
    /// file, and it saves to the same bytes again. A claim the geometry
    /// does agree with is kept through the same round trip.
    #[test]
    fn a_surface_claim_the_reader_would_refuse_is_written_without_it() {
        use crate::topo::SurfaceRef;
        let plain = cube().encode(&|_| 0);
        let mut obj = cube();
        let ids: Vec<_> = obj.faces.keys().collect();
        let top = ids
            .iter()
            .copied()
            .find(|&f| obj.faces[f].plane.normal().z > 0.5)
            .unwrap();
        let bottom = ids
            .iter()
            .copied()
            .find(|&f| obj.faces[f].plane.normal().z < -0.5)
            .unwrap();
        // The top's corners sit between 9 and 10 m from this axis
        // (sqrt(81 + 1) to sqrt(100 + 1)), far past its 1 mm radius.
        obj.faces[top].surface = Some(SurfaceRef::Cylinder {
            axis_point: Point3::new(10.0, 10.0, 0.0),
            axis: Vec3::new(1.0, 0.0, 0.0),
            radius: 0.001,
        });
        assert!(obj.validate().is_err(), "the state is invalid");
        let bytes = obj.encode(&|_| 0);
        assert_eq!(bytes, plain, "the lying claim is not written");
        let back = Object::decode(&bytes, &|_| None).unwrap();
        back.validate().unwrap();
        assert!(back.faces.values().all(|f| f.surface.is_none()));
        assert_eq!(back.encode(&|_| 0), bytes, "re-saves to the same bytes");

        // A claim the bottom's chord facet satisfies survives.
        let mut kept = cube();
        let claim = SurfaceRef::Cylinder {
            axis_point: Point3::new(0.0, 0.5, 0.5),
            axis: Vec3::new(1.0, 0.0, 0.0),
            radius: 2.0,
        };
        kept.faces[bottom].surface = Some(claim);
        kept.validate().unwrap();
        let bytes = kept.encode(&|_| 0);
        assert_ne!(bytes, plain);
        let back = Object::decode(&bytes, &|_| None).unwrap();
        back.validate().unwrap();
        assert_eq!(
            back.faces
                .values()
                .filter(|f| f.surface == Some(claim))
                .count(),
            1
        );
    }

    /// A tracing subscriber that keeps the `faces` count of every
    /// `kernel::save` warning.
    struct SaveWarnings(std::sync::Arc<std::sync::Mutex<Vec<u64>>>);

    impl tracing::Subscriber for SaveWarnings {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            struct Faces(Option<u64>);
            impl tracing::field::Visit for Faces {
                fn record_u64(&mut self, field: &tracing::field::Field, value: u64) {
                    if field.name() == "faces" {
                        self.0 = Some(value);
                    }
                }
                fn record_debug(&mut self, _: &tracing::field::Field, _: &dyn std::fmt::Debug) {}
            }
            if event.metadata().target() == "kernel::save" {
                let mut v = Faces(None);
                event.record(&mut v);
                self.0.lock().unwrap().extend(v.0);
            }
        }
    }

    /// A 4 x 4 x 1 block with a 1 x 1 square tunnel through it: ten faces,
    /// the top and bottom each holding one hole.
    fn tunnelled_block() -> Object {
        let p = |x: f64, y: f64, z: f64| Point3::new(x, y, z);
        let mut positions = Vec::new();
        for z in [0.0, 1.0] {
            positions.extend([
                p(-2.0, -2.0, z),
                p(2.0, -2.0, z),
                p(2.0, 2.0, z),
                p(-2.0, 2.0, z),
            ]);
        }
        for z in [0.0, 1.0] {
            positions.extend([
                p(-0.5, -0.5, z),
                p(0.5, -0.5, z),
                p(0.5, 0.5, z),
                p(-0.5, 0.5, z),
            ]);
        }
        let faces: Vec<Vec<usize>> = vec![
            vec![4, 5, 6, 7],
            vec![0, 3, 2, 1],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
            vec![8, 12, 13, 9],
            vec![9, 13, 14, 10],
            vec![10, 14, 15, 11],
            vec![11, 15, 12, 8],
        ];
        let mut holes = vec![Vec::new(); faces.len()];
        holes[0] = vec![vec![12, 15, 14, 13]];
        holes[1] = vec![vec![8, 9, 10, 11]];
        Object::from_polygons_with_holes(&positions, &faces, &holes).unwrap()
    }

    /// A face's hole points are part of the check on its surface claim, and
    /// a face that loses both its plane and its claim is counted once in the
    /// save warning. The block's top carries a torus claim whose tube runs
    /// through the four outer corners (so the claim holds for the outer
    /// ring alone) but not through the hole's corners; its plane is also
    /// 10 nm off its points, so the writer drops the plane too. The bottom
    /// loses only its plane. The file opens, the top reopens a plain facet,
    /// and the warning counts two faces, not three.
    #[test]
    fn a_hole_that_fails_a_claim_drops_it_and_the_face_is_counted_once() {
        use crate::topo::SurfaceRef;
        let plain = tunnelled_block();
        plain.validate().unwrap();
        let plain_bytes = plain.encode(&|_| 0);

        let mut obj = tunnelled_block();
        let ids: Vec<_> = obj.faces.keys().collect();
        let top = ids
            .iter()
            .copied()
            .find(|&f| obj.faces[f].plane.normal().z > 0.5)
            .unwrap();
        let bottom = ids
            .iter()
            .copied()
            .find(|&f| obj.faces[f].plane.normal().z < -0.5)
            .unwrap();
        let claim = SurfaceRef::Torus {
            center: Point3::new(0.0, 0.0, 1.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            major_radius: 8.0_f64.sqrt(),
            minor_radius: 0.01,
        };
        let tol = obj.planarity_tol;
        let outer: Vec<Point3> = obj.loop_positions(obj.faces[top].outer_loop).collect();
        let hole: Vec<Point3> = obj.loop_positions(obj.faces[top].inner_loops[0]).collect();
        let both: Vec<Point3> = outer.iter().chain(&hole).copied().collect();
        let plane = obj.faces[top].plane;
        assert!(
            crate::surface::validate_face_claim(&claim, &plane, &outer, tol),
            "the claim holds for the outer ring alone"
        );
        assert!(
            !crate::surface::validate_face_claim(&claim, &plane, &both, tol),
            "and fails once the hole's points are counted"
        );
        obj.faces[top].surface = Some(claim);
        obj.faces[top].plane =
            Plane::from_unit_normal_offset(Vec3::new(0.0, 0.0, 1.0), 1.0 + 1e-8).unwrap();
        obj.faces[bottom].plane = obj.faces[bottom].plane.flipped();
        assert!(obj.validate().is_err(), "the state is invalid");

        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let bytes = tracing::subscriber::with_default(SaveWarnings(seen.clone()), || {
            // A parallel test can register the warning's callsite while no
            // subscriber is installed on its thread, which caches the callsite
            // as disabled for everyone. Creating a dispatcher makes tracing
            // recompute every callsite against all live subscribers, this
            // thread's included. A registration that lands after that
            // recompute can still hide the first warning, so write again
            // (the bytes do not change) until it is heard.
            let mut bytes = Vec::new();
            for _ in 0..8 {
                drop(tracing::Dispatch::new(
                    tracing::subscriber::NoSubscriber::default(),
                ));
                bytes = obj.encode(&|_| 0);
                if !seen.lock().unwrap().is_empty() {
                    break;
                }
            }
            bytes
        });
        assert_eq!(bytes, plain_bytes, "written as the plain block");
        assert_eq!(*seen.lock().unwrap(), vec![2], "two faces, each once");
        let back = Object::decode(&bytes, &|_| None).unwrap();
        back.validate().unwrap();
        assert!(back.faces.values().all(|f| f.surface.is_none()));
    }
}

#[cfg(test)]
mod canonical_rotation_tests {
    use super::*;
    use proptest::prelude::*;

    /// Rings drawn from a few distinct points, so equal positions, repeats
    /// and periodic rings (whose smallest rotation starts at several
    /// places) are common. `-0.0` and `0.0` are distinct under the
    /// bit-exact order and both appear.
    fn ring() -> impl Strategy<Value = Vec<Point3>> {
        let points = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(-0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 2.0, 0.0),
            Point3::new(1.0, 2.0, -3.0),
        ];
        let periodic =
            (prop::collection::vec(0usize..5, 1..6), 1usize..8).prop_map(move |(unit, times)| {
                (0..times)
                    .flat_map(|_| unit.iter().map(|&i| points[i]))
                    .collect::<Vec<_>>()
            });
        prop_oneof![
            prop::collection::vec(0usize..5, 0..40)
                .prop_map(move |idx| idx.iter().map(|&i| points[i]).collect()),
            prop::collection::vec(0usize..2, 0..40)
                .prop_map(move |idx| idx.iter().map(|&i| points[i + 2]).collect()),
            periodic,
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4096))]

        /// The linear scan returns the start the quadratic comparison
        /// returns on every ring, ties included, so the writer's output is
        /// unchanged.
        #[test]
        fn linear_rotation_matches_the_quadratic_reference(ring in ring()) {
            prop_assert_eq!(canonical_rotation(&ring), canonical_rotation_quadratic(&ring));
        }
    }

    #[test]
    fn rotation_of_small_and_uniform_rings() {
        let p = Point3::new(1.0, 1.0, 1.0);
        let q = Point3::new(2.0, 1.0, 1.0);
        assert_eq!(canonical_rotation(&[]), 0);
        assert_eq!(canonical_rotation(&[p]), 0);
        assert_eq!(canonical_rotation(&[p; 7]), 0);
        assert_eq!(canonical_rotation(&[q, p, q, p]), 1);
        assert_eq!(canonical_rotation(&[q, q, p, q, p]), 2);
    }

    /// A ring of 200 000 equal points, or of two points alternating, is
    /// rotated in a moment.
    #[test]
    fn long_degenerate_rings_rotate_in_linear_time() {
        let p = Point3::new(1.0, 1.0, 1.0);
        let q = Point3::new(2.0, 1.0, 1.0);
        let start = std::time::Instant::now();
        assert_eq!(canonical_rotation(&vec![p; 200_000]), 0);
        let alt: Vec<Point3> = (0..200_000)
            .map(|i| if i % 2 == 0 { q } else { p })
            .collect();
        assert_eq!(canonical_rotation(&alt), 1);
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
    }
}
