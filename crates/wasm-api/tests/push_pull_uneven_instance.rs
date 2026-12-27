//! Push/Pull inside a component instance scaled unevenly: a world distance
//! along a flat face's normal is one length in the definition,
//! `world * |M^-T n|`, so the face ends that far from where it began. The
//! checks here map the face's plane through the pose by their own
//! arithmetic, not the code under test's.

// The poses and pick rays built here are test inputs: std's trigonometry
// need not agree bit for bit across platforms for them.
#![allow(clippy::disallowed_methods)]

use proptest::prelude::*;
use wasm_api::Scene;

type V = [f64; 3];
/// Row-major 3x4 pose, as `transform_instance` takes it.
type Pose = [f64; 12];

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(a: V) -> V {
    let l = dot(a, a).sqrt();
    [a[0] / l, a[1] / l, a[2] / l]
}

fn point(m: &Pose, p: V) -> V {
    [0, 1, 2].map(|r| dot([m[4 * r], m[4 * r + 1], m[4 * r + 2]], p) + m[4 * r + 3])
}

/// The inverse-transpose of the linear part applied to `n`, normalized:
/// its rows are the cross products of the other two rows, over the
/// determinant.
fn world_normal(m: &Pose, n: V) -> V {
    let row = |r: usize| [m[4 * r], m[4 * r + 1], m[4 * r + 2]];
    let co = [
        cross(row(1), row(2)),
        cross(row(2), row(0)),
        cross(row(0), row(1)),
    ];
    let det = dot(row(0), co[0]);
    unit([0, 1, 2].map(|r| dot(co[r], n) / det))
}

/// The pose `Rz(yaw) * Rx(tilt) * scale`, moved to `at`.
fn pose(scale: V, yaw: f64, tilt: f64, at: V) -> Pose {
    let (sy, cy) = yaw.sin_cos();
    let (st, ct) = tilt.sin_cos();
    let r = [
        [cy, -sy * ct, sy * st],
        [sy, cy * ct, -cy * st],
        [0.0, st, ct],
    ];
    let mut m = [0.0; 12];
    for i in 0..3 {
        for j in 0..3 {
            m[4 * i + j] = r[i][j] * scale[j];
        }
        m[4 * i + 3] = at[i];
    }
    m
}

fn stretched_x() -> Pose {
    pose([2.0, 1.0, 1.0], 0.0, 0.0, [5.0, 2.0, 0.0])
}

/// An irregular pentagon, so most sides are oblique to every axis.
const FOOTPRINT: [[f64; 2]; 5] = [[0.0, 0.0], [1.0, 0.1], [1.3, 0.8], [0.6, 1.3], [-0.2, 0.7]];

/// A prism 1 high over `FOOTPRINT`, and one handle per face: the top, then
/// each side.
fn prism(scene: &mut Scene) -> (u64, Vec<u64>) {
    let sketch = scene.begin_ground_sketch().unwrap();
    for i in 0..5 {
        let (a, b) = (FOOTPRINT[i], FOOTPRINT[(i + 1) % 5]);
        scene
            .sketch_add_segment(sketch, a[0], a[1], 0.0, b[0], b[1], 0.0)
            .unwrap();
    }
    let region = scene.sketch_regions(sketch).unwrap()[0];
    let object = scene.extrude_region(sketch, region, 1.0).unwrap();
    let mut faces = vec![
        scene
            .pick_face(0.5, 0.5, 9.0, 0.0, 0.0, -1.0)
            .unwrap()
            .face(),
    ];
    for i in 0..5 {
        let (a, b) = (FOOTPRINT[i], FOOTPRINT[(i + 1) % 5]);
        let out = unit([b[1] - a[1], a[0] - b[0], 0.0]);
        let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let hit = scene
            .pick_face(
                mid[0] + out[0] * 0.05,
                mid[1] + out[1] * 0.05,
                0.5,
                -out[0],
                -out[1],
                0.0,
            )
            .unwrap();
        faces.push(hit.face());
    }
    (object, faces)
}

/// The square `[0.3, 0.6]^2` drawn on the prism's top; returns its face.
fn imprint_top(scene: &mut Scene, object: u64, top: u64) -> u64 {
    let d = scene.draft_begin_face(object, top, "Draw").unwrap();
    let c = [[0.3, 0.3], [0.6, 0.3], [0.6, 0.6], [0.3, 0.6]];
    for i in 0..4 {
        let (a, b) = (c[i], c[(i + 1) % 4]);
        scene
            .draft_add_segment(d, a[0], a[1], 1.0, b[0], b[1], 1.0)
            .unwrap();
    }
    scene.draft_end(d).unwrap();
    scene
        .pick_face(0.45, 0.45, 9.0, 0.0, 0.0, -1.0)
        .unwrap()
        .face()
}

