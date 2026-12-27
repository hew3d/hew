//! Command implementations, one module per namespace (docs/agents/HEW_API.md
//! §7). The handler table below is the dispatch surface; the registry's
//! `implemented` flags must agree with it (a sync test enforces that),
//! so implementing a command means adding its handler here, flipping its
//! registry flag, tightening its schemas, and un-gating its conformance
//! tests — §14's burn-down step.

use crate::host::Host;
use crate::ids::IdResolver;
use crate::refusal::Refusal;
use std::collections::BTreeMap;

/// Why a command did not produce a result (docs/agents/HEW_API.md §4.4's three
/// classes, minus protocol-envelope concerns handled by dispatch).
#[derive(Debug)]
pub enum CmdError {
    /// Malformed params — `-32602` for the envelope (static defect).
    Params(String),
    /// The kernel (or host) declined — `-32000`, document untouched.
    Refusal(Refusal),
    /// A kernel invariant failed — `-32003`, a bug to report.
    Internal(String),
}

impl From<kernel::DocumentError> for CmdError {
    fn from(e: kernel::DocumentError) -> CmdError {
        CmdError::Refusal(Refusal::from_document_error(&e))
    }
}

/// Face tokens minted inside one transaction (docs/agents/HEW_API.md §5.2,
/// §5.4): `label` → `key` → the face it names. Transaction-scoped;
/// they expire with the envelope.
pub type FaceTokens = BTreeMap<String, BTreeMap<String, (kernel::ObjectId, kernel::FaceId)>>;

/// Everything a command executes against.
pub struct Ctx<'a> {
    pub doc: &'a mut kernel::Document,
    pub host: &'a mut dyn Host,
    /// Face tokens minted so far in this envelope (empty outside
    /// transactions).
    pub face_tokens: &'a mut FaceTokens,
    /// The label the executing command was given with `"as"`, if any —
    /// where its face tokens land.
    pub current_label: Option<String>,
    /// The calling connection's grant: what a command checks for its own
    /// finer-grained rules (the attribute namespace rule, §8).
    pub grant: &'a crate::grant::Grant,
    /// Bytes `hew.component.import_definition` has taken in so far in this
    /// envelope: its size cap covers the whole envelope, because the live
    /// app records the envelope as one frame.
    pub imported_bytes: &'a mut usize,
}

impl Ctx<'_> {
    /// A fresh id resolver over the CURRENT document state — rebuilt per
    /// command so entities created earlier in the same transaction
    /// resolve (§5.3's dispatch-time semantics).
    pub fn resolver(&self) -> IdResolver {
        IdResolver::new(self.doc)
    }

    /// Records a face token under the executing command's label.
    pub fn mint_face_token(&mut self, key: &str, object: kernel::ObjectId, face: kernel::FaceId) {
        if let Some(label) = &self.current_label {
            self.face_tokens
                .entry(label.clone())
                .or_default()
                .insert(key.to_string(), (object, face));
        }
    }
}

/// `result` with the document's clock added as top-level members:
/// `generation` ([`kernel::Document::history_generation`], which an abort
/// rewinds with the stacks) and `epoch` ([`kernel::Document::document_epoch`],
/// which never runs backwards). Every `hew.query.*` result and
/// `hew.history.status` carry both (docs/agents/HEW_API.md §7), so a
/// client always has the value `expect_generation` wants at hand.
pub(crate) fn with_clock(
    doc: &kernel::Document,
    mut result: serde_json::Value,
) -> serde_json::Value {
    if let Some(map) = result.as_object_mut() {
        map.insert(
            "generation".into(),
            serde_json::json!(doc.history_generation()),
        );
        map.insert("epoch".into(), serde_json::json!(doc.document_epoch()));
    }
    result
}

/// One command implementation.
pub type Handler = fn(&mut Ctx, &serde_json::Value) -> Result<serde_json::Value, CmdError>;

