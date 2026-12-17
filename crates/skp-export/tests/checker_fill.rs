//! The sweep's `check` and a scene style's section fill. The 2017 stream
//! release has no byte for the fill, so a fill of true cannot come back from
//! it and `check` does not call that a difference. Every release from 2018
//! on stores the fill, and there `check` still reports a lost one.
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
fn cube() -> MeshRecipe {
    let (a, b) = (p(0., 0., 0.), p(1., 1., 1.));
    MeshRecipe {
        name: "A".to_string(),
        positions: vec![
            p(a.x, a.y, a.z),
            p(b.x, a.y, a.z),
            p(b.x, b.y, a.z),
            p(a.x, b.y, a.z),
            p(a.x, a.y, b.z),
            p(b.x, a.y, b.z),
            p(b.x, b.y, b.z),
            p(a.x, b.y, b.z),
        ],
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![NO_MATERIAL; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}
fn style(fill: bool) -> ViewStyle {
    ViewStyle {
        background: [191, 191, 198],
        sky: None,
        ground: None,
        axes: true,
        section: SectionLook {
            cut_color: Some([0, 0, 0]),
            cut_width: Some(3),
            fill: Some(fill),
            fill_color: Some([0, 0, 0]),
            active_color: Some([255, 135, 0]),
        },
        guides_color: Some([0, 0, 0]),
        guides_hidden: Some(false),
    }
}
fn doc_with_scene_fill(fill: bool) -> Document {
    doc_with_style(style(fill))
}
fn doc_with_style(view_style: ViewStyle) -> Document {
    let mut d = Document::new();
    d.ingest(
        ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots: vec![ImportNode::Mesh(cube())],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: vec![ImportSceneRecipe {
                name: "S".into(),
                transition_s: None,
                delay_s: None,
                description: String::new(),
                camera: None,
                hidden_keys: None,
                hidden_tags: None,
                section: None,
                display: None,
                view_style: Some(view_style),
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
    check("fill", &bytes_of(got, target), target, &want, &mut out);
    out
}

#[test]
fn a_dropped_fill_is_not_a_difference_for_2017() {
    let t = Target::Release(skpwright::Release::R2017);
    let d = doc_with_scene_fill(true);
    let p = problems(&d, &d, t);
    assert!(p.is_empty(), "{p:#?}");
}

#[test]
fn a_lost_fill_is_still_a_difference_for_2018_and_later() {
    for t in [
        Target::Release(skpwright::Release::R2018),
        Target::Release(skpwright::Release::R2020),
        Target::ByContent,
    ] {
        let d = doc_with_scene_fill(true);
        assert!(problems(&d, &d, t).is_empty(), "{t:?} keeps the fill");
        let lost = doc_with_scene_fill(false);
        let p = problems(&d, &lost, t);
        assert!(
            p.iter().any(|l| l.contains("scenes differs")),
            "{t:?}: a lost fill was not reported: {p:#?}"
        );
    }
}

#[test]
fn only_the_fill_is_forgiven_for_2017() {
    let t = Target::Release(skpwright::Release::R2017);
    let d = doc_with_scene_fill(true);
    let mut v = style(true);
    v.section.cut_width = Some(5);
    let p = problems(&d, &doc_with_style(v), t);
    assert!(
        p.iter().any(|l| l.contains("scenes differs")),
        "a different cut width must still be reported: {p:#?}"
    );
}

#[test]
fn a_dropped_fill_colour_is_not_a_difference_for_2017_only() {
    let mut v = style(true);
    v.section.fill_color = Some([42, 42, 42]);
    let d = doc_with_style(v);
    let t = Target::Release(skpwright::Release::R2017);
    assert!(problems(&d, &d, t).is_empty(), "2017 has no fill colour");
    let t = Target::Release(skpwright::Release::R2018);
    assert!(problems(&d, &d, t).is_empty(), "2018 keeps the fill colour");
    let mut lost = style(true);
    lost.section.fill_color = Some([0, 0, 0]);
    let p = problems(&d, &doc_with_style(lost), t);
    assert!(
        p.iter().any(|l| l.contains("scenes differs")),
        "a lost fill colour was not reported for 2018: {p:#?}"
    );
}
