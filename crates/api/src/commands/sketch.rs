//! Drawing commands: hew.sketch.* (docs/agents/HEW_API.md §7, §7 semantics
//! notes; the kernel-surface recipes are api-kernel-map.md §1.1/§1.2).
//!
//! Every drawing command resolves a plane spec (docs/agents/HEW_API.md §7) into
//! one of three targets: a fresh sketch (`{"ground": true}` /
//! `{origin, normal}`), an existing one (`{"sketch": id}`), or a solid's
//! face (`{"face": <locator>}`). The first two bracket their edits in
//! exactly one [`kernel::Document::begin_sketch_gesture`] /
//! `end_sketch_gesture` pair — the only way a sketch mutation becomes
//! undo-visible (api-kernel-map.md §1.1, gap 7) — and return
//! `{sketch, region_ids, …}`. A face target goes through the drafting
//! engine instead (`draft.rs`, [`kernel::Document::draft`]): the face's
//! plane is the drafting context, the shape is drawn into the arrangement
//! of everything on that plane, and each edge lands where it can be stored
//! (the solid's face structure, the solid's owned sketch, or a free
//! sketch) as one undo step. A loose line, an open path touching no edge,
//! and a shape overhanging the face edge are therefore all accepted. The
//! result is `{object_id, units}` plus transaction-scoped face tokens
//! (§5.2, §5.4) for the faces the draw produced — a solid's faces have no
//! public id of their own, so tokens are the only way a later command in
//! the same transaction can address what this one just cut. A face
//! resolving to a component-DEFINITION member drafts in the definition's
//! frame, so the edit lands on the shared definition and every instance
//! of the component picks it up at once.
//!
//! Coordinate frame (v1, deliberate, not a gap): a face locator (§5.2)
//! always names an OBJECT (`{object, at|ray}` or a `$face` token), never
//! an instance, so drawing on a definition member's face is always
//! addressed directly against that member — there is no "which
//! instance" for a locator to even carry. The points a caller supplies
//! are therefore always in the resolved object's own frame, full stop.
//! For a definition member that frame is the DEFINITION-local frame —
//! whatever frame the member's geometry is stored in, never remapped
//! through any instance's pose. For a definition minted in-session by
//! [`kernel::Document::make_component`] (or `place_text`) that frame
//! happens to equal the world frame at the moment of creation ("No
//! geometry moves") and never moves again; an IMPORTED definition keeps
//! whatever local frame it was authored in, which need not resemble any
//! world placement of its instances. Callers therefore address member
//! faces in the member's own stored coordinates (query the member's
//! geometry first when in doubt), not at an instance's world position.
//! Imprinting THROUGH a specific posed instance (mapping a world-space
//! gesture back into definition space via that instance's pose, the way
//! `split_face_inner_in_instance` and the UI's in-instance face tools
//! do) is simply not expressible at v1: it would need a locator shape
//! that names an instance, which does not exist yet. Adding one is
//! additive future work, not a behavior change here.
//!
//! `detached: true` (detached shapes §5) draws the shape as ONE new
//! detached sketch instead: on a face's plane (the face is left whole) or a
//! new plane, through [`kernel::Document::draft_detached_new`], taking part
//! in no arrangement; its result is the sketch shape `{sketch, region_ids,
//! …}` whatever the target. A sketch target refuses it: the sketch named is
//! the drawing being continued, and its own flag decides.
//!
//! There are no circle/rect/arc/polygon primitives in the kernel — every
//! shape is faceted here into a chain of `Sketch::add_segment` calls (or,
//! on a face, a `Vec<Point3>` path/loop), circles/arcs/polygons in
//! sketch mode additionally bracketed in a `begin_curve_with[_kind]` …
//! `end_curve` run so the facets carry their analytic ancestry
//! (api-kernel-map.md §1.2); on a face the same analytic claim travels
//! as `SplitFaceInner`'s `curve` field instead.

use super::draft::{self, Run};
use super::{CmdError, Ctx, Handler};
use crate::ids;
use crate::locate::{self, PlaneTarget};
use crate::refusal::Refusal;
use kernel::trig;
use kernel::{
    CurveGeom, EntityRef, Plane, Point3, SketchCurveId, SketchCurveKind, SketchId, SketchRegionId,
    Vec3,
};
use serde_json::Value;

/// This namespace's slice of the handler table.
pub(crate) fn handler(name: &str) -> Option<Handler> {
    Some(match name {
        "hew.sketch.draw_line" => |ctx, p| with_expect(ctx, p, draw_line),
        "hew.sketch.draw_rect" => |ctx, p| with_expect(ctx, p, draw_rect),
        "hew.sketch.draw_circle" => |ctx, p| with_expect(ctx, p, draw_circle),
        "hew.sketch.draw_arc" => |ctx, p| with_expect(ctx, p, draw_arc),
        "hew.sketch.draw_polygon" => |ctx, p| with_expect(ctx, p, draw_polygon),
        "hew.sketch.offset" => offset,
        _ => return None,
    })
}

// ------------------------------------------------------------- plumbing

fn parse_params<T: serde::de::DeserializeOwned>(params: &Value) -> Result<T, CmdError> {
    serde_json::from_value(params.clone()).map_err(|e| CmdError::Params(e.to_string()))
}

fn unknown_entity(id: &str) -> CmdError {
    CmdError::Refusal(
        Refusal::api(
            "unknown_entity",
            &format!("'{id}' does not name a live entity of the required kind in this document."),
        )
        .with_detail(serde_json::json!({ "id": id })),
    )
}

fn sketch_err(e: kernel::SketchError) -> CmdError {
    CmdError::from(kernel::DocumentError::Sketch(e))
}

