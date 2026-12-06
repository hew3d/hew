//! The twin check: a blend record read from the same solid stored another
//! way answers the same. One document is compared with copies of itself
//! whose object has its edges and faces numbered anew and its storage
//! directions flipped ([`kernel::Document::renumber_object_for_test`]),
//! and with a saved and reopened copy: each command gives the same Ok or
//! error. An error is compared by its kind and any size limit it names; the
//! place it reports is not compared. Success is held to one of two
//! standards. The specs ([`check`], [`faults`]) want it exactly: the same
//! solid, blend rows, recorded sides, blend on every face and report. The
//! fuzz ([`fuzz_faults`]) wants the same blend rows and recorded sides.
//! It also counts and prints, instead of failing, one copy's success
//! against another's refusal where both hold the same recorded sides for
//! every blend they both list: a swept blend can build or refuse by the
//! half-edge each vertex lists (`blend_numbering_defect_specs`), and a
//! refusal leaves nothing else to compare.
//!
//! Face and edge ids differ between the copies by design, so everything
//! compared is named by geometry.

use std::io::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};

use kernel::{
    BlendFeature, BlendId, BlendKind, BlendProfile, Document, EntityRef, FaceId, Object, ObjectId,
    Point3,
};

const MM: f64 = 1e-3;
/// The seeds of the renumbered twins.
const SEEDS: [u64; 2] = [1, 2];

pub struct Twin {
    pub name: String,
    pub doc: Document,
    pub object: ObjectId,
}

/// The original, the renumbered twins and the reopened copy of `doc`.
pub fn twins(doc: &Document, object: ObjectId) -> Result<Vec<Twin>, String> {
    let mut out = vec![Twin {
        name: "original".into(),
        doc: doc.clone(),
        object,
    }];
    for seed in SEEDS {
        let mut d = doc.clone();
        d.renumber_object_for_test(object, seed);
        out.push(Twin {
            name: format!("renumbered {seed}"),
            doc: d,
            object,
        });
    }
    let reopened = Document::load(&doc.save()).map_err(|e| format!("does not reopen: {e}"))?;
    let sid = doc
        .sid_of(&EntityRef::Object(object))
        .ok_or("the object has no stable id")?;
    let again = reopened
        .sids()
        .find_map(|(e, s)| match e {
            EntityRef::Object(o) if s == sid => Some(*o),
            _ => None,
        })
        .ok_or("the object is gone after reopening")?;
    out.push(Twin {
        name: "reopened".into(),
        doc: reopened,
        object: again,
    });
    Ok(out)
}

/// A command of the caller's own.
pub type Command =
    std::sync::Arc<dyn Fn(&mut Document, ObjectId) -> Result<(), kernel::DocumentError>>;

/// One thing done to every copy.
#[derive(Clone)]
pub enum Op {
    /// Only read the blends.
    Rows,
    Remove(BlendId),
    Resize(BlendId, BlendProfile),
    /// Two resizes of one blend, one after the other.
    ResizeTwice(BlendId, BlendProfile, BlendProfile),
    /// Push/Pull on the `nth` facet of the blend, the facets in the order
    /// of their middles.
    Push(BlendId, usize, f64),
    /// Anything else, with what to call it.
    Run(String, Command),
}

impl Op {
    fn describe(&self) -> String {
        match self {
            Op::Rows => "rows".into(),
            Op::Remove(id) => format!("remove {}", id.0),
            Op::Resize(id, p) => format!("resize {} to {}", id.0, short(p)),
            Op::ResizeTwice(id, a, b) => {
                format!("resize {} to {} then {}", id.0, short(a), short(b))
            }
            Op::Push(id, nth, d) => format!("push facet {nth} of {} by {} mm", id.0, d / MM),
            Op::Run(name, _) => name.clone(),
        }
    }
}

