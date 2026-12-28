//! What the importer hands the mesh heal, and what it says afterward.

use dae_import::{DaeScene, ImageMap, import};
use kernel::{ImportNode, ImportScene, MeshRecipe};

/// A file with one geometry of `positions` and the `triangles` over them
/// (vertex and picture-position index per corner), placed once.
fn one_mesh(positions: &str, uvs: &str, triangles: &[[usize; 6]]) -> DaeScene {
    let source = |id: &str, values: &str, stride: usize| {
        let n = values.split_whitespace().count();
        let params = "<param type=\"float\"/>".repeat(stride);
        format!(
            "<source id=\"{id}\"><float_array id=\"{id}a\" count=\"{n}\">{values}</float_array>\
             <technique_common><accessor source=\"#{id}a\" count=\"{}\" stride=\"{stride}\">\
             {params}</accessor></technique_common></source>",
            n / stride
        )
    };
    let p: Vec<String> = triangles
        .iter()
        .flatten()
        .map(ToString::to_string)
        .collect();
    let xml = format!(
        "<?xml version=\"1.0\"?>\
         <COLLADA xmlns=\"http://www.collada.org/2005/11/COLLADASchema\" version=\"1.4.1\">\
         <asset><created>2024-01-01</created><modified>2024-01-01</modified>\
         <unit meter=\"1\"/><up_axis>Z_UP</up_axis></asset>\
         <library_geometries><geometry id=\"g\"><mesh>{}{}\
         <vertices id=\"v\"><input semantic=\"POSITION\" source=\"#p\"/></vertices>\
         <triangles count=\"{}\"><input semantic=\"VERTEX\" source=\"#v\" offset=\"0\"/>\
         <input semantic=\"TEXCOORD\" source=\"#t\" offset=\"1\"/><p>{}</p></triangles>\
         </mesh></geometry></library_geometries>\
         <library_visual_scenes><visual_scene id=\"s\"><node id=\"a\">\
         <instance_geometry url=\"#g\"/></node></visual_scene></library_visual_scenes>\
         <scene><instance_visual_scene url=\"#s\"/></scene></COLLADA>",
        source("p", positions, 3),
        source("t", uvs, 2),
        triangles.len(),
        p.join(" "),
    );
    import(xml.as_bytes(), &ImageMap::new()).expect("parses")
}

fn meshes(scene: &ImportScene) -> Vec<&MeshRecipe> {
    fn walk<'a>(node: &'a ImportNode, out: &mut Vec<&'a MeshRecipe>) {
        match node {
            ImportNode::Mesh(m) => out.push(m),
            ImportNode::Group { children, .. } => children.iter().for_each(|c| walk(c, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    scene.roots.iter().for_each(|n| walk(n, &mut out));
    out
}

#[test]
fn an_untextured_flat_side_comes_in_as_one_face() {
    let out = one_mesh(
        "0 0 0 1 0 0 1 1 0 0 1 0",
        "0 0 1 0 1 1 5 7 9 2 3 8",
        &[[0, 0, 1, 1, 2, 2], [0, 3, 2, 4, 3, 5]],
    );
    let meshes = meshes(&out.scene);
    assert_eq!(meshes.len(), 1);
    assert_eq!(meshes[0].faces.len(), 1, "{:?}", meshes[0].faces);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
}

#[test]
fn a_part_joined_only_in_part_says_so() {
    // Triangle i has i points of the others inside its edge on one line.
    let n = 1000;
    let mut positions = "0 0 0 0 1 0".to_string();
    for i in 1..=n {
        positions.push_str(&format!(" {} 0 0", i as f64 * 20e-6));
    }
    let triangles: Vec<[usize; 6]> = (0..n).map(|i| [0, 0, i + 2, 0, 1, 0]).collect();
    let out = one_mesh(&positions, "0 0", &triangles);
    assert_eq!(
        meshes(&out.scene)
            .iter()
            .map(|m| m.faces.len())
            .sum::<usize>(),
        n
    );
    assert!(
        out.warnings.iter().any(|w| w.starts_with("'a' had ")
            && w.contains("faces that were not joined to every point along their edges")),
        "{:?}",
        out.warnings
    );
}
