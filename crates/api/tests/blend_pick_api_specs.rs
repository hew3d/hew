//! Specs for what the blend commands record as the picked edges, and for the
//! `extended_blends` list their results carry.
//!
//! `hew.solid.fillet` and `hew.solid.chamfer` record the edges their
//! locators name, before any expansion: as followed edges when `propagate`
//! is `"tangent"` or absent, as exact edges when it is `"none"`. Where the
//! command takes a chain shorter than the followed edge's whole run, the
//! edges of that run that it blends are recorded exactly.
//!
//! `extended_blends` lists the blends a command grew past an exact pick.
//!
//! The box is 100 x 60 x 40 mm with a corner at the origin. Lengths are
//! meters. A record's pick has no public accessor, so it is read from the
//! `Debug` form of the object.
//!
//! The blend commands are Preview features, so the whole file is compiled
//! into a preview build only.
#![cfg(hew_preview)]

use kernel::{BlendId, Document, EntityRef, FaceId, Object, ObjectId, Point3};
use serde_json::{Value, json};
use std::collections::BTreeMap;

mod common;
use common::*;

const MM: f64 = 1e-3;
const FILLET: &str = "hew.solid.fillet";
const CHAMFER: &str = "hew.solid.chamfer";
const RESIZE: &str = "hew.solid.resize_blend";
const REMOVE: &str = "hew.solid.remove_blend";

/// A point, millimeters.
type At = [f64; 3];

const BACK_TOP: At = [50.0, 60.0, 40.0];
const FRONT_TOP: At = [50.0, 0.0, 40.0];
const LEFT_TOP: At = [0.0, 30.0, 40.0];
const BACK_LEFT_UPRIGHT: At = [0.0, 60.0, 20.0];
/// Middles of the faces an uneven chamfer on the back top edge can name.
const TOP_FACE: At = [50.0, 30.0, 40.0];
const BACK_FACE: At = [50.0, 60.0, 20.0];

// ──────────────────────────────────────────────────────────────── the model

fn a_box() -> (Session, ObjectId) {
    let text = std::fs::read_to_string(corpus_dir().join("box.json")).unwrap();
    let model: Model = serde_json::from_str(&text).unwrap();
    let s = Session::build(&model, "box");
    let o = s.doc.live_object_ids()[0];
    (s, o)
}

fn public_of(doc: &Document, o: ObjectId) -> String {
    let entity = EntityRef::Object(o);
    let sid = doc.sid_of(&entity).expect("a live object has a stable id");
    api::ids::public_id(&entity, sid)
}

fn point(p: At) -> Point3 {
    Point3::new(p[0] * MM, p[1] * MM, p[2] * MM)
}

fn locator(s: &Session, o: ObjectId, at: At) -> Value {
    json!({ "object": public_of(&s.doc, o), "at": at.map(|v| v * MM) })
}

type Seg = (Point3, Point3);

/// The ends of the sharp edge through `at`, on the object as it stands.
fn segment_through(s: &Session, o: ObjectId, at: At) -> Seg {
    let obj = s.doc.object(o).unwrap();
    obj.sharp_edges()
        .into_iter()
        .map(|e| obj.edge_endpoints(e).unwrap())
        .find(|&(a, b)| api::geom::point_segment_distance(point(at), a, b).0 < 1e-9)
        .unwrap_or_else(|| panic!("no sharp edge through {at:?}"))
}

/// Whether the left top edge, or most of it, is still sharp.
fn left_top_sharp(s: &Session, o: ObjectId) -> bool {
    let obj = s.doc.object(o).unwrap();
    let on = |p: Point3| p.x.abs() < 1e-9 && (p.z - 40.0 * MM).abs() < 1e-9;
    obj.sharp_edges().into_iter().any(|e| {
        let (a, b) = obj.edge_endpoints(e).unwrap();
        on(a) && on(b) && (b - a).length() > 10.0 * MM
    })
}

// ─────────────────────────────────────────────────────────────── the calls

fn ok(called: Called, what: &str) -> Value {
    match called {
        Called::Ok(v) => v,
        Called::Refused(code, detail) => panic!("{what}: refused {code} {detail}"),
        Called::Broken(why) => panic!("{what}: {why}"),
    }
}

/// Calls `method` on the edges through `at` with the parameters of `params`.
fn blend(s: &mut Session, o: ObjectId, method: &str, at: &[At], mut params: Value) -> Value {
    let edges: Vec<Value> = at.iter().map(|&p| locator(s, o, p)).collect();
    params["edges"] = json!(edges);
    ok(s.call(method, params), method)
}

