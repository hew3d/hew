//! The refusals of the blend commands:
//!
//! - over every model, case and size under `corpus/curves/`, no refusal of
//!   the command, and none of the kernel's own answers to the same request
//!   (the commit, the largest size, both previews), names a limit of zero;
//! - a size of zero, or at or below the merge tolerance, is a parameter
//!   error, as a size that is not a number is;
//! - a fillet asked of an existing round's own rail refuses
//!   `edge_is_smooth`, at that round's size as at any other.
//!
//! The blend commands are Preview features, so the whole file is compiled
//! into a preview build only.
#![cfg(hew_preview)]

use api::commands::Ctx;
use api::{Connection, DispatchOutcome, Grant, NoHost, Request, RequestId, Response, codes};
use kernel::{
    BlendError, BlendProfile, BlendSpec, CornerStyle, Document, DocumentError, EdgeSmoothness,
    ObjectId, Plane, Point3, Vec3,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_2, PI};

mod common;
use common::*;

// ---------------------------------------------------------------- corpus

/// What is wrong with a refusal that names a limit, if anything.
fn zero_limit(e: &BlendError) -> Option<String> {
    match *e {
        BlendError::RadiusTooLarge { max, .. } if max <= 0.0 => Some(format!("{e:?}")),
        BlendError::ProfileTooWide { available, .. } if available <= 0.0 => Some(format!("{e:?}")),
        _ => None,
    }
}

