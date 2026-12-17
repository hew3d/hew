//! The sweep's `check` and a guide's dash, for a stream release with no
//! place for one (2017 and older). `check` takes the source's guides as
//! solid there. A guide point has no dash to lose: it is read back with
//! the default mask, so a document that holds only a guide point (and no
//! stippled line) must still compare equal to its own save.
#![allow(clippy::disallowed_methods)]
use kernel::*;
use skp_export::{Target, WriteEnv, export};

mod common;

use common::sweep::{Want, check};

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}
fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}
fn doc_with(point: bool, line_dash: Option<GuideDash>) -> Document {
    let mut d = Document::new();
    let guides = line_dash
        .map(|dash| ImportGuide::Line {
            origin: p(0., 0., 0.),
            direction: Vec3::new(1., 0., 0.),
            span: GuideSpan::INFINITE,
            dash,
            tags: Vec::new(),
        })
        .into_iter()
        .collect();
    d.ingest(
        ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots: Vec::new(),
            guides,
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        },
        Vec::new(),
    )
    .unwrap();
    if point {
        d.add_guide_point(p(0.1, 0.2, 0.3)).unwrap();
    }
    d.forget_history().unwrap();
    d
}
fn read_back(doc: &Document) -> Document {
    let out = skp_import::import(&export(doc, Target::ByContent, env()).unwrap().bytes).unwrap();
    let mut back = Document::new();
    back.ingest(out.scene, out.textures_missing).unwrap();
    back
}
fn problems(doc: &Document, target: Target) -> Vec<String> {
    let want = Want::of(&read_back(doc));
    let mut out = Vec::new();
    check(
        "dash",
        &export(doc, target, env()).unwrap().bytes,
        target,
        &want,
        &mut out,
    );
    out
}

#[test]
fn a_guide_point_is_not_a_dash_difference_for_2017_and_older() {
    let d = doc_with(true, None);
    let p = problems(&d, Target::Release(skpwright::Release::R2017));
    assert!(p.is_empty(), "{p:#?}");
}

#[test]
fn a_guide_point_beside_a_dashed_line_is_not_a_dash_difference_for_2017() {
    let d = doc_with(true, Some(GuideDash::LONG_DASH));
    let p = problems(&d, Target::Release(skpwright::Release::R2017));
    assert!(p.is_empty(), "{p:#?}");
}

#[test]
fn a_guide_point_is_clean_for_2018_and_later() {
    let d = doc_with(true, None);
    for t in [
        Target::Release(skpwright::Release::R2018),
        Target::ByContent,
    ] {
        let p = problems(&d, t);
        assert!(p.is_empty(), "{t:?}: {p:#?}");
    }
}
