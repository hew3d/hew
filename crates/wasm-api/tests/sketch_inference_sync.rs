//! What a drawing snaps to follows what the document shows. Every
//! operation that shows, hides, creates, deletes or re-homes a sketch must
//! leave the inference scene agreeing with a scene rebuilt from the saved
//! document: a drawn line snaps, a hidden or deleted one does not.

use kernel::{
    DefRecipe, Document, ImportNode, ImportScene, ImportSceneExtra, ImportSketch, ImportTag,
    MeshRecipe, Plane, Point3, Transform, Vec3,
};
use wasm_api::Scene;

/// A pure +20 m translation in Y.
const MOVE: [f64; 12] = [1., 0., 0., 0., 0., 1., 0., 20., 0., 0., 1., 0.];

fn line(s: &mut Scene, sk: u64, a: [f64; 3], b: [f64; 3]) {
    s.sketch_add_segment(sk, a[0], a[1], a[2], b[0], b[1], b[2])
        .unwrap();
}

/// A unit cube on the ground.
fn cube(s: &mut Scene) -> u64 {
    let sk = s.begin_sketch_on_plane(0., 0., 0., 0., 0., 1.).unwrap();
    s.sketch_begin_gesture(sk).unwrap();
    line(s, sk, [0., 0., 0.], [1., 0., 0.]);
    line(s, sk, [1., 0., 0.], [1., 1., 0.]);
    line(s, sk, [1., 1., 0.], [0., 1., 0.]);
    line(s, sk, [0., 1., 0.], [0., 0., 0.]);
    s.sketch_end_gesture(sk).unwrap();
    let r = s.sketch_regions(sk).unwrap()[0];
    s.extrude_region(sk, r, 1.0).unwrap()
}

/// A group holding a cube and, drawn inside the group's edit session, a
/// loose line from (10, 10, 0) to (11, 10.5, 0) and a closed 2 m square at
/// (20..22, 20..22, 0) (so a region face is registered too). Returns the
/// group and the held sketch.
fn grouped_drawing(s: &mut Scene) -> (u64, u64) {
    let o = cube(s);
    let g = s.group_nodes(&[0], &[o]).unwrap();
    s.open_group_session(g).unwrap();
    let d = s.begin_sketch_on_plane(0., 0., 0., 0., 0., 1.).unwrap();
    s.sketch_begin_gesture(d).unwrap();
    line(s, d, [10., 10., 0.], [11., 10.5, 0.]);
    line(s, d, [20., 20., 0.], [22., 20., 0.]);
    line(s, d, [22., 20., 0.], [22., 22., 0.]);
    line(s, d, [22., 22., 0.], [20., 22., 0.]);
    line(s, d, [20., 22., 0.], [20., 20., 0.]);
    s.sketch_end_gesture(d).unwrap();
    s.close_innermost_session().unwrap();
    (g, d)
}

/// The snap kind looking straight down at (x, y), or "none".
fn at(s: &Scene, x: f64, y: f64) -> String {
    match s
        .snap(
            x, y, 5., 0., 0., -1., 0.005, None, None, None, None, None, None, None, None, None,
            None,
        )
        .unwrap()
    {
        Some(sn) => sn.kind(),
        None => "none".into(),
    }
}

/// What a scene rebuilt from the saved document answers at (x, y): the
/// oracle.
fn reloaded_at(s: &mut Scene, x: f64, y: f64) -> String {
    let bytes = s.save();
    let mut t = Scene::new();
    t.load(&bytes).ok().unwrap();
    at(&t, x, y)
}

/// Whether a sketch edge is pickable looking down at the line's middle.
fn edge_pick(s: &Scene) -> bool {
    s.pick_sketch_edge(10.5, 10.25, 5., 0., 0., -1., None)
        .is_some()
}

fn assert_drawing_dead(s: &Scene, what: &str) {
    assert!(
        s.sketch_ids().is_empty(),
        "{what}: sketch should not be shown"
    );
    assert_eq!(at(s, 11., 10.5), "none", "{what}: hidden line still snaps");
    assert_eq!(
        at(s, 21.3, 20.7),
        "none",
        "{what}: hidden region face still snaps"
    );
    assert!(!edge_pick(s), "{what}: hidden line still pickable");
}

fn assert_drawing_live(s: &Scene, what: &str) {
    assert_eq!(s.sketch_ids().len(), 1, "{what}: sketch should be shown");
    assert_eq!(
        at(s, 11., 10.5),
        "endpoint",
        "{what}: shown line does not snap"
    );
    assert!(edge_pick(s), "{what}: shown line not pickable");
}

// ----------------------------------------------------- showing and hiding

