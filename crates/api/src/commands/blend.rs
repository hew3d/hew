//! `hew.*` commands of the true-curves effort (blend): `hew.solid.fillet`,
//! `hew.solid.chamfer`, `hew.solid.resize_blend` and `hew.solid.remove_blend`.
//! Declarations live in `registry.rs`; this module owns the handlers.
//!
//! Edges arrive as locators (01-conventions §7.1, `locate::resolve_edge_set`)
//! because solid edges have no public ids. Each located edge is expanded
//! (tangent continuations unless `"propagate": "none"`) before the kernel
//! call: to the whole chain where it blends at the size asked, else to the
//! first chain of `Object::pick_candidates` that reaches it, else the last,
//! whose refusal then names the largest size the edge takes. A command with
//! stops or radius handles always takes the whole chain. Every length is
//! meters and every angle radians.

use super::{CmdError, Ctx, Handler};
use crate::geom;
use crate::locate;
use crate::refusal::Refusal;
use kernel::trig;
use kernel::{
    BlendPick, BlendProfile, BlendSpec, BlendStops, CornerProfile, CornerStyle, EdgeId, EntityRef,
    ObjectId, ProfileShape, RadiusHandle,
};
use serde_json::{Value, json};
use std::f64::consts::{FRAC_PI_2, PI};

/// This namespace's slice of the handler table.
pub(crate) fn handler(name: &str) -> Option<Handler> {
    Some(match name {
        "hew.solid.fillet" => fillet,
        "hew.solid.chamfer" => chamfer,
        "hew.solid.resize_blend" => resize_blend,
        "hew.solid.remove_blend" => remove_blend,
        _ => return None,
    })
}

// ------------------------------------------------------------- plumbing

fn parse_params<T: serde::de::DeserializeOwned>(params: &Value) -> Result<T, CmdError> {
    serde_json::from_value(params.clone()).map_err(|e| CmdError::Params(e.to_string()))
}

fn public_id_of(ctx: &Ctx, entity: EntityRef) -> String {
    let sid = ctx
        .doc
        .sid_of(&entity)
        .expect("an entity this command just touched always carries a stable id");
    crate::ids::public_id(&entity, sid)
}

fn unknown_entity(id: &str) -> CmdError {
    CmdError::Refusal(
        Refusal::api(
            "unknown_entity",
            &format!("'{id}' does not name a live entity of the required kind in this document."),
        )
        .with_detail(json!({ "id": id })),
    )
}

fn unknown_profile(name: &str) -> CmdError {
    CmdError::Refusal(
        Refusal::api(
            "unknown_profile",
            &format!(
                "'{name}' is not a profile. Use \"round\", \"cove\", \"bullnose\", a built-in id \
                 such as \"builtin:ogee\", or the id of a profile in the Library."
            ),
        )
        .with_detail(json!({ "profile": name })),
    )
}

fn finite(name: &str, v: f64) -> Result<f64, CmdError> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err(CmdError::Params(format!("{name} must be a finite number")))
    }
}

fn need(name: &str, v: Option<f64>) -> Result<f64, CmdError> {
    finite(
        name,
        v.ok_or_else(|| CmdError::Params(format!("{name} is required")))?,
    )
}

/// A blend size: finite and above the merge tolerance. At or below it there
/// is no size to refuse as too large, so the parameter is what is wrong.
fn size(name: &str, v: f64) -> Result<f64, CmdError> {
    if finite(name, v)? > kernel::tol::POINT_MERGE {
        Ok(v)
    } else {
        Err(CmdError::Params(format!(
            "{name} must be more than {} m",
            kernel::tol::POINT_MERGE
        )))
    }
}

fn propagate_flag(p: Option<&str>) -> Result<bool, CmdError> {
    match p {
        None | Some("tangent") => Ok(true),
        Some("none") => Ok(false),
        Some(other) => Err(CmdError::Params(format!(
            "propagate must be \"tangent\" or \"none\", not {other:?}"
        ))),
    }
}

