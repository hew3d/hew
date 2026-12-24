//! The drafting engine across the wasm boundary (docs/design/unified-drafting.md
//! §4, §6): one open draft at a time, edited with sketch-level calls and
//! lowered as one undo step. A third `#[wasm_bindgen] impl Scene` block,
//! kept out of `lib.rs` for size; it reaches the handle's private `doc`
//! like any child module.
//!
//! Boundary conventions:
//! - Every point and length crossing here is in WORLD space. An `*_in_instance`
//!   draft stores the instance pose on the open draft and maps every later
//!   argument through its inverse and every returned point through it.
//! - A draft handle is a counter value (`u64`), refused with `StaleDraft` once
//!   the draft ended, was cancelled, or the document was replaced.
//! - Keys ([`kernel::edge_key`] and friends) are 64-bit hashes: they cross
//!   JSON as lowercase 16-digit hex strings, never numbers, and cross the
//!   call boundary as `u64`. Object/sketch/face ids ride JSON as numbers,
//!   exactly as `sketch_unit_keys` does.

use kernel::{
    ComponentId, DraftStore, FaceId, ObjectId, Plane, PlaneUnits, Point3, Sketch, SketchEdgeId,
    SketchId, Transform, Vec3,
};
use slotmap::{Key, KeyData};
use wasm_bindgen::prelude::*;

use crate::{
    ApiError, Scene, SegmentAddedJs, api_err, doc_err, instance_id, object_id, parse_affine,
    recording, sketch_id, stale,
};

/// An instance pose, both ways (definition-local to world, and back).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pose {
    fwd: Transform,
    inv: Transform,
}

impl Pose {
    fn to_local(self, p: Point3) -> Point3 {
        self.inv.apply_point(p)
    }

    fn to_world(self, p: Point3) -> Point3 {
        self.fwd.apply_point(p)
    }

    /// The pose's uniform scale, or the typed refusal under non-uniform
    /// scale (a world-space length cannot map unambiguously).
    fn scale(&self) -> Result<f64, ApiError> {
        self.fwd.similarity_scale().ok_or_else(|| {
            ApiError::new(
                "AmbiguousInstanceScale",
                "the instance pose is not a similarity; a length cannot map through it",
            )
        })
    }

    /// A world transform as the equivalent definition-local one.
    fn local_transform(&self, world: &Transform) -> Transform {
        self.fwd.then(world).then(&self.inv)
    }
}

/// One replayable draft call, as received (the duplicate-draw twin
/// re-issues these into a detached draft; docs/design/duplicate-draw-twin.md D2).
#[derive(Debug, Clone)]
enum TwinCall {
    AddSegment([f64; 3], [f64; 3]),
    BeginCurveWith([f64; 3], f64),
    BeginPolygonWith([f64; 3], f64),
    BeginCurve,
    EndCurve,
}

/// The open draft's session record.
#[derive(Debug, Clone)]
pub(crate) struct OpenDraft {
    handle: u64,
    pose: Option<Pose>,
    /// The draft's label, plane and frame: where a twin is drawn.
    label: String,
    plane: Plane,
    frame: Option<ComponentId>,
    /// `draft_twin_if_unchanged` was called.
    twin: bool,
    /// The replayable calls so far.
    calls: Vec<TwinCall>,
    /// A call that cannot be replayed into an empty draft changed the
    /// working sketch.
    unusable: bool,
}

/// What a drafting context lifts (detached shapes §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DraftScope {
    /// The plane's arrangement: its drawing and the objects taking part.
    Plane,
    /// A detached shape's own context, nothing else on the plane taking
    /// part: `Some(s)` is detached sketch `s` alone; `None` draws ONE new
    /// detached sketch ([`Scene::draft_begin_detached`]).
    Detached(Option<SketchId>),
}

/// Which form of context JSON a [`DraftCtx`] was resolved from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CtxForm {
    /// `{"plane":[..]}`, optionally with `"instance"`.
    Plane,
    /// `{"plane":[..],"object":id}`: one object's own drawing.
    ObjectPlane,
    /// `{"face":{..}}`, optionally with `"instance"`.
    Face,
    /// `{"sketch":id}`, optionally with `"instance"`.
    Sketch,
}

/// A resolved drafting context: the plane in its frame, the frame, the
/// instance pose (if any), the objects that take part, what it lifts, the
/// form it was given in, and the instance it was seen through.
struct DraftCtx {
    plane: Plane,
    frame: Option<ComponentId>,
    pose: Option<Pose>,
    objects: Vec<ObjectId>,
    scope: DraftScope,
    form: CtxForm,
    instance: Option<u64>,
    /// The Object whose face a `{"face":..}` context addresses; `None` for
    /// every other form. A face of a frozen Object opens its draft
    /// detached ([`kernel::Document::face_draw_detaches`]).
    addressed: Option<ObjectId>,
}

fn p3(a: [f64; 3]) -> Point3 {
    Point3::new(a[0], a[1], a[2])
}

fn triple(v: &[f64], what: &str) -> Result<[f64; 3], ApiError> {
    let a: &[f64; 3] = v
        .try_into()
        .map_err(|_| ApiError(format!("BadVector: {what} must be an xyz triple")))?;
    if a.iter().any(|x| !x.is_finite()) {
        return Err(ApiError(format!(
            "BadVector: {what} must be finite numbers"
        )));
    }
    Ok(*a)
}

fn hex(key: u64) -> String {
    format!("{key:016x}")
}

/// The numbers a listing names `plane` by: `[px,py,pz,nx,ny,nz]`, its point
/// closest to the world origin and its unit normal.
fn plane_numbers(plane: &Plane) -> [f64; 6] {
    let n = plane.normal();
    let o = Point3::ORIGIN + n * (-plane.signed_distance(Point3::ORIGIN));
    [o.x, o.y, o.z, n.x, n.y, n.z]
}

/// The plane a `{"plane":[px,py,pz,nx,ny,nz]}` context names. The one
/// constructor every plane context goes through, so a listing that keys
/// against the plane a context will rebuild ([`Scene::plane_units_all_json`])
/// and the draft opened on that context resolve the identical plane.
fn plane_of_ctx_numbers(v: [f64; 6]) -> Result<Plane, ApiError> {
    Plane::from_point_normal(Point3::new(v[0], v[1], v[2]), Vec3::new(v[3], v[4], v[5]))
        .map_err(|e| api_err(&e, &e))
}

/// JavaScript's `Math.round`: the nearest integer, a half rounding up
/// (toward +infinity), unlike [`f64::round`] (away from zero).
fn js_round(x: f64) -> f64 {
    let f = x.floor();
    if x - f >= 0.5 { f + 1.0 } else { f }
}

/// `Math.hypot` of three finite numbers as V8 and JavaScriptCore compute it:
/// scaled by the largest magnitude, squares summed with Kahan compensation.
fn js_hypot3(a: f64, b: f64, c: f64) -> f64 {
    let abs = [a.abs(), b.abs(), c.abs()];
    let max = abs.iter().copied().fold(0.0, f64::max);
    if max == 0.0 {
        return 0.0;
    }
    let (mut sum, mut compensation) = (0.0f64, 0.0f64);
    for x in abs {
        let n = x / max;
        let summand = n * n - compensation;
        let preliminary = sum + summand;
        compensation = (preliminary - sum) - summand;
        sum = preliminary;
    }
    sum.sqrt() * max
}

/// The context numbers the app builds from a listed plane's numbers `e`
/// (`canonicalPlane` in `app/src/tools/planeUnits.ts`, step for step in
/// JavaScript's arithmetic): the unit normal and the closest point, rounded
/// to 1e-12 with -0 folded to 0. `None` for a degenerate normal. The
/// Outliner opens its edits on exactly this context, so the whole-document
/// listing keys against the plane rebuilt from it (#103).
fn app_ctx_numbers(e: [f64; 6]) -> Option<[f64; 6]> {
    let r12 = |x: f64| {
        let v = js_round(x * 1e12) / 1e12;
        if v == 0.0 { 0.0 } else { v }
    };
    let len = js_hypot3(e[3], e[4], e[5]);
    if !(len > 0.0 && len.is_finite()) {
        return None;
    }
    let (nx, ny, nz) = (r12(e[3] / len), r12(e[4] / len), r12(e[5] / len));
    let d = e[0] * nx + e[1] * ny + e[2] * nz;
    Some([r12(nx * d), r12(ny * d), r12(nz * d), nx, ny, nz])
}

/// Who takes part on some planes of the world frame, as of one state of the
/// document (`Scene::plane_participants`).
pub(crate) struct PlaneParticipants {
    /// The document's epoch and open sessions the answers are for.
    state: (u64, Vec<kernel::NodeId>),
    /// By the bits of a plane's context numbers ([`app_ctx_numbers`]).
    on: std::collections::BTreeMap<[u64; 6], Vec<ObjectId>>,
}

fn world_json(pose: Option<Pose>, p: Point3) -> serde_json::Value {
    let w = pose.map_or(p, |pz| pz.to_world(p));
    serde_json::json!([w.x, w.y, w.z])
}

fn stale_draft() -> ApiError {
    stale("StaleDraft", "draft")
}

/// Parses a context's JSON.
fn parse_ctx(ctx_json: &str) -> Result<serde_json::Value, ApiError> {
    serde_json::from_str(ctx_json)
        .map_err(|e| ApiError(format!("BadContext: malformed context JSON: {e}")))
}

/// The form of a context's JSON, as [`Scene::ctx_from_json`] reads it
/// (`plane` before `face` before `sketch`); `None` for none of them.
fn ctx_form(v: &serde_json::Value) -> Option<CtxForm> {
    if v.get("plane").is_some() {
        Some(match v.get("object") {
            None | Some(serde_json::Value::Null) => CtxForm::Plane,
            Some(_) => CtxForm::ObjectPlane,
        })
    } else if v.get("face").is_some() {
        Some(CtxForm::Face)
    } else if v.get("sketch").is_some() {
        Some(CtxForm::Sketch)
    } else {
        None
    }
}

/// Distance from `p` to the segment `a`-`b`.
fn dist_to_segment(p: Point3, a: Point3, b: Point3) -> f64 {
    let ab = b - a;
    let len2 = ab.length_squared();
    let t = if len2 <= 0.0 {
        0.0
    } else {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    };
    (p - (a + ab * t)).length()
}

/// Whether `p` lies inside the polygon `ring` (even-odd, projected along
/// the dominant axis of `normal`).
fn in_ring(p: Point3, ring: &[Point3], normal: Vec3) -> bool {
    let (ax, ay, az) = (normal.x.abs(), normal.y.abs(), normal.z.abs());
    let proj = |q: Point3| -> (f64, f64) {
        if az >= ax && az >= ay {
            (q.x, q.y)
        } else if ay >= ax {
            (q.x, q.z)
        } else {
            (q.y, q.z)
        }
    };
    let (px, py) = proj(p);
    let mut inside = false;
    let n = ring.len();
    for i in 0..n {
        let (x1, y1) = proj(ring[i]);
        let (x2, y2) = proj(ring[(i + 1) % n]);
        if (y1 > py) != (y2 > py) && px < (x2 - x1) * (py - y1) / (y2 - y1) + x1 {
            inside = !inside;
        }
    }
    inside
}

/// The area of the polygon `ring` (its Newell normal along `normal`).
fn ring_area(ring: &[Point3], normal: Vec3) -> f64 {
    let n = ring.len();
    let mut acc = Vec3::new(0.0, 0.0, 0.0);
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        acc = acc
            + Vec3::new(
                (a.y - b.y) * (a.z + b.z),
                (a.z - b.z) * (a.x + b.x),
                (a.x - b.x) * (a.y + b.y),
            );
    }
    (acc.dot(normal) * 0.5).abs()
}

impl Scene {
    /// Resolves instance `instance` to its definition and pose.
    fn draft_instance_pose(&self, instance: u64) -> Result<(ComponentId, Pose), ApiError> {
        let iid = instance_id(instance);
        let def = self
            .doc
            .instance_def(iid)
            .filter(|_| !self.hidden_instances.contains(&iid))
            .ok_or_else(|| stale("UnknownInstance", "instance"))?;
        let fwd = self
            .doc
            .instance_pose(iid)
            .ok_or_else(|| stale("UnknownInstance", "instance"))?;
        let inv = fwd.inverse().map_err(|e| api_err(&e, &e))?;
        Ok((def, Pose { fwd, inv }))
    }

    /// The objects that take part in a draft on `plane` in `frame`: those
    /// with a face on it, narrowed to an open editing session's own in the
    /// session frame ([`kernel::Document::draft_participants`], v1.5
    /// decisions D1), minus this session's hidden objects.
    fn draft_participants(&self, plane: Plane, frame: Option<ComponentId>) -> Vec<ObjectId> {
        self.not_hidden(self.doc.draft_participants(plane, frame))
    }

    fn not_hidden(&self, objects: Vec<ObjectId>) -> Vec<ObjectId> {
        objects
            .into_iter()
            .filter(|o| !self.hidden_objects.contains(o))
            .collect()
    }

    fn participants_state(&self) -> (u64, Vec<kernel::NodeId>) {
        (self.doc.document_epoch(), self.doc.session_stack())
    }

    /// Finds who takes part on every plane an object carries drawing on, at
    /// once. The app lists those planes one by one after the whole listing,
    /// and each of a thousand walked every face of the model.
    fn keep_participants(&self) {
        let mut planes: std::collections::BTreeMap<[u64; 6], Plane> = Default::default();
        for id in self.doc.visible_object_ids() {
            for plane in self.doc.object_drawing_planes(id) {
                if let Some(c) = app_ctx_numbers(plane_numbers(&plane))
                    && let Ok(named) = plane_of_ctx_numbers(c)
                {
                    planes.insert(c.map(f64::to_bits), named);
                }
            }
        }
        let named: Vec<Plane> = planes.values().copied().collect();
        let on = planes
            .into_keys()
            .zip(self.doc.draft_participants_on_each(&named, None))
            .collect();
        let state = self.participants_state();
        *self.plane_participants.borrow_mut() = Some(PlaneParticipants { state, on });
    }

    /// Who takes part on the world plane a context names by `numbers`, when
    /// [`Scene::keep_participants`] found it and nothing changed since.
    fn kept_participants(&self, numbers: [f64; 6]) -> Option<Vec<ObjectId>> {
        let kept = self.plane_participants.borrow();
        let kept = kept
            .as_ref()
            .filter(|k| k.state == self.participants_state())?;
        let objects = kept.on.get(&numbers.map(f64::to_bits))?;
        Some(self.not_hidden(objects.clone()))
    }

    fn ctx_plane(&self, world: [f64; 6], instance: Option<u64>) -> Result<DraftCtx, ApiError> {
        let plane = plane_of_ctx_numbers(world)?;
        let (plane, frame, pose) = match instance {
            Some(i) => {
                let (def, pose) = self.draft_instance_pose(i)?;
                // Side-keeping, as `begin_sketch_on_plane_in_instance`
                // maps it: the local plane's normal is the pose-inverse
                // image of the user's up, under a mirrored pose too.
                let local = pose
                    .inv
                    .apply_plane_keeping_side(&plane)
                    .map_err(|e| api_err(&e, &e))?;
                (local, Some(def), Some(pose))
            }
            None => (plane, None, None),
        };
        let kept = if instance.is_none() {
            self.kept_participants(world)
        } else {
            None
        };
        let objects = kept.unwrap_or_else(|| self.draft_participants(plane, frame));
        Ok(DraftCtx {
            plane,
            frame,
            pose,
            objects,
            scope: DraftScope::Plane,
            form: CtxForm::Plane,
            instance,
            addressed: None,
        })
    }

    /// One object's own drawing: `plane` in the object's own frame (a
    /// definition member's local space), and the object as the only
    /// participant — how a renderer lists the drawing it overlays on that
    /// object's shared geometry.
    fn ctx_object_plane(&self, local: [f64; 6], object: u64) -> Result<DraftCtx, ApiError> {
        let oid = object_id(object);
        if self.doc.object(oid).is_none() {
            return Err(stale("UnknownObject", "object"));
        }
        let plane = Plane::from_point_normal(
            Point3::new(local[0], local[1], local[2]),
            Vec3::new(local[3], local[4], local[5]),
        )
        .map_err(|e| api_err(&e, &e))?;
        Ok(DraftCtx {
            plane,
            frame: self.doc.object_owner_component(oid),
            pose: None,
            objects: vec![oid],
            scope: DraftScope::Plane,
            form: CtxForm::ObjectPlane,
            instance: None,
            addressed: None,
        })
    }

    /// A face's context: its plane and the object's frame, with the plane's
    /// participants. While an editing session is open, a face of an object
    /// outside it resolves to the session frame's plane context there (the
    /// object takes no part, v1.5 decisions D1): drawing on an outside face
    /// makes the session's free drawing on that plane.
    fn ctx_face(
        &self,
        object: u64,
        face: u64,
        instance: Option<u64>,
    ) -> Result<DraftCtx, ApiError> {
        let oid = object_id(object);
        if self.hidden_objects.contains(&oid) {
            return Err(stale("UnknownObject", "object"));
        }
        let obj = self
            .doc
            .object(oid)
            .ok_or_else(|| stale("UnknownObject", "object"))?;
        let plane = obj
            .faces()
            .get(FaceId::from(KeyData::from_ffi(face)))
            .ok_or_else(|| stale("UnknownFace", "face"))?
            .plane;
        let owner = self.doc.object_owner_component(oid);
        let (frame, pose) = match instance {
            Some(i) => {
                let (def, pose) = self.draft_instance_pose(i)?;
                if owner != Some(def) {
                    return Err(ApiError::new(
                        "UnknownObject",
                        "the object is not a member of the instance's definition",
                    ));
                }
                (Some(def), Some(pose))
            }
            None => (owner, None),
        };
        let objects = self.draft_participants(plane, frame);
        Ok(DraftCtx {
            plane,
            frame,
            pose,
            objects,
            scope: DraftScope::Plane,
            form: CtxForm::Face,
            instance,
            addressed: Some(oid),
        })
    }

    /// A sketch's context: its plane and frame. A plain sketch's context is
    /// the whole plane's arrangement; a detached sketch's is the sketch
    /// alone (detached shapes D5), with no object taking part. A sketch of
    /// the session frame outside an open editing session is refused
    /// `ExplodeSessionScope` (v1.5 decisions D1; selection is
    /// session-scoped, so the app never names one).
    fn ctx_sketch(&self, sketch: u64, instance: Option<u64>) -> Result<DraftCtx, ApiError> {
        let sid = sketch_id(sketch);
        let sk = self
            .doc
            .sketch(sid)
            .ok_or_else(|| stale("UnknownSketch", "sketch"))?;
        if instance.is_none() && !self.doc.draft_scope_holds_sketch(sid) {
            return Err(doc_err(kernel::DocumentError::ExplodeSessionScope));
        }
        let (plane, detached) = (sk.plane(), sk.detached());
        let owner = self.doc.sketch_owner_component(sid);
        let (frame, pose) = match instance {
            Some(i) => {
                let (def, pose) = self.draft_instance_pose(i)?;
                if owner != Some(def) {
                    return Err(ApiError::new(
                        "UnknownSketch",
                        "the sketch is not owned by the instance's definition",
                    ));
                }
                (Some(def), Some(pose))
            }
            None => (owner, None),
        };
        let (objects, scope) = if detached {
            (Vec::new(), DraftScope::Detached(Some(sid)))
        } else {
            (self.draft_participants(plane, frame), DraftScope::Plane)
        };
        Ok(DraftCtx {
            plane,
            frame,
            pose,
            objects,
            scope,
            form: CtxForm::Sketch,
            instance,
            addressed: None,
        })
    }

    /// Parses a `{"plane":[..]} | {"face":{..}} | {"sketch":id}` context,
    /// each with an optional `"instance"` (or `{"plane":[..],"object":id}`).
    /// A detached sketch's context is that sketch alone.
    fn ctx_from_json(&self, ctx_json: &str) -> Result<DraftCtx, ApiError> {
        self.ctx_from_value(&parse_ctx(ctx_json)?)
    }

    /// [`Scene::ctx_from_json`] of the parsed JSON.
    fn ctx_from_value(&self, v: &serde_json::Value) -> Result<DraftCtx, ApiError> {
        let instance = match v.get("instance") {
            None | Some(serde_json::Value::Null) => None,
            Some(i) => Some(i.as_u64().ok_or_else(|| {
                ApiError::new("BadContext", "instance must be an unsigned integer id")
            })?),
        };
        let id = |x: &serde_json::Value, what: &str| {
            x.as_u64().ok_or_else(|| {
                ApiError(format!("BadContext: {what} must be an unsigned integer id"))
            })
        };
        if let Some(p) = v.get("plane") {
            let nums: Vec<f64> = p
                .as_array()
                .map(|a| a.iter().filter_map(serde_json::Value::as_f64).collect())
                .unwrap_or_default();
            let arr: [f64; 6] = nums
                .as_slice()
                .try_into()
                .map_err(|_| ApiError::new("BadContext", "plane must be [px,py,pz,nx,ny,nz]"))?;
            if arr.iter().any(|x| !x.is_finite()) {
                return Err(ApiError::new("BadContext", "plane must be finite numbers"));
            }
            match v.get("object") {
                None | Some(serde_json::Value::Null) => self.ctx_plane(arr, instance),
                Some(o) if instance.is_none() => self.ctx_object_plane(arr, id(o, "object")?),
                Some(_) => Err(ApiError::new(
                    "BadContext",
                    "\"object\" and \"instance\" cannot be combined",
                )),
            }
        } else if let Some(f) = v.get("face") {
            self.ctx_face(
                id(&f["object"], "face.object")?,
                id(&f["face"], "face.face")?,
                instance,
            )
        } else if let Some(s) = v.get("sketch") {
            self.ctx_sketch(id(s, "sketch")?, instance)
        } else {
            Err(ApiError::new(
                "BadContext",
                "context must name a \"plane\", \"face\", or \"sketch\"",
            ))
        }
    }

    /// Opens the draft for `ctx` and returns its handle. `handle` is the
    /// counter value to use (replay passes the recorded one).
    fn draft_open(&mut self, ctx: DraftCtx, label: &str) -> Result<u64, ApiError> {
        // A document swap (load) drops the kernel's draft; forget ours too.
        if self.open_draft.is_some() && self.doc.draft_sketch().is_none() {
            self.open_draft = None;
        }
        // Drawing on a face of a frozen Object opens a NEW detached shape on
        // its plane (OW-1, v1.5 owner's items D1): the face is not cut, and
        // the shape pulls into a new Object. Only the draft is redirected;
        // the context stays a plane context, so the face's listing
        // (`plane_units_json`) is what it was.
        let detaches = ctx.scope == DraftScope::Plane
            && ctx
                .addressed
                .is_some_and(|o| self.doc.face_draw_detaches(o));
        match ctx.scope {
            DraftScope::Plane if detaches => self
                .doc
                .begin_draft_detached_new(ctx.plane, ctx.frame, label),
            DraftScope::Plane => self
                .doc
                .begin_draft(ctx.plane, ctx.frame, &ctx.objects, label),
            DraftScope::Detached(Some(s)) => self.doc.begin_draft_detached(s, label),
            DraftScope::Detached(None) => self
                .doc
                .begin_draft_detached_new(ctx.plane, ctx.frame, label),
        }
        .map_err(doc_err)?;
        self.next_draft_handle += 1;
        let handle = self.next_draft_handle;
        self.open_draft = Some(OpenDraft {
            handle,
            pose: ctx.pose,
            label: label.to_string(),
            plane: ctx.plane,
            frame: ctx.frame,
            twin: false,
            calls: Vec::new(),
            unusable: false,
        });
        Ok(handle)
    }

    /// Validates `draft` and returns its pose.
    fn draft_check(&mut self, draft: u64) -> Result<Option<Pose>, ApiError> {
        match &self.open_draft {
            Some(d) if d.handle == draft && self.doc.draft_sketch().is_some() => Ok(d.pose),
            Some(_) if self.doc.draft_sketch().is_none() => {
                self.open_draft = None;
                Err(stale_draft())
            }
            _ => Err(stale_draft()),
        }
    }

    /// Marks the open draft's call record unusable for a twin: a call that
    /// cannot be replayed into an empty detached draft changed its sketch.
    fn draft_mark_unusable(&mut self) {
        if let Some(d) = self.open_draft.as_mut() {
            d.unusable = true;
        }
    }

    /// Notes a replayable call on the open draft's record.
    fn draft_note_call(&mut self, call: TwinCall) {
        if let Some(d) = self.open_draft.as_mut() {
            d.calls.push(call);
        }
    }

    /// Draws the recorded calls of an ended, unchanged draft again into a
    /// new detached sketch on the same plane and frame, as one undo step
    /// (duplicate-draw twin D2). `None` leaves the document as it was (the
    /// detached draft is cancelled on any failure, D3). Nothing here is
    /// recorded: replaying the recorded `DraftEnd` reproduces it.
    fn draft_twin_redraw(&mut self, od: &OpenDraft) -> Option<kernel::DraftReport> {
        self.doc
            .begin_draft_detached_new(od.plane, od.frame, &od.label)
            .ok()?;
        self.open_draft = Some(OpenDraft {
            twin: false,
            calls: Vec::new(),
            ..od.clone()
        });
        let handle = od.handle;
        let mut ok = true;
        for call in &od.calls {
            let r = match call {
                TwinCall::AddSegment(a, b) => self.draft_edit(handle, false, |sk, pose| {
                    let (a, b) = (p3(*a), p3(*b));
                    let (a, b) = pose.map_or((a, b), |p| (p.to_local(a), p.to_local(b)));
                    sk.add_segment(a, b)
                        .map(|_| ())
                        .map_err(|e| api_err(&e, &e))
                }),
                TwinCall::BeginCurveWith(c, r) => {
                    self.draft_curve_with(handle, c, *r, kernel::SketchCurveKind::Circle)
                }
                TwinCall::BeginPolygonWith(c, r) => {
                    self.draft_curve_with(handle, c, *r, kernel::SketchCurveKind::Polygon)
                }
                TwinCall::BeginCurve => self.draft_edit(handle, false, |sk, _| {
                    sk.begin_curve();
                    Ok(())
                }),
                TwinCall::EndCurve => self.draft_edit(handle, false, |sk, _| {
                    sk.end_curve();
                    Ok(())
                }),
            };
            if r.is_err() {
                ok = false;
                break;
            }
        }
        let report = if ok { self.doc.end_draft().ok() } else { None };
        self.open_draft = None;
        match report {
            Some((report, change)) => {
                self.reconcile(&change);
                Some(report)
            }
            None => {
                self.doc.cancel_draft();
                None
            }
        }
    }

    /// Runs `f` on the draft's working sketch. With `backup`, a failing
    /// edit restores the sketch exactly (the kernel's strong guarantee
    /// held at this boundary even for multi-step edits).
    fn draft_edit<T>(
        &mut self,
        draft: u64,
        backup: bool,
        f: impl FnOnce(&mut Sketch, Option<Pose>) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        let pose = self.draft_check(draft)?;
        let sk = self.doc.draft_sketch_mut().ok_or_else(stale_draft)?;
        let saved = backup.then(|| sk.clone());
        let out = f(sk, pose);
        if let (Err(_), Some(saved)) = (&out, saved) {
            *sk = saved;
        }
        out
    }

    /// The working-sketch edges named by `keys`; refuses unknown keys.
    /// (A listed edge that another plane's line crosses in the draft's
    /// lift names every piece of it, [`kernel::Document::draft_edges_for_keys`].)
    fn draft_edges(&self, keys: &[u64]) -> Result<Vec<SketchEdgeId>, ApiError> {
        self.doc.draft_sketch().ok_or_else(stale_draft)?;
        let (edges, missing) = self.doc.draft_edges_for_keys(keys);
        if let Some(k) = missing.first() {
            return Err(ApiError(format!(
                "UnknownEdge: no draft edge has key {}",
                hex(*k)
            )));
        }
        Ok(edges)
    }

    /// The drawing a clipboard copy names ([`Scene::extract_clipboard`]):
    /// a JSON array of `{"sketch":id}` (a whole free sketch),
    /// `{"sketch":id,"islands":[id,..]}` (some islands of it; how a detached
    /// shape is named), or `{"ctx":<context>,"keys":["hex",..]}` (the edges
    /// a context's listing names by key, the context given as
    /// [`Scene::plane_units_json`] takes it, as a JSON object or a string
    /// holding one).
    ///
    /// # Errors
    /// `BadDrawing` for malformed JSON; `BadContext` for a bad context or a
    /// detached sketch's own context (name its islands instead); whatever a
    /// context refuses.
    pub(crate) fn drawn_sources(
        &self,
        drawing_json: &str,
    ) -> Result<Vec<kernel::DrawnSource>, ApiError> {
        let bad = |what: &str| ApiError(format!("BadDrawing: {what}"));
        let v: serde_json::Value = serde_json::from_str(drawing_json)
            .map_err(|e| bad(&format!("malformed drawing JSON: {e}")))?;
        let items = v
            .as_array()
            .ok_or_else(|| bad("drawing must be an array"))?;
        let mut out = Vec::with_capacity(items.len());
        for it in items {
            if let Some(ctx) = it.get("ctx") {
                let ctx = match ctx {
                    serde_json::Value::String(s) => parse_ctx(s)?,
                    other => other.clone(),
                };
                let ctx = self.ctx_from_value(&ctx)?;
                if ctx.scope != DraftScope::Plane {
                    return Err(ApiError::new(
                        "BadContext",
                        "a detached shape is named by {\"sketch\":id,\"islands\":[..]}",
                    ));
                }
                let keys = it
                    .get("keys")
                    .and_then(serde_json::Value::as_array)
                    .ok_or_else(|| bad("\"keys\" must be an array"))?
                    .iter()
                    .map(|k| match k {
                        serde_json::Value::String(s) => u64::from_str_radix(s, 16)
                            .map_err(|_| bad("a key must be a 16-digit hex string")),
                        other => other
                            .as_u64()
                            .ok_or_else(|| bad("a key must be a hex string")),
                    })
                    .collect::<Result<Vec<u64>, ApiError>>()?;
                out.push(kernel::DrawnSource::PlaneKeys {
                    plane: ctx.plane,
                    frame: ctx.frame,
                    objects: ctx.objects,
                    keys,
                });
            } else if let Some(s) = it.get("sketch") {
                let sid = sketch_id(
                    s.as_u64()
                        .ok_or_else(|| bad("\"sketch\" must be an unsigned integer id"))?,
                );
                match it.get("islands") {
                    None | Some(serde_json::Value::Null) => {
                        out.push(kernel::DrawnSource::Sketch(sid));
                    }
                    Some(list) => {
                        let islands = list
                            .as_array()
                            .ok_or_else(|| bad("\"islands\" must be an array"))?
                            .iter()
                            .map(|i| {
                                i.as_u64()
                                    .map(|i| kernel::SketchIslandId::from(KeyData::from_ffi(i)))
                                    .ok_or_else(|| bad("an island must be an unsigned integer id"))
                            })
                            .collect::<Result<Vec<_>, ApiError>>()?;
                        out.push(kernel::DrawnSource::Islands(sid, islands));
                    }
                }
            } else {
                return Err(bad("each entry names a \"ctx\" or a \"sketch\""));
            }
        }
        Ok(out)
    }

