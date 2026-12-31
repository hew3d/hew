// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no document a user keeps is built here).
#![allow(clippy::disallowed_methods)]

//! What a save back over a `.skp` must not lose: state the document holds
//! that the rewritten records have no place for (a loose Object's name,
//! attributes and scene hiding), and state the file holds that the
//! document never read in (hidden loose edges, a scene's hidden Layer0, a
//! cut inside a component, dictionary values the import cannot decode).
//! A value a `.skp` cannot carry back to Hew is reported in the writer's
//! notes rather than dropped without a word.

use kernel::*;
use skp_export::{SkpSource, Target, WriteEnv, export, save, target_of};
use skpwright::{Attributes, Dictionary, MeshEdge, Model, Owner, Value};

// ── Helpers ───────────────────────────────────────────────────────────────

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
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

/// Open `bytes` as the app does.
fn open(bytes: &[u8]) -> (Document, SkpSource) {
    let out = skp_import::import(bytes).unwrap();
    let prov = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &prov, &report);
    (doc, src)
}

/// Rewrite an edited model as a 2026 file.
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

fn box_at(name: &str, x0: f64, tags: Vec<Vec<String>>) -> MeshRecipe {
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
        tags,
        extra: Default::default(),
    }
}

fn scene_hiding(tags: Vec<Vec<String>>) -> ImportSceneRecipe {
    ImportSceneRecipe {
        name: "S".into(),
        transition_s: None,
        delay_s: None,
        description: String::new(),
        camera: None,
        hidden_keys: None,
        hidden_tags: Some(tags),
        section: None,
        display: None,
        view_style: None,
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

/// A box tagged Roof, two placements of component "Part", and one scene
/// hiding Roof.
fn roof_and_parts() -> Document {
    let roof = vec!["Roof".to_string()];
    let inst = |x: f64| ImportNode::Instance {
        def: 0,
        pose: Transform::translation(Vec3::new(x, 0., 0.)),
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: None,
        material: None,
    };
    let mut s = import_scene(vec![
        ImportNode::Mesh(box_at("A", 0., vec![roof.clone()])),
        inst(10.),
        inst(20.),
    ]);
    s.defs = vec![DefRecipe::from_meshes(
        Some("Part".into()),
        vec![box_at("Part", 0., Vec::new())],
    )];
    s.tags = vec![ImportTag {
        path: roof.clone(),
        hidden: false,
    }];
    s.scenes = vec![scene_hiding(vec![roof])];
    let mut d = Document::new();
    d.ingest(s, Vec::new()).unwrap();
    d
}

// ── A loose Object's own state ────────────────────────────────────────────

/// The one top-level Object a file with only loose geometry opens as.
fn only_object(doc: &Document) -> ObjectId {
    let v = doc.live_object_ids();
    assert_eq!(v.len(), 1, "one Object");
    assert!(doc.node_parent(NodeId::Object(v[0])).is_none());
    v[0]
}

/// Save `doc` back over `bytes` and reopen what was written.
fn save_back_and_reopen(bytes: &[u8], doc: &Document, src: &SkpSource) -> Document {
    let saved = save(doc, target_of(bytes), env(), Some(src)).unwrap();
    open(&saved.export.bytes).0
}

#[test]
fn a_renamed_loose_object_keeps_its_name_through_a_save_back() {
    for f in ["back-material.skp", "box.skp"] {
        let bytes = fixture(f);
        let (mut doc, src) = open(&bytes);
        let o = only_object(&doc);
        doc.set_node_name(NodeId::Object(o), Some("Table top".into()))
            .unwrap();
        let back = save_back_and_reopen(&bytes, &doc, &src);
        assert_eq!(
            back.object_name(only_object(&back)),
            Some("Table top"),
            "{f}: the loose Object's new name"
        );
    }
}

#[test]
fn a_loose_objects_attributes_survive_a_save_back() {
    let bytes = fixture("box.skp");
    let (mut doc, src) = open(&bytes);
    let o = only_object(&doc);
    doc.attr_set(
        AttrTarget::Entity(EntityRef::Object(o)),
        "shop",
        "grain",
        AttrValue::Text("long".into()),
    )
    .unwrap();
    let back = save_back_and_reopen(&bytes, &doc, &src);
    let o = only_object(&back);
    let got = back
        .attr_get(&AttrTarget::Entity(EntityRef::Object(o)))
        .unwrap()
        .cloned();
    assert!(
        format!("{got:?}").contains("grain"),
        "the loose Object's attributes: {got:?}"
    );
}

#[test]
fn a_scene_hiding_an_unchanged_loose_object_keeps_it_hidden_through_a_save_back() {
    let bytes = fixture("box.skp");
    let (mut doc, src) = open(&bytes);
    let o = only_object(&doc);
    doc.set_node_user_hidden(NodeId::Object(o), true);
    doc.add_scene(Some("Hide".into()), SceneProps::ALL, None, None, None)
        .unwrap();
    doc.set_node_user_hidden(NodeId::Object(o), false);
    assert_eq!(
        doc.scenes()[0].hidden_nodes.as_ref().map(|n| n.len()),
        Some(1)
    );
    let back = save_back_and_reopen(&bytes, &doc, &src);
    assert_eq!(
        back.scenes()[0].hidden_nodes.as_ref().map(|n| n.len()),
        Some(1),
        "the scene no longer hides the loose Object"
    );
}

/// The same three edits written to a new file all come back: the loss is
/// the save back's alone.
#[test]
fn a_new_file_keeps_a_loose_objects_name_attributes_and_scene_hiding() {
    let bytes = fixture("box.skp");
    let (mut doc, _) = open(&bytes);
    let o = only_object(&doc);
    doc.set_node_name(NodeId::Object(o), Some("Table top".into()))
        .unwrap();
    doc.attr_set(
        AttrTarget::Entity(EntityRef::Object(o)),
        "shop",
        "grain",
        AttrValue::Text("long".into()),
    )
    .unwrap();
    doc.set_node_user_hidden(NodeId::Object(o), true);
    doc.add_scene(Some("Hide".into()), SceneProps::ALL, None, None, None)
        .unwrap();
    doc.set_node_user_hidden(NodeId::Object(o), false);
    let saved = save(&doc, target_of(&bytes), env(), None).unwrap();
    let (back, _) = open(&saved.export.bytes);
    let o = only_object(&back);
    assert_eq!(back.object_name(o), Some("Table top"));
    assert!(
        format!(
            "{:?}",
            back.attr_get(&AttrTarget::Entity(EntityRef::Object(o)))
        )
        .contains("grain")
    );
    assert_eq!(
        back.scenes()[0].hidden_nodes.as_ref().map(|n| n.len()),
        Some(1)
    );
}

// ── Hidden loose edges ────────────────────────────────────────────────────

const EA: [f64; 3] = [20.0, 20.0, 0.0];
const EB: [f64; 3] = [21.0, 20.0, 0.0];

/// SketchUp's `layers.skp` (loose boxes) with one hidden edge that bounds
/// no face added to its root list.
fn with_hidden_loose_edge() -> Vec<u8> {
    let mut m = Model::parse(&fixture("layers.skp")).unwrap();
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    let mesh = &mut m.geometry[root].mesh;
    let v = mesh.vertices.len() as u32;
    mesh.vertices.push(EA);
    mesh.vertices.push(EB);
    if !mesh.vertex_pids.is_empty() {
        mesh.vertex_pids.push(900_001);
        mesh.vertex_pids.push(900_002);
    }
    mesh.edges.push(MeshEdge {
        pid: 900_003,
        v0: v,
        v1: v + 1,
        hidden: true,
        ..MeshEdge::default()
    });
    write26(&m)
}

/// The hidden flag of every root edge from `EA` to `EB`.
fn hidden_edge_flags(bytes: &[u8]) -> Vec<bool> {
    let m = Model::parse(bytes).unwrap();
    let r = m.geometry.iter().find(|r| r.def_index.is_none()).unwrap();
    let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6);
    r.mesh
        .edges
        .iter()
        .filter(|e| {
            let (a, b) = (
                r.mesh.vertices[e.v0 as usize],
                r.mesh.vertices[e.v1 as usize],
            );
            (near(a, EA) && near(b, EB)) || (near(a, EB) && near(b, EA))
        })
        .map(|e| e.hidden)
        .collect()
}

#[test]
fn a_hidden_loose_edge_survives_a_save_back_that_rewrites_the_loose_geometry() {
    let bytes = with_hidden_loose_edge();
    assert_eq!(hidden_edge_flags(&bytes), [true], "input file");
    // Unchanged, the loose geometry is kept and the edge with it.
    let (doc, src) = open(&bytes);
    let kept = save(&doc, target_of(&bytes), env(), Some(&src)).unwrap();
    assert_eq!(hidden_edge_flags(&kept.export.bytes), [true], "unchanged");

    // New drawing at the root rewrites the loose geometry.
    let (mut doc, src) = open(&bytes);
    let s =
        doc.add_sketch(Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(p(30., 30., 0.), p(31., 30., 0.))
        .unwrap();
    doc.end_sketch_gesture(s).unwrap();
    let drawn = save(&doc, target_of(&bytes), env(), Some(&src)).unwrap();
    assert_eq!(
        hidden_edge_flags(&drawn.export.bytes),
        [true],
        "after drawing a new line"
    );

    // So does moving one of the loose solids.
    let (mut doc, src) = open(&bytes);
    let o = doc
        .top_level_nodes()
        .into_iter()
        .find_map(|n| match n {
            NodeId::Object(o) => Some(o),
            _ => None,
        })
        .unwrap();
    doc.transform_object(o, &Transform::translation(Vec3::new(0.0, 0.0, 1.0)))
        .unwrap();
    let moved = save(&doc, target_of(&bytes), env(), Some(&src)).unwrap();
    assert_eq!(
        hidden_edge_flags(&moved.export.bytes),
        [true],
        "after moving a loose solid"
    );
}

// ── A scene's hidden Layer0 ───────────────────────────────────────────────

/// Names of the layers the first scene hides.
fn scene_hidden_layer_names(bytes: &[u8]) -> Vec<String> {
    let m = Model::parse(bytes).unwrap();
    let mut v: Vec<String> = m.scenes[0]
        .hidden_layers
        .iter()
        .map(|&i| m.layers[i].name.clone())
        .collect();
    v.sort();
    v
}

#[test]
fn an_unchanged_save_keeps_a_scenes_hidden_layer0() {
    let roof = vec!["Roof".to_string()];
    let mut s = import_scene(vec![
        ImportNode::Mesh(box_at("Loose", 0., Vec::new())),
        ImportNode::Mesh(box_at("Top", 5., vec![roof.clone()])),
    ]);
    s.tags = vec![ImportTag {
        path: roof.clone(),
        hidden: false,
    }];
    s.scenes = vec![scene_hiding(vec![roof])];
    let mut d = Document::new();
    d.ingest(s, Vec::new()).unwrap();
    let first = export(&d, Target::ByContent, env()).unwrap();
    let mut m = Model::parse(&first.bytes).unwrap();
    assert!(!m.scenes[0].hidden_layers.contains(&0));
    m.scenes[0].hidden_layers.insert(0, 0);
    let bytes = write26(&m);
    assert_eq!(
        scene_hidden_layer_names(&bytes),
        ["Layer0", "Roof"],
        "input file"
    );

    let (doc, src) = open(&bytes);
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    assert_eq!(
        scene_hidden_layer_names(&saved.export.bytes),
        ["Layer0", "Roof"],
        "the scene's hidden layers after an unchanged save"
    );
}

// ── A cut inside a component ──────────────────────────────────────────────

#[test]
fn an_unchanged_save_keeps_a_scenes_cut_inside_its_component() {
    let d = roof_and_parts();
    let first = export(&d, Target::ByContent, env()).unwrap();
    let mut m = Model::parse(&first.bytes).unwrap();
    let di = m.definitions.iter().position(|x| x.name == "Part").unwrap();
    let map = m.definitions[di].map_index;
    let ri = m.geometry.iter().position(|r| r.def_index == map).unwrap();
    let pid = 900_000u32;
    m.geometry[ri].sections.push(skpwright::SectionPlane {
        pid,
        plane: [0.0, 0.0, 1.0, -20.0],
        ..Default::default()
    });
    m.geometry[ri].active_section = Some(pid);
    m.scenes[0].saved = skpwright::SceneProperties(
        m.scenes[0].saved.0 | skpwright::SceneProperties::ACTIVE_SECTION_PLANES,
    );
    m.scenes[0].active_section_planes = vec![pid];
    let bytes = write26(&m);
    let before = Model::parse(&bytes).unwrap();

    let (doc, src) = open(&bytes);
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let after = Model::parse(&saved.export.bytes).unwrap();
    let root_planes = |m: &Model| {
        m.geometry
            .iter()
            .find(|r| r.def_index.is_none())
            .unwrap()
            .sections
            .iter()
            .map(|s| s.pid)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        root_planes(&after),
        root_planes(&before),
        "an unchanged save added a model-wide section plane"
    );
    assert_eq!(
        after.scenes[0].active_section_planes, before.scenes[0].active_section_planes,
        "the scene's cut moved off its component"
    );
}

// ── Guide and sketch attributes ───────────────────────────────────────────

#[test]
fn guide_and_sketch_attributes_come_back_from_a_new_file_or_are_noted() {
    let mut d = roof_and_parts();
    let mut s = import_scene(Vec::new());
    s.guides = vec![ImportGuide::Line {
        origin: p(0., 0., 0.),
        direction: Vec3::new(1.0, 0.0, 0.0),
        span: GuideSpan {
            from: None,
            to: None,
        },
        dash: Default::default(),
        tags: Vec::new(),
    }];
    s.extra.sketches = vec![ImportSketch {
        plane: Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap(),
        def: None,
        group: None,
        segments: vec![[p(40., 0., 0.), p(41., 0., 0.)]],
        curves: Vec::new(),
        filled: Vec::new(),
        tags: Vec::new(),
        imported: false,
    }];
    d.ingest(s, Vec::new()).unwrap();
    let g = d.guide_ids()[0];
    let sk = d.sketch_ids()[0];
    d.attr_set(
        AttrTarget::Entity(EntityRef::Guide(g)),
        "plug",
        "k",
        AttrValue::Text("guide".into()),
    )
    .unwrap();
    d.attr_set(
        AttrTarget::Entity(EntityRef::Sketch(sk)),
        "plug",
        "k",
        AttrValue::Text("sketch".into()),
    )
    .unwrap();
    let first = export(&d, Target::ByContent, env()).unwrap();
    let (back, _) = open(&first.bytes);
    let guide_attrs: Vec<_> = back
        .guide_ids()
        .into_iter()
        .map(|g| {
            back.attr_get(&AttrTarget::Entity(EntityRef::Guide(g)))
                .unwrap()
                .cloned()
        })
        .collect();
    let sketch_attrs: Vec<_> = back
        .sketch_ids()
        .into_iter()
        .map(|s| {
            back.attr_get(&AttrTarget::Entity(EntityRef::Sketch(s)))
                .unwrap()
                .cloned()
        })
        .collect();
    let noted = |what: &str| {
        first
            .simplified
            .iter()
            .chain(first.writer_notes.iter())
            .any(|n| n.contains("attribute") && n.contains(what))
    };
    assert!(
        noted("guide") || guide_attrs.iter().any(Option::is_some),
        "a guide's attributes were lost without a note: {:?} {:?}",
        first.simplified,
        first.writer_notes
    );
    assert!(
        noted("drawing") || noted("sketch") || sketch_attrs.iter().any(Option::is_some),
        "a sketch's attributes were lost without a note: {:?} {:?}",
        first.simplified,
        first.writer_notes
    );
}

// ── Dictionary values the import cannot decode ────────────────────────────

/// A `plug` dictionary with a value Hew reads (`good`) and one it cannot
/// (`raw`, not a finite number).
fn plug() -> Dictionary {
    Dictionary {
        name: "plug".into(),
        entries: vec![
            ("good".into(), Value::Int(1)),
            ("raw".into(), Value::Double(f64::NAN)),
        ],
        flag: 0,
        children: Vec::new(),
    }
}

fn add_plug(m: &mut Model, owner: Owner) {
    match m.dictionaries.iter_mut().find(|a| a.owner == owner) {
        Some(a) => a.dictionaries.push(plug()),
        None => m.dictionaries.push(Attributes {
            owner,
            dictionaries: vec![plug()],
        }),
    }
}

/// Each owner kind holding a `plug` dictionary, with its entry names.
fn plug_entries(m: &Model) -> Vec<String> {
    let kind = |o: &Owner| match o {
        Owner::Instance(..) => "Instance".to_string(),
        other => format!("{other:?}"),
    };
    let mut v: Vec<String> = m
        .dictionaries
        .iter()
        .flat_map(|a| {
            a.dictionaries
                .iter()
                .filter(|d| d.name == "plug")
                .map(move |d| {
                    format!(
                        "{} {:?}",
                        kind(&a.owner),
                        d.entries.iter().map(|e| e.0.clone()).collect::<Vec<_>>()
                    )
                })
        })
        .collect();
    v.sort();
    v
}

/// `roof_and_parts` written, with `plug` on the model, both root
/// placements, the definition and a layer.
fn with_unread_values() -> Vec<u8> {
    let first = export(&roof_and_parts(), Target::ByContent, env()).unwrap();
    let mut m = Model::parse(&first.bytes).unwrap();
    let ri = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    let di = m.definitions.iter().position(|x| x.name == "Part").unwrap();
    for owner in [
        Owner::Instance(ri, 0),
        Owner::Instance(ri, 1),
        Owner::Definition(di),
        Owner::Model,
        Owner::Layer(1),
    ] {
        add_plug(&mut m, owner);
    }
    write26(&m)
}

#[test]
fn an_unchanged_save_keeps_undecoded_dictionary_values_on_every_owner() {
    let bytes = with_unread_values();
    let before = plug_entries(&Model::parse(&bytes).unwrap());
    assert_eq!(before.len(), 5, "input file: {before:#?}");
    assert!(before.iter().all(|s| s.contains("\"raw\"")), "{before:#?}");
    let (doc, src) = open(&bytes);
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let after = plug_entries(&Model::parse(&saved.export.bytes).unwrap());
    assert_eq!(after, before, "an unchanged save dropped undecoded values");
}

#[test]
fn a_rewritten_definition_keeps_its_undecoded_dictionary_values() {
    let bytes = with_unread_values();
    let (mut doc, src) = open(&bytes);
    // Move the box inside one placement of the component: its definition
    // is rewritten.
    let world = doc.instance_ids()[0];
    doc.open_explode_session(world).unwrap();
    let inside: Vec<ObjectId> = doc
        .session_direct_members()
        .unwrap()
        .into_iter()
        .filter_map(|n| match n {
            NodeId::Object(o) => Some(o),
            _ => None,
        })
        .collect();
    assert_eq!(inside.len(), 1);
    doc.transform_object(inside[0], &Transform::translation(Vec3::new(0.0, 0.0, 0.1)))
        .unwrap();
    doc.close_explode_session().unwrap();
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let m = Model::parse(&saved.export.bytes).unwrap();
    let def_plugs: Vec<String> = plug_entries(&m)
        .into_iter()
        .filter(|s| s.starts_with("Definition"))
        .collect();
    assert_eq!(
        def_plugs.len(),
        1,
        "the rewritten definition's plug: {:#?}",
        plug_entries(&m)
    );
    assert!(
        def_plugs[0].contains("\"raw\""),
        "the rewritten definition dropped an undecoded value: {def_plugs:?}"
    );
}

// ── What the fixes must not disturb ───────────────────────────────────────

/// `box.skp` with its first `hidden` loose faces hidden.
fn box_with_hidden_faces(hidden: usize) -> Vec<u8> {
    let mut m = Model::parse(&fixture("box.skp")).unwrap();
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    for f in m.geometry[root].mesh.faces.iter_mut().take(hidden) {
        f.hidden = true;
    }
    write26(&m)
}

/// How many faces of the whole file are hidden.
fn hidden_faces(bytes: &[u8]) -> usize {
    Model::parse(bytes)
        .unwrap()
        .geometry
        .iter()
        .flat_map(|r| r.mesh.faces.iter())
        .filter(|f| f.hidden)
        .count()
}

#[test]
fn a_loose_object_written_as_a_group_keeps_its_hidden_faces() {
    let bytes = box_with_hidden_faces(1);
    let (mut doc, src) = open(&bytes);
    let o = only_object(&doc);
    doc.set_node_name(NodeId::Object(o), Some("Table top".into()))
        .unwrap();
    let saved = save(&doc, target_of(&bytes), env(), Some(&src)).unwrap();
    assert_eq!(hidden_faces(&saved.export.bytes), 1);
}

#[test]
fn a_hidden_loose_object_shown_and_renamed_is_saved_shown() {
    let faces = Model::parse(&fixture("box.skp"))
        .unwrap()
        .geometry
        .iter()
        .map(|r| r.mesh.faces.len())
        .sum();
    let bytes = box_with_hidden_faces(faces);
    let (mut doc, src) = open(&bytes);
    let o = only_object(&doc);
    assert!(doc.node_user_hidden(NodeId::Object(o)), "opens hidden");
    doc.set_node_user_hidden(NodeId::Object(o), false);
    doc.set_node_name(NodeId::Object(o), Some("Table top".into()))
        .unwrap();
    let saved = save(&doc, target_of(&bytes), env(), Some(&src)).unwrap();
    assert_eq!(hidden_faces(&saved.export.bytes), 0);
    let (back, _) = open(&saved.export.bytes);
    assert!(!back.node_user_hidden(NodeId::Object(only_object(&back))));
}

#[test]
fn unchanged_loose_objects_are_left_loose() {
    for f in ["box.skp", "back-material.skp", "layers.skp"] {
        let bytes = fixture(f);
        let (doc, src) = open(&bytes);
        let saved = save(&doc, target_of(&bytes), env(), Some(&src)).unwrap();
        let root = |b: &[u8]| {
            let m = Model::parse(b).unwrap();
            let r = m.geometry.iter().find(|r| r.def_index.is_none()).unwrap();
            (r.mesh.faces.len(), r.placed.len())
        };
        assert_eq!(root(&saved.export.bytes), root(&bytes), "{f}");
    }
}

#[test]
fn a_carried_hidden_edge_stays_hidden_through_a_reopen_and_a_second_save() {
    let bytes = with_hidden_loose_edge();
    let (mut doc, src) = open(&bytes);
    let s =
        doc.add_sketch(Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(p(30., 30., 0.), p(31., 30., 0.))
        .unwrap();
    doc.end_sketch_gesture(s).unwrap();
    let first = save(&doc, target_of(&bytes), env(), Some(&src)).unwrap();
    // The next save of the same session.
    let again = save(&doc, target_of(&bytes), env(), Some(&first.source)).unwrap();
    assert_eq!(hidden_edge_flags(&again.export.bytes), [true]);
    // And of a session that reopened the file.
    let (doc, src) = open(&first.export.bytes);
    let segments: usize = doc
        .sketch_ids()
        .into_iter()
        .map(|s| doc.sketch(s).unwrap().edges().len())
        .sum();
    assert_eq!(segments, 1, "the hidden edge is not drawn in Hew");
    let reopened = save(&doc, target_of(&first.export.bytes), env(), Some(&src)).unwrap();
    assert_eq!(hidden_edge_flags(&reopened.export.bytes), [true]);
}

/// `roof_and_parts` with a cut inside the component, shown by the scene the
/// model was saved on.
fn saved_on_a_scene_with_a_component_cut() -> Vec<u8> {
    let mut d = roof_and_parts();
    d.set_camera_state(CameraState {
        projection: CameraProjection::Perspective,
        fov_deg: 35.0,
        parallel_height: 8.0,
        eye: p(10., -10., 10.),
        target: Point3::ORIGIN,
        up: Vec3::new(0.0, 0.0, 1.0),
        image_width: None,
        aspect_ratio: None,
    });
    let first = export(&d, Target::ByContent, env()).unwrap();
    let mut m = Model::parse(&first.bytes).unwrap();
    let di = m.definitions.iter().position(|x| x.name == "Part").unwrap();
    let map = m.definitions[di].map_index;
    let ri = m.geometry.iter().position(|r| r.def_index == map).unwrap();
    for (pid, z) in [(900_000u32, -20.0), (900_001, -10.0)] {
        m.geometry[ri].sections.push(skpwright::SectionPlane {
            pid,
            plane: [0.0, 0.0, 1.0, z],
            ..Default::default()
        });
    }
    m.scenes[0].saved = skpwright::SceneProperties(
        m.scenes[0].saved.0
            | skpwright::SceneProperties::CAMERA
            | skpwright::SceneProperties::ACTIVE_SECTION_PLANES,
    );
    m.scenes[0].camera = m.camera.clone();
    m.scenes[0].active_section_planes = vec![900_000, 900_001];
    write26(&m)
}

fn planes_by_list(bytes: &[u8]) -> (usize, Option<u32>, Vec<u32>) {
    let m = Model::parse(bytes).unwrap();
    let root = m.geometry.iter().find(|r| r.def_index.is_none()).unwrap();
    (
        root.sections.len(),
        root.active_section,
        m.scenes[0].active_section_planes.clone(),
    )
}

#[test]
fn a_model_saved_on_a_scene_with_a_component_cut_gains_no_model_plane() {
    let bytes = saved_on_a_scene_with_a_component_cut();
    let (doc, src) = open(&bytes);
    assert!(doc.section_plane().is_some(), "the scene's cut is adopted");
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    assert_eq!(planes_by_list(&saved.export.bytes), planes_by_list(&bytes));
    let (back, _) = open(&saved.export.bytes);
    assert_eq!(back.section_plane(), doc.section_plane());
}

/// Once the view leaves the scene, the reopened file can only take the
/// document's cut from a plane of the model's own.
#[test]
fn a_component_cut_kept_after_the_view_moves_is_written_as_a_model_plane() {
    let bytes = saved_on_a_scene_with_a_component_cut();
    let (mut doc, src) = open(&bytes);
    let mut c = doc.camera_state().unwrap();
    c.eye = p(-10., -10., 10.);
    doc.set_camera_state(c);
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    assert_eq!(planes_by_list(&saved.export.bytes).2, [900_000, 900_001]);
    let (back, _) = open(&saved.export.bytes);
    let (a, b) = (back.section_plane().unwrap(), doc.section_plane().unwrap());
    // The same plane, wherever on it the cut is anchored.
    assert!(a.normal.dot(a.origin - b.origin).abs() < 1e-6);
    assert!((a.normal - b.normal).length() < 1e-6);
}

#[test]
fn a_hidden_loose_curve_is_carried_as_a_curve() {
    let mut m = Model::parse(&with_hidden_loose_edge()).unwrap();
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    let run = &mut m.geometry[root];
    let v = run.mesh.vertices.len() as u32;
    run.mesh.vertices.push([22.0, 21.0, 0.0]);
    if !run.mesh.vertex_pids.is_empty() {
        run.mesh.vertex_pids.push(900_004);
    }
    let curve = run.curves.len() as u32;
    run.curves.push(skpwright::Curve {
        pid: 900_006,
        members: 2,
        arc: None,
    });
    run.mesh.edges.last_mut().unwrap().curve = Some(curve);
    run.mesh.edges.push(MeshEdge {
        pid: 900_005,
        v0: v - 1,
        v1: v,
        hidden: true,
        curve: Some(curve),
        ..MeshEdge::default()
    });
    let bytes = write26(&m);

    let (mut doc, src) = open(&bytes);
    let o = doc
        .top_level_nodes()
        .into_iter()
        .find_map(|n| match n {
            NodeId::Object(o) => Some(o),
            _ => None,
        })
        .unwrap();
    doc.transform_object(o, &Transform::translation(Vec3::new(0.0, 0.0, 1.0)))
        .unwrap();
    let saved = save(&doc, target_of(&bytes), env(), Some(&src)).unwrap();
    let after = Model::parse(&saved.export.bytes).unwrap();
    let run = after
        .geometry
        .iter()
        .find(|r| r.def_index.is_none())
        .unwrap();
    let curves: Vec<Option<u32>> = run
        .mesh
        .edges
        .iter()
        .filter(|e| e.hidden)
        .map(|e| e.curve)
        .collect();
    assert_eq!(curves.len(), 2);
    assert!(curves[0].is_some() && curves[0] == curves[1], "{curves:?}");
}

// ── Hidden edges inside a definition ──────────────────────────────────────

/// `bytes` with one hidden edge that bounds no face, from `EA` to `EB`,
/// added to the list of the definition named `def`.
fn with_hidden_edge_in(bytes: &[u8], def: &str) -> Vec<u8> {
    let mut m = Model::parse(bytes).unwrap();
    let map = m
        .definitions
        .iter()
        .find(|d| d.name == def)
        .and_then(|d| d.map_index)
        .unwrap();
    let ri = m
        .geometry
        .iter()
        .position(|r| r.def_index == Some(map))
        .unwrap();
    let mesh = &mut m.geometry[ri].mesh;
    let v = mesh.vertices.len() as u32;
    mesh.vertices.push(EA);
    mesh.vertices.push(EB);
    if !mesh.vertex_pids.is_empty() {
        mesh.vertex_pids.push(900_001);
        mesh.vertex_pids.push(900_002);
    }
    mesh.edges.push(MeshEdge {
        pid: 900_003,
        v0: v,
        v1: v + 1,
        hidden: true,
        ..MeshEdge::default()
    });
    write26(&m)
}

/// The hidden flag of every edge from `EA` to `EB` in any definition's
/// list.
fn hidden_def_edge_flags(bytes: &[u8]) -> Vec<bool> {
    let m = Model::parse(bytes).unwrap();
    let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6);
    m.geometry
        .iter()
        .filter(|r| r.def_index.is_some())
        .flat_map(|r| {
            r.mesh.edges.iter().filter_map(move |e| {
                let (a, b) = (
                    r.mesh.vertices[e.v0 as usize],
                    r.mesh.vertices[e.v1 as usize],
                );
                ((near(a, EA) && near(b, EB)) || (near(a, EB) && near(b, EA))).then_some(e.hidden)
            })
        })
        .collect()
}

/// The component "Part" of `roof_and_parts` with a hidden edge bounding no
/// face in its definition.
fn part_with_hidden_edge() -> Vec<u8> {
    let first = export(&roof_and_parts(), Target::ByContent, env()).unwrap();
    with_hidden_edge_in(&first.bytes, "Part")
}

fn part(doc: &Document) -> ComponentId {
    doc.component_ids()
        .into_iter()
        .find(|&c| doc.component_name(c) == Some("Part"))
        .unwrap()
}

#[test]
fn a_hidden_edge_in_a_component_survives_an_unchanged_save() {
    let bytes = part_with_hidden_edge();
    assert_eq!(hidden_def_edge_flags(&bytes), [true], "input file");
    let (doc, src) = open(&bytes);
    let saved = save(&doc, target_of(&bytes), env(), Some(&src)).unwrap();
    assert_eq!(hidden_def_edge_flags(&saved.export.bytes), [true]);
}

#[test]
fn a_hidden_edge_in_a_renamed_component_survives_a_save_back() {
    let bytes = part_with_hidden_edge();
    let (mut doc, src) = open(&bytes);
    let c = part(&doc);
    doc.set_component_name(c, Some("Renamed".into())).unwrap();
    let saved = save(&doc, target_of(&bytes), env(), Some(&src)).unwrap();
    assert_eq!(hidden_def_edge_flags(&saved.export.bytes), [true]);
}

#[test]
fn a_hidden_edge_in_an_edited_component_survives_a_save_back() {
    let bytes = part_with_hidden_edge();
    let (mut doc, src) = open(&bytes);
    let c = part(&doc);
    let NodeId::Object(o) = doc.def_member_nodes(c).unwrap()[0] else {
        panic!("a definition holding one solid")
    };
    let top = doc
        .object(o)
        .unwrap()
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.9)
        .map(|(id, _)| id)
        .unwrap();
    doc.apply_def_op(
        c,
        o,
        KernelOp::PushPull {
            face: top,
            distance: 0.5,
        },
    )
    .unwrap();
    let saved = save(&doc, target_of(&bytes), env(), Some(&src)).unwrap();
    assert_eq!(hidden_def_edge_flags(&saved.export.bytes), [true]);
}

/// The same through a group's own definition, which a renamed group is
/// rewritten in.
#[test]
fn a_hidden_edge_in_a_renamed_group_survives_a_save_back() {
    let mut d = import_scene_doc(vec![
        ImportNode::Mesh(box_at("A", 0., Vec::new())),
        ImportNode::Mesh(box_at("B", 3., Vec::new())),
    ]);
    let both: Vec<NodeId> = d
        .live_object_ids()
        .into_iter()
        .map(NodeId::Object)
        .collect();
    assert_eq!(both.len(), 2);
    let (g, _) = d.group_nodes(&both).unwrap();
    d.set_node_name(NodeId::Group(g), Some("Pair".into()))
        .unwrap();
    let first = export(&d, Target::ByContent, env()).unwrap();
    let bytes = with_hidden_edge_in(&first.bytes, "Pair");
    assert_eq!(hidden_def_edge_flags(&bytes), [true], "input file");

    let (mut doc, src) = open(&bytes);
    let g = doc.group_ids()[0];
    doc.set_node_name(NodeId::Group(g), Some("Renamed".into()))
        .unwrap();
    let saved = save(&doc, target_of(&bytes), env(), Some(&src)).unwrap();
    assert_eq!(hidden_def_edge_flags(&saved.export.bytes), [true]);
}

fn import_scene_doc(roots: Vec<ImportNode>) -> Document {
    let mut d = Document::new();
    d.ingest(import_scene(roots), Vec::new()).unwrap();
    d
}

// ── A loose Object's hidden faces on its other ways out ───────────────────

/// Push the top face of `o` up by `by`: every face but the bottom one moves
/// or changes shape.
fn push_top(doc: &mut Document, o: ObjectId, by: f64) {
    let obj = doc.object(o).unwrap();
    let zmax = obj
        .vertices()
        .iter()
        .map(|(_, v)| v.position.z)
        .fold(f64::MIN, f64::max);
    let top = obj
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.9 && (f.plane.point().z - zmax).abs() < 1e-6)
        .map(|(id, _)| id)
        .unwrap();
    doc.apply_object_op(
        o,
        KernelOp::PushPull {
            face: top,
            distance: by,
        },
    )
    .unwrap();
}

