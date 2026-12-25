//! The single-edge table: what Fillet and Chamfer do on every sharp edge of
//! every model under `corpus/curves/`, taken the ways a user takes edges one
//! at a time, in the style of the curves scoreboard (`curves_scoreboard.rs`).
//!
//! The rows are:
//!
//! - every sharp edge of every model, alone, with the default propagation
//!   (`tangent`) and with `none`, as a round and as a chamfer, at 0.2, 0.5
//!   and 1 mm;
//! - on the boxes and bosses ([`PAIR_MODELS`]), every ordered pair of sharp
//!   edges that share a vertex, the second applied to the result of the
//!   first, as rounds and as chamfers, with both propagations, at (1, 1),
//!   (1, 0.5) and (0.5, 1) mm;
//! - for every scoreboard case and size that refuses with
//!   `unsupported_vertex` (read from `SCOREBOARD.tsv`), each edge of the
//!   case alone, with `propagate: "none"`, at that size.
//!
//! Each row ends one of these ways:
//!
//! - `built`: a valid, watertight solid that passed the scoreboard's checks;
//! - `wrong:<what>`: a result that fails a check, a panic, an undo that did
//!   not restore the model, or a refusal that contradicts itself (a limit of
//!   zero, or one above the size refused);
//! - `refused:<code>:<limited_by>`: refused (`-` where the code names no
//!   limiting feature);
//! - pairs only: `first_refused:<code>:<limited_by>` (the first edge alone
//!   was refused), `covered_by_first` (the first pick already took the
//!   second edge) and `second_edge_gone` (no sharp edge is left where the
//!   second edge was clicked).
//!
//! Every edge is run; none is sampled. Two rows whose picks expand to the
//! same ordered chain make the same kernel call, so that call is made once
//! and answers both.
//!
//! The table is `corpus/curves/SINGLE_EDGE.tsv`. This test fails when a
//! fresh run differs from it; `scripts/single-edge-table.sh` rewrites it.
//! `SINGLE_EDGE_DETAIL=<file>` also writes every row with the refusal's
//! detail and the time its call took, for reading the refusals.
//!
//! The blend commands are Preview features, so the whole file is compiled
//! into a preview build only.
#![cfg(hew_preview)]

use kernel::{EntityRef, ObjectId, Point3, WatertightState};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

mod common;
use common::edge_reading::check_edge_classes;
use common::*;

/// The boxes and bosses of the corpus: the models whose edge pairs are run.
const PAIR_MODELS: [&str; 4] = ["box", "faceted-plinth-seam", "slotted-box", "square-boss"];

const SINGLE_SIZES: [&str; 3] = ["0.2mm", "0.5mm", "1mm"];
const PAIR_SIZES: [(&str, &str); 3] = [("1mm", "1mm"), ("1mm", "0.5mm"), ("0.5mm", "1mm")];

// ----------------------------------------------------------------- picks

/// An edge by where it is: its two ends, the lesser first. Edge ids mean
/// nothing from one build of a model to the next.
#[derive(Clone, Copy)]
struct Seg {
    a: Point3,
    b: Point3,
}

fn order(p: Point3, q: Point3) -> std::cmp::Ordering {
    // Rounded to a nanometer first, so noise below it cannot reorder rows.
    let r = |v: f64| (v * 1e9).round();
    r(p.x)
        .total_cmp(&r(q.x))
        .then(r(p.y).total_cmp(&r(q.y)))
        .then(r(p.z).total_cmp(&r(q.z)))
}

impl Seg {
    fn new(p: Point3, q: Point3) -> Seg {
        if order(p, q).is_le() {
            Seg { a: p, b: q }
        } else {
            Seg { a: q, b: p }
        }
    }

    fn of(obj: &kernel::topo::Object, e: kernel::ids::EdgeId) -> Seg {
        let (p, q) = obj.edge_endpoints(e).expect("a live edge");
        Seg::new(p, q)
    }

    fn compare(&self, o: &Seg) -> std::cmp::Ordering {
        order(self.a, o.a).then(order(self.b, o.b))
    }

    fn mid(&self) -> Point3 {
        self.a + (self.b - self.a) * 0.5
    }

    /// The ends in millimeters, to a tenth of a micrometer.
    fn name(&self) -> String {
        let c = |v: f64| {
            let s = format!("{:.4}", v * 1e3);
            let s = s.trim_end_matches('0').trim_end_matches('.');
            if s == "-0" {
                "0".to_string()
            } else {
                s.to_string()
            }
        };
        let p = |p: Point3| format!("({},{},{})", c(p.x), c(p.y), c(p.z));
        format!("{}-{}", p(self.a), p(self.b))
    }

    fn shares_an_end(&self, o: &Seg) -> bool {
        [self.a, self.b]
            .iter()
            .any(|&p| [o.a, o.b].iter().any(|&q| (p - q).length() <= 1e-9))
    }

    fn same(&self, o: &Seg) -> bool {
        self.compare(o).is_eq()
    }
}