    fn draft_world_transform(
        pose: Option<Pose>,
        affine: &[f64],
    ) -> Result<([f64; 12], Transform), ApiError> {
        let rows = parse_affine(affine)?;
        let world = Transform::from_affine(&rows);
        let local = pose.map_or(world, |p| p.local_transform(&world));
        Ok((rows, local))
    }
}

#[wasm_bindgen]
impl Scene {
    // -------------------------------------------------------- lifecycle

    /// Opens the one draft on a world plane (ground = `0,0,0,0,0,1`) and
    /// returns its handle. Participants are the live, non-hidden objects
    /// with a face on the plane. Everything drawn until [`Scene::draft_end`]
    /// lowers as ONE undo step labeled `label`.
    ///
    /// # Errors
    /// `DegenerateVector` (normal too short), `DraftAlreadyOpen`, and
    /// whatever the lift refuses.
    // Scalar xyz args are deliberate boundary ergonomics (docs/dev/DEVELOPMENT.md).
    #[allow(clippy::too_many_arguments)]
    pub fn draft_begin_plane(
        &mut self,
        px: f64,
        py: f64,
        pz: f64,
        nx: f64,
        ny: f64,
        nz: f64,
        label: &str,
    ) -> Result<u64, ApiError> {
        self.ensure_not_busy()?;
        let ctx = self.ctx_plane([px, py, pz, nx, ny, nz], None)?;
        let handle = self.draft_open(ctx, label)?;
        recording::record(recording::RecordedCall::DraftBeginPlane {
            draft: handle,
            px,
            py,
            pz,
            nx,
            ny,
            nz,
            label: label.to_string(),
        });
        Ok(handle)
    }

    /// [`Scene::draft_begin_plane`] inside `instance`'s definition: the
    /// plane is in WORLD space and maps through the pose inverse; every
    /// later point of the draft is mapped likewise.
    // Scalar xyz args are deliberate boundary ergonomics (docs/dev/DEVELOPMENT.md).
    #[allow(clippy::too_many_arguments)]
    pub fn draft_begin_plane_in_instance(
        &mut self,
        instance: u64,
        px: f64,
        py: f64,
        pz: f64,
        nx: f64,
        ny: f64,
        nz: f64,
        label: &str,
    ) -> Result<u64, ApiError> {
        self.ensure_not_busy()?;
        let ctx = self.ctx_plane([px, py, pz, nx, ny, nz], Some(instance))?;
        let handle = self.draft_open(ctx, label)?;
        recording::record(recording::RecordedCall::DraftBeginPlaneInInstance {
            draft: handle,
            instance,
            px,
            py,
            pz,
            nx,
            ny,
            nz,
            label: label.to_string(),
        });
        Ok(handle)
    }

    /// Opens the draft on `face` of `object` (its plane; the object's
    /// owning definition as frame). Refuses a stale or hidden object/face.
    /// On a face of a locked (frozen) Object the draft draws ONE new
    /// detached shape, as [`Scene::draft_begin_detached`] does, so the face
    /// is not cut; the same holds for the `{"face":..}` form of
    /// [`Scene::draft_begin_ctx`].
    pub fn draft_begin_face(
        &mut self,
        object: u64,
        face: u64,
        label: &str,
    ) -> Result<u64, ApiError> {
        self.ensure_not_busy()?;
        let ctx = self.ctx_face(object, face, None)?;
        let handle = self.draft_open(ctx, label)?;
        recording::record(recording::RecordedCall::DraftBeginFace {
            draft: handle,
            object,
            face,
            label: label.to_string(),
        });
        Ok(handle)
    }

    /// [`Scene::draft_begin_face`] for a member of `instance`'s definition,
    /// points in world space through the instance pose.
    pub fn draft_begin_face_in_instance(
        &mut self,
        instance: u64,
        object: u64,
        face: u64,
        label: &str,
    ) -> Result<u64, ApiError> {
        self.ensure_not_busy()?;
        let ctx = self.ctx_face(object, face, Some(instance))?;
        let handle = self.draft_open(ctx, label)?;
        recording::record(recording::RecordedCall::DraftBeginFaceInInstance {
            draft: handle,
            instance,
            object,
            face,
            label: label.to_string(),
        });
        Ok(handle)
    }

    /// Opens the draft on `sketch`'s plane and frame. On a detached sketch
    /// the draft is that sketch's own context: nothing else on the plane
    /// takes part, and everything lowers back into it (a Line chain
    /// continues in the sketch its first segment created).
    pub fn draft_begin_sketch(&mut self, sketch: u64, label: &str) -> Result<u64, ApiError> {
        self.ensure_not_busy()?;
        let ctx = self.ctx_sketch(sketch, None)?;
        let handle = self.draft_open(ctx, label)?;
        recording::record(recording::RecordedCall::DraftBeginSketch {
            draft: handle,
            sketch,
            label: label.to_string(),
        });
        Ok(handle)
    }

    /// Opens the draft on a context given exactly as [`Scene::plane_units_json`]
    /// takes it (`{"plane":[..]} | {"face":{..}} | {"sketch":id}`, each with
    /// an optional `"instance"`). A caller holding unit keys from
    /// `plane_units_json(ctx)` opens its edit with the SAME `ctx`, so both
    /// resolve the identical plane and the keys name the same edges. A
    /// `{"sketch":id}` context on a detached sketch opens that sketch's own
    /// context, as [`Scene::draft_begin_sketch`] does.
    pub fn draft_begin_ctx(&mut self, ctx_json: &str, label: &str) -> Result<u64, ApiError> {
        self.ensure_not_busy()?;
        let ctx = self.ctx_from_json(ctx_json)?;
        let handle = self.draft_open(ctx, label)?;
        recording::record(recording::RecordedCall::DraftBeginCtx {
            draft: handle,
            ctx: ctx_json.to_string(),
            label: label.to_string(),
        });
        Ok(handle)
    }

    /// Opens a draft that draws ONE new **detached** shape (detached shapes
    /// §4): drawing that takes part in no plane arrangement, so it neither
    /// splits nor joins the face or the drawing under it, and extruding it
    /// always makes a new Object. `ctx_json` is a `{"plane":[..]}` or
    /// `{"face":{"object":id,"face":id}}` context (each with an optional
    /// `"instance"`), giving the plane and frame only: nothing on the plane
    /// is lifted. Everything drawn until [`Scene::draft_end`] lowers into
    /// one new detached sketch, which the report's `sketches` names; to
    /// continue it, open it with [`Scene::draft_begin_ctx`] (`{"sketch":id}`)
    /// or [`Scene::draft_begin_sketch`].
    ///
    /// # Errors
    /// `BadContext` for a malformed context, a `{"sketch":id}` context, or
    /// the object-scoped `{"plane":[..],"object":id}` form; otherwise as
    /// [`Scene::draft_begin_ctx`].
    pub fn draft_begin_detached(&mut self, ctx_json: &str, label: &str) -> Result<u64, ApiError> {
        self.ensure_not_busy()?;
        // The form is checked before anything resolves, so a wrong form is
        // refused as one whatever it names.
        let v = parse_ctx(ctx_json)?;
        match ctx_form(&v) {
            Some(CtxForm::Plane | CtxForm::Face) | None => {}
            Some(CtxForm::Sketch) => {
                return Err(ApiError::new(
                    "BadContext",
                    "a detached shape starts on a plane or a face; to continue a detached sketch open it with draft_begin_ctx",
                ));
            }
            Some(CtxForm::ObjectPlane) => {
                return Err(ApiError::new(
                    "BadContext",
                    "a detached shape starts on a plane or a face, not on one object's own drawing",
                ));
            }
        }
        let mut ctx = self.ctx_from_value(&v)?;
        ctx.scope = DraftScope::Detached(None);
        ctx.objects.clear();
        let handle = self.draft_open(ctx, label)?;
        recording::record(recording::RecordedCall::DraftBeginDetached {
            draft: handle,
            ctx: ctx_json.to_string(),
            label: label.to_string(),
        });
        Ok(handle)
    }

    /// Lowers the draft as one undo step and closes it. Returns the report
    /// as JSON `{"objects":[id..],"sketches":[id..],"kept_as_sketch":[[[x,y,z],[x,y,z]],..],"faces_closed":[id..]}`
    /// (world coordinates); `faces_closed` names the free sketches on other
    /// planes the edit closed a face in (a loop on one plane is a face,
    /// whichever sketches hold its lines); `cells` lists the solids the
    /// edit made from closed faces, each one of `{"created":id}`,
    /// `{"grew":{"from":id,"to":id}}`, `{"unjoined":{"object":id,"with":id}}`
    /// (the union with `with` refused, so the shape is a solid of its own),
    /// or `{"declined":{"reason":"…","open_edges":n,"non_planar_loops":n,"overlapping_edges":n}}`
    /// (`overlapping_edges`: for `"overlapping_faces"`, how many edges two
    /// faces lie over each other along, wireframe faces §16 R22).
    /// A refusal leaves the draft open.
    pub fn draft_end(&mut self, draft: u64) -> Result<String, ApiError> {
        self.ensure_not_busy()?;
        let pose = self.draft_check(draft)?;
        let depth = self.doc.undo_depth();
        let (mut report, change) = self.doc.end_draft().map_err(doc_err)?;
        // Decided before `reconcile`: its history-budget trim can drop an
        // undo step and make a recorded draw look unchanged.
        let unchanged = self.doc.undo_depth() == depth;
        let od = self.open_draft.take();
        self.reconcile(&change);
        recording::record(recording::RecordedCall::DraftEnd { draft });
        // A draw that recorded nothing is drawn again as a new separate
        // shape (duplicate-draw twin D1/D2); a failure leaves the empty
        // report (D3).
        if let Some(od) = od
            && od.twin
            && !od.unusable
            && !od.calls.is_empty()
            && unchanged
            && let Some(twin) = self.draft_twin_redraw(&od)
        {
            report = twin;
        }
        Ok(draft_report_json(&report, pose))
    }

    /// Asks that a draft which records nothing be drawn again as a new
    /// separate shape at [`Scene::draft_end`] (docs/design/duplicate-draw-twin.md
    /// D2). Without it `draft_end` behaves as before.
    ///
    /// # Errors
    /// `StaleDraft` for a draft that is not the open one.
    pub fn draft_twin_if_unchanged(&mut self, draft: u64) -> Result<(), ApiError> {
        self.ensure_not_busy()?;
        self.draft_check(draft)?;
        if let Some(d) = self.open_draft.as_mut() {
            d.twin = true;
        }
        recording::record(recording::RecordedCall::DraftTwinIfUnchanged { draft });
        Ok(())
    }

    /// Abandons the draft; the document is untouched. `false` for a stale
    /// handle.
    pub fn draft_cancel(&mut self, draft: u64) -> Result<bool, ApiError> {
        self.ensure_not_busy()?;
        if self.draft_check(draft).is_err() {
            return Ok(false);
        }
        self.doc.cancel_draft();
        self.open_draft = None;
        recording::record(recording::RecordedCall::DraftCancel { draft });
        Ok(true)
    }

    // ------------------------------------------------------ history bracket

    /// Opens a history bracket: every edit until
    /// [`Scene::history_bracket_commit`] lands as ONE undo step, for a
    /// gesture that spans several edits (a selection transform that moves
    /// objects and the drawing on and beside them).
    /// [`Scene::history_bracket_abort`] restores the document exactly as it
    /// was at open. One bracket at a time; it does not nest.
    pub fn history_bracket_open(&mut self) -> Result<(), ApiError> {
        self.ensure_not_busy()?;
        if self.open_bracket.is_some() {
            return Err(stale("HistoryBracketOpen", "history bracket"));
        }
        self.open_bracket = Some(self.doc.begin_transaction());
        recording::record(recording::RecordedCall::HistoryBracketOpen);
        Ok(())
    }

    /// Commits the open bracket as one undo step labeled `label`. `false`
    /// when nothing inside it changed the document (no step is added). A
    /// bracket the edits left unbalanced (an undo ran inside it, a session
    /// or drafting gesture left open) refuses and restores the document as
    /// it was at open.
    pub fn history_bracket_commit(&mut self, label: &str) -> Result<bool, ApiError> {
        self.ensure_not_busy()?;
        let Some(txn) = self.open_bracket.take() else {
            return Err(stale("NoHistoryBracket", "history bracket"));
        };
        let meta = kernel::CompoundMeta {
            label: label.to_string(),
            origin: kernel::HistoryOrigin::User,
            coalesce: None,
        };
        match self.doc.commit_transaction(txn, meta) {
            Ok(committed) => {
                recording::record(recording::RecordedCall::HistoryBracketCommit {
                    label: label.to_string(),
                });
                Ok(committed)
            }
            Err(e) => {
                // The refusal restored the document as at open: an abort,
                // and recorded as one so the session replays.
                recording::record(recording::RecordedCall::HistoryBracketAbort);
                self.open_draft = None;
                self.full_resync();
                Err(doc_err(e))
            }
        }
    }

    /// Discards everything since [`Scene::history_bracket_open`]: the
    /// document, its undo and redo stacks included, is exactly as it was.
    /// A no-op without an open bracket.
    pub fn history_bracket_abort(&mut self) -> Result<(), ApiError> {
        self.ensure_not_busy()?;
        let Some(txn) = self.open_bracket.take() else {
            return Ok(());
        };
        recording::record(recording::RecordedCall::HistoryBracketAbort);
        self.doc.abort_transaction(txn);
        self.open_draft = None;
        self.full_resync();
        Ok(())
    }

    // ------------------------------------------------------------ edits

    /// Inserts a segment with full sticky semantics into the draft.
    // Scalar xyz args are deliberate boundary ergonomics (docs/dev/DEVELOPMENT.md).
    #[allow(clippy::too_many_arguments)]
    pub fn draft_add_segment(
        &mut self,
        draft: u64,
        ax: f64,
        ay: f64,
        az: f64,
        bx: f64,
        by: f64,
        bz: f64,
    ) -> Result<SegmentAddedJs, ApiError> {
        self.ensure_not_busy()?;
        let report = self.draft_edit(draft, false, |sk, pose| {
            let (a, b) = (Point3::new(ax, ay, az), Point3::new(bx, by, bz));
            let (a, b) = pose.map_or((a, b), |p| (p.to_local(a), p.to_local(b)));
            sk.add_segment(a, b).map_err(|e| api_err(&e, &e))
        })?;
        self.draft_note_call(TwinCall::AddSegment([ax, ay, az], [bx, by, bz]));
        recording::record(recording::RecordedCall::DraftAddSegment {
            draft,
            a: [ax, ay, az],
            b: [bx, by, bz],
        });
        Ok(SegmentAddedJs { inner: report })
    }

    fn draft_curve_with(
        &mut self,
        draft: u64,
        center: &[f64],
        radius: f64,
        kind: kernel::SketchCurveKind,
    ) -> Result<(), ApiError> {
        let c = triple(center, "center")?;
        self.draft_edit(draft, false, |sk, pose| {
            let (center, radius) = match pose {
                Some(p) => (p.to_local(p3(c)), radius / p.scale()?),
                None => (p3(c), radius),
            };
            sk.begin_curve_with_kind(kernel::CurveGeom { center, radius }, kind)
                .map(|_| ())
                .map_err(|e| api_err(&e, &e))
        })
    }

    /// Starts a circle chain (center on the draft plane, radius in meters)
    /// whose facets the following segments approximate.
    pub fn draft_begin_curve_with(
        &mut self,
        draft: u64,
        center: &[f64],
        radius: f64,
    ) -> Result<(), ApiError> {
        self.ensure_not_busy()?;
        self.draft_curve_with(draft, center, radius, kernel::SketchCurveKind::Circle)?;
        self.draft_note_call(TwinCall::BeginCurveWith(triple(center, "center")?, radius));
        recording::record(recording::RecordedCall::DraftBeginCurveWith {
            draft,
            center: triple(center, "center")?,
            radius,
        });
        Ok(())
    }

    /// [`Scene::draft_begin_curve_with`] for a regular polygon (its
    /// circumcircle contributes only a center).
    pub fn draft_begin_polygon_with(
        &mut self,
        draft: u64,
        center: &[f64],
        radius: f64,
    ) -> Result<(), ApiError> {
        self.ensure_not_busy()?;
        self.draft_curve_with(draft, center, radius, kernel::SketchCurveKind::Polygon)?;
        self.draft_note_call(TwinCall::BeginPolygonWith(
            triple(center, "center")?,
            radius,
        ));
        recording::record(recording::RecordedCall::DraftBeginPolygonWith {
            draft,
            center: triple(center, "center")?,
            radius,
        });
        Ok(())
    }

    /// Opens a curve bracket with no analytic circle: segments added until
    /// `draft_end_curve` are one curve chain that selects and erases as one
    /// (an arc too flat to have a circle, drawn as its chord).
    pub fn draft_begin_curve(&mut self, draft: u64) -> Result<(), ApiError> {
        self.ensure_not_busy()?;
        self.draft_edit(draft, false, |sk, _| {
            sk.begin_curve();
            Ok(())
        })?;
        self.draft_note_call(TwinCall::BeginCurve);
        recording::record(recording::RecordedCall::DraftBeginCurve { draft });
        Ok(())
    }

    /// Closes the curve chain opened by `draft_begin_curve`,
    /// `draft_begin_curve_with`, or `draft_begin_polygon_with`.
    pub fn draft_end_curve(&mut self, draft: u64) -> Result<(), ApiError> {
        self.ensure_not_busy()?;
        self.draft_edit(draft, false, |sk, _| {
            sk.end_curve();
            Ok(())
        })?;
        self.draft_note_call(TwinCall::EndCurve);
        recording::record(recording::RecordedCall::DraftEndCurve { draft });
        Ok(())
    }

    /// Erases the draft edges with these keys (a unit's edge keys from
    /// `plane_units_json`). Unknown keys refuse; a solid's own edges are
    /// not drawing edges and cannot be named.
    pub fn draft_remove_edges(&mut self, draft: u64, keys: &[u64]) -> Result<(), ApiError> {
        self.ensure_not_busy()?;
        self.draft_check(draft)?;
        let edges = self.draft_edges(keys)?;
        self.draft_edit(draft, true, |sk, _| {
            for &e in &edges {
                // An earlier removal may have already taken this one with it.
                if sk.edges().contains_key(e) {
                    sk.remove_edge(e).map_err(|e| api_err(&e, &e))?;
                }
            }
            Ok(())
        })?;
        self.draft_mark_unusable();
        recording::record(recording::RecordedCall::DraftRemoveEdges {
            draft,
            keys: keys.to_vec(),
        });
        Ok(())
    }

    /// Moves the draft edges with these keys by `affine` (world, 12 floats
    /// row-major 3x4), arranging where they land.
    pub fn draft_transform_edges(
        &mut self,
        draft: u64,
        keys: &[u64],
        affine: &[f64],
    ) -> Result<(), ApiError> {
        self.ensure_not_busy()?;
        let pose = self.draft_check(draft)?;
        let (rows, t) = Self::draft_world_transform(pose, affine)?;
        let edges = self.draft_edges(keys)?;
        self.draft_edit(draft, true, |sk, _| {
            sk.apply_transform_edges(&edges, &t)
                .map_err(|e| api_err(&e, &e))
        })?;
        self.draft_mark_unusable();
        recording::record(recording::RecordedCall::DraftTransformEdges {
            draft,
            keys: keys.to_vec(),
            affine: rows,
        });
        Ok(())
    }

    /// The draft's edges a drawing move never reshapes (a solid's own
    /// boundary among them), as world `[ax,ay,az, bx,by,bz, ...]`. A preview
    /// of [`Scene::draft_stretch_edges`] leaves their corners still.
    /// Read-only.
    ///
    /// # Errors
    /// `StaleDraft`.
    pub fn draft_fixed_segments(&mut self, draft: u64) -> Result<Vec<f64>, ApiError> {
        self.ensure_not_busy()?;
        let pose = self.draft_check(draft)?;
        let mut out = Vec::new();
        for &(a, b) in self.doc.draft_fixed_segments() {
            for p in [a, b] {
                let p = pose.map_or(p, |m| m.to_world(p));
                out.extend([p.x, p.y, p.z]);
            }
        }
        Ok(out)
    }

    /// Moves the draft edges with these keys by `affine` (as
    /// [`Scene::draft_transform_edges`]), the lines meeting them stretching
    /// to follow: Move and Rotate on selected lines. A corner on a solid's
    /// own boundary stays, and the lines through it do not stretch; a line
    /// stretched to nothing goes and its ends weld
    /// ([`kernel::Document::draft_stretch_edges`]).
    ///
    /// # Errors
    /// `StaleDraft`; `UnknownEdge` (a key no draft edge has);
    /// `PointOffPlane` (an off-plane landing); any refusal the replay of
    /// the lines raises, leaving the draft as it was.
    pub fn draft_stretch_edges(
        &mut self,
        draft: u64,
        keys: &[u64],
        affine: &[f64],
    ) -> Result<(), ApiError> {
        self.ensure_not_busy()?;
        let pose = self.draft_check(draft)?;
        let (rows, t) = Self::draft_world_transform(pose, affine)?;
        // Named first for the refusal that says which key is missing.
        self.draft_edges(keys)?;
        self.doc
            .draft_stretch_edges(keys, &t)
            .ok_or_else(stale_draft)?
            .map_err(|e| api_err(&e, &e))?;
        self.draft_mark_unusable();
        recording::record(recording::RecordedCall::DraftStretchEdges {
            draft,
            keys: keys.to_vec(),
            affine: rows,
        });
        Ok(())
    }

    /// Copies the draft edges with these keys by `affine` (as
    /// [`Scene::draft_transform_edges`]), leaving the originals.
    pub fn draft_copy_edges(
        &mut self,
        draft: u64,
        keys: &[u64],
        affine: &[f64],
    ) -> Result<(), ApiError> {
        self.ensure_not_busy()?;
        let pose = self.draft_check(draft)?;
        let (rows, t) = Self::draft_world_transform(pose, affine)?;
        let edges = self.draft_edges(keys)?;
        self.draft_edit(draft, true, |sk, _| {
            sk.copy_edges_transformed(&edges, &t)
                .map_err(|e| api_err(&e, &e))
        })?;
        self.draft_mark_unusable();
        recording::record(recording::RecordedCall::DraftCopyEdges {
            draft,
            keys: keys.to_vec(),
            affine: rows,
        });
        Ok(())
    }

    /// Drags the vertex at `(x,y,z)` to `(tx,ty,tz)`, arranging.
    // Scalar xyz args are deliberate boundary ergonomics (docs/dev/DEVELOPMENT.md).
    #[allow(clippy::too_many_arguments)]
    pub fn draft_move_vertex(
        &mut self,
        draft: u64,
        x: f64,
        y: f64,
        z: f64,
        tx: f64,
        ty: f64,
        tz: f64,
    ) -> Result<(), ApiError> {
        self.ensure_not_busy()?;
        let pose = self.draft_check(draft)?;
        let at = pose.map_or(Point3::new(x, y, z), |p| p.to_local(Point3::new(x, y, z)));
        let to = pose.map_or(Point3::new(tx, ty, tz), |p| {
            p.to_local(Point3::new(tx, ty, tz))
        });
        // A vertex drag moves its plane's drawing and never another plane's
        // line (wireframe faces §4.1): the kernel lifts the draft without
        // foreign edges first, and leaves it exactly as it was on a refusal.
        match self.doc.draft_drag_vertex(at, to) {
            None => {
                return Err(ApiError::new(
                    "UnknownVertex",
                    "no draft vertex at that position",
                ));
            }
            Some(Err(e)) => return Err(api_err(&e, &e)),
            Some(Ok(_)) => {}
        }
        self.draft_mark_unusable();
        recording::record(recording::RecordedCall::DraftMoveVertex {
            draft,
            at: [x, y, z],
            to: [tx, ty, tz],
        });
        Ok(())
    }

    /// Moves the drafted corner at `(x,y,z)` to `(tx,ty,tz)` (world, as
    /// [`Scene::draft_move_vertex`]), adapting the drawing where that move
    /// would refuse: a line with nothing left of it goes and its ends weld,
    /// and a solid's own edge at the corner stays while the drawn lines
    /// there follow ([`kernel::Document::draft_stretch_vertex`]). Move on a
    /// drawn corner.
    ///
    /// # Errors
    /// `StaleDraft`; `UnknownVertex`; `PointOffPlane`, leaving the draft as
    /// it was.
    #[allow(clippy::too_many_arguments)]
    pub fn draft_stretch_vertex(
        &mut self,
        draft: u64,
        x: f64,
        y: f64,
        z: f64,
        tx: f64,
        ty: f64,
        tz: f64,
    ) -> Result<(), ApiError> {
        self.ensure_not_busy()?;
        let pose = self.draft_check(draft)?;
        let at = pose.map_or(Point3::new(x, y, z), |p| p.to_local(Point3::new(x, y, z)));
        let to = pose.map_or(Point3::new(tx, ty, tz), |p| {
            p.to_local(Point3::new(tx, ty, tz))
        });
        match self.doc.draft_stretch_vertex(at, to) {
            None => {
                return Err(ApiError::new(
                    "UnknownVertex",
                    "no draft vertex at that position",
                ));
            }
            Some(Err(e)) => return Err(api_err(&e, &e)),
            Some(Ok(())) => {}
        }
        self.draft_mark_unusable();
        recording::record(recording::RecordedCall::DraftStretchVertex {
            draft,
            at: [x, y, z],
            to: [tx, ty, tz],
        });
        Ok(())
    }

    /// Rounds or chamfers the drafted corner at `(x,y,z)` (world; the
    /// vertex is found exactly as [`Scene::draft_move_vertex`] finds its
    /// own, within the kernel's merge tolerance). `profile_json` is a
    /// `kernel::CornerProfile`: `{"kind":"round","radius":r,"segments":n}`
    /// (`r` in meters, `n` in 1..=1024) or
    /// `{"kind":"chamfer","setback_a":a,"setback_b":b}` (meters; `a` runs
    /// along the edge that starts the counter-clockwise order seen from the
    /// plane normal). Lengths are world lengths: inside an instance the pose
    /// must be a similarity.
    ///
    /// Contract. Mutates only the open draft's working sketch (lowered, with
    /// everything else drawn, as the draft's single undo step); a refusal
    /// leaves the draft exactly as it was. Records after success.
    ///
    /// # Errors
    /// `StaleDraft`; `BadSpec` (malformed profile JSON); `UnknownVertex` (no
    /// draft vertex there); `CornerNotBlendable`, `CornerIsStraight`,
    /// `CornerRadiusTooLarge` (its message carries the largest size that
    /// fits), `SegmentsBelowFloor`, `SegmentsAboveCap`, `DegenerateCurve`,
    /// `DegenerateSegment`; and `CornerLeavesFace` when the corner is the
    /// solid's own boundary or the arc or segment would leave the face.
    pub fn draft_blend_corner(
        &mut self,
        draft: u64,
        x: f64,
        y: f64,
        z: f64,
        profile_json: &str,
    ) -> Result<(), ApiError> {
        self.ensure_not_busy()?;
        let pose = self.draft_check(draft)?;
        let profile = crate::curves_api::parse_corner_profile(profile_json)?;
        let local = match pose {
            Some(p) => crate::curves_api::scale_corner_profile(profile, 1.0 / p.scale()?),
            None => profile,
        };
        let at = pose.map_or(Point3::new(x, y, z), |p| p.to_local(Point3::new(x, y, z)));
        let v = self
            .doc
            .draft_check_corner(at, &local)
            .map_err(|e| api_err(&e, &e))?;
        self.draft_edit(draft, true, |sk, _| {
            sk.blend_corner(v, local)
                .map(|_| ())
                .map_err(|e| api_err(&e, &e))
        })?;
        self.draft_mark_unusable();
        recording::record(recording::RecordedCall::DraftBlendCorner {
            draft,
            at: [x, y, z],
            profile: profile_json.to_owned(),
        });
        Ok(())
    }

