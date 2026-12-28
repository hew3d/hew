//! Booleans of solids with faces that are almost coplanar: a face of the
//! second operand that crosses a face of the first while staying within
//! nanometers of it. Every such boolean commits, validates, is watertight
//! and holds its volume, with the two faces made one flat face. Faces that
//! stand apart without crossing are left as they are.

use kernel::sketch::{CurveGeom, Sketch};
use kernel::topo::SurfaceRef;
use kernel::{
    BooleanError, BooleanOp, BooleanTidy, FaceId, Object, Plane, Point3, Profile, PushPullError,
    SliceError, Transform, Vec3, WatertightState,
};

const OPS: [BooleanOp; 3] = [BooleanOp::Union, BooleanOp::Subtract, BooleanOp::Intersect];

/// The placements of the grids: a rotation axis, its angle, then a move.
type Placement = ((f64, f64, f64), f64, (f64, f64, f64));

const POSES: [Placement; 5] = [
    ((0.3, 0.5, 0.8), 2.1, (0., 0., 0.)),
    ((0.3, 0.5, 0.8), 0.7, (3.7, -1.2, 0.4)),
    ((1.0, 0.0, 0.0), 0.7, (0., 0., 0.)),
    ((-0.6, 0.2, 0.75), 1.3, (-12.5, 40.25, 7.0)),
    ((0.1, -0.9, 0.4), 4.0, (0.25, 0.5, -3.0)),
];

fn pose(i: usize) -> Transform {
    let ((ax, ay, az), angle, (ox, oy, oz)) = POSES[i];
    Transform::rotation(Vec3::new(ax, ay, az), angle)
        .unwrap()
        .then(&Transform::translation(Vec3::new(ox, oy, oz)))
}

