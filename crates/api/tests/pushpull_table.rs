//! The Push/Pull outcome table: what Push/Pull does on and beside the
//! blends of every model under `corpus/curves/`, in the style of the curves
//! scoreboard (`curves_scoreboard.rs`).
//!
//! Each model gets a round, then a chamfer, at 1 mm and at 5 mm, on the
//! edges of each of its cases that build (one scenario per distinct set of
//! edges). On a deterministic sample of at most 12 blend facets and 12
//! faces beside a blend per model (flat sub-faces among the latter), a push
//! at several multiples of the blend's size is made through
//! `hew.solid.push_pull`, once on the world object and once with the model
//! inside a component at scale 1. Each push is classed as
//!
//! - `edited`: a blend facet was pushed and its blend was resized;
//! - `removed`: a blend facet was pushed and its blend is gone;
//! - `carried`: a face beside a blend was pushed and every blend came
//!   through at its size and intact;
//! - `fallback:<cause>`: a face beside a blend was pushed, the blend-aware
//!   push failed for `<cause>`, and the plain push then succeeded, leaving
//!   a blend rebuilt, resized or gone;
//! - `through`: a face beside a blend was pushed, the plain push of the
//!   solid without the blends refused, and that solid was cut or grown
//!   through with the blends carried (those whose edges the push took away
//!   are gone);
//! - `carried:bystander_lost`: the kernel's own routing says the blend-aware
//!   push worked, but the blends after it are not as they were (a blend
//!   beside the pushed face was lost on the way). It ranks with
//!   `fallback`: a row that moves to it from `carried`, `edited` or
//!   `removed` is worse;
//! - `refused:<code>`: the push was refused;
//! - `panic`: the engine panicked;
//! - `skipped`: the row could not be set up (no public id, no locator for
//!   the face, no readable blend size, or the trial shrink was refused);
//! - `broken`: the call did not answer in the API's shape;
//! - `changed:others` / `changed:<n>-><m>`: a facet push changed blends
//!   other than the one pushed, or the number of blends;
//! - `edited:wrong_size` / `edited:own_not_found`: a facet push left its
//!   blend at a size other than the one asked for, or the blend cannot be
//!   found again;
//! - `diverged:<cause>`: the API's push and the kernel's own routing
//!   disagree (the probe says `<cause>`, for example `no_blend` or an
//!   error), which is a defect to look at;
//! - `diverged:face_not_moved`: a push the API accepted for a face beside a
//!   blend (`carried` or a plain fallback) left no face where the push
//!   should have put it, and was not a through-cut. Only the pushed object
//!   and objects new since the push are searched, the matching face must
//!   overlap the old footprint, and curved or unreadable faces count only
//!   if the solids really changed;
//! - `diverged:volume_not_as_resized`: a facet push classed `edited` or
//!   `removed` whose solid did not change in the direction the resize
//!   implies (a convex blend takes material, a larger one more; a concave
//!   one adds it), judged by the total volume. A check of volume only: the
//!   shape of the facet itself is judged by the blend's size read back.
//!
//! The detail `through_cut=yes` marks a `fallback:` row whose pushed face
//! is not where the push said, because the push is deeper than the part
//! (the sharp object's push refuses too) and the API cut through: the
//! kernel's `push_pull_through` on the same object gives the same state or
//! the same volume, and the result differs from the original. A through-cut
//! leaves the blend as ordinary geometry (its record is gone), which is why
//! its blend reads not intact afterwards. A `carried` row is never a
//! through-cut.
//!
//! Distances are multiples of the blend's depth for a facet (the pull that
//! takes its size to zero, measured by a trial shrink; two boundary rows,
//! `-1+0.5um` and `-1+2um`, leave 0.5 and 2 micrometers) and of the smallest
//! bordering blend's size for a neighbor.
//! For a facet NEGATIVE SHRINKS the blend, whatever its kind: the sign the
//! kernel takes is read per blend by a probe (a convex blend shrinks under
//! a positive distance, a concave one grows) and the multiple is mapped to
//! it. For a neighbor the sign is the API's: negative pushes into the
//! solid.
//!
//! The table is `corpus/curves/PUSHPULL.tsv`. This test fails when a fresh
//! run differs from it and says which rows got worse; `scripts/pushpull-table.sh`
//! rewrites it and prints the same comparison.
#![cfg(hew_preview)]

use kernel::{Document, EntityRef, FaceId, ObjectId, PushSite};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

mod common;
use common::*;

/// Most facets and most neighbor faces sampled per model.
const SAMPLE: usize = 12;
/// Models whose blends are slow to rebuild (a swept round around a faceted
/// seam takes about half a second a push in the debug build) sample fewer
/// faces, so the whole run stays under two minutes. The distances are never
/// reduced.
const HEAVY: [(&str, usize); 1] = [("faceted-plinth-seam", 2)];
/// Blend sizes of the scenarios, in meters.
const SIZES: [(&str, f64); 2] = [("1mm", 1e-3), ("5mm", 5e-3)];
/// Facet multiples of the blend's DEPTH (the pull that takes its size to
/// exactly zero), negative shrinking. The size is linear in the pull, so a
/// multiple `m` leaves `size * (1 + m)` for every kind and corner angle. The
/// two boundary rows are `None` here: they are set by what is left (0.5 and
/// 2 micrometers) and labeled `-1+0.5um` and `-1+2um`.
const FACET_MULTIPLES: [Option<f64>; 6] =
    [Some(-1.5), None, None, Some(-0.5), Some(0.5), Some(2.0)];

/// The facet multiples with their labels, for a blend of the given size.
fn facet_multiples(size: f64) -> Vec<(f64, String)> {
    FACET_MULTIPLES
        .iter()
        .enumerate()
        .map(|(i, m)| match m {
            Some(m) => (*m, format!("{m}")),
            None if i == 1 => (-(1.0 - LEFT_BELOW / size), LABEL_BELOW.to_string()),
            None => (-(1.0 - LEFT_ABOVE / size), LABEL_ABOVE.to_string()),
        })
        .collect()
}
/// What the two boundary rows leave of the blend, in meters.
const LEFT_BELOW: f64 = 0.5e-6;
const LEFT_ABOVE: f64 = 2e-6;
const LABEL_BELOW: &str = "-1+0.5um";
const LABEL_ABOVE: &str = "-1+2um";
/// Neighbor multiples of the blend size, API sign (negative pushes in).
const NEIGHBOR_MULTIPLES: [f64; 6] = [-10.0, -2.0, -0.5, 0.5, 2.0, 10.0];

// ----------------------------------------------------------------- state

fn mm(v: f64) -> String {
    let s = format!("{:.4}", v * 1e3);
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    if s == "-0" || s.is_empty() {
        "0".into()
    } else {
        s
    }
}

