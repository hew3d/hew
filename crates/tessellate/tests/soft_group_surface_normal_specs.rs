//! Soft groups that span more than one surface: a turned shape softened by
//! angle shades as one surface.
//!
//! A soft group is the run of faces around one vertex joined across soft
//! edges. A group that holds an analytic face and more than one surface has
//! one normal per corner: the normalized sum of each member's oriented
//! normal there (the analytic surface's, flipped to the face's plane side,
//! or the plane's). That group normal outranks the per-face analytic normal.
//! A group on one surface and a group of planar faces shade as they would
//! without the rule, and blend faces keep their blend normals.

// f64 trig builds the inputs of a native test, never a document a user
// keeps. Suppress the workspace clippy.toml ban for this integration-test
// crate.
#![allow(clippy::disallowed_methods)]

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;

use kernel::document::{RevolveProfile, RevolveSpec};
use kernel::{
    CurveGeom, Document, FaceId, MaterialPalette, Object, ObjectId, Plane, Point3, SurfaceRef,
    Transform, Vec3, trig,
};
use tessellate::{RenderMesh, tessellate, tessellate_faces};

const SEGMENTS: u32 = 48;

/// A solid vase profile as (radius, height). The wall bends by under 8
/// degrees at each ring, with one square shoulder at z = 0.45: the wall
/// steps straight in from radius 0.46 to 0.30.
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

/// A walled tube off the axis: the inner wall's faces point at the axis, so
/// its analytic normals have to be flipped.
const HOLLOW: &[(f64, f64)] = &[
    (0.30, 0.0),
    (0.40, 0.0),
    (0.44, 0.20),
    (0.45, 0.40),
    (0.35, 0.40),
    (0.34, 0.20),
];

/// A shallow lid: a flat central disk meeting a cone at under 10 degrees.
const LID: &[(f64, f64)] = &[
    (0.0, 0.0),
    (0.50, 0.0),
    (0.50, 0.10),
    (0.20, 0.15),
    (0.0, 0.15),
];

fn p3(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn revolved(profile: &[(f64, f64)]) -> (Document, ObjectId) {
    let mut doc = Document::new();
    let plane = Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, -1.0, 0.0)).expect("plane");
    let sketch = doc.add_sketch(plane);
    doc.begin_sketch_gesture(sketch).expect("gesture");
    {
        let sk = doc.sketch_mut(sketch).expect("live");
        for i in 0..profile.len() {
            let (a, b) = (profile[i], profile[(i + 1) % profile.len()]);
            sk.add_segment(p3(a.0, 0.0, a.1), p3(b.0, 0.0, b.1))
                .expect("segment");
        }
    }
    doc.end_sketch_gesture(sketch).expect("gesture");
    let regions = doc.extrudable_regions(sketch).expect("live");
    assert_eq!(regions.len(), 1);
    let spec = RevolveSpec {
        axis_point: Point3::ORIGIN,
        axis: Vec3::new(0.0, 0.0, 1.0),
        angle: TAU,
        segments: SEGMENTS,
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
    (doc, id)
}

fn softened(o: &Object) -> Object {
    let (soft, count) = o.soften_by_angle(20f64.to_radians()).expect("soften");
    assert!(count > 0, "nothing softened");
    soft
}

fn mesh_of(o: &Object) -> RenderMesh {
    tessellate(o, &MaterialPalette::default()).expect("tessellate")
}

/// The vertex normal `face` carries at `p` (front copy).
fn normal_at(mesh: &RenderMesh, face: FaceId, p: Point3) -> [f64; 3] {
    let &(_, base, count) = mesh
        .face_ranges
        .iter()
        .find(|r| r.0 == face)
        .expect("face drawn");
    let want = [p.x as f32, p.y as f32, p.z as f32];
    for k in base as usize..(base + count) as usize {
        if mesh.positions[3 * k..3 * k + 3] == want {
            return [0, 1, 2].map(|i| f64::from(mesh.normals[3 * k + i]));
        }
    }
    panic!("corner {p:?} not found on {face:?}");
}

