//! Failing tests for audit findings; each is ignored until its finding is
//! fixed. Run with `--ignored`.

mod fuzz_support;

use fuzz_support::run_bounded;
use gltf_import::{GltfScene, import};
use kernel::{Document, ImportNode, MeshRecipe, Point3};

/// A `.gltf` of one triangle (positions, then u16 indices 0 1 2, in one
/// `data:` buffer) under the given accessors, nodes and scene roots.
fn gltf(accessors: &str, attribute: u32, nodes: &str, roots: &str) -> Vec<u8> {
    // [0 0 0] [1 0 0] [0 1 0] as f32, then 0 1 2 as u16.
    const DATA: &str = "AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAAABAAIA";
    format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\
         \"buffers\":[{{\"byteLength\":42,\"uri\":\"data:application/octet-stream;base64,{DATA}\"}}],\
         \"bufferViews\":[{{\"buffer\":0,\"byteLength\":36}},\
         {{\"buffer\":0,\"byteOffset\":36,\"byteLength\":6}}],\
         \"accessors\":[{accessors}],\
         \"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":{attribute}}},\"indices\":1}}]}}],\
         \"nodes\":[{nodes}],\"scenes\":[{{\"nodes\":[{roots}]}}],\"scene\":0}}"
    )
    .into_bytes()
}

const POSITIONS: &str = "{\"bufferView\":0,\"componentType\":5126,\"count\":3,\"type\":\"VEC3\",\
                         \"min\":[0,0,0],\"max\":[1,1,0]}";
const INDICES: &str = "{\"bufferView\":1,\"componentType\":5123,\"count\":3,\"type\":\"SCALAR\"}";

/// Import, and require that nothing panicked, caught or not: the wasm build
/// cannot catch a panic.
fn imports_without_panicking(bytes: Vec<u8>) {
    let input = bytes.clone();
    let ((), panics) = run_bounded("gltf-repro", &input, move || {
        let _ = import(&bytes);
    });
    assert!(panics.is_empty(), "{panics:?}");
}

#[test]
fn the_unmodified_triangle_imports() {
    let accessors = format!("{POSITIONS},{INDICES}");
    let out = import(&gltf(&accessors, 0, "{\"mesh\":0}", "0")).expect("imports");
    assert_eq!(out.scene.roots.len(), 1);
}

#[test]
fn a_float_index_accessor_is_a_typed_error_without_a_panic() {
    let indices = INDICES.replace("5123", "5126");
    let accessors = format!("{POSITIONS},{indices}");
    imports_without_panicking(gltf(&accessors, 0, "{\"mesh\":0}", "0"));
}

#[test]
fn a_position_accessor_past_the_end_is_a_typed_error_without_a_panic() {
    let accessors = format!("{POSITIONS},{INDICES}");
    imports_without_panicking(gltf(&accessors, 9, "{\"mesh\":0}", "0"));
}

#[test]
fn an_accessor_with_no_elements_imports_without_a_panic() {
    let indices = INDICES.replace("\"count\":3", "\"count\":0");
    let accessors = format!("{POSITIONS},{indices}");
    imports_without_panicking(gltf(&accessors, 0, "{\"mesh\":0}", "0"));
}

#[test]
fn nodes_listing_one_child_twice_do_not_multiply_the_geometry() {
    // Thirteen nodes, each listing the next twice; the last holds the mesh.
    let mut nodes: String = (1..13)
        .map(|n| format!("{{\"children\":[{n},{n}]}},"))
        .collect();
    nodes += "{\"mesh\":0}";
    let bytes = gltf(&format!("{POSITIONS},{INDICES}"), 0, &nodes, "0");
    let out = import(&bytes).expect("imports");
    let mut stack: Vec<&ImportNode> = out.scene.roots.iter().collect();
    let mut placed = 0;
    while let Some(node) = stack.pop() {
        match node {
            ImportNode::Group { children, .. } => stack.extend(children),
            ImportNode::Mesh(_) | ImportNode::Instance { .. } => placed += 1,
        }
    }
    assert!(
        placed <= 1000,
        "a {}-byte file placed {placed}",
        bytes.len()
    );
}

