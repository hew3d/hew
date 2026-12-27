//! Target parameter names: `object` and `instance` commands also accept
//! `id`; `targets`, `nodes` and `objects` commands also accept `ids` and
//! `id`; `ids` commands also accept `id`; and six `id` commands also accept
//! `ids`, acting on each, all or nothing.
//!
//! Preview commands are exercised in a preview build only (`HEW_PREVIEW=1`).

use api::{
    Connection, DispatchOutcome, Grant, Host, IsolationEntry, Refusal, Request, RequestId,
    Response, SelectMode, SelectionEntry, SelectionState, codes,
};
use kernel::{Document, EntityRef, ImportNode, ImportScene, MeshRecipe, NodeId, Point3};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

static REGISTRY: std::sync::LazyLock<api::Registry> =
    std::sync::LazyLock::new(api::Registry::protocol_1);

/// The published inventory, preview commands included, in every build.
static REFERENCE: std::sync::LazyLock<api::Registry> =
    std::sync::LazyLock::new(api::Registry::reference);

/// The six `id` commands that also take `ids`.
const SIX: [&str; 6] = [
    "hew.entity.delete",
    "hew.entity.rename",
    "hew.tag.assign",
    "hew.material.paint",
    "hew.material.set_default",
    "hew.group.explode",
];

// ------------------------------------------------------------- test host

#[derive(Default)]
struct FakeHost {
    selection: SelectionState,
    isolation: Option<Vec<IsolationEntry>>,
    zooms: Vec<([f64; 3], [f64; 3])>,
}

impl Host for FakeHost {
    fn selection(&self) -> Result<SelectionState, Refusal> {
        Ok(self.selection.clone())
    }

    fn set_selection(
        &mut self,
        entries: Vec<SelectionEntry>,
        mode: SelectMode,
    ) -> Result<SelectionState, Refusal> {
        self.selection.entries = api::selection::merge(&self.selection.entries, &entries, mode);
        Ok(self.selection.clone())
    }

    fn hidden_changed(&mut self) -> Result<(), Refusal> {
        Ok(())
    }

    fn isolation(&self) -> Result<Option<Vec<IsolationEntry>>, Refusal> {
        Ok(self.isolation.clone())
    }

    fn isolate(&mut self, entries: Vec<IsolationEntry>) -> Result<(), Refusal> {
        self.isolation = Some(entries);
        Ok(())
    }

    fn clear_isolation(&mut self) -> Result<(), Refusal> {
        self.isolation = None;
        Ok(())
    }

    fn zoom_to(&mut self, min: Point3, max: Point3, _padding: f64) -> Result<(), Refusal> {
        self.zooms
            .push(([min.x, min.y, min.z], [max.x, max.y, max.z]));
        Ok(())
    }
}

// ----------------------------------------------------------------- session

struct Spec {
    conn: Connection,
    doc: Document,
    host: FakeHost,
    next: i64,
}

fn without_clock(mut v: Value) -> Value {
    match &mut v {
        Value::Object(map) => {
            map.remove("generation");
            map.remove("epoch");
            for (_, child) in map.iter_mut() {
                *child = without_clock(child.take());
            }
        }
        Value::Array(list) => {
            for child in list.iter_mut() {
                *child = without_clock(child.take());
            }
        }
        _ => {}
    }
    v
}

impl Spec {
    fn on(doc: Document) -> Spec {
        let mut s = Spec {
            conn: Connection::new(Grant::app(), "test").with_strict_refusals(),
            doc,
            host: FakeHost::default(),
            next: 0,
        };
        s.ok("hew.meta.hello", json!({ "protocol": 1 }));
        s.ok("hew.doc.attach", json!({}));
        s
    }

    fn fork(&self) -> Spec {
        Spec::on(self.doc.clone())
    }

    fn call(&mut self, method: &str, params: Value) -> Response {
        self.next += 1;
        let request = Request {
            document: None,
            jsonrpc: "2.0".to_string(),
            id: Some(RequestId::Number(self.next)),
            method: method.to_string(),
            params: Some(params),
        };
        let DispatchOutcome::Reply(r) =
            self.conn
                .dispatch(&REGISTRY, &mut self.doc, &mut self.host, request)
        else {
            panic!("{method} replies")
        };
        r
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        let r = self.call(method, params);
        assert!(r.error.is_none(), "{method} refused: {:?}", r.error);
        let v = r.result.expect("a result");
        let v = match v.get("results") {
            Some(results) => results[0].clone(),
            None => v,
        };
        without_clock(v)
    }

