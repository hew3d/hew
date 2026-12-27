//! What a reply says about content that is not in the file or the picture:
//! the open objects a mesh export leaves out, the textures a render cannot
//! read, and the limits on what `hew.doc.open` reads.

use api::Host;
use hew_cli::host::CliHost;
use kernel::{
    DefRecipe, Document, EntityRef, ImageFormat, ImportNode, ImportScene, MeshExtra, MeshRecipe,
    Point3, Rgba8, Texture, Transform,
};
use serde_json::{Value, json};
use std::path::PathBuf;

const NONE: u32 = u32::MAX;

fn mesh(name: &str, x: f64, faces: Vec<Vec<usize>>, material: u32) -> ImportNode {
    let p = |a: f64, b: f64, c: f64| Point3::new(x + a, b, c);
    ImportNode::Mesh(MeshRecipe {
        name: name.to_string(),
        positions: vec![
            p(0.0, 0.0, 0.0),
            p(1.0, 0.0, 0.0),
            p(1.0, 1.0, 0.0),
            p(0.0, 1.0, 0.0),
            p(0.0, 0.0, 1.0),
            p(1.0, 0.0, 1.0),
            p(1.0, 1.0, 1.0),
            p(0.0, 1.0, 1.0),
        ],
        face_materials: vec![material; faces.len()],
        face_uv_frames: vec![None; faces.len()],
        face_holes: vec![Vec::new(); faces.len()],
        faces,
        base_material: NONE,
        tags: Vec::new(),
        extra: MeshExtra::default(),
    })
}

fn box_faces() -> Vec<Vec<usize>> {
    vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ]
}

/// A box without its lid.
fn open_faces() -> Vec<Vec<usize>> {
    let mut f = box_faces();
    f.remove(1);
    f
}

fn scene(roots: Vec<ImportNode>, defs: Vec<DefRecipe>) -> ImportScene {
    ImportScene {
        materials: Vec::new(),
        defs,
        roots,
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: kernel::ImportSceneExtra::default(),
    }
}

fn placement(x: f64) -> ImportNode {
    ImportNode::Instance {
        def: 0,
        pose: Transform::translation(kernel::Vec3::new(x, 0.0, 0.0)),
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: None,
        material: None,
    }
}

/// A closed box, an open one, and a component placed twice that holds one
/// of each.
fn mixed() -> Document {
    let mut doc = Document::new();
    let def = DefRecipe {
        name: Some("Unit".to_string()),
        children: vec![
            mesh("Shelf", 0.0, box_faces(), NONE),
            mesh("Tray", 2.0, open_faces(), NONE),
        ],
        locked: false,
    };
    doc.ingest(
        scene(
            vec![
                mesh("Block", 0.0, box_faces(), NONE),
                mesh("Bin", 3.0, open_faces(), NONE),
                placement(10.0),
                placement(20.0),
            ],
            vec![def],
        ),
        Vec::new(),
    )
    .expect("ingests");
    doc
}