#[test]
fn a_shared_mesh_under_an_infinite_translation_leaves_a_document_that_reopens() {
    let accessors = format!("{POSITIONS},{INDICES}");
    // Nine nested scales of 1e38 overflow an f64; node 10 is a second use of
    // the mesh, which makes both uses instances.
    let mut nodes: String = (1..10)
        .map(|n| format!("{{\"scale\":[1e38,1e38,1e38],\"children\":[{n}]}},"))
        .collect();
    nodes += "{\"mesh\":0},{\"mesh\":0}";
    let out = import(&gltf(&accessors, 0, &nodes, "0,10")).expect("imports");
    let mut doc = Document::new();
    doc.ingest(out.scene, out.missing).expect("ingests");
    Document::load(&doc.save()).expect("the saved document reopens");
}

#[test]
fn an_embedded_image_without_a_mime_type_is_reported_without_a_panic() {
    let accessors = format!("{POSITIONS},{INDICES}");
    let json = String::from_utf8(gltf(&accessors, 0, "{\"mesh\":0}", "0"))
        .expect("utf-8")
        .replace(
            "\"meshes\":[{\"primitives\":[{",
            "\"images\":[{\"bufferView\":0}],\"textures\":[{\"source\":0}],\
             \"materials\":[{\"pbrMetallicRoughness\":{\"baseColorTexture\":{\"index\":0}}}],\
             \"meshes\":[{\"primitives\":[{\"material\":0,",
        );
    imports_without_panicking(json.into_bytes());
}

// ── Deduplicated findings F* ────────────────────────────────────────────────

fn b64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn f32s(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn data_buffer(bytes: &[u8]) -> String {
    format!(
        "{{\"byteLength\":{},\"uri\":\"data:application/octet-stream;base64,{}\"}}",
        bytes.len(),
        b64(bytes)
    )
}

/// A unit quad facing +Z in glTF space (Y up), textured so that the image's
/// top-left corner (TEXCOORD (0,0)) is the quad's top-left. TEXCOORD_1 is
/// TEXCOORD_0 doubled. `material` is the body of the one material; `top` is
/// extra top-level JSON ending in a comma.
fn quad(material: &str, top: &str) -> Vec<u8> {
    let mut bin = f32s(&[0., 0., 0., 1., 0., 0., 1., 1., 0., 0., 1., 0.]); // 48
    bin.extend(f32s(&[0., 1., 1., 1., 1., 0., 0., 0.])); // 32 at 48
    bin.extend(f32s(&[0., 2., 2., 2., 2., 0., 0., 0.])); // 32 at 80
    for i in [0u16, 1, 2, 0, 2, 3] {
        bin.extend(i.to_le_bytes()); // 12 at 112
    }
    format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},{top}\
         \"buffers\":[{}],\
         \"bufferViews\":[{{\"buffer\":0,\"byteLength\":48}},\
         {{\"buffer\":0,\"byteOffset\":48,\"byteLength\":32}},\
         {{\"buffer\":0,\"byteOffset\":80,\"byteLength\":32}},\
         {{\"buffer\":0,\"byteOffset\":112,\"byteLength\":12}}],\
         \"accessors\":[\
         {{\"bufferView\":0,\"componentType\":5126,\"count\":4,\"type\":\"VEC3\",\"min\":[0,0,0],\"max\":[1,1,0]}},\
         {{\"bufferView\":1,\"componentType\":5126,\"count\":4,\"type\":\"VEC2\"}},\
         {{\"bufferView\":2,\"componentType\":5126,\"count\":4,\"type\":\"VEC2\"}},\
         {{\"bufferView\":3,\"componentType\":5123,\"count\":6,\"type\":\"SCALAR\"}}],\
         \"images\":[{{\"uri\":\"data:image/png;base64,iVBORw0KGgo=\"}}],\"textures\":[{{\"source\":0}}],\
         \"materials\":[{{{material}}}],\
         \"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":0,\"TEXCOORD_0\":1,\"TEXCOORD_1\":2}},\"indices\":3,\"material\":0}}]}}],\
         \"nodes\":[{{\"mesh\":0}}],\"scenes\":[{{\"nodes\":[0]}}],\"scene\":0}}",
        data_buffer(&bin)
    )
    .into_bytes()
}

fn meshes(nodes: &[ImportNode]) -> Vec<&MeshRecipe> {
    let mut out = Vec::new();
    let mut stack: Vec<&ImportNode> = nodes.iter().collect();
    while let Some(node) = stack.pop() {
        match node {
            ImportNode::Mesh(m) => out.push(m),
            ImportNode::Group { children, .. } => stack.extend(children),
            ImportNode::Instance { .. } => {}
        }
    }
    out
}

