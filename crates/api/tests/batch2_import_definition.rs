//! `hew.component.import_definition` inside a transaction, the 64 MiB cap
//! over the whole envelope, and the `path` parameter as far as a host with
//! no filesystem can show it (reading a real file is specified in
//! `crates/hew-cli/tests/batch2_import_definition_path.rs`).

use std::collections::BTreeSet;
use std::sync::LazyLock;

use api::registry::{CommandClass, Served};
use api::{
    Connection, DispatchOutcome, Grant, Host, ImportOptions, NoHost, Permission, Refusal, Request,
    RequestId,
};
use kernel::{Document, ImportNode, ImportScene, MeshRecipe, Point3};
use serde_json::{Value, json};

static REGISTRY: LazyLock<api::Registry> = LazyLock::new(api::Registry::protocol_1);

const IMPORT: &str = "hew.component.import_definition";
const MIB: usize = 1 << 20;

fn cube_scene() -> ImportScene {
    let p = |x: f64, y: f64, z: f64| Point3::new(x, y, z);
    let faces = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ];
    let n = faces.len();
    let recipe = MeshRecipe {
        name: "import".into(),
        positions: vec![
            p(0.0, 0.0, 0.0),
            p(1.0, 0.0, 0.0),
            p(1.0, 1.0, 0.0),
            p(0.0, 1.0, 0.0),
            p(0.0, 0.0, 1.0),
            p(1.0, 0.0, 1.0),
            p(1.0, 1.0, 1.0),
            p(0.0, 1.0, 1.0),
        ],
        faces,
        face_materials: vec![kernel::serialize::NO_MATERIAL; n],
        face_uv_frames: vec![None; n],
        face_holes: vec![Vec::new(); n],
        base_material: kernel::serialize::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    };
    ImportScene {
        geo: None,
        materials: Vec::new(),
        defs: Vec::new(),
        roots: vec![ImportNode::Mesh(recipe)],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
    }
}

/// A host whose importer turns any bytes into a unit cube.
#[derive(Default)]
struct CubeHost {
    calls: usize,
}

impl Host for CubeHost {
    fn import_document(
        &mut self,
        doc: &mut Document,
        _path: &str,
        _options: &ImportOptions,
    ) -> Result<Value, Refusal> {
        self.calls += 1;
        doc.ingest(cube_scene(), Vec::new()).expect("cube ingests");
        Ok(json!({}))
    }
}

fn b64(bytes: &[u8]) -> String {
    api::commands::doc::encode_base64(bytes)
}

fn cube_hew() -> String {
    let mut d = Document::new();
    d.ingest(cube_scene(), Vec::new()).unwrap();
    b64(&d.save())
}

struct App<H: Host> {
    doc: Document,
    conn: Connection,
    host: H,
    next: i64,
}

impl<H: Host> App<H> {
    fn with(grant: Grant, host: H) -> App<H> {
        let mut app = App {
            doc: Document::new(),
            conn: Connection::new(grant, "t").with_strict_refusals(),
            host,
            next: 0,
        };
        ok(&app.send("hew.meta.hello", json!({ "protocol": 1 })));
        ok(&app.send("hew.doc.attach", json!({})));
        app
    }

    fn send(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let req = Request {
            document: None,
            jsonrpc: "2.0".into(),
            id: Some(RequestId::Number(self.next)),
            method: method.to_string(),
            params: Some(params),
        };
        let (DispatchOutcome::Reply(r) | DispatchOutcome::DryRun(r)) =
            self.conn
                .dispatch(&REGISTRY, &mut self.doc, &mut self.host, req)
        else {
            panic!("{method} replies");
        };
        serde_json::to_value(r).unwrap()
    }

    fn transact(&mut self, commands: Vec<Value>) -> Value {
        self.send("hew.doc.transact", json!({ "commands": commands }))
    }

