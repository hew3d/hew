//! Executable specs for what an edit says about the other blends: the
//! report of Fillet, Resize, Remove and Push/Pull on a blend facet, and
//! each of their previews, carries two lists of blend ids. `removed` holds
//! the blends that were intact before and are gone after (their sharp
//! edges are back); `converted` holds those that are plain geometry after
//! (faces kept, tag and record gone), the edited blend itself included when
//! its own resize left it plain. The blend a Remove or Push/Pull was given
//! is never in `removed`: the person named it.
//!
//! The oracle reads only the solid. A blend that was intact before and is
//! not listed after was lost, and was converted when its old facets still
//! lie on faces that carry no blend tag (most of its facets, by their
//! middles), removed otherwise. The lists must equal that, over every
//! history the other blend specs use, and a preview's lists must equal the
//! commit's.
//!
//! Each command also logs one line, target `kernel::op`, with the fields
//! `removed` and `converted`, each the ids in ascending order joined by
//! commas ("2,3"; empty for none), whenever either list is not empty.
//!
//! The box is 100 x 60 x 40 mm with a corner at the origin.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use crate::blend_history_intact_specs::{self as intact, Cmd, MM, chamfer, facing, mm, one, round};
use crate::blend_named_face_specs as named;
use crate::blend_reload_side_rulings_specs as rulings;
use crate::common::blend_twin::{self as twin, Op};
use crate::common::curves::basis;
use kernel::{
    BlendEffects, BlendKind, BlendProfile, BlendSpec, CornerStyle, Document, FaceId, Object,
    ObjectId, Point3,
};

// ──────────────────────────────────────────────────────────── the commands

#[derive(Clone, Debug)]
enum Command {
    Resize(kernel::BlendId, BlendProfile),
    Remove(kernel::BlendId),
    /// Push/Pull on the `nth` facet of the blend, by a distance.
    Push(kernel::BlendId, usize, f64),
    /// A new Fillet, the way the history applies it.
    Fillet(Cmd),
}

impl Command {
    /// The blend the person named, if any.
    fn target(&self) -> Option<kernel::BlendId> {
        match self {
            Command::Resize(id, _) | Command::Remove(id) | Command::Push(id, ..) => Some(*id),
            Command::Fillet(_) => None,
        }
    }

    fn name(&self) -> String {
        match self {
            Command::Resize(id, p) => format!("resize {} to {}", id.0, twin::short(p)),
            Command::Remove(id) => format!("remove {}", id.0),
            Command::Push(id, n, d) => format!("push facet {n} of {} by {} mm", id.0, d / MM),
            Command::Fillet(c) => format!("fillet at {:?} {}", c.at, twin::short(&c.profile)),
        }
    }
}