/// The request a case's swept call makes of the kernel, as the command makes
/// it: the located edges, each expanded to the chain a pick on it takes.
fn spec_of(doc: &mut Document, method: &str, params: &Value, size: f64) -> (ObjectId, BlendSpec) {
    let grant = Grant::core();
    let mut host = NoHost;
    let mut tokens = BTreeMap::new();
    let locators = params["edges"].as_array().expect("a case locates edges");
    let (object, located) = {
        let mut imported = 0;
        let ctx = Ctx {
            doc,
            host: &mut host,
            face_tokens: &mut tokens,
            current_label: None,
            grant: &grant,
            imported_bytes: &mut imported,
        };
        match api::locate::resolve_edge_set(&ctx, locators) {
            Ok(found) => found,
            Err(_) => panic!("the case's locators do not resolve: {locators:?}"),
        }
    };
    let obj = doc.object(object).unwrap();
    let mut edges = Vec::new();
    for e in located {
        let chain = obj.picked_edge(e, true);
        for x in if chain.is_empty() { vec![e] } else { chain } {
            if !edges.contains(&x) {
                edges.push(x);
            }
        }
    }
    let theta = obj.edge_dihedral(edges[0]).unwrap_or(FRAC_PI_2);
    let profile = match method {
        "hew.solid.fillet" => BlendProfile::Round {
            radius: size,
            segments: api::geom::arc_segments(size, PI - theta),
        },
        "hew.solid.chamfer" => BlendProfile::Chamfer {
            setback_a: size,
            setback_b: size,
        },
        other => panic!("a corpus case calls {other}"),
    };
    let spec = BlendSpec {
        pick: None,
        edges,
        profile,
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    (object, spec)
}

/// The kernel's other public answers to a request the command refused.
fn kernel_answers(doc: &Document, o: ObjectId, spec: &BlendSpec, what: &str) -> Vec<String> {
    let mut out = Vec::new();
    match doc.object(o).unwrap().max_blend_size(spec) {
        Ok(l) if l.max <= 0.0 => out.push(format!("{what}: max_blend_size: {l:?}")),
        Ok(_) => {}
        Err(e) => out.extend(zero_limit(&e).map(|z| format!("{what}: max_blend_size: {z}"))),
    }
    for (name, preview) in [
        ("blend_preview", doc.blend_preview(o, spec)),
        ("blend_preview_typed", doc.blend_preview_typed(o, spec)),
    ] {
        match preview {
            Ok(p) => {
                if let Some(l) = p.clamped
                    && l.max <= 0.0
                {
                    out.push(format!("{what}: {name}: clamped to {l:?}"));
                }
            }
            Err(DocumentError::Blend(e)) => {
                out.extend(zero_limit(&e).map(|z| format!("{what}: {name}: {z}")))
            }
            Err(e) => panic!("{what}: {name}: {e:?}"),
        }
    }
    out
}

fn sweep_model(name: &str, model: &Model) -> (usize, Vec<String>) {
    let mut s = Session::build(model, name);
    let depth = s.doc.undo_depth();
    let labels = s.labels.clone();
    let mut refused = 0;
    let mut problems = Vec::new();
    for case in &model.cases {
        // Only the plain swept forms are reproduced against the kernel.
        let sweep = case.sweep.as_deref();
        let plain = case
            .params
            .as_object()
            .is_some_and(|p| p.len() == 1 && p.contains_key("edges"))
            && matches!(sweep, None | Some("radius" | "distance"));
        let key = if case.method == "hew.solid.chamfer" {
            "distance"
        } else {
            "radius"
        };
        let sweep = sweep.unwrap_or(key);
        for size_label in &case.sizes {
            let size = parse_length(size_label).expect("a size");
            let what = format!("{name}/{} at {size_label}", case.id);
            let ran = case
                .before
                .iter()
                .all(|f| matches!(s.frame(f), Called::Ok(_)));
            if ran {
                let mut params = substitute(&case.params, &s.labels).expect("params");
                params[sweep] = json!(size);
                if let Called::Refused(code, detail) = s.call(&case.method, params.clone()) {
                    refused += 1;
                    let named = match code.as_str() {
                        "radius_too_large" => detail["max"].as_f64(),
                        "profile_too_wide" => detail["available"].as_f64(),
                        _ => None,
                    };
                    if named.is_some_and(|m| m <= 0.0) {
                        problems.push(format!("{what}: {}: {code} {detail}", case.method));
                    }
                    if plain {
                        let (o, spec) = spec_of(&mut s.doc, &case.method, &params, size);
                        problems.extend(kernel_answers(&s.doc, o, &spec, &what));
                    }
                }
            }
            while s.doc.undo_depth() > depth {
                s.doc.undo().expect("undo");
            }
            s.labels = labels.clone();
        }
    }
    (refused, problems)
}

#[test]
fn no_refusal_over_the_corpus_names_a_limit_of_zero() {
    let mut files: Vec<_> = std::fs::read_dir(corpus_dir())
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    let models: Vec<(String, Model)> = files
        .into_iter()
        .map(|p| {
            let name = p.file_stem().unwrap().to_string_lossy().into_owned();
            let model = serde_json::from_str(&std::fs::read_to_string(&p).unwrap())
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            (name, model)
        })
        .collect();
    let results: Vec<(usize, Vec<String>)> = std::thread::scope(|scope| {
        let running: Vec<_> = models
            .iter()
            .map(|(name, model)| scope.spawn(move || sweep_model(name, model)))
            .collect();
        running
            .into_iter()
            .map(|t| t.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
            .collect()
    });
    let refused: usize = results.iter().map(|r| r.0).sum();
    let problems: Vec<String> = results.into_iter().flat_map(|r| r.1).collect();
    assert!(refused > 100, "only {refused} refusals were examined");
    assert!(
        problems.is_empty(),
        "{} answers name a limit of zero:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

// --------------------------------------------------------------- session

static CONN_REGISTRY: std::sync::LazyLock<api::Registry> =
    std::sync::LazyLock::new(api::Registry::protocol_1);

struct Api {
    doc: Document,
    conn: Connection,
    next: i64,
}

impl Api {
    fn on(doc: Document) -> Api {
        let mut api = Api {
            doc,
            conn: Connection::new(Grant::core(), "test"),
            next: 0,
        };
        for (method, params) in [
            ("hew.meta.hello", json!({ "protocol": 1 })),
            ("hew.doc.attach", json!({})),
        ] {
            let r = api.call(method, params);
            assert!(r.error.is_none(), "{method}: {:?}", r.error);
        }
        api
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
            .dispatch(&CONN_REGISTRY, &mut self.doc, &mut NoHost, request)
        {
            DispatchOutcome::Reply(r) => r,
            _ => panic!("{method} did not reply"),
        }
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        let r = self.call(method, params);
        assert!(r.error.is_none(), "{method} refused: {:?}", r.error);
        r.result.unwrap()
    }

    fn only_object(&mut self) -> (String, ObjectId) {
        let scene = self.ok("hew.query.scene", json!({}));
        let id = scene["tree"][0]["id"].as_str().unwrap().to_string();
        (id, self.doc.live_object_ids()[0])
    }
}

fn draw_square(doc: &mut Document, lo: f64, hi: f64, z: f64, height: f64) -> ObjectId {
    let plane =
        Plane::from_point_normal(Point3::new(0.0, 0.0, z), Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let s = doc.add_sketch(plane);
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let c = [(lo, lo), (hi, lo), (hi, hi), (lo, hi)];
        for i in 0..4 {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            sk.add_segment(Point3::new(a.0, a.1, z), Point3::new(b.0, b.1, z))
                .unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, height).unwrap().0
}

/// A 1 × 1 × 0.5 box.
fn a_box() -> Api {
    let mut doc = Document::new();
    draw_square(&mut doc, 0.0, 1.0, 0.0, 0.5);
    Api::on(doc)
}

fn top_edge(object: &str) -> Value {
    json!({ "object": object, "from": [0.0, 0.0, 0.5], "to": [1.0, 0.0, 0.5] })
}

// -------------------------------------------------- sizes that are not sizes

/// At and below the merge tolerance, zero and negatives included.
const NO_SIZE: [f64; 5] = [0.0, 1e-12, 5e-10, 1e-9, -0.01];

/// Every command and parameter that takes a blend's size, with `v` there.
fn sized_calls(object: &str, face: &Value, v: f64) -> Vec<(&'static str, &'static str, Value)> {
    let edges = json!([top_edge(object)]);
    vec![
        (
            "radius",
            "hew.solid.fillet",
            json!({ "edges": edges, "radius": v }),
        ),
        (
            "radius",
            "hew.solid.fillet",
            json!({ "edges": edges, "radius": v, "profile": "cove" }),
        ),
        (
            "width",
            "hew.solid.fillet",
            json!({ "edges": edges, "profile": "builtin:ogee", "width": v }),
        ),
        (
            "distance",
            "hew.solid.chamfer",
            json!({ "edges": edges, "distance": v }),
        ),
        (
            "distance",
            "hew.solid.chamfer",
            json!({ "edges": edges, "distances": [v, 0.05] }),
        ),
        (
            "distance",
            "hew.solid.chamfer",
            json!({ "edges": edges, "distances": [0.05, v] }),
        ),
        (
            "distance",
            "hew.solid.chamfer",
            json!({ "edges": edges, "distance": v, "angle": 0.5 }),
        ),
        (
            "radius",
            "hew.solid.resize_blend",
            json!({ "face": face, "radius": v }),
        ),
        (
            "distance",
            "hew.solid.resize_blend",
            json!({ "face": face, "distance": v }),
        ),
        (
            "distance",
            "hew.solid.resize_blend",
            json!({ "face": face, "distances": [0.05, v] }),
        ),
        (
            "width",
            "hew.solid.resize_blend",
            json!({ "face": face, "profile": "builtin:ogee", "width": v }),
        ),
    ]
}

/// A box with one top edge rounded, and a locator on a face of that round.
/// The other top edge, along y = 1, stays sharp.
fn a_box_with_a_round() -> (Api, String, Value) {
    let mut api = a_box();
    let (id, _) = api.only_object();
    api.ok(
        "hew.solid.fillet",
        json!({
            "edges": [{ "object": id, "from": [0.0, 1.0, 0.5], "to": [1.0, 1.0, 0.5] }],
            "radius": 0.1,
        }),
    );
    let q = api.ok("hew.query.faces", json!({ "object": id }));
    let facet = q["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f.get("blend").is_some())
        .expect("a blend face");
    let face = json!({ "object": id, "at": facet["centroid"] });
    (api, id, face)
}

#[test]
fn a_size_at_or_below_the_merge_tolerance_is_a_parameter_error() {
    let (mut api, id, face) = a_box_with_a_round();
    let hash = api.doc.state_hash();
    let mut problems = Vec::new();
    for v in NO_SIZE {
        for (name, method, params) in sized_calls(&id, &face, v) {
            let what = format!("{method} {params}");
            match api.call(method, params).error {
                None => problems.push(format!("{what}: succeeded")),
                Some(e) if e.code != codes::INVALID_PARAMS => {
                    problems.push(format!("{what}: {} {} {:?}", e.code, e.message, e.data))
                }
                Some(e) if !e.message.contains(name) => {
                    problems.push(format!("{what}: does not name {name}: {}", e.message))
                }
                Some(_) => {}
            }
            assert_eq!(api.doc.state_hash(), hash, "{what} changed the model");
        }
    }
    assert!(
        problems.is_empty(),
        "{} calls:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

#[test]
fn a_size_just_above_the_merge_tolerance_is_not_a_parameter_error() {
    let (mut api, id, face) = a_box_with_a_round();
    for (_, method, params) in sized_calls(&id, &face, 2e-9) {
        let what = format!("{method} {params}");
        let depth = api.doc.undo_depth();
        if let Some(e) = api.call(method, params).error {
            assert_ne!(e.code, codes::INVALID_PARAMS, "{what}: {}", e.message);
            let data = e.data.unwrap_or_default();
            for key in ["max", "available"] {
                assert!(
                    data["detail"][key].as_f64().is_none_or(|m| m > 0.0),
                    "{what}: {data}"
                );
            }
        }
        while api.doc.undo_depth() > depth {
            api.doc.undo().unwrap();
        }
    }
}

/// `hew.solid.resize_blend` with a chamfer's size and `key` too: a parameter
/// error that names `key`, and the model unchanged. The size alone still
/// resizes.
fn a_chamfer_size_refuses(key: &str, value: Value) {
    let (mut api, _, face) = a_box_with_a_round();
    let hash = api.doc.state_hash();
    for (size, v) in [
        ("distance", json!(0.05)),
        ("distances", json!([0.05, 0.08])),
    ] {
        let mut params = json!({ "face": face });
        params[size] = v;
        let alone = params.clone();
        params[key] = value.clone();
        let e = api
            .call("hew.solid.resize_blend", params)
            .error
            .unwrap_or_else(|| panic!("{key} beside {size} went through"));
        assert_eq!(e.code, codes::INVALID_PARAMS, "{key} beside {size}: {e:?}");
        assert!(
            e.message.contains(key),
            "{key} beside {size}: {}",
            e.message
        );
        assert_eq!(api.doc.state_hash(), hash, "{key} beside {size}");
        api.ok("hew.solid.resize_blend", alone);
        api.doc.undo().unwrap();
        assert_eq!(api.doc.state_hash(), hash, "{size} undone");
    }
}

#[test]
fn resizing_to_a_chamfer_refuses_a_profile() {
    a_chamfer_size_refuses("profile", json!("builtin:ogee"));
    a_chamfer_size_refuses("profile", json!("round"));
}

#[test]
fn resizing_to_a_chamfer_refuses_a_width() {
    a_chamfer_size_refuses("width", json!(0.1));
}

#[test]
fn resizing_to_a_chamfer_refuses_segments() {
    a_chamfer_size_refuses("segments", json!(6));
}

// ------------------------------------------------------- a round's own rail

/// The ends of every rail of the blends on `o`: a tangent edge with a blend
/// face on exactly one side.
fn rails(api: &Api, o: ObjectId) -> Vec<(Point3, Point3)> {
    let obj = api.doc.object(o).unwrap();
    obj.edges()
        .iter()
        .filter(|&(id, edge)| {
            let blend = |h: kernel::HalfEdgeId| {
                obj.faces()[obj.loops()[obj.half_edges()[h].loop_id].face]
                    .blend
                    .is_some()
            };
            obj.edge_smoothness(id) == EdgeSmoothness::Tangent
                && edge
                    .twin_half_edge
                    .is_some_and(|t| blend(t) != blend(edge.half_edge))
        })
        .map(|(id, _)| obj.edge_endpoints(id).unwrap())
        .collect()
}

/// Asks a fillet of each rail of the model `build` makes, whose round has
/// radius `r`, at sizes about it, with and without propagation.
fn each_rail_refuses_as_smooth(build: impl Fn() -> (Api, String, ObjectId), r: f64, count: usize) {
    let (api, _, o) = build();
    let found = rails(&api, o).len();
    assert!(found >= count, "{found} rails, wanted at least {count}");
    let mut problems = Vec::new();
    for k in 0..found {
        for size in [r, r + 4e-10, r * 0.5, r * 1.5] {
            for propagate in ["tangent", "none"] {
                let (mut api, id, o) = build();
                let (a, b) = rails(&api, o)[k];
                let (hash, depth) = (api.doc.state_hash(), api.doc.undo_depth());
                let reply = api.call(
                    "hew.solid.fillet",
                    json!({
                        "edges": [{ "object": id, "from": [a.x, a.y, a.z], "to": [b.x, b.y, b.z] }],
                        "radius": size,
                        "propagate": propagate,
                    }),
                );
                let what = format!("rail {k} at {size}, propagate {propagate}");
                match reply.error {
                    None => problems.push(format!("{what}: reports success")),
                    Some(e) => {
                        let code = e.data.unwrap_or_default()["refusal"].clone();
                        if code != "edge_is_smooth" {
                            problems.push(format!("{what}: {code}"));
                        }
                    }
                }
                if api.doc.state_hash() != hash || api.doc.undo_depth() != depth {
                    problems.push(format!("{what}: the model changed"));
                }
            }
        }
    }
    assert!(
        problems.is_empty(),
        "{} calls:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

#[test]
fn a_fillet_on_the_rail_of_a_box_edges_round_refuses_edge_is_smooth() {
    each_rail_refuses_as_smooth(
        || {
            let mut api = a_box();
            let (id, o) = api.only_object();
            api.ok(
                "hew.solid.fillet",
                json!({ "edges": [top_edge(&id)], "radius": 0.1 }),
            );
            (api, id, o)
        },
        0.1,
        2,
    );
}

/// The rails of a round closed about the foot of a boss, on its plate and on
/// its walls.
#[test]
fn a_fillet_on_the_rail_of_a_boss_bases_round_refuses_edge_is_smooth() {
    each_rail_refuses_as_smooth(
        || {
            let mut doc = Document::new();
            let plate = draw_square(&mut doc, -0.03, 0.03, 0.0, 0.004);
            let boss = draw_square(&mut doc, -0.01, 0.01, 0.002, 0.007);
            let o = doc
                .boolean(kernel::BooleanOp::Union, plate, boss)
                .unwrap()
                .0;
            let obj = doc.object(o).unwrap();
            let base: Vec<_> = obj
                .sharp_edges()
                .into_iter()
                .filter(|&e| {
                    let (p, q) = obj.edge_endpoints(e).unwrap();
                    [p, q]
                        .iter()
                        .all(|v| (v.z - 0.004).abs() < 1e-9 && v.x.abs() < 0.02 && v.y.abs() < 0.02)
                })
                .collect();
            assert_eq!(base.len(), 4);
            let spec = BlendSpec {
                pick: None,
                edges: base,
                profile: BlendProfile::Round {
                    radius: 0.001,
                    segments: 6,
                },
                primary: None,
                corners: CornerStyle::Default,
                stops: None,
                handles: Vec::new(),
            };
            doc.blend_edges(o, &spec).unwrap();
            let mut api = Api::on(doc);
            let (id, o) = api.only_object();
            (api, id, o)
        },
        0.001,
        8,
    );
}
