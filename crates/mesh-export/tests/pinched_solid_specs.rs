// Test-only, and outside the determinism-critical kernel scope (kernel /
// inference / tessellate / mesh-heal): transcendentals here build the
// inputs and expectations of a native test, never a document a user keeps.
// Suppress the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! A solid pinched at a point: a unit cube and a second shell (a cube or a
//! tetrahedron) of one Object touching it at a single point, as a corner
//! on a corner, a vertex on an edge, two edges crossing, a vertex on a
//! face or a vertex on a vertex. Each is built in four orientations, and
//! every operation after it holds: union, subtract and intersect with a
//! box at the pinch and away from it, a fillet and a chamfer of every edge
//! through the pinch, Push/Pull of the cube's faces there, tessellation,
//! Model Health, a `.hew` save and reopen, and STL and 3MF export. Every
//! result validates and is watertight, and every mesh is closed.
//!
//! A Push/Pull of the second shell that keeps the touch a point (it moves
//! a face through the contact point away from the cube) commits in every
//! orientation. A push that carries the contact into the cube is refused
//! in every orientation. Corner on corner is the exception: an outward
//! push of the second cube's face at the corner leaves the cubes touching
//! along a line, and that commits in every orientation and undoes.

use std::collections::BTreeMap;
use std::io::Read;

use kernel::topo::WatertightState;
use kernel::{
    BlendProfile, BlendSpec, BooleanOp, CornerStyle, Document, EdgeId, FaceId, ImportNode,
    ImportScene, KernelOp, MeshRecipe, Object, ObjectId, Point3, Transform, Vec3,
};

type Poly = (Vec<Point3>, Vec<Vec<usize>>);

fn p3(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn cube(lo: [f64; 3], hi: [f64; 3]) -> Poly {
    let p = |x: usize, y: usize, z: usize| {
        p3(
            if x == 0 { lo[0] } else { hi[0] },
            if y == 0 { lo[1] } else { hi[1] },
            if z == 0 { lo[2] } else { hi[2] },
        )
    };
    let pts = vec![
        p(0, 0, 0),
        p(1, 0, 0),
        p(1, 1, 0),
        p(0, 1, 0),
        p(0, 0, 1),
        p(1, 0, 1),
        p(1, 1, 1),
        p(0, 1, 1),
    ];
    let faces = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ];
    (pts, faces)
}

fn tetra(q: [Point3; 4]) -> Poly {
    let c = p3(
        (q[0].x + q[1].x + q[2].x + q[3].x) / 4.0,
        (q[0].y + q[1].y + q[2].y + q[3].y) / 4.0,
        (q[0].z + q[1].z + q[2].z + q[3].z) / 4.0,
    );
    let mut faces = Vec::new();
    for tri in [[0, 1, 2], [0, 1, 3], [0, 2, 3], [1, 2, 3]] {
        let (a, b, d) = (q[tri[0]], q[tri[1]], q[tri[2]]);
        if (b - a).cross(d - a).dot(a - c) > 0.0 {
            faces.push(vec![tri[0], tri[1], tri[2]]);
        } else {
            faces.push(vec![tri[0], tri[2], tri[1]]);
        }
    }
    (q.to_vec(), faces)
}

fn join(a: Poly, b: Poly) -> Poly {
    let n = a.0.len();
    let mut pts = a.0;
    pts.extend(b.0);
    let mut faces = a.1;
    faces.extend(
        b.1.into_iter()
            .map(|f| f.into_iter().map(|i| i + n).collect()),
    );
    (pts, faces)
}

/// A configuration: its name, the two shells (the unit cube first, eight
/// points and six faces), the contact point, and the unturned outward
/// normals of the second shell's faces whose outward push keeps the touch
/// a point. The second shell's other faces through the contact point, when
/// pushed outward, carry the contact into the cube, except where
/// `outward_pushes_touch_along_a_line`: there every such push leaves the
/// two shells touching along a line.
struct Config {
    name: &'static str,
    poly: Poly,
    contact: Point3,
    point_touch_pushes: Vec<Vec3>,
    outward_pushes_touch_along_a_line: bool,
}

