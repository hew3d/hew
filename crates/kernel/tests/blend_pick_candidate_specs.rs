//! Executable specs for the chains a click offers
//! ([`Object::pick_candidates`]).
//!
//! A tangent chain can run round the flat end an earlier blend left on a
//! face: the end's outline is smooth into the edges either side of it. The
//! outline's bend limits how large a ball rolls along the whole chain, so a
//! click there offers shorter chains too, cut just before such an outline,
//! longest first, each with the largest size it blends at. The size asked
//! decides: the longest chain that reaches it. A chain that crosses no such
//! outline, or a click on the outline itself, offers the tangent chain alone.
//!
//! The box is 100 x 60 x 40 mm, drawn and pushed up, with one corner at the
//! origin. The boss is a 20 mm square standing 5 mm on the middle of a 60 mm
//! square plate 4 mm thick (z 0..4 mm).
//!
//! Lengths are meters.

use crate::common;

use common::curves::*;
use kernel::{
    BlendError, BlendId, BlendProfile, BlendSpec, BooleanOp, CornerStyle, Document, DocumentError,
    EdgeId, LimitFeature, NodeId, Object, ObjectId, PickCandidate, Plane, Point3, Transform, Vec3,
};
use std::collections::BTreeSet;

const MM: f64 = 1e-3;
/// A size no edge of these fixtures takes, so a candidate's limit is its own.
const HUGE: f64 = 100.0 * MM;

/// A point on the middle of an edge, millimeters.
type Click = (f64, f64, f64);

const ALONG_X: Click = (50.0, 0.0, 40.0);
const ALONG_Y: Click = (0.0, 30.0, 40.0);
const ALONG_Y_FAR: Click = (100.0, 30.0, 40.0);
const UPRIGHT: Click = (0.0, 0.0, 20.0);

/// The three first and second edges of the box a pick is tried on: level
/// then level, level then upright, upright then level.
const PAIRS: [(Click, Click); 3] = [(ALONG_X, ALONG_Y), (ALONG_X, UPRIGHT), (UPRIGHT, ALONG_X)];

fn mm(x: f64, y: f64, z: f64) -> Point3 {
    p3(x * MM, y * MM, z * MM)
}

// ------------------------------------------------------------- fixtures