fn p3(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

/// The prism over the ring `pts`, of normal `n`, extruded `depth`.
fn prism(pts: Vec<Point3>, n: Vec3, depth: f64) -> Object {
    let plane = Plane::from_point_normal(pts[0], n).unwrap();
    Object::from_extrusion(&Profile::new(plane, pts, vec![]).unwrap(), depth).unwrap()
}

/// The prism along y over the (x, z) ring, from `y0` to `y1`, placed by `t`.
fn xz_prism(t: &Transform, ring: &[(f64, f64)], y0: f64, y1: f64) -> Object {
    let pts = ring
        .iter()
        .map(|&(x, z)| t.apply_point(p3(x, y0, z)))
        .collect();
    let n = t.apply_vector(Vec3::new(0., -1., 0.));
    prism(pts, n, -(y1 - y0))
}

/// The 10 x 10 x 1 m slab -5..5 x -5..5 x -1..0, placed by `t`.
fn slab(t: &Transform) -> Object {
    xz_prism(t, &[(-5., -1.), (5., -1.), (5., 0.), (-5., 0.)], -5., 5.)
}

/// Footprint x -2.5..2.5, y -2.5..2.7, bottom z = -0.5, flat top z = -th x.
fn cutter(t: &Transform, th: f64) -> Object {
    let ring = [
        (-2.5, -0.5),
        (2.5, -0.5),
        (2.5, -2.5 * th),
        (-2.5, 2.5 * th),
    ];
    xz_prism(t, &ring, -2.5, 2.7)
}

/// Why `r` is not a valid watertight solid of volume `want`, if it is not.
fn fault(r: &Result<Object, BooleanError>, want: f64, bound: f64) -> Option<String> {
    match r {
        Ok(o) => {
            if let Err(e) = o.validate() {
                Some(format!("invalid {e:?}"))
            } else if o.watertight() != WatertightState::Watertight {
                Some("not watertight".into())
            } else {
                let v = o.volume().unwrap();
                ((v - want).abs() > bound).then(|| format!("volume {v} want {want}"))
            }
        }
        Err(e) => Some(format!("{e:?}")),
    }
}

fn check(
    bad: &mut Vec<String>,
    tag: String,
    r: &Result<Object, BooleanError>,
    want: f64,
    bound: f64,
) {
    if let Some(why) = fault(r, want, bound) {
        bad.push(format!("{tag}: {why}"));
    }
}

fn none(bad: &[String]) {
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// The face of `o` through `at` with the normal `n`.
fn plane_through(o: &Object, at: Point3, n: Vec3) -> Plane {
    o.faces()
        .values()
        .map(|f| f.plane)
        .find(|p| p.normal().dot(n) > 0.9 && p.signed_distance(at).abs() < 1e-6)
        .expect("the contact face")
}

/// For a cell whose faces have to be moved: records a result that does not
/// hold the flat volume `want`, has a vertex by one of `planes` (faces of
/// `a`) that is not on it, or, with `keeps`, lost or moved a corner of `a`.
fn check_flat(
    bad: &mut Vec<String>,
    tag: &str,
    r: &Result<Object, BooleanError>,
    want: f64,
    a: &Object,
    planes: &[Plane],
    keeps: bool,
) {
    let Ok(o) = r else {
        return;
    };
    let v = o.volume().unwrap();
    if (v - want).abs() > 1e-10 {
        bad.push(format!("{tag}: volume {v} is not the flat {want}"));
    }
    let off = o.vertices().values().filter(|q| {
        planes.iter().any(|p| {
            let d = p.signed_distance(q.position).abs();
            d < 1e-6 && d > 1e-12
        })
    });
    let off = off.count();
    if off > 0 {
        bad.push(format!("{tag}: {off} vertices off the faces of A"));
    }
    if keeps {
        let moved = a
            .vertices()
            .values()
            .filter(|q| !o.vertices().values().any(|w| w.position == q.position));
        let moved = moved.count();
        if moved > 0 {
            bad.push(format!("{tag}: {moved} corners of A moved"));
        }
    }
}

/// The plane of the slab's top, the slab placed by `t`.
fn top_of(a: &Object, t: &Transform) -> Plane {
    let up = t.apply_vector(Vec3::new(0., 0., 1.));
    plane_through(a, t.apply_point(p3(0., 0., 0.)), up)
}

// ───────────────────────────────────────────── a box in an inside corner

/// An L-shaped solid (floor z = 0 for x > -4, wall x = -4 up to z = 4) and a
/// box set into its inside corner, the box's bottom tilted by `th` against
/// the floor and its side against the wall, both crossing.
fn inside_corner(t: &Transform, th: f64) -> (Object, Object) {
    let a = xz_prism(
        t,
        &[
            (-5., -1.),
            (5., -1.),
            (5., 0.),
            (-4., 0.),
            (-4., 4.),
            (-5., 4.),
        ],
        -5.,
        5.,
    );
    // Bottom z = th (x + 2.5); side x = -4 + th (z - 1).
    let (mut bx, mut bz) = (-4.0, 0.0);
    for _ in 0..4 {
        bx = -4.0 + th * (bz - 1.0);
        bz = th * (bx + 2.5);
    }
    let ring = [(bx, bz), (-1., th * 1.5), (-1., 2.), (-4. + th, 2.)];
    let b = xz_prism(t, &ring, -2., 2.);
    (a, b)
}

#[test]
fn a_box_tilted_into_an_inside_corner_unions() {
    let mut bad = Vec::new();
    for pi in [0usize, 2, 4] {
        for th in [2e-10, 5e-10, 1e-9, 3e-9] {
            let (a, b) = inside_corner(&pose(pi), th);
            let r = Object::boolean(BooleanOp::Union, &a, &b, &Transform::IDENTITY);
            let tag = format!("pose {pi} {th:e}");
            // At 2e-10 the wall pair already works and is left alone.
            if th >= 5e-10 {
                let t = pose(pi);
                let planes = [
                    plane_through(
                        &a,
                        t.apply_point(p3(0., 0., 0.)),
                        t.apply_vector(Vec3::new(0., 0., 1.)),
                    ),
                    plane_through(
                        &a,
                        t.apply_point(p3(-4., 0., 2.)),
                        t.apply_vector(Vec3::new(1., 0., 0.)),
                    ),
                ];
                check_flat(&mut bad, &tag, &r, 164.0, &a, &planes, true);
            }
            check(&mut bad, tag, &r, 164.0, 1e-6);
        }
    }
    none(&bad);
}

// ──────────────────────────────────────────────────── the touching cutter

/// A cutter that only rests on the faces of a solid, back to back, tilted so
/// the faces cross within the bound, is flush: Subtract reports that
/// nothing was removed, as for any flush cutter.
#[test]
fn a_touching_cutter_tilted_within_the_bound_removes_nothing() {
    let mut bad = Vec::new();
    let mut expect = |tag: String, r: Result<Object, BooleanError>| {
        if r.as_ref().err() != Some(&BooleanError::NothingRemoved) {
            bad.push(format!("{tag}: {:?}", r.map(|o| o.volume())));
        }
    };
    for pi in [0usize, 2, 4] {
        for th in [2e-10, 5e-10, 1e-9, 3e-9] {
            let (a, b) = inside_corner(&pose(pi), th);
            let r = Object::boolean(BooleanOp::Subtract, &a, &b, &Transform::IDENTITY);
            expect(format!("corner pose {pi} {th:e}"), r);
        }
    }
    // A cylinder standing on the slab.
    let cyl = circle_cylinder(p3(0., 0., 0.), 2.0);
    for pi in [0usize, 2] {
        for th in [5e-10, 1e-9, 3e-9] {
            let xf = tilted_about(p3(0., 0., 0.), th).then(&pose(pi));
            let r = Object::boolean(BooleanOp::Subtract, &slab(&pose(pi)), &cyl, &xf);
            expect(format!("cylinder pose {pi} {th:e}"), r);
        }
    }
    none(&bad);
}

// ──────────────────────────────────────────────────────────── drawn lines

/// The top of a [`cutter`]-like prism, `z = -th x`.
#[derive(Clone, Copy, Debug)]
enum Drawing {
    /// A line across the top at `x`.
    Line(f64),
    /// A closed rectangle inside the top, x -1..1.5, y -1..1, its corners
    /// joined to the top's.
    Rectangle,
    /// The same rectangle drawn inside the top, which holds it as a hole.
    Inner,
}

/// The cutter with `drawing` on its top, and the drawn lines' ends.
fn drawn_cutter(t: &Transform, th: f64, drawing: Drawing) -> (Object, Vec<(Point3, Point3)>) {
    drawn_cutter_in(t, th, drawing, false)
}

/// [`drawn_cutter`], with `mirrored` in coordinates whose x is negated, to be
/// placed back through a mirror.
fn drawn_cutter_in(
    t: &Transform,
    th: f64,
    drawing: Drawing,
    mirrored: bool,
) -> (Object, Vec<(Point3, Point3)>) {
    let z = |x: f64| -th * x;
    let (y0, y1) = (-2.5, 2.7);
    let sx = if mirrored { -1.0 } else { 1.0 };
    let p = |x: f64, y: f64, zz: f64| t.apply_point(p3(sx * x, y, zz));
    let mut v = vec![
        p(-2.5, y0, -0.5),
        p(2.5, y0, -0.5),
        p(2.5, y1, -0.5),
        p(-2.5, y1, -0.5),
        p(-2.5, y0, z(-2.5)),
        p(2.5, y0, z(2.5)),
        p(2.5, y1, z(2.5)),
        p(-2.5, y1, z(-2.5)),
    ];
    let (faces, lines) = match drawing {
        Drawing::Line(x) => {
            v.push(p(x, y0, z(x)));
            v.push(p(x, y1, z(x)));
            let faces = vec![
                vec![0, 3, 2, 1],
                vec![4, 8, 9, 7],
                vec![8, 5, 6, 9],
                vec![0, 1, 5, 8, 4],
                vec![1, 2, 6, 5],
                vec![2, 3, 7, 9, 6],
                vec![3, 0, 4, 7],
            ];
            (faces, vec![(8, 9)])
        }
        Drawing::Rectangle => {
            for (x, y) in [(-1.0, -1.0), (1.5, -1.0), (1.5, 1.0), (-1.0, 1.0)] {
                v.push(p(x, y, z(x)));
            }
            let faces = vec![
                vec![0, 3, 2, 1],
                vec![8, 9, 10, 11],
                vec![4, 5, 9, 8],
                vec![5, 6, 10, 9],
                vec![6, 7, 11, 10],
                vec![7, 4, 8, 11],
                vec![0, 1, 5, 4],
                vec![1, 2, 6, 5],
                vec![2, 3, 7, 6],
                vec![3, 0, 4, 7],
            ];
            let lines = vec![
                (8, 9),
                (9, 10),
                (10, 11),
                (11, 8),
                (4, 8),
                (5, 9),
                (6, 10),
                (7, 11),
            ];
            (faces, lines)
        }
        Drawing::Inner => {
            let faces = vec![
                vec![0, 3, 2, 1],
                vec![4, 5, 6, 7],
                vec![0, 1, 5, 4],
                vec![1, 2, 6, 5],
                vec![2, 3, 7, 6],
                vec![3, 0, 4, 7],
            ];
            (faces, Vec::new())
        }
    };
    let faces: Vec<Vec<usize>> = faces
        .into_iter()
        .map(|mut f| {
            if mirrored {
                f.reverse();
            }
            f
        })
        .collect();
    let mut o = Object::from_polygons(&v, &faces).unwrap();
    let mut lines: Vec<(Point3, Point3)> = lines.iter().map(|&(i, j)| (v[i], v[j])).collect();
    if let Drawing::Inner = drawing {
        let mut ring: Vec<Point3> = [(-1.0, -1.0), (1.5, -1.0), (1.5, 1.0), (-1.0, 1.0)]
            .map(|(x, y)| p(x, y, z(x)))
            .to_vec();
        lines = (0..4).map(|k| (ring[k], ring[(k + 1) % 4])).collect();
        if mirrored {
            ring.reverse();
        }
        let top = o
            .faces()
            .iter()
            .find(|(_, f)| {
                o.loop_positions(f.outer_loop)
                    .all(|q| v[4..8].iter().any(|&c| q.approx_eq(c, 1e-9)))
            })
            .map(|(id, _)| id)
            .unwrap();
        o.split_face_inner(top, &ring).unwrap();
    }
    (o, lines)
}

/// The lines of `lines` that `o`'s edges do not cover whole.
fn lost_lines(o: &Object, lines: &[(Point3, Point3)]) -> Vec<String> {
    let mut lost = Vec::new();
    for (k, &(l0, l1)) in lines.iter().enumerate() {
        let len = (l1 - l0).length();
        let dir = (l1 - l0).normalized().unwrap();
        let on = |q: Point3| {
            let w = q - l0;
            let along = w.dot(dir);
            (w - dir * along).length() < 1e-6 && along > -1e-6 && along < len + 1e-6
        };
        let mut covered = 0.0;
        for e in o.edges().keys() {
            let (q0, q1) = o.edge_endpoints(e).unwrap();
            if on(q0) && on(q1) {
                covered += (q1 - q0).length();
            }
        }
        if (covered - len).abs() > 1e-6 {
            lost.push(format!("line {k}: {covered} of {len}"));
        }
    }
    lost
}

#[test]
fn a_prism_with_lines_drawn_on_the_tilted_top_commits_every_boolean() {
    let mut bad = Vec::new();
    for pi in 0..POSES.len() {
        for th in [2e-10, 3e-10, 5e-10, 8e-10] {
            let a = slab(&pose(pi));
            for drawing in [Drawing::Line(1.0), Drawing::Rectangle, Drawing::Inner] {
                let (b, _) = drawn_cutter(&pose(pi), th, drawing);
                for (op, want) in OPS.into_iter().zip([100.0, 87.0, 13.0]) {
                    let r = Object::boolean(op, &a, &b, &Transform::IDENTITY);
                    let tag = format!("{drawing:?} pose {pi} {th:e} {op:?}");
                    if th >= 3e-10 {
                        let planes = [top_of(&a, &pose(pi))];
                        let keeps = op != BooleanOp::Intersect;
                        check_flat(&mut bad, &tag, &r, want, &a, &planes, keeps);
                    }
                    check(&mut bad, tag, &r, want, 1e-5);
                }
            }
        }
    }
    none(&bad);
}

/// Records a Union through `boolean_product_reported` that fails, or loses
/// one of `lines` (in `a`'s frame).
fn union_keeps_lines(
    bad: &mut Vec<String>,
    tag: String,
    a: &Object,
    b: &Object,
    b_to_a: &Transform,
    lines: &[(Point3, Point3)],
) {
    let r = Object::boolean_product_reported(
        BooleanOp::Union,
        a,
        b,
        b_to_a,
        &mut BooleanTidy::default(),
    );
    match fault(&r, 100.0, 1e-5) {
        Some(why) => bad.push(format!("{tag}: {why}")),
        None => {
            let lost = lost_lines(&r.unwrap(), lines);
            if !lost.is_empty() {
                bad.push(format!("{tag}: {lost:?}"));
            }
        }
    }
}

/// Union at the given tilts keeps every drawn line, whole.
fn lines_survive_union(tilts: &[f64]) {
    let mut bad = Vec::new();
    for pi in 0..POSES.len() {
        for &th in tilts {
            let a = slab(&pose(pi));
            for drawing in [Drawing::Line(-1.0), Drawing::Rectangle, Drawing::Inner] {
                let (b, lines) = drawn_cutter(&pose(pi), th, drawing);
                let tag = format!("{drawing:?} pose {pi} {th:e}");
                union_keeps_lines(&mut bad, tag, &a, &b, &Transform::IDENTITY, &lines);
            }
        }
    }
    none(&bad);
}

/// The same with the operand placed by a rotated or a mirrored pose, its
/// lines held in its own frame.
#[test]
fn drawn_lines_on_a_placed_operand_survive_a_union() {
    let mut bad = Vec::new();
    for pi in 0..POSES.len() {
        let a = slab(&pose(pi));
        for th in [5e-10, 1e-9, 3e-9] {
            for drawing in [Drawing::Line(-1.0), Drawing::Inner] {
                for mirrored in [false, true] {
                    let (b, local) = drawn_cutter_in(&Transform::IDENTITY, th, drawing, mirrored);
                    let mirror = Transform::scale(Vec3::new(-1.0, 1.0, 1.0));
                    let xf = if mirrored {
                        mirror.then(&pose(pi))
                    } else {
                        pose(pi)
                    };
                    let lines: Vec<_> = local
                        .iter()
                        .map(|&(p, q)| (xf.apply_point(p), xf.apply_point(q)))
                        .collect();
                    let tag = format!("{drawing:?} mirrored {mirrored} pose {pi} {th:e}");
                    union_keeps_lines(&mut bad, tag, &a, &b, &xf, &lines);
                }
            }
        }
    }
    none(&bad);
}

#[test]
fn drawn_lines_on_a_flush_top_survive_a_union() {
    lines_survive_union(&[0.0]);
}

/// The snap moves a drawn line with its face; the line stays drawn, at the
/// move's largest sizes (1e-9 and 3e-9 rad put it over a nanometer from
/// where the operand held it).
#[test]
fn drawn_lines_on_a_tilted_top_survive_a_union() {
    lines_survive_union(&[2e-10, 5e-10, 8e-10, 1e-9, 3e-9]);
}

// ───────────────────────────────────────────────────────── curved walls

const FACETS: usize = 48;

/// A 48-facet cylinder of radius 1 standing at `base`, `height` tall, its
/// walls claiming the cylinder.
fn circle_cylinder(base: Point3, height: f64) -> Object {
    let plane = Plane::from_point_normal(base, Vec3::new(0., 0., 1.)).unwrap();
    let mut sk = Sketch::on_plane(plane);
    sk.begin_curve_with(CurveGeom {
        center: base,
        radius: 1.0,
    })
    .unwrap();
    let at = |k: usize| {
        let a = k as f64 * 2.0 * std::f64::consts::PI / FACETS as f64;
        base + Vec3::new(kernel::trig::cos(a), kernel::trig::sin(a), 0.0)
    };
    for k in 0..FACETS {
        sk.add_segment(at(k), at((k + 1) % FACETS)).unwrap();
    }
    sk.end_curve();
    let region = sk.regions().keys().next().unwrap();
    Object::from_extrusion(&sk.profile(region).unwrap(), height).unwrap()
}

/// The area of the cylinder's cross section.
fn facet_area() -> f64 {
    (FACETS as f64 / 2.0) * kernel::trig::sin(2.0 * std::f64::consts::PI / FACETS as f64)
}

/// A turn by `th` about a horizontal axis through `pivot`.
fn tilted_about(pivot: Point3, th: f64) -> Transform {
    if th == 0.0 {
        return Transform::IDENTITY;
    }
    Transform::translation(Point3::ORIGIN - pivot)
        .then(&Transform::rotation(Vec3::new(0.6, 0.8, 0.), th).unwrap())
        .then(&Transform::translation(pivot - Point3::ORIGIN))
}

/// What a result says about its curved parts: the walls claiming a
/// cylinder, and the circles its edges claim.
fn claims(o: &Object) -> (usize, Vec<CurveGeom>) {
    let walls = o
        .faces()
        .values()
        .filter(|f| matches!(f.surface, Some(SurfaceRef::Cylinder { .. })))
        .count();
    (walls, o.edges().values().filter_map(|e| e.curve).collect())
}

/// Each cell of the cylinder `b`, flat end at `z = end`, against the slab:
/// commits with the walls' claims and the circles of the same cell at zero
/// tilt.
fn cylinder_cells(b: &Object, end: f64, ops: &[(BooleanOp, f64)]) {
    let mut bad = Vec::new();
    for pi in [0usize, 2] {
        let a = slab(&pose(pi));
        let run = |op, th| {
            // About a line off the end's center, so that the move carries the
            // circle's center with it.
            let xf = tilted_about(p3(0.5, 0., end), th).then(&pose(pi));
            Object::boolean(op, &a, b, &xf)
        };
        for &(op, want) in ops {
            let flat = run(op, 0.0).expect("the flush cell commits");
            let (walls, circles) = claims(&flat);
            assert!(walls > 0 && !circles.is_empty(), "a curved result");
            for th in [2e-10, 5e-10, 1e-9, 3e-9] {
                let tag = format!("pose {pi} {th:e} {op:?}");
                let r = run(op, th);
                if let Some(why) = fault(&r, want, 1e-6) {
                    bad.push(format!("{tag}: {why}"));
                    continue;
                }
                let r = r.unwrap();
                // An end at the slab's bottom: its circle is on that face. The
                // seam at the slab's top spreads by the rederivation and is
                // not held to this.
                if end < -0.5 {
                    let t = pose(pi);
                    let bottom = Plane::from_point_normal(
                        t.apply_point(p3(0., 0., -1.)),
                        t.apply_vector(Vec3::new(0., 0., 1.)),
                    )
                    .unwrap();
                    let on = |q: Point3| bottom.signed_distance(q).abs() < 1e-6;
                    let rim: Vec<CurveGeom> = r
                        .edges()
                        .iter()
                        .filter(|&(e, _)| r.edge_endpoints(e).is_some_and(|(p, q)| on(p) && on(q)))
                        .filter_map(|(_, edge)| edge.curve)
                        .collect();
                    if op == BooleanOp::Subtract && rim.len() != FACETS {
                        bad.push(format!("{tag}: {} circle edges at the bottom", rim.len()));
                    }
                    let heights: Vec<f64> = rim
                        .iter()
                        .map(|g| bottom.signed_distance(g.center).abs())
                        // The result's rim claims are read again from the
                        // walls, so a tilted axis through a flat rim leaves
                        // up to tilt times radius. The moved claim itself is
                        // held by the in-crate re-seat spec.
                        .filter(|&d| d > 1e-8)
                        .collect();
                    if !heights.is_empty() {
                        let worst = heights.iter().copied().fold(0.0, f64::max);
                        bad.push(format!(
                            "{tag}: {} centers off the bottom face, by up to {worst:e}",
                            heights.len()
                        ));
                    }
                }
                let (w, c) = claims(&r);
                if w != walls || c.len() != circles.len() {
                    bad.push(format!(
                        "{tag}: {w} walls and {} circle edges, flush has {walls} and {}",
                        c.len(),
                        circles.len()
                    ));
                }
                let strayed = c.iter().filter(|g| {
                    !circles.iter().any(|f| {
                        g.center.approx_eq(f.center, 2e-8) && (g.radius - f.radius).abs() < 1e-9
                    })
                });
                let strayed = strayed.count();
                if strayed > 0 {
                    bad.push(format!(
                        "{tag}: {strayed} circle edges off the flush circle"
                    ));
                }
            }
        }
    }
    none(&bad);
}

#[test]
fn a_cylinder_with_its_end_tilted_against_a_face_keeps_its_claims() {
    // Flush with the slab's bottom and through its top: a through hole.
    let through = circle_cylinder(p3(0., 0., -1.), 2.0);
    let area = facet_area();
    cylinder_cells(
        &through,
        -1.0,
        &[
            (BooleanOp::Union, 100.0 + area),
            (BooleanOp::Subtract, 100.0 - area),
        ],
    );
    // Standing on the slab's top.
    let standing = circle_cylinder(p3(0., 0., 0.), 2.0);
    cylinder_cells(&standing, 0.0, &[(BooleanOp::Union, 100.0 + 2.0 * area)]);
}

/// The same with a cylinder that has been through a boolean already, so its
/// rim edges carry circles of their own, which the move has to re-seat.
#[test]
fn a_cylinder_that_has_been_through_a_boolean_keeps_its_circles() {
    let long = circle_cylinder(p3(0., 0., -2.), 4.0);
    let crop = |z0: f64| {
        xz_prism(
            &Transform::IDENTITY,
            &[(-3., z0), (3., z0), (3., z0 + 2.), (-3., z0 + 2.)],
            -3.,
            3.,
        )
    };
    let cut = |z0: f64| {
        Object::boolean(BooleanOp::Intersect, &long, &crop(z0), &Transform::IDENTITY).unwrap()
    };
    let (through, standing) = (cut(-1.0), cut(0.0));
    for (c, end) in [(&through, -1.0), (&standing, 0.0)] {
        let at_end = |q: Point3| (q.z - end).abs() < 1e-9;
        let rim = c.edges().iter().filter(|&(e, edge)| {
            edge.curve.is_some()
                && c.edge_endpoints(e)
                    .is_some_and(|(p, q)| at_end(p) && at_end(q))
        });
        assert_eq!(
            rim.count(),
            FACETS,
            "the cropped cylinder's rim at {end} claims its circle"
        );
    }
    let area = facet_area();
    cylinder_cells(
        &through,
        -1.0,
        &[
            (BooleanOp::Union, 100.0 + area),
            (BooleanOp::Subtract, 100.0 - area),
        ],
    );
    cylinder_cells(&standing, 0.0, &[(BooleanOp::Union, 100.0 + 2.0 * area)]);
}

// ──────────────────────────────────────────────────────── placed operands

/// The cutter placed through a rotated pose, a pose scaled by 2 and a
/// mirrored one, its own coordinates in its own frame.
#[test]
fn a_placed_operand_tilted_against_a_face_commits() {
    let mut bad = Vec::new();
    for pi in 0..POSES.len() {
        let a = slab(&pose(pi));
        for th in [2e-10, 5e-10, 8e-10] {
            let ring = [
                (-2.5, -0.5),
                (2.5, -0.5),
                (2.5, -2.5 * th),
                (-2.5, 2.5 * th),
            ];
            let placed: [(&str, Object, Transform); 3] = [
                ("rotated", cutter(&Transform::IDENTITY, th), pose(pi)),
                (
                    "scaled",
                    xz_prism(
                        &Transform::IDENTITY,
                        &ring.map(|(x, z)| (x / 2.0, z / 2.0)),
                        -1.25,
                        1.35,
                    ),
                    Transform::scale(Vec3::new(2.0, 2.0, 2.0)).then(&pose(pi)),
                ),
                (
                    "mirrored",
                    xz_prism(
                        &Transform::IDENTITY,
                        &[ring[1], ring[0], ring[3], ring[2]].map(|(x, z)| (-x, z)),
                        -2.5,
                        2.7,
                    ),
                    Transform::scale(Vec3::new(-1.0, 1.0, 1.0)).then(&pose(pi)),
                ),
            ];
            for (name, b, xf) in &placed {
                for (op, want) in OPS.into_iter().zip([100.0, 87.0, 13.0]) {
                    let r = Object::boolean(op, &a, b, xf);
                    if th >= 5e-10 {
                        let tag = format!("{name} pose {pi} {th:e} {op:?}");
                        let planes = [top_of(&a, &pose(pi))];
                        let keeps = op != BooleanOp::Intersect;
                        check_flat(&mut bad, &tag, &r, want, &a, &planes, keeps);
                    }
                    check(
                        &mut bad,
                        format!("{name} pose {pi} {th:e} {op:?}"),
                        &r,
                        want,
                        1e-5,
                    );
                }
            }
        }
    }
    none(&bad);
}

// ─────────────────────────────────────────────────── slice and push-through

/// An L whose floor the slicing plane crosses at a tilt within the bound,
/// cutting the wall off level with the floor.
#[test]
fn a_slice_tilted_against_a_face_commits_both_halves() {
    let mut bad = Vec::new();
    for pi in 0..POSES.len() {
        let t = pose(pi);
        let l = xz_prism(
            &t,
            &[
                (-5., -1.),
                (5., -1.),
                (5., 0.),
                (-4., 0.),
                (-4., 4.),
                (-5., 4.),
            ],
            -5.,
            5.,
        );
        for th in [2e-10, 3e-10, 5e-10, 8e-10] {
            let n = t.apply_vector(Vec3::new(th, 0., 1.).normalized().unwrap());
            let plane = Plane::from_point_normal(t.apply_point(p3(0.5, 0., 0.)), n).unwrap();
            let tag = format!("pose {pi} {th:e}");
            match l.slice_reported(&plane, &mut BooleanTidy::default()) {
                Ok((x, y)) => {
                    let mut v = [x.volume().unwrap(), y.volume().unwrap()];
                    v.sort_by(f64::total_cmp);
                    for o in [&x, &y] {
                        if o.validate().is_err() || o.watertight() != WatertightState::Watertight {
                            bad.push(format!("{tag}: invalid or open"));
                        }
                    }
                    if (v[0] - 40.0).abs() > 1e-5 || (v[1] - 100.0).abs() > 1e-5 {
                        bad.push(format!("{tag}: volumes {v:?}"));
                    }
                }
                Err(e) => bad.push(format!("{tag}: {e:?}")),
            }
        }
    }
    none(&bad);
}

/// A slab -5..5 x -5..5 x -10..0 with a slot up from its bottom (x 0..3,
/// z up to -1), the slot's x = 0 wall tilted by `th` about mid-height.
fn slotted(t: &Transform, th: f64) -> Object {
    let wall = |z: f64| th * (z + 5.5);
    xz_prism(
        t,
        &[
            (-5., -10.),
            (wall(-10.), -10.),
            (wall(-1.), -1.),
            (3., -1.),
            (3., -10.),
            (5., -10.),
            (5., 0.),
            (-5., 0.),
        ],
        -5.,
        5.,
    )
}

/// The face of `o` facing `up` whose corners are all among `ring`.
fn face_on(o: &Object, ring: &[Point3], up: Vec3) -> FaceId {
    o.faces()
        .iter()
        .find(|(_, f)| {
            f.plane.normal().dot(up) > 0.9
                && o.loop_positions(f.outer_loop)
                    .all(|p| ring.iter().any(|&r| p.approx_eq(r, 1e-7)))
        })
        .map(|(id, _)| id)
        .expect("the drawn face")
}

/// A rectangle drawn on the slab's top whose edge at x = 0 lies over the
/// slot's tilted wall, pushed through: the tool's wall there is within
/// nanometers of the slot's.
#[test]
fn a_push_through_beside_a_tilted_wall_commits() {
    let mut bad = Vec::new();
    for pi in 0..POSES.len() {
        let t = pose(pi);
        for th in [0.0, 2e-10, 3e-10, 5e-10, 8e-10] {
            let mut a = slotted(&t, th);
            let ring = [(-2., -2.), (0., -2.), (0., 2.), (-2., 2.)]
                .map(|(x, y)| t.apply_point(p3(x, y, 0.)));
            let top = a
                .faces()
                .iter()
                .find(|(_, f)| f.plane.normal().dot(t.apply_vector(Vec3::new(0., 0., 1.))) > 0.9)
                .map(|(id, _)| id)
                .unwrap();
            a.split_face_inner(top, &ring).unwrap();
            let face = face_on(&a, &ring, t.apply_vector(Vec3::new(0., 0., 1.)));
            let tag = format!("pose {pi} {th:e}");
            // 1000 m^3 less the slot's 270, less the 80 pushed out.
            // Caught so that one broken cell does not hide the others.
            let pushed = std::panic::catch_unwind(|| {
                a.push_through_reported(face, -11.0, &mut BooleanTidy::default())
            });
            let Ok(pushed) = pushed else {
                bad.push(format!("{tag}: panicked"));
                continue;
            };
            match pushed {
                Ok(o) => {
                    let v = o.volume().unwrap();
                    if o.validate().is_err() || o.watertight() != WatertightState::Watertight {
                        bad.push(format!("{tag}: invalid or open"));
                    } else if (v - 650.0).abs() > 1e-5 {
                        bad.push(format!("{tag}: volume {v}"));
                    }
                }
                Err(e) => bad.push(format!("{tag}: {e:?}")),
            }
        }
    }
    none(&bad);
}

/// The push of the spec above at the tilts where the boolean once built a
/// face off its own plane, which a build with invariant checks panics on.
#[test]
fn a_push_through_beside_a_tilted_wall_does_not_panic() {
    for pi in 0..POSES.len() {
        let t = pose(pi);
        for th in [5e-10, 8e-10] {
            let mut a = slotted(&t, th);
            let up = t.apply_vector(Vec3::new(0., 0., 1.));
            let ring = [(-2., -2.), (0., -2.), (0., 2.), (-2., 2.)]
                .map(|(x, y)| t.apply_point(p3(x, y, 0.)));
            let top = a
                .faces()
                .iter()
                .find(|(_, f)| f.plane.normal().dot(up) > 0.9)
                .map(|(id, _)| id)
                .unwrap();
            a.split_face_inner(top, &ring).unwrap();
            let face = face_on(&a, &ring, up);
            let _ = a.push_through_reported(face, -11.0, &mut BooleanTidy::default());
        }
    }
}

/// A circle drawn on the slab's top with one facet over the slot's wall,
/// pushed through: it commits and keeps its claims.
#[test]
fn a_cylinder_pushed_through_beside_a_flush_wall_keeps_its_claim() {
    cylinder_pushed_through(&[0.0]);
}

/// The same with the slot's wall tilted: the tool's walls claim a cylinder,
/// so none of them moves.
#[test]
#[ignore = "known defect: tool walls that claim a cylinder never snap (D4.1; HELD.md, cylinder pushed through beside a tilted wall)"]
fn a_cylinder_pushed_through_beside_a_tilted_wall_keeps_its_claim() {
    cylinder_pushed_through(&[2e-10, 5e-10, 8e-10]);
}

fn cylinder_pushed_through(tilts: &[f64]) {
    let mut bad = Vec::new();
    let half = std::f64::consts::PI / FACETS as f64;
    for pi in 0..POSES.len() {
        let t = pose(pi);
        for &th in tilts {
            let mut a = slotted(&t, th);
            let center = p3(-kernel::trig::cos(half), 0., 0.);
            let ring: Vec<Point3> = (0..FACETS)
                .map(|k| {
                    let an = (2.0 * k as f64 + 1.0) * half;
                    t.apply_point(
                        center + Vec3::new(kernel::trig::cos(an), kernel::trig::sin(an), 0.),
                    )
                })
                .collect();
            let up = t.apply_vector(Vec3::new(0., 0., 1.));
            let top = a
                .faces()
                .iter()
                .find(|(_, f)| f.plane.normal().dot(up) > 0.9)
                .map(|(id, _)| id)
                .unwrap();
            let circle = CurveGeom {
                center: t.apply_point(center),
                radius: 1.0,
            };
            a.split_face_inner_with_curve(top, &ring, Some(circle))
                .unwrap();
            let face = face_on(&a, &ring, up);
            let tag = format!("pose {pi} {th:e}");
            match a.push_through_reported(face, -11.0, &mut BooleanTidy::default()) {
                Ok(o) => {
                    let want = 730.0 - 10.0 * facet_area();
                    let v = o.volume().unwrap();
                    let walls = claims(&o).0;
                    if o.validate().is_err() || o.watertight() != WatertightState::Watertight {
                        bad.push(format!("{tag}: invalid or open"));
                    } else if (v - want).abs() > 1e-5 {
                        bad.push(format!("{tag}: volume {v} want {want}"));
                    } else if walls < FACETS {
                        bad.push(format!("{tag}: {walls} claimed walls"));
                    }
                }
                Err(e) => bad.push(format!("{tag}: {e:?}")),
            }
        }
    }
    none(&bad);
}

// ─────────────────────────────────────── what stays: faces that do not cross

/// Parallel faces 10 nm apart, and the refusals beside them, answer as they
/// always have.
#[test]
fn parallel_offsets_of_ten_nanometers_answer_as_before() {
    let cube = xz_prism(
        &Transform::IDENTITY,
        &[(0., 0.), (1., 0.), (1., 1.), (0., 1.)],
        0.,
        1.,
    );
    let boxed = |x0: f64, x1: f64, z0: f64, z1: f64, y0: f64, y1: f64| {
        xz_prism(
            &Transform::IDENTITY,
            &[(x0, z0), (x1, z0), (x1, z1), (x0, z1)],
            y0,
            y1,
        )
    };
    let id = &Transform::IDENTITY;
    // A cutter standing 10 nm proud of the top cuts.
    let proud = boxed(0.25, 0.75, 0.5, 1.0 + 1e-8, -0.5, 1.5);
    let r = Object::boolean(BooleanOp::Subtract, &cube, &proud, id);
    assert_eq!(fault(&r, 0.75, 1e-7), None);
    // A cutter 10 nm into the top.
    let skim = boxed(-0.5, 1.5, 1.0 - 1e-8, 1.5, -0.5, 1.5);
    let r = Object::boolean(BooleanOp::Subtract, &cube, &skim, id);
    assert_eq!(fault(&r, 1.0 - 1e-8, 1e-12), None, "the 1e-8 cut");
    // A cutter resting 10 nm above the top removes nothing and shares
    // nothing.
    let above = boxed(0.25, 0.75, 1.0 + 1e-8, 1.5, 0.25, 0.75);
    assert_eq!(
        Object::boolean(BooleanOp::Subtract, &cube, &above, id).unwrap_err(),
        BooleanError::NothingRemoved
    );
    assert_eq!(
        Object::boolean(BooleanOp::Intersect, &cube, &above, id).unwrap_err(),
        BooleanError::EmptyResult
    );
    // A slice 10 nm outside a face misses the solid.
    let plane = Plane::from_point_normal(p3(0., 0., 1.0 + 1e-8), Vec3::new(0., 0., 1.)).unwrap();
    assert_eq!(
        cube.slice(&plane).unwrap_err(),
        SliceError::PlaneMissesSolid
    );
    // Push/Pull through by nothing, and by the whole depth.
    let top = cube
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.9)
        .map(|(f, _)| f)
        .unwrap();
    assert_eq!(
        cube.push_through(top, 1e-10).unwrap_err(),
        PushPullError::DistanceTooSmall
    );
    assert_eq!(
        cube.push_through(top, -1.0).unwrap_err(),
        PushPullError::WouldVanish
    );
}

// ─────────────────────────────────────────────── imprinted points off plane

/// A comb: a base x 0..teeth+1, z `zb0`..`zb1`, with tooth i over
/// x i+dx+0.25 .. i+dx+0.75 up to `top(i, x)`, extruded along y.
fn comb(
    teeth: usize,
    dx: f64,
    (zb0, zb1): (f64, f64),
    (y0, len): (f64, f64),
    top: &dyn Fn(usize, f64) -> f64,
) -> Object {
    let mut pts = vec![
        p3(0., y0, zb0),
        p3(teeth as f64 + 1.0, y0, zb0),
        p3(teeth as f64 + 1.0, y0, zb1),
    ];
    for i in (0..teeth).rev() {
        let (x0, x1) = (i as f64 + dx + 0.75, i as f64 + dx + 0.25);
        pts.push(p3(x0, y0, zb1));
        pts.push(p3(x0, y0, top(i, x0)));
        pts.push(p3(x1, y0, top(i, x1)));
        pts.push(p3(x1, y0, zb1));
    }
    pts.push(p3(0., y0, zb1));
    prism(pts, Vec3::new(0., -1., 0.), -len)
}

/// A hundred tooth tops coplanar with a face of the other comb, from both
/// sides and at every vertex, where a point imprinted on one of them lands
/// past the arrangement's tolerance from it.
#[test]
fn a_hundred_coplanar_tooth_tops_union() {
    let teeth = 500;
    let th = 3e-10;
    let a = comb(teeth, 0.0, (0.0, 0.5), (0.0, 1.0), &|_, _| 1.0);
    let step = teeth / 100;
    let b = comb(teeth, 0.25, (0.2, 0.45), (0.5, 1.0), &|i, x| {
        if i % step == 0 {
            1.0 + th * (x - (i as f64 + 0.625))
        } else {
            1.5
        }
    });
    let r = Object::boolean(BooleanOp::Union, &a, &b, &Transform::IDENTITY);
    let o = r.unwrap_or_else(|e| panic!("refused: {e:?}"));
    o.validate().unwrap();
    assert_eq!(o.watertight(), WatertightState::Watertight);
    // The two combs' volumes less what they share.
    let v = o.volume().unwrap();
    assert!((v - 638.125).abs() <= 1e-6, "volume {v}");
}
