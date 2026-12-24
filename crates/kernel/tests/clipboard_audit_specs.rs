//! Specs for what a copy carries (audit area G, clipboard).

use kernel::{
    Document, DrawingInsert, DrawnSource, GroupId, ImportScene, ImportSceneExtra, ImportSketch,
    ImportTag, InsertOptions, NodeId, ObjectId, Plane, Point3, SketchId, Transform, Vec3,
};

/// G22: a tagged free line keeps its tag through copy and paste, as it does
/// through Move with the copy modifier.
// G22 held: mixed tags need a rule, because the copy merges sketches per plane.
#[test]
#[ignore = "G22 held: needs a rule for mixed tags"]
fn a_pasted_line_keeps_its_tag() {
    let tag = vec!["site".to_string()];
    let ground = Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
        .expect("plane");
    let scene = ImportScene {
        geo: None,
        materials: Vec::new(),
        defs: Vec::new(),
        roots: Vec::new(),
        guides: Vec::new(),
        tags: vec![ImportTag {
            path: tag.clone(),
            hidden: false,
        }],
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: ImportSceneExtra {
            sketches: vec![ImportSketch {
                plane: ground,
                def: None,
                group: None,
                segments: vec![[Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 1.0, 0.0)]],
                curves: Vec::new(),
                tags: vec![tag.clone()],
                filled: Vec::new(),
                imported: false,
            }],
            ..Default::default()
        },
    };
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, Vec::new()).expect("ingest");
    let source = report.sketches[0].expect("the line");
    assert_eq!(doc.sketch_tags(source), std::slice::from_ref(&tag));

    let item = doc
        .extract_clipboard_item_with_drawing(&[], &[DrawnSource::Sketch(source)], "w")
        .expect("copy");
    let before = doc.visible_sketch_ids();
    doc.insert_document(
        &item,
        &InsertOptions {
            pose: Transform::translation(Vec3::new(5.0, 0.0, 0.0)),
            provenance: None,
            origin: Some("w".to_string()),
            drawing: DrawingInsert::Draw,
            hidden_objects: Default::default(),
        },
    )
    .expect("paste");

    let after = doc.visible_sketch_ids();
    let pasted: Vec<_> = after.iter().filter(|s| !before.contains(s)).collect();
    // The line lands in a new sketch, or joins the source's on the same plane.
    let holders = if pasted.is_empty() {
        vec![source]
    } else {
        pasted.into_iter().copied().collect()
    };
    for s in holders {
        assert_eq!(
            doc.sketch_tags(s),
            std::slice::from_ref(&tag),
            "sketch {s:?}"
        );
    }
}

fn ground() -> Plane {
    Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).expect("plane")
}

fn build_box(doc: &mut Document, x0: f64, y0: f64) -> ObjectId {
    let s = doc.add_sketch(ground());
    let sk = doc.sketch_mut(s).expect("live");
    let c = [
        Point3::new(x0, y0, 0.0),
        Point3::new(x0 + 1.0, y0, 0.0),
        Point3::new(x0 + 1.0, y0 + 1.0, 0.0),
        Point3::new(x0, y0 + 1.0, 0.0),
    ];
    for i in 0..4 {
        sk.add_segment(c[i], c[(i + 1) % 4]).expect("segment");
    }
    let region = doc.extrudable_regions(s).expect("live")[0];
    doc.extrude_region(s, region, 1.0).expect("extrude").0
}

/// Draws a line inside `group`; returns the sketch that holds it.
fn draw_in_group(doc: &mut Document, group: GroupId, a: Point3, b: Point3) -> SketchId {
    doc.open_group_session(group).expect("open");
    let (report, _) = doc
        .draft(ground(), None, &[], "Line", |w| {
            w.add_segment(a, b).map(|_| ())
        })
        .expect("draw");
    doc.close_group_session().expect("close");
    let s = *report.sketches.last().expect("a sketch");
    assert!(doc.group_member_sketches(group).contains(&s));
    s
}

fn points(doc: &Document, s: SketchId) -> Vec<Point3> {
    doc.sketch(s)
        .expect("live")
        .vertices()
        .values()
        .map(|v| v.position)
        .collect()
}

/// Copies `group` and pastes it exactly in place; returns the paste.
fn copy_in_place(doc: &mut Document, group: GroupId) -> GroupId {
    let roots = [NodeId::Group(group)];
    let pose = doc.extract_placement(&roots).expect("an anchor");
    let item = doc.extract_clipboard_item(&roots, "w").expect("copy");
    let (report, _) = doc
        .insert_document(
            &item,
            &InsertOptions {
                pose,
                provenance: None,
                origin: Some("w".to_string()),
                drawing: DrawingInsert::Draw,
                hidden_objects: Default::default(),
            },
        )
        .expect("paste");
    match report.roots[..] {
        [NodeId::Group(g)] => g,
        ref other => panic!("one group expected, got {other:?}"),
    }
}