/// Hiding a group the way the app does (user-hide the node, then push the
/// session hidden sets) takes its held drawing out of snapping.
#[test]
fn hiding_a_group_stops_its_drawing_snapping() {
    let mut s = Scene::new();
    let (g, _) = grouped_drawing(&mut s);
    assert_drawing_live(&s, "before");
    let objects = s.object_ids();
    s.set_node_user_hidden(1, g, true).unwrap();
    s.set_hidden(&objects, &[]);
    assert_drawing_dead(&s, "group hidden");
}

/// Showing it again brings the drawing back.
#[test]
fn showing_a_hidden_group_brings_its_drawing_back() {
    let mut s = Scene::new();
    let (g, _) = grouped_drawing(&mut s);
    let objects = s.object_ids();
    s.set_node_user_hidden(1, g, true).unwrap();
    s.set_hidden(&objects, &[]);
    s.set_node_user_hidden(1, g, false).unwrap();
    s.set_hidden(&[], &[]);
    assert_drawing_live(&s, "group shown again");
}

/// Hiding a tag the group carries hides its drawing.
#[test]
fn hiding_a_groups_tag_stops_its_drawing_snapping() {
    let mut s = Scene::new();
    let (g, _) = grouped_drawing(&mut s);
    s.add_node_tag(1, g, vec!["A".to_string()]).unwrap();
    let objects = s.object_ids();
    s.set_tag_hidden("A".to_string(), true).unwrap();
    s.set_hidden(&objects, &[]);
    assert_drawing_dead(&s, "tag hidden");
    s.set_tag_hidden("A".to_string(), false).unwrap();
    s.set_hidden(&[], &[]);
    assert_drawing_live(&s, "tag shown again");
}

/// Applying a scene that hides the group hides its drawing.
#[test]
fn applying_a_scene_that_hides_a_group_stops_its_drawing_snapping() {
    let mut s = Scene::new();
    let (g, _) = grouped_drawing(&mut s);
    let objects = s.object_ids();
    s.set_node_user_hidden(1, g, true).unwrap();
    s.set_hidden(&objects, &[]);
    let sid = s.add_scene(None, 0b00110, None, None, None).unwrap();
    s.set_node_user_hidden(1, g, false).unwrap();
    s.set_hidden(&[], &[]);
    assert_drawing_live(&s, "shown before the scene is applied");
    s.apply_scene(sid).unwrap();
    s.set_hidden(&objects, &[]);
    assert_drawing_dead(&s, "scene applied");
}

/// A document saved with the group hidden loads without the drawing; showing
/// the group afterwards must register it.
#[test]
fn showing_a_group_loaded_hidden_makes_its_drawing_snap() {
    let mut s = Scene::new();
    let (g, _) = grouped_drawing(&mut s);
    s.set_node_user_hidden(1, g, true).unwrap();
    let bytes = s.save();
    let mut t = Scene::new();
    t.load(&bytes).ok().unwrap();
    let objects = t.object_ids();
    t.set_hidden(&objects, &[]);
    assert_drawing_dead(&t, "loaded hidden");
    for g in t.group_ids() {
        t.set_node_user_hidden(1, g, false).unwrap();
    }
    t.set_hidden(&[], &[]);
    assert_drawing_live(&t, "loaded hidden, then shown");
}

/// An edit that re-registers a hidden group's drawing (moving the group)
/// must not bring it back while the group stays hidden.
#[test]
fn moving_a_tag_hidden_group_keeps_its_drawing_hidden() {
    let mut s = Scene::new();
    let (g, _) = grouped_drawing(&mut s);
    s.add_node_tag(1, g, vec!["A".to_string()]).unwrap();
    s.set_tag_hidden("A".to_string(), true).unwrap();
    let objects = s.object_ids();
    s.set_hidden(&objects, &[]);
    let shift: [f64; 12] = [1., 0., 0., 0., 0., 1., 0., 5., 0., 0., 1., 0.];
    s.transform_selection(&[1], &[g], &[], &shift).unwrap();
    s.set_hidden(&objects, &[]);
    assert!(s.sketch_ids().is_empty(), "sketch should not be shown");
    assert_eq!(at(&s, 11., 15.5), "none", "moved hidden line snaps");
    assert_eq!(
        at(&s, 11., 10.5),
        "none",
        "old place of the hidden line snaps"
    );
}

// ------------------------------------------------------------- deleting