fn listed(result: &Value, key: &str) -> Vec<u64> {
    let a = result
        .get(key)
        .unwrap_or_else(|| panic!("the result has `{key}`: {result}"))
        .as_array()
        .unwrap_or_else(|| panic!("`{key}` is an array: {result}"));
    let mut v: Vec<u64> = a.iter().map(|x| x.as_u64().expect("an id")).collect();
    v.sort_unstable();
    v
}

fn ids(v: &[BlendId]) -> Vec<u64> {
    let mut v: Vec<u64> = v.iter().map(|b| u64::from(b.0)).collect();
    v.sort_unstable();
    v
}

/// The blends `o` has.
fn blends_on(s: &Session, o: ObjectId) -> Vec<BlendId> {
    s.doc
        .blend_features(o)
        .unwrap()
        .iter()
        .map(|f| f.id)
        .collect()
}

/// The one new blend a result made: `blend_ids` also names the blends solved
/// again beside it, which `before` holds.
fn made(result: &Value, before: &[BlendId]) -> u64 {
    let before = ids(before);
    let v: Vec<u64> = listed(result, "blend_ids")
        .into_iter()
        .filter(|id| !before.contains(id))
        .collect();
    assert_eq!(v.len(), 1, "one new blend: {result}");
    v[0]
}

fn facet_of(doc: &Document, o: ObjectId, id: u64) -> FaceId {
    let obj = doc.object(o).unwrap();
    obj.faces()
        .iter()
        .find(|(_, f)| f.blend.is_some_and(|t| u64::from(t.id.0) == id))
        .map(|(f, _)| f)
        .expect("a facet of the blend")
}

/// A face locator on a facet of blend `id`.
fn blend_face(s: &Session, o: ObjectId, id: u64) -> Value {
    let obj = s.doc.object(o).unwrap();
    let face = facet_of(&s.doc, o, id);
    let ring: Vec<Point3> = obj.loop_positions(obj.faces()[face].outer_loop).collect();
    let n = ring.len() as f64;
    let at = [
        ring.iter().map(|p| p.x).sum::<f64>() / n,
        ring.iter().map(|p| p.y).sum::<f64>() / n,
        ring.iter().map(|p| p.z).sum::<f64>() / n,
    ];
    json!({ "object": public_of(&s.doc, o), "at": at })
}

// ────────────────────────────────────────────────────────── record reading

#[derive(Debug, Clone)]
struct Pick {
    follow: Vec<Seg>,
    exact: Vec<Seg>,
}

/// The text of the bracketed list after `label`.
fn list_after<'a>(text: &'a str, label: &str) -> &'a str {
    let from = text.find(label).expect("the list is named") + label.len();
    let rest = &text[from..];
    let mut depth = 0usize;
    for (i, ch) in rest.char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return &rest[..=i];
                }
            }
            _ => {}
        }
    }
    panic!("an unclosed list after {label}");
}

fn segments(list: &str) -> Vec<Seg> {
    let numbers: Vec<f64> = list
        .split(['{', '}', ',', '(', ')', '[', ']'])
        .filter_map(|t| {
            let t = t.trim();
            ["x: ", "y: ", "z: "].iter().find_map(|k| t.strip_prefix(k))
        })
        .map(|n| n.parse().expect("a number"))
        .collect();
    assert_eq!(numbers.len() % 6, 0, "{list}");
    numbers
        .chunks(6)
        .map(|c| (Point3::new(c[0], c[1], c[2]), Point3::new(c[3], c[4], c[5])))
        .collect()
}

/// The pick of every record on the object, by blend id.
fn records_of(obj: &Object) -> BTreeMap<u64, Option<Pick>> {
    let text = format!("{obj:?}");
    let mut heads: Vec<(usize, u64)> = Vec::new();
    for (at, _) in text.match_indices(": BlendRecord {") {
        let open = text[..at].rfind("BlendId(").expect("a record's key");
        let id = text[open + "BlendId(".len()..at - 1]
            .parse()
            .expect("a blend id");
        heads.push((at, id));
    }
    let mut out = BTreeMap::new();
    for (i, &(at, id)) in heads.iter().enumerate() {
        let end = heads.get(i + 1).map_or(text.len(), |h| h.0);
        let chunk = &text[at..end];
        let from = chunk.find(" pick: ").expect("a record's spec has a pick") + " pick: ".len();
        let pick = &chunk[from..];
        let value = if pick.starts_with("None") {
            None
        } else {
            assert!(pick.starts_with("Some(StoredPick"), "{pick}");
            Some(Pick {
                follow: segments(list_after(pick, "follow: ")),
                exact: segments(list_after(pick, "exact: ")),
            })
        };
        out.insert(id, value);
    }
    out
}

