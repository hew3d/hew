//! Oracle specs for caching the wall-line predicate behind
//! `Scene::push_pull_verdict` for the length of a drag.
//!
//! The tool asks for a verdict on every pointer move, so the expensive part
//! of the answer (`Object::push_sweep_meets_wall_line`, a scan of every edge)
//! may be remembered per face and depth sign. These specs hold wherever the
//! implementation keeps that memory. They compare a scene that has been
//! asked many times (the "primed" scene: a drag) with a twin built by the
//! same deterministic steps and asked once (the "fresh" scene, nothing
//! cached): the verdict (blocked flag, code, reason, reach) must be equal.
//!
//! * EQUIVALENCE: every depth of an interleaved drag, both signs, blind and
//!   through, on the sliver scene (top and bottom), the touching-hole corner
//!   scenes and a plain box.
//! * INVALIDATION: an edit that changes the answer (undo, redo, a thickness
//!   change of the same face ids, with the memory filled after the edit and
//!   before the undo or redo) is followed by the fresh answer at the same
//!   depth; an edit in another object changes nothing. (No vertex drag: the
//!   scene has no public in-place vertex move on a solid's face.)
//! * SIGN: +d and -d on one face are independent.
//! * FACE AND OBJECT: several faces of one object, and two objects, asked
//!   alternately along one drag, each equal to its fresh twin.
//! * HIT AND MISS: the scan counter is pinned by a kernel spec
//!   (`touching_cause_tests` in `document.rs`), not here.
//! * PERF (ignored, release only): at about 10,000 faces a verdict at a new
//!   blind depth of an already-asked face and sign costs under 1 ms.

use super::*;
use kernel::Point3;
use std::f64::consts::TAU;

/// Everything a verdict says. Reach is compared by bits so NaN equals NaN.
type Answer = (bool, Option<String>, Option<String>, u64);

fn answer(scene: &Scene, obj: u64, face: u64, d: f64) -> Answer {
    let v = scene.push_pull_verdict(obj, face, d).unwrap();
    (v.blocked(), v.code(), v.reason(), v.same_from().to_bits())
}

/// A drag: both signs, blind and through, interleaved, with repeats.
const DRAG: [f64; 36] = [
    -0.9, -0.1, -0.5, 0.5, -0.3, 0.3, -0.7, 0.1, -0.99, -1.0, -0.2, 0.8, -1.5, -0.05, 0.25, -0.6,
    -1.00001, 0.6, -0.4, -0.95, 0.15, -0.8, -0.35, 0.45, -1.01, -0.15, 0.7, -0.65, -0.85, 0.35,
    -2.0, -0.75, 0.05, -0.25, -0.45, 0.9,
];

/// The drag then its reverse, so every depth is asked a second time after
/// the cache holds both signs.
fn long_drag() -> Vec<f64> {
    DRAG.iter()
        .copied()
        .chain(DRAG.iter().rev().copied())
        .collect()
}

/// A scene and the (object, face) a drag is on.
type Built = (Scene, u64, u64);
/// Builds a fresh [`Built`] scene on each call.
type Builder<'a> = Box<dyn Fn() -> Built + 'a>;

/// Asserts that every verdict of one drag on the scene `build` makes equals
/// the verdict of a fresh twin at the same depth. Returns the answers so a
/// caller can pin the expected blocked flags.
fn assert_drag_equals_fresh(label: &str, build: &dyn Fn() -> Built) -> Vec<(f64, Answer)> {
    let (primed, obj, face) = build();
    let mut seen = Vec::new();
    for d in long_drag() {
        let got = answer(&primed, obj, face, d);
        let (twin, tobj, tface) = build();
        assert_eq!((obj, face), (tobj, tface), "{label}: the twin's ids differ");
        let want = answer(&twin, tobj, tface, d);
        assert_eq!(
            got, want,
            "{label}: d={d}: a drag verdict differs from a fresh one"
        );
        seen.push((d, got));
    }
    seen
}

// ------------------------------------------------------------ the scenes

fn box_2x2x1(scene: &mut Scene) -> u64 {
    let sketch = scene.begin_ground_sketch().unwrap();
    let corners = [
        (0.0, 0.0, 2.0, 0.0),
        (2.0, 0.0, 2.0, 2.0),
        (2.0, 2.0, 0.0, 2.0),
        (0.0, 2.0, 0.0, 0.0),
    ];
    for (ax, ay, bx, by) in corners {
        scene
            .sketch_add_segment(sketch, ax, ay, 0.0, bx, by, 0.0)
            .unwrap();
    }
    let region = scene.sketch_regions(sketch).unwrap()[0];
    scene.extrude_region(sketch, region, 1.0).unwrap()
}