pub fn short(p: &BlendProfile) -> String {
    match p {
        BlendProfile::Round { radius, .. } => format!("round {}", trim(radius / MM)),
        BlendProfile::Chamfer {
            setback_a,
            setback_b,
        } => format!(
            "chamfer {} x {}",
            trim(setback_a / MM),
            trim(setback_b / MM)
        ),
        other => format!("{other:?}"),
    }
}

fn trim(v: f64) -> f64 {
    (v * 1e4).round() / 1e4
}

fn nm(p: Point3) -> [i64; 3] {
    [p.x, p.y, p.z].map(|v| (v * 1e8).round() as i64)
}

fn middle(obj: &Object, f: FaceId) -> [i64; 3] {
    let ring: Vec<Point3> = obj.loop_positions(obj.faces()[f].outer_loop).collect();
    let mut s = [0.0; 3];
    for p in &ring {
        s[0] += p.x;
        s[1] += p.y;
        s[2] += p.z;
    }
    let n = ring.len() as f64;
    nm(Point3::new(s[0] / n, s[1] / n, s[2] / n))
}

/// The faces of blend `id`, in the order of their middles.
pub fn facets(obj: &Object, id: BlendId) -> Vec<FaceId> {
    let mut out: Vec<FaceId> = obj
        .faces()
        .iter()
        .filter(|(_, f)| f.blend.is_some_and(|t| t.id == id))
        .map(|(f, _)| f)
        .collect();
    out.sort_by_key(|&f| middle(obj, f));
    out
}

fn tagged(obj: &Object) -> Vec<(u32, [i64; 3])> {
    let mut out: Vec<(u32, [i64; 3])> = obj
        .faces()
        .iter()
        .filter_map(|(fid, f)| f.blend.map(|t| (t.id.0, middle(obj, fid))))
        .collect();
    out.sort();
    out
}

fn row(f: &BlendFeature) -> String {
    format!(
        "{} {:?} {:?} faces {}{}",
        f.id.0,
        f.kind,
        f.size.map(|s| trim(s / MM)),
        f.faces.len(),
        if f.intact { "" } else { " not intact" }
    )
}

/// `text` without the positions in it.
fn without_places(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("Point3 {") {
        let Some(len) = rest[start..].find('}') else {
            break;
        };
        out.push_str(&rest[..start]);
        out.push_str("somewhere");
        rest = &rest[start + len + 1..];
    }
    out.push_str(rest);
    out
}

/// An error with the places and ids in it blanked and its numbers rounded,
/// so that two copies' answers compare by kind and by the size limits they
/// name. Which vertex or edge a refusal reports still follows numbering.
fn comparable(text: &str) -> String {
    let chars: Vec<char> = without_places(text).chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len()
            && (chars[i].is_ascii_digit()
                || chars[i] == '.'
                || (matches!(chars[i], 'e' | 'v')
                    && chars
                        .get(i + 1)
                        .is_some_and(|c| c.is_ascii_digit() || *c == '-'))
                || (chars[i] == '-' && chars[i - 1] == 'e'))
        {
            i += 1;
        }
        let word: String = chars[start..i].iter().collect();
        if word.contains('v') {
            out.push('#');
        } else if let Ok(v) = word.parse::<f64>() {
            let v: f64 = format!("{v:.6e}").parse().unwrap();
            out.push_str(&format!("{}", if v < 1e-12 { 0.0 } else { v }));
        } else {
            out.push_str(&word);
        }
    }
    out
}

/// What one copy answered.
struct Answer {
    /// The report, named by geometry, or the refusal.
    result: Result<String, String>,
    rows: Vec<String>,
    tags: Vec<(u32, [i64; 3])>,
    /// Each blend's recorded sides, where its record stores them.
    sides: Vec<(u32, Vec<(Point3, Point3)>)>,
    solid: Option<Object>,
    /// What this copy's own report got wrong.
    misreport: Option<String>,
}

