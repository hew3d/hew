//! What an import does with the parts of a glTF file Hew does not read:
//! required extensions, further scenes, skins, and material names and alpha.

use gltf_import::{GltfScene, import};
use kernel::ImportNode;

/// One triangle: `material` is the body of material 0, `extra` more top-level
/// members, each followed by a comma.
fn triangle(generator: &str, extra: &str, materials: &str, nodes: &str, scenes: &str) -> String {
    // [0 0 0] [1 0 0] [0 1 0] as f32, then 0 1 2 as u16.
    const DATA: &str = "AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAAABAAIA";
    format!(
        "{{\"asset\":{{\"version\":\"2.0\"{generator}}},{extra}\
         \"buffers\":[{{\"byteLength\":42,\"uri\":\"data:application/octet-stream;base64,{DATA}\"}}],\
         \"bufferViews\":[{{\"buffer\":0,\"byteLength\":36}},\
         {{\"buffer\":0,\"byteOffset\":36,\"byteLength\":6}}],\
         \"accessors\":[{{\"bufferView\":0,\"componentType\":5126,\"count\":3,\"type\":\"VEC3\",\
         \"min\":[0,0,0],\"max\":[1,1,0]}},\
         {{\"bufferView\":1,\"componentType\":5123,\"count\":3,\"type\":\"SCALAR\"}}],\
         \"materials\":[{materials}],\
         \"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":0}},\"indices\":1,\"material\":0}}]}}],\
         \"nodes\":[{nodes}],\"scenes\":[{scenes}],\"scene\":0}}"
    )
}

fn plain(extra: &str, materials: &str) -> String {
    triangle("", extra, materials, "{\"mesh\":0}", "{\"nodes\":[0]}")
}

fn read(json: String) -> GltfScene {
    import(json.as_bytes()).unwrap_or_else(|e| panic!("{e}"))
}

fn said(out: &GltfScene, words: &str) -> bool {
    out.warnings.iter().any(|w| w.contains(words))
}

#[test]
fn a_required_appearance_extension_is_named_in_the_report() {
    let out = read(plain(
        "\"extensionsUsed\":[\"KHR_materials_clearcoat\"],\
         \"extensionsRequired\":[\"KHR_materials_clearcoat\"],",
        "{}",
    ));
    assert!(said(&out, "KHR_materials_clearcoat"), "{:?}", out.warnings);
}

#[test]
fn a_required_extension_that_may_change_the_shape_still_refuses() {
    for name in [
        "KHR_draco_mesh_compression",
        "EXT_meshopt_compression",
        "KHR_mesh_quantization",
        "EXT_mesh_gpu_instancing",
        "VENDOR_unknown",
    ] {
        for list in [
            format!("\"{name}\""),
            format!("\"KHR_materials_unlit\",\"{name}\""),
        ] {
            let json = plain(
                &format!("\"extensionsUsed\":[{list}],\"extensionsRequired\":[{list}],"),
                "{}",
            );
            assert!(import(json.as_bytes()).is_err(), "{list}");
        }
    }
}

#[test]
fn a_required_picture_format_leaves_the_picture_out_and_says_so() {
    let out = read(plain(
        "\"extensionsUsed\":[\"EXT_texture_webp\"],\
         \"extensionsRequired\":[\"EXT_texture_webp\"],\
         \"images\":[{\"uri\":\"wood.webp\"}],\
         \"textures\":[{\"extensions\":{\"EXT_texture_webp\":{\"source\":0}}}],",
        "{\"pbrMetallicRoughness\":{\"baseColorTexture\":{\"index\":0}}}",
    ));
    assert_eq!(out.scene.roots.len(), 1);
    assert_eq!(out.missing, vec!["wood.webp".to_string()]);
}

#[test]
fn parts_of_every_scene_come_in_and_a_shared_root_comes_in_once() {
    let out = read(triangle(
        "",
        "",
        "{}",
        "{\"mesh\":0},{\"mesh\":0}",
        "{\"nodes\":[0]},{\"nodes\":[0,1]}",
    ));
    assert_eq!(out.scene.roots.len(), 2);
    assert!(
        out.scene
            .roots
            .iter()
            .all(|n| matches!(n, ImportNode::Instance { .. }))
    );
    assert!(said(&out, "more than one scene"), "{:?}", out.warnings);
    assert!(!said(&out, "more than once"), "{:?}", out.warnings);
}