fn fillet_spec(obj: &Object, c: &Cmd) -> BlendSpec {
    let clicked = intact::edge_through(obj, c.at);
    let primary = c.primary.map(|n| {
        let (f, g) = obj.edge_faces_for_test(clicked).unwrap();
        [f, g]
            .into_iter()
            .find(|&f| obj.faces()[f].plane.normal().approx_eq(n, 1e-9))
            .expect("a face facing the named side")
    });
    BlendSpec {
        pick: None,
        edges: obj.picked_edge(clicked, c.propagate),
        profile: c.profile.clone(),
        primary,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

fn facet(doc: &Document, o: ObjectId, id: kernel::BlendId, nth: usize) -> Option<FaceId> {
    twin::facets(doc.object(o)?, id).get(nth).copied()
}

fn sorted(mut v: Vec<kernel::BlendId>) -> Vec<u32> {
    v.sort();
    v.dedup();
    v.iter().map(|b| b.0).collect()
}

fn effects_of(e: &BlendEffects) -> (Vec<u32>, Vec<u32>) {
    (sorted(e.removed.clone()), sorted(e.converted.clone()))
}

/// What the commit says, with the document it left.
fn commit(doc: &Document, o: ObjectId, cmd: &Command) -> Result<(BlendEffects, Document), String> {
    let mut d = doc.clone();
    let e = |e: kernel::DocumentError| format!("{e:?}");
    let effects = match cmd {
        Command::Resize(id, p) => {
            let (r, _) = d.resize_blend(o, *id, p).map_err(e)?;
            BlendEffects {
                extended: Vec::new(),
                removed: r.removed,
                converted: r.converted,
            }
        }
        Command::Remove(id) => d.remove_blend_reported(o, *id).map_err(e)?.0,
        Command::Push(id, nth, dist) => {
            let face = facet(doc, o, *id, *nth).ok_or("no such facet")?;
            d.push_pull_blend_reported(o, face, *dist).map_err(e)?.0
        }
        Command::Fillet(c) => {
            let spec = fillet_spec(doc.object(o).unwrap(), c);
            let (r, _) = d.blend_edges(o, &spec).map_err(e)?;
            BlendEffects {
                extended: Vec::new(),
                removed: r.removed,
                converted: r.converted,
            }
        }
    };
    Ok((effects, d))
}

/// What the preview says and whether its size was clamped (a clamped
/// preview is a different command from the commit asked for); `None` where
/// the command has no preview (Remove) or the preview refuses.
fn preview(doc: &Document, o: ObjectId, cmd: &Command) -> Option<(BlendEffects, bool)> {
    let (removed, converted, clamped) = match cmd {
        Command::Remove(_) => return None,
        Command::Resize(id, p) => {
            let v = doc.resize_blend_preview(o, *id, p).ok()?;
            (v.removed, v.converted, v.clamped.is_some())
        }
        Command::Push(id, nth, dist) => {
            let face = facet(doc, o, *id, *nth)?;
            let v = doc.push_pull_blend_preview(o, face, *dist).ok()?;
            (v.removed, v.converted, v.clamped.is_some())
        }
        Command::Fillet(c) => {
            let spec = fillet_spec(doc.object(o).unwrap(), c);
            let v = doc.blend_preview(o, &spec).ok()?;
            (v.removed, v.converted, v.clamped.is_some())
        }
    };
    Some((
        BlendEffects {
            extended: Vec::new(),
            removed,
            converted,
        },
        clamped,
    ))
}

// ───────────────────────────────────────────────────────────── the oracle

fn intact_ids(doc: &Document, o: ObjectId) -> BTreeSet<kernel::BlendId> {
    doc.blend_features(o)
        .unwrap()
        .iter()
        .filter(|f| f.intact)
        .map(|f| f.id)
        .collect()
}

fn listed_ids(doc: &Document, o: ObjectId) -> BTreeSet<kernel::BlendId> {
    doc.blend_features(o)
        .unwrap()
        .iter()
        .map(|f| f.id)
        .collect()
}

fn middle(obj: &Object, f: FaceId) -> Point3 {
    let ring: Vec<Point3> = obj.loop_positions(obj.faces()[f].outer_loop).collect();
    let n = ring.len() as f64;
    let s = ring
        .iter()
        .fold([0.0; 3], |a, p| [a[0] + p.x, a[1] + p.y, a[2] + p.z]);
    Point3::new(s[0] / n, s[1] / n, s[2] / n)
}

/// Whether `p` lies on face `f` (its plane to a micrometer, inside its
/// outer ring).
fn on_face(obj: &Object, f: FaceId, p: Point3) -> bool {
    let face = &obj.faces()[f];
    if face.plane.signed_distance(p).abs() > 1e-6 {
        return false;
    }
    let (u, v) = basis(face.plane.normal());
    let at = |q: Point3| {
        (
            q.x * u.x + q.y * u.y + q.z * u.z,
            q.x * v.x + q.y * v.y + q.z * v.z,
        )
    };
    let ring: Vec<(f64, f64)> = obj.loop_positions(face.outer_loop).map(at).collect();
    let (px, py) = at(p);
    let mut inside = false;
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        if (a.1 > py) != (b.1 > py) && px < (b.0 - a.0) * (py - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
    }
    inside
}

/// Whether most of blend `id`'s facets in `before` are still there in
/// `after` as faces that carry no blend.
fn plain_after(before: &Object, id: kernel::BlendId, after: &Object) -> bool {
    let facets = twin::facets(before, id);
    let kept = facets
        .iter()
        .filter(|&&f| {
            let p = middle(before, f);
            after
                .faces()
                .iter()
                .any(|(g, face)| face.blend.is_none() && on_face(after, g, p))
        })
        .count();
    2 * kept > facets.len()
}

fn tagged(obj: &Object) -> usize {
    obj.faces()
        .iter()
        .filter(|(_, f)| f.blend.is_some())
        .count()
}

/// The lists the solid says the command must report.
fn expected(
    before: &Document,
    after: &Document,
    o: ObjectId,
    cmd: &Command,
) -> (Vec<u32>, Vec<u32>) {
    let lost: Vec<kernel::BlendId> = intact_ids(before, o)
        .difference(&listed_ids(after, o))
        .copied()
        .collect();
    let (b, a) = (before.object(o).unwrap(), after.object(o).unwrap());
    let (mut removed, mut converted) = (Vec::new(), Vec::new());
    for id in lost {
        // A resize that leaves its own blend plain converts it (present, untagged), even when no old-size
        // facet is left to match. A resize that rebuilds the run gives more tagged faces
        // than before and only re-mints ids; that is not a conversion.
        // The edited blend is never removed.
        let edited_in_place = matches!(cmd, Command::Resize(..))
            && Some(id) == cmd.target()
            && tagged(a) <= tagged(b);
        if edited_in_place || plain_after(b, id, a) {
            converted.push(id);
        } else if Some(id) != cmd.target() {
            removed.push(id);
        }
    }
    (sorted(removed), sorted(converted))
}

// ───────────────────────────────────────────────────────────── the sweep

fn review_histories() -> Vec<(String, Vec<Cmd>)> {
    let up = |r| one(mm(0.0, 60.0, 20.0), round(r));
    let up_right = |r| one(mm(100.0, 60.0, 20.0), round(r));
    let back = |a, b, y, z| facing(one(mm(50.0, 60.0, 40.0), chamfer(a, b)), 0.0, y, z);
    let (wall, top) = (|a, b| back(a, b, 1.0, 0.0), |a, b| back(a, b, 0.0, 1.0));
    vec![
        ("up, back".into(), vec![up(2.5), wall(1.0, 2.0)]),
        (
            "two ups, back".into(),
            vec![up(2.5), up_right(2.5), wall(1.0, 2.0)],
        ),
        (
            "two ups, back on top".into(),
            vec![up(3.0), up_right(3.0), top(2.0, 1.0)],
        ),
        ("back, up".into(), vec![wall(1.0, 2.0), up(3.0)]),
        (
            "up, back, up".into(),
            vec![up(2.5), wall(1.0, 2.0), up_right(4.0)],
        ),
        ("up, back on top".into(), vec![up(2.5), top(1.0, 2.0)]),
        (
            "rounded upright, back chamfer".into(),
            vec![named::rounded_upright(2.0), named::back_chamfer()],
        ),
        ("four chamfers".into(), rulings::four_chamfers().to_vec()),
    ]
}

fn histories() -> Vec<(String, Vec<Cmd>)> {
    let mut all: Vec<(String, Vec<Cmd>)> = intact::every_history()
        .into_iter()
        .map(|(n, c, _)| (n, c))
        .collect();
    all.extend(review_histories());
    all
}

/// `cmds` on a fresh box, or `None` where one of them is refused (a
/// history the box does not take is not one these specs run).
fn build(cmds: &[Cmd]) -> Option<(Document, ObjectId)> {
    let (mut doc, o) = intact::drawn_box();
    for c in cmds {
        intact::try_blend(&mut doc, o, c).ok()?;
    }
    Some((doc, o))
}

struct Case {
    name: String,
    doc: Document,
    object: ObjectId,
    commands: Vec<Command>,
}

/// The removed-chamfer history: a chamfer 1 x 2 on the back top edge, a round of 3 on
/// the top-right edge, a round of 2 on the back-left upright.
fn d19() -> (Document, ObjectId, kernel::BlendId, kernel::BlendId) {
    let (doc, o) = intact::run(&intact::chamfer_and_two_rounds(intact::top()));
    let rows = doc.blend_features(o).unwrap();
    assert_eq!(rows.len(), 3, "built: {rows:?}");
    let chamfer = rows
        .iter()
        .find(|f| f.kind == BlendKind::Chamfer)
        .expect("the chamfer")
        .id;
    let round3 = rows
        .iter()
        .find(|f| {
            f.kind != BlendKind::Chamfer && f.size.is_some_and(|s| (s / MM - 3.0).abs() < 1e-6)
        })
        .expect("the round of 3")
        .id;
    (doc, o, chamfer, round3)
}

/// Every history's every blend with the commands of the twin specs on it,
/// each blend also resized to the review sizes, each later command of the
/// history as a new Fillet on what came before it, and the two named
/// commands. `keep` picks the kinds of command.
fn sweep(keep: impl Fn(&Command) -> bool) -> Vec<Case> {
    let mut out = Vec::new();
    for (name, cmds) in histories() {
        let Some((doc, o)) = build(&cmds) else {
            eprintln!("skipped: {name} is refused by the box");
            continue;
        };
        let obj = doc.object(o).unwrap();
        let mut commands = Vec::new();
        for f in doc.blend_features(o).unwrap() {
            for op in twin::ops_on(obj, &f) {
                match op {
                    Op::Resize(id, p) => commands.push(Command::Resize(id, p)),
                    Op::Remove(id) => commands.push(Command::Remove(id)),
                    Op::Push(id, n, d) => commands.push(Command::Push(id, n, d)),
                    _ => {}
                }
            }
            for p in [
                round(1.0),
                round(2.5),
                round(5.0),
                chamfer(1.0, 2.0),
                chamfer(3.0, 3.0),
                chamfer(30.0, 50.0),
            ] {
                commands.push(Command::Resize(f.id, p));
            }
        }
        commands.retain(&keep);
        out.push(Case {
            name: name.clone(),
            doc,
            object: o,
            commands,
        });
        if keep(&Command::Fillet(cmds[0].clone())) {
            for k in 1..cmds.len() {
                let Some((doc, o)) = build(&cmds[..k]) else {
                    continue;
                };
                out.push(Case {
                    name: format!("{name}, command {}", k + 1),
                    doc,
                    object: o,
                    commands: vec![Command::Fillet(cmds[k].clone())],
                });
            }
        }
    }
    // The removed-chamfer history, round 3 resized to 1, and the own-blend-plain trigger.
    let (doc, o, _, round3) = d19();
    out.push(Case {
        name: "removed chamfer".into(),
        doc,
        object: o,
        commands: vec![Command::Resize(round3, round(1.0))]
            .into_iter()
            .filter(&keep)
            .collect(),
    });
    let (doc, o, id, to) = rulings::resized_blend_may_end_plain();
    out.push(Case {
        name: "own blend plain".into(),
        doc,
        object: o,
        commands: vec![Command::Resize(id, to)]
            .into_iter()
            .filter(&keep)
            .collect(),
    });
    out
}

fn is_push(c: &Command) -> bool {
    matches!(c, Command::Push(..))
}

fn not_push(c: &Command) -> bool {
    !is_push(c)
}

// ───────────────────────────────────────────────────── (a) lists equal the solid

fn list_faults(keep: impl Fn(&Command) -> bool, both_kinds: bool) -> String {
    let (mut faults, mut total, mut with_removed, mut with_converted) = (Vec::new(), 0, 0, 0);
    for case in sweep(keep) {
        for cmd in &case.commands {
            let Ok((got, after)) = commit(&case.doc, case.object, cmd) else {
                continue;
            };
            total += 1;
            let want = expected(&case.doc, &after, case.object, cmd);
            let have = effects_of(&got);
            with_removed += usize::from(!want.0.is_empty());
            with_converted += usize::from(!want.1.is_empty());
            if have != want {
                faults.push(format!(
                    "{}: {}: reports removed {:?} converted {:?}, the solid says removed {:?} converted {:?}",
                    case.name, cmd.name(), have.0, have.1, want.0, want.1
                ));
            }
        }
    }
    assert!(total > 0, "no command ran");
    // Vacuity guard: the histories do remove and convert.
    if with_removed + with_converted == 0
        || (both_kinds && (with_removed == 0 || with_converted == 0))
    {
        faults.push(format!(
            "of {total} commands {with_removed} lost a blend to removal and {with_converted} to conversion; the sweep must hold both"
        ));
    }
    if faults.is_empty() {
        String::new()
    } else {
        format!(
            "{} faults in {total} commands\n{}",
            faults.len(),
            faults.join("\n")
        )
    }
}

#[test]
fn a_resize_remove_or_fillet_lists_the_blends_it_removed_and_converted() {
    let faults = list_faults(not_push, true);
    assert!(faults.is_empty(), "\n{faults}");
}

#[test]
fn a_facet_push_pull_lists_the_blends_it_removed_and_converted() {
    let faults = list_faults(is_push, false);
    assert!(faults.is_empty(), "\n{faults}");
}

// ───────────────────────────────────────── (a) a preview lists what the commit does

fn preview_faults(keep: impl Fn(&Command) -> bool) -> String {
    let (mut faults, mut compared) = (Vec::new(), 0);
    for case in sweep(keep) {
        for cmd in &case.commands {
            let Some((shown, clamped)) = preview(&case.doc, case.object, cmd) else {
                continue;
            };
            if clamped {
                continue;
            }
            let Ok((got, after)) = commit(&case.doc, case.object, cmd) else {
                continue;
            };
            compared += 1;
            // The commit's own report is held to the solid by the specs
            // above; the preview is held to both.
            let want = expected(&case.doc, &after, case.object, cmd);
            if effects_of(&shown) != effects_of(&got) || effects_of(&shown) != want {
                faults.push(format!(
                    "{}: {}: the preview lists {:?}, the commit {:?}, the solid says {:?}",
                    case.name,
                    cmd.name(),
                    effects_of(&shown),
                    effects_of(&got),
                    want
                ));
            }
        }
    }
    assert!(compared > 0, "no preview was compared with its commit");
    faults.join("\n")
}

#[test]
fn a_resize_or_fillet_preview_lists_what_its_commit_lists() {
    let faults = preview_faults(|c| matches!(c, Command::Resize(..) | Command::Fillet(_)));
    assert!(faults.is_empty(), "\n{faults}");
}

#[test]
fn a_facet_push_pull_preview_lists_what_its_commit_lists() {
    let faults = preview_faults(is_push);
    assert!(faults.is_empty(), "\n{faults}");
}

#[test]
fn the_near_blend_push_reports_a_facet_as_the_facet_push_does() {
    let mut compared = 0;
    for case in sweep(is_push) {
        for cmd in &case.commands {
            let Command::Push(id, nth, dist) = cmd else {
                continue;
            };
            let Some(face) = facet(&case.doc, case.object, *id, *nth) else {
                continue;
            };
            let mut a = case.doc.clone();
            let mut b = case.doc.clone();
            let Ok((direct, _)) = a.push_pull_blend_reported(case.object, face, *dist) else {
                continue;
            };
            let (_, via) = b
                .push_pull_near_blend_reported(kernel::PushSite::World, case.object, face, *dist)
                .unwrap_or_else(|e| panic!("{}: {}: {e:?}", case.name, cmd.name()));
            compared += 1;
            assert_eq!(
                effects_of(&via),
                effects_of(&direct),
                "{}: {}",
                case.name,
                cmd.name()
            );
            assert_eq!(
                effects_of(&via),
                expected(&case.doc, &b, case.object, cmd),
                "{}: {}: what the solid says",
                case.name,
                cmd.name()
            );
        }
    }
    assert!(compared > 0, "no facet push ran");
}

// ──────────────────────────────────────────────────────── (b) the removed-chamfer history

#[test]
fn d19_resizing_round_3_to_1_removes_the_chamfer() {
    let (doc, o, chamfer_id, round3) = d19();
    let cmd = Command::Resize(round3, round(1.0));
    let (got, after) = commit(&doc, o, &cmd).expect("the resize builds");
    assert!(
        got.removed.contains(&chamfer_id),
        "the chamfer {chamfer_id:?} is in removed: removed {:?}, converted {:?}, solid {:?}",
        got.removed,
        got.converted,
        expected(&doc, &after, o, &cmd)
    );
    assert!(
        !got.removed.contains(&round3) && !got.converted.contains(&chamfer_id),
        "the resized round is not removed and the chamfer is not converted: {got:?}"
    );
    if let Some((shown, clamped)) = preview(&doc, o, &cmd) {
        assert!(!clamped, "the preview takes the size asked");
        assert!(
            shown.removed.contains(&chamfer_id),
            "the preview lists the chamfer too: {shown:?}"
        );
    } else {
        panic!("the preview refuses a resize its commit takes");
    }
}

// ───────────────────────────────────────────────────── (c) the own-blend-plain trigger

#[test]
fn d17_a_resize_that_leaves_its_own_blend_plain_lists_it_as_converted() {
    let (doc, o, id, to) = rulings::resized_blend_may_end_plain();
    let cmd = Command::Resize(id, to);
    let (got, after) = commit(&doc, o, &cmd).expect("the resize builds");
    assert!(
        !listed_ids(&after, o).contains(&id),
        "the trigger leaves blend {} plain (the premise of the own-blend-plain case)",
        id.0
    );
    assert!(
        got.converted.contains(&id),
        "blend {} is in converted: removed {:?}, converted {:?}",
        id.0,
        got.removed,
        got.converted
    );
    assert!(!got.removed.contains(&id), "and not in removed: {got:?}");
    let (shown, clamped) = preview(&doc, o, &cmd).expect("the preview answers");
    assert!(!clamped);
    assert!(
        shown.converted.contains(&id),
        "the preview lists it too: {shown:?}"
    );
}

// ─────────────────────────────────────────────────────────────── (d) the log

struct Lines(Arc<Mutex<Vec<(String, String)>>>);

impl tracing::Subscriber for Lines {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        #[derive(Default)]
        struct Fields(Option<String>, Option<String>);
        impl Fields {
            fn put(&mut self, name: &str, text: String) {
                let text = text.trim_matches('"').to_string();
                match name {
                    "removed" => self.0 = Some(text),
                    "converted" => self.1 = Some(text),
                    _ => {}
                }
            }
        }
        impl tracing::field::Visit for Fields {
            fn record_str(&mut self, f: &tracing::field::Field, v: &str) {
                self.put(f.name(), v.to_string());
            }
            fn record_debug(&mut self, f: &tracing::field::Field, v: &dyn std::fmt::Debug) {
                self.put(f.name(), format!("{v:?}"));
            }
        }
        if event.metadata().target() == "kernel::op" {
            let mut v = Fields::default();
            event.record(&mut v);
            if let (Some(r), Some(c)) = (v.0, v.1) {
                self.0.lock().unwrap().push((r, c));
            }
        }
    }
}

fn ids_of(text: &str) -> Vec<u32> {
    text.split(',')
        .filter(|s| !s.trim().is_empty())
        .map(|s| {
            s.trim()
                .parse()
                .unwrap_or_else(|_| panic!("an id in {text:?}"))
        })
        .collect()
}

/// The lines `cmd` logs. A callsite registered while another test's thread
/// had no subscriber stays disabled for everyone, so the command is run
/// again (on a copy; the answer does not change) until a line is heard.
fn logged(doc: &Document, o: ObjectId, cmd: &Command) -> Vec<(Vec<u32>, Vec<u32>)> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    tracing::subscriber::with_default(Lines(seen.clone()), || {
        for _ in 0..8 {
            drop(tracing::Dispatch::new(
                tracing::subscriber::NoSubscriber::default(),
            ));
            let _ = commit(doc, o, cmd);
            if !seen.lock().unwrap().is_empty() {
                break;
            }
        }
    });
    let all = seen.lock().unwrap().clone();
    all.iter().map(|(r, c)| (ids_of(r), ids_of(c))).collect()
}