fn drawn_box() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let s = doc
        .add_sketch(Plane::from_point_normal(mm(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let c = [(0.0, 0.0), (100.0, 0.0), (100.0, 60.0), (0.0, 60.0)];
        for i in 0..4 {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            sk.add_segment(mm(a.0, a.1, 0.0), mm(b.0, b.1, 0.0))
                .unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let region = doc.extrudable_regions(s).unwrap()[0];
    let o = doc.extrude_region(s, region, 40.0 * MM).unwrap().0;
    (doc, o)
}

/// The plate and square boss, joined.
fn boss() -> Object {
    let block = |lo: (f64, f64, f64), hi: (f64, f64, f64)| {
        let mut b = box_xyz((hi.0 - lo.0) * MM, (hi.1 - lo.1) * MM, (hi.2 - lo.2) * MM);
        b.apply_transform(&Transform::translation(Vec3::new(
            lo.0 * MM,
            lo.1 * MM,
            lo.2 * MM,
        )))
        .unwrap();
        b
    };
    Object::boolean(
        BooleanOp::Union,
        &block((-30.0, -30.0, 0.0), (30.0, 30.0, 4.0)),
        &block((-10.0, -10.0, 2.0), (10.0, 10.0, 9.0)),
        &Transform::IDENTITY,
    )
    .unwrap()
}

/// The sharp edge that passes through `at`.
fn edge_through(obj: &Object, at: Click) -> EdgeId {
    let at = mm(at.0, at.1, at.2);
    let hits: Vec<EdgeId> = obj
        .edges()
        .keys()
        .filter(|&e| {
            let (p, q) = obj.edge_endpoints(e).unwrap();
            let d = q - p;
            let t = (at - p).dot(d) / d.dot(d);
            obj.edge_convexity(e).is_some()
                && (0.0..=1.0).contains(&t)
                && (p + d * t).approx_eq(at, 1e-9)
        })
        .collect();
    assert_eq!(hits.len(), 1, "one sharp edge through {at:?}");
    hits[0]
}

fn round(size: f64) -> BlendProfile {
    BlendProfile::Round {
        radius: size,
        segments: 6,
    }
}

fn chamfer(size: f64) -> BlendProfile {
    BlendProfile::Chamfer {
        setback_a: size,
        setback_b: size,
    }
}

fn spec(edges: Vec<EdgeId>, profile: BlendProfile) -> BlendSpec {
    BlendSpec {
        pick: None,
        edges,
        profile,
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

/// What the click on `clicked` offers for a round of any size.
fn rounds(obj: &Object, clicked: EdgeId, propagate: bool) -> Vec<PickCandidate> {
    obj.pick_candidates(clicked, propagate, &spec(Vec::new(), round(HUGE)))
}

/// The chain `offered` gives a blend of `size`: the longest whose largest
/// size reaches it, else the shortest.
fn choose(offered: &[PickCandidate], size: f64) -> &PickCandidate {
    offered
        .iter()
        .find(|c| c.max.is_none_or(|m| m >= size))
        .or_else(|| offered.last())
        .expect("a candidate")
}

/// Clicks `at` and blends it with `profile`, with the default propagation.
fn click(doc: &mut Document, o: ObjectId, at: Click, profile: BlendProfile) {
    let obj = doc.object(o).unwrap();
    let like = spec(Vec::new(), profile.clone());
    let offered = obj.pick_candidates(edge_through(obj, at), true, &like);
    let edges = choose(&offered, profile.size().unwrap()).edges.clone();
    doc.blend_edges(o, &spec(edges, profile.clone()))
        .unwrap_or_else(|e| panic!("{profile:?} at {at:?}: {e:?}"));
}

/// The box with `at` rounded at `size`.
fn rounded_box(at: Click, size: f64) -> (Document, ObjectId) {
    let (mut doc, o) = drawn_box();
    click(&mut doc, o, at, round(size));
    (doc, o)
}

fn set(edges: &[EdgeId]) -> BTreeSet<EdgeId> {
    edges.iter().copied().collect()
}

/// The edges of `chain` with a blend face on one side.
fn beside_a_blend(obj: &Object, chain: &[EdgeId]) -> Vec<EdgeId> {
    chain
        .iter()
        .copied()
        .filter(|&e| {
            let (a, b) = obj.edge_faces_for_test(e).unwrap();
            obj.faces()[a].blend.is_some() || obj.faces()[b].blend.is_some()
        })
        .collect()
}

/// What every list of several candidates is: led by the tangent chain, each
/// holding the clicked edge and part of that chain, longest first, each with
/// a limit above the one before it.
fn assert_well_formed(obj: &Object, clicked: EdgeId, offered: &[PickCandidate], what: &str) {
    let whole = set(&obj.picked_edge(clicked, true));
    assert_eq!(set(&offered[0].edges), whole, "{what}: the first is whole");
    for c in offered {
        assert!(c.edges.contains(&clicked), "{what}: {c:?}");
        assert!(set(&c.edges).is_subset(&whole), "{what}: {c:?}");
        assert_eq!(set(&c.edges).len(), c.edges.len(), "{what}: {c:?}");
    }
    for w in offered.windows(2) {
        assert!(w[0].edges.len() > w[1].edges.len(), "{what}: {offered:?}");
        assert!(
            w[0].max.expect("a limit") < w[1].max.expect("a limit"),
            "{what}: {offered:?}"
        );
    }
}

fn assert_one_plain_candidate(obj: &Object, clicked: EdgeId, propagate: bool, what: &str) {
    assert_eq!(
        rounds(obj, clicked, propagate),
        vec![PickCandidate {
            edges: obj.picked_edge(clicked, propagate),
            max: None,
        }],
        "{what}"
    );
}

fn assert_same_solid(got: &Object, want: &Object, what: &str) {
    assert_valid_solid(got);
    let (g, w) = (signed_volume(got), signed_volume(want));
    assert!(
        (g - w).abs() < 1e-15,
        "{what}: volume {} mm^3, wants {}",
        g * 1e9,
        w * 1e9
    );
    assert!(
        kernel::same_geometry_for_test(got, want, 1e-9),
        "{what}: the faces differ"
    );
}

/// The blends of `o`, all intact, as `(size in micrometers, id)` by size.
fn blends(doc: &Document, o: ObjectId) -> Vec<(i64, BlendId)> {
    let feats = doc.blend_features(o).unwrap();
    assert!(feats.iter().all(|f| f.intact), "{feats:?}");
    let mut out: Vec<(i64, BlendId)> = feats
        .iter()
        .map(|f| ((f.size.expect("a size") * 1e6).round() as i64, f.id))
        .collect();
    out.sort_by_key(|x| x.0);
    out
}

fn blend_of_size(doc: &Document, o: ObjectId, micrometers: i64) -> BlendId {
    blends(doc, o)
        .into_iter()
        .find(|x| x.0 == micrometers)
        .unwrap_or_else(|| panic!("no {micrometers} um blend"))
        .1
}

// --------------------------------------------------------- one candidate

#[test]
fn on_a_model_with_no_blend_a_click_offers_the_picked_chain_and_searches_nothing() {
    let (doc, o) = drawn_box();
    for obj in [doc.object(o).unwrap(), &boss()] {
        for e in obj.sharp_edges() {
            for propagate in [true, false] {
                let before = kernel::limit_searches_for_test();
                assert_one_plain_candidate(obj, e, propagate, "no blend");
                assert_eq!(kernel::limit_searches_for_test(), before);
            }
        }
    }
}

#[test]
fn without_propagation_a_click_offers_the_edge_alone() {
    for (first, second) in PAIRS {
        let (doc, o) = rounded_box(first, 0.5 * MM);
        let obj = doc.object(o).unwrap();
        assert_one_plain_candidate(obj, edge_through(obj, second), false, "propagate false");
    }
}

#[test]
fn a_click_on_the_end_outline_itself_offers_the_tangent_chain_alone() {
    for (first, second) in PAIRS {
        let (doc, o) = rounded_box(first, 0.5 * MM);
        let obj = doc.object(o).unwrap();
        let whole = obj.picked_edge(edge_through(obj, second), true);
        let outline = beside_a_blend(obj, &whole);
        assert_eq!(outline.len(), 6, "the fixture's end outline");
        for e in outline {
            let before = kernel::limit_searches_for_test();
            assert_one_plain_candidate(obj, e, true, "on the outline");
            assert_eq!(kernel::limit_searches_for_test(), before);
        }
    }
}

// ----------------------------------------------------- several candidates

#[test]
fn after_a_half_millimeter_round_a_click_beside_it_offers_the_whole_chain_then_the_edge_alone() {
    for (first, second) in PAIRS {
        let (doc, o) = rounded_box(first, 0.5 * MM);
        let obj = doc.object(o).unwrap();
        let clicked = edge_through(obj, second);
        let before = doc.state_hash();
        let offered = rounds(obj, clicked, true);
        assert_eq!(doc.state_hash(), before);
        let what = format!("{first:?} then {second:?}");
        assert_eq!(offered.len(), 2, "{what}: {offered:?}");
        assert_well_formed(obj, clicked, &offered, &what);
        assert_eq!(offered[0].edges.len(), 8, "{what}");
        let whole = offered[0].max.unwrap();
        assert!((0.495 * MM..0.501 * MM).contains(&whole), "{what}: {whole}");
        assert_eq!(offered[1].edges, vec![clicked], "{what}");
        let alone = offered[1].max.unwrap();
        assert!(alone > 10.0 * MM, "{what}: {alone}");
        for c in &offered {
            let max = c.max.unwrap();
            obj.blend_edges(&spec(c.edges.clone(), round(max)))
                .unwrap_or_else(|e| panic!("{what}: at its own limit {max}: {e:?}"));
        }
    }
}

#[test]
fn every_size_up_to_the_picks_largest_builds_and_the_chain_never_grows() {
    for (first, second) in PAIRS {
        let (doc, o) = rounded_box(first, 0.5 * MM);
        let obj = doc.object(o).unwrap();
        let offered = rounds(obj, edge_through(obj, second), true);
        let largest = offered.last().unwrap().max.expect("a limit");
        let mut sizes: Vec<f64> = (2..=40).map(|k| 0.05 * f64::from(k) * MM).collect();
        sizes.extend([0.499, 0.501, 3.0, 5.0, 10.0, 20.0, 30.0].map(|s| s * MM));
        sizes.extend(offered.iter().filter_map(|c| c.max));
        sizes.push(0.999 * largest);
        sizes.retain(|&s| s <= largest);
        sizes.sort_by(f64::total_cmp);
        let mut longer = set(&offered[0].edges);
        for s in sizes {
            let chain = choose(&offered, s).edges.clone();
            assert!(
                set(&chain).is_subset(&longer),
                "{second:?} at {s}: the chain grew"
            );
            longer = set(&chain);
            let (after, _) = obj
                .blend_edges(&spec(chain, round(s)))
                .unwrap_or_else(|e| panic!("{first:?} then {second:?} at {s}: {e:?}"));
            assert_valid_solid(&after);
        }
    }
}

#[test]
fn one_millimeter_twice_equals_the_three_edges_in_one_command() {
    let (mut doc, o) = rounded_box(ALONG_X, MM);
    click(&mut doc, o, ALONG_Y, round(MM));
    let (mut want, w) = drawn_box();
    let obj = want.object(w).unwrap();
    let edges = [ALONG_X, ALONG_Y, UPRIGHT]
        .map(|c| edge_through(obj, c))
        .to_vec();
    want.blend_edges(w, &spec(edges, round(MM))).unwrap();
    assert_same_solid(doc.object(o).unwrap(), want.object(w).unwrap(), "1 then 1");
}

/// Rounds of `left` and `right` on the two top edges that meet the front one
/// at its ends, then 1 mm clicked on the front edge. The end of the smaller
/// round bounds the whole chain below 1 mm, so the chain cut on that side
/// alone is the one taken: it keeps the other end's outline and the upright
/// past it.
fn between_two_rounds(left: f64, right: f64) {
    let (mut doc, o) = drawn_box();
    click(&mut doc, o, ALONG_Y, round(left));
    click(&mut doc, o, ALONG_Y_FAR, round(right));
    let what = format!("between {left} and {right}");
    let obj = doc.object(o).unwrap();
    let clicked = edge_through(obj, ALONG_X);
    let offered = rounds(obj, clicked, true);
    assert_eq!(offered.len(), 3, "{what}: {offered:?}");
    assert_well_formed(obj, clicked, &offered, &what);
    let max: Vec<f64> = offered.iter().map(|c| c.max.unwrap()).collect();
    assert!(
        (0.495 * MM..0.501 * MM).contains(&max[0]),
        "{what}: {max:?}"
    );
    assert!((1.99 * MM..2.001 * MM).contains(&max[1]), "{what}: {max:?}");
    assert!(max[2] > 10.0 * MM, "{what}: {max:?}");
    assert_eq!(offered[2].edges, vec![clicked], "{what}");

    // The one-sided chain: everything but the smaller end's side.
    let small_end = if left < right { 0.0 } else { 100.0 * MM };
    let kept: BTreeSet<EdgeId> = offered[0]
        .edges
        .iter()
        .copied()
        .filter(|&e| {
            let (p, q) = obj.edge_endpoints(e).unwrap();
            ((p.x + q.x) / 2.0 - small_end).abs() > 0.6 * MM
        })
        .collect();
    assert_eq!(kept.len(), 8, "{what}: one outline, its upright, the edge");
    assert_eq!(set(&offered[1].edges), kept, "{what}");
    assert_eq!(set(&choose(&offered, MM).edges), kept, "{what}");
    click(&mut doc, o, ALONG_X, round(MM));

    // The same three rounds made largest first.
    let (small_at, large_at) = if left < right {
        (ALONG_Y, ALONG_Y_FAR)
    } else {
        (ALONG_Y_FAR, ALONG_Y)
    };
    let (mut want, w) = drawn_box();
    click(&mut want, w, large_at, round(left.max(right)));
    click(&mut want, w, ALONG_X, round(MM));
    click(&mut want, w, small_at, round(left.min(right)));
    assert_same_solid(doc.object(o).unwrap(), want.object(w).unwrap(), &what);
    assert_eq!(blends(&doc, o).len(), 3, "{what}");
}

#[test]
fn between_a_smaller_and_a_larger_round_a_click_cuts_the_smaller_side_only() {
    between_two_rounds(0.5 * MM, 2.0 * MM);
}

#[test]
fn between_a_larger_and_a_smaller_round_a_click_cuts_the_smaller_side_only() {
    between_two_rounds(2.0 * MM, 0.5 * MM);
}

#[test]
fn a_one_millimeter_chamfer_after_a_half_millimeter_round_builds() {
    for (first, second) in PAIRS {
        let (mut doc, o) = rounded_box(first, 0.5 * MM);
        let mut want = doc.clone();
        let obj = want.object(o).unwrap();
        let alone = vec![edge_through(obj, second)];
        want.blend_edges(o, &spec(alone, chamfer(MM))).unwrap();
        click(&mut doc, o, second, chamfer(MM));
        assert_same_solid(
            doc.object(o).unwrap(),
            want.object(o).unwrap(),
            &format!("chamfer at {second:?}"),
        );
    }
}

// ------------------------------------------------------------------ boss

/// The size the shortest candidate (or the only one) reaches.
fn largest_of(obj: &Object, offered: &[PickCandidate], profile: BlendProfile) -> f64 {
    let last = offered.last().expect("a candidate");
    last.max.unwrap_or_else(|| {
        obj.max_blend_size(&spec(last.edges.clone(), profile))
            .expect("a limit")
            .max
    })
}

/// Every size up to the pick's largest is the whole tangent chain, and
/// builds.
fn assert_whole_at_every_size(obj: &Object, clicked: EdgeId, what: &str) {
    let whole = set(&obj.picked_edge(clicked, true));
    let offered = rounds(obj, clicked, true);
    let largest = largest_of(obj, &offered, round(HUGE));
    assert!(largest > 4.0 * MM, "{what}: {offered:?}");
    let mut sizes = [0.1, 0.5, 0.99, 1.0, 1.01, 2.0, 3.0, 4.0]
        .map(|s| s * MM)
        .to_vec();
    sizes.push(largest);
    for s in sizes {
        let chain = choose(&offered, s).edges.clone();
        assert_eq!(set(&chain), whole, "{what} at {s}: {offered:?}");
        let (after, _) = obj
            .blend_edges(&spec(chain, round(s)))
            .unwrap_or_else(|e| panic!("{what} at {s}: {e:?}"));
        assert_valid_solid(&after);
    }
}

#[test]
fn after_a_vertical_round_a_boss_base_click_is_the_wrapped_chain_at_every_size() {
    for rv in [0.5, 1.0] {
        let o = boss();
        let vertical = edge_through(&o, (10.0, 10.0, 6.5));
        let (after, _) = o
            .blend_edges(&spec(vec![vertical], round(rv * MM)))
            .unwrap();
        let clicked = edge_through(&after, (10.0, 0.0, 4.0));
        let whole = after.picked_edge(clicked, true);
        assert_eq!(
            beside_a_blend(&after, &whole).len(),
            6,
            "the chain runs round the vertical round's end"
        );
        assert_whole_at_every_size(&after, clicked, &format!("base after vertical {rv}"));
    }
}

#[test]
fn after_a_base_round_a_boss_vertical_click_still_includes_the_end_outline() {
    let o = boss();
    let base = edge_through(&o, (0.0, -10.0, 4.0));
    let (after, _) = o.blend_edges(&spec(vec![base], round(MM))).unwrap();
    let clicked = edge_through(&after, (10.0, -10.0, 7.0));
    let whole = after.picked_edge(clicked, true);
    assert_eq!(whole.len(), 7, "the upright and the end outline");
    assert_whole_at_every_size(&after, clicked, "vertical after base");
}

// ---------------------------------------------------------------- resize

/// A chain made whole at 0.4 mm after a 0.5 mm round (the clicked edge, the
/// end outline and the third edge) keeps all its edges when resized: the
/// click is not consulted again. Asked for 1 mm it either builds or refuses
/// naming a largest size below that, which then builds.
#[test]
fn resizing_a_chain_made_whole_builds_or_stops_at_a_size_that_does() {
    let (mut doc, o) = rounded_box(ALONG_X, 0.5 * MM);
    let obj = doc.object(o).unwrap();
    let whole = obj.picked_edge(edge_through(obj, ALONG_Y), true);
    assert_eq!(whole.len(), 8);
    let offered = obj.pick_candidates(
        edge_through(obj, ALONG_Y),
        true,
        &spec(Vec::new(), round(0.4 * MM)),
    );
    assert_eq!(set(&choose(&offered, 0.4 * MM).edges), set(&whole));
    click(&mut doc, o, ALONG_Y, round(0.4 * MM));
    let made = blend_of_size(&doc, o, 400);
    let before = doc.state_hash();
    match doc.clone().resize_blend(o, made, &round(MM)) {
        Ok(_) => {
            doc.resize_blend(o, made, &round(MM)).unwrap();
            assert_valid_solid(doc.object(o).unwrap());
        }
        Err(DocumentError::Blend(BlendError::RadiusTooLarge { max, limited_by })) => {
            assert!(max > 0.0 && max < MM, "{max} {limited_by:?}");
            assert_ne!(limited_by, LimitFeature::Unknown);
            assert_eq!(doc.state_hash(), before);
            doc.resize_blend(o, made, &round(max)).unwrap();
            assert_valid_solid(doc.object(o).unwrap());
        }
        Err(e) => panic!("resize to 1 mm: {e:?}"),
    }
}

// -------------------------------------------------------------- instance

#[test]
fn through_an_instance_the_candidates_are_the_members_with_limits_in_world_units() {
    let (mut doc, o) = rounded_box(ALONG_X, 0.5 * MM);
    let (_, instance, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    doc.transform_instance(instance, &Transform::uniform_scale(2.0))
        .unwrap();
    let obj = doc.object(o).unwrap();
    let clicked = edge_through(obj, ALONG_Y);
    let own = obj.pick_candidates(clicked, true, &spec(Vec::new(), round(HUGE / 2.0)));
    let before = doc.state_hash();
    let through = doc
        .pick_candidates_in_instance(instance, o, clicked, true, &spec(Vec::new(), round(HUGE)))
        .unwrap();
    assert_eq!(doc.state_hash(), before);
    assert_eq!(own.len(), 2);
    assert_eq!(through.len(), own.len());
    for (t, m) in through.iter().zip(&own) {
        assert_eq!(t.edges, m.edges);
        let (t, m) = (t.max.unwrap(), m.max.unwrap());
        assert!((t - 2.0 * m).abs() < 1e-12, "{t} against twice {m}");
    }
}

#[test]
fn through_a_stretched_instance_a_pick_refuses_as_the_blend_does() {
    let (mut doc, o) = drawn_box();
    let (_, instance, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    doc.transform_instance(instance, &Transform::scale(Vec3::new(1.0, 2.0, 1.0)))
        .unwrap();
    let clicked = edge_through(doc.object(o).unwrap(), ALONG_Y);
    assert_eq!(
        doc.pick_candidates_in_instance(instance, o, clicked, true, &spec(Vec::new(), round(MM)))
            .unwrap_err(),
        DocumentError::Blend(BlendError::NonUniformInstance)
    );
}