/// The located edges each expanded by `chain`, deduplicated in order. An
/// edge that is not sharp stays as given, so the kernel answers
/// `edge_is_smooth` for it.
fn expand_by(
    ctx: &Ctx,
    object: ObjectId,
    edges: &[EdgeId],
    chain: impl Fn(&kernel::Object, EdgeId) -> Vec<EdgeId>,
) -> Result<Vec<EdgeId>, CmdError> {
    let obj = ctx
        .doc
        .object(object)
        .ok_or_else(|| unknown_entity("object"))?;
    let mut out: Vec<EdgeId> = Vec::new();
    for &e in edges {
        let chain = chain(obj, e);
        let chain = if chain.is_empty() { vec![e] } else { chain };
        for x in chain {
            if !out.contains(&x) {
                out.push(x);
            }
        }
    }
    Ok(out)
}

/// The pick a fillet or chamfer sends for its located edges, as they stand
/// before `expand_edges`: followed for `"tangent"` (or absent), exact for
/// `"none"`.
fn pick_of(located: &[EdgeId], propagate: bool) -> BlendPick {
    if propagate {
        BlendPick {
            follow: located.to_vec(),
            exact: Vec::new(),
        }
    } else {
        BlendPick {
            follow: Vec::new(),
            exact: located.to_vec(),
        }
    }
}

/// The located edges expanded to the whole chain a click on each picks,
/// before any size is known.
fn expand_edges(
    ctx: &Ctx,
    object: ObjectId,
    edges: &[EdgeId],
    propagate: bool,
) -> Result<Vec<EdgeId>, CmdError> {
    expand_by(ctx, object, edges, |obj, e| obj.picked_edge(e, propagate))
}

/// The edges `spec` blends, where `spec.edges` already holds the whole chain
/// of every located edge. Each located edge, resolved on the object as it is,
/// keeps its whole chain where that blends at the spec's size; else it takes
/// the first chain its click offers ([`kernel::Object::pick_candidates`])
/// that reaches the size, else the last. A spec with stops or radius handles
/// keeps the whole chains: both are measured from a chain's start, so on a
/// shorter chain they would name other places.
fn sized_edges(
    ctx: &Ctx,
    object: ObjectId,
    located: &[EdgeId],
    propagate: bool,
    spec: &BlendSpec,
) -> Result<Vec<EdgeId>, CmdError> {
    if spec.stops.is_some() || !spec.handles.is_empty() {
        return Ok(spec.edges.clone());
    }
    let size = spec.profile.size();
    expand_by(ctx, object, located, |obj, e| {
        let whole = obj.picked_edge(e, propagate);
        // Shorter chains are offered only where one runs along a blend's
        // end, and finding their limits costs far more than one blend.
        if whole.iter().any(|&x| borders_blend(obj, x)) {
            let mut asked = spec.clone();
            asked.edges = whole;
            if obj.blend_edges(&asked).is_ok() {
                return asked.edges;
            }
        }
        let mut offered = obj.pick_candidates(e, propagate, spec);
        let reaches = offered.iter().position(|c| match (c.max, size) {
            (Some(max), Some(size)) => max >= size,
            _ => true,
        });
        match reaches {
            Some(i) => offered.swap_remove(i).edges,
            None => offered.pop().map(|c| c.edges).unwrap_or_default(),
        }
    })
}

/// Whether either face of `edge` is a blend's.
fn borders_blend(obj: &kernel::Object, edge: EdgeId) -> bool {
    let Some(e) = obj.edges().get(edge) else {
        return false;
    };
    [Some(e.half_edge), e.twin_half_edge]
        .into_iter()
        .flatten()
        .any(|h| {
            let face = obj.loops()[obj.half_edges()[h].loop_id].face;
            obj.blend_of_face(face).is_some()
        })
}

fn stops_of(v: &Option<Value>) -> Result<Option<BlendStops>, CmdError> {
    let Some(v) = v else { return Ok(None) };
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct S {
        #[serde(default)]
        start: f64,
        #[serde(default)]
        end: f64,
    }
    let s: S = parse_params(v)?;
    Ok(Some(BlendStops {
        start: finite("stops.start", s.start)?,
        end: finite("stops.end", s.end)?,
    }))
}