/// Runs a draw command and adds `{param, index, distance}` to its plane
/// refusal (`point_off_plane`, `point_not_on_face`): which of the command's
/// points is off the plane, and how far. The distance is tested only after
/// the kernel has refused, so it never decides what is accepted. The kernel's
/// own index counts within one segment or one run, which names no parameter.
fn with_point_detail(ctx: &mut Ctx, params: &Value, draw: Handler) -> Result<Value, CmdError> {
    // Resolved before the draw: a `bbox` point on the sketch being drawn on
    // moves once the segments ahead of the refused one are in it.
    let drawn = drawn_points(ctx, params);
    let mut result = draw(ctx, params);
    if let Err(CmdError::Refusal(r)) = &mut result
        && matches!(r.name.as_str(), "point_off_plane" | "point_not_on_face")
        && let Some(detail) = drawn.and_then(|(plane, points)| off_plane_point(plane, &points))
    {
        r.detail = detail;
    }
    result
}

/// Runs a draw command under its optional `expect`. `"one_region"` refuses
/// `unexpected_region_count` when the result would not list exactly one
/// region, counted after the draw: the command's bracket rolls the draw back.
/// A draw on a face lists no regions, so `expect` there is invalid params; a
/// detached draw on a face lists them and is counted.
fn with_expect(ctx: &mut Ctx, params: &Value, draw: Handler) -> Result<Value, CmdError> {
    // Each draw's own parameter struct denies unknown fields, so `expect` is
    // taken out before it parses.
    let mut params = params.clone();
    let expect = params.as_object_mut().and_then(|o| o.remove("expect"));
    match expect {
        None | Some(Value::Null) => return with_point_detail(ctx, &params, draw),
        Some(v) if v == "one_region" => {}
        Some(v) => {
            return Err(CmdError::Params(format!(
                "expect must be \"one_region\" (got {v})"
            )));
        }
    }
    // A plane that does not resolve is left for the command to report.
    if let Some(plane) = params.get("plane")
        && let Ok(target) = locate::resolve_plane(ctx, plane)
        && matches!(target, PlaneTarget::Face(_))
        && !draws_detached(
            ctx,
            params.get("detached").and_then(Value::as_bool),
            &target,
        )
    {
        return Err(CmdError::Params(
            "expect does not apply to a draw on a face, which lists no regions".into(),
        ));
    }
    let result = with_point_detail(ctx, &params, draw)?;
    let count = result["region_ids"].as_array().map_or(0, Vec::len);
    if count != 1 {
        return Err(CmdError::Refusal(
            Refusal::api(
                "unexpected_region_count",
                "The draw would not make exactly one region, so nothing was drawn.",
            )
            .with_detail(serde_json::json!({ "expected": 1, "region_count": count })),
        ));
    }
    Ok(result)
}

/// A point of a draw command: the parameter that holds it, its index when
/// that parameter is a list, and where it resolved to.
type DrawnPoint = (&'static str, Option<usize>, Point3);

/// A draw command's target plane and points. `None` when the target does not
/// resolve, which the command itself then reports.
fn drawn_points(ctx: &Ctx, params: &Value) -> Option<(Plane, Vec<DrawnPoint>)> {
    let plane = match locate::resolve_plane(ctx, params.get("plane")?).ok()? {
        PlaneTarget::NewPlane(plane) => plane,
        PlaneTarget::Sketch(id) => ctx.doc.sketch(id)?.plane(),
        PlaneTarget::Face(face) => draft::face_plane(ctx, face).ok()?,
    };
    let listed = params.get("points").and_then(Value::as_array);
    let listed = listed
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(i, v)| ("points", Some(i), v));
    let single = ["corner_a", "corner_b", "center"]
        .into_iter()
        .filter_map(|name| params.get(name).map(|v| (name, None, v)));
    let points = listed
        .chain(single)
        .filter_map(|(param, index, v)| Some((param, index, locate::resolve_point(ctx, v).ok()?)))
        .collect();
    Some((plane, points))
}

/// The first of `points` that is off `plane`, as refusal detail.
fn off_plane_point(plane: Plane, points: &[DrawnPoint]) -> Option<Value> {
    points.iter().find_map(|&(param, index, p)| {
        let distance = plane.signed_distance(p).abs();
        (distance > kernel::tol::PLANE_DIST).then(|| {
            let mut detail = serde_json::json!({ "param": param, "distance": distance });
            if let Some(i) = index {
                detail["index"] = i.into();
            }
            detail
        })
    })
}

/// How far (meters) a drawn point may miss an open end of the same sketch
/// and still be taken for a wrong copy of it. A heuristic about client input
/// (a coordinate rounded too far), not a kernel tolerance: a chain that stops
/// short of an end leaves the profile open with no symptom but an empty
/// `region_ids`. A miss no larger than `tol::MAKING` is no miss at all
/// ([`join_open_ends`]).
const ENDPOINT_NEAR_MISS_M: f64 = 1e-4;