    fn a_box(&mut self, x: f64) -> String {
        self.ok(
            "hew.solid.extrude",
            json!({ "distance": 1.0, "outline": {
                "plane": { "origin": [0, 0, 0], "normal": [0, 0, 1] },
                "loops": [[[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0],
                           [x + 1.0, 1.0, 0.0], [x, 1.0, 0.0]]] } }),
        )["object_id"]
            .as_str()
            .expect("id")
            .to_string()
    }

    fn material(&mut self, name: &str, r: u8) -> String {
        self.ok(
            "hew.material.create",
            json!({ "name": name, "color": [r, 10, 10] }),
        )["material"]
            .as_str()
            .expect("material")
            .to_string()
    }

    fn resolve(&self, id: &str) -> Option<EntityRef> {
        api::IdResolver::new(&self.doc).resolve(id)
    }

    fn node(&self, id: &str) -> NodeId {
        match self.resolve(id) {
            Some(EntityRef::Object(o)) => NodeId::Object(o),
            Some(EntityRef::Group(g)) => NodeId::Group(g),
            Some(EntityRef::Instance(i)) => NodeId::Instance(i),
            other => panic!("{id} is no node: {other:?}"),
        }
    }

    fn live(&mut self, id: &str) -> bool {
        self.call("hew.query.entity", json!({ "id": id }))
            .error
            .is_none()
    }

    /// Everything one command could have changed.
    fn state(&mut self) -> (Value, Vec<u8>, String) {
        let scene = self.ok("hew.query.scene", json!({}));
        let host = format!(
            "{:?} {:?} {:?}",
            self.host.selection.entries, self.host.isolation, self.host.zooms
        );
        (scene, self.doc.save(), host)
    }
}

// ----------------------------------------------------------------- fixture

/// A document holding a box with no top face, x `x0..x0 + 1`, and a flat
/// pane.
fn open_box_document(x0: f64) -> Document {
    let p = |x: f64, y: f64, z: f64| Point3::new(x0 + x, y, z);
    let faces = [
        vec![0, 3, 2, 1],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ];
    let mut doc = Document::new();
    doc.ingest(
        ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots: vec![
                ImportNode::Mesh(MeshRecipe {
                    name: "Open".into(),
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
                    face_materials: vec![kernel::serialize::NO_MATERIAL; faces.len()],
                    face_uv_frames: vec![None; faces.len()],
                    face_holes: vec![Vec::new(); faces.len()],
                    faces: faces.into(),
                    base_material: kernel::serialize::NO_MATERIAL,
                    tags: Vec::new(),
                    extra: Default::default(),
                }),
                ImportNode::Mesh(MeshRecipe {
                    name: "Pane".into(),
                    positions: vec![
                        p(0.0, 30.0, 0.0),
                        p(1.0, 30.0, 0.0),
                        p(1.0, 31.0, 0.0),
                        p(0.0, 31.0, 0.0),
                    ],
                    faces: vec![vec![0, 1, 2, 3]],
                    face_materials: vec![kernel::serialize::NO_MATERIAL],
                    face_uv_frames: vec![None],
                    face_holes: vec![Vec::new()],
                    base_material: kernel::serialize::NO_MATERIAL,
                    tags: Vec::new(),
                    extra: Default::default(),
                }),
            ],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        },
        Vec::new(),
    )
    .expect("ingest");
    doc
}

struct Fixture {
    spec: Spec,
    /// Plain boxes.
    a: String,
    b: String,
    /// A box painted `oak`.
    painted: String,
    oak: String,
    pine: String,
    /// A box with a curved drawing on its plane and a circle curve.
    curve: String,
    region: String,
    group: String,
    grouped: [String; 2],
    instance: String,
    instance_2: String,
    locked: String,
    /// A box with no top face.
    open: String,
    /// A single flat face.
    pane: String,
    /// A smoothed box; empty outside a preview build.
    smoothed: String,
}