fn handles_of(v: &Option<Vec<Value>>) -> Result<Vec<RadiusHandle>, CmdError> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct H {
        at: f64,
        radius: f64,
    }
    let mut out = Vec::new();
    for h in v.iter().flatten() {
        let h: H = parse_params(h)?;
        out.push(RadiusHandle {
            at: finite("handles.at", h.at)?,
            radius: size("handles.radius", h.radius)?,
        });
    }
    Ok(out)
}

/// The largest normalized arc radius in a profile shape (1 when it has no
/// arcs), which scales the default facet count of a custom profile.
fn shape_arc_radius(shape: &ProfileShape) -> f64 {
    let mut prev = [1.0, 0.0];
    let mut best = 0.0_f64;
    for seg in &shape.segs {
        match *seg {
            kernel::ProfileSeg::Line { to } => prev = to,
            kernel::ProfileSeg::Arc { to, center, .. } => {
                best = best
                    .max(((prev[0] - center[0]).powi(2) + (prev[1] - center[1]).powi(2)).sqrt());
                prev = to;
            }
        }
    }
    if best > 0.0 { best } else { 1.0 }
}

/// Facets per quarter turn of a custom profile's arcs at drawn width
/// `width`: `max(2, draw_segments_per_turn(width · r_arc_max) / 4)`.
pub fn custom_arc_segments(shape: &ProfileShape, width: f64) -> u32 {
    (geom::draw_segments_per_turn(width * shape_arc_radius(shape)) / 4).max(2)
}

/// A named profile's shape: a built-in id (`"builtin:ogee"`, or the bare
/// `"ogee"`). Library items are resolved by the caller's host in a later
/// step; any other name is `unknown_profile`.
fn named_shape(name: &str) -> Option<ProfileShape> {
    let want = if name.starts_with("builtin:") {
        name.to_string()
    } else {
        format!("builtin:{name}")
    };
    kernel::bundled_profiles()
        .iter()
        .find(|(id, _, _)| *id == want)
        .map(|(_, _, make)| make())
}

/// The profile named by a fillet's `profile` parameter, sized.
#[allow(clippy::too_many_arguments)]
fn fillet_profile(
    ctx: &Ctx,
    name: Option<&str>,
    radius: Option<f64>,
    width: Option<f64>,
    segments: Option<u32>,
    theta: f64,
    bullnose_limit: impl FnOnce(u32) -> Option<f64>,
) -> Result<BlendProfile, CmdError> {
    match name.unwrap_or("round") {
        "round" => {
            let radius = size("radius", need("radius", radius)?)?;
            Ok(BlendProfile::Round {
                radius,
                segments: segments.unwrap_or_else(|| geom::arc_segments(radius, PI - theta)),
            })
        }
        "cove" => {
            let radius = size("radius", need("radius", radius)?)?;
            Ok(BlendProfile::Cove {
                radius,
                segments: segments.unwrap_or_else(|| geom::arc_segments(radius, PI - theta)),
            })
        }
        "bullnose" => Ok(BlendProfile::Bullnose {
            segments: segments.unwrap_or_else(|| {
                // A bullnose's size is fixed by the face width: its limit is
                // half of it, which is the half circle's radius.
                bullnose_limit(12).map_or(12, |r| geom::arc_segments(r, PI))
            }),
        }),
        other => {
            let (shape, drawn) = profile_shape(ctx, other)?;
            let width = size("width", need("width", width.or(radius).or(drawn))?)?;
            Ok(BlendProfile::Custom {
                arc_segments: segments.unwrap_or_else(|| custom_arc_segments(&shape, width)),
                shape,
                width,
            })
        }
    }
}

/// Resolves a profile name to a shape and, for a Library item, its drawn
/// width: a built-in id or a Library profile (by item id or path).
fn profile_shape(ctx: &Ctx, name: &str) -> Result<(ProfileShape, Option<f64>), CmdError> {
    if let Some(shape) = named_shape(name) {
        return Ok((shape, None));
    }
    if name.starts_with("builtin:") {
        return Err(unknown_profile(name));
    }
    let (shape, width) = super::library::library_profile(ctx, name)?;
    Ok((shape, Some(width)))
}