/// The points a draw uses instead of `pts`: each one within `tol::MAKING`
/// (0.01 mm, a difference that does not exist as far as a person is
/// concerned) of an open end the sketch already had (a vertex of exactly one
/// edge) is that end exactly, so the chain closes. Each point is judged
/// against the open end nearest to it. Points of the same command are not
/// compared against each other. The count and order are kept; a chain drawn
/// from the result goes through [`drop_repeats`].
///
/// Refuses `endpoint_near_miss` when a point lies farther than that from its
/// nearest open end but no farther than [`ENDPOINT_NEAR_MISS_M`]. Runs before
/// any segment is added, so nothing changes on a refusal.
fn join_open_ends(ctx: &Ctx, sketch: SketchId, pts: &[Point3]) -> Result<Vec<Point3>, CmdError> {
    let Some(s) = ctx.doc.sketch(sketch) else {
        return Ok(pts.to_vec());
    };
    let mut degree: std::collections::BTreeMap<kernel::SketchVertexId, u32> =
        std::collections::BTreeMap::new();
    for (_, e) in s.edges() {
        *degree.entry(e.from).or_insert(0) += 1;
        *degree.entry(e.to).or_insert(0) += 1;
    }
    let ends: Vec<Point3> = s
        .vertices()
        .iter()
        .filter(|(id, _)| degree.get(id).copied() == Some(1))
        .map(|(_, v)| v.position)
        .collect();
    let mut worst: Option<(f64, Point3)> = None;
    let mut joined = Vec::with_capacity(pts.len());
    for &p in pts {
        let nearest = ends
            .iter()
            .map(|&end| ((p - end).length(), end))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        joined.push(match nearest {
            Some((gap, end)) if gap <= kernel::tol::MAKING => end,
            Some((gap, end)) if gap <= ENDPOINT_NEAR_MISS_M => {
                if worst.is_none_or(|(g, _)| gap < g) {
                    worst = Some((gap, end));
                }
                p
            }
            _ => p,
        });
    }
    let Some((gap, nearest)) = worst else {
        return Ok(joined);
    };
    Err(CmdError::Refusal(
        Refusal::api(
            "endpoint_near_miss",
            &format!(
                "This point misses an existing endpoint by {:.3} micrometers. Send coordinates \
                 at full precision, or use that endpoint exactly.",
                gap * 1e6
            ),
        )
        .with_detail(serde_json::json!({
            "gap": gap,
            "nearest": [nearest.x, nearest.y, nearest.z],
        })),
    ))
}

/// The chain through `joined` ([`join_open_ends`] of `pts`) without the
/// points that repeat the one before them because both joined the same end.
/// A repeat the caller sent stays, and so does a chain with nothing else in
/// it: the kernel refuses those as empty segments.
fn drop_repeats(pts: &[Point3], joined: &[Point3]) -> Vec<Point3> {
    let mut out: Vec<Point3> = Vec::with_capacity(joined.len());
    for (i, &p) in joined.iter().enumerate() {
        let repeats = i > 0 && joined[i - 1] == p && pts[i - 1] != pts[i];
        if !repeats {
            out.push(p);
        }
    }
    if out.len() < 2 { joined.to_vec() } else { out }
}

/// The arc through `pts` (on the circle `geom`) carried onto the ends its
/// first and last points joined, and its circle. Moving those two points
/// alone would take them off the circle, and the facets at the ends would
/// stop being part of the round wall, so the whole arc moves with them: by
/// the one turn, scale and shift in the plane that takes its two ends to
/// their places. An interior point that joined an end sits on that end.
///
/// An arc whose ends nearly meet would have to move far to do that. When a
/// point or the center would move more than [`ARC_FIT_REACH`], the circle
/// stays as given and only the points that joined move.
fn fit_arc(
    plane: &Plane,
    pts: &[Point3],
    joined: &[Point3],
    geom: CurveGeom,
) -> (Vec<Point3>, CurveGeom) {
    let last = pts.len() - 1;
    let (from, to) = ((pts[0], pts[last]), (joined[0], joined[last]));
    if from == to {
        return (joined.to_vec(), geom);
    }
    let (u, v) = plane_basis(plane);
    let flat = |d: Vec3| (d.dot(u), d.dot(v));
    let (a, b) = (flat(from.1 - from.0), flat(to.1 - to.0));
    let len2 = a.0 * a.0 + a.1 * a.1;
    // The turn and scale taking chord `a` to chord `b`, as a complex ratio;
    // none for a full turn, which only shifts.
    let (re, im) = if len2.sqrt() <= kernel::tol::POINT_MERGE {
        (1.0, 0.0)
    } else {
        (
            (b.0 * a.0 + b.1 * a.1) / len2,
            (b.1 * a.0 - b.0 * a.1) / len2,
        )
    };
    let carry = |p: Point3| {
        let (x, y) = flat(p - from.0);
        to.0 + u * (re * x - im * y) + v * (im * x + re * y)
    };
    let center = carry(geom.center);
    let mut out: Vec<Point3> = pts.iter().map(|&p| carry(p)).collect();
    let moved = out
        .iter()
        .zip(pts)
        .map(|(q, p)| (*q - *p).length())
        .fold((center - geom.center).length(), f64::max);
    if moved.is_nan() || moved > ARC_FIT_REACH {
        return (joined.to_vec(), geom);
    }
    for (q, (&p, &j)) in out.iter_mut().zip(pts.iter().zip(joined)) {
        if p != j {
            *q = j;
        }
    }
    out[0] = to.0;
    out[last] = to.1;
    let radius = geom.radius * (re * re + im * im).sqrt();
    (out, CurveGeom { center, radius })
}

/// The farthest [`fit_arc`] moves any point of an arc (meters): a few times
/// the `tol::MAKING` its ends may miss by, since the middle and the center
/// of an arc move more than its ends do.
const ARC_FIT_REACH: f64 = 4.0 * kernel::tol::MAKING;

