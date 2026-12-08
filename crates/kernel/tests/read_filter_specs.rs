//! Specs for the read-side filters a renderer draws through:
//! `Document::live_def_members`, `Document::shown_def_rendered_sketches`,
//! `Document::shown_annotation_ids`, `Annotation::anchor` and
//! `Sketch::region_fill_ring`.

use kernel::{
    Anchor, Annotation, CapturedCurve, Document, NodeId, ObjectId, Plane, Point3, RadialKind,
    Sketch, SketchId, Vec3,
};

fn plane_at(z: f64) -> Plane {
    Plane::from_point_normal(Point3::new(0.0, 0.0, z), Vec3::new(0.0, 0.0, 1.0))
        .expect("a horizontal plane")
}

fn square_segments(x: f64, z: f64) -> [(Point3, Point3); 4] {
    let p = |px, py| Point3::new(px, py, z);
    [
        (p(x, 0.0), p(x + 1.0, 0.0)),
        (p(x + 1.0, 0.0), p(x + 1.0, 1.0)),
        (p(x + 1.0, 1.0), p(x, 1.0)),
        (p(x, 1.0), p(x, 0.0)),
    ]
}

fn extrude_box(doc: &mut Document, x: f64) -> ObjectId {
    let s = doc.add_sketch(plane_at(0.0));
    for (a, b) in square_segments(x, 0.0) {
        doc.sketch_mut(s)
            .expect("live")
            .add_segment(a, b)
            .expect("segment");
    }
    let regions = doc.extrudable_regions(s).expect("live");
    doc.extrude_region(s, regions[0], 1.0).expect("extrude").0
}

#[test]
fn live_def_members_lists_members_in_order_and_drops_a_deleted_one() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0);
    let b = extrude_box(&mut doc, 3.0);
    let (def, _, _) = doc
        .make_component(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("component");
    assert_eq!(doc.live_def_members(def), vec![a, b]);

    doc.delete_def_member(def, a).expect("delete");
    assert_eq!(doc.live_def_members(def), vec![b]);

    doc.undo().expect("undo");
    assert_eq!(doc.live_def_members(def), vec![a, b]);
}

#[test]
fn live_def_members_of_a_hidden_component_is_empty() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0);
    let (def, _, _) = doc.make_component(&[NodeId::Object(a)]).expect("component");
    doc.undo().expect("undo the component");
    assert!(doc.live_def_members(def).is_empty());
}

/// A definition holding one box and one drawn line.
fn component_with_a_drawing() -> (Document, kernel::ComponentId, SketchId) {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0);
    let (def, instance, _) = doc.make_component(&[NodeId::Object(a)]).expect("component");
    let (sketch, _) = doc
        .begin_sketch_on_plane_in_instance(instance, plane_at(2.0))
        .expect("component sketch");
    doc.sketch_mut(sketch)
        .expect("live")
        .add_segment(Point3::new(0.0, 0.0, 2.0), Point3::new(1.0, 0.0, 2.0))
        .expect("segment");
    (doc, def, sketch)
}

#[test]
fn shown_def_rendered_sketches_lists_a_live_drawing_and_drops_a_deleted_one() {
    let (mut doc, def, sketch) = component_with_a_drawing();
    assert_eq!(doc.shown_def_rendered_sketches(def), vec![sketch]);

    doc.delete_sketch(sketch).expect("delete");
    assert!(doc.shown_def_rendered_sketches(def).is_empty());
    // The unfiltered list may still name it; the shown one never does.
    doc.undo().expect("undo");
    assert_eq!(doc.shown_def_rendered_sketches(def), vec![sketch]);
}

#[test]
fn shown_def_rendered_sketches_leaves_out_one_a_hidden_tag_hides() {
    let mut doc = Document::new();
    // Sketches have no tagging command, so the tagged one is imported.
    let line = |y: f64, tags: Vec<Vec<String>>| kernel::ImportSketch {
        plane: plane_at(0.0),
        def: Some(0),
        group: None,
        segments: vec![[Point3::new(0.0, y, 0.0), Point3::new(1.0, y, 0.0)]],
        curves: Vec::new(),
        filled: Vec::new(),
        tags,
        imported: false,
    };
    let mut scene = tagged_note_import();
    scene.extra.annotations.clear();
    scene.extra.annotation_tags.clear();
    scene.defs = vec![kernel::DefRecipe::from_meshes(None, Vec::new())];
    scene.roots = vec![kernel::ImportNode::Instance {
        def: 0,
        pose: kernel::Transform::IDENTITY,
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: None,
        material: None,
    }];
    scene.extra.sketches = vec![line(0.0, Vec::new()), line(1.0, vec![vec!["Notes".into()]])];
    doc.ingest(scene, Vec::new()).expect("ingest");
    let def = doc.component_ids()[0];

    let both = doc.shown_def_rendered_sketches(def);
    assert_eq!(both.len(), 2);

    doc.set_tag_hidden(vec!["Notes".into()], true);
    let shown = doc.shown_def_rendered_sketches(def);
    assert_eq!(shown.len(), 1);
    assert!(!doc.sketch_tags_hidden(shown[0]));
}