fn id_of(doc: &Document, name: &str) -> String {
    let (entity, sid) = doc
        .sids()
        .find(|(e, _)| matches!(e, EntityRef::Object(o) if doc.object_name(*o) == Some(name)))
        .map(|(e, s)| (e.clone(), s))
        .expect("named object");
    api::ids::public_id(&entity, sid)
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("hew-reply-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    /// Runs one command on `doc` saved to a file, and returns its result.
    fn dispatch(&self, doc: &Document, method: &str, params: Value) -> Value {
        let file = self.0.join("model.hew");
        std::fs::write(&file, doc.save()).unwrap();
        let out = hew_cli::run::dispatch_file(&file, method, params);
        assert_eq!(out.exit_code, 0, "{:?}", out.response);
        out.response.unwrap()["result"].clone()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_mesh_export_names_the_open_objects_it_left_out() {
    let dir = Scratch::new("omitted");
    let doc = mixed();
    // Ids survive the save the command reads.
    let (bin, tray, block) = (
        id_of(&doc, "Bin"),
        id_of(&doc, "Tray"),
        id_of(&doc, "Block"),
    );
    let both = json!([
        { "id": bin, "name": "Bin", "placements": 1 },
        { "id": tray, "name": "Tray", "placements": 2 },
    ]);
    for format in ["stl", "3mf", "glb", "gltf", "usdz"] {
        let r = dir.dispatch(&doc, "hew.doc.export", json!({ "format": format }));
        assert_eq!(r["omitted_objects"], both, "{format}");
    }
    let path = dir.0.join("out.stl");
    let r = dir.dispatch(
        &doc,
        "hew.doc.export",
        json!({ "format": "stl", "path": path.to_str().unwrap() }),
    );
    assert_eq!(r["omitted_objects"], both, "written to a file");

    // Only what was selected, one placement of it once however it is named.
    let r = dir.dispatch(
        &doc,
        "hew.doc.export",
        json!({ "format": "stl", "selection": [block, bin, bin] }),
    );
    assert_eq!(
        r["omitted_objects"],
        json!([{ "id": bin, "name": "Bin", "placements": 1 }])
    );
    // Nothing left out: the list is there, and empty.
    let r = dir.dispatch(
        &doc,
        "hew.doc.export",
        json!({ "format": "stl", "selection": [block] }),
    );
    assert!(r.get("omitted_objects").is_none(), "{r}");
    // A SketchUp file holds open objects.
    let r = dir.dispatch(&doc, "hew.doc.export", json!({ "format": "skp" }));
    assert!(r.get("omitted_objects").is_none(), "{r}");
}

/// The list and the file agree while a component is open for editing, and
/// the ids are the ones the open document answers to.
#[test]
fn an_export_from_inside_a_component_names_what_it_left_out() {
    let mut doc = mixed();
    let tray = id_of(&doc, "Tray");
    let instance = doc.instance_ids()[0];
    doc.open_explode_session(instance).expect("opens");
    let out = CliHost::new()
        .export_document(&doc, "stl", None, 0, None, None, false)
        .expect("exports");
    let left_out: Vec<(String, usize)> = out
        .omitted_objects
        .iter()
        .map(|o| {
            let e = EntityRef::Object(o.object);
            let sid = doc.sid_of(&e).expect("known to the open document");
            (api::ids::public_id(&e, sid), o.placements)
        })
        .collect();
    assert_eq!(left_out, vec![(id_of(&doc, "Bin"), 1), (tray, 2)]);
}

/// A box whose texture image is not an image, beside a plain one.
fn badly_textured() -> Document {
    let mut doc = Document::new();
    let mut s = scene(
        vec![
            mesh("Block", 0.0, box_faces(), 0),
            mesh("Plain", 3.0, box_faces(), NONE),
        ],
        Vec::new(),
    );
    s.materials = vec![kernel::Material::textured(
        "Oak",
        Rgba8::rgb(200, 100, 50),
        Texture {
            image: b"not an image".to_vec(),
            format: ImageFormat::Png,
            world_size: [1.0, 1.0],
        },
    )];
    doc.ingest(s, Vec::new()).expect("ingests");
    doc
}

#[test]
fn a_snapshot_names_the_materials_whose_texture_cannot_be_read() {
    let dir = Scratch::new("textures");
    let doc = badly_textured();
    let r = dir.dispatch(
        &doc,
        "hew.view.snapshot",
        json!({ "width": 64, "height": 64 }),
    );
    assert_eq!(r["undecodable_textures"], json!(["Oak"]));
    let path = dir.0.join("shot.png");
    let r = dir.dispatch(
        &doc,
        "hew.view.snapshot",
        json!({ "width": 64, "height": 64, "path": path.to_str().unwrap() }),
    );
    assert_eq!(r["undecodable_textures"], json!(["Oak"]));
    // Only what is drawn, and nothing at all when every texture is.
    let plain = id_of(&doc, "Plain");
    let r = dir.dispatch(
        &doc,
        "hew.view.snapshot",
        json!({ "width": 64, "height": 64, "selection": [plain] }),
    );
    assert!(r.get("undecodable_textures").is_none(), "{r}");
}

#[test]
fn a_shaded_print_warns_of_textures_it_cannot_read() {
    let dir = Scratch::new("print");
    let doc = badly_textured();
    let codes = |r: &Value| -> Vec<Value> {
        r["warnings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|w| w["code"] == "pdf_textures_not_drawn")
            .cloned()
            .collect()
    };
    let r = dir.dispatch(&doc, "hew.print.pdf", json!({ "style": "shaded" }));
    assert_eq!(
        codes(&r),
        [json!({ "code": "pdf_textures_not_drawn", "strings": ["Oak"] })]
    );
    // Line art has no textures to miss.
    let r = dir.dispatch(&doc, "hew.print.pdf", json!({ "style": "line_art" }));
    assert!(codes(&r).is_empty(), "{r}");
}

/// A model past the size an open reads is refused by its own name, with the
/// limit in the detail.
#[test]
fn opening_a_file_past_the_size_limit_is_open_input_limit() {
    let dir = Scratch::new("limit");
    let path = dir.0.join("big.hew");
    // Sparse: it takes no disk space.
    std::fs::File::create(&path)
        .unwrap()
        .set_len(1024 * 1024 * 1024 + 1)
        .unwrap();
    let mut doc = mixed();
    let refusal = CliHost::new()
        .open_document(&mut doc, path.to_str().unwrap())
        .unwrap_err();
    assert_eq!(refusal.name, "open_input_limit");
    assert_eq!(
        refusal.detail,
        json!({ "limit": "bytes", "max": 1024 * 1024 * 1024 })
    );
}