fn apply(twin: &mut Twin, op: &Op) -> Answer {
    let o = twin.object;
    let doc = &mut twin.doc;
    let mut misreport = None;
    let done = catch_unwind(AssertUnwindSafe(|| -> Result<String, String> {
        let err = |e: kernel::DocumentError| comparable(&format!("{e:?}"));
        let mut resize = |doc: &mut Document, id, p: &BlendProfile| -> Result<String, String> {
            let (r, _) = doc.resize_blend(o, id, p).map_err(err)?;
            let listed: Vec<BlendId> = doc
                .blend_features(o)
                .map_err(err)?
                .iter()
                .map(|f| f.id)
                .collect();
            if r.blends.iter().any(|b| !listed.contains(b)) {
                misreport = Some(format!(
                    "the report names {:?}, the object lists {:?}",
                    r.blends.iter().map(|b| b.0).collect::<Vec<_>>(),
                    listed.iter().map(|b| b.0).collect::<Vec<_>>()
                ));
            }
            let obj = doc.object(o).ok_or("the object is gone")?;
            let mut faces: Vec<[i64; 3]> = r
                .new_faces
                .iter()
                .filter(|&&f| obj.faces().contains_key(f))
                .map(|&f| middle(obj, f))
                .collect();
            faces.sort();
            if faces.len() != r.new_faces.len() {
                misreport = Some("the report names a face that is gone".into());
            }
            Ok(format!(
                "blends {:?}, {} new faces at {faces:?}",
                r.blends.iter().map(|b| b.0).collect::<Vec<_>>(),
                faces.len()
            ))
        };
        match op {
            Op::Rows => Ok(String::new()),
            Op::Remove(id) => doc.remove_blend(o, *id).map(|_| String::new()).map_err(err),
            Op::Resize(id, p) => resize(doc, *id, p),
            Op::ResizeTwice(id, a, b) => {
                let first = resize(doc, *id, a).map_err(|e| format!("first: {e}"))?;
                let second = resize(doc, *id, b).map_err(|e| format!("second: {e}"))?;
                Ok(format!("{first}; {second}"))
            }
            Op::Push(id, nth, distance) => {
                let obj = doc.object(o).ok_or("the object is gone")?;
                let Some(&face) = facets(obj, *id).get(*nth) else {
                    return Err("no such facet".into());
                };
                doc.push_pull_blend(o, face, *distance)
                    .map(|_| String::new())
                    .map_err(err)
            }
            Op::Run(_, f) => f(doc, o).map(|_| String::new()).map_err(err),
        }
    }));
    let result = done.unwrap_or_else(|p| {
        let text = p
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default();
        misreport = Some(format!("panicked: {text}"));
        Err("panicked".into())
    });
    let read = catch_unwind(AssertUnwindSafe(|| {
        let rows = match twin.doc.blend_features(o) {
            Ok(f) => f.iter().map(row).collect(),
            Err(e) => vec![comparable(&format!("{e:?}"))],
        };
        let solid = twin.doc.object(o).cloned();
        let tags = solid.as_ref().map(tagged).unwrap_or_default();
        let sides = match (&solid, twin.doc.blend_features(o)) {
            (Some(s), Ok(f)) => f
                .iter()
                .filter_map(|f| Some((f.id.0, s.blend_record_sides_for_test(f.id)?)))
                .collect(),
            _ => Vec::new(),
        };
        (rows, tags, sides, solid)
    }));
    let (rows, tags, sides, solid) = read.unwrap_or_else(|_| {
        misreport = Some("panicked reading the result".into());
        (Vec::new(), Vec::new(), Vec::new(), None)
    });
    Answer {
        result,
        rows,
        tags,
        sides,
        solid,
        misreport,
    }
}

fn volume(o: &Object) -> f64 {
    trim(crate::common::curves::signed_volume(o) * 1e9)
}

