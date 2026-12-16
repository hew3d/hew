//! A face whose outer ring and only hole ring are one circle drawn twice is
//! removed by the shared healer. A COLLADA import reports it in the same
//! words a `.skp` import does: once per geometry, whether the face was
//! joined into its neighbors or only left out, and for a geometry placed in
//! the scene or through a library node.

use dae_import::{ImageMap, import};
use kernel::{Document, trig};

const JOINED: &str = "'Bead' had 1 face with one outline drawn twice, a hair apart, as both \
                      its outer edge and its hole; it covered nothing and was left out, and \
                      the faces on each side were joined";

const LEFT_OUT: &str = "'Bead' had 1 face with one outline drawn twice, a hair apart, as both \
                        its outer edge and its hole; it was left out, so the shape may be open \
                        there";

/// Two 48-sided cylinders of radius 8 mm, the upper turned 3.95 degrees,
/// with a face between them whose outer edge is the lower rim and whose hole
/// is the upper rim. With `upper` false the upper cylinder is not there.
fn geometry(upper: bool) -> String {
    const N: usize = 48;
    const R: f64 = 0.008;
    let mut points = Vec::new();
    for (z, turn) in [(0.0, 0.0), (R, 0.0), (R, 3.95), (2.0 * R, 3.95)] {
        for k in 0..N {
            let a = (turn + 360.0 * k as f64 / N as f64).to_radians();
            points.push(format!("{} {} {z}", R * trig::cos(a), R * trig::sin(a)));
        }
    }
    let at = |ring: usize, k: usize| ring * N + k % N;
    let join = |ids: Vec<usize>| {
        ids.iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut faces = Vec::new();
    let mut face = |ids: Vec<usize>| faces.push(format!("<p>{}</p>", join(ids)));
    face((0..N).rev().collect());
    for k in 0..N {
        face(vec![at(0, k), at(0, k + 1), at(1, k + 1), at(1, k)]);
    }
    if upper {
        for k in 0..N {
            face(vec![at(2, k), at(2, k + 1), at(3, k + 1), at(3, k)]);
        }
        face((3 * N..4 * N).collect());
    }
    faces.push(format!(
        "<ph><p>{}</p><h>{}</h></ph>",
        join((N..2 * N).collect()),
        join((2 * N..3 * N).rev().collect())
    ));
    let count = faces.len();
    let floats = points.len() * 3;
    let verts = points.len();
    let points = points.join(" ");
    let faces = faces.join("");
    format!(
        r##"<geometry id="BeadGeom"><mesh>
<source id="Pos"><float_array id="PosArr" count="{floats}">{points}</float_array>
<technique_common><accessor source="#PosArr" count="{verts}" stride="3">
<param name="X" type="float"/><param name="Y" type="float"/><param name="Z" type="float"/>
</accessor></technique_common></source>
<vertices id="Verts"><input semantic="POSITION" source="#Pos"/></vertices>
<polygons count="{count}"><input semantic="VERTEX" source="#Verts" offset="0"/>{faces}</polygons>
</mesh></geometry>"##
    )
}

fn dae(upper: bool, library_nodes: &str, scene_nodes: &str) -> Vec<u8> {
    let geometry = geometry(upper);
    format!(
        r##"<?xml version="1.0" encoding="utf-8"?>
<COLLADA xmlns="http://www.collada.org/2005/11/COLLADASchema" version="1.4.1">
<asset><created></created><modified></modified><unit name="meter" meter="1.0"/><up_axis>Z_UP</up_axis></asset>
<library_geometries>{geometry}</library_geometries>
<library_nodes>{library_nodes}</library_nodes>
<library_visual_scenes><visual_scene id="Scene">{scene_nodes}</visual_scene></library_visual_scenes>
<scene><instance_visual_scene url="#Scene"/></scene>
</COLLADA>"##
    )
    .into_bytes()
}

const PLACED_ONCE: &str =
    r##"<node id="Bead" name="Bead"><instance_geometry url="#BeadGeom"/></node>"##;

/// The import's warnings, after checking what the document built from it.
fn warnings(bytes: &[u8], watertight: bool) -> Vec<String> {
    let out = import(bytes, &ImageMap::new()).expect("parses");
    let mut doc = Document::new();
    let (report, _) = doc
        .ingest(out.scene, out.textures_missing)
        .expect("ingests");
    assert!(report.skipped.is_empty(), "nothing is skipped");
    assert_eq!(report.objects_created, 1);
    assert_eq!(report.watertight == 1, watertight);
    out.warnings
}

#[test]
fn a_joined_face_drawn_twice_is_reported() {
    assert_eq!(warnings(&dae(true, "", PLACED_ONCE), true), [JOINED]);
}

#[test]
fn a_left_out_face_drawn_twice_is_reported() {
    assert_eq!(warnings(&dae(false, "", PLACED_ONCE), false), [LEFT_OUT]);
}

#[test]
fn a_face_drawn_twice_in_a_library_node_is_reported() {
    let bytes = dae(
        true,
        PLACED_ONCE,
        r##"<node id="Placed"><instance_node url="#Bead"/></node>"##,
    );
    assert_eq!(warnings(&bytes, true), [JOINED]);
}

#[test]
fn a_geometry_placed_twice_is_reported_once() {
    let bytes = dae(
        true,
        "",
        r##"<node id="Bead" name="Bead"><instance_geometry url="#BeadGeom"/></node>
<node id="Again" name="Bead"><matrix>1 0 0 1 0 1 0 0 0 0 1 0 0 0 0 1</matrix><instance_geometry url="#BeadGeom"/></node>"##,
    );
    let out = import(&bytes, &ImageMap::new()).expect("parses");
    assert_eq!(out.warnings, [JOINED]);
}