fn corner_style(kind: &str, given: Option<&str>) -> Result<CornerStyle, CmdError> {
    match (kind, given) {
        (_, None) => Ok(CornerStyle::Default),
        ("fillet", Some("rolled")) | ("chamfer", Some("mitered")) => Ok(CornerStyle::Default),
        ("fillet", Some("mitered")) => Ok(CornerStyle::Mitered),
        ("chamfer", Some("flat")) => Ok(CornerStyle::Flat),
        (kind, Some(other)) => Err(CmdError::Params(format!(
            "corners {other:?} is not valid for a {kind}"
        ))),
    }
}

fn blend_result(ctx: &Ctx, object: ObjectId, report: &kernel::BlendReport) -> Value {
    json!({
        "object_id": public_id_of(ctx, EntityRef::Object(object)),
        "blend_ids": report.blends.iter().map(|b| b.0).collect::<Vec<_>>(),
        "removed_blends": report.removed.iter().map(|b| b.0).collect::<Vec<_>>(),
        "converted_blends": report.converted.iter().map(|b| b.0).collect::<Vec<_>>(),
        "extended_blends": report.extended.iter().map(|b| b.0).collect::<Vec<_>>(),
        "faces": report.new_faces.len(),
        "size": report.profile.size(),
    })
}

/// The dihedral of the first edge (π/2 when unreadable).
fn first_dihedral(ctx: &Ctx, object: ObjectId, edges: &[EdgeId]) -> f64 {
    ctx.doc
        .object(object)
        .and_then(|o| edges.first().and_then(|&e| o.edge_dihedral(e)))
        .unwrap_or(FRAC_PI_2)
}

// ------------------------------------------------------------- 2D corners

/// Blends one 2D corner: a world sketch's (`{"sketch": id, "at": p}`) or an
/// imprint's on a face (`{"face": <locator>, "at": p}`).
fn blend_corner(ctx: &mut Ctx, corner: &Value, profile: CornerProfile) -> Result<Value, CmdError> {
    let obj = corner
        .as_object()
        .ok_or_else(|| CmdError::Params("corner needs an object".into()))?;
    let at = locate::parse_xyz(
        obj.get("at")
            .ok_or_else(|| CmdError::Params("corner needs \"at\"".into()))?,
    )?;
    if let Some(sketch_pub) = obj.get("sketch").and_then(Value::as_str) {
        let Some(EntityRef::Sketch(sketch)) = ctx.resolver().resolve(sketch_pub) else {
            return Err(unknown_entity(sketch_pub));
        };
        let s = ctx
            .doc
            .sketch(sketch)
            .ok_or_else(|| unknown_entity(sketch_pub))?;
        let vertex = s
            .vertices()
            .iter()
            .map(|(id, v)| (id, (v.position - at).length()))
            .filter(|&(_, d)| d <= geom::API_SURFACE_TOL)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
            .ok_or_else(|| {
                CmdError::Refusal(Refusal::api(
                    "locator_missed",
                    "No sketch corner lies at that point.",
                ))
            })?;
        ctx.doc.sketch_blend_corner(sketch, vertex, profile)?;
        return Ok(json!({ "sketch_id": sketch_pub }));
    }
    if let Some(face_loc) = obj.get("face") {
        let f = locate::resolve_face(ctx, face_loc)?;
        let dc = super::draft::resolve_context(ctx, &json!({ "face": face_loc }))?;
        ctx.doc
            .begin_draft(dc.plane, dc.frame, &dc.objects, "Round corner")?;
        let outcome = ctx.doc.draft_check_corner(at, &profile).and_then(|v| {
            ctx.doc
                .draft_sketch_mut()
                .ok_or(kernel::SketchError::UnknownVertex)?
                .blend_corner(v, profile)
                .map(|_| ())
        });
        if let Err(e) = outcome {
            ctx.doc.cancel_draft();
            return Err(CmdError::from(kernel::DocumentError::Sketch(e)));
        }
        if let Err(e) = ctx.doc.end_draft() {
            ctx.doc.cancel_draft();
            return Err(CmdError::from(e));
        }
        return Ok(json!({ "object_id": public_id_of(ctx, EntityRef::Object(f.object)) }));
    }
    Err(CmdError::Params(
        "corner needs \"sketch\" or \"face\" with \"at\"".into(),
    ))
}

