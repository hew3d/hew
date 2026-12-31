//! Annotations: what a save back does with a SketchUp text or
//! dimension that lives inside a component's definition when the person
//! adds a placement, moves a placement the record is anchored through, or
//! the record carries a dictionary. The document is the truth: the
//! reopened file shows what Hew showed, once, where Hew showed it.

use kernel::{Document, NodeId, Point3, Vec3};
use skp_export::{SkpSource, Target, WriteEnv, save};
use skpwright::{Attributes, Dictionary, Model, Owner, Value};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

fn open(bytes: &[u8]) -> (Document, SkpSource) {
    let out = skp_import::import(bytes).unwrap();
    let provenance = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &provenance, &report);
    (doc, src)
}

fn cube(doc: &mut Document, x: f64, name: &str) -> NodeId {
    use kernel::Plane;
    let s =
        doc.add_sketch(Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap());
    let c = [(x, 0.0), (x + 1.0, 0.0), (x + 1.0, 1.0), (x, 1.0)];
    doc.begin_sketch_gesture(s).unwrap();
    for i in 0..4 {
        let (a, b) = (c[i], c[(i + 1) % 4]);
        doc.sketch_mut(s)
            .unwrap()
            .add_segment(Point3::new(a.0, a.1, 0.0), Point3::new(b.0, b.1, 0.0))
            .unwrap();
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, 1.0).unwrap();
    let o = *doc.live_object_ids().last().unwrap();
    doc.set_node_name(NodeId::Object(o), Some(name.into()))
        .unwrap();
    NodeId::Object(o)
}

fn text_points(doc: &Document) -> Vec<Point3> {
    doc.annotation_ids()
        .into_iter()
        .filter_map(|a| match doc.annotation(a) {
            Some(kernel::Annotation::LeaderText { anchor, .. }) => Some(anchor.point),
            _ => None,
        })
        .collect()
}

const TARGETS: [Target; 2] = [
    Target::Release(skpwright::Release::R2017),
    Target::ByContent,
];

fn write_model(m: &Model, target: Target) -> Vec<u8> {
    match target {
        Target::Release(r) if r.container() == skpwright::Container::Stream => {
            skpwright::StreamDocument::from_model_with(m, r, env())
                .unwrap()
                .write()
        }
        _ => skpwright::Document::from_model_with(m, env())
            .unwrap()
            .write()
            .unwrap(),
    }
}

fn text_dim_ends(doc: &Document) -> Vec<(Point3, Point3)> {
    doc.annotation_ids()
        .into_iter()
        .filter_map(|a| match doc.annotation(a) {
            Some(kernel::Annotation::LinearDimension { a, b, .. }) => Some((a.point, b.point)),
            _ => None,
        })
        .collect()
}

/// One component placement "G" (cube A) plus a second Object, saved, then
/// the file's component definition given a text (and, when `with_dim`, a
/// dimension) and, when `dict`, an attribute dictionary "X" on the text.
fn open_with(target: Target, with_dim: bool, dict: bool) -> (Document, SkpSource) {
    let mut d = Document::new();
    let a = cube(&mut d, 0.0, "A");
    cube(&mut d, 4.0, "B");
    let (_, inst, _) = d.make_component(&[a]).unwrap();
    d.set_node_name(NodeId::Instance(inst), Some("G".into()))
        .unwrap();
    let bytes = save(&d, target, env(), None).unwrap().export.bytes;
    let mut m = Model::parse(&bytes).unwrap();
    let def = m
        .definitions
        .iter()
        .find(|x| x.kind == skpwright::DefinitionKind::Component)
        .unwrap()
        .map_index;
    m.texts = vec![skpwright::Text {
        def_index: def,
        content: "label".into(),
        anchor: skpwright::Anchor {
            kind: 1,
            point_m: [0.3, 0.0, 0.0],
            ..Default::default()
        },
        leader: skpwright::Leader::Pushpin,
        leader_offset: [0.0, 0.1, 0.1],
        ..Default::default()
    }];
    if with_dim {
        let at = |x: f64| skpwright::Anchor {
            kind: 1,
            point_m: [x, 0.0, 0.0],
            ..Default::default()
        };
        m.dimensions = vec![skpwright::Dimension {
            def_index: def,
            start: at(0.1),
            end: at(0.6),
            normal: [0.0, 0.0, 1.0],
            x_axis: [1.0, 0.0, 0.0],
            offset_m: 0.2,
            variant: 1,
            ..Default::default()
        }];
    }
    if dict {
        m.dictionaries.push(Attributes {
            owner: Owner::Text(0),
            dictionaries: vec![Dictionary {
                name: "X".into(),
                entries: vec![("k".into(), Value::Text("v".into()))],
                flag: 0,
                children: Vec::new(),
            }],
        });
    }
    open(&write_model(&m, target))
}

