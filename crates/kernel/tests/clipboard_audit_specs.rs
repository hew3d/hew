//! Specs for what a copy carries (audit area G, clipboard).

use kernel::{
    Document, DrawingInsert, DrawnSource, GroupId, ImportScene, ImportSceneExtra, ImportSketch,
    ImportTag, InsertOptions, NodeId, ObjectId, Plane, Point3, SketchId, Transform, Vec3,
};

/// G22: a tagged free line keeps its tag through copy and paste, as it does
/// through Move with the copy modifier.
#[test]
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

fn tag(name: &str) -> Vec<String> {
    vec![name.to_string()]
}

/// A document holding one ground-plane sketch per entry: a line from
/// `(x, 0)` to `(x, 1)` carrying those tags.
fn tagged_lines(lines: &[(f64, &[&str])]) -> (Document, Vec<SketchId>) {
    let mut names: Vec<&str> = lines.iter().flat_map(|(_, t)| t.iter().copied()).collect();
    names.sort_unstable();
    names.dedup();
    let scene = ImportScene {
        geo: None,
        materials: Vec::new(),
        defs: Vec::new(),
        roots: Vec::new(),
        guides: Vec::new(),
        tags: names
            .iter()
            .map(|n| ImportTag {
                path: tag(n),
                hidden: false,
            })
            .collect(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: ImportSceneExtra {
            sketches: lines
                .iter()
                .map(|&(x, tags)| ImportSketch {
                    plane: ground(),
                    def: None,
                    group: None,
                    segments: vec![[Point3::new(x, 0.0, 0.0), Point3::new(x, 1.0, 0.0)]],
                    curves: Vec::new(),
                    tags: tags.iter().map(|n| tag(n)).collect(),
                    filled: Vec::new(),
                    imported: false,
                })
                .collect(),
            // Hew's own drawing, not a foreign file's.
            native: true,
            ..Default::default()
        },
    };
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, Vec::new()).expect("ingest");
    let ids = report.sketches.iter().map(|s| s.expect("a line")).collect();
    (doc, ids)
}

fn copy_sketches(doc: &Document, sources: &[SketchId]) -> Document {
    let drawing: Vec<DrawnSource> = sources.iter().map(|&s| DrawnSource::Sketch(s)).collect();
    doc.extract_clipboard_item_with_drawing(&[], &drawing, "w")
        .expect("copy")
}

fn paste_at(doc: &mut Document, item: &Document, x: f64) {
    doc.insert_document(
        item,
        &InsertOptions {
            pose: Transform::translation(Vec3::new(x, 0.0, 0.0)),
            provenance: None,
            origin: Some("w".to_string()),
            drawing: DrawingInsert::Draw,
            hidden_objects: Default::default(),
        },
    )
    .expect("paste");
}

/// Every visible sketch as (the x of each of its lines, its tags), sorted.
fn lines_and_tags(doc: &Document) -> Vec<(Vec<i64>, Vec<Vec<String>>)> {
    let mut out: Vec<_> = doc
        .visible_sketch_ids()
        .into_iter()
        .map(|s| {
            let mut xs: Vec<i64> = points(doc, s).iter().map(|p| p.x.round() as i64).collect();
            xs.sort_unstable();
            xs.dedup();
            let mut tags = doc.sketch_tags(s).to_vec();
            tags.sort();
            (xs, tags)
        })
        .collect();
    out.sort();
    out
}

#[test]
fn lines_with_different_tags_on_one_plane_stay_apart() {
    let (mut doc, ids) = tagged_lines(&[(0.0, &["a"]), (1.0, &["b", "c"])]);
    let item = copy_sketches(&doc, &ids);
    assert_eq!(item.carried_drawing().len(), 2);
    let mut other = Document::new();
    paste_at(&mut other, &item, 0.0);
    let got = lines_and_tags(&other);
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got[0].1, vec![tag("a")]);
    assert_eq!(got[1].1, vec![tag("b"), tag("c")]);

    // In the source document, the pasted line with the first sketch's own
    // tags joins it, as any drawing on the plane would.
    paste_at(&mut doc, &item, 10.0);
    let bc = vec![tag("b"), tag("c")];
    assert_eq!(
        lines_and_tags(&doc),
        vec![
            (vec![0, 10], vec![tag("a")]),
            (vec![1], bc.clone()),
            (vec![11], bc),
        ]
    );
}

#[test]
fn untagged_and_tagged_lines_on_one_plane_stay_apart() {
    for first_tagged in [false, true] {
        let (doc, ids) = tagged_lines(&[(0.0, &[]), (1.0, &["a"])]);
        let order = if first_tagged {
            [ids[1], ids[0]]
        } else {
            [ids[0], ids[1]]
        };
        let item = copy_sketches(&doc, &order);
        let mut other = Document::new();
        paste_at(&mut other, &item, 0.0);
        let got = lines_and_tags(&other);
        assert_eq!(got.len(), 2, "{got:?}");
        let mut tags: Vec<_> = got.into_iter().map(|(_, t)| t).collect();
        tags.sort();
        assert_eq!(tags, vec![vec![], vec![tag("a")]]);
    }
}

