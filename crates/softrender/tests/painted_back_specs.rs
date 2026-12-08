//! A face's painted back shows where the back can be seen, as the viewport
//! draws it: an open sheet with an unpainted front and a red back renders
//! red from behind and the default color from in front.
use kernel::import::{ImportNode, ImportScene, ImportSceneExtra, MeshExtra, MeshRecipe};
use kernel::{Document, Material, Point3, Rgba8, Vec3};
use softrender::{Camera, Projection};

#[test]
fn painted_back_shows_from_behind() {
    let red = Material {
        name: "red".into(),
        color: Rgba8 {
            r: 255,
            g: 0,
            b: 0,
            a: 255,
        },
        texture: None,
        pbr: None,
    };
    let mesh = MeshRecipe {
        name: "sheet".into(),
        positions: vec![
            Point3::new(0., 0., 0.),
            Point3::new(1., 0., 0.),
            Point3::new(1., 1., 0.),
            Point3::new(0., 1., 0.),
        ],
        faces: vec![vec![0, 1, 2, 3]], // front faces +Z
        face_materials: vec![kernel::NO_MATERIAL],
        face_uv_frames: vec![None],
        face_holes: vec![Vec::new()],
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: MeshExtra {
            face_back_materials: vec![0],
            ..Default::default()
        },
    };
    let scene = ImportScene {
        materials: vec![red],
        defs: Vec::new(),
        roots: vec![ImportNode::Mesh(mesh)],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: ImportSceneExtra::default(),
    };
    let mut doc = Document::new();
    doc.ingest(scene, Vec::new()).unwrap();
    let id = doc.visible_object_ids()[0];
    assert!(
        doc.object(id)
            .unwrap()
            .faces()
            .iter()
            .all(|(_, f)| f.back_material.is_some())
    );
    let items = softrender::document_items(&doc);
    assert!(
        items[0].mesh.groups.iter().any(|g| g.back),
        "tessellate emits the back"
    );
    let ri: Vec<_> = items.iter().map(|i| i.as_render_item()).collect();
    let shot = |eye_z: f64| {
        let cam = Camera {
            eye: Point3::new(0.5, 0.5, eye_z),
            target: Point3::new(0.5, 0.5, 0.0),
            up: Vec3::new(0.0, 1.0, 0.0),
            projection: Projection::Parallel { half_height: 1.0 },
        };
        let r = softrender::render(&ri, &cam, 64, 64).unwrap();
        let i = (32 * 64 + 32) * 4;
        [r.rgba[i], r.rgba[i + 1], r.rgba[i + 2]]
    };
    let front = shot(5.0);
    let back = shot(-5.0);
    println!("front {front:?} back {back:?}");
    assert!(
        !(front[0] > 150 && front[1] < 60 && front[2] < 60),
        "the unpainted front must not show the back's paint, got {front:?}"
    );
    assert!(
        back[0] > 150 && back[1] < 60 && back[2] < 60,
        "back should be red, got {back:?}"
    );
}