/// Commits a resolved plane spec (docs/agents/HEW_API.md §7) to a concrete
/// sketch: mints a fresh one for `NewPlane` (the first gesture folds its
/// creation into one undo step — api-kernel-map.md §1.1), looks up an
/// existing one for `Sketch`. Callers branch on `PlaneTarget::Face`
/// themselves, before this ever runs — the face-imprint path never
/// touches a sketch (see the module doc comment), so reaching this arm
/// with a `Face` target is a caller bug, not a user-facing refusal.
fn commit_target(ctx: &mut Ctx, target: PlaneTarget) -> Result<(SketchId, Plane), CmdError> {
    match target {
        PlaneTarget::NewPlane(plane) => {
            let sketch = ctx.doc.add_sketch(plane);
            Ok((sketch, plane))
        }
        PlaneTarget::Sketch(id) => {
            let plane = ctx
                .doc
                .sketch(id)
                .ok_or_else(|| {
                    CmdError::Internal("sketch vanished between resolve and commit".into())
                })?
                .plane();
            Ok((id, plane))
        }
        PlaneTarget::Face(_) => Err(CmdError::Internal(
            "commit_target called with a Face plane target — the caller should have routed \
             through the face-imprint path instead"
                .into(),
        )),
    }
}

/// The plane a `detached: true` draw lands on: a face's, or a new plane's.
/// A sketch target refuses `detached` (invalid params): the sketch named
/// is the drawing being continued, and its own flag decides (detached
/// shapes D10).
fn detached_plane(ctx: &Ctx, target: &PlaneTarget) -> Result<Plane, CmdError> {
    match *target {
        PlaneTarget::NewPlane(plane) => Ok(plane),
        PlaneTarget::Face(face) => draft::face_plane(ctx, face),
        PlaneTarget::Sketch(_) => Err(CmdError::Params(
            "detached is decided by the sketch; omit it for a sketch target".into(),
        )),
    }
}

/// Whether a draw takes the detached path: `detached: true`, or a face of
/// a locked (frozen) Object whatever `detached` says (OW-1, v1.5 owner's
/// items D1): the face is not cut, and the shape is a separate drawing
/// that pulls into a new Object. A face of a member of a frozen
/// definition still refuses `locked_node` there (the frame is frozen).
fn draws_detached(ctx: &Ctx, detached: Option<bool>, target: &PlaneTarget) -> bool {
    detached == Some(true)
        || matches!(*target, PlaneTarget::Face(f) if ctx.doc.face_draw_detaches(f.object))
}

/// Draws `runs` as one new detached sketch on the target's plane
/// ([`detached_plane`] resolved it) and answers the sketch result shape.
fn draw_detached(
    ctx: &mut Ctx,
    target: PlaneTarget,
    label: &str,
    runs: Vec<Run>,
) -> Result<Value, CmdError> {
    let (sketch, curve, closed) = match target {
        PlaneTarget::Face(face) => draft::draw_detached_on_face(ctx, face, label, runs)?,
        PlaneTarget::NewPlane(plane) => draft::draw_detached(ctx, plane, None, label, runs)?,
        PlaneTarget::Sketch(_) => {
            return Err(CmdError::Internal(
                "draw_detached called with a sketch target — detached_plane refuses it first"
                    .into(),
            ));
        }
    };
    // Every region of the new sketch is new.
    let regions: Vec<SketchRegionId> = ctx
        .doc
        .sketch(sketch)
        .map(|sk| sk.regions().keys().collect())
        .unwrap_or_default();
    let mut out = draw_result(ctx, sketch, &regions, curve);
    closed.annotate(ctx, &mut out);
    Ok(out)
}

/// `n` evenly spaced points around a circle's circumference in `plane`'s
/// own (u, v) frame — the closed vertex ring `draw_circle`/`draw_polygon`
/// face mode imprints as a loop, and (chorded pairwise) the same
/// construction plane mode facets into `n` `add_segment` segments.
fn ring_points(plane: &Plane, center: Point3, radius: f64, n: usize) -> Vec<Point3> {
    let (u, v) = plane_basis(plane);
    (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            center + u * (radius * trig::cos(a)) + v * (radius * trig::sin(a))
        })
        .collect()
}

/// `n + 1` points tracing an arc's sweep from `start_angle` in `plane`'s
/// own (u, v) frame — consecutive pairs are `draw_arc`'s `n` chords in
/// plane mode, and the whole vector is the face-mode path/loop.
fn arc_points(
    plane: &Plane,
    center: Point3,
    radius: f64,
    start_angle: f64,
    sweep: f64,
    n: usize,
) -> Vec<Point3> {
    let (u, v) = plane_basis(plane);
    (0..=n)
        .map(|i| {
            let a = start_angle + sweep * i as f64 / n as f64;
            center + u * (radius * trig::cos(a)) + v * (radius * trig::sin(a))
        })
        .collect()
}

/// The other two corners of an axis-aligned-in-plane rectangle whose
/// `a`/`b` are two OPPOSITE corners, built by mixing their (u, v)
/// components in `plane`'s own frame — on-plane by construction; `a`/`b`
/// themselves pass through untouched, so an off-plane input still
/// surfaces the kernel's own refusal rather than being silently
/// projected (docs/agents/HEW_API.md §7 semantics notes). Returns all four
/// corners in loop order, NOT closed back to `a` — plane mode appends
/// that closing repeat itself for its `add_segment` chain; a face-mode
/// loop path takes the four unique vertices as-is.
fn rect_corners(plane: &Plane, a: Point3, b: Point3) -> [Point3; 4] {
    let (u, v) = plane_basis(plane);
    let origin = plane.point();
    let ua = (a - origin).dot(u);
    let va = (a - origin).dot(v);
    let ub = (b - origin).dot(u);
    let vb = (b - origin).dot(v);
    let p2 = origin + u * ub + v * va;
    let p4 = origin + u * ua + v * vb;
    [a, p2, b, p4]
}

