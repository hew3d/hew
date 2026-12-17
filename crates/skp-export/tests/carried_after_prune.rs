// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no document a user keeps is built here).
#![allow(clippy::disallowed_methods)]

//! A placement the document never read in is carried by a save back with
//! its dictionaries, which wait on its list and position until the model's
//! dictionaries are put together. A group deleted in Hew has its
//! definition and list pruned before that, and every list after it moves
//! down one: the carried placement's dictionaries must follow its list,
//! not stay on the index the list had before the prune.

use kernel::*;
use skp_export::{SkpSource, Target, WriteEnv, save};
use skpwright::{Attributes, Dictionary, Model, Owner, Value};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

fn open(bytes: &[u8]) -> (Document, SkpSource) {
    let out = skp_import::import(bytes).unwrap();
    let prov = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &prov, &report);
    (doc, src)
}

fn write26(m: &Model) -> Vec<u8> {
    skpwright::Document::from_model_with(
        m,
        skpwright::WriteEnv {
            unix_time: 1_800_000_000,
            seed: 3,
        },
    )
    .unwrap()
    .write()
    .unwrap()
}

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn box_at(name: &str, x0: f64) -> MeshRecipe {
    let x1 = x0 + 1.0;
    MeshRecipe {
        name: name.to_string(),
        positions: vec![
            p(x0, 0., 0.),
            p(x1, 0., 0.),
            p(x1, 1., 0.),
            p(x0, 1., 0.),
            p(x0, 0., 1.),
            p(x1, 0., 1.),
            p(x1, 1., 1.),
            p(x0, 1., 1.),
        ],
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![NO_MATERIAL; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

fn group(name: &str, children: Vec<ImportNode>) -> ImportNode {
    ImportNode::Group {
        name: name.into(),
        children,
        tags: Vec::new(),
        hidden: false,
        locked: false,
        key: None,
    }
}

fn import_scene(roots: Vec<ImportNode>) -> ImportScene {
    ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots,
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    }
}

fn plug() -> Dictionary {
    Dictionary {
        name: "plug".into(),
        entries: vec![("good".into(), Value::Int(7))],
        flag: 0,
        children: Vec::new(),
    }
}

/// The run of the definition named `name`.
fn run_of(m: &Model, name: &str) -> usize {
    let map = m
        .definitions
        .iter()
        .find(|d| d.name == name)
        .unwrap_or_else(|| panic!("no definition {name}"))
        .map_index
        .unwrap();
    m.geometry
        .iter()
        .position(|r| r.def_index == Some(map))
        .unwrap()
}

/// The (run, position) of every placement of definition `name`.
fn placements_of(m: &Model, name: &str) -> Vec<(usize, usize)> {
    let map = m
        .definitions
        .iter()
        .find(|d| d.name == name)
        .unwrap()
        .map_index
        .unwrap() as u32;
    let mut v = Vec::new();
    for (ri, r) in m.geometry.iter().enumerate() {
        for (pi, p) in r.placed.iter().enumerate() {
            if p.defref == map {
                v.push((ri, pi));
            }
        }
    }
    v
}

/// Which definition each `plug` dictionary on a placement is on.
fn plugged(m: &Model) -> Vec<String> {
    let mut v = Vec::new();
    for a in &m.dictionaries {
        if !a.dictionaries.iter().any(|d| d.name == "plug") {
            continue;
        }
        let Owner::Instance(ri, pi) = a.owner else {
            v.push(format!("{:?}", a.owner));
            continue;
        };
        let name = m
            .geometry
            .get(ri)
            .and_then(|r| r.placed.get(pi))
            .and_then(|p| {
                m.definitions
                    .iter()
                    .find(|d| d.map_index == Some(p.defref as usize))
            })
            .map(|d| d.name.clone())
            .unwrap_or_else(|| format!("missing Instance({ri}, {pi})"));
        v.push(name);
    }
    v.sort();
    v
}

/// Groups at the root: "Gone" (deleted in Hew), "Keep", and "Hollow",
/// whose list the file holds empty, so the document never reads its
/// placement in (the file is a foreign one, without Hew's `hew` record). Hollow's placement carries a `plug` dictionary. When
/// `nested` is set, Hollow sits inside "Holder" instead of at the root.
fn source(nested: bool) -> Vec<u8> {
    let hollow = group("Hollow", vec![ImportNode::Mesh(box_at("H", 10.))]);
    let mut roots = vec![
        group("Gone", vec![ImportNode::Mesh(box_at("G", 0.))]),
        group("Keep", vec![ImportNode::Mesh(box_at("K", 5.))]),
    ];
    if nested {
        roots.push(group(
            "Holder",
            vec![ImportNode::Mesh(box_at("O", 20.)), hollow],
        ));
    } else {
        roots.push(hollow);
    }
    let mut d = Document::new();
    d.ingest(import_scene(roots), Vec::new()).unwrap();
    let first = save(&d, Target::ByContent, env(), None).unwrap();
    let mut m = Model::parse(&first.export.bytes).unwrap();
    let h = run_of(&m, "Hollow");
    m.geometry[h].mesh = Default::default();
    m.geometry[h].placed.clear();
    // A foreign file: an empty group there is nothing the reader brings in.
    for a in &mut m.dictionaries {
        if a.owner == Owner::Model {
            a.dictionaries.retain(|d| d.name != "hew");
        }
    }
    let at = placements_of(&m, "Hollow");
    assert_eq!(at.len(), 1);
    m.dictionaries.push(Attributes {
        owner: Owner::Instance(at[0].0, at[0].1),
        dictionaries: vec![plug()],
    });
    let bytes = write26(&m);
    let m = Model::parse(&bytes).unwrap();
    assert_eq!(plugged(&m), vec!["Hollow".to_string()], "the input file");
    // The case needs Gone's list before the list the carried placement
    // sits in, so that list moves down when Gone's is pruned.
    let holder = if nested {
        run_of(&m, "Holder")
    } else {
        m.geometry
            .iter()
            .position(|r| r.def_index.is_none())
            .unwrap()
    };
    assert!(
        run_of(&m, "Gone") < holder,
        "Gone's list {} is not before the holding list {holder}",
        run_of(&m, "Gone")
    );
    bytes
}

fn named_group(doc: &Document, name: &str) -> GroupId {
    doc.group_ids()
        .into_iter()
        .find(|&g| doc.group_name(g) == Some(name))
        .unwrap_or_else(|| panic!("no group {name}"))
}

fn check(nested: bool, edit: impl Fn(&mut Document)) {
    let bytes = source(nested);
    let (mut doc, src) = open(&bytes);
    let gone = named_group(&doc, "Gone");
    doc.delete_node(NodeId::Group(gone)).unwrap();
    edit(&mut doc);
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    assert!(
        m.definitions.iter().all(|d| d.name != "Gone"),
        "the deleted group's definition is pruned"
    );
    assert_eq!(
        plugged(&m),
        vec!["Hollow".to_string()],
        "the carried placement's dictionary stays on it"
    );
}

#[test]
fn a_carried_root_placement_keeps_its_dictionary_when_a_group_before_the_root_is_pruned() {
    check(false, |_| {});
}

#[test]
fn a_carried_placement_in_a_rewritten_group_keeps_its_dictionary_when_an_earlier_group_is_pruned() {
    check(true, |doc| {
        // Move the box inside Holder so its list is rewritten (its
        // carried placement goes through the rewritten run's carry).
        let holder = named_group(doc, "Holder");
        let inside: Vec<ObjectId> = doc
            .group_members(holder)
            .unwrap()
            .into_iter()
            .filter_map(|n| match n {
                NodeId::Object(o) => Some(o),
                _ => None,
            })
            .collect();
        assert_eq!(inside.len(), 1);
        doc.transform_object(inside[0], &Transform::translation(Vec3::new(0., 0., 0.1)))
            .unwrap();
    });
}
