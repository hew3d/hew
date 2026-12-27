//! `Scene::push_pull_verdict` against the click, for a push that would leave
//! nothing of the solid (`WouldVanish`): on every face of flat, slanted,
//! bent, round, rounded and drawn-on solids, in the world and through a
//! component placement of any scale, the verdict says `WouldVanish` at
//! exactly the depths the commit answers it.
//!
//! The specs compare the two and never say what a bent solid must answer:
//! where the kernel's push changes its mind, the verdict must follow.

use super::*;
use kernel::{Point3, Vec3};

/// A solid to push: its scene, the placement it is reached through (`None`:
/// a world object) and the object.
struct Target {
    scene: Scene,
    instance: Option<u64>,
    object: u64,
}

fn world(scene: Scene, object: u64) -> Target {
    Target {
        scene,
        instance: None,
        object,
    }
}

/// A polygon mesh taken in as an import, so a face may be bent up to the
/// import's flatness.
fn mesh(positions: Vec<Point3>, faces: Vec<Vec<usize>>) -> Target {
    let count = faces.len();
    let recipe = kernel::MeshRecipe {
        name: "solid".into(),
        positions,
        faces,
        face_materials: vec![kernel::serialize::NO_MATERIAL; count],
        face_uv_frames: vec![None; count],
        face_holes: vec![vec![]; count],
        base_material: kernel::serialize::NO_MATERIAL,
        tags: vec![],
        extra: Default::default(),
    };
    let import = kernel::ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![kernel::ImportNode::Mesh(recipe)],
        guides: vec![],
        tags: vec![],
        camera: None,
        scenes: vec![],
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let mut scene = Scene::new();
    scene
        .doc
        .ingest(import, vec![])
        .expect("the mesh is taken in");
    let object = scene.doc.visible_object_ids()[0].data().as_ffi();
    world(scene, object)
}

/// The prism over `foot`, 1 tall, top corner `corner` raised by `bend`.
fn prism(foot: &[(f64, f64)], corner: usize, bend: f64) -> Target {
    let n = foot.len();
    let mut pts: Vec<Point3> = foot.iter().map(|&(x, y)| Point3::new(x, y, 0.0)).collect();
    pts.extend(foot.iter().map(|&(x, y)| Point3::new(x, y, 1.0)));
    pts[n + corner].z += bend;
    let mut faces = vec![(0..n).rev().collect::<Vec<_>>(), (n..2 * n).collect()];
    for i in 0..n {
        let j = (i + 1) % n;
        faces.push(vec![i, j, n + j, n + i]);
    }
    mesh(pts, faces)
}

const SQUARE: [(f64, f64); 4] = [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)];
const WEDGE: [(f64, f64); 3] = [(0.0, 0.0), (2.0, 0.0), (0.0, 1.0)];
const ELL: [(f64, f64); 6] = [
    (0.0, 0.0),
    (2.0, 0.0),
    (2.0, 1.0),
    (1.0, 1.0),
    (1.0, 2.0),
    (0.0, 2.0),
];

fn pyramid() -> Target {
    mesh(
        vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(0.5, 0.5, 1.0),
        ],
        vec![
            vec![0, 3, 2, 1],
            vec![0, 1, 4],
            vec![1, 2, 4],
            vec![2, 3, 4],
            vec![3, 0, 4],
        ],
    )
}

/// Rounds the edges of `t` between each pair of points, one blend each.
fn rounded(mut t: Target, edges: &[(Point3, Point3)], radius: f64) -> Target {
    for &(a, b) in edges {
        let e = round_edge(&t.scene, t.object, a, b);
        let spec = format!(
            r#"{{"edges":["{e}"],"profile":{{"kind":"round","radius":{radius},"segments":4}}}}"#
        );
        t.scene.blend_edges(t.object, &spec).expect("the round");
    }
    t
}

/// The wedge with the slim upright edge at (2, 0) rounded, so the solid
/// ends short of where its sides would meet.
fn wedge_with_a_rounded_tip() -> Target {
    rounded(
        prism(&WEDGE, 0, 0.0),
        &[(Point3::new(2.0, 0.0, 0.0), Point3::new(2.0, 0.0, 1.0))],
        0.05,
    )
}

