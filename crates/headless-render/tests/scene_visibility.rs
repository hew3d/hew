//! A headless render through a Scene (`scene: sid`) shows what activating
//! that Scene shows. The Scene's captured hidden-node and hidden-tag state
//! decides visibility, not the live document's: a Scene can show what the
//! document hides now, and hide what the document shows now. That holds
//! for world objects, groups and instances, and for members inside a
//! component definition (their own hidden flags and their tags).
//!
//! The oracle is the same render after `apply_scene` on a clone of the
//! document: the Scene's state written into the live flags.

use api::{LineDrawingFormat, LineDrawingParams, SnapshotParams};
use kernel::{Document, NodeId, ObjectId, Plane, Point3, SceneProps};

fn extrude_box(doc: &mut Document, x0: f64) -> ObjectId {
    let ground = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .unwrap();
    let s = doc.add_sketch(ground);
    let sk = doc.sketch_mut(s).unwrap();
    let c = [
        Point3::new(x0, 0.0, 0.0),
        Point3::new(x0 + 1.0, 0.0, 0.0),
        Point3::new(x0 + 1.0, 1.0, 0.0),
        Point3::new(x0, 1.0, 0.0),
    ];
    for k in 0..4 {
        sk.add_segment(c[k], c[(k + 1) % 4]).unwrap();
    }
    let regions = doc.extrudable_regions(s).unwrap();
    doc.extrude_region(s, regions[0], 1.0).unwrap().0
}

/// A Scene capturing hidden nodes and hidden tags (no camera, section or
/// display), so only visibility differs between the Scene and the live view.
fn capture(doc: &mut Document) -> u64 {
    doc.add_scene(
        None,
        SceneProps {
            camera: false,
            hidden_nodes: true,
            hidden_tags: true,
            section: false,
            display: false,
        },
        None,
        None,
        None,
    )
    .unwrap()
}

/// What a render through `scene` shows: line-drawing segment count and
/// owner ids, the snapshot's id palette, and the framing bounds.
#[derive(Debug, PartialEq)]
struct Shown {
    segments: usize,
    line_ids: Vec<String>,
    palette: Vec<String>,
    bbox: [f64; 6],
}

fn shown(doc: &Document, scene: u64) -> Shown {
    let d = headless_render::line_drawing(
        doc,
        &LineDrawingParams {
            camera: None,
            view: None,
            scene: Some(scene),
            include_hidden: false,
            include_soft: false,
            format: LineDrawingFormat::Segments,
            scale: 1.0,
            path: None,
            selection: None,
        },
    )
    .unwrap();
    let mut line_ids = d.ids.clone();
    line_ids.sort();
    line_ids.dedup();
    let s = headless_render::snapshot(
        doc,
        &SnapshotParams {
            width: 64,
            height: 64,
            camera: None,
            view: None,
            scene: Some(scene),
            include_ids: true,
            include_depth: false,
            depth_bits: 8,
            include_normals: false,
            path: None,
            selection: None,
            background: softrender::BACKGROUND_RGBA,
            transparency: false,
        },
    )
    .unwrap();
    let mut palette = s.id_palette.clone();
    palette.sort();
    let eval = headless_render::eval_scene(doc, Some(scene)).unwrap();
    let (mn, mx) = softrender::document_bbox_hiding(&eval.doc, &eval.hidden);
    Shown {
        segments: d.count,
        line_ids,
        palette,
        bbox: [mn.x, mn.y, mn.z, mx.x, mx.y, mx.z],
    }
}

/// Renders through `scene` on `doc` as it stands, and again after
/// activating the Scene on a clone; the two must agree.
fn assert_scene_renders_as_applied(label: &str, doc: &Document, scene: u64) {
    let through = shown(doc, scene);
    let mut applied = doc.clone();
    applied.apply_scene(scene).unwrap();
    let after = shown(&applied, scene);
    assert_eq!(
        through, after,
        "{label}: rendering through the Scene differs from activating it"
    );
}

// ------------------------------------------------ user-hidden world nodes

#[test]
fn a_scene_shows_a_world_object_the_document_hides_now() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0);
    extrude_box(&mut doc, 3.0);
    let sid = capture(&mut doc);
    doc.set_node_user_hidden(NodeId::Object(a), true);
    assert_scene_renders_as_applied("object", &doc, sid);
}