/// Whether two copies record the same sides: for each blend the same
/// directed segments, in any order, their ends within `tol`.
fn same_sides(a: &Answer, b: &Answer, tol: f64) -> bool {
    a.sides.len() == b.sides.len()
        && a.sides.iter().zip(&b.sides).all(|((i, x), (j, y))| {
            let mut left = y.clone();
            i == j
                && x.len() == y.len()
                && x.iter().all(|s| {
                    let found = left
                        .iter()
                        .position(|t| s.0.approx_eq(t.0, tol) && s.1.approx_eq(t.1, tol));
                    found.map(|k| left.swap_remove(k)).is_some()
                })
        })
}

/// How far the ends of two recorded segments may lie apart where the two
/// copies' solids already differ: above the known numbering difference,
/// far below any facet's length turned end for end.
const MOVED: f64 = 2e-4;

/// Whether two copies record the same sides for every blend both list
/// (one copy's command may have removed or added one).
fn same_shared_sides(a: &Answer, b: &Answer, tol: f64) -> bool {
    let shared = |x: &Answer, y: &Answer| Answer {
        result: Ok(String::new()),
        rows: Vec::new(),
        tags: Vec::new(),
        sides: x
            .sides
            .iter()
            .filter(|(i, _)| y.sides.iter().any(|(j, _)| i == j))
            .cloned()
            .collect(),
        solid: None,
        misreport: None,
    };
    same_sides(&shared(a, b), &shared(b, a), tol)
}

/// How copy `b` answers other than `a`: what fails, and, under
/// [`Standard::Fuzz`], what is counted instead: a difference of geometry
/// between two successes, or a success against a refusal where both
/// copies hold the same sides.
fn differences(a: &Answer, b: &Answer, standard: Standard) -> (Vec<String>, Option<Counted>) {
    let mut out = Vec::new();
    let cut = |s: &str| s.chars().take(160).collect::<String>();
    if standard == Standard::Fuzz {
        let refusal = match (&a.result, &b.result) {
            (Ok(_), Err(y)) => Some(format!("Ok / error [{}]", cut(y))),
            (Err(x), Ok(_)) => Some(format!("error [{}] / Ok", cut(x))),
            _ => None,
        };
        if let Some(r) = refusal {
            if same_shared_sides(a, b, MOVED) {
                return (out, Some(Counted::Refusal(r)));
            }
            out.push(r);
            out.push(format!("recorded sides {:?} / {:?}", a.sides, b.sides));
            return (out, None);
        }
    }
    // Two reports are shown from where they part.
    let parting = |x: &str, y: &str| {
        let alike = x.chars().zip(y.chars()).take_while(|(p, q)| p == q).count();
        let from = alike.saturating_sub(60);
        let part = |s: &str| cut(&s.chars().skip(from).collect::<String>());
        format!("report at {from}: [{}] / [{}]", part(x), part(y))
    };
    let solid = match (&a.solid, &b.solid) {
        (Some(x), Some(y)) => (!kernel::same_geometry_for_test(x, y, kernel::tol::BLEND_VERIFY))
            .then(|| format!("SOLID {} / {} mm^3", volume(x), volume(y))),
        (None, None) => None,
        _ => {
            out.push("one object is gone".into());
            None
        }
    };
    // Only two successes may differ in geometry, and only in the fuzz.
    let excused = standard == Standard::Fuzz && a.result.is_ok() && b.result.is_ok();
    match (&a.result, &b.result) {
        // A report names its faces by geometry, so it goes with the solid.
        (Ok(x), Ok(y)) if x != y && !(excused && solid.is_some()) => out.push(parting(x, y)),
        (Err(x), Err(y)) if x != y => out.push(format!("error [{}] / [{}]", cut(x), cut(y))),
        (Ok(_), Err(y)) => out.push(format!("Ok / error [{}]", cut(y))),
        (Err(x), Ok(_)) => out.push(format!("error [{}] / Ok", cut(x))),
        _ => {}
    }
    let tol = if excused && solid.is_some() {
        MOVED
    } else {
        kernel::tol::BLEND_VERIFY
    };
    let mut geometry = None;
    match solid {
        Some(d) if excused => geometry = Some(Counted::Geometry(d)),
        Some(d) => out.push(d),
        None => {
            if a.tags != b.tags {
                out.push("the same solid with different faces tagged".into());
            }
        }
    }
    if a.rows != b.rows {
        out.push(format!("rows {:?} / {:?}", a.rows, b.rows));
    }
    if !same_sides(a, b, tol) {
        out.push(format!("recorded sides {:?} / {:?}", a.sides, b.sides));
    }
    (out, geometry)
}