/// The box with both x = 0 upright edges rounded so far that they meet
/// the far side's last flat strip only.
fn box_with_a_rounded_far_side() -> Target {
    rounded(
        prism(&SQUARE, 0, 0.0),
        &[
            (Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 1.0)),
            (Point3::new(0.0, 2.0, 0.0), Point3::new(0.0, 2.0, 1.0)),
        ],
        0.9,
    )
}

/// The rounded cube whose round an ordinary push has already broken.
fn broken_round() -> Target {
    let (mut scene, o) = rounded_world_cube();
    let top = wasm_face_matching(&scene, o, Vec3::new(0.0, 0.0, 1.0));
    break_round_in_world(&mut scene, o, top, -0.95);
    assert!(!the_blend(&scene, o).is_some_and(|(_, intact)| intact));
    world(scene, o)
}

/// The unit cube with a square drawn on its top.
fn drawn_on() -> Target {
    let mut scene = Scene::new();
    let (s, r) = ground_unit_square(&mut scene);
    let o = scene.extrude_region(s, r, 1.0).unwrap();
    let top = wasm_face_matching(&scene, o, Vec3::new(0.0, 0.0, 1.0));
    let ring = [0.3, 0.3, 1.0, 0.7, 0.3, 1.0, 0.7, 0.7, 1.0, 0.3, 0.7, 1.0];
    draft_loop_on_face(&mut scene, None, o, top, &ring, None).unwrap();
    world(scene, o)
}

/// The unit cube as the one member of a component placed at `pose`.
fn plain_part(pose: kernel::Transform) -> Target {
    let mut scene = Scene::new();
    let (s, r) = ground_unit_square(&mut scene);
    let o = scene.extrude_region(s, r, 1.0).unwrap();
    let inst = scene.make_component(&[0], &[o]).unwrap();
    let comp = scene.instance_def(inst).unwrap();
    let object = scene.component_member_objects(comp)[0];
    scene.delete_node(2, inst).unwrap();
    let inst = scene.place_instance(comp, &pose.to_affine()).unwrap();
    Target {
        scene,
        instance: Some(inst),
        object,
    }
}

fn placed(pose: Option<kernel::Transform>) -> Target {
    let (scene, inst, member) = rounded_part(pose);
    Target {
        scene,
        instance: Some(inst),
        object: member,
    }
}

type Build = fn() -> Target;

fn solids() -> Vec<(&'static str, Build)> {
    vec![
        ("box", || prism(&SQUARE, 0, 0.0)),
        ("wedge", || prism(&WEDGE, 0, 0.0)),
        ("ell", || prism(&ELL, 0, 0.0)),
        ("pyramid", pyramid),
        ("box bent up 1 micron", || prism(&SQUARE, 2, 1e-6)),
        ("box bent up 5 microns", || prism(&SQUARE, 2, 5e-6)),
        ("box bent up 10 microns", || prism(&SQUARE, 2, 1e-5)),
        ("box bent down 5 microns", || prism(&SQUARE, 2, -5e-6)),
        ("box bent up 1 mm", || prism(&SQUARE, 2, 1e-3)),
        ("wedge bent up 5 microns", || prism(&WEDGE, 1, 5e-6)),
        ("ell bent up 5 microns", || prism(&ELL, 2, 5e-6)),
        ("ell bent down 10 microns", || prism(&ELL, 2, -1e-5)),
        ("cube with a square drawn on it", drawn_on),
        ("rounded cube", || {
            let (scene, o) = rounded_world_cube();
            world(scene, o)
        }),
        ("cube with a broken round", broken_round),
        ("wedge with a rounded tip", wedge_with_a_rounded_tip),
        ("box with a rounded far side", box_with_a_rounded_far_side),
        ("part stretched and turned", || {
            let turn = kernel::Transform::rotation(Vec3::new(1.0, 2.0, 3.0), 0.7).unwrap();
            plain_part(turn.then(&pose_scaled(2.0, 1.0, 0.5)))
        }),
        ("rounded part", || placed(None)),
        ("rounded part at half size", || {
            placed(Some(pose_scaled(0.5, 0.5, 0.5)))
        }),
        ("rounded part mirrored", || {
            placed(Some(pose_scaled(-0.5, 0.5, 0.5)))
        }),
        ("rounded part stretched", || {
            placed(Some(pose_scaled(2.0, 1.0, 1.0)))
        }),
    ]
}