    /// The blendable corner of a context's drawing nearest `(x,y,z)` within
    /// `aperture` (world meters), as its world position `[x,y,z]`, or
    /// `None`. A blendable corner is a drawing vertex with exactly two
    /// straight, non-curve edges that are not collinear, and neither edge
    /// along a solid's own boundary (those never blend:
    /// `draft_blend_corner` would refuse `CornerLeavesFace`). For hover
    /// highlighting; read-only, opens no draft. `ctx_json` is as for
    /// [`Scene::plane_units_json`].
    ///
    /// # Errors
    /// `BadContext`, `BadVector` (non-finite `x,y,z` or `aperture`), and
    /// whatever lifting the context's drawing refuses.
    pub fn draft_blendable_corner_at(
        &self,
        ctx_json: &str,
        x: f64,
        y: f64,
        z: f64,
        aperture: f64,
    ) -> Result<Option<Vec<f64>>, ApiError> {
        if ![x, y, z, aperture].iter().all(|v| v.is_finite()) {
            return Err(ApiError::new(
                "BadVector",
                "the point and aperture must be finite",
            ));
        }
        let ctx = self.ctx_from_json(ctx_json)?;
        let corners = self
            .doc
            .plane_blendable_corners(ctx.plane, ctx.frame, &ctx.objects)
            .map_err(doc_err)?;
        let at = Point3::new(x, y, z);
        let mut best: Option<(f64, Point3)> = None;
        for c in corners {
            let w = ctx.pose.map_or(c, |p| p.to_world(c));
            let d = (w - at).length();
            if d <= aperture && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, w));
            }
        }
        Ok(best.map(|(_, w)| vec![w.x, w.y, w.z]))
    }

    /// Offsets the region with key `region_key` by `distance` (world
    /// length; positive grows the material).
    pub fn draft_offset_region(
        &mut self,
        draft: u64,
        region_key: u64,
        distance: f64,
    ) -> Result<(), ApiError> {
        self.ensure_not_busy()?;
        self.draft_check(draft)?;
        let region = self.doc.draft_region_by_key(region_key).ok_or_else(|| {
            ApiError(format!(
                "UnknownRegion: no draft region has key {}",
                hex(region_key)
            ))
        })?;
        self.draft_edit(draft, true, |sk, pose| {
            let d = match pose {
                Some(p) => distance / p.scale()?,
                None => distance,
            };
            sk.offset_region(region, d)
                .map(|_| ())
                .map_err(|e| api_err(&e, &e))
        })?;
        self.draft_mark_unusable();
        recording::record(recording::RecordedCall::DraftOffsetRegion {
            draft,
            region: region_key,
            distance,
        });
        Ok(())
    }

    /// Rebuilds the circle with key `curve_key` at `segments` facets.
    pub fn draft_refacet_curve(
        &mut self,
        draft: u64,
        curve_key: u64,
        segments: u32,
    ) -> Result<(), ApiError> {
        self.ensure_not_busy()?;
        self.draft_check(draft)?;
        let curves = self.doc.draft_curves_by_key(curve_key);
        if curves.is_empty() {
            return Err(ApiError(format!(
                "UnknownCurve: no draft circle has key {}",
                hex(curve_key)
            )));
        }
        self.draft_edit(draft, true, |sk, _| {
            for c in &curves {
                sk.refacet_curve(*c, segments as usize)
                    .map_err(|e| api_err(&e, &e))?;
            }
            Ok(())
        })?;
        self.draft_mark_unusable();
        recording::record(recording::RecordedCall::DraftRefacetCurve {
            draft,
            curve: curve_key,
            segments,
        });
        Ok(())
    }

    // ---------------------------------------------------------- queries

    /// The planes `object` carries drawing on, in its OWN frame (a definition
    /// member's local space), as `[px,py,pz,nx,ny,nz]` per plane, flattened:
    /// planes where a drawn shape split one of its faces, and planes of
    /// sketches it owns. List each with
    /// `plane_units_json({"plane":[..],"object":id})`. Empty for a stale or
    /// hidden object.
    pub fn object_drawing_planes(&self, object: u64) -> Vec<f64> {
        let mut out = Vec::new();
        for p in self.doc.object_drawing_planes(object_id(object)) {
            out.extend(plane_numbers(&p));
        }
        out
    }

    /// The drawing on a context's plane as units and regions, as JSON
    /// (all points world; keys lowercase 16-digit hex strings):
    /// `{"units":[{"key","edges":[{"key","a":[x,y,z],"b":[x,y,z],
    /// "store":{"kind":"topology","object":id}|{"kind":"owned","object":id,"sketch":id}|{"kind":"free","sketch":id[,"detached":true]},
    /// "curve":{"center":[..],"radius":r|null}|null}],
    /// "curves":[{"key","curve_key","kind":"circle"|"polygon","center":[..],"radius":r|null,"edges":["<hex>"..]}]}],
    /// (a radius is null inside a non-uniformly scaled instance, where the
    /// circle is an ellipse),
    /// (a curve run is the piece of one circle, arc, or polygon a click
    /// selects: its facets reachable through points nothing else uses),
    /// "regions":[{"key","outer":[[x,y,z]..],"holes":[[[..]..]..],
    /// "over":{"object":id,"face":id|null,"why":"sliver"|"other"|null}|null,
    /// "extrude":{"sketch":id,"region":id}|null}]}` (`why` says why a region
    /// over a solid has no face).
    /// `ctx_json` is `{"plane":[px,py,pz,nx,ny,nz]}`, `{"face":{"object":id,"face":id}}`
    /// or `{"sketch":id}`, each with an optional `"instance":id`; or
    /// `{"plane":[..],"object":id}` — that plane in the object's own frame
    /// with only that object taking part. A free store that is a detached
    /// sketch carries `"detached":true` (omitted otherwise). A plane or face
    /// context lists the plane's arrangement, which no detached sketch is
    /// in; `{"sketch":id}` on a detached sketch lists exactly that sketch.
    /// Read-only.
    pub fn plane_units_json(&self, ctx_json: &str) -> Result<String, ApiError> {
        let ctx = self.ctx_from_json(ctx_json)?;
        Ok(self.plane_units_value(&ctx)?.0.to_string())
    }

    /// Every plane the document's free world drawing lies on, with that
    /// plane's listing, as one JSON array `[{plane: [px,py,pz,nx,ny,nz],
    /// units: <the plane_units_json value>}]` ([`Document::free_plane_units`]).
    /// The Outliner reads the whole document's drawing through this in one
    /// call rather than one `plane_units_json` per plane, which on a model
    /// of tens of thousands of small sketches took minutes.
    ///
    /// A detached sketch (in no plane's arrangement) is its own entry,
    /// after the planes: `{plane, sketch: id, detached: true, units}`.
    ///
    /// A plane entry's keys are those `plane_units_json` gives for the
    /// context the app builds from the entry's `plane` numbers (rounded to
    /// 1e-12, [`app_ctx_numbers`]), so the Outliner, which seeds its cache
    /// from this read under that context and opens its edits on it, finds
    /// every key in the draft — on an oblique plane too, where the rounded
    /// numbers rebuild a plane that differs from the sketch's in the last
    /// bits (#103).
    ///
    /// While an editing session is open (v1.5 decisions D1), a plane with
    /// drawing outside the session lists that drawing first, as its own
    /// entry marked `context: true` (arranged among itself with the outside
    /// objects; shown dimmed, never opened for editing), then the session's
    /// drawing on the plane as the ordinary entry, whose keys are the
    /// draft's. A detached sketch outside the session is marked
    /// `context: true` too. Frozen drawing (a locked group's lines, OW-1)
    /// lists the same way, session or not: a plane draft leaves it out, so
    /// it is a `context: true` entry of its own. The flag is omitted
    /// otherwise.
    pub fn plane_units_all_json(&self) -> Result<String, ApiError> {
        self.keep_participants();
        let mut out = Vec::new();
        let on = |plane: Plane| {
            app_ctx_numbers(plane_numbers(&plane))
                .and_then(|c| plane_of_ctx_numbers(c).ok())
                .unwrap_or(plane)
        };
        for (listing, units) in self.doc.free_plane_units_kept(
            None,
            &self.hidden_objects.iter().copied().collect(),
            on,
            &mut self.plane_units_memo.borrow_mut(),
        ) {
            let mut entry = serde_json::json!({
                "plane": plane_numbers(&listing.plane()),
                "units": self.units_value(None, &units)?,
            });
            if let kernel::PlaneListing::Detached { sketch, .. } = listing {
                entry["sketch"] = serde_json::json!(sketch.data().as_ffi());
                entry["detached"] = serde_json::json!(true);
            }
            if listing.is_context() {
                entry["context"] = serde_json::json!(true);
            }
            out.push(entry);
        }
        Ok(serde_json::Value::Array(out).to_string())
    }

    /// The exact live preview of offsetting the region `region_key` of a
    /// context's drawing by `distance` (positive grows it), read without
    /// opening a draft: the kernel's offset loops in the legacy
    /// `[loopCount, n0, x,y,z * n0, n1, ...]` wire format, outer loop first,
    /// world coordinates. What `draft_offset_region` would then arrange into
    /// the drawing starts from exactly these loops. On a `{"sketch":id}`
    /// context naming a detached sketch the region is that sketch's own.
    pub fn offset_region_preview(
        &self,
        ctx_json: &str,
        region_key: u64,
        distance: f64,
    ) -> Result<Vec<f64>, ApiError> {
        let ctx = self.ctx_from_json(ctx_json)?;
        let profile = match ctx.scope {
            DraftScope::Detached(Some(s)) => self.doc.detached_region_profile(s, region_key),
            _ => self
                .doc
                .plane_region_profile(ctx.plane, ctx.frame, &ctx.objects, region_key),
        }
        .map_err(doc_err)?;
        let d = match ctx.pose {
            Some(p) => distance / p.scale()?,
            None => distance,
        };
        let off = kernel::offset_profile(&profile, d).map_err(|e| api_err(&e, &e))?;
        let mut out: Vec<f64> = vec![(1 + off.holes.len()) as f64];
        for lp in std::iter::once(&off.outer).chain(off.holes.iter()) {
            out.push(lp.points.len() as f64);
            for &p in &lp.points {
                let q = ctx.pose.map_or(p, |pose| pose.to_world(p));
                out.extend([q.x, q.y, q.z]);
            }
        }
        Ok(out)
    }

    /// Picks in a context's plane: the ray (`[ox,oy,oz,dx,dy,dz]`, world)
    /// meets the plane; the nearest drawing edge within `tolerance_world`
    /// gives `{"edge":"<hex>","unit":"<hex>","curve":"<hex>"|null,"run":"<hex>"|null}`
    /// (`run`: the edge's curve run key, for circles, arcs, and polygons); else
    /// the region holding the point gives `{"region":"<hex>"}`; else (or a
    /// parallel/behind-the-origin ray) `"null"`. A solid's own edges never
    /// pick.
    ///
    /// A `plane` or `face` context also probes the detached sketches on
    /// that plane in that frame (detached shapes D16), which are in no
    /// plane's arrangement: the nearest edge within tolerance wins, a tie
    /// going to the detached sketch; with no edge in reach, a detached
    /// region holding the point (the smallest, when several do) wins over
    /// the plane's own. A hit on a detached sketch carries
    /// `"ctx":{"sketch":id}` (plus `"instance":id` when the request had
    /// one), the context its keys belong to; without `ctx` the keys are the
    /// request's own context's. A world detached sketch that is hidden (by
    /// a tag or a hidden group) is not probed. A `{"sketch":id}` context on
    /// a detached sketch picks within that sketch only.
    pub fn pick_plane_unit(
        &self,
        ctx_json: &str,
        ray: &[f64],
        tolerance_world: f64,
    ) -> Result<String, ApiError> {
        let r: &[f64; 6] = ray
            .try_into()
            .map_err(|_| ApiError::new("BadVector", "ray must be [ox,oy,oz,dx,dy,dz]"))?;
        if r.iter().any(|x| !x.is_finite()) || !tolerance_world.is_finite() {
            return Err(ApiError::new(
                "BadVector",
                "ray and tolerance must be finite",
            ));
        }
        let ctx = self.ctx_from_json(ctx_json)?;
        let (o, d) = (Point3::new(r[0], r[1], r[2]), Vec3::new(r[3], r[4], r[5]));
        // The hit is found in the plane's own frame; distances are measured
        // in the world, so any pose (a stretched instance too) picks.
        let (o, d) = match ctx.pose {
            Some(p) => (p.to_local(o), p.inv.apply_vector(d)),
            None => (o, d),
        };
        let world = |q: Point3| ctx.pose.map_or(q, |p| p.to_world(q));
        let n = ctx.plane.normal();
        let den = n.dot(d);
        if den.abs() < 1e-12 {
            return Ok("null".to_string());
        }
        let t = -ctx.plane.signed_distance(o) / den;
        if t < 0.0 {
            return Ok("null".to_string());
        }
        let hit = o + d * t;
        let hit_world = world(hit);
        // The context's own listing first, then (plane and face contexts)
        // each detached sketch on the plane, in its own context.
        let mut listings: Vec<(Option<SketchId>, PlaneUnits)> = vec![(None, self.ctx_units(&ctx)?)];
        if matches!(ctx.form, CtxForm::Plane | CtxForm::Face) {
            for s in self.doc.detached_sketches_on(ctx.plane, ctx.frame) {
                // Only a shown shape takes a click from what is under it
                // (a world sketch hidden by a tag or group, as
                // `pick_sketch_region` skips; a definition's sketch is
                // shown through its instances).
                if ctx.frame.is_none() && !self.doc.sketch_shown(s) {
                    continue;
                }
                listings.push((Some(s), self.doc.detached_sketch_units(s).map_err(doc_err)?));
            }
        }
        let mut best: Option<(f64, usize, &kernel::DraftUnit, &kernel::DraftEdge)> = None;
        for (i, (sep, units)) in listings.iter().enumerate() {
            for u in &units.units {
                for e in &u.edges {
                    let dist = dist_to_segment(hit_world, world(e.a), world(e.b));
                    if dist > tolerance_world {
                        continue;
                    }
                    // Nearest wins; a tie goes to a detached sketch over
                    // the plane's own drawing.
                    let better = best.is_none_or(|(b, bi, _, _)| {
                        let tie = (dist - b).abs() <= PICK_TIE_DIST;
                        if tie && sep.is_some() != listings[bi].0.is_some() {
                            sep.is_some()
                        } else {
                            dist < b
                        }
                    });
                    if better {
                        best = Some((dist, i, u, e));
                    }
                }
            }
        }
        let with_ctx = |mut v: serde_json::Value, i: usize| {
            if let Some(s) = listings[i].0 {
                let mut c = serde_json::json!({ "sketch": s.data().as_ffi() });
                if let Some(inst) = ctx.instance {
                    c["instance"] = serde_json::json!(inst);
                }
                v["ctx"] = c;
            }
            v.to_string()
        };
        if let Some((_, i, u, e)) = best {
            let curve = e
                .curve_key
                .map(|k| serde_json::Value::String(hex(k)))
                .unwrap_or(serde_json::Value::Null);
            // The curve run the edge belongs to (circle, arc, or polygon).
            let run = u
                .curves
                .iter()
                .find(|r| r.edges.contains(&e.key))
                .map(|r| serde_json::Value::String(hex(r.key)))
                .unwrap_or(serde_json::Value::Null);
            return Ok(with_ctx(
                serde_json::json!({
                    "edge": hex(e.key),
                    "unit": hex(u.key),
                    "curve": curve,
                    "run": run,
                }),
                i,
            ));
        }
        let holds = |reg: &kernel::DraftRegion| {
            in_ring(hit, &reg.outer, n) && !reg.holes.iter().any(|h| in_ring(hit, h, n))
        };
        // A detached region holding the point is what the cursor is on
        // (the tie goes to it); the innermost when detached shapes overlap.
        let mut inner: Option<(f64, usize, u64)> = None;
        for (i, (_, units)) in listings.iter().enumerate().skip(1) {
            for reg in units.regions.iter().filter(|r| holds(r)) {
                let area = ring_area(&reg.outer, n)
                    - reg.holes.iter().map(|h| ring_area(h, n)).sum::<f64>();
                if inner.is_none_or(|(a, _, _)| area < a) {
                    inner = Some((area, i, reg.key));
                }
            }
        }
        if let Some((_, i, key)) = inner {
            return Ok(with_ctx(serde_json::json!({ "region": hex(key) }), i));
        }
        if let Some(reg) = listings[0].1.regions.iter().find(|r| holds(r)) {
            return Ok(serde_json::json!({ "region": hex(reg.key) }).to_string());
        }
        Ok("null".to_string())
    }
}

impl Scene {
    /// The plane-units JSON value for `ctx` (and the raw units).
    fn plane_units_value(
        &self,
        ctx: &DraftCtx,
    ) -> Result<(serde_json::Value, kernel::PlaneUnits), ApiError> {
        let units = self.ctx_units(ctx)?;
        let value = self.units_value(ctx.pose, &units)?;
        Ok((value, units))
    }

    /// The units of a context: its plane's arrangement, or a detached
    /// sketch alone (a new detached shape's context lists nothing yet).
    fn ctx_units(&self, ctx: &DraftCtx) -> Result<PlaneUnits, ApiError> {
        match ctx.scope {
            DraftScope::Plane => self.doc.plane_units(ctx.plane, ctx.frame, &ctx.objects),
            DraftScope::Detached(Some(s)) => self.doc.detached_sketch_units(s),
            DraftScope::Detached(None) => Ok(PlaneUnits::default()),
        }
        .map_err(doc_err)
    }

    /// The JSON of one plane's listing, points through `pose` when the
    /// plane is a definition's seen through a placement.
    fn units_value(
        &self,
        pose: Option<Pose>,
        units: &kernel::PlaneUnits,
    ) -> Result<serde_json::Value, ApiError> {
        let w = |p: Point3| world_json(pose, p);
        // A radius in the world: scaled by a similarity pose; a stretched
        // instance turns the circle into an ellipse, which has none (null).
        let scale = |r: f64| -> Result<serde_json::Value, ApiError> {
            Ok(match pose {
                Some(p) => p
                    .scale()
                    .ok()
                    .map_or(serde_json::Value::Null, |s| serde_json::json!(r * s)),
                None => serde_json::json!(r),
            })
        };
        let mut unit_vals = Vec::new();
        for u in &units.units {
            let mut edges = Vec::new();
            for e in &u.edges {
                let store = match e.store {
                    DraftStore::Topology(o) => {
                        serde_json::json!({"kind":"topology","object":o.data().as_ffi()})
                    }
                    DraftStore::Owned(o, s) => serde_json::json!({
                        "kind":"owned","object":o.data().as_ffi(),"sketch":s.data().as_ffi()
                    }),
                    DraftStore::Free(s) => {
                        let mut v = serde_json::json!({"kind":"free","sketch":s.data().as_ffi()});
                        // A detached shape says so; omitted otherwise, so a
                        // plain listing reads as it always did.
                        if self.doc.sketch(s).is_some_and(Sketch::detached) {
                            v["detached"] = serde_json::json!(true);
                        }
                        v
                    }
                };
                let curve = match e.curve {
                    Some(g) => {
                        serde_json::json!({"center": w(g.center), "radius": scale(g.radius)?})
                    }
                    None => serde_json::Value::Null,
                };
                edges.push(serde_json::json!({
                    "key": hex(e.key),
                    "a": w(e.a),
                    "b": w(e.b),
                    "store": store,
                    "curve": curve,
                }));
            }
            let mut curves = Vec::new();
            for r in &u.curves {
                curves.push(serde_json::json!({
                    "key": hex(r.key),
                    "curve_key": hex(r.curve_key),
                    "kind": match r.kind {
                        kernel::SketchCurveKind::Circle => "circle",
                        kernel::SketchCurveKind::Polygon => "polygon",
                    },
                    "center": w(r.geom.center),
                    "radius": scale(r.geom.radius)?,
                    "edges": r.edges.iter().map(|&k| hex(k)).collect::<Vec<_>>(),
                }));
            }
            unit_vals
                .push(serde_json::json!({"key": hex(u.key), "edges": edges, "curves": curves}));
        }
        let regions: Vec<serde_json::Value> = units
            .regions
            .iter()
            .map(|r| {
                let over = match r.over {
                    Some((o, f)) => serde_json::json!({
                        "object": o.data().as_ffi(),
                        "face": f.map(|f| f.data().as_ffi()),
                        "why": r.why.map(|w| match w {
                            kernel::DraftRegionWhy::Sliver => "sliver",
                            kernel::DraftRegionWhy::Other => "other",
                        }),
                    }),
                    None => serde_json::Value::Null,
                };
                let extrude = match r.extrude {
                    Some((s, rid)) => serde_json::json!({
                        "sketch": s.data().as_ffi(),
                        "region": rid.data().as_ffi(),
                    }),
                    None => serde_json::Value::Null,
                };
                serde_json::json!({
                    "key": hex(r.key),
                    "outer": r.outer.iter().map(|&p| w(p)).collect::<Vec<_>>(),
                    "holes": r.holes.iter().map(|h| h.iter().map(|&p| w(p)).collect::<Vec<_>>()).collect::<Vec<_>>(),
                    "over": over,
                    "extrude": extrude,
                })
            })
            .collect();
        Ok(serde_json::json!({"units": unit_vals, "regions": regions}))
    }

    /// Replay support: the next `draft_begin_*` mints exactly `handle`.
    pub(crate) fn draft_set_next_handle(&mut self, handle: u64) {
        self.next_draft_handle = handle.saturating_sub(1);
    }
}

/// The most corners [`Scene::snap_owner_points`] returns.
const MAX_SNAP_OWNER_POINTS: usize = 1024;

/// Two picks in a plane tie when their distances differ by at most this
/// many meters (1e-7, a tenth of a micrometer: float noise between two
/// draws of one shape is ~1e-12, `tol::MAKING` is 1e-5). A tie goes to a
/// detached sketch over the plane's own drawing.
const PICK_TIE_DIST: f64 = 1e-7;

impl Scene {
    /// Definition-local to world for a read in `frame`: identity for the
    /// world; for a definition, the pose of `instance` (or else of the
    /// instance whose definition the inference engine has registered) when
    /// that visible instance places the definition directly; `None` when no
    /// placement resolves.
    fn frame_pose(&self, frame: Option<ComponentId>, instance: Option<u64>) -> Option<Transform> {
        let Some(def) = frame else {
            return Some(Transform::IDENTITY);
        };
        let iid = instance
            .map(instance_id)
            .or(self.active_inference_instance)?;
        if self.hidden_instances.contains(&iid) || self.doc.instance_def(iid) != Some(def) {
            return None;
        }
        self.doc.instance_pose(iid)
    }

    /// The frame a sketch's geometry is stored in: its definition, or its
    /// owning Object's.
    fn sketch_frame(&self, sid: SketchId) -> Option<ComponentId> {
        self.doc.sketch_owner_component(sid).or_else(|| {
            self.doc
                .sketch_owner_object(sid)
                .and_then(|o| self.doc.object_owner_component(o))
        })
    }

    /// The corners of the sketch island a sketch snap sits on, in the
    /// sketch's frame (every vertex of the sketch when `element` is
    /// absent); empty for a stale handle or an unknown kind.
    fn sketch_owner_corners(&self, sid: SketchId, element: Option<u64>, kind: &str) -> Vec<Point3> {
        let Some(sk) = self.doc.sketch(sid) else {
            return Vec::new();
        };
        let Some(element) = element else {
            return sk.vertices().values().map(|v| v.position).collect();
        };
        let edge = match kind {
            "sketch-edge" => Some(SketchEdgeId::from(KeyData::from_ffi(element))),
            "sketch-region" => {
                let rid = kernel::SketchRegionId::from(KeyData::from_ffi(element));
                sk.regions().get(rid).and_then(|r| {
                    let (a, b) = (*r.outer.first()?, *r.outer.get(1)?);
                    sk.edges()
                        .iter()
                        .find(|(_, e)| (e.from == a && e.to == b) || (e.from == b && e.to == a))
                        .map(|(id, _)| id)
                })
            }
            "sketch-curve" => sk
                .curve_edges(kernel::SketchCurveId::from(KeyData::from_ffi(element)))
                .first()
                .copied(),
            "sketch-vertex" => {
                let v = kernel::SketchVertexId::from(KeyData::from_ffi(element));
                sk.edges()
                    .iter()
                    .find(|(_, e)| e.from == v || e.to == v)
                    .map(|(id, _)| id)
            }
            _ => None,
        };
        let Some(island) = edge.and_then(|e| sk.island_of_edge(e)) else {
            return Vec::new();
        };
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        for &e in &sk.islands()[island].edges {
            let ed = sk.edges()[e];
            for v in [ed.from, ed.to] {
                if seen.insert(v) {
                    out.push(sk.vertices()[v].position);
                }
            }
        }
        out
    }

    /// The corners, in world space through `pose`, of every OTHER sketch of
    /// `frame` that the inference engine holds a vertex for at sketch
    /// `sid`'s vertex `v`: each island meeting at that corner (a ground
    /// Rectangle and a wall standing on its edge share two). Empty for a
    /// stale handle.
    fn shared_corner_points(
        &self,
        sid: SketchId,
        v: u64,
        frame: Option<ComponentId>,
        pose: &Transform,
    ) -> Vec<Point3> {
        let Some(at) = self.doc.sketch(sid).and_then(|sk| {
            sk.vertices()
                .get(kernel::SketchVertexId::from(KeyData::from_ffi(v)))
                .map(|vx| vx.position)
        }) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (other, ov) in self
            .inference
            .sketch_vertices_at(pose.apply_point(at), kernel::tol::POINT_MERGE)
        {
            if other == sid || self.sketch_frame(other) != frame {
                continue;
            }
            out.extend(
                self.sketch_owner_corners(other, Some(ov.data().as_ffi()), "sketch-vertex")
                    .into_iter()
                    .map(|p| pose.apply_point(p)),
            );
        }
        out
    }

    /// The vertices of the faces around a solid's snapped vertex, edge or
    /// face, in the Object's frame; empty for a stale or hidden handle or
    /// an unknown kind.
    fn object_owner_corners(&self, oid: ObjectId, element: u64, kind: &str) -> Vec<Point3> {
        if self.hidden_objects.contains(&oid) {
            return Vec::new();
        }
        let Some(obj) = self.doc.object(oid) else {
            return Vec::new();
        };
        let key = KeyData::from_ffi(element);
        let faces: Vec<FaceId> = match kind {
            "vertex" => {
                let v = kernel::VertexId::from(key);
                if !obj.vertices().contains_key(v) {
                    return Vec::new();
                }
                let mut fs: Vec<FaceId> = obj
                    .half_edges()
                    .values()
                    .filter(|h| h.origin == v)
                    .map(|h| obj.loops()[h.loop_id].face)
                    .collect();
                fs.sort();
                fs.dedup();
                fs
            }
            "edge" => {
                let Some(e) = obj.edges().get(kernel::EdgeId::from(key)) else {
                    return Vec::new();
                };
                let he = &obj.half_edges()[e.half_edge];
                let mut fs = vec![obj.loops()[he.loop_id].face];
                if let Some(t) = he.twin {
                    let f = obj.loops()[obj.half_edges()[t].loop_id].face;
                    if !fs.contains(&f) {
                        fs.push(f);
                    }
                }
                fs
            }
            "face" => {
                let f = FaceId::from(key);
                if !obj.faces().contains_key(f) {
                    return Vec::new();
                }
                vec![f]
            }
            _ => return Vec::new(),
        };
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        for f in faces {
            let face = &obj.faces()[f];
            for l in std::iter::once(face.outer_loop).chain(face.inner_loops.iter().copied()) {
                for h in obj.loop_half_edges(l) {
                    let v = obj.half_edges()[h].origin;
                    if seen.insert(v) {
                        out.push(obj.vertices()[v].position);
                    }
                }
            }
        }
        out
    }
}

#[wasm_bindgen]
impl Scene {
    /// **The start shape's corners** (wireframe faces §3.2, source 2): the
    /// points a draw tool's first click lends reference lines from, as flat
    /// WORLD-space xyz triples. Pass the first click's snap as it reports
    /// itself: `sketch`/`object`, `element`, and `element_kind`, plus,
    /// optionally, the snap's `instance`.
    ///
    /// - `"sketch-edge"`, `"sketch-region"`, `"sketch-curve"`,
    ///   `"sketch-vertex"` (with `sketch`; `element` the edge, region,
    ///   curve, or vertex): every vertex of the sketch island it lies on (of
    ///   the whole sketch when `element` is absent). A plain corner's snap
    ///   names no sketch; the tool resolves it with
    ///   [`Scene::pick_sketch_vertex`] and passes the vertex
    ///   (wireframe faces §16 R15). A vertex other sketches of the same
    ///   frame also hold at that point (a wall standing on a ground
    ///   Rectangle's edge) adds their islands' corners too: the gesture
    ///   starts on every shape meeting at the corner.
    /// - `"vertex"`, `"edge"`, `"face"` (with `object` and `element`): the
    ///   vertices of the faces around that vertex or edge, or of that face
    ///   (its holes included).
    ///
    /// A definition's geometry maps through `instance`'s pose, or, when it
    /// is absent, through the pose of the instance the inference engine has
    /// registered (`set_active_inference_instance`); with no placement of
    /// that definition to map through, nothing is returned. Read-only. At
    /// most 1024 points (the first found), each once. Empty for a stale or
    /// hidden handle, an unknown kind, or another kind (`"meeting-line"`).
    pub fn snap_owner_points(
        &self,
        sketch: Option<u64>,
        object: Option<u64>,
        element: Option<u64>,
        element_kind: Option<String>,
        instance: Option<u64>,
    ) -> Vec<f64> {
        let kind = element_kind.as_deref().unwrap_or("");
        let (corners, frame) = match (sketch, object) {
            (Some(s), _) if kind.starts_with("sketch-") => {
                let sid = sketch_id(s);
                (
                    self.sketch_owner_corners(sid, element, kind),
                    self.sketch_frame(sid),
                )
            }
            (_, Some(o)) => {
                let oid = object_id(o);
                match element {
                    Some(e) => (
                        self.object_owner_corners(oid, e, kind),
                        self.doc.object_owner_component(oid),
                    ),
                    None => (Vec::new(), None),
                }
            }
            _ => (Vec::new(), None),
        };
        if corners.is_empty() {
            return Vec::new();
        }
        let Some(pose) = self.frame_pose(frame, instance) else {
            return Vec::new();
        };
        let mut world: Vec<Point3> = corners.into_iter().map(|p| pose.apply_point(p)).collect();
        // A corner two shapes share starts the gesture on both of them.
        if let (Some(s), Some(v), "sketch-vertex") = (sketch, element, kind) {
            for p in self.shared_corner_points(sketch_id(s), v, frame, &pose) {
                if !world
                    .iter()
                    .any(|q| (*q - p).length() <= kernel::tol::POINT_MERGE)
                {
                    world.push(p);
                }
            }
        }
        world
            .into_iter()
            .take(MAX_SNAP_OWNER_POINTS)
            .flat_map(|w| [w.x, w.y, w.z])
            .collect()
    }

    /// **Make Solid on drawn faces** (wireframe faces §6,
    /// [`kernel::Document::make_solid_from_sketches`]): every faced region
    /// of the free sketches `sketches` seeds the cells search; what closes
    /// becomes a solid (or grows the solid it closed against) as ONE undo
    /// step labeled "Make Solid". Returns JSON
    /// `{"cells":[…],"created":n,"grew":n,"unjoined":n,"declined":n}`,
    /// `cells` as [`Scene::draft_end`] lists them (`{"created":id}`,
    /// `{"grew":{"from":id,"to":id}}`, `{"unjoined":{"object":id,"with":id}}`,
    /// `{"declined":{"reason":"…","open_edges":n,"non_planar_loops":n,"overlapping_edges":n}}`),
    /// the counts tallying them. It first fills the faces the sketches'
    /// lines can close; when nothing closes, nothing changes, and when a
    /// solid forms those faces stay, open shapes' included. Draw what is
    /// missing with [`Scene::faces_open_edge_segments`].
    ///
    /// # Errors
    /// `UnknownSketch` for a stale or deleted sketch; nothing changes.
    pub fn make_solid_from_sketches(&mut self, sketches: Vec<u64>) -> Result<String, ApiError> {
        self.ensure_not_busy()?;
        let sids: Vec<SketchId> = sketches.iter().map(|&h| sketch_id(h)).collect();
        let (outcomes, change) = self.doc.make_solid_from_sketches(&sids).map_err(doc_err)?;
        self.reconcile(&change);
        recording::record(recording::RecordedCall::MakeSolidFromSketches { sketches });
        let count = |f: fn(&kernel::CellOutcome) -> bool| outcomes.iter().filter(|c| f(c)).count();
        Ok(serde_json::json!({
            "cells": outcomes.iter().map(cell_json).collect::<Vec<_>>(),
            "created": count(|c| matches!(c, kernel::CellOutcome::Created(_))),
            "grew": count(|c| matches!(c, kernel::CellOutcome::Grew { .. })),
            "unjoined": count(|c| matches!(c, kernel::CellOutcome::Unjoined { .. })),
            "declined": count(|c| matches!(c, kernel::CellOutcome::Declined(_))),
        })
        .to_string())
    }

