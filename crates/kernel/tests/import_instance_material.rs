//! A placement in an import carries its own paint: `ImportNode::Instance`
//! gains `material: Option<u32>`, a dense index into
//! `ImportScene::materials` (`None` = unpainted, as every placement was
//! before). `ingest` makes it the instance's own material, which members
//! resolve to when neither their face nor their Object's base is painted.

use kernel::{
    DefRecipe, Document, ImportNode, ImportScene, Material, MeshRecipe, NodeId, Point3, Rgba8,
    Transform, Vec3,
};

fn cube() -> MeshRecipe {
    let p = |x, y, z| Point3::new(x, y, z);
    let faces = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ];
    let n = faces.len();
    MeshRecipe {
        name: "Cube".into(),
        positions: vec![
            p(0., 0., 0.),
            p(1., 0., 0.),
            p(1., 1., 0.),
            p(0., 1., 0.),
            p(0., 0., 1.),
            p(1., 0., 1.),
            p(1., 1., 1.),
            p(0., 1., 1.),
        ],
        faces,
        face_materials: vec![kernel::NO_MATERIAL; n],
        face_uv_frames: vec![None; n],
        face_holes: vec![Vec::new(); n],
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

fn place(x: f64, material: Option<u32>) -> ImportNode {
    ImportNode::Instance {
        def: 0,
        pose: Transform::translation(Vec3::new(x, 0.0, 0.0)),
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: None,
        material,
    }
}

fn scene(roots: Vec<ImportNode>) -> ImportScene {
    ImportScene {
        materials: vec![
            Material::solid("Red".to_string(), Rgba8::rgba(255, 0, 0, 255)),
            Material::solid("Blue".to_string(), Rgba8::rgba(0, 0, 255, 255)),
        ],
        defs: vec![DefRecipe::from_meshes(Some("Cube".into()), vec![cube()])],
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

#[test]
fn an_imported_placement_carries_its_own_material() {
    let mut doc = Document::new();
    doc.ingest(
        scene(vec![
            place(0.0, Some(1)),
            place(3.0, None),
            place(6.0, Some(0)),
        ]),
        Vec::new(),
    )
    .unwrap();
    assert_eq!(doc.component_ids().len(), 1, "one shared definition");
    let ids = doc.instance_ids();
    assert_eq!(ids.len(), 3);
    let name = |i| {
        doc.instance_material(i)
            .flatten()
            .map(|m| doc.materials().get(m).unwrap().name.clone())
    };
    assert_eq!(name(ids[0]).as_deref(), Some("Blue"));
    assert_eq!(name(ids[1]), None, "an unpainted placement stays unpainted");
    assert_eq!(name(ids[2]).as_deref(), Some("Red"));
    // The members resolve to the instance paint.
    assert_eq!(
        doc.inherited_material(&[ids[0]]),
        doc.instance_material(ids[0]).flatten()
    );
}

#[test]
fn a_nested_placement_in_a_definition_carries_its_material() {
    let mut s = scene(vec![]);
    s.defs.push(DefRecipe {
        name: Some("Outer".into()),
        children: vec![place(0.0, Some(0))],
        locked: false,
    });
    s.roots.push(ImportNode::Instance {
        def: 1,
        pose: Transform::IDENTITY,
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: Some(9),
        material: None,
    });
    let mut doc = Document::new();
    let (report, _) = doc.ingest(s, Vec::new()).unwrap();
    let outer = report.defs[1].expect("outer built");
    let nested = doc
        .def_member_nodes(outer)
        .unwrap()
        .into_iter()
        .find_map(|n| match n {
            NodeId::Instance(i) => Some(i),
            _ => None,
        })
        .expect("a nested placement");
    let m = doc.instance_material(nested).flatten().expect("painted");
    assert_eq!(doc.materials().get(m).unwrap().name, "Red");
}