fn configs() -> Vec<Config> {
    let a = || cube([0.0; 3], [1.0; 3]);
    let t = |q: [Point3; 4]| join(a(), tetra(q));
    vec![
        Config {
            name: "corner on corner",
            poly: join(a(), cube([1.0; 3], [2.0; 3])),
            contact: p3(1.0, 1.0, 1.0),
            point_touch_pushes: vec![],
            outward_pushes_touch_along_a_line: true,
        },
        Config {
            name: "vertex on edge, from outside",
            poly: t([
                p3(0.5, 0.0, 1.0),
                p3(0.2, -1.0, 2.0),
                p3(0.8, -1.0, 2.0),
                p3(0.5, -0.3, 2.5),
            ]),
            contact: p3(0.5, 0.0, 1.0),
            point_touch_pushes: vec![
                Vec3::new(0.0, -0.71, -0.71),
                Vec3::new(-0.93, 0.35, 0.07),
                Vec3::new(0.93, 0.35, 0.07),
            ],
            outward_pushes_touch_along_a_line: false,
        },
        Config {
            name: "vertex on edge, from above",
            poly: t([
                p3(0.5, 0.0, 1.0),
                p3(0.2, -0.5, 2.0),
                p3(0.8, -0.5, 2.0),
                p3(0.5, 0.5, 2.0),
            ]),
            contact: p3(0.5, 0.0, 1.0),
            point_touch_pushes: vec![Vec3::new(0.0, -0.89, -0.45)],
            outward_pushes_touch_along_a_line: false,
        },
        Config {
            name: "edge crossing edge",
            poly: t([
                p3(0.5, -0.5, 0.5),
                p3(0.5, 0.5, 1.5),
                p3(0.2, -1.0, 1.5),
                p3(0.8, -1.0, 1.5),
            ]),
            contact: p3(0.5, 0.0, 1.0),
            point_touch_pushes: vec![],
            outward_pushes_touch_along_a_line: false,
        },
        Config {
            name: "vertex on face",
            poly: t([
                p3(0.5, 0.5, 1.0),
                p3(0.2, 0.2, 2.0),
                p3(0.8, 0.2, 2.0),
                p3(0.5, 0.8, 2.0),
            ]),
            contact: p3(0.5, 0.5, 1.0),
            point_touch_pushes: vec![],
            outward_pushes_touch_along_a_line: false,
        },
        Config {
            name: "vertex on vertex",
            poly: t([
                p3(1.0, 1.0, 1.0),
                p3(1.5, 1.2, 2.0),
                p3(1.2, 1.5, 2.0),
                p3(1.6, 1.6, 1.4),
            ]),
            contact: p3(1.0, 1.0, 1.0),
            point_touch_pushes: vec![
                Vec3::new(-0.63, -0.63, 0.44),
                Vec3::new(0.76, -0.59, -0.26),
                Vec3::new(-0.59, 0.76, -0.26),
            ],
            outward_pushes_touch_along_a_line: false,
        },
    ]
}

fn orientations() -> Vec<(&'static str, Transform)> {
    use std::f64::consts::{FRAC_PI_2, PI};
    vec![
        ("unturned", Transform::IDENTITY),
        (
            "quarter turn about z",
            Transform::rotation(Vec3::new(0.0, 0.0, 1.0), FRAC_PI_2).unwrap(),
        ),
        (
            "half turn about x",
            Transform::rotation(Vec3::new(1.0, 0.0, 0.0), PI).unwrap(),
        ),
        (
            "skew turn and shift",
            Transform::rotation(Vec3::new(0.3, -0.7, 0.4), 0.83)
                .unwrap()
                .then(&Transform::translation(Vec3::new(12.25, -7.5, 3.0))),
        ),
    ]
}