/// The texture coordinate the single imported face gives the corner at `p`.
fn uv_at(out: &GltfScene, p: Point3) -> (f64, f64) {
    let m = meshes(&out.scene.roots)[0];
    let f = m.face_uv_frames[0].expect("the face has a picture frame");
    assert!(
        m.positions
            .iter()
            .any(|q| (q.x - p.x).abs() + (q.y - p.y).abs() + (q.z - p.z).abs() < 1e-6),
        "no corner at {p:?} in {:?}",
        m.positions
    );
    (
        f.s.x * p.x + f.s.y * p.y + f.s.z * p.z + f.u0,
        f.t.x * p.x + f.t.y * p.y + f.t.z * p.z + f.v0,
    )
}

/// Import on a bounded thread, require no panic (caught or not) and return
/// the outcome.
fn bounded_import(bytes: Vec<u8>) -> Result<GltfScene, String> {
    let input = bytes.clone();
    let (out, panics) = run_bounded("gltf-repro", &input, move || {
        import(&bytes).map_err(|e| e.to_string())
    });
    assert!(panics.is_empty(), "{panics:?}");
    out
}

#[test]
fn a_linear_base_color_factor_comes_in_as_its_srgb_color() {
    let out = import(&quad(
        "\"pbrMetallicRoughness\":{\"baseColorFactor\":[0.2158605,0.2158605,0.2158605,1]}",
        "",
    ))
    .expect("imports");
    let c = out.scene.materials[0].color;
    assert_eq!((c.r, c.g, c.b, c.a), (128, 128, 128, 255));
}

const TEXTURED: &str = "\"pbrMetallicRoughness\":{\"baseColorTexture\":{\"index\":0}}";

#[test]
#[ignore = "audit2-import F6"]
fn a_picture_comes_in_the_right_way_up() {
    let out = import(&quad(TEXTURED, "")).expect("imports");
    // Top-left of the quad (glTF +Y is Hew +Z). Hew's v = 1 is the image top.
    let (u, v) = uv_at(&out, Point3::new(0.0, 0.0, 1.0));
    assert!(
        u.abs() < 1e-6 && (v - 1.0).abs() < 1e-6,
        "top-left corner got uv ({u}, {v}), wanted (0, 1)"
    );
}

#[test]
fn a_zero_scaled_placement_is_not_kept_as_an_instance_that_cannot_be_edited() {
    let accessors = format!("{POSITIONS},{INDICES}");
    let out = import(&gltf(
        &accessors,
        0,
        "{\"mesh\":0},{\"mesh\":0,\"scale\":[0,0,0]}",
        "0,1",
    ))
    .expect("imports");
    let singular = out
        .scene
        .roots
        .iter()
        .filter(|n| matches!(n, ImportNode::Instance { pose, .. } if pose.inverse().is_err()))
        .count();
    assert_eq!(singular, 0, "placements with no inverse");
}

#[test]
fn a_byte_stride_below_the_element_size_does_not_panic() {
    let json = String::from_utf8(gltf(
        &format!("{POSITIONS},{INDICES}"),
        0,
        "{\"mesh\":0}",
        "0",
    ))
    .expect("utf-8")
    .replace("\"byteLength\":36}", "\"byteLength\":36,\"byteStride\":4}");
    imports_without_panicking(json.into_bytes());
}

#[test]
fn a_signed_byte_texture_coordinate_accessor_does_not_panic() {
    let json = String::from_utf8(quad(TEXTURED, ""))
        .expect("utf-8")
        .replace(
            "{\"bufferView\":1,\"componentType\":5126",
            "{\"bufferView\":1,\"componentType\":5120",
        );
    imports_without_panicking(json.into_bytes());
}

#[test]
fn an_image_with_neither_uri_nor_buffer_view_does_not_panic() {
    let json = String::from_utf8(quad(TEXTURED, ""))
        .expect("utf-8")
        .replace("{\"uri\":\"data:image/png;base64,iVBORw0KGgo=\"}", "{}");
    imports_without_panicking(json.into_bytes());
}

