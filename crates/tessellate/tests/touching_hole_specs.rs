//! Tessellation of faces whose loops share a vertex (ARCHITECTURE §2.4:
//! every loop simple, loops of one face may touch at isolated points): a
//! circle tangent to the face's edge at one point leaves the face around it
//! with a hole sharing that vertex with its outer loop, and two circles
//! touching inside a face leave two holes sharing one vertex.
//!
//! Each such face triangulates with no gap and no overlap: its triangles
//! all wind with the face, none is degenerate, and their areas sum to the
//! face's net area (outer less holes). Property-tested over random circles
//! on a lattice that makes the touches exact.

use kernel::trig;
use std::f64::consts::{PI, TAU};

use kernel::{CurveGeom, Document, FaceId, Object, ObjectId, Plane, Point3, Vec3};
use proptest::prelude::*;

/// Below this area (m²) a triangle is degenerate. A geometric threshold of
/// the test, far under any facet a drawn circle makes.
const DEGENERATE_AREA: f64 = 1e-14;

/// Relative error allowed between the triangles' summed area and the face's
/// net area: the f32 output buffers carry about 7 significant digits.
const AREA_REL_TOL: f64 = 1e-5;

fn ground() -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .expect("ground")
}

/// A `w × d × 1` box, its top face's plane.
fn boxed(w: f64, d: f64) -> (Document, ObjectId, Plane) {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    let c = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(w, 0.0, 0.0),
        Point3::new(w, d, 0.0),
        Point3::new(0.0, d, 0.0),
    ];
    {
        let sk = doc.sketch_mut(s).expect("sketch");
        for i in 0..4 {
            sk.add_segment(c[i], c[(i + 1) % 4]).expect("segment");
        }
    }
    let r = doc.extrudable_regions(s).expect("regions")[0];
    let (id, _) = doc.extrude_region(s, r, 1.0).expect("extrude");
    let top = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 1.0),
        Point3::new(1.0, 0.0, 1.0),
        Point3::new(0.0, 1.0, 1.0),
    ])
    .expect("top");
    (doc, id, top)
}

/// `n` points of the circle about `(cx, cy)` on the top (z = 1), vertex `i`
/// at angle `phase + TAU i / n`.
fn ring(cx: f64, cy: f64, r: f64, n: usize, phase: f64) -> Vec<Point3> {
    (0..n)
        .map(|i| {
            let a = phase + TAU * i as f64 / n as f64;
            Point3::new(cx + r * trig::cos(a), cy + r * trig::sin(a), 1.0)
        })
        .collect()
}

/// Draws `pts` as one closed curve on the top through one draft.
fn draw(doc: &mut Document, id: ObjectId, top: Plane, pts: &[Point3], cx: f64, cy: f64, r: f64) {
    doc.draft(top, None, &[id], "Circle", |sk| {
        sk.begin_curve_with(CurveGeom {
            center: Point3::new(cx, cy, 1.0),
            radius: r,
        })?;
        for i in 0..pts.len() {
            sk.add_segment(pts[i], pts[(i + 1) % pts.len()])?;
        }
        sk.end_curve();
        Ok(())
    })
    .expect("the circle draws");
}

/// Whether some face holds two loops sharing a vertex.
fn has_touching_loops(obj: &Object) -> bool {
    obj.faces().values().any(|face| {
        let loops: Vec<Vec<kernel::VertexId>> = std::iter::once(face.outer_loop)
            .chain(face.inner_loops.iter().copied())
            .map(|l| {
                obj.loop_half_edges(l)
                    .map(|h| obj.half_edges()[h].origin)
                    .collect()
            })
            .collect();
        (0..loops.len())
            .any(|i| (i + 1..loops.len()).any(|j| loops[i].iter().any(|v| loops[j].contains(v))))
    })
}