/// The face of `obj` facing up (`up`) or down that holds the point `(x, y)`
/// of its plane `z`.
fn face_at(scene: &Scene, obj: u64, x: f64, y: f64, z: f64, up: bool) -> u64 {
    let o = scene.doc.object(object_id(obj)).unwrap();
    let p = kernel::Point3::new(x, y, z);
    o.faces()
        .iter()
        .find(|(f, fc)| {
            let nz = fc.plane.normal().z;
            (if up { nz > 0.9 } else { nz < -0.9 }) && o.face_contains_point(*f, p)
        })
        .map(|(f, _)| f.data().as_ffi())
        .unwrap_or_else(|| panic!("no face holds ({x}, {y}, {z})"))
}

fn flat(poly: &[(f64, f64)], z: f64) -> Vec<f64> {
    poly.iter().flat_map(|&(x, y)| [x, y, z]).collect()
}

fn ring(cx: f64, cy: f64, r: f64, phase: f64) -> Vec<(f64, f64)> {
    (0..24)
        .map(|k| {
            let t = phase + TAU * k as f64 / 24.0;
            (cx + r * trig::cos(t), cy + r * trig::sin(t))
        })
        .collect()
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Vec<(f64, f64)> {
    vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
}

/// A drawn shape: its corners and, for a disc, `(cx, cy, r)`.
type Shape = (Vec<(f64, f64)>, Option<(f64, f64, f64)>);

fn disc(cx: f64, cy: f64, r: f64) -> Shape {
    (ring(cx, cy, r, 0.0), Some((cx, cy, r)))
}

fn draw(scene: &mut Scene, obj: u64, seed: u64, s: &Shape, z: f64) {
    let curve = s.1.map(|(cx, cy, r)| ([cx, cy, z], r, 24usize));
    draft_loop_on_face(scene, None, obj, seed, &flat(&s.0, z), curve).unwrap();
}

/// One touching-hole class on the top of the 2 x 2 x 1 box, as the kernel
/// specs' class table has it: A is drawn and tunneled, then B drawn.
struct Class {
    name: &'static str,
    /// A through push of B is blocked today.
    through_blocked: bool,
    a: Shape,
    b: Shape,
    /// A point inside A and one inside B.
    a_at: (f64, f64),
    b_at: (f64, f64),
}

fn classes() -> Vec<Class> {
    let r = 0.3;
    let mut out = Vec::new();
    // c1: disc B shares a rim vertex with the disc hole A.
    let a = disc(0.6, 1.0, r);
    let mut b = disc(1.2, 1.0, r);
    b.0[12] = a.0[0];
    out.push(Class {
        name: "c1",
        through_blocked: true,
        a,
        b,
        a_at: (0.6, 1.0),
        b_at: (1.2, 1.0),
    });
    // c2b: disc touches the corner of a rectangle hole.
    let mut b = disc(1.2, 1.0, r);
    b.0[12] = (0.9, 1.0);
    out.push(Class {
        name: "c2b",
        through_blocked: true,
        a: (rect(0.3, 0.4, 0.6, 0.6), None),
        b,
        a_at: (0.6, 0.7),
        b_at: (1.2, 1.0),
    });
    // c3: two rectangles share a corner.
    out.push(Class {
        name: "c3",
        through_blocked: true,
        a: (rect(0.3, 0.3, 0.6, 0.6), None),
        b: (rect(0.9, 0.9, 0.6, 0.6), None),
        a_at: (0.6, 0.6),
        b_at: (1.2, 1.2),
    });
    // c2a: disc vertex on the middle of a rectangle hole's edge.
    let mut b = disc(1.2, 1.0, r);
    b.0[12] = (0.9, 1.0);
    out.push(Class {
        name: "c2a",
        through_blocked: false,
        a: (rect(0.3, 0.5, 0.6, 1.0), None),
        b,
        a_at: (0.6, 1.0),
        b_at: (1.2, 1.0),
    });
    // c4: rectangles share part of an edge.
    out.push(Class {
        name: "c4",
        through_blocked: false,
        a: (rect(0.3, 0.3, 0.6, 0.6), None),
        b: (rect(0.9, 0.6, 0.6, 0.6), None),
        a_at: (0.6, 0.6),
        b_at: (1.2, 0.9),
    });
    // c5: disc touches the outer edge, the other hole elsewhere.
    let mut b = (
        ring(1.0, 0.3, r, -std::f64::consts::FRAC_PI_2),
        Some((1.0, 0.3, r)),
    );
    b.0[0] = (1.0, 0.0);
    out.push(Class {
        name: "c5",
        through_blocked: false,
        a: disc(1.5, 1.5, r),
        b,
        a_at: (1.5, 1.5),
        b_at: (1.0, 0.3),
    });
    // c6: disc vertex on the middle of the hole polygon's edge.
    let a = disc(0.6, 1.0, r);
    let m = ((a.0[0].0 + a.0[1].0) / 2.0, (a.0[0].1 + a.0[1].1) / 2.0);
    let d = (m.0 - 0.6, m.1 - 1.0);
    let len = (d.0 * d.0 + d.1 * d.1).sqrt();
    let (cx, cy) = (m.0 + r * d.0 / len, m.1 + r * d.1 / len);
    let phase = trig::atan2(m.1 - cy, m.0 - cx);
    let mut b = (ring(cx, cy, r, phase), Some((cx, cy, r)));
    b.0[0] = m;
    out.push(Class {
        name: "c6",
        through_blocked: false,
        a,
        b,
        a_at: (0.6, 1.0),
        b_at: (cx, cy),
    });
    // c7: the disc overlaps the hole.
    out.push(Class {
        name: "c7",
        through_blocked: false,
        a: disc(0.6, 1.0, r),
        b: disc(1.0, 1.0, r),
        a_at: (0.6, 1.0),
        b_at: (1.25, 1.0),
    });
    // c0: control, far from the hole.
    out.push(Class {
        name: "c0",
        through_blocked: false,
        a: disc(0.6, 1.0, r),
        b: disc(1.5, 1.0, r),
        a_at: (0.6, 1.0),
        b_at: (1.5, 1.0),
    });
    out
}

/// The class's scene: A drawn and tunneled, then B drawn on the holed top.
/// Returns the scene, the holed object and B's face.
fn class_scene(c: &Class) -> Built {
    let mut scene = Scene::new();
    let obj = box_2x2x1(&mut scene);
    let top = wasm_face_matching(&scene, obj, kernel::Vec3::new(0.0, 0.0, 1.0));
    draw(&mut scene, obj, top, &c.a, 1.0);
    let af = face_at(&scene, obj, c.a_at.0, c.a_at.1, 1.0, true);
    let holed = scene.push_pull(obj, af, -1.0).unwrap().through[0];
    let seed = face_at(&scene, holed, 1.9, 1.9, 1.0, true);
    draw(&mut scene, holed, seed, &c.b, 1.0);
    let bf = face_at(&scene, holed, c.b_at.0, c.b_at.1, 1.0, true);
    (scene, holed, bf)
}

/// The overlap-sliver scene of the touching-holes work on a unit box: A and
/// B drawn as plain lines, B overlapping A in a small triangle, A's rest
/// tunneled. `top` picks the face drawn on (the bottom is the same drawing at
/// z = 0, pushed up). Returns the scene, the holed object and B's rest face.
fn sliver_scene(top: bool) -> Built {
    let z = if top { 1.0 } else { 0.0 };
    let mut scene = Scene::new();
    let (sketch, region) = ground_unit_square(&mut scene);
    let obj = scene.extrude_region(sketch, region, 1.0).unwrap();
    let seed0 = if top {
        wasm_face_matching(&scene, obj, kernel::Vec3::new(0.0, 0.0, 1.0))
    } else {
        wasm_face_matching(&scene, obj, kernel::Vec3::new(0.0, 0.0, -1.0))
    };
    let (r, n) = (0.15, 24usize);
    let to_world = |(x, y): (f64, f64)| (x, 1.0 - y);
    let a_frame: Vec<(f64, f64)> = (0..n)
        .map(|k| {
            let t = TAU * k as f64 / n as f64;
            (0.3 + r * trig::cos(t), 0.5 + r * trig::sin(t))
        })
        .collect();
    let a_world: Vec<(f64, f64)> = a_frame.iter().copied().map(to_world).collect();
    let m = (
        (a_world[0].0 + a_world[1].0) / 2.0,
        (a_world[0].1 + a_world[1].1) / 2.0,
    );
    let d = (m.0 - 0.3, m.1 - 0.5);
    let len = (d.0 * d.0 + d.1 * d.1).sqrt();
    let (cx, cy) = (m.0 + r * d.0 / len, m.1 + r * d.1 / len);
    let phase = trig::atan2(m.1 - cy, m.0 - cx);
    let mut b_world: Vec<(f64, f64)> = (0..n)
        .map(|k| {
            to_world((
                cx + r * trig::cos(phase + TAU * k as f64 / n as f64),
                cy + r * trig::sin(phase + TAU * k as f64 / n as f64),
            ))
        })
        .collect();
    b_world[0] = m;
    let wind = |poly: &[(f64, f64)]| -> Vec<f64> {
        if top {
            poly.iter().rev().flat_map(|&(x, y)| [x, y, z]).collect()
        } else {
            poly.iter().flat_map(|&(x, y)| [x, y, z]).collect()
        }
    };
    draft_loop_on_face(&mut scene, None, obj, seed0, &wind(&a_world), None).unwrap();
    let seed = face_at(&scene, obj, 0.95, 0.95, z, top);
    draft_loop_on_face(&mut scene, None, obj, seed, &wind(&b_world), None).unwrap();
    let a_rest = face_at(&scene, obj, 0.3, 0.5, z, top);
    let holed = scene.push_pull(obj, a_rest, -1.0).unwrap().through[0];
    let face_b = face_at(&scene, holed, cx, 1.0 - cy, z, top);
    (scene, holed, face_b)
}

fn plain_box(top: bool) -> Built {
    let mut scene = Scene::new();
    let obj = box_2x2x1(&mut scene);
    let dir = if top { 1.0 } else { -1.0 };
    let f = wasm_face_matching(&scene, obj, kernel::Vec3::new(0.0, 0.0, dir));
    (scene, obj, f)
}

// ------------------------------------------------------------ equivalence

#[test]
fn a_drag_on_the_sliver_scene_equals_fresh_verdicts() {
    for top in [true, false] {
        let label = if top { "sliver top" } else { "sliver bottom" };
        let seen = assert_drag_equals_fresh(label, &|| sliver_scene(top));
        // Pin the scene: at least one blocked verdict, so equality is not
        // the equality of "never blocked".
        assert!(seen.iter().any(|(_, a)| a.0), "{label}: nothing blocked");
    }
}

#[test]
fn a_drag_on_every_touching_hole_class_equals_fresh_verdicts() {
    for c in classes() {
        let seen = assert_drag_equals_fresh(c.name, &|| class_scene(&c));
        for (d, a) in &seen {
            // Through depths block exactly the classes that block; blind
            // pushes and pulls never do.
            let want = c.through_blocked && *d <= -1.0;
            assert_eq!(a.0, want, "{}: d={d}: blocked flag", c.name);
            if want {
                assert_eq!(
                    a.1.as_deref(),
                    Some("TouchingHolesThrough"),
                    "{}: d={d}",
                    c.name
                );
            }
        }
    }
}

#[test]
fn a_drag_on_a_plain_box_equals_fresh_verdicts() {
    for top in [true, false] {
        let seen = assert_drag_equals_fresh("box", &|| plain_box(top));
        for (d, a) in &seen {
            // The box is 1 m deep: a push to its far side or past it would
            // leave nothing. Every other push and every pull is free.
            let want = (*d <= -1.0).then_some("WouldVanish");
            assert_eq!(a.1.as_deref(), want, "box: d={d}: blocked code");
            assert_eq!(a.0, want.is_some(), "box: d={d}: blocked flag");
        }
    }
}

// ------------------------------------------------------------------- sign

/// +d and -d on one face are independent: asking one sign never changes the
/// answer for the other, in either order.
#[test]
fn the_two_signs_of_one_face_do_not_share_an_answer() {
    let c = &classes()[0];
    let builders: [(&str, Builder<'_>); 3] = [
        ("c1", Box::new(|| class_scene(c))),
        ("sliver", Box::new(|| sliver_scene(true))),
        ("box", Box::new(|| plain_box(true))),
    ];
    for (label, build) in &builders {
        for d in [0.25_f64, 0.5, 0.9, 1.0, 1.5] {
            let (fresh, o, f) = build();
            let want_pos = answer(&fresh, o, f, d.abs());
            let (fresh, o, f) = build();
            let want_neg = answer(&fresh, o, f, -d.abs());
            // Several asks of one sign first, then the other, then back.
            let (scene, o, f) = build();
            for k in 0..4 {
                let _ = answer(&scene, o, f, d.abs() * (0.2 + 0.2 * k as f64));
            }
            assert_eq!(
                answer(&scene, o, f, -d.abs()),
                want_neg,
                "{label}: -{} after +",
                d.abs()
            );
            assert_eq!(
                answer(&scene, o, f, d.abs()),
                want_pos,
                "{label}: +{} after -",
                d.abs()
            );
            let (scene, o, f) = build();
            for k in 0..4 {
                let _ = answer(&scene, o, f, -d.abs() * (0.2 + 0.2 * k as f64));
            }
            assert_eq!(
                answer(&scene, o, f, d.abs()),
                want_pos,
                "{label}: +{} after -",
                d.abs()
            );
            assert_eq!(
                answer(&scene, o, f, -d.abs()),
                want_neg,
                "{label}: -{} after +",
                d.abs()
            );
        }
    }
}

// ----------------------------------------------------------- invalidation

/// Every depth of the drag, primed scene vs twin, after `edit` ran on both.
/// `prime` asks the primed scene first (filling any cache) at every depth.
fn assert_after_edit(
    label: &str,
    build: &dyn Fn() -> Built,
    edit: &dyn Fn(&mut Scene, u64, u64),
) -> (Vec<Answer>, Vec<Answer>) {
    let (mut primed, obj, face) = build();
    let before: Vec<Answer> = DRAG
        .iter()
        .map(|&d| answer(&primed, obj, face, d))
        .collect();
    edit(&mut primed, obj, face);
    let (mut twin, tobj, tface) = build();
    edit(&mut twin, tobj, tface);
    let after: Vec<Answer> = DRAG
        .iter()
        .map(|&d| answer(&primed, obj, face, d))
        .collect();
    let fresh: Vec<Answer> = DRAG
        .iter()
        .map(|&d| answer(&twin, tobj, tface, d))
        .collect();
    for (i, d) in DRAG.iter().enumerate() {
        assert_eq!(after[i], fresh[i], "{label}: d={d}: stale after the edit");
    }
    (before, fresh)
}

/// Undo of the tunnel that makes the sliver, then redo of it.
#[test]
fn undo_and_redo_of_the_tunnel_that_makes_the_sliver_are_never_stale() {
    let (before, after_undo) =
        assert_after_edit("sliver undo", &|| sliver_scene(true), &|s, _, _| {
            s.scene_undo().unwrap();
        });
    assert!(
        before.iter().any(|a| a.0) && before != after_undo,
        "the undo must change some verdict of the drag (else the spec checks nothing)"
    );
    let (_, after_redo) =
        assert_after_edit("sliver undo+redo", &|| sliver_scene(true), &|s, _, _| {
            s.scene_undo().unwrap();
            s.scene_redo().unwrap();
        });
    assert_eq!(after_redo, before, "redo restores the red verdicts");
}

/// Same, with the touching-holes class: red at through depths, then not.
#[test]
fn undo_and_redo_of_the_second_shape_are_never_stale() {
    let c = &classes()[0];
    let (before, after_undo) = assert_after_edit("c1 undo", &|| class_scene(c), &|s, _, _| {
        s.scene_undo().unwrap();
    });
    assert!(
        before.iter().any(|a| a.0) && before != after_undo,
        "the undo changes the drag"
    );
    assert_after_edit("c1 undo+redo", &|| class_scene(c), &|s, _, _| {
        s.scene_undo().unwrap();
        s.scene_redo().unwrap();
    });
    // Redo of a drawing may mint a new face id: ask again on the redone
    // scene's own face for B, filled by a drag first, and require the red
    // verdicts of the fresh scene back.
    let (mut s, o, _) = class_scene(c);
    s.scene_undo().unwrap();
    s.scene_redo().unwrap();
    let bf = face_at(&s, o, c.b_at.0, c.b_at.1, 1.0, true);
    let (fresh, fo, ff) = class_scene(c);
    for d in long_drag() {
        assert_eq!(
            answer(&s, o, bf, d),
            answer(&fresh, fo, ff, d),
            "c1 redo: d={d}"
        );
    }
    assert!(
        answer(&s, o, bf, -1.0).0,
        "the redo brings the red verdict back"
    );
}

/// The face and object ids stay valid across a thickness change: the box is
/// pulled out at the bottom, so a through depth becomes blind (red turns
/// not-red on the SAME face id), and undo makes it red again.
#[test]
fn a_thickness_change_of_the_same_face_is_never_stale() {
    let c = &classes()[0];
    let bottom_pull = |s: &mut Scene, o: u64, _f: u64| {
        let bottom = wasm_face_matching(s, o, kernel::Vec3::new(0.0, 0.0, -1.0));
        s.push_pull(o, bottom, 0.5).unwrap();
    };
    let (before, after) = assert_after_edit("c1 thicker", &|| class_scene(c), &bottom_pull);
    assert!(
        before != after,
        "a thicker box changes some verdict of the drag"
    );
    let (b2, a2) = assert_after_edit("c1 thicker+undo", &|| class_scene(c), &|s, o, f| {
        bottom_pull(s, o, f);
        s.scene_undo().unwrap();
    });
    assert_eq!(a2, b2, "undo of the thickening restores every verdict");
}

/// Asks every depth of the drag once, in order.
fn ask_drag(scene: &Scene, obj: u64, face: u64) -> Vec<Answer> {
    DRAG.iter().map(|&d| answer(scene, obj, face, d)).collect()
}

/// An edit that keeps the object and face ids, with the memory filled AFTER
/// the edit and BEFORE the undo (or redo): only the object's stamp tells the
/// remembered scans from the fresh ones.
#[test]
fn undo_and_redo_of_a_same_id_edit_with_the_memory_filled_between_are_never_stale() {
    let c = &classes()[0];
    let bottom_pull = |s: &mut Scene, o: u64| {
        let bottom = wasm_face_matching(s, o, kernel::Vec3::new(0.0, 0.0, -1.0));
        s.push_pull(o, bottom, 0.5).unwrap();
    };
    // The untouched scene's answers, and the thickened scene's.
    let (plain, o, f) = class_scene(c);
    let thin = ask_drag(&plain, o, f);
    let (mut thick_twin, to, tf) = class_scene(c);
    bottom_pull(&mut thick_twin, to);
    let thick = ask_drag(&thick_twin, to, tf);
    assert!(thin != thick, "the thickening changes some verdict");

    // Edit, ask (memory holds the thick state), undo, ask.
    let (mut s, o, f) = class_scene(c);
    bottom_pull(&mut s, o);
    assert_eq!(ask_drag(&s, o, f), thick, "after the edit");
    s.scene_undo().unwrap();
    assert_eq!(ask_drag(&s, o, f), thin, "after the undo: stale scans");
    // Redo, ask (memory holds the thin state again), redo is the edit again.
    s.scene_redo().unwrap();
    assert_eq!(ask_drag(&s, o, f), thick, "after the redo: stale scans");
    s.scene_undo().unwrap();
    assert_eq!(ask_drag(&s, o, f), thin, "after a second undo");
}

/// An edit in ANOTHER object, then the same face asked again.
#[test]
fn an_edit_in_another_object_leaves_the_answers_alone() {
    for build in [&(|| sliver_scene(true)) as &dyn Fn() -> Built, &|| {
        class_scene(&classes()[0])
    }] {
        let (before, after) = assert_after_edit("other object", build, &|s, _, _| {
            let (sk, region) = ground_unit_square_at(s, 10.0, 10.0);
            let other = s.extrude_region(sk, region, 1.0).unwrap();
            let top = wasm_face_matching(s, other, kernel::Vec3::new(0.0, 0.0, 1.0));
            s.push_pull(other, top, 0.5).unwrap();
        });
        assert_eq!(
            before, after,
            "an edit elsewhere changed this face's verdicts"
        );
    }
}

// ------------------------------------------------------ faces and objects

/// Every face of one object, interleaved along one drag (the sliver scene's
/// blocked face first, then the rest in id order), each verdict equal to a
/// fresh twin's: pins that the memory is keyed by face.
#[test]
fn several_faces_of_one_object_asked_in_turn_each_equal_a_fresh_twin() {
    let faces_of = |s: &Scene, holed: u64, face_b: u64| -> Vec<u64> {
        let o = s.doc.object(object_id(holed)).unwrap();
        let mut v = vec![face_b];
        v.extend(
            o.faces()
                .iter()
                .map(|(f, _)| f.data().as_ffi())
                .filter(|&f| f != face_b),
        );
        v
    };
    let (primed, obj, face_b) = sliver_scene(true);
    let faces = faces_of(&primed, obj, face_b);
    assert!(faces.len() > 6, "{} faces", faces.len());
    let depths: Vec<f64> = long_drag().into_iter().step_by(5).collect();
    let mut seqs: Vec<Vec<Answer>> = vec![vec![]; faces.len()];
    for d in depths {
        for (i, &f) in faces.iter().enumerate() {
            let got = answer(&primed, obj, f, d);
            let (twin, tobj, tface_b) = sliver_scene(true);
            let tfaces = faces_of(&twin, tobj, tface_b);
            assert_eq!(faces, tfaces, "the twin's face ids differ");
            assert_eq!(
                got,
                answer(&twin, tobj, f, d),
                "face #{i}: d={d}: differs from a fresh twin after the other faces were asked"
            );
            seqs[i].push(got);
        }
    }
    // Pin the scene: the sliver face blocks and some face does not at the
    // same depth, and the faces do not all answer alike.
    assert!(seqs[0].iter().any(|a| a.0), "the sliver face blocks");
    assert!(
        (0..seqs[0].len()).any(|k| seqs[0][k].0 && seqs.iter().any(|q| !q[k].0)),
        "a blocked face and a not-blocked face at one depth"
    );
    assert!(
        seqs.iter().any(|q| *q != seqs[0]),
        "the faces answer differently somewhere"
    );
}

/// Two objects of one document asked alternately along one drag (the memory
/// holds one at a time), each equal to its fresh twin.
#[test]
fn two_objects_asked_in_turn_each_equal_a_fresh_twin() {
    let build = || -> (Scene, u64, u64, u64, u64) {
        let (mut s, holed, face_b) = sliver_scene(true);
        let (sk, region) = ground_unit_square_at(&mut s, 10.0, 10.0);
        let other = s.extrude_region(sk, region, 1.0).unwrap();
        let top = wasm_face_matching(&s, other, kernel::Vec3::new(0.0, 0.0, 1.0));
        (s, holed, face_b, other, top)
    };
    let (primed, holed, face_b, other, top) = build();
    let mut blocked = false;
    for d in long_drag() {
        for (o, f) in [(holed, face_b), (other, top)] {
            let got = answer(&primed, o, f, d);
            let (twin, th, tfb, tother, ttop) = build();
            assert_eq!((holed, face_b, other, top), (th, tfb, tother, ttop));
            assert_eq!(got, answer(&twin, o, f, d), "object {o}: d={d}");
            blocked |= got.0;
        }
    }
    assert!(blocked, "the sliver object blocks somewhere");
}

// ------------------------------------------------------------------- perf

fn pocket(
    pts: &mut Vec<Point3>,
    faces: &mut Vec<Vec<usize>>,
    holes: &mut Vec<Vec<usize>>,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
) {
    let b = pts.len();
    pts.push(Point3::new(x0, y0, 0.0));
    pts.push(Point3::new(x1, y0, 0.0));
    pts.push(Point3::new(x1, y1, 0.0));
    pts.push(Point3::new(x0, y1, 0.0));
    pts.push(Point3::new(x0, y0, 0.5));
    pts.push(Point3::new(x1, y0, 0.5));
    pts.push(Point3::new(x1, y1, 0.5));
    pts.push(Point3::new(x0, y1, 0.5));
    faces.push(vec![b + 4, b + 7, b + 6, b + 5]);
    for k in 0..4usize {
        faces.push(vec![b + k, b + 4 + k, b + 4 + (k + 1) % 4, b + (k + 1) % 4]);
    }
    holes.push(vec![b, b + 1, b + 2, b + 3]);
}

/// About 10,000 faces: a 50 x 50 x 1 plate with 2026 blind pockets cut from
/// the bottom, one planar top face; a square drawn on the top clear of every
/// wall line. Returns the scene, the object and the square's face.
fn ten_thousand_face_scene() -> Built {
    use kernel::{Document, ImportNode, ImportScene, MeshRecipe};
    let size = 50.0;
    let mut pts = vec![
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(size, 0.0, 0.0),
        Point3::new(size, size, 0.0),
        Point3::new(0.0, size, 0.0),
        Point3::new(0.0, 0.0, 1.0),
        Point3::new(size, 0.0, 1.0),
        Point3::new(size, size, 1.0),
        Point3::new(0.0, size, 1.0),
    ];
    let mut faces: Vec<Vec<usize>> = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ];
    let mut holes: Vec<Vec<usize>> = vec![];
    // The sliver scene's pocket, in the corner.
    pocket(&mut pts, &mut faces, &mut holes, 0.5, 0.8, 0.9, 1.2);
    for i in 0..45 {
        for j in 0..45 {
            let (x, y) = (3.0 + i as f64, 3.0 + j as f64);
            pocket(
                &mut pts,
                &mut faces,
                &mut holes,
                x + 0.2,
                y + 0.2,
                x + 0.6,
                y + 0.6,
            );
        }
    }
    let count = faces.len();
    let mut face_holes = vec![vec![]; count];
    face_holes[0] = holes;
    let mesh = MeshRecipe {
        name: "big".into(),
        positions: pts,
        faces,
        face_materials: vec![kernel::serialize::NO_MATERIAL; count],
        face_uv_frames: vec![None; count],
        face_holes,
        base_material: kernel::serialize::NO_MATERIAL,
        tags: vec![],
        extra: Default::default(),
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
        extra: Default::default(),
        geo: None,
    };
    let mut doc = Document::new();
    doc.ingest(scene, vec![]).expect("ingest");
    let id = doc.visible_object_ids()[0];
    let top = doc
        .object(id)
        .unwrap()
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.9)
        .map(|(k, f)| (k, f.plane))
        .unwrap();
    let sq = [(1.2, 0.2), (1.6, 0.2), (1.6, 0.6), (1.2, 0.6)];
    let p: Vec<Point3> = sq.iter().map(|&(x, y)| Point3::new(x, y, 1.0)).collect();
    doc.draft(top.1, None, &[id], "Draw", |w| {
        for k in 0..4 {
            w.add_segment(p[k], p[(k + 1) % 4])?;
        }
        Ok(())
    })
    .expect("draw");
    let obj = doc.object(id).unwrap();
    let c = Point3::new(1.4, 0.4, 1.0);
    let f = obj
        .faces()
        .iter()
        .find(|(f, fc)| fc.plane.normal().z > 0.9 && obj.face_contains_point(*f, c))
        .map(|(f, _)| f)
        .expect("square face");
    let mut scene = Scene::new();
    scene.doc = doc;
    (scene, id.data().as_ffi(), f.data().as_ffi())
}

