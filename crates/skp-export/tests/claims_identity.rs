// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate.
#![allow(clippy::disallowed_methods)]

//! A circle claim in a `.skp` names its edge: the edge between its two
//! vertices. The importer follows those two vertices through the heal to
//! the piece that holds that edge and hands the kernel the piece's own
//! vertex positions, so a claim never lands on an edge of other geometry
//! that happens to lie within a millimeter of it. And whether a claim
//! close to the bound is adopted follows its run, not its file: a run Hew
//! built is held to the validator's bound, every other run (a foreign
//! file's, or one a save back carried) to the bound less a margin, on
//! every open.
//!
//! The foreign files are built from the `box.skp` fixture, its loose run
//! replaced. A run whose faces meet three to an edge is split into pieces
//! on read, which is how one run reaches the kernel as several Objects.

#[path = "common/mod.rs"]
mod common;

use kernel::{
    CurveGeom, Document, ImportNode, ImportScene, ImportSceneExtra, MeshExtra, MeshRecipe,
    NO_MATERIAL, Point3,
};
use skp_export::{Target, WriteEnv, export, save};
use skpwright::{Arc, Curve, Mesh, MeshEdge, MeshFace, StreamDocument};

const ENV: WriteEnv = WriteEnv {
    unix_time: 1_800_000_000,
    seed: 5,
};

/// The import's planarity tolerance, the bound a circle claim is held to.
const TOL: f64 = kernel::tol::IMPORT_PLANE_DIST;
const MM: f64 = 1e-3;

/// A loose run under construction: faces, edges and the arcs they weld.
#[derive(Default)]
struct Run {
    mesh: Mesh,
    curves: Vec<Curve>,
}

impl Run {
    fn vertex(&mut self, p: [f64; 3]) -> u32 {
        self.mesh.vertices.push(p);
        (self.mesh.vertices.len() - 1) as u32
    }

    /// A face on `ring` (counterclockwise seen along `normal`), adding each
    /// of its edges the run does not hold yet, with `curve` when given.
    fn face(&mut self, ring: &[u32], normal: [f64; 3], curve: Option<u32>) {
        for k in 0..ring.len() {
            let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
            let held = self
                .mesh
                .edges
                .iter()
                .any(|e| (e.v0, e.v1) == (a, b) || (e.v0, e.v1) == (b, a));
            if !held {
                self.mesh.edges.push(MeshEdge {
                    v0: a,
                    v1: b,
                    curve,
                    ..Default::default()
                });
            }
        }
        self.mesh.faces.push(MeshFace {
            outer: ring.to_vec(),
            normal,
            ..Default::default()
        });
    }

    /// A circle about the Z axis in the plane z = 0, of `radius`: its index
    /// among the run's curves.
    fn circle(&mut self, radius: f64, members: u32) -> u32 {
        self.curves.push(Curve {
            pid: 0,
            members,
            arc: Some(Arc {
                center_m: [0.0, 0.0, 0.0],
                normal: [0.0, 0.0, 1.0],
                x_axis_m: [radius, 0.0, 0.0],
                y_axis_m: [0.0, radius, 0.0],
                radius_m: radius,
                start_rad: 0.0,
                end_rad: std::f64::consts::TAU,
            }),
        });
        (self.curves.len() - 1) as u32
    }

    /// A flat `sides`-gon face of `radius` about the Z axis at z = 0, its
    /// edges welded into a circle of `claimed` radius. Returns its corners.
    fn polygon(&mut self, sides: usize, radius: f64, claimed: f64) -> Vec<u32> {
        let ring: Vec<u32> = (0..sides)
            .map(|k| {
                let a = std::f64::consts::TAU * k as f64 / sides as f64;
                self.vertex([radius * a.cos(), radius * a.sin(), 0.0])
            })
            .collect();
        let c = self.circle(claimed, sides as u32);
        self.face(&ring, [0.0, 0.0, 1.0], Some(c));
        ring
    }

    /// Three triangles on one edge, far from everything else: the run's
    /// faces meet three to an edge there, so the read splits it into
    /// pieces.
    fn fin(&mut self) {
        let x = 50.0 * MM;
        let a = self.vertex([x, 0.0, 0.0]);
        let b = self.vertex([x, 0.0, 10.0 * MM]);
        for (dx, dy) in [(10.0, 0.0), (-10.0, 0.0), (0.0, 10.0)] {
            let c = self.vertex([x + dx * MM, dy * MM, 0.0]);
            let n = tri_normal(&self.mesh.vertices, a, b, c);
            self.face(&[a, b, c], n, None);
        }
    }

