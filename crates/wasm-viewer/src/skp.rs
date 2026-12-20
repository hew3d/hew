//! The `skp` build's stepped `.skp` load (docs/design/skpwright-site-support.md
//! D2 to D5). The page calls [`Scene::load_skp_begin`], then
//! [`Scene::load_skp_step`] until it answers `done` or `failed`; each answer
//! is a `SkpLoadProgress` JSON object. The scene keeps its previous document
//! until the step that finishes, and a refused file leaves it as it was.
//!
//! The stages follow wasm-api's `OpenStage` without its save-back source
//! stage: the file is read (`shapes`), its definitions and placements are
//! built a few at a time into a staged document (`objects`), one step
//! finishes the staged document (`finishing`), and one more installs it
//! (`done`). Nothing here mints an `ApiError` code: a refusal is a `reason`
//! string (D4).

use kernel::{Document, DocumentError, IngestJob};
use serde_json::{Map, Value};
use skp_import::{ImportJob, SkpError};
use wasm_bindgen::prelude::*;

use crate::Scene;

/// Where a pending import is. A stage is taken out while it runs, so a
/// finished stage is never run twice.
enum SkpStage {
    /// Reading the file's shapes, one item per step.
    Shapes(Box<ImportJob>),
    /// Building the staged document's objects, one item per step.
    Objects(Box<IngestJob>),
    /// The one step that completes the staged document.
    Finishing(Box<IngestJob>),
}

/// A `.skp` import under way (D3): the document it builds, from
/// `Document::new()`, and where it is.
pub(crate) struct PendingSkpLoad {
    doc: Document,
    /// `None` only while a step has taken the stage out to run it.
    stage: Option<SkpStage>,
    /// The public version name, read from the bytes before the import began.
    version: Option<String>,
}

/// The reason a `.skp` import refused with, one of the five names of
/// `SkpLoadProgress` (D4).
pub fn skp_import_reason(e: &SkpError) -> &'static str {
    match e {
        SkpError::NotSkp => "not-skp",
        SkpError::UnsupportedVersion { .. } => "version",
        SkpError::Parse(_) | SkpError::Damaged | SkpError::Unreadable => "damaged",
        SkpError::EmptyScene { .. } => "empty",
        SkpError::TooManyPlacements => "too-large",
    }
}

/// The reason an ingest of an imported `.skp` refused with (D4): expansion
/// size and nesting depth are `too-large`; any other ingest error is damage.
pub fn skp_ingest_reason(e: &DocumentError) -> &'static str {
    match e {
        DocumentError::ComponentExpansionExceeded | DocumentError::ComponentDepthExceeded => {
            "too-large"
        }
        _ => "damaged",
    }
}

/// One `SkpLoadProgress` as JSON. `reason` appears only with `failed` and
/// `version` only with `done`; an absent key is left out, never null.
fn progress(
    phase: &str,
    done: usize,
    total: usize,
    reason: Option<&str>,
    version: Option<&str>,
) -> String {
    let mut o = Map::new();
    o.insert("phase".to_string(), Value::from(phase));
    o.insert(
        "done".to_string(),
        Value::from(u64::try_from(done).unwrap_or(u64::MAX)),
    );
    o.insert(
        "total".to_string(),
        Value::from(u64::try_from(total).unwrap_or(u64::MAX)),
    );
    if let Some(reason) = reason {
        o.insert("reason".to_string(), Value::from(reason));
    }
    if let Some(version) = version {
        o.insert("version".to_string(), Value::from(version));
    }
    Value::Object(o).to_string()
}

fn failed(reason: &str) -> String {
    progress("failed", 0, 0, Some(reason), None)
}

fn idle() -> String {
    progress("idle", 0, 0, None, None)
}

#[wasm_bindgen]
impl Scene {
    /// Starts a stepped `.skp` load: reads the file's version and shapes
    /// and answers `shapes` (or `failed` with the reason, when the file
    /// is refused now). A begin drops any import under way. The scene's
    /// document is unchanged until a `done` answer.
    pub fn load_skp_begin(&mut self, bytes: Vec<u8>) -> String {
        self.pending_skp = None;
        let version = skp_import::version_name(&bytes);
        match skp_import::import_begin(&bytes) {
            Err(e) => failed(skp_import_reason(&e)),
            Ok(job) => {
                let (done, total) = job.progress();
                self.pending_skp = Some(PendingSkpLoad {
                    doc: Document::new(),
                    stage: Some(SkpStage::Shapes(Box::new(job))),
                    version,
                });
                progress("shapes", done, total, None, None)
            }
        }
    }

    /// Advances the pending `.skp` load by one item and answers its
    /// progress. `idle` when nothing is pending. After `done` or `failed`
    /// nothing is pending.
    pub fn load_skp_step(&mut self) -> String {
        let Some(mut pending) = self.pending_skp.take() else {
            return idle();
        };
        let Some(stage) = pending.stage.take() else {
            return failed("damaged");
        };
        let (next, answer) = match stage {
            SkpStage::Shapes(mut job) => {
                if job.step(1) {
                    let out = match job.finish() {
                        Ok(out) => out,
                        Err(e) => return failed(skp_import_reason(&e)),
                    };
                    let mut ingest = match pending.doc.ingest_begin(out.scene, out.textures_missing)
                    {
                        Ok(ingest) => ingest,
                        Err(e) => return failed(skp_ingest_reason(&e)),
                    };
                    let p = pending.doc.ingest_step(&mut ingest, 0);
                    (
                        SkpStage::Objects(Box::new(ingest)),
                        progress("objects", p.done, p.total, None, None),
                    )
                } else {
                    let (done, total) = job.progress();
                    (
                        SkpStage::Shapes(job),
                        progress("shapes", done, total, None, None),
                    )
                }
            }
            SkpStage::Objects(mut ingest) => {
                let p = pending.doc.ingest_step(&mut ingest, 1);
                if p.finished() {
                    (
                        SkpStage::Finishing(ingest),
                        progress("finishing", 0, 1, None, None),
                    )
                } else {
                    (
                        SkpStage::Objects(ingest),
                        progress("objects", p.done, p.total, None, None),
                    )
                }
            }
            SkpStage::Finishing(ingest) => {
                // The report, the change, the provenance and the warnings
                // are not kept: a viewer shows the document only.
                let _ = pending.doc.ingest_finish(*ingest);
                if let Err(e) = pending.doc.forget_history() {
                    return failed(skp_ingest_reason(&e));
                }
                let version = pending.version;
                self.install_document(pending.doc);
                return progress("done", 0, 0, None, version.as_deref());
            }
        };
        pending.stage = Some(next);
        self.pending_skp = Some(pending);
        answer
    }

    /// Drops the pending `.skp` load; the scene keeps its document. A
    /// no-op when nothing is pending.
    pub fn load_skp_cancel(&mut self) {
        self.pending_skp = None;
    }
}
