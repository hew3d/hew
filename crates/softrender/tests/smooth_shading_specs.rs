//! Every picture the software renderer makes is smooth-shaded: vertex normals
//! are interpolated per pixel, in the color buffer and in the normals pass.
//! Hard edges stay hard because tessellate splits the normals there, so a
//! cylinder's rim stays crisp and a box's faces stay flat.

// f64 trig builds the inputs of a native test, never a document a user
// keeps. Suppress the workspace clippy.toml ban for this integration-test
// crate.
#![allow(clippy::disallowed_methods)]

use std::collections::BTreeMap;

use kernel::{CurveGeom, Document, Point3, Vec3};
use softrender::{Camera, Projection, Rendered};

const SIZE: usize = 800;
const HALF: f64 = 0.8;
/// Pixels per meter.
const FOCAL: f64 = SIZE as f64 * 0.5 / HALF;
const RADIUS: f64 = 0.5;

fn prism(ring: &[Point3], curve: bool, height: f64) -> Document {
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
        if curve {
            sk.begin_curve_with(CurveGeom {
                center: Point3::new(0.0, 0.0, 0.0),
                radius: RADIUS,
            })
            .unwrap();
        }
        for i in 0..ring.len() {
            sk.add_segment(ring[i], ring[(i + 1) % ring.len()]).unwrap();
        }
        if curve {
            sk.end_curve();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let region = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, region, height).unwrap();
    doc
}

/// A 24-facet cylinder of radius 0.5, 1 m tall.
fn cylinder() -> Document {
    let ring: Vec<Point3> = (0..24)
        .map(|i| {
            let a = i as f64 / 24.0 * std::f64::consts::TAU;
            Point3::new(RADIUS * a.cos(), RADIUS * a.sin(), 0.0)
        })
        .collect();
    prism(&ring, true, 1.0)
}

fn render(doc: &Document, eye: Point3, target: Point3) -> Rendered {
    let items = softrender::document_items(doc);
    let ri: Vec<_> = items.iter().map(|i| i.as_render_item()).collect();
    let cam = Camera {
        eye,
        target,
        up: Vec3::new(0.0, 0.0, 1.0),
        projection: Projection::Parallel { half_height: HALF },
    };
    softrender::render(&ri, &cam, SIZE as u32, SIZE as u32).unwrap()
}

/// Shade (red of the neutral gray) then the normals pass, at a pixel.
fn pixel(r: &Rendered, x: usize, y: usize) -> [i32; 4] {
    let i = y * SIZE + x;
    assert_ne!(r.ids[i], 0, "pixel ({x}, {y}) misses the model");
    [
        r.rgba[i * 4] as i32,
        r.normals[i * 3] as i32,
        r.normals[i * 3 + 1] as i32,
        r.normals[i * 3 + 2] as i32,
    ]
}

/// The cylinder seen square on, along the row through its middle.
fn front_row() -> (Rendered, std::ops::RangeInclusive<usize>) {
    let r = render(
        &cylinder(),
        Point3::new(0.0, -5.0, 0.5),
        Point3::new(0.0, 0.0, 0.5),
    );
    // Out to 0.85 of the radius: several facets either side of the middle,
    // short of the silhouette where any shading changes fast.
    let reach = (0.85 * RADIUS * FOCAL) as usize;
    (r, SIZE / 2 - reach..=SIZE / 2 + reach)
}

/// The largest change between neighboring pixels of a row in one channel.
fn worst_step(r: &Rendered, cols: std::ops::RangeInclusive<usize>, channel: usize) -> (i32, usize) {
    let y = SIZE / 2;
    cols.clone()
        .zip(cols.skip(1))
        .map(|(a, b)| ((pixel(r, a, y)[channel] - pixel(r, b, y)[channel]).abs(), a))
        .max()
        .unwrap()
}

#[test]
fn a_cylinder_side_has_no_shading_step_between_facets() {
    let (r, cols) = front_row();
    let y = SIZE / 2;
    // The side does shade: the middle is brighter than near the edge.
    assert!(pixel(&r, SIZE / 2, y)[0] - pixel(&r, *cols.start(), y)[0] > 30);
    let (step, x) = worst_step(&r, cols, 0);
    assert!(step <= 3, "shade steps {step} levels at column {x}");
}

#[test]
fn the_normals_pass_interpolates_across_a_cylinder_side() {
    let (r, cols) = front_row();
    for channel in 1..4 {
        let (step, x) = worst_step(&r, cols.clone(), channel);
        assert!(
            step <= 3,
            "normals channel {} steps {step} levels at column {x}",
            channel - 1
        );
    }
    // And follows the true cylinder, not only a gentler staircase.
    for x in cols.step_by(17) {
        let sin = (x as f64 + 0.5 - SIZE as f64 * 0.5) / (RADIUS * FOCAL);
        let want = ((sin * 0.5 + 0.5) * 255.0).round() as i32;
        let got = pixel(&r, x, SIZE / 2)[1];
        assert!(
            (got - want).abs() <= 4,
            "column {x}: normal x byte {got}, a cylinder gives {want}"
        );
    }
}

