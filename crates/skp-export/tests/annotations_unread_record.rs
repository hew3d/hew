//! A dimension or text the file keeps in a component definition that is
//! placed more than once is not shown by the document (the importer reads
//! a record in a definition only when exactly one placement reaches it).
//! The saved file keeps the record untouched. Deleting a placement leaves
//! the definition placed once, so the reopened file shows the record as
//! SketchUp does: exactly that record, once.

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

fn cube(doc: &mut Document, x: f64) -> NodeId {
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
    NodeId::Object(*doc.live_object_ids().last().unwrap())
}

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

/// Root of the failure seen in the corpus run (genuine_annotations_2025,
/// S_L_B_19, caisson_I3D, Pessure_Gauge_2, and by the same count porter_wheel
/// and assembly_110227h): a definition with a record, placed twice, one
/// placement deleted.
#[test]
fn deleting_a_placement_shows_the_kept_record_on_reopen() {
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let mut d = Document::new();
        let a = cube(&mut d, 0.0);
        let (_, inst, _) = d.make_component(&[a]).unwrap();
        d.duplicate_node(
            NodeId::Instance(inst),
            &kernel::Transform::translation(Vec3::new(0.0, 5.0, 0.0)),
            kernel::LinkPolicy::Linked,
        )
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
        let (mut doc, src) = open(&write_model(&m, target));
        assert_eq!(
            doc.annotation_ids().len(),
            0,
            "{target:?}: a record in a twice-placed definition is not shown"
        );
        let placements: Vec<NodeId> = doc
            .top_level_nodes()
            .into_iter()
            .filter(|n| matches!(n, NodeId::Instance(_)))
            .collect();
        assert_eq!(placements.len(), 2);
        doc.delete_node(placements[1]).unwrap();
        assert_eq!(doc.annotation_ids().len(), 0);

        let saved = save(&doc, target, env(), Some(&src)).unwrap();
        let (back, _) = open(&saved.export.bytes);
        let ids = back.annotation_ids();
        assert_eq!(ids.len(), 1, "{target:?}: the record shows once");
        match back.annotation(ids[0]).unwrap() {
            kernel::Annotation::LinearDimension { a, b, .. } => {
                // The span is the record's, 0.5 m.
                assert!(((b.point - a.point).length() - 0.5).abs() < 1e-6);
            }
            other => panic!("{target:?}: not the dimension: {other:?}"),
        }
    }
}
