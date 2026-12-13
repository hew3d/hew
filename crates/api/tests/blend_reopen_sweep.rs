//! Every blend made on the corpus models reads intact, and reads the same
//! after the document is saved and reopened: each scoreboard case at each
//! of its sizes, every sharp edge's chain alone as an uneven chamfer, and,
//! on the boxes and bosses, pairs of edges that meet, taken as an uneven
//! chamfer and a round in both orders.
//!
//! The blend commands are Preview features, so the whole file is compiled
//! into a preview build only.
#![cfg(hew_preview)]

use kernel::{
    BlendId, BlendKind, BlendProfile, BlendSpec, CornerStyle, Document, EdgeId, EntityRef,
    ObjectId, Point3,
};
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

mod common;
use common::*;

/// The boxes and bosses of the corpus: the models whose edge pairs are run.
const PAIR_MODELS: [&str; 4] = ["box", "faceted-plinth-seam", "slotted-box", "square-boss"];

const MM: f64 = 1e-3;

fn load_models() -> Vec<(String, Model)> {
    let mut files: Vec<_> = std::fs::read_dir(corpus_dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|path| {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path).unwrap();
            (name, serde_json::from_str(&text).unwrap())
        })
        .collect()
}

/// Per blend: its object's stable id, then its id, kind, size in nanometers
/// and whether it is intact.
type Rows = Vec<(u64, BlendId, BlendKind, Option<i64>, bool)>;

fn rows(doc: &Document) -> Rows {
    let mut out: Rows = doc
        .live_object_ids()
        .into_iter()
        .filter(|&o| {
            doc.object(o)
                .is_some_and(|x| x.faces().values().any(|f| f.blend.is_some()))
        })
        .flat_map(|o| {
            let sid = doc.sid_of(&EntityRef::Object(o)).unwrap();
            doc.blend_features(o).unwrap().into_iter().map(move |f| {
                let size = f.size.map(|s| (s * 1e9).round() as i64);
                (sid, f.id, f.kind, size, f.intact)
            })
        })
        .collect();
    out.sort_by_key(|r| (r.0, r.1));
    out
}

/// What is wrong with how the blends of `doc` read, before saving or after
/// reopening once and again.
fn reading_fault(doc: &Document) -> Option<String> {
    let live = rows(doc);
    if live.iter().any(|r| !r.4) {
        return Some(format!("not intact before saving: {live:?}"));
    }
    let mut again = doc.clone();
    for pass in 1..=2 {
        again = match Document::load(&again.save()) {
            Ok(d) => d,
            Err(e) => return Some(format!("reopening {pass}: {e:?}")),
        };
        let read = rows(&again);
        if read != live {
            return Some(format!(
                "reopening {pass}: {read:?}, before saving {live:?}"
            ));
        }
    }
    None
}

/// Runs `jobs` across the cores and fails with every fault found.
fn sweep<J: Sync>(jobs: Vec<J>, run: impl Fn(&J) -> (usize, Option<String>) + Sync) {
    let next = AtomicUsize::new(0);
    let built = AtomicUsize::new(0);
    let faults = Mutex::new(Vec::new());
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(job) = jobs.get(i) else { break };
                    let (n, fault) = run(job);
                    built.fetch_add(n, Ordering::Relaxed);
                    if let Some(f) = fault {
                        faults.lock().unwrap().push((i, f));
                    }
                }
            });
        }
    });
    let mut faults = faults.into_inner().unwrap();
    faults.sort();
    let built = built.into_inner();
    eprintln!(
        "{} runs, {built} built, {} read wrong",
        jobs.len(),
        faults.len()
    );
    assert!(built > 0, "nothing built");
    let shown: Vec<&str> = faults.iter().take(25).map(|f| f.1.as_str()).collect();
    assert!(
        faults.is_empty(),
        "{} of {built} read wrong:\n{}",
        faults.len(),
        shown.join("\n")
    );
}

#[test]
fn every_scoreboard_blend_reads_intact_after_reopening() {
    let models = load_models();
    let mut jobs = Vec::new();
    for (m, (_, model)) in models.iter().enumerate() {
        for (c, case) in model.cases.iter().enumerate() {
            for size in &case.sizes {
                jobs.push((m, c, size.clone()));
            }
        }
    }
    sweep(jobs, |(m, c, size)| {
        let (name, model) = &models[*m];
        let case = &model.cases[*c];
        let mut s = Session::build(model, name);
        for frame in &case.before {
            if !matches!(s.frame(frame), Called::Ok(_)) {
                return (0, None);
            }
        }
        let mut params = substitute(&case.params, &s.labels).unwrap();
        let key = case.sweep.clone().unwrap_or_else(|| {
            match case.method.as_str() {
                "hew.solid.chamfer" => "distance",
                _ => "radius",
            }
            .to_string()
        });
        params[key.as_str()] = json!(parse_length(size).unwrap());
        if !matches!(s.call(&case.method, params), Called::Ok(_)) {
            return (0, None);
        }
        let fault = reading_fault(&s.doc).map(|f| format!("{name}/{} at {size}: {f}", case.id));
        (1, fault)
    });
}