fn fixture() -> Fixture {
    let mut s = Spec::on(open_box_document(14.0));
    let [open, pane] = ["Open", "Pane"].map(|name| {
        let id = s
            .doc
            .visible_object_ids()
            .into_iter()
            .find(|&o| s.doc.object_name(o) == Some(name))
            .expect("imported");
        let o = EntityRef::Object(id);
        api::ids::public_id(&o, s.doc.sid_of(&o).expect("sid"))
    });
    let oak = s.material("Oak", 160);
    let pine = s.material("Pine", 200);
    let a = s.a_box(0.0);
    let b = s.a_box(2.0);
    let painted = s.a_box(4.0);
    s.ok(
        "hew.material.paint",
        json!({ "id": painted, "material": oak }),
    );
    let g1 = s.a_box(6.0);
    let g2 = s.a_box(8.0);
    let group = s.ok("hew.group.create", json!({ "members": [g1, g2] }))["group"]
        .as_str()
        .expect("group")
        .to_string();
    let member = s.a_box(10.0);
    let made = s.ok("hew.component.create", json!({ "members": [member] }));
    let instance = made["instance"].as_str().expect("instance").to_string();
    let instance_2 = s.ok(
        "hew.component.place",
        json!({ "component": made["component"] }),
    )["instance"]
        .as_str()
        .expect("instance")
        .to_string();
    let locked = s.a_box(12.0);
    s.ok("hew.entity.lock", json!({ "targets": [locked] }));
    let curve = s.ok(
        "hew.sketch.draw_circle",
        json!({ "plane": { "ground": true }, "center": [0, 10, 0], "radius": 1.0 }),
    )["curve_id"]
        .as_str()
        .expect("curve")
        .to_string();
    let region = s.ok(
        "hew.sketch.draw_rect",
        json!({ "plane": { "origin": [0, 0, 2], "normal": [0, 0, 1] },
                "corner_a": [2.25, 0.25, 2.0], "corner_b": [2.75, 0.75, 2.0] }),
    )["region_id"]
        .as_str()
        .expect("region")
        .to_string();
    let smoothed = if cfg!(hew_preview) {
        let x = s.a_box(16.0);
        s.ok("hew.object.smooth", json!({ "object": x, "level": 1 }));
        x
    } else {
        String::new()
    };
    Fixture {
        spec: s,
        a,
        b,
        painted,
        oak,
        pine,
        curve,
        region,
        group,
        grouped: [g1, g2],
        instance,
        instance_2,
        locked,
        open,
        pane,
        smoothed,
    }
}

impl Fixture {
    /// The sketch a region or curve id belongs to.
    fn sketch_of(&mut self, id: &str) -> String {
        let scene = self.spec.ok("hew.query.scene", json!({}));
        scene["sketches"]
            .as_array()
            .expect("sketches")
            .iter()
            .find(|k| k.to_string().contains(id))
            .unwrap_or_else(|| panic!("no sketch holds {id}: {scene}"))["id"]
            .as_str()
            .expect("id")
            .to_string()
    }
}

/// One command: its own parameter name, the thing it names, and the rest.
struct Case {
    method: &'static str,
    canonical: &'static str,
    target: String,
    rest: Value,
}

/// Whether a parameter name takes a list.
fn is_list(key: &str) -> bool {
    matches!(key, "ids" | "targets" | "nodes" | "objects")
}

fn alternates(case: &Case) -> Vec<&'static str> {
    match case.canonical {
        "object" | "instance" => vec!["id"],
        "targets" | "nodes" | "objects" => vec!["ids", "id"],
        "ids" => vec!["id"],
        "id" => vec!["ids"],
        other => panic!("{other}"),
    }
}

fn params(case: &Case, keys: &[&str]) -> Value {
    let mut p: Map<String, Value> = case.rest.as_object().expect("params").clone();
    for key in keys {
        let value = if is_list(key) {
            json!([case.target])
        } else {
            json!(case.target)
        };
        p.insert(key.to_string(), value);
    }
    Value::Object(p)
}