#[test]
fn a_triangle_strip_comes_in_as_geometry() {
    let json = String::from_utf8(quad(TEXTURED, ""))
        .expect("utf-8")
        .replace("\"indices\":3,", "\"mode\":5,");
    let out = bounded_import(json.into_bytes()).expect("imports");
    assert!(
        !out.scene.roots.is_empty(),
        "a strip-only file came in empty; warnings {:?}",
        out.warnings
    );
}

#[test]
fn a_triangle_fan_comes_in_as_geometry() {
    let json = String::from_utf8(quad(TEXTURED, ""))
        .expect("utf-8")
        .replace("\"indices\":3,", "\"mode\":6,");
    let out = bounded_import(json.into_bytes()).expect("imports");
    assert!(
        !out.scene.roots.is_empty(),
        "a fan-only file came in empty; warnings {:?}",
        out.warnings
    );
}

#[test]
fn lines_that_are_left_out_are_reported() {
    let json = String::from_utf8(quad(TEXTURED, ""))
        .expect("utf-8")
        .replace("\"indices\":3,", "\"mode\":1,");
    let out = bounded_import(json.into_bytes()).expect("imports");
    assert!(
        !out.scene.roots.is_empty() || !out.warnings.is_empty(),
        "lines vanished without a word"
    );
}

#[test]
fn a_picture_uses_the_texture_coordinate_set_its_material_names() {
    let out = import(&quad(
        "\"pbrMetallicRoughness\":{\"baseColorTexture\":{\"index\":0,\"texCoord\":1}}",
        "",
    ))
    .expect("imports");
    let (u, _) = uv_at(&out, Point3::new(1.0, 0.0, 0.0));
    assert!(
        (u - 2.0).abs() < 1e-6 || !out.warnings.is_empty(),
        "u = {u} from set 0, set 1 says 2; no warning"
    );
}

#[test]
fn a_texture_transform_is_applied_or_reported() {
    let out = import(&quad(
        "\"pbrMetallicRoughness\":{\"baseColorTexture\":{\"index\":0,\
         \"extensions\":{\"KHR_texture_transform\":{\"scale\":[2,2]}}}}",
        "\"extensionsUsed\":[\"KHR_texture_transform\"],",
    ))
    .expect("imports");
    let (u, _) = uv_at(&out, Point3::new(1.0, 0.0, 0.0));
    assert!(
        (u - 2.0).abs() < 1e-6 || !out.warnings.is_empty(),
        "scale 2 ignored (u = {u}) with no warning"
    );
}

#[test]
fn a_separate_bin_file_is_named_as_missing_geometry() {
    let json = String::from_utf8(gltf(
        &format!("{POSITIONS},{INDICES}"),
        0,
        "{\"mesh\":0}",
        "0",
    ))
    .expect("utf-8");
    let from = json.find("\"uri\":\"data:").expect("uri");
    let to = from + json[from..].find('}').expect("end");
    let json = format!("{}\"uri\":\"model.bin\"{}", &json[..from], &json[to..]);
    // `missing` is what the report lists as missing textures, so the buffer
    // has to be told apart in an error or a warning.
    let told = match bounded_import(json.into_bytes()) {
        Ok(out) => out.warnings,
        Err(e) => vec![e],
    };
    assert!(
        told.iter().any(|w| w.contains("model.bin")),
        "nothing says the geometry file was not loaded: {told:?}"
    );
}

#[test]
fn a_webp_picture_in_a_buffer_view_is_reported() {
    let json = String::from_utf8(quad(TEXTURED, ""))
        .expect("utf-8")
        .replace(
            "{\"uri\":\"data:image/png;base64,iVBORw0KGgo=\"}",
            "{\"bufferView\":3,\"mimeType\":\"image/webp\"}",
        );
    let out = bounded_import(json.into_bytes()).expect("imports");
    assert!(
        !out.missing.is_empty() || !out.warnings.is_empty(),
        "the picture was dropped without a word"
    );
}

#[test]
fn an_unsupported_data_uri_picture_is_not_named_by_its_whole_payload() {
    let uri = format!("data:image/webp;base64,{}", "A".repeat(4000));
    let json = String::from_utf8(quad(TEXTURED, ""))
        .expect("utf-8")
        .replace("data:image/png;base64,iVBORw0KGgo=", &uri);
    let out = bounded_import(json.into_bytes()).expect("imports");
    let longest = out.missing.iter().map(String::len).max().unwrap_or(0);
    assert!(
        longest <= 200,
        "a report entry is {longest} characters long"
    );
}