    fn status(&mut self) -> Value {
        ok(&self.send("hew.history.status", json!({})))
    }
}

fn app() -> App<CubeHost> {
    App::with(Grant::core(), CubeHost::default())
}

fn ok(r: &Value) -> Value {
    assert!(r.get("error").is_none(), "{}", short(r));
    r["result"].clone()
}

/// A reply, cut short: a failure must not print megabytes of base64.
fn short(r: &Value) -> String {
    r.to_string().chars().take(600).collect()
}

fn refusal(r: &Value) -> String {
    let e = r
        .get("error")
        .unwrap_or_else(|| panic!("should refuse: {}", short(r)));
    if e["code"] == json!(-32602) {
        return "invalid_params".into();
    }
    e["data"]["refusal"]
        .as_str()
        .unwrap_or_else(|| panic!("no refusal name: {}", short(r)))
        .to_string()
}

/// The refusal and the index of the command it names.
fn refused_at(r: &Value) -> (String, u64) {
    let name = refusal(r);
    let index = r["error"]["data"]["failed_index"]
        .as_u64()
        .unwrap_or_else(|| panic!("no index: {}", short(r)));
    (name, index)
}

fn import_cmd(label: &str, params: Value) -> Value {
    json!({ "method": IMPORT, "as": label, "params": params })
}

fn place_cmd(label: &str, component: Value) -> Value {
    json!({ "method": "hew.component.place", "as": label, "params": { "component": component } })
}

// ------------------------------------------------------- in a transaction

#[test]
fn import_then_place_by_ref_is_one_transaction_and_one_undo_entry() {
    for format in ["hew", "stl"] {
        let mut app = app();
        let bytes = if format == "hew" {
            cube_hew()
        } else {
            b64(b"solid x")
        };
        let result = ok(&app.transact(vec![
            import_cmd("imp", json!({ "bytes_base64": bytes, "format": format })),
            place_cmd("one", json!({ "$ref": "imp#/definition" })),
        ]));
        assert_eq!(
            result["results"][0]["reused"],
            json!(false),
            "the import's result is unchanged"
        );
        assert_eq!(result["results"][0]["report"]["objects"], json!(1));
        assert_eq!(app.doc.component_ids().len(), 1, "{format}");
        assert_eq!(app.doc.instance_ids().len(), 1, "{format}");
        assert_eq!(app.doc.undo_depth(), 1, "{format}");

        ok(&app.send("hew.history.undo", json!({})));
        assert!(app.doc.instance_ids().is_empty(), "{format}");
        assert!(app.doc.component_ids().is_empty(), "{format}");
        assert_eq!(app.doc.undo_depth(), 0, "{format}");

        ok(&app.send("hew.history.redo", json!({})));
        assert_eq!(app.doc.component_ids().len(), 1, "{format}");
        assert_eq!(app.doc.instance_ids().len(), 1, "{format}");
    }
}

#[test]
fn two_imports_of_the_same_bytes_in_one_envelope_share_a_definition() {
    let mut app = app();
    let params = json!({ "bytes_base64": cube_hew(), "format": "hew" });
    let result = ok(&app.transact(vec![
        import_cmd("a", params.clone()),
        import_cmd("b", params),
        place_cmd("pa", json!({ "$ref": "a#/definition" })),
        place_cmd("pb", json!({ "$ref": "b#/definition" })),
    ]));
    assert_eq!(result["results"][1]["reused"], json!(true));
    assert_eq!(app.doc.component_ids().len(), 1);
    assert_eq!(app.doc.instance_ids().len(), 2);
    assert_eq!(app.doc.undo_depth(), 1);
}