/// `box.skp` with only its bottom face hidden.
fn box_with_hidden_bottom() -> Vec<u8> {
    let mut m = Model::parse(&fixture("box.skp")).unwrap();
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    let mesh = &mut m.geometry[root].mesh;
    let zmin = mesh.vertices.iter().map(|v| v[2]).fold(f64::MAX, f64::min);
    let bottom = (0..mesh.faces.len())
        .find(|&i| {
            mesh.faces[i]
                .outer
                .iter()
                .all(|&v| (mesh.vertices[v as usize][2] - zmin).abs() < 1e-9)
        })
        .unwrap();
    mesh.faces[bottom].hidden = true;
    write26(&m)
}

/// A visible loose Object one of whose faces is hidden, edited so that only
/// that face is still where it was and written as a group: the face stays
/// hidden (only an Object every face of which was hidden was a hidden
/// Object).
#[test]
fn a_hidden_face_left_alone_by_an_edit_stays_hidden_when_the_object_is_grouped() {
    let bytes = box_with_hidden_bottom();
    assert_eq!(hidden_faces(&bytes), 1, "input file");
    let (mut doc, src) = open(&bytes);
    let o = only_object(&doc);
    assert!(!doc.node_user_hidden(NodeId::Object(o)));
    push_top(&mut doc, o, 0.25);
    doc.set_node_name(NodeId::Object(o), Some("Table top".into()))
        .unwrap();
    let saved = save(&doc, target_of(&bytes), env(), Some(&src)).unwrap();
    assert_eq!(hidden_faces(&saved.export.bytes), 1);
}