#[test]
fn a_second_scene_that_adds_nothing_is_not_mentioned() {
    let out = read(triangle(
        "",
        "",
        "{}",
        "{\"mesh\":0}",
        "{\"nodes\":[0]},{\"nodes\":[0]}",
    ));
    assert_eq!(out.scene.roots.len(), 1);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
}

#[test]
fn a_skinned_mesh_is_placed_and_reported() {
    let out = read(triangle(
        "",
        "\"skins\":[{\"joints\":[1]}],",
        "{}",
        "{\"mesh\":0,\"skin\":0},{}",
        "{\"nodes\":[0,1]}",
    ));
    assert_eq!(out.scene.roots.len(), 1);
    assert!(said(&out, "without their pose"), "{:?}", out.warnings);
}

const GLASS: &str = "{\"pbrMetallicRoughness\":{\"baseColorFactor\":[1,0,0,0.5]}}";

/// Releases that measured `v` from the bottom wrote translucent materials
/// without `alphaMode`, so theirs is read from the factor.
#[test]
fn a_translucent_material_from_an_older_hew_stays_translucent() {
    let old = read(triangle(
        ",\"generator\":\"Hew 1.5.2\"",
        "",
        GLASS,
        "{\"mesh\":0}",
        "{\"nodes\":[0]}",
    ));
    assert_eq!(old.scene.materials[0].color.a, 128);
    let other = read(plain("", GLASS));
    assert_eq!(other.scene.materials[0].color.a, 255);
    let blend = read(plain(
        "",
        &GLASS.replacen('{', "{\"alphaMode\":\"BLEND\",", 1),
    ));
    assert_eq!(blend.scene.materials[0].color.a, 128);
}

fn name_notices(out: &GltfScene) -> Vec<&str> {
    out.warnings
        .iter()
        .filter(|w| w.contains("were merged"))
        .map(String::as_str)
        .collect()
}

fn names(out: &GltfScene) -> Vec<&str> {
    out.scene
        .materials
        .iter()
        .map(|m| m.name.as_str())
        .collect()
}

const RED: &str = "\"pbrMetallicRoughness\":{\"baseColorFactor\":[1,0,0,1]}";

/// The first material of a look in the file is the one kept, and one notice
/// covers every name given up, whatever it merged into.
#[test]
fn one_notice_names_each_kept_material_and_the_names_folded_into_it() {
    let out = read(plain(
        "",
        &format!(
            "{{\"name\":\"Walls\"}},{{\"name\":\"Roof\",{RED}}},{{\"name\":\"Trim\"}},\
             {{\"name\":\"Gutter\",{RED}}},{{\"name\":\"Base\"}},{{\"name\":\"Trim\"}},{{}}"
        ),
    ));
    assert_eq!(names(&out), ["Walls", "Roof"]);
    assert_eq!(
        name_notices(&out),
        [
            "materials that look the same were merged, so 3 names were not kept: \
          'Walls' (also 'Trim', 'Base'); 'Roof' (also 'Gutter')"
        ]
    );
}

#[test]
fn one_name_given_up_is_counted_in_the_singular() {
    let out = read(plain("", "{},{\"name\":\"Trim\"}"));
    assert_eq!(names(&out), ["material_0"]);
    assert_eq!(
        name_notices(&out),
        [
            "materials that look the same were merged, so 1 name was not kept: \
          'material_0' (also 'Trim')"
        ]
    );
}

#[test]
fn a_long_list_of_names_given_up_is_cut_off() {
    let materials: Vec<String> = (0..12).map(|i| format!("{{\"name\":\"m{i}\"}}")).collect();
    let out = read(plain("", &materials.join(",")));
    assert_eq!(
        name_notices(&out),
        [
            "materials that look the same were merged, so 11 names were not kept: \
          'm0' (also 'm1', 'm2', 'm3', 'm4', 'm5', 'm6', 'm7', 'm8') and 3 more"
        ]
    );
}

/// Merging look-alikes that share a name, or have none, gives nothing up.
#[test]
fn a_merge_that_gives_up_no_name_is_not_mentioned() {
    for materials in [
        "{},{}",
        "{\"name\":\"A\"},{\"name\":\"A\"}",
        "{\"name\":\"A\"},{},{\"name\":\"\"}",
    ] {
        let out = read(plain("", materials));
        assert_eq!(out.scene.materials.len(), 1, "{materials}");
        assert!(out.warnings.is_empty(), "{materials}: {:?}", out.warnings);
    }
}
