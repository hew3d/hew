//! A scene's section fill switch through an export and a reimport. A scene
//! whose style fills the section cut keeps the fill in every target that
//! has a place for it; the 2017 stream release has none (it reads back
//! false, a documented format limit).
#![allow(clippy::disallowed_methods)]
use kernel::*;
use skp_export::{Target, WriteEnv, export};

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
                view_style: Some(style(fill)),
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
fn scene_fill(target: Target, fill: bool) -> Option<bool> {
    let bytes = export(&doc_with_scene_fill(fill), target, env())
        .unwrap()
        .bytes;
    let out = skp_import::import(&bytes).unwrap();
    let mut back = Document::new();
    back.ingest(out.scene, out.textures_missing).unwrap();
    let s = back.scenes().first().expect("the scene survives");
    s.view_style.and_then(|v| v.section.fill)
}

/// A format limit, not a defect: the 2017 display-settings block has no
/// section-fill byte, so a fill of true is stored as nothing and reads back
/// false. The sweep's checker takes that into account for 2017 and older.
#[test]
fn a_scene_section_fill_is_dropped_by_the_2017_release() {
    assert_eq!(
        scene_fill(Target::Release(skpwright::Release::R2017), true),
        Some(false),
        "SketchUp 2017 has no section-fill byte; the fill reads back false"
    );
    assert_eq!(
        scene_fill(Target::Release(skpwright::Release::R2017), false),
        Some(false)
    );
}

#[test]
fn a_scene_section_fill_survives_the_releases_that_store_it() {
    for t in [
        Target::Release(skpwright::Release::R2018),
        Target::Release(skpwright::Release::R2020),
        Target::ByContent,
        Target::Release(skpwright::Release::R2021),
    ] {
        assert_eq!(scene_fill(t, true), Some(true), "{t:?}");
        assert_eq!(scene_fill(t, false), Some(false), "{t:?}");
    }
}

const FILL_NOTE: &str = "section fill is not kept in SketchUp 2017 and older files";

fn notes_of(target: Target, fill: bool) -> Vec<String> {
    export(&doc_with_scene_fill(fill), target, env())
        .unwrap()
        .simplified
}

/// A 2017 target has no section-fill byte, so a scene that fills its cut
/// is told so in the export's notes.
#[test]
fn a_2017_export_with_section_fill_on_lists_the_note() {
    let notes = notes_of(Target::Release(skpwright::Release::R2017), true);
    assert!(
        notes.iter().any(|n| n == FILL_NOTE),
        "expected the note {FILL_NOTE:?}, got {notes:?}"
    );
}

/// The releases that store the fill, and the 2026 container, say nothing.
#[test]
fn a_fill_on_export_of_a_release_that_keeps_it_lists_no_fill_note() {
    for t in [
        Target::Release(skpwright::Release::R2018),
        Target::Release(skpwright::Release::R2020),
        Target::ByContent,
        Target::Release(skpwright::Release::R2021),
    ] {
        let notes = notes_of(t, true);
        assert!(
            !notes.iter().any(|n| n == FILL_NOTE),
            "{t:?} keeps the fill; no note expected, got {notes:?}"
        );
    }
}

/// A fill color with the fill switched off adds nothing: the 2017 export
/// of such a scene lists no fill note.
#[test]
fn a_2017_export_with_section_fill_off_lists_no_fill_note() {
    let notes = notes_of(Target::Release(skpwright::Release::R2017), false);
    assert!(
        !notes.iter().any(|n| n == FILL_NOTE),
        "fill is off; no note expected, got {notes:?}"
    );
}
