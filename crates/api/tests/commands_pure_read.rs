//! The `pure_read` registry flag ([`api::CommandDecl::pure_read`]): a
//! command declares that running it has no document, selection, view,
//! library, grant or connection effect, so a host may skip what it does
//! after a command that could have had one.
//!
//! The flag is declared command by command. It is not the ReadOnly class,
//! which holds commands with effects, and not `mutates_document`, which is
//! false for the selection and view commands. This file holds the flagged
//! set to a list and runs every flagged command against a host that records
//! each effect asked of it.
//!
//! The app reads the same set from the generated
//! `app/src/api/pureReads.gen.ts`.

use api::{
    CommandClass, Connection, DispatchOutcome, DocFormat, Grant, Host, ImportOptions,
    IsolationEntry, LibraryItemEntry, LibraryListing, LibraryReadResult, LibraryWriteResult,
    LibraryWriteTarget, LineDrawingParams, LineDrawingResult, PrintPdfParams, PrintPdfResult,
    Refusal, Registry, Request, RequestId, Response, SaveOutcome, SelectMode, SelectionEntry,
    SelectionState, SnapshotParams, SnapshotResult, ViewCameraSpec,
};
use kernel::{AttrTarget, AttrValue, Document, InstanceId, NodeId, Point3};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

static REGISTRY: std::sync::LazyLock<Registry> = std::sync::LazyLock::new(Registry::protocol_1);

/// Every command that is a pure read. Adding one here means giving it a row
/// in [`params_for`], which the effect specs below then run.
const PURE_READS: &[&str] = &[
    "hew.attr.get",
    "hew.compute.boolean",
    "hew.compute.measure",
    "hew.compute.offset",
    "hew.compute.outline",
    "hew.compute.shells",
    "hew.compute.slice",
    "hew.doc.health",
    "hew.geo.get",
    "hew.library.describe",
    "hew.library.list",
    "hew.library.status",
    "hew.meta.capabilities",
    "hew.meta.documents",
    "hew.query.changes_since",
    "hew.query.context",
    "hew.query.entity",
    "hew.query.faces",
    "hew.query.measure",
    "hew.query.mesh",
    "hew.query.occurrences",
    "hew.query.part_frame",
    "hew.query.raycast",
    "hew.query.resolve",
    "hew.query.scene",
    "hew.query.signature",
    "hew.query.topology",
    "hew.scenes.list",
    "hew.selection.get",
    "hew.sketch.units",
    "hew.solid.imprints",
    "hew.view.hidden",
];

/// Answered by the dispatcher itself, as a request of its own: no
/// transaction can run it.
const DISPATCHER_ONLY: &[&str] = &["hew.meta.capabilities"];

fn flagged(registry: &Registry) -> BTreeSet<String> {
    registry
        .commands()
        .filter(|c| c.pure_read)
        .map(|c| c.name.clone())
        .collect()
}

// ---------------------------------------------------------- the flagged set

#[test]
fn the_pure_read_set_is_the_declared_list() {
    let expected: BTreeSet<String> = PURE_READS.iter().map(|s| s.to_string()).collect();
    assert_eq!(flagged(&Registry::reference()), expected);
}

#[test]
fn commands_with_an_effect_are_not_pure_reads_whatever_their_class() {
    let registry = Registry::reference();
    let decl = |name: &str| {
        registry
            .get(name)
            .unwrap_or_else(|| panic!("{name} is registered"))
    };
    // Each is ReadOnly and leaves `mutates_document` false, so a flag
    // derived from either would let it in.
    for name in [
        // selection
        "hew.selection.set",
        "hew.selection.clear",
        // view, the kernel's hidden flags included
        "hew.view.hide",
        "hew.view.show",
        "hew.view.show_all",
        "hew.view.isolate",
        "hew.view.clear_isolation",
        "hew.view.zoom_to",
        // connection
        "hew.event.subscribe",
        "hew.event.unsubscribe",
        // library
        "hew.library.remove",
        "hew.library.update_meta",
    ] {
        let c = decl(name);
        assert_eq!(c.class, CommandClass::ReadOnly, "{name}");
        assert!(!c.pure_read, "{name} has an effect");
    }
    for name in [
        // writes a library file and links the saved parts to it
        "hew.library.save",
        // opens the connection
        "hew.meta.hello",
        "hew.doc.attach",
        // grants and plugin management
        "hew.permissions.request",
        "hew.plugin.dev",
        "hew.plugin.reload",
    ] {
        assert!(!decl(name).pure_read, "{name} has an effect");
    }
}