fn xyz(p: Point3) -> Value {
    json!([p.x, p.y, p.z])
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Profile {
    Round,
    Chamfer,
}

impl Profile {
    fn name(self) -> &'static str {
        match self {
            Profile::Round => "round",
            Profile::Chamfer => "chamfer",
        }
    }
    fn method(self) -> &'static str {
        match self {
            Profile::Round => "hew.solid.fillet",
            Profile::Chamfer => "hew.solid.chamfer",
        }
    }
    fn sweep(self) -> &'static str {
        match self {
            Profile::Round => "radius",
            Profile::Chamfer => "distance",
        }
    }
}

fn propagation(propagate: bool) -> &'static str {
    if propagate { "tangent" } else { "none" }
}

/// The blend call on one object of a built model.
#[derive(Clone)]
struct Call {
    method: String,
    /// The call's parameters but for the edges and the swept size.
    params: Value,
    sweep: String,
    size: f64,
}

impl Call {
    fn plain(profile: Profile, propagate: bool, size: f64) -> Call {
        let mut params = serde_json::Map::new();
        // The default is left unsaid, as the tool and a plain script do.
        if !propagate {
            params.insert("propagate".into(), json!("none"));
        }
        Call {
            method: profile.method().into(),
            params: Value::Object(params),
            sweep: profile.sweep().into(),
            size,
        }
    }
}

/// What one run does to a freshly built model.
#[derive(Clone)]
enum Job {
    Single {
        object: usize,
        edge: Seg,
        call: Call,
    },
    Pair {
        object: usize,
        first: Seg,
        second: Seg,
        calls: [Call; 2],
    },
    /// One edge of a scoreboard case, after the case's earlier calls.
    CaseEdge { case: usize, edge: Seg, call: Call },
}

/// One line of the table: what was asked, and the job that answers it.
struct Line {
    model: usize,
    picked: String,
    propagation: &'static str,
    profile: String,
    size: String,
    /// What sort of edge was picked and how far the pick grew, for the
    /// detail file.
    kind: String,
    job: usize,
}

struct Plan {
    jobs: Vec<(usize, Job)>,
    lines: Vec<Line>,
    memo: BTreeMap<String, usize>,
}

impl Plan {
    /// The job for `key`, made by `job` if no row has asked for it yet.
    fn job(&mut self, model: usize, key: String, job: impl FnOnce() -> Job) -> usize {
        let jobs = &mut self.jobs;
        *self
            .memo
            .entry(format!("{model}|{key}"))
            .or_insert_with(|| {
                jobs.push((model, job()));
                jobs.len() - 1
            })
    }
}

/// The ids of a built model's objects, in the document's own order.
fn objects(s: &Session) -> Vec<ObjectId> {
    s.doc.live_object_ids()
}

fn public(s: &Session, id: ObjectId) -> String {
    let entity = EntityRef::Object(id);
    let sid = s
        .doc
        .sid_of(&entity)
        .expect("a live object has a stable id");
    api::ids::public_id(&entity, sid)
}

/// The ordered chain a click on `e` picks, as `hew.solid.fillet` expands it.
fn picked(obj: &kernel::topo::Object, e: kernel::ids::EdgeId, propagate: bool) -> Vec<Seg> {
    let chain = obj.picked_edge(e, propagate);
    let chain = if chain.is_empty() { vec![e] } else { chain };
    chain.into_iter().map(|e| Seg::of(obj, e)).collect()
}

fn chain_key(chain: &[Seg]) -> String {
    chain.iter().map(Seg::name).collect::<Vec<_>>().join(";")
}

fn sharp(obj: &kernel::topo::Object) -> Vec<(Seg, kernel::ids::EdgeId)> {
    let mut out: Vec<_> = obj
        .sharp_edges()
        .into_iter()
        .map(|e| (Seg::of(obj, e), e))
        .collect();
    out.sort_by(|a, b| a.0.compare(&b.0));
    for w in out.windows(2) {
        assert!(!w[0].0.same(&w[1].0), "two edges at {}", w[0].0.name());
    }
    out
}

/// Which way an edge turns and runs: `concave level`, `convex upright`.
fn kind_of(obj: &kernel::topo::Object, e: kernel::ids::EdgeId) -> String {
    let turn = match obj.edge_convexity(e) {
        Some(kernel::Convexity::Concave) => "concave",
        Some(kernel::Convexity::Convex) => "convex",
        None => "smooth",
    };
    let Seg { a, b } = Seg::of(obj, e);
    let d = b - a;
    let run = if d.z.abs() <= 1e-9 {
        if a.z.abs() <= 1e-9 {
            "level at the ground"
        } else {
            "level"
        }
    } else if d.x.abs() <= 1e-9 && d.y.abs() <= 1e-9 {
        "upright"
    } else {
        "sloped"
    };
    format!("{turn} {run}")
}

fn edge_at(obj: &kernel::topo::Object, seg: &Seg) -> kernel::ids::EdgeId {
    obj.edges()
        .keys()
        .find(|&e| Seg::of(obj, e).same(seg))
        .unwrap_or_else(|| panic!("no edge {}", seg.name()))
}