/// Every listed command this build serves.
fn cases(f: &mut Fixture) -> Vec<Case> {
    let case = |method, canonical, target: &str, rest| Case {
        method,
        canonical,
        target: target.to_string(),
        rest,
    };
    let sketch = f.sketch_of(&f.region.clone());
    let mut list = vec![
        // `object`
        case("hew.query.faces", "object", &f.a, json!({})),
        case(
            "hew.material.replace",
            "object",
            &f.painted,
            json!({ "from": f.oak, "to": f.pine }),
        ),
        case("hew.solid.cap", "object", &f.open, json!({})),
        case(
            "hew.solid.delete_faces",
            "object",
            &f.open,
            json!({ "faces": [{ "object": f.open, "at": [14.5, 0.5, 0.0] }] }),
        ),
        case("hew.solid.imprints", "object", &f.a, json!({})),
        case(
            "hew.solid.mark_surface",
            "object",
            &f.open,
            json!({ "accepted": true }),
        ),
        case("hew.solid.mend", "object", &f.open, json!({ "fill": [0] })),
        case(
            "hew.solid.slice",
            "object",
            &f.a,
            json!({ "plane": { "origin": [0, 0, 0.5], "normal": [0, 0, 1] } }),
        ),
        case(
            "hew.solid.thicken",
            "object",
            &f.pane,
            json!({ "distance": 0.05 }),
        ),
        // `instance`
        case("hew.component.explode", "instance", &f.instance, json!({})),
        case(
            "hew.component.flip_instance",
            "instance",
            &f.instance,
            json!({ "axis": "x" }),
        ),
        case(
            "hew.component.make_unique",
            "instance",
            &f.instance_2,
            json!({}),
        ),
        // `targets`, `objects`
        case("hew.entity.lock", "targets", &f.a, json!({})),
        case("hew.entity.unlock", "targets", &f.locked, json!({})),
        case("hew.doc.health", "objects", &f.open, json!({})),
        // `ids`
        case(
            "hew.entity.move",
            "ids",
            &f.a,
            json!({ "translation": [0, 0, 1] }),
        ),
        case(
            "hew.entity.rotate",
            "ids",
            &f.a,
            json!({ "pivot": [0, 0, 0], "axis": [0, 0, 1], "angle": 0.5 }),
        ),
        case(
            "hew.entity.flip",
            "ids",
            &f.a,
            json!({ "about": [0, 0, 0], "axis": "x" }),
        ),
        case(
            "hew.entity.scale",
            "ids",
            &f.a,
            json!({ "anchor": [0, 0, 0], "factors": [2, 2, 2] }),
        ),
        case(
            "hew.group.reparent",
            "ids",
            &f.a,
            json!({ "parent": f.group }),
        ),
        case("hew.selection.set", "ids", &f.a, json!({})),
        case("hew.view.hide", "ids", &f.a, json!({})),
        case("hew.view.show", "ids", &f.a, json!({})),
        case("hew.view.isolate", "ids", &f.a, json!({})),
        case("hew.view.zoom_to", "ids", &f.b, json!({})),
        // the six
        case("hew.entity.delete", "id", &f.a, json!({})),
        case("hew.entity.rename", "id", &f.a, json!({ "name": "Post" })),
        case("hew.tag.assign", "id", &f.a, json!({ "path": ["Frame"] })),
        case(
            "hew.material.paint",
            "id",
            &f.a,
            json!({ "material": f.pine }),
        ),
        case(
            "hew.material.set_default",
            "id",
            &f.a,
            json!({ "material": f.pine }),
        ),
        case("hew.group.explode", "id", &f.group, json!({})),
    ];
    if cfg!(hew_preview) {
        list.extend([
            case("hew.object.smooth", "object", &f.a, json!({ "level": 1 })),
            case("hew.solid.bake", "object", &f.smoothed, json!({})),
            case(
                "hew.solid.deform",
                "object",
                &f.a,
                json!({ "mode": "twist", "end": "+z", "angle": 0.5 }),
            ),
            case(
                "hew.solid.project",
                "object",
                &f.b,
                json!({ "sketch": sketch }),
            ),
            case(
                "hew.solid.remove_degenerate_faces",
                "object",
                &f.a,
                json!({}),
            ),
            case(
                "hew.solid.shell",
                "object",
                &f.a,
                json!({ "thickness": 0.1 }),
            ),
            case(
                "hew.solid.soften",
                "object",
                &f.a,
                json!({ "max_angle": 0.5 }),
            ),
            case(
                "hew.array.path",
                "nodes",
                &f.a,
                json!({ "path": { "curve": f.curve }, "count": 3 }),
            ),
        ]);
    }
    list
}