fn signed_area(ring: &[Point3], n: Vec3) -> f64 {
    let mut acc = Vec3::ZERO;
    for i in 0..ring.len() {
        acc = acc + ring[i].to_vec().cross(ring[(i + 1) % ring.len()].to_vec());
    }
    0.5 * acc.dot(n)
}

/// Tessellates `obj` and checks every face: each triangle winds with the
/// face and is not degenerate, and the triangles' areas sum to the face's
/// net area.
fn assert_tessellates_exactly(obj: &Object) {
    let mesh = tessellate::tessellate(obj, &kernel::MaterialPalette::default())
        .expect("the object tessellates");
    let pos = |i: u32| {
        let k = i as usize * 3;
        Point3::new(
            f64::from(mesh.positions[k]),
            f64::from(mesh.positions[k + 1]),
            f64::from(mesh.positions[k + 2]),
        )
    };
    let face_of = |i: u32| -> FaceId {
        mesh.face_ranges
            .iter()
            .find(|&&(_, base, count)| i >= base && i < base + count)
            .map(|&(f, _, _)| f)
            .expect("a vertex of some face")
    };
    let mut sums: std::collections::BTreeMap<FaceId, f64> = std::collections::BTreeMap::new();
    for tri in mesh.front_triangles() {
        let f = face_of(tri[0]);
        assert!(
            tri.iter().all(|&i| face_of(i) == f),
            "a triangle spans two faces"
        );
        let n = obj.faces()[f].plane.normal();
        let (a, b, c) = (pos(tri[0]), pos(tri[1]), pos(tri[2]));
        let area = 0.5 * (b - a).cross(c - a).dot(n);
        assert!(
            area > DEGENERATE_AREA,
            "a degenerate or flipped triangle: {area}"
        );
        *sums.entry(f).or_default() += area;
    }
    for (f, face) in obj.faces() {
        let n = face.plane.normal();
        let net: f64 = std::iter::once(face.outer_loop)
            .chain(face.inner_loops.iter().copied())
            .map(|l| signed_area(&obj.loop_positions(l).collect::<Vec<_>>(), n))
            .sum();
        let got = sums.get(&f).copied().unwrap_or(0.0);
        assert!(
            (got - net).abs() <= AREA_REL_TOL * net.abs(),
            "face {f:?}: triangles cover {got}, the face is {net}"
        );
    }
}

#[test]
fn a_hole_touching_the_outer_loop_tessellates_with_no_gap_or_overlap() {
    let (mut doc, id, top) = boxed(2.0, 2.0);
    // Rim on the bottom edge at (1, 0): vertex 0 at angle -pi/2.
    let pts = ring(1.0, 0.5, 0.5, 72, -PI / 2.0);
    draw(&mut doc, id, top, &pts, 1.0, 0.5, 0.5);
    let obj = doc.object(id).expect("box");
    assert!(has_touching_loops(obj));
    assert_tessellates_exactly(obj);
}

#[test]
fn two_holes_sharing_a_vertex_tessellate_with_no_gap_or_overlap() {
    let (mut doc, id, top) = boxed(2.0, 2.0);
    let a = ring(0.6, 1.0, 0.3, 24, 0.0);
    let mut b = ring(1.2, 1.0, 0.3, 24, 0.0);
    b[12] = a[0];
    draw(&mut doc, id, top, &a, 0.6, 1.0, 0.3);
    draw(&mut doc, id, top, &b, 1.2, 1.0, 0.3);
    let obj = doc.object(id).expect("box");
    assert!(has_touching_loops(obj));
    assert_tessellates_exactly(obj);
}

