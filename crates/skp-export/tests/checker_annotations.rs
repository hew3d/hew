//! What the sweep's `check` forgives about annotations: a dimension or text
//! the source file held in a component definition placed more than once is
//! not shown by the document (the importer reads a record in a definition
//! only when exactly one placement reaches it). It stays in the saved file,
//! and when an edit leaves its definition placed once, the reopened file
//! shows it. `check` accepts that annotation, and only that one: it must
//! match a record the source held unread, in the same definition, once per
//! such record. Any other extra annotation, and any doubled one, is still a
//! difference.
#![allow(clippy::disallowed_methods)]
use kernel::{Document, NodeId, Point3, Vec3};
use skp_export::{SkpSource, Target, WriteEnv, save};
use skpwright::Model;

mod common;

use common::sweep::{Want, check};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

const TARGETS: [Target; 2] = [
    Target::Release(skpwright::Release::R2017),
    Target::ByContent,
];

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

/// A file with a component `A` placed `copies` times and, apart, a component
/// `B` placed once; no annotations.
fn plain(target: Target, copies: usize) -> Vec<u8> {
    let mut d = Document::new();
    let a = cube(&mut d, 0.0);
    let (_, inst, _) = d.make_component(&[a]).unwrap();
    for k in 1..copies {
        d.duplicate_node(
            NodeId::Instance(inst),
            &kernel::Transform::translation(Vec3::new(0.0, 5.0 * k as f64, 0.0)),
            kernel::LinkPolicy::Linked,
        )
        .unwrap();
    }
    let b = cube(&mut d, 10.0);
    d.make_component(&[b]).unwrap();
    save(&d, target, env(), None).unwrap().export.bytes
}

/// The `map_index` of the component definitions of `m`: `A` (the one placed
/// `copies` times) and `B`.
fn defs(m: &Model, copies: usize) -> (usize, usize) {
    let comps: Vec<_> = m
        .definitions
        .iter()
        .filter(|x| x.kind == skpwright::DefinitionKind::Component)
        .collect();
    assert_eq!(comps.len(), 2);
    let placed = |name: &str| {
        m.instances
            .iter()
            .filter(|i| i.definition.as_deref() == Some(name))
            .count()
    };
    let a = comps.iter().find(|c| placed(&c.name) == copies).unwrap();
    let b = comps.iter().find(|c| c.name != a.name).unwrap();
    (a.map_index.unwrap(), b.map_index.unwrap())
}

fn dimension(def: usize) -> skpwright::Dimension {
    let at = |x: f64| skpwright::Anchor {
        kind: 1,
        point_m: [x, 0.0, 0.0],
        ..Default::default()
    };
    skpwright::Dimension {
        def_index: Some(def),
        start: at(0.1),
        end: at(0.6),
        normal: [0.0, 0.0, 1.0],
        x_axis: [1.0, 0.0, 0.0],
        offset_m: 0.2,
        variant: 1,
        ..Default::default()
    }
}

/// `plain(copies)` with one dimension in `A`.
fn with_record(target: Target, copies: usize) -> Vec<u8> {
    let mut m = Model::parse(&plain(target, copies)).unwrap();
    let (a, _) = defs(&m, copies);
    m.dimensions = vec![dimension(a)];
    write_model(&m, target)
}

/// Opens `source`, deletes one placement of `A` (placed twice), and saves
/// back with the source. Returns the edited document and the saved bytes.
fn edit_and_save(source: &[u8], target: Target) -> (Document, Vec<u8>) {
    let (mut doc, src) = open(source);
    let instances: Vec<_> = doc
        .top_level_nodes()
        .into_iter()
        .filter_map(|n| match n {
            NodeId::Instance(i) => Some(i),
            _ => None,
        })
        .collect();
    let victim = instances
        .iter()
        .copied()
        .find(|i| {
            instances
                .iter()
                .any(|j| j != i && doc.instance_def(*j) == doc.instance_def(*i))
        })
        .unwrap();
    doc.delete_node(NodeId::Instance(victim)).unwrap();
    let saved = save(&doc, target, env(), Some(&src)).unwrap();
    (doc, saved.export.bytes)
}

fn problems(want: &Want, bytes: &[u8], target: Target) -> Vec<String> {
    let mut out = Vec::new();
    check("annotations", bytes, target, want, &mut out);
    out
}

fn annotation_problem(p: &[String]) -> bool {
    p.iter().any(|l| l.contains("annotations differs"))
}

#[test]
fn a_record_the_source_held_unread_may_appear_once_its_component_is_placed_once() {
    for target in TARGETS {
        let source = with_record(target, 2);
        let (doc, saved) = edit_and_save(&source, target);
        assert_eq!(doc.annotation_ids().len(), 0);
        let want = Want::of(&doc).with_unread(&source);
        let p = problems(&want, &saved, target);
        assert!(p.is_empty(), "{target:?}: {p:?}");
    }
}

#[test]
fn without_the_source_the_same_extra_annotation_is_a_difference() {
    for target in TARGETS {
        let source = with_record(target, 2);
        let (doc, saved) = edit_and_save(&source, target);
        let p = problems(&Want::of(&doc), &saved, target);
        assert!(annotation_problem(&p), "{target:?}: {p:?}");
    }
}

#[test]
fn an_invented_annotation_is_a_difference() {
    for target in TARGETS {
        let source = plain(target, 1);
        let (doc, _) = open(&source);
        let mut m = Model::parse(&source).unwrap();
        let (a, _) = defs(&m, 1);
        m.dimensions = vec![dimension(a)];
        let want = Want::of(&doc).with_unread(&source);
        let p = problems(&want, &write_model(&m, target), target);
        assert!(annotation_problem(&p), "{target:?}: {p:?}");
    }
}