fn length(s: &str) -> f64 {
    parse_length(s).unwrap_or_else(|| panic!("{s:?} is not a length with a unit"))
}

fn plan_singles(plan: &mut Plan, m: usize, s: &Session) {
    let ids = objects(s);
    for (o, &id) in ids.iter().enumerate() {
        let obj = s.doc.object(id).expect("a live object");
        let which = if ids.len() > 1 {
            format!("object {o} ")
        } else {
            String::new()
        };
        for (seg, e) in sharp(obj) {
            for propagate in [true, false] {
                let chain = picked(obj, e, propagate);
                let kind = format!("{}, pick of {}", kind_of(obj, e), chain.len());
                let chain = chain_key(&chain);
                for profile in [Profile::Round, Profile::Chamfer] {
                    for size in SINGLE_SIZES {
                        let key = format!("single|{o}|{chain}|{}|{size}", profile.name());
                        let job = plan.job(m, key, || Job::Single {
                            object: o,
                            edge: seg,
                            call: Call::plain(profile, propagate, length(size)),
                        });
                        plan.lines.push(Line {
                            model: m,
                            picked: format!("{which}edge {}", seg.name()),
                            propagation: propagation(propagate),
                            profile: profile.name().into(),
                            size: size.into(),
                            kind: kind.clone(),
                            job,
                        });
                    }
                }
            }
        }
    }
}

