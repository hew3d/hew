//! A section plane deleted in Hew stays deleted when the document is saved
//! back into its `.skp` and reopened.
#![allow(clippy::disallowed_methods)]
use kernel::*;
use skp_export::{SkpSource, Target, WriteEnv, export, save};

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}
fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

fn box_at(name: &str, x0: f64, mat: u32) -> MeshRecipe {
    let (a, b) = (p(x0, 0., 0.), p(x0 + 1., 1., 1.));
    MeshRecipe {
        name: name.to_string(),
        positions: vec![
            p(a.x, a.y, a.z),
            p(b.x, a.y, a.z),
            p(b.x, b.y, a.z),
            p(a.x, b.y, a.z),
            p(a.x, a.y, b.z),
            p(b.x, a.y, b.z),
            p(b.x, b.y, b.z),
            p(a.x, b.y, b.z),
        ],
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![mat; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}
fn scene(materials: Vec<Material>, roots: Vec<ImportNode>) -> ImportScene {
    ImportScene {
        materials,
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
fn open(bytes: &[u8]) -> (Document, SkpSource) {
    let out = skp_import::import(bytes).unwrap();
    let prov = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &prov, &report);
    (doc, src)
}
/// Two roots: a box "A" tagged Roof and one instance of component "Part"; one scene "S".
fn tagged_doc_with_scene() -> Document {
    let mut d = Document::new();
    let mut mesh = box_at("A", 0., NO_MATERIAL);
    mesh.tags = vec![vec!["Roof".to_string()]];
    let inst = |x: f64| ImportNode::Instance {
        def: 0,
        pose: Transform::translation(Vec3::new(x, 0., 0.)),
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: None,
        material: None,
    };
    let mut s = scene(
        Vec::new(),
        vec![ImportNode::Mesh(mesh), inst(10.), inst(20.)],
    );
    s.defs = vec![DefRecipe::from_meshes(
        Some("Part".into()),
        vec![box_at("Part", 0., NO_MATERIAL)],
    )];
    s.tags = vec![ImportTag {
        path: vec!["Roof".into()],
        hidden: false,
    }];
    s.scenes = vec![ImportSceneRecipe {
        name: "S".into(),
        transition_s: None,
        delay_s: None,
        description: String::new(),
        camera: None,
        hidden_keys: None,
        hidden_tags: Some(vec![vec!["Roof".into()]]),
        section: None,
        display: None,
        view_style: None,
    }];
    d.ingest(s, Vec::new()).unwrap();
    d
}
fn plane(z: f64, active: bool) -> SectionPlaneState {
    SectionPlaneState {
        origin: p(0., 0., z),
        normal: Vec3::new(0., 0., 1.),
        active,
    }
}
#[test]
fn deleted_section_plane_stays_deleted() {
    let mut d = tagged_doc_with_scene();
    d.set_section_plane(plane(0.5, true)).unwrap();
    let first = export(&d, Target::ByContent, env()).unwrap();
    let (mut doc, src) = open(&first.bytes);
    assert!(
        doc.section_plane().is_some(),
        "the first open has the plane"
    );
    doc.clear_section_plane();
    let saved = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let (back, _) = open(&saved.export.bytes);
    assert_eq!(
        back.section_plane(),
        None,
        "a section plane deleted in Hew came back after save and reopen"
    );
}
