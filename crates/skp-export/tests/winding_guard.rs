//! A hollow solid's cavity is an inward closed Object. The document the
//! first open builds keeps it inward through a `.hew` save and load, and
//! through a `.skp` export that is read back and saved as `.hew` again: a
//! run Hew built is read with the orientation the file holds.
use std::collections::BTreeSet;

use kernel::Document;
use skp_export::{SkpSource, Target, WriteEnv, save};
use skpwright::{Mesh, MeshEdge, MeshFace, Release, StreamDocument};

fn open(bytes: &[u8]) -> (Document, SkpSource) {
    let out = skp_import::import(bytes).unwrap();
    let provenance = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &provenance, &report);
    (doc, src)
}

/// A cube from `lo` to `hi`, appended to the mesh; `outward` false winds
/// every face inward (a cavity).
fn cube(m: &mut Mesh, lo: f64, hi: f64, outward: bool) {
    let base = m.vertices.len() as u32;
    for z in [lo, hi] {
        for (x, y) in [(lo, lo), (hi, lo), (hi, hi), (lo, hi)] {
            m.vertices.push([x, y, z]);
        }
    }
    // Outward rings: bottom reversed, top, and four sides.
    let quads: [([u32; 4], [f64; 3]); 6] = [
        ([0, 3, 2, 1], [0., 0., -1.]),
        ([4, 5, 6, 7], [0., 0., 1.]),
        ([0, 1, 5, 4], [0., -1., 0.]),
        ([1, 2, 6, 5], [1., 0., 0.]),
        ([2, 3, 7, 6], [0., 1., 0.]),
        ([3, 0, 4, 7], [-1., 0., 0.]),
    ];
    let mut seen = BTreeSet::new();
    for (ring, n) in quads {
        let mut outer: Vec<u32> = ring.iter().map(|v| v + base).collect();
        let mut normal = n;
        if !outward {
            outer.reverse();
            normal = n.map(|c| -c);
        }
        for k in 0..4 {
            let (a, b) = (outer[k], outer[(k + 1) % 4]);
            if seen.insert((a.min(b), a.max(b))) {
                m.edges.push(MeshEdge {
                    v0: a,
                    v1: b,
                    ..Default::default()
                });
            }
        }
        m.faces.push(MeshFace {
            outer,
            normal,
            ..Default::default()
        });
    }
}

fn hollow_box_file() -> Vec<u8> {
    let path = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
    .join("../skp-import/tests/fixtures/box.skp");
    let mut m = skpwright::Model::parse(&std::fs::read(path).unwrap()).unwrap();
    let run = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    let mut mesh = Mesh::default();
    cube(&mut mesh, 0.0, 0.1, true);
    cube(&mut mesh, 0.03, 0.06, false);
    // Three triangles on one edge make the run non-manifold, so the open
    // splits it into pieces and judges each piece's enclosure.
    let t = mesh.vertices.len() as u32;
    mesh.vertices.extend([
        [1.0, 0.0, 0.0],
        [1.0, 0.0, 1.0],
        [1.0, 1.0, 0.0],
        [1.0, -1.0, 0.0],
        [2.0, 0.0, 0.5],
    ]);
    for far in [2, 3, 4] {
        let ring = vec![t, t + 1, t + far];
        for k in 0..3 {
            let (a, b) = (ring[k], ring[(k + 1) % 3]);
            if !mesh
                .edges
                .iter()
                .any(|e| (e.v0, e.v1) == (a, b) || (e.v0, e.v1) == (b, a))
            {
                mesh.edges.push(MeshEdge {
                    v0: a,
                    v1: b,
                    ..Default::default()
                });
            }
        }
        mesh.faces.push(MeshFace {
            outer: ring,
            normal: [0.0, 0.0, 1.0],
            ..Default::default()
        });
    }
    m.geometry[run].mesh = mesh;
    m.geometry[run].curves.clear();
    StreamDocument::from_model(&m, Release::R2017)
        .unwrap()
        .write()
}

/// Signed volume of every Object, smallest-magnitude first.
fn volumes(doc: &Document) -> Vec<f64> {
    let mut v: Vec<f64> = doc
        .top_level_nodes()
        .into_iter()
        .flat_map(|n| doc.leaf_objects_under(n))
        .filter_map(|id| doc.object(id))
        .map(|o| o.signed_volume())
        .collect();
    v.sort_by(|a, b| a.abs().total_cmp(&b.abs()));
    v
}

fn signs(v: &[f64]) -> Vec<bool> {
    v.iter().map(|x| *x > 0.0).collect()
}

fn through_hew(doc: &Document) -> Document {
    Document::load(&doc.save()).unwrap()
}

#[test]
fn a_built_documents_cavity_keeps_its_negative_volume_through_a_hew_save_and_load() {
    let (doc, _) = open(&hollow_box_file());
    let first = volumes(&doc);
    assert!(
        first.iter().any(|v| *v < 0.0),
        "the cavity piece is inward: {first:?}"
    );
    let reloaded = volumes(&through_hew(&doc));
    assert_eq!(
        signs(&first),
        signs(&reloaded),
        "signed volumes before {first:?}, after a .hew round trip {reloaded:?}"
    );
}

#[test]
fn a_reimported_cavity_keeps_its_negative_volume_through_a_hew_save_and_load() {
    let (doc, _) = open(&hollow_box_file());
    let first = volumes(&doc);
    let saved = save(
        &doc,
        Target::ByContent,
        WriteEnv {
            unix_time: 1_800_000_000,
            seed: 5,
        },
        None,
    )
    .unwrap();
    let (doc2, _) = open(&saved.export.bytes);
    let reloaded = volumes(&through_hew(&doc2));
    assert_eq!(
        signs(&first),
        signs(&reloaded),
        "signed volumes first import {first:?}, reimport then .hew {reloaded:?}"
    );
}