/// The face's own true normal at `p`: its analytic surface's, turned to the
/// face's plane side, else the plane's.
fn oriented_normal(o: &Object, face: FaceId, p: Point3) -> Vec3 {
    let f = &o.faces()[face];
    let n = f.plane.normal();
    match f.surface.and_then(|s| s.normal_at(p)) {
        Some(a) if a.dot(n) < 0.0 => -a,
        Some(a) => a,
        None => n,
    }
}

/// Every corner that has a soft edge, as (position, the faces joined there
/// across soft edges).
fn soft_fans(o: &Object) -> Vec<(Point3, Vec<FaceId>)> {
    let hes = o.half_edges();
    let face_of = |h| o.loops()[hes[h].loop_id].face;
    // Per vertex, the pairs of faces a soft edge joins there.
    let mut joins: BTreeMap<kernel::VertexId, Vec<(FaceId, FaceId)>> = BTreeMap::new();
    for (_, e) in o.edges() {
        let (true, Some(t)) = (e.soft, e.twin_half_edge) else {
            continue;
        };
        let h = &hes[e.half_edge];
        for v in [h.origin, hes[h.next].origin] {
            joins
                .entry(v)
                .or_default()
                .push((face_of(e.half_edge), face_of(t)));
        }
    }
    let mut fans = Vec::new();
    for (v, pairs) in joins {
        let mut groups: Vec<BTreeSet<FaceId>> = Vec::new();
        for (a, b) in pairs {
            let mut merged = BTreeSet::from([a, b]);
            groups.retain(|g| {
                if g.contains(&a) || g.contains(&b) {
                    merged.extend(g);
                    false
                } else {
                    true
                }
            });
            groups.push(merged);
        }
        for g in groups {
            fans.push((o.vertices()[v].position, g.into_iter().collect()));
        }
    }
    fans
}

fn angle_deg(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d: f64 = (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt();
    (2.0 * (d / 2.0).min(1.0).asin()).to_degrees()
}

/// Every corner of every soft fan carries the fan's normal: the normalized
/// sum of its members' oriented normals. Reports the worst miss.
fn assert_fans_shade_as_one(o: &Object) {
    let mesh = mesh_of(o);
    let fans = soft_fans(o);
    assert!(!fans.is_empty());
    let mut worst = 0.0f64;
    let mut at = Point3::ORIGIN;
    let mut bad = 0;
    for (p, faces) in &fans {
        let sum = faces.iter().fold(Vec3::new(0.0, 0.0, 0.0), |s, &f| {
            s + oriented_normal(o, f, *p)
        });
        let want = sum.normalized().expect("fan normal");
        for &f in faces {
            let miss = angle_deg(normal_at(&mesh, f, *p), [want.x, want.y, want.z]);
            if miss > 0.01 {
                bad += 1;
            }
            if miss > worst {
                (worst, at) = (miss, *p);
            }
        }
    }
    assert!(
        bad == 0,
        "{bad} corners miss their soft group's normal, worst {worst:.3} deg at {at:?}"
    );
}

/// Every drawn normal is on the outward side of its face's plane.
fn assert_normals_on_plane_side(o: &Object) {
    let mesh = mesh_of(o);
    for &(face, base, count) in &mesh.face_ranges {
        let n = o.faces()[face].plane.normal();
        for k in base as usize..(base + count) as usize {
            let m = &mesh.normals[3 * k..3 * k + 3];
            let along = f64::from(m[0]) * n.x + f64::from(m[1]) * n.y + f64::from(m[2]) * n.z;
            assert!(along > 0.0, "normal {m:?} is behind its face, normal {n:?}");
        }
    }
}

/// The distinct normals drawn at the ring of radius `r` and height `z`,
/// per ring vertex.
fn distinct_at_ring(o: &Object, r: f64, z: f64) -> Vec<usize> {
    let mesh = mesh_of(o);
    let mut counts = Vec::new();
    for v in o.vertices().values() {
        let p = v.position;
        if (p.x.hypot(p.y) - r).abs() > 1e-9 || (p.z - z).abs() > 1e-9 {
            continue;
        }
        let want = [p.x as f32, p.y as f32, p.z as f32];
        let mut seen: Vec<[f64; 3]> = Vec::new();
        for k in 0..mesh.positions.len() / 3 {
            if mesh.positions[3 * k..3 * k + 3] != want {
                continue;
            }
            let n = [0, 1, 2].map(|i| f64::from(mesh.normals[3 * k + i]));
            if seen.iter().all(|&s| angle_deg(s, n) > 0.01) {
                seen.push(n);
            }
        }
        counts.push(seen.len());
    }
    assert_eq!(counts.len(), SEGMENTS as usize, "ring r={r} z={z}");
    counts
}

fn surface_kinds(o: &Object) -> BTreeSet<&'static str> {
    o.faces()
        .values()
        .map(|f| match f.surface {
            Some(SurfaceRef::Cylinder { .. }) => "cylinder",
            Some(SurfaceRef::Cone { .. }) => "cone",
            Some(_) => "other",
            None => "plane",
        })
        .collect()
}

