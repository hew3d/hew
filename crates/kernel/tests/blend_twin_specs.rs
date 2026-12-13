//! Executable specs for one rule about every command that starts from a
//! blend record: which face takes a blend's first side does not depend on
//! how the solid is stored. Each history is compared with renumbered and
//! reopened copies of itself (`common/blend_twin.rs`) over its rows, Resize
//! to the same profile and across mirror-image and sided profiles, Remove,
//! each of those on every neighbor, Push/Pull on a facet, and the next
//! command of the history where its sides are named or do not matter.
//!
//! The box is 100 x 60 x 40 mm with a corner at the origin; the posts are
//! described where their histories are.

use std::sync::Arc;

use crate::blend_history_intact_specs::{
    self as intact, Cmd, along, chamfer, facing, mm, one, round,
};
use crate::blend_named_face_specs as named;
use crate::blend_reload_side_rulings_specs::{self as rulings, Side};
use crate::blend_reload_sides_specs as sides;
use crate::common;

use common::blend_twin::{self as twin, Op};
use common::curves::*;
use kernel::{
    BlendId, BlendProfile, BlendSpec, CornerStyle, Document, ObjectId, Point3, Transform, Vec3,
};
use serde_json::json;

struct Case {
    name: String,
    doc: Document,
    object: ObjectId,
    more: Vec<Op>,
}

fn case(name: impl Into<String>, (doc, object): (Document, ObjectId)) -> Case {
    Case {
        name: name.into(),
        doc,
        object,
        more: Vec::new(),
    }
}

/// Fails with every difference of every case.
fn report(cases: Vec<Case>) {
    let count = cases.len();
    let mut failures = Vec::new();
    let mut bad = 0;
    for c in cases {
        let found = twin::faults(&c.doc, c.object, &c.more);
        bad += usize::from(!found.is_empty());
        failures.extend(found.into_iter().map(|f| format!("{}: {f}", c.name)));
    }
    assert!(
        failures.is_empty(),
        "{} differences in {bad} of {count} histories\n{}",
        failures.len(),
        failures.join("\n")
    );
}

fn history(name: &str, cmds: &[Cmd]) -> Case {
    case(name, intact::run(cmds))
}

/// Whether a command's own blend is the same however the solid is stored:
/// its side is named, or its profile has no sides to tell apart.
fn stored_alike(c: &Cmd) -> bool {
    c.primary.is_some()
        || match c.profile {
            BlendProfile::Round { .. } => true,
            BlendProfile::Chamfer {
                setback_a,
                setback_b,
            } => setback_a == setback_b,
            _ => false,
        }
}

