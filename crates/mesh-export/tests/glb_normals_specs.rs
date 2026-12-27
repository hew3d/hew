//! GLB vertex normals: every vertex carries a unit NORMAL taken by the same
//! logic as the render mesh. Equal across a soft edge, split across a hard
//! one, and right for a subdivided Smooth object, a re-faceted band station
//! and a mirrored pose.
//!
//! Every read converts glTF's Y-up back to Hew's Z-up, so expectations are
//! written in Hew's frame.

// f64 trig builds the inputs of a native test, never a document a user
// keeps. Suppress the workspace clippy.toml ban for this integration-test
// crate.
#![allow(clippy::disallowed_methods)]

use std::collections::BTreeSet;
use std::f64::consts::TAU;

use kernel::document::{RevolveProfile, RevolveSpec};
use kernel::{
    CurveGeom, Document, MaterialPalette, NodeId, ObjectId, Plane, Point3, Transform, Vec3,
};
use mesh_export::export_glb;

type V = [f64; 3];

struct Prim {
    positions: Vec<V>,
    normals: Vec<V>,
    indices: Vec<u32>,
}

fn glb_parts(bytes: &[u8]) -> (serde_json::Value, &[u8]) {
    assert_eq!(&bytes[0..4], b"glTF", "GLB magic");
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let json = serde_json::from_slice(&bytes[20..20 + json_len]).expect("valid JSON chunk");
    (json, &bytes[20 + json_len + 8..])
}

fn accessor_bytes<'a>(json: &serde_json::Value, bin: &'a [u8], a: u64) -> (&'a [u8], usize) {
    let acc = &json["accessors"][a as usize];
    let view = &json["bufferViews"][acc["bufferView"].as_u64().unwrap() as usize];
    let start = view["byteOffset"].as_u64().unwrap_or(0) as usize
        + acc["byteOffset"].as_u64().unwrap_or(0) as usize;
    let count = acc["count"].as_u64().unwrap() as usize;
    (&bin[start..], count)
}

/// A VEC3 accessor, turned from glTF's Y-up back to Hew's Z-up.
fn vec3s(json: &serde_json::Value, bin: &[u8], a: u64) -> Vec<V> {
    let (data, count) = accessor_bytes(json, bin, a);
    (0..count)
        .map(|i| {
            let f = |k: usize| {
                let o = i * 12 + k * 4;
                f64::from(f32::from_le_bytes(data[o..o + 4].try_into().unwrap()))
            };
            [f(0), -f(2), f(1)]
        })
        .collect()
}

/// Every primitive of the file, each checked to carry one unit normal per
/// position.
fn primitives(bytes: &[u8]) -> Vec<Prim> {
    let (json, bin) = glb_parts(bytes);
    let mut out = Vec::new();
    for mesh in json["meshes"].as_array().expect("meshes") {
        for prim in mesh["primitives"].as_array().expect("primitives") {
            let attrs = &prim["attributes"];
            let positions = vec3s(&json, bin, attrs["POSITION"].as_u64().expect("POSITION"));
            let normal = attrs["NORMAL"]
                .as_u64()
                .unwrap_or_else(|| panic!("primitive has no NORMAL attribute: {attrs}"));
            let normals = vec3s(&json, bin, normal);
            assert_eq!(normals.len(), positions.len(), "one normal per vertex");
            for n in &normals {
                let len = dot(*n, *n).sqrt();
                assert!((len - 1.0).abs() < 1e-4, "normal {n:?} has length {len}");
            }
            let (data, count) =
                accessor_bytes(&json, bin, prim["indices"].as_u64().expect("indices"));
            let indices = (0..count)
                .map(|i| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap()))
                .collect();
            out.push(Prim {
                positions,
                normals,
                indices,
            });
        }
    }
    assert!(!out.is_empty());
    out
}

/// Every position in the file, read without asking for normals.
fn positions_of(bytes: &[u8]) -> Vec<V> {
    let (json, bin) = glb_parts(bytes);
    json["meshes"]
        .as_array()
        .expect("meshes")
        .iter()
        .flat_map(|m| m["primitives"].as_array().expect("primitives"))
        .flat_map(|p| vec3s(&json, bin, p["attributes"]["POSITION"].as_u64().unwrap()))
        .collect()
}