/// The lattice case the property test draws from: a `wq × dq` box (in
/// 0.1 m units) with a circle of radius `rq` (same units) and `4·n4`
/// facets, its rim snapped onto edge `side` (0 bottom, 1 right, 2 top, 3
/// left) at fraction `along`/10 of that edge's free run, and with `second`
/// a half-radius circle touching the first at its far point when it fits
/// clear of every edge. `None` when the circle does not fit the box.
fn touching_case(
    wq: u32,
    dq: u32,
    side: u8,
    rq: u32,
    along: u32,
    n4: usize,
    second: bool,
) -> Option<(Document, ObjectId)> {
    let q = 0.1;
    let (w, d) = (f64::from(wq) * q, f64::from(dq) * q);
    let r = f64::from(rq) * q;
    let n = n4 * 4;
    let t = f64::from(along) / 10.0;
    // Center one radius in from the chosen edge, the rim on it.
    let (cx, cy, phase) = match side {
        0 => (r + t * (w - 2.0 * r), r, -PI / 2.0),
        1 => (w - r, r + t * (d - 2.0 * r), 0.0),
        2 => (r + t * (w - 2.0 * r), d - r, PI / 2.0),
        _ => (r, r + t * (d - 2.0 * r), PI),
    };
    if !(w > 2.0 * r && d > 2.0 * r) {
        return None;
    }
    let (mut doc, id, top) = boxed(w, d);
    let mut a = ring(cx, cy, r, n, phase);
    // The rim exactly on the edge.
    a[0] = match side {
        0 => Point3::new(a[0].x, 0.0, 1.0),
        1 => Point3::new(w, a[0].y, 1.0),
        2 => Point3::new(a[0].x, d, 1.0),
        _ => Point3::new(0.0, a[0].y, 1.0),
    };
    draw(&mut doc, id, top, &a, cx, cy, r);
    if second {
        // A second, smaller circle outside the first, touching it at
        // the first's far point (vertex n/2, opposite the rim): its
        // vertex 0, at angle `phase` from its own center, is that point.
        let far = a[n / 2];
        let r2 = 0.5 * r;
        let (dx, dy) = (far.x - cx, far.y - cy);
        let len = trig::hypot(dx, dy);
        let (c2x, c2y) = (far.x + dx / len * r2, far.y + dy / len * r2);
        // Clear of every edge by a margin, so the second circle touches only
        // the first.
        let m = r2 + 1e-3;
        let inside = |x: f64, y: f64| x > m && y > m && x < w - m && y < d - m;
        if inside(c2x, c2y) {
            let mut b = ring(c2x, c2y, r2, n, phase);
            b[0] = far;
            draw(&mut doc, id, top, &b, c2x, c2y, r2);
        }
    }
    Some((doc, id))
}

/// A 2.9 × 2.6 top with a 44-facet circle of radius 0.2 on its right edge
/// and a radius-0.1 circle touching it on the left. Ear clipping fans the
/// far top-left corner across the small circle's lower chords, and the
/// fan's first triangle sits at that corner's tangent to the circle: its
/// apex is 5.7e-8 m off a 2.44 m side, under the f32 quantum of the
/// coordinates, so the rounded buffers would wind it backwards. The
/// tessellation must leave such a triangle out rather than write it
/// inverted (the property test's first found counterexample).
#[test]
fn a_fan_tangent_to_a_hole_writes_no_inverted_sliver() {
    let (doc, id) = touching_case(29, 26, 1, 2, 9, 11, true).expect("the circles fit");
    let obj = doc.object(id).expect("box");
    obj.validate().expect("valid");
    assert!(has_touching_loops(obj));
    assert_tessellates_exactly(obj);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// A circle on a 0.1 m lattice inside a random box top, its rim snapped
    /// onto one of the four edges along an axis (an exact one-point touch),
    /// and optionally a second circle touching the first at its far side.
    #[test]
    fn touching_holes_tessellate_with_no_gap_or_overlap(
        wq in 10u32..=30, dq in 10u32..=30,
        side in 0u8..4, rq in 1u32..=4, along in 1u32..=9, n4 in 6usize..=18,
        second in proptest::bool::ANY,
    ) {
        let case = touching_case(wq, dq, side, rq, along, n4, second);
        prop_assume!(case.is_some());
        let (doc, id) = case.unwrap();
        let obj = doc.object(id).expect("box");
        obj.validate().expect("valid");
        prop_assert!(has_touching_loops(obj));
        assert_tessellates_exactly(obj);
    }
}