/// Every blend on every live object: size (`-1` when unreadable), intact.
fn blends(doc: &Document) -> Vec<(f64, bool)> {
    let mut out = Vec::new();
    for id in doc.live_object_ids() {
        for f in doc.blend_features(id).unwrap_or_default() {
            out.push((f.size.unwrap_or(-1.0), f.intact));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    out
}

fn rewind(s: &mut Session, depth: usize, hash: u64) -> bool {
    while s.doc.undo_depth() > depth {
        if s.doc.undo().is_err() {
            return false;
        }
    }
    s.doc.undo_depth() == depth && s.doc.state_hash() == hash
}

/// The name of a nested error: `Blend/RadiusTooLarge`, from its `Debug`.
fn error_name(e: &dyn std::fmt::Debug) -> String {
    let text = format!("{e:?}");
    let mut parts = Vec::new();
    let mut rest = text.as_str();
    loop {
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        if end == 0 {
            break;
        }
        parts.push(&rest[..end]);
        match rest[end..].strip_prefix('(') {
            Some(inner) => rest = inner,
            None => break,
        }
    }
    parts.join("/")
}

// ------------------------------------------------------------ candidates

#[derive(Clone, Copy, PartialEq, Debug)]
enum FaceKind {
    Facet,
    Neighbor,
    Subface,
}

impl FaceKind {
    fn name(self) -> &'static str {
        match self {
            FaceKind::Facet => "facet",
            FaceKind::Neighbor => "neighbor",
            FaceKind::Subface => "subface",
        }
    }
}

#[derive(Clone)]
struct Candidate {
    kind: FaceKind,
    object: ObjectId,
    face: FaceId,
    /// The face's vertex average in millimeters, the row's name for it.
    key: String,
    /// Candidate points inside the face, to name it to a locator.
    points: Vec<[f64; 3]>,
}

/// Whether `q` (on the face's plane) is inside the outer ring and outside
/// every hole.
fn in_face(outer: &[kernel::Point3], holes: &[Vec<kernel::Point3>], q: [f64; 3]) -> bool {
    // Newell normal picks the plane to project on.
    let (mut nx, mut ny, mut nz) = (0.0f64, 0.0f64, 0.0f64);
    for i in 0..outer.len() {
        let (a, b) = (outer[i], outer[(i + 1) % outer.len()]);
        nx += (a.y - b.y) * (a.z + b.z);
        ny += (a.z - b.z) * (a.x + b.x);
        nz += (a.x - b.x) * (a.y + b.y);
    }
    let drop = if nx.abs() >= ny.abs() && nx.abs() >= nz.abs() {
        0
    } else if ny.abs() >= nz.abs() {
        1
    } else {
        2
    };
    let flat = |p: [f64; 3]| match drop {
        0 => (p[1], p[2]),
        1 => (p[0], p[2]),
        _ => (p[0], p[1]),
    };
    let inside = |ring: &[kernel::Point3]| {
        let (qx, qy) = flat(q);
        let mut odd = false;
        for i in 0..ring.len() {
            let a = flat([ring[i].x, ring[i].y, ring[i].z]);
            let b = flat([
                ring[(i + 1) % ring.len()].x,
                ring[(i + 1) % ring.len()].y,
                ring[(i + 1) % ring.len()].z,
            ]);
            if (a.1 > qy) != (b.1 > qy) && qx < a.0 + (qy - a.1) / (b.1 - a.1) * (b.0 - a.0) {
                odd = !odd;
            }
        }
        odd
    };
    inside(outer) && !holes.iter().any(|h| inside(h))
}

fn candidates(doc: &Document) -> (Vec<Candidate>, Vec<Candidate>) {
    let (mut facets, mut neighbors) = (Vec::new(), Vec::new());
    for object in doc.live_object_ids() {
        let Some(obj) = doc.object(object) else {
            continue;
        };
        for (face, f) in obj.faces() {
            let kind = if obj.blend_of_face(face).is_some() {
                FaceKind::Facet
            } else if obj.face_borders_blend(face) {
                if obj.is_flat_sub_face(face) {
                    FaceKind::Subface
                } else {
                    FaceKind::Neighbor
                }
            } else {
                continue;
            };
            let pts: Vec<kernel::Point3> = obj.loop_positions(f.outer_loop).collect();
            let avg = |ps: &[kernel::Point3]| {
                let k = ps.len().max(1) as f64;
                [
                    ps.iter().map(|p| p.x).sum::<f64>() / k,
                    ps.iter().map(|p| p.y).sum::<f64>() / k,
                    ps.iter().map(|p| p.z).sum::<f64>() / k,
                ]
            };
            let c = avg(&pts);
            let holes: Vec<Vec<kernel::Point3>> = f
                .inner_loops
                .iter()
                .map(|&l| obj.loop_positions(l).collect())
                .collect();
            let area_centroid = api::geom::face_centroid(&pts, &holes);
            let mut points = vec![c, [area_centroid.x, area_centroid.y, area_centroid.z]];
            for i in 0..pts.len() {
                let tri = [
                    pts[(i + pts.len() - 1) % pts.len()],
                    pts[i],
                    pts[(i + 1) % pts.len()],
                ];
                points.push(avg(&tri));
            }
            for i in 1..pts.len().saturating_sub(1) {
                points.push(avg(&[pts[0], pts[i], pts[i + 1]]));
            }
            // Inside a face with holes the points above can all land in a
            // hole or outside: pull each outer vertex toward the area
            // centroid and keep what is inside the face, holes excluded.
            for frac in [0.05, 0.15, 0.3] {
                for p in &pts {
                    let q = [
                        p.x + frac * (area_centroid.x - p.x),
                        p.y + frac * (area_centroid.y - p.y),
                        p.z + frac * (area_centroid.z - p.z),
                    ];
                    if in_face(&pts, &holes, q) {
                        points.push(q);
                    }
                }
            }
            let z = |v: f64| if (v * 1e3).abs() < 5e-5 { 0.0 } else { v * 1e3 };
            let key = format!("{:.4},{:.4},{:.4}", z(c[0]), z(c[1]), z(c[2]));
            let cand = Candidate {
                kind,
                object,
                face,
                key,
                points,
            };
            match kind {
                FaceKind::Facet => facets.push(cand),
                _ => neighbors.push(cand),
            }
        }
    }
    let by_key = |v: &mut Vec<Candidate>| {
        v.sort_by(|a, b| a.key.cmp(&b.key));
        v.dedup_by(|a, b| a.key == b.key);
    };
    by_key(&mut facets);
    by_key(&mut neighbors);
    // Flat sub-faces and the rest alternate, so a sample takes both where
    // both exist.
    let (subs, rest): (Vec<_>, Vec<_>) = neighbors
        .into_iter()
        .partition(|c| c.kind == FaceKind::Subface);
    let mut mixed = Vec::new();
    let (mut a, mut b) = (subs.into_iter(), rest.into_iter());
    loop {
        match (a.next(), b.next()) {
            (None, None) => break,
            (x, y) => {
                mixed.extend(x);
                mixed.extend(y);
            }
        }
    }
    (facets, mixed)
}

/// Where a pushed face stood before the push: its plane, ring and holes,
/// or a cylinder's radius, so the result can be checked for a face that
/// really moved.
struct FaceBefore {
    point: kernel::Point3,
    normal: kernel::Vec3,
    radius: Option<f64>,
    /// The surface is neither a plane nor a cylinder.
    other_surface: bool,
    outer: Vec<kernel::Point3>,
    holes: Vec<Vec<kernel::Point3>>,
}

impl FaceBefore {
    fn of(doc: &Document, object: ObjectId, face: FaceId) -> Option<FaceBefore> {
        let obj = doc.object(object)?;
        let f = obj.faces().get(face)?;
        let outer: Vec<kernel::Point3> = obj.loop_positions(f.outer_loop).collect();
        let point = *outer.first()?;
        let holes = f
            .inner_loops
            .iter()
            .map(|&l| obj.loop_positions(l).collect())
            .collect();
        let (radius, other_surface) = match f.surface {
            None => (None, false),
            Some(kernel::SurfaceRef::Cylinder { radius, .. }) => (Some(radius), false),
            Some(_) => (None, true),
        };
        Some(FaceBefore {
            point,
            normal: f.plane.normal(),
            radius,
            other_surface,
            outer,
            holes,
        })
    }
}

/// The enclosed volume of every live object together; `None` when one is
/// open.
fn total_volume(doc: &Document) -> Option<f64> {
    doc.live_object_ids()
        .into_iter()
        .map(|id| doc.object(id).and_then(|o| o.volume()))
        .sum::<Option<f64>>()
}

/// Whether two volumes differ by more than rounding.
fn volume_differs(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() > 1e-9 * a.abs().max(b.abs()),
        _ => false,
    }
}

/// Whether the face pushed by `distance` stands where it should now. Only
/// the pushed object and the objects the push made new are searched, and a
/// matching face must overlap the old footprint (shifted along the normal),
/// so a coincident plane elsewhere, or a step or recess, does not count. A
/// face of a curved surface that is not a plane or a cylinder, a cylinder,
/// and a face that could not be read before the push count only when the
/// push really changed the solids (their volume or their number).
fn face_moved(
    before: &Option<FaceBefore>,
    doc: &Document,
    pushed: ObjectId,
    ids_before: &[ObjectId],
    distance: f64,
    vol_before: Option<f64>,
) -> bool {
    let live = doc.live_object_ids();
    let changed = live.len() != ids_before.len()
        || !live.iter().all(|i| ids_before.contains(i))
        || volume_differs(vol_before, total_volume(doc));
    let Some(b) = before else {
        return changed;
    };
    if b.other_surface {
        return changed;
    }
    let tol = 1e-7;
    let shifted = |p: kernel::Point3, by: f64| p + b.normal * by;
    let candidates = live
        .into_iter()
        .filter(|id| *id == pushed || !ids_before.contains(id))
        .filter_map(|id| doc.object(id));
    for obj in candidates {
        for f in obj.faces().values() {
            match (b.radius, f.surface) {
                (Some(r), Some(kernel::SurfaceRef::Cylinder { radius, .. })) => {
                    if ((radius - r).abs() - distance.abs()).abs() < tol && changed {
                        return true;
                    }
                }
                (None, None) => {
                    if !f.plane.normal().approx_eq(b.normal, 1e-6)
                        || f.plane.signed_distance(shifted(b.point, distance)).abs() >= tol
                    {
                        continue;
                    }
                    let ring: Vec<kernel::Point3> = obj.loop_positions(f.outer_loop).collect();
                    if ring.is_empty() {
                        continue;
                    }
                    let centroid = |ps: &[kernel::Point3]| {
                        let k = ps.len() as f64;
                        kernel::Point3::new(
                            ps.iter().map(|p| p.x).sum::<f64>() / k,
                            ps.iter().map(|p| p.y).sum::<f64>() / k,
                            ps.iter().map(|p| p.z).sum::<f64>() / k,
                        )
                    };
                    let q = |p: kernel::Point3| [p.x, p.y, p.z];
                    let new_in_old =
                        in_face(&b.outer, &b.holes, q(shifted(centroid(&ring), -distance)));
                    let old_in_new = in_face(&ring, &[], q(shifted(centroid(&b.outer), distance)));
                    let shared_corner = ring.iter().any(|n| {
                        b.outer
                            .iter()
                            .any(|o| shifted(*o, distance).approx_eq(*n, tol))
                    });
                    if new_in_old || old_in_new || shared_corner {
                        return true;
                    }
                }
                _ => {}
            }
        }
    }
    false
}

/// The key of one face, as `candidates` names it.
fn face_key(obj: &kernel::Object, face: FaceId) -> Option<String> {
    let f = obj.faces().get(face)?;
    let pts: Vec<kernel::Point3> = obj.loop_positions(f.outer_loop).collect();
    let k = pts.len().max(1) as f64;
    let z = |v: f64| if (v * 1e3).abs() < 5e-5 { 0.0 } else { v * 1e3 };
    Some(format!(
        "{:.4},{:.4},{:.4}",
        z(pts.iter().map(|p| p.x).sum::<f64>() / k),
        z(pts.iter().map(|p| p.y).sum::<f64>() / k),
        z(pts.iter().map(|p| p.z).sum::<f64>() / k)
    ))
}

