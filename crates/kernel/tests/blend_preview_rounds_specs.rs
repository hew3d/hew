//! Executable specs for a preview on a swept blend (a rolling-ball blend
//! on a pipe tee): it takes the same solve the commit takes. A Push/Pull
//! on a blend facet, or a Resize, that builds only on a later round of the
//! swept solve is not refused by its preview, and the preview's `removed`
//! and `converted` lists equal the commit's.

use crate::common::blend_twin as twin;
use crate::common::curves::*;
use kernel::{BlendEffects, BlendProfile, BlendSpec, CornerStyle, Document, EdgeId, ObjectId};

fn round(r: f64) -> BlendProfile {
    BlendProfile::Round {
        radius: r,
        segments: 6,
    }
}

fn spec(edges: Vec<EdgeId>, profile: BlendProfile) -> BlendSpec {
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

fn ids(mut v: Vec<kernel::BlendId>) -> Vec<u32> {
    v.sort();
    v.dedup();
    v.iter().map(|b| b.0).collect()
}

fn lists(e: &BlendEffects) -> (Vec<u32>, Vec<u32>) {
    (ids(e.removed.clone()), ids(e.converted.clone()))
}

/// The tee with a round of `r` on its junction.
fn rounded_tee(r: f64) -> (Document, ObjectId, kernel::BlendId) {
    // Equal pipes with their facets out of step: the junction the swept
    // solve takes its later rounds on.
    let (mut doc, o, picked) = app_pipe_tee_sized(0.1, 32, 0.3, 0.0);
    let (report, _) = doc.blend_edges(o, &spec(picked, round(r))).unwrap();
    (doc, o, report.blends[0])
}

/// One command: its name, what the commit did and what the preview said.
type Case = (
    String,
    Result<BlendEffects, String>,
    Result<BlendEffects, String>,
);

/// Every case where the commit builds and the preview refuses, or where
/// both build and their lists differ.
fn faults(cases: Vec<Case>) -> Vec<String> {
    let mut out = Vec::new();
    for (name, commit, preview) in cases {
        match (commit, preview) {
            (Ok(_), Err(e)) => out.push(format!(
                "{name}: the preview refuses ({e}), the commit builds"
            )),
            (Ok(c), Ok(p)) if lists(&c) != lists(&p) => out.push(format!(
                "{name}: the preview lists {:?}, the commit {:?}",
                lists(&p),
                lists(&c)
            )),
            _ => {}
        }
    }
    out
}

#[test]
fn a_swept_push_that_needs_a_later_round_previews_as_it_commits() {
    let mut cases = Vec::new();
    for r in [0.008, 0.015, 0.03] {
        let (doc, o, id) = rounded_tee(r);
        let n = twin::facets(doc.object(o).unwrap(), id).len();
        for nth in (0..n).step_by(7) {
            for d in [-0.01, -0.003, 0.003, 0.01, 0.03] {
                let face = twin::facets(doc.object(o).unwrap(), id)[nth];
                let mut c = doc.clone();
                let commit = c
                    .push_pull_blend_reported(o, face, d)
                    .map(|(e, _)| e)
                    .map_err(|e| format!("{e:?}"));
                let preview = doc
                    .push_pull_blend_preview(o, face, d)
                    .map(|p| BlendEffects {
                        extended: Vec::new(),
                        removed: p.removed,
                        converted: p.converted,
                    })
                    .map_err(|e| format!("{e:?}"));
                cases.push((format!("r {r} facet {nth} push {d}"), commit, preview));
            }
        }
    }
    let f = faults(cases);
    assert!(f.is_empty(), "{} faults:\n{}", f.len(), f.join("\n"));
}

#[test]
fn a_swept_resize_that_needs_a_later_round_previews_as_it_commits() {
    let mut cases = Vec::new();
    for from in [0.008, 0.015, 0.03] {
        let (doc, o, id) = rounded_tee(from);
        for to in [0.004, 0.01, 0.02, 0.03, 0.04, 0.05] {
            let p = round(to);
            let mut c = doc.clone();
            let commit = c
                .resize_blend(o, id, &p)
                .map(|(r, _)| BlendEffects {
                    extended: Vec::new(),
                    removed: r.removed,
                    converted: r.converted,
                })
                .map_err(|e| format!("{e:?}"));
            let preview = doc
                .resize_blend_preview(o, id, &p)
                .map(|v| BlendEffects {
                    extended: Vec::new(),
                    removed: v.removed,
                    converted: v.converted,
                })
                .map_err(|e| format!("{e:?}"));
            cases.push((format!("resize {from} to {to}"), commit, preview));
        }
    }
    let f = faults(cases);
    assert!(f.is_empty(), "{} faults:\n{}", f.len(), f.join("\n"));
}