#[test]
fn a_later_refusal_takes_the_import_back_with_it() {
    let mut app = app();
    let before = app.doc.save();
    let r = app.transact(vec![
        import_cmd(
            "imp",
            json!({ "bytes_base64": cube_hew(), "format": "hew" }),
        ),
        place_cmd("ok", json!({ "$ref": "imp#/definition" })),
        place_cmd("bad", json!("cmp_999")),
    ]);
    assert!(r.get("error").is_some(), "{}", short(&r));
    assert_eq!(
        r["error"]["data"]["failed_index"],
        json!(2),
        "{}",
        short(&r)
    );
    assert_eq!(app.doc.save(), before);
    assert_eq!(app.doc.undo_depth(), 0);
}

#[test]
fn an_open_component_session_still_refuses_inside_a_transaction() {
    let mut app = app();
    app.doc.ingest(cube_scene(), Vec::new()).unwrap();
    let o = app.doc.live_object_ids()[0];
    let (_, inst, _) = app
        .doc
        .make_component(&[kernel::NodeId::Object(o)])
        .unwrap();
    app.doc.open_explode_session(inst).unwrap();
    let before = app.doc.state_hash();
    let r = app.transact(vec![
        json!({ "method": "hew.tag.create", "params": { "path": ["T"] } }),
        import_cmd(
            "imp",
            json!({ "bytes_base64": cube_hew(), "format": "hew" }),
        ),
    ]);
    assert_eq!(refused_at(&r), ("explode_session_scope".to_string(), 1));
    assert_eq!(app.doc.state_hash(), before);
}

// ------------------------------------------------------------- undo label

#[test]
fn a_sole_envelopes_undo_entry_carries_the_transaction_label() {
    let mut app = app();
    ok(&app.send(
        "hew.doc.transact",
        json!({ "label": "Bring in the hinge", "commands": [
            import_cmd("imp", json!({ "bytes_base64": cube_hew(), "format": "hew" })),
        ] }),
    ));
    assert_eq!(app.doc.undo_depth(), 1);
    assert_eq!(app.status()["top"]["label"], json!("Bring in the hinge"));

    let mut app = self::app();
    let result = ok(&app.transact(vec![import_cmd(
        "imp",
        json!({ "bytes_base64": cube_hew(), "format": "hew" }),
    )]));
    assert_eq!(result["label"], json!(IMPORT));
    assert_eq!(app.status()["top"]["label"], json!(IMPORT));
}

#[test]
fn a_bare_import_is_labeled_like_any_other_edit() {
    let mut app = app();
    ok(&app.send(
        IMPORT,
        json!({ "bytes_base64": cube_hew(), "format": "hew" }),
    ));
    assert_eq!(app.doc.undo_depth(), 1);
    assert_eq!(app.status()["top"]["label"], json!(IMPORT));
}

#[test]
fn a_reuse_inside_a_transaction_adds_no_undo_entry() {
    let mut app = app();
    let params = json!({ "bytes_base64": cube_hew(), "format": "hew" });
    ok(&app.send(IMPORT, params.clone()));
    let result = ok(&app.transact(vec![import_cmd("imp", params)]));
    assert_eq!(result["results"][0]["reused"], json!(true));
    assert_eq!(app.doc.undo_depth(), 1);
}

// ----------------------------------------------- registry and rehearsal

#[test]
fn it_is_declared_a_model_mutation_served_by_the_host() {
    let d = REGISTRY.get(IMPORT).unwrap();
    assert!(matches!(d.class, CommandClass::ModelMutating), "class");
    assert!(matches!(d.served, Served::Host), "served");
    assert!(d.mutates_document);
}

#[test]
fn it_gains_no_lock_refusals_and_declares_what_it_can_answer() {
    let d = REGISTRY.get(IMPORT).unwrap();
    // Guard the lock-refusal rule against passing only because the class
    // was never changed.
    assert!(matches!(d.class, CommandClass::ModelMutating), "class");
    for name in ["locked_node", "newer_node"] {
        assert!(!d.refusals.iter().any(|r| *r == name), "{name}");
    }
    for name in ["import_too_large", "load_failed"] {
        assert!(d.refusals.iter().any(|r| *r == name), "{name}");
    }
}