    /// The `box.skp` fixture, a foreign file, with this as its loose run.
    fn file(self) -> Vec<u8> {
        let path = std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("../skp-import/tests/fixtures/box.skp");
        let mut model = skpwright::Model::parse(&std::fs::read(path).unwrap()).unwrap();
        let run = model
            .geometry
            .iter()
            .position(|r| r.def_index.is_none())
            .unwrap();
        model.geometry[run].mesh = self.mesh;
        model.geometry[run].curves = self.curves;
        StreamDocument::from_model(&model, skpwright::Release::R2017)
            .unwrap()
            .write()
    }
}

fn tri_normal(v: &[[f64; 3]], a: u32, b: u32, c: u32) -> [f64; 3] {
    let p = |i: u32| Point3::new(v[i as usize][0], v[i as usize][1], v[i as usize][2]);
    let n = (p(b) - p(a)).cross(p(c) - p(a)).normalized().unwrap();
    [n.x, n.y, n.z]
}

/// Every circle-claimed edge of every Object: how far each of its two
/// vertices lies off the claimed circle.
fn claimed(doc: &Document) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for id in doc.live_object_ids() {
        let o = doc.object(id).unwrap();
        for (eid, e) in o.edges().iter() {
            if let Some(g) = e.curve {
                let off = |p: Point3| ((p - g.center).length() - g.radius).abs();
                let (a, b) = o.edge_endpoints(eid).unwrap();
                out.push([off(a), off(b)]);
            }
        }
    }
    out
}

fn open(bytes: &[u8]) -> (Document, skp_export::SkpSource) {
    let (doc, src, _) = common::sweep::open(bytes).unwrap();
    (doc, src)
}

/// What an unchanged save of `doc` reads back as.
fn unchanged_save_reopened(doc: &Document, src: &skp_export::SkpSource, bytes: &[u8]) -> Document {
    let saved = save(doc, skp_export::target_of(bytes), ENV, Some(src)).unwrap();
    open(&saved.export.bytes).0
}

/// Every claim of `doc` sits on its own circle, and there are `n`.
fn assert_claims_on_their_circles(doc: &Document, n: usize, what: &str) {
    let c = claimed(doc);
    let off: Vec<&[f64; 2]> = c.iter().filter(|o| o[0] > 1e-9 || o[1] > 1e-9).collect();
    assert!(
        off.is_empty(),
        "{what}: claims on edges off their circle (offsets in meters): {off:?}"
    );
    assert_eq!(c.len(), n, "{what}: claimed edges");
}

/// Two concentric 12-gons in one plane, 0.9 mm and 1 mm apart, read as
/// neighboring pieces of one run: each keeps its own circle's claims, and
/// no claim of one lands on an edge of the other, on the first open and
/// after an unchanged save.
#[test]
fn a_claim_never_lands_on_a_concentric_circle_in_a_neighboring_piece() {
    for gap in [0.9 * MM, 1.0 * MM] {
        let mut run = Run::default();
        let (outer, inner) = (5.0 * MM, 5.0 * MM - gap);
        run.polygon(12, outer, outer);
        run.polygon(12, inner, inner);
        run.fin();
        let bytes = run.file();
        let (doc, src) = open(&bytes);
        let what = format!("gap {gap:e}");
        assert_claims_on_their_circles(&doc, 24, &format!("{what}, first open"));
        let back = unchanged_save_reopened(&doc, &src, &bytes);
        assert_claims_on_their_circles(&back, 24, &format!("{what}, reopen"));
    }
}

/// A square welded as a circle of radius 0.9 mm, and a triangle from the
/// circle's center to one of its corners in another piece of the run: the
/// triangle's spoke from the center carries no claim.
#[test]
fn a_spoke_from_a_small_circles_center_carries_no_claim() {
    let mut run = Run::default();
    let r = 0.9 * MM;
    let corners = run.polygon(4, r, r);
    let c = run.vertex([0.0, 0.0, 0.0]);
    let y = run.vertex([0.0, 0.0, -MM]);
    // The triangle (center, corner 0, below), and two more on its edge
    // (center, below) so the three are pieces of their own.
    let spoke = [c, corners[0], y];
    let n = tri_normal(&run.mesh.vertices, spoke[0], spoke[1], spoke[2]);
    run.face(&spoke, n, None);
    for (x, yy) in [(-1.0, -1.0), (-1.0, 1.0)] {
        let z = run.vertex([x * MM, yy * MM, -0.5 * MM]);
        let n = tri_normal(&run.mesh.vertices, c, y, z);
        run.face(&[c, y, z], n, None);
    }
    let bytes = run.file();
    let (doc, src) = open(&bytes);
    assert_claims_on_their_circles(&doc, 4, "first open");
    let back = unchanged_save_reopened(&doc, &src, &bytes);
    assert_claims_on_their_circles(&back, 4, "reopen");
}