#[test]
fn softened_vase_has_one_normal_per_soft_corner() {
    let (doc, id) = revolved(VASE);
    let soft = softened(doc.object(id).expect("live"));
    assert_eq!(
        surface_kinds(&soft),
        BTreeSet::from(["cone", "cylinder", "plane"])
    );
    // The gentle rings: one normal where two different bands meet.
    for (r, z) in [(0.44, 0.15), (0.46, 0.30), (0.30, 0.55)] {
        let counts = distinct_at_ring(&soft, r, z);
        assert!(
            counts.iter().all(|&c| c == 1),
            "ring r={r} z={z} shades with {counts:?} normals"
        );
    }
    assert_fans_shade_as_one(&soft);
}

#[test]
fn softened_vase_keeps_two_normals_at_the_shoulder() {
    let (doc, id) = revolved(VASE);
    let soft = softened(doc.object(id).expect("live"));
    for r in [0.46, 0.30] {
        let counts = distinct_at_ring(&soft, r, 0.45);
        assert!(
            counts.iter().all(|&c| c == 2),
            "shoulder ring r={r} shades with {counts:?} normals"
        );
    }
}

#[test]
fn softened_hollow_shape_flips_inner_wall_normals_to_the_face_side() {
    let (doc, id) = revolved(HOLLOW);
    let soft = softened(doc.object(id).expect("live"));
    assert_normals_on_plane_side(&soft);
    // The inner wall's middle ring: one normal, pointing at the axis.
    let mesh = mesh_of(&soft);
    let mut corners = 0;
    for k in 0..mesh.positions.len() / 3 {
        let p = [0, 1, 2].map(|i| f64::from(mesh.positions[3 * k + i]));
        if (p[0].hypot(p[1]) - 0.34).abs() > 1e-6 || (p[2] - 0.20).abs() > 1e-6 {
            continue;
        }
        corners += 1;
        let n = [0, 1, 2].map(|i| f64::from(mesh.normals[3 * k + i]));
        assert!(n[0] * p[0] + n[1] * p[1] < 0.0, "{n:?} points outward");
    }
    assert!(corners > 0);
    assert_fans_shade_as_one(&soft);
}

#[test]
fn softened_mirrored_vase_agrees_with_each_face_side() {
    for profile in [VASE, HOLLOW] {
        let (mut doc, id) = revolved(profile);
        doc.transform_object(id, &Transform::scale(Vec3::new(-1.0, 1.0, 1.0)))
            .expect("mirror");
        let soft = softened(doc.object(id).expect("live"));
        assert!(
            surface_kinds(&soft).contains("cone"),
            "the mirror keeps the surface claims"
        );
        assert_normals_on_plane_side(&soft);
        assert_fans_shade_as_one(&soft);
    }
}

/// A group of planar cap faces and cone faces: the flat disk and the cone
/// share a normal on the ring between them.
#[test]
fn softened_lid_shares_normals_between_the_flat_disk_and_the_cone() {
    let (doc, id) = revolved(LID);
    let soft = softened(doc.object(id).expect("live"));
    assert_eq!(
        surface_kinds(&soft),
        BTreeSet::from(["cone", "cylinder", "plane"])
    );
    let counts = distinct_at_ring(&soft, 0.20, 0.15);
    assert!(
        counts.iter().all(|&c| c == 1),
        "disk-to-cone ring shades with {counts:?} normals"
    );
    assert_fans_shade_as_one(&soft);
}

