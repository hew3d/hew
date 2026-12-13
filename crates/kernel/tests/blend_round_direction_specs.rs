//! Executable specs for histories with rounds and even chamfers, whose
//! profiles are their own mirror image: which way an edge happens to be
//! stored changes nothing. However the box's vertices are numbered, in
//! whatever order a command lists its edges, and wherever the document was
//! saved and reopened on the way (which numbers and stores every edge, the
//! restored ones included, afresh), a history gives the same solid and the
//! same blend rows, and Resize and Remove give the same answers.
//!
//! The box is 100 x 60 x 40 mm with a corner at the origin. Lengths are
//! millimeters unless said otherwise.

use crate::blend_history_intact_specs::*;
use crate::common;

use common::curves::*;
use kernel::{
    BlendError, BlendId, BlendProfile, BlendSpec, CornerStyle, Document, DocumentError, ImportNode,
    ImportScene, MeshRecipe, ObjectId, Point3, Vec3,
};

// ─────────────────────────────────────────────────────────────── the box

/// The box's corners in the order its vertices are numbered. A corner is
/// named by its bits: 1 for x = 100, 2 for y = 60, 4 for z = 40.
type Numbering = [usize; 8];

const IDENTITY: Numbering = [0, 1, 2, 3, 4, 5, 6, 7];

fn corner(c: usize) -> Point3 {
    let at = |bit: usize, size: f64| if c & bit == 0 { 0.0 } else { size };
    mm(at(1, 100.0), at(2, 60.0), at(4, 40.0))
}

/// The box's twelve edges as pairs of corners.
fn box_edges() -> Vec<[usize; 2]> {
    let mut out = Vec::new();
    for c in 0..8 {
        for bit in [1, 2, 4] {
            if c & bit == 0 {
                out.push([c, c | bit]);
            }
        }
    }
    out
}

/// The box as a mesh whose vertices are numbered as `order` lists them. A
/// stored edge's direction follows from the numbers of its ends.
fn numbered_box(order: Numbering) -> (Document, ObjectId) {
    let mut number = [0; 8];
    for (n, &c) in order.iter().enumerate() {
        number[c] = n;
    }
    let faces: Vec<Vec<usize>> = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ]
    .iter()
    .map(|f| f.iter().map(|&c| number[c]).collect())
    .collect();
    let mesh = MeshRecipe {
        name: "box".to_string(),
        positions: order.iter().map(|&c| corner(c)).collect(),
        faces,
        face_materials: vec![kernel::NO_MATERIAL; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    };
    let mut scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(mesh)],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    scene.extra.native = true;
    let mut doc = Document::new();
    doc.ingest(scene, vec![]).expect("the box is taken in");
    let o = doc.visible_object_ids()[0];
    (doc, o)
}

/// Every corner reflected the same way (reversing every edge along each
/// reflected axis), and each edge's two ends renumbered one for the other.
fn numberings() -> Vec<Numbering> {
    let mut out: Vec<Numbering> = (0..8).map(|m| IDENTITY.map(|c| c ^ m)).collect();
    for [a, b] in box_edges() {
        let mut order = IDENTITY;
        order.swap(a, b);
        out.push(order);
    }
    out
}

// ─────────────────────────────────────────────────────────── the histories

/// One Fillet command: one or more clicks, each with or without
/// propagation.
#[derive(Clone)]
struct Step {
    clicks: Vec<Point3>,
    propagate: bool,
    profile: BlendProfile,
    primary: Option<Vec3>,
}

impl From<Cmd> for Step {
    fn from(c: Cmd) -> Step {
        Step {
            clicks: vec![c.at],
            propagate: c.propagate,
            profile: c.profile,
            primary: c.primary,
        }
    }
}

fn steps(cmds: impl IntoIterator<Item = Cmd>) -> Vec<Step> {
    cmds.into_iter().map(Step::from).collect()
}