/// Where a candidate is now: where it was when the document still holds
/// it there, else found again by its key (face ids are not trusted across
/// an undo).
fn find(doc: &Document, was: &Candidate) -> Option<Candidate> {
    if doc
        .object(was.object)
        .and_then(|o| face_key(o, was.face))
        .is_some_and(|k| k == was.key)
    {
        return Some(was.clone());
    }
    let (f, n) = candidates(doc);
    let list = if was.kind == FaceKind::Facet { f } else { n };
    list.into_iter().find(|c| c.key == was.key)
}

// ------------------------------------------------------------- scenarios

struct Scenario {
    /// The case the edges came from, its `-round` or `-chamfer` dropped.
    case: String,
    kind: &'static str,
    size_label: &'static str,
    size: f64,
    before: Vec<Frame>,
    params: Value,
    /// The largest uniform blend size the corpus case says fits its edges.
    fits_to: Option<f64>,
    /// `fits_to` is a stand-in (`never_above`, or another case's bound).
    fits_approx: bool,
}

/// The smallest `fits_to` among the cases that share one edge set. A set
/// whose cases name none stands in with their `never_above`, and failing
/// that with the smallest `fits_to` of the model's other cases (the plinth's
/// click-picked seam is the loop-picked seam's edges, which carry the bound).
fn fits_to_of(model: &Model, key: &str) -> (Option<f64>, bool) {
    let smallest = |values: Vec<f64>| {
        values
            .into_iter()
            .fold(None, |a: Option<f64>, v| Some(a.map_or(v, |a| a.min(v))))
    };
    let group: Vec<&Case> = model
        .cases
        .iter()
        .filter(|case| {
            let before: String = case
                .before
                .iter()
                .map(|f| format!("{}{}", f.method, f.params))
                .collect();
            format!("{before}|{}", case.params) == key
        })
        .collect();
    if let Some(v) = smallest(
        group
            .iter()
            .filter_map(|c| c.fits_to.as_deref().and_then(parse_length))
            .collect(),
    ) {
        return (Some(v), false);
    }
    let stand_in = smallest(
        group
            .iter()
            .filter_map(|c| c.never_above.as_deref().and_then(parse_length))
            .collect(),
    )
    .or_else(|| {
        smallest(
            model
                .cases
                .iter()
                .filter_map(|c| c.fits_to.as_deref().and_then(parse_length))
                .collect(),
        )
    });
    (stand_in, true)
}

fn scenarios(name: &str, model: &Model) -> Vec<Scenario> {
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    let mut out = Vec::new();
    for case in &model.cases {
        let before: String = case
            .before
            .iter()
            .map(|f| format!("{}{}", f.method, f.params))
            .collect();
        let key = format!("{before}|{}", case.params);
        if seen.contains_key(&key) {
            continue;
        }
        let stripped = case
            .id
            .strip_suffix("-round")
            .or_else(|| case.id.strip_suffix("-chamfer"))
            .unwrap_or(&case.id)
            .to_string();
        let label = if seen.values().any(|v| *v == stripped) {
            case.id.clone()
        } else {
            stripped
        };
        assert!(
            !seen.values().any(|v| *v == label),
            "{name}: two cases are named {label:?}"
        );
        seen.insert(key.clone(), label.clone());
        let fits = fits_to_of(model, &key);
        for kind in ["round", "chamfer"] {
            for (size_label, size) in SIZES {
                out.push(Scenario {
                    case: label.clone(),
                    kind,
                    size_label,
                    size,
                    before: case.before.clone(),
                    params: case.params.clone(),
                    fits_to: fits.0,
                    fits_approx: fits.1,
                });
            }
        }
    }
    out
}

/// Applies the scenario to a session that holds the built model. `None`
/// when it does not build.
fn apply(s: &mut Session, sc: &Scenario) -> Option<()> {
    for frame in &sc.before {
        if !matches!(s.frame(frame), Called::Ok(_)) {
            return None;
        }
    }
    let mut params = substitute(&sc.params, &s.labels).ok()?;
    let (method, key) = match sc.kind {
        "round" => ("hew.solid.fillet", "radius"),
        _ => ("hew.solid.chamfer", "distance"),
    };
    params.as_object_mut()?.insert(key.into(), json!(sc.size));
    matches!(s.call(method, params), Called::Ok(_)).then_some(())
}

/// Runs `f` on its own thread, as the scoreboard does, so a panic in the
/// engine is caught at the join and nothing the engine keeps per thread
/// outlives the call.
fn isolated<T: Send>(f: impl FnOnce() -> T + Send) -> Result<T, String> {
    std::thread::scope(|scope| scope.spawn(f).join()).map_err(|payload| {
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or("no message");
        let line = message.lines().next().unwrap_or_default();
        line.chars().take(100).collect()
    })
}

// ------------------------------------------------------------------ rows

#[derive(Clone, PartialEq, Debug)]
struct Row {
    model: String,
    case: String,
    kind: String,
    size: String,
    face_kind: String,
    face: String,
    distance: String,
    site: String,
    outcome: String,
    detail: String,
}

/// The suffix of an outcome the blend-aware push reported as worked while
/// the blends after it are not as they were.
const BYSTANDER_LOST: &str = ":bystander_lost";

const HEADER: &str = "model\tcase\tkind\tsize\tface_kind\tface\tdistance\tsite\toutcome\tdetail";

impl Row {
    fn key(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}",
            self.model,
            self.case,
            self.kind,
            self.size,
            self.face_kind,
            self.face,
            self.distance,
            self.site
        )
    }
    fn id(&self) -> String {
        format!(
            "{}/{} {} {} {} {} at {} in {}",
            self.model,
            self.case,
            self.kind,
            self.size,
            self.face_kind,
            self.face,
            self.distance,
            self.site
        )
    }
    /// 2: edited, removed or carried; 1: fell back and the plain push
    /// worked; 0: refused or panicked.
    fn rank(&self) -> u8 {
        match self.outcome.as_str() {
            "edited" | "removed" | "carried" | "through" => 2,
            o if o.ends_with(BYSTANDER_LOST) || o.starts_with("fallback:") => 1,
            _ => 0,
        }
    }
    fn line(&self) -> String {
        [
            &self.model,
            &self.case,
            &self.kind,
            &self.size,
            &self.face_kind,
            &self.face,
            &self.distance,
            &self.site,
            &self.outcome,
            &self.detail,
        ]
        .map(|f| f.replace(['\t', '\r', '\n'], " "))
        .join("\t")
    }
    fn parse(line: &str) -> Option<Row> {
        let f: Vec<&str> = line.split('\t').collect();
        (f.len() == 10).then(|| Row {
            model: f[0].into(),
            case: f[1].into(),
            kind: f[2].into(),
            size: f[3].into(),
            face_kind: f[4].into(),
            face: f[5].into(),
            distance: f[6].into(),
            site: f[7].into(),
            outcome: f[8].into(),
            detail: f[9].into(),
        })
    }
}

/// The distinct sizes of `after`, for a row's detail.
fn after_text(after: &[(f64, bool)]) -> String {
    if after.is_empty() {
        return "blends=0".into();
    }
    let mut sizes: Vec<String> = after
        .iter()
        .map(|b| if b.0 < 0.0 { "?".into() } else { mm(b.0) })
        .collect();
    sizes.dedup();
    let sizes = if sizes.len() > 3 {
        format!("{}..{}", sizes[0], sizes[sizes.len() - 1])
    } else {
        sizes.join(",")
    };
    let loose = after.iter().filter(|b| !b.1).count();
    let mut out = format!("blends={} size={sizes}mm", after.len());
    if loose > 0 {
        let _ = write!(out, " not_intact={loose}");
    }
    out
}

fn same_sizes(a: &[(f64, bool)], b: &[(f64, bool)]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| (x.0 - y.0).abs() <= 1e-6 * x.0.abs().max(1e-9) && x.1 == y.1)
}

/// What kernel's own routing says for the same push, for the cause of a
/// fallback or a refusal. Run on a state the document has been rewound to.
fn probe(s: &mut Session, c: &Candidate, distance: f64) -> (String, u64) {
    let site = match s.doc.object_owner_component(c.object) {
        Some(component) => PushSite::Definition { component },
        None => PushSite::World,
    };
    let word = match s.doc.push_pull_near_blend(site, c.object, c.face, distance) {
        Ok(kernel::BlendPush::Edited(_)) => "edited".into(),
        Ok(kernel::BlendPush::Carried(_)) => "carried".into(),
        Ok(kernel::BlendPush::Through(..)) => "through".into(),
        Ok(kernel::BlendPush::NoBlend) => "no_blend".into(),
        Ok(kernel::BlendPush::Fallback(e)) => format!("fallback:{}", error_name(&e)),
        Err(e) => format!("err:{}", error_name(&e)),
    };
    // The state the probe's own push left, for the comparison with the
    // API's push.
    (word, s.doc.state_hash())
}

/// Every blend on every live object with its identity: (object, blend)
/// key, size (`-1` when unreadable), intact.
fn blend_rows(doc: &Document) -> Vec<((ObjectId, kernel::BlendId), f64, bool)> {
    let mut out = Vec::new();
    for id in doc.live_object_ids() {
        for f in doc.blend_features(id).unwrap_or_default() {
            out.push(((id, f.id), f.size.unwrap_or(-1.0), f.intact));
        }
    }
    out
}