fn placement(doc: &Document) -> kernel::InstanceId {
    doc.top_level_nodes()
        .into_iter()
        .find_map(|n| match n {
            NodeId::Instance(i) => Some(i),
            _ => None,
        })
        .unwrap()
}

fn notes_ok(saved: &skp_export::Saved) {
    assert!(
        saved
            .export
            .writer_notes
            .iter()
            .all(|n| !n.contains("left out")),
        "{:?}",
        saved.export.writer_notes
    );
}

// ---- (1) an extra placement the importer does not read as a placement ----

/// C placed once and shown holds a text and a dimension. In Hew
/// the person copies the placement and hides the copy. The file's record in
/// C must not stay there: C now has two placements and the importer reads
/// no record from such a definition.
#[test]
fn a_hidden_copy_of_a_component_keeps_its_annotations_on_reopen() {
    for target in TARGETS {
        let (mut doc, src) = open_with(target, true, false);
        let want = doc.annotation_ids().len();
        assert_eq!(want, 2, "{target:?}: the text and the dimension open");
        let i = placement(&doc);
        let (copy, _) = doc
            .duplicate_node(
                NodeId::Instance(i),
                &kernel::Transform::translation(Vec3::new(0.0, 5.0, 0.0)),
                kernel::LinkPolicy::Linked,
            )
            .unwrap();
        doc.set_node_user_hidden(copy, true);
        assert_eq!(
            doc.annotation_ids().len(),
            want,
            "{target:?}: Hew keeps both"
        );

        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let (back, _) = open(&saved.export.bytes);
        assert_eq!(
            back.annotation_ids().len(),
            want,
            "{target:?}: the reopened file shows the document's annotations"
        );
    }
}

/// A new instance of C placed inside a hidden group.
#[test]
fn an_instance_in_a_hidden_group_keeps_the_annotations_on_reopen() {
    for target in TARGETS {
        let (mut doc, src) = open_with(target, true, false);
        let want = doc.annotation_ids().len();
        assert_eq!(want, 2, "{target:?}");
        let i = placement(&doc);
        let comp = doc.instance_def(i).expect("component of the placement");
        let (extra, _) = doc
            .place_instance(
                comp,
                kernel::Transform::translation(Vec3::new(0.0, 5.0, 0.0)),
            )
            .unwrap();
        let (g, _) = doc.group_nodes(&[NodeId::Instance(extra)]).unwrap();
        doc.set_node_user_hidden(NodeId::Group(g), true);
        assert_eq!(
            doc.annotation_ids().len(),
            want,
            "{target:?}: Hew keeps both"
        );

        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let (back, _) = open(&saved.export.bytes);
        assert_eq!(
            back.annotation_ids().len(),
            want,
            "{target:?}: the reopened file shows the document's annotations"
        );
    }
}

// ---- (2) an anchored record riding a moved placement --------------------

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("../skp-import/tests/fixtures")
        .join(name),
    )
    .unwrap()
}

/// The dim-second-instance.skp file holds a dimension
/// anchored into placement 4809 of a component with two placements.
/// Moving that placement without making it unique leaves the document's
/// dimension where it was (its anchors are free); the saved file must
/// show it there too, not carried with the placement.
#[test]
fn a_dimension_anchored_through_a_moved_placement_stays_where_the_document_has_it() {
    let target = Target::Release(skpwright::Release::R2017);
    let bytes = fixture("dim-second-instance.skp");
    let (mut doc, src) = open(&bytes);
    let before = text_dim_ends(&doc);
    assert_eq!(before.len(), 1, "the dimension opens");
    let second = doc
        .instance_ids()
        .into_iter()
        .find(|&i| {
            doc.sid_of(&kernel::EntityRef::Instance(i))
                .and_then(|s| src.nodes.get(&s))
                .is_some_and(|n| n.origin == skp_import::Origin::Instance { pid: 4809 })
        })
        .expect("the second placement");
    doc.transform_instance(
        second,
        &kernel::Transform::translation(Vec3::new(0.0, 0.0, 0.5)),
    )
    .unwrap();
    assert_eq!(text_dim_ends(&doc), before, "Hew leaves the dimension");

    let saved = save(&doc, target, env(), Some(&src)).unwrap();
    notes_ok(&saved);
    let (back, _) = open(&saved.export.bytes);
    let got = text_dim_ends(&back);
    assert_eq!(got.len(), 1, "shows once");
    assert!(
        got[0].0.approx_eq(before[0].0, 1e-5) && got[0].1.approx_eq(before[0].1, 1e-5),
        "the reopened dimension is at {:?}, the document's was {:?}",
        got[0],
        before[0]
    );
}