/// The segment count of a rounded 2D corner: the drawing tools' count for a
/// quarter turn at `radius` unless given, kept in the corner's 1..=1024.
fn corner_segments(radius: f64, given: Option<u32>) -> u32 {
    given
        .unwrap_or_else(|| geom::arc_segments(radius, FRAC_PI_2))
        .clamp(1, 1024)
}

/// Rejects (invalid params) the options a 2D corner cannot take, given as
/// `(name, was it given)`: dropping one would answer ok with another shape
/// than the one asked for.
fn corner_takes_only_a_size(options: &[(&str, bool)]) -> Result<(), CmdError> {
    match options.iter().find(|&&(_, given)| given) {
        None => Ok(()),
        Some((name, _)) => Err(CmdError::Params(format!(
            "{name} does not apply to a corner; it works with edges"
        ))),
    }
}

// ------------------------------------------------------------- fillet

/// `hew.solid.fillet`: rounds, coves, bullnoses or profiles edges (or
/// rounds a 2D corner).
fn fillet(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        #[serde(default)]
        edges: Option<Vec<Value>>,
        #[serde(default)]
        corner: Option<Value>,
        #[serde(default)]
        radius: Option<f64>,
        #[serde(default)]
        segments: Option<u32>,
        #[serde(default)]
        profile: Option<String>,
        #[serde(default)]
        width: Option<f64>,
        #[serde(default)]
        propagate: Option<String>,
        #[serde(default)]
        stops: Option<Value>,
        #[serde(default)]
        handles: Option<Vec<Value>>,
        #[serde(default)]
        corners: Option<String>,
    }
    let p: P = parse_params(params)?;
    if let Some(corner) = &p.corner {
        if p.edges.is_some() {
            return Err(CmdError::Params(
                "give either edges or corner, not both".into(),
            ));
        }
        corner_takes_only_a_size(&[
            // A corner is rounded, which `"round"` names too.
            (
                "profile",
                p.profile.as_deref().is_some_and(|n| n != "round"),
            ),
            ("width", p.width.is_some()),
            ("propagate", p.propagate.is_some()),
            ("stops", p.stops.is_some()),
            ("handles", p.handles.is_some()),
            ("corners", p.corners.is_some()),
        ])?;
        let radius = need("radius", p.radius)?;
        let profile = CornerProfile::Round {
            radius,
            segments: corner_segments(radius, p.segments),
        };
        return blend_corner(ctx, corner, profile);
    }
    let locators = p
        .edges
        .as_ref()
        .ok_or_else(|| CmdError::Params("fillet needs edges or corner".into()))?;
    let propagate = propagate_flag(p.propagate.as_deref())?;
    let (object, located) = locate::resolve_edge_set(ctx, locators)?;
    let pick = pick_of(&located, propagate);
    let edges = expand_edges(ctx, object, &located, propagate)?;
    let theta = first_dihedral(ctx, object, &edges);
    let corners = corner_style("fillet", p.corners.as_deref())?;
    let stops = stops_of(&p.stops)?;
    let handles = handles_of(&p.handles)?;

    let mut spec = BlendSpec {
        pick: Some(pick),
        edges,
        profile: BlendProfile::Bullnose { segments: 12 },
        primary: None,
        corners,
        stops,
        handles,
    };
    let probe = |ctx: &Ctx, spec: &BlendSpec| -> Option<f64> {
        ctx.doc
            .object(object)?
            .max_blend_size(spec)
            .ok()
            .map(|l| l.max)
    };
    let bullnose_spec = spec.clone();
    spec.profile = fillet_profile(
        ctx,
        p.profile.as_deref(),
        p.radius,
        p.width,
        p.segments,
        theta,
        |n| probe(ctx, &bullnose_spec).filter(|_| n > 0),
    )?;
    spec.edges = sized_edges(ctx, object, &located, propagate, &spec)?;
    let (report, _change) = ctx.doc.blend_edges(object, &spec)?;
    Ok(blend_result(ctx, object, &report))
}