/// `(position, normal)` of every vertex.
fn vertices(prims: &[Prim]) -> Vec<(V, V)> {
    prims
        .iter()
        .flat_map(|p| p.positions.iter().copied().zip(p.normals.iter().copied()))
        .collect()
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(a: V) -> V {
    let l = dot(a, a).sqrt();
    [a[0] / l, a[1] / l, a[2] / l]
}

fn angle_deg(a: V, b: V) -> f64 {
    let d = sub(a, b);
    (2.0 * (dot(d, d).sqrt() / 2.0).min(1.0).asin()).to_degrees()
}

/// Every vertex normal is on the front side of the triangles that use it.
fn assert_normals_follow_winding(prims: &[Prim]) {
    for p in prims {
        for t in p.indices.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|k| p.positions[t[k] as usize]);
            let face = cross(sub(b, a), sub(c, a));
            for &i in t {
                let n = p.normals[i as usize];
                assert!(
                    dot(n, face) > 0.0,
                    "normal {n:?} is behind triangle {a:?} {b:?} {c:?}"
                );
            }
        }
    }
}

fn p3(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

/// A 24-facet cylinder of radius 0.5, 1 m tall, on the ground.
fn cylinder() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let plane = Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).expect("plane");
    let sketch = doc.add_sketch(plane);
    doc.begin_sketch_gesture(sketch).expect("gesture");
    {
        let sk = doc.sketch_mut(sketch).expect("live");
        sk.begin_curve_with(CurveGeom {
            center: Point3::ORIGIN,
            radius: 0.5,
        })
        .expect("curve");
        let at = |k: usize| {
            let a = TAU * (k % 24) as f64 / 24.0;
            p3(0.5 * a.cos(), 0.5 * a.sin(), 0.0)
        };
        for k in 0..24 {
            sk.add_segment(at(k), at(k + 1)).expect("segment");
        }
        sk.end_curve();
    }
    doc.end_sketch_gesture(sketch).expect("gesture");
    let regions = doc.extrudable_regions(sketch).expect("live");
    let id = doc
        .extrude_region(sketch, regions[0], 1.0)
        .expect("extrude")
        .0;
    (doc, id)
}

/// A unit cube.
fn cube() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let plane = Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).expect("plane");
    let sketch = doc.add_sketch(plane);
    doc.begin_sketch_gesture(sketch).expect("gesture");
    {
        let sk = doc.sketch_mut(sketch).expect("live");
        let q = [
            p3(0.0, 0.0, 0.0),
            p3(1.0, 0.0, 0.0),
            p3(1.0, 1.0, 0.0),
            p3(0.0, 1.0, 0.0),
        ];
        for i in 0..4 {
            sk.add_segment(q[i], q[(i + 1) % 4]).expect("segment");
        }
    }
    doc.end_sketch_gesture(sketch).expect("gesture");
    let regions = doc.extrudable_regions(sketch).expect("live");
    let id = doc
        .extrude_region(sketch, regions[0], 1.0)
        .expect("extrude")
        .0;
    (doc, id)
}

const SEGMENTS: usize = 48;

/// A solid vase profile as (radius, height): gentle bends at rings 2, 3 and
/// 6, a square shoulder between rings 4 and 5.
const VASE: &[(f64, f64)] = &[
    (0.0, 0.0),
    (0.40, 0.0),
    (0.44, 0.15),
    (0.46, 0.30),
    (0.46, 0.45),
    (0.30, 0.45),
    (0.30, 0.55),
    (0.32, 0.70),
    (0.0, 0.70),
];
const SOFT_RINGS: &[usize] = &[2, 3, 6];
const HARD_RINGS: &[usize] = &[1, 4, 5, 7];

fn softened_vase() -> Document {
    let mut doc = Document::new();
    let plane = Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, -1.0, 0.0)).expect("plane");
    let sketch = doc.add_sketch(plane);
    doc.begin_sketch_gesture(sketch).expect("gesture");
    {
        let sk = doc.sketch_mut(sketch).expect("live");
        for i in 0..VASE.len() {
            let (a, b) = (VASE[i], VASE[(i + 1) % VASE.len()]);
            sk.add_segment(p3(a.0, 0.0, a.1), p3(b.0, 0.0, b.1))
                .expect("segment");
        }
    }
    doc.end_sketch_gesture(sketch).expect("gesture");
    let regions = doc.extrudable_regions(sketch).expect("live");
    let spec = RevolveSpec {
        axis_point: Point3::ORIGIN,
        axis: Vec3::new(0.0, 0.0, 1.0),
        angle: TAU,
        segments: SEGMENTS as u32,
    };
    let (id, _) = doc
        .revolve(
            RevolveProfile::Region {
                sketch,
                region: regions[0],
            },
            &spec,
        )
        .expect("revolve");
    let (count, _) = doc.soften_by_angle(id, 20f64.to_radians()).expect("soften");
    assert!(count > 0);
    doc
}

