//! A SketchUp dimension or text kept inside a component's definition is
//! shown by Hew as the document's own, free of the component. Deleting the
//! only placement in Hew must not drop it from the saved file (the
//! document is the truth).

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

#[test]
fn a_dimension_and_text_in_a_deleted_components_definition_are_still_saved() {
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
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
        m.texts = vec![skpwright::Text {
            def_index: def,
            content: "label".into(),
            anchor: at(0.3),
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
        let (mut doc, src) = open(&bytes);
        let before = doc.annotation_ids().len();
        assert_eq!(before, 2, "{target:?}: the dimension and the text open");

        let i = doc
            .top_level_nodes()
            .into_iter()
            .find_map(|n| match n {
                NodeId::Instance(i) => Some(i),
                _ => None,
            })
            .unwrap();
        doc.delete_node(NodeId::Instance(i)).unwrap();
        assert_eq!(
            doc.annotation_ids().len(),
            before,
            "{target:?}: Hew keeps the annotations when the placement goes"
        );

        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let (back, _) = open(&saved.export.bytes);
        assert_eq!(
            back.annotation_ids().len(),
            before,
            "{target:?}: the reopened file shows the document's annotations"
        );
    }
}