// ------------------------------------------------------------- chamfer

/// `hew.solid.chamfer`: flat bevels with `distance`, `distances` plus
/// `primary`, or `distance` plus `angle`; or a 2D corner chamfer.
fn chamfer(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        #[serde(default)]
        edges: Option<Vec<Value>>,
        #[serde(default)]
        corner: Option<Value>,
        #[serde(default)]
        distance: Option<f64>,
        #[serde(default)]
        distances: Option<[f64; 2]>,
        #[serde(default)]
        primary: Option<Value>,
        #[serde(default)]
        angle: Option<f64>,
        #[serde(default)]
        propagate: Option<String>,
        #[serde(default)]
        stops: Option<Value>,
        #[serde(default)]
        corners: Option<String>,
    }
    let p: P = parse_params(params)?;
    if p.distance.is_some() && p.distances.is_some() {
        return Err(CmdError::Params(
            "give distance or distances, not both".into(),
        ));
    }
    if let Some(corner) = &p.corner {
        if p.edges.is_some() {
            return Err(CmdError::Params(
                "give either edges or corner, not both".into(),
            ));
        }
        corner_takes_only_a_size(&[
            ("angle", p.angle.is_some()),
            ("primary", p.primary.is_some()),
            ("propagate", p.propagate.is_some()),
            ("stops", p.stops.is_some()),
            ("corners", p.corners.is_some()),
        ])?;
        let (a, b) = match (p.distance, p.distances) {
            (Some(d), None) => (finite("distance", d)?, finite("distance", d)?),
            (None, Some([a, b])) => (finite("distances", a)?, finite("distances", b)?),
            _ => {
                return Err(CmdError::Params(
                    "a corner chamfer needs distance or distances".into(),
                ));
            }
        };
        return blend_corner(
            ctx,
            corner,
            CornerProfile::Chamfer {
                setback_a: a,
                setback_b: b,
            },
        );
    }
    let locators = p
        .edges
        .as_ref()
        .ok_or_else(|| CmdError::Params("chamfer needs edges or corner".into()))?;
    let propagate = propagate_flag(p.propagate.as_deref())?;
    let (object, located) = locate::resolve_edge_set(ctx, locators)?;
    let pick = pick_of(&located, propagate);
    let edges = expand_edges(ctx, object, &located, propagate)?;
    let theta = first_dihedral(ctx, object, &edges);
    let (setback_a, setback_b) = match (p.distance, p.distances, p.angle) {
        (Some(d), None, None) => (size("distance", d)?, size("distance", d)?),
        (None, Some([a, b]), None) => (size("distances", a)?, size("distances", b)?),
        (Some(d), None, Some(alpha)) => {
            let (d, alpha) = (size("distance", d)?, finite("angle", alpha)?);
            if alpha <= 0.0 || alpha >= PI - theta {
                return Err(CmdError::Refusal(
                    Refusal::api("angle_does_not_fit", "That angle doesn't fit this edge.")
                        .with_detail(json!({ "max": PI - theta })),
                ));
            }
            let other = d * trig::sin(alpha) / trig::sin(PI - theta - alpha);
            (d, size("the setback that distance and angle give", other)?)
        }
        _ => {
            return Err(CmdError::Params(
                "chamfer needs distance, distances, or distance with angle".into(),
            ));
        }
    };
    let primary = match &p.primary {
        None => None,
        Some(loc) => {
            let f = locate::resolve_face(ctx, loc)?;
            if f.object != object {
                return Err(CmdError::Params(
                    "primary must be a face of the edges' object".into(),
                ));
            }
            Some(f.face)
        }
    };
    let mut spec = BlendSpec {
        pick: Some(pick),
        edges,
        profile: BlendProfile::Chamfer {
            setback_a,
            setback_b,
        },
        primary,
        corners: corner_style("chamfer", p.corners.as_deref())?,
        stops: stops_of(&p.stops)?,
        handles: Vec::new(),
    };
    spec.edges = sized_edges(ctx, object, &located, propagate, &spec)?;
    let (report, _change) = ctx.doc.blend_edges(object, &spec)?;
    Ok(blend_result(ctx, object, &report))
}

