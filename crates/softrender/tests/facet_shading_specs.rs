//! One planar facet of a curved wall shades without a step across the
//! diagonal its triangulation adds: both triangles of a facet take their
//! shade (and normals-pass color) from the same normal data, never from
//! whichever corner each triangle happens to start at.
// f64 trig builds the inputs of a native test, never a document a user
// keeps. Suppress the workspace clippy.toml ban for this integration-test
// crate.
#![allow(clippy::disallowed_methods)]
use kernel::{CurveGeom, Document, Point3, Vec3};
use softrender::{Camera, Projection};

#[test]
fn one_facet_has_no_step_across_its_diagonal() {
    let mut doc = Document::new();
    let plane = kernel::Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .unwrap();
    let s = doc.add_sketch(plane);
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let c = Point3::new(0.0, 0.0, 0.0);
        sk.begin_curve_with(CurveGeom {
            center: c,
            radius: 0.5,
        })
        .unwrap();
        let n = 24;
        let ring: Vec<Point3> = (0..n)
            .map(|i| {
                let a = i as f64 / n as f64 * std::f64::consts::TAU;
                Point3::new(0.5 * a.cos(), 0.5 * a.sin(), 0.0)
            })
            .collect();
        for i in 0..n {
            sk.add_segment(ring[i], ring[(i + 1) % n]).unwrap();
        }
        sk.end_curve();
    }
    doc.end_sketch_gesture(s).unwrap();
    let region = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, region, 1.0).unwrap();
    let items = softrender::document_items(&doc);
    let mesh = &items[0].mesh;
    let ri: Vec<_> = items.iter().map(|i| i.as_render_item()).collect();
    let (w, h) = (800u32, 800u32);
    let half = 0.8;
    let cam = Camera {
        eye: Point3::new(0.0, -5.0, 0.5),
        target: Point3::new(0.0, 0.0, 0.5),
        up: Vec3::new(0.0, 0.0, 1.0),
        projection: Projection::Parallel { half_height: half },
    };
    let r = softrender::render(&ri, &cam, w, h).unwrap();
    let focal = h as f64 * 0.5 / half;
    let pix = |p: [f64; 3]| {
        let x = (w as f64 * 0.5 + p[0] * focal) as usize;
        let y = (h as f64 * 0.5 - (p[2] - 0.5) * focal) as usize;
        let i = y * w as usize + x;
        (
            r.rgba[i * 4],
            [r.normals[i * 3], r.normals[i * 3 + 1], r.normals[i * 3 + 2]],
        )
    };
    let pos = |i: u32| {
        let i = i as usize * 3;
        [
            mesh.positions[i] as f64,
            mesh.positions[i + 1] as f64,
            mesh.positions[i + 2] as f64,
        ]
    };
    let mut worst = 0i32;
    let mut worst_normal = 0i32;
    for &(_, base, count) in &mesh.face_ranges {
        if count != 4 {
            continue;
        }
        let tris: Vec<&[u32]> = mesh
            .front_triangles()
            .filter(|t| t[0] >= base && t[0] < base + count)
            .collect();
        assert_eq!(tris.len(), 2);
        let centroid = |t: &[u32]| {
            let (a, b, c) = (pos(t[0]), pos(t[1]), pos(t[2]));
            [0, 1, 2].map(|k| (a[k] + b[k] + c[k]) / 3.0)
        };
        let (c0, c1) = (centroid(tris[0]), centroid(tris[1]));
        // only facets turned well toward the camera
        if c0[1] > -0.2 {
            continue;
        }
        // two samples a few pixels either side of the shared diagonal
        let mid = [0, 1, 2].map(|k| (c0[k] + c1[k]) / 2.0);
        let near = |c: [f64; 3]| [0, 1, 2].map(|k| mid[k] + (c[k] - mid[k]) * 0.15);
        let (a, b) = (pix(near(c0)), pix(near(c1)));
        println!(
            "facet at x {:.3}: shade {} / {} normals {:?} / {:?} first-corner normals {:?} / {:?}",
            mid[0],
            a.0,
            b.0,
            a.1,
            b.1,
            &mesh.normals[tris[0][0] as usize * 3..][..3],
            &mesh.normals[tris[1][0] as usize * 3..][..3]
        );
        worst = worst.max((a.0 as i32 - b.0 as i32).abs());
        for k in 0..3 {
            worst_normal = worst_normal.max((a.1[k] as i32 - b.1[k] as i32).abs());
        }
    }
    println!("worst step across a facet diagonal: {worst} levels");
    assert!(
        worst <= 3,
        "step of {worst} levels across one flat facet's diagonal"
    );
    assert!(
        worst_normal <= 3,
        "normals pass steps {worst_normal} levels across one flat facet's diagonal"
    );
}