    /// **What drawn faces are missing** before Make Solid can close them
    /// (wireframe faces §6, [`kernel::Document::faces_open_edges`]), for the
    /// viewport's Model Health line overlay. Read-only. One flat array:
    ///
    /// `[n_open, n_loops, …open edges…, …loop edges…]`
    ///
    /// `n_open` open edges (one face, on no cappable rim) follow the
    /// two-number header as six floats each (`ax ay az bx by bz`); every
    /// remaining six floats are warn-colored segments: first the edges of
    /// the `n_loops` closed loops of open edges that lie on no one plane
    /// (each loop's edges in order, closing back to its first corner), then
    /// the edges along which two faces that are not the same loop lie over
    /// each other (a Make Solid that declined with overlapping faces,
    /// wireframe faces §16 R22). Empty when nothing is missing: `[0, 0]`. World space; a definition's
    /// sketches map through the pose of the instance the inference engine
    /// has registered when it places that definition, and stay
    /// definition-local otherwise. A stale or deleted sketch contributes
    /// nothing.
    pub fn faces_open_edge_segments(&self, sketches: Vec<u64>) -> Vec<f32> {
        let mut by_frame: std::collections::BTreeMap<Option<ComponentId>, Vec<SketchId>> =
            std::collections::BTreeMap::new();
        for &h in &sketches {
            let sid = sketch_id(h);
            if self.doc.sketch(sid).is_some() {
                by_frame
                    .entry(self.sketch_frame(sid))
                    .or_default()
                    .push(sid);
            }
        }
        let mut open: Vec<f32> = Vec::new();
        let mut loops: Vec<f32> = Vec::new();
        let mut overlaps: Vec<f32> = Vec::new();
        let (mut n_open, mut n_loops) = (0usize, 0usize);
        let seg = |out: &mut Vec<f32>, pose: &Transform, a: Point3, b: Point3| {
            let (a, b) = (pose.apply_point(a), pose.apply_point(b));
            out.extend([a.x, a.y, a.z, b.x, b.y, b.z].map(|x| x as f32));
        };
        for (frame, sids) in by_frame {
            let missing = self.doc.faces_open_edges(&sids);
            let pose = self.frame_pose(frame, None).unwrap_or(Transform::IDENTITY);
            n_open += missing.open_edges.len();
            for &(a, b) in &missing.open_edges {
                seg(&mut open, &pose, a, b);
            }
            n_loops += missing.non_planar_loops.len();
            for l in &missing.non_planar_loops {
                for i in 0..l.len() {
                    seg(&mut loops, &pose, l[i], l[(i + 1) % l.len()]);
                }
            }
            for &(a, b) in &missing.overlapping_edges {
                seg(&mut overlaps, &pose, a, b);
            }
        }
        let mut out = Vec::with_capacity(2 + open.len() + loops.len() + overlaps.len());
        out.push(n_open as f32);
        out.push(n_loops as f32);
        out.extend(open);
        out.extend(loops);
        out.extend(overlaps);
        out
    }
}

/// A [`kernel::DraftReport`] as the JSON [`Scene::draft_end`] returns (and
/// the sketch moves and copies, wireframe faces §16 R20): `kept_as_sketch`
/// in world coordinates through `pose`.
pub(crate) fn draft_report_json(report: &kernel::DraftReport, pose: Option<Pose>) -> String {
    serde_json::json!({
        "objects": report.objects.iter().map(|o| o.data().as_ffi()).collect::<Vec<_>>(),
        "sketches": report.sketches.iter().map(|s| s.data().as_ffi()).collect::<Vec<_>>(),
        "kept_as_sketch": report
            .kept_as_sketch
            .iter()
            .map(|&(a, b)| serde_json::json!([world_json(pose, a), world_json(pose, b)]))
            .collect::<Vec<_>>(),
        "faces_closed": report.faces_closed.iter().map(|s| s.data().as_ffi()).collect::<Vec<_>>(),
        "cells": report.cells.iter().map(cell_json).collect::<Vec<_>>(),
    })
    .to_string()
}