// ------------------------------------------------------------- edit

/// The blend a face belongs to: `(object, blend id, kind)`, or the
/// `unknown_blend` refusal.
fn blend_of(
    ctx: &Ctx,
    locator: &Value,
) -> Result<(ObjectId, kernel::BlendId, kernel::BlendKind), CmdError> {
    let f = locate::resolve_face(ctx, locator)?;
    let obj = ctx
        .doc
        .object(f.object)
        .ok_or_else(|| unknown_entity("object"))?;
    let face = obj
        .faces()
        .get(f.face)
        .ok_or_else(|| unknown_entity("face"))?;
    match face.blend {
        Some(tag) => Ok((f.object, tag.id, tag.kind)),
        None => Err(CmdError::from(kernel::DocumentError::Blend(
            kernel::BlendError::UnknownBlend,
        ))),
    }
}

/// `hew.solid.resize_blend`: re-blends a blend's restored edges at a new
/// size or kind.
fn resize_blend(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        face: Value,
        #[serde(default)]
        radius: Option<f64>,
        #[serde(default)]
        distance: Option<f64>,
        #[serde(default)]
        distances: Option<[f64; 2]>,
        #[serde(default)]
        width: Option<f64>,
        #[serde(default)]
        profile: Option<String>,
        #[serde(default)]
        segments: Option<u32>,
    }
    let p: P = parse_params(params)?;
    if p.radius.is_some() && (p.distance.is_some() || p.distances.is_some()) {
        return Err(CmdError::Params(
            "give radius for a fillet, or distance or distances for a chamfer, not both".into(),
        ));
    }
    if p.distance.is_some() || p.distances.is_some() {
        // A chamfer has no other option: dropping one would answer ok with
        // another shape than the one asked for.
        let extra = [
            ("profile", p.profile.is_some()),
            ("width", p.width.is_some()),
            ("segments", p.segments.is_some()),
        ];
        if let Some((name, _)) = extra.iter().find(|&&(_, given)| given) {
            return Err(CmdError::Params(format!(
                "{name} does not apply to a chamfer; give distance or distances without it"
            )));
        }
    }
    let (object, blend, kind) = blend_of(ctx, &p.face)?;
    let profile = match (p.distance, p.distances) {
        (Some(d), None) => BlendProfile::Chamfer {
            setback_a: size("distance", d)?,
            setback_b: d,
        },
        (None, Some([a, b])) => BlendProfile::Chamfer {
            setback_a: size("distances", a)?,
            setback_b: size("distances", b)?,
        },
        (Some(_), Some(_)) => {
            return Err(CmdError::Params(
                "give distance or distances, not both".into(),
            ));
        }
        (None, None) => {
            // A fillet resizes as a round unless another kind is named; a
            // profile blend takes `width` with its (named) profile.
            let name = p.profile.as_deref().or(match kind {
                kernel::BlendKind::Profile => None,
                _ => Some("round"),
            });
            let Some(name) = name else {
                return Err(CmdError::Params(
                    "resizing a profile blend needs its profile name and width".into(),
                ));
            };
            fillet_profile(
                ctx,
                Some(name),
                p.radius,
                p.width,
                p.segments,
                FRAC_PI_2,
                |_| None,
            )?
        }
    };
    let (report, _change) = ctx.doc.resize_blend(object, blend, &profile)?;
    Ok(blend_result(ctx, object, &report))
}

/// `hew.solid.remove_blend`: restores the sharp edges a blend replaced.
fn remove_blend(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct P {
        face: Value,
    }
    let p: P = parse_params(params)?;
    let (object, blend, _kind) = blend_of(ctx, &p.face)?;
    let (effects, _change) = ctx.doc.remove_blend_reported(object, blend)?;
    Ok(json!({
        "object_id": public_id_of(ctx, EntityRef::Object(object)),
        "removed_blends": effects.removed.iter().map(|b| b.0).collect::<Vec<_>>(),
        "converted_blends": effects.converted.iter().map(|b| b.0).collect::<Vec<_>>(),
        "extended_blends": effects.extended.iter().map(|b| b.0).collect::<Vec<_>>(),
    }))
}