/// An orthonormal in-plane basis for `plane`, deterministic and
/// world-axis-aligned where possible: for the ground plane (normal +Z)
/// this is exactly world X/Y. `reference` is world X unless the plane's
/// normal is too close to it, in which case world Y — Gram-Schmidt
/// against whichever reference is farther from parallel.
fn plane_basis(plane: &Plane) -> (Vec3, Vec3) {
    let n = plane.normal();
    let reference = if n.x.abs() > 0.9 {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let u = (reference - n * reference.dot(n))
        .normalized()
        .expect("reference chosen not parallel to the plane normal");
    let v = n.cross(u);
    (u, v)
}

/// Nets a run of [`kernel::SegmentAdded`] reports down to the regions
/// that exist now and did not before the command started — a region
/// created then invalidated by a later segment in the same command never
/// appears (docs/agents/HEW_API.md §5.4: "which faces/regions" is normative,
/// not a raw dump of every intermediate report).
fn net_created_regions(reports: &[kernel::SegmentAdded]) -> Vec<SketchRegionId> {
    let mut created: Vec<SketchRegionId> = Vec::new();
    for r in reports {
        created.retain(|c| !r.regions_removed.contains(c));
        for &c in &r.regions_created {
            if !created.contains(&c) {
                created.push(c);
            }
        }
    }
    created
}

/// The creation-result shape (docs/agents/HEW_API.md §5.4, §6.1): the sketch's
/// public id, the honest full `region_ids` list, plus a convenience
/// singular `region_id` when exactly one region resulted — the §6.1
/// example chains `draw_circle` into `extrude` through exactly that
/// field. `curve_id` is present when this command began a curve chain.
fn draw_result(
    ctx: &Ctx,
    sketch: SketchId,
    regions: &[SketchRegionId],
    curve: Option<SketchCurveId>,
) -> Value {
    let sketch_sid = ctx
        .doc
        .sid_of(&EntityRef::Sketch(sketch))
        .expect("a sketch this command touched always carries a stable id");
    let region_ids: Vec<String> = regions
        .iter()
        .map(|&r| ids::region_id(sketch_sid, r))
        .collect();
    let mut out = serde_json::json!({
        "sketch": ids::public_id(&EntityRef::Sketch(sketch), sketch_sid),
        "region_ids": region_ids,
    });
    if region_ids.len() == 1 {
        out["region_id"] = Value::String(region_ids[0].clone());
    }
    if let Some(c) = curve {
        out["curve_id"] = Value::String(ids::curve_id(sketch_sid, c));
    }
    out
}

// -------------------------------------------------------------- commands

pub(super) fn draw_line(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        plane: Value,
        points: Vec<Value>,
        #[serde(default)]
        detached: Option<bool>,
    }
    let p: P = parse_params(params)?;
    if p.points.len() < 2 {
        return Err(CmdError::Params("draw_line needs at least 2 points".into()));
    }
    let target = locate::resolve_plane(ctx, &p.plane)?;
    let pts: Vec<Point3> = p
        .points
        .iter()
        .map(|v| locate::resolve_point(ctx, v))
        .collect::<Result<_, _>>()?;

    if draws_detached(ctx, p.detached, &target) {
        detached_plane(ctx, &target)?;
        return draw_detached(ctx, target, "Draw line", vec![Run::plain(pts)]);
    }

    if let PlaneTarget::Face(face_ref) = target {
        return draft::draw_on_face(ctx, face_ref, "Draw line", vec![Run::plain(pts)]);
    }
    let (sketch, _plane) = commit_target(ctx, target)?;
    let pts = drop_repeats(&pts, &join_open_ends(ctx, sketch, &pts)?);

    let (reports, closed) = super::run_drawing_gesture(ctx, sketch, |s| {
        let mut reports = Vec::with_capacity(pts.len() - 1);
        for w in pts.windows(2) {
            reports.push(s.add_segment(w[0], w[1]).map_err(sketch_err)?);
        }
        Ok(reports)
    })?;

    let regions = net_created_regions(&reports);
    let mut out = draw_result(ctx, sketch, &regions, None);
    closed.annotate(ctx, &mut out);
    Ok(out)
}

pub(super) fn draw_rect(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        plane: Value,
        corner_a: Value,
        corner_b: Value,
        #[serde(default)]
        detached: Option<bool>,
    }
    let p: P = parse_params(params)?;
    let target = locate::resolve_plane(ctx, &p.plane)?;
    let a = locate::resolve_point(ctx, &p.corner_a)?;
    let b = locate::resolve_point(ctx, &p.corner_b)?;

    if draws_detached(ctx, p.detached, &target) {
        let plane = detached_plane(ctx, &target)?;
        let ring = draft::closed(rect_corners(&plane, a, b).to_vec());
        return draw_detached(ctx, target, "Draw rectangle", vec![Run::plain(ring)]);
    }

    if let PlaneTarget::Face(face_ref) = target {
        let plane = draft::face_plane(ctx, face_ref)?;
        let corners = rect_corners(&plane, a, b);
        let ring = draft::closed(corners.to_vec());
        return draft::draw_on_face(ctx, face_ref, "Draw rectangle", vec![Run::plain(ring)]);
    }
    let (sketch, plane) = commit_target(ctx, target)?;
    let [a, p2, b, p4] = rect_corners(&plane, a, b);
    let loop_pts = [a, p2, b, p4, a];

    let (reports, closed) = super::run_drawing_gesture(ctx, sketch, |s| {
        let mut reports = Vec::with_capacity(4);
        for w in loop_pts.windows(2) {
            reports.push(s.add_segment(w[0], w[1]).map_err(sketch_err)?);
        }
        Ok(reports)
    })?;

    let regions = net_created_regions(&reports);
    let mut out = draw_result(ctx, sketch, &regions, None);
    closed.annotate(ctx, &mut out);
    Ok(out)
}