/// Make Component writes a loose Object as its definition's own geometry,
/// and keeps the hidden faces a group of it keeps.
#[test]
fn a_loose_object_made_a_component_keeps_its_hidden_faces() {
    let bytes = box_with_hidden_faces(1);
    let mut got = Vec::new();
    for component in [false, true] {
        let (mut doc, src) = open(&bytes);
        let o = only_object(&doc);
        if component {
            doc.make_component(&[NodeId::Object(o)]).unwrap();
        } else {
            doc.group_nodes(&[NodeId::Object(o)]).unwrap();
        }
        let saved = save(&doc, target_of(&bytes), env(), Some(&src)).unwrap();
        got.push(hidden_faces(&saved.export.bytes));
    }
    assert_eq!(got, [1, 1], "[grouped, made a component]");
}

/// A group whose file placement is posed away from the origin is rewritten
/// at the identity: its hidden edge goes where the placement put it.
#[test]
fn a_hidden_edge_in_a_moved_group_goes_where_the_group_put_it() {
    let mut d = import_scene_doc(vec![
        ImportNode::Mesh(box_at("A", 0., Vec::new())),
        ImportNode::Mesh(box_at("B", 3., Vec::new())),
    ]);
    let both: Vec<NodeId> = d
        .live_object_ids()
        .into_iter()
        .map(NodeId::Object)
        .collect();
    let (g, _) = d.group_nodes(&both).unwrap();
    d.set_node_name(NodeId::Group(g), Some("Pair".into()))
        .unwrap();
    let first = export(&d, Target::ByContent, env()).unwrap();
    let mut m = Model::parse(&with_hidden_edge_in(&first.bytes, "Pair")).unwrap();
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    // Two meters along x (the transform's translation is in inches).
    m.geometry[root].placed[0].transform[9] += 2.0 / 0.0254;
    let bytes = write26(&m);

    let (mut doc, src) = open(&bytes);
    let g = doc.group_ids()[0];
    doc.set_node_name(NodeId::Group(g), Some("Renamed".into()))
        .unwrap();
    let saved = save(&doc, target_of(&bytes), env(), Some(&src)).unwrap();
    let out = Model::parse(&saved.export.bytes).unwrap();
    let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6);
    let (ea, eb) = ([EA[0] + 2.0, EA[1], EA[2]], [EB[0] + 2.0, EB[1], EB[2]]);
    let found: Vec<bool> = out
        .geometry
        .iter()
        .filter(|r| r.def_index.is_some())
        .flat_map(|r| {
            r.mesh.edges.iter().filter_map(move |e| {
                let (a, b) = (
                    r.mesh.vertices[e.v0 as usize],
                    r.mesh.vertices[e.v1 as usize],
                );
                ((near(a, ea) && near(b, eb)) || (near(a, eb) && near(b, ea))).then_some(e.hidden)
            })
        })
        .collect();
    assert_eq!(found, [true]);
    assert_eq!(
        hidden_def_edge_flags(&saved.export.bytes),
        Vec::<bool>::new()
    );
}