/// Makes `object` a component and poses its instance.
fn placed(scene: &mut Scene, object: u64, m: &Pose) -> (u64, u64) {
    let instance = scene.make_component(&[0], &[object]).unwrap();
    scene.transform_instance(instance, m).unwrap();
    let component = scene.instance_def(instance).unwrap();
    (instance, scene.component_member_objects(component)[0])
}

/// The face's plane in the world: a point on it and its outward normal.
fn world_plane(scene: &Scene, m: &Pose, member: u64, face: u64) -> (V, V) {
    let p = scene.face_plane(member, face).unwrap();
    (
        point(m, [p[0], p[1], p[2]]),
        world_normal(m, [p[3], p[4], p[5]]),
    )
}

/// Pushes by `distance` (world) and checks where the face's plane ended.
#[track_caller]
fn assert_moves(scene: &mut Scene, m: &Pose, instance: u64, member: u64, face: u64, distance: f64) {
    let (p0, n0) = world_plane(scene, m, member, face);
    if let Err(e) = scene.push_pull_in_component(instance, member, face, distance) {
        panic!("push by {distance} refused: {e}");
    }
    let (p1, n1) = world_plane(scene, m, member, face);
    let moved = dot(n0, [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]]);
    assert!(
        (moved - distance).abs() < 1e-8,
        "asked {distance}, the face moved {moved}"
    );
    assert!(dot(n0, n1) > 1.0 - 1e-9, "the face turned");
    assert!(scene.object_watertight(member).unwrap(), "not watertight");
}

#[test]
fn a_typed_distance_moves_the_face_that_far_on_every_face() {
    for face in 0..6 {
        for distance in [0.5, -0.05] {
            let mut scene = Scene::new();
            let (object, faces) = prism(&mut scene);
            let m = stretched_x();
            let (instance, member) = placed(&mut scene, object, &m);
            assert_moves(&mut scene, &m, instance, member, faces[face], distance);
        }
    }
}

#[test]
fn a_mirrored_uneven_instance_keeps_the_push_direction() {
    for scale in [[-2.0, 1.0, 1.0], [2.0, -1.0, 0.5], [-2.0, -1.0, -0.5]] {
        for face in 0..6 {
            let mut scene = Scene::new();
            let (object, faces) = prism(&mut scene);
            let m = pose(scale, 0.7, 0.3, [1.0, 2.0, 3.0]);
            let (instance, member) = placed(&mut scene, object, &m);
            assert_moves(&mut scene, &m, instance, member, faces[face], 0.25);
        }
    }
}

#[test]
fn a_retype_after_undo_lands_at_the_new_distance() {
    let mut scene = Scene::new();
    let (object, faces) = prism(&mut scene);
    let m = stretched_x();
    let (instance, member) = placed(&mut scene, object, &m);
    assert_moves(&mut scene, &m, instance, member, faces[2], 0.4);
    scene.scene_undo().unwrap();
    assert_moves(&mut scene, &m, instance, member, faces[2], 0.7);
}

#[test]
fn a_drawn_face_pulls_out_by_the_world_distance() {
    let mut scene = Scene::new();
    let (object, faces) = prism(&mut scene);
    let sub = imprint_top(&mut scene, object, faces[0]);
    let m = pose([2.0, 1.0, 3.0], 0.0, 0.0, [5.0, 0.0, 0.0]);
    let (instance, member) = placed(&mut scene, object, &m);
    assert_moves(&mut scene, &m, instance, member, sub, 0.5);
}

#[test]
fn a_drawn_face_pushed_past_the_far_side_cuts_through() {
    let mut scene = Scene::new();
    let (object, faces) = prism(&mut scene);
    let sub = imprint_top(&mut scene, object, faces[0]);
    // The prism is 3 thick in the world.
    let m = pose([2.0, 1.0, 3.0], 0.0, 0.0, [5.0, 0.0, 0.0]);
    let (instance, member) = placed(&mut scene, object, &m);
    let report = scene
        .push_pull_in_component(instance, member, sub, -3.5)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(report.is_through());
    for id in report.result_objects() {
        assert!(scene.object_watertight(id).unwrap());
    }
}

/// Just short of the far side in the world is not through, though in the
/// definition's units the number is far larger than the thickness would
/// suggest under the unscaled axis.
#[test]
fn a_drawn_face_pushed_short_of_the_far_side_stays_blind() {
    let mut scene = Scene::new();
    let (object, faces) = prism(&mut scene);
    let sub = imprint_top(&mut scene, object, faces[0]);
    let m = pose([1.0, 1.0, 3.0], 0.0, 0.0, [5.0, 0.0, 0.0]);
    let (instance, member) = placed(&mut scene, object, &m);
    assert_moves(&mut scene, &m, instance, member, sub, -2.5);
}

