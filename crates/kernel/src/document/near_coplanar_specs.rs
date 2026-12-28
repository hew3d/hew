//! Faces that are almost coplanar, through the document's own routes: the
//! multi-operand combine, the boolean over nodes and the Follow Me merge.

use super::*;
use crate::boolean::NEAR_COPLANAR_OFF;
use crate::sketch::Sketch;
use crate::{Plane, Point3, Profile, Transform, Vec3, WatertightState};

/// Turns the treatment off until it is dropped, a panic included.
struct Off;

impl Off {
    fn new() -> Off {
        NEAR_COPLANAR_OFF.with(|c| c.set(true));
        Off
    }
}

impl Drop for Off {
    fn drop(&mut self) {
        NEAR_COPLANAR_OFF.with(|c| c.set(false));
    }
}

fn poses() -> [Transform; 5] {
    [
        ((0.3, 0.5, 0.8), 2.1, (0., 0., 0.)),
        ((0.3, 0.5, 0.8), 0.7, (3.7, -1.2, 0.4)),
        ((1.0, 0.0, 0.0), 0.7, (0., 0., 0.)),
        ((-0.6, 0.2, 0.75), 1.3, (-12.5, 40.25, 7.0)),
        ((0.1, -0.9, 0.4), 4.0, (0.25, 0.5, -3.0)),
    ]
    .map(|((ax, ay, az), angle, (ox, oy, oz))| {
        Transform::rotation(Vec3::new(ax, ay, az), angle)
            .unwrap()
            .then(&Transform::translation(Vec3::new(ox, oy, oz)))
    })
}

/// The prism over `ring`, of normal `n`, extruded `depth`, all placed by `t`.
fn prism(t: &Transform, ring: &[(f64, f64, f64)], n: Vec3, depth: f64) -> Object {
    let pts: Vec<Point3> = ring
        .iter()
        .map(|&(x, y, z)| t.apply_point(Point3::new(x, y, z)))
        .collect();
    let plane = Plane::from_point_normal(pts[0], t.apply_vector(n)).unwrap();
    Object::from_extrusion(&Profile::new(plane, pts, vec![]).unwrap(), depth).unwrap()
}

/// The 10 x 10 x 1 m slab -5..5 x -5..5 x -1..0.
fn slab(t: &Transform) -> Object {
    let ring = [
        (-5., -5., -1.),
        (5., -5., -1.),
        (5., 5., -1.),
        (-5., 5., -1.),
    ];
    prism(t, &ring, Vec3::new(0., 0., 1.), 1.0)
}

/// Footprint x -2.5..2.5, y -2.5..2.7, from z = -0.5 up to z = -th x.
fn prism_b(t: &Transform, th: f64) -> Object {
    let ring = [
        (-2.5, -2.5, -0.5),
        (2.5, -2.5, -0.5),
        (2.5, -2.5, -2.5 * th),
        (-2.5, -2.5, 2.5 * th),
    ];
    prism(t, &ring, Vec3::new(0., -1., 0.), -5.2)
}

/// Footprint x -4..0, y -1..3, from z = -0.5 up to z = th (y - 1).
fn prism_c(t: &Transform, th: f64) -> Object {
    let z = |y: f64| th * (y - 1.0);
    let ring = [
        (0., -1., -0.5),
        (0., 3., -0.5),
        (0., 3., z(3.)),
        (0., -1., z(-1.)),
    ];
    prism(t, &ring, Vec3::new(1., 0., 0.), -4.0)
}