fn delete_then_check(what: &str, delete: impl Fn(&mut Scene, u64)) -> Vec<String> {
    let mut s = Scene::new();
    let (g, _) = grouped_drawing(&mut s);
    assert_eq!(at(&s, 11., 10.5), "endpoint", "{what}: control");
    delete(&mut s, g);
    let mut bad = Vec::new();
    let (end, face) = (at(&s, 11., 10.5), at(&s, 21.3, 20.7));
    if !s.sketch_ids().is_empty() || end != "none" || face != "none" {
        bad.push(format!(
            "{what}: sketches={:?} endpoint={end} face={face}",
            s.sketch_ids()
        ));
    }
    s.scene_undo().unwrap();
    if at(&s, 11., 10.5) != "endpoint" {
        bad.push(format!("{what}: undo does not bring the drawing back"));
    }
    s.scene_redo().unwrap();
    let (end, face) = (at(&s, 11., 10.5), at(&s, 21.3, 20.7));
    if end != "none" || face != "none" {
        bad.push(format!("{what} redone: endpoint={end} face={face}"));
    }
    bad
}

/// Deleting a group takes its held drawing out of snapping, by every
/// delete path the app has.
#[test]
fn deleting_a_group_stops_its_drawing_snapping() {
    let mut bad = delete_then_check("delete_node", |s, g| s.delete_node(1, g).unwrap());
    bad.extend(delete_then_check("delete_selection", |s, g| {
        s.delete_selection(&[1], &[g]).unwrap()
    }));
    bad.extend(delete_then_check("cut_selection", |s, g| {
        s.cut_selection(&[1], &[g]).unwrap()
    }));
    assert!(
        bad.is_empty(),
        "phantom snaps from a deleted group: {bad:#?}"
    );
}

/// Ungrouping a hidden group releases its drawing; the released drawing
/// snaps like a scene rebuilt from the saved document says it does.
#[test]
fn ungroup_of_hidden_group_drawing_snaps_after_release() {
    let mut s = Scene::new();
    let (g, _) = grouped_drawing(&mut s);
    let objects = s.object_ids();
    s.set_node_user_hidden(1, g, true).unwrap();
    s.set_hidden(&objects, &[]);
    assert_drawing_dead(&s, "group hidden");
    s.ungroup(g).unwrap();
    let want = reloaded_at(&mut s, 11., 10.5);
    assert_eq!(want, "endpoint", "oracle: released drawing snaps");
    assert_eq!(at(&s, 11., 10.5), want, "released line does not snap");
    assert_eq!(at(&s, 22., 22.), reloaded_at(&mut s, 22., 22.));
}

// ------------------------------------------------------- Make Component

/// Make Component moves the group's drawing into the definition, so its
/// world candidates go; moving the instance leaves nothing behind.
#[test]
fn make_component_then_move_leaves_no_phantom_drawing() {
    let mut s = Scene::new();
    let (g, held) = grouped_drawing(&mut s);
    assert_eq!(at(&s, 11., 10.5), "endpoint", "control");
    let i = s.make_component(&[1], &[g]).unwrap();
    assert!(
        !s.sketch_ids().contains(&held),
        "drawing moved into the definition"
    );
    s.transform_instance(i, &MOVE).unwrap();
    s.set_hidden(&[], &[]);
    let live = at(&s, 11., 10.5);
    assert_eq!(
        live,
        reloaded_at(&mut s, 11., 10.5),
        "phantom where the drawing was"
    );
    assert_eq!(live, "none");
}

#[test]
fn make_component_then_delete_leaves_no_phantom_drawing() {
    let mut s = Scene::new();
    let (g, _) = grouped_drawing(&mut s);
    let i = s.make_component(&[1], &[g]).unwrap();
    s.delete_node(2, i).unwrap();
    assert_eq!(
        at(&s, 11., 10.5),
        "none",
        "phantom after the component was deleted"
    );
    assert_eq!(
        at(&s, 21.3, 20.7),
        "none",
        "phantom face after the component was deleted"
    );
}

#[test]
fn make_component_move_explode_leaves_no_phantom_drawing() {
    let mut s = Scene::new();
    let (g, _) = grouped_drawing(&mut s);
    let i = s.make_component(&[1], &[g]).unwrap();
    s.transform_instance(i, &MOVE).unwrap();
    s.explode_instance(i).unwrap();
    assert_eq!(
        at(&s, 11., 30.5),
        "endpoint",
        "exploded drawing snaps where it is"
    );
    assert_eq!(at(&s, 11., 10.5), "none", "phantom after explode");
}

// ---------------------------------------------------------- duplicating

