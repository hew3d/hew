//! Executable specs for blends made one after another around the foot of a
//! boss: each command succeeds, blends only what was picked, and leaves
//! every blend one that can be resized, and removed to give what never
//! asking for it gives.
//!
//! The fixtures are a 60 mm square plate 4 mm thick with a boss 5 mm tall
//! on it, drawn and pushed up: a 20 mm square one, and one whose wall
//! toward +x leans out in plan. Edges are named by a point on them.
//!
//! Lengths are meters unless named in millimeters.

use crate::common;

use common::curves::*;
use kernel::{
    BlendId, BlendProfile, BlendSpec, BooleanOp, CornerStyle, Document, EdgeId, FaceId, Object,
    ObjectId, Plane, Point3, Vec3,
};

const MM: f64 = 1e-3;
const SEGMENTS: u32 = 6;

fn mm(x: f64, y: f64, z: f64) -> Point3 {
    p3(x * MM, y * MM, z * MM)
}

fn draw_prism(doc: &mut Document, outline: &[(f64, f64)], z: f64, h: f64) -> ObjectId {
    let s = doc
        .add_sketch(Plane::from_point_normal(mm(0.0, 0.0, z), Vec3::new(0.0, 0.0, 1.0)).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        for i in 0..outline.len() {
            let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
            sk.add_segment(mm(a.0, a.1, z), mm(b.0, b.1, z)).unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let region = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, region, h * MM).unwrap().0
}

fn boss_of(footprint: &[(f64, f64)]) -> (Document, ObjectId) {
    let mut doc = Document::new();
    let plate = draw_prism(
        &mut doc,
        &[(-30.0, -30.0), (30.0, -30.0), (30.0, 30.0), (-30.0, 30.0)],
        0.0,
        4.0,
    );
    let stem = draw_prism(&mut doc, footprint, 2.0, 7.0);
    let o = doc.boolean(BooleanOp::Union, plate, stem).unwrap().0;
    (doc, o)
}

fn square_boss() -> (Document, ObjectId) {
    boss_of(&[(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)])
}

fn skew_boss() -> (Document, ObjectId) {
    boss_of(&[(-10.0, -10.0), (10.0, -10.0), (14.0, 8.0), (-10.0, 10.0)])
}

fn edge_through(obj: &Object, at: Point3) -> EdgeId {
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

fn round(r: f64) -> BlendProfile {
    BlendProfile::Round {
        radius: r * MM,
        segments: SEGMENTS,
    }
}

fn chamfer(a: f64, b: f64) -> BlendProfile {
    BlendProfile::Chamfer {
        setback_a: a * MM,
        setback_b: b * MM,
    }
}

fn bundled(id: &str, width: f64) -> BlendProfile {
    let shape = kernel::bundled_profiles()
        .iter()
        .find(|b| b.0 == id)
        .expect("a bundled profile")
        .2;
    BlendProfile::Custom {
        shape: shape(),
        width: width * MM,
        arc_segments: 4,
    }
}

/// One Fillet command: a click at `at` with or without propagation.
#[derive(Clone, Debug)]
struct Cmd {
    at: Point3,
    propagate: bool,
    profile: BlendProfile,
    /// The outward normal of the face beside the clicked edge that takes
    /// the profile's first side.
    primary: Option<Vec3>,
}

fn cmd(at: Point3, profile: BlendProfile) -> Cmd {
    Cmd {
        at,
        propagate: true,
        profile,
        primary: None,
    }
}

fn blend_ids(doc: &Document, o: ObjectId) -> Vec<BlendId> {
    let feats = doc.blend_features(o).unwrap();
    feats.iter().map(|f| f.id).collect()
}

/// Runs one command. The id returned is the blend it added, or none where
/// it joined a blend already there.
fn try_blend(doc: &mut Document, o: ObjectId, c: &Cmd) -> Result<Option<BlendId>, String> {
    let had = blend_ids(doc, o);
    let obj = doc.object(o).unwrap();
    let clicked = edge_through(obj, c.at);
    let primary: Option<FaceId> = c.primary.map(|n| {
        let (f, g) = obj.edge_faces_for_test(clicked).unwrap();
        let faces = [f, g];
        faces
            .into_iter()
            .find(|&f| obj.faces()[f].plane.normal().approx_eq(n, 1e-9))
            .unwrap_or_else(|| panic!("no face facing {n:?} beside the edge at {:?}", c.at))
    });
    let spec = BlendSpec {
        pick: None,
        edges: obj.picked_edge(clicked, c.propagate),
        profile: c.profile.clone(),
        primary,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    doc.blend_edges(o, &spec).map_err(|e| format!("{e:?}"))?;
    Ok(blend_ids(doc, o).into_iter().find(|id| !had.contains(id)))
}

/// Runs the commands on a fresh `fixture`; every one succeeds and leaves a
/// valid solid. The ids are the blends' in command order.
fn run(
    fixture: fn() -> (Document, ObjectId),
    cmds: &[Cmd],
) -> (Document, ObjectId, Vec<Option<BlendId>>) {
    let (mut doc, o) = fixture();
    let ids = cmds
        .iter()
        .map(|c| {
            let id = try_blend(&mut doc, o, c)
                .unwrap_or_else(|e| panic!("{:?} at {:?}: {e}", c.profile, c.at));
            assert_valid_solid(doc.object(o).unwrap());
            id
        })
        .collect();
    (doc, o, ids)
}

/// The blend command `i` added.
fn own(ids: &[Option<BlendId>], i: usize) -> BlendId {
    ids[i].unwrap_or_else(|| panic!("command {i} added no blend of its own"))
}

fn volume(doc: &Document, o: ObjectId) -> f64 {
    signed_volume(doc.object(o).unwrap()) * 1e9
}

fn same(a: &Object, b: &Object) -> bool {
    kernel::same_geometry_for_test(a, b, kernel::tol::BLEND_VERIFY)
}

fn assert_all_intact(doc: &Document, o: ObjectId, count: usize, what: &str) {
    let feats = doc.blend_features(o).unwrap();
    assert_eq!(feats.len(), count, "{what}: {feats:?}");
    assert!(feats.iter().all(|f| f.intact), "{what}: {feats:?}");
}

/// Removing the blend command `i` made gives the solid the other commands
/// make without it.
fn removing_is_never_asking(
    fixture: fn() -> (Document, ObjectId),
    cmds: &[Cmd],
    i: usize,
) -> Result<(), String> {
    let (mut doc, o, ids) = run(fixture, cmds);
    doc.remove_blend(o, own(&ids, i))
        .map_err(|e| format!("removing blend {i}: {e:?}"))?;
    let mut others = cmds.to_vec();
    others.remove(i);
    let (alone, a, _) = run(fixture, &others);
    if !same(doc.object(o).unwrap(), alone.object(a).unwrap()) {
        return Err(format!(
            "removing blend {i}: {} mm^3, never asking for it gives {}",
            volume(&doc, o),
            volume(&alone, a)
        ));
    }
    Ok(())
}

/// Resizing the blend command `i` made to the size it has changes nothing.
fn resizing_to_its_own_size_changes_nothing(
    fixture: fn() -> (Document, ObjectId),
    cmds: &[Cmd],
    i: usize,
) -> Result<(), String> {
    let (mut doc, o, ids) = run(fixture, cmds);
    let was = doc.object(o).unwrap().clone();
    doc.resize_blend(o, own(&ids, i), &cmds[i].profile)
        .map_err(|e| format!("resizing blend {i} to its own size: {e:?}"))?;
    assert_valid_solid(doc.object(o).unwrap());
    if !same(doc.object(o).unwrap(), &was) {
        return Err(format!("resizing blend {i} to its own size changed it"));
    }
    Ok(())
}

fn report(failures: Vec<String>) {
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

// ------------- an upright round over a smaller blend of one base edge

/// The base edge of the wall at x = -10.
fn base_west() -> Point3 {
    mm(-10.0, 0.0, 4.0)
}

/// The upright edge at (-10, -10), at a height every base blend leaves.
fn upright_southwest() -> Point3 {
    mm(-10.0, -10.0, 8.5)
}

/// A blend of the west base edge alone, then a round on the upright edge at
/// its end. The base edge of the wall at y = -10 was never picked: past the
/// upright round it stays a sharp inside edge, nothing is built out from
/// that wall, and rounding the upright (an outside edge) adds no material.
/// Removing the round gives the base blend alone.
fn the_unpicked_base_edge_stays_sharp(base: BlendProfile, r: f64) {
    let first = Cmd {
        propagate: false,
        ..cmd(base_west(), base)
    };
    let (alone, a, _) = run(square_boss, std::slice::from_ref(&first));
    let cmds = [first.clone(), cmd(upright_southwest(), round(r))];
    let (doc, o, _) = run(square_boss, &cmds);
    let obj = doc.object(o).unwrap();
    let built_out: Vec<Point3> = obj
        .vertices()
        .values()
        .map(|v| v.position)
        .filter(|p| {
            p.y < -10.0 * MM - 1e-9
                && p.y > -20.0 * MM
                && p.x > (-10.0 + r) * MM + 1e-9
                && p.z > 4.0 * MM - 1e-9
        })
        .collect();
    assert!(
        built_out.is_empty(),
        "material built out from the unpicked wall: {built_out:?}"
    );
    let edge = edge_through(obj, mm(8.0, -10.0, 4.0));
    assert_eq!(
        obj.edge_convexity(edge),
        Some(kernel::Convexity::Concave),
        "the unpicked base edge"
    );
    let (got, before) = (volume(&doc, o), volume(&alone, a));
    // The most an upright round can take: its corner over the boss's height.
    let most = (1.0 - std::f64::consts::FRAC_PI_4) * r * r * 5.0 * 1.2;
    assert!(
        got < before && got > before - most,
        "{got} mm^3 after the round, {before} before it"
    );
    assert_all_intact(&doc, o, 2, "both");
    report(
        removing_is_never_asking(square_boss, &cmds, 1)
            .err()
            .into_iter()
            .collect(),
    );
}

#[test]
fn a_half_millimeter_upright_round_over_a_small_base_chamfer_blends_nothing_unpicked() {
    the_unpicked_base_edge_stays_sharp(chamfer(0.3, 0.3), 0.5);
}

#[test]
fn a_two_millimeter_upright_round_over_a_base_chamfer_blends_nothing_unpicked() {
    the_unpicked_base_edge_stays_sharp(chamfer(1.0, 1.0), 2.0);
}

#[test]
fn a_millimeter_and_a_half_upright_round_over_a_large_base_chamfer_blends_nothing_unpicked() {
    the_unpicked_base_edge_stays_sharp(chamfer(3.0, 3.0), 1.5);
}

/// A 3 mm chamfer on the west base edge and then a round of `r` mm on the
/// upright edge at its end.
fn over_a_large_chamfer(r: f64) -> (Document, ObjectId) {
    let first = Cmd {
        propagate: false,
        ..cmd(base_west(), chamfer(3.0, 3.0))
    };
    let (doc, o, _) = run(square_boss, &[first, cmd(upright_southwest(), round(r))]);
    (doc, o)
}

/// The chamfer leaves 2 mm of the 5 mm upright edge, so a round of up to
/// 2 mm ends wholly on the chamfer's plane, `z = x + 17`: it takes off the
/// corner above that plane, which is the corner's area times its height
/// above the plane at its centroid.
fn assert_ends_on_the_large_chamfers_plane(r: f64) {
    let (doc, o) = over_a_large_chamfer(r);
    let section: Vec<(f64, f64)> = (0..=SEGMENTS)
        .map(|i| {
            let a = std::f64::consts::FRAC_PI_2 * f64::from(i) / f64::from(SEGMENTS);
            let c = -10.0 + r;
            (c - r * kernel::trig::cos(a), c - r * kernel::trig::sin(a))
        })
        .collect();
    let mut ring = vec![(-10.0, -10.0)];
    ring.extend(&section);
    let (mut area, mut cx) = (0.0, 0.0);
    for i in 1..ring.len() - 1 {
        let (p, q, s) = (ring[0], ring[i], ring[i + 1]);
        let a = ((q.0 - p.0) * (s.1 - p.1) - (q.1 - p.1) * (s.0 - p.0)).abs() / 2.0;
        area += a;
        cx += a * (p.0 + q.0 + s.0) / 3.0;
    }
    cx /= area;
    let want =
        60.0 * 60.0 * 4.0 + 20.0 * 20.0 * 5.0 + 3.0 * 3.0 / 2.0 * 20.0 - area * (9.0 - (cx + 17.0));
    let got = volume(&doc, o);
    assert!((got - want).abs() < 1e-6, "{r}: {got} mm^3, wants {want}");
    let obj = doc.object(o).unwrap();
    for (x, y) in section {
        let p = mm(x, y, x + 17.0);
        assert!(
            obj.vertices()
                .values()
                .any(|v| v.position.approx_eq(p, 1e-9)),
            "{r}: no vertex at {p:?}"
        );
    }
}

#[test]
fn reference_an_upright_round_just_under_two_millimeters_ends_on_a_large_chamfers_plane() {
    assert_ends_on_the_large_chamfers_plane(1.99);
}

/// A round larger than the upright edge the chamfer leaves would reach past
/// the top of the boss where it meets the chamfer's plane, and its end
/// there is not yet built.
#[test]
#[ignore = "a round larger than the upright edge a base chamfer leaves needs an end cut by the chamfer's plane across the top face, which is not built yet"]
fn a_four_millimeter_upright_round_over_a_large_base_chamfer_builds() {
    let (doc, o) = over_a_large_chamfer(4.0);
    assert_valid_solid(doc.object(o).unwrap());
    assert_all_intact(&doc, o, 2, "four millimeters");

    assert_ends_on_the_large_chamfers_plane(2.0);

    let [below, at, above] = [1.99, 2.0, 2.01].map(|r| {
        let (doc, o) = over_a_large_chamfer(r);
        assert_valid_solid(doc.object(o).unwrap());
        volume(&doc, o)
    });
    let (down, on) = (below - at, at - above);
    assert!(
        down > 0.0 && on > 0.0 && (down - on).abs() < 0.2 * down,
        "the volume steps by {down} then {on} mm^3 across 2 mm"
    );
}

#[test]
fn an_upright_round_over_a_base_ogee_blends_nothing_unpicked() {
    the_unpicked_base_edge_stays_sharp(bundled("builtin:ogee", 0.5), 1.0);
}

/// The same checks pass where the base blend is a round.
#[test]
fn reference_an_upright_round_over_a_base_round_blends_nothing_unpicked() {
    the_unpicked_base_edge_stays_sharp(round(0.3), 0.5);
}

// ------------- a base chamfer, an upright round, and the far base edge

fn base_south() -> Point3 {
    mm(0.0, -10.0, 4.0)
}

fn base_north() -> Point3 {
    mm(0.0, 10.0, 4.0)
}

fn base_east() -> Point3 {
    mm(10.0, 0.0, 4.0)
}

fn upright_southeast() -> Point3 {
    mm(10.0, -10.0, 8.5)
}

fn chamfer_upright_far(upright: f64) -> [Cmd; 3] {
    [
        cmd(base_south(), chamfer(1.0, 1.0)),
        cmd(upright_southeast(), round(upright)),
        cmd(base_north(), round(1.0)),
    ]
}

fn every_blend_stays_editable(cmds: &[Cmd]) {
    let (doc, o, _) = run(square_boss, cmds);
    assert_all_intact(&doc, o, cmds.len(), "as made");
    let failures = (0..cmds.len())
        .filter_map(|i| resizing_to_its_own_size_changes_nothing(square_boss, cmds, i).err())
        .collect();
    report(failures);
}

/// Removing each blend of `which` succeeds and leaves the others intact.
fn removing_leaves_the_others_intact(cmds: &[Cmd], which: &[usize]) {
    let mut failures = Vec::new();
    for &i in which {
        let (mut doc, o, ids) = run(square_boss, cmds);
        match doc.remove_blend(o, own(&ids, i)) {
            Err(e) => failures.push(format!("removing blend {i}: {e:?}")),
            Ok(_) => {
                assert_valid_solid(doc.object(o).unwrap());
                let feats = doc.blend_features(o).unwrap();
                if feats.len() != cmds.len() - 1 || !feats.iter().all(|f| f.intact) {
                    failures.push(format!("after removing blend {i}: {feats:?}"));
                }
            }
        }
    }
    report(failures);
}

#[test]
fn a_far_base_round_leaves_the_chamfer_and_upright_round_editable() {
    every_blend_stays_editable(&chamfer_upright_far(1.0));
}

#[test]
fn a_far_base_round_leaves_a_larger_upright_round_editable() {
    every_blend_stays_editable(&chamfer_upright_far(2.0));
}

#[test]
fn removing_the_upright_round_beside_a_far_base_round_is_never_asking_for_it() {
    let cmds = chamfer_upright_far(1.0);
    report(
        removing_is_never_asking(square_boss, &cmds, 1)
            .err()
            .into_iter()
            .collect(),
    );
}

#[test]
fn removing_either_other_blend_beside_a_far_base_round_leaves_the_rest_intact() {
    removing_leaves_the_others_intact(&chamfer_upright_far(1.0), &[0, 2]);
}

#[test]
fn an_upright_round_made_first_stays_editable_after_both_base_blends() {
    let [chamfered, upright, far] = chamfer_upright_far(1.0);
    let cmds = [upright, chamfered, far];
    every_blend_stays_editable(&cmds);
    removing_leaves_the_others_intact(&cmds, &[0, 1, 2]);
}

#[test]
fn a_far_base_round_made_first_stays_editable_after_the_chamfer_and_upright() {
    let [chamfered, upright, far] = chamfer_upright_far(1.0);
    let cmds = [far, chamfered, upright];
    every_blend_stays_editable(&cmds);
    removing_leaves_the_others_intact(&cmds, &[0, 1, 2]);
}

// ------------- a base round, a base chamfer and an upright chamfer

fn round_chamfer_upright() -> [Cmd; 3] {
    [
        cmd(base_south(), round(1.0)),
        cmd(base_east(), chamfer(1.0, 1.0)),
        cmd(mm(10.0, -10.0, 8.5), chamfer(1.0, 1.0)),
    ]
}

#[test]
fn each_of_a_base_round_base_chamfer_and_upright_chamfer_resizes_to_its_own_size() {
    every_blend_stays_editable(&round_chamfer_upright());
}

#[test]
fn the_same_three_made_upright_first_resize_to_their_own_sizes() {
    let [south, east, upright] = round_chamfer_upright();
    every_blend_stays_editable(&[upright, east, south]);
}

#[test]
fn the_same_three_made_east_first_resize_to_their_own_sizes() {
    let [south, east, upright] = round_chamfer_upright();
    every_blend_stays_editable(&[east, upright, south]);
}

// ------------- a second base edge in another profile

fn skew_first() -> Point3 {
    mm(12.0, -1.0, 4.0)
}

fn skew_second() -> Point3 {
    mm(2.0, 9.0, 4.0)
}

fn skew_pair(width: f64) -> [Cmd; 2] {
    [
        Cmd {
            propagate: false,
            ..cmd(skew_first(), round(3.0))
        },
        Cmd {
            propagate: false,
            ..cmd(skew_second(), bundled("builtin:cavetto", width))
        },
    ]
}

#[test]
fn reference_each_edge_of_the_skew_boss_blends_alone() {
    for width in [0.25, 0.5, 1.0, 2.0] {
        for c in skew_pair(width) {
            run(skew_boss, &[c]);
        }
    }
}

#[test]
fn a_cavetto_builds_on_the_base_edge_beside_a_larger_round() {
    let failures = [0.25, 0.5, 1.0, 2.0]
        .into_iter()
        .filter_map(|width| {
            let cmds = skew_pair(width);
            let (mut doc, o, _) = run(skew_boss, &cmds[..1]);
            let before = volume(&doc, o);
            if let Err(e) = try_blend(&mut doc, o, &cmds[1]) {
                return Some(format!("cavetto {width}: {e}"));
            }
            assert_valid_solid(doc.object(o).unwrap());
            assert_all_intact(&doc, o, 2, "the pair");
            assert!(volume(&doc, o) > before, "cavetto {width} added nothing");
            (0..2)
                .find_map(|i| removing_is_never_asking(skew_boss, &cmds, i).err())
                .map(|e| format!("cavetto {width}: {e}"))
        })
        .collect();
    report(failures);
}

// ------------- two uneven chamfers facing opposite ways

fn up() -> Vec3 {
    Vec3::new(0.0, 0.0, 1.0)
}

fn out_east() -> Vec3 {
    Vec3::new(1.0, 0.0, 0.0)
}

fn out_south() -> Vec3 {
    Vec3::new(0.0, -1.0, 0.0)
}

/// A (1 mm, 0.5 mm) chamfer on the south and then the east base edge, each
/// with its first setback on the face facing the normal given.
fn uneven(south: Vec3, east: Vec3) -> [Cmd; 2] {
    [
        Cmd {
            propagate: false,
            primary: Some(south),
            ..cmd(base_south(), chamfer(1.0, 0.5))
        },
        Cmd {
            propagate: false,
            primary: Some(east),
            ..cmd(base_east(), chamfer(1.0, 0.5))
        },
    ]
}

/// Each chamfer keeps the setbacks it was asked for: `south` and `east` are
/// each `(on the plate, up the wall)`.
fn each_keeps_its_own_setbacks(cmds: &[Cmd], south: (f64, f64), east: (f64, f64)) -> Document {
    let (doc, o, _) = run(square_boss, cmds);
    let obj = doc.object(o).unwrap();
    // The far end of each chamfer, in the plane of the wall it ends at.
    let want = [
        mm(-10.0, -10.0 - south.0, 4.0),
        mm(-10.0, -10.0, 4.0 + south.1),
        mm(10.0 + east.0, 10.0, 4.0),
        mm(10.0, 10.0, 4.0 + east.1),
    ];
    let missing: Vec<Point3> = want
        .into_iter()
        .filter(|p| {
            !obj.vertices()
                .values()
                .any(|v| v.position.approx_eq(*p, 1e-9))
        })
        .collect();
    assert!(
        missing.is_empty(),
        "no vertex at {missing:?}: {:?}",
        obj.vertices()
            .values()
            .map(|v| v.position)
            .collect::<Vec<_>>()
    );
    doc
}

/// Chamfers facing opposite ways are two blends, each its own to remove and
/// resize.
fn opposite_ways(cmds: [Cmd; 2], south: (f64, f64), east: (f64, f64)) {
    let doc = each_keeps_its_own_setbacks(&cmds, south, east);
    let o = doc.visible_object_ids()[0];
    assert_all_intact(&doc, o, 2, "the two chamfers");
    let mut failures: Vec<String> = (0..2)
        .filter_map(|i| removing_is_never_asking(square_boss, &cmds, i).err())
        .collect();
    failures.extend(
        (0..2)
            .filter_map(|i| resizing_to_its_own_size_changes_nothing(square_boss, &cmds, i).err()),
    );
    report(failures);
}

#[test]
fn reference_uneven_chamfers_facing_the_same_way_keep_their_setbacks() {
    let doc = each_keeps_its_own_setbacks(&uneven(up(), up()), (1.0, 0.5), (1.0, 0.5));
    // Alike on both faces, so they join into one blend.
    assert_all_intact(&doc, doc.visible_object_ids()[0], 1, "the joined chamfers");
}

#[test]
fn a_chamfer_facing_the_wall_leaves_the_earlier_one_facing_the_plate() {
    opposite_ways(uneven(up(), out_east()), (1.0, 0.5), (0.5, 1.0));
}

#[test]
fn a_chamfer_facing_the_plate_leaves_the_earlier_one_facing_the_wall() {
    opposite_ways(uneven(out_south(), up()), (0.5, 1.0), (1.0, 0.5));
}