pub(super) fn draw_circle(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        plane: Value,
        center: Value,
        radius: f64,
        #[serde(default)]
        segments: Option<usize>,
        #[serde(default)]
        detached: Option<bool>,
    }
    let p: P = parse_params(params)?;
    let n = match p.segments {
        Some(n) if n < kernel::MIN_CIRCLE_SEGMENTS => {
            return Err(CmdError::Refusal(Refusal::api(
                "segments_below_floor",
                "A circle needs at least 24 segments — below that it stops being a circle and becomes a polygon. Use the Polygon tool for a coarser shape.",
            )));
        }
        Some(n) if n > kernel::MAX_CIRCLE_SEGMENTS => {
            return Err(CmdError::Refusal(Refusal::api(
                "segments_above_cap",
                "That is more segments than a circle can hold. Enter a smaller count.",
            )));
        }
        Some(n) => n,
        None => 48,
    };
    let target = locate::resolve_plane(ctx, &p.plane)?;
    let center = locate::resolve_point(ctx, &p.center)?;
    let geom = CurveGeom {
        center,
        radius: p.radius,
    };

    if draws_detached(ctx, p.detached, &target) {
        let plane = detached_plane(ctx, &target)?;
        let ring = draft::closed(ring_points(&plane, center, p.radius, n));
        let runs = vec![Run::curve(ring, geom, SketchCurveKind::Circle)];
        return draw_detached(ctx, target, "Draw circle", runs);
    }
    if let PlaneTarget::Face(face_ref) = target {
        let plane = draft::face_plane(ctx, face_ref)?;
        let ring = draft::closed(ring_points(&plane, center, p.radius, n));
        return draft::draw_on_face(
            ctx,
            face_ref,
            "Draw circle",
            vec![Run::curve(ring, geom, SketchCurveKind::Circle)],
        );
    }
    let (sketch, plane) = commit_target(ctx, target)?;
    let ring = ring_points(&plane, center, p.radius, n);

    let ((curve, reports), closed) = super::run_drawing_gesture(ctx, sketch, |s| {
        let curve = s.begin_curve_with(geom).map_err(sketch_err)?;
        let mut reports = Vec::with_capacity(n);
        for i in 0..n {
            reports.push(
                s.add_segment(ring[i], ring[(i + 1) % n])
                    .map_err(sketch_err)?,
            );
        }
        s.end_curve();
        Ok((curve, reports))
    })?;

    let regions = net_created_regions(&reports);
    let mut out = draw_result(ctx, sketch, &regions, Some(curve));
    closed.annotate(ctx, &mut out);
    Ok(out)
}

/// How a drawn arc's ends are closed (mirrors the UI Arc tool's Alt-cycled
/// completion modes, `app/src/tools/ArcTool.ts`'s `ArcCompletion`): `Open`
/// is the bare arc (today's only behavior before this param existed);
/// `Pie` closes it to the center with two radii (a closed wedge); `Segment`
/// closes it with the chord (a closed circular segment). `Pie`/`Segment`
/// both commit a closed profile — a region in plane/sketch mode, a
/// `SplitFaceInner` loop imprint in face mode — exactly like
/// `draw_rect`/`draw_circle`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArcClose {
    Open,
    Pie,
    Segment,
}

impl ArcClose {
    fn parse(raw: Option<&str>) -> Result<ArcClose, CmdError> {
        match raw {
            None | Some("open") => Ok(ArcClose::Open),
            Some("pie") => Ok(ArcClose::Pie),
            Some("segment") => Ok(ArcClose::Segment),
            Some(other) => Err(CmdError::Params(format!(
                "close must be \"open\", \"pie\", or \"segment\" (got \"{other}\")"
            ))),
        }
    }
}