#[test]
fn the_schema_offers_path_and_requires_neither_source() {
    let d = REGISTRY.get(IMPORT).unwrap();
    assert!(d.params_schema["properties"]["path"].is_object());
    let required = d.params_schema["required"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(!required.contains(&json!("bytes_base64")), "{required:?}");
    assert!(!required.contains(&json!("path")), "{required:?}");
}

#[test]
fn a_dry_run_still_refuses_it() {
    let mut app = app();
    let import = import_cmd(
        "imp",
        json!({ "bytes_base64": cube_hew(), "format": "hew" }),
    );
    let before = app.doc.save();
    let r = app.send(
        "hew.doc.transact",
        json!({ "dry_run": true, "commands": [import.clone()] }),
    );
    assert_eq!(refused_at(&r), ("dry_run_host_command".to_string(), 0));
    let r = app.send(
        "hew.doc.transact",
        json!({ "dry_run": true, "commands": [
            { "method": "hew.tag.create", "params": { "path": ["T"] } },
            import,
            place_cmd("p", json!({ "$ref": "imp#/definition" })),
        ] }),
    );
    assert_eq!(refused_at(&r), ("dry_run_host_command".to_string(), 1));
    assert_eq!(app.doc.save(), before);
}

// ------------------------------------------------- the envelope-wide cap

/// `mib` MiB of one byte value, as base64.
fn filler(mib: usize, byte: u8) -> String {
    b64(&vec![byte; mib * MIB])
}

fn stl(label: &str, bytes: &str) -> Value {
    import_cmd(label, json!({ "bytes_base64": bytes, "format": "stl" }))
}

#[test]
fn the_cap_covers_the_envelope_and_names_the_command_that_crosses_it() {
    let mut app = app();
    let before = app.doc.save();
    // The same bytes twice: the second would reuse the definition, but the
    // recorded frame holds both payloads, so both count.
    let big = filler(33, b'a');
    let r = app.transact(vec![stl("a", &big), stl("b", &big)]);
    assert_eq!(refused_at(&r), ("import_too_large".to_string(), 1));
    assert_eq!(app.doc.save(), before, "nothing landed");
    assert_eq!(app.doc.undo_depth(), 0);
    assert_eq!(app.host.calls, 1, "the crossing import never ran");
}

#[test]
fn the_cap_is_a_running_total() {
    let mut app = app();
    let r = app.transact(vec![
        stl("a", &filler(22, b'a')),
        stl("b", &filler(22, b'b')),
        stl("c", &filler(22, b'c')),
    ]);
    assert_eq!(refused_at(&r), ("import_too_large".to_string(), 2));
    assert!(app.doc.component_ids().is_empty());
}

/// 62 MiB of files is 82 MiB of base64: the total counts decoded bytes.
#[test]
fn imports_that_total_under_the_cap_all_land() {
    let mut app = app();
    ok(&app.transact(vec![
        stl("a", &filler(31, b'a')),
        stl("b", &filler(31, b'b')),
    ]));
    assert_eq!(app.doc.component_ids().len(), 2);
    assert_eq!(app.doc.undo_depth(), 1);
}

#[test]
fn images_count_toward_the_envelope_total() {
    let mut app = app();
    let r = app.transact(vec![
        stl("a", &filler(40, b'a')),
        import_cmd(
            "b",
            json!({ "bytes_base64": b64(b"<dae/>"), "format": "dae",
                    "images": { "a.png": { "bytes_base64": filler(30, b'i'), "format": "png" } } }),
        ),
    ]);
    assert_eq!(refused_at(&r), ("import_too_large".to_string(), 1));
    assert!(app.doc.component_ids().is_empty());
}

#[test]
fn the_total_starts_again_with_each_request() {
    let mut app = app();
    let a = filler(40, b'a');
    let b = filler(40, b'b');
    ok(&app.transact(vec![stl("a", &a)]));
    ok(&app.transact(vec![stl("b", &b)]));
    ok(&app.send(IMPORT, json!({ "bytes_base64": a, "format": "stl" })));
    ok(&app.send(IMPORT, json!({ "bytes_base64": b, "format": "stl" })));
}

// -------------------------------------------------------------------- path

fn restricted() -> Grant {
    let set: BTreeSet<Permission> = [Permission::ModelRead, Permission::ModelWrite]
        .into_iter()
        .collect();
    Grant::plugin("com.example.p", None, set)
}

fn path_refusal(pointer: &str, index: Option<u64>) -> Value {
    match index {
        Some(i) => json!({ "refusal": "path_not_granted", "index": i, "pointer": pointer }),
        None => json!({ "refusal": "path_not_granted", "method": IMPORT, "pointer": pointer }),
    }
}

#[test]
fn a_restricted_grant_may_not_name_a_path() {
    let mut app = App::with(restricted(), CubeHost::default());
    let params = json!({ "path": "/tmp/part.hew", "format": "hew" });
    let before = app.doc.save();

    let r = app.send(IMPORT, params.clone());
    assert_eq!(r["error"]["data"], path_refusal("/path", None), "{r}");

    let r = app.transact(vec![import_cmd("imp", params.clone())]);
    assert_eq!(r["error"]["data"], path_refusal("/path", Some(0)), "{r}");

    let r = app.transact(vec![
        json!({ "method": "hew.tag.create", "params": { "path": ["T"] } }),
        import_cmd("imp", params),
    ]);
    assert_eq!(r["error"]["data"], path_refusal("/path", Some(1)), "{r}");

    // A `$ref` standing at the parameter counts as setting it.
    let r = app.transact(vec![
        json!({ "method": "hew.tag.create", "as": "t", "params": { "path": ["T"] } }),
        import_cmd(
            "imp",
            json!({ "path": { "$ref": "t#/tag" }, "format": "hew" }),
        ),
    ]);
    assert_eq!(r["error"]["data"], path_refusal("/path", Some(1)), "{r}");

    assert_eq!(app.doc.save(), before);
}

/// A host with no filesystem of its own never reads a path: it answers as
/// the other host reads do. (Assumes the new `Host` method defaults to the
/// same "unsupported" refusal as `Host::read_texture`.)
#[test]
fn a_host_that_cannot_read_files_refuses_a_path() {
    let mut app = App::with(Grant::core(), NoHost);
    let r = app.send(IMPORT, json!({ "path": "/tmp/part.hew", "format": "hew" }));
    assert_eq!(refusal(&r), "host_capability_missing");
    assert!(app.doc.component_ids().is_empty());
}

#[test]
fn a_picture_by_path_is_refused_by_its_format_without_being_read() {
    let mut app = App::with(Grant::core(), NoHost);
    let r = app.send(IMPORT, json!({ "path": "/tmp/a.png", "format": "png" }));
    assert_eq!(refusal(&r), "unsupported_for_definition");
}

/// Exactly one of `path` and `bytes_base64`, and `images` only with the
/// bytes. The positive halves are in the `hew-cli` specs, which can read.
#[test]
fn the_two_sources_do_not_mix() {
    let mut app = app();
    let bytes = cube_hew();
    for params in [
        json!({ "path": "/tmp/part.hew", "bytes_base64": bytes, "format": "hew" }),
        json!({ "format": "hew" }),
        json!({ "path": "/tmp/part.dae", "format": "dae",
                "images": { "a.png": { "bytes_base64": "AAAA", "format": "png" } } }),
    ] {
        let r = app.send(IMPORT, params.clone());
        assert_eq!(refusal(&r), "invalid_params", "{}", short(&params));
    }
    assert_eq!(app.host.calls, 0);
    assert!(app.doc.component_ids().is_empty());
}