/// A tagged line does not dissolve into the untagged drawing of the plane
/// it lands clear of.
#[test]
fn a_tagged_line_keeps_its_tag_beside_untagged_drawing() {
    let (doc, ids) = tagged_lines(&[(0.0, &["a"])]);
    let item = copy_sketches(&doc, &ids);
    let (mut other, own) = tagged_lines(&[(5.0, &[])]);
    paste_at(&mut other, &item, 0.0);
    assert!(other.sketch_tags(own[0]).is_empty());
    assert_eq!(points(&other, own[0]).len(), 2);
    assert_eq!(lines_and_tags(&other).len(), 2);
}

#[test]
fn undo_and_redo_of_a_tagged_paste() {
    let (doc, ids) = tagged_lines(&[(0.0, &["a"]), (1.0, &["b"])]);
    let item = copy_sketches(&doc, &ids);
    let (mut other, _) = tagged_lines(&[(5.0, &[])]);
    let was = lines_and_tags(&other);
    let was_hash = other.state_hash();
    let paths = |d: &Document| d.tag_meta().map(|(p, _)| p.to_vec()).collect::<Vec<_>>();
    paste_at(&mut other, &item, 0.0);
    let pasted = lines_and_tags(&other);
    let pasted_hash = other.state_hash();
    assert_eq!(pasted.len(), 3, "{pasted:?}");
    assert_eq!(paths(&other), vec![tag("a"), tag("b")]);

    other.undo().expect("undo");
    assert_eq!(lines_and_tags(&other), was);
    assert_eq!(other.state_hash(), was_hash);
    assert!(paths(&other).is_empty());

    other.redo().expect("redo");
    assert_eq!(lines_and_tags(&other), pasted);
    assert_eq!(other.state_hash(), pasted_hash);
    assert_eq!(paths(&other), vec![tag("a"), tag("b")]);
}

/// Untagged lines paste as before: one carried sketch per plane, drawn into
/// the plane's own sketch.
#[test]
fn untagged_lines_paste_into_the_planes_sketch() {
    let (mut doc, ids) = tagged_lines(&[(0.0, &[]), (1.0, &[])]);
    let item = copy_sketches(&doc, &ids);
    assert_eq!(item.carried_drawing().len(), 1);
    let before = doc.visible_sketch_ids();
    paste_at(&mut doc, &item, 10.0);
    assert_eq!(doc.visible_sketch_ids(), before);
}

/// Selected lines are copied by their plane's listing keys, which gathers
/// several sketches' lines at once: each keeps its own tags.
#[test]
fn lines_copied_by_plane_keys_keep_their_own_tags() {
    let (doc, _) = tagged_lines(&[(0.0, &["a"]), (1.0, &["b"]), (2.0, &[])]);
    let objects = doc.draft_participants(ground(), None);
    let keys: Vec<u64> = doc
        .plane_units(ground(), None, &objects)
        .expect("listing")
        .units
        .iter()
        .flat_map(|u| u.edges.iter().map(|e| e.key))
        .collect();
    let drawing = [DrawnSource::PlaneKeys {
        plane: ground(),
        frame: None,
        objects,
        keys,
    }];
    let item = doc
        .extract_clipboard_item_with_drawing(&[], &drawing, "w")
        .expect("copy");
    let mut other = Document::new();
    paste_at(&mut other, &item, 0.0);
    let mut tags: Vec<_> = lines_and_tags(&other).into_iter().map(|(_, t)| t).collect();
    tags.sort();
    assert_eq!(tags, vec![vec![], vec![tag("a")], vec![tag("b")]]);
}

/// Onto a solid's face that already has untagged drawing, a tagged line keeps
/// its tag and stays the solid's drawing.
#[test]
fn a_tagged_line_pasted_onto_a_drawn_face_keeps_its_tag() {
    let (source, ids) = tagged_lines(&[(0.0, &["a"])]);
    let item = copy_sketches(&source, &ids);
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    let c = [(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)];
    for i in 0..4 {
        let (a, b) = (c[i], c[(i + 1) % 4]);
        doc.sketch_mut(s)
            .expect("live")
            .add_segment(Point3::new(a.0, a.1, 0.0), Point3::new(b.0, b.1, 0.0))
            .expect("segment");
    }
    let region = doc.extrudable_regions(s).expect("live")[0];
    let solid = doc.extrude_region(s, region, 1.0).expect("extrude").0;
    let top = Plane::from_point_normal(Point3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0))
        .expect("plane");
    doc.draft(top, None, &[solid], "Line", |w| {
        w.add_segment(Point3::new(1.0, 1.0, 1.0), Point3::new(1.0, 2.0, 1.0))
            .map(|_| ())
    })
    .expect("draw");

    doc.insert_document(
        &item,
        &InsertOptions {
            pose: Transform::translation(Vec3::new(3.0, 2.0, 1.0)),
            provenance: None,
            origin: Some("w".to_string()),
            drawing: DrawingInsert::Draw,
            hidden_objects: Default::default(),
        },
    )
    .expect("paste");

    let owned = doc.object_owned_sketches(solid);
    assert_eq!(owned.len(), 2, "{owned:?}");
    let mut tags: Vec<_> = owned.iter().map(|&s| doc.sketch_tags(s).to_vec()).collect();
    tags.sort();
    assert_eq!(tags, vec![vec![], vec![tag("a")]]);
}