/// Looking down 30 degrees at the front of the rim: the cap stays one flat
/// shade and the wall keeps its own right up to the edge between them.
#[test]
fn a_cylinder_rim_stays_crisp() {
    let (sin, cos) = 30f64.to_radians().sin_cos();
    let target = Point3::new(0.0, 0.0, 1.0);
    let eye = Point3::new(0.0, -5.0 * cos, 1.0 + 5.0 * sin);
    let r = render(&cylinder(), eye, target);
    let rim = SIZE / 2 + (RADIUS * sin * FOCAL).round() as usize;
    let x = SIZE / 2;
    let cap_center = pixel(&r, x, SIZE / 2);
    let cap_at_rim = pixel(&r, x, rim - 3);
    let wall_at_rim = pixel(&r, x, rim + 3);
    let wall_below = pixel(&r, x, rim + 60);
    for k in 0..4 {
        assert!(
            (cap_at_rim[k] - cap_center[k]).abs() <= 1,
            "the cap shades toward the wall: {cap_at_rim:?} vs {cap_center:?}"
        );
        assert!(
            (wall_at_rim[k] - wall_below[k]).abs() <= 1,
            "the wall shades toward the cap: {wall_at_rim:?} vs {wall_below:?}"
        );
    }
    assert!(
        (wall_at_rim[0] - cap_at_rim[0]).abs() >= 40,
        "no crisp rim: cap {cap_at_rim:?}, wall {wall_at_rim:?}"
    );
}

#[test]
fn a_box_keeps_flat_faces() {
    let ring = [
        Point3::new(-0.4, -0.4, 0.0),
        Point3::new(0.4, -0.4, 0.0),
        Point3::new(0.4, 0.4, 0.0),
        Point3::new(-0.4, 0.4, 0.0),
    ];
    let r = render(
        &prism(&ring, false, 0.8),
        Point3::new(3.0, -4.0, 3.0),
        Point3::new(0.0, 0.0, 0.4),
    );
    // Tally every covered pixel by its shade and normal. Three faces show,
    // so three values hold all but the edge lines.
    let mut tally: BTreeMap<[u8; 4], usize> = BTreeMap::new();
    let mut covered = 0;
    for i in 0..SIZE * SIZE {
        if r.ids[i] != 0 {
            covered += 1;
            let n = &r.normals[i * 3..i * 3 + 3];
            *tally.entry([r.rgba[i * 4], n[0], n[1], n[2]]).or_default() += 1;
        }
    }
    let faces: Vec<usize> = tally.values().copied().filter(|&n| n > 2000).collect();
    assert_eq!(faces.len(), 3, "faces seen: {faces:?} of {covered}");
    let flat: usize = faces.iter().sum();
    assert!(flat * 100 >= covered * 95, "{flat} of {covered} are flat");
}

/// The floor a neutral face is lit at when no headlight reaches it, as
/// softrender's `AMBIENT`.
const AMBIENT: f32 = 0.35;

/// A 1 m cube with every edge soft, seen along (1, 1, -0.75): its corner
/// normals are averaged, so parts of the visible faces carry a normal turned
/// away from the viewer. Those take no headlight (`max(0, n·view)`); they are
/// not mirrored back to lit.
#[test]
fn a_normal_turned_from_the_viewer_is_not_lit() {
    let ring = [
        Point3::new(-0.5, -0.5, 0.0),
        Point3::new(0.5, -0.5, 0.0),
        Point3::new(0.5, 0.5, 0.0),
        Point3::new(-0.5, 0.5, 0.0),
    ];
    let mut doc = prism(&ring, false, 1.0);
    let object = doc.live_object_ids()[0];
    let edges: Vec<_> = doc.object(object).unwrap().edges().keys().collect();
    assert_eq!(edges.len(), 12);
    for edge in edges {
        doc.set_edge_soft_for_test(object, edge, true);
    }
    let items = softrender::document_items(&doc);
    let base = items[0].as_render_item().mesh.colors[0];
    let floor = (base * AMBIENT * 255.0) as i32;
    let target = Point3::new(0.0, 0.0, 0.5);
    let dir = Vec3::new(1.0, 1.0, -0.75);
    let r = render(&doc, target - dir * 3.0, target);

    // The normals pass keeps reporting the true normal, z toward the viewer
    // below 128 where it points away.
    let away: Vec<usize> = (0..SIZE * SIZE)
        .filter(|&i| r.ids[i] != 0 && r.normals[i * 3 + 2] < 128)
        .collect();
    assert!(away.len() > 1000, "only {} pixels turned away", away.len());

    let lit: Vec<i32> = away
        .iter()
        .map(|&i| r.rgba[i * 4] as i32)
        .filter(|&red| red > floor)
        .collect();
    assert!(
        lit.is_empty(),
        "{} of {} turned-away pixels are lit above the ambient floor {floor}, up to {:?}",
        lit.len(),
        away.len(),
        lit.iter().max()
    );
}
