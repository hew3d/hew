//! A size refusal never names a limit of zero. Whatever is asked of a blend,
//! [`Object::blend_edges`], [`Object::max_blend_size`] and both of a
//! document's previews either name a size above zero or name the cause.
//!
//! The model is a 20 mm square boss, 5 mm tall, on a 60 mm plate 4 mm thick,
//! built as two drawn boxes or as two lofts. A round on one of its base edges
//! fits up to just under the wall's height; its preview shows the flat ear it
//! leaves on the next wall at a size that fits, and the largest size that
//! does where the asked one is too large.
//!
//! Lengths are meters.

use crate::common;

use common::curves::*;
use kernel::{
    BlendError, BlendProfile, BlendSpec, BooleanOp, CornerStyle, Document, DocumentError, EdgeId,
    Object, ObjectId, Plane, Point3, Vec3, WatertightState,
};

const MM: f64 = 1e-3;

fn mm(x: f64, y: f64, z: f64) -> Point3 {
    p3(x * MM, y * MM, z * MM)
}

fn zdir() -> Vec3 {
    Vec3::new(0.0, 0.0, 1.0)
}

fn round(edges: Vec<EdgeId>, radius: f64) -> BlendSpec {
    BlendSpec {
        pick: None,
        edges,
        profile: BlendProfile::Round {
            radius,
            segments: 6,
        },
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

fn chamfer(edges: Vec<EdgeId>, d: f64) -> BlendSpec {
    BlendSpec {
        profile: BlendProfile::Chamfer {
            setback_a: d,
            setback_b: d,
        },
        ..round(edges, d)
    }
}

fn ogee(edges: Vec<EdgeId>, width: f64) -> BlendSpec {
    let shape = kernel::bundled_profiles()
        .iter()
        .find(|b| b.0 == "builtin:ogee")
        .expect("a bundled profile")
        .2;
    BlendSpec {
        profile: BlendProfile::Custom {
            shape: shape(),
            width,
            arc_segments: 4,
        },
        ..round(edges, width)
    }
}

// ------------------------------------------------------------ documents

fn draw_square(doc: &mut Document, half: f64, z: f64) -> kernel::SketchId {
    let s = doc.add_sketch(Plane::from_point_normal(mm(0.0, 0.0, z), zdir()).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let c = [(-half, -half), (half, -half), (half, half), (-half, half)];
        for i in 0..4 {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            sk.add_segment(mm(a.0, a.1, z), mm(b.0, b.1, z)).unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    s
}

fn draw_box(doc: &mut Document, half: f64, z: f64, h: f64) -> ObjectId {
    let s = draw_square(doc, half, z);
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, h * MM).unwrap().0
}

/// A loft between two drawn squares, `(half width, height)` in mm.
fn draw_loft(doc: &mut Document, rings: [(f64, f64); 2]) -> ObjectId {
    let mut sources = Vec::new();
    for (half, z) in rings {
        let s = draw_square(doc, half, z);
        let region = doc.extrudable_regions(s).unwrap()[0];
        sources.push(kernel::document::LoftSource::Region { sketch: s, region });
    }
    doc.loft(&sources, &[], &[], None).unwrap().0
}

fn drawn_boss() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let plate = draw_box(&mut doc, 30.0, 0.0, 4.0);
    let boss = draw_box(&mut doc, 10.0, 2.0, 7.0);
    let o = doc.boolean(BooleanOp::Union, plate, boss).unwrap().0;
    (doc, o)
}

/// The lofted boss, its top ring `k` times its ring on the plate's top.
fn lofted_boss(k: f64) -> (Document, ObjectId) {
    let mut doc = Document::new();
    let foot = 1.0 + (1.0 - k) * 2.0 / 5.0;
    let plate = draw_loft(&mut doc, [(30.0, 0.0), (30.0, 4.0)]);
    let boss = draw_loft(&mut doc, [(10.0 * foot, 2.0), (10.0 * k, 9.0)]);
    let o = doc.boolean(BooleanOp::Union, plate, boss).unwrap().0;
    (doc, o)
}

/// The boss moved to 2 mm from the plate's edge toward -y.
fn boss_near_the_edge() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let plate = draw_box(&mut doc, 30.0, 0.0, 4.0);
    let s = doc.add_sketch(Plane::from_point_normal(mm(0.0, 0.0, 2.0), zdir()).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let c = [(-10.0, -28.0), (10.0, -28.0), (10.0, -8.0), (-10.0, -8.0)];
        for i in 0..4 {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            sk.add_segment(mm(a.0, a.1, 2.0), mm(b.0, b.1, 2.0))
                .unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    let boss = doc.extrude_region(s, r, 7.0 * MM).unwrap().0;
    let o = doc.boolean(BooleanOp::Union, plate, boss).unwrap().0;
    (doc, o)
}

/// The boss with a 0.3 mm pin hole through the plate at (10.2, -11) mm,
/// where a 1 mm round's plate rail ends.
fn boss_with_a_hole_at_the_rail_end() -> (Document, ObjectId) {
    let (mut doc, o) = drawn_boss();
    let at = mm(10.2, -11.0, -1.0);
    let s = doc.add_sketch(Plane::from_point_normal(at, zdir()).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    add_circle(doc.sketch_mut(s).unwrap(), at, zdir(), 0.3 * MM, 24);
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    let pin = doc.extrude_region(s, r, 6.0 * MM).unwrap().0;
    let o = doc.boolean(BooleanOp::Subtract, o, pin).unwrap().0;
    (doc, o)
}

/// The base edge of wall `k` of the boss: 0 toward -y, then +x, +y, -x.
fn base_edge(obj: &Object, k: usize) -> EdgeId {
    let c = [(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)];
    let (a, b) = (c[k % 4], c[(k + 1) % 4]);
    edge_between(obj, mm(a.0, a.1, 4.0), mm(b.0, b.1, 4.0))
}

fn base_edges(obj: &Object) -> Vec<EdgeId> {
    (0..4).map(|k| base_edge(obj, k)).collect()
}

// ------------------------------------------------------------ the check

/// What is wrong with a refusal that names a limit, if anything.
fn zero_limit(e: &BlendError) -> Option<String> {
    match *e {
        BlendError::RadiusTooLarge { max, .. } if max <= 0.0 => Some(format!("{e:?}")),
        BlendError::ProfileTooWide { available, .. } if available <= 0.0 => Some(format!("{e:?}")),
        _ => None,
    }
}

/// Everything wrong with the four public answers to `spec` on `o`.
fn zero_limits(doc: &Document, o: ObjectId, spec: &BlendSpec, what: &str) -> Vec<String> {
    let obj = doc.object(o).unwrap();
    let mut out = Vec::new();
    if let Err(e) = obj.blend_edges(spec)
        && let Some(z) = zero_limit(&e)
    {
        out.push(format!("{what}: blend_edges: {z}"));
    }
    match obj.max_blend_size(spec) {
        Ok(l) if l.max <= 0.0 => out.push(format!("{what}: max_blend_size: {l:?}")),
        Ok(_) => {}
        Err(e) => out.extend(zero_limit(&e).map(|z| format!("{what}: max_blend_size: {z}"))),
    }
    for (name, preview) in [
        ("blend_preview", doc.blend_preview(o, spec)),
        ("blend_preview_typed", doc.blend_preview_typed(o, spec)),
    ] {
        match preview {
            Ok(p) => {
                if let Some(l) = p.clamped
                    && (l.max <= 0.0 || p.applied.size().is_some_and(|s| s <= 0.0))
                {
                    out.push(format!("{what}: {name}: clamped to {l:?}"));
                }
            }
            Err(DocumentError::Blend(e)) => {
                out.extend(zero_limit(&e).map(|z| format!("{what}: {name}: {z}")))
            }
            Err(e) => panic!("{what}: {name}: {e:?}"),
        }
    }
    out
}

fn assert_none(problems: Vec<String>) {
    assert!(
        problems.is_empty(),
        "{} answers name a limit of zero:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

// ------------------------------------------------- the single base edge

fn bosses() -> Vec<(&'static str, Document, ObjectId)> {
    let (a, ao) = drawn_boss();
    let (b, bo) = lofted_boss(1.0);
    let (c, co) = lofted_boss(0.85);
    vec![("drawn", a, ao), ("lofted", b, bo), ("leaning", c, co)]
}

/// Sizes a base edge's round can take, and sizes far over anything the 5 mm
/// wall can hold.
const SIZES: [f64; 6] = [0.2 * MM, 0.5 * MM, 1.0 * MM, 3.0 * MM, 6.0 * MM, 50.0 * MM];

#[test]
fn a_single_base_edge_never_answers_with_a_limit_of_zero() {
    let mut problems = Vec::new();
    for (build, doc, o) in &bosses() {
        let obj = doc.object(*o).unwrap();
        for r in SIZES {
            let edge = base_edge(obj, 0);
            for (kind, spec) in [
                ("round", round(vec![edge], r)),
                ("chamfer", chamfer(vec![edge], r)),
                ("ogee", ogee(vec![edge], r)),
            ] {
                problems.extend(zero_limits(doc, *o, &spec, &format!("{build} {kind} {r}")));
            }
        }
    }
    assert_none(problems);
}

/// Where a base edge's round does not build, the refusal has a size above
/// zero or a cause: never the kernel's own "invalid topology" channel, which
/// names neither.
#[test]
fn a_refused_single_base_edge_names_a_size_or_a_cause() {
    let mut problems = Vec::new();
    for (build, doc, o) in &bosses() {
        let obj = doc.object(*o).unwrap();
        for r in SIZES {
            if let Err(e) = obj.blend_edges(&round(vec![base_edge(obj, 0)], r)) {
                if e == BlendError::BlendDegenerate {
                    problems.push(format!("{build} {r}: {e:?}"));
                }
                problems.extend(zero_limit(&e).map(|z| format!("{build} {r}: {z}")));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// A size barely above the merge tolerance, where the floor of the limit
/// search and every size under the asked one are too small to be sizes.
#[test]
fn a_size_barely_above_the_merge_tolerance_never_answers_with_zero() {
    let mut problems = Vec::new();
    let (doc, o) = drawn_boss();
    let obj = doc.object(o).unwrap();
    for r in [2e-9, 1e-8] {
        let spec = round(vec![base_edge(obj, 0)], r);
        problems.extend(zero_limits(&doc, o, &spec, &format!("base edge {r}")));
    }
    assert_none(problems);
}

// ---------------------------------------------------- the rest of the boss

#[test]
fn two_adjacent_base_edges_never_answer_with_a_limit_of_zero() {
    let mut problems = Vec::new();
    for (build, doc, o) in &bosses() {
        let obj = doc.object(*o).unwrap();
        for r in [0.5 * MM, 1.0 * MM, 6.0 * MM] {
            let spec = round(vec![base_edge(obj, 0), base_edge(obj, 1)], r);
            problems.extend(zero_limits(doc, *o, &spec, &format!("{build} {r}")));
        }
    }
    assert_none(problems);
}

/// The four base edges rounded one after another, each picked as a click
/// picks it, as far as they build.
#[test]
fn base_edges_rounded_one_after_another_never_answer_with_a_limit_of_zero() {
    let mut problems = Vec::new();
    for r in [0.5 * MM, 1.0 * MM] {
        let (mut doc, o) = drawn_boss();
        let picks: Vec<(Point3, Point3)> = {
            let obj = doc.object(o).unwrap();
            base_edges(obj)
                .into_iter()
                .map(|e| obj.edge_endpoints(e).unwrap())
                .collect()
        };
        for (k, &(p, q)) in picks.iter().enumerate() {
            let obj = doc.object(o).unwrap();
            // The middle of the base edge, which earlier rounds shorten.
            let mid = p + (q - p) * 0.5;
            let Some(edge) = obj.sharp_edges().into_iter().find(|&e| {
                let (a, b) = obj.edge_endpoints(e).unwrap();
                let (d, ab) = (mid - a, b - a);
                let t = d.dot(ab) / ab.dot(ab);
                (0.0..=1.0).contains(&t) && (d - ab * t).length() < 1e-9
            }) else {
                problems.push(format!("{r}: base edge {} is gone", k + 1));
                break;
            };
            let spec = round(obj.picked_edge(edge, true), r);
            problems.extend(zero_limits(
                &doc,
                o,
                &spec,
                &format!("{r}: base edge {}", k + 1),
            ));
            if doc.blend_edges(o, &spec).is_err() {
                break;
            }
        }
    }
    assert_none(problems);
}

/// A vertical edge of the boss, from its top corner down to the plate.
#[test]
fn a_vertical_boss_edge_never_answers_with_a_limit_of_zero() {
    let mut problems = Vec::new();
    for (build, doc, o) in &bosses()[..2] {
        let obj = doc.object(*o).unwrap();
        let edge = edge_between(obj, mm(10.0, -10.0, 4.0), mm(10.0, -10.0, 9.0));
        for r in [0.5 * MM, 1.0 * MM, 30.0 * MM] {
            let spec = round(vec![edge], r);
            problems.extend(zero_limits(doc, *o, &spec, &format!("{build} {r}")));
        }
    }
    assert_none(problems);
}

/// All four base edges of a leaning boss in one command: its corners fold,
/// so it refuses at every size, and the refusal names the corner. Never a
/// limit of zero, never the invalid-topology channel.
#[test]
fn a_leaning_bosss_whole_base_names_its_cause_at_every_size() {
    let (doc, o) = lofted_boss(0.85);
    let obj = doc.object(o).unwrap();
    let mut problems = Vec::new();
    for r in [0.5 * MM, 1.0 * MM, 7.2 * MM, 50.0 * MM] {
        let spec = round(base_edges(obj), r);
        problems.extend(zero_limits(&doc, o, &spec, &format!("leaning loop {r}")));
        if let Err(BlendError::BlendDegenerate) = obj.blend_edges(&spec) {
            problems.push(format!("leaning loop {r}: BlendDegenerate"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// A boss 2 mm from its plate's edge, and a boss with a pin hole through the
/// plate where a 1 mm round's plate rail ends: rounds too large for either
/// refuse whatever else changes.
#[test]
fn a_cramped_plate_never_answers_with_a_limit_of_zero() {
    let mut problems = Vec::new();

    for (what, (doc, o), y, sizes) in [
        (
            "near the edge",
            boss_near_the_edge(),
            -28.0,
            [2.5 * MM, 6.0 * MM],
        ),
        (
            "hole at the rail end",
            boss_with_a_hole_at_the_rail_end(),
            -10.0,
            [1.0 * MM, 2.0 * MM],
        ),
    ] {
        assert_eq!(
            doc.object(o).unwrap().watertight(),
            WatertightState::Watertight,
            "{what}"
        );
        let obj = doc.object(o).unwrap();
        let edge = edge_between(obj, mm(-10.0, y, 4.0), mm(10.0, y, 4.0));
        for r in sizes {
            let spec = round(vec![edge], r);
            problems.extend(zero_limits(&doc, o, &spec, &format!("{what} {r}")));
        }
    }
    assert_none(problems);
}

// ------------------------------------------------ the single edge's preview

type Preview = Result<kernel::document::BlendPreview, DocumentError>;

fn both_previews(doc: &Document, o: ObjectId, spec: &BlendSpec) -> [(&'static str, Preview); 2] {
    [
        ("quick", doc.blend_preview(o, spec)),
        ("typed", doc.blend_preview_typed(o, spec)),
    ]
}

fn has_vertex(obj: &Object, p: Point3) -> bool {
    obj.vertices()
        .values()
        .any(|v| v.position.approx_eq(p, 1e-7))
}

/// The faces of `obj` in the plane x = `x` (either way round) that hold `p`
/// as a corner.
fn walls_holding(obj: &Object, x: f64, p: Point3) -> usize {
    obj.faces()
        .values()
        .filter(|f| {
            f.blend.is_none()
                && f.plane.normal().x.abs() > 1.0 - 1e-9
                && obj
                    .loop_positions(f.outer_loop)
                    .all(|q| (q.x - x).abs() < 1e-9)
                && obj
                    .loop_positions(f.outer_loop)
                    .any(|q| q.approx_eq(p, 1e-7))
        })
        .count()
}

/// The upright boss's base edge toward -y, rounded at `r`: both next walls
/// carry the ear out to where the plate rail ends, and the two corners are
/// gone.
fn assert_ears(after: &Object, r: f64, what: &str) {
    after.validate().unwrap_or_else(|e| panic!("{what}: {e:?}"));
    assert_eq!(after.watertight(), WatertightState::Watertight, "{what}");
    for x in [-10.0, 10.0] {
        let rail_end = p3(x * MM, -10.0 * MM - r, 4.0 * MM);
        assert!(
            walls_holding(after, x * MM, rail_end) == 1,
            "{what}: no ear on the wall at x = {x} mm"
        );
        assert!(
            !has_vertex(after, mm(x, -10.0, 4.0)),
            "{what}: the corner at x = {x} mm is still there"
        );
    }
}

#[test]
fn both_previews_of_a_single_base_edge_show_the_ear_where_it_fits() {
    for (build, doc, o) in &bosses()[..2] {
        let obj = doc.object(*o).unwrap();
        let before = obj.volume().unwrap();
        for r in [0.2 * MM, 0.5 * MM, 1.0 * MM, 3.0 * MM] {
            let spec = round(vec![base_edge(obj, 0)], r);
            let committed = obj
                .blend_edges(&spec)
                .unwrap_or_else(|e| panic!("{build} {r}: the commit refused: {e:?}"))
                .0
                .volume()
                .unwrap();
            for (kind, got) in both_previews(doc, *o, &spec) {
                let what = format!("{build} {kind} {r}");
                let p = got.unwrap_or_else(|e| panic!("{what}: {e:?}"));
                assert!(p.clamped.is_none(), "{what}: {:?}", p.clamped);
                assert_eq!(p.applied.size(), Some(r), "{what}");
                assert_ears(&p.after, r, &what);
                let v = p.after.volume().unwrap();
                assert!(v > before, "{what}: nothing added");
                assert!(
                    (v - committed).abs() < 1e-15,
                    "{what}: {v} against the commit's {committed}"
                );
            }
        }
    }
}

#[test]
fn both_previews_of_a_single_base_edge_stop_above_zero_where_it_does_not_fit() {
    for (build, doc, o) in &bosses()[..2] {
        let obj = doc.object(*o).unwrap();
        for r in [6.0 * MM, 50.0 * MM] {
            let spec = round(vec![base_edge(obj, 0)], r);
            // The wall stands 5 mm above the plate.
            let fits = |max: f64| max > 4.9 * MM && max <= 5.0 * MM + 1e-9;
            match obj.blend_edges(&spec) {
                Err(BlendError::RadiusTooLarge { max, .. }) => {
                    assert!(fits(max), "{build} {r}: max {} mm", max / MM)
                }
                other => panic!("{build} {r}: {:?}", other.map(|_| ())),
            }
            for (kind, got) in both_previews(doc, *o, &spec) {
                let what = format!("{build} {kind} {r}");
                let p = got.unwrap_or_else(|e| panic!("{what}: {e:?}"));
                let l = p.clamped.unwrap_or_else(|| panic!("{what}: not clamped"));
                assert!(fits(l.max), "{what}: max {} mm", l.max / MM);
                let size = p.applied.size().unwrap();
                assert!((size - l.max).abs() < 1e-12, "{what}: applied {size}");
                assert_ears(&p.after, size, &what);
            }
        }
    }
}

#[test]
fn both_previews_of_a_leaning_bosss_single_base_edge_build_or_stop_above_zero() {
    let (doc, o) = lofted_boss(0.85);
    let obj = doc.object(o).unwrap();
    let before = obj.volume().unwrap();
    for r in [1.0 * MM, 50.0 * MM] {
        let spec = round(vec![base_edge(obj, 0)], r);
        for (kind, got) in both_previews(&doc, o, &spec) {
            let what = format!("leaning {kind} {r}");
            let p = got.unwrap_or_else(|e| panic!("{what}: {e:?}"));
            let size = p.applied.size().unwrap();
            assert_eq!(
                p.clamped.is_some(),
                r > 10.0 * MM,
                "{what}: {:?}",
                p.clamped
            );
            assert!(size > 0.5 * MM, "{what}: applied {size}");
            assert!(p.after.volume().unwrap() > before, "{what}: nothing added");
        }
    }
}