/// The outward `(radial, z)` normal of the profile segment from `i` to `i+1`.
fn band_normal(i: usize) -> (f64, f64) {
    let (a, b) = (VASE[i], VASE[i + 1]);
    let (dr, dz) = (b.0 - a.0, b.1 - a.1);
    let l = dr.hypot(dz);
    (dz / l, -dr / l)
}

fn at_point(p: V, n: (f64, f64)) -> V {
    let r = p[0].hypot(p[1]);
    [n.0 * p[0] / r, n.0 * p[1] / r, n.1]
}

/// Checks every ring of the vase against the analytic profile: one averaged
/// normal at a soft ring, the two bands' own normals at a hard one.
fn assert_vase_rings(verts: &[(V, V)], stations: usize) {
    for &k in SOFT_RINGS.iter().chain(HARD_RINGS) {
        let (r, z) = VASE[k];
        let ring: Vec<&(V, V)> = verts
            .iter()
            .filter(|(p, _)| (p[0].hypot(p[1]) - r).abs() < 1e-5 && (p[2] - z).abs() < 1e-5)
            .collect();
        let points: BTreeSet<[i64; 2]> = ring
            .iter()
            .map(|(p, _)| [0, 1].map(|i| (p[i] * 1e5).round() as i64))
            .collect();
        assert_eq!(points.len(), stations, "stations on ring r={r} z={z}");
        let (below, above) = (band_normal(k - 1), band_normal(k));
        for (p, n) in &ring {
            let (a, b) = (at_point(*p, below), at_point(*p, above));
            if SOFT_RINGS.contains(&k) {
                let want = unit([a[0] + b[0], a[1] + b[1], a[2] + b[2]]);
                assert!(
                    angle_deg(*n, want) < 0.05,
                    "soft ring r={r} z={z} at {p:?}: {n:?}, want {want:?}"
                );
            } else {
                assert!(
                    angle_deg(*n, a) < 0.05 || angle_deg(*n, b) < 0.05,
                    "hard ring r={r} z={z} at {p:?}: {n:?}, want {a:?} or {b:?}"
                );
                for side in [a, b] {
                    assert!(
                        ring.iter().any(|(q, m)| {
                            dot(sub(*q, *p), sub(*q, *p)) < 1e-10 && angle_deg(*m, side) < 0.05
                        }),
                        "hard ring r={r} z={z} at {p:?} lacks the normal {side:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_box_splits_its_normals_at_every_hard_edge() {
    let (doc, _) = cube();
    let bytes = export_glb(&doc, 0, true, false).expect("export");
    let prims = primitives(&bytes);
    let verts = vertices(&prims);
    assert_eq!(verts.len(), 24, "four corners on each of six faces");
    for (p, n) in &verts {
        let axis = (0..3)
            .find(|&i| n[i].abs() > 0.999_9)
            .unwrap_or_else(|| panic!("box normal {n:?} is not along an axis"));
        let outward = if p[axis] > 0.5 { 1.0 } else { -1.0 };
        assert!(n[axis] * outward > 0.0, "normal {n:?} at {p:?} points in");
    }
    assert_normals_follow_winding(&prims);
}

#[test]
fn a_softened_shape_shares_normals_across_soft_rings_and_splits_at_hard_ones() {
    let doc = softened_vase();
    let bytes = export_glb(&doc, 0, true, false).expect("export");
    let prims = primitives(&bytes);
    assert_vase_rings(&vertices(&prims), SEGMENTS);
    assert_normals_follow_winding(&prims);
}

#[test]
fn refaceted_stations_carry_the_analytic_normal() {
    let (doc, _) = cylinder();
    let bytes = export_glb(&doc, 96, true, false).expect("export");
    // Twice the stored 24 facets, and more: the wall was re-faceted.
    let distinct: BTreeSet<[i64; 3]> = positions_of(&bytes)
        .iter()
        .map(|p| p.map(|c| (c * 1e5).round() as i64))
        .collect();
    assert!(distinct.len() >= 2 * 96, "{} positions", distinct.len());
    let prims = primitives(&bytes);
    let mut walls = 0;
    for (p, n) in vertices(&prims) {
        if n[2].abs() > 0.999_9 {
            continue;
        }
        walls += 1;
        let want = unit([p[0], p[1], 0.0]);
        assert!(angle_deg(n, want) < 0.05, "wall at {p:?}: {n:?}");
    }
    assert!(walls >= 2 * 96, "{walls} wall vertices");
    assert_normals_follow_winding(&prims);
}

#[test]
fn refaceted_stations_average_across_a_soft_ring() {
    let doc = softened_vase();
    let bytes = export_glb(&doc, 96, true, false).expect("export");
    // The bands refine to 96 stations per ring (checked before the normals
    // so a failure to re-facet is told apart from a wrong normal).
    let (r, z) = VASE[2];
    let stations: BTreeSet<[i64; 2]> = positions_of(&bytes)
        .iter()
        .filter(|p| (p[0].hypot(p[1]) - r).abs() < 1e-5 && (p[2] - z).abs() < 1e-5)
        .map(|p| [0, 1].map(|i| (p[i] * 1e5).round() as i64))
        .collect();
    assert_eq!(stations.len(), 96);
    let prims = primitives(&bytes);
    assert_vase_rings(&vertices(&prims), 96);
    assert_normals_follow_winding(&prims);
}

#[test]
fn a_smooth_object_exports_the_normals_the_app_draws() {
    let (mut doc, id) = cube();
    doc.set_smooth_level(id, 2).expect("smooth");
    let app = tessellate::tessellate_smoothed(
        doc.object(id).expect("live"),
        &MaterialPalette::default(),
        2,
    )
    .expect("tessellate");
    let bytes = export_glb(&doc, 0, true, false).expect("export");
    let prims = primitives(&bytes);
    let mut slanted = 0;
    for (p, n) in vertices(&prims) {
        let at: Vec<V> = (0..app.positions.len() / 3)
            .filter(|&k| (0..3).all(|i| (f64::from(app.positions[3 * k + i]) - p[i]).abs() < 1e-6))
            .map(|k| [0, 1, 2].map(|i| f64::from(app.normals[3 * k + i])))
            .collect();
        assert!(!at.is_empty(), "{p:?} is not a point of the Smooth surface");
        assert!(
            at.iter().any(|&m| angle_deg(n, m) < 0.05),
            "at {p:?}: {n:?}, the app draws {at:?}"
        );
        slanted += usize::from(n.iter().all(|c| c.abs() < 0.99));
    }
    assert!(slanted > 0, "the subdivided cube has no slanted normal");
    assert_normals_follow_winding(&prims);
}

/// A mirrored, non-uniform pose: normals take the inverse transpose, so on
/// the wall `x' = -2x` gives a normal along `(x'/4, y)`.
#[test]
fn a_mirrored_stretched_instance_transforms_normals_by_the_inverse_transpose() {
    let (mut doc, id) = cylinder();
    let (_, instance, _) = doc
        .make_component(&[NodeId::Object(id)])
        .expect("component");
    doc.transform_instance(instance, &Transform::scale(Vec3::new(-2.0, 1.0, 1.0)))
        .expect("mirror");
    assert!(doc.instance_pose(instance).expect("pose").determinant() < 0.0);
    let bytes = export_glb(&doc, 0, true, false).expect("export");
    let prims = primitives(&bytes);
    let mut walls = 0;
    for (p, n) in vertices(&prims) {
        if n[2].abs() > 0.999_9 {
            assert!(n[2] * (p[2] - 0.5) > 0.0, "cap normal {n:?} at {p:?}");
            continue;
        }
        walls += 1;
        let want = unit([p[0] / 4.0, p[1], 0.0]);
        assert!(
            angle_deg(n, want) < 0.05,
            "wall at {p:?}: {n:?}, want {want:?}"
        );
    }
    assert!(walls > 0);
    assert_normals_follow_winding(&prims);
}
