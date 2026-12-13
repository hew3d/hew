//! Executable specs for picked edges: a blend remembers the edges that were
//! picked and whether following was on, and every put-back starts from that
//! pick instead of from the list of edges the blend ended up on.
//!
//! The box is 100 x 60 x 40 mm with a corner at the origin. Lengths are
//! millimeters unless said otherwise. The D19 history is a chamfer on the
//! back top edge (1 x 2 facing top, 1 x 2 facing back, or even 2), then a
//! 3 mm round on the top-right edge, then a 2 mm round on the back-left
//! upright.

use std::collections::BTreeMap;

use crate::blend_history_intact_specs::{self as intact, Cmd, MM, chamfer, mm, one, round};
use crate::common::curves::*;
use kernel::{
    BlendId, BlendKind, BlendPick, BlendProfile, BlendReport, BlendSpec, CornerStyle, Document,
    DocumentError, EdgeId, FaceId, Object, ObjectId, Point3, PushSite, Transform, Vec3,
};

// ───────────────────────────────────────────────────────────── the commands

/// What a command records as its pick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Picked {
    /// No pick; the edges as the command's own `propagate` gives them.
    None,
    /// The clicked edge picked with following on.
    Follow,
    /// The clicked edge picked exactly.
    Exact,
}

/// The spec a command makes on `obj`.
fn spec_for(obj: &Object, c: &Cmd, picked: Picked) -> BlendSpec {
    let clicked = intact::edge_through(obj, c.at);
    let primary = c.primary.map(|n| {
        let (f, g) = obj.edge_faces_for_test(clicked).unwrap();
        [f, g]
            .into_iter()
            .find(|&f| obj.faces()[f].plane.normal().approx_eq(n, 1e-9))
            .expect("a face facing the named side")
    });
    let propagate = match picked {
        Picked::None => c.propagate,
        Picked::Follow => true,
        Picked::Exact => false,
    };
    BlendSpec {
        pick: match picked {
            Picked::None => None,
            Picked::Follow => Some(BlendPick {
                follow: vec![clicked],
                exact: Vec::new(),
            }),
            Picked::Exact => Some(BlendPick {
                follow: Vec::new(),
                exact: vec![clicked],
            }),
        },
        edges: obj.picked_edge(clicked, propagate),
        profile: c.profile.clone(),
        primary,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

pub(crate) fn apply(
    doc: &mut Document,
    o: ObjectId,
    c: &Cmd,
    picked: Picked,
) -> Result<BlendReport, DocumentError> {
    let spec = spec_for(doc.object(o).unwrap(), c, picked);
    doc.blend_edges(o, &spec).map(|(report, _)| report)
}

fn do_picked(doc: &mut Document, o: ObjectId, c: &Cmd, picked: Picked) -> BlendReport {
    let report = apply(doc, o, c, picked)
        .unwrap_or_else(|e| panic!("{:?} at {:?} ({picked:?}): {e:?}", c.profile, c.at));
    assert_valid_solid(doc.object(o).unwrap());
    report
}

fn run_each(cmds: &[(Cmd, Picked)]) -> (Document, ObjectId) {
    let (mut doc, o) = intact::drawn_box();
    for (c, picked) in cmds {
        do_picked(&mut doc, o, c, *picked);
    }
    (doc, o)
}

pub(crate) fn facings() -> [(&'static str, BlendProfile, Option<Vec3>); 3] {
    [
        ("1x2 top", chamfer(1.0, 2.0), Some(intact::top())),
        ("1x2 back", chamfer(1.0, 2.0), Some(intact::back())),
        ("even 2", chamfer(2.0, 2.0), None),
    ]
}

const TOP_FACING: usize = 0;
const BACK_FACING: usize = 1;
const EVEN: usize = 2;

/// An upright radius beside which a top-facing exact chamfer has not spread,
/// and one beside which it has.
const RESIZE_FROM: f64 = 0.5;
const RESIZE_TO: f64 = 2.0;
/// How far a facet of an even chamfer is pushed.
const FACET_PUSH: f64 = 0.5;

/// The chamfer on the back top edge in facing `i`.
fn back_top(i: usize) -> Cmd {
    let (_, profile, primary) = facings()[i].clone();
    Cmd {
        primary,
        ..one(mm(50.0, 60.0, 40.0), profile)
    }
}

fn top_right(r: f64) -> Cmd {
    one(mm(100.0, 30.0, 40.0), round(r))
}

fn upright(r: f64) -> Cmd {
    one(mm(0.0, 60.0, 20.0), round(r))
}

/// The D19 history with the chamfer picked `chamfer_pick` and both rounds
/// picked `rounds_pick`.
fn d19(i: usize, chamfer_pick: Picked, rounds_pick: Picked) -> (Document, ObjectId) {
    run_each(&[
        (back_top(i), chamfer_pick),
        (top_right(3.0), rounds_pick),
        (upright(2.0), rounds_pick),
    ])
}

// ──────────────────────────────────────────────────────────────── readings

/// The only blend of this kind with this radius (rounds) or any size
/// (chamfer: there is one per history here).
fn blend(doc: &Document, o: ObjectId, kind: BlendKind, size: Option<f64>) -> BlendId {
    let hits: Vec<BlendId> = intact::rows(doc, o)
        .iter()
        .filter(|r| r.kind == kind && size.is_none_or(|s| r.size == Some((s * 1e6).round() as i64)))
        .map(|r| r.id)
        .collect();
    assert_eq!(
        hits.len(),
        1,
        "{kind:?} {size:?}: {:?}",
        intact::rows(doc, o)
    );
    hits[0]
}

fn the_chamfer(doc: &Document, o: ObjectId) -> BlendId {
    blend(doc, o, BlendKind::Chamfer, None)
}

fn the_round(doc: &Document, o: ObjectId, r: f64) -> BlendId {
    blend(doc, o, BlendKind::Fillet, Some(r))
}

fn positions(doc: &Document, o: ObjectId) -> Vec<Point3> {
    let mut out: Vec<Point3> = Vec::new();
    for v in doc.object(o).unwrap().vertices().values() {
        if !out.iter().any(|q| q.approx_eq(v.position, 1e-8)) {
            out.push(v.position);
        }
    }
    out
}

/// The vertex sets agree within a micrometer, both ways.
fn assert_same_vertices(got: (&Document, ObjectId), want: (&Document, ObjectId), what: &str) {
    let (a, b) = (positions(got.0, got.1), positions(want.0, want.1));
    let extra = a
        .iter()
        .filter(|p| !b.iter().any(|q| q.approx_eq(**p, 1e-6)))
        .count();
    let missing = b
        .iter()
        .filter(|p| !a.iter().any(|q| q.approx_eq(**p, 1e-6)))
        .count();
    assert!(
        extra == 0 && missing == 0,
        "{what}: {} vertices against {}, {extra} not in the reference, {missing} missing; \
         volume {} against {}",
        a.len(),
        b.len(),
        intact::volume(got.0, got.1),
        intact::volume(want.0, want.1)
    );
}

/// Whether a sharp edge lies on the line through `a` and `b` over more than
/// half of the box's shorter top side.
fn sharp_along(doc: &Document, o: ObjectId, a: Point3, b: Point3) -> bool {
    let obj = doc.object(o).unwrap();
    obj.edges().keys().any(|e| {
        let (p, q) = obj.edge_endpoints(e).unwrap();
        obj.edge_convexity(e).is_some()
            && on_line(p, (a, b))
            && on_line(q, (a, b))
            && (q - p).dot(q - p).sqrt() > 10.0 * MM
    })
}

fn on_line(p: Point3, (a, b): (Point3, Point3)) -> bool {
    let d = b - a;
    let t = (p - a).dot(d) / d.dot(d);
    (a + d * t).approx_eq(p, 1e-9)
}

fn left_top() -> (Point3, Point3) {
    (mm(0.0, 0.0, 40.0), mm(0.0, 60.0, 40.0))
}

fn left_top_sharp(doc: &Document, o: ObjectId) -> bool {
    let (a, b) = left_top();
    sharp_along(doc, o, a, b)
}

fn right_back_upright_sharp(doc: &Document, o: ObjectId) -> bool {
    sharp_along(doc, o, mm(100.0, 60.0, 0.0), mm(100.0, 60.0, 40.0))
}

fn back_top_line() -> (Point3, Point3) {
    (mm(0.0, 60.0, 40.0), mm(100.0, 60.0, 40.0))
}

fn segment_of(doc: &Document, o: ObjectId, e: EdgeId) -> (Point3, Point3) {
    doc.object(o).unwrap().edge_endpoints(e).unwrap()
}

// ────────────────────────────────────────────────────────── record reading

type Seg = (Point3, Point3);

#[derive(Debug, Clone, PartialEq)]
struct Pick {
    follow: Vec<Seg>,
    exact: Vec<Seg>,
}

/// The pick record `id` of `obj` holds; panics where there is no record.
fn pick_in(obj: &Object, id: BlendId) -> Option<Pick> {
    obj.blend_record_pick_for_test(id)
        .unwrap_or_else(|| panic!("blend {} has a record", id.0))
        .map(|p| Pick {
            follow: p.follow,
            exact: p.exact,
        })
}

/// The pick of every listed blend's record, by blend id.
fn record_picks(doc: &Document, o: ObjectId) -> BTreeMap<u32, Option<Pick>> {
    let obj = doc.object(o).unwrap();
    intact::ids(doc, o)
        .into_iter()
        .map(|id| (id.0, pick_in(obj, id)))
        .collect()
}

fn pick_of(doc: &Document, o: ObjectId, id: BlendId) -> Option<Pick> {
    pick_in(doc.object(o).unwrap(), id)
}

fn same_segment(a: &Seg, b: &Seg) -> bool {
    (a.0.approx_eq(b.0, 1e-9) && a.1.approx_eq(b.1, 1e-9))
        || (a.0.approx_eq(b.1, 1e-9) && a.1.approx_eq(b.0, 1e-9))
}

/// The same segments, in any order and either way round, none twice.
fn same_segments(got: &[Seg], want: &[Seg]) -> bool {
    got.len() == want.len() && want.iter().all(|w| got.iter().any(|g| same_segment(g, w)))
}

fn assert_pick(got: Option<Pick>, follow: &[Seg], exact: &[Seg], what: &str) {
    let got = got.unwrap_or_else(|| panic!("{what}: the record has no pick"));
    assert!(
        same_segments(&got.follow, follow) && same_segments(&got.exact, exact),
        "{what}: got {got:?}, wants follow {follow:?}, exact {exact:?}"
    );
}

fn assert_nothing_lost(report: &BlendReport, what: &str) {
    assert!(
        report.removed.is_empty() && report.converted.is_empty(),
        "{what}: removed {:?}, converted {:?}",
        report.removed,
        report.converted
    );
}

// ─────────────────────────────────────────────────────────────────────── P1

/// The 3 mm round resized to 1 mm keeps the chamfer and gives the solid the
/// three built in that order give.
fn p1(i: usize, rounds_pick: Picked) {
    let (mut doc, o) = d19(i, Picked::Follow, rounds_pick);
    let round3 = the_round(&doc, o, 3.0);
    let (report, _) = doc
        .resize_blend(o, round3, &round(1.0))
        .expect("the resize builds");
    assert_nothing_lost(&report, "resize 3 to 1");
    assert_valid_solid(doc.object(o).unwrap());
    intact::assert_all_intact(&doc, o, 3, "resized");
    let (direct, d) = run_each(&[
        (back_top(i), Picked::Follow),
        (top_right(1.0), rounds_pick),
        (upright(2.0), rounds_pick),
    ]);
    assert_same_vertices((&doc, o), (&direct, d), "against the direct build");
    // The same three with no pick at all: a reference the pick cannot move.
    let (plain, p) = run_each(&[
        (back_top(i), Picked::None),
        (top_right(1.0), Picked::None),
        (upright(2.0), Picked::None),
    ]);
    assert_same_vertices((&doc, o), (&plain, p), "against the build without picks");
}

#[test]
fn p1_resizing_the_round_keeps_a_top_facing_chamfer() {
    p1(TOP_FACING, Picked::None);
}

#[test]
fn p1_resizing_the_round_keeps_a_back_facing_chamfer() {
    p1(BACK_FACING, Picked::None);
}

#[test]
fn p1_resizing_the_round_keeps_an_even_chamfer() {
    p1(EVEN, Picked::None);
}

#[test]
fn p1_with_every_blend_picked_following_keeps_a_top_facing_chamfer() {
    p1(TOP_FACING, Picked::Follow);
}

#[test]
fn p1_with_every_blend_picked_following_keeps_a_back_facing_chamfer() {
    p1(BACK_FACING, Picked::Follow);
}

#[test]
fn p1_with_every_blend_picked_following_keeps_an_even_chamfer() {
    p1(EVEN, Picked::Follow);
}

// ─────────────────────────────────────────────────────────────────────── P3

/// An exact chamfer, then an exact 2 mm round on the back-left upright.
/// Returns the document, the report of the round and the chamfer's id.
fn p3(i: usize) -> (Document, ObjectId, BlendReport, BlendId) {
    let (mut doc, o) = intact::drawn_box();
    do_picked(&mut doc, o, &back_top(i), Picked::Exact);
    let chamfer_id = the_chamfer(&doc, o);
    let report = do_picked(&mut doc, o, &upright(2.0), Picked::Exact);
    intact::assert_all_intact(&doc, o, 2, "chamfer and round");
    (doc, o, report, chamfer_id)
}

/// Removing the round puts the chamfer back on its one edge.
fn p3_remove(i: usize) {
    let (mut doc, o, _, _) = p3(i);
    let id = the_round(&doc, o, 2.0);
    doc.remove_blend(o, id).expect("the round is removed");
    assert_valid_solid(doc.object(o).unwrap());
    intact::assert_all_intact(&doc, o, 1, "the chamfer");
    assert!(left_top_sharp(&doc, o), "the left top edge is sharp");
    let (alone, a) = run_each(&[(back_top(i), Picked::Exact)]);
    assert_same_vertices((&doc, o), (&alone, a), "against the chamfer alone");
}

#[test]
fn p3_a_top_facing_exact_chamfer_spreads_and_says_so() {
    let (doc, o, report, chamfer_id) = p3(TOP_FACING);
    assert!(
        !left_top_sharp(&doc, o),
        "the chamfer runs along the left top edge"
    );
    assert_eq!(report.extended, [chamfer_id]);
}

#[test]
fn p3_a_back_facing_exact_chamfer_does_not_spread() {
    let (doc, o, report, _) = p3(BACK_FACING);
    assert!(left_top_sharp(&doc, o));
    assert_eq!(report.extended, []);
}

#[test]
fn p3_an_even_exact_chamfer_does_not_spread() {
    let (doc, o, report, _) = p3(EVEN);
    assert!(left_top_sharp(&doc, o));
    assert_eq!(report.extended, []);
}

#[test]
fn p3_removing_the_round_releases_a_top_facing_exact_chamfer() {
    p3_remove(TOP_FACING);
}

#[test]
fn p3_removing_the_round_releases_a_back_facing_exact_chamfer() {
    p3_remove(BACK_FACING);
}

#[test]
fn p3_removing_the_round_releases_an_even_exact_chamfer() {
    p3_remove(EVEN);
}

// ─────────────────────────────────────────────────────────────── D4: making

fn edge_at(doc: &Document, o: ObjectId, at: Point3) -> EdgeId {
    intact::edge_through(doc.object(o).unwrap(), at)
}

fn front_top(doc: &Document, o: ObjectId) -> EdgeId {
    edge_at(doc, o, mm(50.0, 0.0, 40.0))
}

fn chamfer_spec(edges: Vec<EdgeId>, pick: Option<BlendPick>) -> BlendSpec {
    BlendSpec {
        pick,
        edges,
        profile: chamfer(1.0, 1.0),
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

/// Blends `spec` and reads the pick the new blend's record holds. The
/// report also names the blends put back beside it.
fn made_pick(doc: &mut Document, o: ObjectId, spec: &BlendSpec) -> Option<Pick> {
    let before = intact::ids(doc, o);
    let (report, _) = doc.blend_edges(o, spec).expect("the blend builds");
    let new: Vec<BlendId> = report
        .blends
        .into_iter()
        .filter(|id| !before.contains(id))
        .collect();
    assert_eq!(new.len(), 1, "one new blend: {new:?}");
    pick_of(doc, o, new[0])
}

#[test]
fn d4_picked_ids_outside_the_edges_are_ignored() {
    let (mut doc, o) = intact::drawn_box();
    let back = edge_at(&doc, o, mm(50.0, 60.0, 40.0));
    let front = front_top(&doc, o);
    let right = edge_at(&doc, o, mm(100.0, 30.0, 40.0));
    let want = segment_of(&doc, o, back);
    let spec = chamfer_spec(
        vec![back],
        Some(BlendPick {
            follow: vec![front, back],
            exact: vec![right],
        }),
    );
    assert_pick(made_pick(&mut doc, o, &spec), &[want], &[], "one id inside");
}

#[test]
fn d4_a_pick_with_no_id_inside_the_edges_is_no_pick() {
    let (mut doc, o) = intact::drawn_box();
    let back = edge_at(&doc, o, mm(50.0, 60.0, 40.0));
    let front = front_top(&doc, o);
    let spec = chamfer_spec(
        vec![back],
        Some(BlendPick {
            follow: vec![front],
            exact: Vec::new(),
        }),
    );
    assert_eq!(made_pick(&mut doc, o, &spec), None);
}

#[test]
fn d4_a_spec_without_a_pick_records_none() {
    let (mut doc, o) = intact::drawn_box();
    let back = edge_at(&doc, o, mm(50.0, 60.0, 40.0));
    let spec = chamfer_spec(vec![back], None);
    assert_eq!(made_pick(&mut doc, o, &spec), None);
}

#[test]
fn d4_exact_and_follow_picks_are_recorded_apart() {
    let (mut doc, o) = intact::drawn_box();
    let back = edge_at(&doc, o, mm(50.0, 60.0, 40.0));
    let front = front_top(&doc, o);
    let (b, f) = (segment_of(&doc, o, back), segment_of(&doc, o, front));
    let spec = chamfer_spec(
        vec![back, front],
        Some(BlendPick {
            follow: vec![back],
            exact: vec![front],
        }),
    );
    assert_pick(made_pick(&mut doc, o, &spec), &[b], &[f], "mixed");
}

/// The box with its back-left upright rounded (no pick), so the back top
/// edge runs on round the corner into the left top edge. Returns the run of
/// the back top edge and the edge itself.
fn box_with_a_corner() -> (Document, ObjectId, Vec<EdgeId>, EdgeId) {
    let (doc, o) = run_each(&[(upright(5.0), Picked::None)]);
    let seed = edge_at(&doc, o, mm(50.0, 60.0, 40.0));
    let run = doc.object(o).unwrap().logical_edge(seed, true);
    assert!(
        run.len() > 2,
        "the run goes round the corner: {}",
        run.len()
    );
    (doc, o, run, seed)
}

#[test]
fn d4_a_followed_edge_whose_whole_run_is_blended_stays_a_follow_seed() {
    let (mut doc, o, run, seed) = box_with_a_corner();
    let want = segment_of(&doc, o, seed);
    let spec = chamfer_spec(
        run,
        Some(BlendPick {
            follow: vec![seed],
            exact: Vec::new(),
        }),
    );
    assert_pick(made_pick(&mut doc, o, &spec), &[want], &[], "full run");
}

#[test]
fn d4_a_followed_edge_whose_run_is_cut_short_is_recorded_exact() {
    let (mut doc, o, _, seed) = box_with_a_corner();
    let want = segment_of(&doc, o, seed);
    let spec = chamfer_spec(
        vec![seed],
        Some(BlendPick {
            follow: vec![seed],
            exact: Vec::new(),
        }),
    );
    assert_pick(made_pick(&mut doc, o, &spec), &[], &[want], "cut run");
}

/// The run cut before its last edge, with two of its edges followed: every
/// picked edge of the run is recorded exactly, once.
#[test]
fn d4_several_followed_edges_of_one_cut_run_are_recorded_once() {
    let (mut doc, o, run, seed) = box_with_a_corner();
    let left = edge_at(&doc, o, mm(0.0, 30.0, 40.0));
    let edges: Vec<EdgeId> = run.into_iter().filter(|&e| e != left).collect();
    let chord = *edges.iter().find(|&&e| e != seed).expect("a chord");
    let want: Vec<Seg> = edges.iter().map(|&e| segment_of(&doc, o, e)).collect();
    let spec = chamfer_spec(
        edges,
        Some(BlendPick {
            follow: vec![seed, chord],
            exact: Vec::new(),
        }),
    );
    assert_pick(
        made_pick(&mut doc, o, &spec),
        &[],
        &want,
        "cut run, two seeds",
    );
}

// ─────────────────────────────────────────────── D4b: the pick is carried

/// The chamfer's pick in the D19 history: the back top edge, followed.
fn d19_follow(i: usize) -> (Document, ObjectId, BlendId, Seg) {
    let (mut doc, o) = intact::drawn_box();
    let back = edge_at(&doc, o, mm(50.0, 60.0, 40.0));
    let want = segment_of(&doc, o, back);
    do_picked(&mut doc, o, &back_top(i), Picked::Follow);
    do_picked(&mut doc, o, &top_right(3.0), Picked::None);
    do_picked(&mut doc, o, &upright(2.0), Picked::None);
    let id = the_chamfer(&doc, o);
    (doc, o, id, want)
}

fn assert_chamfer_pick(doc: &Document, o: ObjectId, id: BlendId, want: Seg, what: &str) {
    assert!(
        intact::ids(doc, o).contains(&id),
        "{what}: the chamfer {id:?} is gone: {:?}",
        intact::rows(doc, o)
    );
    assert_pick(pick_of(doc, o, id), &[want], &[], what);
}

#[test]
fn d4b_the_pick_survives_later_blends() {
    let (doc, o, id, want) = d19_follow(TOP_FACING);
    assert_chamfer_pick(&doc, o, id, want, "after two rounds");
}

#[test]
fn d4b_the_pick_survives_a_resize_of_its_blend() {
    let (mut doc, o, id, want) = d19_follow(EVEN);
    doc.resize_blend(o, id, &chamfer(1.5, 1.5))
        .expect("the chamfer resizes");
    assert_chamfer_pick(&doc, o, id, want, "resized");
}

#[test]
fn d4b_the_pick_survives_a_change_of_profile_kind() {
    let (mut doc, o) = run_each(&[(back_top(TOP_FACING), Picked::Follow)]);
    let id = the_chamfer(&doc, o);
    let want = back_top_line();
    doc.resize_blend(o, id, &round(1.0))
        .expect("the chamfer becomes a round");
    assert_eq!(the_round(&doc, o, 1.0), id);
    assert_chamfer_pick(&doc, o, id, want, "a round now");
}

#[test]
fn d4b_the_pick_survives_a_neighbors_resize() {
    let (mut doc, o, id, want) = d19_follow(EVEN);
    let n = the_round(&doc, o, 2.0);
    doc.resize_blend(o, n, &round(1.0))
        .expect("the upright resizes");
    assert_chamfer_pick(&doc, o, id, want, "upright resized");
}

#[test]
fn d4b_the_pick_survives_the_resize_that_used_to_remove_the_chamfer() {
    let (mut doc, o, id, want) = d19_follow(TOP_FACING);
    let n = the_round(&doc, o, 3.0);
    doc.resize_blend(o, n, &round(1.0))
        .expect("the round resizes");
    assert_chamfer_pick(&doc, o, id, want, "3 resized to 1");
}

#[test]
fn d4b_the_pick_survives_a_neighbors_removal() {
    for r in [2.0, 3.0] {
        let (mut doc, o, id, want) = d19_follow(TOP_FACING);
        let n = the_round(&doc, o, r);
        doc.remove_blend(o, n).expect("the round is removed");
        assert_chamfer_pick(&doc, o, id, want, &format!("the {r} mm round removed"));
    }
}

/// A chamfer picked on the back top edge and on one chord of the corner
/// round beside it. The round removed, the chord has no edge along it: the
/// chamfer keeps the back top edge, and the record keeps both segments.
#[test]
fn d4b_a_picked_segment_with_no_edge_is_skipped_and_kept() {
    let (mut doc, o, run, seed) = box_with_a_corner();
    let chord = *run
        .iter()
        .find(|&&e| {
            let (p, q) = segment_of(&doc, o, e);
            p.x < 5.0 * MM && q.x < 5.0 * MM && p.y > 55.0 * MM && q.y > 55.0 * MM
        })
        .expect("a chord of the corner");
    let want = [segment_of(&doc, o, seed), segment_of(&doc, o, chord)];
    let spec = chamfer_spec(
        run,
        Some(BlendPick {
            follow: vec![seed, chord],
            exact: Vec::new(),
        }),
    );
    doc.blend_edges(o, &spec).expect("the chamfer builds");
    let id = the_chamfer(&doc, o);
    let corner = the_round(&doc, o, 5.0);
    doc.remove_blend(o, corner)
        .expect("the corner round is removed");
    assert_valid_solid(doc.object(o).unwrap());
    intact::assert_all_intact(&doc, o, 1, "the chamfer");
    assert!(left_top_sharp(&doc, o), "nothing picked the left top edge");
    assert!(
        !sharp_along(&doc, o, back_top_line().0, back_top_line().1),
        "the back top edge is still chamfered"
    );
    assert_pick(pick_of(&doc, o, id), &want, &[], "after the removal");
    doc.resize_blend(o, id, &chamfer(2.0, 2.0))
        .expect("the chamfer resizes");
    assert_pick(pick_of(&doc, o, id), &want, &[], "after its own resize");
}

#[test]
fn d4b_a_record_without_a_pick_never_gains_one() {
    for (what, edit) in [
        ("resize the round", 0),
        ("remove the round", 1),
        ("resize itself", 2),
    ] {
        let (mut doc, o) = d19(EVEN, Picked::None, Picked::None);
        match edit {
            0 => {
                let n = the_round(&doc, o, 2.0);
                doc.resize_blend(o, n, &round(1.0)).map(|_| ()).unwrap();
            }
            1 => {
                let n = the_round(&doc, o, 2.0);
                doc.remove_blend(o, n).map(|_| ()).unwrap();
            }
            _ => {
                let n = the_chamfer(&doc, o);
                doc.resize_blend(o, n, &chamfer(1.5, 1.5))
                    .map(|_| ())
                    .unwrap();
            }
        }
        let left = if edit == 1 { 2 } else { 3 };
        assert_eq!(record_picks(&doc, o).len(), left, "{what}");
        assert!(
            record_picks(&doc, o).values().all(Option::is_none),
            "{what}: {:?}",
            record_picks(&doc, o)
        );
    }
}

/// A later command with a pick does not give one to the blends it puts back.
#[test]
fn d4b_a_blend_with_a_pick_does_not_give_one_to_its_neighbors() {
    let (mut doc, o) = run_each(&[(back_top(TOP_FACING), Picked::None)]);
    let old = the_chamfer(&doc, o);
    do_picked(&mut doc, o, &upright(2.0), Picked::Follow);
    assert_eq!(pick_of(&doc, o, old), None);
    assert!(pick_of(&doc, o, the_round(&doc, o, 2.0)).is_some());
}

/// A blend restored from its faces, with no record, has no pick to carry.
#[test]
fn d4b_a_blend_restored_by_derivation_has_no_pick() {
    let (doc, o) = run_each(&[(back_top(EVEN), Picked::Follow)]);
    let id = the_chamfer(&doc, o);
    let mut obj = doc.object(o).unwrap().clone();
    obj.drop_blend_records_for_test();
    let (after, _) = obj
        .resize_blend_for_test(id, &chamfer(1.0, 1.0))
        .expect("the derived blend resizes");
    assert_eq!(pick_in(&after, id), None);
}

/// Two equal rounds that meet become one blend, under one record whose pick
/// names both picked edges.
#[test]
fn d4b_merged_blends_keep_both_picks() {
    let (mut doc, o) = intact::drawn_box();
    let back = edge_at(&doc, o, mm(50.0, 60.0, 40.0));
    let left = edge_at(&doc, o, mm(0.0, 30.0, 40.0));
    let want = [segment_of(&doc, o, back), segment_of(&doc, o, left)];
    do_picked(
        &mut doc,
        o,
        &one(mm(50.0, 60.0, 40.0), round(2.0)),
        Picked::Follow,
    );
    do_picked(
        &mut doc,
        o,
        &one(mm(0.0, 30.0, 40.0), round(2.0)),
        Picked::Follow,
    );
    let ids = intact::ids(&doc, o);
    assert_eq!(ids.len(), 1, "premise: the two merged: {ids:?}");
    let pick = pick_of(&doc, o, ids[0]).expect("the merged record has a pick");
    assert!(
        pick.exact.is_empty()
            && want.iter().all(|w| pick
                .follow
                .iter()
                .any(|g| on_line(g.0, *w) && on_line(g.1, *w))),
        "got {pick:?}, wants both of {want:?}"
    );
}

// ─────────────────────────────────────────────────────────────────────── D5

/// Every face of the chamfer lies within `reach` mm of the back top edge,
/// or, where `left_too`, of the left top edge: it runs down no other edge.
fn assert_chamfer_stays_on_top(doc: &Document, o: ObjectId, reach: f64, left_too: bool) {
    let obj = doc.object(o).unwrap();
    let id = the_chamfer(doc, o);
    let near = |v: f64, edge: f64| (edge * MM - v).abs() <= reach * MM + 1e-9;
    let mut along_back = 0.0_f64;
    for (_, f) in obj
        .faces()
        .iter()
        .filter(|(_, f)| f.blend.is_some_and(|t| t.id == id))
    {
        for p in obj.loop_positions(f.outer_loop) {
            let top = near(p.z, 40.0);
            let back = top && near(p.y, 60.0);
            let left = left_too && top && near(p.x, 0.0);
            assert!(back || left, "a chamfer face reaches {p:?}");
            if back {
                along_back = along_back.max(p.x);
            }
        }
    }
    assert!(along_back > 90.0 * MM, "the back top edge is chamfered");
}

/// The D19 history with the chamfer picked exactly, the 3 mm round resized
/// to 1 mm: the chamfer stays, ending in a miter against the round.
fn d5(i: usize) {
    let (mut doc, o) = d19(i, Picked::Exact, Picked::None);
    let round3 = the_round(&doc, o, 3.0);
    let (report, _) = doc
        .resize_blend(o, round3, &round(1.0))
        .expect("the resize builds");
    assert_nothing_lost(&report, "resize 3 to 1");
    assert_valid_solid(doc.object(o).unwrap());
    intact::assert_all_intact(&doc, o, 3, "resized");
    assert!(
        right_back_upright_sharp(&doc, o),
        "a mitered end: the chamfer does not run down the right-back upright"
    );
    assert_chamfer_stays_on_top(&doc, o, 2.0, i == TOP_FACING);
}

#[test]
fn d5_an_exact_top_facing_chamfer_ends_mitered_after_the_resize() {
    d5(TOP_FACING);
}

#[test]
fn d5_an_exact_back_facing_chamfer_ends_mitered_after_the_resize() {
    d5(BACK_FACING);
}

#[test]
fn d5_an_exact_even_chamfer_ends_mitered_after_the_resize() {
    d5(EVEN);
}

/// A followed chamfer that wraps a 3 mm round, resized to 4 mm, more than
/// the round's radius: following from the picked edge cannot go round the
/// arc, and neither can the recorded edges, so the picked edge alone is
/// chamfered, ending in a miter.
fn d5_past_the_neighbor(i: usize) {
    let (mut doc, o) = run_each(&[
        (back_top(i), Picked::Follow),
        (top_right(3.0), Picked::None),
    ]);
    assert!(
        !right_back_upright_sharp(&doc, o),
        "premise: the chamfer wraps the round"
    );
    let id = the_chamfer(&doc, o);
    let (report, _) = doc
        .resize_blend(o, id, &chamfer(4.0, 4.0))
        .unwrap_or_else(|e| panic!("the chamfer resizes past its neighbor: {e:?}"));
    assert_nothing_lost(&report, "resize to 4");
    assert_valid_solid(doc.object(o).unwrap());
    intact::assert_all_intact(&doc, o, 2, "resized");
    assert!(right_back_upright_sharp(&doc, o), "a mitered end");
    assert_chamfer_stays_on_top(&doc, o, 4.0, false);
}

#[test]
fn d5_a_followed_top_facing_chamfer_resized_past_its_neighbor_ends_mitered() {
    d5_past_the_neighbor(TOP_FACING);
}

#[test]
fn d5_a_followed_back_facing_chamfer_resized_past_its_neighbor_ends_mitered() {
    d5_past_the_neighbor(BACK_FACING);
}

#[test]
fn d5_a_followed_even_chamfer_resized_past_its_neighbor_ends_mitered() {
    d5_past_the_neighbor(EVEN);
}

/// The D19 history picked by plain clicks, the 3 mm round resized to 1 mm:
/// following from the chamfer's picked edge runs onto the round's end arc
/// and cannot build there, so the picked edge alone is put back (form 3),
/// on at least one facing.
#[test]
fn d5_a_followed_chamfer_is_put_back_on_its_picked_edge_alone() {
    let mut built = Vec::new();
    for i in [TOP_FACING, BACK_FACING, EVEN] {
        let (mut doc, o) = d19(i, Picked::Follow, Picked::Follow);
        let round3 = the_round(&doc, o, 3.0);
        let before = kernel::blend_put_back_forms_for_test();
        let (report, _) = doc
            .resize_blend(o, round3, &round(1.0))
            .expect("the resize builds");
        let after = kernel::blend_put_back_forms_for_test();
        assert_nothing_lost(&report, "resize 3 to 1");
        assert_valid_solid(doc.object(o).unwrap());
        intact::assert_all_intact(&doc, o, 3, "resized");
        let forms: [usize; 4] = std::array::from_fn(|f| after[f] - before[f]);
        built.push((facings()[i].0, forms));
    }
    assert!(
        built.iter().any(|(_, forms)| forms[2] > 0),
        "no facing built by form 3; puts-back by forms 1 to 4: {built:?}"
    );
}

// ─────────────────────────────────────────────────────────────────────── D7

#[test]
fn d7_an_added_blend_extends_in_the_preview_and_the_report_alike() {
    let (mut doc, o) = run_each(&[(back_top(TOP_FACING), Picked::Exact)]);
    let chamfer_id = the_chamfer(&doc, o);
    let spec = spec_for(doc.object(o).unwrap(), &upright(2.0), Picked::Exact);
    let preview = doc.blend_preview(o, &spec).expect("the preview builds");
    assert!(preview.clamped.is_none());
    let (report, _) = doc.blend_edges(o, &spec).expect("the round builds");
    assert_eq!(report.extended, [chamfer_id]);
    assert_eq!(preview.extended, report.extended);
}

/// The blend a command makes is never in its own list, and a blend that
/// grows by following is not listed either.
#[test]
fn d7_neither_the_new_blend_nor_a_followed_one_is_listed() {
    let (mut doc, o) = run_each(&[(back_top(TOP_FACING), Picked::Follow)]);
    let report = do_picked(&mut doc, o, &upright(2.0), Picked::Follow);
    assert!(
        !left_top_sharp(&doc, o),
        "premise: the chamfer grew by following"
    );
    assert_eq!(report.extended, []);
}

#[test]
fn d7_a_resize_that_extends_says_so_in_the_preview_and_the_report() {
    let (mut doc, o) = run_each(&[
        (back_top(TOP_FACING), Picked::Exact),
        (upright(RESIZE_FROM), Picked::Exact),
    ]);
    assert!(left_top_sharp(&doc, o), "premise: not spread yet");
    let chamfer_id = the_chamfer(&doc, o);
    let id = the_round(&doc, o, RESIZE_FROM);
    let preview = doc
        .resize_blend_preview(o, id, &round(RESIZE_TO))
        .expect("the preview builds");
    assert!(preview.clamped.is_none());
    let (report, _) = doc
        .resize_blend(o, id, &round(RESIZE_TO))
        .expect("the resize builds");
    assert!(!left_top_sharp(&doc, o), "premise: spread now");
    assert_eq!(report.extended, [chamfer_id]);
    assert_eq!(preview.extended, report.extended);
}

/// The blend being resized is listed too.
#[test]
fn d7_a_blend_that_extends_by_its_own_resize_is_listed() {
    let (mut doc, o) = run_each(&[
        (back_top(TOP_FACING), Picked::Exact),
        (upright(1.0), Picked::Exact),
    ]);
    assert!(left_top_sharp(&doc, o), "premise: not spread yet");
    let id = the_chamfer(&doc, o);
    let to = chamfer(0.5, 1.0);
    let preview = doc
        .resize_blend_preview(o, id, &to)
        .expect("the preview builds");
    assert!(preview.clamped.is_none());
    let (report, _) = doc.resize_blend(o, id, &to).expect("the resize builds");
    assert!(!left_top_sharp(&doc, o), "premise: spread now");
    assert_eq!(report.extended, [id]);
    assert_eq!(preview.extended, report.extended);
}

/// A removal only releases here; its list is empty. (Removal has no preview
/// to compare with.)
#[test]
fn d7_a_removal_that_releases_lists_nothing() {
    let (mut doc, o, _, _) = p3(TOP_FACING);
    let id = the_round(&doc, o, 2.0);
    let (effects, _) = doc
        .remove_blend_reported(o, id)
        .expect("the round is removed");
    assert_eq!(effects.extended, []);
}

// ─────────────────────────────────────────────────────────────────────── D9

fn face_facing(doc: &Document, o: ObjectId, n: Vec3) -> FaceId {
    let obj = doc.object(o).unwrap();
    obj.faces()
        .iter()
        .find(|(_, f)| f.blend.is_none() && f.plane.normal().approx_eq(n, 1e-9))
        .map(|(id, _)| id)
        .expect("a face facing that way")
}

/// The D19 history with every blend picked `picked`, the front face pushed
/// out 10 mm: three intact blends, each pick on the edge it was made on,
/// where that edge is now, in the list it was made in.
fn d9_push_front(i: usize, picked: Picked) {
    let (mut doc, o) = d19(i, picked, picked);
    let ids = [
        the_chamfer(&doc, o),
        the_round(&doc, o, 3.0),
        the_round(&doc, o, 2.0),
    ];
    let front = face_facing(&doc, o, Vec3::new(0.0, -1.0, 0.0));
    let (_, effects) = doc
        .push_pull_near_blend_reported(PushSite::World, o, front, 10.0 * MM)
        .expect("the push builds");
    assert!(effects.removed.is_empty() && effects.converted.is_empty());
    assert_eq!(effects.extended, []);
    assert_valid_solid(doc.object(o).unwrap());
    intact::assert_all_intact(&doc, o, 3, "pushed");
    let lines = [
        back_top_line(),
        (mm(100.0, -10.0, 40.0), mm(100.0, 60.0, 40.0)),
        (mm(0.0, 60.0, 0.0), mm(0.0, 60.0, 40.0)),
    ];
    let segment = |id: BlendId| {
        let pick = pick_of(&doc, o, id).unwrap_or_else(|| panic!("{id:?} lost its pick"));
        let (held, empty) = match picked {
            Picked::Exact => (pick.exact, pick.follow),
            _ => (pick.follow, pick.exact),
        };
        assert_eq!((held.len(), empty.len()), (1, 0), "{id:?} ({picked:?})");
        held[0]
    };
    for (id, line) in ids.into_iter().zip(lines) {
        let (p, q) = segment(id);
        assert!(on_line(p, line) && on_line(q, line), "{id:?}: {p:?} {q:?}");
    }
    let right = segment(ids[1]);
    assert!(
        (right.0.y.min(right.1.y) - -10.0 * MM).abs() < 1e-9,
        "the pick moved with the pushed edge: {right:?}"
    );
    doc.resize_blend(o, ids[1], &round(1.0))
        .expect("the round resizes");
    intact::assert_all_intact(&doc, o, 3, "resized after the push");
}

#[test]
fn d9_a_push_beside_the_blends_keeps_a_top_facing_chamfers_pick() {
    d9_push_front(TOP_FACING, Picked::Follow);
}

#[test]
fn d9_a_push_beside_the_blends_keeps_an_even_chamfers_pick() {
    d9_push_front(EVEN, Picked::Follow);
}

#[test]
fn d9_a_push_beside_the_blends_keeps_exact_picks() {
    d9_push_front(EVEN, Picked::Exact);
}

#[test]
fn d9_a_facet_push_keeps_the_pick() {
    let (mut doc, o) = run_each(&[(back_top(EVEN), Picked::Follow)]);
    let id = the_chamfer(&doc, o);
    let facet = doc
        .object(o)
        .unwrap()
        .faces()
        .iter()
        .find(|(_, f)| f.blend.is_some_and(|t| t.id == id))
        .map(|(f, _)| f)
        .unwrap();
    let before = pick_of(&doc, o, id);
    assert_pick(before.clone(), &[back_top_line()], &[], "as made");
    let volume = intact::volume(&doc, o);
    doc.push_pull_blend(o, facet, FACET_PUSH * MM)
        .expect("the facet push builds");
    assert!(
        (intact::volume(&doc, o) - volume).abs() > 1.0,
        "premise: the push changed the chamfer"
    );
    intact::assert_all_intact(&doc, o, 1, "pushed");
    assert_eq!(pick_of(&doc, o, id), before);
}

// ────────────────────────────────────────────────────────────────────── D10

fn moved(seg: Seg, t: &Transform) -> Seg {
    (t.apply_point(seg.0), t.apply_point(seg.1))
}

fn d10_maps(t: Transform, what: &str) {
    let (mut doc, o, id, want) = d19_follow(EVEN);
    doc.transform_object(o, &t).expect("the object transforms");
    assert_chamfer_pick(&doc, o, id, moved(want, &t), what);
}

#[test]
fn d10_a_move_maps_the_pick() {
    d10_maps(
        Transform::translation(Vec3::new(0.25, -0.5, 0.125)),
        "moved",
    );
}

#[test]
fn d10_a_rotation_maps_the_pick() {
    d10_maps(
        Transform::rotation(Vec3::new(1.0, 2.0, 3.0), 0.7).unwrap(),
        "rotated",
    );
}

#[test]
fn d10_a_uniform_scale_maps_the_pick() {
    d10_maps(Transform::uniform_scale(2.0), "scaled");
}

#[test]
fn d10_the_state_hash_does_not_see_the_pick() {
    let hash = |picked| {
        let (doc, _) = run_each(&[(back_top(TOP_FACING), picked)]);
        doc.state_hash()
    };
    let none = hash(Picked::None);
    assert_eq!(hash(Picked::Follow), none, "follow");
    assert_eq!(hash(Picked::Exact), none, "exact");
}

/// A follow pick that is exactly the recorded edges rebuilds as no pick does.
#[test]
fn d10_a_redundant_pick_and_none_rebuild_to_the_same_solid() {
    let cmds = |p| run_each(&[(back_top(TOP_FACING), p), (top_right(1.5), Picked::None)]);
    let mut failures = Vec::new();
    for edit in 0..5 {
        let mut results = Vec::new();
        for p in [Picked::Follow, Picked::None] {
            let (mut doc, o) = cmds(p);
            let c = the_chamfer(&doc, o);
            let r = the_round(&doc, o, 1.5);
            match edit {
                0 => doc.resize_blend(o, c, &chamfer(2.0, 3.0)).map(|_| ()),
                1 => doc.resize_blend(o, c, &round(2.0)).map(|_| ()),
                2 => doc.resize_blend(o, r, &round(4.0)).map(|_| ()),
                3 => doc.remove_blend(o, r).map(|_| ()),
                _ => apply(&mut doc, o, &upright(1.0), Picked::None).map(|_| ()),
            }
            .unwrap_or_else(|e| panic!("edit {edit} ({p:?}): {e:?}"));
            results.push((doc, o));
        }
        let (a, b) = (&results[0], &results[1]);
        if !intact::same(a.0.object(a.1).unwrap(), b.0.object(b.1).unwrap())
            || intact::rows(&a.0, a.1) != intact::rows(&b.0, b.1)
        {
            failures.push(format!("edit {edit} differs"));
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

// ────────────────────────────────────────────────────────────────────── D13

/// The D19 history with the chamfer picked `chamfer_pick`, the 3 mm round
/// deleted, then a 1 mm round on the top-right edge: it builds, and three
/// blends are intact.
fn d13_picked(i: usize, chamfer_pick: Picked, rounds_pick: Picked) {
    let (mut doc, o) = d19(i, chamfer_pick, rounds_pick);
    let id = the_round(&doc, o, 3.0);
    doc.remove_blend(o, id).expect("the round is removed");
    let report = apply(&mut doc, o, &top_right(1.0), Picked::Follow)
        .unwrap_or_else(|e| panic!("{}: the 1 mm round after the delete: {e:?}", facings()[i].0));
    assert_nothing_lost(&report, "the 1 mm round");
    assert_valid_solid(doc.object(o).unwrap());
    intact::assert_all_intact(&doc, o, 3, "after the delete");
}

/// [`d13_picked`] with every blend picked by a plain click.
fn d13(i: usize) {
    d13_picked(i, Picked::Follow, Picked::Follow);
}

#[test]
fn d13_a_round_builds_after_a_delete_beside_a_top_facing_chamfer() {
    d13(TOP_FACING);
}

#[test]
fn d13_a_round_builds_after_a_delete_beside_a_back_facing_chamfer() {
    d13(BACK_FACING);
}

#[test]
fn d13_a_round_builds_after_a_delete_beside_an_even_chamfer() {
    d13(EVEN);
}

#[test]
fn d13_a_round_builds_after_a_delete_beside_an_exactly_picked_chamfer() {
    for i in [TOP_FACING, BACK_FACING, EVEN] {
        d13_picked(i, Picked::Exact, Picked::Follow);
    }
}

/// A chamfer whose record has no pick (a file saved before picks, a blend
/// restored by derivation) is still put back from the edges it holds.
#[test]
#[ignore = "still refused UnsupportedVertex for a record without a pick"]
fn d13_a_round_builds_after_a_delete_beside_a_back_facing_chamfer_without_a_pick() {
    d13_picked(BACK_FACING, Picked::None, Picked::None);
}

#[test]
#[ignore = "still refused UnsupportedVertex for a record without a pick"]
fn d13_a_round_builds_after_a_delete_beside_an_even_chamfer_without_a_pick() {
    d13_picked(EVEN, Picked::None, Picked::None);
}

// ───────────────────────────────────────────────── stops and radius handles

/// The back-top chamfer picked `picked` and stopped `stops`, a 3 mm round on
/// the top-right edge after it, then that round resized to 1 mm. Returns the
/// document and how many put-backs each form built in the resize.
fn chamfer_beside_a_resized_round(
    i: usize,
    stops: Option<kernel::BlendStops>,
    picked: Picked,
) -> (Document, ObjectId, [usize; 4], BlendReport) {
    let (mut doc, o) = intact::drawn_box();
    let mut spec = spec_for(doc.object(o).unwrap(), &back_top(i), picked);
    spec.stops = stops;
    doc.blend_edges(o, &spec).expect("the chamfer builds");
    do_picked(&mut doc, o, &top_right(3.0), Picked::None);
    let neighbor = the_round(&doc, o, 3.0);
    let before = kernel::blend_put_back_forms_for_test();
    let (report, _) = doc
        .resize_blend(o, neighbor, &round(1.0))
        .expect("the round resizes");
    let after = kernel::blend_put_back_forms_for_test();
    assert_valid_solid(doc.object(o).unwrap());
    (
        doc,
        o,
        std::array::from_fn(|f| after[f] - before[f]),
        report,
    )
}

/// Stops are measured along the chain the record holds, so a stopped blend
/// is put back from that chain whatever was picked: the solid is the one a
/// record without a pick gives, and the record keeps its pick.
#[test]
fn a_stopped_blend_with_a_pick_is_put_back_as_one_without() {
    let stops = Some(kernel::BlendStops {
        start: 20.0 * MM,
        end: 0.0,
    });
    for i in [TOP_FACING, EVEN] {
        let (picked, p, forms, report) = chamfer_beside_a_resized_round(i, stops, Picked::Follow);
        let (plain, q, _, _) = chamfer_beside_a_resized_round(i, stops, Picked::None);
        assert_nothing_lost(&report, "the round resized");
        assert_eq!(
            forms,
            [0, 0, 0, 2],
            "the round and the chamfer are put back, neither by a pick"
        );
        assert!(
            intact::same(picked.object(p).unwrap(), plain.object(q).unwrap()),
            "{}: {} mm^3 with a pick, {} without",
            facings()[i].0,
            intact::volume(&picked, p),
            intact::volume(&plain, q)
        );
        assert_eq!(intact::rows(&picked, p), intact::rows(&plain, q));
        let chamfer = the_chamfer(&picked, p);
        assert!(
            pick_of(&picked, p, chamfer).is_some(),
            "{}: the record keeps its pick",
            facings()[i].0
        );
    }
}

/// The same history without stops puts the chamfer back from its pick, and
/// without the pick loses it, so the spec above has a pick that matters.
#[test]
fn reference_the_same_blend_without_stops_is_put_back_from_its_pick() {
    for i in [TOP_FACING, EVEN] {
        let (picked, p, forms, report) = chamfer_beside_a_resized_round(i, None, Picked::Follow);
        let (plain, q, _, lost) = chamfer_beside_a_resized_round(i, None, Picked::None);
        assert_nothing_lost(&report, "the round resized");
        assert!(forms[0] > 0, "put back by its pick: {forms:?}");
        assert!(!lost.removed.is_empty(), "lost without a pick");
        assert!(!intact::same(
            picked.object(p).unwrap(),
            plain.object(q).unwrap()
        ));
    }
}