#[test]
fn shown_annotation_ids_leaves_out_one_a_hidden_tag_hides() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0);
    let leader = |doc: &mut Document, z: f64| {
        doc.add_leader_text(
            Anchor {
                node: Some(NodeId::Object(a)),
                point: Point3::new(0.0, 0.0, z),
            },
            Vec3::new(0.0, 0.0, 0.5),
            "note".into(),
        )
        .expect("leader")
    };
    let first = leader(&mut doc, 1.0);
    let second = leader(&mut doc, 0.5);
    assert_eq!(doc.shown_annotation_ids(), vec![first, second]);

    // Annotations have no tagging command, so the tagged one is imported.
    let tagged_scene = tagged_note_import();
    doc.ingest(tagged_scene, Vec::new()).expect("ingest");
    let all = doc.annotation_ids();
    assert_eq!(all.len(), 3);
    assert_eq!(doc.shown_annotation_ids(), all);

    doc.set_tag_hidden(vec!["Notes".into()], true);
    assert_eq!(doc.shown_annotation_ids(), vec![first, second]);
}

fn tagged_note_import() -> kernel::ImportScene {
    kernel::ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: Vec::new(),
        guides: Vec::new(),
        tags: vec![kernel::ImportTag {
            path: vec!["Notes".into()],
            hidden: false,
        }],
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: kernel::ImportSceneExtra {
            sketches: Vec::new(),
            attrs: Vec::new(),
            annotations: vec![Annotation::LeaderText {
                anchor: Anchor {
                    node: None,
                    point: Point3::new(5.0, 0.0, 0.0),
                },
                offset: Vec3::new(0.0, 0.0, 0.5),
                text: "tagged".into(),
            }],
            annotation_tags: vec![vec![vec!["Notes".into()]]],
            native: false,
        },
    }
}

#[test]
fn anchor_answers_the_slots_each_kind_has() {
    let at = |x| Anchor {
        node: None,
        point: Point3::new(x, 0.0, 0.0),
    };
    let linear = Annotation::LinearDimension {
        a: at(1.0),
        b: at(2.0),
        offset: Vec3::new(0.0, 1.0, 0.0),
        plane: plane_at(0.0),
        text_override: None,
    };
    assert_eq!(linear.anchor(0), Some(&at(1.0)));
    assert_eq!(linear.anchor(1), Some(&at(2.0)));
    assert_eq!(linear.anchor(2), None);

    let radial = Annotation::RadialDimension {
        anchor: at(3.0),
        kind: RadialKind::Radius,
        curve: CapturedCurve {
            center: Point3::ORIGIN,
            radius: 3.0,
            plane: plane_at(0.0),
        },
        leader_dir: Vec3::new(1.0, 0.0, 0.0),
        text_override: None,
    };
    let leader = Annotation::LeaderText {
        anchor: at(4.0),
        offset: Vec3::new(0.0, 0.0, 1.0),
        text: "x".into(),
    };
    for (one, x) in [(radial, 3.0), (leader, 4.0)] {
        assert_eq!(one.anchor(0), Some(&at(x)));
        assert_eq!(one.anchor(1), None);
    }
}

#[test]
fn region_fill_ring_is_the_outer_ring_empty_when_faceless_none_when_stale() {
    let mut sketch = Sketch::on_plane(plane_at(0.0));
    for (a, b) in square_segments(0.0, 0.0) {
        sketch.add_segment(a, b).expect("segment");
    }
    let region = sketch.regions().keys().next().expect("a closed square");
    let ring = sketch.region_fill_ring(region).expect("live region");
    let outer: Vec<Point3> = sketch.regions()[region]
        .outer
        .iter()
        .map(|&v| sketch.vertices()[v].position)
        .collect();
    assert_eq!(ring.len(), 4);
    assert_eq!(ring, outer);

    sketch.set_region_faceless(region, true).expect("faceless");
    assert_eq!(sketch.region_fill_ring(region), Some(Vec::new()));

    assert_eq!(
        sketch.region_fill_ring(kernel::SketchRegionId::default()),
        None
    );
}