pub(super) fn draw_arc(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        plane: Value,
        center: Value,
        radius: f64,
        start_angle: f64,
        end_angle: f64,
        #[serde(default)]
        segments: Option<usize>,
        #[serde(default)]
        close: Option<String>,
        #[serde(default)]
        detached: Option<bool>,
    }
    let p: P = parse_params(params)?;
    let close = ArcClose::parse(p.close.as_deref())?;
    let sweep = p.end_angle - p.start_angle;
    if sweep == 0.0 {
        return Err(CmdError::Params(
            "start_angle and end_angle must differ".into(),
        ));
    }
    // A sweep beyond one full turn is degenerate — its chords would wrap
    // and cross each other pairwise (hanging the sketch's intersection
    // graph), and the shape it means is a circle. Refused, never clamped.
    if sweep.abs() > std::f64::consts::TAU + 1e-9 {
        return Err(CmdError::Params(
            "arc sweep exceeds a full turn — draw a circle instead".into(),
        ));
    }
    // A sweep of exactly one full turn IS a closed loop — geometrically a
    // circle, just drawn through the arc command — so its face-mode path
    // mirrors `draw_circle`'s (`SplitFaceInner`, carrying the curve
    // claim). Anything short of a full turn is the open "D" chain
    // `draw_line`'s face mode already handles (`SplitFace`), which is what
    // an arc that does not close on itself actually is (api-kernel-map.md
    // §1.2's per-tool table: Arc face mode → `split_face` / `split_face_inner`).
    let closes_a_full_turn = (sweep.abs() - std::f64::consts::TAU).abs() <= 1e-9;
    // A full-turn sweep is already a closed loop (the circle special
    // case below) — `close: "pie"`/`"segment"` would mean closing an
    // already-closed shape a second time, which names no additional
    // geometry. Refused as a static parameter conflict, the same
    // register as the sweep-range checks above. Checked before `segments`
    // below so this — the more fundamental conflict — is what a caller
    // sees when both are wrong at once.
    if closes_a_full_turn && close != ArcClose::Open {
        return Err(CmdError::Params(
            "close must be \"open\" for a full-turn sweep — it already forms a closed loop".into(),
        ));
    }
    // An arc is not gated by the circle density floor (a two-point "D"
    // shape is a legitimate one-segment OPEN arc); it shares only the
    // cap, since an absurdly dense arc is the same runaway-facet-count
    // concern a circle has. `close: "pie"`/`"segment"` needs a floor of
    // its own, though: with a single chord, `"segment"`'s implicit
    // closing edge (arc-end → arc-start) retraces that SAME chord —
    // a 2-point "loop" with no area at all, for any sweep — and
    // `"pie"`'s loop (arc-start, arc-end, center) degenerates to a
    // zero-area sliver whenever the center lands on the chord's own line
    // (exactly a half-turn sweep, but every single-chord pie is one
    // sweep away from it). `polygon_is_simple` is vacuous for a
    // 2-or-3-point "polygon" (there are no non-adjacent edge pairs to
    // cross), and nothing else checks loop area, so neither shape is
    // caught downstream. Two chords fixes both at once: they put a THIRD
    // point strictly between the arc's ends, and no two distinct points
    // on a circle plus that circle's own center can ever be collinear
    // with a third distinct point of the same circle — so a closed
    // loop's area is provably nonzero for every sweep once it has at
    // least this many chords. `MIN_CLOSED_ARC_SEGMENTS` is that floor,
    // applied identically to the default AND to an explicit `segments`
    // — sketch mode and face mode share this one `n` computation, so the
    // two paths agree by construction.
    const MIN_CLOSED_ARC_SEGMENTS: usize = 2;
    let min_segments = if close == ArcClose::Open {
        1
    } else {
        MIN_CLOSED_ARC_SEGMENTS
    };
    let n = match p.segments {
        Some(n) if n < min_segments => {
            return Err(CmdError::Params(if close == ArcClose::Open {
                "an arc needs at least 1 segment".into()
            } else {
                format!(
                    "close: \"pie\"/\"segment\" needs at least {MIN_CLOSED_ARC_SEGMENTS} segments — \
                     a single chord's closing edge can't form a non-degenerate closed loop (got {n})"
                )
            }));
        }
        Some(n) if n > kernel::MAX_CIRCLE_SEGMENTS => {
            return Err(CmdError::Refusal(Refusal::api(
                "segments_above_cap",
                "That is more segments than a circle can hold. Enter a smaller count.",
            )));
        }
        Some(n) => n,
        // The default is capped exactly like an explicit count: a huge
        // sweep must never turn into an unbounded facet loop. Floored at
        // `min_segments` so a small-sweep `"pie"`/`"segment"` (whose
        // proportional density would otherwise round down to 1 chord —
        // any sweep under ~11°) never silently produces the same
        // degenerate loop an explicit `segments: 1` would.
        None => ((48.0 * sweep.abs() / std::f64::consts::TAU)
            .round()
            .max(min_segments as f64) as usize)
            .min(kernel::MAX_CIRCLE_SEGMENTS),
    };
    let target = locate::resolve_plane(ctx, &p.plane)?;
    let center = locate::resolve_point(ctx, &p.center)?;
    let geom = CurveGeom {
        center,
        radius: p.radius,
    };

    // The face-mode (and detached) runs: a full turn is one closed curve
    // run; otherwise the arc's own chain carries its circle and the closing
    // edges of a pie or segment are plain lines, so the shape keeps its arc
    // on a face as it does on the ground.
    let arc_runs = |plane: &Plane| -> Vec<Run> {
        let mut pts = arc_points(plane, center, p.radius, p.start_angle, sweep, n);
        let circle = SketchCurveKind::Circle;
        if closes_a_full_turn {
            pts.pop(); // last point coincides with the first at a full turn
            return vec![Run::curve(draft::closed(pts), geom, circle)];
        }
        let first = pts[0];
        let last = pts[pts.len() - 1];
        match close {
            ArcClose::Open => vec![Run::curve(pts, geom, circle)],
            ArcClose::Segment => vec![Run::curve(pts, geom, circle), Run::plain(vec![last, first])],
            ArcClose::Pie => vec![
                Run::curve(pts, geom, circle),
                Run::plain(vec![last, center, first]),
            ],
        }
    };
    if draws_detached(ctx, p.detached, &target) {
        let plane = detached_plane(ctx, &target)?;
        let runs = arc_runs(&plane);
        return draw_detached(ctx, target, "Draw arc", runs);
    }
    if let PlaneTarget::Face(face_ref) = target {
        let plane = draft::face_plane(ctx, face_ref)?;
        return draft::draw_on_face(ctx, face_ref, "Draw arc", arc_runs(&plane));
    }
    let (sketch, plane) = commit_target(ctx, target)?;
    let pts = arc_points(&plane, center, p.radius, p.start_angle, sweep, n);
    let joined = join_open_ends(ctx, sketch, &pts)?;
    // The pie's corner is the center, or the open end it misses by a hair.
    let corner = match close {
        ArcClose::Pie => join_open_ends(ctx, sketch, &[center])?[0],
        _ => center,
    };
    let (fitted, geom) = fit_arc(&plane, &pts, &joined, geom);
    let corner = if corner == center {
        geom.center
    } else {
        corner
    };
    let pts = drop_repeats(&pts, &fitted);

    let ((curve, reports), closed) = super::run_drawing_gesture(ctx, sketch, |s| {
        let curve = s.begin_curve_with(geom).map_err(sketch_err)?;
        let mut reports = Vec::with_capacity(n);
        for w in pts.windows(2) {
            reports.push(s.add_segment(w[0], w[1]).map_err(sketch_err)?);
        }
        s.end_curve();
        // The arc's own curve chain ends here — the closing edges
        // (pie/segment) are plain lines, not part of the analytic arc,
        // exactly mirroring ArcTool.ts's `curveSegments` split. Regions
        // close through the same sticky machinery `add_segment` always
        // uses; `net_created_regions` below nets it out like any other
        // chain.
        let first = pts[0];
        let last = pts[pts.len() - 1];
        match close {
            ArcClose::Open => {}
            ArcClose::Segment => {
                reports.push(s.add_segment(last, first).map_err(sketch_err)?);
            }
            ArcClose::Pie => {
                reports.push(s.add_segment(last, corner).map_err(sketch_err)?);
                reports.push(s.add_segment(corner, first).map_err(sketch_err)?);
            }
        }
        Ok((curve, reports))
    })?;

    let regions = net_created_regions(&reports);
    let mut out = draw_result(ctx, sketch, &regions, Some(curve));
    closed.annotate(ctx, &mut out);
    Ok(out)
}

