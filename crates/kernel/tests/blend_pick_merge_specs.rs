//! Executable specs for two places where a stored pick must not ask for less
//! than the person did, and one where a pick must not cost a command that
//! succeeds without it:
//!
//! - two equal rounds that merge into one blend, where only one of them has a
//!   pick;
//! - a click on an imported mesh's seam, which takes a longer chain than the
//!   tangent run a followed pick is rebuilt along;
//! - a corner re-solve where a blend put back from the edges it holds fails
//!   beside one put back from its pick.
//!
//! The box is 100 x 60 x 40 mm with a corner at the origin. Lengths are
//! millimeters unless said otherwise.

use crate::blend_history_intact_specs::{self as intact, chamfer, mm, round};
use crate::blend_pick_specs::{Picked, apply};
use crate::common::curves::*;
use crate::common::format_scan::scan;
use kernel::trig;
use kernel::{
    BlendId, BlendPick, BlendProfile, BlendSpec, BooleanOp, CornerStyle, Document, EdgeId,
    EdgeSmoothness, Object, ObjectId, Point3, Transform, Vec3,
};

// ────────────────────────────────────────────────────────── merged rounds

fn back_point() -> Point3 {
    mm(50.0, 60.0, 40.0)
}

fn left_point() -> Point3 {
    mm(0.0, 30.0, 40.0)
}

/// Whether a sharp edge runs through `at`.
fn sharp_at(doc: &Document, o: ObjectId, at: Point3) -> bool {
    let obj = doc.object(o).unwrap();
    obj.edges().keys().any(|e| {
        let (p, q) = obj.edge_endpoints(e).unwrap();
        let d = q - p;
        let t = (at - p).dot(d) / d.dot(d);
        obj.edge_convexity(e).is_some()
            && (0.0..=1.0).contains(&t)
            && (p + d * t).approx_eq(at, 1e-9)
    })
}

/// The sharp ones of the back top and left top edges.
fn sharp_again(doc: &Document, o: ObjectId) -> Vec<&'static str> {
    [("back top", back_point()), ("left top", left_point())]
        .into_iter()
        .filter(|&(_, at)| sharp_at(doc, o, at))
        .map(|(name, _)| name)
        .collect()
}

/// A 2 mm round on the back top edge picked `first`, then one on the left top
/// edge picked `second`, which merge; with `reload`, the document is saved
/// and reopened between the two. A pick-less command takes the clicked edge
/// alone; a followed one also takes what the edge runs on into.
fn merged(first: Picked, second: Picked, reload: bool) -> (Document, ObjectId, BlendId) {
    let (mut doc, o) = intact::drawn_box();
    let back = intact::one(back_point(), round(2.0));
    let left = intact::one(left_point(), round(2.0));
    apply(&mut doc, o, &back, first).expect("the back round builds");
    if reload {
        doc = Document::load(&doc.save()).unwrap();
    }
    apply(&mut doc, o, &left, second).expect("the left round builds");
    let ids = intact::ids(&doc, o);
    assert_eq!(ids.len(), 1, "premise: the two merged: {ids:?}");
    assert_eq!(sharp_again(&doc, o), [""; 0], "premise: both rounded");
    (doc, o, ids[0])
}

/// One way for a merged record to get a pick from one side only, and the same
/// history with both sides picked and nothing reloaded. The control picks
/// the pick-less side so that it takes the same edges: following where that
/// round comes first (a plain box edge), exactly where it comes second (the
/// left edge runs on round the back round).
struct Mix {
    name: &'static str,
    got: (Picked, Picked, bool),
    control: (Picked, Picked),
}

/// Both orders of a picked and a pick-less round, without and with a reload
/// between them. A followed pick on a box edge is redundant, so it reads back
/// as none; an exact one is written.
const MIXES: [Mix; 4] = [
    Mix {
        name: "none then follow",
        got: (Picked::None, Picked::Follow, false),
        control: (Picked::Follow, Picked::Follow),
    },
    Mix {
        name: "follow then none",
        got: (Picked::Follow, Picked::None, false),
        control: (Picked::Follow, Picked::Exact),
    },
    Mix {
        name: "none (reloaded) then follow",
        got: (Picked::Follow, Picked::Follow, true),
        control: (Picked::Follow, Picked::Follow),
    },
    Mix {
        name: "exact (reloaded) then none",
        got: (Picked::Exact, Picked::None, true),
        control: (Picked::Exact, Picked::Exact),
    },
];