#[test]
#[ignore = "audit2-import F54"]
fn a_required_material_extension_does_not_stop_the_geometry() {
    let json = quad(
        "\"extensions\":{\"KHR_materials_unlit\":{}}",
        "\"extensionsUsed\":[\"KHR_materials_unlit\"],\
         \"extensionsRequired\":[\"KHR_materials_unlit\"],",
    );
    let out = bounded_import(json).expect("a readable mesh imports");
    assert!(!out.scene.roots.is_empty());
}

#[test]
#[ignore = "audit2-import F64"]
fn geometry_in_a_second_scene_is_imported_or_reported() {
    let json = String::from_utf8(gltf(
        &format!("{POSITIONS},{INDICES}"),
        0,
        "{\"name\":\"first\"},{\"mesh\":0}",
        "0",
    ))
    .expect("utf-8")
    .replace(
        "\"scenes\":[{\"nodes\":[0]}]",
        "\"scenes\":[{\"nodes\":[0]},{\"nodes\":[1]}]",
    );
    let out = bounded_import(json.into_bytes()).expect("imports");
    assert!(
        !out.scene.roots.is_empty() || !out.warnings.is_empty(),
        "the only mesh vanished without a word"
    );
}

#[test]
#[ignore = "audit2-import F64"]
fn a_skinned_mesh_is_posed_by_its_joints_or_reported() {
    // Node 0 is skinned and translated; its one joint (node 1) is at the
    // origin. glTF says the joints place a skinned mesh, not its own node.
    let json = String::from_utf8(gltf(
        &format!("{POSITIONS},{INDICES}"),
        0,
        "{\"mesh\":0,\"skin\":0,\"translation\":[5,0,0]},{}",
        "0,1",
    ))
    .expect("utf-8")
    .replace("\"meshes\":", "\"skins\":[{\"joints\":[1]}],\"meshes\":");
    let out = bounded_import(json.into_bytes()).expect("imports");
    let max_x = meshes(&out.scene.roots)
        .iter()
        .flat_map(|m| m.positions.iter().map(|p| p.x))
        .fold(f64::MIN, f64::max);
    assert!(
        max_x < 2.0 || !out.warnings.is_empty(),
        "the skinned mesh reaches x = {max_x} with no warning"
    );
}

#[test]
#[ignore = "audit2-import F67"]
fn vertex_colors_that_are_dropped_are_reported() {
    let json = String::from_utf8(gltf(
        &format!("{POSITIONS},{INDICES}"),
        0,
        "{\"mesh\":0}",
        "0",
    ))
    .expect("utf-8")
    // The positions double as colors.
    .replace("\"POSITION\":0}", "\"POSITION\":0,\"COLOR_0\":0}");
    let out = bounded_import(json.into_bytes()).expect("imports");
    assert!(
        !out.scene.materials.is_empty() || !out.warnings.is_empty(),
        "vertex colors vanished without a word"
    );
}

#[test]
#[ignore = "audit2-import F68"]
fn materials_that_look_alike_keep_their_names() {
    let out = import(&quad("\"name\":\"Walls\"},{\"name\":\"Trim\"", "")).expect("imports");
    let names: Vec<&str> = out
        .scene
        .materials
        .iter()
        .map(|m| m.name.as_str())
        .collect();
    assert!(
        names.contains(&"Trim") || out.warnings.iter().any(|w| w.contains("Trim")),
        "material names now {names:?}"
    );
}

#[test]
#[ignore = "audit2-import F69"]
fn an_opaque_material_ignores_its_alpha() {
    let out = import(&quad(
        "\"pbrMetallicRoughness\":{\"baseColorFactor\":[1,0,0,0.3]}",
        "",
    ))
    .expect("imports");
    assert_eq!(out.scene.materials[0].color.a, 255);
}

#[test]
fn triangles_are_not_made_up_when_the_index_buffer_is_unavailable() {
    let json = String::from_utf8(gltf(
        &format!("{POSITIONS},{INDICES}"),
        0,
        "{\"mesh\":0}",
        "0",
    ))
    .expect("utf-8")
    .replace(
        "\"}],\"bufferViews\"",
        "\"},{\"byteLength\":6,\"uri\":\"indices.bin\"}],\"bufferViews\"",
    )
    .replace(
        "{\"buffer\":0,\"byteOffset\":36,",
        "{\"buffer\":1,\"byteOffset\":0,",
    );
    if let Ok(out) = bounded_import(json.into_bytes()) {
        assert!(
            meshes(&out.scene.roots).is_empty(),
            "faces were built without the file's indices"
        );
    }
}

