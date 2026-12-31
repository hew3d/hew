// f64 trig builds a test fixture and the expectations about it. The
// generator's output is committed once, not made again on each platform, and
// the specs compare its sizes with a tolerance, so a last-bit difference
// between math libraries changes nothing a spec reads.
// Suppress the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! `app/e2e/fixtures/viewer-parts.hew`, the model the viewer's acceptance
//! playtest and E2E specs run against: its generator, and a spec of what it
//! holds.
//!
//! The generator drives the real kernel through `wasm_api::Scene`. It is
//! ignored; run it to rewrite the committed file, then re-read the sizes and
//! ids the specs name:
//!
//! ```text
//! cargo test -p wasm-viewer --test viewer_parts_fixture -- --ignored
//! ```
//!
//! The spec below it checks the committed file, so a regenerated file that
//! drifts from what the E2E specs expect fails here first.

use std::path::PathBuf;

use wasm_api::Scene;

fn fixture_path() -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"))
        .join("../../app/e2e/fixtures/viewer-parts.hew")
}

// ------------------------------------------------------------- generator

type Affine = [f64; 12];

fn translate(x: f64, y: f64, z: f64) -> Affine {
    [1., 0., 0., x, 0., 1., 0., y, 0., 0., 1., z]
}

fn rot_x(deg: f64) -> Affine {
    let (s, c) = deg.to_radians().sin_cos();
    [1., 0., 0., 0., 0., c, -s, 0., 0., s, c, 0.]
}

fn rot_z(deg: f64) -> Affine {
    let (s, c) = deg.to_radians().sin_cos();
    [c, -s, 0., 0., s, c, 0., 0., 0., 0., 1., 0.]
}

fn scale(x: f64, y: f64, z: f64) -> Affine {
    [x, 0., 0., 0., 0., y, 0., 0., 0., 0., z, 0.]
}

/// `outer ∘ inner`: `inner` applies to a point first.
fn compose(outer: Affine, inner: Affine) -> Affine {
    let mut out = [0.0; 12];
    for r in 0..3 {
        for c in 0..4 {
            let mut v = 0.0;
            for k in 0..3 {
                v += outer[4 * r + k] * inner[4 * k + c];
            }
            if c == 3 {
                v += outer[4 * r + 3];
            }
            out[4 * r + c] = v;
        }
    }
    out
}

/// An axis-aligned box with its minimum corner at `min` and size `size`.
fn make_box(scene: &mut Scene, min: [f64; 3], size: [f64; 3]) -> u64 {
    let [x0, y0, z0] = min;
    let [w, d, h] = size;
    let sketch = scene
        .begin_sketch_on_plane(0.0, 0.0, z0, 0.0, 0.0, 1.0)
        .expect("sketch");
    let corners = [(x0, y0), (x0 + w, y0), (x0 + w, y0 + d), (x0, y0 + d)];
    for i in 0..4 {
        let (ax, ay) = corners[i];
        let (bx, by) = corners[(i + 1) % 4];
        scene
            .sketch_add_segment(sketch, ax, ay, z0, bx, by, z0)
            .expect("segment");
    }
    let region = scene.sketch_regions(sketch).expect("regions")[0];
    scene.extrude_region(sketch, region, h).expect("extrude")
}

fn named(scene: &mut Scene, kind: u8, id: u64, name: &str) {
    scene
        .set_node_name(kind, id, Some(name.to_string()))
        .expect("name");
}

