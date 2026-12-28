//! What the mesh writers put in a file, against what Hew shows.

use std::io::Read;

use kernel::{
    Document, ImageFormat, ImportNode, ImportScene, Material, MeshExtra, MeshRecipe, NodeId,
    Point3, RenderRoot, Rgba8, Texture, Transform, UvFrame, Vec3,
};
use serde_json::Value;

const NONE: u32 = kernel::serialize::NO_MATERIAL;

/// A vertical open quad in the XZ plane, front normal -Y.
fn wall(name: &str, front: u32, back: u32) -> MeshRecipe {
    MeshRecipe {
        name: name.to_string(),
        positions: vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 1.0),
            Point3::new(0.0, 0.0, 1.0),
        ],
        faces: vec![vec![0, 1, 2, 3]],
        face_materials: vec![front],
        face_uv_frames: vec![None],
        face_holes: vec![Vec::new()],
        base_material: NONE,
        tags: Vec::new(),
        extra: MeshExtra {
            face_back_materials: if back == NONE { Vec::new() } else { vec![back] },
            ..Default::default()
        },
    }
}

fn cube(name: &str, material: u32) -> MeshRecipe {
    let p = Point3::new;
    MeshRecipe {
        name: name.to_string(),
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
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![material; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: NONE,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

fn doc_of(materials: Vec<Material>, mesh: MeshRecipe) -> Document {
    let scene = ImportScene {
        materials,
        defs: Vec::new(),
        roots: vec![ImportNode::Mesh(mesh)],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let mut doc = Document::new();
    doc.ingest(scene, Vec::new()).expect("ingest");
    doc
}

fn red() -> Material {
    Material::solid("BackRed", Rgba8::rgb(0xff, 0, 0))
}

fn export(doc: &Document, format: &str) -> Vec<u8> {
    mesh_export::export(doc, format, 0, false, false).expect("export")
}

fn glb(bytes: &[u8]) -> (Value, Vec<u8>) {
    let n = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let json = serde_json::from_slice(&bytes[20..20 + n]).unwrap();
    (json, bytes[20 + n + 8..].to_vec())
}

fn primitives(json: &Value) -> Vec<Value> {
    json["meshes"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|m| m["primitives"].as_array().unwrap().clone())
        .collect()
}

fn floats(json: &Value, bin: &[u8], accessor: &Value, width: usize) -> Vec<f32> {
    let a = &json["accessors"][accessor.as_u64().unwrap() as usize];
    let v = &json["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
    let off =
        (v["byteOffset"].as_u64().unwrap_or(0) + a["byteOffset"].as_u64().unwrap_or(0)) as usize;
    let n = a["count"].as_u64().unwrap() as usize * width;
    (0..n)
        .map(|i| f32::from_le_bytes(bin[off + i * 4..off + i * 4 + 4].try_into().unwrap()))
        .collect()
}

fn model_xml(bytes: Vec<u8>) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name("3D/3dmodel.model")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

/// The USD layer is stored uncompressed, so its lines are readable in place.
fn usd_lines(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(|l| l.trim().to_string())
        .collect()
}

// MSH-3: glTF puts v = 0 at the image top, Hew at the image bottom.
#[test]
fn glb_texture_is_upright_on_a_wall() {
    let tex = Material::textured(
        "Tex",
        Rgba8::rgb(255, 255, 255),
        Texture {
            image: b"blob".to_vec(),
            format: ImageFormat::Png,
            world_size: [1.0, 1.0],
        },
    );
    // Upright in Hew: u along the wall, v up it.
    let mut mesh = wall("Wall", 0, NONE);
    mesh.face_uv_frames = vec![Some(UvFrame {
        s: Vec3::new(1.0, 0.0, 0.0),
        t: Vec3::new(0.0, 0.0, 1.0),
        u0: 0.0,
        v0: 0.0,
    })];
    let (json, bin) = glb(&export(&doc_of(vec![tex], mesh), "glb"));
    let attrs = &primitives(&json)[0]["attributes"];
    let pos = floats(&json, &bin, &attrs["POSITION"], 3);
    let uv = floats(&json, &bin, &attrs["TEXCOORD_0"], 2);
    // glTF is Y-up: the second position component is height.
    let v_at = |height: f32| {
        let i = (0..pos.len() / 3)
            .find(|&i| (pos[i * 3 + 1] - height).abs() < 1e-5)
            .expect("vertex at that height");
        uv[i * 2 + 1]
    };
    assert!(
        v_at(1.0) < v_at(0.0),
        "glTF v must decrease going up the wall: top {} bottom {}",
        v_at(1.0),
        v_at(0.0)
    );
}

// MSH-4
#[test]
fn glb_open_surface_is_double_sided() {
    let (json, _) = glb(&export(
        &doc_of(Vec::new(), wall("Wall", NONE, NONE)),
        "glb",
    ));
    for prim in primitives(&json) {
        let material = &json["materials"][prim["material"].as_u64().unwrap_or(u64::MAX) as usize];
        assert_eq!(
            material["doubleSided"],
            Value::Bool(true),
            "open surface primitive with material {material}"
        );
    }
}

// MSH-4
#[test]
fn usdz_open_surface_is_double_sided() {
    let lines = usd_lines(&export(
        &doc_of(Vec::new(), wall("Wall", NONE, NONE)),
        "usdz",
    ));
    let sided: Vec<_> = lines.iter().filter(|l| l.contains("doubleSided")).collect();
    assert_eq!(sided, vec!["uniform bool doubleSided = true"]);
}

// MSH-5
// MSH-5 held: back paint on open surfaces needs a design.
#[ignore]
#[test]
fn glb_keeps_back_paint_of_an_open_surface() {
    let (json, _) = glb(&export(&doc_of(vec![red()], wall("Wall", NONE, 0)), "glb"));
    let painted_red = primitives(&json).iter().any(|p| {
        let m = &json["materials"][p["material"].as_u64().unwrap_or(u64::MAX) as usize];
        m["pbrMetallicRoughness"]["baseColorFactor"] == serde_json::json!([1.0, 0.0, 0.0, 1.0])
    });
    assert!(
        painted_red,
        "no primitive uses the back paint: {}",
        json["materials"]
    );
}

// MSH-5
// MSH-5 held: back paint on open surfaces needs a design.
#[ignore]
#[test]
fn threemf_uses_back_paint_when_the_front_is_unpainted() {
    let xml = model_xml(export(&doc_of(vec![red()], wall("Wall", NONE, 0)), "3mf"));
    assert!(xml.contains("#FF0000"), "back paint missing: {xml}");
}

// MSH-5
// MSH-5 held: back paint on open surfaces needs a design.
#[ignore]
#[test]
fn usdz_keeps_back_paint_of_an_open_surface() {
    let lines = usd_lines(&export(&doc_of(vec![red()], wall("Wall", NONE, 0)), "usdz"));
    let colors: Vec<_> = lines
        .iter()
        .filter(|l| l.contains("diffuseColor"))
        .collect();
    assert!(
        colors.iter().any(|l| l.contains("(1, 0, 0)")),
        "back paint missing: {colors:?}"
    );
}

// MSH-6
#[test]
fn glb_translucent_material_declares_alpha_blending() {
    let glass = Material::solid("Glass", Rgba8::rgba(100, 150, 200, 80));
    let (json, _) = glb(&export(&doc_of(vec![glass], cube("Pane", 0)), "glb"));
    let material = json["materials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "Glass")
        .expect("Glass material");
    assert_eq!(material["alphaMode"], "BLEND", "{material}");
}

// MSH-7
#[test]
fn threemf_is_well_formed_when_a_name_has_control_characters() {
    let doc = doc_of(Vec::new(), cube("no\u{b}de\u{1}", NONE));
    let xml = model_xml(export(&doc, "3mf"));
    // The XML 1.0 Char production.
    let bad: Vec<char> = xml
        .chars()
        .filter(|&c| c < ' ' && !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    assert!(bad.is_empty(), "characters XML forbids: {bad:?}");
}

// MSH-23
#[test]
fn usdz_materials_travel_with_the_default_prim() {
    let lines = usd_lines(&export(&doc_of(vec![red()], cube("Box", 0)), "usdz"));
    let bindings: Vec<_> = lines
        .iter()
        .filter(|l| l.contains("material:binding"))
        .collect();
    assert!(!bindings.is_empty());
    assert!(
        bindings.iter().all(|l| l.contains("</Root/")),
        "bindings point outside the default prim /Root: {bindings:?}"
    );
}

// MSH-26
#[test]
fn selected_group_names_its_instances_as_a_whole_export_does() {
    let mut doc = doc_of(Vec::new(), cube("", NONE));
    let plain = doc.visible_object_ids()[0];
    let (_, first, _) = doc
        .make_component(&[NodeId::Object(plain)])
        .expect("component");
    let def = doc.instance_def(first).unwrap();
    let (second, _) = doc
        .place_instance(def, Transform::translation(Vec3::new(3.0, 0.0, 0.0)))
        .expect("place");
    doc.set_node_name(NodeId::Instance(first), Some("Leg".into()))
        .unwrap();
    doc.set_node_name(NodeId::Instance(second), Some("Rail".into()))
        .unwrap();
    let (group, _) = doc
        .group_nodes(&[NodeId::Instance(first), NodeId::Instance(second)])
        .expect("group");

    let names = |bytes: Vec<u8>| {
        let mut names: Vec<String> = model_xml(bytes)
            .split("<object ")
            .skip(1)
            .map(|o| {
                let rest = &o[o.find("name=\"").unwrap() + 6..];
                rest[..rest.find('"').unwrap()].to_string()
            })
            .collect();
        names.sort();
        names
    };
    let whole = names(export(&doc, "3mf"));
    assert_eq!(whole, ["Leg", "Rail"]);
    let root = RenderRoot::Occurrence(
        doc.occurrence_at(&[], NodeId::Group(group))
            .expect("group occurrence"),
    );
    let selected = names(
        mesh_export::export_occurrences(&doc, &[root], "3mf", 0, false, false).expect("export"),
    );
    assert_eq!(selected, whole);
}

/// Triangles a binary STL, a 3MF model, a GLB and a USDZ layer hold, or
/// `None` where the export has nothing to write.
fn triangle_counts(doc: &Document) -> [Option<usize>; 4] {
    ["stl", "3mf", "glb", "usdz"].map(|format| {
        let bytes = match mesh_export::export(doc, format, 0, false, false) {
            Ok(bytes) => bytes,
            Err(mesh_export::ExportError::NothingToExport) => return None,
            Err(e) => panic!("{format}: {e:?}"),
        };
        Some(match format {
            "stl" => u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize,
            "3mf" => model_xml(bytes).matches("<triangle ").count(),
            "glb" => {
                let (json, _) = glb(&bytes);
                primitives(&json)
                    .iter()
                    .map(|p| {
                        let a = p["indices"].as_u64().unwrap() as usize;
                        json["accessors"][a]["count"].as_u64().unwrap() as usize / 3
                    })
                    .sum()
            }
            _ => usd_lines(&bytes)
                .iter()
                .filter_map(|l| l.strip_prefix("int[] faceVertexCounts = ["))
                .map(|l| l.split(',').count())
                .sum(),
        })
    })
}

fn every(n: usize) -> [Option<usize>; 4] {
    [Some(n); 4]
}

const NOTHING: [Option<usize>; 4] = [None; 4];

/// Two loose cubes.
fn two_cubes() -> (Document, NodeId, NodeId) {
    let mut doc = doc_of(Vec::new(), cube("A", NONE));
    let scene = ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: vec![ImportNode::Mesh(cube("B", NONE))],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    doc.ingest(scene, Vec::new()).expect("ingest");
    let ids = doc.visible_object_ids();
    (doc, NodeId::Object(ids[0]), NodeId::Object(ids[1]))
}

// MSH-2
#[test]
fn a_hidden_object_is_left_out() {
    let (mut doc, a, b) = two_cubes();
    assert_eq!(triangle_counts(&doc), every(24));
    doc.set_node_user_hidden(a, true);
    assert_eq!(triangle_counts(&doc), every(12));
    doc.set_node_user_hidden(b, true);
    assert_eq!(triangle_counts(&doc), NOTHING);
}

// MSH-2
#[test]
fn a_hidden_group_and_a_hidden_tag_leave_their_members_out() {
    let (mut doc, a, b) = two_cubes();
    let (group, _) = doc.group_nodes(&[a]).expect("group");
    doc.set_node_user_hidden(NodeId::Group(group), true);
    assert_eq!(triangle_counts(&doc), every(12));
    doc.set_node_user_hidden(NodeId::Group(group), false);
    doc.add_node_tag(b, vec!["Site".into(), "Trees".into()])
        .expect("tag");
    doc.set_tag_hidden(vec!["Site".into()], true);
    assert_eq!(triangle_counts(&doc), every(12));
}

// MSH-2
#[test]
fn hidden_instances_and_hidden_definition_members_are_left_out() {
    let (mut doc, a, b) = two_cubes();
    let (_, first, _) = doc.make_component(&[a, b]).expect("component");
    let def = doc.instance_def(first).unwrap();
    let (second, _) = doc
        .place_instance(def, Transform::translation(Vec3::new(3.0, 0.0, 0.0)))
        .expect("place");
    assert_eq!(triangle_counts(&doc), every(48));
    // The member is hidden in every placement.
    doc.set_node_user_hidden(a, true);
    assert_eq!(triangle_counts(&doc), every(24));
    doc.set_node_user_hidden(NodeId::Instance(second), true);
    assert_eq!(triangle_counts(&doc), every(12));
    doc.set_node_user_hidden(NodeId::Instance(first), true);
    assert_eq!(triangle_counts(&doc), NOTHING);
}

// MSH-12: glTF's default material is white metal, so unpainted faces name a
// material of their own: unnamed, marked, and the matte gray Hew draws.
#[test]
fn unpainted_faces_are_written_as_marked_matte_gray() {
    let gray = serde_json::json!([0.603_827_4_f32, 0.603_827_4_f32, 0.603_827_4_f32, 1.0]);
    for (mesh, double_sided) in [(cube("Box", NONE), false), (wall("Wall", NONE, NONE), true)] {
        let (json, _) = glb(&export(&doc_of(Vec::new(), mesh), "glb"));
        let materials = json["materials"].as_array().expect("materials");
        assert_eq!(materials.len(), 1, "{json}");
        let material = &materials[0];
        assert!(material.get("name").is_none(), "{material}");
        assert_eq!(material["extras"]["hewUnpainted"], true, "{material}");
        assert_eq!(material["doubleSided"] == true, double_sided, "{material}");
        let pbr = &material["pbrMetallicRoughness"];
        let factor = pbr["baseColorFactor"].as_array().expect("baseColorFactor");
        for (got, want) in factor.iter().zip(gray.as_array().unwrap()) {
            assert!(
                (got.as_f64().unwrap() - want.as_f64().unwrap()).abs() < 1e-6,
                "{material}"
            );
        }
        assert_eq!(pbr["metallicFactor"].as_f64(), Some(0.0), "{material}");
        assert!(
            (pbr["roughnessFactor"].as_f64().unwrap() - 0.8).abs() < 1e-6,
            "{material}"
        );
        assert!(pbr.get("baseColorTexture").is_none(), "{material}");
        for prim in primitives(&json) {
            assert_eq!(prim["material"], 0, "{prim}");
        }
    }
}

/// `bytes` with its JSON chunk changed by `edit`.
fn with_json(bytes: &[u8], edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let (mut json, _) = glb(bytes);
    edit(&mut json);
    let n = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let mut chunk = serde_json::to_vec(&json).unwrap();
    while !chunk.len().is_multiple_of(4) {
        chunk.push(b' ');
    }
    let rest = &bytes[20 + n..];
    let mut out = bytes[..8].to_vec();
    out.extend_from_slice(&((20 + chunk.len() + rest.len()) as u32).to_le_bytes());
    out.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&chunk);
    out.extend_from_slice(rest);
    out
}

// The marked material is no paint only while it is still the gray Hew wrote.
#[test]
fn a_changed_unpainted_material_imports_as_paint() {
    let bytes = export(&doc_of(Vec::new(), cube("Box", NONE)), "glb");
    let changes: [(&str, Value); 3] = [
        ("baseColorFactor", serde_json::json!([1.0, 0.0, 0.0, 1.0])),
        ("baseColorFactor", serde_json::json!([1.0, 1.0, 1.0, 1.0])),
        ("metallicFactor", serde_json::json!(1.0)),
    ];
    for (key, value) in changes {
        let changed = with_json(&bytes, |json| {
            json["materials"][0]["pbrMetallicRoughness"][key] = value.clone();
        });
        let scene = reimport(&changed);
        assert_eq!(scene.materials.len(), 1, "{key} = {value}");
        assert!(mesh_materials(&scene.roots).iter().all(|&m| m == 0));
    }

    let png: &[u8] = b"\x89PNG\r\n\x1a\n";
    let textured = Material::textured(
        "Tex",
        Rgba8::rgb(0xcc, 0xcc, 0xcc),
        Texture {
            image: png.to_vec(),
            format: ImageFormat::Png,
            world_size: [1.0, 1.0],
        },
    );
    let bytes = export(&doc_of(vec![textured], cube("Box", 0)), "glb");
    let marked = with_json(&bytes, |json| {
        let material = &mut json["materials"][0];
        material["extras"]["hewUnpainted"] = true.into();
        material.as_object_mut().unwrap().remove("name");
    });
    let scene = reimport(&marked);
    assert_eq!(scene.materials.len(), 1);
    assert!(scene.materials[0].texture.is_some());
}

// Earlier releases wrote the same gray as a material named "Default" with no
// mark. Such a file imports as it did: as paint.
#[test]
fn an_unmarked_gray_material_still_imports_as_paint() {
    let bytes = export(&doc_of(Vec::new(), cube("Box", NONE)), "glb");
    let earlier = with_json(&bytes, |json| {
        let material = json["materials"][0].as_object_mut().unwrap();
        material.remove("extras");
        material.insert("name".to_string(), "Default".into());
    });
    let scene = reimport(&earlier);
    assert_eq!(scene.materials.len(), 1);
    assert_eq!(scene.materials[0].name, "Default");
    assert_eq!(scene.materials[0].color, Rgba8::rgb(0xcc, 0xcc, 0xcc));
    assert!(mesh_materials(&scene.roots).iter().all(|&m| m == 0));
}

fn reimport(bytes: &[u8]) -> ImportScene {
    gltf_import::import(bytes).expect("import").scene
}

fn mesh_materials(nodes: &[ImportNode]) -> Vec<u32> {
    nodes
        .iter()
        .flat_map(|n| match n {
            ImportNode::Mesh(m) => m.face_materials.clone(),
            ImportNode::Group { children, .. } => mesh_materials(children),
            ImportNode::Instance { .. } => Vec::new(),
        })
        .collect()
}

// MSH-12: an open surface needs a material to be drawn from both sides, and
// it still comes back unpainted.
#[test]
fn unpainted_faces_stay_unpainted_through_glb() {
    for mesh in [cube("Box", NONE), wall("Wall", NONE, NONE)] {
        let scene = reimport(&export(&doc_of(Vec::new(), mesh), "glb"));
        assert!(scene.materials.is_empty(), "{:?}", scene.materials);
        let used = mesh_materials(&scene.roots);
        assert!(!used.is_empty());
        assert!(used.iter().all(|&m| m == NONE), "{used:?}");
    }
}

// A palette material named "Default" beside unpainted faces, solid and open.
#[test]
fn a_reexport_after_import_has_one_material_named_default() {
    let named = Material::solid("Default", Rgba8::rgb(10, 20, 30));
    let mut mesh = cube("Box", NONE);
    mesh.face_materials[0] = 0;
    let first = reimport(&export(&doc_of(vec![named], mesh), "glb"));
    let mut doc = Document::new();
    doc.ingest(first, Vec::new()).expect("ingest");
    let (json, _) = glb(&export(&doc, "glb"));
    let names: Vec<_> = json["materials"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].clone())
        .collect();
    // The other is the unpainted faces' own, which has no name.
    assert_eq!(names, vec![Value::from("Default"), Value::Null]);
}

// MSH-23: every path a property points at names a prim in the layer.
#[test]
fn usdz_paths_resolve() {
    let mut mesh = cube("Materials", 0);
    mesh.face_materials[0] = NONE;
    let lines = usd_lines(&export(&doc_of(vec![red()], mesh), "usdz"));
    let mut stack: Vec<String> = Vec::new();
    let mut pending = None;
    let mut prims = std::collections::BTreeSet::new();
    let mut targets = Vec::new();
    for line in &lines {
        if let Some(rest) = line.strip_prefix("def ") {
            pending = rest.split('"').nth(1).map(str::to_string);
        } else if line == "{" {
            stack.push(pending.take().expect("a prim before its body"));
            let path = format!("/{}", stack.join("/"));
            assert!(prims.insert(path.clone()), "two prims at {path}");
        } else if line == "}" {
            stack.pop();
        } else if let Some(start) = line.find("</") {
            let target = &line[start + 1..line.rfind('>').unwrap()];
            targets.push(target.split('.').next().unwrap().to_string());
        }
    }
    assert!(!targets.is_empty());
    for target in targets {
        assert!(target.starts_with("/Root/"), "{target} is outside /Root");
        assert!(prims.contains(&target), "{target} names no prim: {prims:?}");
    }
}