/// The same segments, in any order and either way round, none twice.
fn same_segments(got: &[Seg], want: &[Seg]) -> bool {
    let same = |a: &Seg, b: &Seg| {
        (a.0.approx_eq(b.0, 1e-9) && a.1.approx_eq(b.1, 1e-9))
            || (a.0.approx_eq(b.1, 1e-9) && a.1.approx_eq(b.0, 1e-9))
    };
    got.len() == want.len() && want.iter().all(|w| got.iter().any(|g| same(g, w)))
}

/// The record of blend `id` holds exactly this pick.
fn assert_pick(s: &Session, o: ObjectId, id: u64, follow: &[Seg], exact: &[Seg]) {
    let got = records_of(s.doc.object(o).unwrap())
        .remove(&id)
        .unwrap_or_else(|| panic!("blend {id} has a record"))
        .unwrap_or_else(|| panic!("blend {id}: the record has no pick"));
    assert!(
        same_segments(&got.follow, follow) && same_segments(&got.exact, exact),
        "blend {id}: got {got:?}, wants follow {follow:?}, exact {exact:?}"
    );
}

// ───────────────────────────────────────────────── D8: what a command picks

/// Blends the edges through `at` on a fresh box and checks the record holds
/// them as `follow` edges, or as `exact` edges when `propagate` is "none".
fn records_the_located_edges(
    method: &str,
    at: &[At],
    propagate: Option<&str>,
    mut params: Value,
    exact: bool,
) {
    let (mut s, o) = a_box();
    let want: Vec<Seg> = at.iter().map(|&p| segment_through(&s, o, p)).collect();
    if let Some(p) = propagate {
        params["propagate"] = json!(p);
    }
    let result = blend(&mut s, o, method, at, params);
    for id in listed(&result, "blend_ids") {
        if exact {
            assert_pick(&s, o, id, &[], &want);
        } else {
            assert_pick(&s, o, id, &want, &[]);
        }
    }
}

fn radius(r: f64) -> Value {
    json!({ "radius": r * MM })
}

fn distance(d: f64) -> Value {
    json!({ "distance": d * MM })
}

#[test]
fn a_fillet_with_no_propagate_records_the_located_edge_as_followed() {
    records_the_located_edges(FILLET, &[BACK_TOP], None, radius(2.0), false);
}

#[test]
fn a_fillet_with_tangent_records_the_located_edge_as_followed() {
    records_the_located_edges(FILLET, &[BACK_TOP], Some("tangent"), radius(2.0), false);
}

#[test]
fn a_fillet_with_none_records_the_located_edge_as_exact() {
    records_the_located_edges(FILLET, &[BACK_TOP], Some("none"), radius(2.0), true);
}

#[test]
fn a_chamfer_with_no_propagate_records_the_located_edge_as_followed() {
    records_the_located_edges(CHAMFER, &[BACK_TOP], None, distance(2.0), false);
}

#[test]
fn a_chamfer_with_tangent_records_the_located_edge_as_followed() {
    records_the_located_edges(CHAMFER, &[BACK_TOP], Some("tangent"), distance(2.0), false);
}

#[test]
fn a_chamfer_with_none_records_the_located_edge_as_exact() {
    records_the_located_edges(CHAMFER, &[BACK_TOP], Some("none"), distance(2.0), true);
}

#[test]
fn a_fillet_on_several_edges_records_each_of_them() {
    for (propagate, exact) in [(None, false), (Some("none"), true)] {
        records_the_located_edges(
            FILLET,
            &[BACK_TOP, FRONT_TOP],
            propagate,
            radius(2.0),
            exact,
        );
    }
}

/// The box with its back-left upright rounded at 5 mm, so the back top edge
/// runs on round the corner into the left top edge.
fn box_with_a_corner() -> (Session, ObjectId) {
    let (mut s, o) = a_box();
    blend(&mut s, o, FILLET, &[BACK_LEFT_UPRIGHT], radius(5.0));
    (s, o)
}

/// What is recorded is the edge the locator names, not the chain it was
/// expanded to.
fn a_chain_records_the_located_edge(method: &str, params: Value) {
    let (mut s, o) = box_with_a_corner();
    let want = segment_through(&s, o, BACK_TOP);
    let before = blends_on(&s, o);
    let result = blend(&mut s, o, method, &[BACK_TOP], params);
    let id = made(&result, &before);
    assert!(
        !left_top_sharp(&s, o),
        "premise: the blend took the chain round the corner"
    );
    assert_pick(&s, o, id, &[want], &[]);
}