fn build() -> Vec<u8> {
    let mut s = Scene::new();

    // 1. A named board, 600 x 150 x 20 mm, rotated off every world axis,
    //    its center at (0, 0, 0.2).
    let board = make_box(&mut s, [-0.30, -0.075, -0.01], [0.60, 0.15, 0.02]);
    s.transform_object(
        board,
        &compose(translate(0.0, 0.0, 0.2), compose(rot_z(30.0), rot_x(20.0))),
    )
    .expect("turn board");
    named(&mut s, 0, board, "Shelf Board");

    // 2. An unnamed solid, a 200 mm cube.
    let cube = make_box(&mut s, [0.8, 0.0, 0.0], [0.2, 0.2, 0.2]);

    // 5. A part under a hidden tag, between the cube's top and the home view
    //    direction: a click on the cube's top reaches this plate if it is
    //    wrongly drawn and picked.
    let tagged = make_box(&mut s, [0.95, -0.11, 0.30], [0.18, 0.18, 0.01]);
    named(&mut s, 0, tagged, "Tag Hidden Plate");
    s.add_node_tag(0, tagged, vec!["Hardware".to_string()])
        .expect("tag");

    // 6. A user-hidden part, between the board's middle and the home view
    //    direction, for the same reason.
    let eyed = make_box(&mut s, [0.085, -0.165, 0.30], [0.10, 0.10, 0.01]);
    named(&mut s, 0, eyed, "Eye Hidden Plate");

    // 3. A top-level group of two parts.
    let front = make_box(&mut s, [0.0, 0.70, 0.0], [0.40, 0.018, 0.12]);
    named(&mut s, 0, front, "Drawer Front");
    let side = make_box(&mut s, [0.0, 0.76, 0.0], [0.012, 0.30, 0.10]);
    named(&mut s, 0, side, "Drawer Side");
    let drawer = s.group_nodes(&[0, 0], &[front, side]).expect("group");
    named(&mut s, 1, drawer, "Drawer");

    // 4. A component whose definition holds a named part, an unnamed part,
    //    and one sub-component ("Peg", one unnamed solid) used twice.
    let back = make_box(&mut s, [-0.20, 0.10, 0.0], [0.40, 0.02, 0.30]);
    named(&mut s, 0, back, "Cabinet Back");
    let shelf = make_box(&mut s, [-0.15, -0.12, 0.0], [0.30, 0.16, 0.04]);
    let peg = make_box(&mut s, [-0.19, -0.06, 0.10], [0.03, 0.03, 0.08]);
    let peg_one = s.make_component(&[0], &[peg]).expect("peg component");
    let peg_def = s.instance_def(peg_one).expect("peg def");
    s.set_component_name(peg_def, Some("Peg".to_string()))
        .expect("peg name");
    let peg_two = s
        .place_instance(peg_def, &translate(0.35, 0.0, 0.0))
        .expect("second peg");
    let cabinet = s
        .make_component(&[0, 0, 2, 2], &[back, shelf, peg_one, peg_two])
        .expect("cabinet component");
    let cabinet_def = s.instance_def(cabinet).expect("cabinet def");
    s.set_component_name(cabinet_def, Some("Cabinet".to_string()))
        .expect("cabinet name");
    named(&mut s, 2, cabinet, "Left Cabinet");
    // Scaled unevenly along the definition's own axes, then turned: no
    // shear, so every part keeps right angles and its scaled sizes.
    s.transform_instance(
        cabinet,
        &compose(
            translate(-1.0, 0.1, 0.0),
            compose(rot_z(25.0), scale(2.0, 1.5, 1.25)),
        ),
    )
    .expect("pose cabinet");

    // 7. One dimension, along the cube's front top edge.
    s.add_linear_dimension(
        0,
        cube,
        &[0.8, 0.0, 0.2],
        0,
        cube,
        &[1.0, 0.0, 0.2],
        &[0.0, -0.08, 0.0],
        &[0.8, 0.0, 0.2, 0.0, 0.0, 1.0],
        None,
    )
    .expect("dimension");

    // Hidden last, so nothing above was built against a hidden part.
    s.set_tag_hidden("Hardware".to_string(), true)
        .expect("hide tag");
    s.set_node_user_hidden(0, eyed, true).expect("hide part");

    // 8. A saved camera well off the home direction (3.5, -3.0, 2.5).
    s.set_camera_state(
        "perspective",
        35.0,
        1.5,
        Box::new([-1.9, -2.1, 1.1]),
        Box::new([-0.1, 0.25, 0.15]),
        Box::new([0.0, 0.0, 1.0]),
    )
    .expect("camera");

    s.save()
}