#[test]
fn only_an_implemented_read_only_command_can_be_a_pure_read() {
    for c in Registry::reference().commands().filter(|c| c.pure_read) {
        assert_eq!(c.class, CommandClass::ReadOnly, "{}", c.name);
        assert!(!c.mutates_document, "{}", c.name);
        assert!(c.implemented, "{}", c.name);
    }
}

/// A plugin's "read_only" is its own word for code Hew does not run.
#[test]
fn a_plugin_command_is_never_a_pure_read() {
    let mut registry = Registry::protocol_1();
    let decls: Vec<plugin_manifest::CommandContribution> = serde_json::from_value(json!([
        { "id": "sum", "class": "read_only", "summary": "Adds." },
        { "id": "mut", "class": "mutating", "summary": "Mutates." }
    ]))
    .expect("fixture parses");
    registry
        .register_plugin("com.example.lib", &decls)
        .expect("registers");
    for name in ["com.example.lib.sum", "com.example.lib.mut"] {
        assert!(!registry.get(name).expect("registered").pure_read, "{name}");
    }
}

/// The set the app decides its refresh from is this one.
#[test]
fn the_apps_generated_list_is_the_flagged_set() {
    let path = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
    .join("../../app/src/api/pureReads.gen.ts");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{} is generated from the registry: {e}", path.display()));
    // Each name is a single-quoted string; other quotes in the file, an
    // apostrophe in a comment included, do not count.
    let listed: BTreeSet<String> = text
        .split("'hew.")
        .skip(1)
        .filter_map(|rest| rest.split_once('\''))
        .map(|(name, _)| format!("hew.{name}"))
        .collect();
    assert_eq!(listed, flagged(&Registry::reference()));
}

// ------------------------------------------------------------- the spy host

/// Answers every read a pure read may ask of its host, and records every
/// effect asked of it, refusing it.
#[derive(Default)]
struct SpyHost {
    effects: Vec<&'static str>,
    selection: SelectionState,
    items: BTreeMap<String, Vec<u8>>,
}

impl SpyHost {
    fn effect<T>(&mut self, name: &'static str) -> Result<T, Refusal> {
        self.effects.push(name);
        Err(Refusal::api("load_failed", "a spy has no effects"))
    }

    fn entry(path: &str, bytes: &[u8]) -> LibraryItemEntry {
        LibraryItemEntry {
            path: path.to_string(),
            id: Some("id-chair".to_string()),
            name: "Chair".to_string(),
            category: "component".to_string(),
            keywords: Vec::new(),
            collection: None,
            saved_at: None,
            size: bytes.len() as u64,
            mtime_ms: 0,
            summary: Some(kernel::read_item_summary(bytes).expect("valid item bytes")),
            error: None,
        }
    }
}

impl Host for SpyHost {
    // Reads.
    fn documents(&self, _doc: &Document) -> Vec<Value> {
        vec![
            json!({ "id": "doc_1", "title": "Untitled", "path": null, "dirty": false, "document_id": null }),
        ]
    }
    fn selection(&self) -> Result<SelectionState, Refusal> {
        Ok(self.selection.clone())
    }
    fn isolation(&self) -> Result<Option<Vec<IsolationEntry>>, Refusal> {
        Ok(None)
    }
    fn library_list(&self) -> Result<LibraryListing, Refusal> {
        Ok(LibraryListing {
            folder: "/fake/library".to_string(),
            items: self
                .items
                .iter()
                .map(|(path, bytes)| SpyHost::entry(path, bytes))
                .collect(),
        })
    }
    fn library_read(&self, path: &str) -> Result<LibraryReadResult, Refusal> {
        let bytes = self.items.get(path).expect("a listed item").clone();
        Ok(LibraryReadResult {
            path: path.to_string(),
            content_hash: format!("hash-{:x}", bytes.len()),
            bytes,
        })
    }