/// How one run of a history stores its edges.
#[derive(Clone, Copy, Debug)]
struct Stored {
    /// The box as drawn and extruded (`None`), or a mesh numbered so.
    numbering: Option<Numbering>,
    /// Bit `i`: saved and reopened after command `i`.
    reopen: u32,
    /// Every command lists its edges last first (the picked points given in
    /// the other order).
    reversed: bool,
}

const AS_DRAWN: Stored = Stored {
    numbering: None,
    reopen: 0,
    reversed: false,
};

fn variants(commands: usize) -> Vec<Stored> {
    let mut out: Vec<Stored> = numberings()
        .into_iter()
        .map(|n| Stored {
            numbering: Some(n),
            ..AS_DRAWN
        })
        .collect();
    out.extend((1..1 << commands).map(|reopen| Stored { reopen, ..AS_DRAWN }));
    for reopen in [0, (1 << commands) - 1] {
        out.push(Stored {
            reopen,
            reversed: true,
            ..AS_DRAWN
        });
    }
    out
}

fn command(doc: &mut Document, o: ObjectId, s: &Step, reversed: bool) -> Result<(), String> {
    let obj = doc.object(o).unwrap();
    let primary = s.primary.map(|n| {
        let (f, g) = obj
            .edge_faces_for_test(edge_through(obj, s.clicks[0]))
            .unwrap();
        [f, g]
            .into_iter()
            .find(|&f| obj.faces()[f].plane.normal().approx_eq(n, 1e-9))
            .unwrap_or_else(|| panic!("no face facing {n:?} beside {:?}", s.clicks[0]))
    });
    let mut clicks = s.clicks.clone();
    if reversed {
        clicks.reverse();
    }
    let mut edges = Vec::new();
    for p in clicks {
        for e in obj.picked_edge(edge_through(obj, p), s.propagate) {
            if !edges.contains(&e) {
                edges.push(e);
            }
        }
    }
    if reversed {
        edges.reverse();
    }
    let spec = BlendSpec {
        pick: None,
        edges,
        profile: s.profile.clone(),
        primary,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    doc.blend_edges(o, &spec)
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
}

fn build(history: &[Step], how: Stored) -> Result<(Document, ObjectId), String> {
    let (mut doc, o) = match how.numbering {
        None => drawn_box(),
        Some(n) => numbered_box(n),
    };
    for (i, s) in history.iter().enumerate() {
        command(&mut doc, o, s, how.reversed).map_err(|e| format!("command {i}: {e}"))?;
        assert_valid_solid(doc.object(o).unwrap());
        if how.reopen & (1 << i) != 0 {
            doc = reopened(&doc);
        }
    }
    Ok((doc, o))
}

fn difference(a: &Document, b: &Document, o: ObjectId, p: ObjectId) -> Option<String> {
    if !same(a.object(o).unwrap(), b.object(p).unwrap()) {
        return Some(format!(
            "solids differ: {} mm^3, as drawn {} mm^3",
            volume(b, p),
            volume(a, o)
        ));
    }
    if rows(a, o) != rows(b, p) {
        return Some(format!("rows {:?}, as drawn {:?}", rows(b, p), rows(a, o)));
    }
    None
}

fn report(failures: Vec<String>, runs: usize) {
    assert!(
        failures.is_empty(),
        "{} of {runs} differ:\n{}",
        failures.len(),
        failures[..failures.len().min(10)].join("\n")
    );
}

/// The history gives one solid and one list of blends however it is stored:
/// one blend a command, but for the first `plain`, which later commands
/// leave as plain geometry.
fn builds_the_same(history: &[Step], plain: usize) {
    let (doc, o) = build(history, AS_DRAWN).unwrap_or_else(|e| panic!("as drawn: {e}"));
    assert_eq!(
        rows(&doc, o).len(),
        history.len() - plain,
        "{:?}",
        rows(&doc, o)
    );
    let all = variants(history.len());
    let mut failures = Vec::new();
    for &how in &all {
        match build(history, how) {
            Ok((d, p)) => {
                if let Some(f) = difference(&doc, &d, o, p) {
                    failures.push(format!("{how:?}: {f}"));
                }
            }
            Err(e) => failures.push(format!("{how:?}: {e}")),
        }
    }
    report(failures, all.len());
}

#[derive(Clone, Debug)]
enum Edit {
    Remove,
    Resize(BlendProfile),
}

fn apply(doc: &mut Document, o: ObjectId, i: usize, edit: &Edit) -> Result<(), String> {
    let id = ids(doc, o)[i];
    match edit {
        Edit::Remove => doc.remove_blend(o, id).map(|_| ()),
        Edit::Resize(profile) => doc.resize_blend(o, id, profile).map(|_| ()),
    }
    .map_err(|e| format!("{e:?}"))
}

fn smaller(profile: &BlendProfile) -> BlendProfile {
    match *profile {
        BlendProfile::Round { radius, segments } => BlendProfile::Round {
            radius: radius * 0.75,
            segments,
        },
        BlendProfile::Chamfer {
            setback_a,
            setback_b,
        } => BlendProfile::Chamfer {
            setback_a: setback_a * 0.75,
            setback_b: setback_b * 0.75,
        },
        ref other => other.clone(),
    }
}

/// Every edit in `edits` of every blend gets one answer however the history
/// is stored: the same refusal, or the same solid and blends. Histories that
/// do not build are [`builds_the_same`]'s to report.
fn answers_the_same(history: &[Step], plain: usize, edits: impl Fn(&Step) -> Vec<Edit>) {
    let (doc, o) = build(history, AS_DRAWN).unwrap_or_else(|e| panic!("as drawn: {e}"));
    let blends = ids(&doc, o).len();
    assert_eq!(blends, history.len() - plain, "{:?}", rows(&doc, o));
    let built: Vec<_> = variants(history.len())
        .into_iter()
        .filter_map(|how| build(history, how).ok().map(|d| (how, d)))
        .collect();
    let mut failures = Vec::new();
    let mut runs = 0;
    for i in 0..blends {
        for edit in edits(&history[plain + i]) {
            let (mut want, w) = (doc.clone(), o);
            let a = apply(&mut want, w, i, &edit);
            for (how, (d, p)) in &built {
                runs += 1;
                let (mut got, p) = (d.clone(), *p);
                if ids(&got, p) != ids(&doc, o) {
                    failures.push(format!("{how:?}: blends {:?}", rows(&got, p)));
                    continue;
                }
                let b = apply(&mut got, p, i, &edit);
                let what = format!("blend {i}, {edit:?}, {how:?}");
                if a != b {
                    failures.push(format!("{what}: {b:?}, as drawn {a:?}"));
                } else if let Some(f) = difference(&want, &got, w, p) {
                    failures.push(format!("{what}: {f}"));
                }
            }
        }
    }
    report(failures, runs);
}

fn removes(history: &[Step], plain: usize) {
    answers_the_same(history, plain, |_| vec![Edit::Remove]);
}

fn resizes(history: &[Step], plain: usize) {
    answers_the_same(history, plain, |s| {
        vec![
            Edit::Resize(s.profile.clone()),
            Edit::Resize(smaller(&s.profile)),
        ]
    });
}

macro_rules! history {
    ($name:ident, $history:expr) => {
        history!($name, $history, plain: 0);
    };
    ($name:ident, $history:expr, plain: $plain:expr) => {
        mod $name {
            use super::*;

            #[test]
            fn builds_the_same_however_stored() {
                builds_the_same(&$history, $plain);
            }

            #[test]
            fn removes_the_same_however_stored() {
                removes(&$history, $plain);
            }

            #[test]
            fn resizes_the_same_however_stored() {
                resizes(&$history, $plain);
            }
        }
    };
}

history!(
    a_chamfer_and_two_rounds,
    steps(chamfer_and_two_rounds(top()))
);

history!(
    the_chamfer_turned_the_other_way,
    steps(chamfer_and_two_rounds(Vec3::new(0.0, 1.0, 0.0)))
);

history!(
    two_chamfers_and_a_round,
    steps(two_chamfers_and_a_round()),
    plain: 1
);

history!(
    rounds_and_even_chamfers,
    steps([
        one(mm(100.0, 30.0, 40.0), round(3.0)),
        one(mm(50.0, 60.0, 40.0), chamfer(2.0, 2.0)),
        one(mm(0.0, 60.0, 20.0), round(2.0)),
        along(mm(50.0, 0.0, 0.0), chamfer(5.0, 5.0)),
    ])
);

fn large_chamfer_round_small_chamfer() -> Vec<Step> {
    steps([
        along(mm(0.0, 30.0, 40.0), chamfer(5.0, 5.0)),
        along(mm(0.0, 0.0, 20.0), round(1.0)),
        one(mm(50.0, 0.0, 40.0), chamfer(1.0, 1.0)),
    ])
}

history!(
    a_large_chamfer_a_round_and_a_small_chamfer,
    large_chamfer_round_small_chamfer()
);

history!(
    a_propagated_round_past_a_rounded_upright,
    steps([
        one(mm(100.0, 0.0, 20.0), round(10.0)),
        along(mm(50.0, 0.0, 40.0), round(3.0)),
        one(mm(0.0, 60.0, 20.0), round(2.0)),
    ])
);

history!(
    two_edges_rounded_at_once_and_an_upright,
    [
        Step {
            clicks: vec![mm(50.0, 0.0, 40.0), mm(50.0, 60.0, 40.0)],
            propagate: false,
            profile: round(3.0),
            primary: None,
        },
        Step::from(one(mm(0.0, 60.0, 20.0), round(2.0))),
    ]
);

/// The numberings do what they are for: every edge of the box is stored
/// each way by one of them, and each is the box the drawing gives.
#[test]
fn reference_the_numberings_store_every_box_edge_each_way() {
    let (drawn, d) = drawn_box();
    let mut seen = vec![[false; 2]; 12];
    for order in numberings() {
        let (doc, o) = numbered_box(order);
        let obj = doc.object(o).unwrap();
        assert!(same(drawn.object(d).unwrap(), obj), "{order:?}");
        for (k, [a, b]) in box_edges().into_iter().enumerate() {
            let middle = corner(a) + (corner(b) - corner(a)) * 0.5;
            let (p, _) = obj.edge_endpoints(edge_through(obj, middle)).unwrap();
            seen[k][usize::from(!p.approx_eq(corner(a), 1e-9))] = true;
        }
    }
    assert!(seen.iter().all(|s| s[0] && s[1]), "{seen:?}");
}

/// Resizing the first chamfer of two beside a rounded upright to a quarter of
/// its size succeeds, however the history is stored, though it does not keep
/// all three blends: the resized chamfer and every other blend still listed
/// are intact, the answer is the same live,
/// reopened and in every numbering, and Undo restores all three.
#[test]
fn the_first_of_two_chamfers_beside_a_round_resizes_smaller() {
    let history = large_chamfer_round_small_chamfer();
    let edit = Edit::Resize(chamfer(1.25, 1.25));
    let mut first: Option<(Document, ObjectId)> = None;
    let mut failures = Vec::new();
    let mut all = vec![AS_DRAWN];
    all.extend(variants(history.len()));
    for &how in &all {
        let (mut doc, o) = match build(&history, how) {
            Ok(x) => x,
            Err(e) => {
                failures.push(format!("{how:?}: {e}"));
                continue;
            }
        };
        let before = doc.clone();
        let id = ids(&doc, o)[0];
        if let Err(e) = apply(&mut doc, o, 0, &edit) {
            failures.push(format!("{how:?}: {e}"));
            continue;
        }
        assert_valid_solid(doc.object(o).unwrap());
        let left = rows(&doc, o);
        let resized = left.iter().find(|r| r.id == id);
        if !all_intact(&doc, o)
            || left.len() >= history.len()
            || resized.is_none_or(|r| r.size != Some(1_250_000))
        {
            failures.push(format!("{how:?}: leaves {left:?}"));
        }
        let again = reopened(&doc);
        if let Some(f) = difference(&doc, &again, o, o) {
            failures.push(format!("{how:?}: reopened after the resize: {f}"));
        }
        match &first {
            Some((d, p)) => {
                if let Some(f) = difference(d, &doc, *p, o) {
                    failures.push(format!("{how:?}: {f}"));
                }
            }
            None => first = Some((doc.clone(), o)),
        }
        doc.undo().expect("the resize is undone");
        assert_all_intact(&doc, o, 3, "undone");
        if let Some(f) = difference(&before, &doc, o, o) {
            failures.push(format!("{how:?}: after Undo: {f}"));
        }
    }
    report(failures, all.len());
}

// ───────────────────────────────── a put-back keeps off another's edges
//
// Taking the first of two chamfers off a rounded upright would put the second
// back over the round's arc, to stop where the removed chamfer's edge carries
// on sharp and tangent to the arc. A chain cannot end there, so that put-back
// is unbuildable: the command that made the round leaves the first chamfer as
// plain geometry, and no answer runs the second one's rail on past the arc.

fn has_vertex(doc: &Document, o: ObjectId, p: Point3) -> bool {
    doc.object(o)
        .unwrap()
        .vertices()
        .values()
        .any(|v| v.position.approx_eq(p, 1e-9))
}

/// The back top edge is one sharp edge from `x` to the box's end.
fn assert_back_top_sharp(doc: &Document, o: ObjectId, x: f64, what: &str) {
    let obj = doc.object(o).unwrap();
    let (p, q) = obj
        .edge_endpoints(edge_through(obj, mm(50.0, 60.0, 40.0)))
        .unwrap();
    let (p, q) = if p.x < q.x { (p, q) } else { (q, p) };
    assert!(
        p.approx_eq(mm(x, 60.0, 40.0), 1e-9) && q.approx_eq(mm(100.0, 60.0, 40.0), 1e-9),
        "{what}: the back top edge runs {p:?} to {q:?}"
    );
}

/// The first chamfer, on the back top edge, still cuts that edge away: no
/// vertex lies on it between the box's ends, as one would if the chamfer were
/// off or another's rail had run on into it.
fn assert_back_top_cut(doc: &Document, o: ObjectId, what: &str) {
    for v in doc.object(o).unwrap().vertices().values() {
        let p = v.position;
        assert!(
            !((p.y - 60.0 * MM).abs() < 1e-9
                && (p.z - 40.0 * MM).abs() < 1e-9
                && p.x > 1e-9
                && p.x < 100.0 * MM - 1e-9),
            "{what}: a vertex at {p:?}"
        );
    }
}

/// `history` is a chamfer on the back top edge, a chamfer on the top edge at
/// x = 0 and a round on the upright between them. However it is stored, the
/// first chamfer is plain geometry and the other two are listed, intact;
/// asking to remove the first finds no blend and changes nothing; and neither
/// the solid nor the removal of either listed blend touches the first one's
/// edge.
fn the_first_is_converted(history: &[Step]) {
    let mut first: Option<(Document, ObjectId)> = None;
    let mut all = vec![AS_DRAWN];
    all.extend(variants(history.len()));
    for how in all {
        let what = format!("{how:?}");
        let (mut doc, o) = build(history, how).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_listed(&doc, o, 3, 1, &what);
        assert_back_top_cut(&doc, o, &what);
        let before = doc.clone();
        assert_eq!(
            doc.remove_blend(o, BlendId(1)).map(|_| ()),
            Err(DocumentError::Blend(BlendError::UnknownBlend)),
            "{what}"
        );
        if let Some(f) = difference(&before, &doc, o, o) {
            panic!("{what}: after the refusal: {f}");
        }
        if let Some(f) = difference(&doc, &reopened(&doc), o, o) {
            panic!("{what}: reopened: {f}");
        }
        for i in 0..2 {
            let mut d = before.clone();
            apply(&mut d, o, i, &Edit::Remove)
                .unwrap_or_else(|e| panic!("{what}: removing blend {i}: {e}"));
            assert_valid_solid(d.object(o).unwrap());
            assert!(all_intact(&d, o), "{what}: {:?}", rows(&d, o));
            assert_back_top_cut(&d, o, &what);
        }
        match &first {
            Some((d, p)) => {
                if let Some(f) = difference(d, &doc, *p, o) {
                    panic!("{what}: {f}");
                }
            }
            None => first = Some((doc.clone(), o)),
        }
    }
}

/// With an uneven second chamfer (1 mm down, 2 mm across) and a round of
/// 2.5 mm.
#[test]
fn a_put_back_uneven_chamfer_stops_short_of_a_removed_chamfers_edge() {
    let [a, b, _] = two_chamfers_and_a_round();
    the_first_is_converted(&steps([a, b, one(mm(0.0, 60.0, 20.0), round(2.5))]));
}

/// The same with even chamfers, whose sides cannot be mistaken.
#[test]
fn a_put_back_even_chamfer_stops_short_of_a_removed_chamfers_edge() {
    the_first_is_converted(&steps([
        one(mm(50.0, 60.0, 40.0), chamfer(5.0, 5.0)),
        one(mm(0.0, 30.0, 40.0), chamfer(1.0, 1.0)),
        one(mm(0.0, 60.0, 20.0), round(2.0)),
    ]));
}

/// As drawn, with the round at 2 mm: the first chamfer is plain geometry, the
/// same however stored and reopened, and the second keeps its sides (1 mm
/// down, 2 mm across), nowhere built mirrored.
#[test]
fn the_first_of_two_chamfers_beside_a_round_is_plain_geometry() {
    let history = steps(two_chamfers_and_a_round());
    the_first_is_converted(&history);
    let mut all = vec![AS_DRAWN];
    all.extend(variants(history.len()));
    for how in all {
        let what = format!("{how:?}");
        let (doc, o) = build(&history, how).unwrap_or_else(|e| panic!("{what}: {e}"));
        let again = reopened(&doc);
        for d in [&doc, &again] {
            assert_first_chamfer_plain(d, o, &what);
            for p in [mm(0.0, 0.0, 39.0), mm(2.0, 0.0, 40.0)] {
                assert!(has_vertex(d, o, p), "{what}: no vertex at {p:?}");
            }
            for p in [mm(0.0, 0.0, 38.0), mm(1.0, 0.0, 40.0)] {
                assert!(!has_vertex(d, o, p), "{what}: mirrored, a vertex at {p:?}");
            }
        }
    }
}

/// The same history as an older build saved it still lists the first chamfer,
/// as a blend that reads modified. Removing it succeeds: the second chamfer,
/// which cannot be put back, goes with it, the round stays, the removed
/// chamfer's edge is left sharp, the result reads the same after a reopen,
/// and Undo restores the file's solid and blends.
#[test]
fn removing_the_first_of_two_chamfers_beside_a_round_leaves_its_edge_sharp() {
    let mut doc = Document::load(&fixture("two_chamfers_and_a_round.hew")).unwrap();
    let o = doc.visible_object_ids()[0];
    let before = doc.clone();
    let was = ids(&doc, o);
    apply(&mut doc, o, 0, &Edit::Remove).unwrap();
    assert_valid_solid(doc.object(o).unwrap());
    assert_eq!(ids(&doc, o), was[2..], "{:?}", rows(&doc, o));
    assert!(all_intact(&doc, o), "{:?}", rows(&doc, o));
    assert_back_top_sharp(&doc, o, 2.0, "removed");
    for p in [
        mm(0.0, 0.0, 38.0),
        mm(1.0, 0.0, 40.0),
        mm(0.0, 0.0, 39.0),
        mm(2.0, 0.0, 40.0),
    ] {
        assert!(!has_vertex(&doc, o, p), "a vertex at {p:?}");
    }
    if let Some(f) = difference(&doc, &reopened(&doc), o, o) {
        panic!("reopened after the removal: {f}");
    }
    doc.undo().expect("the removal is undone");
    if let Some(f) = difference(&before, &doc, o, o) {
        panic!("after Undo: {f}");
    }
}