// ------------------------------------------- several holes at one point

/// Draws the closed triangle `t` (x, y on the top, z = 1) through one draft.
fn draw_triangle(doc: &mut Document, id: ObjectId, top: Plane, t: [(f64, f64); 3]) {
    let q: Vec<Point3> = t.iter().map(|&(x, y)| Point3::new(x, y, 1.0)).collect();
    doc.draft(top, None, &[id], "Triangle", |sk| {
        for i in 0..3 {
            sk.add_segment(q[i], q[(i + 1) % 3])?;
        }
        Ok(())
    })
    .expect("the triangle draws");
}

/// A 12 × 12 box with the triangles `tris` drawn on its top in order.
fn box_with_triangles(tris: &[[(f64, f64); 3]]) -> (Document, ObjectId) {
    let (mut doc, id, top) = boxed(12.0, 12.0);
    for &t in tris {
        draw_triangle(&mut doc, id, top, t);
    }
    (doc, id)
}

/// Triangulates `outer` with `holes` (each re-wound clockwise about +Z, the
/// kernel's inner-loop winding) directly through `triangulate_face`, and
/// checks that every triangle winds counterclockwise, none is degenerate,
/// and their areas sum to the net area.
fn assert_triangulates_exactly(label: &str, outer: &[(f64, f64)], holes: &[Vec<(f64, f64)>]) {
    let to3 = |r: &[(f64, f64)]| -> Vec<Point3> {
        r.iter().map(|&(x, y)| Point3::new(x, y, 0.0)).collect()
    };
    let z = Vec3::new(0.0, 0.0, 1.0);
    let outer = to3(outer);
    let holes: Vec<Vec<Point3>> = holes
        .iter()
        .map(|h| {
            let mut h = to3(h);
            if signed_area(&h, z) > 0.0 {
                h.reverse();
            }
            h
        })
        .collect();
    let net = signed_area(&outer, z) + holes.iter().map(|h| signed_area(h, z)).sum::<f64>();
    let all: Vec<Point3> = outer
        .iter()
        .chain(holes.iter().flatten())
        .copied()
        .collect();
    let tris = kernel::triangulate::triangulate_face(&outer, &holes, z)
        .unwrap_or_else(|e| panic!("{label}: {e:?}"));
    let mut sum = 0.0;
    for t in &tris {
        let (a, b, c) = (all[t[0]], all[t[1]], all[t[2]]);
        let area = 0.5 * (b - a).cross(c - a).dot(z);
        assert!(
            area > DEGENERATE_AREA,
            "{label}: a degenerate or flipped triangle {area} at {a:?} {b:?} {c:?}"
        );
        sum += area;
    }
    assert!(
        (sum - net).abs() <= 1e-9 * net.abs(),
        "{label}: triangles cover {sum}, the face is {net}"
    );
}

const SQUARE_12: [(f64, f64); 4] = [(0.0, 0.0), (12.0, 0.0), (12.0, 12.0), (0.0, 12.0)];

/// Two triangles drawn from one point on the top's edge leave two holes
/// that share that point with the outer loop and with each other. The
/// second hole spliced in at that point must go into the ring occurrence
/// whose wedge holds it, not the first occurrence found, whatever order
/// the triangles were drawn in.
#[test]
fn two_triangles_from_one_edge_point_tessellate_with_no_gap_or_overlap() {
    let a = [(6.0, 0.0), (11.0, 1.0), (10.0, 2.0)];
    let b = [(6.0, 0.0), (9.0, 3.0), (8.0, 4.0)];
    for order in [[a, b], [b, a]] {
        let (doc, id) = box_with_triangles(&order);
        let obj = doc.object(id).expect("box");
        obj.validate().expect("valid");
        assert!(has_touching_loops(obj));
        assert_tessellates_exactly(obj);
    }
}