    // Effects: every `&mut self` method of the trait.
    fn new_document(&mut self, _: &mut Document) -> Result<(), Refusal> {
        self.effect("new_document")
    }
    fn open_document(&mut self, _: &mut Document, _: &str) -> Result<(), Refusal> {
        self.effect("open_document")
    }
    fn save_document(
        &mut self,
        _: &Document,
        _: Option<&str>,
        _: Option<DocFormat>,
        _: Option<&str>,
        _: bool,
    ) -> Result<SaveOutcome, Refusal> {
        self.effect("save_document")
    }
    fn save_copy(
        &mut self,
        _: &Document,
        _: &str,
        _: Option<DocFormat>,
        _: Option<&str>,
        _: bool,
    ) -> Result<SaveOutcome, Refusal> {
        self.effect("save_copy")
    }
    fn export_document(
        &mut self,
        _: &Document,
        _: &str,
        _: Option<&str>,
        _: u32,
        _: Option<&str>,
        _: Option<&[api::locate::RenderRoot]>,
        _: bool,
    ) -> Result<api::ExportOutcome, Refusal> {
        self.effect("export_document")
    }
    fn read_texture(&mut self, _: &str) -> Result<Vec<u8>, Refusal> {
        self.effect("read_texture")
    }
    fn import_document(
        &mut self,
        _: &mut Document,
        _: &str,
        _: &ImportOptions,
    ) -> Result<Value, Refusal> {
        self.effect("import_document")
    }
    fn snapshot(&mut self, _: &Document, _: &SnapshotParams) -> Result<SnapshotResult, Refusal> {
        self.effect("snapshot")
    }
    fn write_snapshot(&mut self, _: &str, _: &[u8]) -> Result<(), Refusal> {
        self.effect("write_snapshot")
    }
    fn line_drawing(
        &mut self,
        _: &Document,
        _: &LineDrawingParams,
    ) -> Result<LineDrawingResult, Refusal> {
        self.effect("line_drawing")
    }
    fn print_pdf(&mut self, _: &Document, _: &PrintPdfParams) -> Result<PrintPdfResult, Refusal> {
        self.effect("print_pdf")
    }
    fn close_document(&mut self, _: Option<&str>, _: bool) -> Result<(), Refusal> {
        self.effect("close_document")
    }
    fn focus_document(&mut self, _: Option<&str>) -> Result<(), Refusal> {
        self.effect("focus_document")
    }
    fn set_camera(&mut self, _: &ViewCameraSpec) -> Result<(), Refusal> {
        self.effect("set_camera")
    }
    fn zoom_extents(&mut self) -> Result<(), Refusal> {
        self.effect("zoom_extents")
    }
    fn set_display_units(&mut self, _: &str) -> Result<(), Refusal> {
        self.effect("set_display_units")
    }
    fn scene_applied(&mut self, _: u64) -> Result<(), Refusal> {
        self.effect("scene_applied")
    }
    fn library_write(
        &mut self,
        _: LibraryWriteTarget,
        _: &[u8],
    ) -> Result<LibraryWriteResult, Refusal> {
        self.effect("library_write")
    }
    fn library_remove(&mut self, _: &str) -> Result<(), Refusal> {
        self.effect("library_remove")
    }
    fn set_selection(
        &mut self,
        _: Vec<SelectionEntry>,
        _: SelectMode,
    ) -> Result<SelectionState, Refusal> {
        self.effect("set_selection")
    }
    fn hidden_changed(&mut self) -> Result<(), Refusal> {
        self.effect("hidden_changed")
    }
    fn isolate(&mut self, _: Vec<IsolationEntry>) -> Result<(), Refusal> {
        self.effect("isolate")
    }
    fn clear_isolation(&mut self) -> Result<(), Refusal> {
        self.effect("clear_isolation")
    }
    fn enter_user_context(&mut self, _: &[InstanceId], _: NodeId) -> Result<(), Refusal> {
        self.effect("enter_user_context")
    }
    fn exit_user_context(&mut self) -> Result<(), Refusal> {
        self.effect("exit_user_context")
    }
    fn exit_all_user_contexts(&mut self) -> Result<(), Refusal> {
        self.effect("exit_all_user_contexts")
    }
    fn zoom_to(&mut self, _: Point3, _: Point3, _: f64) -> Result<(), Refusal> {
        self.effect("zoom_to")
    }
}

// ------------------------------------------------------------------ session

struct Session {
    doc: Document,
    conn: Connection,
    host: SpyHost,
    next_id: i64,
    /// A solid, 1 x 1 x 0.5 at the origin.
    solid: String,
}