#[test]
#[ignore = "rewrites the committed fixture"]
fn write_viewer_parts_fixture() {
    std::fs::write(fixture_path(), build()).expect("write fixture");
}

// ------------------------------------------------------------- the spec

fn load_fixture() -> Scene {
    let bytes = std::fs::read(fixture_path()).expect("viewer-parts.hew");
    let mut scene = Scene::new();
    assert!(scene.load(&bytes).is_ok(), "viewer-parts.hew must load");
    scene
}

fn object_named(scene: &mut Scene, ids: &[u64], name: &str) -> u64 {
    ids.iter()
        .copied()
        .find(|&o| scene.object_name(o).as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no object named {name}"))
}

fn sorted_extents(json: &str) -> [f64; 3] {
    let v: serde_json::Value = serde_json::from_str(json).expect("frame json");
    let mut e: Vec<f64> = v["extents"]
        .as_array()
        .expect("extents")
        .iter()
        .map(|n| n.as_f64().expect("number"))
        .collect();
    e.sort_by(|a, b| b.total_cmp(a));
    [e[0], e[1], e[2]]
}

#[track_caller]
fn assert_size(json: &str, want: [f64; 3]) {
    let got = sorted_extents(json);
    for k in 0..3 {
        assert!(
            (got[k] - want[k]).abs() < 1e-9,
            "size {got:?}, want {want:?}"
        );
    }
}

#[test]
fn fixture_holds_what_the_playtest_needs() {
    let mut s = load_fixture();

    // World objects, the one group, the one world instance, in the order
    // the unnamed-label numbering reads them: objects, groups, instances.
    let top: Vec<(String, u64)> = s
        .top_level_nodes()
        .iter()
        .map(|n| (n.kind(), n.id()))
        .collect();
    let kinds: Vec<&str> = top.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        kinds,
        ["object", "object", "object", "object", "group", "instance"]
    );
    let names: Vec<Option<String>> = top[..4].iter().map(|&(_, id)| s.object_name(id)).collect();
    assert_eq!(
        names,
        [
            Some("Shelf Board".to_string()),
            None,
            Some("Tag Hidden Plate".to_string()),
            Some("Eye Hidden Plate".to_string()),
        ],
        "the unnamed solid is second among its siblings: \"Object 2\""
    );
    let (board, cube, tagged, eyed) = (top[0].1, top[1].1, top[2].1, top[3].1);
    let (drawer, cabinet) = (top[4].1, top[5].1);

    assert_size(&s.part_frame_json(0, board).unwrap(), [0.60, 0.15, 0.02]);
    assert_size(&s.part_frame_json(0, cube).unwrap(), [0.2, 0.2, 0.2]);

    // The board lies along no world axis, so its world box is not its size.
    let positions = s.object_mesh(board).unwrap().positions();
    for axis in 0..3 {
        let values = positions.iter().skip(axis).step_by(3);
        let lo = values.clone().copied().fold(f32::MAX, f32::min);
        let hi = values.copied().fold(f32::MIN, f32::max);
        let span = f64::from(hi - lo);
        for part in [0.60, 0.15, 0.02] {
            assert!((span - part).abs() > 0.005, "axis {axis} spans {span}");
        }
    }

    // Hidden: one by tag, one by eye.
    assert_eq!(s.node_tags(0, tagged).unwrap(), ["Hardware"]);
    assert_eq!(s.tag_meta_paths(), ["Hardware"]);
    assert_eq!(s.tag_meta_hidden(), [1]);
    assert_eq!(s.user_hidden_kinds(), [0]);
    assert_eq!(s.user_hidden_ids(), [eyed]);

    assert_eq!(s.group_name(drawer).as_deref(), Some("Drawer"));
    let members: Vec<u64> = s.group_members(drawer).iter().map(|n| n.id()).collect();
    assert_eq!(members.len(), 2);
    let front = object_named(&mut s, &members, "Drawer Front");
    let side = object_named(&mut s, &members, "Drawer Side");
    assert_size(&s.part_frame_json(0, front).unwrap(), [0.40, 0.12, 0.018]);
    assert_size(&s.part_frame_json(0, side).unwrap(), [0.30, 0.10, 0.012]);

    assert_eq!(
        s.instance_ids(),
        [cabinet],
        "nested pegs are not world instances"
    );
    assert_eq!(s.instance_name(cabinet).as_deref(), Some("Left Cabinet"));
    let def = s.instance_def(cabinet).unwrap();
    assert_eq!(s.component_name(def).as_deref(), Some("Cabinet"));
    let direct = s.component_member_objects(def);
    assert_eq!(direct.len(), 2, "Cabinet Back and the unnamed shelf");
    let back = object_named(&mut s, &direct, "Cabinet Back");
    let shelf = direct.iter().copied().find(|&o| o != back).unwrap();
    assert_eq!(s.object_name(shelf), None);

    // Four leaf placements: back, shelf, and one peg object twice.
    let leaves = s.instance_expanded_members(cabinet);
    assert_eq!(leaves.len(), 4);
    assert_eq!(leaves[..2], [back, shelf]);
    assert_eq!(leaves[2], leaves[3], "the sub-component is used twice");
    assert_eq!(s.instance_expanded_shown(cabinet), [1, 1, 1, 1]);
    let peg = leaves[2];
    assert_eq!(s.object_name(peg), None);

    // The pose is turned and scaled (2, 1.5, 1.25).
    let pose = s.instance_pose(cabinet).unwrap();
    for (column, want) in [(0, 2.0), (1, 1.5), (2, 1.25)] {
        let len = (0..3)
            .map(|r| pose[4 * r + column].powi(2))
            .sum::<f64>()
            .sqrt();
        assert!((len - want).abs() < 1e-9);
    }

    let dims = s.annotation_ids();
    assert_eq!(dims.len(), 1);
    assert_eq!(s.shown_annotation_ids(), dims);
    assert_eq!(s.annotation_kind(dims[0]).as_deref(), Some("linear"));
    assert_eq!(s.annotation_anchor_node_id(dims[0], 0), Some(cube));
    assert_eq!(s.annotation_text_override(dims[0]), None);
    assert_eq!(s.annotation_detached(dims[0]), Some(false));

    let camera = s.camera_state().expect("saved camera");
    assert_eq!(camera.projection(), "perspective");
    assert_eq!(camera.fov_deg(), 35.0);
    assert_eq!(
        [camera.eye_x(), camera.eye_y(), camera.eye_z()],
        [-1.9, -2.1, 1.1]
    );
    assert_eq!(
        [camera.target_x(), camera.target_y(), camera.target_z()],
        [-0.1, 0.25, 0.15]
    );

    // Nothing the viewer must not draw is mixed in.
    assert_eq!(s.guide_ids(), Vec::<u64>::new());

    // Each hidden plate sits between a visible part and the home view
    // direction, so "a click there selects what is behind it" can fail.
    let toward_eye = [3.5, -3.0, 2.5];
    let lean = 20.0_f64.to_radians();
    let turn = 30.0_f64.to_radians();
    let board_face = [
        0.01 * lean.sin() * turn.sin(),
        -0.01 * lean.sin() * turn.cos(),
        0.2 + 0.01 * lean.cos(),
    ];
    let aimed = [(cube, tagged, [0.9, 0.1, 0.2]), (board, eyed, board_face)];
    let first_hit = |s: &Scene, at: [f64; 3]| {
        let o: Vec<f64> = (0..3).map(|k| at[k] + toward_eye[k]).collect();
        s.pick_face(
            o[0],
            o[1],
            o[2],
            -toward_eye[0],
            -toward_eye[1],
            -toward_eye[2],
        )
        .map(|hit| hit.object())
    };
    for (behind, plate, at) in aimed {
        assert_eq!(first_hit(&s, at), Some(plate), "the plate covers the part");
        assert_ne!(behind, plate);
    }
    s.set_hidden(&[tagged, eyed], &[]);
    for (behind, _, at) in aimed {
        assert_eq!(first_hit(&s, at), Some(behind), "hidden, it uncovers it");
    }
}