/// What is wrong with `got` against `control`, or nothing.
fn differs(got: (&Document, ObjectId), control: (&Document, ObjectId)) -> Option<String> {
    let sharp = sharp_again(got.0, got.1);
    if !sharp.is_empty() {
        return Some(format!("sharp again: {sharp:?}"));
    }
    (!intact::same(
        got.0.object(got.1).unwrap(),
        control.0.object(control.1).unwrap(),
    ))
    .then(|| {
        format!(
            "differs from the control: volume {} against {}",
            intact::volume(got.0, got.1),
            intact::volume(control.0, control.1)
        )
    })
}

#[test]
fn a_merged_pick_counts_the_pick_less_rounds_edges() {
    let mut failures = Vec::new();
    for m in &MIXES {
        let (doc, o, id) = merged(m.got.0, m.got.1, m.got.2);
        let obj = doc.object(o).unwrap();
        let Some(pick) = obj.blend_record_pick_for_test(id).unwrap() else {
            failures.push(format!("{}: no pick", m.name));
            continue;
        };
        for (edge, at) in [("back top", back_point()), ("left top", left_point())] {
            let held = pick.follow.iter().chain(&pick.exact).any(|&(a, b)| {
                let d = b - a;
                let t = (at - a).dot(d) / d.dot(d);
                (a + d * t).approx_eq(at, 1e-9)
            });
            if !held {
                failures.push(format!(
                    "{}: the pick does not name the {edge} edge",
                    m.name
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn resizing_a_merged_round_keeps_both_edges_rounded() {
    let mut failures = Vec::new();
    for m in &MIXES {
        let (doc, o, id) = merged(m.got.0, m.got.1, m.got.2);
        let (mut control, c, cid) = merged(m.control.0, m.control.1, false);
        control
            .resize_blend(c, cid, &round(1.0))
            .expect("the control resizes");
        assert_eq!(sharp_again(&control, c), [""; 0], "{}: control", m.name);
        for reopened in [false, true] {
            let mut d = doc.clone();
            if reopened {
                d = Document::load(&d.save()).unwrap();
            }
            d.resize_blend(o, id, &round(1.0))
                .expect("the merged round resizes");
            if let Some(why) = differs((&d, o), (&control, c)) {
                failures.push(format!("{}, reopened {reopened}: {why}", m.name));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// A 3 mm round picked exactly on the top-right edge, then resized to 1 mm.
#[test]
fn a_neighbor_added_and_resized_beside_a_merged_round_keeps_both_edges_rounded() {
    let neighbor = intact::one(mm(100.0, 30.0, 40.0), round(3.0));
    let add = |doc: &mut Document, o: ObjectId| {
        let before = intact::ids(doc, o);
        apply(doc, o, &neighbor, Picked::Exact).expect("the neighbor builds");
        let new: Vec<BlendId> = intact::ids(doc, o)
            .into_iter()
            .filter(|id| !before.contains(id))
            .collect();
        assert_eq!(new.len(), 1, "one new blend: {new:?}");
        new[0]
    };
    let mut failures = Vec::new();
    for m in &MIXES {
        let (mut doc, o, _) = merged(m.got.0, m.got.1, m.got.2);
        let (mut control, c, _) = merged(m.control.0, m.control.1, false);
        let cn = add(&mut control, c);
        assert_eq!(sharp_again(&control, c), [""; 0], "{}: control", m.name);
        let n = add(&mut doc, o);
        if let Some(why) = differs((&doc, o), (&control, c)) {
            failures.push(format!("{}, neighbor added: {why}", m.name));
        }
        control
            .resize_blend(c, cn, &round(1.0))
            .expect("the control's neighbor resizes");
        assert_eq!(sharp_again(&control, c), [""; 0], "{}: control", m.name);
        doc.resize_blend(o, n, &round(1.0))
            .expect("the neighbor resizes");
        if let Some(why) = differs((&doc, o), (&control, c)) {
            failures.push(format!("{}, neighbor resized: {why}", m.name));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn control_two_pick_less_rounds_merge_without_a_pick() {
    for reload in [false, true] {
        let (doc, o, id) = merged(Picked::None, Picked::None, reload);
        let pick = doc.object(o).unwrap().blend_record_pick_for_test(id);
        assert_eq!(pick, Some(None), "reload {reload}");
    }
}

// ────────────────────────────────────────────────────── imported-mesh seam

/// The fixture of `scan_seam_specs`: a softened scan-like sphere (radius
/// 20 mm, about 1 mm facets, 0.8 % radial noise) joined to a disc whose top
/// is 6 mm below the center, and the 240 edges of the seam.
fn scan_seam() -> (Object, Vec<EdgeId>) {
    let z = -0.006;
    let (s, _) = noisy_sphere(60, 120, 0.02, 0.008)
        .soften_by_angle(20f64.to_radians())
        .unwrap();
    let mut disc = cylinder(0.03, 0.01, 48);
    disc.apply_transform(&Transform::translation(Vec3::new(0.0, 0.0, z - 0.01)))
        .unwrap();
    let o = Object::boolean(BooleanOp::Union, &s, &disc, &Transform::IDENTITY).unwrap();
    let seam: Vec<EdgeId> = o
        .edges()
        .keys()
        .filter(|&e| {
            let (a, b) = o.edge_endpoints(e).unwrap();
            (a.z - z).abs() < 1e-7
                && (b.z - z).abs() < 1e-7
                && trig::hypot(a.x, a.y) < 0.0245
                && o.edge_smoothness(e) == EdgeSmoothness::Hard
        })
        .collect();
    (o, seam)
}

/// A plain click on the seam, at an edge whose tangent run is 13 edges of the
/// 240, and the 0.4 mm round it asks for.
fn seam_click(o: &Object, seam: &[EdgeId]) -> (EdgeId, BlendSpec) {
    assert_eq!(seam.len(), 240, "premise: the seam");
    let seed = *seam
        .iter()
        .find(|&&e| o.logical_edge(e, true).len() == 13)
        .expect("premise: a seed with a 13-edge run");
    let edges = o.picked_edge(seed, true);
    assert_eq!(edges.len(), 240, "premise: the click takes the whole seam");
    let spec = BlendSpec {
        pick: Some(BlendPick {
            follow: vec![seed],
            exact: Vec::new(),
        }),
        edges,
        profile: BlendProfile::Round {
            radius: 0.0004,
            segments: 4,
        },
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    (seed, spec)
}

fn blend_faces(o: &Object) -> usize {
    o.faces().values().filter(|f| f.blend.is_some()).count()
}

#[test]
fn a_click_that_takes_a_whole_scan_seam_records_no_pick() {
    let (o, seam) = scan_seam();
    let (_, spec) = seam_click(&o, &seam);
    let (after, _) = o.blend_edges(&spec).expect("the seam rounds");
    let id = after.blend_features()[0].id;
    assert_eq!(after.blend_record_pick_for_test(id), Some(None));
}

#[test]
fn resizing_a_round_on_a_whole_scan_seam_keeps_the_whole_seam() {
    let (o, seam) = scan_seam();
    let (_, spec) = seam_click(&o, &seam);
    let resized = |spec: &BlendSpec| {
        let (after, _) = o.blend_edges(spec).expect("the seam rounds");
        let id = after.blend_features()[0].id;
        let (again, report) = after
            .resize_blend_for_test(id, &spec.profile)
            .expect("the round resizes");
        assert_valid_solid(&again);
        assert!(report.removed.is_empty() && report.converted.is_empty());
        again
    };
    let got = resized(&spec);
    // The same click with no pick: what the record rebuilds from its edges.
    let want = resized(&BlendSpec { pick: None, ..spec });
    assert_eq!(blend_faces(&got), blend_faces(&want), "blend faces");
    let (v, w) = (signed_volume(&got), signed_volume(&want));
    assert!((v - w).abs() < 1e-12, "volume {v} against {w}");
}

/// A click on an ordinary faceted curve takes the tangent run itself, and its
/// followed pick is stored.
#[test]
fn control_a_click_on_a_drawn_faceted_curve_records_its_follow_pick() {
    let (mut doc, o) = intact::drawn_box();
    let upright = intact::one(mm(0.0, 60.0, 20.0), round(5.0));
    apply(&mut doc, o, &upright, Picked::None).expect("the corner rounds");
    let obj = doc.object(o).unwrap();
    let seed = intact::edge_through(obj, back_point());
    let run = obj.logical_edge(seed, true);
    assert!(run.len() > 2, "premise: the run goes round the corner");
    assert_eq!(obj.picked_edge(seed, true), run, "premise: the same chain");
    let want = obj.edge_endpoints(seed).unwrap();
    let cmd = intact::along(back_point(), chamfer(1.0, 1.0));
    let before = intact::ids(&doc, o);
    let report = apply(&mut doc, o, &cmd, Picked::Follow).expect("the chamfer builds");
    let id = *report
        .blends
        .iter()
        .find(|id| !before.contains(id))
        .expect("a new blend");
    let pick = doc
        .object(o)
        .unwrap()
        .blend_record_pick_for_test(id)
        .unwrap()
        .expect("the record has a pick");
    assert_eq!((pick.follow, pick.exact), (vec![want], vec![]));
}

// ────────────────────────────────────────────────── a put-back beside a pick

/// Two rounds and a chamfer, then a 0.5 mm round picked exactly, each command
/// on a saved and reopened document. Returns the document before the last
/// command and that command's spec; `picks` says whether the commands pick.
fn four_steps(picks: bool, reload: bool) -> (Document, ObjectId, BlendSpec) {
    let steps = [
        (mm(0.0, 60.0, 20.0), true, round(3.0)),
        (mm(100.0, 30.0, 0.0), false, round(3.0)),
        (mm(100.0, 60.0, 21.5), false, chamfer(1.0, 1.0)),
        (mm(50.0, 59.0, 0.0), true, round(0.5)),
    ];
    let (mut doc, o) = intact::drawn_box();
    for (i, (at, exact, profile)) in steps.into_iter().enumerate() {
        if reload {
            doc = Document::load(&doc.save()).unwrap();
        }
        let obj = doc.object(o).unwrap();
        let e = intact::edge_through(obj, at);
        let pick = if exact {
            BlendPick {
                follow: Vec::new(),
                exact: vec![e],
            }
        } else {
            BlendPick {
                follow: vec![e],
                exact: Vec::new(),
            }
        };
        let spec = BlendSpec {
            pick: picks.then_some(pick),
            edges: obj.picked_edge(e, !exact),
            profile,
            primary: None,
            corners: CornerStyle::Default,
            stops: None,
            handles: Vec::new(),
        };
        if i == 3 {
            return (doc, o, spec);
        }
        doc.blend_edges(o, &spec)
            .unwrap_or_else(|e| panic!("step {i}: {e:?}"));
    }
    unreachable!("the fourth step returns");
}

/// The last command succeeds, previews, and gives what it gives where no
/// command picked.
fn last_step_as_without_picks(reload: bool) {
    let (mut plain, p, spec) = four_steps(false, reload);
    plain
        .blend_edges(p, &spec)
        .expect("the round builds without picks");
    let (mut doc, o, spec) = four_steps(true, reload);
    doc.blend_preview(o, &spec)
        .unwrap_or_else(|e| panic!("the preview: {e:?}"));
    doc.blend_edges(o, &spec)
        .unwrap_or_else(|e| panic!("the round: {e:?}"));
    assert_valid_solid(doc.object(o).unwrap());
    assert_eq!(intact::rows(&doc, o), intact::rows(&plain, p));
    assert!(
        intact::same(doc.object(o).unwrap(), plain.object(p).unwrap()),
        "volume {} against {}",
        intact::volume(&doc, o),
        intact::volume(&plain, p)
    );
}

#[test]
fn a_round_that_builds_without_picks_builds_with_them_on_a_reopened_document() {
    last_step_as_without_picks(true);
}

#[test]
fn control_the_same_round_builds_with_picks_on_the_live_document() {
    last_step_as_without_picks(false);
}

/// Five blends, each picked with following on and added to a reopened
/// document, then the second resized to a 0.5 mm chamfer. Putting the later
/// blends back, one goes back by its pick and a later one then fails; put
/// back as without picks, all of them can be kept. Returns what the resize
/// removed and converted, with the document.
fn resize_beneath_several(picks: bool) -> (Vec<u32>, Vec<u32>, Document, ObjectId) {
    let steps = [
        (mm(50.0, 60.0, 0.0), round(0.5)),
        (mm(50.0, 0.0, 40.0), chamfer(1.0, 1.0)),
        (mm(100.0, 0.0, 20.0), round(1.0)),
        (mm(100.0, 30.0, 0.0), round(0.5)),
        (mm(0.0, 30.0, 40.0), round(1.0)),
    ];
    let (mut doc, o) = intact::drawn_box();
    for (i, (at, profile)) in steps.into_iter().enumerate() {
        doc = Document::load(&doc.save()).unwrap();
        let obj = doc.object(o).unwrap();
        let e = intact::edge_through(obj, at);
        let spec = BlendSpec {
            pick: picks.then(|| BlendPick {
                follow: vec![e],
                exact: Vec::new(),
            }),
            edges: obj.picked_edge(e, true),
            profile,
            primary: None,
            corners: CornerStyle::Default,
            stops: None,
            handles: Vec::new(),
        };
        doc.blend_edges(o, &spec)
            .unwrap_or_else(|e| panic!("step {i}: {e:?}"));
    }
    let mut doc = Document::load(&doc.save()).unwrap();
    assert!(
        intact::ids(&doc, o).contains(&BlendId(2)),
        "premise: blend 2 is listed: {:?}",
        intact::rows(&doc, o)
    );
    let (report, _) = doc
        .resize_blend(o, BlendId(2), &chamfer(0.5, 0.5))
        .expect("the second blend resizes");
    assert_valid_solid(doc.object(o).unwrap());
    (
        report.removed.iter().map(|id| id.0).collect(),
        report.converted.iter().map(|id| id.0).collect(),
        doc,
        o,
    )
}

#[test]
fn a_rewind_that_fails_after_a_put_back_by_pick_is_run_again_without_picks() {
    let (removed, converted, doc, o) = resize_beneath_several(true);
    let (_, _, plain, p) = resize_beneath_several(false);
    assert!(
        removed.is_empty() && converted.is_empty(),
        "removed {removed:?}, converted {converted:?}, rows {:?}",
        intact::rows(&doc, o)
    );
    assert_eq!(intact::rows(&doc, o), intact::rows(&plain, p));
    assert!(
        intact::same(doc.object(o).unwrap(), plain.object(p).unwrap()),
        "volume {} against {}",
        intact::volume(&doc, o),
        intact::volume(&plain, p)
    );
}

#[test]
fn control_the_same_resize_without_picks_keeps_every_blend() {
    let (removed, converted, doc, o) = resize_beneath_several(false);
    assert!(
        removed.is_empty() && converted.is_empty(),
        "removed {removed:?}, converted {converted:?}, rows {:?}",
        intact::rows(&doc, o)
    );
}

// ───────────────────────────────── edges the groups reached through each other

fn upright_point() -> Point3 {
    mm(0.0, 60.0, 20.0)
}

/// Both rounds as plain clicks, following on: the back top edge, then the left
/// top edge, which runs on across the first round's end arc and down the
/// back-left upright. The two merge. `picked` is `Follow`, or `None` for the
/// same edges with no pick, which is what `main` records.
fn merged_onto_upright(picked: Picked, reload: bool) -> (Document, ObjectId, BlendId) {
    let (mut doc, o) = intact::drawn_box();
    let back = intact::along(back_point(), round(2.0));
    let left = intact::along(left_point(), round(2.0));
    apply(&mut doc, o, &back, picked).expect("the back round builds");
    if reload {
        doc = Document::load(&doc.save()).unwrap();
    }
    apply(&mut doc, o, &left, picked).expect("the left round builds");
    let ids = intact::ids(&doc, o);
    assert_eq!(ids.len(), 1, "premise: the two merged: {ids:?}");
    assert!(
        !sharp_at(&doc, o, upright_point()),
        "premise: the upright is rounded"
    );
    (doc, o, ids[0])
}

/// What is wrong with `got` against `main`, or nothing.
fn loses_against(got: (&Document, ObjectId), main: (&Document, ObjectId)) -> Option<String> {
    if sharp_at(got.0, got.1, upright_point()) {
        return Some("the upright is sharp again".to_string());
    }
    differs(got, main)
}

#[test]
fn a_merged_pick_names_the_upright_the_second_round_followed_onto() {
    for reload in [false, true] {
        let (doc, o, id) = merged_onto_upright(Picked::Follow, reload);
        let obj = doc.object(o).unwrap();
        let pick = obj
            .blend_record_pick_for_test(id)
            .unwrap()
            .expect("the merged record has a pick");
        let at = upright_point();
        assert!(
            pick.follow.iter().chain(&pick.exact).any(|&(a, b)| {
                let d = b - a;
                let t = (at - a).dot(d) / d.dot(d);
                (a + d * t).approx_eq(at, 1e-9)
            }),
            "reload {reload}: the pick does not name the upright: {pick:?}"
        );
    }
}

#[test]
fn resizing_a_merged_round_keeps_the_upright_it_followed_onto() {
    let mut failures = Vec::new();
    for reload in [false, true] {
        let (mut main, m, mid) = merged_onto_upright(Picked::None, reload);
        let (report, _) = main
            .resize_blend(m, mid, &round(1.0))
            .expect("main resizes");
        assert!(report.removed.is_empty(), "main: {:?}", report.removed);
        let (doc, o, id) = merged_onto_upright(Picked::Follow, reload);
        for reopened in [false, true] {
            let mut d = doc.clone();
            if reopened {
                d = Document::load(&d.save()).unwrap();
            }
            let (report, _) = d
                .resize_blend(o, id, &round(1.0))
                .expect("the merged round resizes");
            assert!(report.removed.is_empty(), "{:?}", report.removed);
            if let Some(why) = loses_against((&d, o), (&main, m)) {
                failures.push(format!("reload {reload}, reopened {reopened}: {why}"));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// A 1 mm round on the top-right edge, then resized to 0.5 mm, beside the
/// merged round.
#[test]
fn a_neighbor_added_and_resized_keeps_the_upright_a_merged_round_followed_onto() {
    let neighbor = intact::one(mm(100.0, 30.0, 40.0), round(1.0));
    let add = |doc: &mut Document, o: ObjectId| {
        let before = intact::ids(doc, o);
        let report = apply(doc, o, &neighbor, Picked::None).expect("the neighbor builds");
        assert!(report.removed.is_empty(), "{:?}", report.removed);
        let new: Vec<BlendId> = intact::ids(doc, o)
            .into_iter()
            .filter(|id| !before.contains(id))
            .collect();
        assert_eq!(new.len(), 1, "one new blend: {new:?}");
        new[0]
    };
    let mut failures = Vec::new();
    for reload in [false, true] {
        let (mut main, m, _) = merged_onto_upright(Picked::None, reload);
        let (mut doc, o, _) = merged_onto_upright(Picked::Follow, reload);
        let mn = add(&mut main, m);
        let n = add(&mut doc, o);
        if let Some(why) = loses_against((&doc, o), (&main, m)) {
            failures.push(format!("reload {reload}, neighbor added: {why}"));
        }
        for (d, object, id) in [(&mut main, m, mn), (&mut doc, o, n)] {
            let (report, _) = d
                .resize_blend(object, id, &round(0.5))
                .expect("the neighbor resizes");
            assert!(report.removed.is_empty(), "{:?}", report.removed);
        }
        assert!(!sharp_at(&main, m, upright_point()), "main keeps it");
        if let Some(why) = loses_against((&doc, o), (&main, m)) {
            failures.push(format!("reload {reload}, neighbor resized: {why}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

fn front_point() -> Point3 {
    mm(50.0, 0.0, 40.0)
}

/// A 5 mm round on the front-left upright, then, where `merge`, a 2 mm round
/// on the back top edge, then a 2 mm round on the left top edge, all followed.
/// The last runs on across the 5 mm round's end arc onto the front top edge,
/// and with `merge` also across the back round's end arc down the back-left
/// upright. Returns the document and the ids of the 5 mm round and of the
/// left round's record.
fn reaching_across_an_outside_round(merge: bool) -> (Document, ObjectId, BlendId, BlendId) {
    let (mut doc, o) = intact::drawn_box();
    let outside = intact::one(mm(0.0, 0.0, 20.0), round(5.0));
    apply(&mut doc, o, &outside, Picked::Follow).expect("the outside round builds");
    let outside = intact::ids(&doc, o)[0];
    if merge {
        let back = intact::along(back_point(), round(2.0));
        apply(&mut doc, o, &back, Picked::Follow).expect("the back round builds");
    }
    let left = intact::along(left_point(), round(2.0));
    apply(&mut doc, o, &left, Picked::Follow).expect("the left round builds");
    let ids = intact::ids(&doc, o);
    assert_eq!(
        ids.len(),
        2,
        "premise: the two 2 mm rounds are one: {ids:?}"
    );
    assert!(
        !sharp_at(&doc, o, front_point()),
        "premise: the front top edge is rounded"
    );
    let left = *ids.iter().find(|&&id| id != outside).unwrap();
    (doc, o, outside, left)
}

/// Whether the record's pick has a segment through `at`.
fn pick_names(doc: &Document, o: ObjectId, id: BlendId, at: Point3) -> bool {
    let pick = doc
        .object(o)
        .unwrap()
        .blend_record_pick_for_test(id)
        .unwrap()
        .expect("the record has a pick");
    pick.follow.iter().chain(&pick.exact).any(|&(a, b)| {
        let d = b - a;
        let t = (at - a).dot(d) / d.dot(d);
        (0.0..=1.0).contains(&t) && (a + d * t).approx_eq(at, 1e-9)
    })
}

/// An edge reached across a blend outside the merge is not part of the merged
/// pick: removing that blend releases it, as for a record that never merged.
#[test]
fn a_merged_round_releases_an_edge_it_reached_across_an_outside_round() {
    for reopened in [false, true] {
        let (mut doc, o, outside, id) = reaching_across_an_outside_round(true);
        assert!(
            !pick_names(&doc, o, id, front_point()),
            "the merged pick names the front top edge"
        );
        assert!(
            pick_names(&doc, o, id, upright_point()),
            "premise: the merged pick names the upright"
        );
        if reopened {
            doc = Document::load(&doc.save()).unwrap();
        }
        doc.remove_blend(o, outside)
            .expect("the outside round is removed");
        assert_valid_solid(doc.object(o).unwrap());
        assert_eq!(intact::ids(&doc, o), [id], "reopened {reopened}");
        assert!(
            sharp_at(&doc, o, front_point()),
            "reopened {reopened}: the front top edge is still rounded"
        );
        assert_eq!(
            sharp_again(&doc, o),
            [""; 0],
            "reopened {reopened}: the picked edges stay rounded"
        );
        assert!(
            !sharp_at(&doc, o, upright_point()),
            "reopened {reopened}: the upright stays rounded"
        );
    }
}

#[test]
fn control_an_unmerged_round_releases_the_edge_it_reached_across_a_round() {
    let (mut doc, o, outside, id) = reaching_across_an_outside_round(false);
    doc.remove_blend(o, outside)
        .expect("the outside round is removed");
    assert_valid_solid(doc.object(o).unwrap());
    assert_eq!(intact::ids(&doc, o), [id]);
    assert!(sharp_at(&doc, o, front_point()));
    assert!(!sharp_at(&doc, o, left_point()));
}

/// Two one-edge rounds that merge with every edge followed say nothing the
/// record does not: the file is container 33 and has no `blend_picks`.
fn saves_without_picks(first: &intact::Cmd, second: &intact::Cmd, second_picked: Picked) {
    let (mut doc, o) = intact::drawn_box();
    apply(&mut doc, o, first, Picked::Follow).expect("the first builds");
    apply(&mut doc, o, second, second_picked).expect("the second builds");
    let ids = intact::ids(&doc, o);
    assert_eq!(ids.len(), 1, "premise: the two merged: {ids:?}");
    let file = scan(&doc.save()).unwrap();
    assert!(
        file.entries
            .iter()
            .all(|e| e.post_keys.iter().all(|k| k != "blend_picks")),
        "{:?}",
        file.entries
    );
    assert_eq!(file.container, 33);
}

/// The second round takes the left top edge alone and has no pick, so it
/// counts as followed.
#[test]
fn a_followed_and_a_pick_less_one_edge_round_merge_and_save_without_picks() {
    saves_without_picks(
        &intact::one(back_point(), round(2.0)),
        &intact::one(left_point(), round(2.0)),
        Picked::None,
    );
}

/// Two chamfers meet in a sharp miter, so following the second stays on its
/// own edge.
#[test]
fn two_followed_one_edge_chamfers_merge_and_save_without_picks() {
    saves_without_picks(
        &intact::one(back_point(), chamfer(2.0, 2.0)),
        &intact::one(left_point(), chamfer(2.0, 2.0)),
        Picked::Follow,
    );
}
