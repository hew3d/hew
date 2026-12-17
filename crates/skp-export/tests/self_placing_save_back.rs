// Test-only, and outside the determinism-critical kernel scope: suppress
// the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! Saving back over a `.skp` whose group definition places itself (a
//! damaged or hostile file). The save must end at once, with the file's
//! content as it was where nothing was edited.

use kernel::{Document, NodeId, Point3, Vec3};
use skp_export::{SkpSource, Target, WriteEnv, save};
use skpwright::Model;

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

/// Open `bytes` as the app does.
fn open(bytes: &[u8]) -> (Document, SkpSource) {
    let out = skp_import::import(bytes).unwrap();
    let provenance = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &provenance, &report);
    (doc, src)
}

/// A named 1 m cube with its low corner at (x, 0, 0).
fn cube(doc: &mut Document, x: f64, name: &str) -> NodeId {
    let s = doc.add_sketch(
        kernel::Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap(),
    );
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

fn group(doc: &mut Document, members: &[NodeId], name: &str) -> NodeId {
    let (g, _) = doc.group_nodes(members).unwrap();
    doc.set_node_name(NodeId::Group(g), Some(name.into()))
        .unwrap();
    NodeId::Group(g)
}

/// Write `doc` fresh, then copy the placement of the group definition
/// named `copied` once more beside it, 400 in (10.16 m) along +y, as
/// SketchUp's Move+Copy of a group stores it: a second placement of the
/// same definition.
fn with_a_copy(doc: &Document, copied: &str) -> Vec<u8> {
    let bytes = skp_export::export(doc, Target::ByContent, env())
        .unwrap()
        .bytes;
    let mut m = Model::parse(&bytes).unwrap();
    m.dictionaries.clear();
    let def = m
        .definitions
        .iter()
        .find(|d| d.name == copied)
        .unwrap()
        .map_index
        .unwrap() as u32;
    let ri = m
        .geometry
        .iter()
        .position(|r| r.placed.iter().any(|p| p.defref == def))
        .unwrap();
    let mut p = m.geometry[ri]
        .placed
        .iter()
        .find(|p| p.defref == def)
        .unwrap()
        .clone();
    p.pid = 90000;
    p.guid = String::new();
    p.transform[10] += 400.0;
    m.geometry[ri].placed.push(p);
    skpwright::Document::from_model_with(&m, env())
        .unwrap()
        .write()
        .unwrap()
}

/// G { A, B } placed twice at the top level.
fn flat() -> Vec<u8> {
    let mut d = Document::new();
    let a = cube(&mut d, 0.0, "A");
    let b = cube(&mut d, 2.0, "B");
    group(&mut d, &[a, b], "G");
    with_a_copy(&d, "G")
}

/// `flat()` with `fan` more placements of group G inside G's own list.
fn self_placing(fan: usize) -> Vec<u8> {
    let bytes = flat();
    let mut m = Model::parse(&bytes).unwrap();
    let def = m
        .definitions
        .iter()
        .find(|d| d.name == "G")
        .unwrap()
        .map_index
        .unwrap();
    let run = m
        .geometry
        .iter_mut()
        .find(|r| r.def_index == Some(def))
        .unwrap();
    for k in 0..fan {
        let mut t = [0.0; 13];
        t[0] = 1.0;
        t[4] = 1.0;
        t[8] = 1.0;
        t[9] = 100.0 * (k as f64 + 1.0);
        t[12] = 1.0;
        run.placed.push(skpwright::PlacedInstance {
            pid: 5_000_000 + k as u32,
            defref: def as u32,
            transform: t,
            is_group: true,
            ..skpwright::PlacedInstance::default()
        });
    }
    skpwright::Document::from_model_with(&m, env())
        .unwrap()
        .write()
        .unwrap()
}

#[test]
fn a_group_placing_itself_twice_saves_back_at_once() {
    let (doc, src) = open(&self_placing(2));
    let (tx, rx) = std::sync::mpsc::channel();
    let doc = std::sync::Arc::new(doc);
    let d2 = doc.clone();
    std::thread::spawn(move || {
        let r = save(&d2, Target::ByContent, env(), Some(&src));
        let _ = tx.send(r.map(|s| s.export.bytes));
    });
    // The walk is linear: a second is plenty. (A walk that visits every
    // path never ends; the thread is left behind when the process exits.)
    let bytes = rx
        .recv_timeout(std::time::Duration::from_secs(20))
        .expect("the save did not end")
        .expect("the save is refused");
    let (back, _) = open(&bytes);
    assert_eq!(back.live_object_ids().len(), doc.live_object_ids().len());
    assert_eq!(back.top_level_nodes().len(), doc.top_level_nodes().len());
}

/// Every live Object's name and extent in mm, sorted.
fn extents(doc: &Document) -> Vec<(String, [i64; 6])> {
    let mut out: Vec<_> = doc
        .live_object_ids()
        .into_iter()
        .map(|o| {
            let mut e = [f64::MAX, f64::MAX, f64::MAX, f64::MIN, f64::MIN, f64::MIN];
            for (_, v) in doc.object(o).unwrap().vertices().iter() {
                let p = [v.position.x, v.position.y, v.position.z];
                for i in 0..3 {
                    e[i] = e[i].min(p[i]);
                    e[i + 3] = e[i + 3].max(p[i]);
                }
            }
            (
                doc.object_name(o).unwrap_or("").to_string(),
                e.map(|x| (x * 1000.0).round() as i64),
            )
        })
        .collect();
    out.sort();
    out
}

/// A placement's weight (`transform[12]`) scales it by `1 / w`. Saving
/// back over such a file with nothing edited puts every group where the
/// open put it.
#[test]
fn a_weighted_group_placement_saves_back_where_it_was() {
    let mut m = Model::parse(&flat()).unwrap();
    let def = m
        .definitions
        .iter()
        .find(|d| d.name == "G")
        .unwrap()
        .map_index
        .unwrap() as u32;
    for r in m.geometry.iter_mut() {
        for p in r.placed.iter_mut().filter(|p| p.defref == def) {
            p.transform[12] = 2.0;
        }
    }
    let bytes = skpwright::Document::from_model_with(&m, env())
        .unwrap()
        .write()
        .unwrap();
    let (doc, src) = open(&bytes);
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let (back, _) = open(&saved.export.bytes);
    assert_eq!(extents(&back), extents(&doc));
}