/// The most sides `hew.sketch.draw_polygon` accepts — the Polygon tool's own
/// cap (`MAX_POLYGON_SIDES` in app/src/tools/PolygonTool.ts), so the API and
/// the UI agree on what a polygon is.
const MAX_POLYGON_SIDES: usize = 120;

pub(super) fn draw_polygon(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        plane: Value,
        center: Value,
        radius: f64,
        sides: usize,
        #[serde(default)]
        detached: Option<bool>,
    }
    let p: P = parse_params(params)?;
    if p.sides < 3 {
        return Err(CmdError::Params("a polygon needs at least 3 sides".into()));
    }
    if p.sides > MAX_POLYGON_SIDES {
        // Unbounded, the cost grows roughly cubically with the side count:
        // 100 000 sides wedged a window for good, headless and live alike.
        return Err(CmdError::Refusal(
            Refusal::api(
                "sides_above_cap",
                &format!(
                    "A polygon holds at most {MAX_POLYGON_SIDES} sides — beyond that a circle is the right tool (hew.sketch.draw_circle)."
                ),
            )
            .with_detail(serde_json::json!({ "max_sides": MAX_POLYGON_SIDES })),
        ));
    }
    let target = locate::resolve_plane(ctx, &p.plane)?;
    let center = locate::resolve_point(ctx, &p.center)?;
    let geom = CurveGeom {
        center,
        radius: p.radius,
    };
    let n = p.sides;

    if draws_detached(ctx, p.detached, &target) {
        let plane = detached_plane(ctx, &target)?;
        let ring = draft::closed(ring_points(&plane, center, p.radius, n));
        let runs = vec![Run::curve(ring, geom, SketchCurveKind::Polygon)];
        return draw_detached(ctx, target, "Draw polygon", runs);
    }
    if let PlaneTarget::Face(face_ref) = target {
        let plane = draft::face_plane(ctx, face_ref)?;
        let ring = draft::closed(ring_points(&plane, center, p.radius, n));
        return draft::draw_on_face(
            ctx,
            face_ref,
            "Draw polygon",
            vec![Run::curve(ring, geom, SketchCurveKind::Polygon)],
        );
    }
    let (sketch, plane) = commit_target(ctx, target)?;
    let ring = ring_points(&plane, center, p.radius, n);

    let ((curve, reports), closed) = super::run_drawing_gesture(ctx, sketch, |s| {
        let curve = s
            .begin_curve_with_kind(geom, SketchCurveKind::Polygon)
            .map_err(sketch_err)?;
        let mut reports = Vec::with_capacity(n);
        for i in 0..n {
            reports.push(
                s.add_segment(ring[i], ring[(i + 1) % n])
                    .map_err(sketch_err)?,
            );
        }
        s.end_curve();
        Ok((curve, reports))
    })?;

    let regions = net_created_regions(&reports);
    let mut out = draw_result(ctx, sketch, &regions, Some(curve));
    closed.annotate(ctx, &mut out);
    Ok(out)
}

pub(super) fn offset(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        region: String,
        distance: f64,
        #[serde(default)]
        plane: Option<Value>,
    }
    let p: P = parse_params(params)?;
    if let Some(plane) = &p.plane {
        return draft::offset_region_by_key(ctx, plane, &p.region, p.distance);
    }
    let (sketch, region) = ctx
        .resolver()
        .resolve_region(&p.region)
        .ok_or_else(|| unknown_entity(&p.region))?;

    let report = super::run_sketch_gesture(ctx, sketch, |s| {
        s.offset_region(region, p.distance).map_err(sketch_err)
    })?;

    let sketch_sid = ctx
        .doc
        .sid_of(&EntityRef::Sketch(sketch))
        .expect("a sketch this command touched always carries a stable id");
    let region_ids: Vec<String> = report
        .regions_created
        .iter()
        .map(|&r| ids::region_id(sketch_sid, r))
        .collect();
    let curve_ids: Vec<String> = report
        .new_curves
        .iter()
        .map(|&c| ids::curve_id(sketch_sid, c))
        .collect();
    let mut out = serde_json::json!({
        "sketch": ids::public_id(&EntityRef::Sketch(sketch), sketch_sid),
        "region_ids": region_ids,
        "curve_ids": curve_ids,
    });
    if region_ids.len() == 1 {
        out["region_id"] = Value::String(region_ids[0].clone());
    }
    Ok(out)
}