/// Each later command of `cmds` applied to the history before it: the
/// earlier blends it re-solves come out of their records.
fn next_commands(histories: &[(String, Vec<Cmd>)]) {
    let mut failures = Vec::new();
    for (name, cmds) in histories {
        for k in 1..cmds.len() {
            if !stored_alike(&cmds[k]) {
                continue;
            }
            let (doc, o) = intact::run(&cmds[..k]);
            let c = cmds[k].clone();
            let op = Op::Run(
                format!("command {}", k + 1),
                Arc::new(move |d: &mut Document, o| intact::try_blend(d, o, &c)),
            );
            failures.extend(
                twin::check(&doc, o, &op)
                    .into_iter()
                    .map(|f| format!("{name}: {f}")),
            );
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

// ─────────────────────────────────────────────── the hook the twins are made by

#[test]
fn reference_the_renumbered_twin_is_the_same_solid_stored_another_way() {
    let (doc, o) = intact::run(&intact::chamfer_and_two_rounds(intact::top()));
    let was = doc.object(o).unwrap();
    for seed in [1, 2, 3] {
        let now = was.renumbered_for_test(seed);
        assert_valid_solid(&now);
        assert!(intact::same(was, &now));
        assert_eq!(was.faces().len(), now.faces().len());
        assert_eq!(was.edges().len(), now.edges().len());
        let ends = |obj: &kernel::Object| -> Vec<(Point3, Point3)> {
            obj.edges()
                .keys()
                .map(|e| obj.edge_endpoints(e).unwrap())
                .collect()
        };
        let (a, b) = (ends(was), ends(&now));
        let near = |p: Point3, q: Point3| p.approx_eq(q, 1e-9);
        assert!(
            a.iter()
                .zip(&b)
                .any(|(x, y)| !(near(x.0, y.0) && near(x.1, y.1))
                    && !(near(x.0, y.1) && near(x.1, y.0))),
            "seed {seed}: the edges keep their order"
        );
        let turned = a
            .iter()
            .filter(|x| b.iter().any(|y| near(x.0, y.1) && near(x.1, y.0)))
            .count();
        assert!(
            turned > a.len() / 4 && turned < 3 * a.len() / 4,
            "seed {seed}: {turned} of {} edges turned",
            a.len()
        );
        let normals = |obj: &kernel::Object| -> Vec<Vec3> {
            obj.faces().values().map(|f| f.plane.normal()).collect()
        };
        assert!(
            normals(was)
                .iter()
                .zip(normals(&now))
                .any(|(p, q)| !p.approx_eq(q, 1e-9)),
            "seed {seed}: the faces keep their order"
        );
        let rows = |obj: &kernel::Object| {
            obj.blend_features()
                .iter()
                .map(|f| (f.id, f.intact, f.faces.len()))
                .collect::<Vec<_>>()
        };
        assert_eq!(rows(was).len(), rows(&now).len());
    }
}

// ───────────────────────────────────────────────── the short box histories

fn short_histories() -> Vec<(String, Vec<Cmd>)> {
    intact::every_history()
        .into_iter()
        .map(|(n, c, _)| (n, c))
        .collect()
}

fn short_history_cases(keep: impl Fn(&str) -> bool) -> Vec<Case> {
    short_histories()
        .iter()
        .filter(|(n, _)| keep(n))
        .map(|(n, c)| history(n, c))
        .collect()
}

#[test]
fn twin_chamfers_beside_rounds() {
    report(short_history_cases(|n| {
        !n.starts_with("the miter") && !n.starts_with("the corner") && n != "three chamfers"
    }));
}

#[test]
fn twin_the_miters() {
    report(short_history_cases(|n| n.starts_with("the miter")));
}

#[test]
fn twin_the_corner_orders() {
    report(short_history_cases(|n| n.starts_with("the corner")));
}

#[test]
fn twin_three_chamfers_and_removed_blends() {
    let mut cases = short_history_cases(|n| n == "three chamfers");
    let (mut doc, o) = intact::run(&[
        one(mm(0.0, 60.0, 20.0), chamfer(3.0, 3.0)),
        along(mm(100.0, 30.0, 40.0), chamfer(5.0, 5.0)),
        one(mm(50.0, 0.0, 40.0), round(2.0)),
        one(mm(0.0, 30.0, 0.0), round(1.0)),
    ]);
    for i in [2, 2, 0] {
        let id = intact::ids(&doc, o)[i];
        doc.remove_blend(o, id).unwrap();
    }
    let three = intact::every_history()
        .into_iter()
        .find(|h| h.0 == "three chamfers")
        .unwrap()
        .1;
    for c in &three[1..] {
        intact::try_blend(&mut doc, o, c).unwrap();
    }
    cases.push(case("after removed blends", (doc, o)));
    report(cases);
}

#[test]
fn twin_the_next_command_of_the_short_histories() {
    let mut all = short_histories();
    all.push((
        "a round of 2 then the back chamfer".into(),
        vec![named::rounded_upright(2.0), named::back_chamfer()],
    ));
    all.push((
        "a round of 2.5 then the back chamfer".into(),
        vec![named::rounded_upright(2.5), named::back_chamfer()],
    ));
    all.push(("four chamfers".into(), rulings::four_chamfers().to_vec()));
    all.extend(
        review_histories()
            .into_iter()
            .map(|(n, c)| (n.to_string(), c)),
    );
    next_commands(&all);
}

// ─────────────────────────────────────────────────────────── saved files

fn opened(name: &str, bytes: &[u8]) -> Case {
    let doc = Document::load(bytes).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let o = doc.visible_object_ids()[0];
    case(name, (doc, o))
}

const FILES: [&str; 4] = [
    "chamfer_and_two_rounds.hew",
    "turned_chamfer_and_two_rounds.hew",
    "two_chamfers_and_a_round.hew",
    "three_chamfers.hew",
];

#[test]
fn twin_the_older_files_without_sides() {
    report(
        FILES
            .iter()
            .map(|f| opened(&format!("v33 {f}"), &intact::fixture(f)))
            .collect(),
    );
}

#[test]
fn twin_the_pinned_files_with_sides() {
    report(
        sides::pinned()
            .iter()
            .map(|(f, _)| {
                opened(
                    &format!("pinned {f}"),
                    &sides::read_golden("blend_records_sides", f),
                )
            })
            .collect(),
    );
}

/// A file whose sides were set aside.
#[test]
fn twin_a_file_with_sides_set_aside() {
    let (doc, o, _, _) = rulings::loaded_with_a_leftover();
    report(vec![case("sides set aside", (doc, o))]);
}

/// A chamfer whose recorded sides disagree along one run, so that it is
/// read from the geometry.
#[test]
fn twin_a_file_with_sides_that_do_not_fit() {
    let (mut doc, o) = intact::run(&[one(mm(100.0, 0.0, 20.0), round(10.0))]);
    let id = sides::blend_edges_at(
        &mut doc,
        o,
        &[mm(50.0, 0.0, 40.0)],
        true,
        chamfer(1.0, 2.0),
        intact::top(),
    )
    .unwrap();
    let bytes = doc.save();
    let segments = sides::record_edges(&bytes, u64::from(id.0));
    let at_x = 100.0 * intact::MM;
    let along_x = segments
        .iter()
        .position(|&[p, q]| (p.x - at_x).abs() < 1e-9 && (q.x - at_x).abs() < 1e-9)
        .expect("the chain reaches the edge at x = 100");
    let mut v = sides::good_item(&bytes);
    let at = v
        .as_array()
        .unwrap()
        .iter()
        .position(|e| e["id"].as_u64() == Some(u64::from(id.0)))
        .unwrap();
    let was = v[at]["a"][along_x].as_u64().unwrap();
    v[at]["a"][along_x] = json!(1 - was);
    report(vec![opened(
        "sides that disagree",
        &sides::with_sides(&bytes, v),
    )]);
}

// ──────────────────────────────────────────────── other box histories

#[test]
fn twin_uneven_chamfers_on_two_edges_apart() {
    let mut cases = Vec::new();
    for (a, b) in [(0, 2), (0, 10), (1, 3), (8, 10), (0, 6), (3, 9)] {
        let at = [sides::box_edges()[a], sides::box_edges()[b]];
        for primary in sides::faces_beside(at[0]) {
            let (mut doc, o) = intact::drawn_box();
            match sides::blend_edges_at(&mut doc, o, &at, false, chamfer(1.0, 2.0), primary) {
                Ok(_) => cases.push(case(format!("edges {a} and {b}, {primary:?}"), (doc, o))),
                Err(e) => panic!("edges {a} and {b}, {primary:?}: {e:?}"),
            }
        }
    }
    report(cases);
}

#[test]
fn twin_rounds_even_chamfers_and_a_turned_object() {
    let mut cases = vec![history(
        "rounds and even chamfers",
        &sides::mirrored_profiles_only(),
    )];
    let turn = Transform::rotation(Vec3::new(1.0, 1.0, 1.0), 2.0)
        .unwrap()
        .then(&Transform::translation(Vec3::new(0.3, -0.2, 0.1)));
    for (name, cmds) in [
        (
            "turned: a chamfer and two rounds",
            intact::chamfer_and_two_rounds(intact::top()),
        ),
        (
            "turned: the chamfer the other way",
            intact::chamfer_and_two_rounds(Vec3::new(0.0, 1.0, 0.0)),
        ),
        (
            "turned: the miter with a round",
            intact::a_round_and_two_uneven_chamfers(),
        ),
    ] {
        let (mut doc, o) = intact::run(&cmds);
        doc.transform_object(o, &turn).unwrap();
        cases.push(case(name, (doc, o)));
    }
    report(cases);
}

#[test]
fn twin_the_four_chamfers_and_removed_ids() {
    report(vec![
        history("four chamfers", &rulings::four_chamfers()),
        history(
            "three on separate edges",
            &[
                one(mm(50.0, 0.0, 40.0), chamfer(4.0, 9.0)),
                one(mm(0.0, 30.0, 40.0), chamfer(4.0, 9.0)),
                one(mm(0.0, 60.0, 20.0), chamfer(5.0, 5.0)),
            ],
        ),
    ]);
}

#[test]
fn twin_a_resize_that_may_leave_its_blend_plain() {
    let (doc, o, id, to) = rulings::resized_blend_may_end_plain();
    let mut c = case("chamfer, round, chamfer", (doc, o));
    c.more.push(Op::Resize(id, to));
    report(vec![c]);
}

#[test]
fn twin_even_chamfers_beside_a_neighbor_resized_uneven() {
    let mut cases = Vec::new();
    for (name, cmds, to) in [
        (
            "an even chamfer beside a round",
            vec![
                one(mm(0.0, 60.0, 20.0), round(6.0)),
                one(mm(0.0, 30.0, 40.0), chamfer(4.0, 4.0)),
            ],
            chamfer(2.0, 12.0),
        ),
        (
            "an even chamfer beside an uneven one, top",
            vec![
                facing(one(mm(0.0, 30.0, 40.0), chamfer(3.0, 9.0)), 0.0, 0.0, 1.0),
                one(mm(50.0, 0.0, 40.0), chamfer(4.0, 4.0)),
            ],
            chamfer(12.0, 2.0),
        ),
        (
            "an even chamfer beside an uneven one, side",
            vec![
                facing(one(mm(0.0, 30.0, 40.0), chamfer(3.0, 9.0)), -1.0, 0.0, 0.0),
                one(mm(50.0, 0.0, 40.0), chamfer(4.0, 4.0)),
            ],
            chamfer(12.0, 2.0),
        ),
    ] {
        let mut c = history(name, &cmds);
        c.more.push(Op::Resize(BlendId(2), to));
        cases.push(c);
    }
    report(cases);
}

/// One command on the top front and bottom back edges naming the top face,
/// which the bottom back run does not reach.
#[test]
fn twin_two_box_runs_with_one_named() {
    let mut cases = Vec::new();
    for (name, from, then) in [
        ("round", round(4.0), None),
        ("even chamfer", chamfer(4.0, 4.0), None),
        ("uneven chamfer", chamfer(3.0, 9.0), None),
        (
            "uneven chamfer rounded",
            chamfer(3.0, 9.0),
            Some(round(4.0)),
        ),
    ] {
        for flipped in [false, true] {
            let (mut doc, o) = intact::drawn_box();
            let obj = doc.object(o).unwrap();
            let top_front = intact::edge_through(obj, mm(50.0, 0.0, 40.0));
            let bottom_back = intact::edge_through(obj, mm(50.0, 60.0, 0.0));
            let (f, g) = obj.edge_faces_for_test(top_front).unwrap();
            let top_face = [f, g]
                .into_iter()
                .find(|&f| {
                    obj.faces()[f]
                        .plane
                        .normal()
                        .approx_eq(Vec3::new(0.0, 0.0, 1.0), 1e-9)
                })
                .unwrap();
            let mut edges = vec![top_front, bottom_back];
            if flipped {
                edges.reverse();
            }
            let spec = BlendSpec {
                pick: None,
                edges,
                profile: from.clone(),
                primary: Some(top_face),
                corners: CornerStyle::Default,
                stops: None,
                handles: Vec::new(),
            };
            let id = doc.blend_edges(o, &spec).unwrap().0.blends[0];
            if let Some(p) = &then {
                doc.resize_blend(o, id, p).unwrap();
            }
            let mut c = case(format!("{name}, bottom first {flipped}"), (doc, o));
            c.more.push(Op::Resize(id, chamfer(2.0, 12.0)));
            cases.push(c);
        }
    }
    report(cases);
}

// ───────────────────────────────────────────────────────── the half posts

/// The half disc of radius 20 mm in 12 facets, extruded 30 mm: its whole
/// top rim blended in one command, naming the cap, a facet or nothing.
fn rim_arc(named: Option<Option<usize>>, profile: BlendProfile) -> (Document, ObjectId) {
    let (mut doc, o) = named::post();
    let obj = doc.object(o).unwrap();
    let primary = named.map(|n| match n {
        None => named::rim_edge(obj, 0).2,
        Some(i) => named::rim_edge(obj, i).1,
    });
    let spec = BlendSpec {
        pick: None,
        edges: (0..named::N).map(|i| named::rim_edge(obj, i).0).collect(),
        profile,
        primary,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    doc.blend_edges(o, &spec)
        .unwrap_or_else(|e| panic!("{named:?}: {e:?}"));
    (doc, o)
}

fn rim_arc_cases(names: &[Option<Option<usize>>], from: BlendProfile) -> Vec<Case> {
    names
        .iter()
        .map(|&n| {
            let mut c = case(
                format!("rim arc {}, named {n:?}", twin::short(&from)),
                rim_arc(n, from.clone()),
            );
            for to in [chamfer(2.0, 4.0), chamfer(1.0, 3.0), round(2.0)] {
                c.more.push(Op::Resize(BlendId(1), to));
            }
            c
        })
        .collect()
}

#[test]
fn twin_a_rim_arc_chamfer_named_on_the_cap_or_nothing() {
    report(rim_arc_cases(&[None, Some(None)], chamfer(2.0, 4.0)));
}

#[test]
fn twin_a_rim_arc_chamfer_named_on_a_facet() {
    let names: Vec<_> = (0..named::N).map(|i| Some(Some(i))).collect();
    report(rim_arc_cases(&names, chamfer(2.0, 4.0)));
}

#[test]
fn twin_a_rim_arc_round() {
    report(rim_arc_cases(
        &[Some(None), Some(Some(0)), Some(Some(5)), Some(Some(11))],
        round(2.0),
    ));
}

/// The D post of radius 0.5 m: an uneven chamfer on an upright, its first
/// side on the cylinder facet or the flat face, also read from a file
/// without sides.
#[test]
fn twin_a_post_chamfer_on_an_upright() {
    let mut cases = Vec::new();
    for y in [0.5, -0.5] {
        for side in [Side::Cylinder, Side::Flat] {
            let (doc, o, _) = rulings::chamfered_post(y, side);
            let bytes = rulings::stripped(&doc.save());
            cases.push(opened(&format!("{side:?} y {y}, without sides"), &bytes));
            cases.push(case(format!("{side:?} y {y}"), (doc, o)));
        }
    }
    report(cases);
}

#[test]
fn twin_a_post_chamfer_beside_a_round() {
    let mut cases = Vec::new();
    for (name, at) in rulings::neighbors() {
        for side in [Side::Cylinder, Side::Flat] {
            let (doc, o, made) = rulings::post_with_neighbor(at, Some(0.01), side)
                .unwrap_or_else(|e| panic!("{name} {side:?}: {e:?}"));
            let mut c = case(format!("{name}, {side:?}"), (doc, o));
            c.more.push(Op::Resize(
                made[0],
                BlendProfile::Round {
                    radius: 0.02,
                    segments: 6,
                },
            ));
            cases.push(c);
        }
    }
    report(cases);
}

fn sector_cases(from: BlendProfile, named: Option<Side>) -> Vec<Case> {
    let mut cases = Vec::new();
    for radii_first in [true, false] {
        for sweep in [90.0, 108.0] {
            for start in [0.0, 36.0, 90.0, 180.0, 270.0] {
                let angles = [f64::to_radians(start), f64::to_radians(start + sweep)];
                let (mut doc, o) = rulings::sector(start, sweep, radii_first);
                let id = rulings::blend_both_uprights(&mut doc, o, angles, from.clone(), named);
                let mut c = case(
                    format!("start {start}, sweep {sweep}, radii first {radii_first}"),
                    (doc, o),
                );
                c.more.push(Op::Resize(id, rulings::uneven(0.08, 0.03)));
                c.more.push(Op::ResizeTwice(
                    id,
                    BlendProfile::Round {
                        radius: 0.02,
                        segments: 6,
                    },
                    rulings::uneven(0.05, 0.02),
                ));
                cases.push(c);
            }
        }
    }
    cases
}

#[test]
fn twin_two_sector_uprights_chamfered_uneven() {
    report(sector_cases(rulings::uneven(0.05, 0.02), None));
}

#[test]
fn twin_two_sector_uprights_rounded_naming_a_facet_or_a_radius_face() {
    let from = BlendProfile::Round {
        radius: 0.02,
        segments: 6,
    };
    let mut cases = sector_cases(from.clone(), Some(Side::Cylinder));
    cases.extend(sector_cases(from, Some(Side::Flat)));
    report(cases);
}

#[test]
fn twin_two_sector_uprights_chamfered_even_naming_a_facet() {
    report(sector_cases(
        rulings::uneven(0.02, 0.02),
        Some(Side::Cylinder),
    ));
}

// ──────────────────────────────── rounded uprights beside the back edge

fn up(r: f64) -> Cmd {
    one(mm(0.0, 60.0, 20.0), round(r))
}

fn up_right(r: f64) -> Cmd {
    one(mm(100.0, 60.0, 20.0), round(r))
}

/// A chamfer on the back top edge naming the back wall or the top.
fn back(a: f64, b: f64, y: f64, z: f64) -> Cmd {
    facing(one(mm(50.0, 60.0, 40.0), chamfer(a, b)), 0.0, y, z)
}

fn review_histories() -> Vec<(&'static str, Vec<Cmd>)> {
    let wall = |a, b| back(a, b, 1.0, 0.0);
    let top = |a, b| back(a, b, 0.0, 1.0);
    let back_round = facing(one(mm(50.0, 60.0, 40.0), round(2.5)), 0.0, 1.0, 0.0);
    vec![
        ("up, back", vec![up(2.5), wall(1.0, 2.0)]),
        (
            "two ups, back",
            vec![up(2.5), up_right(2.5), wall(1.0, 2.0)],
        ),
        (
            "two ups, back on top",
            vec![up(3.0), up_right(3.0), top(2.0, 1.0)],
        ),
        ("back, up", vec![wall(1.0, 2.0), up(3.0)]),
        (
            "up, back round, up",
            vec![up(2.5), back_round, up_right(2.5)],
        ),
        ("up, back, up", vec![up(2.5), wall(1.0, 2.0), up_right(4.0)]),
        ("up, back 2 x 1", vec![up(2.5), wall(2.0, 1.0)]),
        ("up, back on top", vec![up(2.5), top(1.0, 2.0)]),
        (
            "two ups, back 2 x 1 on top",
            vec![up(2.5), up_right(2.5), top(2.0, 1.0)],
        ),
    ]
}

/// The sizes every blend of these histories is also resized to.
fn review_cases(name: &str, doc: Document, o: ObjectId) -> Case {
    let mut c = case(name, (doc, o));
    for id in intact::ids(&c.doc, o) {
        for p in [
            round(1.0),
            round(2.5),
            round(5.0),
            chamfer(1.0, 2.0),
            chamfer(2.0, 1.0),
            chamfer(3.0, 3.0),
            chamfer(30.0, 50.0),
        ] {
            c.more.push(Op::Resize(id, p));
        }
    }
    c
}

fn review(keep: &[&str]) {
    report(
        review_histories()
            .into_iter()
            .filter(|(n, _)| keep.contains(n))
            .map(|(n, cmds)| {
                let (d, o) = intact::run(&cmds);
                review_cases(n, d, o)
            })
            .collect(),
    );
}

#[test]
fn twin_a_rounded_upright_then_the_back_chamfer() {
    review(&["up, back", "up, back 2 x 1", "up, back on top"]);
}

#[test]
fn twin_two_rounded_uprights_then_the_back_chamfer() {
    review(&[
        "two ups, back",
        "two ups, back on top",
        "two ups, back 2 x 1 on top",
    ]);
}

#[test]
fn twin_the_back_edge_and_uprights_in_other_orders() {
    review(&["back, up", "up, back round, up", "up, back, up"]);
}

#[test]
fn twin_the_mirrored_rounded_upright_and_back_chamfer() {
    let (mut doc, o) = intact::run(&[up(2.5), back(1.0, 2.0, 1.0, 0.0)]);
    doc.transform_object(o, &Transform::scale(Vec3::new(-1.0, 1.0, 1.0)))
        .unwrap();
    report(vec![review_cases("mirrored", doc, o)]);
}

// ───────────────────────────── a Resize whose put-back merges the blend

/// A round on an upright, with the back top chamfer running on round it,
/// resized to that chamfer: the two become one blend. The report names the
/// blend that now covers the upright, and its faces; the preview lists the
/// rows the commit does.
fn merge_faults(cmds: &[Cmd]) -> Vec<String> {
    let (doc, o) = intact::run(cmds);
    let to = chamfer(1.0, 2.0);
    let id = intact::ids(&doc, o)[0];
    let mut failures = Vec::new();
    for mut t in twin::twins(&doc, o).unwrap() {
        let o = t.object;
        let name = t.name.clone();
        let preview = t.doc.resize_blend_preview(o, id, &to);
        let r = match t.doc.resize_blend(o, id, &to) {
            Ok((r, _)) => r,
            Err(e) => {
                failures.push(format!("{name}: {e:?}"));
                continue;
            }
        };
        let obj = t.doc.object(o).unwrap();
        assert_valid_solid(obj);
        // The foot of the chamfer's face down the upright.
        // Was (0, 59, 0) and (2, 60, 0): 1 mm on the x = 0 wall, 2 mm on
        // the back wall. Now (0, 58, 0) and (1, 60, 0): 2 mm on the x = 0
        // wall, 1 mm on the back wall, the same side A as the merged back
        // chamfer. Cause: a mirror-image record resized to a sided profile
        // reads its run's first segment from the lexicographically first
        // end, not in the direction its edge happened to be stored.
        let feet = [mm(0.0, 58.0, 0.0), mm(1.0, 60.0, 0.0)];
        let survivor = obj
            .faces()
            .values()
            .filter(|f| {
                let ring: Vec<Point3> = obj.loop_positions(f.outer_loop).collect();
                feet.iter()
                    .all(|p| ring.iter().any(|q| q.approx_eq(*p, 1e-9)))
            })
            .find_map(|f| f.blend.map(|t| t.id));
        let Some(survivor) = survivor else {
            failures.push(format!("{name}: no blend covers the upright"));
            continue;
        };
        let rows = intact::rows(&t.doc, o);
        if !r.blends.contains(&survivor) {
            failures.push(format!(
                "{name}: blend {} covers the upright, the report names {:?}; rows {rows:?}",
                survivor.0, r.blends
            ));
        }
        if r.blends.iter().any(|b| !rows.iter().any(|x| x.id == *b)) {
            failures.push(format!(
                "{name}: the report names {:?}, the object lists {rows:?}",
                r.blends
            ));
        }
        let faces = twin::facets(obj, survivor);
        let missing = faces.iter().filter(|f| !r.new_faces.contains(f)).count();
        if missing > 0 {
            failures.push(format!(
                "{name}: the report lacks {missing} of the {} faces of blend {}",
                faces.len(),
                survivor.0
            ));
        }
        match preview {
            Ok(p) => {
                let listed = p.after.blend_features();
                if listed.len() != rows.len()
                    || listed
                        .iter()
                        .zip(&rows)
                        .any(|(a, b)| a.id != b.id || a.intact != b.intact)
                    || p.new_faces.len() != r.new_faces.len()
                {
                    failures.push(format!(
                        "{name}: the preview lists {:?} with {} new faces, the commit {rows:?} \
                         with {}",
                        listed.iter().map(|f| (f.id, f.intact)).collect::<Vec<_>>(),
                        p.new_faces.len(),
                        r.new_faces.len()
                    ));
                }
            }
            Err(e) => failures.push(format!("{name}: preview {e:?}")),
        }
    }
    failures
}

#[test]
fn a_resize_that_merges_its_blend_into_a_neighbor_reports_the_surviving_blend() {
    let failures = merge_faults(&[up(2.5), back(1.0, 2.0, 1.0, 0.0)]);
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
fn a_resize_that_merges_beside_a_second_round_reports_the_surviving_blend() {
    let failures = merge_faults(&[up(2.5), up_right(2.5), back(1.0, 2.0, 1.0, 0.0)]);
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

// ───────────────────────────────────── stopped blends on the long edges

/// The four edges of the box that run along x, as (y, z).
const LONG_EDGES: [(f64, f64); 4] = [(0.0, 40.0), (60.0, 40.0), (0.0, 0.0), (60.0, 0.0)];
const STOP: f64 = 30.0;

/// `profile` on the long edge at `(y, z)`, stopped `STOP` short of one end
/// of the chain, `primary` naming a face beside the edge or none.
fn stopped(
    (y, z): (f64, f64),
    stops: (f64, f64),
    profile: BlendProfile,
    primary: Option<Vec3>,
) -> (Document, ObjectId) {
    let (mut doc, o) = intact::drawn_box();
    let obj = doc.object(o).unwrap();
    let edge = intact::edge_through(obj, mm(50.0, y, z));
    let primary = primary.map(|n| {
        let (f, g) = obj.edge_faces_for_test(edge).unwrap();
        [f, g]
            .into_iter()
            .find(|&f| obj.faces()[f].plane.normal().approx_eq(n, 1e-9))
            .expect("a face beside the edge")
    });
    let spec = BlendSpec {
        pick: None,
        edges: vec![edge],
        profile,
        primary,
        corners: CornerStyle::Default,
        stops: Some(kernel::BlendStops {
            start: stops.0 * intact::MM,
            end: stops.1 * intact::MM,
        }),
        handles: Vec::new(),
    };
    doc.blend_edges(o, &spec)
        .unwrap_or_else(|e| panic!("({y}, {z}) stops {stops:?}: {e:?}"));
    assert_valid_solid(doc.object(o).unwrap());
    (doc, o)
}

fn has_vertex(doc: &Document, o: ObjectId, x: f64, y: f64, z: f64) -> bool {
    doc.object(o)
        .unwrap()
        .vertices()
        .values()
        .any(|v| v.position.approx_eq(mm(x, y, z), 1e-9))
}

/// The end of the long edge, as its x, whose corner the blend left in
/// place.
fn sharp_end(doc: &Document, o: ObjectId, (y, z): (f64, f64)) -> f64 {
    let kept: Vec<f64> = [0.0, 100.0]
        .into_iter()
        .filter(|&x| has_vertex(doc, o, x, y, z))
        .collect();
    assert_eq!(kept.len(), 1, "({y}, {z}): one end of the edge is sharp");
    kept[0]
}

/// How the blend on the long edge at `(y, z)` differs from one with these
/// setbacks (either way round) whose stop is at the end `at`: the corner
/// there stays, the edge stays sharp up to the longer setback short of the
/// stop, the section stands at the stop and runs out of the other end.
fn stop_fault(
    doc: &Document,
    o: ObjectId,
    (y, z): (f64, f64),
    at: f64,
    setbacks: (f64, f64),
) -> Option<String> {
    let has = |x, y, z| has_vertex(doc, o, x, y, z);
    let toward = if at == 0.0 { 1.0 } else { -1.0 };
    let far = 100.0 - at;
    let station = at + toward * STOP;
    let apex = station - toward * setbacks.0.max(setbacks.1);
    let inward_y = if y == 0.0 { 1.0 } else { -1.0 };
    let inward_z = if z == 0.0 { 1.0 } else { -1.0 };
    let section = |x: f64, (on_z, on_y): (f64, f64)| {
        has(x, y + inward_y * on_z, z) && has(x, y, z + inward_z * on_y)
    };
    let stands = [setbacks, (setbacks.1, setbacks.0)]
        .into_iter()
        .any(|s| section(station, s) && section(far, s));
    let ok = has(at, y, z) && has(apex, y, z) && !has(far, y, z) && stands;
    (!ok).then(|| {
        let mut on_edge: Vec<f64> = doc
            .object(o)
            .unwrap()
            .vertices()
            .values()
            .map(|v| v.position)
            .filter(|p| (p.y - y * intact::MM).abs() < 1e-9 && (p.z - z * intact::MM).abs() < 1e-9)
            .map(|p| (p.x / intact::MM * 1e4).round() / 1e4)
            .collect();
        on_edge.sort_by(f64::total_cmp);
        format!(
            "wants the stop at x = {at} (sharp to {apex}, section at {station}), vertices left \
             on the edge at x = {on_edge:?}"
        )
    })
}

fn stopped_resize_faults(to: BlendProfile, setbacks: (f64, f64)) -> Vec<String> {
    let mut failures = Vec::new();
    for edge in LONG_EDGES {
        for stops in [(STOP, 0.0), (0.0, STOP)] {
            let what = format!("edge {edge:?}, stops {stops:?}");
            let (doc, o) = stopped(edge, stops, intact::round(4.0), None);
            let at = sharp_end(&doc, o, edge);
            if let Some(f) = stop_fault(&doc, o, edge, at, (4.0, 4.0)) {
                failures.push(format!("{what}, as made: {f}"));
            }
            let id = intact::ids(&doc, o)[0];
            for mut t in twin::twins(&doc, o).unwrap() {
                let o = t.object;
                let what = format!("{what}, {}", t.name);
                if let Err(e) = t.doc.resize_blend(o, id, &to) {
                    failures.push(format!("{what}: {e:?}"));
                    continue;
                }
                assert_valid_solid(t.doc.object(o).unwrap());
                if let Some(f) = stop_fault(&t.doc, o, edge, at, setbacks) {
                    failures.push(format!("{what}: {f}"));
                    continue;
                }
                // The chamfer's own record keeps it there too.
                let mut again = intact::reopened(&t.doc);
                let again_o = again.visible_object_ids()[0];
                for (how, d, o) in [
                    ("then back to the round", &mut t.doc, o),
                    ("reopened, then back to the round", &mut again, again_o),
                ] {
                    if let Err(e) = d.resize_blend(o, id, &intact::round(4.0)) {
                        failures.push(format!("{what}, {how}: {e:?}"));
                    } else if let Some(f) = stop_fault(d, o, edge, at, (4.0, 4.0)) {
                        failures.push(format!("{what}, {how}: {f}"));
                    }
                }
            }
        }
    }
    failures
}

#[test]
fn a_stopped_round_resized_to_an_uneven_chamfer_keeps_its_stop_end() {
    let failures = stopped_resize_faults(chamfer(3.0, 9.0), (3.0, 9.0));
    assert!(
        failures.is_empty(),
        "{} differences\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn a_stopped_round_resized_to_the_chamfer_the_other_way_keeps_its_stop_end() {
    let failures = stopped_resize_faults(chamfer(9.0, 3.0), (9.0, 3.0));
    assert!(
        failures.is_empty(),
        "{} differences\n{}",
        failures.len(),
        failures.join("\n")
    );
}

fn stopped_cases(profile: BlendProfile, primary: fn(f64) -> Option<Vec3>) -> Vec<Case> {
    let mut cases = Vec::new();
    for edge in LONG_EDGES {
        for stops in [(STOP, 0.0), (0.0, STOP)] {
            let mut c = case(
                format!("{} on {edge:?}, stops {stops:?}", twin::short(&profile)),
                stopped(edge, stops, profile.clone(), primary(edge.1)),
            );
            for to in [chamfer(3.0, 9.0), chamfer(9.0, 3.0)] {
                c.more.push(Op::Resize(BlendId(1), to.clone()));
                c.more
                    .push(Op::ResizeTwice(BlendId(1), to, intact::round(4.0)));
            }
            cases.push(c);
        }
    }
    cases
}

#[test]
fn twin_stopped_rounds_on_the_long_edges() {
    report(stopped_cases(intact::round(4.0), |_| None));
}

#[test]
fn twin_stopped_even_chamfers_on_the_long_edges() {
    report(stopped_cases(chamfer(4.0, 4.0), |_| None));
}

#[test]
fn twin_stopped_uneven_chamfers_on_the_long_edges() {
    report(stopped_cases(chamfer(3.0, 9.0), |z| {
        Some(if z == 0.0 {
            intact::top() * -1.0
        } else {
            intact::top()
        })
    }));
}

// ──────────────────────── a command that merges beside a run nothing names

/// A 2 x 4 chamfer on the top front edge, 2 mm on the top.
fn top_front_chamfered() -> (Document, ObjectId) {
    intact::run(&[facing(
        one(mm(50.0, 0.0, 40.0), chamfer(2.0, 4.0)),
        0.0,
        0.0,
        1.0,
    )])
}

/// One command on the top right edge and the box edge `far`, naming the
/// top, which does not border `far`. `far_first` lists `far` first.
fn right_and_far(
    doc: &mut Document,
    o: ObjectId,
    far: usize,
    far_first: bool,
    profile: BlendProfile,
) -> Result<BlendId, kernel::DocumentError> {
    let obj = doc.object(o).unwrap();
    let mut at = [sides::box_edges()[1], sides::box_edges()[far]];
    if far_first {
        at.reverse();
    }
    let edges = at.map(|p| intact::edge_through(obj, p)).to_vec();
    let top = obj
        .faces()
        .iter()
        .find(|(_, f)| f.blend.is_none() && f.plane.normal().approx_eq(intact::top(), 1e-9))
        .map(|(f, _)| f)
        .expect("the top");
    let spec = BlendSpec {
        pick: None,
        edges,
        profile,
        primary: Some(top),
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    doc.blend_edges(o, &spec).map(|(r, _)| r.blends[0])
}

/// The bottom front, bottom back, bottom left and back left upright edges:
/// none borders the top or meets the two top edges.
const FAR_EDGES: [usize; 4] = [4, 6, 7, 11];

/// The top front and top right chamfers merge, each with 2 mm on the top.
/// Nothing names the bottom back edge's side: the top borders neither of
/// its faces, no record holds it and it meets no edge that is named. So it
/// takes what a fresh command takes there, the face of the edge's own
/// half-edge, which on this solid is the back wall: 2 mm on the back, 4
/// on the bottom.
#[test]
fn a_fresh_chamfer_merging_with_a_neighbor_beside_a_far_edge_builds() {
    for far_first in [false, true] {
        let (mut doc, o) = top_front_chamfered();
        let id = right_and_far(&mut doc, o, 6, far_first, chamfer(2.0, 4.0))
            .unwrap_or_else(|e| panic!("far first {far_first}: {e:?}"));
        let obj = doc.object(o).unwrap();
        assert_valid_solid(obj);
        let listed = intact::rows(&doc, o);
        assert_eq!(
            listed,
            vec![intact::Row {
                id,
                kind: kernel::BlendKind::Chamfer,
                size: Some(2_000_000),
                intact: true,
            }]
        );
        assert_eq!(id, BlendId(1));
        let want = [
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 36.0],
            [0.0, 2.0, 40.0],
            [0.0, 56.0, 0.0],
            [0.0, 60.0, 2.0],
            [0.0, 60.0, 40.0],
            [98.0, 2.0, 40.0],
            [98.0, 60.0, 40.0],
            [100.0, 0.0, 0.0],
            [100.0, 0.0, 36.0],
            [100.0, 56.0, 0.0],
            [100.0, 60.0, 2.0],
            [100.0, 60.0, 36.0],
        ];
        assert_eq!(obj.vertices().len(), want.len());
        for [x, y, z] in want {
            assert!(has_vertex(&doc, o, x, y, z), "no vertex at ({x}, {y}, {z})");
        }
        let volume = intact::volume(&doc, o);
        assert!((volume - 716_896.0 / 3.0).abs() < 1e-3, "{volume} mm^3");
    }
}

/// The far run of the merged command is the solid a command on that edge
/// alone makes of the same starting solid.
#[test]
fn a_merging_command_gives_its_far_edge_the_side_the_edge_alone_takes() {
    for far in FAR_EDGES {
        let (start, o) = top_front_chamfered();
        let before: Vec<Point3> = start
            .object(o)
            .unwrap()
            .vertices()
            .values()
            .map(|v| v.position)
            .collect();
        let mut alone = start.clone();
        let obj = alone.object(o).unwrap();
        let spec = BlendSpec {
            pick: None,
            edges: vec![intact::edge_through(obj, sides::box_edges()[far])],
            profile: chamfer(2.0, 4.0),
            primary: None,
            corners: CornerStyle::Default,
            stops: None,
            handles: Vec::new(),
        };
        alone.blend_edges(o, &spec).unwrap();
        let made: Vec<Point3> = alone
            .object(o)
            .unwrap()
            .vertices()
            .values()
            .map(|v| v.position)
            .filter(|p| !before.iter().any(|c| c.approx_eq(*p, 1e-9)))
            .collect();
        assert_eq!(made.len(), 4, "edge {far}");
        for far_first in [false, true] {
            let mut doc = start.clone();
            right_and_far(&mut doc, o, far, far_first, chamfer(2.0, 4.0))
                .unwrap_or_else(|e| panic!("edge {far}, far first {far_first}: {e:?}"));
            assert_eq!(intact::rows(&doc, o).len(), 1, "edge {far}");
            let obj = doc.object(o).unwrap();
            assert_valid_solid(obj);
            for p in &made {
                assert!(
                    obj.vertices()
                        .values()
                        .any(|v| v.position.approx_eq(*p, 1e-9)),
                    "edge {far}, far first {far_first}: no vertex at {p:?}"
                );
            }
        }
    }
}

/// Once built, the merged blend's record names every run: its copies agree
/// on every command.
#[test]
fn twin_a_fresh_chamfer_merged_beside_a_far_edge() {
    let mut cases = Vec::new();
    for far in FAR_EDGES {
        for far_first in [false, true] {
            let (mut doc, o) = top_front_chamfered();
            right_and_far(&mut doc, o, far, far_first, chamfer(2.0, 4.0))
                .unwrap_or_else(|e| panic!("edge {far}, far first {far_first}: {e:?}"));
            cases.push(case(format!("edge {far}, far first {far_first}"), (doc, o)));
        }
    }
    report(cases);
}

/// The same two edges rounded, then resized to the neighbor's chamfer: the
/// top names the top right run only, and the far run is read from its
/// lexicographically first end, the same on every copy.
#[test]
fn twin_a_round_beside_a_far_edge_resized_to_its_neighbors_chamfer() {
    let mut cases = Vec::new();
    for far in FAR_EDGES {
        for far_first in [false, true] {
            let what = format!("edge {far}, far first {far_first}");
            let (mut doc, o) = top_front_chamfered();
            let id = right_and_far(&mut doc, o, far, far_first, intact::round(3.0))
                .unwrap_or_else(|e| panic!("{what}: {e:?}"));
            let mut sized = doc.clone();
            sized
                .resize_blend(o, id, &chamfer(2.0, 4.0))
                .unwrap_or_else(|e| panic!("{what}: {e:?}"));
            assert_valid_solid(sized.object(o).unwrap());
            intact::assert_all_intact(&sized, o, 2, &what);
            assert!(
                has_vertex(&sized, o, 98.0, 60.0, 40.0),
                "{what}: 2 mm is not on the top"
            );
            if far == 6 {
                // From x = 0 to x = 100, the bottom is side A.
                assert!(has_vertex(&sized, o, 0.0, 58.0, 0.0), "{what}");
                assert!(has_vertex(&sized, o, 0.0, 60.0, 4.0), "{what}");
            }
            let mut c = case(what.clone(), (doc, o));
            c.more.push(Op::Resize(id, chamfer(2.0, 4.0)));
            cases.push(c);
            cases.push(case(format!("{what}, resized"), (sized, o)));
        }
    }
    report(cases);
}
