//! A COLLADA file whose `<node>` hierarchy nests very deeply must import: no
//! stack overflow, no depth limit, no refusal. Depth is bounded by memory only.

use dae_import::{DaeScene, ImageMap, import};
use kernel::Document;

const BOX: &str = r##"<geometry id="B" name="B"><mesh>
<source id="B-p"><float_array id="B-pa" count="24">0 0 0 1 0 0 1 1 0 0 1 0 0 0 1 1 0 1 1 1 1 0 1 1</float_array>
<technique_common><accessor source="#B-pa" count="8" stride="3"><param name="X" type="float"/><param name="Y" type="float"/><param name="Z" type="float"/></accessor></technique_common></source>
<vertices id="B-v"><input semantic="POSITION" source="#B-p"/></vertices>
<polylist count="6"><input semantic="VERTEX" source="#B-v" offset="0"/><vcount>4 4 4 4 4 4</vcount>
<p>0 3 2 1 4 5 6 7 0 1 5 4 1 2 6 5 2 3 7 6 3 0 4 7</p></polylist></mesh></geometry>"##;

/// A chain of `depth` nested nodes, each the only child of the one above.
/// The top, middle and deepest nodes each carry the box.
fn chain(depth: usize) -> String {
    let marks = [0, depth / 2, depth - 1];
    let mut s = String::new();
    for i in 0..depth {
        s.push_str(&format!(
            "<node id=\"n{i}\" name=\"n{i}\"><translate>1 0 0</translate>"
        ));
        if marks.contains(&i) {
            s.push_str("<instance_geometry url=\"#B\"/>");
        }
    }
    for _ in 0..depth {
        s.push_str("</node>");
    }
    s
}

fn dae(visual: &str, library: &str) -> Vec<u8> {
    format!(
        r##"<?xml version="1.0" encoding="utf-8"?>
<COLLADA xmlns="http://www.collada.org/2005/11/COLLADASchema" version="1.4.1">
<asset><created>2024-01-01</created><modified>2024-01-01</modified><unit name="meter" meter="1.0"/><up_axis>Z_UP</up_axis></asset>
<library_geometries>{BOX}</library_geometries>
<library_nodes>{library}</library_nodes>
<library_visual_scenes><visual_scene id="S" name="S">{visual}</visual_scene></library_visual_scenes>
<scene><instance_visual_scene url="#S"/></scene>
</COLLADA>"##
    )
    .into_bytes()
}

fn min_x(obj: &kernel::Object) -> f64 {
    obj.vertices()
        .values()
        .map(|v| v.position.x)
        .fold(f64::INFINITY, f64::min)
}

fn object_count(bytes: &[u8]) -> usize {
    let DaeScene {
        scene,
        textures_missing,
        ..
    } = import(bytes, &ImageMap::new()).expect("import");
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, textures_missing).expect("ingest");
    report.objects_created
}

/// The box offsets, sorted, after import into a document: world objects
/// for a scene chain.
fn scene_box_xs(bytes: &[u8]) -> Vec<f64> {
    let DaeScene {
        scene,
        textures_missing,
        ..
    } = import(bytes, &ImageMap::new()).expect("import");
    let mut doc = Document::new();
    doc.ingest(scene, textures_missing).expect("ingest");
    let mut xs: Vec<f64> = doc
        .visible_object_ids()
        .into_iter()
        .map(|id| min_x(doc.object(id).expect("object")))
        .collect();
    xs.sort_by(f64::total_cmp);
    xs
}

fn scene_chain(depth: usize) {
    let bytes = dae(&chain(depth), "");
    assert_eq!(object_count(&bytes), 3, "visual scene, depth {depth}");
    // Parent-to-child composition at depth: every node steps one unit along
    // x, so the boxes sit in the ratio (depth/2) : (depth-1).
    let xs = scene_box_xs(&bytes);
    assert!(
        xs[1] > xs[0],
        "depth {depth}: middle box beside the top one"
    );
    let unit = (xs[1] - xs[0]) / (depth / 2) as f64;
    let want = unit * (depth - 1) as f64;
    assert!(
        ((xs[2] - xs[0]) - want).abs() <= want.abs() * 1e-9 + 1e-6,
        "depth {depth}: deepest box at {} not {want}",
        xs[2] - xs[0]
    );
}

/// The deep chain lives in a library node (a component definition) that the
/// scene places once: the three boxes become the definition's members.
fn definition_chain(depth: usize) {
    let lib = chain(depth).replacen("<node id=\"n0\"", "<node id=\"Def\"", 1);
    let visual = r##"<node id="P" name="P"><instance_node url="#Def"/></node>"##;
    let bytes = dae(visual, &lib);
    assert_eq!(object_count(&bytes), 3, "definition, depth {depth}");
    // The definition's meshes carry the composed offsets (raw units): node i
    // sits i + 1 units along x (its own step included).
    let DaeScene { scene, .. } = import(&bytes, &ImageMap::new()).expect("import");
    let xs: Vec<f64> = scene.defs[0]
        .mesh_recipes()
        .map(|m| {
            m.positions
                .iter()
                .map(|p| p.x)
                .fold(f64::INFINITY, f64::min)
        })
        .collect();
    let want = [1.0, (depth / 2 + 1) as f64, depth as f64];
    assert_eq!(xs.len(), 3, "definition, depth {depth}: mesh count");
    for (got, want) in xs.iter().zip(want) {
        assert!(
            (got - want).abs() < 1e-6,
            "definition, depth {depth}: box at {got}, wanted {want}"
        );
    }
}

#[test]
fn scene_nests_200_levels() {
    scene_chain(200);
}
#[test]
fn scene_nests_5000_levels() {
    scene_chain(5_000);
}
#[test]
fn scene_nests_100000_levels() {
    scene_chain(100_000);
}
#[test]
fn definition_nests_200_levels() {
    definition_chain(200);
}
#[test]
fn definition_nests_5000_levels() {
    definition_chain(5_000);
}
#[test]
fn definition_nests_100000_levels() {
    definition_chain(100_000);
}