/// What two successes have to share.
#[derive(Clone, Copy, PartialEq)]
enum Standard {
    /// Solid, rows, sides, tags and report.
    Exact,
    /// Rows and recorded sides; a difference of geometry, and a success
    /// against a refusal with the same recorded sides, are counted and
    /// printed.
    Fuzz,
}

/// A difference the fuzz counts and prints instead of failing.
enum Counted {
    /// Two successes whose solids differ.
    Geometry(String),
    /// A success against a refusal, the recorded sides the same.
    Refusal(String),
}

/// The geometry differences the fuzz has let through in this process.
static GEOMETRY_DIFFERENCES: AtomicUsize = AtomicUsize::new(0);
/// The successes against refusals the fuzz has let through.
static REFUSAL_DIFFERENCES: AtomicUsize = AtomicUsize::new(0);

/// Counts and prints one. Written to the stream itself, which the test
/// harness does not capture, so a passing run shows it too.
fn tally(op: &Op, copy: &str, counted: &Counted) {
    let (what, n, difference) = match counted {
        Counted::Geometry(d) => ("geometry", &GEOMETRY_DIFFERENCES, d),
        Counted::Refusal(d) => ("Ok/refusal", &REFUSAL_DIFFERENCES, d),
    };
    let n = n.fetch_add(1, Ordering::Relaxed) + 1;
    let _ = writeln!(
        std::io::stderr(),
        "blend twin {what} difference {n}: {}, original / {copy}: {difference}",
        op.describe()
    );
}

/// Does `op` to every copy of `doc`'s `object` and returns one line for
/// each copy that answers other than the original, and for each report
/// that names what is not there.
pub fn check(doc: &Document, object: ObjectId, op: &Op) -> Vec<String> {
    check_to(doc, object, op, Standard::Exact)
}

fn check_to(doc: &Document, object: ObjectId, op: &Op, standard: Standard) -> Vec<String> {
    let mut copies = match twins(doc, object) {
        Ok(c) => c,
        Err(e) => return vec![format!("{}: {e}", op.describe())],
    };
    let answers: Vec<Answer> = copies.iter_mut().map(|t| apply(t, op)).collect();
    let mut out = Vec::new();
    for (t, a) in copies.iter().zip(&answers) {
        if let Some(m) = &a.misreport {
            out.push(format!("{}, {}: {m}", op.describe(), t.name));
        }
    }
    // One line an op: the copies that differ, and how the first of them
    // does.
    let differing: Vec<(&str, Vec<String>)> = copies
        .iter()
        .zip(&answers)
        .skip(1)
        .filter_map(|(t, a)| {
            let (d, counted) = differences(&answers[0], a, standard);
            if let Some(c) = &counted {
                tally(op, &t.name, c);
            }
            (!d.is_empty()).then_some((t.name.as_str(), d))
        })
        .collect();
    if let Some((_, first)) = differing.first() {
        let names: Vec<&str> = differing.iter().map(|d| d.0).collect();
        out.push(format!(
            "{}: original / {names:?}: {}",
            op.describe(),
            first.join("; ")
        ));
    }
    out
}

/// The profile blend `id` was last asked for, or its row's kind and size
/// where it has no record.
pub fn current_profile(obj: &Object, f: &BlendFeature) -> Option<BlendProfile> {
    if let Some(d) = obj.blend_record_digest(f.id) {
        let (profile, ..): (
            BlendProfile,
            serde_json::Value,
            serde_json::Value,
            serde_json::Value,
        ) = serde_json::from_str(&d).expect("a record digest");
        return Some(profile);
    }
    let size = f.size?;
    Some(match f.kind {
        BlendKind::Chamfer => BlendProfile::Chamfer {
            setback_a: size,
            setback_b: size,
        },
        _ => BlendProfile::Round {
            radius: size,
            segments: 6,
        },
    })
}