fn assert_same_points(a: &[Point3], b: &[Point3]) {
    assert_eq!(a.len(), b.len());
    for (p, q) in a.iter().zip(b) {
        assert!(p.approx_eq(*q, 1e-9), "{p:?} vs {q:?}");
    }
}

/// G2: a group's own lines keep their place beside its solids, at every
/// depth of nesting.
#[test]
fn a_groups_own_lines_paste_in_place() {
    let mut doc = Document::new();
    let a = build_box(&mut doc, 5.0, 0.0);
    let b = build_box(&mut doc, 8.0, 0.0);
    let (inner, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let line = draw_in_group(
        &mut doc,
        inner,
        Point3::new(5.0, 3.0, 0.0),
        Point3::new(6.0, 3.0, 0.0),
    );
    let (outer, _) = doc
        .group_nodes(&[NodeId::Group(inner), NodeId::Object(b)])
        .unwrap();
    let want = points(&doc, line);

    let pasted = copy_in_place(&mut doc, outer);

    let copy = doc
        .group_members(pasted)
        .expect("live")
        .iter()
        .find_map(|n| match n {
            NodeId::Group(g) => Some(*g),
            _ => None,
        })
        .expect("the inner group");
    let held = doc.group_member_sketches(copy);
    assert_eq!(held.len(), 1);
    assert_same_points(&points(&doc, held[0]), &want);
}

/// G2: lines in a group inside a component live in the component's own
/// frame, which the copy's re-origin does not touch.
#[test]
fn a_components_group_lines_paste_in_place() {
    let mut doc = Document::new();
    let a = build_box(&mut doc, 5.0, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let line = draw_in_group(
        &mut doc,
        g,
        Point3::new(5.0, 3.0, 0.0),
        Point3::new(6.0, 3.0, 0.0),
    );
    let want = points(&doc, line);
    let (_, inst, _) = doc.make_component(&[NodeId::Group(g)]).unwrap();

    let item = doc
        .extract_clipboard_item(&[NodeId::Instance(inst)], "w")
        .expect("copy");

    let def = item.component_ids()[0];
    let Some(NodeId::Group(inner)) = item.def_member_nodes(def).expect("live").first().copied()
    else {
        panic!("a member group");
    };
    let held = item.group_member_sketches(inner);
    assert_eq!(held.len(), 1);
    assert_same_points(&points(&item, held[0]), &want);
}

/// G2: a group that holds only drawing anchors on that drawing, so a paste
/// at the cursor lands at the cursor, and Paste In Place where it was.
#[test]
fn a_group_of_lines_alone_anchors_on_them() {
    let mut doc = Document::new();
    let a = build_box(&mut doc, 5.0, 0.0);
    let (g, _) = doc.group_nodes(&[NodeId::Object(a)]).unwrap();
    let line = draw_in_group(
        &mut doc,
        g,
        Point3::new(5.0, 3.0, 0.0),
        Point3::new(7.0, 3.0, 0.0),
    );
    // Only the hidden solid is left beside the lines: nothing solid shows.
    doc.set_node_user_hidden(NodeId::Object(a), true);
    let want = points(&doc, line);

    let at = doc
        .extract_placement(&[NodeId::Group(g)])
        .expect("an anchor")
        .to_affine();
    assert_eq!((at[3], at[7], at[11]), (6.0, 3.0, 0.0));

    let pasted = copy_in_place(&mut doc, g);
    let held = doc.group_member_sketches(pasted);
    assert_same_points(&points(&doc, held[0]), &want);
}

/// G3: a hidden component inside a copied group keeps its place, whether it
/// is hidden itself or by the group around it.
#[test]
fn a_hidden_component_pastes_in_place() {
    for hide_group in [false, true] {
        let mut doc = Document::new();
        let a = build_box(&mut doc, 5.0, 0.0);
        let b = build_box(&mut doc, 8.0, 0.0);
        let (_, inst, _) = doc.make_component(&[NodeId::Object(b)]).unwrap();
        let (inner, _) = doc.group_nodes(&[NodeId::Instance(inst)]).unwrap();
        let (outer, _) = doc
            .group_nodes(&[NodeId::Object(a), NodeId::Group(inner)])
            .unwrap();
        let hidden = if hide_group {
            NodeId::Group(inner)
        } else {
            NodeId::Instance(inst)
        };
        doc.set_node_user_hidden(hidden, true);
        let want = doc.instance_pose(inst).unwrap().to_affine();

        let pasted = copy_in_place(&mut doc, outer);

        let members = doc.group_members(pasted).expect("live");
        let copy = members
            .iter()
            .find_map(|n| match n {
                NodeId::Group(g) => doc.group_members(*g).and_then(|m| m.first().copied()),
                _ => None,
            })
            .expect("the hidden component");
        let NodeId::Instance(copy) = copy else {
            panic!("a component");
        };
        let got = doc.instance_pose(copy).unwrap().to_affine();
        for i in 0..12 {
            assert!((got[i] - want[i]).abs() < 1e-9, "{got:?} vs {want:?}");
        }
    }
}