/// Ingests the polygons as one native Object, as a `.hew` mesh body is.
fn ingest(doc: &mut Document, name: &str, poly: Poly) -> ObjectId {
    let before = doc.visible_object_ids();
    let (positions, faces) = poly;
    let count = faces.len();
    let mesh = MeshRecipe {
        name: name.into(),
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

/// Every visible object validates, is watertight and is a solid.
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

/// Tessellation, Model Health, `.hew` reopen, STL and 3MF on a document.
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
    let health = doc.health_report(None);
    if !health.rows.is_empty() {
        return Err(format!("Model Health rows: {}", health.rows.len()));
    }
    let reopened = Document::load(&doc.save()).map_err(|e| format!("reopen: {e:?}"))?;
    if reopened.state_hash() != doc.state_hash() {
        return Err("reopened state differs".into());
    }
    sound(&reopened).map_err(|e| format!("reopened: {e}"))?;
    let stl = mesh_export::export_stl(doc, 48, true, false).map_err(|e| format!("STL: {e:?}"))?;
    let n = u32::from_le_bytes([stl[80], stl[81], stl[82], stl[83]]) as usize;
    if stl.len() != 84 + 50 * n {
        return Err("STL is not binary".into());
    }
    if n == 0 {
        return Err("STL is empty".into());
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

/// The operation committed, and what it left holds.
fn holds(r: Result<(), String>, doc: &Document) -> Result<(), String> {
    r.map_err(|e| format!("refused: {e}"))?;
    sound(doc)?;
    downstream(doc)
}

fn seg_dist(p: Point3, a: Point3, b: Point3) -> f64 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0);
    (a + ab * t - p).length()
}

fn edge_ends(o: &Object, e: EdgeId) -> (Point3, Point3) {
    let h = o.half_edges()[o.edges()[e].half_edge];
    (
        o.vertices()[h.origin].position,
        o.vertices()[o.half_edges()[h.next].origin].position,
    )
}

fn edges_at(o: &Object, c: Point3) -> Vec<EdgeId> {
    o.edges()
        .keys()
        .filter(|&e| {
            let (a, b) = edge_ends(o, e);
            seg_dist(c, a, b) < 1e-9
        })
        .collect()
}

/// Faces whose closed region holds `c`.
fn faces_at(o: &Object, c: Point3) -> Vec<FaceId> {
    o.faces()
        .keys()
        .filter(|&f| {
            let face = &o.faces()[f];
            if face.plane.signed_distance(c).abs() > 1e-9 {
                return false;
            }
            let outer: Vec<Point3> = o.loop_positions(face.outer_loop).collect();
            let n = outer.len();
            if (0..n).any(|i| seg_dist(c, outer[i], outer[(i + 1) % n]) < 1e-9) {
                return true;
            }
            let nrm = face.plane.normal();
            let ang: f64 = (0..n)
                .map(|i| {
                    let (a, b) = (outer[i] - c, outer[(i + 1) % n] - c);
                    a.cross(b).dot(nrm).atan2(a.dot(b))
                })
                .sum();
            ang.abs() > 3.0
        })
        .collect()
}

fn push(doc: &mut Document, id: ObjectId, f: FaceId, d: f64) -> Result<(), String> {
    let op = if doc.object(id).unwrap().is_flat_sub_face(f) {
        KernelOp::ExtrudeSubFace {
            sub_face: f,
            distance: d,
        }
    } else {
        KernelOp::PushPull {
            face: f,
            distance: d,
        }
    };
    doc.apply_object_op(id, op)
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
}

/// Builds each configuration in each orientation and hands it on.
fn each_pinched(mut check: impl FnMut(&str, &Config, &Transform, Document, ObjectId)) {
    for cfg in configs() {
        for (orient, t) in orientations() {
            let pts: Vec<Point3> = cfg.poly.0.iter().map(|&p| t.apply_point(p)).collect();
            let mut doc = Document::new();
            let id = ingest(&mut doc, "pinched", (pts, cfg.poly.1.clone()));
            check(orient, &cfg, &t, doc, id);
        }
    }
}

#[test]
fn a_pinched_solid_is_sound_and_exports_closed() {
    let mut wrong = Vec::new();
    each_pinched(|orient, cfg, _, doc, _| {
        if let Err(e) = holds(Ok(()), &doc) {
            wrong.push(format!("{} {orient}: {e}", cfg.name));
        }
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn booleans_with_a_box_at_and_away_from_the_pinch_hold() {
    let mut wrong = Vec::new();
    each_pinched(|orient, cfg, t, doc0, id| {
        let c = t.apply_point(cfg.contact);
        let away = t.apply_point(p3(0.1, 0.9, 0.1));
        for (op_name, op) in [
            ("union", BooleanOp::Union),
            ("subtract", BooleanOp::Subtract),
            ("intersect", BooleanOp::Intersect),
        ] {
            for (at, center) in [("at the pinch", c), ("away", away)] {
                let mut doc = doc0.clone();
                let h = 0.25;
                let b = cube(
                    [center.x - h, center.y - h, center.z - h],
                    [center.x + h, center.y + h, center.z + h],
                );
                let bid = ingest(&mut doc, "box", b);
                let r = doc
                    .boolean(op, id, bid)
                    .map(|_| ())
                    .map_err(|e| format!("{e:?}"));
                if let Err(e) = holds(r, &doc) {
                    wrong.push(format!("{} {orient}: {op_name} {at}: {e}", cfg.name));
                }
            }
        }
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_fillet_or_chamfer_of_an_edge_through_the_pinch_holds() {
    let mut wrong = Vec::new();
    let mut tried = 0;
    each_pinched(|orient, cfg, t, doc0, id| {
        let c = t.apply_point(cfg.contact);
        let edges = edges_at(doc0.object(id).unwrap(), c);
        for edge in edges {
            for (kind, profile) in [
                (
                    "fillet",
                    BlendProfile::Round {
                        radius: 0.05,
                        segments: 6,
                    },
                ),
                (
                    "chamfer",
                    BlendProfile::Chamfer {
                        setback_a: 0.05,
                        setback_b: 0.05,
                    },
                ),
            ] {
                tried += 1;
                let mut doc = doc0.clone();
                let spec = BlendSpec {
                    edges: vec![edge],
                    profile,
                    pick: None,
                    primary: None,
                    corners: CornerStyle::Default,
                    stops: None,
                    handles: Vec::new(),
                };
                let r = doc
                    .blend_edges(id, &spec)
                    .map(|_| ())
                    .map_err(|e| format!("{e:?}"));
                if let Err(e) = holds(r, &doc) {
                    wrong.push(format!("{} {orient}: {kind} {edge:?}: {e}", cfg.name));
                }
            }
        }
    });
    assert!(tried > 0, "no edge runs through any pinch");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The cube's faces through the pinch, pushed out and in by 0.1.
#[test]
fn a_push_pull_of_the_cube_at_the_pinch_holds() {
    let mut wrong = Vec::new();
    let mut pushed = 0;
    each_pinched(|orient, cfg, t, doc0, id| {
        let c = t.apply_point(cfg.contact);
        let inv = t.inverse().unwrap();
        let o = doc0.object(id).unwrap();
        for f in faces_at(o, c) {
            let in_cube = o.loop_positions(o.faces()[f].outer_loop).all(|p| {
                let q = inv.apply_point(p);
                [q.x, q.y, q.z]
                    .iter()
                    .all(|&k| (-1e-9..=1.0 + 1e-9).contains(&k))
            });
            if !in_cube {
                continue;
            }
            for d in [0.1, -0.1] {
                pushed += 1;
                let mut doc = doc0.clone();
                let r = push(&mut doc, id, f, d);
                if let Err(e) = holds(r, &doc) {
                    wrong.push(format!("{} {orient}: cube face d={d}: {e}", cfg.name));
                }
            }
        }
    });
    assert!(pushed > 0, "no cube face runs through any pinch");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Pushing the second shell outward at the pinch: a push that keeps the
/// touch a point commits in every orientation, and its result holds; a
/// push that carries the contact into the cube is refused in every
/// orientation. Before, a point touch committed or was refused by how the
/// model was turned. Corner on corner: each of the second cube's three
/// faces at the corner, pushed outward, leaves the cubes touching along a
/// line; that commits in every orientation, the result holds, and undo
/// restores the pinched solid.
#[test]
fn an_outward_push_that_keeps_a_point_touch_commits_in_every_orientation() {
    let mut wrong = Vec::new();
    let mut committed = 0;
    let mut line_committed = 0;
    each_pinched(|orient, cfg, t, doc0, id| {
        let c = t.apply_point(cfg.contact);
        let inv = t.inverse().unwrap();
        let o = doc0.object(id).unwrap();
        // The second shell's faces through the pinch: those with a vertex
        // outside the unturned unit cube.
        for f in faces_at(o, c) {
            let second = o.loop_positions(o.faces()[f].outer_loop).any(|p| {
                let q = inv.apply_point(p);
                [q.x, q.y, q.z]
                    .iter()
                    .any(|&k| !(-1e-9..=1.0 + 1e-9).contains(&k))
            });
            if !second {
                continue;
            }
            let n = inv.apply_vector(o.faces()[f].plane.normal());
            let keeps_point = cfg
                .point_touch_pushes
                .iter()
                .any(|m| (n - *m).length() < 0.02);
            let mut doc = doc0.clone();
            let r = push(&mut doc, id, f, 0.1);
            let label = format!(
                "{} {orient}: face n=({:.2},{:.2},{:.2})",
                cfg.name, n.x, n.y, n.z
            );
            if cfg.outward_pushes_touch_along_a_line {
                if let Err(e) = holds(r, &doc) {
                    wrong.push(format!("{label}: line touch: {e}"));
                    continue;
                }
                if doc.state_hash() == doc0.state_hash() {
                    wrong.push(format!("{label}: the push changed nothing"));
                    continue;
                }
                // The right solid, not merely a valid one: the unit cube
                // plus the second unit cube grown by the push (2.1), still
                // one Object holding the same shells as before.
                let after = doc.object(id).unwrap();
                match after.volume() {
                    Some(v) if (v - 2.1).abs() < 1e-6 => {}
                    v => {
                        wrong.push(format!("{label}: volume {v:?}, expected 2.1"));
                        continue;
                    }
                }
                if doc.visible_object_ids().len() != 1 || after.shells().len() != o.shells().len() {
                    wrong.push(format!(
                        "{label}: {} objects, {} shells (was {})",
                        doc.visible_object_ids().len(),
                        after.shells().len(),
                        o.shells().len()
                    ));
                    continue;
                }
                match doc.undo() {
                    Ok(_) if doc.state_hash() == doc0.state_hash() => line_committed += 1,
                    Ok(_) => wrong.push(format!("{label}: undo left a different state")),
                    Err(e) => wrong.push(format!("{label}: undo: {e:?}")),
                }
            } else if keeps_point {
                match holds(r, &doc) {
                    Ok(()) => committed += 1,
                    Err(e) => wrong.push(format!("{label}: {e}")),
                }
            } else if r.is_ok() {
                wrong.push(format!("{label}: committed a push into the cube"));
            }
        }
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // Corner on corner: the second cube's three faces at the corner, in
    // four orientations.
    assert_eq!(line_committed, 12);
    // Vertex on edge from outside (3 faces) and from above (1), and vertex
    // on vertex (3), in four orientations each.
    assert_eq!(committed, 28);
}
