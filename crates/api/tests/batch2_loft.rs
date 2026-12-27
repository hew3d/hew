//! `hew.solid.loft` with outline profiles, `consume` and `kept`. Loft is a
//! preview feature, so this runs in preview builds.
#![cfg(hew_preview)]

use api::{Connection, DispatchOutcome, Grant, NoHost, Request, RequestId, Response, codes};
use kernel::{Document, NodeId};
use serde_json::{Value, json};

static REGISTRY: std::sync::LazyLock<api::Registry> =
    std::sync::LazyLock::new(api::Registry::protocol_1);

const LOFT: &str = "hew.solid.loft";

struct Spec {
    conn: Connection,
    doc: Document,
    next: i64,
}

impl Spec {
    fn new() -> Spec {
        let mut s = Spec {
            conn: Connection::new(Grant::core(), "test").with_strict_refusals(),
            doc: Document::new(),
            next: 0,
        };
        s.ok("hew.meta.hello", json!({ "protocol": 1 }));
        s.ok("hew.doc.attach", json!({}));
        s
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
        match self
            .conn
            .dispatch(&REGISTRY, &mut self.doc, &mut NoHost, request)
        {
            DispatchOutcome::Reply(r) | DispatchOutcome::DryRun(r) => r,
            other => panic!("{method}: {other:?}"),
        }
    }

    /// The command's own result, inside its envelope when it has one.
    fn ok(&mut self, method: &str, params: Value) -> Value {
        let r = self.call(method, params);
        assert!(r.error.is_none(), "{method} refused: {:?}", r.error);
        let v = r.result.expect("a result");
        match v.get("results") {
            Some(results) => results[0].clone(),
            None => v,
        }
    }

    /// Lofts as one undo entry whose undo and redo are byte-identical.
    fn loft(&mut self, params: Value) -> Value {
        let before = self.doc.save();
        let depth = self.doc.undo_depth();
        let result = self.ok(LOFT, params);
        assert_eq!(self.doc.undo_depth(), depth + 1, "one undo entry");
        let after = self.doc.save();
        self.doc.undo().expect("undo");
        assert_eq!(self.doc.save(), before);
        self.doc.redo().expect("redo");
        assert_eq!(self.doc.save(), after);
        result
    }

    /// Invalid params whose text contains `needle`, the document untouched.
    fn invalid(&mut self, params: Value, needle: &str) {
        let before = self.doc.save();
        let r = self.call(LOFT, params.clone());
        let err = r.error.unwrap_or_else(|| panic!("accepted: {params}"));
        assert_eq!(err.code, codes::INVALID_PARAMS, "{err:?}");
        let text = format!("{err:?}");
        assert!(text.contains(needle), "{text} says nothing of {needle:?}");
        assert_eq!(self.doc.save(), before, "nothing changed");
    }

    /// Draws a 1 by 1 rectangle at height `z` and answers its region.
    fn rect(&mut self, z: f64) -> String {
        self.square(z, 0.0, 1.0)
    }

    /// Draws the square from (`lo`, `lo`) to (`hi`, `hi`) at height `z`.
    fn square(&mut self, z: f64, lo: f64, hi: f64) -> String {
        let made = self.ok(
            "hew.sketch.draw_rect",
            json!({ "plane": { "origin": [0, 0, z], "normal": [0, 0, 1] },
                    "corner_a": [lo, lo, z], "corner_b": [hi, hi, z] }),
        );
        made["region_id"].as_str().expect("a region").to_string()
    }

    fn volume(&mut self, result: &Value) -> f64 {
        let measured = self.ok(
            "hew.compute.measure",
            json!({ "solid": { "id": result["object_id"] } }),
        );
        measured["volume"].as_f64().expect("a volume")
    }
}

/// A 1 by 1 square outline at height `z`.
fn outline(z: f64) -> Value {
    json!({ "outline": { "plane": { "origin": [0, 0, z], "normal": [0, 0, 1] },
                         "loops": [[[0, 0, z], [1, 0, z], [1, 1, z], [0, 1, z]]] } })
}

fn keys(result: &Value) -> Vec<&str> {
    result
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect()
}

// ---------------------------------------------------------------- outlines

#[test]
fn outline_rings_loft_into_one_solid_and_leave_no_sketch() {
    let mut s = Spec::new();
    let rings: Vec<Value> = (0..5).map(|k| outline(f64::from(k))).collect();
    let made = s.loft(json!({ "profiles": rings, "stations": 1 }));
    assert_eq!(keys(&made), ["object_id"]);
    assert!((s.volume(&made) - 4.0).abs() < 1e-9);
    assert_eq!(s.doc.visible_object_ids().len(), 1);
    assert!(s.doc.sketch_ids().is_empty());
}

#[test]
fn outline_region_and_face_profiles_mix() {
    let mut s = Spec::new();
    let base = s.rect(0.0);
    let block = s.ok(
        "hew.solid.extrude",
        json!({ "region": base, "distance": 1.0 }),
    );
    let region = s.rect(3.0);
    let made = s.loft(json!({
        "profiles": [
            { "face": { "object": block["object_id"], "at": [0.5, 0.5, 1.0] } },
            outline(2.0),
            region,
        ],
        "stations": 1,
    }));
    assert!((s.volume(&made) - 2.0).abs() < 1e-9);
}