#[test]
fn face_subsets_of_a_softened_vase_match_the_full_mesh() {
    let (doc, id) = revolved(VASE);
    let soft = softened(doc.object(id).expect("live"));
    let full = mesh_of(&soft);
    for &(face, base, count) in &full.face_ranges {
        let part = tessellate_faces(&soft, &[face], &MaterialPalette::default()).expect("one face");
        let range = base as usize * 3..(base + count) as usize * 3;
        assert_eq!(part.positions, full.positions[range.clone()]);
        assert_eq!(part.normals, full.normals[range]);
    }
}

/// FNV-1a over the bit patterns of everything the triangles are drawn from.
fn fingerprint(mesh: &RenderMesh) -> u64 {
    let floats = mesh
        .positions
        .iter()
        .chain(&mesh.normals)
        .chain(&mesh.colors)
        .chain(&mesh.uvs)
        .map(|f| f.to_bits());
    floats
        .chain(mesh.indices.iter().copied())
        .flat_map(u32::to_le_bytes)
        .fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
}

/// A drawn circle on the ground with `n` facets, extruded.
fn cylinder_of(radius: f64, height: f64, n: usize) -> Object {
    let mut doc = Document::new();
    let plane = Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).expect("plane");
    let sketch = doc.add_sketch(plane);
    doc.begin_sketch_gesture(sketch).expect("gesture");
    {
        let sk = doc.sketch_mut(sketch).expect("live");
        sk.begin_curve_with(CurveGeom {
            center: Point3::ORIGIN,
            radius,
        })
        .expect("curve");
        let at = |k: usize| {
            let a = TAU * (k % n) as f64 / n as f64;
            p3(radius * trig::cos(a), radius * trig::sin(a), 0.0)
        };
        for k in 0..n {
            sk.add_segment(at(k), at(k + 1)).expect("segment");
        }
        sk.end_curve();
    }
    doc.end_sketch_gesture(sketch).expect("gesture");
    let regions = doc.extrudable_regions(sketch).expect("live");
    let id = doc
        .extrude_region(sketch, regions[0], height)
        .expect("extrude")
        .0;
    doc.object(id).expect("live").clone()
}

/// A 24-facet cylinder of radius 0.5, 1 m tall.
fn cylinder() -> Object {
    cylinder_of(0.5, 1.0, 24)
}

/// An unsoftened cylinder draws bit for bit as it did before soft groups
/// reached analytic faces: radial normals on the wall, axial on the caps,
/// and a recorded fingerprint of the whole buffers.
#[test]
fn unsoftened_cylinder_mesh_is_unchanged() {
    let obj = cylinder();
    assert!(obj.edges().values().all(|e| !e.soft));
    let mesh = mesh_of(&obj);
    let mut walls = 0;
    for &(face, base, count) in &mesh.face_ranges {
        let claimed = obj.faces()[face].surface.is_some();
        walls += usize::from(claimed);
        for k in base as usize..(base + count) as usize {
            let p = [0, 1, 2].map(|i| f64::from(mesh.positions[3 * k + i]));
            let n = [0, 1, 2].map(|i| f64::from(mesh.normals[3 * k + i]));
            let want = if claimed {
                let r = p[0].hypot(p[1]);
                [p[0] / r, p[1] / r, 0.0]
            } else {
                [0.0, 0.0, if p[2] > 0.5 { 1.0 } else { -1.0 }]
            };
            assert!(angle_deg(n, want) < 1e-4, "{n:?} vs {want:?}");
        }
    }
    assert_eq!(walls, 24);
    assert_eq!(fingerprint(&mesh), CYLINDER_FINGERPRINT);
}

/// Unsoftened, the vase's bands keep their own cone and cylinder normals.
#[test]
fn unsoftened_vase_mesh_is_unchanged() {
    let (doc, id) = revolved(VASE);
    let obj = doc.object(id).expect("live");
    // The sweep marks its own facet seams soft, each within one band. The
    // facets of a band carry claims that differ in the last bits, so "one
    // surface" cannot mean equal `SurfaceRef` values.
    for (p, faces) in soft_fans(obj) {
        let first = oriented_normal(obj, faces[0], p);
        for &f in &faces {
            let n = oriented_normal(obj, f, p);
            assert!(n.dot(first) > 1.0 - 1e-12, "a soft fan spans two bands");
        }
    }
    assert_eq!(fingerprint(&mesh_of(obj)), VASE_FINGERPRINT);
}