fn plan_pairs(plan: &mut Plan, m: usize, s: &Session) {
    let ids = objects(s);
    for (o, &id) in ids.iter().enumerate() {
        let obj = s.doc.object(id).expect("a live object");
        let which = if ids.len() > 1 {
            format!("object {o} ")
        } else {
            String::new()
        };
        let edges = sharp(obj);
        for &(a, ea) in &edges {
            for &(b, eb) in &edges {
                if a.same(&b) || !a.shares_an_end(&b) {
                    continue;
                }
                for propagate in [true, false] {
                    let chain = picked(obj, ea, propagate);
                    let covered = chain.iter().any(|x| x.same(&b));
                    let kind = format!(
                        "{} then {}, first pick of {}",
                        kind_of(obj, ea),
                        kind_of(obj, eb),
                        chain.len()
                    );
                    let chain = chain_key(&chain);
                    for profile in [Profile::Round, Profile::Chamfer] {
                        for (first, second) in PAIR_SIZES {
                            // Where the first pick takes both edges there is
                            // no second call, whatever the sizes.
                            let key = if covered {
                                format!("covered|{o}")
                            } else {
                                format!(
                                    "pair|{o}|{chain}|{}|{}|{propagate}|{first}|{second}",
                                    b.name(),
                                    profile.name()
                                )
                            };
                            let job = plan.job(m, key, || Job::Pair {
                                object: o,
                                first: a,
                                second: b,
                                calls: [
                                    Call::plain(profile, propagate, length(first)),
                                    Call::plain(profile, propagate, length(second)),
                                ],
                            });
                            plan.lines.push(Line {
                                model: m,
                                picked: format!("{which}edge {} then {}", a.name(), b.name()),
                                propagation: propagation(propagate),
                                profile: profile.name().into(),
                                size: format!("{first} then {second}"),
                                kind: kind.clone(),
                                job,
                            });
                        }
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------ case edges

/// Whether `p`, in the plane of a face, lies inside the ring.
fn in_ring(ring: &[Point3], normal: kernel::Vec3, p: Point3) -> bool {
    let (x, y, z) = (normal.x.abs(), normal.y.abs(), normal.z.abs());
    // Drop the axis the normal leans on most.
    let flat = |q: Point3| {
        if x >= y && x >= z {
            (q.y, q.z)
        } else if y >= z {
            (q.z, q.x)
        } else {
            (q.x, q.y)
        }
    };
    let (px, py) = flat(p);
    let mut inside = false;
    for i in 0..ring.len() {
        let (ax, ay) = flat(ring[i]);
        let (bx, by) = flat(ring[(i + 1) % ring.len()]);
        if (ay > py) != (by > py) && px < ax + (py - ay) / (by - ay) * (bx - ax) {
            inside = !inside;
        }
    }
    inside
}

fn segment_distance(p: Point3, a: Point3, b: Point3) -> f64 {
    api::geom::point_segment_distance(p, a, b).0
}

fn point_of(v: &Value) -> Point3 {
    let c = |i: usize| v[i].as_f64().expect("a coordinate in meters");
    Point3::new(c(0), c(1), c(2))
}

/// The edges a case's locators name (01-conventions §7.1, the forms the
/// corpus uses), each expanded as the case's call expands it.
fn case_edges(s: &Session, name: &str, params: &Value) -> (usize, Vec<Seg>) {
    let ids = objects(s);
    let propagate = params.get("propagate").and_then(Value::as_str) != Some("none");
    let mut object = None;
    let mut out: Vec<Seg> = Vec::new();
    let locators = params["edges"]
        .as_array()
        .unwrap_or_else(|| panic!("{name}: a case without edges"));
    for loc in locators {
        let on = loc.get("face").unwrap_or(loc);
        let public_id = on["object"]
            .as_str()
            .unwrap_or_else(|| panic!("{name}: a locator without an object: {loc}"));
        let id = s
            .object(public_id)
            .unwrap_or_else(|| panic!("{name}: no object {public_id}"));
        let o = ids.iter().position(|&x| x == id).expect("a live object");
        assert!(
            object.is_none_or(|x| x == o),
            "{name}: edges of two objects"
        );
        object = Some(o);
        let obj = s.doc.object(id).expect("a live object");
        let found: Vec<kernel::ids::EdgeId> = if loc.get("face").is_some() {
            let p = point_of(&on["at"]);
            let faces: Vec<_> = obj
                .faces()
                .values()
                .filter(|f| {
                    f.plane.signed_distance(p).abs() <= api::geom::API_SURFACE_TOL
                        && in_ring(
                            &obj.loop_positions(f.outer_loop).collect::<Vec<_>>(),
                            f.plane.normal(),
                            p,
                        )
                        && !f.inner_loops.iter().any(|&l| {
                            in_ring(
                                &obj.loop_positions(l).collect::<Vec<_>>(),
                                f.plane.normal(),
                                p,
                            )
                        })
                })
                .collect();
            let [face] = faces.as_slice() else {
                panic!("{name}: {} faces at {loc}", faces.len());
            };
            let near = loc.get("loop_near").map(point_of);
            let distance = |l| -> f64 {
                let Some(near) = near else { return 0.0 };
                let ring: Vec<Point3> = obj.loop_positions(l).collect();
                (0..ring.len())
                    .map(|i| segment_distance(near, ring[i], ring[(i + 1) % ring.len()]))
                    .fold(f64::INFINITY, f64::min)
            };
            let chosen = match near {
                None => face.outer_loop,
                Some(_) => std::iter::once(face.outer_loop)
                    .chain(face.inner_loops.iter().copied())
                    .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
                    .expect("a face has a loop"),
            };
            obj.loop_half_edges(chosen)
                .map(|h| obj.half_edges()[h].edge)
                .filter(|&e| obj.edge_convexity(e).is_some())
                .collect()
        } else if loc.get("all").and_then(Value::as_bool) == Some(true) {
            obj.sharp_edges()
        } else {
            let p = point_of(&loc["at"]);
            let near = obj
                .edges()
                .keys()
                .filter_map(|e| {
                    let (a, b) = obj.edge_endpoints(e)?;
                    Some((segment_distance(p, a, b), e))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            match near {
                Some((d, e)) if d <= api::geom::API_SURFACE_TOL => vec![e],
                _ => panic!("{name}: no edge at {loc}"),
            }
        };
        for e in found {
            for seg in picked(obj, e, propagate) {
                if !out.iter().any(|x| x.same(&seg)) {
                    out.push(seg);
                }
            }
        }
    }
    out.sort_by(Seg::compare);
    (object.expect("a case names an edge"), out)
}

/// The `(model, case, size)` of every scoreboard row refused with
/// `unsupported_vertex`.
fn corner_refusals() -> Vec<(String, String, String)> {
    let path = corpus_dir().join("SCOREBOARD.tsv");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.starts_with("model\t"))
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (f.len() == 6 && f[5].contains("unsupported_vertex"))
                .then(|| (f[0].to_string(), f[1].to_string(), f[2].trim().to_string()))
        })
        .collect()
}

/// Runs a case's earlier calls, stopping at one that is refused and giving
/// its place; the model is left as that call found it.
fn run_before(s: &mut Session, name: &str, case: &Case) -> Option<usize> {
    for (i, frame) in case.before.iter().enumerate() {
        match s.frame(frame) {
            Called::Ok(_) => {}
            Called::Refused(..) => return Some(i),
            Called::Broken(why) => panic!("{name}/{}: before[{i}]: {why}", case.id),
        }
    }
    None
}

/// The parameter a blend method's size is in.
fn size_name(method: &str) -> &'static str {
    match method {
        "hew.solid.chamfer" => "distance",
        _ => "radius",
    }
}

fn plan_case_edges(plan: &mut Plan, models: &[(String, Model)]) {
    let refused = corner_refusals();
    for (m, (name, model)) in models.iter().enumerate() {
        let mut s = None;
        for (c, case) in model.cases.iter().enumerate() {
            let sizes: Vec<&String> = case
                .sizes
                .iter()
                .filter(|size| {
                    refused
                        .iter()
                        .any(|(a, b, d)| a == name && *b == case.id && d == *size)
                })
                .collect();
            if sizes.is_empty() {
                continue;
            }
            let s = s.get_or_insert_with(|| Session::build(model, name));
            let depth = s.doc.undo_depth();
            let labels = s.labels.clone();
            // Where an earlier call is what refuses, its edges are the ones
            // to try, at its own size.
            let stopped = run_before(s, name, case);
            let (params, method) = match stopped {
                None => (&case.params, &case.method),
                Some(i) => (&case.before[i].params, &case.before[i].method),
            };
            let substituted =
                substitute(params, &s.labels).unwrap_or_else(|e| panic!("{name}/{}: {e}", case.id));
            let (object, edges) = case_edges(s, name, &substituted);
            let obj = s
                .doc
                .object(objects(s)[object])
                .expect("the object picked on");
            let edges: Vec<(Seg, String)> = edges
                .into_iter()
                .map(|x| (x, kind_of(obj, edge_at(obj, &x))))
                .collect();
            while s.doc.undo_depth() > depth {
                s.doc.undo().expect("an earlier call undoes");
            }
            s.labels = labels;
            let sweep = match (stopped, &case.sweep) {
                (None, Some(sweep)) => sweep.clone(),
                _ => size_name(method).to_string(),
            };
            let sizes: Vec<(String, f64)> = match stopped {
                None => sizes
                    .into_iter()
                    .map(|size| (size.clone(), length(size)))
                    .collect(),
                Some(_) => {
                    let size = substituted[&sweep]
                        .as_f64()
                        .unwrap_or_else(|| panic!("{name}/{}: an earlier call's size", case.id));
                    vec![(format!("{}mm", size * 1e3), size)]
                }
            };
            let mut own = substituted;
            let map = own.as_object_mut().expect("params are an object");
            map.remove("edges");
            map.remove(&sweep);
            map.insert("propagate".into(), json!("none"));
            let profile = match method.as_str() {
                "hew.solid.chamfer" => "chamfer".to_string(),
                _ => map
                    .get("profile")
                    .and_then(Value::as_str)
                    .unwrap_or("round")
                    .to_string(),
            };
            let which = match stopped {
                None => String::new(),
                Some(i) => format!(" before[{i}]"),
            };
            for (edge, kind) in edges {
                for (label, size) in &sizes {
                    let key = format!("case|{c}|{}|{label}", edge.name());
                    let call = Call {
                        method: method.clone(),
                        params: own.clone(),
                        sweep: sweep.clone(),
                        size: *size,
                    };
                    let job = plan.job(m, key, || Job::CaseEdge {
                        case: c,
                        edge,
                        call,
                    });
                    plan.lines.push(Line {
                        model: m,
                        picked: format!("case {}{which} edge {}", case.id, edge.name()),
                        propagation: "none",
                        profile: profile.clone(),
                        size: label.clone(),
                        kind: kind.clone(),
                        job,
                    });
                }
            }
        }
    }
}

// ------------------------------------------------------------------- run

/// How a job ended: the table's word for it, and what only the detail file
/// carries.
#[derive(Clone)]
struct Outcome {
    result: String,
    detail: String,
    took: Duration,
}

fn refusal(code: &str, detail: &Value) -> String {
    format!(
        "refused:{code}:{}",
        detail["limited_by"].as_str().unwrap_or("-")
    )
}

/// What the checks read from an object.
struct Shape {
    volume: f64,
    min: Point3,
    max: Point3,
    edge_length: f64,
}

fn shape_of(obj: &kernel::topo::Object) -> Option<Shape> {
    let mut min = Point3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut max = Point3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for v in obj.vertices().values() {
        let p = v.position;
        min = Point3::new(min.x.min(p.x), min.y.min(p.y), min.z.min(p.z));
        max = Point3::new(max.x.max(p.x), max.y.max(p.y), max.z.max(p.z));
    }
    let edge_length = obj
        .edges()
        .keys()
        .filter_map(|e| obj.edge_endpoints(e))
        .map(|(a, b)| (b - a).length())
        .sum();
    Some(Shape {
        volume: obj.volume()?,
        min,
        max,
        edge_length,
    })
}

/// The scoreboard's checks on a built result. `outward` says which way the
/// volume moves: out of the air at an inside corner, into the material at an
/// outside one.
fn check(
    after: &kernel::topo::Object,
    before: &kernel::topo::Object,
    size: f64,
    radius: Option<f64>,
    outward: Option<bool>,
) -> Option<String> {
    if let Err(e) = after.validate() {
        return Some(format!("invalid: {e:?}"));
    }
    if after.watertight() != WatertightState::Watertight {
        return Some("not watertight".into());
    }
    let (Some(was), Some(is)) = (shape_of(before), shape_of(after)) else {
        return Some("no volume".into());
    };
    let eps = 1e-9;
    if is.min.x < was.min.x - eps
        || is.min.y < was.min.y - eps
        || is.min.z < was.min.z - eps
        || is.max.x > was.max.x + eps
        || is.max.y > was.max.y + eps
        || is.max.z > was.max.z + eps
    {
        return Some("grew past its bounds".into());
    }
    let moved = is.volume - was.volume;
    if moved == 0.0 {
        return Some("volume unchanged".into());
    }
    if moved.abs() > was.edge_length * size * size {
        return Some("moved more volume than its edges allow".into());
    }
    match outward {
        Some(true) if moved < 0.0 => return Some("volume shrank at an inside corner".into()),
        Some(false) if moved > 0.0 => return Some("volume grew at an outside corner".into()),
        _ => {}
    }
    check_edge_classes(after, Some(before), radius)
}

/// Makes one blend call on `object`, with the edge named by `locator`.
/// `Ok` is the checked result's word; `Err` is a locator that found nothing.
fn blend(
    s: &mut Session,
    object: ObjectId,
    mut locator: serde_json::Map<String, Value>,
    call: &Call,
) -> Result<(String, String), String> {
    let before = s.doc.object(object).expect("a live object").clone();
    // The way the volume must move, read from the edge clicked.
    let clicked = match (locator.get("from"), locator.get("to"), locator.get("at")) {
        (Some(a), Some(b), _) => Some(Seg::new(point_of(a), point_of(b)).mid()),
        (_, _, Some(p)) => Some(point_of(p)),
        _ => None,
    };
    let outward = clicked.and_then(|p| {
        before
            .sharp_edges()
            .into_iter()
            .find(|&e| {
                before
                    .edge_endpoints(e)
                    .is_some_and(|(a, b)| segment_distance(p, a, b) <= api::geom::API_SURFACE_TOL)
            })
            .and_then(|e| before.edge_convexity(e))
            .map(|c| c == kernel::Convexity::Concave)
    });
    locator.insert("object".into(), json!(public(s, object)));
    let mut params = call.params.clone();
    let map = params.as_object_mut().expect("params are an object");
    map.insert("edges".into(), json!([locator]));
    map.insert(call.sweep.clone(), json!(call.size));
    Ok(match s.call(&call.method, params) {
        Called::Broken(why) => (format!("wrong:broken call: {why}"), why),
        Called::Refused(code, detail) => {
            if code == "locator_missed" {
                return Err(code);
            }
            // A locator that names two edges is the table's mistake, not an
            // answer about the shape.
            assert!(code != "ambiguous_locator", "{code}: {detail}");
            let said = detail.to_string();
            if code == "radius_too_large" {
                let max = detail["max"].as_f64().unwrap_or(f64::NAN);
                if max.is_nan() || max <= 0.0 {
                    return Ok(("wrong:radius_too_large names a limit of zero".into(), said));
                }
                if max > call.size * (1.0 + 1e-6) {
                    return Ok((
                        "wrong:radius_too_large names a limit above the size refused".into(),
                        said,
                    ));
                }
            }
            (refusal(&code, &detail), said)
        }
        Called::Ok(_) => {
            let Some(after) = s.doc.object(object) else {
                return Ok(("wrong:the object is gone".into(), String::new()));
            };
            let radius =
                (call.method == "hew.solid.fillet" && call.sweep == "radius").then_some(call.size);
            match check(after, &before, call.size, radius, outward) {
                Some(why) => (format!("wrong:{why}"), why),
                None => ("built".into(), String::new()),
            }
        }
    })
}

fn ends(seg: Seg) -> serde_json::Map<String, Value> {
    let mut m = serde_json::Map::new();
    m.insert("from".into(), xyz(seg.a));
    m.insert("to".into(), xyz(seg.b));
    m
}

fn run_job(s: &mut Session, name: &str, model: &Model, job: &Job) -> (String, String) {
    let whole = |r: Result<(String, String), String>| {
        r.unwrap_or_else(|why| panic!("{name}: an edge of the model was not found: {why}"))
    };
    match job {
        Job::Single { object, edge, call } => {
            let id = objects(s)[*object];
            whole(blend(s, id, ends(*edge), call))
        }
        Job::CaseEdge { case, edge, call } => {
            let case = &model.cases[*case];
            run_before(s, name, case);
            let ids = objects(s);
            let id = ids
                .iter()
                .copied()
                .find(|&id| {
                    let obj = s.doc.object(id).expect("a live object");
                    obj.edges().keys().any(|e| Seg::of(obj, e).same(edge))
                })
                .unwrap_or_else(|| panic!("{name}: no edge {}", edge.name()));
            whole(blend(s, id, ends(*edge), call))
        }
        Job::Pair {
            object,
            first,
            second,
            calls,
        } => {
            let id = objects(s)[*object];
            let obj = s.doc.object(id).expect("a live object");
            let edge = sharp(obj)
                .into_iter()
                .find(|(x, _)| x.same(first))
                .expect("the first edge")
                .1;
            let propagate = calls[0].params.get("propagate").is_none();
            if picked(obj, edge, propagate).iter().any(|x| x.same(second)) {
                return ("covered_by_first".into(), String::new());
            }
            let (result, detail) = whole(blend(s, id, ends(*first), &calls[0]));
            if result != "built" {
                return (format!("first_{result}"), detail);
            }
            // The second edge is clicked where its middle was.
            let mid = second.mid();
            let obj = s.doc.object(id).expect("the blended object");
            let left = obj.sharp_edges().into_iter().any(|e| {
                obj.edge_endpoints(e)
                    .is_some_and(|(a, b)| segment_distance(mid, a, b) <= api::geom::API_SURFACE_TOL)
            });
            if !left {
                return ("second_edge_gone".into(), String::new());
            }
            let mut at = serde_json::Map::new();
            at.insert("at".into(), xyz(mid));
            match blend(s, id, at, &calls[1]) {
                Ok(r) => r,
                Err(_) => ("second_edge_gone".into(), String::new()),
            }
        }
    }
}

/// Undoes back to the built model and says whether that restored it.
fn rewind(s: &mut Session, depth: usize, hash: u64) -> bool {
    while s.doc.undo_depth() > depth {
        if s.doc.undo().is_err() {
            return false;
        }
    }
    s.doc.undo_depth() == depth && s.doc.state_hash() == hash
}

struct Built {
    session: Session,
    depth: usize,
    hash: u64,
}

fn built(name: &str, model: &Model) -> Built {
    let session = Session::build(model, name);
    Built {
        depth: session.doc.undo_depth(),
        hash: session.doc.state_hash(),
        session,
    }
}

/// Every job's outcome, in job order whatever finishes first.
fn run_jobs(models: &[(String, Model)], jobs: &[(usize, Job)]) -> Vec<Outcome> {
    let next = AtomicUsize::new(0);
    let done: Vec<Mutex<Option<Outcome>>> = jobs.iter().map(|_| Mutex::new(None)).collect();
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
    let started = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                let mut mine: BTreeMap<usize, Built> = BTreeMap::new();
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some((m, job)) = jobs.get(i) else { break };
                    let (name, model) = &models[*m];
                    let mut b = mine.remove(m).unwrap_or_else(|| built(name, model));
                    let labels = b.session.labels.clone();
                    let began = Instant::now();
                    // A thread per run, as the scoreboard does: a panic is
                    // caught at the join, and nothing the engine keeps per
                    // thread outlives it.
                    let ran = std::thread::scope(|inner| {
                        let session = &mut b.session;
                        inner
                            .spawn(move || run_job(session, name, model, job))
                            .join()
                    });
                    let took = began.elapsed();
                    let (mut result, detail, panicked) = match ran {
                        Ok((result, detail)) => (result, detail, false),
                        Err(payload) => {
                            let message = payload
                                .downcast_ref::<String>()
                                .map(String::as_str)
                                .or_else(|| payload.downcast_ref::<&str>().copied())
                                .unwrap_or("no message");
                            let line = message.lines().next().unwrap_or_default();
                            let short: String = line.chars().take(120).collect();
                            (format!("wrong:panic: {short}"), message.to_string(), true)
                        }
                    };
                    b.session.labels = labels;
                    if panicked || !rewind(&mut b.session, b.depth, b.hash) {
                        if !result.starts_with("wrong:") {
                            result = "wrong:undo did not restore the model".into();
                        }
                        b = built(name, model);
                    }
                    mine.insert(*m, b);
                    *done[i].lock().expect("one writer") = Some(Outcome {
                        result,
                        detail,
                        took,
                    });
                    if (i + 1).is_multiple_of(1000) {
                        eprintln!(
                            "single-edge: {} of {} calls started, {:.0?}",
                            i + 1,
                            jobs.len(),
                            started.elapsed()
                        );
                    }
                }
            });
        }
    });
    done.into_iter()
        .map(|d| d.into_inner().expect("one writer").expect("every job ran"))
        .collect()
}