/// Distance from `q` to the segment `a`-`b`.
fn distance_to_segment(q: [f64; 3], a: kernel::Point3, b: kernel::Point3) -> f64 {
    let ab = [b.x - a.x, b.y - a.y, b.z - a.z];
    let aq = [q[0] - a.x, q[1] - a.y, q[2] - a.z];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
    let t = if len2 > 0.0 {
        ((aq[0] * ab[0] + aq[1] * ab[1] + aq[2] * ab[2]) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let d = [aq[0] - t * ab[0], aq[1] - t * ab[1], aq[2] - t * ab[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

/// Whether `q` lies on an edge of `ring`. A point on an edge is shared by
/// two faces (or by a face and a hole), so it cannot name either one.
fn on_ring_edge(ring: &[kernel::Point3], q: [f64; 3]) -> bool {
    (0..ring.len()).any(|i| distance_to_segment(q, ring[i], ring[(i + 1) % ring.len()]) < 1e-9)
}

/// The face of `obj` (a sharp object) that holds one of `points`: not a
/// blend face, coplanar with the point, the point strictly inside it.
fn face_holding(obj: &kernel::Object, points: &[[f64; 3]]) -> Option<FaceId> {
    for q in points {
        // A point on the ring of a hole names no face: the hole's edge is
        // shared with the face around it, and the lookup cannot tell them
        // apart. The point is skipped for every face.
        let mut on_hole = false;
        for (_, f) in obj.faces() {
            for &l in f.inner_loops.iter() {
                let ring: Vec<kernel::Point3> = obj.loop_positions(l).collect();
                on_hole |= on_ring_edge(&ring, *q);
            }
        }
        if on_hole {
            continue;
        }
        for (id, f) in obj.faces() {
            if obj.blend_of_face(id).is_some() {
                continue;
            }
            let outer: Vec<kernel::Point3> = obj.loop_positions(f.outer_loop).collect();
            if outer.len() < 3 {
                continue;
            }
            let (mut nx, mut ny, mut nz) = (0.0f64, 0.0f64, 0.0f64);
            for i in 0..outer.len() {
                let (a, b) = (outer[i], outer[(i + 1) % outer.len()]);
                nx += (a.y - b.y) * (a.z + b.z);
                ny += (a.z - b.z) * (a.x + b.x);
                nz += (a.x - b.x) * (a.y + b.y);
            }
            let len = (nx * nx + ny * ny + nz * nz).sqrt();
            if len < 1e-18 {
                continue;
            }
            let p0 = outer[0];
            let dist = ((q[0] - p0.x) * nx + (q[1] - p0.y) * ny + (q[2] - p0.z) * nz) / len;
            if dist.abs() > 1e-7 {
                continue;
            }
            let holes: Vec<Vec<kernel::Point3>> = f
                .inner_loops
                .iter()
                .map(|&l| obj.loop_positions(l).collect())
                .collect();
            if in_face(&outer, &holes, *q) {
                return Some(id);
            }
        }
    }
    None
}

/// One blend taken off by [`restore_all`]: id, kind, size, restored edges.
type Taken = (
    kernel::BlendId,
    kernel::BlendKind,
    Option<f64>,
    Vec<kernel::EdgeId>,
);

/// `start` with every blend taken off, latest first, and what was taken
/// (earliest first).
fn restore_all(start: &kernel::Object) -> Result<(kernel::Object, Vec<Taken>), String> {
    let mut feats = start.blend_features();
    feats.sort_by_key(|f| f.id);
    let mut cur = start.clone();
    let mut records = Vec::new();
    for f in feats.iter().rev() {
        match cur.remove_blend_for_test(f.id) {
            Ok((next, edges)) => {
                records.push((f.id, f.kind, f.size, edges));
                cur = next;
            }
            Err(e) => return Err(format!("restore_{}", error_name(&e))),
        }
    }
    records.reverse();
    Ok((cur, records))
}

/// The same push on the sharp object (every blend taken off): `sharp=ok`
/// or `sharp=refused:<error>`. A refusal here means the pull is longer
/// than the gap it crosses, blends or not.
fn sharp_push(start: &kernel::Object, points: &[[f64; 3]], distance: f64) -> String {
    let Ok((mut cur, _)) = restore_all(start) else {
        return "sharp=n/a".into();
    };
    let Some(face) = face_holding(&cur, points) else {
        return "sharp=n/a".into();
    };
    match cur.push_pull(face, distance) {
        Ok(_) => "sharp=ok".into(),
        Err(e) => format!("sharp=refused:{}", error_name(&e)),
    }
}

/// A FRESH blend of the same kind and size on the same edges, on the
/// geometry the push leaves: every blend of `start` is taken off (latest
/// first), `push` (the face's points and the distance) is made on the
/// sharp object, and the blends are made again, earliest first, as fresh
/// fillets or chamfers of the same edges at the same sizes (`resize` gives
/// one blend another size). The answer is for a row's detail:
/// `fresh=builds`, `fresh=named_limit:<limit>` (the blend refuses with a
/// size limit it names), `fresh=obstructed`, `fresh=generic:<refusal>` (it
/// refuses with a code that names no limit), or `fresh=n/a:<why>`.
fn fresh_blend(
    start: &kernel::Object,
    push: Option<(&[[f64; 3]], f64)>,
    resize: Option<(kernel::BlendId, f64)>,
) -> String {
    let (mut cur, records) = match restore_all(start) {
        Ok(r) => r,
        Err(why) => return format!("fresh=n/a:{why}"),
    };
    if let Some((points, distance)) = push {
        let Some(face) = face_holding(&cur, points) else {
            return "fresh=n/a:face_not_found".into();
        };
        if let Err(e) = cur.push_pull(face, distance) {
            return format!("fresh=n/a:sharp_push_{}", error_name(&e));
        }
    }
    let mut dropped = 0usize;
    let mut built = String::new();
    for (id, kind, size, edges) in &records {
        let size = match resize {
            Some((r, v)) if r == *id => v,
            _ => match size {
                Some(v) => *v,
                None => return "fresh=n/a:no_size".into(),
            },
        };
        let live: Vec<kernel::EdgeId> = edges
            .iter()
            .copied()
            .filter(|e| cur.edges().contains_key(*e))
            .collect();
        dropped += edges.len() - live.len();
        if live.is_empty() {
            return "fresh=n/a:edges_unmapped".into();
        }
        let profile = match kind {
            kernel::BlendKind::Fillet => kernel::BlendProfile::Round {
                radius: size,
                segments: api::geom::arc_segments(size, std::f64::consts::FRAC_PI_2),
            },
            kernel::BlendKind::Chamfer => kernel::BlendProfile::Chamfer {
                setback_a: size,
                setback_b: size,
            },
            kernel::BlendKind::Profile => return "fresh=n/a:profile_blend".into(),
        };
        let spec = kernel::BlendSpec {
            pick: None,
            edges: live,
            profile,
            primary: None,
            corners: kernel::CornerStyle::default(),
            stops: None,
            handles: Vec::new(),
        };
        let at = |s: f64| {
            let mut sp = spec.clone();
            sp.profile = match kind {
                kernel::BlendKind::Fillet => kernel::BlendProfile::Round {
                    radius: s,
                    segments: api::geom::arc_segments(s, std::f64::consts::FRAC_PI_2),
                },
                _ => kernel::BlendProfile::Chamfer {
                    setback_a: s,
                    setback_b: s,
                },
            };
            match cur.blend_edges(&sp) {
                Ok((n, _)) => format!(
                    "ok(valid={} wt={:?} vol={:?})",
                    n.validate().is_ok(),
                    n.watertight(),
                    n.volume().map(|v| v * 1e9)
                ),
                Err(e) => format!("{e:?}"),
            }
        };
        let probe = |e: &kernel::BlendError| {
            let mut out = format!(
                "<kind={kind:?} asked={size} edges={} err={e:?}",
                spec.edges.len()
            );
            if let kernel::BlendError::RadiusTooLarge { max, .. } = e
                && *max > 0.0
            {
                out += &format!(" at_max*0.999={}", at(max * 0.999));
            }
            for f in [0.9, 0.5, 0.2, 0.05, 0.01] {
                out += &format!(" x{f}={}", at(size * f));
            }
            out += &format!(" maxq={:?}>", cur.max_blend_size(&spec));
            out
        };
        match cur.blend_edges(&spec) {
            Ok((next, _)) => {
                built += &format!(
                    " [kind={kind:?} size={size} edges={} before_vol={:?} after_vol={:?} valid={} wt={:?}]",
                    spec.edges.len(),
                    cur.volume().map(|v| v * 1e9),
                    next.volume().map(|v| v * 1e9),
                    next.validate().is_ok(),
                    next.watertight()
                );
                cur = next
            }
            Err(
                e @ (kernel::BlendError::RadiusTooLarge { .. }
                | kernel::BlendError::ProfileTooWide { .. }),
            ) => {
                return format!("fresh=named_limit:{} {}", error_name(&e), probe(&e));
            }
            Err(e @ kernel::BlendError::Obstructed { .. }) => {
                return format!("fresh=obstructed {}", probe(&e));
            }
            Err(e) => return format!("fresh=generic:{} {}", error_name(&e), probe(&e)),
        }
    }
    if dropped > 0 {
        format!("fresh=builds edges_unmapped={dropped}")
    } else {
        format!("fresh=builds{built}")
    }
}

struct Ctx<'a> {
    model: &'a str,
    sc: &'a Scenario,
    /// Per facet key: whether a positive distance shrinks (the kernel's
    /// convention for a convex blend), the blend's depth and its size, in meters.
    /// `None` when the trial shrink was refused.
    facets: BTreeMap<String, Option<(bool, f64, f64)>>,
    /// The fresh-blend answers by face and distance: the geometry is the
    /// same at both sites, and the probe is the slow part of a push.
    fresh: std::cell::RefCell<BTreeMap<String, String>>,
}

/// One push, classed.
#[allow(clippy::too_many_arguments)]
fn one_push(
    s: &mut Session,
    scenario_depth: usize,
    scenario_hash: u64,
    labels: &BTreeMap<String, Value>,
    rebuild: &dyn Fn() -> Session,
    ctx: &Ctx,
    c: &Candidate,
    multiple: f64,
    label: &str,
    site: &str,
) -> Row {
    let mut row = Row {
        model: ctx.model.into(),
        case: ctx.sc.case.clone(),
        kind: ctx.sc.kind.into(),
        size: ctx.sc.size_label.into(),
        face_kind: c.kind.name().into(),
        face: c.key.clone(),
        distance: label.into(),
        site: site.into(),
        outcome: String::new(),
        detail: String::new(),
    };
    let is_facet = c.kind == FaceKind::Facet;
    let before = blends(&s.doc);
    let rows_before = blend_rows(&s.doc);
    let own_id = s
        .doc
        .object(c.object)
        .and_then(|o| o.blend_of_face(c.face))
        .filter(|_| is_facet);
    let mut api_hash: Option<u64> = None;
    let mut crash_msg = String::new();
    // The size the multiple is of: for a neighbor the smallest blend beside
    // the face; for a facet the blend's depth, measured by a trial shrink.
    let mut wall_other = 0.0f64;
    let size = if is_facet {
        match ctx.facets.get(&c.key).copied().flatten() {
            Some((_, depth, _)) => depth,
            None => {
                row.outcome = "skipped".into();
                row.detail = "the trial shrink was refused".into();
                return row;
            }
        }
    } else {
        let obj = s.doc.object(c.object).expect("live");
        let mut ids = Vec::new();
        let feats = s.doc.blend_features(c.object).unwrap_or_default();
        let f = &obj.faces()[c.face];
        for l in std::iter::once(f.outer_loop).chain(f.inner_loops.iter().copied()) {
            for h in obj.loop_half_edges(l) {
                if let Some(t) = obj.half_edges()[h].twin {
                    let g = obj.loops()[obj.half_edges()[t].loop_id].face;
                    if let Some(id) = obj.blend_of_face(g) {
                        ids.push(id);
                    }
                }
            }
        }
        feats
            .iter()
            .filter(|f| ids.contains(&f.id))
            .filter_map(|f| f.size)
            .filter(|v| v.is_finite() && *v > 0.0)
            .fold(f64::INFINITY, f64::min)
    };
    if !size.is_finite() || size <= 0.0 {
        row.outcome = "skipped".into();
        row.detail = "no readable blend size".into();
        return row;
    }
    // For a facet: the blend's size now, and the largest other blend on a
    // wall beside it, for the fits_to classification of a refusal.
    let mut own_size = 0.0f64;
    if is_facet {
        let obj = s.doc.object(c.object).expect("live");
        let own = obj.blend_of_face(c.face);
        let feats = s.doc.blend_features(c.object).unwrap_or_default();
        let size_of = |id| {
            feats
                .iter()
                .find(|f| f.id == id)
                .and_then(|f| f.size)
                .unwrap_or(0.0)
        };
        own_size = own.map_or(0.0, size_of);
        let face = &obj.faces()[c.face];
        let mut walls = Vec::new();
        for l in std::iter::once(face.outer_loop).chain(face.inner_loops.iter().copied()) {
            for h in obj.loop_half_edges(l) {
                if let Some(t) = obj.half_edges()[h].twin {
                    let g = obj.loops()[obj.half_edges()[t].loop_id].face;
                    if obj.blend_of_face(g).is_none() {
                        walls.push(g);
                    }
                }
            }
        }
        for w in walls {
            let wf = &obj.faces()[w];
            for l in std::iter::once(wf.outer_loop).chain(wf.inner_loops.iter().copied()) {
                for h in obj.loop_half_edges(l) {
                    if let Some(t) = obj.half_edges()[h].twin {
                        let g = obj.loops()[obj.half_edges()[t].loop_id].face;
                        if let Some(id) = obj.blend_of_face(g).filter(|id| Some(*id) != own) {
                            wall_other = wall_other.max(size_of(id));
                        }
                    }
                }
            }
        }
    }
    let distance = if is_facet {
        match ctx.facets.get(&c.key).copied().flatten() {
            Some((false, ..)) => multiple * size,
            // The kernel's convex convention, also the default.
            _ => -multiple * size,
        }
    } else {
        multiple * size
    };
    let Some(object_public) =
        api::IdResolver::new(&s.doc).public_of(&s.doc, &EntityRef::Object(c.object))
    else {
        row.outcome = "skipped".into();
        row.detail = "no public id".into();
        return row;
    };
    // A locator for the face: the first of its candidate points that the
    // API reads back as this face.
    let located = c.points.iter().find(|p| {
        let loc = json!({ "object": object_public, "at": p });
        match s.call("hew.query.resolve", json!({ "face": loc })) {
            Called::Ok(v) => {
                let outer: Vec<[f64; 3]> = v["face"]["outer"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|q| {
                                [
                                    q[0].as_f64().unwrap_or(f64::NAN),
                                    q[1].as_f64().unwrap_or(f64::NAN),
                                    q[2].as_f64().unwrap_or(f64::NAN),
                                ]
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let mine: Vec<[f64; 3]> = s
                    .doc
                    .object(c.object)
                    .map(|o| {
                        o.loop_positions(o.faces()[c.face].outer_loop)
                            .map(|q| [q.x, q.y, q.z])
                            .collect()
                    })
                    .unwrap_or_default();
                outer.len() == mine.len()
                    && outer
                        .iter()
                        .zip(&mine)
                        .all(|(a, b)| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-12))
            }
            _ => false,
        }
    });
    let Some(&at) = located else {
        row.outcome = "skipped".into();
        row.detail = "no point names the face to a locator".into();
        return row;
    };
    let params = json!({
        "face": { "object": object_public, "at": at },
        "distance": distance,
    });
    let object = c.object;
    let mut unmoved = false;
    let mut api_volume: Option<f64> = None;
    let mut api_objects = 0usize;
    let ids_before = s.doc.live_object_ids();
    let vol_before = total_volume(&s.doc);
    let face_before = FaceBefore::of(&s.doc, c.object, c.face);
    let called = isolated(|| s.call("hew.solid.push_pull", params));
    let mut crashed = false;
    match called {
        Err(msg) => {
            crashed = true;
            row.outcome = "panic".into();
            row.detail = msg;
        }
        Ok(Called::Broken(why)) => {
            row.outcome = "broken".into();
            row.detail = why;
        }
        Ok(Called::Refused(code, _)) => {
            row.outcome = format!("refused:{code}");
            if is_facet && (code == "radius_too_large" || code == "dependent_blend") {
                row.detail = match ctx.sc.fits_to {
                    Some(fits) => {
                        let need = own_size * (1.0 + multiple) + wall_other;
                        let over = need > fits * (1.0 + 1e-9);
                        format!(
                            "fits_to_exceeded={}",
                            match (over, ctx.sc.fits_approx) {
                                (true, _) => "yes",
                                (false, false) => "no",
                                (false, true) => "no?",
                            }
                        )
                    }
                    None => "fits_to_exceeded=unknown".into(),
                };
            }
        }
        Ok(Called::Ok(_)) => {
            let rows_after = match isolated(|| blend_rows(&s.doc)) {
                Ok(r) => r,
                Err(msg) => {
                    crashed = true;
                    crash_msg = msg;
                    rows_before.clone()
                }
            };
            let after: Vec<(f64, bool)> = {
                let mut v: Vec<(f64, bool)> = rows_after.iter().map(|r| (r.1, r.2)).collect();
                v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                v
            };
            api_hash = Some(s.doc.state_hash());
            if is_facet {
                // The own blend by identity; the others as they were.
                let own_key = own_id.map(|id| (c.object, id));
                let others = |rows: &[((ObjectId, kernel::BlendId), f64, bool)]| {
                    let mut v: Vec<(f64, bool)> = rows
                        .iter()
                        .filter(|r| Some(r.0) != own_key)
                        .map(|r| (r.1, r.2))
                        .collect();
                    v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                    v
                };
                let others_before = others(&rows_before);
                let others_after = others(&rows_after);
                let own_after = rows_after.iter().find(|r| Some(r.0) == own_key);
                let want = own_size * (1.0 + multiple);
                let others_ok = same_sizes(&others_before, &others_after);
                let own_text = match own_after {
                    Some(r) => format!("own_size={}mm", mm(r.1)),
                    None => "own=gone".into(),
                };
                row.outcome = match (own_after, others_ok) {
                    (None, true) if after.len() + 1 == before.len() => "removed".into(),
                    (Some(r), true)
                        if after.len() == before.len()
                            && (r.1 - want).abs() <= 5e-8 + 1e-6 * want.abs() =>
                    {
                        "edited".into()
                    }
                    (Some(_), true) if after.len() == before.len() => "edited:wrong_size".into(),
                    (None, _) if after.len() == before.len() => "edited:own_not_found".into(),
                    (_, false) => "changed:others".into(),
                    _ => format!("changed:{}->{}", before.len(), after.len()),
                };
                row.detail = format!("{} {own_text}", after_text(&after));
                // The solid must have changed the way the resize says: a
                // convex blend takes material away (a larger one takes
                // more), a concave one adds it. A step too small to show in
                // the volume is not judged.
                if matches!(row.outcome.as_str(), "edited" | "removed")
                    && let (Some(v0), Some(v1), Some(Some((convex, _, _)))) = (
                        vol_before,
                        total_volume(&s.doc),
                        ctx.facets.get(&c.key).copied(),
                    )
                {
                    let grew = if row.outcome == "removed" { 0.0 } else { want } - own_size;
                    let expected = if convex { -grew } else { grew };
                    let dv = v1 - v0;
                    let floor = 1e-9 * v0.abs();
                    if (multiple.abs() >= 0.5 && dv.abs() <= floor)
                        || dv * expected.signum() < -floor
                    {
                        row.detail = format!(
                            "{} was_{}_now_{}_volume api_outcome_was_{}",
                            row.detail, v0, v1, row.outcome
                        );
                        row.outcome = "diverged:volume_not_as_resized".into();
                    }
                }
            } else {
                let (outcome, text) = if same_sizes(&before, &after) {
                    ("carried", after_text(&after))
                } else {
                    ("fallback:", after_text(&after))
                };
                // Whatever the path, the pushed face must have moved by
                // the requested distance along its normal.
                let moved = face_moved(
                    &face_before,
                    &s.doc,
                    object,
                    &ids_before,
                    distance,
                    vol_before,
                );
                api_volume = total_volume(&s.doc);
                api_objects = s.doc.live_object_ids().len();
                // An unmoved face is judged below, once the sharp push is
                // known: a push deeper than the part is a through-cut.
                unmoved = !moved;
                row.outcome = outcome.into();
                row.detail = text;
            }
        }
    }
    if crashed && row.outcome != "panic" {
        row.outcome = "panic".into();
        row.detail = crash_msg;
    }
    // Back to the scenario's state, then the cause of what did not go
    // through the blend-aware path.
    let restored = !crashed && rewind(s, scenario_depth, scenario_hash);
    if !restored {
        *s = rebuild();
        s.labels = labels.clone();
        if !crashed {
            row.detail = format!("{} undo_did_not_restore", row.detail)
                .trim()
                .to_string();
        }
    }
    let wants_cause = !is_facet
        && (row.outcome == "fallback:"
            || row.outcome == "carried"
            || row.outcome.starts_with("refused:"));
    if wants_cause && !crashed {
        let found = find(&s.doc, c).filter(|f| f.object == object);
        let found_now = found.clone();
        let mut probe_hash = None;
        let cause = match found {
            Some(f) => {
                let p = isolated(|| probe(s, &f, distance));
                let ok = rewind(s, scenario_depth, scenario_hash);
                if !ok {
                    *s = rebuild();
                    s.labels = labels.clone();
                }
                match p {
                    Ok((word, hash)) => {
                        probe_hash = Some(hash);
                        word
                    }
                    Err(m) => format!("panic:{m}"),
                }
            }
            None => "face_not_found".into(),
        };
        if row.outcome.starts_with("refused:") {
            row.detail = format!("probe={cause}");
        } else {
            // Which path the API's push took is the kernel's routing, not
            // the sizes after it.
            let unchanged = row.outcome == "carried";
            let hash_note = match (api_hash, probe_hash) {
                (Some(a), Some(b)) if a != b => " state_differs_from_probe",
                _ => "",
            };
            if let Some(w) = cause.strip_prefix("fallback:") {
                row.outcome = format!("fallback:{w}");
                if unchanged {
                    row.detail = format!("blends_unchanged {}", row.detail);
                }
                if matches!(
                    row.outcome.as_str(),
                    "fallback:Blend/RadiusTooLarge" | "fallback:Blend/UnsupportedVertex"
                ) {
                    // Would a fresh blend on the pushed geometry build?
                    let at = format!("{}|{label}", c.key);
                    let cached = ctx.fresh.borrow().get(&at).cloned();
                    let fresh = cached.unwrap_or_else(|| {
                        let fresh = found_now
                            .as_ref()
                            .and_then(|f| {
                                let obj = s.doc.object(f.object)?;
                                Some(
                                    isolated(|| {
                                        fresh_blend(obj, Some((&f.points, distance)), None)
                                    })
                                    .unwrap_or_else(|_| "fresh=n/a:panic".into()),
                                )
                            })
                            .unwrap_or_else(|| "fresh=n/a:face_not_found".into());
                        ctx.fresh.borrow_mut().insert(at, fresh.clone());
                        fresh
                    });
                    row.detail = format!("{} {fresh}", row.detail);
                }
            } else if cause == "through" {
                // The solid without the blends was pushed through, the
                // blends carried: the face is not where a plain push puts
                // it, and a blend whose edges went is gone.
                row.outcome = "through".into();
                row.detail = format!("{}{hash_note}", row.detail);
            } else if cause == "carried" && unchanged {
                // The blend-aware path ran and the blends came through.
                row.detail = format!("{}{hash_note}", row.detail);
            } else if !unchanged && (cause == "carried" || cause == "edited") {
                // The kernel says the blend-aware push worked, yet the
                // blends are not as they were: not a fallback, not clean.
                row.outcome = format!("{cause}{BYSTANDER_LOST}");
                row.detail = format!("was {} now {}", after_text(&before), row.detail);
            } else {
                // No blend, an error or a panic from the probe: the API
                // and the kernel's routing disagree about the push.
                row.detail = format!("{} api_outcome_was_{}", row.detail, row.outcome)
                    .trim()
                    .to_string();
                row.outcome = format!("diverged:{cause}");
            }
        }
        // A refusal for the extent of the pull: does the plain push of the
        // sharp object refuse too (the pull is longer than the gap it
        // crosses), whatever the blends do?
        if [
            "WouldVanish",
            "NonManifoldResult",
            "would_vanish",
            "non_manifold_result",
        ]
        .iter()
        .any(|w| row.outcome.contains(w))
        {
            let at = format!("sharp|{}|{label}", c.key);
            let cached = ctx.fresh.borrow().get(&at).cloned();
            let sharp = cached.unwrap_or_else(|| {
                let sharp = found_now
                    .as_ref()
                    .and_then(|f| {
                        let obj = s.doc.object(f.object)?;
                        Some(
                            isolated(|| sharp_push(obj, &f.points, distance))
                                .unwrap_or_else(|_| "sharp=n/a:panic".into()),
                        )
                    })
                    .unwrap_or_else(|| "sharp=n/a".into());
                ctx.fresh.borrow_mut().insert(at, sharp.clone());
                sharp
            });
            row.detail = format!("{} {sharp}", row.detail).trim().to_string();
        }
    }
    // The face did not end where the push put it. A carried push never
    // does that. A fallback may, when the push is deeper than the part: the
    // sharp object's push refuses too, and the API cuts through. Then the
    // API's result must be exactly what the kernel's through-cut makes
    // (the same state, or the same volume) and not the original; anything
    // else is a wrong result.
    if unmoved && !crashed && (row.outcome == "carried" || row.outcome.starts_with("fallback:")) {
        let was = row.outcome.clone();
        let mut note = String::new();
        let mut through = false;
        if was == "fallback:" || was.starts_with("fallback:") {
            let found = find(&s.doc, c).filter(|f| f.object == object);
            let sharp = found
                .as_ref()
                .and_then(|f| {
                    let obj = s.doc.object(f.object)?;
                    Some(
                        isolated(|| sharp_push(obj, &f.points, distance))
                            .unwrap_or_else(|_| "sharp=n/a:panic".into()),
                    )
                })
                .unwrap_or_else(|| "sharp=n/a".into());
            note = sharp.clone();
            if sharp.starts_with("sharp=refused")
                && let Some(f) = found
            {
                let component = s.doc.object_owner_component(f.object);
                let cut = isolated(|| {
                    match component {
                        Some(comp) => s
                            .doc
                            .push_pull_through_in_component(comp, f.object, f.face, distance),
                        None => s.doc.push_pull_through(f.object, f.face, distance),
                    }
                    .map(|(ids, _)| ids.len())
                });
                let cut_state = (
                    s.doc.state_hash(),
                    total_volume(&s.doc),
                    s.doc.live_object_ids().len(),
                );
                if !rewind(s, scenario_depth, scenario_hash) {
                    *s = rebuild();
                    s.labels = labels.clone();
                }
                let same = api_hash == Some(cut_state.0)
                    || match (api_volume, cut_state.1) {
                        (Some(a), Some(b)) => {
                            (a - b).abs() <= 1e-9 * a.abs().max(b.abs())
                                && api_objects == cut_state.2
                        }
                        _ => false,
                    };
                let differs = api_hash != Some(scenario_hash)
                    && (volume_differs(vol_before, api_volume) || api_objects != ids_before.len());
                through = matches!(cut, Ok(Ok(_))) && same && differs;
                if !through {
                    note = format!("{note} through_cut_not_matched");
                }
            }
        }
        if through {
            row.detail = format!("{} through_cut=yes", row.detail).trim().to_string();
        } else {
            row.detail = format!("{} api_outcome_was_{was} {note}", row.detail)
                .trim()
                .to_string();
            row.outcome = "diverged:face_not_moved".into();
        }
    }
    // A facet refused at a corner: would a fresh blend at the size the pull
    // leaves build either?
    if is_facet && row.outcome == "refused:unsupported_vertex" && !crashed {
        let fresh = find(&s.doc, c)
            .filter(|f| f.object == object)
            .and_then(|f| {
                let obj = s.doc.object(f.object)?;
                let own = obj.blend_of_face(f.face)?;
                Some(
                    isolated(|| fresh_blend(obj, None, Some((own, own_size * (1.0 + multiple)))))
                        .unwrap_or_else(|_| "fresh=n/a:panic".into()),
                )
            })
            .unwrap_or_else(|| "fresh=n/a:facet_not_found".into());
        row.detail = format!("{} {fresh}", row.detail).trim().to_string();
    }
    row
}

/// The sample of one model: for each of the `SAMPLE` slots, a scenario and
/// a pick within it, chosen so slots spread over the scenarios and each
/// scenario's picks spread over its faces.
fn sample(lists: &[Vec<Candidate>], offset: usize, sample_size: usize) -> Vec<Vec<usize>> {
    let live: Vec<usize> = (0..lists.len()).filter(|&i| !lists[i].is_empty()).collect();
    let mut picks = vec![Vec::new(); lists.len()];
    if live.is_empty() {
        return picks;
    }
    let mut slots: BTreeMap<usize, usize> = BTreeMap::new();
    for j in 0..sample_size {
        let at = ((2 * j + 1 + offset) * live.len() / (2 * sample_size)).min(live.len() - 1);
        *slots.entry(live[at]).or_default() += 1;
    }
    for (&sc, &count) in &slots {
        let len = lists[sc].len();
        picks[sc] = (0..count.min(len))
            .map(|o| (2 * o + 1) * len / (2 * count.min(len)))
            .collect();
    }
    picks
}

/// PUSHPULL_TRACE=1 prints progress to stderr.
fn trace() -> bool {
    std::env::var_os("PUSHPULL_TRACE").is_some()
}

fn run_model(name: &str, model: &Model, rows: &mut Vec<Row>) {
    let started = std::time::Instant::now();
    let scs = scenarios(name, model);
    let mut session = Session::build(model, name);
    let base_depth = session.doc.undo_depth();
    let base_hash = session.doc.state_hash();
    let labels = session.labels.clone();
    // Pass one: what each scenario offers.
    let mut facets: Vec<Vec<Candidate>> = Vec::new();
    let mut neighbors: Vec<Vec<Candidate>> = Vec::new();
    for sc in &scs {
        let built = apply(&mut session, sc);
        let (f, n) = if built.is_some() {
            if trace() {
                let faces: usize = session
                    .doc
                    .live_object_ids()
                    .iter()
                    .filter_map(|&o| session.doc.object(o))
                    .map(|o| o.faces().len())
                    .sum();
                eprintln!(
                    "{name}: {} {} {} faces={faces}",
                    sc.case, sc.kind, sc.size_label
                );
            }
            candidates(&session.doc)
        } else {
            (Vec::new(), Vec::new())
        };
        facets.push(f);
        neighbors.push(n);
        if !rewind(&mut session, base_depth, base_hash) {
            session = Session::build(model, name);
        }
        session.labels = labels.clone();
    }
    if trace() {
        eprintln!("{name}: pass one {:.1?}", started.elapsed());
    }
    if std::env::var_os("PUSHPULL_PASS1").is_some() {
        return;
    }
    let sample_size = HEAVY
        .iter()
        .find(|(n, _)| *n == name)
        .map_or(SAMPLE, |&(_, k)| k);
    let facet_picks = sample(&facets, 0, sample_size);
    let neighbor_picks = sample(&neighbors, 1, sample_size);
    let rebuild_base = || Session::build(model, name);
    // Pass two: the pushes.
    for (i, sc) in scs.iter().enumerate() {
        if facet_picks[i].is_empty() && neighbor_picks[i].is_empty() {
            continue;
        }
        let rebuild = || {
            let mut s = rebuild_base();
            apply(&mut s, sc).expect("the scenario built before");
            s
        };
        apply(&mut session, sc).expect("the scenario built before");
        let depth = session.doc.undo_depth();
        let hash = session.doc.state_hash();
        let wanted: Vec<Candidate> = facet_picks[i]
            .iter()
            .map(|&k| facets[i][k].clone())
            .chain(neighbor_picks[i].iter().map(|&k| neighbors[i][k].clone()))
            .collect();
        let mut facet_info = BTreeMap::new();
        for want in wanted.iter().filter(|w| w.kind == FaceKind::Facet) {
            let found = find(&session.doc, want);
            let info = found.and_then(|c| {
                let own = session.doc.object(c.object)?.blend_of_face(c.face)?;
                let size_of = |doc: &Document| {
                    doc.blend_features(c.object)
                        .unwrap_or_default()
                        .iter()
                        .find(|f| f.id == own)
                        .and_then(|f| f.size)
                };
                let size = size_of(&session.doc).filter(|v| v.is_finite() && *v > 0.0)?;
                // Which sign shrinks: a small positive pull, then, when it
                // grew the blend, a negative one.
                let mut trial = |d: f64| {
                    let ok = isolated(|| session.doc.push_pull_blend(c.object, c.face, d).is_ok())
                        .unwrap_or(false);
                    let after = size_of(&session.doc);
                    if !rewind(&mut session, depth, hash) {
                        session = rebuild();
                        session.labels = labels.clone();
                    }
                    ok.then_some(after).flatten()
                };
                let tiny = 0.01 * size;
                let (pos_shrinks, s1) = match trial(tiny) {
                    Some(s1) if s1 < size - 1e-12 => (true, s1),
                    Some(_) => (false, trial(-tiny)?),
                    None => (false, trial(-tiny)?),
                };
                (s1 < size - 1e-12).then_some((pos_shrinks, 0.01 * size * size / (size - s1), size))
            });
            facet_info.insert(want.key.clone(), info);
        }
        let ctx = Ctx {
            model: name,
            sc,
            facets: facet_info,
            fresh: Default::default(),
        };
        for site in ["world", "component"] {
            if trace() {
                eprintln!(
                    "{name}: {} {} {} {site} at {:.1?}",
                    sc.case,
                    sc.kind,
                    sc.size_label,
                    started.elapsed()
                );
            }
            if site == "component" {
                let members: Vec<String> = session
                    .doc
                    .live_object_ids()
                    .into_iter()
                    .filter_map(|id| {
                        api::IdResolver::new(&session.doc)
                            .public_of(&session.doc, &EntityRef::Object(id))
                    })
                    .collect();
                match session.call("hew.component.create", json!({ "members": members })) {
                    Called::Ok(_) => {}
                    _ => panic!("{name}: could not make a component"),
                }
            }
            let d = session.doc.undo_depth();
            let h = session.doc.state_hash();
            let rebuild_site = || {
                let mut s = rebuild();
                if site == "component" {
                    let members: Vec<String> = s
                        .doc
                        .live_object_ids()
                        .into_iter()
                        .filter_map(|id| {
                            api::IdResolver::new(&s.doc).public_of(&s.doc, &EntityRef::Object(id))
                        })
                        .collect();
                    assert!(matches!(
                        s.call("hew.component.create", json!({ "members": members })),
                        Called::Ok(_)
                    ));
                }
                s
            };
            for want in &wanted {
                let multiples: Vec<(f64, String)> = if want.kind == FaceKind::Facet {
                    facet_multiples(
                        ctx.facets
                            .get(&want.key)
                            .copied()
                            .flatten()
                            .map_or(sc.size, |f| f.2),
                    )
                } else {
                    NEIGHBOR_MULTIPLES
                        .iter()
                        .map(|m| (*m, format!("{m}")))
                        .collect()
                };
                for (multiple, label) in multiples {
                    let Some(c) = find(&session.doc, want) else {
                        panic!("{name}: face {} is gone from the scenario", want.key);
                    };
                    rows.push(one_push(
                        &mut session,
                        d,
                        h,
                        &labels,
                        &rebuild_site,
                        &ctx,
                        &c,
                        multiple,
                        &label,
                        site,
                    ));
                }
            }
            if site == "component" && !rewind(&mut session, depth, hash) {
                session = rebuild();
                session.labels = labels.clone();
            }
        }
        if !rewind(&mut session, base_depth, base_hash) {
            session = Session::build(model, name);
        }
        session.labels = labels.clone();
    }
}

// ----------------------------------------------------------------- table

fn load_models() -> Vec<(String, Model)> {
    let dir = corpus_dir();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|path| {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path).unwrap();
            let model: Model =
                serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            (name, model)
        })
        .collect()
}

fn kind_of(outcome: &str) -> &str {
    if outcome.ends_with(BYSTANDER_LOST) {
        return outcome;
    }
    outcome.split(':').next().unwrap_or("")
}

fn render(rows: &[Row]) -> String {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for r in rows {
        *counts.entry(kind_of(&r.outcome)).or_default() += 1;
    }
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# The Push/Pull outcome table. Written by scripts/pushpull-table.sh; do not edit."
    );
    let list: Vec<String> = counts.iter().map(|(k, v)| format!("{v} {k}")).collect();
    let _ = writeln!(out, "# {} rows: {}.", rows.len(), list.join(", "));
    let _ = writeln!(
        out,
        "# distance: a multiple of the blend's size. A facet's negative multiples shrink its blend; \
         a neighbor's follow the API (negative pushes into the solid)."
    );
    let _ = writeln!(out, "{HEADER}");
    for r in rows {
        let _ = writeln!(out, "{}", r.line());
    }
    out
}

fn parse_table(text: &str) -> Vec<Row> {
    text.lines()
        .filter(|l| !l.starts_with('#') && *l != HEADER && !l.is_empty())
        .map(|l| Row::parse(l).unwrap_or_else(|| panic!("not a line of the table: {l:?}")))
        .collect()
}

/// The comparison, worst news first. Empty when the tables agree.
fn compare(old: &[Row], new: &[Row]) -> String {
    let old_by: BTreeMap<_, _> = old.iter().map(|r| (r.key(), r)).collect();
    let new_by: BTreeMap<_, _> = new.iter().map(|r| (r.key(), r)).collect();
    let (mut worse, mut better, mut changed, mut added, mut gone) =
        (vec![], vec![], vec![], vec![], vec![]);
    let show = |r: &Row| {
        if r.detail.is_empty() {
            r.outcome.clone()
        } else {
            format!("{} ({})", r.outcome, r.detail)
        }
    };
    for r in new {
        match old_by.get(&r.key()) {
            None => added.push(format!("  {}: {}", r.id(), show(r))),
            Some(o) if **o == *r => {}
            Some(o) => {
                let line = format!("  {}: {} -> {}", r.id(), show(o), show(r));
                // Leaving one good class for another (edited to removed,
                // carried to edited) or for a panic is news too.
                let good = |r: &Row| r.rank() == 2;
                match r.rank().cmp(&o.rank()) {
                    std::cmp::Ordering::Less => worse.push(line),
                    std::cmp::Ordering::Greater => better.push(line),
                    std::cmp::Ordering::Equal
                        if (good(o) && o.outcome != r.outcome)
                            || (r.outcome == "panic" && o.outcome != "panic") =>
                    {
                        worse.push(line)
                    }
                    std::cmp::Ordering::Equal => changed.push(line),
                }
            }
        }
    }
    for o in old {
        if !new_by.contains_key(&o.key()) {
            gone.push(format!("  {}: {}", o.id(), show(o)));
        }
    }
    let mut out = String::new();
    for (title, lines) in [
        ("WORSE", worse),
        ("BETTER", better),
        ("CHANGED (same class of answer)", changed),
        ("NEW", added),
        ("GONE", gone),
    ] {
        if !lines.is_empty() {
            let _ = writeln!(out, "{title}: {}", lines.len());
            for l in lines {
                let _ = writeln!(out, "{l}");
            }
        }
    }
    out
}

/// The boundary rows must come out right: a blend left 0.5 micrometers is
/// removed, one left 2 micrometers is edited and 0.002 mm.
fn boundary_failures(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .filter(|r| r.face_kind == "facet" && r.outcome != "skipped")
        // The plinth's seam vertices carry 20 um of noise, and a fresh
        // fillet of the same edges at the size the pull leaves (2 um)
        // refuses at the same corners with `unsupported_vertex` too: the
        // refusal is the corner builder's, not the resize's. The row stays
        // in the table with its probe; only the assertion skips it, and
        // only when the probe says so.
        .filter(|r| {
            !(r.model == "faceted-plinth-seam"
                && r.distance == LABEL_ABOVE
                && r.outcome == "refused:unsupported_vertex"
                && r.detail
                    .split_whitespace()
                    .any(|t| t == "fresh=generic:UnsupportedVertex"))
        })
        .filter(|r| {
            (r.distance == LABEL_BELOW && r.outcome != "removed")
                || (r.distance == LABEL_ABOVE
                    && !(r.outcome == "edited"
                        && r.detail.split_whitespace().any(|t| t == "own_size=0.002mm")))
        })
        .map(|r| format!("  {}: {} ({})", r.id(), r.outcome, r.detail))
        .collect()
}

#[test]
fn the_pushpull_table_matches_the_checked_in_table() {
    let mut models = load_models();
    // A scratch aid for timing one model: PUSHPULL_ONLY=<name>. A filtered
    // run never touches the table.
    let only = std::env::var("PUSHPULL_ONLY").ok();
    // The aid is for scratch runs (it also needs PUSHPULL_SCRATCH=1): a
    // check that ran one model would pass without looking at the rest.
    assert!(
        only.is_none() || std::env::var_os("PUSHPULL_SCRATCH").is_some(),
        "PUSHPULL_ONLY is a scratch aid: set PUSHPULL_SCRATCH=1 with it, and not in a check"
    );
    if let Some(only) = &only {
        models.retain(|(n, _)| n == only);
    }
    let started = std::time::Instant::now();
    let rows: Vec<Row> = std::thread::scope(|scope| {
        let running: Vec<_> = models
            .iter()
            .map(|(name, model)| {
                scope.spawn(move || {
                    let t = std::time::Instant::now();
                    let mut rows = Vec::new();
                    run_model(name, model, &mut rows);
                    eprintln!("{name}: {} rows in {:.1?}", rows.len(), t.elapsed());
                    rows
                })
            })
            .collect();
        running
            .into_iter()
            .flat_map(|t| match t.join() {
                Ok(rows) => rows,
                Err(payload) => std::panic::resume_unwind(payload),
            })
            .collect()
    });
    eprintln!("total: {:.1?}", started.elapsed());

    let boundary = boundary_failures(&rows);
    if !boundary.is_empty() {
        eprintln!(
            "BOUNDARY ROWS WRONG: {}\n{}",
            boundary.len(),
            boundary.join("\n")
        );
    }
    if only.is_some() {
        println!("{}", render(&rows));
        return;
    }
    let path = corpus_dir().join("PUSHPULL.tsv");
    let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
    let old = parse_table(&on_disk);
    let fresh = render(&rows);
    let diff = compare(&old, &rows);
    let summary: String = fresh.lines().take(2).skip(1).collect::<Vec<_>>().join("\n");

    if std::env::var_os("UPDATE_PUSHPULL").is_some_and(|v| v == "1") {
        std::fs::write(&path, &fresh).unwrap();
        println!("{summary}");
        if diff.is_empty() {
            println!("# No row changed since the last run.");
        } else {
            println!("{diff}");
        }
        assert!(
            boundary.is_empty(),
            "boundary rows are wrong (table written)"
        );
        return;
    }
    assert!(
        diff.is_empty(),
        "the Push/Pull table changed. Run scripts/pushpull-table.sh, read the comparison, and \
         commit corpus/curves/PUSHPULL.tsv with the change.\n{diff}"
    );
    assert!(
        on_disk == fresh,
        "corpus/curves/PUSHPULL.tsv is not what a run writes (its order or its summary \
         differs). Run scripts/pushpull-table.sh and commit the result."
    );
    assert!(
        boundary.is_empty(),
        "boundary rows are wrong:\n{}",
        boundary.join("\n")
    );
}

#[test]
fn a_row_that_falls_from_edited_is_worse() {
    let row = |outcome: &str| Row {
        model: "m".into(),
        case: "c".into(),
        kind: "round".into(),
        size: "1mm".into(),
        face_kind: "facet".into(),
        face: "f".into(),
        distance: "0.5".into(),
        site: "world".into(),
        outcome: outcome.into(),
        detail: String::new(),
    };
    for (was, now, word) in [
        ("edited", "refused:radius_too_large", "WORSE"),
        ("carried", "fallback:Blend/BlendModified", "WORSE"),
        ("removed", "removed", ""),
        ("refused:x", "carried", "BETTER"),
        ("edited", "removed", "WORSE"),
        ("removed", "edited", "WORSE"),
        ("carried", "edited", "WORSE"),
        ("refused:x", "panic", "WORSE"),
        ("carried", "edited:wrong_size", "WORSE"),
    ] {
        let text = compare(&[row(was)], &[row(now)]);
        assert!(
            if word.is_empty() {
                text.is_empty()
            } else {
                text.starts_with(word)
            },
            "{was} -> {now}: {text}"
        );
    }
}

/// The sharp-object lookup names the face it was given points of: here the
/// top of a plate around a boss, whose first candidate points fall in its
/// hole or on the corners of the boss's walls.
#[test]
fn the_sharp_lookup_finds_a_face_with_a_hole_as_itself() {
    let models = load_models();
    let (name, model) = models.iter().find(|(n, _)| n == "square-boss").unwrap();
    let s = Session::build(model, name);
    let id = s.doc.live_object_ids()[0];
    let obj = s.doc.object(id).unwrap();
    let (top, f) = obj
        .faces()
        .iter()
        .find(|(_, f)| !f.inner_loops.is_empty())
        .unwrap();
    // The candidate points of a blended plate top, in the order they come.
    let points = [
        [0.0, 0.0, 0.004],
        [-0.01, -0.01, 0.004],
        [0.02, 0.02, 0.004],
    ];
    let found = face_holding(obj, &points).unwrap();
    assert_eq!(
        obj.faces()[found].plane.normal(),
        f.plane.normal(),
        "asked for the plate top {top:?}"
    );
}