/// The first command of the sweep the solid says loses a blend, as the
/// commit's logged line must name.
fn logs_one_line_naming_what_was_lost(keep: impl Fn(&Command) -> bool, what: &str) {
    for case in sweep(keep) {
        for cmd in &case.commands {
            let Ok((_, after)) = commit(&case.doc, case.object, cmd) else {
                continue;
            };
            let want = expected(&case.doc, &after, case.object, cmd);
            if want.0.is_empty() && want.1.is_empty() {
                continue;
            }
            let lines = logged(&case.doc, case.object, cmd);
            assert!(
                !lines.is_empty(),
                "{}: {}: no `kernel::op` line with removed and converted fields",
                case.name,
                cmd.name()
            );
            // Every attempt logs the same one line.
            for l in &lines {
                assert_eq!(
                    (sorted_ids(&l.0), sorted_ids(&l.1)),
                    want,
                    "{}: {}: the line names the wrong blends",
                    case.name,
                    cmd.name()
                );
            }
            return;
        }
    }
    eprintln!("no history in the sweep makes {what} lose a blend; its log line is not exercised");
}

fn sorted_ids(v: &[u32]) -> Vec<u32> {
    let mut v = v.to_vec();
    v.sort();
    v
}

#[test]
fn a_resize_logs_one_line_naming_what_it_removed_and_converted() {
    logs_one_line_naming_what_was_lost(|c| matches!(c, Command::Resize(..)), "a Resize");
}