#[test]
fn a_triangle_with_a_corner_that_is_not_a_number_is_reported() {
    let mut bin = f32s(&[0., 0., 0., 1., 0., 0., 0., 1., 0., f32::NAN, 0., 0.]);
    for i in [0u16, 1, 2, 0, 1, 3] {
        bin.extend(i.to_le_bytes());
    }
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"buffers\":[{}],\
         \"bufferViews\":[{{\"buffer\":0,\"byteLength\":48}},\
         {{\"buffer\":0,\"byteOffset\":48,\"byteLength\":12}}],\
         \"accessors\":[{{\"bufferView\":0,\"componentType\":5126,\"count\":4,\"type\":\"VEC3\",\
         \"min\":[0,0,0],\"max\":[1,1,0]}},\
         {{\"bufferView\":1,\"componentType\":5123,\"count\":6,\"type\":\"SCALAR\"}}],\
         \"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":0}},\"indices\":1}}]}}],\
         \"nodes\":[{{\"mesh\":0}}],\"scenes\":[{{\"nodes\":[0]}}]}}",
        data_buffer(&bin)
    );
    let out = bounded_import(json.into_bytes()).expect("imports");
    assert_eq!(meshes(&out.scene.roots)[0].faces.len(), 1);
    assert!(
        out.warnings
            .iter()
            .any(|w| w.contains("1 face was left out")),
        "{:?}",
        out.warnings
    );
}

#[test]
fn an_index_range_past_the_end_of_its_data_leaves_the_part_out_with_a_warning() {
    let accessors = format!(
        "{POSITIONS},{}",
        INDICES.replace("\"count\":3", "\"count\":30")
    );
    let out = import(&gltf(&accessors, 0, "{\"mesh\":0}", "0")).expect("imports");
    assert!(meshes(&out.scene.roots).is_empty());
    assert!(
        out.warnings.iter().any(|w| w.contains("not in the file")),
        "{:?}",
        out.warnings
    );
}

#[test]
fn a_note_repeated_by_many_meshes_is_capped_with_a_count() {
    let mesh_list: Vec<String> = (0..20)
        .map(|_| {
            "{\"primitives\":[{\"attributes\":{\"POSITION\":0},\"indices\":1},\
             {\"attributes\":{\"POSITION\":0},\"mode\":1}]}"
                .to_string()
        })
        .collect();
    let nodes: Vec<String> = (0..20).map(|i| format!("{{\"mesh\":{i}}}")).collect();
    let roots: Vec<String> = (0..20).map(|i| i.to_string()).collect();
    let json = String::from_utf8(gltf(
        &format!("{POSITIONS},{INDICES}"),
        0,
        &nodes.join(","),
        &roots.join(","),
    ))
    .expect("utf-8");
    let from = json.find("\"meshes\":[").expect("meshes");
    let to = json.find("\"nodes\":[").expect("nodes");
    let json = format!(
        "{}\"meshes\":[{}],{}",
        &json[..from],
        mesh_list.join(","),
        &json[to..]
    );
    let out = import(json.as_bytes()).expect("imports");
    let lines: Vec<_> = out
        .warnings
        .iter()
        .filter(|w| w.contains("lines and points"))
        .collect();
    assert_eq!(lines.len(), 9, "{lines:?}");
    assert!(lines[8].starts_with("12 more meshes"), "{lines:?}");
}

#[test]
fn many_data_files_that_were_not_loaded_are_capped_with_a_count() {
    let buffers: Vec<String> = (0..20)
        .map(|i| format!("{{\"byteLength\":1,\"uri\":\"part{i}.bin\"}}"))
        .collect();
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"buffers\":[{}]}}",
        buffers.join(",")
    );
    let out = import(json.as_bytes()).expect("imports");
    assert_eq!(out.warnings.len(), 9, "{:?}", out.warnings);
    assert!(out.warnings[8].starts_with("12 more data files"));
}

