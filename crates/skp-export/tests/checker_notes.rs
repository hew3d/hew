//! The sweep's `check` and two things a file cannot say back exactly: a
//! guide's dash on a release with no place for it, and a scene's hidden tags
//! when a hidden tag hides the tags under it. A release before 2018 has no
//! dash byte, so a dashed guide reads back solid and `check` does not call
//! that a difference there. Every release from 2018 on keeps the dash, and a
//! lost dash is still reported. A scene that hides a tag also lists the tags
//! under it in a file, and that child is not a difference; a hidden tag that
//! is lost is.
#![allow(clippy::disallowed_methods)]
use kernel::*;
use skp_export::{Target, WriteEnv, export};

mod common;

use common::sweep::{Want, check, compare};

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}
fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

/// A document holding one construction line through `origin`, drawn with
/// `dash`.
fn guide_doc(origin: Point3, dash: GuideDash) -> Document {
    let mut d = Document::new();
    d.ingest(
        ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots: Vec::new(),
            guides: vec![ImportGuide::Line {
                origin,
                direction: Vec3::new(1.0, 0.0, 0.0),
                span: GuideSpan {
                    from: None,
                    to: None,
                },
                dash,
                tags: Vec::new(),
            }],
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
    d
}

fn bytes_of(doc: &Document, target: Target) -> Vec<u8> {
    export(doc, target, env()).unwrap().bytes
}

/// The document as the sweep holds it: one that has been read from a file.
fn read_back(doc: &Document) -> Document {
    let out = skp_import::import(&bytes_of(doc, Target::ByContent)).unwrap();
    let mut back = Document::new();
    back.ingest(out.scene, out.textures_missing).unwrap();
    back
}

fn problems(want: &Document, got: &Document, target: Target) -> Vec<String> {
    let want = Want::of(&read_back(want));
    let mut out = Vec::new();
    check("notes", &bytes_of(got, target), target, &want, &mut out);
    out
}

fn dashed() -> GuideDash {
    GuideDash::DASHED
}

#[test]
fn a_guide_dash_lost_by_2017_is_not_a_difference() {
    let t = Target::Release(skpwright::Release::R2017);
    let d = guide_doc(p(1.0, 2.0, 0.0), dashed());
    let p = problems(&d, &d, t);
    assert!(p.is_empty(), "2017 has no dash byte: {p:#?}");
}

#[test]
fn a_guide_dash_lost_from_2018_on_is_still_a_difference() {
    for t in [
        Target::Release(skpwright::Release::R2018),
        Target::Release(skpwright::Release::R2020),
        Target::ByContent,
    ] {
        let d = guide_doc(p(1.0, 2.0, 0.0), dashed());
        let solid = guide_doc(p(1.0, 2.0, 0.0), GuideDash::SOLID);
        let kept = problems(&d, &d, t);
        assert!(kept.is_empty(), "{t:?} keeps the dash: {kept:#?}");
        let p = problems(&d, &solid, t);
        assert!(
            p.iter().any(|l| l.contains("guides differs")),
            "{t:?}: a lost dash was not reported: {p:#?}"
        );
    }
}

#[test]
fn a_moved_guide_is_still_a_difference_for_2017() {
    let t = Target::Release(skpwright::Release::R2017);
    let d = guide_doc(p(1.0, 2.0, 0.0), dashed());
    // Off the line, not along it: an infinite line that slides along its own
    // direction is the same line.
    let moved = guide_doc(p(1.0, 5.0, 0.0), dashed());
    let p = problems(&d, &moved, t);
    assert!(
        p.iter()
            .any(|l| l.contains("guides differs") && l.contains("geometry")),
        "2017 forgives only the dash, not the position: {p:#?}"
    );
}

// ── Hidden tags ────────────────────────────────────────────────────────────

/// A document declaring the tags A, A/B and C, with a scene that hides each
/// of `hidden`.
fn scene_hiding(hidden: &[&[&str]]) -> Document {
    let tag = |path: &[&str]| path.iter().map(|s| s.to_string()).collect::<Vec<String>>();
    let mut d = Document::new();
    d.ingest(
        ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots: Vec::new(),
            guides: Vec::new(),
            tags: [&["A"][..], &["A", "B"], &["C"]]
                .iter()
                .map(|path| ImportTag {
                    path: tag(path),
                    hidden: false,
                })
                .collect(),
            camera: None,
            scenes: vec![ImportSceneRecipe {
                name: "S".into(),
                transition_s: None,
                delay_s: None,
                description: String::new(),
                camera: None,
                hidden_keys: None,
                hidden_tags: Some(hidden.iter().map(|path| tag(path)).collect()),
                section: None,
                display: None,
                view_style: None,
            }],
            section: None,
            view_style: None,
            extra: Default::default(),
            geo: None,
        },
        Vec::new(),
    )
    .unwrap();
    d
}

#[test]
fn a_child_of_a_hidden_tag_is_not_a_difference() {
    let parent = scene_hiding(&[&["A"]]);
    let with_child = scene_hiding(&[&["A"], &["A", "B"]]);
    let forward = compare(&parent, &with_child);
    assert!(forward.is_empty(), "a file lists the child: {forward:#?}");
    let back = compare(&with_child, &parent);
    assert!(back.is_empty(), "the other way round: {back:#?}");
}

#[test]
fn a_hidden_top_level_tag_lost_is_a_difference() {
    let want = scene_hiding(&[&["C"]]);
    let got = scene_hiding(&[]);
    let d = compare(&want, &got);
    assert!(
        d.iter().any(|l| l.contains("scenes differs")),
        "a hidden tag C was lost but not reported: {d:#?}"
    );
}

#[test]
fn a_hidden_child_whose_parent_is_visible_lost_is_a_difference() {
    let want = scene_hiding(&[&["A", "B"]]);
    let got = scene_hiding(&[]);
    let d = compare(&want, &got);
    assert!(
        d.iter().any(|l| l.contains("scenes differs")),
        "A/B hidden with A visible was lost but not reported: {d:#?}"
    );
}
