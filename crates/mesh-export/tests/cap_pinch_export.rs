// Test-only, and outside the determinism-critical kernel scope (kernel /
// inference / tessellate / mesh-heal): transcendentals here build the
// inputs and expectations of a native test, never a document a user keeps.
// Suppress the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! Model Health "close openings" on two open shells whose openings touch
//! at a single point, a vertex on the other's edge or a shared corner:
//! both caps are built, and the object, two closed shells pinched at the
//! point, validates, is watertight and solid, and tessellates, reopens and
//! exports to STL and 3MF as closed meshes, in four orientations.

use std::collections::BTreeMap;
use std::io::Read;

use kernel::topo::WatertightState;
use kernel::{Document, ImportNode, ImportScene, MeshRecipe, ObjectId, Point3, Transform, Vec3};

type Poly = (Vec<Point3>, Vec<Vec<usize>>);

/// An open-topped unit prism on the unit square and an open-topped
/// frustum whose top is `top` and whose bottom is `top` shrunk to half
/// about its center, so the shells meet only where their tops do.
fn prism_and_frustum(top: &[(f64, f64)], turn: &Transform) -> Poly {
    let square = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let mut pts = Vec::new();
    let mut faces = Vec::new();
    for (shrink, ring) in [(false, &square[..]), (true, top)] {
        let base = pts.len();
        let n = ring.len();
        let (cx, cy) = ring.iter().fold((0.0, 0.0), |(sx, sy), &(x, y)| {
            (sx + x / n as f64, sy + y / n as f64)
        });
        for z in [0.0, 1.0] {
            for &(x, y) in ring {
                let (x, y) = if shrink && z == 0.0 {
                    (cx + (x - cx) * 0.5, cy + (y - cy) * 0.5)
                } else {
                    (x, y)
                };
                pts.push(turn.apply_point(Point3::new(x, y, z)));
            }
        }
        faces.push((base..base + n).rev().collect());
        for i in 0..n {
            let j = (i + 1) % n;
            faces.push(vec![base + i, base + j, base + j + n, base + i + n]);
        }
    }
    (pts, faces)
}

fn orientations() -> Vec<(&'static str, Transform)> {
    vec![
        ("unturned", Transform::IDENTITY),
        (
            "rz90",
            Transform::rotation(Vec3::new(0.0, 0.0, 1.0), std::f64::consts::FRAC_PI_2).unwrap(),
        ),
        (
            "rx180",
            Transform::rotation(Vec3::new(1.0, 0.0, 0.0), std::f64::consts::PI).unwrap(),
        ),
        (
            "skew",
            Transform::rotation(Vec3::new(0.3, -0.5, 0.81), 0.7).unwrap(),
        ),
    ]
}

fn ingest(doc: &mut Document, poly: Poly) -> ObjectId {
    let before = doc.visible_object_ids();
    let (positions, faces) = poly;
    let count = faces.len();
    let mesh = MeshRecipe {
        name: "pinch".into(),
        positions,
        faces,
        face_materials: vec![kernel::serialize::NO_MATERIAL; count],
        face_uv_frames: vec![None; count],
        face_holes: vec![vec![]; count],
        base_material: kernel::serialize::NO_MATERIAL,
        tags: vec![],
        extra: Default::default(),
    };
    let extra = kernel::ImportSceneExtra {
        native: true,
        ..Default::default()
    };
    let scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(mesh)],
        guides: vec![],
        tags: vec![],
        camera: None,
        scenes: vec![],
        section: None,
        view_style: None,
        extra,
        geo: None,
    };
    doc.ingest(scene, vec![]).unwrap();
    let after = doc.visible_object_ids();
    *after
        .iter()
        .find(|o| !before.contains(o))
        .expect("ingested object")
}

fn sound(doc: &Document) -> Result<(), String> {
    for id in doc.visible_object_ids() {
        let o = doc.object(id).unwrap();
        let v = o.validate();
        let w = o.watertight() == WatertightState::Watertight;
        let s = doc.object_solid(id);
        if v.is_err() || !w || !s {
            return Err(format!("valid {:?}, watertight {w}, solid {s}", v.err()));
        }
    }
    Ok(())
}

/// Whether every directed edge of a triangle soup, keyed by exact position
/// bits, is matched by its reverse.
fn soup_closed(tris: &[[[u32; 3]; 3]]) -> bool {
    let mut m: BTreeMap<([u32; 3], [u32; 3]), i64> = BTreeMap::new();
    for t in tris {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *m.entry((a, b)).or_default() += 1;
            *m.entry((b, a)).or_default() -= 1;
        }
    }
    m.values().all(|&v| v == 0)
}

