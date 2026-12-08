//! Soft-edge shading: a vertex inside a soft region shades with one normal
//! taken over the whole fan of faces joined to it by soft edges, so two
//! faces joined by a soft edge carry the same vertex normal at both ends of
//! that edge, whatever the vertex's valence.

// f64 trig builds the inputs of a native test, never a document a user
// keeps. Suppress the workspace clippy.toml ban for this integration-test
// crate.
#![allow(clippy::disallowed_methods)]
use kernel::{MaterialPalette, Object, Point3};

/// Largest angle (degrees) between the normals the two faces of any soft
/// edge carry at a shared endpoint.
fn worst_seam(obj: &Object) -> (f64, usize) {
    let mesh = tessellate::tessellate(obj, &MaterialPalette::default()).unwrap();
    let normal_at = |face, p: Point3| -> [f32; 3] {
        let &(_, base, count) = mesh.face_ranges.iter().find(|r| r.0 == face).unwrap();
        for k in base as usize..(base + count) as usize {
            let q = &mesh.positions[3 * k..3 * k + 3];
            if q == [p.x as f32, p.y as f32, p.z as f32] {
                return [
                    mesh.normals[3 * k],
                    mesh.normals[3 * k + 1],
                    mesh.normals[3 * k + 2],
                ];
            }
        }
        panic!("corner not found");
    };
    let hes = obj.half_edges();
    let mut worst = 0.0f64;
    let mut soft = 0;
    for (_, e) in obj.edges() {
        let (true, Some(t)) = (e.soft, e.twin_half_edge) else {
            continue;
        };
        soft += 1;
        let h = &hes[e.half_edge];
        let fa = obj.loops()[h.loop_id].face;
        let fb = obj.loops()[hes[t].loop_id].face;
        for v in [h.origin, hes[h.next].origin] {
            let p = obj.vertices()[v].position;
            let (a, b) = (normal_at(fa, p), normal_at(fb, p));
            let d: f64 = (0..3)
                .map(|i| (a[i] as f64 - b[i] as f64).powi(2))
                .sum::<f64>()
                .sqrt();
            worst = worst.max((2.0 * (d / 2.0).min(1.0).asin()).to_degrees());
        }
    }
    (worst, soft)
}

#[test]
fn soft_octagonal_pyramid_seams_share_normals() {
    let n = 8usize;
    let mut pts: Vec<Point3> = (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            Point3::new(a.cos(), a.sin(), 0.0)
        })
        .collect();
    pts.push(Point3::new(0.0, 0.0, 0.5));
    let mut faces: Vec<Vec<usize>> = (0..n).map(|i| vec![i, (i + 1) % n, n]).collect();
    faces.push((0..n).rev().collect());
    let obj = Object::from_polygons(&pts, &faces).unwrap();
    let (soft, count) = obj.soften_by_angle(60f64.to_radians()).unwrap();
    assert_eq!(count, 8);
    let (worst, _) = worst_seam(&soft);
    println!("pyramid: worst normal jump across a soft edge = {worst:.3} deg");
    assert!(worst < 0.01, "soft seam shows a {worst:.3} deg normal jump");
}

/// The apex of a symmetric soft cone shades straight up from every face.
#[test]
fn soft_octagonal_pyramid_apex_shades_along_the_axis() {
    let n = 8usize;
    let mut pts: Vec<Point3> = (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            Point3::new(a.cos(), a.sin(), 0.0)
        })
        .collect();
    pts.push(Point3::new(0.0, 0.0, 0.5));
    let mut faces: Vec<Vec<usize>> = (0..n).map(|i| vec![i, (i + 1) % n, n]).collect();
    faces.push((0..n).rev().collect());
    let obj = Object::from_polygons(&pts, &faces).unwrap();
    let (soft, _) = obj.soften_by_angle(60f64.to_radians()).unwrap();
    let mesh = tessellate::tessellate(&soft, &MaterialPalette::default()).unwrap();
    let mut apex_corners = 0;
    for k in 0..mesh.positions.len() / 3 {
        if mesh.positions[3 * k..3 * k + 3] != [0.0, 0.0, 0.5] {
            continue;
        }
        apex_corners += 1;
        let nrm = &mesh.normals[3 * k..3 * k + 3];
        assert!(
            nrm[0].abs() < 1e-5 && nrm[1].abs() < 1e-5 && (nrm[2] - 1.0).abs() < 1e-5,
            "apex normal {nrm:?}, want (0, 0, 1)"
        );
    }
    assert_eq!(apex_corners, n, "one apex corner per lateral face");
}

/// A closed UV sphere (quads with triangle caps), softened by angle: the
/// shape of an imported smooth mesh.
#[test]
fn soft_sphere_seams_share_normals() {
    let (seg, rings) = (24usize, 12usize);
    let mut pts = vec![Point3::new(0.0, 0.0, -1.0)];
    for r in 1..rings {
        let phi = std::f64::consts::PI * (r as f64 / rings as f64 - 0.5);
        for s in 0..seg {
            let th = std::f64::consts::TAU * s as f64 / seg as f64;
            pts.push(Point3::new(
                phi.cos() * th.cos(),
                phi.cos() * th.sin(),
                phi.sin(),
            ));
        }
    }
    let top = pts.len();
    pts.push(Point3::new(0.0, 0.0, 1.0));
    let at = |r: usize, s: usize| 1 + (r - 1) * seg + s % seg;
    let mut faces = Vec::new();
    for s in 0..seg {
        faces.push(vec![0, at(1, s + 1), at(1, s)]);
        for r in 1..rings - 1 {
            faces.push(vec![at(r, s), at(r, s + 1), at(r + 1, s + 1), at(r + 1, s)]);
        }
        faces.push(vec![at(rings - 1, s), at(rings - 1, s + 1), top]);
    }
    let obj = Object::from_polygons(&pts, &faces).unwrap();
    let (soft, count) = obj.soften_by_angle(40f64.to_radians()).unwrap();
    assert_eq!(count, soft.edges().len());
    let (worst, _) = worst_seam(&soft);
    println!("sphere: {count} soft edges, worst jump = {worst:.3} deg (facet step 15 deg)");
    assert!(worst < 0.01, "soft seam shows a {worst:.3} deg normal jump");
}