/// A duplicated group's drawing snaps like the source's.
#[test]
fn duplicating_a_group_makes_its_copied_drawing_snap() {
    let mut s = Scene::new();
    let (g, _) = grouped_drawing(&mut s);
    let before = s.sketch_ids().len();
    s.duplicate_node(1, g, &MOVE).unwrap();
    assert_eq!(
        s.sketch_ids().len(),
        before + 1,
        "the copy's drawing exists"
    );
    assert_eq!(at(&s, 11., 30.5), "endpoint", "copy endpoint must snap");
    assert_eq!(
        at(&s, 21.3, 40.7),
        at(&s, 21.3, 20.7),
        "copy face must snap"
    );
}

/// The Move tool's copy (an array of one or more).
#[test]
fn array_copying_a_group_makes_every_copied_drawing_snap() {
    let mut s = Scene::new();
    let (g, _) = grouped_drawing(&mut s);
    s.duplicate_selection_array(&[1], &[g], &MOVE, 2, false)
        .unwrap();
    s.set_hidden(&[], &[]);
    assert_eq!(at(&s, 11., 30.5), "endpoint", "first copy");
    assert_eq!(at(&s, 11., 50.5), "endpoint", "second copy");
}

#[test]
fn redone_group_duplicate_makes_its_drawing_snap() {
    let mut s = Scene::new();
    let (g, _) = grouped_drawing(&mut s);
    s.duplicate_node(1, g, &MOVE).unwrap();
    s.scene_undo().unwrap();
    assert_eq!(at(&s, 11., 30.5), "none", "undone copy");
    s.scene_redo().unwrap();
    assert_eq!(at(&s, 11., 30.5), "endpoint", "redone copy");
}

/// Undoing the duplicate removes the copy's drawing, and with it every
/// candidate, even once something else had registered it.
#[test]
fn undone_group_duplicate_leaves_no_phantom_drawing() {
    let mut s = Scene::new();
    let (g, _) = grouped_drawing(&mut s);
    let c = s.duplicate_node(1, g, &MOVE).unwrap();
    let shift: [f64; 12] = [1., 0., 0., 0., 0., 1., 0., 5., 0., 0., 1., 0.];
    s.transform_selection(&[1], &[c.id()], &[], &shift).unwrap();
    s.scene_undo().unwrap();
    s.scene_undo().unwrap();
    assert_eq!(s.sketch_ids().len(), 1, "only the source drawing remains");
    assert_eq!(at(&s, 11., 30.5), "none", "undone copy must not snap");
    assert_eq!(at(&s, 11., 35.5), "none", "undone moved copy must not snap");
}

// ------------------------------------------------ the active edit context

/// A face drawing turned into a component and back by undo, while that
/// instance was the active inference context, snaps again as a world
/// drawing.
fn undo_past_make_component(activate: bool) -> Scene {
    let mut s = Scene::new();
    let o = cube(&mut s);
    let face = s.pick_face(0.5, 0.5, 5., 0., 0., -1.).unwrap().face();
    let d = s.draft_begin_face(o, face, "Line").unwrap();
    s.draft_add_segment(d, 0.2, 0.3, 1., 0.7, 0.6, 1.).unwrap();
    s.draft_end(d).unwrap();
    assert_eq!(at(&s, 0.7, 0.6), "endpoint", "control: drawn on the face");
    let i = s.make_component(&[0], &[o]).unwrap();
    // Non-uniform, so the app enters it through the edit-context fallback.
    s.transform_instance(i, &[2., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.])
        .unwrap();
    if activate {
        s.set_active_inference_instance(Some(i));
    }
    s.scene_undo().unwrap();
    s.scene_undo().unwrap();
    // What the app does after a history step and when the context is trimmed.
    s.set_hidden(&[], &[]);
    s.set_active_inference_instance(None);
    s
}

#[test]
fn undo_past_make_component_keeps_world_drawing_snapping() {
    let control = undo_past_make_component(false);
    assert_eq!(at(&control, 0.7, 0.6), "endpoint", "control (never active)");
    let s = undo_past_make_component(true);
    assert_eq!(s.sketch_ids().len(), 1, "the world drawing is back");
    assert_eq!(at(&s, 0.7, 0.6), "endpoint", "restored drawing must snap");
}