/// A drag at 10,000 faces: after one verdict at a blind depth, verdicts at
/// other blind depths of the same face and sign are cheap (median under
/// 1 ms; uncached it is about 3.5 ms in release). Run once, in release:
/// `cargo test -p wasm-api --release --lib -- --ignored a_drag_at_ten_thousand`.
#[test]
#[ignore = "timing: release build only"]
fn a_drag_at_ten_thousand_faces_is_cheap_after_the_first_verdict() {
    let (scene, obj, face) = ten_thousand_face_scene();
    let faces = scene.doc.object(object_id(obj)).unwrap().faces().len();
    assert!(faces > 10_000, "{faces} faces");
    let warm = answer(&scene, obj, face, -0.6);
    assert!(!warm.0, "the warm-up verdict is not blocked");
    let depths = [
        -0.55, -0.65, -0.7, -0.75, -0.8, -0.85, -0.9, -0.95, -0.62, -0.78,
    ];
    let mut ms = Vec::new();
    for i in 0..200 {
        let d = depths[i % depths.len()];
        let t = std::time::Instant::now(); // wasm-guard: test-only timing
        let a = answer(&scene, obj, face, d);
        ms.push(t.elapsed().as_secs_f64() * 1e3); // wasm-guard: test-only timing
        assert!(!a.0, "d={d} is blind and clear of every wall line");
    }
    ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = ms[ms.len() / 2];
    println!(
        "median {median:.4} ms, p95 {:.4} ms",
        ms[ms.len() * 95 / 100]
    );
    assert!(
        median < 1.0,
        "median {median:.3} ms per verdict at {faces} faces (limit 1 ms)"
    );
}

/// The sliver scene with a top edge rounded: the push is judged on the
/// solid without the round, so the verdict blocks wherever that solid's
/// sliver refuses the click, also where the rounded solid itself reads as
/// pushed through.
#[test]
fn a_sliver_beside_a_round_is_blocked_where_the_click_refuses() {
    let build = || {
        let (mut scene, obj, face) = sliver_scene(false);
        let e = round_edge(
            &scene,
            obj,
            Point3::new(1.0, 0.0, 1.0),
            Point3::new(1.0, 1.0, 1.0),
        );
        let spec = format!(
            r#"{{"edges":["{e}"],"profile":{{"kind":"round","radius":0.5,"segments":4}}}}"#
        );
        scene.blend_edges(obj, &spec).expect("the round");
        (scene, obj, face)
    };
    let d = -0.999_995;
    let (mut scene, obj, face) = build();
    let v = scene.push_pull_verdict(obj, face, d).unwrap();
    let did = pp_world(&mut scene, obj, face, d).err();
    assert_eq!(
        did.as_deref().map(code_of),
        Some("NonManifoldResult"),
        "the click: {did:?}"
    );
    assert_eq!(v.code().as_deref(), Some("NonManifoldResult"));
}