/// One [`kernel::CellOutcome`] as `draft_end`'s `cells` entry.
fn cell_json(c: &kernel::CellOutcome) -> serde_json::Value {
    let id = |o: kernel::ObjectId| o.data().as_ffi();
    match c {
        kernel::CellOutcome::Created(o) => serde_json::json!({ "created": id(*o) }),
        kernel::CellOutcome::Grew { from, to } => {
            serde_json::json!({ "grew": { "from": id(*from), "to": id(*to) } })
        }
        kernel::CellOutcome::Unjoined { object, with } => {
            serde_json::json!({ "unjoined": { "object": id(*object), "with": id(*with) } })
        }
        kernel::CellOutcome::Declined(d) => {
            let reason = match d.reason {
                kernel::CellDeclineReason::NotClosed => "not_closed",
                kernel::CellDeclineReason::OverlappingFaces => "overlapping_faces",
                kernel::CellDeclineReason::InsideSolid(_) => "inside_solid",
                kernel::CellDeclineReason::SelfTouching => "self_touching",
                kernel::CellDeclineReason::Invalid(_) => "invalid",
            };
            serde_json::json!({ "declined": {
                "reason": reason,
                "open_edges": d.open_edges.len(),
                "non_planar_loops": d.non_planar_loops.len(),
                "overlapping_edges": d.overlapping_edges.len(),
            } })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel::trig;
    use serde_json::Value;
    use std::cell::Cell;

    const GROUND: &str = r#"{"plane":[0,0,0,0,0,1]}"#;

    fn json(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    fn units(scene: &Scene, ctx: &str) -> Value {
        json(&scene.plane_units_json(ctx).unwrap())
    }

    fn rect(scene: &mut Scene, d: u64, x0: f64, y0: f64, x1: f64, y1: f64, z: f64) {
        for (a, b) in [
            ([x0, y0], [x1, y0]),
            ([x1, y0], [x1, y1]),
            ([x1, y1], [x0, y1]),
            ([x0, y1], [x0, y0]),
        ] {
            scene
                .draft_add_segment(d, a[0], a[1], z, b[0], b[1], z)
                .unwrap();
        }
    }

    /// Drafts a ground rectangle, ends it, and extrudes the region the
    /// drafting query names.
    fn ground_box(scene: &mut Scene, x0: f64, y0: f64, x1: f64, y1: f64, h: f64) -> u64 {
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Rectangle")
            .unwrap();
        rect(scene, d, x0, y0, x1, y1, 0.0);
        scene.draft_end(d).unwrap();
        let u = units(scene, GROUND);
        let ex = &u["regions"][0]["extrude"];
        let (s, r) = (
            ex["sketch"].as_u64().unwrap(),
            ex["region"].as_u64().unwrap(),
        );
        scene.extrude_region(s, r, h).unwrap()
    }

    fn top_face(scene: &Scene, obj: u64) -> u64 {
        let o = scene.doc.object(object_id(obj)).unwrap();
        o.faces()
            .iter()
            .find(|(_, f)| f.plane.normal().z > 0.9)
            .map(|(id, _)| id.data().as_ffi())
            .unwrap()
    }

    fn edge_keys(u: &Value) -> Vec<u64> {
        u["units"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|un| un["edges"].as_array().unwrap())
            .map(|e| u64::from_str_radix(e["key"].as_str().unwrap(), 16).unwrap())
            .collect()
    }

    /// Whether the open draft's working sketch holds the edge `a`–`b`.
    fn draft_holds(scene: &Scene, a: [f64; 3], b: [f64; 3]) -> bool {
        let (a, b) = (Point3::new(a[0], a[1], a[2]), Point3::new(b[0], b[1], b[2]));
        let w = scene.doc.draft_sketch().unwrap();
        w.edges().values().any(|e| {
            let (c, d) = (w.vertices()[e.from].position, w.vertices()[e.to].position);
            (c.approx_eq(a, 1e-12) && d.approx_eq(b, 1e-12))
                || (c.approx_eq(b, 1e-12) && d.approx_eq(a, 1e-12))
        })
    }

    /// KB-2: a `.skp` holds its ground drawing as separate sketches on a
    /// plane a hair below z = 0, lines crossing without meeting and loops
    /// without a face. A circle drawn on the ground beside it is the region
    /// every pick a tool makes finds (the fill pick, the plane's own pick,
    /// the Select snap), it extrudes, and the file's drawing is left exactly
    /// as it was: no loop of it gains a fill.
    #[test]
    fn a_circle_beside_drawing_a_hair_below_the_ground_is_picked() {
        let z = -1.848_093_234_002_59e-13;
        let below =
            Plane::from_point_normal(Point3::new(0.0, 0.0, z), Vec3::new(0.0, 0.0, 1.0)).unwrap();
        let mut doc = kernel::Document::new();
        let square = doc.add_sketch(below);
        {
            let sk = doc.sketch_mut(square).unwrap();
            for (a, b) in [
                ((0.0, 0.0), (4.0, 0.0)),
                ((4.0, 0.0), (4.0, 4.0)),
                ((4.0, 4.0), (0.0, 4.0)),
                ((0.0, 4.0), (0.0, 0.0)),
            ] {
                sk.add_segment(Point3::new(a.0, a.1, z), Point3::new(b.0, b.1, z))
                    .unwrap();
            }
            sk.make_regions_faceless();
        }
        let cross = doc.add_sketch(below);
        doc.sketch_mut(cross)
            .unwrap()
            .add_segment(Point3::new(2.0, -1.0, z), Point3::new(2.0, 5.0, z))
            .unwrap();
        let mut scene = Scene::new();
        scene.load_core(&doc.save()).unwrap();

        // The Circle tool's ground commit: one draft, one curve bracket.
        let (cx, cy) = (20.0, 20.0);
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Circle")
            .unwrap();
        scene
            .draft_begin_curve_with(d, &[cx, cy, 0.0], 1.0)
            .unwrap();
        for i in 0..24 {
            let (t0, t1) = (
                std::f64::consts::TAU * f64::from(i) / 24.0,
                std::f64::consts::TAU * f64::from(i + 1) / 24.0,
            );
            scene
                .draft_add_segment(
                    d,
                    cx + trig::cos(t0),
                    cy + trig::sin(t0),
                    0.0,
                    cx + trig::cos(t1),
                    cy + trig::sin(t1),
                    0.0,
                )
                .unwrap();
        }
        scene.draft_end_curve(d).unwrap();
        scene.draft_end(d).unwrap();

        // Push/Pull's fill pick, from above.
        let hit = scene
            .pick_sketch_region(cx + 0.3, cy + 0.2, 10.0, 0.0, 0.0, -1.0)
            .expect("the circle's fill is under the cursor");
        let sk = scene.doc.sketch(sketch_id(hit.sketch())).unwrap();
        let rid = kernel::SketchRegionId::from(KeyData::from_ffi(hit.region()));
        assert!((sk.region_area(rid).unwrap() - std::f64::consts::PI).abs() < 0.1);
        // Select's snap names that sketch's region.
        let snap = scene
            .snap(
                cx + 0.3,
                cy + 0.2,
                10.0,
                0.0,
                0.0,
                -1.0,
                0.005,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(true),
                None,
                None,
            )
            .unwrap()
            .expect("a snap on the circle");
        assert_eq!(snap.element_kind().as_deref(), Some("sketch-region"));
        assert_eq!(snap.sketch(), Some(hit.sketch()));
        // The plane's own pick (Select's drawing pick) finds a region there.
        let picked = json(
            &scene
                .pick_plane_unit(GROUND, &[cx + 0.3, cy + 0.2, 10.0, 0.0, 0.0, -1.0], 0.01)
                .unwrap(),
        );
        assert!(picked["region"].is_string(), "{picked}");
        // The file's drawing kept its lines and its loop's missing face:
        // the only fill on the plane is the circle's.
        let fills: usize = scene
            .doc
            .sketch_ids()
            .into_iter()
            .map(|s| {
                let sk = scene.doc.sketch(s).unwrap();
                sk.regions().values().filter(|r| !r.faceless).count()
            })
            .sum();
        assert_eq!(fills, 1);
        // (The crossing line is still one line of its own sketch.)
        assert!(
            scene
                .doc
                .sketch_ids()
                .into_iter()
                .any(|s| scene.doc.sketch(s).unwrap().edges().len() == 1)
        );
        // And it extrudes.
        scene
            .extrude_region(hit.sketch(), hit.region(), 1.0)
            .unwrap();
    }

    /// A vertex drag (Move vertex) lifts its draft without foreign edges, so
    /// a ground corner that a line on a wall's plane ends on moves alone; a
    /// refused drag leaves the draft as it was, the foreign line still
    /// lifted (wireframe faces §4.1).
    #[test]
    fn a_vertex_drag_drops_foreign_edges_only_when_it_moves() {
        let mut scene = Scene::new();
        // E on the vertical x–z plane, lying in the ground.
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 1.0, 0.0, "Line")
            .unwrap();
        scene
            .draft_add_segment(d, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0)
            .unwrap();
        scene.draft_end(d).unwrap();
        // G on the ground, from E's end.
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Line")
            .unwrap();
        scene
            .draft_add_segment(d, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0)
            .unwrap();
        scene.draft_end(d).unwrap();
        let before = scene.doc.state_hash();
        let e = ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);

        // Refused (onto G's other end) and missed drags: the lift stays.
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Move vertex")
            .unwrap();
        assert!(draft_holds(&scene, e.0, e.1), "E is lifted as foreign");
        assert!(
            scene
                .draft_move_vertex(d, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0)
                .is_err()
        );
        assert!(
            draft_holds(&scene, e.0, e.1),
            "a refused drag keeps the lift"
        );
        assert!(
            scene
                .draft_move_vertex(d, 5.0, 5.0, 0.0, 6.0, 5.0, 0.0)
                .is_err()
        );
        assert!(
            draft_holds(&scene, e.0, e.1),
            "a missed drag keeps the lift"
        );
        scene.draft_cancel(d).unwrap();
        assert_eq!(scene.doc.state_hash(), before);

        // The drag that moves: E dropped, G's end moves alone.
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Move vertex")
            .unwrap();
        scene
            .draft_move_vertex(d, 0.0, 0.0, 0.0, 0.0, -0.5, 0.0)
            .unwrap();
        assert!(!draft_holds(&scene, e.0, e.1), "the drag dropped E");
        scene.draft_end(d).expect("the drag lowers");
        let doc = &scene.doc;
        let holds = |a: Point3, b: Point3| {
            doc.sketch_ids().into_iter().any(|s| {
                let sk = doc.sketch(s).unwrap();
                sk.edges().values().any(|ed| {
                    let (c, d) = (
                        sk.vertices()[ed.from].position,
                        sk.vertices()[ed.to].position,
                    );
                    (c.approx_eq(a, 1e-12) && d.approx_eq(b, 1e-12))
                        || (c.approx_eq(b, 1e-12) && d.approx_eq(a, 1e-12))
                })
            })
        };
        let p = Point3::new;
        assert!(holds(p(0.0, -0.5, 0.0), p(0.0, 1.0, 0.0)), "G's end moved");
        assert!(holds(p(0.0, 0.0, 0.0), p(1.0, 0.0, 0.0)), "E stays");
        assert!(
            !holds(p(0.0, -0.5, 0.0), p(1.0, 0.0, 0.0)),
            "nothing follows"
        );
    }

    #[test]
    fn ground_draft_rectangle_is_one_region_with_extrude() {
        let mut scene = Scene::new();
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Rectangle")
            .unwrap();
        rect(&mut scene, d, 0.0, 0.0, 2.0, 1.0, 0.0);
        let report = json(&scene.draft_end(d).unwrap());
        assert_eq!(report["objects"].as_array().unwrap().len(), 0);
        assert_eq!(report["sketches"].as_array().unwrap().len(), 1);
        let u = units(&scene, GROUND);
        assert_eq!(u["regions"].as_array().unwrap().len(), 1);
        let r = &u["regions"][0];
        assert!(r["over"].is_null());
        assert!(r["extrude"]["sketch"].is_u64() && r["extrude"]["region"].is_u64());
        assert_eq!(r["key"].as_str().unwrap().len(), 16);
        let e = &u["units"][0]["edges"][0];
        assert_eq!(e["store"]["kind"], "free");
        assert!(e["curve"].is_null());
    }

    /// Keys listed for a context name the same edges in a draft opened on
    /// that context, and on a face context reached through a plane rebuilt
    /// from the face's numbers (last-bit differences in the normal).
    #[test]
    fn keys_from_a_context_name_edges_in_a_draft_on_it() {
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let f = top_face(&scene, b);
        let d = scene.draft_begin_face(b, f, "Rectangle").unwrap();
        rect(&mut scene, d, 0.5, 0.5, 1.5, 1.5, 1.0);
        scene.draft_end(d).unwrap();
        let tilt = 1.0 + f64::EPSILON;
        for ctx in [
            r#"{"plane":[0,0,1,0,0,1]}"#.to_string(),
            format!(r#"{{"plane":[0,0,1,0,0,{tilt}]}}"#),
        ] {
            let u = units(&scene, &ctx);
            let key = u["units"][0]["edges"][0]["key"]
                .as_str()
                .unwrap()
                .to_string();
            let k = u64::from_str_radix(&key, 16).unwrap();
            let d = scene.draft_begin_ctx(&ctx, "Erase").unwrap();
            scene.draft_remove_edges(d, &[k]).unwrap();
            assert!(scene.draft_cancel(d).unwrap());
        }
    }

    /// The offset preview is the kernel's own offset of the listed region,
    /// read without a draft: a 2 x 1 rectangle grown by 0.5 spans 3 x 2.
    #[test]
    fn offset_region_preview_is_the_kernels_offset() {
        let mut scene = Scene::new();
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Rectangle")
            .unwrap();
        rect(&mut scene, d, 0.0, 0.0, 2.0, 1.0, 0.0);
        scene.draft_end(d).unwrap();
        let u = units(&scene, GROUND);
        let key = u64::from_str_radix(u["regions"][0]["key"].as_str().unwrap(), 16).unwrap();
        let before = scene.doc.save();
        let data = scene.offset_region_preview(GROUND, key, 0.5).unwrap();
        assert_eq!(data[0], 1.0, "one loop");
        let n = data[1] as usize;
        let xs: Vec<f64> = (0..n).map(|i| data[2 + 3 * i]).collect();
        let ys: Vec<f64> = (0..n).map(|i| data[3 + 3 * i]).collect();
        let span = |v: &[f64]| {
            v.iter().cloned().fold(f64::MIN, f64::max) - v.iter().cloned().fold(f64::MAX, f64::min)
        };
        assert!((span(&xs) - 3.0).abs() < 1e-9 && (span(&ys) - 2.0).abs() < 1e-9);
        assert_eq!(scene.doc.save(), before, "a preview changes nothing");
        assert!(
            scene.offset_region_preview(GROUND, key, -0.6).is_err(),
            "a collapse refuses"
        );
    }

    /// The whole listing leaves behind who takes part on the planes objects
    /// carry drawing on: a single plane listed after it answers as it would
    /// without, and after an edit from the edited model.
    #[test]
    fn a_plane_listed_after_the_whole_listing_answers_the_same() {
        let mut scene = Scene::new();
        let a = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let b = ground_box(&mut scene, 5.0, 0.0, 7.0, 2.0, 1.0);
        for (o, x) in [(a, 0.5), (b, 5.5)] {
            let f = top_face(&scene, o);
            let d = scene.draft_begin_face(o, f, "Rectangle").unwrap();
            rect(&mut scene, d, x, 0.5, x + 1.0, 1.5, 1.0);
            scene.draft_end(d).unwrap();
        }
        let ctx = r#"{"plane":[0,0,1,0,0,1]}"#;
        let fresh = scene.plane_units_json(ctx).unwrap();
        scene.plane_units_all_json().unwrap();
        assert_eq!(
            scene.kept_participants([0.0, 0.0, 1.0, 0.0, 0.0, 1.0]),
            Some(vec![object_id(a), object_id(b)])
        );
        assert_eq!(scene.plane_units_json(ctx).unwrap(), fresh);
        scene.set_hidden(&[b], &[]);
        let hidden = scene.plane_units_json(ctx).unwrap();
        assert_ne!(hidden, fresh, "a hidden box takes no part");
        scene.set_hidden(&[], &[]);
        assert_eq!(scene.plane_units_json(ctx).unwrap(), fresh);
        scene.delete_node(0, b).unwrap();
        assert!(
            scene
                .kept_participants([0.0, 0.0, 1.0, 0.0, 0.0, 1.0])
                .is_none()
        );
        assert_eq!(scene.plane_units_json(ctx).unwrap(), hidden);
    }

    /// An object's drawing planes come back in its own frame, and the
    /// object-scoped context lists only that object's drawing on them.
    #[test]
    fn object_drawing_planes_list_through_the_object_context() {
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        assert!(scene.object_drawing_planes(b).is_empty());
        let f = top_face(&scene, b);
        let d = scene.draft_begin_face(b, f, "Rectangle").unwrap();
        rect(&mut scene, d, 0.5, 0.5, 1.5, 1.5, 1.0);
        scene.draft_end(d).unwrap();
        let planes = scene.object_drawing_planes(b);
        assert_eq!(planes.len(), 6);
        assert!((planes[2] - 1.0).abs() < 1e-12 && (planes[5] - 1.0).abs() < 1e-12);
        let ctx = format!(
            r#"{{"plane":[{},{},{},{},{},{}],"object":{b}}}"#,
            planes[0], planes[1], planes[2], planes[3], planes[4], planes[5]
        );
        let u = units(&scene, &ctx);
        assert_eq!(u["units"].as_array().unwrap().len(), 1);
        assert!(
            scene
                .plane_units_json(&format!(
                    r#"{{"plane":[0,0,1,0,0,1],"object":{b},"instance":1}}"#
                ))
                .is_err()
        );
    }

    /// A circle drawn on a box top inside a rectangle keeps its exact circle
    /// through pushes of both faces and the undos of them (the regression
    /// once caught by a recorded session, whose face-imprint calls are gone).
    #[test]
    fn an_enclosed_circle_keeps_its_circle_through_push_pull_and_undo() {
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 1.0, 1.0, 1.0);
        let f = top_face(&scene, b);
        let d = scene.draft_begin_face(b, f, "Circle").unwrap();
        let (c, r, n) = ([0.5, 0.5, 1.0], 0.1792616828425053, 44);
        scene.draft_begin_curve_with(d, &c, r).unwrap();
        for i in 0..n {
            let (a0, a1) = (
                std::f64::consts::TAU * i as f64 / n as f64,
                std::f64::consts::TAU * (i + 1) as f64 / n as f64,
            );
            scene
                .draft_add_segment(
                    d,
                    0.5 + r * trig::cos(a0),
                    0.5 + r * trig::sin(a0),
                    1.0,
                    0.5 + r * trig::cos(a1),
                    0.5 + r * trig::sin(a1),
                    1.0,
                )
                .unwrap();
        }
        scene.draft_end_curve(d).unwrap();
        scene.draft_end(d).unwrap();
        let f = top_face(&scene, b);
        let d = scene.draft_begin_face(b, f, "Rectangle").unwrap();
        rect(&mut scene, d, 0.0886, 0.0886, 0.9114, 0.9114, 1.0);
        scene.draft_end(d).unwrap();

        let top = r#"{"plane":[0,0,1,0,0,1]}"#;
        let face_at = |scene: &Scene, x: f64, y: f64| -> u64 {
            let u = units(scene, top);
            let hit = scene
                .pick_plane_unit(top, &[x, y, 5.0, 0.0, 0.0, -1.0], 1e-6)
                .unwrap();
            let key = json(&hit)["region"].as_str().unwrap().to_string();
            u["regions"]
                .as_array()
                .unwrap()
                .iter()
                .find(|g| g["key"] == key)
                .unwrap()["over"]["face"]
                .as_u64()
                .unwrap()
        };
        let circle_kept = |scene: &Scene| {
            let u = units(scene, top);
            u["units"].as_array().unwrap().iter().any(|un| {
                un["curves"].as_array().unwrap().iter().any(|run| {
                    run["kind"] == "circle" && run["edges"].as_array().unwrap().len() == n
                })
            })
        };
        assert!(circle_kept(&scene));
        let ring = face_at(&scene, 0.15, 0.5);
        scene.push_pull(b, ring, -0.25138878721056135).unwrap();
        let disc = face_at(&scene, 0.5, 0.5);
        scene.push_pull(b, disc, 0.485440701784434).unwrap();
        scene.scene_undo().unwrap();
        scene.scene_undo().unwrap();
        assert!(circle_kept(&scene), "back after undoing both pushes");
        for dist in [0.4942099165154381, 0.4319704101192719, 0.4794122863554196] {
            let disc = face_at(&scene, 0.5, 0.5);
            scene.push_pull(b, disc, dist).unwrap();
            scene.scene_undo().unwrap();
            assert!(circle_kept(&scene), "back after undoing a push of {dist}");
        }
        let ring = face_at(&scene, 0.15, 0.5);
        scene.push_pull(b, ring, -0.34953480563320155).unwrap();
        scene.scene_undo().unwrap();
        assert!(circle_kept(&scene), "the circle is still a circle");
    }

    /// A history bracket lands several edits as one undo step; an aborted
    /// one leaves the document, history included, exactly as it was.
    #[test]
    fn a_history_bracket_is_one_step_or_nothing() {
        let mut scene = Scene::new();
        let draw = |scene: &mut Scene, x: f64| {
            let d = scene
                .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Rectangle")
                .unwrap();
            rect(scene, d, x, 0.0, x + 1.0, 1.0, 0.0);
            scene.draft_end(d).unwrap();
        };
        draw(&mut scene, 0.0);
        let before = scene.save();
        let depth = scene.undo_depth();

        scene.history_bracket_open().unwrap();
        assert!(
            scene.history_bracket_open().is_err(),
            "brackets do not nest"
        );
        draw(&mut scene, 2.0);
        draw(&mut scene, 4.0);
        scene.history_bracket_abort().unwrap();
        assert_eq!(scene.save(), before, "abort restores the document");
        assert_eq!(scene.undo_depth(), depth);

        scene.history_bracket_open().unwrap();
        draw(&mut scene, 2.0);
        draw(&mut scene, 4.0);
        assert!(scene.history_bracket_commit("Move").unwrap());
        assert_eq!(scene.undo_depth(), depth + 1, "one step");
        let after = scene.save();
        scene.scene_undo().unwrap();
        assert_eq!(scene.save(), before, "one undo takes both");
        scene.scene_redo().unwrap();
        assert_eq!(scene.save(), after);

        scene.history_bracket_open().unwrap();
        assert!(!scene.history_bracket_commit("Nothing").unwrap());
        assert_eq!(
            scene.undo_depth(),
            depth + 1,
            "an empty bracket adds no step"
        );
        assert!(scene.history_bracket_commit("Again").is_err());
    }

    /// Inside a stretched instance a drawn circle still lists and picks: its
    /// radius is null (an ellipse has none) and picks measure in the world.
    #[test]
    fn a_circle_in_a_stretched_instance_lists_and_picks() {
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let inst = scene.make_component(&[0], &[b]).unwrap();
        let def = scene.instance_def(inst).unwrap();
        let member = scene.component_member_objects(def)[0];
        let f = top_face(&scene, member);
        // Draw the circle in definition space, then stretch the instance.
        let d = scene.draft_begin_face(member, f, "Circle").unwrap();
        scene
            .draft_begin_curve_with(d, &[1.0, 1.0, 1.0], 0.5)
            .unwrap();
        for i in 0..16 {
            let (a0, a1) = (
                std::f64::consts::TAU * i as f64 / 16.0,
                std::f64::consts::TAU * (i + 1) as f64 / 16.0,
            );
            scene
                .draft_add_segment(
                    d,
                    1.0 + 0.5 * trig::cos(a0),
                    1.0 + 0.5 * trig::sin(a0),
                    1.0,
                    1.0 + 0.5 * trig::cos(a1),
                    1.0 + 0.5 * trig::sin(a1),
                    1.0,
                )
                .unwrap();
        }
        scene.draft_end_curve(d).unwrap();
        scene.draft_end(d).unwrap();
        let stretch = [2.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        scene.transform_instance(inst, &stretch).unwrap();
        let ctx = format!(r#"{{"face":{{"object":{member},"face":{f}}},"instance":{inst}}}"#);
        let u = units(&scene, &ctx);
        let run = &u["units"][0]["curves"][0];
        assert!(run["radius"].is_null(), "an ellipse has no radius: {run}");
        // The rim's world point at local (1.5, 1) is (3, 1).
        let hit = json(
            &scene
                .pick_plane_unit(&ctx, &[3.0, 1.0, 5.0, 0.0, 0.0, -1.0], 0.05)
                .unwrap(),
        );
        assert!(hit["edge"].is_string() && hit["run"].is_string(), "{hit}");
    }

    #[test]
    fn box_face_rectangle_is_topology() {
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let f = top_face(&scene, b);
        let d = scene.draft_begin_face(b, f, "Rectangle").unwrap();
        rect(&mut scene, d, 0.5, 0.5, 1.5, 1.5, 1.0);
        let report = json(&scene.draft_end(d).unwrap());
        assert_eq!(report["objects"], serde_json::json!([b]));
        let ctx = format!(r#"{{"face":{{"object":{b},"face":{f}}}}}"#);
        let u = units(&scene, &ctx);
        let over: Vec<&Value> = u["regions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["over"]["face"].is_u64())
            .collect();
        assert!(!over.is_empty(), "a region is a face now: {u}");
        let kinds: Vec<&str> = u["units"][0]["edges"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["store"]["kind"].as_str().unwrap())
            .collect();
        assert!(kinds.iter().all(|&k| k == "topology"), "{kinds:?}");
    }

    #[test]
    fn loose_line_on_a_face_is_owned_sketch() {
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let f = top_face(&scene, b);
        let d = scene.draft_begin_face(b, f, "Line").unwrap();
        scene
            .draft_add_segment(d, 0.2, 0.2, 1.0, 0.8, 0.5, 1.0)
            .unwrap();
        scene.draft_end(d).unwrap();
        let ctx = format!(r#"{{"face":{{"object":{b},"face":{f}}}}}"#);
        let u = units(&scene, &ctx);
        let e = &u["units"][0]["edges"][0];
        assert_eq!(e["store"]["kind"], "owned");
        assert_eq!(e["store"]["object"].as_u64().unwrap(), b);
        assert!(e["store"]["sketch"].is_u64());
    }

    #[test]
    fn pick_plane_unit_hits_edge_then_region_then_nothing() {
        let mut scene = Scene::new();
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "R")
            .unwrap();
        rect(&mut scene, d, 0.0, 0.0, 2.0, 2.0, 0.0);
        scene.draft_end(d).unwrap();
        let u = units(&scene, GROUND);
        // Straight down onto the bottom edge (y = 0), 1 cm off it.
        let hit = json(
            &scene
                .pick_plane_unit(GROUND, &[1.0, 0.01, 5.0, 0.0, 0.0, -1.0], 0.05)
                .unwrap(),
        );
        assert_eq!(hit["unit"], u["units"][0]["key"]);
        assert!(hit["edge"].is_string() && hit["curve"].is_null());
        let inside = json(
            &scene
                .pick_plane_unit(GROUND, &[1.0, 1.0, 5.0, 0.0, 0.0, -1.0], 0.05)
                .unwrap(),
        );
        assert_eq!(inside["region"], u["regions"][0]["key"]);
        let away = scene
            .pick_plane_unit(GROUND, &[9.0, 9.0, 5.0, 0.0, 0.0, -1.0], 0.05)
            .unwrap();
        assert_eq!(away, "null");
        let parallel = scene
            .pick_plane_unit(GROUND, &[1.0, 1.0, 5.0, 1.0, 0.0, 0.0], 0.05)
            .unwrap();
        assert_eq!(parallel, "null");
        let behind = scene
            .pick_plane_unit(GROUND, &[1.0, 1.0, 5.0, 0.0, 0.0, 1.0], 0.05)
            .unwrap();
        assert_eq!(behind, "null");
    }

    #[test]
    fn pick_plane_unit_reports_circle_key() {
        let mut scene = Scene::new();
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "C")
            .unwrap();
        scene
            .draft_begin_curve_with(d, &[0.0, 0.0, 0.0], 1.0)
            .unwrap();
        let n = 16;
        for i in 0..n {
            let (a0, a1) = (
                std::f64::consts::TAU * f64::from(i) / f64::from(n),
                std::f64::consts::TAU * f64::from(i + 1) / f64::from(n),
            );
            scene
                .draft_add_segment(
                    d,
                    trig::cos(a0),
                    trig::sin(a0),
                    0.0,
                    trig::cos(a1),
                    trig::sin(a1),
                    0.0,
                )
                .unwrap();
        }
        scene.draft_end_curve(d).unwrap();
        scene.draft_end(d).unwrap();
        let hit = json(
            &scene
                .pick_plane_unit(GROUND, &[1.0, 0.0, 5.0, 0.0, 0.0, -1.0], 0.05)
                .unwrap(),
        );
        assert!(hit["curve"].is_string(), "{hit}");
        let u = units(&scene, GROUND);
        assert_eq!(u["units"][0]["edges"][0]["curve"]["radius"], 1.0);
    }

    #[test]
    fn transform_edges_moves_a_shape() {
        let mut scene = Scene::new();
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "R")
            .unwrap();
        rect(&mut scene, d, 0.0, 0.0, 1.0, 1.0, 0.0);
        scene.draft_end(d).unwrap();
        let keys = edge_keys(&units(&scene, GROUND));
        assert_eq!(keys.len(), 4);
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Move")
            .unwrap();
        let shift = [1.0, 0.0, 0.0, 5.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        scene.draft_transform_edges(d, &keys, &shift).unwrap();
        // An unknown key refuses and leaves the draft usable.
        let err = scene.draft_remove_edges(d, &[1]).unwrap_err();
        assert!(err.0.starts_with("UnknownEdge"), "{}", err.0);
        scene.draft_end(d).unwrap();
        let u = units(&scene, GROUND);
        let xs: Vec<f64> = u["regions"][0]["outer"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p[0].as_f64().unwrap())
            .collect();
        assert!(
            xs.iter()
                .all(|&x| (x - 5.0).abs() < 1e-9 || (x - 6.0).abs() < 1e-9),
            "{xs:?}"
        );
        // Copy keeps the original too; remove erases one shape.
        let keys = edge_keys(&u);
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Copy")
            .unwrap();
        let back = [1.0, 0.0, 0.0, -5.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        scene.draft_copy_edges(d, &keys, &back).unwrap();
        scene.draft_end(d).unwrap();
        assert_eq!(
            units(&scene, GROUND)["regions"].as_array().unwrap().len(),
            2
        );
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Erase")
            .unwrap();
        scene.draft_remove_edges(d, &keys).unwrap();
        scene.draft_end(d).unwrap();
        assert_eq!(
            units(&scene, GROUND)["regions"].as_array().unwrap().len(),
            1
        );
    }

    #[test]
    fn move_vertex_and_offset_region() {
        let mut scene = Scene::new();
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "R")
            .unwrap();
        rect(&mut scene, d, 0.0, 0.0, 2.0, 2.0, 0.0);
        scene.draft_end(d).unwrap();
        let region = u64::from_str_radix(
            units(&scene, GROUND)["regions"][0]["key"].as_str().unwrap(),
            16,
        )
        .unwrap();
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Offset")
            .unwrap();
        scene.draft_offset_region(d, region, -0.5).unwrap();
        assert!(scene.draft_offset_region(d, 7, 1.0).is_err());
        scene
            .draft_move_vertex(d, 2.0, 2.0, 0.0, 3.0, 3.0, 0.0)
            .unwrap();
        assert!(
            scene
                .draft_move_vertex(d, 9.0, 9.0, 0.0, 3.0, 3.0, 0.0)
                .is_err()
        );
        scene.draft_end(d).unwrap();
        assert!(units(&scene, GROUND)["regions"].as_array().unwrap().len() >= 2);
    }

    #[test]
    fn cancel_leaves_the_document_byte_identical() {
        let mut scene = Scene::new();
        ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let before = scene.save();
        let d = scene
            .draft_begin_plane(0.0, 0.0, 1.0, 0.0, 0.0, 1.0, "R")
            .unwrap();
        rect(&mut scene, d, 0.5, 0.5, 1.5, 1.5, 1.0);
        assert!(scene.draft_cancel(d).unwrap());
        assert_eq!(scene.save(), before);
        assert!(
            !scene.draft_cancel(d).unwrap(),
            "a second cancel is a stale handle"
        );
    }

    #[test]
    fn stale_and_wrong_handles_refuse() {
        let mut scene = Scene::new();
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "R")
            .unwrap();
        let err = scene.draft_add_segment(d + 1, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0);
        assert!(err.err().unwrap().0.starts_with("StaleDraft"));
        // Only one draft at a time.
        let two = scene.draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "R2");
        assert!(two.err().unwrap().0.starts_with("DraftAlreadyOpen"));
        scene.draft_end(d).unwrap();
        let e = scene.draft_end(d).unwrap_err();
        assert!(e.0.starts_with("StaleDraft"), "{}", e.0);
        assert!(
            scene
                .draft_add_segment(d, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0)
                .is_err()
        );
        let d2 = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "R")
            .unwrap();
        assert_ne!(d, d2);
        assert!(scene.draft_begin_face(1, 1, "x").is_err());
        assert!(scene.draft_begin_sketch(1, "x").is_err());
        assert!(scene.plane_units_json("{}").is_err());
    }

    #[test]
    fn hidden_object_does_not_take_part() {
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let f = top_face(&scene, b);
        scene.set_hidden(&[b], &[]);
        assert!(scene.draft_begin_face(b, f, "x").is_err());
        let d = scene
            .draft_begin_plane(0.0, 0.0, 1.0, 0.0, 0.0, 1.0, "R")
            .unwrap();
        rect(&mut scene, d, 0.5, 0.5, 1.5, 1.5, 1.0);
        let report = json(&scene.draft_end(d).unwrap());
        assert!(report["objects"].as_array().unwrap().is_empty(), "{report}");
    }

    #[test]
    fn instance_draft_maps_points_through_the_pose() {
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let inst = scene.make_component(&[0], &[b]).unwrap();
        let def = scene.instance_def(inst).unwrap();
        let shift = [1.0, 0.0, 0.0, 10.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        scene.transform_instance(inst, &shift).unwrap();
        let member = scene.component_member_objects(def)[0];
        let f = top_face(&scene, member);
        let d = scene
            .draft_begin_face_in_instance(inst, member, f, "Rectangle")
            .unwrap();
        rect(&mut scene, d, 10.5, 0.5, 11.5, 1.5, 1.0);
        let report = json(&scene.draft_end(d).unwrap());
        assert_eq!(report["objects"], serde_json::json!([member]));
        let ctx = format!(r#"{{"face":{{"object":{member},"face":{f}}},"instance":{inst}}}"#);
        let u = units(&scene, &ctx);
        let xs: Vec<f64> = u["units"][0]["edges"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|e| [e["a"][0].as_f64().unwrap(), e["b"][0].as_f64().unwrap()])
            .collect();
        assert!(xs.iter().all(|&x| x >= 10.4), "world x: {xs:?}");
        assert!(
            u["regions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["over"]["face"].is_u64())
        );
        // The same context without the instance reads definition-local space.
        let local = units(
            &scene,
            &format!(r#"{{"face":{{"object":{member},"face":{f}}}}}"#),
        );
        let lx = local["units"][0]["edges"][0]["a"][0].as_f64().unwrap();
        assert!(lx < 2.0, "local x: {lx}");
        // Picking through the pose.
        let hit = json(
            &scene
                .pick_plane_unit(&ctx, &[11.0, 0.5, 5.0, 0.0, 0.0, -1.0], 0.05)
                .unwrap(),
        );
        assert!(hit["edge"].is_string(), "{hit}");
        // A plane draft in the instance, from world coordinates.
        let d = scene
            .draft_begin_plane_in_instance(inst, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, "Line")
            .unwrap();
        scene
            .draft_add_segment(d, 10.2, 0.2, 1.0, 10.4, 0.3, 1.0)
            .unwrap();
        scene.draft_cancel(d).unwrap();
        // A stale instance refuses.
        assert!(
            scene
                .draft_begin_face_in_instance(inst + 1000, member, f, "x")
                .is_err()
        );
    }

    /// Draws a detached circle of `n` facets in the plane z = `c[2]` through
    /// `draft_begin_detached(ctx)` and returns the new sketch.
    fn detached_circle(scene: &mut Scene, ctx: &str, c: [f64; 3], r: f64, n: usize) -> u64 {
        let d = scene.draft_begin_detached(ctx, "Circle").unwrap();
        scene.draft_begin_curve_with(d, &c, r).unwrap();
        for i in 0..n {
            let (a0, a1) = (
                std::f64::consts::TAU * i as f64 / n as f64,
                std::f64::consts::TAU * (i + 1) as f64 / n as f64,
            );
            scene
                .draft_add_segment(
                    d,
                    c[0] + r * trig::cos(a0),
                    c[1] + r * trig::sin(a0),
                    c[2],
                    c[0] + r * trig::cos(a1),
                    c[1] + r * trig::sin(a1),
                    c[2],
                )
                .unwrap();
        }
        scene.draft_end_curve(d).unwrap();
        let report = json(&scene.draft_end(d).unwrap());
        assert!(report["objects"].as_array().unwrap().is_empty(), "{report}");
        let sketches = report["sketches"].as_array().unwrap();
        assert_eq!(sketches.len(), 1, "one new detached sketch: {report}");
        sketches[0].as_u64().unwrap()
    }

    fn sketch_ctx(s: u64) -> String {
        format!(r#"{{"sketch":{s}}}"#)
    }

    /// Detached shapes §4: a detached circle centered on a box's top corner
    /// leaves the face whole, lists only through its own sketch context
    /// (every edge a free store marked detached, its one region extruding
    /// as the sketch's own), lists as its own entry of the whole-document
    /// listing, and extrudes into a new Object.
    #[test]
    fn a_detached_circle_on_a_face_leaves_the_face_whole() {
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let f = top_face(&scene, b);
        let faces = scene.doc.object(object_id(b)).unwrap().faces().len();
        let face_ctx = format!(r#"{{"face":{{"object":{b},"face":{f}}}}}"#);
        let s = detached_circle(&mut scene, &face_ctx, [2.0, 2.0, 1.0], 0.5, 48);
        assert!(scene.doc.sketch(sketch_id(s)).unwrap().detached());
        assert_eq!(
            scene.doc.object(object_id(b)).unwrap().faces().len(),
            faces,
            "the face is not split"
        );
        let top = units(&scene, &face_ctx);
        assert!(
            top["units"].as_array().unwrap().is_empty(),
            "the face's plane has no drawing: {top}"
        );
        assert_eq!(
            top["regions"].as_array().unwrap().len(),
            1,
            "the face alone"
        );

        let own = units(&scene, &sketch_ctx(s));
        assert_eq!(own["units"].as_array().unwrap().len(), 1);
        let edges = own["units"][0]["edges"].as_array().unwrap();
        assert_eq!(edges.len(), 48, "a whole circle");
        assert!(
            edges.iter().all(
                |e| e["store"] == serde_json::json!({"kind":"free","sketch":s,"detached":true})
            )
        );
        let regions = own["regions"].as_array().unwrap();
        assert_eq!(regions.len(), 1);
        assert!(regions[0]["over"].is_null());
        assert_eq!(regions[0]["extrude"]["sketch"].as_u64().unwrap(), s);

        let all = json(&scene.plane_units_all_json().unwrap());
        let entry = all
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["sketch"].as_u64() == Some(s))
            .expect("listed as its own entry");
        assert_eq!(entry["detached"], true);
        assert!((entry["plane"][2].as_f64().unwrap() - 1.0).abs() < 1e-12);

        let region = regions[0]["extrude"]["region"].as_u64().unwrap();
        let cutter = scene.extrude_region(s, region, -0.5).unwrap();
        assert_ne!(cutter, b);
        assert_eq!(scene.object_ids().len(), 2, "a new Object");
        assert_eq!(
            scene.doc.object(object_id(b)).unwrap().faces().len(),
            faces,
            "the box is untouched"
        );
    }

    /// `draft_begin_detached` takes a plane or face context only; a plain
    /// sketch's listing never shows a detached sketch beside it.
    #[test]
    fn draft_begin_detached_takes_a_plane_or_face_context() {
        let mut scene = Scene::new();
        let s = detached_circle(&mut scene, GROUND, [0.0, 0.0, 0.0], 1.0, 24);
        for ctx in [
            sketch_ctx(s),
            r#"{"plane":[0,0,0,0,0,1],"object":1}"#.to_string(),
            "{}".to_string(),
        ] {
            let err = scene.draft_begin_detached(&ctx, "Circle").unwrap_err();
            assert!(err.0.starts_with("BadContext"), "{ctx}: {}", err.0);
        }
        assert!(
            scene
                .draft_begin_detached(&sketch_ctx(s), "x")
                .unwrap_err()
                .0
                .contains("draft_begin_ctx"),
            "the refusal names the way to continue it"
        );
        // A plain rectangle over the detached circle ignores it.
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Rectangle")
            .unwrap();
        rect(&mut scene, d, -0.5, -0.5, 2.0, 0.5, 0.0);
        scene.draft_end(d).unwrap();
        let ground = units(&scene, GROUND);
        assert_eq!(ground["regions"].as_array().unwrap().len(), 1, "{ground}");
        assert_eq!(edge_keys(&ground).len(), 4, "the rectangle alone");
        assert_eq!(
            edge_keys(&units(&scene, &sketch_ctx(s))).len(),
            24,
            "the circle is whole"
        );
    }

    /// `sketch_is_detached` answers for any sketch handle: true for a
    /// detached shape, false for an ordinary free sketch and for an unknown
    /// handle.
    #[test]
    fn sketch_is_detached_reports_the_mode_of_any_sketch() {
        let mut scene = Scene::new();
        let s = detached_circle(
            &mut scene,
            r#"{"plane":[0,0,0,0,0,1]}"#,
            [0.0, 0.0, 0.0],
            0.5,
            12,
        );
        assert!(scene.sketch_is_detached(s));
        let d = scene
            .draft_begin_plane(0.0, 0.0, 5.0, 0.0, 0.0, 1.0, "Line")
            .unwrap();
        scene
            .draft_add_segment(d, 0.0, 0.0, 5.0, 1.0, 0.0, 5.0)
            .unwrap();
        let plain = json(&scene.draft_end(d).unwrap())["sketches"][0]
            .as_u64()
            .unwrap();
        assert!(!scene.sketch_is_detached(plain));
        assert!(!scene.sketch_is_detached(u64::MAX));
    }

    /// `sketch_owner_object` names the owning Object of an object-owned
    /// sketch and is `None` for a free (detached) sketch and for an unknown
    /// handle.
    #[test]
    fn sketch_owner_object_reports_ownership_of_any_sketch() {
        let mut scene = Scene::new();
        let free = detached_circle(
            &mut scene,
            r#"{"plane":[0,0,0,0,0,1]}"#,
            [5.0, 5.0, 0.0],
            0.5,
            12,
        );
        assert_eq!(scene.sketch_owner_object(free), None);
        assert_eq!(scene.sketch_owner_object(u64::MAX), None);
        let b = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let f = top_face(&scene, b);
        let d = scene.draft_begin_face(b, f, "Line").unwrap();
        scene
            .draft_add_segment(d, 0.2, 0.2, 1.0, 0.8, 0.5, 1.0)
            .unwrap();
        scene.draft_end(d).unwrap();
        let ctx = format!(r#"{{"face":{{"object":{b},"face":{f}}}}}"#);
        let u = units(&scene, &ctx);
        let owned = u["units"][0]["edges"][0]["store"]["sketch"]
            .as_u64()
            .unwrap();
        assert_eq!(scene.sketch_owner_object(owned), Some(b));
    }

    /// A `{"sketch":id}` context on a detached sketch is the sketch alone:
    /// a draft opened on it (by context or by handle) arranges with its own
    /// drawing and lowers back into it, never into the face under it.
    #[test]
    fn a_detached_sketchs_context_edits_it_alone() {
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let f = top_face(&scene, b);
        let faces = scene.doc.object(object_id(b)).unwrap().faces().len();
        let face_ctx = format!(r#"{{"face":{{"object":{b},"face":{f}}}}}"#);
        let d = scene.draft_begin_detached(&face_ctx, "Rectangle").unwrap();
        rect(&mut scene, d, 0.5, 0.5, 1.5, 1.5, 1.0);
        let s = json(&scene.draft_end(d).unwrap())["sketches"][0]
            .as_u64()
            .unwrap();
        // A line across it, continuing the sketch: two regions in it.
        let d = scene.draft_begin_ctx(&sketch_ctx(s), "Line").unwrap();
        scene
            .draft_add_segment(d, 1.0, 0.5, 1.0, 1.0, 1.5, 1.0)
            .unwrap();
        let report = json(&scene.draft_end(d).unwrap());
        assert_eq!(report["sketches"], serde_json::json!([s]), "{report}");
        assert!(report["objects"].as_array().unwrap().is_empty());
        let own = units(&scene, &sketch_ctx(s));
        assert_eq!(own["regions"].as_array().unwrap().len(), 2);
        // Move it by handle: still one detached sketch, face still whole.
        let keys = edge_keys(&own);
        let d = scene.draft_begin_sketch(s, "Move").unwrap();
        let shift = [1.0, 0.0, 0.0, 0.25, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        scene.draft_transform_edges(d, &keys, &shift).unwrap();
        scene.draft_end(d).unwrap();
        assert!(scene.doc.sketch(sketch_id(s)).unwrap().detached());
        assert_eq!(scene.doc.object(object_id(b)).unwrap().faces().len(), faces);
        assert!(
            units(&scene, &face_ctx)["units"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        // Offset preview and offset in its own context.
        let own = units(&scene, &sketch_ctx(s));
        let key = u64::from_str_radix(own["regions"][0]["key"].as_str().unwrap(), 16).unwrap();
        let data = scene
            .offset_region_preview(&sketch_ctx(s), key, -0.1)
            .unwrap();
        assert_eq!(data[0], 1.0, "one loop");
        assert!(
            scene.offset_region_preview(&face_ctx, key, -0.1).is_err(),
            "the face's plane does not hold the region"
        );
        let d = scene.draft_begin_ctx(&sketch_ctx(s), "Offset").unwrap();
        scene.draft_offset_region(d, key, -0.1).unwrap();
        scene.draft_end(d).unwrap();
        assert_eq!(
            units(&scene, &sketch_ctx(s))["regions"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        assert_eq!(scene.doc.object(object_id(b)).unwrap().faces().len(), faces);
    }

    /// Detached shapes D16: a pick on a face context also finds the detached
    /// sketches on its plane and says so with `ctx`; a pick on the detached
    /// sketch's own context is confined to it; through an instance the
    /// returned context carries the instance.
    #[test]
    fn pick_plane_unit_probes_detached_sketches() {
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let f = top_face(&scene, b);
        let face_ctx = format!(r#"{{"face":{{"object":{b},"face":{f}}}}}"#);
        let s = detached_circle(&mut scene, &face_ctx, [1.0, 1.0, 1.0], 0.5, 24);
        let own = units(&scene, &sketch_ctx(s));
        let down = |x: f64, y: f64| [x, y, 5.0, 0.0, 0.0, -1.0];

        // Inside the disk: the detached region wins the tie with the face.
        let hit = json(
            &scene
                .pick_plane_unit(&face_ctx, &down(1.0, 1.0), 0.01)
                .unwrap(),
        );
        assert_eq!(hit["region"], own["regions"][0]["key"], "{hit}");
        assert_eq!(hit["ctx"], serde_json::json!({ "sketch": s }));
        // On the rim: its edge, with its context.
        let hit = json(
            &scene
                .pick_plane_unit(&face_ctx, &down(1.5, 1.0), 0.01)
                .unwrap(),
        );
        assert!(hit["edge"].is_string() && hit["run"].is_string(), "{hit}");
        assert_eq!(hit["unit"], own["units"][0]["key"]);
        assert_eq!(hit["ctx"], serde_json::json!({ "sketch": s }));
        // Away from it: the face's own region, no ctx.
        let hit = json(
            &scene
                .pick_plane_unit(&face_ctx, &down(0.1, 0.1), 0.01)
                .unwrap(),
        );
        assert!(
            hit["region"].is_string() && hit.get("ctx").is_none(),
            "{hit}"
        );
        // The same on the plane form of the context.
        let plane_ctx = r#"{"plane":[0,0,1,0,0,1]}"#;
        let hit = json(
            &scene
                .pick_plane_unit(plane_ctx, &down(1.0, 1.0), 0.01)
                .unwrap(),
        );
        assert_eq!(hit["ctx"], serde_json::json!({ "sketch": s }));
        // The sketch's own context: confined, and no ctx (it is the request's).
        let hit = json(
            &scene
                .pick_plane_unit(&sketch_ctx(s), &down(1.0, 1.0), 0.01)
                .unwrap(),
        );
        assert_eq!(hit["region"], own["regions"][0]["key"]);
        assert!(hit.get("ctx").is_none(), "{hit}");
        assert_eq!(
            scene
                .pick_plane_unit(&sketch_ctx(s), &down(0.1, 0.1), 0.01)
                .unwrap(),
            "null",
            "the face is not in a detached sketch's context"
        );
        // A smaller detached shape inside it is the one picked inside both.
        let small = detached_circle(&mut scene, &face_ctx, [1.0, 1.0, 1.0], 0.2, 24);
        let hit = json(
            &scene
                .pick_plane_unit(&face_ctx, &down(1.0, 1.0), 0.01)
                .unwrap(),
        );
        assert_eq!(hit["ctx"], serde_json::json!({ "sketch": small }), "{hit}");
        let hit = json(
            &scene
                .pick_plane_unit(&face_ctx, &down(1.0, 1.35), 0.01)
                .unwrap(),
        );
        assert_eq!(hit["ctx"], serde_json::json!({ "sketch": s }), "{hit}");
        // A hidden one (drawn into a group the user hid) takes no click.
        let other = ground_box(&mut scene, 5.0, 5.0, 6.0, 6.0, 1.0);
        let g = scene.group_nodes(&[0], &[other]).unwrap();
        scene
            .doc
            .set_sketch_group(sketch_id(small), Some(crate::group_id(g)))
            .unwrap();
        scene.set_node_user_hidden(1, g, true).unwrap();
        let hit = json(
            &scene
                .pick_plane_unit(&face_ctx, &down(1.0, 1.0), 0.01)
                .unwrap(),
        );
        assert_eq!(hit["ctx"], serde_json::json!({ "sketch": s }), "{hit}");

        // Through an instance: the detached sketch is the definition's, and
        // the pick's context names the instance too.
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let inst = scene.make_component(&[0], &[b]).unwrap();
        let def = scene.instance_def(inst).unwrap();
        let member = scene.component_member_objects(def)[0];
        let f = top_face(&scene, member);
        let shift = [1.0, 0.0, 0.0, 10.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        scene.transform_instance(inst, &shift).unwrap();
        let ctx = format!(r#"{{"face":{{"object":{member},"face":{f}}},"instance":{inst}}}"#);
        let s = detached_circle(&mut scene, &ctx, [11.0, 1.0, 1.0], 0.5, 24);
        assert!(scene.doc.sketch(sketch_id(s)).unwrap().detached());
        let hit = json(&scene.pick_plane_unit(&ctx, &down(11.0, 1.0), 0.01).unwrap());
        assert_eq!(
            hit["ctx"],
            serde_json::json!({ "sketch": s, "instance": inst }),
            "{hit}"
        );
        // Its listing through that context is in world space.
        let own = units(&scene, &format!(r#"{{"sketch":{s},"instance":{inst}}}"#));
        let x = own["units"][0]["edges"][0]["a"][0].as_f64().unwrap();
        assert!(x > 10.0, "world x: {x}");
    }

    /// `SketchRegionPickJs.detached` says whether the picked region's sketch
    /// is detached; the island copy export copies a detached unit, in plane
    /// too, as a new detached sketch.
    #[test]
    fn region_pick_reports_detached_and_copy_makes_a_new_detached_sketch() {
        let mut scene = Scene::new();
        let s = detached_circle(&mut scene, GROUND, [0.0, 0.0, 0.0], 1.0, 24);
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Rectangle")
            .unwrap();
        rect(&mut scene, d, 5.0, 0.0, 6.0, 1.0, 0.0);
        scene.draft_end(d).unwrap();
        let pick = scene
            .pick_sketch_region(0.0, 0.0, 5.0, 0.0, 0.0, -1.0)
            .unwrap();
        assert_eq!(pick.sketch(), s);
        assert!(pick.detached());
        let plain = scene
            .pick_sketch_region(5.5, 0.5, 5.0, 0.0, 0.0, -1.0)
            .unwrap();
        assert!(!plain.detached());

        let islands = scene.sketch_island_ids(s);
        let shift = [1.0, 0.0, 0.0, 0.5, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let before = scene.doc.sketch(sketch_id(s)).unwrap().clone();
        let report = scene.copy_sketch_islands(s, &islands, &shift).unwrap();
        let report: serde_json::Value = serde_json::from_str(&report).unwrap();
        let copy = report["sketches"][0].as_u64().unwrap();
        assert_ne!(copy, s);
        assert!(scene.doc.sketch(sketch_id(copy)).unwrap().detached());
        assert_eq!(
            scene.doc.sketch(sketch_id(s)).unwrap(),
            &before,
            "the overlapping original is untouched"
        );
        assert_eq!(edge_keys(&units(&scene, &sketch_ctx(copy))).len(), 24);
    }

    /// A recorded detached draw replays to the same document.
    #[test]
    fn detached_drafting_recording_round_trips() {
        recording::reset();
        let mut scene = Scene::new();
        scene.start_recording();
        let b = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let f = top_face(&scene, b);
        let face_ctx = format!(r#"{{"face":{{"object":{b},"face":{f}}}}}"#);
        let s = detached_circle(&mut scene, &face_ctx, [2.0, 2.0, 1.0], 0.5, 24);
        let d = scene.draft_begin_ctx(&sketch_ctx(s), "Line").unwrap();
        scene
            .draft_add_segment(d, 1.5, 2.0, 1.0, 2.5, 2.0, 1.0)
            .unwrap();
        scene.draft_end(d).unwrap();
        let own = units(&scene, &sketch_ctx(s));
        let ex = &own["regions"][0]["extrude"];
        scene
            .extrude_region(
                ex["sketch"].as_u64().unwrap(),
                ex["region"].as_u64().unwrap(),
                -0.5,
            )
            .unwrap();
        let hash = scene.doc.state_hash();
        let rec = scene.take_recording();
        assert!(rec.contains("\"method\":\"draft_begin_detached\""), "{rec}");
        let mut fresh = Scene::new();
        assert_eq!(fresh.replay(&rec).unwrap(), hash);
    }

    /// A plane draft opened through a MIRRORED instance on the world plane
    /// of a member's top face lands on that face: the context plane maps
    /// into the definition keeping its side, so it matches the face's
    /// outward normal and the face takes part in the draft.
    #[test]
    fn a_plane_draft_through_a_mirrored_instance_lands_on_the_member_face() {
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let inst = scene.make_component(&[0], &[b]).unwrap();
        let def = scene.instance_def(inst).unwrap();
        // Mirror x, then shift: the box covers x in [3, 5].
        let mirror = [-1.0, 0.0, 0.0, 5.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        scene.transform_instance(inst, &mirror).unwrap();
        let member = scene.component_member_objects(def)[0];
        let d = scene
            .draft_begin_plane_in_instance(inst, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, "Rectangle")
            .unwrap();
        rect(&mut scene, d, 3.5, 0.5, 4.5, 1.5, 1.0);
        let report = json(&scene.draft_end(d).unwrap());
        assert_eq!(
            report["objects"],
            serde_json::json!([member]),
            "the member's top face took the drawing: {report}"
        );
    }

    #[test]
    fn drafting_recording_round_trips() {
        recording::reset();
        let mut scene = Scene::new();
        scene.start_recording();
        let b = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let f = top_face(&scene, b);
        let d = scene.draft_begin_face(b, f, "Circle").unwrap();
        scene
            .draft_begin_polygon_with(d, &[1.0, 1.0, 1.0], 0.5)
            .unwrap();
        for i in 0..6u32 {
            let (a0, a1) = (
                std::f64::consts::TAU * f64::from(i) / 6.0,
                std::f64::consts::TAU * f64::from(i + 1) / 6.0,
            );
            scene
                .draft_add_segment(
                    d,
                    1.0 + 0.5 * trig::cos(a0),
                    1.0 + 0.5 * trig::sin(a0),
                    1.0,
                    1.0 + 0.5 * trig::cos(a1),
                    1.0 + 0.5 * trig::sin(a1),
                    1.0,
                )
                .unwrap();
        }
        scene.draft_end_curve(d).unwrap();
        scene.draft_end(d).unwrap();
        let keys = edge_keys(&units(
            &scene,
            &format!(r#"{{"face":{{"object":{b},"face":{f}}}}}"#),
        ));
        let d = scene.draft_begin_face(b, f, "Move").unwrap();
        let shift = [1.0, 0.0, 0.0, 0.25, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        scene.draft_transform_edges(d, &keys, &shift).unwrap();
        scene.draft_end(d).unwrap();
        let d = scene
            .draft_begin_plane(0.0, 0.0, 5.0, 0.0, 0.0, 1.0, "Abandoned")
            .unwrap();
        scene
            .draft_add_segment(d, 0.0, 0.0, 5.0, 1.0, 0.0, 5.0)
            .unwrap();
        scene.draft_cancel(d).unwrap();
        let hash = scene.doc.state_hash();
        let rec = scene.take_recording();
        let mut fresh = Scene::new();
        assert_eq!(fresh.replay(&rec).unwrap(), hash);
    }

    // ---------------------------------------- wireframe faces §3.2, §6

    /// A closed polygon as one raw (legacy) sketch gesture on a new sketch
    /// on its plane: recorded and replayable, and closing nothing on its
    /// own, so five faces of a cube can stay open.
    fn raw_face(scene: &mut Scene, corners: &[[f64; 3]]) -> u64 {
        let pts: Vec<Point3> = corners.iter().map(|&c| p3(c)).collect();
        let pl = Plane::from_polygon(&pts).unwrap();
        let (o, n) = (pl.point(), pl.normal());
        let s = scene
            .begin_sketch_on_plane(o.x, o.y, o.z, n.x, n.y, n.z)
            .unwrap();
        scene.sketch_begin_gesture(s).unwrap();
        for i in 0..corners.len() {
            let (a, b) = (corners[i], corners[(i + 1) % corners.len()]);
            scene
                .sketch_add_segment(s, a[0], a[1], a[2], b[0], b[1], b[2])
                .unwrap();
        }
        scene.sketch_end_gesture(s).unwrap();
        s
    }

    const CUBE_TOP: [[f64; 3]; 4] = [[0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]];

    fn open_cube(scene: &mut Scene) -> Vec<u64> {
        let (a, b, c, d) = ([0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]);
        let [a1, b1, c1, d1] = CUBE_TOP;
        vec![
            raw_face(scene, &[a, b, c, d]),
            raw_face(scene, &[a, b, b1, a1]),
            raw_face(scene, &[b, c, c1, b1]),
            raw_face(scene, &[c, d, d1, c1]),
            raw_face(scene, &[d, a, a1, d1]),
        ]
    }

    fn triples(flat: &[f64]) -> Vec<[f64; 3]> {
        flat.chunks(3).map(|c| [c[0], c[1], c[2]]).collect()
    }

    fn has(pts: &[[f64; 3]], q: [f64; 3]) -> bool {
        pts.iter()
            .any(|p| (0..3).all(|i| (p[i] - q[i]).abs() < 1e-9))
    }

    /// §3.2 source 2 on a sketch: every vertex of the snapped island, for
    /// an edge, a region and (no element) the whole sketch; a stale handle
    /// or an unknown kind returns nothing.
    #[test]
    fn snap_owner_points_lists_a_sketch_islands_corners() {
        let mut scene = Scene::new();
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Rectangle")
            .unwrap();
        rect(&mut scene, d, 0.0, 0.0, 2.0, 1.0, 0.0);
        rect(&mut scene, d, 5.0, 5.0, 6.0, 6.0, 0.0);
        let report = json(&scene.draft_end(d).unwrap());
        let s = report["sketches"][0].as_u64().unwrap();
        let sk = scene.doc.sketch(sketch_id(s)).unwrap();
        let (eid, edge) = sk
            .edges()
            .iter()
            .find(|(_, e)| sk.vertices()[e.from].position.x < 3.0)
            .unwrap();
        let _ = edge;
        let region = sk
            .regions()
            .iter()
            .find(|(_, r)| sk.vertices()[r.outer[0]].position.x < 3.0)
            .map(|(id, _)| id.data().as_ffi())
            .unwrap();
        let e = eid.data().as_ffi();
        let corners = [[0., 0., 0.], [2., 0., 0.], [2., 1., 0.], [0., 1., 0.]];
        for (el, kind) in [(Some(e), "sketch-edge"), (Some(region), "sketch-region")] {
            let pts = triples(&scene.snap_owner_points(Some(s), None, el, Some(kind.into()), None));
            assert_eq!(pts.len(), 4, "{kind}: {pts:?}");
            assert!(corners.iter().all(|&c| has(&pts, c)), "{kind}");
        }
        let all = scene.snap_owner_points(Some(s), None, None, Some("sketch-edge".into()), None);
        assert_eq!(all.len(), 8 * 3, "the whole sketch without an element");
        assert!(
            scene
                .snap_owner_points(Some(s), None, Some(e), Some("vertex".into()), None)
                .is_empty()
        );
        assert!(
            scene
                .snap_owner_points(
                    Some(s + 977),
                    None,
                    Some(e),
                    Some("sketch-edge".into()),
                    None
                )
                .is_empty()
        );
    }

    /// §16 R15: a plain corner's snap names no sketch, so the tool picks
    /// the vertex on the click ray and asks with `"sketch-vertex"`: the
    /// picked vertex's island corners come back (and only that island's).
    #[test]
    fn snap_owner_points_lists_a_picked_sketch_vertexs_island() {
        let mut scene = Scene::new();
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Rectangle")
            .unwrap();
        rect(&mut scene, d, 0.0, 0.0, 2.0, 1.0, 0.0);
        rect(&mut scene, d, 5.0, 5.0, 6.0, 6.0, 0.0);
        scene.draft_end(d).unwrap();
        // Straight down onto the corner (2, 1, 0).
        let pick = scene
            .pick_sketch_vertex(2.0, 1.0, 5.0, 0.0, 0.0, -1.0, None)
            .expect("the corner is picked");
        assert!((pick.x - 2.0).abs() < 1e-9 && (pick.y - 1.0).abs() < 1e-9 && pick.z.abs() < 1e-9);
        let pts = triples(&scene.snap_owner_points(
            Some(pick.sketch),
            None,
            Some(pick.vertex),
            Some("sketch-vertex".into()),
            None,
        ));
        assert_eq!(pts.len(), 4, "{pts:?}");
        for c in [[0., 0., 0.], [2., 0., 0.], [2., 1., 0.], [0., 1., 0.]] {
            assert!(has(&pts, c), "{c:?} in {pts:?}");
        }
        // A stale vertex handle returns nothing.
        assert!(
            scene
                .snap_owner_points(
                    Some(pick.sketch),
                    None,
                    Some(pick.vertex + 977),
                    Some("sketch-vertex".into()),
                    None
                )
                .is_empty()
        );
    }

    /// §3.2 source 2 at a corner two shapes share (playtest step 4, walls
    /// stood on a ground square): the gesture starts on every shape that
    /// holds the clicked corner, so each island meeting there lends its
    /// corners, whichever sketch the pick ranked first. Without the
    /// wall's top corners the next wall's height has nothing to snap to,
    /// and the walls' tops miss each other by the cursor's error.
    #[test]
    fn snap_owner_points_at_a_shared_corner_lists_every_shape_meeting_there() {
        let mut scene = Scene::new();
        let (a, b, c, d) = ([0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]);
        let ground = raw_face(&mut scene, &[a, b, c, d]);
        let wall = raw_face(&mut scene, &[a, b, [1., 0., 0.7], [0., 0., 0.7]]);
        let expected = [a, b, c, d, [1., 0., 0.7], [0., 0., 0.7]];
        let vertex_at = |scene: &Scene, s: u64, p: [f64; 3]| {
            let sk = scene.doc.sketch(sketch_id(s)).unwrap();
            sk.vertices()
                .iter()
                .find(|(_, v)| v.position == p3(p))
                .map(|(id, _)| id.data().as_ffi())
                .expect("the corner is a vertex of the sketch")
        };
        for s in [ground, wall] {
            let v = vertex_at(&scene, s, b);
            let pts = triples(&scene.snap_owner_points(
                Some(s),
                None,
                Some(v),
                Some("sketch-vertex".into()),
                None,
            ));
            assert_eq!(pts.len(), expected.len(), "sketch {s}: {pts:?}");
            for p in expected {
                assert!(has(&pts, p), "sketch {s}: {p:?} in {pts:?}");
            }
        }
        // A corner only the ground holds lends the ground's island alone.
        let v = vertex_at(&scene, ground, c);
        let pts = triples(&scene.snap_owner_points(
            Some(ground),
            None,
            Some(v),
            Some("sketch-vertex".into()),
            None,
        ));
        assert_eq!(pts.len(), 4, "{pts:?}");
    }

    /// §3.2 source 2 on a solid: the vertices of the faces around the
    /// snapped vertex, edge or face, world-space through an instance pose.
    #[test]
    fn snap_owner_points_lists_the_faces_around_a_solid_element() {
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 1.0, 1.0, 1.0);
        let obj = scene.doc.object(object_id(b)).unwrap();
        let top = top_face(&scene, b);
        let corner = obj
            .vertices()
            .iter()
            .find(|(_, v)| v.position.approx_eq(Point3::new(0., 0., 1.), 1e-12))
            .map(|(id, _)| id.data().as_ffi())
            .unwrap();
        let edge = obj
            .edges()
            .keys()
            .find(|&e| {
                let (a, b) = obj.edge_endpoints(e).unwrap();
                a.z == 1.0 && b.z == 1.0 && a.y == 0.0 && b.y == 0.0
            })
            .unwrap()
            .data()
            .as_ffi();
        let count = |el: u64, kind: &str| {
            scene
                .snap_owner_points(None, Some(b), Some(el), Some(kind.into()), None)
                .len()
                / 3
        };
        assert_eq!(count(top, "face"), 4);
        assert_eq!(count(edge, "edge"), 6, "the top and the front: 6 corners");
        assert_eq!(count(corner, "vertex"), 7, "three faces at a corner");
        assert_eq!(count(top, "meeting-line"), 0);
        assert_eq!(count(top + 991, "face"), 0, "a stale face");

        // Through an instance: world-space, by the given instance or the
        // registered one; nothing without a placement to map through.
        let inst = scene.make_component(&[0], &[b]).unwrap();
        scene
            .transform_instance(inst, &[1., 0., 0., 10., 0., 1., 0., 0., 0., 0., 1., 0.])
            .unwrap();
        let member = scene
            .doc
            .def_members(scene.doc.instance_def(instance_id(inst)).unwrap())
            .unwrap()[0]
            .data()
            .as_ffi();
        let top = top_face(&scene, member);
        let pts = |scene: &Scene, i: Option<u64>| {
            triples(&scene.snap_owner_points(None, Some(member), Some(top), Some("face".into()), i))
        };
        assert!(pts(&scene, None).is_empty(), "no placement to map through");
        let world = pts(&scene, Some(inst));
        assert_eq!(world.len(), 4);
        assert!(
            has(&world, [10., 0., 1.]) && has(&world, [11., 1., 1.]),
            "{world:?}"
        );
        scene.set_active_inference_instance(Some(inst));
        assert_eq!(pts(&scene, None), world);
    }

    /// §6, §11 stage 5, as §16 R26/R27 amend it: Make Solid on a cube's
    /// floor and three walls declines (the overlay array names the open
    /// rim, one loop of six edges on no one plane, in the warn color) and
    /// changes nothing; with the fourth wall it fills the lid on the way and
    /// makes the solid; the calls record and replay.
    #[test]
    fn make_solid_from_sketches_declines_then_closes_and_replays() {
        recording::reset();
        let mut scene = Scene::new();
        scene.start_recording();
        let (a, b, c, d) = ([0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]);
        let [a1, b1, c1, d1] = CUBE_TOP;
        let four = vec![
            raw_face(&mut scene, &[a, b, c, d]),
            raw_face(&mut scene, &[a, b, b1, a1]),
            raw_face(&mut scene, &[b, c, c1, b1]),
            raw_face(&mut scene, &[c, d, d1, c1]),
        ];
        let hash = scene.state_hash();
        let out = json(&scene.make_solid_from_sketches(four.clone()).unwrap());
        assert_eq!(out["declined"], 1, "{out}");
        assert_eq!(out["created"], 0);
        assert_eq!(out["cells"][0]["declined"]["reason"], "not_closed");
        assert_eq!(scene.state_hash(), hash, "a decline changes nothing");

        let seg = scene.faces_open_edge_segments(four.clone());
        assert_eq!(seg[0], 0.0, "no open edge off the loop");
        assert_eq!(seg[1], 1.0, "one non-planar loop");
        assert_eq!(seg.len(), 2 + 6 * 6, "its six edges");

        raw_face(&mut scene, &[d, a, a1, d1]);
        let out = json(&scene.make_solid_from_sketches(vec![four[1]]).unwrap());
        assert_eq!(out["created"], 1, "{out}");
        let id = out["cells"][0]["created"].as_u64().unwrap();
        assert!(scene.object_solid(id));
        assert_eq!(scene.faces_open_edge_segments(four.clone()), vec![0.0, 0.0]);
        assert!(
            scene.make_solid_from_sketches(four).is_err(),
            "the consumed sketches are gone"
        );

        scene.stop_recording();
        let golden = scene.state_hash();
        let rec = scene.take_recording();
        assert!(rec.contains("\"method\":\"make_solid_from_sketches\""));
        let mut fresh = Scene::new();
        assert_eq!(fresh.replay(&rec).unwrap(), golden);
        assert_eq!(fresh.save(), scene.save());
    }

    /// §16 R22: faces lying over each other (a whole front wall over one
    /// split in two) decline Make Solid with `overlapping_faces`, the count
    /// of edges where they do, and those edges as warn segments after the
    /// (empty) open edges and loops; the same wall drawn twice makes the
    /// solid.
    #[test]
    fn make_solid_names_overlapping_faces_and_takes_one_of_a_twin() {
        let mut scene = Scene::new();
        let (a, b, c, d) = ([0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]);
        let [a1, b1, c1, d1] = CUBE_TOP;
        let (m, m1) = ([0.5, 0., 0.], [0.5, 0., 1.]);
        let ids = vec![
            raw_face(&mut scene, &[a, b, c, d]),
            raw_face(&mut scene, &[a, m, m1, a1]),
            raw_face(&mut scene, &[m, b, b1, m1]),
            raw_face(&mut scene, &[a, b, b1, a1]),
            raw_face(&mut scene, &[b, c, c1, b1]),
            raw_face(&mut scene, &[c, d, d1, c1]),
            raw_face(&mut scene, &[d, a, a1, d1]),
            raw_face(&mut scene, &CUBE_TOP),
        ];
        let hash = scene.state_hash();
        let out = json(&scene.make_solid_from_sketches(ids.clone()).unwrap());
        assert_eq!(out["declined"], 1, "{out}");
        let d0 = &out["cells"][0]["declined"];
        assert_eq!(d0["reason"], "overlapping_faces");
        let n = d0["overlapping_edges"].as_u64().unwrap();
        assert!(n > 0);
        assert_eq!(scene.state_hash(), hash);
        let seg = scene.faces_open_edge_segments(ids);
        assert_eq!(&seg[..2], &[0.0, 0.0], "no open edge, no loop");
        assert_eq!(seg.len(), 2 + 6 * n as usize, "the overlap's edges follow");
        assert!(seg[2..].chunks(3).all(|q| q[1] == 0.0), "all on the front");

        let mut scene = Scene::new();
        let mut ids = open_cube(&mut scene);
        ids.push(raw_face(&mut scene, &CUBE_TOP));
        let twin = raw_face(&mut scene, &CUBE_TOP);
        ids.push(twin);
        let out = json(&scene.make_solid_from_sketches(ids).unwrap());
        assert_eq!(out["created"], 1, "{out}");
        assert!(scene.sketch_ids().contains(&twin), "the later twin stays");
    }

    /// A raw sketch holding one segment `a–b`, on the plane through it with
    /// normal `n` (no close pass runs).
    fn raw_line(scene: &mut Scene, a: [f64; 3], b: [f64; 3], n: [f64; 3]) -> u64 {
        let s = scene
            .begin_sketch_on_plane(a[0], a[1], a[2], n[0], n[1], n[2])
            .unwrap();
        scene.sketch_begin_gesture(s).unwrap();
        scene
            .sketch_add_segment(s, a[0], a[1], a[2], b[0], b[1], b[2])
            .unwrap();
        scene.sketch_end_gesture(s).unwrap();
        s
    }

    fn shift(dx: f64, dy: f64, dz: f64) -> [f64; 12] {
        [1., 0., 0., dx, 0., 1., 0., dy, 0., 0., 1., dz]
    }

    /// §16 R20: a sketch move reports what it closed, in a draw's report
    /// shape. Moving the top face of an open cube into place closes the
    /// cube: `cells` names the new solid and `sketches` the moved sketch,
    /// first; one undo restores the open cube. A move that closes nothing
    /// reports empty `faces_closed` and `cells`.
    #[test]
    fn transform_sketch_islands_reports_the_solid_it_closes() {
        let mut scene = Scene::new();
        open_cube(&mut scene);
        let high: Vec<[f64; 3]> = CUBE_TOP.iter().map(|c| [c[0], c[1], 3.]).collect();
        let top = raw_face(&mut scene, &high);
        let islands = scene.sketch_island_ids(top);
        // Clear of everything: nothing closes.
        let out = json(
            &scene
                .transform_sketch_islands(top, &islands, &shift(0., 0., 1.))
                .unwrap(),
        );
        assert_eq!(out["sketches"][0], top, "{out}");
        assert_eq!(out["faces_closed"], serde_json::json!([]));
        assert_eq!(out["cells"], serde_json::json!([]));
        assert_eq!(out["objects"], serde_json::json!([]));
        assert_eq!(out["kept_as_sketch"], serde_json::json!([]));
        let before = scene.state_hash();
        let islands = scene.sketch_island_ids(top);
        let out = json(
            &scene
                .transform_sketch_islands(top, &islands, &shift(0., 0., -3.))
                .unwrap(),
        );
        assert_eq!(out["sketches"][0], top, "{out}");
        let id = out["cells"][0]["created"]
            .as_u64()
            .unwrap_or_else(|| panic!("a solid: {out}"));
        assert!(scene.object_solid(id));
        scene.scene_undo().unwrap();
        assert_eq!(scene.state_hash(), before, "one undo step");
    }

    /// §16 R20: a sketch copy reports in a draw's report shape too, the
    /// copy's handle first in `sketches`. Copying a high top face onto an
    /// open cube closes it; the source stays.
    #[test]
    fn copy_sketch_islands_reports_the_solid_it_closes() {
        let mut scene = Scene::new();
        open_cube(&mut scene);
        let high: Vec<[f64; 3]> = CUBE_TOP.iter().map(|c| [c[0], c[1], 3.]).collect();
        let top = raw_face(&mut scene, &high);
        let islands = scene.sketch_island_ids(top);
        let before = scene.state_hash();
        let out = json(
            &scene
                .copy_sketch_islands(top, &islands, &shift(0., 0., -2.))
                .unwrap(),
        );
        let copy = out["sketches"][0].as_u64().unwrap();
        assert_ne!(copy, top, "the copy is a sketch of its own");
        let id = out["cells"][0]["created"]
            .as_u64()
            .unwrap_or_else(|| panic!("a solid: {out}"));
        assert!(scene.object_solid(id));
        assert!(scene.sketch_ids().contains(&top), "the source stays");
        scene.scene_undo().unwrap();
        assert_eq!(scene.state_hash(), before, "one undo step");
    }

    /// §16 R20: a move that closes a face on another plane names it in
    /// `faces_closed`: a slanted line moved onto a ground rectangle's
    /// corner closes the triangle with the other slanted line.
    #[test]
    fn transform_sketch_islands_reports_the_faces_it_closes() {
        let mut scene = Scene::new();
        let (a, b, c, d) = ([0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]);
        let apex = [0.5, 0.5, 1.];
        raw_face(&mut scene, &[a, b, c, d]);
        raw_line(&mut scene, apex, a, [1., -1., 0.]);
        let far = raw_line(&mut scene, [5.5, 0.5, 1.], [6., 0., 0.], [1., 1., 0.]);
        let islands = scene.sketch_island_ids(far);
        let out = json(
            &scene
                .transform_sketch_islands(far, &islands, &shift(-5., 0., 0.))
                .unwrap(),
        );
        let closed = out["faces_closed"].as_array().unwrap();
        assert_eq!(closed.len(), 1, "{out}");
        assert_eq!(out["sketches"][0], far);
        assert_eq!(out["cells"], serde_json::json!([]));
    }

    /// §6: a gap whose rim lies on no one plane comes back as a loop (after
    /// the header's open-edge segments, of which there are none).
    #[test]
    fn faces_open_edge_segments_lists_a_non_planar_loop() {
        let mut scene = Scene::new();
        let (a, b, c, d) = ([0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]);
        let [a1, b1, c1, _] = CUBE_TOP;
        let d1 = [0., 1., 2.];
        let five = vec![
            raw_face(&mut scene, &[a, b, c, d]),
            raw_face(&mut scene, &[a, b, b1, a1]),
            raw_face(&mut scene, &[b, c, c1, b1]),
            raw_face(&mut scene, &[c, d, d1, c1]),
            raw_face(&mut scene, &[d, a, a1, d1]),
        ];
        let seg = scene.faces_open_edge_segments(five);
        assert_eq!((seg[0], seg[1]), (0.0, 1.0));
        assert_eq!(seg.len(), 2 + 4 * 6, "the loop's four edges");
    }

    /// The context string the Outliner builds from a whole-document listing
    /// entry's plane numbers (`ctxOfPlane` in `app/src/tools/planeUnits.ts`;
    /// Rust's float formatting is shortest-round-trip, like
    /// `JSON.stringify`).
    fn app_ctx_of_listing_plane(e: &[f64]) -> String {
        let c = app_ctx_numbers(e.try_into().unwrap()).unwrap();
        format!(
            r#"{{"plane":[{},{},{},{},{},{}]}}"#,
            c[0], c[1], c[2], c[3], c[4], c[5]
        )
    }

    /// [`app_ctx_numbers`] matches the app's `canonicalPlane` bit for bit;
    /// the expected values are Node's (V8) output for the same inputs, and
    /// [`js_round`] rounds a negative half up, as `Math.round` does.
    // Node's output rounded to 1e-12, not an approximation of 1/sqrt(2).
    #[allow(clippy::approx_constant)]
    #[test]
    fn app_ctx_numbers_match_the_apps_canonical_plane() {
        assert_eq!(
            app_ctx_numbers([
                0.1,
                -2.3,
                4.56789,
                0.2672612419124244,
                -0.5345224838248488,
                0.8017837257372732
            ]),
            Some([
                1.314547857141,
                -2.629095714286,
                3.943643571426,
                0.267261241912,
                -0.534522483825,
                0.801783725737
            ])
        );
        assert_eq!(
            app_ctx_numbers([3.0, 4.0, 5.0, 3.0, 4.0, 5.0]),
            Some([
                3.000000000001,
                3.999999999999,
                5.000000000004,
                0.424264068712,
                0.565685424949,
                0.707106781187
            ])
        );
        assert_eq!(js_hypot3(1e-200, 3e-200, 2e-200), 3.741657386773941e-200);
        assert_eq!(js_round(-2.5), -2.0);
        assert_eq!(js_round(2.5), 3.0);
        assert_eq!(app_ctx_numbers([0.0, 0.0, 0.0, 0.0, 0.0, 0.0]), None);
        // -0 folds to 0, as the app's `r12` does.
        let c = app_ctx_numbers([0.0, 0.0, 0.0, 0.0, -0.0, 1.0]).unwrap();
        assert!(c.iter().all(|x| x.is_sign_positive()), "{c:?}");
    }

    /// #103: the Outliner seeds its listing cache from the whole-document
    /// read and opens the edit on the context string it builds from each
    /// entry's plane, so every key that read lists must name an edge in a
    /// draft opened on that string — on oblique planes too, where the
    /// string's rounded numbers rebuild a plane that differs from the
    /// sketch's in the last bits. A sweep over pseudo-random oblique planes
    /// (a fixed LCG, so a failure names its plane).
    #[test]
    fn whole_document_listing_keys_name_edges_in_a_draft_on_the_apps_context() {
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut rnd = move || {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((seed >> 11) as f64) / ((1u64 << 53) as f64) * 2.0 - 1.0
        };
        let mut failed = Vec::new();
        for i in 0..300 {
            let n = Vec3::new(rnd(), rnd(), rnd());
            if n.length() < 0.2 {
                continue;
            }
            let n = n * (1.0 / n.length());
            let p = Point3::new(rnd() * 5.0, rnd() * 5.0, rnd() * 5.0);
            let helper = if n.x.abs() < 0.9 {
                Vec3::new(1.0, 0.0, 0.0)
            } else {
                Vec3::new(0.0, 1.0, 0.0)
            };
            let u = n.cross(helper);
            let u = u * (1.0 / u.length());
            let v = n.cross(u);
            let a = p + u * 1.0 + v * 0.3;
            let b = p + u * -0.7 + v * 1.1;
            let mut scene = Scene::new();
            let d = scene
                .draft_begin_plane(p.x, p.y, p.z, n.x, n.y, n.z, "Line")
                .unwrap();
            scene
                .draft_add_segment(d, a.x, a.y, a.z, b.x, b.y, b.z)
                .unwrap();
            scene.draft_end(d).unwrap();
            let all = json(&scene.plane_units_all_json().unwrap());
            let entries = all.as_array().unwrap();
            assert_eq!(entries.len(), 1, "plane {i}: one entry");
            let plane: Vec<f64> = entries[0]["plane"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_f64().unwrap())
                .collect();
            let ctx = app_ctx_of_listing_plane(&plane);
            let keys = edge_keys(&entries[0]["units"]);
            assert_eq!(keys.len(), 1, "plane {i}: one edge");
            let d = scene.draft_begin_ctx(&ctx, "Erase").unwrap();
            if scene.draft_remove_edges(d, &keys).is_err() {
                failed.push((i, ctx.clone()));
            }
            scene.draft_cancel(d).unwrap();
            // The per-context read the cache stands in for agrees too.
            assert_eq!(
                edge_keys(&units(&scene, &ctx)),
                keys,
                "plane {i}: the batch and the context's own listing key alike"
            );
        }
        assert!(
            failed.is_empty(),
            "{} planes failed: {failed:?}",
            failed.len()
        );
    }

    /// Copy and paste of drawing (v1.5 decisions D3): a rectangle named by
    /// its context's listing keys copies to clipboard bytes, its Paste In
    /// Place affine is its bottom center, and a paste with an origin draws
    /// it at the destination as one undo step, reporting where it landed.
    /// The same bytes inserted without an origin (a Library insert) skip it.
    #[test]
    fn drawing_copies_and_pastes_through_the_clipboard() {
        let mut scene = Scene::new();
        let d = scene.draft_begin_ctx(GROUND, "Rect").unwrap();
        rect(&mut scene, d, 1.0, 1.0, 2.0, 2.0, 0.0);
        scene.draft_end(d).unwrap();
        let keys: Vec<String> = edge_keys(&units(&scene, GROUND))
            .into_iter()
            .map(hex)
            .collect();
        let drawing = serde_json::json!([{ "ctx": GROUND, "keys": keys }]).to_string();
        let bytes = scene
            .extract_clipboard(&[], &[], &drawing, "win".into())
            .unwrap();
        let placement = scene
            .extract_clipboard_placement(&[], &[], &drawing)
            .unwrap()
            .expect("a placement");
        assert_eq!(
            (placement[3], placement[7], placement[11]),
            (1.5, 1.5, 0.0),
            "the bottom center"
        );
        // The placement ghost draws the copied lines, and its box is
        // theirs (item coordinates: the 1 m square around the origin).
        let ghost = crate::item_ghost_mesh(&bytes).unwrap();
        assert_eq!(ghost.edge_positions().len(), 4 * 2 * 3);
        assert_eq!(ghost.bbox(), vec![-0.5, -0.5, 0.0, 0.5, 0.5, 0.0]);

        // Paste 3 m along x from where it was copied.
        let mut affine = placement.clone();
        affine[3] += 3.0;
        let report = scene
            .insert_item_composed(&bytes, &affine, None, None, Some("win".into()))
            .unwrap();
        assert_eq!(report.drawn.len(), 1);
        assert_eq!(report.drawn[0].anchors.len(), 4);
        assert!(
            report.drawn[0]
                .anchors
                .iter()
                .any(|(a, _)| a.approx_eq(Point3::new(4.0, 1.0, 0.0), 1e-9)),
            "{:?}",
            report.drawn[0].anchors
        );
        assert_eq!(units(&scene, GROUND)["units"].as_array().unwrap().len(), 2);
        scene.scene_undo().unwrap();
        assert_eq!(
            units(&scene, GROUND)["units"].as_array().unwrap().len(),
            1,
            "one undo removes the paste"
        );

        // A Library insert of the same bytes skips the drawing.
        let report = scene
            .insert_item_composed(&bytes, &affine, None, None, None)
            .unwrap();
        assert_eq!(report.world_sketches_skipped, 1);
        assert!(report.drawn.is_empty());
    }

    /// Paste In Place over a lone ordinary rectangle (the app's flow, D10):
    /// the paste draws a detached twin, which the ground plane's own
    /// listing never shows (`plane_units_json`: "no detached sketch is in
    /// it"), so a count of the plane's units stays at 1. The twin is a
    /// sketch of its own and one undo removes it.
    #[test]
    fn paste_in_place_over_a_lone_sketch_adds_a_twin_the_plane_listing_does_not_show() {
        let mut scene = Scene::new();
        let d = scene.draft_begin_ctx(GROUND, "Rect").unwrap();
        rect(&mut scene, d, 1.0, 1.0, 2.0, 2.0, 0.0);
        scene.draft_end(d).unwrap();
        let keys: Vec<String> = edge_keys(&units(&scene, GROUND))
            .into_iter()
            .map(hex)
            .collect();
        let drawing = serde_json::json!([{ "ctx": GROUND, "keys": keys }]).to_string();
        let bytes = scene
            .extract_clipboard(&[], &[], &drawing, "win".into())
            .unwrap();
        let affine = scene
            .extract_clipboard_placement(&[], &[], &drawing)
            .unwrap()
            .expect("a placement");
        let sketches_before = scene.sketch_ids().len();
        let report = scene
            .insert_item_composed(&bytes, &affine, None, None, Some("win".into()))
            .unwrap();
        assert!(report.drawn[0].detached.is_some(), "the twin was drawn");
        assert_eq!(
            scene.sketch_ids().len(),
            sketches_before + 1,
            "a second sketch"
        );
        // What the app's e2e counted: the plane's listing omits the twin.
        assert_eq!(
            units(&scene, GROUND)["units"].as_array().unwrap().len(),
            1,
            "the ground plane's units do not include the twin"
        );
        let all: serde_json::Value =
            serde_json::from_str(&scene.plane_units_all_json().unwrap()).unwrap();
        assert!(
            all.as_array()
                .unwrap()
                .iter()
                .any(|e| e["detached"] == true),
            "the document-wide listing has the twin as a detached entry"
        );
        scene.scene_undo().unwrap();
        assert_eq!(scene.sketch_ids().len(), sketches_before);
    }

    /// The drawing JSON's other forms: a detached shape named by its
    /// islands copies; a detached sketch's own context with keys is refused
    /// (name its islands); malformed JSON and an empty selection refuse.
    #[test]
    fn clipboard_drawing_json_forms() {
        let mut scene = Scene::new();
        let s = detached_circle(&mut scene, GROUND, [0.0, 0.0, 0.0], 1.0, 16);
        let islands = scene.sketch_island_ids(s);
        let drawing = serde_json::json!([{ "sketch": s, "islands": islands }]).to_string();
        let bytes = scene
            .extract_clipboard(&[], &[], &drawing, "win".into())
            .unwrap();
        let item = kernel::Document::load(&bytes).unwrap();
        let carried = item.carried_drawing();
        assert_eq!(carried.len(), 1);
        assert!(item.sketch(carried[0]).unwrap().detached());

        let whole = serde_json::json!([{ "sketch": s }]).to_string();
        assert!(
            scene
                .extract_clipboard(&[], &[], &whole, "win".into())
                .is_ok()
        );

        let own = serde_json::json!([{ "ctx": sketch_ctx(s), "keys": [] }]).to_string();
        let err = scene
            .extract_clipboard(&[], &[], &own, "win".into())
            .unwrap_err();
        assert!(err.0.starts_with("BadContext"), "{}", err.0);
        let err = scene
            .extract_clipboard(&[], &[], "{", "win".into())
            .unwrap_err();
        assert!(err.0.starts_with("BadDrawing"), "{}", err.0);
        let err = scene
            .extract_clipboard(&[], &[], "[]", "win".into())
            .unwrap_err();
        assert!(err.0.starts_with("EmptyComponent"), "{}", err.0);
    }

    /// A box at the origin, locked; its id and top face.
    fn locked_ground_box(scene: &mut Scene) -> (u64, u64) {
        let b = ground_box(scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        scene.set_nodes_locked(&[0], &[b], true).unwrap();
        (b, top_face(scene, b))
    }

    /// The report of a rectangle drawn in draft `d` on the box's top, and
    /// the new sketch it names, which must be detached and leave the box.
    fn locked_face_rect(scene: &mut Scene, b: u64, d: u64) -> u64 {
        let faces = scene.doc.object(object_id(b)).unwrap().faces().len();
        rect(scene, d, 0.5, 0.5, 1.5, 1.5, 1.0);
        let report = json(&scene.draft_end(d).unwrap());
        assert_eq!(report["objects"], serde_json::json!([]), "{report}");
        let sketches = report["sketches"].as_array().unwrap();
        assert_eq!(sketches.len(), 1, "one new sketch: {report}");
        let s = sketches[0].as_u64().unwrap();
        assert!(scene.doc.sketch(sketch_id(s)).unwrap().detached());
        assert_eq!(
            scene.doc.object(object_id(b)).unwrap().faces().len(),
            faces,
            "the locked face is not cut"
        );
        s
    }

    /// OW-1 (v1.5 owner's items D1): drawing on a face of a locked Object
    /// opens the draft detached, so the shape is one new detached sketch
    /// and the face is whole. The face's own context stays a plane
    /// context: its listing is what it was before the draw (a frozen
    /// Object takes no part in it, so it lists nothing), and after unlock
    /// it is the face alone, whole. The shape pulls into a new Object.
    #[test]
    fn a_face_draft_on_a_locked_object_draws_a_detached_shape() {
        let mut scene = Scene::new();
        let (b, f) = locked_ground_box(&mut scene);
        let face_ctx = format!(r#"{{"face":{{"object":{b},"face":{f}}}}}"#);
        let listed = units(&scene, &face_ctx);
        let d = scene.draft_begin_face(b, f, "Rectangle").unwrap();
        let s = locked_face_rect(&mut scene, b, d);
        assert_eq!(units(&scene, &face_ctx), listed, "the face's listing");

        scene.set_nodes_locked(&[0], &[b], false).unwrap();
        let u = units(&scene, &face_ctx);
        let regions = u["regions"].as_array().unwrap();
        assert_eq!(regions.len(), 1, "the face alone: {u}");
        assert_eq!(regions[0]["over"]["object"], serde_json::json!(b), "{u}");
        assert_eq!(regions[0]["over"]["face"], serde_json::json!(f), "{u}");
        assert_eq!(regions[0]["holes"], serde_json::json!([]), "whole: {u}");
        assert!(u["units"].as_array().unwrap().is_empty(), "{u}");

        // It pulls into a new Object; the box keeps its faces.
        let faces = scene.doc.object(object_id(b)).unwrap().faces().len();
        let own = units(&scene, &sketch_ctx(s));
        let ex = &own["regions"][0]["extrude"];
        let made = scene
            .extrude_region(
                ex["sketch"].as_u64().unwrap(),
                ex["region"].as_u64().unwrap(),
                0.5,
            )
            .unwrap();
        assert_ne!(made, b);
        assert_eq!(scene.doc.object(object_id(b)).unwrap().faces().len(), faces);
    }

    /// OW-1: the detached shape drawn on a locked face pulls into a new
    /// Object while the box is STILL locked, the way Push/Pull reaches it:
    /// the face and the region are picked on one ray and tie on depth from
    /// any eye point (oblique, far, a non-unit direction), the region is
    /// detached, and `extrude_region` makes a new Object. The locked box is
    /// untouched and stays locked.
    #[test]
    fn a_detached_shape_on_a_locked_face_pulls_while_the_box_stays_locked() {
        let mut scene = Scene::new();
        let (b, f) = locked_ground_box(&mut scene);
        let d = scene.draft_begin_face(b, f, "Rectangle").unwrap();
        locked_face_rect(&mut scene, b, d);
        let before = scene.doc.state_hash();
        let faces = scene.doc.object(object_id(b)).unwrap().faces().len();

        for (o, t) in [
            ([23.0, -17.0, 11.0], [1.1, 0.9, 1.0]),
            ([-40.0, 33.0, 9.0], [0.7, 1.3, 1.0]),
            ([3.0, 2.0, 400.0], [1.2, 1.2, 1.0]),
            ([1.0e3, -2.0e3, 1.5e3], [1.0, 1.0, 1.0]),
        ] {
            let dir = [
                (t[0] - o[0]) * 3.7,
                (t[1] - o[1]) * 3.7,
                (t[2] - o[2]) * 3.7,
            ];
            let face = scene
                .pick_face(o[0], o[1], o[2], dir[0], dir[1], dir[2])
                .unwrap();
            let region = scene
                .pick_sketch_region(o[0], o[1], o[2], dir[0], dir[1], dir[2])
                .unwrap();
            // The region's depth is in raw-ray units, the face's in metres
            // along the normalized ray (the app scales one onto the other).
            let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
            assert!(
                (region.depth() * len - face.depth()).abs() <= 1e-7,
                "the shape ties with the face from {o:?}: {} vs {}",
                region.depth() * len,
                face.depth()
            );
        }
        let face = scene.pick_face(1.0, 1.0, 5.0, 0.0, 0.0, -1.0).unwrap();
        assert_eq!(face.object(), b);
        let region = scene
            .pick_sketch_region(1.0, 1.0, 5.0, 0.0, 0.0, -1.0)
            .unwrap();
        assert!(region.detached(), "the shape on the face is detached");
        assert!(
            region.depth() <= face.depth() + 1e-7,
            "the shape ties with the face it lies on: {} vs {}",
            region.depth(),
            face.depth()
        );
        let made = scene
            .extrude_region(region.sketch(), region.region(), 0.5)
            .unwrap();
        assert_ne!(made, b);
        assert_ne!(scene.doc.state_hash(), before, "a new Object");
        assert_eq!(scene.doc.object(object_id(b)).unwrap().faces().len(), faces);
        assert!(scene.node_locked(0, b).unwrap(), "the box stays locked");
        assert!(
            scene.node_frozen(0, made).unwrap().is_none(),
            "the new Object is free"
        );
    }

    /// The same through `draft_begin_ctx` with a face form.
    #[test]
    fn a_face_context_draft_on_a_locked_object_draws_a_detached_shape() {
        let mut scene = Scene::new();
        let (b, f) = locked_ground_box(&mut scene);
        let face_ctx = format!(r#"{{"face":{{"object":{b},"face":{f}}}}}"#);
        let d = scene.draft_begin_ctx(&face_ctx, "Rectangle").unwrap();
        locked_face_rect(&mut scene, b, d);
    }

    /// A face of a member of a locked shape still refuses: even a detached
    /// drawing in the shape's frame would edit it.
    #[test]
    fn a_face_draft_in_a_locked_shape_is_refused() {
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let inst = scene.make_component(&[0], &[b]).unwrap();
        let def = scene.instance_def(inst).unwrap();
        let member = scene.component_member_objects(def)[0];
        let f = top_face(&scene, member);
        scene.set_nodes_locked(&[2], &[inst], true).unwrap();
        let before = scene.doc.state_hash();
        let err = scene
            .draft_begin_face_in_instance(inst, member, f, "Rectangle")
            .unwrap_err();
        assert!(err.0.starts_with("LockedNode"), "{}", err.0);
        assert!(scene.doc.draft_sketch().is_none(), "no draft opened");
        assert_eq!(scene.doc.state_hash(), before);
    }

    /// A recorded face draw on a locked Object replays to the same state:
    /// `DraftBeginFace` replays through the same detached branch.
    #[test]
    fn a_locked_face_draw_recording_round_trips() {
        recording::reset();
        let mut scene = Scene::new();
        scene.start_recording();
        let (b, f) = locked_ground_box(&mut scene);
        let d = scene.draft_begin_face(b, f, "Rectangle").unwrap();
        locked_face_rect(&mut scene, b, d);
        let hash = scene.doc.state_hash();
        let rec = scene.take_recording();
        assert!(rec.contains("\"method\":\"draft_begin_face\""), "{rec}");
        let mut fresh = Scene::new();
        assert_eq!(fresh.replay(&rec).unwrap(), hash);
    }

    // ------------------------------------------------ duplicate draw twin
    //
    // docs/design/duplicate-draw-twin.md D2 and D12, written before the code
    // they pin. A draw tool opts in with `draft_twin_if_unchanged`; a draft
    // that then records nothing is drawn again as a new detached sketch.

    const IDENT: [f64; 12] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

    #[derive(Clone, Copy, Debug)]
    enum Shape {
        Rect,
        Circle,
        Polygon,
        Arc,
        Line,
    }

    impl Shape {
        /// The edges one draw of the shape holds.
        fn edges(self) -> usize {
            match self {
                Shape::Rect => 4,
                Shape::Circle => 24,
                Shape::Polygon => 6,
                Shape::Arc => 8,
                Shape::Line => 1,
            }
        }

        fn analytic(self) -> bool {
            matches!(self, Shape::Circle | Shape::Polygon | Shape::Arc)
        }
    }

    /// Draws `shape` of size `size` with its low corner at `(ox, oy)` on
    /// height `z`, into the open draft `d`, the way the tools issue it.
    fn shape_at(scene: &mut Scene, d: u64, shape: Shape, z: f64, ox: f64, oy: f64, size: f64) {
        let (cx, cy, r) = (ox + size / 2.0, oy + size / 2.0, size / 2.0);
        let ring = |scene: &mut Scene, n: usize, from: f64, to: f64| {
            for i in 0..n {
                let (a0, a1) = (
                    from + (to - from) * i as f64 / n as f64,
                    from + (to - from) * (i + 1) as f64 / n as f64,
                );
                scene
                    .draft_add_segment(
                        d,
                        cx + r * trig::cos(a0),
                        cy + r * trig::sin(a0),
                        z,
                        cx + r * trig::cos(a1),
                        cy + r * trig::sin(a1),
                        z,
                    )
                    .unwrap();
            }
        };
        match shape {
            Shape::Rect => rect(scene, d, ox, oy, ox + size, oy + size, z),
            Shape::Circle => {
                scene.draft_begin_curve_with(d, &[cx, cy, z], r).unwrap();
                ring(scene, 24, 0.0, std::f64::consts::TAU);
                scene.draft_end_curve(d).unwrap();
            }
            Shape::Polygon => {
                scene.draft_begin_polygon_with(d, &[cx, cy, z], r).unwrap();
                ring(scene, 6, 0.0, std::f64::consts::TAU);
                scene.draft_end_curve(d).unwrap();
            }
            Shape::Arc => {
                scene.draft_begin_curve_with(d, &[cx, cy, z], r).unwrap();
                ring(scene, 8, 0.0, std::f64::consts::FRAC_PI_2);
                scene.draft_end_curve(d).unwrap();
            }
            Shape::Line => {
                scene
                    .draft_add_segment(d, ox, oy, z, ox + size, oy, z)
                    .unwrap();
            }
        }
    }

    fn live_sketch_count(scene: &Scene) -> usize {
        scene.doc.sketch_ids().len()
    }

    fn detached_sketch_ids(scene: &Scene) -> Vec<u64> {
        scene
            .doc
            .sketch_ids()
            .into_iter()
            .filter(|&s| scene.doc.sketch(s).is_some_and(|sk| sk.detached()))
            .map(|s| s.data().as_ffi())
            .collect()
    }

    /// One shape drawn through `open`, with or without the twin flag.
    /// Returns the draft's report.
    #[allow(clippy::too_many_arguments)]
    fn draw_through(
        scene: &mut Scene,
        open: &dyn Fn(&mut Scene) -> u64,
        flag: bool,
        shape: Shape,
        z: f64,
        ox: f64,
        oy: f64,
        size: f64,
    ) -> Value {
        let d = open(scene);
        if flag {
            scene.draft_twin_if_unchanged(d).unwrap();
        }
        shape_at(scene, d, shape, z, ox, oy, size);
        json(&scene.draft_end(d).unwrap())
    }

    /// What a duplicate draw must do wherever it lands. `make_original`
    /// draws the original and returns a handle `open` may use; `open`
    /// starts the draft the tool would. Checks, in order: the same draw
    /// without the flag records nothing; with the flag it records one step
    /// and one new detached sketch with every edge of the shape (and its
    /// analytic record), not owned by an Object, leaving the original as it
    /// was; undo restores the exact bytes and redo reproduces the twin; the
    /// bytes save, load and save to themselves with the twin kept. Returns
    /// the twin's sketch id.
    #[allow(clippy::too_many_arguments)]
    fn assert_twin(
        scene: &mut Scene,
        shape: Shape,
        make_original: &dyn Fn(&mut Scene) -> u64,
        open: &dyn Fn(&mut Scene, u64) -> u64,
        z: f64,
        ox: f64,
        oy: f64,
        size: f64,
    ) -> u64 {
        let original = make_original(scene);
        let open_it = |s: &mut Scene| open(s, original);
        let originals: Vec<(u64, usize)> = scene
            .doc
            .sketch_ids()
            .into_iter()
            .map(|s| {
                (
                    s.data().as_ffi(),
                    scene.doc.sketch(s).unwrap().edges().len(),
                )
            })
            .collect();

        // The flag unset: today's behavior, nothing recorded.
        let depth = scene.undo_depth();
        let hash = scene.doc.state_hash();
        let plain = draw_through(scene, &open_it, false, shape, z, ox, oy, size);
        assert_eq!(
            scene.undo_depth(),
            depth,
            "{shape:?}: precondition: an ordinary duplicate records nothing"
        );
        assert_eq!(scene.doc.state_hash(), hash);
        assert!(plain["sketches"].as_array().unwrap().is_empty(), "{plain}");

        // The flag set: a twin.
        let before_bytes = scene.save();
        let sketches = live_sketch_count(scene);
        let report = draw_through(scene, &open_it, true, shape, z, ox, oy, size);
        assert_eq!(
            scene.undo_depth(),
            depth + 1,
            "{shape:?}: a flagged duplicate draw records one undo step: {report}"
        );
        let new = report["sketches"].as_array().unwrap();
        assert_eq!(new.len(), 1, "{shape:?}: one new sketch: {report}");
        let twin = new[0].as_u64().unwrap();
        assert_eq!(live_sketch_count(scene), sketches + 1);
        let sk = scene.doc.sketch(sketch_id(twin)).expect("the twin is live");
        assert!(sk.detached(), "{shape:?}: the twin is a separate shape");
        assert_eq!(sk.edges().len(), shape.edges(), "{shape:?}: every edge");
        assert!(
            scene.doc.sketch_owner_object(sketch_id(twin)).is_none(),
            "never owned by an Object"
        );
        if shape.analytic() {
            let chains = sk
                .edges()
                .values()
                .filter_map(|e| e.curve)
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .filter(|&c| sk.curve_analytic(c).is_some())
                .count();
            assert_eq!(chains, 1, "{shape:?}: the analytic record is kept");
        }
        for (id, edges) in originals {
            assert_eq!(
                scene.doc.sketch(sketch_id(id)).map(|k| k.edges().len()),
                Some(edges),
                "the original sketch is untouched"
            );
        }

        // Undo and redo are exact.
        let after_hash = scene.doc.state_hash();
        let after_bytes = scene.save();
        scene.scene_undo().unwrap();
        assert_eq!(scene.undo_depth(), depth, "one undo removes the twin");
        assert_eq!(scene.doc.state_hash(), hash);
        assert_eq!(scene.save(), before_bytes, "undo restores the exact bytes");
        scene.scene_redo().unwrap();
        assert_eq!(scene.doc.state_hash(), after_hash);
        assert_eq!(scene.save(), after_bytes, "redo reproduces the twin");

        // Save, load, save is byte-equal and keeps the twin.
        let mut fresh = Scene::new();
        fresh.load_core(&after_bytes).unwrap();
        assert_eq!(fresh.save(), after_bytes);
        // Slot ids are compacted on load, so the twin is found by content,
        // not by its live id. A save taken inside an explode session holds
        // the open definition's sketches on loan, so that case is checked
        // by the caller after the session closes.
        if scene.explode_session_instance().is_none() {
            assert_loaded_twin(scene, &fresh, twin, &detached_sketch_ids);
        }
        twin
    }

    /// `fresh` (a load of `scene`'s save) holds as many detached sketches
    /// as `scene`, and one of them has the twin's edge and curve content.
    /// `owned` lists the sketches of one place: the document's own, or
    /// a definition's.
    fn assert_loaded_twin(
        scene: &Scene,
        fresh: &Scene,
        twin: u64,
        owned: &dyn Fn(&Scene) -> Vec<u64>,
    ) {
        let content = |sc: &Scene, id: u64| {
            let sk = sc.doc.sketch(sketch_id(id)).unwrap();
            let detached = sk.detached();
            (
                detached,
                sk.edges().len(),
                sk.edges()
                    .values()
                    .filter_map(|e| e.curve)
                    .collect::<std::collections::BTreeSet<_>>()
                    .len(),
            )
        };
        let before = owned(scene);
        let after = owned(fresh);
        assert_eq!(
            after.iter().filter(|&&i| content(fresh, i).0).count(),
            before.iter().filter(|&&i| content(scene, i).0).count(),
            "the loaded document keeps every detached sketch"
        );
        let want = content(scene, twin);
        assert!(want.0);
        assert!(
            after.iter().any(|&i| content(fresh, i) == want),
            "the loaded document holds the twin's shape"
        );
    }

    fn ground_open(scene: &mut Scene, _original: u64) -> u64 {
        scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Shape")
            .unwrap()
    }

    /// Draws the original on the ground through an ordinary draft; returns
    /// its sketch.
    fn ground_original(shape: Shape) -> impl Fn(&mut Scene) -> u64 {
        move |scene| {
            let r = draw_through(
                scene,
                &|s| ground_open(s, 0),
                false,
                shape,
                0.0,
                1.0,
                1.0,
                2.0,
            );
            r["sketches"][0].as_u64().expect("the original's sketch")
        }
    }

    fn twin_on_the_ground(shape: Shape) {
        let mut scene = Scene::new();
        assert_twin(
            &mut scene,
            shape,
            &ground_original(shape),
            &ground_open,
            0.0,
            1.0,
            1.0,
            2.0,
        );
    }

    #[test]
    fn a_duplicate_rectangle_on_the_ground_makes_a_twin() {
        twin_on_the_ground(Shape::Rect);
    }

    #[test]
    fn a_duplicate_circle_on_the_ground_makes_a_twin() {
        twin_on_the_ground(Shape::Circle);
    }

    #[test]
    fn a_duplicate_polygon_on_the_ground_makes_a_twin() {
        twin_on_the_ground(Shape::Polygon);
    }

    #[test]
    fn a_duplicate_arc_on_the_ground_makes_a_twin() {
        twin_on_the_ground(Shape::Arc);
    }

    #[test]
    fn a_duplicate_line_on_the_ground_makes_a_twin() {
        twin_on_the_ground(Shape::Line);
    }

    /// Over a free sketch built by hand (not through a draft).
    #[test]
    fn a_duplicate_over_a_free_sketch_makes_a_twin() {
        let mut scene = Scene::new();
        assert_twin(
            &mut scene,
            Shape::Rect,
            &|s| {
                let sk = s.begin_ground_sketch().unwrap();
                for (a, b) in [
                    ([1.0, 1.0], [3.0, 1.0]),
                    ([3.0, 1.0], [3.0, 3.0]),
                    ([3.0, 3.0], [1.0, 3.0]),
                    ([1.0, 3.0], [1.0, 1.0]),
                ] {
                    s.sketch_add_segment(sk, a[0], a[1], 0.0, b[0], b[1], 0.0)
                        .unwrap();
                }
                sk
            },
            &ground_open,
            0.0,
            1.0,
            1.0,
            2.0,
        );
    }

    /// A rectangle over the imprint it already made on a live Object's face
    /// is a free top-level twin; the Object's faces do not change.
    #[test]
    fn a_duplicate_over_an_imprint_on_an_objects_face_makes_a_twin() {
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 4.0, 4.0, 1.0);
        let f = top_face(&scene, b);
        let faces = scene.doc.object(object_id(b)).unwrap().faces().len();
        let open = move |s: &mut Scene, _: u64| s.draft_begin_face(b, f, "Rectangle").unwrap();
        assert_twin(
            &mut scene,
            Shape::Rect,
            &|s| {
                let r = draw_through(s, &|s| open(s, 0), false, Shape::Rect, 1.0, 1.0, 1.0, 2.0);
                assert_eq!(r["sketches"].as_array().unwrap().len(), 0, "{r}");
                0
            },
            &open,
            1.0,
            1.0,
            1.0,
            2.0,
        );
        assert_eq!(
            scene.doc.object(object_id(b)).unwrap().faces().len(),
            faces + 1,
            "the imprint split the face once; the twin adds no face"
        );
    }

    /// A rectangle on the face's own outline is a twin too.
    #[test]
    fn a_duplicate_over_the_outline_of_an_objects_face_makes_a_twin() {
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 4.0, 4.0, 1.0);
        let f = top_face(&scene, b);
        let faces = scene.doc.object(object_id(b)).unwrap().faces().len();
        assert_twin(
            &mut scene,
            Shape::Rect,
            &|_| 0,
            &move |s, _| s.draft_begin_face(b, f, "Rectangle").unwrap(),
            1.0,
            0.0,
            0.0,
            4.0,
        );
        assert_eq!(
            scene.doc.object(object_id(b)).unwrap().faces().len(),
            faces,
            "the face is not split"
        );
    }

    /// A line along an edge of another plane's sketch that lies in this
    /// plane adds nothing today; with the flag it is a twin on this plane.
    #[test]
    fn a_line_along_another_planes_edge_makes_a_twin() {
        let mut scene = Scene::new();
        // A square on the plane x = 0 whose bottom edge lies on the ground.
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 1.0, 0.0, 0.0, "Rectangle")
            .unwrap();
        for (a, b) in [
            ([0.0, 0.0], [2.0, 0.0]),
            ([2.0, 0.0], [2.0, 2.0]),
            ([2.0, 2.0], [0.0, 2.0]),
            ([0.0, 2.0], [0.0, 0.0]),
        ] {
            scene
                .draft_add_segment(d, 0.0, a[0], a[1], 0.0, b[0], b[1])
                .unwrap();
        }
        scene.draft_end(d).unwrap();
        // The ground line along that edge: x 0, y 0..2 (a Line's size runs
        // along x, so draw it directly).
        let line = |s: &mut Scene, flag: bool| {
            let d = s
                .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Line")
                .unwrap();
            if flag {
                s.draft_twin_if_unchanged(d).unwrap();
            }
            s.draft_add_segment(d, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0)
                .unwrap();
            json(&s.draft_end(d).unwrap())
        };
        let depth = scene.undo_depth();
        let hash = scene.doc.state_hash();
        line(&mut scene, false);
        assert_eq!(scene.undo_depth(), depth, "precondition: records nothing");
        let report = line(&mut scene, true);
        assert_eq!(scene.undo_depth(), depth + 1, "{report}");
        let twin = report["sketches"][0].as_u64().expect("the twin");
        let sk = scene.doc.sketch(sketch_id(twin)).unwrap();
        assert!(sk.detached());
        assert_eq!(sk.edges().len(), 1);
        scene.scene_undo().unwrap();
        assert_eq!(scene.doc.state_hash(), hash);
    }

    /// Inside an open component session the twin belongs to the open
    /// definition, as a Ctrl/Cmd-tap draw there does; undo is exact.
    #[test]
    fn a_duplicate_inside_an_open_component_makes_a_twin_of_the_definition() {
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let comp = scene.make_component(&[0], &[b]).unwrap();
        let inst = scene.instances_of(comp)[0];
        scene.open_explode_session(inst).unwrap();
        let twin = assert_twin(
            &mut scene,
            Shape::Rect,
            &ground_original(Shape::Rect),
            &ground_open,
            0.0,
            1.0,
            1.0,
            2.0,
        );
        scene.close_explode_session().unwrap();
        let bytes = scene.save();
        let mut fresh = Scene::new();
        fresh.load_core(&bytes).unwrap();
        assert_eq!(fresh.save(), bytes);
        let comp_sketches = |sc: &Scene| {
            let c = sc.doc.component_ids()[0];
            sc.doc
                .def_member_sketches(c)
                .unwrap()
                .into_iter()
                .map(|k| k.data().as_ffi())
                .collect::<Vec<_>>()
        };
        assert_loaded_twin(&scene, &fresh, twin, &comp_sketches);
        assert!(
            scene.doc.sketch(sketch_id(twin)).unwrap().detached(),
            "still a separate shape after the session closes"
        );
        assert!(
            scene.doc.sketch_owner_component(sketch_id(twin)).is_some(),
            "the twin belongs to the open definition"
        );
    }

    /// A draft opened on an existing free sketch.
    #[test]
    fn a_duplicate_drawn_on_an_existing_sketch_makes_a_twin() {
        let mut scene = Scene::new();
        assert_twin(
            &mut scene,
            Shape::Rect,
            &ground_original(Shape::Rect),
            &|s, orig| s.draft_begin_sketch(orig, "Rectangle").unwrap(),
            0.0,
            1.0,
            1.0,
            2.0,
        );
    }

    /// A draft opened on an existing DETACHED sketch: the duplicate is a
    /// second detached sketch, not more edges in the first.
    #[test]
    fn a_duplicate_drawn_in_a_detached_sketch_makes_a_second_one() {
        let mut scene = Scene::new();
        let first = Cell::new(0u64);
        let twin = assert_twin(
            &mut scene,
            Shape::Rect,
            &|s| {
                let d = s.draft_begin_detached(GROUND, "Rectangle").unwrap();
                shape_at(s, d, Shape::Rect, 0.0, 1.0, 1.0, 2.0);
                let r = json(&s.draft_end(d).unwrap());
                let id = r["sketches"][0].as_u64().unwrap();
                first.set(id);
                id
            },
            &|s, orig| s.draft_begin_sketch(orig, "Rectangle").unwrap(),
            0.0,
            1.0,
            1.0,
            2.0,
        );
        assert_ne!(twin, first.get(), "a new sketch, not the first one");
    }

    /// An opted-in draft that drew nothing records nothing and makes no twin.
    #[test]
    fn an_empty_record_records_nothing() {
        let mut scene = Scene::new();
        ground_original(Shape::Rect)(&mut scene);
        let depth = scene.undo_depth();
        let hash = scene.doc.state_hash();
        let d = ground_open(&mut scene, 0);
        scene.draft_twin_if_unchanged(d).unwrap();
        let r = json(&scene.draft_end(d).unwrap());
        assert!(r["sketches"].as_array().unwrap().is_empty(), "{r}");
        assert_eq!(scene.undo_depth(), depth);
        assert_eq!(scene.doc.state_hash(), hash);
    }

    /// An unflagged duplicate draw is silent, as today.
    #[test]
    fn a_duplicate_draw_without_the_flag_records_nothing() {
        let mut scene = Scene::new();
        ground_original(Shape::Rect)(&mut scene);
        let depth = scene.undo_depth();
        let sketches = live_sketch_count(&scene);
        let r = draw_through(
            &mut scene,
            &|s| ground_open(s, 0),
            false,
            Shape::Rect,
            0.0,
            1.0,
            1.0,
            2.0,
        );
        assert!(r["sketches"].as_array().unwrap().is_empty(), "{r}");
        assert_eq!(scene.undo_depth(), depth);
        assert_eq!(live_sketch_count(&scene), sketches);
    }

    /// A call the record cannot replay (here a transform of existing edges)
    /// makes the draft's record unusable: no twin, even with the flag. The
    /// control, the same draw with only replayable calls, makes one.
    #[test]
    fn a_non_replayable_call_records_nothing() {
        let mut scene = Scene::new();
        ground_original(Shape::Rect)(&mut scene);
        let depth = scene.undo_depth();
        let hash = scene.doc.state_hash();
        let keys = edge_keys(&units(&scene, GROUND));
        let d = ground_open(&mut scene, 0);
        scene.draft_twin_if_unchanged(d).unwrap();
        scene.draft_transform_edges(d, &keys, &IDENT).unwrap();
        shape_at(&mut scene, d, Shape::Rect, 0.0, 1.0, 1.0, 2.0);
        let r = json(&scene.draft_end(d).unwrap());
        assert!(r["sketches"].as_array().unwrap().is_empty(), "{r}");
        assert_eq!(scene.undo_depth(), depth, "nothing recorded");
        assert_eq!(scene.doc.state_hash(), hash);

        // The control: replayable calls only.
        let r = draw_through(
            &mut scene,
            &|s| ground_open(s, 0),
            true,
            Shape::Rect,
            0.0,
            1.0,
            1.0,
            2.0,
        );
        assert_eq!(
            scene.undo_depth(),
            depth + 1,
            "control: replayable calls twin: {r}"
        );
        scene.scene_undo().unwrap();
        assert_eq!(scene.doc.state_hash(), hash);
    }

    /// A recorded session with a twin replays to the same state, and its
    /// recording carries the opt-in call.
    #[test]
    fn a_recorded_twin_replays_to_the_same_state() {
        recording::reset();
        let mut scene = Scene::new();
        scene.start_recording();
        ground_original(Shape::Circle)(&mut scene);
        let r = draw_through(
            &mut scene,
            &|s| ground_open(s, 0),
            true,
            Shape::Circle,
            0.0,
            1.0,
            1.0,
            2.0,
        );
        assert_eq!(r["sketches"].as_array().unwrap().len(), 1, "a twin: {r}");
        let hash = scene.doc.state_hash();
        let rec = scene.take_recording();
        assert!(
            rec.contains("\"method\":\"draft_twin_if_unchanged\""),
            "the opt-in is recorded: {rec}"
        );
        let mut fresh = Scene::new();
        assert_eq!(fresh.replay(&rec).unwrap(), hash);
        assert_eq!(detached_sketch_ids(&fresh).len(), 1, "the twin replays");
    }

    // ---------------------------------------------------- D12: pick ties

    /// A pair built from two separate draws: an ordinary 2 m square on the
    /// ground and a detached one of the same corners, grown by `noise` on
    /// every side (float noise between two draws of one shape; zero for a
    /// bit-exact pair). Returns `(original, detached)`.
    fn coincident_pair(scene: &mut Scene, noise: f64) -> (u64, u64) {
        let d = scene
            .draft_begin_plane(0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Rectangle")
            .unwrap();
        rect(scene, d, 0.0, 0.0, 2.0, 2.0, 0.0);
        let original = json(&scene.draft_end(d).unwrap())["sketches"][0]
            .as_u64()
            .unwrap();
        let d = scene.draft_begin_detached(GROUND, "Rectangle").unwrap();
        rect(scene, d, -noise, -noise, 2.0 + noise, 2.0 + noise, 0.0);
        let detached = json(&scene.draft_end(d).unwrap())["sketches"][0]
            .as_u64()
            .unwrap();
        assert_ne!(original, detached);
        (original, detached)
    }

    const NOISE: f64 = 1e-12;

    /// Select and Erase: the click on the pair's edge picks the detached
    /// sketch.
    fn pair_plane_unit_picks_the_detached_sketch(noise: f64) {
        let mut scene = Scene::new();
        let (_, detached) = coincident_pair(&mut scene, noise);
        for _ in 0..3 {
            let hit = json(
                &scene
                    .pick_plane_unit(GROUND, &[1.0, 0.0, 5.0, 0.0, 0.0, -1.0], 0.01)
                    .unwrap(),
            );
            assert_eq!(
                hit["ctx"],
                serde_json::json!({ "sketch": detached }),
                "{hit}"
            );
        }
    }

    #[test]
    fn pick_plane_unit_ties_exactly_to_the_detached_sketch() {
        pair_plane_unit_picks_the_detached_sketch(0.0);
    }

    #[test]
    fn pick_plane_unit_ties_within_float_noise_to_the_detached_sketch() {
        pair_plane_unit_picks_the_detached_sketch(NOISE);
    }

    /// Push/Pull's region pick.
    fn pair_region_pick_is_the_detached_sketch(noise: f64) {
        let mut scene = Scene::new();
        let (_, detached) = coincident_pair(&mut scene, noise);
        let hit = scene
            .pick_sketch_region(1.0, 1.0, 5.0, 0.0, 0.0, -1.0)
            .expect("a region");
        assert_eq!(
            hit.sketch(),
            detached,
            "the click on the pair picks the detached sketch"
        );
    }

    #[test]
    fn pick_sketch_region_ties_exactly_to_the_detached_sketch() {
        pair_region_pick_is_the_detached_sketch(0.0);
    }

    #[test]
    fn pick_sketch_region_ties_within_float_noise_to_the_detached_sketch() {
        pair_region_pick_is_the_detached_sketch(NOISE);
    }

    /// Offset's edge pick (`pick_sketch_edge_preferring`).
    fn pair_edge_pick_is_the_detached_sketch(noise: f64) {
        let mut scene = Scene::new();
        let (_, detached) = coincident_pair(&mut scene, noise);
        assert_eq!(
            scene.pick_sketch(1.0, 0.0, 5.0, 0.0, 0.0, -1.0, None),
            Some(detached),
            "pick_sketch"
        );
        let e = scene
            .pick_sketch_edge(1.0, 0.0, 5.0, 0.0, 0.0, -1.0, None)
            .expect("an edge");
        assert_eq!(e.sketch(), detached, "pick_sketch_edge");
    }

    #[test]
    fn pick_sketch_edge_ties_exactly_to_the_detached_sketch() {
        pair_edge_pick_is_the_detached_sketch(0.0);
    }

    #[test]
    fn pick_sketch_edge_ties_within_float_noise_to_the_detached_sketch() {
        pair_edge_pick_is_the_detached_sketch(NOISE);
    }

    /// Edit Vertex's vertex pick, at a corner of the pair.
    fn pair_vertex_pick_is_the_detached_sketch(noise: f64) {
        let mut scene = Scene::new();
        let (_, detached) = coincident_pair(&mut scene, noise);
        let hit = scene
            .pick_sketch_vertex(0.0, 0.0, 5.0, 0.0, 0.0, -1.0, None)
            .expect("a vertex");
        assert_eq!(hit.sketch(), detached);
    }

    #[test]
    fn pick_sketch_vertex_ties_exactly_to_the_detached_sketch() {
        pair_vertex_pick_is_the_detached_sketch(0.0);
    }

    #[test]
    fn pick_sketch_vertex_ties_within_float_noise_to_the_detached_sketch() {
        pair_vertex_pick_is_the_detached_sketch(NOISE);
    }

    /// Select and Erase resolve a click on an edge from the hover snap
    /// first (`snapSelection.ts` `sketch-edge` case: the snap's own sketch
    /// and edge become the ref), so the snap's provenance must also name the
    /// detached sketch on a coincident pair (D12).
    fn pair_edge_snap_names_the_detached_sketch(noise: f64) {
        use inference::{ApertureMode, PickRay, SnapQuery, SnapWeights};
        let mut scene = Scene::new();
        let (_, detached) = coincident_pair(&mut scene, noise);
        let q = SnapQuery {
            weights: SnapWeights::default(),
            ray: PickRay {
                origin: Point3::new(2.0, 0.7, 5.0),
                direction: Vec3::new(0.0, 0.0, -1.0),
            },
            anchor: None,
            lock: None,
            aperture: 0.01,
            aperture_mode: ApertureMode::Cone,
            constraint_plane: None,
            soft_axis_aperture_scale: None,
            off_plane_points: false,
            see_through_points: false,
        };
        let snap = scene.inference.resolve(&q).expect("a snap on the edge");
        let (sk, _) = snap
            .sketch_source
            .unwrap_or_else(|| panic!("no sketch provenance: {snap:?}"));
        assert_eq!(
            sk.data().as_ffi(),
            detached,
            "the edge snap names the original, not the detached twin"
        );
    }

    #[test]
    fn edge_snap_ties_exactly_to_the_detached_sketch() {
        pair_edge_snap_names_the_detached_sketch(0.0);
    }

    #[test]
    fn edge_snap_ties_within_float_noise_to_the_detached_sketch() {
        pair_edge_snap_names_the_detached_sketch(NOISE);
    }

    /// Inside an open component session the definition's sketches reach the
    /// inference through `refresh_active_definition_inference`, which must
    /// carry the detached mark too: the hover snap names the twin there as
    /// well (D12).
    #[test]
    fn edge_snap_ties_inside_an_open_component() {
        use inference::{ApertureMode, PickRay, SnapQuery, SnapWeights};
        let mut scene = Scene::new();
        let b = ground_box(&mut scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let comp = scene.make_component(&[0], &[b]).unwrap();
        let inst = scene.instances_of(comp)[0];
        let d = scene
            .draft_begin_plane_in_instance(inst, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Rectangle")
            .unwrap();
        rect(&mut scene, d, 1.0, 1.0, 3.0, 3.0, 0.0);
        let original = json(&scene.draft_end(d).unwrap())["sketches"][0]
            .as_u64()
            .unwrap();
        let d = scene
            .draft_begin_plane_in_instance(inst, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Rectangle")
            .unwrap();
        scene.draft_twin_if_unchanged(d).unwrap();
        rect(&mut scene, d, 1.0, 1.0, 3.0, 3.0, 0.0);
        let twin = json(&scene.draft_end(d).unwrap())["sketches"][0]
            .as_u64()
            .unwrap();
        assert_ne!(original, twin);
        assert!(
            scene.doc.sketch(sketch_id(twin)).unwrap().detached(),
            "the twin is a separate shape"
        );
        assert!(
            scene.doc.sketch_owner_component(sketch_id(twin)).is_some(),
            "the twin belongs to the open definition"
        );
        scene.set_active_inference_instance(Some(inst));
        let q = SnapQuery {
            weights: SnapWeights::default(),
            ray: PickRay {
                origin: Point3::new(3.0, 1.7, 5.0),
                direction: Vec3::new(0.0, 0.0, -1.0),
            },
            anchor: None,
            lock: None,
            aperture: 0.01,
            aperture_mode: ApertureMode::Cone,
            constraint_plane: None,
            soft_axis_aperture_scale: None,
            off_plane_points: false,
            see_through_points: false,
        };
        let snap = scene.inference.resolve(&q).expect("a snap on the edge");
        let (sk, _) = snap
            .sketch_source
            .unwrap_or_else(|| panic!("no sketch provenance: {snap:?}"));
        assert_eq!(
            sk.data().as_ffi(),
            twin,
            "the edge snap names the original, not the twin"
        );
    }

    // ------------------------------- D12: a twin on an Object's edge
    //
    // A detached sketch edge lying exactly on an Object's edge, made by a
    // separate action (a Line along a box's bottom edge; a rectangle flush
    // on its top face), is what a click on that line names in Select, Erase
    // and the hover snap. Judged on an exact tie only; the Object stays
    // selectable by its faces. The Object edge wins the tie today.

    /// A 2 m square box on the ground at (1,1)-(3,3), 1 m high (off the world axes, which would win a snap on an edge lying along them). In the world, or turned
    /// into a component whose instance is returned (and made the active
    /// inference instance once the caller has drawn).
    fn box_for_twin(scene: &mut Scene, in_component: bool) -> (u64, Option<u64>) {
        let b = ground_box(scene, 1.0, 1.0, 3.0, 3.0, 1.0);
        if !in_component {
            return (b, None);
        }
        let comp = scene.make_component(&[0], &[b]).unwrap();
        (b, Some(scene.instances_of(comp)[0]))
    }

    /// A separate detached shape on the plane `z`, drawn by its own action:
    /// `segments` are `(x0, y0, x1, y1)` at height `z`. Inside a component
    /// the shape belongs to the definition.
    fn separate_shape(scene: &mut Scene, inst: Option<u64>, z: f64, segments: &[[f64; 4]]) -> u64 {
        let ctx = match inst {
            None => format!(r#"{{"plane":[0,0,{z},0,0,1]}}"#),
            Some(i) => format!(r#"{{"plane":[0,0,{z},0,0,1],"instance":{i}}}"#),
        };
        let d = scene.draft_begin_detached(&ctx, "Line").unwrap();
        for s in segments {
            scene
                .draft_add_segment(d, s[0], s[1], z, s[2], s[3], z)
                .unwrap();
        }
        let id = json(&scene.draft_end(d).unwrap())["sketches"][0]
            .as_u64()
            .unwrap();
        assert!(
            scene.doc.sketch(sketch_id(id)).unwrap().detached(),
            "a separate shape"
        );
        id
    }

    /// The hover snap for a ray from `from` towards `to`, as the app asks it
    /// (`Scene::resolve`: deferred definition members served from the
    /// document).
    fn snap_along(scene: &Scene, from: [f64; 3], to: [f64; 3]) -> inference::Snap {
        use inference::{ApertureMode, PickRay, SnapQuery, SnapWeights};
        let q = SnapQuery {
            weights: SnapWeights::default(),
            ray: PickRay {
                origin: Point3::new(from[0], from[1], from[2]),
                direction: Vec3::new(to[0] - from[0], to[1] - from[1], to[2] - from[2]),
            },
            anchor: None,
            lock: None,
            aperture: 0.01,
            aperture_mode: ApertureMode::Cone,
            constraint_plane: None,
            soft_axis_aperture_scale: None,
            off_plane_points: false,
            see_through_points: false,
        };
        scene
            .inference
            .resolve_from(&q, &|id| scene.doc.object(id))
            .expect("a snap on the edge")
    }

    fn assert_snap_names_sketch(snap: &inference::Snap, sketch: u64, what: &str) {
        assert!(
            snap.source.is_none(),
            "{what}: the snap names the Object's edge, not the detached sketch edge: {snap:?}"
        );
        let (sk, _) = snap
            .sketch_source
            .unwrap_or_else(|| panic!("{what}: no sketch provenance: {snap:?}"));
        assert_eq!(sk.data().as_ffi(), sketch, "{what}: wrong sketch");
    }

    /// Line along the box's bottom edge `y = 1, z = 0`; aimed at x = 0.7
    /// (off the midpoint) from in front and above, so the top edge is far
    /// from the ray.
    const BOTTOM_EDGE_RAY: ([f64; 3], [f64; 3]) = ([1.7, -4.0, 5.0], [1.7, 1.0, 0.0]);
    /// Rectangle on the top face `z = 1`, front edge `y = 1`.
    const TOP_EDGE_RAY: ([f64; 3], [f64; 3]) = ([1.7, -4.0, 6.0], [1.7, 1.0, 1.0]);

    fn line_twin_on_a_box_edge_snap_names_the_sketch(in_component: bool) {
        let mut scene = Scene::new();
        let (_, inst) = box_for_twin(&mut scene, in_component);
        let line = separate_shape(&mut scene, inst, 0.0, &[[1.0, 1.0, 3.0, 1.0]]);
        scene.set_active_inference_instance(inst);
        let snap = snap_along(&scene, BOTTOM_EDGE_RAY.0, BOTTOM_EDGE_RAY.1);
        assert_snap_names_sketch(&snap, line, "line along the bottom edge");
    }

    #[test]
    fn a_line_twin_on_a_box_bottom_edge_wins_the_edge_snap() {
        line_twin_on_a_box_edge_snap_names_the_sketch(false);
    }

    #[test]
    fn a_line_twin_on_a_box_bottom_edge_wins_the_edge_snap_in_a_component() {
        line_twin_on_a_box_edge_snap_names_the_sketch(true);
    }

    fn rect_twin_on_a_box_top_edge_snap_names_the_sketch(in_component: bool) {
        let mut scene = Scene::new();
        let (_, inst) = box_for_twin(&mut scene, in_component);
        let sk = separate_shape(
            &mut scene,
            inst,
            1.0,
            &[
                [1.0, 1.0, 3.0, 1.0],
                [3.0, 1.0, 3.0, 3.0],
                [3.0, 3.0, 1.0, 3.0],
                [1.0, 3.0, 1.0, 1.0],
            ],
        );
        scene.set_active_inference_instance(inst);
        let snap = snap_along(&scene, TOP_EDGE_RAY.0, TOP_EDGE_RAY.1);
        assert_snap_names_sketch(&snap, sk, "rectangle flush on the top face");
    }

    #[test]
    fn a_rectangle_twin_flush_on_a_box_top_face_wins_the_edge_snap() {
        rect_twin_on_a_box_top_edge_snap_names_the_sketch(false);
    }

    #[test]
    fn a_rectangle_twin_flush_on_a_box_top_face_wins_the_edge_snap_in_a_component() {
        rect_twin_on_a_box_top_edge_snap_names_the_sketch(true);
    }

    /// Select and Erase resolve the click through the hover snap first
    /// (`snapSelection.ts` `classifySnapPick`): a snap that names the Object
    /// selects the Object, and `refineToDraft` re-probes only the face's
    /// plane. So the kernel-side contract of "the edge pick names the
    /// sketch" is the snap's provenance above, plus the plane pick below
    /// returning the same sketch for the same point.
    fn twin_plane_pick_names_the_sketch(in_component: bool) {
        let mut scene = Scene::new();
        let (b, inst) = box_for_twin(&mut scene, in_component);
        let line = separate_shape(&mut scene, inst, 0.0, &[[1.0, 1.0, 3.0, 1.0]]);
        let ctx = match inst {
            None => GROUND.to_string(),
            Some(i) => format!(r#"{{"plane":[0,0,0,0,0,1],"instance":{i}}}"#),
        };
        let _ = b;
        let hit = json(
            &scene
                .pick_plane_unit(&ctx, &[1.7, 1.0, 5.0, 0.0, 0.0, -1.0], 0.01)
                .unwrap(),
        );
        let want = match inst {
            None => serde_json::json!({ "sketch": line }),
            Some(i) => serde_json::json!({ "sketch": line, "instance": i }),
        };
        assert_eq!(hit["ctx"], want, "{hit}");
    }

    #[test]
    fn the_plane_pick_on_a_line_twin_along_a_box_edge_names_the_sketch() {
        twin_plane_pick_names_the_sketch(false);
    }

    #[test]
    fn the_plane_pick_on_a_line_twin_along_a_box_edge_names_the_sketch_in_a_component() {
        twin_plane_pick_names_the_sketch(true);
    }

    /// Sanity for the component variants: with no twin, the hover snap on
    /// the box's bottom edge names the Object's edge, so a component test
    /// that passes is not passing because Object edges are absent.
    #[test]
    fn the_box_edge_alone_snaps_to_the_object_in_a_component_and_the_world() {
        for in_component in [false, true] {
            let mut scene = Scene::new();
            let (_, inst) = box_for_twin(&mut scene, in_component);
            scene.set_active_inference_instance(inst);
            let snap = snap_along(&scene, BOTTOM_EDGE_RAY.0, BOTTOM_EDGE_RAY.1);
            assert!(
                snap.source.is_some() && snap.sketch_source.is_none(),
                "in_component={in_component}: {snap:?}"
            );
        }
    }

    /// Control: a detached edge near an Object's edge but not on it ranks
    /// as it does today. The ray is aimed at the Object's edge; the line
    /// lies 5 cm in front of it, inside the aperture but outside the tie.
    fn near_line_does_not_take_the_edge(in_component: bool) {
        let mut scene = Scene::new();
        let (_, inst) = box_for_twin(&mut scene, in_component);
        let _line = separate_shape(&mut scene, inst, 0.0, &[[1.0, 0.95, 3.0, 0.95]]);
        scene.set_active_inference_instance(inst);
        let snap = snap_along(&scene, BOTTOM_EDGE_RAY.0, BOTTOM_EDGE_RAY.1);
        assert!(
            snap.source.is_some() && snap.sketch_source.is_none(),
            "the Object's edge, under the ray, still wins over a near line: {snap:?}"
        );
    }

    #[test]
    fn a_detached_line_near_but_not_on_a_box_edge_leaves_the_object_edge_winning() {
        near_line_does_not_take_the_edge(false);
    }

    #[test]
    fn a_detached_line_near_but_not_on_a_box_edge_leaves_the_object_edge_winning_in_a_component() {
        near_line_does_not_take_the_edge(true);
    }

    /// Fill pick of a rectangle flush on the top face: a stable sketch
    /// (the same one on every pick), and never the Object.
    #[test]
    fn the_fill_pick_of_a_flush_rectangle_is_a_stable_sketch() {
        let mut scene = Scene::new();
        let (b, _) = box_for_twin(&mut scene, false);
        let sk = separate_shape(
            &mut scene,
            None,
            1.0,
            &[
                [1.0, 1.0, 3.0, 1.0],
                [3.0, 1.0, 3.0, 3.0],
                [3.0, 3.0, 1.0, 3.0],
                [1.0, 3.0, 1.0, 1.0],
            ],
        );
        let face = top_face(&scene, b);
        let face_ctx = format!(r#"{{"face":{{"object":{b},"face":{face}}}}}"#);
        for _ in 0..4 {
            let r = scene
                .pick_sketch_region(2.0, 2.0, 5.0, 0.0, 0.0, -1.0)
                .expect("a region");
            assert_eq!(r.sketch(), sk, "pick_sketch_region");
            let hit = json(
                &scene
                    .pick_plane_unit(&face_ctx, &[2.0, 2.0, 5.0, 0.0, 0.0, -1.0], 0.01)
                    .unwrap(),
            );
            assert_eq!(hit["ctx"], serde_json::json!({ "sketch": sk }), "{hit}");
        }
    }

    // ------------------------------- M13: the in-instance picks (D12)
    //
    // Inside an open component the four in-instance picks follow the same
    // rule as the world picks: on a tie the detached sketch wins.

    /// A component with a pair drawn inside its definition by two separate
    /// draws on one plane: an ordinary 2 m square at `(1,1)` and a twin
    /// (flagged redraw, so detached) of the same corners grown by `noise`
    /// on every side. Opens the component for inference. Returns
    /// `(instance, original, twin)`.
    fn instance_pair(scene: &mut Scene, noise: f64) -> (u64, u64, u64) {
        let b = ground_box(scene, 0.0, 0.0, 2.0, 2.0, 1.0);
        let comp = scene.make_component(&[0], &[b]).unwrap();
        let inst = scene.instances_of(comp)[0];
        let mut ids = Vec::new();
        for flag in [false, true] {
            let d = scene
                .draft_begin_plane_in_instance(inst, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Rectangle")
                .unwrap();
            if flag {
                scene.draft_twin_if_unchanged(d).unwrap();
            }
            let n = if flag { noise } else { 0.0 };
            rect(scene, d, 1.0 - n, 1.0 - n, 3.0 + n, 3.0 + n, 0.0);
            ids.push(
                json(&scene.draft_end(d).unwrap())["sketches"][0]
                    .as_u64()
                    .unwrap(),
            );
        }
        assert_ne!(ids[0], ids[1], "the redraw made a second sketch");
        assert!(
            !scene.doc.sketch(sketch_id(ids[0])).unwrap().detached(),
            "the first draw is ordinary"
        );
        assert!(
            scene.doc.sketch(sketch_id(ids[1])).unwrap().detached(),
            "the redraw is a detached twin"
        );
        scene.set_active_inference_instance(Some(inst));
        (inst, ids[0], ids[1])
    }

    fn instance_region_pick_is_the_twin(noise: f64) {
        let mut scene = Scene::new();
        let (inst, _, twin) = instance_pair(&mut scene, noise);
        for _ in 0..3 {
            let hit = scene
                .pick_sketch_region_in_instance(inst, 2.0, 2.0, 5.0, 0.0, 0.0, -1.0)
                .expect("a region");
            assert_eq!(hit.sketch(), twin, "pick_sketch_region_in_instance");
        }
    }

    #[test]
    fn pick_sketch_region_in_instance_ties_exactly_to_the_detached_sketch() {
        instance_region_pick_is_the_twin(0.0);
    }

    #[test]
    fn pick_sketch_region_in_instance_ties_within_float_noise_to_the_detached_sketch() {
        instance_region_pick_is_the_twin(NOISE);
    }

    fn instance_edge_pick_is_the_twin(noise: f64) {
        let mut scene = Scene::new();
        let (inst, _, twin) = instance_pair(&mut scene, noise);
        for _ in 0..3 {
            let hit = scene
                .pick_sketch_edge_in_instance(inst, 2.0, 1.0, 5.0, 0.0, 0.0, -1.0, None)
                .expect("an edge");
            assert_eq!(hit.sketch(), twin, "pick_sketch_edge_in_instance");
        }
    }

    #[test]
    fn pick_sketch_edge_in_instance_ties_exactly_to_the_detached_sketch() {
        instance_edge_pick_is_the_twin(0.0);
    }

    #[test]
    fn pick_sketch_edge_in_instance_ties_within_float_noise_to_the_detached_sketch() {
        instance_edge_pick_is_the_twin(NOISE);
    }

    fn instance_sketch_edge_list_leads_with_the_twin(noise: f64) {
        let mut scene = Scene::new();
        let (_, _, twin) = instance_pair(&mut scene, noise);
        for _ in 0..3 {
            let hits = scene.pick_instance_sketch_edge(2.0, 1.0, 5.0, 0.0, 0.0, -1.0, None);
            assert!(!hits.is_empty(), "the line is under the ray");
            assert_eq!(hits.sketches()[0], twin, "pick_instance_sketch_edge");
        }
    }

    #[test]
    fn pick_instance_sketch_edge_ties_exactly_to_the_detached_sketch() {
        instance_sketch_edge_list_leads_with_the_twin(0.0);
    }

    #[test]
    fn pick_instance_sketch_edge_ties_within_float_noise_to_the_detached_sketch() {
        instance_sketch_edge_list_leads_with_the_twin(NOISE);
    }

    fn instance_sketch_region_list_leads_with_the_twin(noise: f64) {
        let mut scene = Scene::new();
        let (_, _, twin) = instance_pair(&mut scene, noise);
        for _ in 0..3 {
            let hits = scene.pick_instance_sketch_region(2.0, 2.0, 5.0, 0.0, 0.0, -1.0);
            assert!(!hits.is_empty(), "the fill is under the ray");
            assert_eq!(hits.sketches()[0], twin, "pick_instance_sketch_region");
        }
    }

    #[test]
    fn pick_instance_sketch_region_ties_exactly_to_the_detached_sketch() {
        instance_sketch_region_list_leads_with_the_twin(0.0);
    }

    #[test]
    fn pick_instance_sketch_region_ties_within_float_noise_to_the_detached_sketch() {
        instance_sketch_region_list_leads_with_the_twin(NOISE);
    }

    /// A clearly nearer ordinary shape still beats a farther twin in all
    /// four picks: detached wins ties, not depth.
    #[test]
    fn a_nearer_ordinary_shape_beats_a_farther_twin_in_every_instance_pick() {
        let mut scene = Scene::new();
        let (inst, _, twin) = instance_pair(&mut scene, 0.0);
        // The same square, ordinary, half a metre above the pair.
        let d = scene
            .draft_begin_plane_in_instance(inst, 0.0, 0.0, 0.5, 0.0, 0.0, 1.0, "Rectangle")
            .unwrap();
        rect(&mut scene, d, 1.0, 1.0, 3.0, 3.0, 0.5);
        let near = json(&scene.draft_end(d).unwrap())["sketches"][0]
            .as_u64()
            .unwrap();
        assert_ne!(near, twin);
        assert!(!scene.doc.sketch(sketch_id(near)).unwrap().detached());
        let r = scene
            .pick_sketch_region_in_instance(inst, 2.0, 2.0, 5.0, 0.0, 0.0, -1.0)
            .unwrap();
        assert_eq!(r.sketch(), near, "pick_sketch_region_in_instance");
        let e = scene
            .pick_sketch_edge_in_instance(inst, 2.0, 1.0, 5.0, 0.0, 0.0, -1.0, None)
            .unwrap();
        assert_eq!(e.sketch(), near, "pick_sketch_edge_in_instance");
        let hits = scene.pick_instance_sketch_edge(2.0, 1.0, 5.0, 0.0, 0.0, -1.0, None);
        assert_eq!(hits.sketches()[0], near, "pick_instance_sketch_edge");
        let hits = scene.pick_instance_sketch_region(2.0, 2.0, 5.0, 0.0, 0.0, -1.0);
        assert_eq!(hits.sketches()[0], near, "pick_instance_sketch_region");
    }

    /// Between two separate twins (neither is the original) the pick is
    /// unspecified but stable: the same one on every call, in every pick,
    /// and never the ordinary original.
    #[test]
    fn two_detached_sketches_in_an_instance_pick_the_same_one_every_time() {
        let mut scene = Scene::new();
        let (inst, original, twin) = instance_pair(&mut scene, 0.0);
        let d = scene
            .draft_begin_plane_in_instance(inst, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, "Rectangle")
            .unwrap();
        scene.draft_twin_if_unchanged(d).unwrap();
        rect(&mut scene, d, 1.0, 1.0, 3.0, 3.0, 0.0);
        let twin2 = json(&scene.draft_end(d).unwrap())["sketches"][0]
            .as_u64()
            .unwrap();
        assert!(scene.doc.sketch(sketch_id(twin2)).unwrap().detached());
        let twins = [twin, twin2];
        let picks = |scene: &Scene| {
            [
                scene
                    .pick_sketch_region_in_instance(inst, 2.0, 2.0, 5.0, 0.0, 0.0, -1.0)
                    .unwrap()
                    .sketch(),
                scene
                    .pick_sketch_edge_in_instance(inst, 2.0, 1.0, 5.0, 0.0, 0.0, -1.0, None)
                    .unwrap()
                    .sketch(),
                scene
                    .pick_instance_sketch_edge(2.0, 1.0, 5.0, 0.0, 0.0, -1.0, None)
                    .sketches()[0],
                scene
                    .pick_instance_sketch_region(2.0, 2.0, 5.0, 0.0, 0.0, -1.0)
                    .sketches()[0],
            ]
        };
        let first = picks(&scene);
        for p in first {
            assert_ne!(p, original, "the ordinary original never wins a tie");
            assert!(twins.contains(&p), "one of the two twins");
        }
        for _ in 0..4 {
            assert_eq!(picks(&scene), first, "stable across calls");
        }
    }

    /// Between two separate shapes the pick is unspecified but stable: the
    /// same one on every click, in every pick, one of the two.
    #[test]
    fn a_pair_of_detached_sketches_picks_the_same_one_every_time() {
        let mut scene = Scene::new();
        let mut ids = Vec::new();
        for _ in 0..2 {
            let d = scene.draft_begin_detached(GROUND, "Rectangle").unwrap();
            rect(&mut scene, d, 0.0, 0.0, 2.0, 2.0, 0.0);
            ids.push(
                json(&scene.draft_end(d).unwrap())["sketches"][0]
                    .as_u64()
                    .unwrap(),
            );
        }
        let region = scene
            .pick_sketch_region(1.0, 1.0, 5.0, 0.0, 0.0, -1.0)
            .unwrap()
            .sketch();
        assert!(ids.contains(&region));
        for _ in 0..4 {
            assert_eq!(
                scene
                    .pick_sketch_region(1.0, 1.0, 5.0, 0.0, 0.0, -1.0)
                    .unwrap()
                    .sketch(),
                region
            );
            let hit = json(
                &scene
                    .pick_plane_unit(GROUND, &[1.0, 0.0, 5.0, 0.0, 0.0, -1.0], 0.01)
                    .unwrap(),
            );
            assert!(hit["ctx"]["sketch"].is_u64(), "{hit}");
        }
        let picks: std::collections::BTreeSet<_> = (0..4)
            .map(|_| {
                scene
                    .pick_sketch(1.0, 0.0, 5.0, 0.0, 0.0, -1.0, None)
                    .unwrap()
            })
            .collect();
        assert_eq!(picks.len(), 1);
        assert!(ids.contains(picks.iter().next().unwrap()));
    }

    // ------------------------------------------- twin audit fixes (K2/W1/P1)

    /// A draw that DID record, whose step the undo budget then trimmed,
    /// is not a duplicate: `draft_end` decides "recorded" before the
    /// reconcile trim. Three new distinct rectangles make no twin.
    #[test]
    fn a_trimmed_undo_step_does_not_make_a_false_twin() {
        let mut scene = Scene::new();
        scene.set_history_budget(0.0, 1).unwrap();
        for i in 0..3 {
            let r = draw_through(
                &mut scene,
                &|s| ground_open(s, 0),
                true,
                Shape::Rect,
                0.0,
                f64::from(i) * 5.0,
                0.0,
                2.0,
            );
            assert_eq!(r["sketches"].as_array().unwrap().len(), 1, "draw {i}: {r}");
            assert!(
                detached_sketch_ids(&scene).is_empty(),
                "draw {i}: a trimmed step is not a duplicate"
            );
        }
        assert_eq!(live_sketch_count(&scene), 1);
    }

    /// The region pick prefers a detached region only on a tie between
    /// regions of about the same size; a detached shape surrounding a
    /// smaller ordinary one does not take the click inside it.
    #[test]
    fn a_surrounding_detached_region_does_not_beat_a_smaller_ordinary_one() {
        let mut scene = Scene::new();
        let inner = ground_original(Shape::Rect)(&mut scene); // 1..3
        let d = scene.draft_begin_detached(GROUND, "Rectangle").unwrap();
        rect(&mut scene, d, -5.0, -5.0, 10.0, 10.0, 0.0);
        let outer = json(&scene.draft_end(d).unwrap())["sketches"][0]
            .as_u64()
            .unwrap();
        assert_ne!(inner, outer);
        let hit = scene
            .pick_sketch_region(2.0, 2.0, 5.0, 0.0, 0.0, -1.0)
            .unwrap();
        assert_eq!(hit.sketch(), inner, "the smaller ordinary region wins");
        let hit = scene
            .pick_sketch_region(8.0, 8.0, 5.0, 0.0, 0.0, -1.0)
            .unwrap();
        assert_eq!(hit.sketch(), outer, "outside the inner one: the outer");
    }

    /// A call with a stale handle fails without touching the open draft's
    /// record: the flagged duplicate still makes its twin.
    #[test]
    fn a_stale_handle_call_does_not_spoil_the_twin_record() {
        let mut scene = Scene::new();
        ground_original(Shape::Rect)(&mut scene);
        let d = ground_open(&mut scene, 0);
        scene.draft_twin_if_unchanged(d).unwrap();
        assert!(scene.draft_remove_edges(d + 1000, &[]).is_err());
        shape_at(&mut scene, d, Shape::Rect, 0.0, 1.0, 1.0, 2.0);
        let r = json(&scene.draft_end(d).unwrap());
        assert_eq!(r["sketches"].as_array().unwrap().len(), 1, "{r}");
        assert_eq!(detached_sketch_ids(&scene).len(), 1, "the twin was made");
    }
}