/// Everything a pure read must leave alone.
#[derive(Debug, PartialEq)]
struct Snapshot {
    state_hash: u64,
    saved_bytes: Vec<u8>,
    generation: u64,
    epoch: u64,
    undo_depth: usize,
    redo_depth: usize,
    hidden: Vec<NodeId>,
    editing: Vec<NodeId>,
    /// The connection's whole state: its grant, its handshake and
    /// attachment, its subscriptions and its pending forwards.
    connection: String,
    selection: SelectionState,
    library: BTreeMap<String, Vec<u8>>,
}

impl Session {
    fn new() -> Session {
        let mut library_item = Document::new();
        for (key, value) in [
            ("id", "id-chair"),
            ("name", "Chair"),
            ("category", "component"),
        ] {
            library_item
                .attr_set(
                    AttrTarget::Document,
                    "hew.library",
                    key,
                    AttrValue::Text(value.to_string()),
                )
                .expect("library meta");
        }
        let mut host = SpyHost::default();
        host.items
            .insert("Components/chair.hew".to_string(), library_item.save());

        let mut s = Session {
            doc: Document::new(),
            conn: Connection::new(Grant::app(), "pure-read"),
            host,
            next_id: 0,
            solid: String::new(),
        };
        s.ok("hew.meta.hello", json!({ "protocol": 1 }));
        s.ok("hew.doc.attach", json!({}));
        s.ok(
            "hew.event.subscribe",
            json!({ "events": ["document_changed"] }),
        );
        let built = s.ok(
            "hew.doc.transact",
            json!({ "commands": [
                { "method": "hew.sketch.draw_rect", "as": "p", "params": {
                    "plane": { "ground": true },
                    "corner_a": [0.0, 0.0, 0.0], "corner_b": [1.0, 1.0, 0.0] } },
                { "method": "hew.solid.extrude", "params": {
                    "region": { "$ref": "p#/region_id" }, "distance": 0.5 } }
            ] }),
        );
        s.solid = built["results"][1]["object_id"]
            .as_str()
            .expect("a solid")
            .to_string();
        // Something to redo: a command that cleared redo would show.
        s.ok(
            "hew.doc.transact",
            json!({ "commands": [ { "method": "hew.guide.point", "params": { "position": [0.0, 0.0, 2.0] } } ] }),
        );
        s.ok("hew.history.undo", json!({}));
        assert!(s.doc.redo_depth() > 0, "the fixture has a redo entry");
        assert!(
            s.host.effects.is_empty(),
            "fixture effects: {:?}",
            s.host.effects
        );
        s
    }

