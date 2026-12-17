// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate.
#![allow(clippy::disallowed_methods)]

//! Fallback plane for a circle claim whose chords give none. A circle claim on an edge whose two ends lie on one radius of the
//! circle (a sliver of a rounded edge, read from a real file) is lost by a
//! whole export: the writer finds the arc's plane from the chord, and a
//! radial chord has none. The claim is metadata the file held and Hew
//! adopted on open, so the export drops what the file said.

use kernel::{
    CurveGeom, Document, ImportNode, ImportScene, MeshExtra, MeshRecipe, NO_MATERIAL, NodeId,
    Point3,
};
use skp_export::{Target, WriteEnv, export};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

/// Edges of every top-level Object that carry a circle claim.
fn claimed_edges(doc: &Document) -> usize {
    doc.top_level_nodes()
        .into_iter()
        .map(|n| match n {
            NodeId::Object(id) => doc
                .object(id)
                .unwrap()
                .edges()
                .iter()
                .filter(|(_, e)| e.curve.is_some())
                .count(),
            _ => 0,
        })
        .sum()
}

/// One quad 33 micrometers wide and 19 millimeters tall, as in the corpus
/// file `Support_bobine.skp`: its two short edges are claimed as chords of
/// a 12.5 mm circle whose center lies on the line through both ends of
/// each, so each chord runs along a radius.
fn sliver() -> Document {
    let p = Point3::new;
    let (y0, y1, h) = (0.024859818785731885, 0.024892735475335527, 0.019);
    let circle = |z: f64| CurveGeom {
        center: p(0.0, 0.012394409756625951, z),
        radius: 0.0125,
    };
    let recipe = MeshRecipe {
        name: "Model".to_string(),
        positions: vec![p(0., y0, h), p(0., y0, 0.), p(0., y1, 0.), p(0., y1, h)],
        faces: vec![vec![0, 1, 2, 3]],
        face_materials: vec![NO_MATERIAL],
        face_uv_frames: vec![None],
        face_holes: vec![Vec::new()],
        base_material: NO_MATERIAL,
        tags: vec![Vec::new()],
        extra: MeshExtra {
            edge_curves: vec![
                ([p(0., y0, 0.), p(0., y1, 0.)], circle(0.0)),
                ([p(0., y1, h), p(0., y0, h)], circle(h)),
            ],
            ..Default::default()
        },
    };
    let mut d = Document::new();
    d.ingest(
        ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots: vec![ImportNode::Mesh(recipe)],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        },
        Vec::new(),
    )
    .unwrap();
    d
}

fn export_bytes(doc: &Document, target: Target) -> Vec<u8> {
    export(doc, target, env()).unwrap().bytes
}

/// One triangle whose edge (0,0,0)-(2r,0,0) is a diameter of a circle
/// about (r,0,0): a one-chord chain whose summed cross product is zero.
fn diameter() -> Document {
    let p = Point3::new;
    let r = 0.01;
    let recipe = MeshRecipe {
        name: "Model".to_string(),
        positions: vec![p(0., 0., 0.), p(2. * r, 0., 0.), p(r, 0.02, 0.)],
        faces: vec![vec![0, 1, 2]],
        face_materials: vec![NO_MATERIAL],
        face_uv_frames: vec![None],
        face_holes: vec![Vec::new()],
        base_material: NO_MATERIAL,
        tags: vec![Vec::new()],
        extra: MeshExtra {
            edge_curves: vec![(
                [p(0., 0., 0.), p(2. * r, 0., 0.)],
                CurveGeom {
                    center: p(r, 0., 0.),
                    radius: r,
                },
            )],
            ..Default::default()
        },
    };
    ingest(recipe)
}

fn ingest(recipe: MeshRecipe) -> Document {
    let mut d = Document::new();
    d.ingest(
        ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots: vec![ImportNode::Mesh(recipe)],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        },
        Vec::new(),
    )
    .unwrap();
    d
}

#[test]
fn a_diameter_chord_claim_survives_a_whole_export() {
    let doc = diameter();
    let before = claimed_edges(&doc);
    assert_eq!(before, 1, "the open adopts the claim");
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let out = export(&doc, target, env()).unwrap();
        let back = skp_import::import(&out.bytes).unwrap();
        let mut d2 = Document::new();
        d2.ingest(back.scene, back.textures_missing).unwrap();
        assert_eq!(claimed_edges(&d2), before, "{target:?}");
    }
}

#[test]
fn two_exports_of_the_sliver_document_are_byte_equal() {
    let doc = sliver();
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        assert_eq!(
            export_bytes(&doc, target),
            export_bytes(&doc, target),
            "{target:?}"
        );
    }
}