/// Brackets a sketch mutation in one `begin_sketch_gesture` /
/// `end_sketch_gesture` pair, so everything `body` does lands as a
/// single undo entry.
///
/// The gesture closes either way — that is the kernel's contract — so a
/// failing body still ends cleanly and the command's own error is what
/// the caller sees. A body that changed nothing (the refusal paths,
/// where the kernel leaves the sketch untouched) records no undo entry,
/// so a refused command never leaves a phantom step in the history.
pub(super) fn run_sketch_gesture<T>(
    ctx: &mut Ctx,
    sketch: kernel::SketchId,
    body: impl FnOnce(&mut kernel::Sketch) -> Result<T, CmdError>,
) -> Result<T, CmdError> {
    ctx.doc.begin_sketch_gesture(sketch)?;
    let outcome = match ctx.doc.sketch_mut(sketch) {
        Some(s) => body(s),
        None => Err(CmdError::Internal("sketch vanished mid-gesture".into())),
    };
    let end = ctx.doc.end_sketch_gesture(sketch);
    match outcome {
        Ok(v) => {
            end?;
            Ok(v)
        }
        Err(e) => {
            let _ = end;
            Err(e)
        }
    }
}

/// What a drawing edit closed (wireframe faces §4.2, §5): the free sketches
/// the close pass made a face in, and the cells the solid search made.
#[derive(Debug, Default)]
pub(super) struct Closed {
    pub faces_closed: Vec<kernel::SketchId>,
    pub cells: Vec<kernel::CellOutcome>,
}

impl Closed {
    /// From a draft's report.
    pub fn of(report: &kernel::DraftReport) -> Closed {
        Closed {
            faces_closed: report.faces_closed.clone(),
            cells: report.cells.clone(),
        }
    }

    /// Adds the optional result fields of the drawing commands
    /// (docs/agents/HEW_API.md §7): `faces_closed`, the public ids of the
    /// free sketches that now hold a face the edit closed on another plane
    /// (a face a solid consumed in the same step is not listed: see
    /// `solid`), and `solid: {object_id, grew}`, the first solid the edit
    /// made from closed faces. Each is present only when non-empty.
    pub fn annotate(&self, ctx: &Ctx, out: &mut serde_json::Value) {
        let faces: Vec<String> = self
            .faces_closed
            .iter()
            .filter(|&&s| ctx.doc.sketch(s).is_some())
            .filter_map(|&s| {
                let entity = kernel::EntityRef::Sketch(s);
                ctx.doc
                    .sid_of(&entity)
                    .map(|sid| crate::ids::public_id(&entity, sid))
            })
            .collect();
        if !faces.is_empty() {
            out["faces_closed"] = serde_json::json!(faces);
        }
        if let Some(solid) = solid_of(ctx, &self.cells) {
            out["solid"] = solid;
        }
    }
}

/// `{object_id, grew}` for the first solid among `cells` (a new Object, a
/// grown one, or one whose union refused), or `None` when there is none.
pub(super) fn solid_of(ctx: &Ctx, cells: &[kernel::CellOutcome]) -> Option<serde_json::Value> {
    cells.iter().find_map(|c| {
        let (mut object, mut grew) = match *c {
            kernel::CellOutcome::Created(o) => (o, false),
            kernel::CellOutcome::Grew { to, .. } => (to, true),
            kernel::CellOutcome::Unjoined { object, .. } => (object, false),
            kernel::CellOutcome::Declined(_) => return None,
        };
        // A later cell may have grown that Object again: name the one left
        // standing.
        for later in cells {
            if let kernel::CellOutcome::Grew { from, to } = *later
                && from == object
            {
                (object, grew) = (to, true);
            }
        }
        let entity = kernel::EntityRef::Object(object);
        let sid = ctx.doc.sid_of(&entity)?;
        Some(serde_json::json!({
            "object_id": crate::ids::public_id(&entity, sid),
            "grew": grew,
        }))
    })
}