/// Three triangles drawn from one interior point leave three holes meeting
/// at that point. Every drawing order tessellates exactly.
#[test]
fn three_triangles_from_one_interior_point_tessellate_with_no_gap_or_overlap() {
    let a = [(6.0, 6.0), (10.0, 6.0), (10.0, 8.0)];
    let b = [(6.0, 6.0), (2.0, 6.0), (2.0, 4.0)];
    let c = [(6.0, 6.0), (3.0, 3.0), (4.0, 2.0)];
    for order in [
        [a, b, c],
        [a, c, b],
        [b, a, c],
        [b, c, a],
        [c, a, b],
        [c, b, a],
    ] {
        let (doc, id) = box_with_triangles(&order);
        let obj = doc.object(id).expect("box");
        obj.validate().expect("valid");
        assert!(has_touching_loops(obj));
        assert_tessellates_exactly(obj);
    }
}

/// Hole loops of one face, each a ring of plane points.
type Holes = Vec<Vec<(f64, f64)>>;

/// The same configurations straight through `triangulate_face`, in every
/// hole order, plus holes meeting at an outer corner and a fan of five
/// holes on one edge point: wherever several holes share a point, each is
/// spliced into the ring occurrence whose wedge contains it.
#[test]
fn holes_sharing_one_point_triangulate_exactly_in_any_order() {
    let edge_a = vec![(6.0, 0.0), (11.0, 1.0), (10.0, 2.0)];
    let edge_b = vec![(6.0, 0.0), (9.0, 3.0), (8.0, 4.0)];
    let corner_a = vec![(0.0, 0.0), (6.0, 2.0), (5.0, 3.0)];
    let corner_b = vec![(0.0, 0.0), (3.0, 5.0), (2.0, 6.0)];
    let hub_a = vec![(6.0, 6.0), (10.0, 6.0), (10.0, 8.0)];
    let hub_b = vec![(6.0, 6.0), (2.0, 6.0), (2.0, 4.0)];
    let hub_c = vec![(6.0, 6.0), (3.0, 3.0), (4.0, 2.0)];
    // Five thin 10° triangles fanned about (6, 0), 30° apart.
    let fan: Holes = (0..5)
        .map(|k| {
            let a0 = (20.0 + 30.0 * k as f64).to_radians();
            let a1 = a0 + 10.0_f64.to_radians();
            vec![
                (6.0, 0.0),
                (6.0 + 4.0 * trig::cos(a0), 4.0 * trig::sin(a0)),
                (6.0 + 4.0 * trig::cos(a1), 4.0 * trig::sin(a1)),
            ]
        })
        .collect();
    let cases: Vec<(&str, Holes)> = vec![
        ("edge ab", vec![edge_a.clone(), edge_b.clone()]),
        ("edge ba", vec![edge_b, edge_a]),
        ("corner ab", vec![corner_a.clone(), corner_b.clone()]),
        ("corner ba", vec![corner_b, corner_a]),
        ("hub abc", vec![hub_a.clone(), hub_b.clone(), hub_c.clone()]),
        ("hub acb", vec![hub_a.clone(), hub_c.clone(), hub_b.clone()]),
        ("hub bac", vec![hub_b.clone(), hub_a.clone(), hub_c.clone()]),
        ("hub bca", vec![hub_b.clone(), hub_c.clone(), hub_a.clone()]),
        ("hub cab", vec![hub_c.clone(), hub_a.clone(), hub_b.clone()]),
        ("hub cba", vec![hub_c, hub_b, hub_a]),
        ("fan", fan.clone()),
        ("fan reversed", fan.into_iter().rev().collect()),
    ];
    let mut failed = Vec::new();
    for (label, holes) in &cases {
        let r = std::panic::catch_unwind(|| assert_triangulates_exactly(label, &SQUARE_12, holes));
        if r.is_err() {
            failed.push(*label);
        }
    }
    assert!(
        failed.is_empty(),
        "cases that do not triangulate exactly: {failed:?}"
    );
}