#[test]
fn a_remove_logs_one_line_naming_what_it_removed_and_converted() {
    logs_one_line_naming_what_was_lost(|c| matches!(c, Command::Remove(_)), "a Remove");
}

#[test]
fn a_fillet_logs_one_line_naming_what_it_removed_and_converted() {
    logs_one_line_naming_what_was_lost(|c| matches!(c, Command::Fillet(_)), "a Fillet");
}

#[test]
fn a_facet_push_pull_logs_one_line_naming_what_it_removed_and_converted() {
    logs_one_line_naming_what_was_lost(is_push, "a facet Push/Pull");
}

// ─────────────────────────────────── (e) a Remove can remove a neighbor

/// Removing the blend with `target` from the saved file `name` removes the
/// chamfer `neighbor` with it and leaves only the 2 mm round: the commit,
/// the preview-free log line and the document agree.
fn a_remove_lists_its_neighbor_chamfer(name: &str, target: u32, neighbor: u32) {
    let doc = Document::load(&intact::fixture(name)).unwrap();
    let o = doc.visible_object_ids()[0];
    let (target, neighbor) = (kernel::BlendId(target), kernel::BlendId(neighbor));
    let cmd = Command::Remove(target);
    let (got, after) = commit(&doc, o, &cmd).expect("the removal builds");
    assert_eq!(
        effects_of(&got),
        (vec![neighbor.0], vec![]),
        "{name}: removing blend {} lists the chamfer {} in removed",
        target.0,
        neighbor.0
    );
    let left: Vec<(BlendKind, Option<i64>)> = after
        .blend_features(o)
        .unwrap()
        .iter()
        .map(|f| (f.kind, f.size.map(|s| (s / MM * 1000.0).round() as i64)))
        .collect();
    assert_eq!(left.len(), 1, "{name}: only the round is left: {left:?}");
    assert_ne!(left[0].0, BlendKind::Chamfer, "{name}: {left:?}");
    assert_eq!(left[0].1, Some(2000), "{name}: the 2 mm round: {left:?}");
    let lines = logged(&doc, o, &cmd);
    assert!(!lines.is_empty(), "{name}: the removal logs its line");
    for l in &lines {
        assert_eq!(
            (sorted_ids(&l.0), sorted_ids(&l.1)),
            (vec![neighbor.0], vec![]),
            "{name}: the log names the chamfer"
        );
    }
}

#[test]
fn removing_blend_1_of_two_chamfers_and_a_round_lists_the_second_chamfer_as_removed() {
    a_remove_lists_its_neighbor_chamfer("two_chamfers_and_a_round.hew", 1, 2);
}

#[test]
fn removing_blend_2_of_chamfer_and_two_rounds_lists_the_chamfer_as_removed() {
    a_remove_lists_its_neighbor_chamfer("chamfer_and_two_rounds.hew", 2, 1);
}