/// An inner instance inside an unevenly stretched outer one carries the
/// whole chain in its pose once the outer is exploded.
#[test]
fn a_nested_instance_uses_the_accumulated_pose() {
    let mut scene = Scene::new();
    let (object, faces) = prism(&mut scene);
    let inner = scene.make_component(&[0], &[object]).unwrap();
    let component = scene.instance_def(inner).unwrap();
    let member = scene.component_member_objects(component)[0];
    let turned = pose([1.0, 1.0, 1.0], 0.6, 0.4, [0.0, 0.0, 0.0]);
    scene.transform_instance(inner, &turned).unwrap();
    let outer = scene.make_component(&[2], &[inner]).unwrap();
    scene
        .transform_instance(outer, &pose([3.0, 1.0, 0.5], 0.0, 0.0, [2.0, 0.0, 0.0]))
        .unwrap();
    scene.explode_instance(outer).unwrap();
    let instance = scene.instance_ids()[0];
    let m: Pose = scene.instance_pose(instance).unwrap().try_into().unwrap();
    for face in [0, 1, 3] {
        assert_moves(&mut scene, &m, instance, member, faces[face], 0.3);
    }
}

/// An unevenly scaled inner instance reached through an opened outer one.
#[test]
fn an_uneven_instance_inside_an_opened_component() {
    let mut scene = Scene::new();
    let (object, faces) = prism(&mut scene);
    let inner = scene.make_component(&[0], &[object]).unwrap();
    let component = scene.instance_def(inner).unwrap();
    let member = scene.component_member_objects(component)[0];
    scene.transform_instance(inner, &stretched_x()).unwrap();
    let outer = scene.make_component(&[2], &[inner]).unwrap();
    scene
        .transform_instance(outer, &pose([2.0, 2.0, 2.0], 0.5, 0.0, [1.0, 0.0, 0.0]))
        .unwrap();
    scene.open_explode_session(outer).unwrap();
    let instance = scene.instance_ids()[0];
    let m: Pose = scene.instance_pose(instance).unwrap().try_into().unwrap();
    assert_moves(&mut scene, &m, instance, member, faces[2], 0.5);
}

/// A facet of a round wall has no one local length under an uneven scale:
/// that refusal stands and nothing changes.
#[test]
fn a_facet_of_a_round_wall_still_refuses() {
    let mut scene = Scene::new();
    let sketch = scene.begin_ground_sketch().unwrap();
    let curve = scene
        .sketch_begin_curve_with(sketch, 0.0, 0.0, 0.0, 1.0)
        .unwrap();
    let at = |i: usize| {
        let a = std::f64::consts::TAU * i as f64 / 12.0;
        [a.cos(), a.sin()]
    };
    for i in 0..12 {
        let (p, q) = (at(i), at((i + 1) % 12));
        scene
            .sketch_add_segment(sketch, p[0], p[1], 0.0, q[0], q[1], 0.0)
            .unwrap();
    }
    scene.sketch_end_curve(curve).unwrap();
    let region = scene.sketch_regions(sketch).unwrap()[0];
    let object = scene.extrude_region(sketch, region, 1.0).unwrap();
    let mid = std::f64::consts::PI / 12.0;
    let facet = scene
        .pick_face(
            3.0 * mid.cos(),
            3.0 * mid.sin(),
            0.5,
            -mid.cos(),
            -mid.sin(),
            0.0,
        )
        .unwrap()
        .face();
    assert!(scene.face_is_curved(object, facet).unwrap());
    let (instance, member) = placed(&mut scene, object, &stretched_x());
    let before = scene.state_hash();
    let refused = scene.push_pull_in_component(instance, member, facet, 0.2);
    let message = refused.err().expect("no one answer").to_string();
    assert!(message.starts_with("AmbiguousInstanceScale"), "{message}");
    assert_eq!(scene.state_hash(), before);
}

#[test]
fn a_recording_replays_to_the_same_document() {
    let mut scene = Scene::new();
    scene.start_recording();
    let (object, faces) = prism(&mut scene);
    let m = stretched_x();
    let (instance, member) = placed(&mut scene, object, &m);
    assert_moves(&mut scene, &m, instance, member, faces[2], 0.4);
    scene.stop_recording();
    let recording = scene.take_recording();
    let mut again = Scene::new();
    again.replay(&recording).unwrap();
    assert_eq!(again.state_hash(), scene.state_hash());
}