/// A foreign run's claim between the two bounds (its vertices half a
/// nanometer inside the validator's bound): dropped on the first open, and
/// dropped again on the reopen of an unchanged save, which carries the run
/// as it was into a file marked as Hew's.
#[test]
fn a_carried_foreign_run_is_held_to_the_foreign_bound_on_every_open() {
    let mut run = Run::default();
    let r = 5.0 * MM;
    run.polygon(12, r, r + TOL - 0.5 * kernel::tol::POINT_MERGE);
    let bytes = run.file();
    let (doc, src) = open(&bytes);
    assert_eq!(claimed(&doc).len(), 0, "the first open drops it");
    let back = unchanged_save_reopened(&doc, &src, &bytes);
    assert_eq!(claimed(&back).len(), 0, "the reopen drops it too");
}

/// A run Hew built, its claims half a nanometer inside the validator's
/// bound: kept through a whole export and a reopen, every container.
#[test]
fn a_run_hew_built_keeps_a_claim_near_the_bound_through_an_export() {
    let p = Point3::new;
    let (n, r) = (12, 5.0 * MM);
    let ring: Vec<Point3> = (0..n)
        .map(|k| {
            let a = std::f64::consts::TAU * k as f64 / n as f64;
            p(r * a.cos(), r * a.sin(), 0.0)
        })
        .collect();
    let g = CurveGeom {
        center: p(0.0, 0.0, 0.0),
        radius: r + TOL - 0.5 * kernel::tol::POINT_MERGE,
    };
    let recipe = MeshRecipe {
        name: "Disc".to_string(),
        positions: ring.clone(),
        faces: vec![(0..n).collect()],
        face_materials: vec![NO_MATERIAL],
        face_uv_frames: vec![None],
        face_holes: vec![Vec::new()],
        base_material: NO_MATERIAL,
        tags: vec![Vec::new()],
        extra: MeshExtra {
            edge_curves: (0..n).map(|k| ([ring[k], ring[(k + 1) % n]], g)).collect(),
            ..Default::default()
        },
    };
    let mut doc = Document::new();
    doc.ingest(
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
            extra: ImportSceneExtra {
                native: true,
                ..Default::default()
            },
            geo: None,
        },
        Vec::new(),
    )
    .unwrap();
    assert_eq!(claimed(&doc).len(), n, "Hew's own claims are adopted");
    for target in [
        Target::Release(skpwright::Release::R2017),
        Target::ByContent,
    ] {
        let out = export(&doc, target, ENV).unwrap();
        let back = open(&out.bytes).0;
        assert_eq!(claimed(&back).len(), n, "{target:?}");
    }
}

/// A foreign run whose welded edges lie 2 mm off their circle: each edge
/// comes in plain, and the open's report says so in one line that counts
/// them.
#[test]
fn edges_off_their_circle_are_counted_in_one_line_of_the_report() {
    for (sides, line) in [
        (
            1,
            "1 edge marked as part of an arc or circle does not lie on it and came in as a \
             plain edge",
        ),
        (
            12,
            "12 edges marked as part of an arc or circle do not lie on it and came in as \
             plain edges",
        ),
    ] {
        let mut run = Run::default();
        let r = 5.0 * MM;
        let corners = run.polygon(12, r, r + 2.0 * MM);
        // With one edge claimed, only that edge keeps its curve.
        if sides == 1 {
            for e in &mut run.mesh.edges {
                if (e.v0, e.v1) != (corners[0], corners[1]) {
                    e.curve = None;
                }
            }
            run.curves[0].members = 1;
        }
        let bytes = run.file();
        let out = skp_import::import(&bytes).unwrap();
        let mut doc = Document::new();
        let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
        assert_eq!(claimed(&doc).len(), 0);
        assert_eq!(report.curve_claims_off_circle, sides);
        let note = skp_import::off_circle_note(report.curve_claims_off_circle);
        assert_eq!(note.as_deref(), Some(line));
    }
    assert_eq!(skp_import::off_circle_note(0), None, "no line for none");
}
