//! Failing tests for winding and reporting findings; each is ignored until its
//! finding is fixed. Run with `--ignored`.

use dae_import::{DaeScene, ImageMap, import};
use kernel::{ImportNode, MeshRecipe, Point3};

/// One node (with `transform`) over a geometry of triangles.
fn triangles(transform: &str, positions: &str, indices: &str) -> DaeScene {
    let floats = positions.split_whitespace().count();
    let tris = indices.split_whitespace().count() / 3;
    let xml = format!(
        "<?xml version=\"1.0\"?>\
         <COLLADA xmlns=\"http://www.collada.org/2005/11/COLLADASchema\" version=\"1.4.1\">\
         <asset><created>2024-01-01</created><modified>2024-01-01</modified>\
         <unit meter=\"1\"/><up_axis>Z_UP</up_axis></asset>\
         <library_geometries><geometry id=\"g\"><mesh><source id=\"p\">\
         <float_array id=\"a\" count=\"{floats}\">{positions}</float_array>\
         <technique_common><accessor source=\"#a\" count=\"{v}\" stride=\"3\">\
         <param type=\"float\"/></accessor></technique_common></source>\
         <vertices id=\"v\"><input semantic=\"POSITION\" source=\"#p\"/></vertices>\
         <triangles count=\"{tris}\"><input semantic=\"VERTEX\" source=\"#v\" offset=\"0\"/>\
         <p>{indices}</p></triangles></mesh></geometry></library_geometries>\
         <library_visual_scenes><visual_scene id=\"S\"><node>{transform}\
         <instance_geometry url=\"#g\"/></node></visual_scene></library_visual_scenes>\
         <scene><instance_visual_scene url=\"#S\"/></scene></COLLADA>",
        v = floats / 3
    );
    import(xml.as_bytes(), &ImageMap::new()).unwrap_or_else(|e| panic!("import failed: {e}"))
}

fn walk<'a>(nodes: &'a [ImportNode], out: &mut Vec<&'a MeshRecipe>) {
    for n in nodes {
        match n {
            ImportNode::Mesh(r) => out.push(r),
            ImportNode::Group { children, .. } => walk(children, out),
            ImportNode::Instance { .. } => panic!("expected only meshes"),
        }
    }
}

fn recipes(scene: &DaeScene) -> Vec<&MeshRecipe> {
    let mut out = Vec::new();
    walk(&scene.scene.roots, &mut out);
    out
}

fn corners(r: &MeshRecipe, face: usize) -> [Point3; 3] {
    [0, 1, 2].map(|i| r.positions[r.faces[face][i]])
}

#[test]
fn a_finned_box_with_one_reversed_triangle_arrives_outward() {
    let positions = "0 0 0 1 0 0 1 1 0 0 1 0 0 0 1 1 0 1 1 1 1 0 1 1 0.5 -0.5 -0.3";
    // The first triangle is reversed; the last is a fin.
    let indices = "0 2 3  0 2 1  4 5 6  4 6 7  0 1 5  0 5 4  1 2 6  1 6 5  \
                   2 3 7  2 7 6  3 0 4  3 4 7  0 1 8";
    let scene = triangles("", positions, indices);
    let r = recipes(&scene)
        .into_iter()
        .max_by_key(|r| r.faces.len())
        .expect("the box piece");
    let mut six = 0.0;
    for f in &r.faces {
        for i in 1..f.len() - 1 {
            let [a, b, c] = [f[0], f[i], f[i + 1]].map(|k| r.positions[k].to_vec());
            six += a.dot(b.cross(c));
        }
    }
    assert!(
        six > 0.0,
        "the box arrived inside-out: volume {}",
        six / 6.0
    );
}

#[test]
fn a_mirrored_node_keeps_the_front_of_its_face() {
    // A mirror across x must leave a floor facing up.
    let scene = triangles("<scale>-1 1 1</scale>", "0 0 0 1 0 0 0 1 0", "0 1 2");
    let [a, b, c] = corners(recipes(&scene)[0], 0);
    let n = (b - a).cross(c - a);
    assert!(n.z > 0.0, "the floor now faces down: {n:?}");
}

#[test]
fn a_face_too_small_to_build_is_reported() {
    // A second triangle with 0.8 micrometre legs, under the kernel's floor.
    let scene = triangles(
        "",
        "0 0 0 1 0 0 0 1 0 5 0 0 5.0000008 0 0 5 0.0000008 0",
        "0 1 2 3 4 5",
    );
    let faces: usize = recipes(&scene).iter().map(|r| r.faces.len()).sum();
    assert_eq!(faces, 1, "the tiny face is left out");
    assert!(!scene.warnings.is_empty(), "a face vanished without a word");
}