/// [`run_sketch_gesture`] for the drawing commands: the gesture ends
/// through [`kernel::Document::end_sketch_gesture_closing_faces`], so the
/// rules of wireframe faces §4.2 and §5 apply to API drawing as to pointer
/// drawing, inside the gesture's one undo step.
pub(super) fn run_drawing_gesture<T>(
    ctx: &mut Ctx,
    sketch: kernel::SketchId,
    body: impl FnOnce(&mut kernel::Sketch) -> Result<T, CmdError>,
) -> Result<(T, Closed), CmdError> {
    ctx.doc.begin_sketch_gesture(sketch)?;
    let outcome = match ctx.doc.sketch_mut(sketch) {
        Some(s) => body(s),
        None => Err(CmdError::Internal("sketch vanished mid-gesture".into())),
    };
    match outcome {
        Ok(v) => {
            let (_, faces_closed, cells) = ctx.doc.end_sketch_gesture_closing_faces(sketch)?;
            Ok((
                v,
                Closed {
                    faces_closed,
                    cells,
                },
            ))
        }
        Err(e) => {
            // A refused body closes nothing (the envelope rolls back).
            let _ = ctx.doc.end_sketch_gesture(sketch);
            Err(e)
        }
    }
}

pub mod array;
pub mod attrs;
pub mod blend;
/// Shared camera-spec parsing for `hew.view.snapshot` (doc.rs) and
/// `hew.view.camera` (view.rs) — not a command namespace of its own, so
/// it carries no `handler`.
mod camera;
pub mod clipboard;
pub mod compute;
pub mod doc;
pub mod draft;
mod dress;
pub mod entity;
pub mod files;
pub mod geo;
pub mod health;
pub mod history;
pub mod library;
pub mod object;
pub mod parts;
pub mod plugin;
pub mod print;
pub mod query;
pub mod scenes;
pub mod selection;
pub mod shape;
pub mod sketch;
pub mod solid;
pub mod structure;
pub mod style;
pub mod ui;
pub mod view;

/// The handler a first-party command runs, after the Preview wall
/// ([`crate::preview::check`]): the dispatcher's ONE execution choke point.
/// Every path that runs a command (a plain request, a transaction's
/// commands, a dry run, the solitary fast path, a call made while serving a
/// plugin forward) resolves its handler here, so a production build refuses
/// a preview command, or a preview parameter, `preview_only` on all of
/// them. A command with no handler refuses `unimplemented` (§14).
pub fn resolve(name: &str, params: &serde_json::Value) -> Result<Handler, Refusal> {
    crate::preview::check(name, params)?;
    handler(name).ok_or_else(|| {
        Refusal::api(
            "unimplemented",
            &format!("{name} is declared but not implemented yet in this build."),
        )
    })
}

/// The handler table, partitioned per namespace so each module owns its
/// own match — a `None` answers the `unimplemented` refusal (§14). A
/// production build has no handler for a preview command
/// ([`crate::preview::command_allowed`]); run commands through
/// [`resolve`], which also checks their parameters.
pub fn handler(name: &str) -> Option<Handler> {
    if crate::preview::command_allowed(name).is_err() {
        return None;
    }
    query::handler(name)
        .or_else(|| parts::handler(name))
        .or_else(|| sketch::handler(name))
        .or_else(|| draft::handler(name))
        .or_else(|| solid::handler(name))
        .or_else(|| health::handler(name))
        .or_else(|| entity::handler(name))
        .or_else(|| structure::handler(name))
        .or_else(|| style::handler(name))
        .or_else(|| attrs::handler(name))
        .or_else(|| history::handler(name))
        .or_else(|| doc::handler(name))
        .or_else(|| view::handler(name))
        .or_else(|| selection::handler(name))
        .or_else(|| scenes::handler(name))
        .or_else(|| geo::handler(name))
        .or_else(|| print::handler(name))
        .or_else(|| library::handler(name))
        .or_else(|| compute::handler(name))
        .or_else(|| blend::handler(name))
        .or_else(|| shape::handler(name))
        .or_else(|| object::handler(name))
        .or_else(|| array::handler(name))
        .or_else(|| plugin::handler(name))
        .or_else(|| ui::handler(name))
        .or_else(|| files::handler(name))
        .or_else(|| clipboard::handler(name))
}
