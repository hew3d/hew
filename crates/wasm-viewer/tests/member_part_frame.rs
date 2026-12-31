// f64 trig builds the inputs and expectations of a native test, never a
// document a user keeps.
// Suppress the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! `member_part_frame_json(instance, object)`: the true size of a part inside
//! a component, which `part_frame_json` cannot answer (a definition member
//! has no world placement of its own).
//!
//! It finds the first occurrence the viewer draws, in the kernel's occurrence
//! order, of `object` under the world instance `instance` (the first one at
//! all when none is drawn), and answers the part frame of that occurrence in
//! the JSON shape `part_frame_json` answers.
//!
//! Errors are asserted natively, so the method's error type must be a plain
//! Rust value that implements `Display` as `"CODE: message"` (as
//! `wasm_api::ApiError` does) and becomes a JavaScript value only when it
//! crosses the boundary: constructing a `JsError` panics natively.
//!
//! `NoPartFrame` has no spec here. It answers for a part with no faces, and
//! the kernel builds and loads no such Object.
//!
//! Oracles: sizes worked out by hand; `wasm_api` exploding the same
//! instance, which places the member at top level with the composed pose
//! baked into it, then measuring that world object; and the kernel's own
//! occurrence walk for which placement is first.

use kernel::{Document, InstanceId, NodeId};
use serde_json::Value;
use slotmap::{Key, KeyData};
use wasm_api::Scene as Builder;
use wasm_viewer::Scene as Viewer;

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
/// `inner` applies to a point first.
fn compose(outer: Affine, inner: Affine) -> Affine {
    let mut out = [0.0; 12];
    for r in 0..3 {
        for c in 0..4 {
            let mut v: f64 = (0..3).map(|k| outer[4 * r + k] * inner[4 * k + c]).sum();
            if c == 3 {
                v += outer[4 * r + 3];
            }
            out[4 * r + c] = v;
        }
    }
    out
}

fn make_box(scene: &mut Builder, min: [f64; 3], size: [f64; 3], name: &str) -> u64 {
    let [x, y, z] = min;
    let [w, d, h] = size;
    let sketch = scene
        .begin_sketch_on_plane(0.0, 0.0, z, 0.0, 0.0, 1.0)
        .expect("sketch");
    let c = [(x, y), (x + w, y), (x + w, y + d), (x, y + d)];
    for i in 0..4 {
        let ((ax, ay), (bx, by)) = (c[i], c[(i + 1) % 4]);
        scene
            .sketch_add_segment(sketch, ax, ay, z, bx, by, z)
            .expect("segment");
    }
    let region = scene.sketch_regions(sketch).expect("regions")[0];
    let object = scene.extrude_region(sketch, region, h).expect("extrude");
    scene
        .set_node_name(0, object, Some(name.to_string()))
        .expect("name");
    object
}

/// A component of the given nodes, its identity-posed instance named.
fn component(scene: &mut Builder, nodes: &[(u8, u64)], name: &str) -> u64 {
    let kinds: Vec<u8> = nodes.iter().map(|n| n.0).collect();
    let ids: Vec<u64> = nodes.iter().map(|n| n.1).collect();
    let instance = scene.make_component(&kinds, &ids).expect("component");
    scene
        .set_node_name(2, instance, Some(name.to_string()))
        .expect("name");
    instance
}

/// Another placement of `instance`'s definition.
fn copy(scene: &mut Builder, instance: u64, pose: Affine, name: &str) -> u64 {
    let def = scene.instance_def(instance).expect("def");
    let placed = scene.place_instance(def, &pose).expect("place");
    scene
        .set_node_name(2, placed, Some(name.to_string()))
        .expect("name");
    placed
}

/// One saved document, open in the viewer and in the oracle. Ids come from
/// loading it, not from building it.
struct Doc {
    bytes: Vec<u8>,
    viewer: Viewer,
    oracle: Builder,
}