#[derive(Clone, Copy)]
enum Take {
    Uneven,
    Round,
}

impl Take {
    fn profile(self) -> BlendProfile {
        match self {
            Take::Uneven => BlendProfile::Chamfer {
                setback_a: 0.5 * MM,
                setback_b: MM,
            },
            Take::Round => BlendProfile::Round {
                radius: 0.5 * MM,
                segments: 6,
            },
        }
    }
}

fn blend(doc: &mut Document, o: ObjectId, e: EdgeId, take: Take) -> bool {
    let obj = doc.object(o).unwrap();
    let spec = BlendSpec {
        pick: None,
        edges: obj.picked_edge(e, true),
        profile: take.profile(),
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    !spec.edges.is_empty() && doc.blend_edges(o, &spec).is_ok()
}

/// The sharp edges of `o`, one for each chain a click picks.
fn chains(doc: &Document, o: ObjectId) -> Vec<EdgeId> {
    let obj = doc.object(o).unwrap();
    let mut seen = BTreeSet::new();
    obj.sharp_edges()
        .into_iter()
        .filter(|&e| {
            let mut chain = obj.picked_edge(e, true);
            chain.sort();
            !chain.is_empty() && seen.insert(chain)
        })
        .collect()
}

#[test]
fn every_single_uneven_chamfer_reads_intact_after_reopening() {
    let models = load_models();
    let mut jobs = Vec::new();
    for (m, (name, model)) in models.iter().enumerate() {
        let s = Session::build(model, name);
        for o in s.doc.live_object_ids() {
            jobs.extend(chains(&s.doc, o).into_iter().map(|e| (m, o, e)));
        }
    }
    sweep(jobs, |&(m, o, e)| {
        let (name, model) = &models[m];
        let mut s = Session::build(model, name);
        if !blend(&mut s.doc, o, e, Take::Uneven) {
            return (0, None);
        }
        (
            1,
            reading_fault(&s.doc).map(|f| format!("{name} {e:?}: {f}")),
        )
    });
}

#[test]
fn every_pair_of_meeting_edges_reads_intact_after_reopening() {
    let models = load_models();
    let mut jobs = Vec::new();
    for (m, (name, model)) in models.iter().enumerate() {
        if !PAIR_MODELS.contains(&name.as_str()) {
            continue;
        }
        let s = Session::build(model, name);
        for o in s.doc.live_object_ids() {
            let obj = s.doc.object(o).unwrap();
            let sharp = obj.sharp_edges();
            for e in chains(&s.doc, o) {
                let (a, b) = obj.edge_endpoints(e).unwrap();
                let taken = obj.picked_edge(e, true);
                for &f in &sharp {
                    let (c, d) = obj.edge_endpoints(f).unwrap();
                    let meet = [a, b]
                        .iter()
                        .any(|&p| [c, d].iter().any(|&q: &Point3| (p - q).length() < 1e-9));
                    if meet && !taken.contains(&f) {
                        let mid = c + (d - c) * 0.5;
                        jobs.push((m, o, e, mid, Take::Uneven, Take::Round));
                        jobs.push((m, o, e, mid, Take::Round, Take::Uneven));
                    }
                }
            }
        }
    }
    sweep(jobs, |&(m, o, e, mid, first, second)| {
        let (name, model) = &models[m];
        let mut s = Session::build(model, name);
        if !blend(&mut s.doc, o, e, first) {
            return (0, None);
        }
        let obj = s.doc.object(o).unwrap();
        let next = obj.sharp_edges().into_iter().find(|&f| {
            let (p, q) = obj.edge_endpoints(f).unwrap();
            let d = q - p;
            let t = (mid - p).dot(d) / d.dot(d);
            (0.0..=1.0).contains(&t) && (p + d * t - mid).length() < 1e-7
        });
        if !next.is_some_and(|f| blend(&mut s.doc, o, f, second)) {
            return (0, None);
        }
        let order = match first {
            Take::Uneven => "chamfer then round",
            Take::Round => "round then chamfer",
        };
        let fault =
            reading_fault(&s.doc).map(|f| format!("{name} {e:?} then {mid:?}, {order}: {f}"));
        (1, fault)
    });
}