const CYLINDER_FINGERPRINT: u64 = 7_383_050_098_494_511_195;
const VASE_FINGERPRINT: u64 = 1_567_980_787_258_796_699;

/// A group on one surface is left alone: softening a cylinder's wall seams
/// changes no drawn corner.
#[test]
fn softening_a_cylinder_changes_no_normal() {
    let obj = cylinder();
    let soft = softened(&obj);
    let (before, after) = (mesh_of(&obj), mesh_of(&soft));
    assert_eq!(before.positions, after.positions);
    assert_eq!(before.normals, after.normals);
}

/// A soft group of planar faces with no analytic surface shades with the
/// normalized sum of its plane normals.
#[test]
fn planar_soft_group_shades_with_the_sum_of_its_planes() {
    let n = 8usize;
    let mut pts: Vec<Point3> = (0..n)
        .map(|i| {
            let a = TAU * i as f64 / n as f64;
            p3(a.cos(), a.sin(), 0.0)
        })
        .collect();
    // Off center, so the apex faces bend unevenly.
    pts.push(p3(0.2, 0.1, 0.4));
    let mut faces: Vec<Vec<usize>> = (0..n).map(|i| vec![i, (i + 1) % n, n]).collect();
    faces.push((0..n).rev().collect());
    let obj = Object::from_polygons(&pts, &faces).expect("pyramid");
    let (soft, count) = obj.soften_by_angle(70f64.to_radians()).expect("soften");
    assert_eq!(count, n);
    assert!(soft.faces().values().all(|f| f.surface.is_none()));
    assert_fans_shade_as_one(&soft);
}

fn filleted_box() -> Object {
    let pts = [
        p3(0.0, 0.0, 0.0),
        p3(1.0, 0.0, 0.0),
        p3(1.0, 1.0, 0.0),
        p3(0.0, 1.0, 0.0),
        p3(0.0, 0.0, 1.0),
        p3(1.0, 0.0, 1.0),
        p3(1.0, 1.0, 1.0),
        p3(0.0, 1.0, 1.0),
    ];
    let faces = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ];
    let obj = Object::from_polygons(&pts, &faces).expect("box");
    let edge = obj
        .edges()
        .keys()
        .find(|&e| {
            let (a, b) = obj.edge_endpoints(e).expect("edge");
            a.y.abs() < 1e-12 && b.y.abs() < 1e-12 && a.z > 0.5 && b.z > 0.5
        })
        .expect("top front edge");
    let spec = blend_spec(
        vec![edge],
        kernel::BlendProfile::Round {
            radius: 0.2,
            segments: 6,
        },
    );
    obj.blend_edges(&spec).expect("fillet").0
}

/// Blend faces keep their blend normals when their seams and rails are
/// softened.
#[test]
fn blend_normals_outrank_soft_groups() {
    let obj = filleted_box();
    let soft = softened(&obj);
    let (before, after) = (mesh_of(&obj), mesh_of(&soft));
    assert_eq!(before.positions, after.positions);
    let mut blended = 0;
    for &(face, base, count) in &after.face_ranges {
        if soft.faces()[face].blend.is_none() {
            continue;
        }
        blended += 1;
        let range = base as usize * 3..(base + count) as usize * 3;
        assert_eq!(before.normals[range.clone()], after.normals[range]);
    }
    assert_eq!(blended, 6);
}

/// A flat face beside a softened fillet rail stays flat: the strip's
/// analytic normal on the rail is the flat face's own.
#[test]
fn flat_face_beside_a_softened_fillet_rail_stays_flat() {
    let soft = softened(&filleted_box());
    let mesh = mesh_of(&soft);
    let mut worst = 0.0f64;
    for &(face, base, count) in &mesh.face_ranges {
        let f = &soft.faces()[face];
        if f.blend.is_some() {
            continue;
        }
        let n = f.plane.normal();
        for k in base as usize..(base + count) as usize {
            let m = [0, 1, 2].map(|i| f64::from(mesh.normals[3 * k + i]));
            worst = worst.max(angle_deg(m, [n.x, n.y, n.z]));
        }
    }
    assert!(worst < 0.01, "a flat face tilts {worst:.3} deg");
}

