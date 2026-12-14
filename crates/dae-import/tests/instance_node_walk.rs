//! The `<instance_node>` flattening of library nodes (a definition that places
//! other definitions): the cycle guard, a definition placing another, a
//! diamond, and a long chain. The walk is iterative; these pin its order and
//! positions, which match the recursive walk it replaced.

use dae_import::{DaeScene, ImageMap, import};

const BOX: &str = r##"<geometry id="B" name="B"><mesh>
<source id="B-p"><float_array id="B-pa" count="24">0 0 0 1 0 0 1 1 0 0 1 0 0 0 1 1 0 1 1 1 1 0 1 1</float_array>
<technique_common><accessor source="#B-pa" count="8" stride="3"><param name="X" type="float"/><param name="Y" type="float"/><param name="Z" type="float"/></accessor></technique_common></source>
<vertices id="B-v"><input semantic="POSITION" source="#B-p"/></vertices>
<polylist count="6"><input semantic="VERTEX" source="#B-v" offset="0"/><vcount>4 4 4 4 4 4</vcount>
<p>0 3 2 1 4 5 6 7 0 1 5 4 1 2 6 5 2 3 7 6 3 0 4 7</p></polylist></mesh></geometry>"##;

const GEOM: &str = r##"<instance_geometry url="#B"/>"##;

fn dae(library: &str) -> Vec<u8> {
    format!(
        r##"<?xml version="1.0" encoding="utf-8"?>
<COLLADA xmlns="http://www.collada.org/2005/11/COLLADASchema" version="1.4.1">
<asset><created>2024-01-01</created><modified>2024-01-01</modified><unit name="meter" meter="1.0"/><up_axis>Z_UP</up_axis></asset>
<library_geometries>{BOX}</library_geometries>
<library_nodes>{library}</library_nodes>
<library_visual_scenes><visual_scene id="S" name="S"></visual_scene></library_visual_scenes>
<scene><instance_visual_scene url="#S"/></scene>
</COLLADA>"##
    )
    .into_bytes()
}

/// The (mesh name, min x) list of the definition named `def`, in order.
fn def_meshes(bytes: &[u8], def: &str) -> Vec<(String, f64)> {
    let DaeScene { scene, .. } = import(bytes, &ImageMap::new()).expect("import");
    let d = scene
        .defs
        .iter()
        .find(|d| d.name.as_deref() == Some(def))
        .unwrap_or_else(|| panic!("definition {def}"));
    d.mesh_recipes()
        .map(|m| {
            (
                m.name.clone(),
                m.positions
                    .iter()
                    .map(|p| p.x)
                    .fold(f64::INFINITY, f64::min),
            )
        })
        .collect()
}

fn check(got: Vec<(String, f64)>, want: &[(&str, f64)]) {
    let got: Vec<(&str, f64)> = got.iter().map(|(n, x)| (n.as_str(), *x)).collect();
    assert_eq!(got.len(), want.len(), "{got:?}");
    for (g, w) in got.iter().zip(want) {
        assert_eq!(g.0, w.0, "{got:?}");
        assert!((g.1 - w.1).abs() < 1e-6, "{got:?} vs {want:?}");
    }
}

#[test]
fn library_node_cycle_terminates_with_each_node_once_per_path() {
    // A places B, B places A. A walk from A visits A, then B, then A again
    // (the root is not on the guard's path at the start), and stops there
    // because B is still an ancestor.
    let lib = format!(
        r##"<node id="A"><translate>1 0 0</translate>{GEOM}<instance_node url="#B"/></node>
<node id="B"><translate>10 0 0</translate>{GEOM}<instance_node url="#A"/></node>"##
    );
    let bytes = dae(&lib);
    check(
        def_meshes(&bytes, "A"),
        &[("A", 1.0), ("B", 11.0), ("A", 12.0)],
    );
    check(
        def_meshes(&bytes, "B"),
        &[("B", 10.0), ("A", 11.0), ("B", 21.0)],
    );
}

#[test]
fn a_definition_places_another_definition() {
    // A door (D) with a handle (H) nested inside it.
    let lib = format!(
        r##"<node id="D"><translate>5 0 0</translate>{GEOM}<instance_node url="#H"/></node>
<node id="H"><translate>2 0 0</translate>{GEOM}</node>"##
    );
    let bytes = dae(&lib);
    check(def_meshes(&bytes, "D"), &[("D", 5.0), ("H", 7.0)]);
    check(def_meshes(&bytes, "H"), &[("H", 2.0)]);
}

#[test]
fn a_diamond_places_the_shared_node_through_both_branches() {
    // D places F directly and E through two translated children; E places F
    // twice and has a translated child of its own.
    let lib = format!(
        r##"<node id="D">{GEOM}<instance_node url="#F"/>
<node id="Da"><translate>20 0 0</translate><instance_node url="#E"/></node>
<node id="Db"><translate>30 0 0</translate><instance_node url="#E"/></node></node>
<node id="E"><translate>10 0 0</translate>{GEOM}<instance_node url="#F"/><instance_node url="#F"/>
<node id="Ec"><translate>100 0 0</translate>{GEOM}</node></node>
<node id="F"><translate>1 0 0</translate>{GEOM}</node>"##
    );
    let bytes = dae(&lib);
    check(
        def_meshes(&bytes, "D"),
        &[
            ("D", 0.0),
            ("F", 1.0),
            ("E", 30.0),
            ("F", 31.0),
            ("F", 31.0),
            ("Ec", 130.0),
            ("E", 40.0),
            ("F", 41.0),
            ("F", 41.0),
            ("Ec", 140.0),
        ],
    );
}

#[test]
fn a_chain_of_2000_library_nodes_places_the_last() {
    // N0 places N1 places N2 ... N1999, which holds the only geometry. Each
    // definition flattens the whole chain beneath it.
    const N: usize = 2_000;
    let mut lib = String::new();
    for i in 0..N {
        lib.push_str(&format!("<node id=\"N{i}\"><translate>1 0 0</translate>"));
        if i + 1 < N {
            lib.push_str(&format!("<instance_node url=\"#N{}\"/>", i + 1));
        } else {
            lib.push_str(GEOM);
        }
        lib.push_str("</node>\n");
    }
    let bytes = dae(&lib);
    check(def_meshes(&bytes, "N1999"), &[("N1999", 1.0)]);
    check(def_meshes(&bytes, "N0"), &[("N1999", N as f64)]);
}