// ----------------------------------------------------------------- table

const HEADER: &str = "model\tpicked\tpropagation\tprofile\tsize\tresult";

fn clean(s: &str) -> String {
    s.replace(['\t', '\r', '\n'], " ")
}

fn render(rows: &[String]) -> String {
    let result = |r: &String| r.rsplit('\t').next().unwrap_or_default().to_string();
    let count = |p: &dyn Fn(&str) -> bool| rows.iter().filter(|r| p(&result(r))).count();
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# The single-edge table. Written by scripts/single-edge-table.sh; do not edit."
    );
    let _ = writeln!(
        out,
        "# {} rows: {} built, {} refused, {} refused at the first of a pair, {} wrong, {} with no second call.",
        rows.len(),
        count(&|r| r == "built"),
        count(&|r| r.starts_with("refused:")),
        count(&|r| r.starts_with("first_refused:")),
        count(&|r| r.starts_with("wrong:") || r.starts_with("first_wrong:")),
        count(&|r| r == "covered_by_first" || r == "second_edge_gone"),
    );
    let _ = writeln!(out, "{HEADER}");
    for r in rows {
        let _ = writeln!(out, "{r}");
    }
    out
}

/// Rows by what was asked, with what was answered.
fn parse_table(text: &str) -> BTreeMap<&str, &str> {
    text.lines()
        .filter(|l| !l.starts_with('#') && *l != HEADER && !l.is_empty())
        .filter_map(|l| l.rsplit_once('\t'))
        .collect()
}