/// A definition drawing on a hidden tag is invisible in every placement, so
/// the posed registration of the active instance leaves it out too.
#[test]
fn active_instance_leaves_out_tag_hidden_definition_drawing() {
    let mut doc = Document::new();
    let p = Point3::new;
    let positions = vec![
        p(0., 0., 0.),
        p(1., 0., 0.),
        p(1., 1., 0.),
        p(0., 1., 0.),
        p(0., 0., 1.),
        p(1., 0., 1.),
        p(1., 1., 1.),
        p(0., 1., 1.),
    ];
    let faces = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ];
    let mesh = MeshRecipe {
        name: "box".into(),
        positions,
        faces,
        face_holes: vec![vec![]; 6],
        face_materials: vec![u32::MAX; 6],
        face_uv_frames: vec![],
        tags: vec![],
        extra: Default::default(),
        base_material: u32::MAX,
    };
    let sketch = ImportSketch {
        plane: Plane::from_point_normal(p(0., 0., 0.), Vec3::new(0., 0., 1.)).unwrap(),
        def: Some(0),
        group: None,
        segments: vec![[p(3., 0., 0.), p(4., 0.5, 0.)]],
        curves: vec![],
        filled: vec![],
        tags: vec![vec!["Layer".into()]],
        imported: false,
    };
    let scene = ImportScene {
        materials: vec![],
        defs: vec![DefRecipe::from_meshes(Some("c".into()), vec![mesh])],
        roots: vec![ImportNode::Instance {
            def: 0,
            // Non-uniform, so the app enters it through the edit-context
            // fallback.
            pose: Transform::from_affine(&[2., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.]),
            name: None,
            tags: vec![],
            hidden: false,
            key: None,
            material: None,
        }],
        guides: vec![],
        tags: vec![ImportTag {
            path: vec!["Layer".into()],
            hidden: true,
        }],
        camera: None,
        scenes: vec![],
        section: None,
        view_style: None,
        geo: None,
        extra: ImportSceneExtra {
            sketches: vec![sketch],
            ..Default::default()
        },
    };
    doc.ingest(scene, vec![]).unwrap();
    let bytes = doc.save();
    let mut s = Scene::new();
    s.load(&bytes).ok().unwrap();
    let inst = s.instance_ids()[0];
    let comp = s.instance_def(inst).unwrap();
    assert!(
        s.component_member_sketches(comp).is_empty(),
        "control: the tag-hidden drawing is not drawn"
    );
    assert_ne!(
        at(&s, 8., 0.5),
        "endpoint",
        "control: nothing snaps before entering"
    );
    s.set_active_inference_instance(Some(inst));
    assert_ne!(
        at(&s, 8., 0.5),
        "endpoint",
        "snapped to an invisible (tag-hidden) line"
    );
}

// ------------------------------------------------- re-registration cost

/// Toggling a group to the flag it already has, or hiding one that holds no
/// drawing, registers no sketch again.
#[test]
fn a_toggle_that_changes_no_drawing_registers_nothing() {
    let mut s = Scene::new();
    let (g, _) = grouped_drawing(&mut s);
    let o2 = cube(&mut s);
    let empty = s.group_nodes(&[0], &[o2]).unwrap();
    let before = s.sketch_registration_count();

    s.set_node_user_hidden(1, g, false).unwrap(); // already shown
    s.set_node_user_hidden(1, empty, true).unwrap(); // holds no drawing
    s.set_node_user_hidden(1, empty, false).unwrap();
    assert_eq!(s.sketch_registration_count(), before, "no drawing moved");

    s.set_node_user_hidden(1, g, true).unwrap();
    let hidden = s.sketch_registration_count();
    assert!(hidden > before, "a real change registers the drawing");
    s.set_node_user_hidden(1, g, true).unwrap(); // already hidden
    assert_eq!(s.sketch_registration_count(), hidden, "repeat is free");

    s.set_tag_hidden("Nobody".to_string(), false).unwrap();
    assert_eq!(s.sketch_registration_count(), hidden, "tag unchanged");
}

/// A batch of group toggles registers the drawing those groups hold once
/// each, however many other sketches the document has, and the result still
/// agrees with the document.
#[test]
fn a_batch_of_group_toggles_registers_only_the_drawings_it_touches() {
    const N: usize = 6;
    let mut s = Scene::new();
    // Bystander drawing outside every group.
    let loose = s.begin_sketch_on_plane(0., 0., 0., 0., 0., 1.).unwrap();
    s.sketch_begin_gesture(loose).unwrap();
    line(&mut s, loose, [30., 30., 0.], [31., 30., 0.]);
    s.sketch_end_gesture(loose).unwrap();
    let mut groups = Vec::new();
    for _ in 0..N {
        groups.push(grouped_drawing(&mut s).0);
    }
    let before = s.sketch_registration_count();
    for &g in &groups {
        s.set_node_user_hidden(1, g, true).unwrap();
    }
    let spent = s.sketch_registration_count() - before;
    assert_eq!(spent, N as u64, "one registration per held sketch");
    let objects = s.object_ids();
    s.set_hidden(&objects, &[]);
    assert_eq!(at(&s, 31., 30.), "endpoint", "bystander still snaps");
}
