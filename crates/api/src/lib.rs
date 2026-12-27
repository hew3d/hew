//! The Hew API's logical command bus (docs/agents/HEW_API.md — the normative
//! reference). One pure dispatcher between the kernel and its hosts:
//! transports (in-process, local socket, stdio MCP) are dumb pipes that
//! carry serialized envelopes here and responses back.
//!
//! This crate owns everything contractual: the JSON-RPC 2.0 envelope
//! (§4), the command registry and its published schemas (§9), grant
//! enforcement (§10), transaction execution (§6), and the api-owned
//! public-id indirection (§5.1). It follows the kernel's purity rule
//! (DEVELOPMENT.md rule 1): no UI, no I/O, no network — host effects
//! (file paths, importers, rendering) are delegated through a typed host
//! trait a host implements to its ability.
//!
//! Status: scaffold. The registry declares the protocol-1 command
//! inventory; every command not yet implemented answers the
//! `unimplemented` refusal (§14 — the declared-but-unimplemented set is
//! the burn-down list, and the conformance suite's tests for a command
//! land before its implementation does).

pub mod codegen;
pub mod commands;
pub mod dispatch;
pub mod envelope;
pub mod events;
mod face_names;
pub mod geom;
pub mod grant;
pub mod health;
pub mod host;
pub mod ids;
pub mod library_print;
pub mod locate;
pub mod newer;
pub mod part_frame;
pub mod paths;
pub mod preview;
pub mod print_layout;
pub mod refusal;
pub mod registry;
pub mod rehearsal;
pub mod schema_check;
pub mod scope;
pub mod selection;
pub mod signature;
pub mod solid_spec;
pub(crate) mod targets;
pub mod transact;

pub use dispatch::{
    APP_VERSION, ComputeGate, ComputeGuard, Connection, DispatchOutcome, ForwardCaller,
    ForwardFailure, ForwardReply, ForwardRequest, SetGrantError, is_dry_run,
};
pub use envelope::{ErrorObject, Request, RequestId, Response, codes};
pub use grant::{Ceiling, Grant, Permission, within_ceiling};
pub use host::{
    ContextEntry, ContextKind, DepthPass, DocFormat, ExportOutcome, Host, ImportImage,
    ImportOptions, IsolationEntry, LENGTH_FORMATS, LibraryItemEntry, LibraryListing,
    LibraryReadResult, LibraryWriteResult, LibraryWriteTarget, LineDrawingFormat,
    LineDrawingParams, LineDrawingResult, NoHost, OmittedObject, PrintPdfParams, PrintPdfResult,
    PrintPdfWarning, SKP_VERSIONS, SaveOutcome, SelectMode, SelectionEntry, SelectionState,
    SnapshotCamera, SnapshotParams, SnapshotProjection, SnapshotResult, StandardView,
    ViewCameraSpec, apply_compat, resolve_document, takes_compat,
};
pub use ids::IdResolver;
pub use refusal::Refusal;
pub use registry::{CommandClass, CommandDecl, Provider, RegisterError, Registry, Served, Tier};

/// An import's objects by kind; see [`health::counts_json`].
pub fn health_counts_json(c: &kernel::health::HealthCounts) -> serde_json::Value {
    health::counts_json(c)
}

/// One entry of an import report's `skipped` list: `{name, reason}`, plus
/// `code` when the kernel names the cause as one of a closed set
/// (`non_manifold_edge`, `split_too_complex`, `non_planar_face`;
/// [`kernel::SkippedMesh::code`]). The same shape the app's import report
/// gets from wasm-api.
pub fn skipped_mesh_json(s: &kernel::SkippedMesh) -> serde_json::Value {
    let mut entry = serde_json::json!({ "name": s.name, "reason": s.reason });
    if !s.code.is_empty() {
        entry["code"] = serde_json::Value::from(s.code);
    }
    entry
}

#[cfg(test)]
mod skipped_mesh_json_tests {
    use super::skipped_mesh_json;

    #[test]
    fn a_coded_skip_carries_its_code_and_any_other_does_not() {
        let coded = kernel::SkippedMesh {
            name: "Gasket".into(),
            reason: "face 4 is too complex to split into flat pieces".into(),
            code: kernel::SKIP_SPLIT_TOO_COMPLEX,
        };
        assert_eq!(
            skipped_mesh_json(&coded),
            serde_json::json!({
                "name": "Gasket",
                "reason": "face 4 is too complex to split into flat pieces",
                "code": "split_too_complex",
            })
        );
        let plain = kernel::SkippedMesh {
            name: "annotation".into(),
            reason: "degenerate or non-finite dimension or text".into(),
            code: "",
        };
        let json = skipped_mesh_json(&plain);
        assert!(json.get("code").is_none(), "{json}");
        assert_eq!(json["reason"], "degenerate or non-finite dimension or text");
    }
}