#[test]
fn a_fillet_that_takes_a_chain_records_only_the_located_edge() {
    a_chain_records_the_located_edge(FILLET, radius(1.0));
}

#[test]
fn a_chamfer_that_takes_a_chain_records_only_the_located_edge() {
    a_chain_records_the_located_edge(CHAMFER, distance(1.0));
}

/// Beside a 0.5 mm round on the front top edge, a 1 mm blend on the left top
/// edge takes that edge alone: its run is cut short, so the pick is exact.
fn a_cut_run_is_recorded_exact(method: &str, params: Value) {
    let (mut s, o) = a_box();
    blend(&mut s, o, FILLET, &[FRONT_TOP], radius(0.5));
    let want = segment_through(&s, o, LEFT_TOP);
    let chain = {
        let obj = s.doc.object(o).unwrap();
        let clicked = obj
            .sharp_edges()
            .into_iter()
            .find(|&e| {
                let (a, b) = obj.edge_endpoints(e).unwrap();
                api::geom::point_segment_distance(point(LEFT_TOP), a, b).0 < 1e-9
            })
            .unwrap();
        obj.logical_edge(clicked, true).len()
    };
    assert!(chain > 1, "premise: the edge is one of a tangent run");
    let before = blends_on(&s, o);
    let result = blend(&mut s, o, method, &[LEFT_TOP], params);
    assert_pick(&s, o, made(&result, &before), &[], &[want]);
}

#[test]
fn a_fillet_that_takes_a_shorter_chain_records_its_edges_exactly() {
    a_cut_run_is_recorded_exact(FILLET, radius(1.0));
}

#[test]
fn a_chamfer_that_takes_a_shorter_chain_records_its_edges_exactly() {
    a_cut_run_is_recorded_exact(CHAMFER, distance(1.0));
}

// ────────────────────────────────────────────────── D7: `extended_blends`

#[derive(Clone, Copy, Debug)]
enum Facing {
    /// 1 mm on the top face, 2 mm on the back wall.
    Top,
    /// 1 mm on the back wall, 2 mm on the top face.
    Back,
    Even,
}

/// A chamfer on the back top edge with `propagate: "none"`, and its id.
fn exact_chamfer(facing: Facing) -> (Session, ObjectId, u64, Value) {
    let (mut s, o) = a_box();
    let mut params = match facing {
        Facing::Even => distance(2.0),
        _ => json!({ "distances": [MM, 2.0 * MM] }),
    };
    match facing {
        Facing::Top => params["primary"] = locator(&s, o, TOP_FACE),
        Facing::Back => params["primary"] = locator(&s, o, BACK_FACE),
        Facing::Even => {}
    }
    params["propagate"] = json!("none");
    let result = blend(&mut s, o, CHAMFER, &[BACK_TOP], params);
    let id = made(&result, &[]);
    (s, o, id, result)
}

fn exact_round(s: &mut Session, o: ObjectId, r: f64) -> Value {
    let mut params = radius(r);
    params["propagate"] = json!("none");
    blend(s, o, FILLET, &[BACK_LEFT_UPRIGHT], params)
}

fn assert_nothing_dropped(result: &Value) {
    assert_eq!(listed(result, "removed_blends"), Vec::<u64>::new());
    assert_eq!(listed(result, "converted_blends"), Vec::<u64>::new());
}

#[test]
fn a_round_that_spreads_an_exact_chamfer_names_it_in_extended_blends() {
    let (mut s, o, chamfer, first) = exact_chamfer(Facing::Top);
    assert_eq!(listed(&first, "extended_blends"), Vec::<u64>::new());
    let result = exact_round(&mut s, o, 2.0);
    assert!(!left_top_sharp(&s, o), "premise: the chamfer spread");
    assert_nothing_dropped(&result);
    assert_eq!(listed(&result, "extended_blends"), vec![chamfer]);
}

fn a_round_that_does_not_spread_the_chamfer_lists_nothing(facing: Facing) {
    let (mut s, o, _, first) = exact_chamfer(facing);
    assert_eq!(listed(&first, "extended_blends"), Vec::<u64>::new());
    let result = exact_round(&mut s, o, 2.0);
    assert!(left_top_sharp(&s, o), "premise: not spread");
    assert_eq!(listed(&result, "extended_blends"), Vec::<u64>::new());
}

#[test]
fn a_round_beside_a_back_facing_chamfer_lists_nothing() {
    a_round_that_does_not_spread_the_chamfer_lists_nothing(Facing::Back);
}

#[test]
fn a_round_beside_an_even_chamfer_lists_nothing() {
    a_round_that_does_not_spread_the_chamfer_lists_nothing(Facing::Even);
}