    fn dispatch(&mut self, method: &str, params: Value) -> Response {
        self.next_id += 1;
        let request = Request {
            document: None,
            jsonrpc: "2.0".to_string(),
            id: Some(RequestId::Number(self.next_id)),
            method: method.to_string(),
            params: Some(params),
        };
        match self
            .conn
            .dispatch(&REGISTRY, &mut self.doc, &mut self.host, request)
        {
            DispatchOutcome::Reply(r) | DispatchOutcome::DryRun(r) => r,
            other => panic!("{method}: {other:?}"),
        }
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        let r = self.dispatch(method, params);
        assert!(r.error.is_none(), "{method} failed: {:?}", r.error);
        r.result.expect("a result")
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            state_hash: self.doc.state_hash(),
            saved_bytes: self.doc.save(),
            generation: self.doc.history_generation(),
            epoch: self.doc.document_epoch(),
            undo_depth: self.doc.undo_depth(),
            redo_depth: self.doc.redo_depth(),
            hidden: self.doc.user_hidden_nodes(),
            editing: self.doc.session_stack(),
            connection: format!("{:?}", self.conn),
            selection: self.host.selection.clone(),
            library: self.host.items.clone(),
        }
    }

    /// Sends `method` and holds that it succeeded and had no effect.
    fn leaves_everything(&mut self, what: &str, method: &str, params: Value) {
        let before = self.snapshot();
        self.ok(method, params);
        assert!(
            self.host.effects.is_empty(),
            "{what} asked its host for {:?}",
            self.host.effects
        );
        assert_eq!(self.snapshot(), before, "{what} changed something");
    }

    /// Params under which `method` succeeds on the fixture. A run that
    /// refused would have no effect to find.
    fn params_for(&self, method: &str) -> Value {
        let solid = &self.solid;
        let unit_box = json!({ "box": { "min": [0.5, 0.0, 0.0], "max": [1.5, 1.0, 1.0] } });
        match method {
            "hew.attr.get" => json!({ "target": "document" }),
            "hew.compute.boolean" => {
                json!({ "op": "union", "a": { "id": solid }, "b": unit_box })
            }
            "hew.compute.measure" | "hew.compute.shells" => json!({ "solid": { "id": solid } }),
            "hew.compute.offset" => json!({
                "loops": [[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]], "distance": 0.1 }),
            "hew.compute.outline" => json!({ "id": solid, "which": "largest_face" }),
            "hew.compute.slice" => json!({
                "solid": { "id": solid },
                "plane": { "origin": [0.5, 0.0, 0.0], "normal": [1.0, 0.0, 0.0] } }),
            "hew.library.describe" => json!({ "item": "id-chair" }),
            "hew.query.changes_since" => json!({ "generation": self.doc.history_generation() }),
            "hew.query.entity"
            | "hew.query.mesh"
            | "hew.query.part_frame"
            | "hew.query.signature"
            | "hew.query.topology" => json!({ "id": solid }),
            "hew.query.faces" | "hew.solid.imprints" => json!({ "object": solid }),
            "hew.query.measure" => json!({ "from": [0.0, 0.0, 0.0], "to": [1.0, 0.0, 0.0] }),
            "hew.query.raycast" => {
                json!({ "origin": [0.5, 0.5, 5.0], "dir": [0.0, 0.0, -1.0] })
            }
            "hew.query.resolve" => json!({ "point": [0.5, 0.5, 0.5] }),
            "hew.sketch.units" => json!({ "plane": { "ground": true } }),
            "hew.doc.health"
            | "hew.geo.get"
            | "hew.library.list"
            | "hew.library.status"
            | "hew.meta.capabilities"
            | "hew.meta.documents"
            | "hew.query.context"
            | "hew.query.occurrences"
            | "hew.query.scene"
            | "hew.scenes.list"
            | "hew.selection.get"
            | "hew.view.hidden" => json!({}),
            other => panic!(
                "{other} is flagged pure_read: give it params here, so the effect specs run it"
            ),
        }
    }
}

// ----------------------------------------------------------------- effects

#[test]
fn each_pure_read_has_no_effect_as_a_request() {
    let flagged = flagged(&REGISTRY);
    assert!(!flagged.is_empty(), "nothing is flagged");
    for method in &flagged {
        let mut s = Session::new();
        let params = s.params_for(method);
        s.leaves_everything(method, method, params);
    }
}

#[test]
fn each_pure_read_has_no_effect_as_the_sole_command_of_a_transaction() {
    let flagged = flagged(&REGISTRY);
    assert!(!flagged.is_empty(), "nothing is flagged");
    for method in &flagged {
        if DISPATCHER_ONLY.contains(&method.as_str()) {
            continue;
        }
        for dry_run in [false, true] {
            let mut s = Session::new();
            let command = json!({ "method": method, "params": s.params_for(method) });
            // A rehearsal refuses what only a host can serve.
            let host_served = REGISTRY.get(method).expect("registered").served == api::Served::Host;
            if dry_run && host_served {
                continue;
            }
            // A rehearsal's host refuses the library reads.
            if dry_run && method.starts_with("hew.library.") {
                continue;
            }
            s.leaves_everything(
                &format!("{method} (dry_run {dry_run})"),
                "hew.doc.transact",
                json!({ "commands": [command], "dry_run": dry_run }),
            );
        }
    }
}

/// The envelope a client batches reads in: more than one command takes the
/// transaction's own path, which must leave no more behind than the reads
/// do.
#[test]
fn a_transaction_of_every_pure_read_has_no_effect() {
    let mut s = Session::new();
    let commands: Vec<Value> = flagged(&REGISTRY)
        .iter()
        .filter(|m| !DISPATCHER_ONLY.contains(&m.as_str()))
        .map(|m| json!({ "method": m, "params": s.params_for(m) }))
        .collect();
    assert!(commands.len() > 1, "nothing is flagged");
    s.leaves_everything(
        "a transaction of every pure read",
        "hew.doc.transact",
        json!({ "commands": commands }),
    );
}