/// After softening at the default angle, a claimed wall and the blend beside
/// it draw the same normal at both ends of every rail between them.
fn assert_rails_match_after_soften(obj: &Object) {
    let soft = softened(obj);
    let mesh = mesh_of(&soft);
    let hes = soft.half_edges();
    let (mut rails, mut worst) = (0, 0.0f64);
    for (_, e) in soft.edges() {
        let (true, Some(t)) = (e.soft, e.twin_half_edge) else {
            continue;
        };
        let h = &hes[e.half_edge];
        let fa = soft.loops()[h.loop_id].face;
        let fb = soft.loops()[hes[t].loop_id].face;
        let (a, b) = (&soft.faces()[fa], &soft.faces()[fb]);
        let wall_beside_blend = (a.blend.is_none() && a.surface.is_some() && b.blend.is_some())
            || (b.blend.is_none() && b.surface.is_some() && a.blend.is_some());
        if !wall_beside_blend {
            continue;
        }
        rails += 1;
        for v in [h.origin, hes[h.next].origin] {
            let p = soft.vertices()[v].position;
            worst = worst.max(angle_deg(normal_at(&mesh, fa, p), normal_at(&mesh, fb, p)));
        }
    }
    assert!(rails > 0, "no soft rail between a wall and the blend");
    assert!(worst < 0.01, "a rail shows a {worst:.3} deg normal jump");
}

/// Two perpendicular pipes with the loop where they meet filleted. The strip
/// claims no surface, and its rails take the pipes' own normals.
#[test]
fn walls_beside_a_softened_swept_fillet_match_it_at_the_rails() {
    let along = |radius: f64, height: f64, t: Transform| {
        let mut o = cylinder_of(radius, height, 48);
        o.apply_transform(&t).expect("pose");
        o
    };
    let a = along(0.1, 1.0, Transform::translation(Vec3::new(0.0, 0.0, -0.5)));
    let turn = Transform::rotation(Vec3::new(1.0, 0.0, 0.0), -std::f64::consts::FRAC_PI_2)
        .expect("rotation");
    let b = along(0.07, 0.5, turn);
    let tee =
        Object::boolean(kernel::BooleanOp::Union, &a, &b, &Transform::IDENTITY).expect("union");
    let junction: Vec<_> = tee
        .edges()
        .keys()
        .filter(|&e| {
            let (x, y) = tee.edge_faces_for_test(e).expect("edge");
            match (tee.faces()[x].surface, tee.faces()[y].surface) {
                (
                    Some(SurfaceRef::Cylinder { axis: p, .. }),
                    Some(SurfaceRef::Cylinder { axis: q, .. }),
                ) => p.dot(q).abs() < 0.5,
                _ => false,
            }
        })
        .collect();
    let spec = blend_spec(
        junction,
        kernel::BlendProfile::Round {
            radius: 0.02,
            segments: 4,
        },
    );
    assert_rails_match_after_soften(&tee.blend_edges(&spec).expect("fillet").0);
}

/// A shallow chamfer round a cylinder's rim meets the wall under 20 degrees.
#[test]
fn wall_beside_a_softened_rim_chamfer_matches_it_at_the_rail() {
    let obj = cylinder();
    let rim: Vec<_> = obj
        .edges()
        .keys()
        .filter(|&e| {
            let (a, b) = obj.edge_endpoints(e).expect("edge");
            (a.z - 1.0).abs() < 1e-9 && (b.z - 1.0).abs() < 1e-9
        })
        .collect();
    let spec = blend_spec(
        rim,
        kernel::BlendProfile::Chamfer {
            setback_a: 0.03,
            setback_b: 0.2,
        },
    );
    assert_rails_match_after_soften(&obj.blend_edges(&spec).expect("chamfer").0);
}

fn blend_spec(edges: Vec<kernel::EdgeId>, profile: kernel::BlendProfile) -> kernel::BlendSpec {
    kernel::BlendSpec {
        pick: None,
        edges,
        profile,
        primary: None,
        corners: kernel::CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}
