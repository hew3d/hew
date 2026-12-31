// Test-only: no document a user keeps is built here.
#![allow(clippy::disallowed_methods)]

//! Two save-back rules, each pinned by a file built to break it.
//!
//! An annotation anchored through a placement the document left where it
//! was keeps its anchor. The placement's pose is compared within a
//! tolerance: one written back from the document need not come back bit
//! for bit (a placement with a weight other than 1 reads as meters
//! divided by the weight, and no inch value need multiply back to that
//! exactly).
//!
//! Fresh pids of a save start past every pid the file holds, snaps and
//! procedure results included, so a new placement never takes one of
//! theirs.

use kernel::{Document, NodeId, Plane, Point3};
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

fn add_box(doc: &mut Document, x: f64) -> NodeId {
    let c = [
        Point3::new(x, 0.0, 0.0),
        Point3::new(x + 0.1, 0.0, 0.0),
        Point3::new(x + 0.1, 0.1, 0.0),
        Point3::new(x, 0.1, 0.0),
    ];
    let s = doc.add_sketch(Plane::from_polygon(&c[..3]).unwrap());
    for i in 0..4 {
        doc.sketch_mut(s)
            .unwrap()
            .add_segment(c[i], c[(i + 1) % 4])
            .unwrap();
    }
    let r = doc.extrudable_regions(s).unwrap()[0];
    NodeId::Object(doc.extrude_region(s, r, 0.1).unwrap().0)
}

/// `dim-second-instance.skp` with placement 4809 (which the dimension's
/// anchors run through) given weight 3, its pose unchanged up to a shift
/// of its translation picked so the rewrite does not come back bit for
/// bit. A box is added at the world level, so the save rewrites the world
/// list and the placement with it.
#[test]
fn a_dimension_through_an_unmoved_weighted_placement_keeps_its_anchor() {
    let bytes = fixture("dim-second-instance.skp");
    let mut m = Model::parse(&bytes).unwrap();
    let before = m.dimensions.clone();
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].start.path, vec![4809]);
    let mut found = false;
    for r in &mut m.geometry {
        for p in &mut r.placed {
            if p.pid == 4809 {
                let w = 3.0;
                let mut t = p.transform;
                t[9] += 0.37 * 5.0;
                t[10] += 0.11 * 5.0;
                for v in &mut t[..12] {
                    *v *= w;
                }
                t[12] = w;
                p.transform = t;
                found = true;
            }
        }
    }
    assert!(found);
    let file = skpwright::StreamDocument::from_model_with(
        &m,
        skpwright::Release::R2017,
        skpwright::WriteEnv {
            unix_time: env().unix_time,
            seed: env().seed,
        },
    )
    .unwrap()
    .write();
    let (mut doc, src) = open(&file);
    add_box(&mut doc, 5.0);
    let saved = save(
        &doc,
        Target::Release(skpwright::Release::R2017),
        env(),
        Some(&src),
    )
    .unwrap()
    .export
    .bytes;
    let back = Model::parse(&saved).unwrap();
    assert_eq!(back.dimensions.len(), 1, "the dimension is saved once");
    let d = &back.dimensions[0];
    assert!(
        !d.start.path.is_empty() && !d.end.path.is_empty(),
        "the dimension keeps its anchors through the unmoved placement: {:?} {:?}",
        d.start,
        d.end
    );
    assert_eq!(d.start.entity, before[0].start.entity);
    assert_eq!(d.end.entity, before[0].end.entity);
}

/// Far above any pid the box file holds.
const HIGH: u32 = 0x0100_0000;

/// Every placement pid of a model.
fn placement_pids(m: &Model) -> Vec<u32> {
    m.geometry
        .iter()
        .flat_map(|r| r.placed.iter().map(|p| p.pid))
        .collect()
}

/// A two-box file with `bend` applied to its model, opened, a third box
/// added, saved: the pids of the placements the save added.
fn new_placement_pids(bend: impl Fn(&mut Model)) -> Vec<u32> {
    let mut d = Document::new();
    add_box(&mut d, 0.0);
    add_box(&mut d, 1.5);
    let bytes = skp_export::export(&d, Target::ByContent, env())
        .unwrap()
        .bytes;
    let mut m = Model::parse(&bytes).unwrap();
    bend(&mut m);
    let file = m
        .to_archive_with(
            skpwright::ArchiveTarget::ByContent,
            skpwright::WriteEnv {
                unix_time: env().unix_time,
                seed: env().seed,
            },
        )
        .unwrap()
        .0;
    let had = placement_pids(&Model::parse(&file).unwrap());
    let (mut doc, src) = open(&file);
    add_box(&mut doc, 3.0);
    let saved = save(&doc, skp_export::target_of(&file), env(), Some(&src))
        .unwrap()
        .export
        .bytes;
    let back = Model::parse(&saved).unwrap();
    let added: Vec<u32> = placement_pids(&back)
        .into_iter()
        .filter(|p| !had.contains(p))
        .collect();
    assert!(!added.is_empty(), "the third box is a new placement");
    added
}

#[test]
fn a_new_placement_takes_a_pid_past_every_snap() {
    let added = new_placement_pids(|m| {
        m.features.snaps.push(skpwright::Snap {
            pid: HIGH,
            ..Default::default()
        });
    });
    assert!(
        added.iter().all(|&p| p > HIGH),
        "new pids {added:?} start past the snap's {HIGH}"
    );
}

#[test]
fn a_new_placement_takes_a_pid_past_every_procedure_result() {
    let added = new_placement_pids(|m| {
        assert!(m.definitions.len() >= 2, "each box has a definition");
        m.features.procedures.push(skpwright::Procedure {
            definition: 0,
            name: "Probe".into(),
            version: 1,
            flags: 0,
            parameters: String::new(),
            results: vec![skpwright::ProcedureResult {
                pid: HIGH,
                definition: 1,
                transform: [
                    1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0,
                ],
                is_group: true,
                material: 0,
                layer: 0,
                hidden: false,
                casts_shadows: true,
                receives_shadows: true,
                locked: false,
                guid: String::new(),
            }],
        });
    });
    assert!(
        added.iter().all(|&p| p > HIGH),
        "new pids {added:?} start past the procedure result's {HIGH}"
    );
}