fn key(x: f32, y: f32, z: f32) -> [u32; 3] {
    [x.to_bits(), y.to_bits(), z.to_bits()]
}

fn attr(s: &str, name: &str) -> String {
    let k = format!("{name}=\"");
    let i = s.find(&k).unwrap() + k.len();
    let j = s[i..].find('"').unwrap();
    s[i..i + j].to_string()
}

/// Tessellation, `.hew` reopen, STL and 3MF on a document.
fn downstream(doc: &Document) -> Result<(), String> {
    for id in doc.visible_object_ids() {
        let o = doc.object(id).unwrap();
        let m =
            tessellate::tessellate(o, doc.materials()).map_err(|e| format!("tessellate: {e:?}"))?;
        let p = &m.positions;
        let tris: Vec<[[u32; 3]; 3]> = m
            .indices
            .chunks(3)
            .map(|t| {
                let v = |i: u32| {
                    let i = i as usize * 3;
                    key(p[i], p[i + 1], p[i + 2])
                };
                [v(t[0]), v(t[1]), v(t[2])]
            })
            .collect();
        if !soup_closed(&tris) {
            return Err("tessellation is open".into());
        }
    }
    let reopened = Document::load(&doc.save()).map_err(|e| format!("reopen: {e:?}"))?;
    sound(&reopened).map_err(|e| format!("reopened: {e}"))?;
    let stl = mesh_export::export_stl(doc, 48, true, false).map_err(|e| format!("STL: {e:?}"))?;
    let n = u32::from_le_bytes([stl[80], stl[81], stl[82], stl[83]]) as usize;
    if n == 0 || stl.len() != 84 + 50 * n {
        return Err("STL is empty or not binary".into());
    }
    let f = |o: usize| f32::from_le_bytes([stl[o], stl[o + 1], stl[o + 2], stl[o + 3]]);
    let tris: Vec<[[u32; 3]; 3]> = (0..n)
        .map(|i| {
            let o = 84 + 50 * i + 12;
            let v = |k: usize| {
                let q = o + 12 * k;
                key(f(q), f(q + 4), f(q + 8))
            };
            [v(0), v(1), v(2)]
        })
        .collect();
    if !soup_closed(&tris) {
        return Err("STL is open".into());
    }
    let mf = mesh_export::export_3mf(doc, 48, true, false).map_err(|e| format!("3MF: {e:?}"))?;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(mf)).unwrap();
    let mut xml = String::new();
    z.by_name("3D/3dmodel.model")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    let mut mf_tris = 0;
    for obj in xml.split("<object ").skip(1) {
        let verts: Vec<[u32; 3]> = obj
            .split("<vertex ")
            .skip(1)
            .map(|v| {
                let g = |n: &str| attr(v, n).parse::<f32>().unwrap();
                key(g("x"), g("y"), g("z"))
            })
            .collect();
        let tris: Vec<[[u32; 3]; 3]> = obj
            .split("<triangle ")
            .skip(1)
            .map(|t| {
                let g = |n: &str| verts[attr(t, n).parse::<usize>().unwrap()];
                [g("v1"), g("v2"), g("v3")]
            })
            .collect();
        mf_tris += tris.len();
        if !tris.is_empty() && !soup_closed(&tris) {
            return Err("3MF object is open".into());
        }
    }
    if mf_tris == 0 {
        return Err("3MF is empty".into());
    }
    Ok(())
}

#[test]
fn two_openings_touching_at_a_point_close_into_a_pinch_that_exports_closed() {
    let partners: [(&str, Vec<(f64, f64)>); 2] = [
        (
            "vertex on an edge",
            vec![(1.0, 0.5), (1.5, 0.0), (2.0, 0.5), (1.5, 1.0)],
        ),
        (
            "shared corner",
            vec![(1.0, 1.0), (2.0, 1.0), (2.0, 2.0), (1.0, 2.0)],
        ),
    ];
    let mut bad = Vec::new();
    for (name, top) in &partners {
        for (o, turn) in orientations() {
            let mut doc = Document::new();
            let id = ingest(&mut doc, prism_and_frustum(top, &turn));
            let cell = format!("{name} {o}");
            match doc.cap_rims(id, None) {
                Ok((report, _)) => {
                    let r = if report.faces.len() != 2 || !report.closed {
                        Err(format!("report {report:?}"))
                    } else {
                        sound(&doc).and_then(|()| downstream(&doc))
                    };
                    if let Err(e) = r {
                        bad.push(format!("{cell}: {e}"));
                    }
                }
                Err(e) => bad.push(format!("{cell}: refused {e:?}")),
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