fn round(r: f64) -> BlendProfile {
    BlendProfile::Round {
        radius: r,
        segments: 6,
    }
}

fn chamfer(a: f64, b: f64) -> BlendProfile {
    BlendProfile::Chamfer {
        setback_a: a,
        setback_b: b,
    }
}

/// The commands tried on blend `f`: Resize to its own profile, across
/// mirror-image and sided profiles (and through a mirror-image one to a
/// sided one), Remove, and Push/Pull on its facets. Every blend of an
/// object is tried, so each is also every other's resized and removed
/// neighbor.
pub fn ops_on(obj: &Object, f: &BlendFeature) -> Vec<Op> {
    let id = f.id;
    let own = current_profile(obj, f);
    let s = own
        .as_ref()
        .and_then(BlendProfile::size)
        .or(f.size)
        .unwrap_or(2.0 * MM);
    let mut out = Vec::new();
    if let Some(p) = own {
        out.push(Op::Resize(id, p));
    }
    for p in [
        round(0.75 * s),
        chamfer(0.75 * s, 0.75 * s),
        chamfer(0.5 * s, s),
        chamfer(s, 0.5 * s),
    ] {
        out.push(Op::Resize(id, p));
    }
    out.push(Op::ResizeTwice(id, round(0.75 * s), chamfer(0.5 * s, s)));
    out.push(Op::Remove(id));
    let count = facets(obj, id).len();
    let mut picks = vec![0, count / 2];
    picks.dedup();
    for nth in picks {
        for d in [0.5 * s, -0.5 * s, 3.0 * s] {
            out.push(Op::Push(id, nth, d));
        }
    }
    out
}

/// The intact rows and every command of [`ops_on`] for every blend of
/// `object`, plus `more`.
pub fn faults(doc: &Document, object: ObjectId, more: &[Op]) -> Vec<String> {
    let mut out = check(doc, object, &Op::Rows);
    let Some(obj) = doc.object(object) else {
        return out;
    };
    let listed = match doc.blend_features(object) {
        Ok(l) => l,
        Err(e) => {
            out.push(format!("blend_features: {e:?}"));
            return out;
        }
    };
    for f in &listed {
        for op in ops_on(obj, f) {
            out.extend(check(doc, object, &op));
        }
    }
    for op in more {
        out.extend(check(doc, object, op));
    }
    out
}

/// A shorter pass for a fuzz step: the intact rows, and for each of the
/// first few blends a resize to its own profile, to a sided one, to a
/// round, a Remove and one facet push.
pub fn fuzz_faults(doc: &Document, object: ObjectId) -> Vec<String> {
    let Some(obj) = doc.object(object) else {
        return Vec::new();
    };
    // An object that takes no reshape (frozen, open, locked) has no blend
    // commands to compare.
    let Ok(listed) = doc.blend_features(object) else {
        return Vec::new();
    };
    if listed.is_empty() {
        return Vec::new();
    }
    let mut out = check(doc, object, &Op::Rows);
    for f in listed.iter().take(3) {
        let all = ops_on(obj, f);
        let s = f.size.unwrap_or(2.0 * MM);
        for op in all {
            let wanted = match &op {
                Op::Remove(_) => true,
                Op::Resize(_, p) => {
                    Some(p) == current_profile(obj, f).as_ref()
                        || *p == chamfer(0.5 * s, s)
                        || *p == round(0.75 * s)
                }
                Op::Push(_, 0, d) => *d > 0.0 && *d < s,
                _ => false,
            };
            if wanted {
                out.extend(check_to(doc, object, &op, Standard::Fuzz));
            }
        }
    }
    out
}