/// The click at `local` (the object's own units): the refusal's code, or
/// `None` when it commits.
fn click(t: &mut Target, face: u64, local: f64) -> Option<String> {
    let done = match t.instance {
        None => pp_world(&mut t.scene, t.object, face, local),
        Some(inst) => {
            let pose = t.scene.doc.instance_pose(instance_id(inst)).unwrap();
            let id = kernel::FaceId::from(KeyData::from_ffi(face));
            let n = t.scene.doc.object(object_id(t.object)).unwrap().faces()[id]
                .plane
                .normal();
            let per_world = Document::map_world_distance_along_normal(&pose, n, 1.0).unwrap();
            pp_in(&mut t.scene, inst, t.object, face, local / per_world)
        }
    };
    done.err().map(|e| code_of(&e).to_string())
}

/// How far `face` can sweep into the solid before nothing lies beyond it,
/// with every round taken off.
fn depth(t: &Target, face: u64) -> f64 {
    let v = t
        .scene
        .push_pull_verdict(t.object, face, -1e-3)
        .expect("a verdict");
    v.same_from()
}

/// Everywhere a click answers `WouldVanish` the verdict said so first, and
/// nowhere else; a click that commits was never blocked. (Beside a round
/// reached through an uneven scale the click refuses every depth for the
/// scale, which the verdict is not told of.)
#[test]
fn the_verdict_says_would_vanish_exactly_where_the_click_does() {
    let mut wrong = Vec::new();
    for (name, build) in solids() {
        let mut t = build();
        let faces: Vec<u64> = t
            .scene
            .doc
            .object(object_id(t.object))
            .unwrap()
            .faces()
            .keys()
            .map(|f| f.data().as_ffi())
            .collect();
        let mut vanished = 0;
        for face in faces {
            let far = depth(&t, face);
            for d in [
                0.5 * far,
                0.97 * far,
                far - 2e-5,
                far - 5e-6,
                far,
                far + 5e-6,
                far + 2e-5,
                1.03 * far,
                1.5 * far,
                4.0 * far,
            ] {
                let v = t.scene.push_pull_verdict(t.object, face, -d).unwrap();
                let said = v.code();
                let did = click(&mut t, face, -d);
                if did.is_none() {
                    t = build();
                }
                let vanish = Some("WouldVanish");
                vanished += usize::from(did.as_deref() == vanish);
                let scale = did.as_deref() == Some("AmbiguousInstanceScale");
                if (!scale && (said.as_deref() == vanish) != (did.as_deref() == vanish))
                    || (did.is_none() && v.blocked())
                {
                    wrong.push(format!(
                        "{name}: face {face:x}, {d} of {far}: said {said:?}, did {did:?}"
                    ));
                }
            }
        }
        if name != "rounded part stretched" {
            assert!(vanished > 0, "{name}: no push here would vanish");
        }
    }
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
}

/// The verdict names a depth from which its answer no longer changes, and
/// the tool asks no further past it: the answer there is the answer of the
/// deepest push, also where rounds end the solid short of its sharp sides.
#[test]
fn the_verdict_past_its_own_reach_does_not_change() {
    let mut wrong = Vec::new();
    for (name, build) in solids() {
        let t = build();
        let obj = t.scene.doc.object(object_id(t.object)).unwrap();
        for f in obj.faces().keys() {
            let face = f.data().as_ffi();
            let far = depth(&t, face);
            let ask = |d: f64| {
                let v = t.scene.push_pull_verdict(t.object, face, -d).unwrap();
                (v.code(), v.same_from().to_bits())
            };
            let deepest = ask(5.0 * far + 1.0);
            for d in [far, far + 1e-6, 1.01 * far, 1.1 * far, 2.0 * far] {
                if ask(d) != deepest {
                    wrong.push(format!(
                        "{name}: face {face:x}, {d} of {far}: {:?}, deepest {deepest:?}",
                        ask(d)
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
}