#[test]
fn an_outline_tapers_to_an_apex() {
    let mut s = Spec::new();
    let made = s.loft(json!({ "profiles": [outline(0.0)], "apex": [0.5, 0.5, 3] }));
    assert!((s.volume(&made) - 1.0).abs() < 1e-9);
}

#[test]
fn outline_winding_does_not_matter() {
    let mut s = Spec::new();
    let mut turned = outline(1.0);
    turned["outline"]["loops"][0]
        .as_array_mut()
        .unwrap()
        .reverse();
    let made = s.loft(json!({ "profiles": [outline(0.0), turned] }));
    assert!((s.volume(&made) - 1.0).abs() < 1e-9);
}

#[test]
fn a_bad_outline_is_invalid() {
    let mut s = Spec::new();
    let with = |change: &dyn Fn(&mut Value)| {
        let mut bad = outline(1.0);
        change(&mut bad);
        json!({ "profiles": [outline(0.0), bad] })
    };
    s.invalid(
        with(&|o| {
            let hole = json!([[0.2, 0.2, 1], [0.8, 0.2, 1], [0.8, 0.8, 1]]);
            o["outline"]["loops"].as_array_mut().unwrap().push(hole);
        }),
        "exactly one loop",
    );
    s.invalid(
        with(&|o| o["outline"]["loops"] = json!([])),
        "at least the outer loop",
    );
    s.invalid(
        with(&|o| o["outline"]["loops"][0][2] = json!([1, 1, 1.5])),
        "off the plane",
    );
    s.invalid(
        with(&|o| o["outline"]["loops"] = json!([[[0, 0, 1], [1, 1, 1], [1, 0, 1], [0, 1, 1]]])),
        "cross or touch",
    );
    s.invalid(with(&|o| o["face"] = json!({})), "sibling");
    s.invalid(json!({ "profiles": [{}, outline(0.0)] }), "outline");
}

// ----------------------------------------------------------------- consume

#[test]
fn consume_uses_up_the_drawn_outlines() {
    let mut s = Spec::new();
    let regions: Vec<String> = (0..3).map(|k| s.rect(f64::from(k))).collect();
    let made = s.loft(json!({ "profiles": regions, "consume": true }));
    assert_eq!(made["kept"], json!([]));
    assert_eq!(keys(&made), ["kept", "object_id"]);
    assert!(s.doc.sketch_ids().is_empty());
    s.doc.undo().expect("undo");
    assert_eq!(s.doc.sketch_ids().len(), 3);
}

#[test]
fn without_consume_the_outlines_stay_and_nothing_says_kept() {
    for params in [json!({}), json!({ "consume": false })] {
        let mut s = Spec::new();
        let mut params = params;
        params["profiles"] = json!([s.rect(0.0), s.rect(1.0)]);
        let made = s.loft(params);
        assert_eq!(keys(&made), ["object_id"]);
        assert_eq!(s.doc.sketch_ids().len(), 2);
    }
}

#[test]
fn consume_with_only_outlines_answers_an_empty_kept() {
    let mut s = Spec::new();
    let made = s.loft(json!({ "profiles": [outline(0.0), outline(1.0)], "consume": true }));
    assert_eq!(made["kept"], json!([]));
}

#[test]
fn kept_names_the_profile_a_lock_holds() {
    let mut s = Spec::new();
    let base = s.rect(0.0);
    s.ok(
        "hew.solid.extrude",
        json!({ "region": base, "distance": 1.0 }),
    );
    let block = s.doc.visible_object_ids()[0];
    let top = s.square(1.0, 0.2, 0.8);
    let sketch = s.doc.sketch_ids()[0];
    s.doc
        .set_sketch_object_owner(sketch, Some(block))
        .expect("the box owns the drawing on its top");
    s.doc
        .set_nodes_locked(&[NodeId::Object(block)], true)
        .expect("lock");
    let high = s.rect(2.0);
    let made = s.loft(json!({ "profiles": [high, top], "consume": true }));
    assert_eq!(made["kept"], json!([1]));
    assert_eq!(s.doc.sketch_ids(), vec![sketch]);
}

#[test]
fn a_consumed_region_is_gone_for_the_next_command() {
    let mut s = Spec::new();
    let (a, b) = (s.rect(0.0), s.rect(1.0));
    s.loft(json!({ "profiles": [a, b], "consume": true }));
    let r = s.call(LOFT, json!({ "profiles": [a, outline(4.0)] }));
    assert_eq!(
        r.error.expect("refused").data.expect("data")["refusal"],
        "unknown_sketch"
    );
}

#[test]
fn a_rehearsal_reports_kept_and_changes_nothing() {
    let mut s = Spec::new();
    let regions = [s.rect(0.0), s.rect(1.0)];
    let before = s.doc.save();
    let made = s.ok(
        "hew.doc.transact",
        json!({ "dry_run": true, "commands": [
            { "method": LOFT, "params": { "profiles": regions, "consume": true } }
        ] }),
    );
    assert_eq!(made["kept"], json!([]));
    assert_eq!(s.doc.save(), before);
}