// ----------------------------------------------------------- the registry

/// The parameter a command's targets go by, from its schema, for the
/// commands this rule covers.
fn canonical_of(name: &str, properties: &Map<String, Value>) -> Option<&'static str> {
    if let Some(six) = SIX.contains(&name).then_some("id") {
        return Some(six);
    }
    ["object", "instance", "targets", "nodes", "objects", "ids"]
        .into_iter()
        .find(|k| properties.contains_key(*k))
}

/// Every command the rule covers is in the table above, lists the other
/// spellings in its schema, and requires none of them by the old name alone.
#[test]
fn the_registry_lists_every_spelling() {
    let mut f = fixture();
    let table: BTreeSet<(String, &str)> = cases(&mut f)
        .iter()
        .map(|c| (c.method.to_string(), c.canonical))
        .collect();
    let mut covered = BTreeSet::new();
    let mut missing = Vec::new();
    for command in REFERENCE.commands() {
        let Some(properties) = command.params_schema["properties"].as_object() else {
            continue;
        };
        let Some(canonical) = canonical_of(&command.name, properties) else {
            continue;
        };
        if cfg!(hew_preview) || REGISTRY.commands().any(|c| c.name == command.name) {
            covered.insert((command.name.clone(), canonical));
        }
        let case = Case {
            method: "",
            canonical,
            target: String::new(),
            rest: json!({}),
        };
        for alias in alternates(&case) {
            if !properties.contains_key(alias) {
                missing.push(format!("{}: {alias}", command.name));
            }
        }
        let required = command.params_schema["required"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if required.contains(&json!(canonical)) {
            missing.push(format!("{}: still requires {canonical}", command.name));
        }
    }
    assert_eq!(covered, table, "the table and the registry agree");
    assert!(missing.is_empty(), "{missing:#?}");
}

/// A response as data: the result, or the refusal.
fn outcome(r: Response) -> Value {
    match r.error {
        Some(e) => json!({ "code": e.code, "data": e.data }),
        None => without_clock(r.result.expect("result")),
    }
}

#[test]
fn every_spelling_gives_the_same_result() {
    let mut f = fixture();
    let mut failures = Vec::new();
    for case in cases(&mut f) {
        let mut base = f.spec.fork();
        let r = base.call(case.method, params(&case, &[case.canonical]));
        // The fixture itself: the old name succeeds. A clean box has no
        // degenerate face, so that repair refuses under every spelling.
        if r.error.is_some() && case.method != "hew.solid.remove_degenerate_faces" {
            failures.push(format!("{} fixture: {:?}", case.method, r.error));
            continue;
        }
        let want = (outcome(r), base.state());
        for alias in alternates(&case) {
            let mut s = f.spec.fork();
            let r = s.call(case.method, params(&case, &[alias]));
            let got = (outcome(r), s.state());
            if got != want {
                failures.push(format!(
                    "{} with {alias}: {} against {}",
                    case.method, got.0, want.0
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn two_spellings_in_one_call_are_invalid_params() {
    let mut f = fixture();
    let mut failures = Vec::new();
    for case in cases(&mut f) {
        let mut names = vec![case.canonical];
        names.extend(alternates(&case));
        for (i, first) in names.iter().enumerate() {
            for second in &names[i + 1..] {
                let mut s = f.spec.fork();
                let before = s.state();
                let r = s.call(case.method, params(&case, &[first, second]));
                let ok = r.error.as_ref().is_some_and(|e| {
                    e.code == codes::INVALID_PARAMS && !format!("{e:?}").contains("unknown field")
                });
                if !ok || s.state() != before {
                    failures.push(format!(
                        "{} with {first} and {second}: {:?}",
                        case.method, r.error
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// A member of a component reached by a path: `id` takes the same value as
/// `object`.
#[test]
fn slice_takes_an_occurrence_path_under_id() {
    let mut f = fixture();
    let entity = f
        .spec
        .ok("hew.query.entity", json!({ "id": f.instance.clone() }));
    let definition = entity["def"]
        .as_str()
        .or_else(|| entity["component"].as_str())
        .unwrap_or_else(|| panic!("a definition: {entity}"))
        .to_string();
    let member =
        f.spec.ok("hew.query.entity", json!({ "id": definition }))["member_objects"][0].clone();
    let path = json!({ "path": [f.instance, member] });
    let plane = json!({ "origin": [0, 0, 0.5], "normal": [0, 0, 1] });
    let want = f
        .spec
        .fork()
        .ok("hew.solid.slice", json!({ "object": path, "plane": plane }));
    let got = f
        .spec
        .fork()
        .ok("hew.solid.slice", json!({ "id": path, "plane": plane }));
    assert_eq!(got, want);
}

// --------------------------------------------------------------- six, lists

impl Spec {
    /// A list call that answers `{}` in one undo entry, byte-identically
    /// undone.
    fn list_ok(&mut self, method: &str, params: Value) {
        let before = self.doc.save();
        let depth = self.doc.undo_depth();
        assert_eq!(self.ok(method, params), json!({}), "{method}");
        assert_eq!(self.doc.undo_depth(), depth + 1, "{method}: one entry");
        self.doc.undo().expect("undo");
        assert!(self.doc.save() == before, "{method}: undo");
        self.doc.redo().expect("redo");
    }

    /// A refusal that leaves the document untouched.
    fn list_refused(&mut self, method: &str, params: Value) {
        let before = self.doc.save();
        let depth = self.doc.undo_depth();
        let r = self.call(method, params);
        let err = r.error.unwrap_or_else(|| panic!("{method} was accepted"));
        assert_eq!(err.code, codes::REFUSED, "{method}: {err:?}");
        assert!(self.doc.save() == before, "{method}: all or nothing");
        assert_eq!(self.doc.undo_depth(), depth, "{method}");
    }

    fn list_invalid(&mut self, method: &str, params: Value) {
        let before = self.doc.save();
        let r = self.call(method, params);
        let err = r.error.unwrap_or_else(|| panic!("{method} was accepted"));
        assert_eq!(err.code, codes::INVALID_PARAMS, "{method}: {err:?}");
        assert!(!format!("{err:?}").contains("unknown field"), "{err:?}");
        assert!(self.doc.save() == before, "{method}");
    }
}

#[test]
fn delete_with_ids_deletes_each_in_one_step_or_none() {
    let mut f = fixture();
    let ids = json!([f.a, f.b, f.instance]);
    f.spec.list_ok("hew.entity.delete", json!({ "ids": ids }));
    for id in [&f.a, &f.b, &f.instance] {
        assert!(!f.spec.live(id), "{id}");
    }
    let mut f = fixture();
    // An id that was never there, and one removed by an earlier call.
    f.spec.list_refused(
        "hew.entity.delete",
        json!({ "ids": [f.a, "obj_ffffffffffff", f.b] }),
    );
    f.spec
        .ok("hew.entity.delete", json!({ "id": f.painted.clone() }));
    f.spec
        .list_refused("hew.entity.delete", json!({ "ids": [f.a, f.painted] }));
}

#[test]
fn delete_with_ids_skips_what_the_list_already_removed() {
    let mut f = fixture();
    let [first, second] = f.grouped.clone();
    f.spec.list_ok(
        "hew.entity.delete",
        json!({ "ids": [f.group, first, second, f.a, f.a] }),
    );
    for id in [&f.group, &first, &second, &f.a] {
        assert!(!f.spec.live(id), "{id}");
    }
}

#[test]
fn explode_with_ids_explodes_each_group_once() {
    let mut f = fixture();
    let other = f
        .spec
        .ok("hew.group.create", json!({ "members": [f.a, f.b] }))["group"]
        .as_str()
        .expect("group")
        .to_string();
    let ids = json!([f.group, other, f.group]);
    f.spec.list_ok("hew.group.explode", json!({ "ids": ids }));
    assert!(f.spec.doc.group_ids().is_empty());

    let mut f = fixture();
    f.spec
        .list_refused("hew.group.explode", json!({ "ids": [f.group, f.a] }));
}

#[test]
fn rename_with_ids_renames_each_or_none() {
    let mut f = fixture();
    let ids = json!([f.a, f.group, f.instance, f.a]);
    f.spec
        .list_ok("hew.entity.rename", json!({ "ids": ids, "name": "Stud" }));
    for id in [&f.a, &f.group, &f.instance] {
        let entity = f.spec.ok("hew.query.entity", json!({ "id": id }));
        assert_eq!(entity["name"], "Stud", "{id}");
    }
    let sketch = f.sketch_of(&f.region.clone());
    f.spec.list_refused(
        "hew.entity.rename",
        json!({ "ids": [f.b, sketch], "name": "Stud" }),
    );
}

#[test]
fn assign_with_ids_tags_and_untags_each_or_none() {
    let mut f = fixture();
    let ids = json!([f.a, f.group, f.instance]);
    let path = vec!["Frame".to_string()];
    // Registering a tag takes no undo entry, so it is registered first for
    // the byte-identical undo.
    f.spec.ok("hew.tag.create", json!({ "path": path }));
    f.spec
        .list_ok("hew.tag.assign", json!({ "ids": ids, "path": path }));
    for id in [&f.a, &f.group, &f.instance] {
        let node = f.spec.node(id);
        assert_eq!(
            f.spec.doc.node_tags(node),
            std::slice::from_ref(&path),
            "{id}"
        );
    }
    f.spec.list_ok(
        "hew.tag.assign",
        json!({ "ids": ids, "path": path, "remove": true }),
    );
    for id in [&f.a, &f.group, &f.instance] {
        let node = f.spec.node(id);
        assert!(f.spec.doc.node_tags(node).is_empty(), "{id}");
    }
    // A tag the document has not seen: a refused list registers nothing.
    f.spec.list_refused(
        "hew.tag.assign",
        json!({ "ids": [f.a, "obj_ffffffffffff"], "path": ["Loose"] }),
    );
    // An accepted list registers it, in one entry that untags every node.
    let depth = f.spec.doc.undo_depth();
    f.spec
        .ok("hew.tag.assign", json!({ "ids": ids, "path": ["Loose"] }));
    assert_eq!(f.spec.doc.undo_depth(), depth + 1);
    f.spec.doc.undo().expect("undo");
    for id in [&f.a, &f.group, &f.instance] {
        let node = f.spec.node(id);
        assert!(f.spec.doc.node_tags(node).is_empty(), "{id}");
    }
    assert!(f.spec.doc.tag_meta().any(|(tag, _)| *tag == ["Loose"]));
}

#[test]
fn paint_and_set_default_with_ids_reach_each_or_none() {
    for method in ["hew.material.paint", "hew.material.set_default"] {
        let mut f = fixture();
        f.spec.list_ok(
            method,
            json!({ "ids": [f.a, f.b, f.a], "material": f.pine }),
        );
        for id in [&f.a, &f.b] {
            let entity = f.spec.ok("hew.query.entity", json!({ "id": id }));
            assert_eq!(entity["material_default"], json!(f.pine), "{method} {id}");
        }
        f.spec.list_refused(
            method,
            json!({ "ids": [f.painted, f.group], "material": f.pine }),
        );
    }
}

#[test]
fn paint_takes_ids_or_a_face_not_both() {
    let mut f = fixture();
    f.spec.list_invalid(
        "hew.material.paint",
        json!({ "ids": [f.a], "face": { "object": f.a, "at": [0.5, 0.5, 1.0] },
                "material": f.pine }),
    );
}

#[test]
fn an_empty_list_is_invalid_params() {
    let mut f = fixture();
    for (method, rest) in [
        ("hew.entity.delete", json!({})),
        ("hew.entity.rename", json!({ "name": "x" })),
        ("hew.tag.assign", json!({ "path": ["Frame"] })),
        ("hew.material.paint", json!({ "material": f.pine })),
        ("hew.material.set_default", json!({ "material": f.pine })),
        ("hew.group.explode", json!({})),
    ] {
        let mut p = rest;
        p["ids"] = json!([]);
        f.spec.list_invalid(method, p);
    }
}

#[test]
fn ids_takes_references_to_earlier_commands() {
    let mut f = fixture();
    let outline = |x: f64| {
        json!({ "distance": 1.0, "outline": {
            "plane": { "origin": [0, 0, 0], "normal": [0, 0, 1] },
            "loops": [[[x, 20.0, 0.0], [x + 1.0, 20.0, 0.0], [x + 1.0, 21.0, 0.0]]] } })
    };
    let r = f.spec.call(
        "hew.doc.transact",
        json!({ "commands": [
            { "method": "hew.solid.extrude", "as": "p", "params": outline(0.0) },
            { "method": "hew.solid.extrude", "as": "q", "params": outline(2.0) },
            { "method": "hew.entity.rename", "params": {
                "ids": [{ "$ref": "p#/object_id" }, { "$ref": "q#/object_id" }],
                "name": "Wedge" } }
        ] }),
    );
    assert!(r.error.is_none(), "{:?}", r.error);
}

impl Fixture {
    /// The first edge id of a sketch.
    fn edge_of(&mut self, sketch: &str) -> String {
        self.spec.ok("hew.query.entity", json!({ "id": sketch }))["edges"][0]["id"]
            .as_str()
            .expect("an edge")
            .to_string()
    }

    /// A drawing on the top face of box `a` that leaves the face whole, so
    /// the box owns it.
    fn drawing_on_a(&mut self) -> String {
        let a = self.a.clone();
        self.spec.ok(
            "hew.sketch.draw_rect",
            json!({ "plane": { "face": { "object": a, "at": [0.5, 0.5, 1.0] } },
                    "detached": true,
                    "corner_a": [0.25, 0.25, 1.0], "corner_b": [0.75, 0.75, 1.0] }),
        )["sketch"]
            .as_str()
            .expect("sketch")
            .to_string()
    }
}

#[test]
fn delete_with_ids_skips_drawings_and_edges_already_removed() {
    // A sketch, then one of its edges.
    let mut f = fixture();
    let sketch = f.sketch_of(&f.region.clone());
    let edge = f.edge_of(&sketch);
    f.spec
        .list_ok("hew.entity.delete", json!({ "ids": [sketch, edge] }));
    assert!(!f.spec.live(&sketch));

    // An object, then the drawing on it.
    let mut f = fixture();
    let drawing = f.drawing_on_a();
    let edge = f.edge_of(&drawing);
    f.spec
        .list_ok("hew.entity.delete", json!({ "ids": [f.a, drawing, edge] }));
    assert!(!f.spec.live(&drawing));

    // A group, then the drawing it holds.
    let mut f = fixture();
    let sketch = f.sketch_of(&f.region.clone());
    let edge = f.edge_of(&sketch);
    let (Some(EntityRef::Sketch(s)), NodeId::Group(g)) =
        (f.spec.resolve(&sketch), f.spec.node(&f.group))
    else {
        panic!("a sketch and a group");
    };
    f.spec.doc.set_sketch_group(s, Some(g)).expect("held");
    f.spec.list_ok(
        "hew.entity.delete",
        json!({ "ids": [f.group, sketch, edge] }),
    );
    assert!(!f.spec.live(&sketch));
}

#[test]
fn delete_with_ids_still_refuses_what_an_earlier_call_removed() {
    let mut f = fixture();
    let sketch = f.sketch_of(&f.region.clone());
    let edge = f.edge_of(&sketch);
    f.spec
        .ok("hew.entity.delete", json!({ "id": sketch.clone() }));
    for gone in [&sketch, &edge] {
        f.spec
            .list_refused("hew.entity.delete", json!({ "ids": [f.a, gone] }));
    }
}

/// A `null` target or face is one the call did not give, as it was before the
/// `ids` spelling.
#[test]
fn paint_reads_a_null_target_as_absent() {
    let mut f = fixture();
    let face = json!({ "object": f.a, "at": [0.5, 0.5, 1.0] });
    for params in [
        json!({ "id": f.a, "face": null, "material": f.pine }),
        json!({ "ids": [f.a], "face": null, "material": f.pine }),
        json!({ "id": f.a, "ids": null, "material": f.pine }),
        json!({ "id": null, "face": face, "material": f.pine }),
        json!({ "ids": null, "face": face, "material": f.pine }),
    ] {
        f.spec.fork().list_ok("hew.material.paint", params.clone());
    }
    f.spec.list_invalid(
        "hew.material.paint",
        json!({ "id": null, "face": null, "material": f.pine }),
    );
}