/// The rows that differ: those no longer built first. At most 200 of each
/// kind are shown.
fn compare(old: &str, new: &str) -> String {
    let (old, new) = (parse_table(old), parse_table(new));
    let mut worse = Vec::new();
    let mut changed = Vec::new();
    let mut added = Vec::new();
    for (key, result) in &new {
        match old.get(key) {
            None => added.push(format!("  {key}: {result}")),
            Some(o) if o == result => {}
            Some(o) if *o == "built" => worse.push(format!("  {key}: {o} -> {result}")),
            Some(o) => changed.push(format!("  {key}: {o} -> {result}")),
        }
    }
    let gone: Vec<String> = old
        .iter()
        .filter(|(key, _)| !new.contains_key(*key))
        .map(|(key, result)| format!("  {key}: {result}"))
        .collect();
    let mut out = String::new();
    for (title, lines) in [
        ("WORSE", worse),
        ("CHANGED", changed),
        ("NEW", added),
        ("GONE", gone),
    ] {
        if !lines.is_empty() {
            let _ = writeln!(out, "{title}: {}", lines.len());
            for l in lines.iter().take(200) {
                let _ = writeln!(out, "{l}");
            }
        }
    }
    out
}

fn load_models() -> Vec<(String, Model)> {
    let dir = corpus_dir();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|path| {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path).unwrap();
            let model: Model =
                serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            (name, model)
        })
        .collect()
}

