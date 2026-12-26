//! Executable specs for a chamfer with two different setbacks, one of them
//! wider than the wall it could run down: which numbering the solid has
//! decides neither the solid built nor whether one is built.
//!
//! The solid is a 100 x 60 mm prism, 5 or 3 mm high, with 10 mm rounded
//! corners of four facets each, and the blend is on the whole top loop. The
//! wide setback fits only on the top face.

use crate::blend_history_intact_specs::{MM, chamfer, edge_through, mm, round, same, volume};
use crate::common;
use common::curves::*;
use kernel::{
    BlendError, BlendProfile, BlendSpec, CornerStyle, Document, DocumentError, EdgeId, Object,
    ObjectId, PickCandidate, Plane, Point3, Vec3, tol, trig,
};
use std::f64::consts::{FRAC_PI_2, PI};

/// The 100 x 60 mm prism, `h` mm high, with 10 mm rounded corners of four
/// facets each.
fn rounded_prism(h: f64) -> (Document, ObjectId) {
    let (hx, hy, r) = (50.0 * MM, 30.0 * MM, 10.0 * MM);
    let corners = [
        (hx - r, hy - r, 0.0),
        (-hx + r, hy - r, FRAC_PI_2),
        (-hx + r, -hy + r, PI),
        (hx - r, -hy + r, 3.0 * FRAC_PI_2),
    ];
    let mut doc = Document::new();
    let plane =
        Plane::from_point_normal(mm(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).expect("unit normal");
    let s = doc.add_sketch(plane);
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let at = |(cx, cy, a): (f64, f64, f64)| {
            Point3::new(cx + r * trig::cos(a), cy + r * trig::sin(a), 0.0)
        };
        for (i, &(cx, cy, a0)) in corners.iter().enumerate() {
            add_arc(sk, Point3::new(cx, cy, 0.0), r, a0, FRAC_PI_2, 4);
            let (nx, ny, na) = corners[(i + 1) % 4];
            sk.add_segment(at((cx, cy, a0 + FRAC_PI_2)), at((nx, ny, na)))
                .unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let region = doc.extrudable_regions(s).unwrap()[0];
    let o = doc.extrude_region(s, region, h * MM).unwrap().0;
    (doc, o)
}

fn top(obj: &Object, h: f64) -> Vec<EdgeId> {
    obj.edges()
        .keys()
        .filter(|&e| {
            let (p, q) = obj.edge_endpoints(e).unwrap();
            (p.z - h * MM).abs() < 1e-9 && (q.z - h * MM).abs() < 1e-9
        })
        .collect()
}

/// The face a command names as side A.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Named {
    Nothing,
    Top,
    /// The straight wall at the front.
    Front,
    /// A facet of the rounded corner at the back right.
    Arc,
}

/// Numberings tried: the original (0) and these renumber seeds.
const SEEDS: std::ops::Range<u64> = 0..8;

/// Wall height, setback A, setback B (mm).
const WIDE_A: [(f64, f64, f64); 3] = [(5.0, 6.0, 1.0), (3.0, 4.0, 1.0), (3.0, 3.2, 2.0)];
const WIDE_B: [(f64, f64, f64); 3] = [(5.0, 1.0, 6.0), (3.0, 1.0, 4.0), (3.0, 2.0, 3.2)];

fn blended(
    (h, a, b): (f64, f64, f64),
    named: Named,
    seed: u64,
) -> Result<(Document, ObjectId), DocumentError> {
    let (mut doc, o) = rounded_prism(h);
    if seed > 0 {
        doc.renumber_object_for_test(o, seed);
    }
    let obj = doc.object(o).unwrap();
    let primary = obj
        .faces()
        .iter()
        .find(|(_, f)| {
            let n = f.plane.normal();
            match named {
                Named::Nothing => false,
                Named::Top => n.z > 0.9,
                Named::Front => n.y < -0.999,
                Named::Arc => n.x > 0.9 && n.x < 0.99 && n.y > 0.0,
            }
        })
        .map(|(f, _)| f);
    assert_eq!(primary.is_some(), named != Named::Nothing);
    let spec = BlendSpec {
        pick: None,
        edges: top(obj, h),
        profile: chamfer(a, b),
        primary,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    doc.blend_edges(o, &spec)?;
    Ok((doc, o))
}

type Blended = Result<(Document, ObjectId), DocumentError>;

/// The size limit a refusal names, for a refusal that names one.
fn limit(e: &DocumentError) -> Option<f64> {
    match e {
        DocumentError::Blend(BlendError::RadiusTooLarge { max, .. }) => Some(*max),
        DocumentError::Blend(BlendError::ProfileTooWide { available, .. }) => Some(*available),
        _ => None,
    }
}

/// Which refusal this is, whatever it carries.
fn kind(e: &DocumentError) -> std::mem::Discriminant<BlendError> {
    match e {
        DocumentError::Blend(b) => std::mem::discriminant(b),
        other => panic!("not a blend refusal: {other:?}"),
    }
}

fn shown(r: &Blended) -> String {
    match r {
        Ok((d, o)) => format!(
            "{} faces, {:.1} mm^3",
            d.object(*o).unwrap().faces().len(),
            volume(d, *o)
        ),
        Err(e) => format!("{e:?}"),
    }
}

/// Every numbering of `case` against `wanted`.
fn differing(case: (f64, f64, f64), named: Named, wanted: &Blended) -> Vec<String> {
    SEEDS
        .filter_map(|seed| {
            let got = blended(case, named, seed);
            let agree = match (&got, wanted) {
                (Ok((d, o)), Ok((wd, wo))) => same(d.object(*o).unwrap(), wd.object(*wo).unwrap()),
                // Two refusals are one answer only where they name one limit.
                (Err(e), Err(we)) => match (limit(e), limit(we)) {
                    (Some(a), Some(b)) => (a - b).abs() <= tol::MAKING,
                    (None, None) => kind(e) == kind(we),
                    _ => false,
                },
                _ => false,
            };
            (!agree).then(|| {
                format!(
                    "{case:?} {named:?} numbering {seed}: {}, expected {}",
                    shown(&got),
                    shown(wanted)
                )
            })
        })
        .collect()
}

/// Nothing named, the wide setback listed first: it lies on the top, the one
/// face it fits, as where the top is named.
#[test]
#[ignore = "the chain walk starts from each edge's stored side, so an uneven chamfer wider than its wall depends on numbering; the swept blend then runs round a hard edge (side_trace) and builds a solid that is not the chamfer"]
fn an_unnamed_wide_first_setback_lies_on_the_top_however_the_solid_is_numbered() {
    let mut failures = Vec::new();
    for case in WIDE_A {
        let wanted = blended(case, Named::Top, 0);
        assert!(wanted.is_ok(), "{case:?}: {}", shown(&wanted));
        failures.extend(differing(case, Named::Nothing, &wanted));
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

/// Nothing named, the wide setback listed second: the solid is the one with
/// the setbacks listed the other way round and the top named.
#[test]
#[ignore = "the chain walk starts from each edge's stored side, so an uneven chamfer wider than its wall depends on numbering; the swept blend then runs round a hard edge (side_trace) and builds a solid that is not the chamfer"]
fn an_unnamed_wide_second_setback_lies_on_the_top_however_the_solid_is_numbered() {
    let mut failures = Vec::new();
    for case in WIDE_B {
        let (h, a, b) = case;
        let wanted = blended((h, b, a), Named::Top, 0);
        assert!(wanted.is_ok(), "{case:?}: {}", shown(&wanted));
        failures.extend(differing(case, Named::Nothing, &wanted));
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

/// Every numbering of `case` that is not refused with the limit `max` mm.
fn not_refused_at(case: (f64, f64, f64), named: Named, max: f64) -> Vec<String> {
    SEEDS
        .filter_map(|seed| {
            let got = blended(case, named, seed);
            let agree = matches!(
                &got,
                Err(e) if limit(e).is_some_and(|l| (l - max * MM).abs() <= tol::MAKING)
            );
            (!agree).then(|| {
                format!(
                    "{case:?} {named:?} numbering {seed}: {}, expected a limit of {max:.3} mm",
                    shown(&got)
                )
            })
        })
        .collect()
}

/// A face named: every numbering gives the one right answer.
///
/// A wall named for the wide setback listed first is refused, the limit being
/// the wall's height. A wall named where it is listed second puts it on the
/// top, as naming the top with the setbacks the other way round does. The top
/// named for the first of those is one solid; named for the second it puts the
/// wide setback down the wall, which is refused where it reaches the wall's
/// height.
#[test]
#[ignore = "the chain walk starts from each edge's stored side, so an uneven chamfer wider than its wall depends on numbering; the swept blend then runs round a hard edge (side_trace) and builds a solid that is not the chamfer"]
fn a_named_face_gives_one_answer_however_the_solid_is_numbered() {
    let mut failures = Vec::new();
    for case in WIDE_A {
        let (h, _, _) = case;
        let top = blended(case, Named::Top, 0);
        assert!(top.is_ok(), "{case:?}: {}", shown(&top));
        failures.extend(differing(case, Named::Top, &top));
        for named in [Named::Front, Named::Arc] {
            failures.extend(not_refused_at(case, named, h));
        }
    }
    for case in WIDE_B {
        let (h, a, b) = case;
        failures.extend(not_refused_at(case, Named::Top, h * a / b));
        let wanted = blended((h, b, a), Named::Top, 0);
        assert!(wanted.is_ok(), "{case:?}: {}", shown(&wanted));
        for named in [Named::Front, Named::Arc] {
            failures.extend(differing(case, named, &wanted));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

/// A prism on the ground, `h` millimeters tall, over `pts`.
fn outline_prism(pts: &[(f64, f64)], h: f64) -> (Document, ObjectId) {
    let mut doc = Document::new();
    let plane =
        Plane::from_point_normal(mm(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).expect("unit normal");
    let s = doc.add_sketch(plane);
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            sk.add_segment(mm(a.0, a.1, 0.0), mm(b.0, b.1, 0.0))
                .unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    let o = doc.extrude_region(s, r, h * MM).unwrap().0;
    (doc, o)
}

/// A box 40 x 30 x 20 mm with a corner at the origin.
fn outline_box() -> (Document, ObjectId) {
    outline_prism(&[(0.0, 0.0), (40.0, 0.0), (40.0, 30.0), (0.0, 30.0)], 20.0)
}

/// The box with its first `n` uprights rounded 5 mm, the two front ones
/// first.
fn box_with_rounded_uprights(n: usize) -> (Document, ObjectId) {
    let (mut doc, o) = outline_box();
    for &(x, y) in [(0.0, 0.0), (40.0, 0.0), (40.0, 30.0), (0.0, 30.0)]
        .iter()
        .take(n)
    {
        let e = edge_through(doc.object(o).unwrap(), mm(x, y, 10.0));
        doc.blend_edges(o, &unnamed(vec![e], round(5.0)))
            .expect("an upright rounds");
    }
    (doc, o)
}

/// The click on the top front edge of the box with `rounded` uprights, the
/// loop that click can take (`edges` long), and that loop's candidate.
fn top_loop(rounded: usize, edges: usize) -> (Document, ObjectId, PickCandidate) {
    let (doc, o) = box_with_rounded_uprights(rounded);
    let obj = doc.object(o).unwrap();
    let clicked = edge_through(obj, mm(20.0, 0.0, 20.0));
    let whole = obj
        .pick_candidates(clicked, true, &unnamed(Vec::new(), chamfer(3.0, 9.0)))
        .into_iter()
        .find(|c| c.edges.len() == edges)
        .expect("the whole loop is offered");
    (doc, o, whole)
}

/// The vertices of the face on the ground.
fn ground_outline(obj: &Object) -> Vec<Point3> {
    let mut points: Vec<Point3> = obj
        .vertices()
        .values()
        .map(|v| v.position)
        .filter(|p| p.z.abs() < 1e-9)
        .collect();
    points.sort_by(|p, q| p.x.total_cmp(&q.x).then(p.y.total_cmp(&q.y)));
    points
}

/// The top loop of the box touches no edge of its bottom face, so whatever
/// size builds, a chamfer of 1:3 leaves the outline on the ground where it
/// was. Where the wide setback instead runs down a wall, past the 20 mm
/// height and on under the box, the outline shrinks: a watertight solid that
/// is not the chamfer asked for.
#[test]
#[ignore = "the chain walk starts from each edge's stored side, so an uneven chamfer wider than its wall depends on numbering; the swept blend then runs round a hard edge (side_trace) and builds a solid that is not the chamfer"]
fn a_loop_chamfer_past_two_rounded_uprights_never_moves_the_ground_outline() {
    let (doc, o, whole) = top_loop(2, 15);
    let obj = doc.object(o).unwrap();
    let before = ground_outline(obj);
    let mut built = 0;
    let mut moved = Vec::new();
    // 0.02 mm to 10 mm in steps of 0.02 mm; 6.8 mm is one of them.
    for step in 1..=500 {
        let a = f64::from(step) * 0.02;
        let spec = unnamed(whole.edges.clone(), chamfer(a, 3.0 * a));
        let Ok((after, _)) = obj.blend_edges(&spec) else {
            continue;
        };
        built += 1;
        let now = ground_outline(&after);
        let same = now.len() == before.len()
            && before
                .iter()
                .all(|p| now.iter().any(|q| (*p - *q).length() < tol::MAKING));
        let below = after
            .vertices()
            .values()
            .any(|v| v.position.z < -tol::MAKING);
        if !same || below {
            moved.push(format!("{a:.2}"));
        }
    }
    assert!(built > 0, "no size builds");
    assert!(
        moved.is_empty(),
        "the ground outline moves at these sizes (mm): {}",
        moved.join(" ")
    );
}

/// The blend on `edges` with side A named nowhere.
fn unnamed(edges: Vec<EdgeId>, profile: BlendProfile) -> BlendSpec {
    BlendSpec {
        pick: None,
        edges,
        profile,
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}