#[test]
fn a_doubled_unread_record_is_a_difference() {
    for target in TARGETS {
        let source = with_record(target, 2);
        let (doc, saved) = edit_and_save(&source, target);
        let mut m = Model::parse(&saved).unwrap();
        let again = m.dimensions[0].clone();
        m.dimensions.push(again);
        let want = Want::of(&doc).with_unread(&source);
        let p = problems(&want, &write_model(&m, target), target);
        assert!(annotation_problem(&p), "{target:?}: {p:?}");
    }
}

#[test]
fn a_doubled_record_the_source_showed_is_a_difference() {
    for target in TARGETS {
        let source = with_record(target, 1);
        let (doc, _) = open(&source);
        assert_eq!(doc.annotation_ids().len(), 1);
        let mut m = Model::parse(&source).unwrap();
        let again = m.dimensions[0].clone();
        m.dimensions.push(again);
        let want = Want::of(&doc).with_unread(&source);
        let p = problems(&want, &write_model(&m, target), target);
        assert!(annotation_problem(&p), "{target:?}: {p:?}");
    }
}

#[test]
fn a_record_that_turns_up_in_another_component_is_a_difference() {
    for target in TARGETS {
        let source = with_record(target, 2);
        let (doc, saved) = edit_and_save(&source, target);
        let mut m = Model::parse(&saved).unwrap();
        let (_, b) = defs(&m, 1);
        m.dimensions[0].def_index = Some(b);
        let want = Want::of(&doc).with_unread(&source);
        let p = problems(&want, &write_model(&m, target), target);
        assert!(annotation_problem(&p), "{target:?}: {p:?}");
    }
}

/// The name of the component definition `map_index` of `m`.
fn def_name(m: &Model, map_index: usize) -> String {
    m.definitions
        .iter()
        .find(|d| d.map_index == Some(map_index))
        .unwrap()
        .name
        .clone()
}

#[test]
fn a_record_whose_component_is_still_placed_twice_is_not_forgiven() {
    // The condition, on the file itself: a record is forgiven only
    // while its definition has exactly one placement in the saved file.
    for target in TARGETS {
        let source = with_record(target, 2);
        let m = Model::parse(&source).unwrap();
        let (a, _) = defs(&m, 2);
        let name = def_name(&m, a);
        assert!(!common::sweep::placed_once(&m, &name), "{target:?}: twice");

        let (_, saved) = edit_and_save(&source, target);
        let m = Model::parse(&saved).unwrap();
        assert!(common::sweep::placed_once(&m, &name), "{target:?}: once");
    }
}

#[test]
fn an_unchanged_save_of_a_record_placed_twice_adds_nothing() {
    for target in TARGETS {
        let source = with_record(target, 2);
        let (doc, src) = open(&source);
        let saved = save(&doc, target, env(), Some(&src)).unwrap().export.bytes;
        let want = Want::of(&doc).with_unread(&source);
        let p = problems(&want, &saved, target);
        assert!(p.is_empty(), "{target:?}: {p:?}");
    }
}

/// `with_record(copies)` where the one record also carries Hew's own
/// `annotation` entry, as a record Hew wrote does.
fn with_hew_record(target: Target, copies: usize) -> Vec<u8> {
    let mut m = Model::parse(&with_record(target, copies)).unwrap();
    m.dictionaries.push(skpwright::Attributes {
        owner: skpwright::Owner::Dimension(0),
        dictionaries: vec![skpwright::Dictionary {
            name: "hew".into(),
            entries: vec![("annotation".into(), skpwright::Value::Text("x".into()))],
            ..Default::default()
        }],
    });
    write_model(&m, target)
}

#[test]
fn a_copy_of_a_record_hew_wrote_is_a_difference() {
    // The source's record carries Hew's `annotation` entry, so the importer
    // reads it through Hew's own path and it is not an unread record. A
    // saved file that holds a record of the same content without the entry
    // reads as a SketchUp record; it must not be taken for one the source
    // held unread.
    for target in TARGETS {
        let source = with_hew_record(target, 2);
        let (doc, saved) = edit_and_save(&source, target);
        // The saved file holds the record again, but plain.
        let src_model = Model::parse(&source).unwrap();
        let (a, _) = defs(&src_model, 2);
        let name = def_name(&src_model, a);
        let mut m = Model::parse(&saved).unwrap();
        let at = m
            .definitions
            .iter()
            .find(|d| d.name == name)
            .and_then(|d| d.map_index)
            .unwrap();
        m.dimensions = vec![dimension(at)];
        m.dictionaries
            .retain(|a| !matches!(a.owner, skpwright::Owner::Dimension(_)));
        let want = Want::of(&doc).with_unread(&source);
        let p = problems(&want, &write_model(&m, target), target);
        assert!(annotation_problem(&p), "{target:?}: {p:?}");
    }
}

#[test]
fn a_record_the_source_held_unread_that_is_not_hews_own_is_still_forgiven() {
    // The same source without Hew's entry: the record is the SketchUp
    // kind, and its one reading after the edit is forgiven.
    for target in TARGETS {
        let source = with_record(target, 2);
        let (doc, saved) = edit_and_save(&source, target);
        let want = Want::of(&doc).with_unread(&source);
        let p = problems(&want, &saved, target);
        assert!(p.is_empty(), "{target:?}: {p:?}");
    }
}