// ---- (3) a dropped record's dictionaries ---------------------------------

fn text_dict_names(bytes: &[u8]) -> Vec<(bool, Vec<String>)> {
    let m = Model::parse(bytes).unwrap();
    (0..m.texts.len())
        .map(|i| {
            let names = m
                .dictionaries
                .iter()
                .filter(|a| a.owner == Owner::Text(i))
                .flat_map(|a| a.dictionaries.iter().map(|d| d.name.clone()))
                .collect();
            (m.texts[i].def_index.is_none(), names)
        })
        .collect()
}

/// A text in C carrying a dictionary "X". Moving C drops the
/// record to the model level; the model-level text keeps "X".
#[test]
fn a_texts_dictionary_survives_when_its_component_moves() {
    for target in TARGETS {
        let (mut doc, src) = open_with(target, false, true);
        let i = placement(&doc);
        doc.transform_instance(i, &kernel::Transform::translation(Vec3::new(3.0, 0.0, 0.0)))
            .unwrap();
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let texts = text_dict_names(&saved.export.bytes);
        assert_eq!(texts.len(), 1, "{target:?}: one text");
        assert!(texts[0].0, "{target:?}: it is written at the model level");
        assert!(
            texts[0].1.iter().any(|n| n == "X"),
            "{target:?}: the text's dictionaries are {:?}",
            texts[0].1
        );
    }
}

// ---- (4) guards that must pass before the fix -----------------------------------

/// A record kept in an unmoved definition keeps its dictionary.
#[test]
fn a_texts_dictionary_survives_an_unmoved_save() {
    for target in TARGETS {
        let (doc, src) = open_with(target, false, true);
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let texts = text_dict_names(&saved.export.bytes);
        assert_eq!(texts.len(), 1, "{target:?}");
        assert!(!texts[0].0, "{target:?}: the text stays in its definition");
        assert!(
            texts[0].1.iter().any(|n| n == "X"),
            "{target:?}: {:?}",
            texts[0].1
        );
    }
}

/// Two saves in a row: the second save, from the first save's file, shows
/// the same annotations at the same places, for a moved placement and for
/// an unmoved one.
#[test]
fn two_saves_in_a_row_show_the_same_annotations() {
    for target in TARGETS {
        for moved in [false, true] {
            let (mut doc, src) = open_with(target, true, false);
            let before_texts = text_points(&doc);
            let before_dims = text_dim_ends(&doc);
            if moved {
                let i = placement(&doc);
                doc.transform_instance(
                    i,
                    &kernel::Transform::translation(Vec3::new(3.0, 0.0, 0.0)),
                )
                .unwrap();
            }
            let first = save(&doc, target, env(), Some(&src)).unwrap();
            let (doc2, src2) = open(&first.export.bytes);
            let second = save(&doc2, target, env(), Some(&src2)).unwrap();
            let (back, _) = open(&second.export.bytes);
            let (t, d) = (text_points(&back), text_dim_ends(&back));
            assert_eq!(t.len(), 1, "{target:?} moved={moved}: texts");
            assert_eq!(d.len(), 1, "{target:?} moved={moved}: dimensions");
            assert!(
                t[0].approx_eq(before_texts[0], 1e-5),
                "{target:?} moved={moved}"
            );
            assert!(
                d[0].0.approx_eq(before_dims[0].0, 1e-5)
                    && d[0].1.approx_eq(before_dims[0].1, 1e-5),
                "{target:?} moved={moved}"
            );
        }
    }
}