// ------------------------------------------- a hole touching mid-edge

/// Builds one imported planar face: the outer loop `outer` (CCW about +Z)
/// with the one hole `hole` (CW), through `Document::ingest`.
fn import_face_with_hole(outer: &[(f64, f64)], hole: &[(f64, f64)]) -> Document {
    use kernel::import::{ImportNode, ImportScene, ImportSceneExtra, MeshExtra, MeshRecipe};
    let positions: Vec<Point3> = outer
        .iter()
        .chain(hole)
        .map(|&(x, y)| Point3::new(x, y, 0.0))
        .collect();
    let no = outer.len();
    let mesh = MeshRecipe {
        name: "sheet".into(),
        positions,
        faces: vec![(0..no).collect()],
        face_materials: vec![kernel::NO_MATERIAL],
        face_uv_frames: vec![None],
        face_holes: vec![vec![(no..no + hole.len()).collect()]],
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: MeshExtra::default(),
    };
    let scene = ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: vec![ImportNode::Mesh(mesh)],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: ImportSceneExtra::default(),
    };
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, Vec::new()).expect("ingest");
    assert_eq!(report.objects_created, 1, "the kernel accepts the face");
    doc
}

/// A triangular hole whose apex touches the middle of an outer edge, its
/// base aligned so that every bridge from the hole's rightmost vertex to an
/// outer corner either runs along the outer edge or passes through another
/// hole vertex. The face is kernel-valid; another hole vertex has a clear
/// bridge, so the face must triangulate.
#[test]
fn a_hole_touching_mid_edge_with_blocked_corner_bridges_triangulates() {
    let outer = [(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)];
    let hole = [(2.0, 0.0), (1.0, 2.0), (3.0, 2.0)];
    assert_triangulates_exactly("mid-edge apex", &outer, &[hole.to_vec()]);

    let doc = import_face_with_hole(&outer, &hole);
    let id = doc.visible_object_ids()[0];
    let obj = doc.object(id).expect("object");
    obj.validate().expect("valid");
    assert_tessellates_exactly(obj);
}

/// Control: the same hole with its base moved off the corner lines.
#[test]
fn a_hole_touching_mid_edge_with_a_clear_corner_bridge_triangulates() {
    let outer = [(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)];
    let hole = [(2.0, 0.0), (1.2, 2.0), (2.8, 2.0)];
    assert_triangulates_exactly("mid-edge apex, clear", &outer, &[hole.to_vec()]);
    let doc = import_face_with_hole(&outer, &hole);
    let id = doc.visible_object_ids()[0];
    assert_tessellates_exactly(doc.object(id).expect("object"));
}

// ------------------------------------------- faces a drawing cuts in pieces

/// Draws the closed polygon `at` (x, y on the top, z = 1) through one draft.
fn draw_polygon(doc: &mut Document, id: ObjectId, top: Plane, at: &[(f64, f64)]) {
    let q: Vec<Point3> = at.iter().map(|&(x, y)| Point3::new(x, y, 1.0)).collect();
    doc.draft(top, None, &[id], "Polygon", |sk| {
        for i in 0..q.len() {
            sk.add_segment(q[i], q[(i + 1) % q.len()])?;
        }
        Ok(())
    })
    .expect("the polygon draws");
}

/// The top faces of `id`: how many, and whether one has loops meeting at more
/// than one point (a face in pieces).
fn top_faces(doc: &Document, id: ObjectId) -> (usize, bool) {
    let obj = doc.object(id).expect("live");
    let tops: Vec<&kernel::topo::Face> = obj
        .faces()
        .values()
        .filter(|f| f.plane.normal().z > 0.5)
        .collect();
    let in_pieces = tops.iter().any(|f| {
        let outer: Vec<Point3> = obj.loop_positions(f.outer_loop).collect();
        f.inner_loops
            .iter()
            .any(|&l| obj.loop_positions(l).filter(|p| outer.contains(p)).count() > 1)
    });
    (tops.len(), in_pieces)
}