impl Doc {
    fn open(builder: &Builder) -> Doc {
        let bytes = builder.save();
        let mut viewer = Viewer::new();
        assert!(viewer.load(&bytes).is_ok(), "viewer load");
        let mut oracle = Builder::new();
        assert!(oracle.load(&bytes).is_ok(), "oracle load");
        Doc {
            bytes,
            viewer,
            oracle,
        }
    }

    fn kernel(&self) -> Document {
        Document::load(&self.bytes).expect("kernel load")
    }

    fn instance(&self, name: &str) -> u64 {
        self.oracle
            .instance_ids()
            .into_iter()
            .find(|&i| self.oracle.instance_name(i).as_deref() == Some(name))
            .unwrap_or_else(|| panic!("no world instance {name}"))
    }

    /// A world object or a definition member, by name.
    fn object(&self, name: &str) -> u64 {
        let doc = self.kernel();
        let rows = doc.occurrences(None, true).expect("occurrences");
        rows.iter()
            .find_map(|r| match r.node {
                NodeId::Object(o) if doc.object_name(o) == Some(name) => Some(o.data().as_ffi()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no object {name}"))
    }

    fn frame(&self, instance: u64, object: u64) -> Value {
        let json = self
            .viewer
            .member_part_frame_json(instance, object)
            .expect("member_part_frame_json");
        serde_json::from_str(&json).expect("JSON")
    }

    fn error(&self, instance: u64, object: u64) -> String {
        match self.viewer.member_part_frame_json(instance, object) {
            Ok(json) => panic!("expected a refusal, got {json}"),
            Err(e) => e.to_string(),
        }
    }

    /// The part frame the kernel's first occurrence of `object` under
    /// `instance` measures, without the clock keys.
    fn first_occurrence_frame(&self, instance: u64, object: u64) -> Value {
        let doc = self.kernel();
        let root = NodeId::Instance(InstanceId::from(KeyData::from_ffi(instance)));
        let rows = doc
            .occurrences(Some(&[(Vec::new(), root)]), true)
            .expect("occurrences");
        let row = rows
            .iter()
            .find(|r| matches!(r.node, NodeId::Object(o) if o.data().as_ffi() == object))
            .expect("the object is under the instance");
        api::commands::parts::part_frame_result(&doc, row)
            .expect("part frame")
            .expect("has faces")
    }

    /// The oracle: explode `instance` (and `nested` more levels) so the
    /// member stands at top level with the composed pose, and measure it.
    /// `name` must name exactly one world object afterwards.
    fn exploded_size(&self, instance: u64, name: &str, nested: &[&str]) -> [f64; 3] {
        let mut scene = Builder::new();
        assert!(scene.load(&self.bytes).is_ok());
        scene.explode_instance(instance).expect("explode");
        for child in nested {
            let next = scene
                .instance_ids()
                .into_iter()
                .find(|&i| scene.instance_name(i).as_deref() == Some(*child))
                .unwrap_or_else(|| panic!("no instance {child} after the explode"));
            scene.explode_instance(next).expect("explode nested");
        }
        let found: Vec<u64> = scene
            .object_ids()
            .into_iter()
            .filter(|&o| scene.object_name(o).as_deref() == Some(name))
            .collect();
        assert_eq!(found.len(), 1, "one world object named {name}");
        let json = scene.part_frame_json(0, found[0]).expect("part frame");
        sorted_extents(&serde_json::from_str(&json).expect("JSON"))
    }
}

fn sorted_extents(frame: &Value) -> [f64; 3] {
    let mut e: Vec<f64> = frame["extents"]
        .as_array()
        .expect("extents")
        .iter()
        .map(|n| n.as_f64().expect("number"))
        .collect();
    e.sort_by(|a, b| b.total_cmp(a));
    [e[0], e[1], e[2]]
}

#[track_caller]
fn assert_size(got: [f64; 3], want: [f64; 3]) {
    for k in 0..3 {
        assert!(
            (got[k] - want[k]).abs() < 1e-9,
            "size {got:?}, want {want:?}"
        );
    }
}

fn without_clock(mut v: Value) -> Value {
    let map = v.as_object_mut().expect("object");
    map.remove("generation");
    map.remove("epoch");
    v
}

/// A definition with a 400 x 200 x 100 mm board and a second part, so the
/// instance's own bounds are not the board's.
fn board_component(scene: &mut Builder) -> u64 {
    let board = make_box(scene, [0.1, 0.2, 0.3], [0.4, 0.2, 0.1], "Board");
    let block = make_box(scene, [2.0, 2.0, 0.0], [0.7, 0.7, 0.7], "Block");
    component(scene, &[(0, board), (0, block)], "Unit")
}

#[test]
fn spec_a_member_under_a_turned_and_evenly_scaled_instance() {
    let mut b = Builder::new();
    let unit = board_component(&mut b);
    let pose = compose(
        translate(3.0, -1.0, 0.5),
        compose(rot_z(33.0), compose(rot_x(21.0), scale(2.5, 2.5, 2.5))),
    );
    b.transform_instance(unit, &pose).expect("pose");
    let doc = Doc::open(&b);
    let (i, o) = (doc.instance("Unit"), doc.object("Board"));

    let size = sorted_extents(&doc.frame(i, o));
    assert_size(size, [1.0, 0.5, 0.25]);
    assert_size(size, doc.exploded_size(i, "Board", &[]));
}

#[test]
fn spec_a_member_under_a_turned_and_unevenly_scaled_instance() {
    let mut b = Builder::new();
    let unit = board_component(&mut b);
    // Scale along the definition's own axes, then turn: no shear.
    let pose = compose(rot_z(25.0), compose(rot_x(15.0), scale(1.5, 4.0, 0.5)));
    b.transform_instance(unit, &pose).expect("pose");
    let doc = Doc::open(&b);
    let (i, o) = (doc.instance("Unit"), doc.object("Board"));

    let size = sorted_extents(&doc.frame(i, o));
    assert_size(size, [0.8, 0.6, 0.05]);
    assert_size(size, doc.exploded_size(i, "Board", &[]));
}

#[test]
fn spec_the_answer_has_the_shape_of_part_frame_json() {
    let mut b = Builder::new();
    let unit = board_component(&mut b);
    b.transform_instance(unit, &compose(rot_z(40.0), scale(2.0, 1.0, 3.0)))
        .expect("pose");
    make_box(&mut b, [9.0, 9.0, 0.0], [1.0, 2.0, 3.0], "Loose");
    let doc = Doc::open(&b);
    let (i, o) = (doc.instance("Unit"), doc.object("Board"));

    let got = doc.frame(i, o);
    let world: Value = serde_json::from_str(
        &doc.viewer
            .part_frame_json(0, doc.object("Loose"))
            .expect("world part"),
    )
    .expect("JSON");
    let keys = |v: &Value| -> Vec<String> {
        let mut k: Vec<String> = v.as_object().expect("object").keys().cloned().collect();
        k.sort();
        k
    };
    assert_eq!(keys(&got), keys(&world));
    assert!(got["generation"].is_u64() && got["epoch"].is_u64());
    // Every value is the kernel's frame of that placement, in world space.
    assert_eq!(without_clock(got), doc.first_occurrence_frame(i, o));
}

#[test]
fn spec_a_mirrored_placement_says_so() {
    let mut b = Builder::new();
    let unit = board_component(&mut b);
    copy(&mut b, unit, scale(-1.0, 1.0, 1.0), "Mirrored");
    let doc = Doc::open(&b);
    let o = doc.object("Board");
    assert_eq!(doc.frame(doc.instance("Unit"), o)["mirrored"], false);
    let mirrored = doc.frame(doc.instance("Mirrored"), o);
    assert_eq!(mirrored["mirrored"], true);
    assert_size(sorted_extents(&mirrored), [0.4, 0.2, 0.1]);
}

#[test]
fn spec_each_world_instance_measures_with_its_own_pose() {
    let mut b = Builder::new();
    let unit = board_component(&mut b);
    copy(
        &mut b,
        unit,
        compose(translate(0.0, 5.0, 0.0), scale(3.0, 3.0, 3.0)),
        "Triple",
    );
    let doc = Doc::open(&b);
    let o = doc.object("Board");
    assert_size(
        sorted_extents(&doc.frame(doc.instance("Unit"), o)),
        [0.4, 0.2, 0.1],
    );
    assert_size(
        sorted_extents(&doc.frame(doc.instance("Triple"), o)),
        [1.2, 0.6, 0.3],
    );
}

#[test]
fn spec_a_member_of_a_sub_component_composes_every_pose_on_the_way() {
    let mut b = Builder::new();
    let peg = make_box(&mut b, [0.0, 0.0, 0.0], [0.4, 0.2, 0.1], "Peg");
    // Two members, so exploding Inner leaves each its own name.
    let pin = make_box(&mut b, [0.0, 0.5, 0.0], [0.05, 0.05, 0.05], "Pin");
    let inner = component(&mut b, &[(0, peg), (0, pin)], "Inner");
    // A quarter turn inside the definition swaps the axes the outer scale
    // stretches, so a pose composed in the wrong order measures differently.
    b.transform_instance(inner, &compose(translate(1.0, 0.0, 0.0), rot_z(90.0)))
        .expect("inner pose");
    let plate = make_box(&mut b, [0.0, 1.0, 0.0], [0.9, 0.9, 0.05], "Plate");
    let outer = component(&mut b, &[(2, inner), (0, plate)], "Outer");
    b.transform_instance(
        outer,
        &compose(rot_z(17.0), compose(rot_x(30.0), scale(2.0, 3.0, 5.0))),
    )
    .expect("outer pose");
    let doc = Doc::open(&b);
    let (i, o) = (doc.instance("Outer"), doc.object("Peg"));

    // Turned, the peg is 0.2 along x and 0.4 along y before the scale.
    let size = sorted_extents(&doc.frame(i, o));
    assert_size(size, [1.2, 0.5, 0.4]);
    assert_size(size, doc.exploded_size(i, "Peg", &["Inner"]));
}

#[test]
fn spec_a_member_inside_a_group_inside_the_definition() {
    let mut b = Builder::new();
    let a = make_box(&mut b, [0.0, 0.0, 0.0], [0.4, 0.2, 0.1], "Grouped");
    let c = make_box(&mut b, [1.0, 0.0, 0.0], [0.1, 0.1, 0.1], "Other");
    let group = b.group_nodes(&[0, 0], &[a, c]).expect("group");
    let d = make_box(&mut b, [0.0, 2.0, 0.0], [0.3, 0.3, 0.3], "Direct");
    let outer = component(&mut b, &[(1, group), (0, d)], "Outer");
    b.transform_instance(outer, &compose(rot_x(12.0), scale(2.0, 2.0, 2.0)))
        .expect("pose");
    let doc = Doc::open(&b);
    assert_size(
        sorted_extents(&doc.frame(doc.instance("Outer"), doc.object("Grouped"))),
        [0.8, 0.4, 0.2],
    );
}

#[test]
fn spec_a_part_placed_twice_answers_for_the_first_in_occurrence_order() {
    // The same leaf under two sub-placements of different sizes, listed in
    // each order: the answer follows the order, not the size.
    let mut sizes = Vec::new();
    for big_first in [false, true] {
        let mut b = Builder::new();
        let peg = make_box(&mut b, [0.0, 0.0, 0.0], [0.4, 0.2, 0.1], "Peg");
        let one = component(&mut b, &[(0, peg)], "One");
        let three = copy(
            &mut b,
            one,
            compose(translate(2.0, 0.0, 0.0), scale(3.0, 3.0, 3.0)),
            "Three",
        );
        let members = if big_first {
            [(2, three), (2, one)]
        } else {
            [(2, one), (2, three)]
        };
        component(&mut b, &members, "Outer");
        let doc = Doc::open(&b);
        let (i, o) = (doc.instance("Outer"), doc.object("Peg"));

        let got = doc.frame(i, o);
        let want = doc.first_occurrence_frame(i, o);
        assert_eq!(without_clock(got.clone()), want);
        // The renderer's expanded list names the same placement first.
        let poses = doc.oracle.instance_expanded_local_poses(i);
        let first_scale = poses[0].hypot(poses[4]).hypot(poses[8]);
        assert_size(
            sorted_extents(&got),
            [0.4, 0.2, 0.1].map(|v: f64| v * first_scale),
        );
        sizes.push(first_scale);
    }
    assert_ne!(
        sizes[0], sizes[1],
        "the two documents list different firsts"
    );
}

/// How a spec hides the first of a part's two placements inside the
/// definition.
#[derive(Clone, Copy, Debug)]
enum Hide {
    UserHidden,
    HiddenTag,
}

/// "Outer" places the same peg twice, through a sub-component at its own size
/// and through one three times as large. The nodes in `hidden` (0 = the first
/// listed sub-component, 1 = the second) are hidden the given way. Returns
/// the document and the two sizes in listed order.
fn peg_twice(how: Hide, hidden: &[usize]) -> (Doc, [[f64; 3]; 2]) {
    let mut b = Builder::new();
    let peg = make_box(&mut b, [0.0, 0.0, 0.0], [0.4, 0.2, 0.1], "Peg");
    let one = component(&mut b, &[(0, peg)], "One");
    let three = copy(
        &mut b,
        one,
        compose(translate(2.0, 0.0, 0.0), scale(3.0, 3.0, 3.0)),
        "Three",
    );
    component(&mut b, &[(2, one), (2, three)], "Outer");
    for &k in hidden {
        let node = [one, three][k];
        match how {
            Hide::UserHidden => b.set_node_user_hidden(2, node, true).expect("hide"),
            Hide::HiddenTag => {
                let tag = format!("T{k}");
                b.add_node_tag(2, node, vec![tag.clone()]).expect("tag");
                b.set_tag_hidden(tag, true).expect("hide tag");
            }
        }
    }
    (Doc::open(&b), [[0.4, 0.2, 0.1], [1.2, 0.6, 0.3]])
}

#[test]
fn spec_a_placement_hidden_in_the_definition_is_passed_over() {
    for how in [Hide::UserHidden, Hide::HiddenTag] {
        let (doc, sizes) = peg_twice(how, &[0]);
        let (i, o) = (doc.instance("Outer"), doc.object("Peg"));
        assert_eq!(doc.viewer.instance_expanded_shown(i), [0, 1], "{how:?}");
        assert_size(sorted_extents(&doc.frame(i, o)), sizes[1]);
    }
}

#[test]
fn spec_with_every_placement_hidden_in_the_definition_the_first_answers() {
    for how in [Hide::UserHidden, Hide::HiddenTag] {
        let (doc, sizes) = peg_twice(how, &[0, 1]);
        let (i, o) = (doc.instance("Outer"), doc.object("Peg"));
        assert_eq!(doc.viewer.instance_expanded_shown(i), [0, 0], "{how:?}");
        assert_size(sorted_extents(&doc.frame(i, o)), sizes[0]);
    }
}

#[test]
fn spec_an_instance_hidden_by_set_hidden_draws_no_placement_so_the_first_answers() {
    let (mut doc, sizes) = peg_twice(Hide::UserHidden, &[0]);
    let (i, o) = (doc.instance("Outer"), doc.object("Peg"));

    doc.viewer.set_hidden(&[], &[i]);
    assert_size(sorted_extents(&doc.frame(i, o)), sizes[0]);
    // Each call replaces the sets, and so does loading again.
    doc.viewer.set_hidden(&[], &[]);
    assert_size(sorted_extents(&doc.frame(i, o)), sizes[1]);
    doc.viewer.set_hidden(&[], &[i]);
    let bytes = doc.bytes.clone();
    assert!(doc.viewer.load(&bytes).is_ok());
    assert_size(sorted_extents(&doc.frame(i, o)), sizes[1]);
}

#[test]
fn spec_set_hidden_objects_do_not_hide_a_placed_member() {
    // The renderer draws an instance's members whatever the hidden objects
    // are: only the definition's own state and the instance's hide them.
    let (mut doc, sizes) = peg_twice(Hide::UserHidden, &[0]);
    let (i, o) = (doc.instance("Outer"), doc.object("Peg"));
    doc.viewer.set_hidden(&[o], &[]);
    assert_size(sorted_extents(&doc.frame(i, o)), sizes[1]);
}

#[test]
fn spec_a_world_instance_inside_a_top_level_group() {
    let mut b = Builder::new();
    let unit = board_component(&mut b);
    b.transform_instance(unit, &scale(2.0, 2.0, 2.0))
        .expect("pose");
    let loose = make_box(&mut b, [9.0, 0.0, 0.0], [1.0, 1.0, 1.0], "Loose");
    b.group_nodes(&[2, 0], &[unit, loose]).expect("group");
    let doc = Doc::open(&b);
    assert_size(
        sorted_extents(&doc.frame(doc.instance("Unit"), doc.object("Board"))),
        [0.8, 0.4, 0.2],
    );
}

#[test]
fn spec_not_placed_when_the_object_is_not_under_a_world_instance() {
    let mut b = Builder::new();
    let peg = make_box(&mut b, [0.0, 0.0, 0.0], [0.4, 0.2, 0.1], "Peg");
    let inner = component(&mut b, &[(0, peg)], "Inner");
    let plate = make_box(&mut b, [0.0, 1.0, 0.0], [0.9, 0.9, 0.05], "Plate");
    component(&mut b, &[(2, inner), (0, plate)], "Outer");
    let stranger = make_box(&mut b, [5.0, 0.0, 0.0], [0.1, 0.1, 0.1], "Stranger");
    component(&mut b, &[(0, stranger)], "Elsewhere");
    make_box(&mut b, [8.0, 0.0, 0.0], [0.1, 0.1, 0.1], "World");
    let doc = Doc::open(&b);

    let outer = doc.instance("Outer");
    let (peg, stranger, world) = (
        doc.object("Peg"),
        doc.object("Stranger"),
        doc.object("World"),
    );
    // The nested placement of Inner is owned by Outer's definition: it is
    // not a world instance.
    let kernel = doc.kernel();
    let nested = kernel
        .occurrences(None, true)
        .expect("occurrences")
        .into_iter()
        .find_map(|r| match r.node {
            NodeId::Instance(i) if !r.path.is_empty() => Some(i.data().as_ffi()),
            _ => None,
        })
        .expect("a nested instance");
    let stale = 0x0000_00ff_0000_fff0;

    for (instance, object, why) in [
        (outer, world, "a world object"),
        (outer, stranger, "another definition's member"),
        (nested, peg, "an instance that is not in the world"),
        (stale, peg, "a stale instance"),
        (outer, stale, "a stale object"),
    ] {
        let error = doc.error(instance, object);
        assert!(error.starts_with("NotPlaced: "), "{why}: {error}");
    }
    // The control: the same calls succeed for a part that is under it.
    assert_size(sorted_extents(&doc.frame(outer, peg)), [0.4, 0.2, 0.1]);
}

#[test]
fn spec_the_fixtures_parts_measure_their_true_scaled_sizes() {
    let bytes = std::fs::read(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("../../app/e2e/fixtures/viewer-parts.hew"),
    )
    .expect("viewer-parts.hew");
    let mut viewer = Viewer::new();
    assert!(viewer.load(&bytes).is_ok());
    let cabinet = viewer.instance_ids()[0];
    let leaves = viewer.instance_expanded_members(cabinet);
    // Cabinet Back, the unnamed shelf, and the peg (used twice).
    let want = [
        [0.8, 0.375, 0.03],
        [0.6, 0.24, 0.05],
        [0.1, 0.06, 0.045],
        [0.1, 0.06, 0.045],
    ];
    assert_eq!(leaves.len(), want.len());
    for (leaf, size) in leaves.into_iter().zip(want) {
        let json = viewer
            .member_part_frame_json(cabinet, leaf)
            .expect("member_part_frame_json");
        assert_size(
            sorted_extents(&serde_json::from_str(&json).expect("JSON")),
            size,
        );
    }
}