/// `object`, mapped through `m`, lies between the plane `(p, n)` and
/// `distance` along `n` from it, and reaches both: its bounds in a frame
/// whose z is the height over that plane.
#[track_caller]
fn assert_spans(scene: &Scene, object: u64, m: &Pose, p: V, n: V, distance: f64) {
    let u = unit(cross(
        n,
        if n[2].abs() > 0.5 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 0.0, 1.0]
        },
    ));
    let mut heights = Vec::new();
    for axis in [u, cross(n, u), n] {
        for c in 0..4 {
            let column = [m[c], m[4 + c], m[8 + c]];
            let shift = if c == 3 { dot(axis, p) } else { 0.0 };
            heights.push(dot(axis, column) - shift);
        }
    }
    let b = scene.object_bounds(object, Some(heights)).unwrap();
    assert!(
        (b[2] - distance.min(0.0)).abs() < 1e-7 && (b[5] - distance.max(0.0)).abs() < 1e-7,
        "asked {distance}, the solid spans {}..{}",
        b[2],
        b[5]
    );
}

const WORLD: Pose = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

/// `face` as a new Object, which stands on the face as it is in the world.
#[track_caller]
fn assert_new_object(
    scene: &mut Scene,
    m: &Pose,
    instance: u64,
    member: u64,
    face: u64,
    distance: f64,
) {
    let (p, n) = world_plane(scene, m, member, face);
    let made = scene
        .extrude_face_as_new_object_in_instance(instance, member, face, distance)
        .unwrap_or_else(|e| panic!("new object by {distance} refused: {e}"));
    assert!(scene.object_watertight(made).unwrap(), "not watertight");
    assert_spans(scene, made, &WORLD, p, n, distance);
}

/// A triangle drawn inside the instance on the plane of `face`, clear of
/// the prism, pulled into a new member.
#[track_caller]
fn assert_region(
    scene: &mut Scene,
    m: &Pose,
    instance: u64,
    member: u64,
    face: u64,
    distance: f64,
) {
    let (p, n) = world_plane(scene, m, member, face);
    let sketch = scene
        .begin_sketch_on_plane_in_instance(instance, p[0], p[1], p[2], n[0], n[1], n[2])
        .unwrap();
    let l = scene.face_plane(member, face).unwrap();
    let up = [l[3], l[4], l[5]];
    let u = unit(cross(
        up,
        if up[2].abs() > 0.5 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 0.0, 1.0]
        },
    ));
    let v = cross(up, u);
    let at = |a: f64, b: f64| [0, 1, 2].map(|i| l[i] + u[i] * a + v[i] * b);
    let ring = [at(7.0, 5.0), at(7.8, 5.0), at(7.3, 5.6)];
    for i in 0..3 {
        let (a, b) = (ring[i], ring[(i + 1) % 3]);
        scene
            .sketch_add_segment(sketch, a[0], a[1], a[2], b[0], b[1], b[2])
            .unwrap();
    }
    let region = scene.sketch_regions(sketch).unwrap()[0];
    let made = scene
        .extrude_region_in_instance(instance, sketch, region, distance)
        .unwrap_or_else(|e| panic!("region by {distance} refused: {e}"));
    assert!(scene.object_watertight(made).unwrap(), "not watertight");
    assert_spans(scene, made, m, p, n, distance);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn a_flat_face_ends_the_world_distance_from_where_it_began(
        scale in proptest::array::uniform3(0.25f64..4.0),
        mirror in proptest::array::uniform3(any::<bool>()),
        yaw in -3.2f64..3.2,
        tilt in -3.2f64..3.2,
        at in proptest::array::uniform3(-10.0f64..10.0),
        face in 0usize..6,
        distance in prop_oneof![0.01f64..1.0, -0.05f64..-0.01],
    ) {
        let scale = [0, 1, 2].map(|i| if mirror[i] { -scale[i] } else { scale[i] });
        let mut scene = Scene::new();
        let (object, faces) = prism(&mut scene);
        let m = pose(scale, yaw, tilt, at);
        let (instance, member) = placed(&mut scene, object, &m);
        assert_moves(&mut scene, &m, instance, member, faces[face], distance);
    }

    #[test]
    fn a_new_solid_ends_the_world_distance_from_where_it_was_drawn(
        scale in proptest::array::uniform3(0.25f64..4.0),
        mirror in proptest::array::uniform3(any::<bool>()),
        yaw in -3.2f64..3.2,
        tilt in -3.2f64..3.2,
        at in proptest::array::uniform3(-10.0f64..10.0),
        face in 0usize..6,
        distance in prop_oneof![0.01f64..1.0, -1.0f64..-0.01],
    ) {
        let scale = [0, 1, 2].map(|i| if mirror[i] { -scale[i] } else { scale[i] });
        let mut scene = Scene::new();
        let (object, faces) = prism(&mut scene);
        let m = pose(scale, yaw, tilt, at);
        let (instance, member) = placed(&mut scene, object, &m);
        assert_new_object(&mut scene, &m, instance, member, faces[face], distance);
        assert_region(&mut scene, &m, instance, member, faces[face], distance);
    }
}
