//! `hew.solid.fillet` and `hew.solid.chamfer` with the default propagation,
//! where a tangent chain runs round the flat end of an earlier blend: each
//! picked edge takes the longest chain its click offers
//! (`Object::pick_candidates`) that reaches the size asked, and where none
//! does the refusal names the largest size the shortest one takes.
//!
//! The models are those under `corpus/curves/`. The box is 100 x 60 x 40 mm
//! with one corner at the origin. Lengths are meters.
//!
//! The blend commands are Preview features, so the whole file is compiled
//! into a preview build only.
#![cfg(hew_preview)]

use kernel::{
    BlendProfile, BlendSpec, CornerStyle, EntityRef, ObjectId, PickCandidate, Point3,
    WatertightState,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

mod common;
use common::edge_reading::check_edge_classes;
use common::*;

const MM: f64 = 1e-3;
const FILLET: &str = "hew.solid.fillet";
const CHAMFER: &str = "hew.solid.chamfer";

/// The middle of a box edge, millimeters.
type Click = [f64; 3];

const ALONG_X: Click = [50.0, 0.0, 40.0];
const ALONG_Y: Click = [0.0, 30.0, 40.0];
const ALONG_Y_FAR: Click = [100.0, 30.0, 40.0];
const UPRIGHT: Click = [0.0, 0.0, 20.0];

const PAIRS: [(Click, Click); 3] = [(ALONG_X, ALONG_Y), (ALONG_X, UPRIGHT), (UPRIGHT, ALONG_X)];

fn load(name: &str) -> Model {
    let path = corpus_dir().join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The one object of a built model.
fn only_object(s: &Session) -> ObjectId {
    let ids = s.doc.live_object_ids();
    assert_eq!(ids.len(), 1, "a one-object model");
    ids[0]
}

fn public(s: &Session, id: ObjectId) -> String {
    let entity = EntityRef::Object(id);
    let sid = s
        .doc
        .sid_of(&entity)
        .expect("a live object has a stable id");
    api::ids::public_id(&entity, sid)
}

fn meters(p: Click) -> [f64; 3] {
    p.map(|v| v * MM)
}

/// Calls `method` on the edges of `object` through the points of `at`.
/// `size` is the radius or distance, meters.
fn blend(
    s: &mut Session,
    method: &str,
    at: &[Click],
    size: f64,
    propagate: bool,
) -> Result<(), (String, Value)> {
    let locators = at.iter().map(|&p| json!({ "at": meters(p) })).collect();
    blend_located(s, method, locators, size, propagate)
}

/// [`blend`] on edges located any way, the object left unsaid.
fn blend_located(
    s: &mut Session,
    method: &str,
    mut edges: Vec<Value>,
    size: f64,
    propagate: bool,
) -> Result<(), (String, Value)> {
    let object = public(s, only_object(s));
    for e in &mut edges {
        e["object"] = json!(object);
    }
    let mut params = json!({ "edges": edges });
    let key = if method == CHAMFER {
        "distance"
    } else {
        "radius"
    };
    params[key] = json!(size);
    if !propagate {
        params["propagate"] = json!("none");
    }
    match s.call(method, params) {
        Called::Ok(_) => Ok(()),
        Called::Refused(code, detail) => Err((code, detail)),
        Called::Broken(why) => panic!("{method}: {why}"),
    }
}

fn must(s: &mut Session, method: &str, at: &[Click], size: f64, propagate: bool) {
    blend(s, method, at, size, propagate)
        .unwrap_or_else(|(code, detail)| panic!("{method} {size} at {at:?}: {code} {detail}"));
}

/// The box with `at` rounded at 0.5 mm.
fn half_round(at: Click) -> Session {
    let mut s = Session::build(&load("box"), "box");
    must(&mut s, FILLET, &[at], 0.5 * MM, true);
    s
}

fn assert_same_solid(got: &Session, want: &Session, what: &str) {
    let g = got.doc.object(only_object(got)).unwrap();
    let w = want.doc.object(only_object(want)).unwrap();
    g.validate().unwrap_or_else(|e| panic!("{what}: {e:?}"));
    assert_eq!(g.watertight(), WatertightState::Watertight, "{what}");
    assert!(
        kernel::same_geometry_for_test(g, w, 1e-9),
        "{what}: the solids differ"
    );
}

#[test]
fn a_one_millimeter_fillet_beside_a_half_millimeter_one_takes_the_edge_alone() {
    for (first, second) in PAIRS {
        let mut got = half_round(first);
        must(&mut got, FILLET, &[second], MM, true);
        let mut want = half_round(first);
        must(&mut want, FILLET, &[second], MM, false);
        assert_same_solid(&got, &want, &format!("{first:?} then {second:?}"));
    }
}

#[test]
fn a_one_millimeter_chamfer_beside_a_half_millimeter_round_takes_the_edge_alone() {
    for (first, second) in PAIRS {
        let mut got = half_round(first);
        must(&mut got, CHAMFER, &[second], MM, true);
        let mut want = half_round(first);
        must(&mut want, CHAMFER, &[second], MM, false);
        assert_same_solid(&got, &want, &format!("{first:?} then {second:?}"));
    }
}

/// The middle of every edge of the chain a click at `at` picks, millimeters.
fn chain_at(s: &Session, at: Click) -> Vec<Click> {
    let obj = s.doc.object(only_object(s)).unwrap();
    let p = meters(at);
    let p = Point3::new(p[0], p[1], p[2]);
    let clicked = obj
        .sharp_edges()
        .into_iter()
        .find(|&e| {
            let (a, b) = obj.edge_endpoints(e).unwrap();
            api::geom::point_segment_distance(p, a, b).0 < 1e-9
        })
        .expect("the edge");
    obj.picked_edge(clicked, true)
        .into_iter()
        .map(|e| {
            let (a, b) = obj.edge_endpoints(e).unwrap();
            let m = a + (b - a) * 0.5;
            [m.x / MM, m.y / MM, m.z / MM]
        })
        .collect()
}

#[test]
fn a_fillet_the_whole_chain_reaches_still_takes_the_whole_chain() {
    for (first, second) in PAIRS {
        let mut got = half_round(first);
        must(&mut got, FILLET, &[second], 0.4 * MM, true);
        let mut want = half_round(first);
        let chain = chain_at(&want, second);
        assert_eq!(chain.len(), 8);
        must(&mut want, FILLET, &chain, 0.4 * MM, false);
        assert_same_solid(&got, &want, &format!("{first:?} then {second:?}"));
    }
}

#[test]
fn a_fillet_no_chain_reaches_names_the_largest_size_of_the_edge_alone() {
    let mut s = half_round(ALONG_X);
    let before = s.doc.state_hash();
    let (code, detail) =
        blend(&mut s, FILLET, &[ALONG_Y], 100.0 * MM, true).expect_err("no round of 100 mm fits");
    assert_eq!(code, "radius_too_large", "{detail}");
    let max = detail["max"].as_f64().expect("a largest size");
    assert!(max > 39.9 * MM && max <= 40.0 * MM, "{detail}");
    assert_eq!(s.doc.state_hash(), before);
    must(&mut s, FILLET, &[ALONG_Y], max, true);
}

#[test]
fn each_of_several_picked_edges_takes_its_own_chain() {
    let both = [ALONG_Y, ALONG_Y_FAR];
    for size in [0.8, 1.0] {
        let mut got = half_round(ALONG_X);
        must(&mut got, FILLET, &both, size * MM, true);
        let mut want = half_round(ALONG_X);
        must(&mut want, FILLET, &both, size * MM, false);
        assert_same_solid(&got, &want, &format!("both ends at {size} mm"));
    }
}

/// An edge's two ends, from `(x,y,z)-(x,y,z)` in millimeters.
fn segment(text: &str) -> (Point3, Point3) {
    let point = |p: &str| {
        let v: Vec<f64> = p
            .trim_matches(['(', ')'])
            .split(',')
            .map(|s| s.parse::<f64>().unwrap_or_else(|_| panic!("{text}")) * MM)
            .collect();
        assert_eq!(v.len(), 3, "{text}");
        Point3::new(v[0], v[1], v[2])
    };
    let (a, b) = text.split_once(")-(").unwrap_or_else(|| panic!("{text}"));
    (point(a), point(b))
}

/// What is wrong with a 0.5 mm round on `first` and then a 1 mm round
/// clicked where the middle of `second` was, if anything.
fn pair(s: &mut Session, first: (Point3, Point3), second: (Point3, Point3)) -> Option<String> {
    let xyz = |p: Point3| json!([p.x, p.y, p.z]);
    let whole = json!({ "from": xyz(first.0), "to": xyz(first.1) });
    if let Err((code, detail)) = blend_located(s, FILLET, vec![whole], 0.5 * MM, true) {
        return Some(format!("first: {code} {detail}"));
    }
    let before = s.doc.object(only_object(s)).unwrap().clone();
    let middle = json!({ "at": xyz(second.0 + (second.1 - second.0) * 0.5) });
    if let Err((code, detail)) = blend_located(s, FILLET, vec![middle], MM, true) {
        return Some(format!("second: {code} {detail}"));
    }
    let after = s.doc.object(only_object(s)).unwrap();
    if let Err(e) = after.validate() {
        return Some(format!("invalid: {e:?}"));
    }
    if after.watertight() != WatertightState::Watertight {
        return Some("not watertight".into());
    }
    check_edge_classes(after, Some(&before), None)
}

#[test]
fn a_larger_second_round_builds_on_every_corpus_pair_that_met_a_rim_radius() {
    let text = include_str!("fixtures/larger_second_round_pairs.tsv");
    let mut built: BTreeMap<&str, Session> = BTreeMap::new();
    let mut rows = 0;
    let mut problems = Vec::new();
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let (model, picked) = line.split_once('\t').expect("model and picks");
        let (first, second) = picked
            .strip_prefix("edge ")
            .and_then(|p| p.split_once(" then "))
            .expect("two edges");
        let s = built
            .entry(model)
            .or_insert_with(|| Session::build(&load(model), model));
        let (depth, hash) = (s.doc.undo_depth(), s.doc.state_hash());
        rows += 1;
        if let Some(why) = pair(s, segment(first), segment(second)) {
            problems.push(format!("{line}: {why}"));
        }
        while s.doc.undo_depth() > depth {
            s.doc.undo().expect("a blend undoes");
        }
        assert_eq!(s.doc.state_hash(), hash, "{line}: undo");
    }
    assert_eq!(rows, 216);
    assert!(
        problems.is_empty(),
        "{} of {rows} rows:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

#[test]
fn on_every_corpus_model_a_click_offers_exactly_the_picked_chain() {
    let mut files: Vec<_> = std::fs::read_dir(corpus_dir())
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    let mut edges = 0;
    for path in files {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let s = Session::build(&load(&name), &name);
        for id in s.doc.live_object_ids() {
            assert!(
                s.doc.blend_features(id).unwrap().is_empty(),
                "{name}: the model as built has a blend"
            );
            let obj = s.doc.object(id).unwrap();
            for e in obj.sharp_edges() {
                edges += 1;
                for propagate in [true, false] {
                    for profile in [
                        BlendProfile::Round {
                            radius: MM,
                            segments: 6,
                        },
                        BlendProfile::Chamfer {
                            setback_a: MM,
                            setback_b: MM,
                        },
                    ] {
                        let like = BlendSpec {
                            pick: None,
                            edges: Vec::new(),
                            profile,
                            primary: None,
                            corners: CornerStyle::Default,
                            stops: None,
                            handles: Vec::new(),
                        };
                        assert_eq!(
                            obj.pick_candidates(e, propagate, &like),
                            vec![PickCandidate {
                                edges: obj.picked_edge(e, propagate),
                                max: None,
                            }],
                            "{name}: {e:?}, propagate {propagate}"
                        );
                    }
                }
            }
        }
    }
    assert!(edges > 0);
}

// Stops and radius handles are measured from the start of the chain the
// click picks, so a command that carries them keeps that chain at every size.

/// A model after a command, and what the command answered.
type Ran = (Session, Result<(), (String, Value)>);

/// What a 12 mm fillet with `extra` parameters does to the box with its
/// upright edge rounded at 10 mm: asked with the click beside that round,
/// and with every edge of the click's whole chain named.
fn clicked_and_named(extra: &Value) -> [Ran; 2] {
    let outcome = |named: bool| {
        let mut s = Session::build(&load("box"), "box");
        must(&mut s, FILLET, &[UPRIGHT], 10.0 * MM, true);
        let chain = chain_at(&s, ALONG_X);
        assert_eq!(chain.len(), 8);
        let at = if named { chain } else { vec![ALONG_X] };
        let object = public(&s, only_object(&s));
        let edges: Vec<Value> = at
            .iter()
            .map(|&p| json!({ "at": meters(p), "object": object }))
            .collect();
        let mut params = extra.clone();
        params["edges"] = json!(edges);
        params["radius"] = json!(12.0 * MM);
        if named {
            params["propagate"] = json!("none");
        }
        let got = match s.call(FILLET, params) {
            Called::Ok(_) => Ok(()),
            Called::Refused(code, detail) => Err((code, detail)),
            Called::Broken(why) => panic!("{why}"),
        };
        (s, got)
    };
    [outcome(false), outcome(true)]
}

#[test]
fn a_fillet_with_stops_keeps_the_whole_chain_its_stops_are_measured_along() {
    let stops = json!({ "stops": { "start": 25.0 * MM, "end": 25.0 * MM } });
    let [(got, clicked), (want, named)] = clicked_and_named(&stops);
    assert_eq!(named, Ok(()), "the whole chain takes these stops");
    assert_eq!(clicked, Ok(()));
    assert_same_solid(&got, &want, "stops 25 mm from each end");
}

#[test]
fn a_fillet_with_radius_handles_keeps_the_whole_chain_its_handles_are_measured_along() {
    let handles = json!({ "handles": [{ "at": 50.0 * MM, "radius": 12.0 * MM }] });
    let [(got, clicked), (want, named)] = clicked_and_named(&handles);
    assert_eq!(clicked, named);
    assert_eq!(got.doc.state_hash(), want.doc.state_hash());
}