#[test]
fn a_blend_that_grows_by_following_is_not_listed() {
    let (mut s, o) = a_box();
    let mut params = json!({ "distances": [MM, 2.0 * MM] });
    params["primary"] = locator(&s, o, TOP_FACE);
    blend(&mut s, o, CHAMFER, &[BACK_TOP], params);
    let result = blend(&mut s, o, FILLET, &[BACK_LEFT_UPRIGHT], radius(2.0));
    assert!(!left_top_sharp(&s, o), "premise: the chamfer followed");
    assert_eq!(listed(&result, "extended_blends"), Vec::<u64>::new());
}

#[test]
fn a_resize_of_a_neighbor_that_spreads_a_chamfer_names_it() {
    let (mut s, o, chamfer, _) = exact_chamfer(Facing::Top);
    let before = blends_on(&s, o);
    let round = made(&exact_round(&mut s, o, 0.5), &before);
    assert!(left_top_sharp(&s, o), "premise: not spread yet");
    let face = blend_face(&s, o, round);
    let result = ok(
        s.call(RESIZE, json!({ "face": face, "radius": 2.0 * MM })),
        RESIZE,
    );
    assert!(!left_top_sharp(&s, o), "premise: spread now");
    assert_nothing_dropped(&result);
    assert_eq!(listed(&result, "extended_blends"), vec![chamfer]);
}

#[test]
fn a_chamfer_that_spreads_by_its_own_resize_is_named() {
    let (mut s, o, chamfer, _) = exact_chamfer(Facing::Top);
    exact_round(&mut s, o, 1.0);
    assert!(left_top_sharp(&s, o), "premise: not spread yet");
    let face = blend_face(&s, o, chamfer);
    let result = ok(
        s.call(RESIZE, json!({ "face": face, "distances": [0.5 * MM, MM] })),
        RESIZE,
    );
    assert!(!left_top_sharp(&s, o), "premise: spread now");
    assert_eq!(listed(&result, "extended_blends"), vec![chamfer]);
}

#[test]
fn a_resize_that_spreads_nothing_lists_nothing() {
    let (mut s, o, chamfer, _) = exact_chamfer(Facing::Even);
    let face = blend_face(&s, o, chamfer);
    let result = ok(
        s.call(RESIZE, json!({ "face": face, "distance": MM })),
        RESIZE,
    );
    assert_eq!(listed(&result, "extended_blends"), Vec::<u64>::new());
}

#[test]
fn a_removal_reports_the_kernels_extended_list() {
    let (mut s, o, _, _) = exact_chamfer(Facing::Top);
    let before = blends_on(&s, o);
    let round = made(&exact_round(&mut s, o, 2.0), &before);
    let mut probe = s.doc.clone();
    let (effects, _) = probe
        .remove_blend_reported(o, BlendId(round.try_into().unwrap()))
        .expect("the round is removed");
    assert_eq!(effects.extended, []);
    let face = blend_face(&s, o, round);
    let result = ok(s.call(REMOVE, json!({ "face": face })), REMOVE);
    assert_eq!(listed(&result, "extended_blends"), ids(&effects.extended));
}

// ─────────────────────────────────────────────────────────────── schemas

fn result_schema(method: &str) -> Value {
    REGISTRY
        .get(method)
        .unwrap_or_else(|| panic!("{method} is registered"))
        .result_schema
        .clone()
}

fn requires(schema: &Value, key: &str) -> bool {
    schema["required"]
        .as_array()
        .is_some_and(|r| r.iter().any(|k| k == key))
}

#[test]
fn the_result_schemas_declare_extended_blends_as_they_do_converted_blends() {
    for method in [FILLET, CHAMFER, RESIZE, REMOVE] {
        let schema = result_schema(method);
        let extended = &schema["properties"]["extended_blends"];
        assert_eq!(extended["type"], "array", "{method}: {schema}");
        assert_eq!(extended["items"]["type"], "integer", "{method}: {schema}");
        assert!(
            extended["description"]
                .as_str()
                .is_some_and(|d| !d.is_empty()),
            "{method}: {schema}"
        );
        assert_eq!(
            requires(&schema, "extended_blends"),
            requires(&schema, "converted_blends"),
            "{method}: {schema}"
        );
    }
}

/// Push/Pull never extends a blend, and its result does not carry the list.
#[test]
fn the_push_pull_result_schema_has_no_extended_blends() {
    let schema = result_schema("hew.solid.push_pull");
    assert!(
        schema["properties"].get("converted_blends").is_some(),
        "{schema}"
    );
    assert!(
        schema["properties"].get("extended_blends").is_none(),
        "{schema}"
    );
}