/// A shape drawn on a face from one of its sides to another cuts it with
/// Hew's own tools too, and there each piece is a face of its own from the
/// start.
#[test]
fn a_shape_drawn_across_a_face_leaves_each_piece_a_face() {
    type Shape = (&'static str, &'static [(f64, f64)], usize);
    let shapes: [Shape; 4] = [
        ("slot", &[(1.0, 0.0), (3.0, 0.0), (3.0, 4.0), (1.0, 4.0)], 3),
        (
            "diamond on four sides",
            &[(2.0, 0.0), (4.0, 2.0), (2.0, 4.0), (0.0, 2.0)],
            5,
        ),
        (
            "diamond on two sides",
            &[(2.0, 0.0), (3.0, 2.0), (2.0, 4.0), (1.0, 2.0)],
            3,
        ),
        (
            "corner to corner",
            &[(0.0, 0.0), (3.0, 1.0), (4.0, 4.0), (1.0, 3.0)],
            3,
        ),
    ];
    for (name, shape, faces) in shapes {
        let (mut doc, id, top) = boxed(4.0, 4.0);
        draw_polygon(&mut doc, id, top, shape);
        assert_eq!(top_faces(&doc, id), (faces, false), "{name}");
        assert_tessellates_exactly(doc.object(id).expect("live"));
    }
}

fn push(doc: &mut Document, id: ObjectId, face: FaceId, distance: f64, what: &str) {
    doc.apply_object_op(id, kernel::KernelOp::PushPull { face, distance })
        .expect(what);
}

/// The same reached in two steps: a pocket whose side walls are pushed out
/// to the box's own sides, one after the other.
#[test]
fn a_pocket_widened_to_both_sides_leaves_each_piece_a_face() {
    let (mut doc, id, top) = boxed(4.0, 4.0);
    draw_polygon(
        &mut doc,
        id,
        top,
        &[(1.0, 1.0), (3.0, 1.0), (3.0, 3.0), (1.0, 3.0)],
    );
    let mut id = id;
    let find = |doc: &Document, id: ObjectId, n: Vec3, at: Point3| {
        doc.object(id)
            .expect("live")
            .faces()
            .iter()
            .find(|(_, f)| {
                f.plane.normal().dot(n) > 0.99
                    && f.plane.signed_distance(at).abs() < 1e-6
                    && doc
                        .object(id)
                        .expect("live")
                        .loop_positions(f.outer_loop)
                        .all(|p| p.x > 0.5 && p.x < 3.5)
            })
            .map(|(f, _)| f)
    };
    let up = Vec3::new(0.0, 0.0, 1.0);
    let inner = find(&doc, id, up, Point3::new(2.0, 2.0, 1.0)).expect("the square");
    push(&mut doc, id, inner, -0.5, "the pocket");
    for (n, at, side) in [
        (
            Vec3::new(0.0, 1.0, 0.0),
            Point3::new(2.0, 1.0, 0.7),
            "front",
        ),
        (
            Vec3::new(0.0, -1.0, 0.0),
            Point3::new(2.0, 3.0, 0.7),
            "back",
        ),
    ] {
        let wall = find(&doc, id, n, at).expect("the wall");
        let through = doc
            .object(id)
            .expect("live")
            .push_pull_overshoots(wall, -1.0);
        println!("{side}: through {through}");
        if through {
            let (ids, _) = doc.push_pull_through(id, wall, -1.0).expect(side);
            assert_eq!(ids.len(), 1);
            id = ids[0];
        } else {
            push(&mut doc, id, wall, -1.0, side);
        }
        doc.object(id).expect("live").validate().expect("valid");
        assert_tessellates_exactly(doc.object(id).expect("live"));
        println!("{side}: {:?}", top_faces(&doc, id));
    }
    // The two strips of the top, and the channel's floor.
    assert_eq!(top_faces(&doc, id), (3, false));
}