#[test]
fn the_single_edge_table_matches_the_checked_in_table() {
    let started = Instant::now();
    let models = load_models();
    for name in PAIR_MODELS {
        assert!(models.iter().any(|(n, _)| n == name), "no model {name}");
    }
    let mut plan = Plan {
        jobs: Vec::new(),
        lines: Vec::new(),
        memo: BTreeMap::new(),
    };
    for (m, (name, model)) in models.iter().enumerate() {
        let s = Session::build(model, name);
        plan_singles(&mut plan, m, &s);
        if PAIR_MODELS.contains(&name.as_str()) {
            plan_pairs(&mut plan, m, &s);
        }
    }
    plan_case_edges(&mut plan, &models);
    // Rows by model, singles then pairs then case edges within each.
    plan.lines.sort_by_key(|l| l.model);
    eprintln!(
        "single-edge: {} rows from {} calls, planned in {:.1?}",
        plan.lines.len(),
        plan.jobs.len(),
        started.elapsed()
    );

    let outcomes = run_jobs(&models, &plan.jobs);
    let rows: Vec<String> = plan
        .lines
        .iter()
        .map(|l| {
            format!(
                "{}\t{}\t{}\t{}\t{}\t{}",
                models[l.model].0,
                l.picked,
                l.propagation,
                l.profile,
                l.size,
                clean(&outcomes[l.job].result)
            )
        })
        .collect();
    let fresh = render(&rows);

    for (m, (name, _)) in models.iter().enumerate() {
        let mine = || {
            plan.jobs
                .iter()
                .zip(&outcomes)
                .filter(move |((x, _), _)| *x == m)
        };
        let total: Duration = mine().map(|(_, o)| o.took).sum();
        let slowest = mine().map(|(_, o)| o.took).max().unwrap_or_default();
        eprintln!(
            "single-edge: {name}: {} calls, {total:.1?} of thread time, slowest {slowest:.1?}",
            mine().count()
        );
    }
    eprintln!("single-edge: finished in {:.1?}", started.elapsed());

    if let Some(path) = std::env::var_os("SINGLE_EDGE_DETAIL") {
        let mut out = format!("{HEADER}\tkind\tdetail\tseconds\n");
        for (l, row) in plan.lines.iter().zip(&rows) {
            let o = &outcomes[l.job];
            let _ = writeln!(
                out,
                "{row}\t{}\t{}\t{:.3}",
                l.kind,
                clean(&o.detail),
                o.took.as_secs_f64()
            );
        }
        std::fs::write(&path, out).expect("the detail file");
    }

    let path = corpus_dir().join("SINGLE_EDGE.tsv");
    // A checkout that turned the table's line endings into CRLF is still
    // the same table.
    let on_disk = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    let diff = compare(&on_disk, &fresh);
    println!("{}", fresh.lines().nth(1).unwrap_or_default());
    if std::env::var_os("UPDATE_SINGLE_EDGE").is_some_and(|v| v == "1") {
        std::fs::write(&path, &fresh).unwrap();
        println!("{diff}");
        return;
    }
    assert!(
        diff.is_empty(),
        "the single-edge table changed. Run scripts/single-edge-table.sh, read the comparison, \
         and commit corpus/curves/SINGLE_EDGE.tsv with the change.\n{diff}"
    );
    assert!(
        on_disk == fresh,
        "corpus/curves/SINGLE_EDGE.tsv is not what a run writes (its order or its summary \
         differs). Run scripts/single-edge-table.sh and commit the result."
    );
}

#[test]
fn a_row_that_stops_building_is_named_first() {
    let row = |key: &str, result: &str| format!("m\t{key}\ttangent\tround\t1mm\t{result}");
    let old = render(&[row("a", "built"), row("b", "refused:x:-")]);
    let new = render(&[row("a", "refused:x:-"), row("b", "built")]);
    let diff = compare(&old, &new);
    assert!(diff.starts_with("WORSE: 1\n"), "{diff}");
    assert!(diff.contains("CHANGED: 1\n"), "{diff}");
    assert_eq!(compare(&new, &new), "");
}