#[test]
fn a_scene_shows_a_group_the_document_hides_now() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0);
    let b = extrude_box(&mut doc, 3.0);
    extrude_box(&mut doc, 6.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let sid = capture(&mut doc);
    doc.set_node_user_hidden(NodeId::Group(g), true);
    assert_scene_renders_as_applied("group", &doc, sid);
}

#[test]
fn a_scene_shows_an_instance_the_document_hides_now() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0);
    let b = extrude_box(&mut doc, 3.0);
    extrude_box(&mut doc, 6.0);
    let (_, inst, _) = doc
        .make_component(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let sid = capture(&mut doc);
    doc.set_node_user_hidden(NodeId::Instance(inst), true);
    assert_scene_renders_as_applied("instance", &doc, sid);
}

// ------------------------------------------- members inside a definition

/// Two boxes, the first tagged "T", made into one component (tag, select
/// both, Make Component), plus a loose box so the render is never empty.
fn component_with_tagged_member() -> Document {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0);
    let b = extrude_box(&mut doc, 3.0);
    extrude_box(&mut doc, 6.0);
    doc.add_node_tag(NodeId::Object(a), vec!["T".to_string()])
        .unwrap();
    doc.make_component(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    doc
}

fn first_member(doc: &Document) -> ObjectId {
    let def = doc.component_ids()[0];
    doc.def_members(def).unwrap()[0]
}

#[test]
fn a_scene_shows_a_definition_member_the_document_hides_now() {
    let mut doc = component_with_tagged_member();
    let sid = capture(&mut doc);
    let m = first_member(&doc);
    doc.set_node_user_hidden(NodeId::Object(m), true);
    assert_scene_renders_as_applied("user-hidden member", &doc, sid);
}

#[test]
fn a_scene_hiding_a_member_tag_hides_that_member() {
    let mut doc = component_with_tagged_member();
    doc.set_tag_hidden(vec!["T".to_string()], true);
    let sid = capture(&mut doc);
    doc.set_tag_hidden(vec!["T".to_string()], false);
    assert_scene_renders_as_applied("Scene hides member tag", &doc, sid);
}

#[test]
fn a_scene_showing_a_member_tag_shows_that_member() {
    let mut doc = component_with_tagged_member();
    let sid = capture(&mut doc);
    doc.set_tag_hidden(vec!["T".to_string()], true);
    assert_scene_renders_as_applied("Scene shows member tag", &doc, sid);
}

#[test]
fn a_scene_hiding_a_definition_member_hides_it() {
    let mut doc = component_with_tagged_member();
    let m = first_member(&doc);
    doc.set_node_user_hidden(NodeId::Object(m), true);
    let sid = capture(&mut doc);
    doc.set_node_user_hidden(NodeId::Object(m), false);
    assert_scene_renders_as_applied("Scene hides member", &doc, sid);
}

// ------------------------------------- Scenes that capture no visibility

/// A Scene that captures neither hidden nodes nor hidden tags renders the
/// live document's own visibility, world nodes and definition members
/// alike, and does so from the document itself: no clone is made.
#[test]
fn a_scene_without_hidden_state_renders_the_live_document_uncloned() {
    let mut doc = component_with_tagged_member();
    let loose = extrude_box(&mut doc, 9.0);
    let sid = doc
        .add_scene(
            None,
            SceneProps {
                camera: false,
                hidden_nodes: false,
                hidden_tags: false,
                section: true,
                display: false,
            },
            None,
            None,
            None,
        )
        .unwrap();
    doc.set_node_user_hidden(NodeId::Object(loose), true);
    doc.set_node_user_hidden(NodeId::Object(first_member(&doc)), true);

    let eval = headless_render::eval_scene(&doc, Some(sid)).unwrap();
    assert!(
        matches!(eval.doc, std::borrow::Cow::Borrowed(_)),
        "a Scene with no hidden state must not clone the document"
    );
    assert!(eval.scene.is_some());

    assert_scene_renders_as_applied("no hidden state", &doc, sid);
    // Live visibility holds: the hidden loose box (x 9..10) and the hidden
    // first member (x 0..1) are left out of the framing, which spans the
    // second member (x 3) to the visible loose box (x 7).
    let s = shown(&doc, sid);
    assert_eq!((s.bbox[0], s.bbox[3]), (3.0, 7.0), "{s:?}");
}