#[test]
fn three_operands_commit_in_every_order() {
    let mut bad = Vec::new();
    for (pi, t) in poses().iter().enumerate() {
        for (t1, t2) in [
            (2e-10, 3e-10),
            (5e-10, -4e-10),
            (8e-10, 1e-9),
            (3e-10, 3e-10),
        ] {
            let (a, b, c) = (slab(t), prism_b(t, t1), prism_c(t, t2));
            let mut volumes = Vec::new();
            for (name, order) in [
                ("ABC", [&a, &b, &c]),
                ("ACB", [&a, &c, &b]),
                ("BAC", [&b, &a, &c]),
                ("CAB", [&c, &a, &b]),
            ] {
                let tag = format!("pose {pi} {t1:e} {t2:e} {name}");
                match combine_all(BooleanOp::Union, &order, &mut BooleanTidy::default()) {
                    Ok(o) => {
                        let v = o.volume().unwrap();
                        volumes.push(v);
                        if o.validate().is_err()
                            || o.watertight() != WatertightState::Watertight
                            || (v - 100.0).abs() > 1e-5
                        {
                            bad.push(format!("{tag}: volume {v} or invalid"));
                        }
                    }
                    Err(e) => bad.push(format!("{tag}: {e:?}")),
                }
            }
            let lo = volumes.iter().copied().fold(f64::MAX, f64::min);
            let hi = volumes.iter().copied().fold(f64::MIN, f64::max);
            if volumes.len() > 1 && hi - lo > 1e-6 {
                bad.push(format!(
                    "pose {pi} {t1:e} {t2:e}: orders differ {}",
                    hi - lo
                ));
            }
        }
    }
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

fn insert(doc: &mut Document, object: Object) -> ObjectId {
    doc.insert_object_record(ObjectRecord {
        object,
        history: History::new(),
        hidden: false,
        owner: ObjectOwner::World { parent: None },
        name: None,
        tags: Vec::new(),
        imported: false,
        locked: false,
    })
}

/// The prism of [`prism_b`] with a line across its top at x = -1, or with a
/// rectangle drawn inside the top, and the drawn lines' ends.
fn drawn_b(t: &Transform, th: f64, rectangle: bool) -> (Object, Vec<(Point3, Point3)>) {
    let z = |x: f64| -th * x;
    let p = |x: f64, y: f64, zz: f64| t.apply_point(Point3::new(x, y, zz));
    let (y0, y1, xl) = (-2.5, 2.7, -1.0);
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
    if !rectangle {
        v.push(p(xl, y0, z(xl)));
        v.push(p(xl, y1, z(xl)));
        let faces = [
            vec![0, 3, 2, 1],
            vec![4, 8, 9, 7],
            vec![8, 5, 6, 9],
            vec![0, 1, 5, 8, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 9, 6],
            vec![3, 0, 4, 7],
        ];
        let lines = vec![(v[8], v[9])];
        return (Object::from_polygons(&v, &faces).unwrap(), lines);
    }
    let faces = [
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ];
    let mut o = Object::from_polygons(&v, &faces).unwrap();
    let ring = [(-1.0, -1.0), (1.5, -1.0), (1.5, 1.0), (-1.0, 1.0)].map(|(x, y)| p(x, y, z(x)));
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
    let lines = (0..4).map(|k| (ring[k], ring[(k + 1) % 4])).collect();
    (o, lines)
}

/// Records a united solid that is not a valid watertight 100 m^3 or does not
/// cover each of `lines` with edges.
fn check_union(bad: &mut Vec<String>, tag: &str, o: &Object, lines: &[(Point3, Point3)]) {
    let v = o.volume().unwrap();
    if o.validate().is_err()
        || o.watertight() != WatertightState::Watertight
        || (v - 100.0).abs() > 1e-5
    {
        bad.push(format!("{tag}: volume {v} or invalid"));
    }
    for &(l0, l1) in lines {
        let len = (l1 - l0).length();
        let dir = (l1 - l0).normalized().unwrap();
        let on = |q: Point3| {
            let w = q - l0;
            let along = w.dot(dir);
            (w - dir * along).length() < 1e-6 && along > -1e-6 && along < len + 1e-6
        };
        let covered: f64 = o
            .edges()
            .keys()
            .filter_map(|e| o.edge_endpoints(e))
            .filter(|&(q0, q1)| on(q0) && on(q1))
            .map(|(q0, q1)| (q1 - q0).length())
            .sum();
        if (covered - len).abs() > 1e-6 {
            bad.push(format!("{tag}: {covered} of a {len} m line"));
        }
    }
}

/// A Union over nodes keeps the lines drawn on the tilted top of an operand
/// that is not the first.
#[test]
fn a_drawn_line_survives_a_union_of_nodes() {
    let mut bad = Vec::new();
    for (pi, t) in poses().iter().enumerate() {
        for th in [2e-10, 5e-10, 8e-10, 1e-9, 3e-9] {
            for rectangle in [false, true] {
                let (second, lines) = drawn_b(t, th, rectangle);
                let mut doc = Document::new();
                let a = insert(&mut doc, slab(t));
                let b = insert(&mut doc, second);
                let tag = format!("rectangle {rectangle} pose {pi} {th:e}");
                let nodes = [NodeId::Object(a), NodeId::Object(b)];
                match doc.boolean_nodes_many(BooleanOp::Union, &nodes) {
                    Ok((NodeId::Object(o), _)) => {
                        check_union(&mut bad, &tag, doc.object(o).unwrap(), &lines);
                    }
                    other => bad.push(format!("{tag}: {:?}", other.map(|r| r.0))),
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// The same between the members of a component definition.
#[test]
fn a_drawn_line_survives_a_union_inside_a_component() {
    let mut bad = Vec::new();
    for (pi, t) in poses().iter().enumerate() {
        for th in [2e-10, 5e-10, 8e-10, 1e-9, 3e-9] {
            for rectangle in [false, true] {
                let (second, lines) = drawn_b(t, th, rectangle);
                let first_corner = second.vertices().values().next().unwrap().position;
                let mut doc = Document::new();
                let a = insert(&mut doc, slab(t));
                let b = insert(&mut doc, second);
                let (c, _, _) = doc
                    .make_component(&[NodeId::Object(a), NodeId::Object(b)])
                    .unwrap();
                // The lines are held in the frame the operands were built in.
                let member = doc.object(b).unwrap();
                assert_eq!(
                    member.vertices().values().next().unwrap().position,
                    first_corner
                );
                let tag = format!("rectangle {rectangle} pose {pi} {th:e}");
                match doc.boolean_in_component_many(c, &[a, b], BooleanOp::Union) {
                    Ok((o, _)) => check_union(&mut bad, &tag, doc.object(o).unwrap(), &lines),
                    Err(e) => bad.push(format!("{tag}: {e:?}")),
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} failures: {bad:#?}", bad.len());
}

/// The unit cube with corner `lo`.
fn cube(lo: (f64, f64, f64), hi: (f64, f64, f64)) -> Object {
    let ring = [
        (lo.0, lo.1, lo.2),
        (hi.0, lo.1, lo.2),
        (hi.0, hi.1, lo.2),
        (lo.0, hi.1, lo.2),
    ];
    prism(
        &Transform::IDENTITY,
        &ring,
        Vec3::new(0., 0., 1.),
        hi.2 - lo.2,
    )
}

/// The Follow Me merge of sweeps whose faces stand 10 nm from the base's,
/// parallel to them, chooses and answers as it does without the treatment.
#[test]
fn merge_sweep_ten_nanometers_off_answers_as_before() {
    let base = cube((0., 0., 0.), (1., 1., 1.));
    let sweeps = [
        // Through the side face, its own end 10 nm proud of the top.
        cube((0.5, 0.25, 0.5), (1.5, 0.75, 1.0 + 1e-8)),
        // 10 nm into the base.
        cube((1.0 - 1e-8, 0.25, 0.25), (2., 0.75, 0.75)),
        // 10 nm clear of it.
        cube((1.0 + 1e-8, 0.25, 0.25), (2., 0.75, 0.75)),
    ];
    // The carve, the sliver and the two shells.
    let volumes = [Some(0.875), None, Some(1.25 - 0.25 * 1e-8)];
    for (i, swept) in sweeps.iter().enumerate() {
        let run = || {
            merge_sweep(&base, swept, &mut BooleanTidy::default())
                .map(|o| (o.encode(&|_| 0), o.volume()))
        };
        let on = run();
        let off = {
            let _off = Off::new();
            run()
        };
        assert_eq!(on, off, "sweep {i}");
        let (_, v) = on.unwrap_or_else(|e| panic!("sweep {i} refused: {e:?}"));
        if let Some(want) = volumes[i] {
            assert!((v.unwrap() - want).abs() < 1e-9, "sweep {i}: {v:?}");
        }
    }
}

/// A circle drawn on a slab's top with one facet over a wall of a slot cut up
/// from below, the wall tilted within nanometers of the facet. The push
/// through is a known defect where it refuses; whatever it answers, it does
/// not panic, and a refusal leaves the document as it was.
#[test]
fn a_cylinder_pushed_through_beside_a_tilted_wall_leaves_the_document_whole() {
    use crate::trig::{cos, sin};
    let facets = 48;
    let half = std::f64::consts::PI / facets as f64;
    for (pi, t) in poses().iter().enumerate() {
        for th in [2e-10, 5e-10, 8e-10] {
            let wall = |z: f64| th * (z + 5.5);
            let ring = [
                (-5., -10.),
                (wall(-10.), -10.),
                (wall(-1.), -1.),
                (3., -1.),
                (3., -10.),
                (5., -10.),
                (5., 0.),
                (-5., 0.),
            ]
            .map(|(x, z)| (x, -5., z));
            let mut slotted = prism(t, &ring, Vec3::new(0., -1., 0.), -10.);
            let center = Point3::new(-cos(half), 0., 0.);
            let circle: Vec<Point3> = (0..facets)
                .map(|k| (2.0 * k as f64 + 1.0) * half)
                .map(|a| t.apply_point(center + Vec3::new(cos(a), sin(a), 0.)))
                .collect();
            let up = t.apply_vector(Vec3::new(0., 0., 1.));
            let facing_up = |o: &Object, corners: usize| {
                o.faces()
                    .iter()
                    .find(|(_, f)| {
                        f.plane.normal().dot(up) > 0.9
                            && o.loop_positions(f.outer_loop).count() == corners
                    })
                    .map(|(id, _)| id)
                    .unwrap()
            };
            let top = facing_up(&slotted, 4);
            let geom = crate::sketch::CurveGeom {
                center: t.apply_point(center),
                radius: 1.0,
            };
            slotted
                .split_face_inner_with_curve(top, &circle, Some(geom))
                .unwrap();
            let face = facing_up(&slotted, facets);
            let mut doc = Document::new();
            let id = insert(&mut doc, slotted);
            let before = (doc.state_hash(), doc.can_undo());
            if doc.push_pull_through(id, face, -11.0).is_err() {
                let after = (doc.state_hash(), doc.can_undo());
                assert_eq!(after, before, "pose {pi} {th:e}");
            }
        }
    }
}

// ───────────────────────────────────────────── the files opened by hand

/// The tilt of the files' tilted faces, inside the bound.
const IN_BAND: f64 = 5e-10;

/// A cylinder of radius 1 about the z axis from z = -2 up to the slab's top,
/// its walls claiming the cylinder, turned by `th` about a horizontal line
/// through the center of its top.
fn sunk_cylinder(th: f64) -> Object {
    const FACETS: usize = 48;
    let base = Point3::new(0., 0., -2.);
    let plane = Plane::from_point_normal(base, Vec3::new(0., 0., 1.)).unwrap();
    let mut sk = Sketch::on_plane(plane);
    sk.begin_curve_with(crate::sketch::CurveGeom {
        center: base,
        radius: 1.0,
    })
    .unwrap();
    let at = |k: usize| {
        let a = k as f64 * 2.0 * std::f64::consts::PI / FACETS as f64;
        base + Vec3::new(crate::trig::cos(a), crate::trig::sin(a), 0.0)
    };
    for k in 0..FACETS {
        sk.add_segment(at(k), at((k + 1) % FACETS)).unwrap();
    }
    sk.end_curve();
    let region = sk.regions().keys().next().unwrap();
    let mut o = Object::from_extrusion(&sk.profile(region).unwrap(), 2.0).unwrap();
    o.apply_transform(&Transform::rotation(Vec3::new(0.6, 0.8, 0.), th).unwrap())
        .unwrap();
    o
}

/// An L-shaped solid (floor z = 0 for x > -4, wall x = -4 up to z = 4) and a
/// box set into its inside corner, the box's bottom tilted by `th` against
/// the floor and its side against the wall, both about the middle of their
/// contact.
fn inside_corner(th: f64) -> (Object, Object) {
    let along_y = |ring: &[(f64, f64)], y0: f64, y1: f64| {
        let ring: Vec<_> = ring.iter().map(|&(x, z)| (x, y0, z)).collect();
        prism(&Transform::IDENTITY, &ring, Vec3::new(0., -1., 0.), y0 - y1)
    };
    let l = [
        (-5., -1.),
        (5., -1.),
        (5., 0.),
        (-4., 0.),
        (-4., 4.),
        (-5., 4.),
    ];
    // Bottom z = th (x + 2.5); side x = -4 + th (z - 1).
    let (mut x, mut z) = (-4.0, 0.0);
    for _ in 0..4 {
        x = -4.0 + th * (z - 1.0);
        z = th * (x + 2.5);
    }
    let b = [(x, z), (-1., th * 1.5), (-1., 2.), (-4. + th, 2.)];
    (along_y(&l, -5., 5.), along_y(&b, -2., 2.))
}

/// [`prism_b`] with its tilt line along its own edge at x = 2.5, at a tilt
/// past the bound.
fn residual_b(t: &Transform) -> Object {
    let z = |x: f64| -1e-8 * (x - 2.5);
    let ring = [
        (-2.5, -2.5, -0.5),
        (2.5, -2.5, -0.5),
        (2.5, -2.5, z(2.5)),
        (-2.5, -2.5, z(-2.5)),
    ];
    prism(t, &ring, Vec3::new(0., -1., 0.), -5.2)
}

/// One file of the set: its solids, the boolean its row runs on all of them,
/// and whether that boolean answers the same without the treatment.
struct Fixture {
    file: &'static str,
    solids: Vec<(&'static str, Object)>,
    op: BooleanOp,
    control: bool,
}

fn fixtures() -> Vec<Fixture> {
    let t = &Transform::IDENTITY;
    let fixture = |file, solids, op, control| Fixture {
        file,
        solids,
        op,
        control,
    };
    let (corner_l, corner_box) = inside_corner(IN_BAND);
    let proud = cube((0.25, 0.25, -0.5), (0.75, 0.75, 1.0 + 1e-8));
    vec![
        fixture(
            "flush-prism.hew",
            vec![("slab", slab(t)), ("prism", prism_b(t, IN_BAND))],
            BooleanOp::Union,
            false,
        ),
        fixture(
            "corner.hew",
            vec![("angle", corner_l), ("box", corner_box)],
            BooleanOp::Union,
            false,
        ),
        fixture(
            "cylinder.hew",
            vec![("slab", slab(t)), ("cylinder", sunk_cylinder(IN_BAND))],
            BooleanOp::Union,
            false,
        ),
        fixture(
            "drawn-line.hew",
            vec![("slab", slab(t)), ("prism", drawn_b(t, IN_BAND, false).0)],
            BooleanOp::Union,
            false,
        ),
        fixture(
            "three.hew",
            vec![
                ("slab", slab(t)),
                ("prism", prism_b(t, IN_BAND)),
                ("second prism", prism_c(t, IN_BAND)),
            ],
            BooleanOp::Union,
            false,
        ),
        fixture(
            "proud-cutter.hew",
            vec![("box", cube((0., 0., 0.), (1., 1., 1.))), ("cutter", proud)],
            BooleanOp::Subtract,
            true,
        ),
        fixture(
            "residual.hew",
            vec![("slab", slab(t)), ("prism", residual_b(t))],
            BooleanOp::Union,
            true,
        ),
    ]
}

/// Every vertex of the named solids, as exact bits.
fn coordinates(doc: &Document, ids: &[ObjectId]) -> Vec<Vec<[u64; 3]>> {
    ids.iter()
        .map(|&id| {
            let mut all: Vec<[u64; 3]> = doc
                .object(id)
                .unwrap()
                .vertices()
                .values()
                .map(|v| {
                    let p = v.position;
                    [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]
                })
                .collect();
            all.sort_unstable();
            all
        })
        .collect()
}

/// Writes the playtest files into the directory named by
/// `HEW_NEAR_COPLANAR_FIXTURES`, where it is set, and holds each file to
/// what its row expects: it reopens with identical coordinates, its boolean
/// refuses without the treatment and commits with it. The two controls
/// commit both ways.
#[test]
fn the_playtest_files_reopen_and_commit() {
    let dir = std::env::var_os("HEW_NEAR_COPLANAR_FIXTURES").map(std::path::PathBuf::from); // wasm-guard: native test only
    let mut bad = Vec::new();
    for Fixture {
        file,
        solids,
        op,
        control,
    } in fixtures()
    {
        let mut doc = Document::new();
        let mut names = Vec::new();
        let mut ids = Vec::new();
        for (name, object) in solids {
            let id = insert(&mut doc, object);
            doc.set_node_name(NodeId::Object(id), Some(name.to_string()))
                .unwrap();
            names.push(name);
            ids.push(id);
        }
        let saved = coordinates(&doc, &ids);
        let bytes = doc.save();
        if let Some(dir) = &dir {
            std::fs::write(dir.join(file), &bytes).unwrap(); // wasm-guard: native test only
        }
        for off in [true, false] {
            let _off = off.then(Off::new);
            let tag = format!("{file} treatment off {off}");
            let mut doc = Document::load(&bytes).unwrap();
            let ids: Vec<ObjectId> = names
                .iter()
                .map(|&name| {
                    doc.objects
                        .keys()
                        .find(|&id| doc.object_name(id) == Some(name))
                        .unwrap()
                })
                .collect();
            if coordinates(&doc, &ids) != saved {
                bad.push(format!("{tag}: reopens with other coordinates"));
            }
            let nodes: Vec<NodeId> = ids.iter().map(|&id| NodeId::Object(id)).collect();
            let result = doc.boolean_nodes_many(op, &nodes).map(|r| r.0);
            match result {
                Ok(NodeId::Object(o)) if !off || control => {
                    let o = doc.object(o).unwrap();
                    if o.validate().is_err() || o.watertight() != WatertightState::Watertight {
                        bad.push(format!("{tag}: invalid result"));
                    }
                }
                Err(_) if off && !control => {}
                other => bad.push(format!("{tag}: {other:?}")),
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
