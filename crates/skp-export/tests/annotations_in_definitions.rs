//! A SketchUp text kept inside a component's definition is shown by Hew as
//! the document's own, free of the component. Moving or deleting the only
//! placement in Hew must leave the saved file showing it where Hew does
//! (the document is the truth).

use kernel::{Document, NodeId, Point3, Vec3};
use skp_export::{SkpSource, Target, WriteEnv, save};
use skpwright::Model;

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

/// A file with one component placement "G" whose definition holds a text,
/// opened.
fn open_with_text(target: Target) -> (Document, SkpSource) {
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
    let bytes = match target {
        Target::Release(r) if r.container() == skpwright::Container::Stream => {
            skpwright::StreamDocument::from_model_with(&m, r, env())
                .unwrap()
                .write()
        }
        _ => skpwright::Document::from_model_with(&m, env())
            .unwrap()
            .write()
            .unwrap(),
    };
    open(&bytes)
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

#[test]
fn a_text_in_a_moved_components_definition_stays_where_hew_shows_it() {
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let (mut doc, src) = open_with_text(target);
        let before = text_points(&doc);
        assert_eq!(before.len(), 1, "{target:?}: the text opens");
        let i = placement(&doc);
        doc.transform_instance(i, &kernel::Transform::translation(Vec3::new(3.0, 0.0, 0.0)))
            .unwrap();
        assert_eq!(text_points(&doc), before, "{target:?}: the text stays");

        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let (back, _) = open(&saved.export.bytes);
        let got = text_points(&back);
        assert_eq!(got.len(), 1, "{target:?}: shows once");
        assert!(
            got[0].approx_eq(before[0], 1e-5),
            "{target:?}: the reopened text is at {:?}, the document's was {:?}",
            got[0],
            before[0]
        );
    }
}

#[test]
fn a_text_in_an_unmoved_components_definition_is_kept_as_the_files_own() {
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let (doc, src) = open_with_text(target);
        let before = text_points(&doc);
        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let (back, _) = open(&saved.export.bytes);
        let got = text_points(&back);
        assert_eq!(got.len(), 1, "{target:?}: shows once");
        assert!(got[0].approx_eq(before[0], 1e-5), "{target:?}");
        let m = Model::parse(&saved.export.bytes).unwrap();
        assert!(
            m.texts.iter().all(|t| t.def_index.is_some()),
            "{target:?}: the file's text stays in its definition"
        );
    }
}

#[test]
fn a_text_in_a_deleted_components_definition_is_still_saved() {
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let (mut doc, src) = open_with_text(target);
        let before = text_points(&doc);
        assert_eq!(before.len(), 1, "{target:?}: the text opens");
        let i = placement(&doc);
        doc.delete_node(NodeId::Instance(i)).unwrap();
        assert_eq!(text_points(&doc), before, "{target:?}: Hew keeps the text");

        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let (back, _) = open(&saved.export.bytes);
        let got = text_points(&back);
        assert_eq!(got.len(), 1, "{target:?}: the reopened file shows the text");
        assert!(got[0].approx_eq(before[0], 1e-5), "{target:?}");
    }
}
