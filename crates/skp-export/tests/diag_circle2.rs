// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate.
#![allow(clippy::disallowed_methods)]

//! An importer's circle claim names its edge by two end points. The kernel
//! adopts the claim when those two points lie on the circle (within the
//! planarity tolerance), but it hangs the claim on the built vertices that
//! lie within that tolerance of them, and a vertex can sit up to a
//! tolerance away from the point. The adopted claim then holds on the
//! points and not on the Object's own vertices, so the first open keeps a
//! claim that the Object contradicts, a whole export writes the arc, and
//! the reopen (which tests the vertices) drops it. Seen on real files
//! (Asian_Lantern_2, 0.91 mm between point and vertex, 1.005 mm off the
//! circle against a 1 mm tolerance).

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

/// A square 2 cm on a side in the z = 0 plane. Its bottom edge is claimed
/// as a chord of a circle of radius 10 mm about (0.005, 0.015, 0): the
/// claim's end points lie 0.9 mm inside that circle (a hold, tolerance
/// being 1 mm), the built vertices 1.4 mm inside it (a miss).
fn doc_with_claim_ends_off_the_vertices() -> Document {
    let p = Point3::new;
    let r = 0.010;
    let c = p(0.005, 0.015, 0.0);
    // Points on the circle's chord below the center: at angle +-30 deg
    // from straight down, then pulled radially inward.
    let at = |deg: f64, rad: f64| {
        let t = deg.to_radians();
        p(c.x + rad * t.sin(), c.y - rad * t.cos(), 0.0)
    };
    let (ca, cb) = (at(-30.0, r - 0.0009), at(30.0, r - 0.0009));
    let (va, vb) = (at(-30.0, r - 0.0014), at(30.0, r - 0.0014));
    let recipe = MeshRecipe {
        name: "Model".to_string(),
        positions: vec![va, vb, p(vb.x, 0.02, 0.0), p(va.x, 0.02, 0.0)],
        faces: vec![vec![0, 1, 2, 3]],
        face_materials: vec![NO_MATERIAL],
        face_uv_frames: vec![None],
        face_holes: vec![Vec::new()],
        base_material: NO_MATERIAL,
        tags: vec![Vec::new()],
        extra: MeshExtra {
            edge_curves: vec![(
                [ca, cb],
                CurveGeom {
                    center: c,
                    radius: r,
                },
            )],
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

/// Circle claims of every top-level Object, and how many of them miss the
/// Object's own vertices by more than the Object's tolerance.
fn claims(doc: &Document) -> (usize, usize) {
    let (mut all, mut off) = (0, 0);
    for n in doc.top_level_nodes() {
        let NodeId::Object(id) = n else { continue };
        let o = doc.object(id).unwrap();
        for (eid, e) in o.edges().iter() {
            let Some(g) = e.curve else { continue };
            all += 1;
            let (a, b) = o.edge_endpoints(eid).unwrap();
            let miss = |q: Point3| ((q - g.center).length() - g.radius).abs() > o.planarity_tol();
            if miss(a) || miss(b) {
                off += 1;
            }
        }
    }
    (all, off)
}

#[test]
fn an_adopted_circle_claim_holds_on_the_objects_own_vertices() {
    let (_all, off) = claims(&doc_with_claim_ends_off_the_vertices());
    assert_eq!(off, 0, "the open adopted a claim its vertices contradict");
}

#[test]
fn a_whole_export_neither_gains_nor_loses_an_adopted_circle_claim() {
    let doc = doc_with_claim_ends_off_the_vertices();
    let (before, _) = claims(&doc);
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let out = export(&doc, target, env()).unwrap();
        let back = skp_import::import(&out.bytes).unwrap();
        let mut d2 = Document::new();
        d2.ingest(back.scene, back.textures_missing).unwrap();
        assert_eq!(claims(&d2).0, before, "{target:?}");
    }
}