#[test]
fn a_sparse_accessor_with_no_view_may_hold_more_elements_than_the_file_has_bytes() {
    // The base is all zeros; the sparse values give three corners.
    let positions = "{\"componentType\":5126,\"count\":100000,\"type\":\"VEC3\",\
                     \"min\":[0,0,0],\"max\":[1,1,0],\"sparse\":{\"count\":3,\
                     \"indices\":{\"bufferView\":1,\"componentType\":5123},\
                     \"values\":{\"bufferView\":0}}}";
    let accessors = format!("{positions},{INDICES}");
    let out = import(&gltf(&accessors, 0, "{\"mesh\":0}", "0")).expect("imports");
    assert_eq!(meshes(&out.scene.roots).len(), 1, "{:?}", out.warnings);
}

/// Twenty primitives, one mesh each, naming one viewless sparse accessor.
fn viewless_uses(count: usize) -> Vec<u8> {
    let positions = format!(
        "{{\"componentType\":5126,\"count\":{count},\"type\":\"VEC3\",\
         \"min\":[0,0,0],\"max\":[1,1,0],\"sparse\":{{\"count\":3,\
         \"indices\":{{\"bufferView\":1,\"componentType\":5123}},\
         \"values\":{{\"bufferView\":0}}}}}}"
    );
    let nodes: Vec<String> = (0..20).map(|i| format!("{{\"mesh\":{i}}}")).collect();
    let roots: Vec<String> = (0..20).map(|i| i.to_string()).collect();
    let json = String::from_utf8(gltf(
        &format!("{positions},{INDICES}"),
        0,
        &nodes.join(","),
        &roots.join(","),
    ))
    .expect("utf-8");
    let mesh = "{\"primitives\":[{\"attributes\":{\"POSITION\":0},\"indices\":1}]}";
    json.replace(mesh, &[mesh; 20].join(",")).into_bytes()
}

#[test]
fn elements_with_no_data_behind_them_are_bounded_for_the_whole_file() {
    let out = import(&viewless_uses(300_000)).expect("imports");
    assert_eq!(meshes(&out.scene.roots).len(), 3, "{:?}", out.warnings);
    let notes: Vec<_> = out
        .warnings
        .iter()
        .filter(|w| w.contains("than it holds"))
        .collect();
    assert_eq!(notes.len(), 9, "{:?}", out.warnings);
    // A file within the bound keeps every mesh.
    let out = import(&viewless_uses(50_000)).expect("imports");
    assert_eq!(meshes(&out.scene.roots).len(), 20, "{:?}", out.warnings);
}

#[test]
fn a_loss_in_a_mesh_used_many_times_is_counted_once() {
    // Only points: no shared definition is made, so each node reads the mesh
    // again.
    let nodes: Vec<String> = (0..20).map(|_| "{\"mesh\":0}".to_string()).collect();
    let roots: Vec<String> = (0..20).map(|i| i.to_string()).collect();
    let json = String::from_utf8(gltf(
        &format!("{POSITIONS},{INDICES}"),
        0,
        &nodes.join(","),
        &roots.join(","),
    ))
    .expect("utf-8")
    .replace(
        "\"primitives\":[",
        "\"primitives\":[{\"attributes\":{\"POSITION\":0},\"mode\":1}],\"x\":[",
    );
    let out = import(json.as_bytes()).expect("imports");
    let lines: Vec<_> = out
        .warnings
        .iter()
        .filter(|w| w.contains("lines and points"))
        .collect();
    assert_eq!(lines.len(), 1, "{:?}", out.warnings);
}

#[test]
fn texture_coordinates_past_the_shared_limit_lose_only_picture_placement() {
    let uvs = "{\"componentType\":5126,\"count\":3000000,\"type\":\"VEC2\",\
               \"sparse\":{\"count\":3,\"indices\":{\"bufferView\":1,\
               \"componentType\":5123},\"values\":{\"bufferView\":0}}}";
    let json = String::from_utf8(gltf(
        &format!("{POSITIONS},{INDICES},{uvs}"),
        0,
        "{\"mesh\":0}",
        "0",
    ))
    .expect("utf-8")
    .replace("\"POSITION\":0", "\"POSITION\":0,\"TEXCOORD_0\":2");
    let out = import(json.as_bytes()).expect("imports");
    assert_eq!(meshes(&out.scene.roots).len(), 1, "{:?}", out.warnings);
    let said = |part: &str| out.warnings.iter().any(|w| w.contains(part));
    assert!(said("picture placement was left out"), "{:?}", out.warnings);
    assert!(!said("part of the mesh"), "{:?}", out.warnings);
}
