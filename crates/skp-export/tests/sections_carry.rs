// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no document a user keeps is built here).
#![allow(clippy::disallowed_methods)]

//! Specs for what a `.skp` keeps of section planes, section cuts and a
//! scene's section fill, through an unchanged save, an edit, a whole
//! export for each target, and a save back after Hew moved its cut.
//!
//! The rules under test:
//!
//! * A file plane Hew took (the document's cut, or a scene's) is written
//!   back with the cut; a cut moved in Hew writes the new plane and removes
//!   the plane Hew took as the cut when the file was opened or last saved,
//!   unless a scene still holds it. The old plane is known by its id in the
//!   file, not by geometry: a plane Hew never took stays, even one that
//!   coincides with the old cut. Planes inside definitions are not touched.
//! * A cut's origin is carried in the `hew` dictionary on its plane, so a
//!   cut comes back unmoved; a recorded origin that no longer lies on its
//!   plane is not used. A file without the key opens as before, with the
//!   origin at the nearest point of the plane, and a file whose keys were
//!   dropped still loads and saves.
//! * A scene's section fill is kept by the releases that store it; the
//!   2017 stream release cannot, and its export says so.
//! * A scene's cut counts, with its normal, in the test suites' digest.
//!
//! These specs are the oracle for the work that implements them and are not
//! edited by it. The specs that fail today say why in their own message;
//! the others are guards for behavior the branch already has.
//!
//! The helpers are copies of the ones in `shared_edges_carry.rs` and
//! `deleted_section_plane.rs`.

mod common;

use kernel::*;
use skp_export::{SkpSource, Target, WriteEnv, export, save, target_of};
use skpwright::{Model, Owner, Release};

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}
fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

/// The 2017 stream release (no fill byte), 2018 (the first with it), 2020
/// and the 2026 container.
const TARGETS: [Target; 4] = [
    Target::Release(Release::R2017),
    Target::Release(Release::R2018),
    Target::Release(Release::R2020),
    Target::ByContent,
];
const BOTH: [Target; 2] = [Target::Release(Release::R2017), Target::ByContent];

const FILL_NOTE: &str = "section fill is not kept in SketchUp 2017 and older files";

fn keeps_fill(t: Target) -> bool {
    !matches!(t, Target::Release(r) if r.number() <= 17)
}

// ── Building documents ────────────────────────────────────────────────────

fn cube(tags: Vec<Vec<String>>) -> MeshRecipe {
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
        tags,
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

fn cut(origin: Point3, normal: Vec3, active: bool) -> SectionPlaneState {
    SectionPlaneState {
        origin,
        normal,
        active,
    }
}
/// A horizontal cut at height `z`, origin over (0, 0).
fn z_cut(z: f64) -> SectionPlaneState {
    cut(p(0., 0., z), Vec3::new(0., 0., 1.), true)
}
/// The same cut with its origin somewhere else on the plane.
fn z_cut_at(x: f64, y: f64, z: f64) -> SectionPlaneState {
    cut(p(x, y, z), Vec3::new(0., 0., 1.), true)
}
/// A cut across x, origin off the axes.
fn x_cut(x: f64, normal_x: f64) -> SectionPlaneState {
    cut(p(x, -3.0, 4.0), Vec3::new(normal_x, 0., 0.), true)
}

/// A scene to build: what it captures of the cut, whether its style fills
/// the cut, whether it hides the tag "Roof".
#[derive(Clone)]
struct Sc {
    name: &'static str,
    cut: Option<Option<SectionPlaneState>>,
    fill: Option<bool>,
    hide_roof: bool,
}
fn sc(name: &'static str) -> Sc {
    Sc {
        name,
        cut: None,
        fill: None,
        hide_roof: false,
    }
}
impl Sc {
    fn cut(mut self, c: SectionPlaneState) -> Sc {
        self.cut = Some(Some(c));
        self
    }
    fn no_cut(mut self) -> Sc {
        self.cut = Some(None);
        self
    }
    fn fill(mut self, f: bool) -> Sc {
        self.fill = Some(f);
        self
    }
    fn hide_roof(mut self) -> Sc {
        self.hide_roof = true;
        self
    }
}

/// A tagged cube, the document's cut, and the scenes. No camera is set, so
/// the file's own cut is the model's.
fn build(model: Option<SectionPlaneState>, scenes: &[Sc]) -> Document {
    let roof = vec!["Roof".to_string()];
    let mut d = Document::new();
    d.ingest(
        ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots: vec![ImportNode::Mesh(cube(vec![roof.clone()]))],
            guides: Vec::new(),
            tags: vec![ImportTag {
                path: roof.clone(),
                hidden: false,
            }],
            camera: None,
            scenes: scenes
                .iter()
                .map(|s| ImportSceneRecipe {
                    name: s.name.into(),
                    transition_s: None,
                    delay_s: None,
                    description: String::new(),
                    camera: None,
                    hidden_keys: None,
                    hidden_tags: s.hide_roof.then(|| vec![roof.clone()]),
                    section: s.cut,
                    display: None,
                    view_style: s.fill.map(style),
                })
                .collect(),
            section: model,
            view_style: None,
            extra: Default::default(),
            geo: None,
        },
        Vec::new(),
    )
    .unwrap();
    d
}

/// Open `bytes` as the app does.
fn open(bytes: &[u8]) -> (Document, SkpSource) {
    let out = skp_import::import(bytes).unwrap();
    let provenance = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &provenance, &report);
    (doc, src)
}

fn export_bytes(doc: &Document, target: Target) -> Vec<u8> {
    export(doc, target, env()).unwrap().bytes
}

/// Save `doc` over the file it came from, for the file's own target.
fn resave(doc: &Document, bytes: &[u8], src: &SkpSource) -> skp_export::Saved {
    save(doc, target_of(bytes), env(), Some(src)).unwrap()
}

/// A model written again for `target`, as a SketchUp save of the file would.
fn write_model(m: &Model, target: Target) -> Vec<u8> {
    match target {
        Target::Release(r) if r.container() == skpwright::Container::Stream => {
            skpwright::StreamDocument::from_model_with(m, r, env())
                .unwrap()
                .write()
        }
        _ => skpwright::Document::from_model_with(m, env())
            .unwrap()
            .write()
            .unwrap(),
    }
}

/// `bytes` with `edit` made to the file's model and written again.
fn edited(bytes: &[u8], edit: impl FnOnce(&mut Model)) -> Vec<u8> {
    let mut m = Model::parse(bytes).unwrap();
    edit(&mut m);
    write_model(&m, target_of(bytes))
}

// ── Reading what a file or a document holds ───────────────────────────────

/// A file plane's [a, b, c, d] for a horizontal plane at height `z` keeping
/// the side below it (the plane of Hew's cut with the normal +z).
fn file_plane_z(z: f64) -> [f64; 4] {
    [0.0, 0.0, -1.0, z * skpwright::INCH]
}

/// The root list's section planes of a file: id and plane.
fn root_planes(bytes: &[u8]) -> Vec<(u32, [f64; 4])> {
    let m = Model::parse(bytes).unwrap();
    m.geometry
        .iter()
        .find(|r| r.def_index.is_none())
        .unwrap()
        .sections
        .iter()
        .map(|s| (s.pid, s.plane))
        .collect()
}
fn pids(bytes: &[u8]) -> Vec<u32> {
    let mut v: Vec<u32> = root_planes(bytes).iter().map(|(p, _)| *p).collect();
    v.sort();
    v
}
/// The height of a horizontal file plane.
fn plane_z(pl: [f64; 4]) -> f64 {
    assert!(pl[2].abs() > 0.999, "not a horizontal plane: {pl:?}");
    -pl[3] / skpwright::INCH / pl[2]
}
fn heights(bytes: &[u8]) -> Vec<f64> {
    let mut v: Vec<f64> = root_planes(bytes)
        .iter()
        .map(|(_, pl)| plane_z(*pl))
        .collect();
    v.sort_by(f64::total_cmp);
    v
}
fn assert_heights(label: &str, bytes: &[u8], want: &[f64]) {
    let got = heights(bytes);
    let ok = got.len() == want.len() && got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-6);
    assert!(
        ok,
        "{label}: the root list's section planes are at heights {got:?}, expected {want:?}"
    );
}

/// What Hew shows of cuts and fills.
#[derive(Debug, Clone)]
struct Snap {
    cut: Option<SectionPlaneState>,
    scenes: Vec<(String, Option<Option<SectionPlaneState>>, Option<bool>)>,
}
fn snap(doc: &Document) -> Snap {
    Snap {
        cut: doc.section_plane(),
        scenes: doc
            .scenes()
            .iter()
            .map(|s| {
                (
                    s.name.clone(),
                    s.section,
                    s.view_style.and_then(|v| v.section.fill),
                )
            })
            .collect(),
    }
}

/// The same plane keeping the same side, switched the same way; the origin
/// may lie anywhere on it.
fn same_plane(a: &SectionPlaneState, b: &SectionPlaneState) -> bool {
    a.active == b.active
        && (a.normal - b.normal).length() < 1e-6
        && a.normal.dot(a.origin - b.origin).abs() < 1e-6
}
fn same_origin(a: &SectionPlaneState, b: &SectionPlaneState) -> bool {
    (a.origin - b.origin).length() < 1e-5
}
fn opt_same(
    a: &Option<SectionPlaneState>,
    b: &Option<SectionPlaneState>,
    with_origin: bool,
) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => same_plane(a, b) && (!with_origin || same_origin(a, b)),
        _ => false,
    }
}

/// `got` shows the cuts and fills of `want`, planes always and origins when
/// asked. `fill_kept` says whether the fill of a scene that has one comes
/// back as it was.
#[track_caller]
fn assert_snap(label: &str, got: &Snap, want: &Snap, with_origin: bool, fill_kept: bool) {
    assert!(
        opt_same(&got.cut, &want.cut, with_origin),
        "{label}: the document's cut is {:?}, expected {:?}",
        got.cut,
        want.cut
    );
    assert_eq!(got.scenes.len(), want.scenes.len(), "{label}: scene count");
    for (g, w) in got.scenes.iter().zip(&want.scenes) {
        assert_eq!(g.0, w.0, "{label}: scene order");
        let cut_ok = match (&g.1, &w.1) {
            (Some(a), Some(b)) => opt_same(a, b, with_origin),
            (a, b) => a.is_none() == b.is_none(),
        };
        assert!(
            cut_ok,
            "{label}: scene {:?} has the cut {:?}, expected {:?}",
            g.0, g.1, w.1
        );
        let want_fill = if fill_kept { w.2 } else { w.2.map(|_| false) };
        assert_eq!(g.2, want_fill, "{label}: scene {:?} section fill", g.0);
    }
}

/// The reference document of the guards: the model's cut at 0.5 m, scene
/// "A" with a cut across x and a filled section, scene "B" with no cut.
fn reference() -> Document {
    build(
        Some(z_cut(0.5)),
        &[sc("A").cut(x_cut(0.25, 1.0)).fill(true), sc("B").no_cut()],
    )
}

// ── Guards: cuts survive a save, an edit and an export ────────────────────

#[test]
fn a_whole_export_keeps_the_cut_each_scenes_cut_and_the_fill() {
    // Guard. The planes (not the origins) and the fill of every target that
    // can hold one.
    let doc = reference();
    let want = snap(&doc);
    for target in TARGETS {
        let (back, _) = open(&export_bytes(&doc, target));
        assert_snap(
            &format!("{target:?}"),
            &snap(&back),
            &want,
            false,
            keeps_fill(target),
        );
    }
}

#[test]
fn an_unchanged_save_keeps_the_cut_each_scenes_cut_and_the_fill() {
    // Guard. Two planes in the file (the model's and scene A's), the same
    // two ids after the save, and nothing the document shows changed.
    for target in TARGETS {
        let label = format!("{target:?}");
        let bytes = export_bytes(&reference(), target);
        let (doc, src) = open(&bytes);
        let before = snap(&doc);
        let saved = resave(&doc, &bytes, &src);
        assert_eq!(
            pids(&saved.export.bytes),
            pids(&bytes),
            "{label}: the planes after an unchanged save"
        );
        let (back, _) = open(&saved.export.bytes);
        assert_snap(&label, &snap(&back), &before, false, true);
    }
}

#[test]
fn an_edit_keeps_the_cut_each_scenes_cut_and_the_fill() {
    // Guard. Something else in the document changes (the cube moves).
    for target in TARGETS {
        let label = format!("{target:?}");
        let bytes = export_bytes(&reference(), target);
        let (mut doc, src) = open(&bytes);
        let before = snap(&doc);
        let o = doc
            .top_level_nodes()
            .into_iter()
            .find_map(|n| match n {
                NodeId::Object(o) => Some(o),
                _ => None,
            })
            .unwrap();
        doc.transform_object(o, &Transform::translation(Vec3::new(0., 0., 1.)))
            .unwrap();
        let saved = resave(&doc, &bytes, &src);
        assert_eq!(
            pids(&saved.export.bytes),
            pids(&bytes),
            "{label}: the planes after an edit elsewhere"
        );
        let (back, _) = open(&saved.export.bytes);
        assert_snap(&label, &snap(&back), &before, false, true);
    }
}

#[test]
fn a_cut_facing_the_other_way_is_a_different_cut_through_every_target() {
    // Guard. The scene's normal is kept with its sign.
    for target in TARGETS {
        for nx in [1.0, -1.0] {
            let doc = build(None, &[sc("A").cut(x_cut(0.25, nx))]);
            let (back, _) = open(&export_bytes(&doc, target));
            let got = back.scenes()[0].section.flatten().expect("the scene cut");
            assert!(
                (got.normal.x - nx).abs() < 1e-6,
                "{target:?}: normal.x {} expected {nx}",
                got.normal.x
            );
        }
    }
}

// ── A cut moved in Hew leaves one plane ─────────────

/// Open a file of `doc`, move the cut to `to` and save it back.
fn move_cut(doc: &Document, target: Target, to: SectionPlaneState) -> (Vec<u8>, skp_export::Saved) {
    let bytes = export_bytes(doc, target);
    let (mut d, src) = open(&bytes);
    d.set_section_plane(to).unwrap();
    let saved = resave(&d, &bytes, &src);
    (bytes, saved)
}

#[test]
fn a_cut_moved_in_hew_leaves_one_plane() {
    // FAILS today: the new plane is written and the old one stays, so the
    // file holds two planes at 0.5 and 0.75 m and the old one is a cut
    // nobody has any more. No scene holds it.
    for target in TARGETS {
        let label = format!("{target:?}");
        let doc = build(Some(z_cut(0.5)), &[sc("S")]);
        let (bytes, saved) = move_cut(&doc, target, z_cut(0.75));
        assert_heights(&format!("{label} before"), &bytes, &[0.5]);
        assert_heights(&label, &saved.export.bytes, &[0.75]);
        let (back, _) = open(&saved.export.bytes);
        assert!(
            opt_same(&back.section_plane(), &Some(z_cut(0.75)), true),
            "{label}: the reopened cut is {:?}",
            back.section_plane()
        );
    }
}

#[test]
fn a_cut_turned_over_in_hew_leaves_one_plane() {
    // FAILS today, as above: the turned-over cut is another plane.
    for target in BOTH {
        let label = format!("{target:?}");
        let doc = build(Some(z_cut(0.5)), &[]);
        let flipped = cut(p(0., 0., 0.5), Vec3::new(0., 0., -1.), true);
        let (_, saved) = move_cut(&doc, target, flipped);
        assert_eq!(pids(&saved.export.bytes).len(), 1, "{label}");
    }
}

#[test]
fn a_cut_slid_along_its_own_plane_keeps_its_plane() {
    // Guard. The plane is the same, so the file's plane is kept.
    for target in BOTH {
        let label = format!("{target:?}");
        let doc = build(Some(z_cut(0.5)), &[]);
        let (bytes, saved) = move_cut(&doc, target, z_cut_at(3.0, -1.0, 0.5));
        assert_eq!(pids(&saved.export.bytes), pids(&bytes), "{label}");
    }
}

#[test]
fn a_cut_a_scene_still_holds_is_kept_when_the_models_cut_moves() {
    // Guard. The scene holds the plane at 0.5 m; the model's cut moves to
    // 0.75 m. Both planes stay and the scene still shows its own.
    for target in TARGETS {
        let label = format!("{target:?}");
        let doc = build(Some(z_cut(0.5)), &[sc("S").cut(z_cut(0.5))]);
        let (bytes, saved) = move_cut(&doc, target, z_cut(0.75));
        assert_heights(&format!("{label} before"), &bytes, &[0.5]);
        assert_heights(&label, &saved.export.bytes, &[0.5, 0.75]);
        let (back, _) = open(&saved.export.bytes);
        let held = back.scenes()[0].section.flatten();
        assert!(
            opt_same(&held, &Some(z_cut(0.5)), false),
            "{label}: the scene's cut is {held:?}"
        );
        assert!(
            opt_same(&back.section_plane(), &Some(z_cut(0.75)), false),
            "{label}: the model's cut is {:?}",
            back.section_plane()
        );
    }
}

#[test]
fn a_scene_cut_moved_to_the_new_place_lets_the_old_plane_go() {
    // FAILS today. The scene held the old plane (z = 0.5) with the model;
    // both move to 0.75 in Hew, so nothing holds the old plane any more.
    for target in BOTH {
        let label = format!("{target:?}");
        let doc = build(Some(z_cut(0.5)), &[sc("S").cut(z_cut(0.5))]);
        let bytes = export_bytes(&doc, target);
        let (mut d, src) = open(&bytes);
        d.set_section_plane(z_cut(0.75)).unwrap();
        let sid = d.scenes()[0].sid;
        d.update_scene(
            sid,
            SceneProps {
                section: true,
                ..SceneProps::NONE
            },
            None,
            None,
        )
        .unwrap();
        let saved = resave(&d, &bytes, &src);
        assert_heights(&label, &saved.export.bytes, &[0.75]);
    }
}

/// `bytes` with two planes Hew never takes added to the root list: one at
/// 2 m, and one that coincides with the plane of the document's cut (the
/// first plane in the list), after it.
fn with_foreign_planes(bytes: &[u8]) -> (Vec<u8>, u32, u32, u32) {
    let first = root_planes(bytes)[0];
    let (far, twin) = (900_001u32, 900_002u32);
    let out = edited(bytes, |m| {
        let root = m
            .geometry
            .iter_mut()
            .find(|r| r.def_index.is_none())
            .unwrap();
        root.sections.push(skpwright::SectionPlane {
            pid: far,
            plane: file_plane_z(2.0),
            ..Default::default()
        });
        root.sections.push(skpwright::SectionPlane {
            pid: twin,
            plane: first.1,
            ..Default::default()
        });
    });
    (out, first.0, far, twin)
}

#[test]
fn a_plane_hew_never_took_stays_through_an_unchanged_save() {
    // Guard, including the plane that coincides with the cut.
    for target in BOTH {
        let label = format!("{target:?}");
        let base = export_bytes(&build(Some(z_cut(0.5)), &[]), target);
        let (bytes, orig, far, twin) = with_foreign_planes(&base);
        let (doc, src) = open(&bytes);
        let saved = resave(&doc, &bytes, &src);
        let mut want = vec![orig, far, twin];
        want.sort();
        assert_eq!(pids(&saved.export.bytes), want, "{label}");
    }
}

#[test]
fn a_plane_hew_never_took_stays_when_the_cut_moves() {
    // Guard. The plane at 2 m is not the cut and not a scene's.
    for target in BOTH {
        let label = format!("{target:?}");
        let base = export_bytes(&build(Some(z_cut(0.5)), &[]), target);
        let (bytes, _, far, twin) = with_foreign_planes(&base);
        let (mut doc, src) = open(&bytes);
        doc.set_section_plane(z_cut(0.75)).unwrap();
        let saved = resave(&doc, &bytes, &src);
        let got = pids(&saved.export.bytes);
        assert!(
            got.contains(&far),
            "{label}: the plane at 2 m went: {got:?}"
        );
        assert!(
            got.contains(&twin),
            "{label}: the plane Hew never took went: {got:?}"
        );
        assert!(
            heights(&saved.export.bytes)
                .iter()
                .any(|z| (z - 0.75).abs() < 1e-6),
            "{label}: the moved cut was not written"
        );
    }
}

#[test]
fn only_the_plane_hew_took_goes_when_the_cut_moves_even_with_a_twin() {
    // FAILS today: the plane Hew took (by id) stays. After the move the
    // file holds the plane at 2 m, the twin that coincides with the old cut
    // and the new plane; the plane Hew took is gone.
    for target in BOTH {
        let label = format!("{target:?}");
        let base = export_bytes(&build(Some(z_cut(0.5)), &[]), target);
        let (bytes, orig, far, twin) = with_foreign_planes(&base);
        let (mut doc, src) = open(&bytes);
        doc.set_section_plane(z_cut(0.75)).unwrap();
        let saved = resave(&doc, &bytes, &src);
        let got = pids(&saved.export.bytes);
        assert!(
            !got.contains(&orig),
            "{label}: the old cut's plane stays: {got:?}"
        );
        assert!(
            got.contains(&far) && got.contains(&twin),
            "{label}: {got:?}"
        );
        assert_eq!(got.len(), 3, "{label}: {got:?}");
    }
}

#[test]
fn two_saves_in_a_row_after_a_move_leave_one_plane() {
    // FAILS today (the first save leaves two planes). The second save
    // works from the source the first handed on and a third from the
    // reopened file; each move after the first removes the plane the save
    // before it wrote.
    for target in BOTH {
        let label = format!("{target:?}");
        let bytes = export_bytes(&build(Some(z_cut(0.5)), &[]), target);
        let (mut doc, src) = open(&bytes);
        doc.set_section_plane(z_cut(0.75)).unwrap();
        let first = save(&doc, target, env(), Some(&src)).unwrap();
        assert_heights(&format!("{label} first"), &first.export.bytes, &[0.75]);
        let second = save(&doc, target, env(), Some(&first.source)).unwrap();
        assert_heights(&format!("{label} second"), &second.export.bytes, &[0.75]);
        let (mut back, back_src) = open(&second.export.bytes);
        back.set_section_plane(z_cut(1.0)).unwrap();
        let third = save(&back, target, env(), Some(&back_src)).unwrap();
        assert_heights(&format!("{label} third"), &third.export.bytes, &[1.0]);
    }
}

#[test]
fn two_unchanged_saves_in_a_row_write_the_same_planes() {
    // Guard.
    for target in TARGETS {
        let label = format!("{target:?}");
        let bytes = export_bytes(&reference(), target);
        let (doc, src) = open(&bytes);
        let first = save(&doc, target, env(), Some(&src)).unwrap();
        let second = save(&doc, target, env(), Some(&first.source)).unwrap();
        assert_eq!(pids(&first.export.bytes), pids(&bytes), "{label} first");
        assert_eq!(pids(&second.export.bytes), pids(&bytes), "{label} second");
        let (back, back_src) = open(&second.export.bytes);
        let third = save(&back, target, env(), Some(&back_src)).unwrap();
        assert_eq!(pids(&third.export.bytes), pids(&bytes), "{label} third");
    }
}

#[test]
fn a_plane_inside_a_definition_stays_when_the_cut_moves() {
    // Guard (the rule leaves it in place): a plane in a definition's own
    // list is not a root plane and a move of the cut does not touch it.
    let target = Target::ByContent;
    let mut d = build(Some(z_cut(0.5)), &[]);
    // A component with one placement, so a definition list exists.
    d.ingest(
        ImportScene {
            materials: Vec::new(),
            defs: vec![DefRecipe::from_meshes(
                Some("Part".into()),
                vec![cube(Vec::new())],
            )],
            roots: vec![ImportNode::Instance {
                def: 0,
                pose: Transform::translation(Vec3::new(10., 0., 0.)),
                name: None,
                tags: Vec::new(),
                hidden: false,
                key: None,
                material: None,
            }],
            guides: Vec::new(),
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
    let bytes = edited(&export_bytes(&d, target), |m| {
        let di = m.definitions.iter().position(|x| x.name == "Part").unwrap();
        let map = m.definitions[di].map_index;
        let ri = m.geometry.iter().position(|r| r.def_index == map).unwrap();
        m.geometry[ri].sections.push(skpwright::SectionPlane {
            pid: 900_010,
            plane: [0.0, 0.0, 1.0, -20.0],
            ..Default::default()
        });
    });
    let in_defs = |b: &[u8]| -> Vec<u32> {
        Model::parse(b)
            .unwrap()
            .geometry
            .iter()
            .filter(|r| r.def_index.is_some())
            .flat_map(|r| r.sections.iter().map(|s| s.pid))
            .collect()
    };
    let (mut doc, src) = open(&bytes);
    doc.set_section_plane(z_cut(0.75)).unwrap();
    let saved = resave(&doc, &bytes, &src);
    assert_eq!(in_defs(&saved.export.bytes), vec![900_010]);
}

// ── Layer 0 in a matched scene ────────

fn scene_hidden_layers(bytes: &[u8]) -> Vec<String> {
    let m = Model::parse(bytes).unwrap();
    let mut v: Vec<String> = m.scenes[0]
        .hidden_layers
        .iter()
        .map(|&i| m.layers[i].name.clone())
        .collect();
    v.sort();
    v
}

#[test]
fn a_matched_scene_keeps_layer_0_hidden_and_one_without_it_stays_without() {
    // Guard, through an unchanged save and through a moved cut.
    for target in BOTH {
        for (with_layer0, want) in [
            (true, vec!["Layer0".to_string(), "Roof".to_string()]),
            (false, vec!["Roof".to_string()]),
        ] {
            let base = export_bytes(&build(Some(z_cut(0.5)), &[sc("S").hide_roof()]), target);
            let bytes = edited(&base, |m| {
                let at = m.layers.iter().position(|l| l.name == "Layer0").unwrap();
                m.scenes[0].hidden_layers.retain(|&i| i != at);
                if with_layer0 {
                    m.scenes[0].hidden_layers.insert(0, at);
                }
            });
            assert_eq!(scene_hidden_layers(&bytes), want, "{target:?} input");
            for moved in [false, true] {
                let (mut doc, src) = open(&bytes);
                if moved {
                    doc.set_section_plane(z_cut(0.75)).unwrap();
                }
                let saved = resave(&doc, &bytes, &src);
                assert_eq!(
                    scene_hidden_layers(&saved.export.bytes),
                    want,
                    "{target:?} layer 0 {with_layer0}, cut moved {moved}"
                );
            }
        }
    }
}

// ── The origin of a cut ──────────────

/// Every `hew` dictionary on a section plane, removed; how many there were.
fn strip_section_keys(m: &mut Model) -> usize {
    let mut n = 0;
    for a in m.dictionaries.iter_mut() {
        if matches!(a.owner, Owner::SectionPlane(..)) {
            let before = a.dictionaries.len();
            a.dictionaries.retain(|d| d.name != "hew");
            n += before - a.dictionaries.len();
        }
    }
    m.dictionaries.retain(|a| !a.dictionaries.is_empty());
    n
}
fn section_keys(bytes: &[u8]) -> usize {
    let mut m = Model::parse(bytes).unwrap();
    strip_section_keys(&mut m)
}

/// A cut whose origin is not the nearest point of its plane, for every
/// plane of the first three cases; and one slanted.
fn off_foot_cuts() -> Vec<(&'static str, SectionPlaneState)> {
    vec![
        ("horizontal", z_cut_at(1.0, 2.0, 0.5)),
        ("across x", x_cut(0.25, 1.0)),
        (
            "slanted",
            cut(p(1.0, 1.0, 1.0), Vec3::new(0.6, 0.0, 0.8), true),
        ),
    ]
}

#[test]
fn the_writer_records_a_cuts_origin_in_the_hew_dictionary_of_its_plane() {
    // FAILS today: no dictionary is written on a section plane.
    for target in BOTH {
        let bytes = export_bytes(&build(Some(z_cut_at(1.0, 2.0, 0.5)), &[]), target);
        assert!(
            section_keys(&bytes) > 0,
            "{target:?}: no `hew` dictionary on the cut's plane"
        );
    }
}

#[test]
fn a_cut_with_its_origin_carried_comes_back_unmoved() {
    // FAILS today: the origin comes back at the nearest point of the plane.
    for target in TARGETS {
        for (what, c) in off_foot_cuts() {
            let (back, _) = open(&export_bytes(&build(Some(c), &[]), target));
            let got = back.section_plane().expect("the cut");
            assert!(
                opt_same(&Some(got), &Some(c), true),
                "{target:?} {what}: the cut came back as {got:?}, expected {c:?}"
            );
        }
    }
}

#[test]
fn a_scenes_cut_with_its_origin_carried_comes_back_unmoved() {
    // FAILS today, as above.
    for target in TARGETS {
        for (what, c) in off_foot_cuts() {
            let (back, _) = open(&export_bytes(&build(None, &[sc("S").cut(c)]), target));
            let got = back.scenes()[0].section.flatten().expect("the scene's cut");
            assert!(
                opt_same(&Some(got), &Some(c), true),
                "{target:?} {what}: the scene's cut came back as {got:?}, expected {c:?}"
            );
        }
    }
}

#[test]
fn an_unchanged_save_keeps_a_cuts_origin() {
    // FAILS today (the first open already moves the origin).
    for target in BOTH {
        let c = z_cut_at(1.0, 2.0, 0.5);
        let bytes = export_bytes(&build(Some(c), &[]), target);
        let (doc, src) = open(&bytes);
        let saved = resave(&doc, &bytes, &src);
        let (back, _) = open(&saved.export.bytes);
        assert!(
            opt_same(&back.section_plane(), &Some(c), true),
            "{target:?}: {:?}",
            back.section_plane()
        );
        assert_eq!(pids(&saved.export.bytes), pids(&bytes));
    }
}

#[test]
fn a_cut_slid_along_its_plane_in_hew_is_written_with_its_new_origin() {
    // FAILS today. The plane is the file's, kept; the origin written with
    // it is the new one, never the one the file had.
    for target in BOTH {
        let bytes = export_bytes(&build(Some(z_cut_at(1.0, 2.0, 0.5)), &[]), target);
        let (mut doc, src) = open(&bytes);
        let slid = z_cut_at(-4.0, 6.0, 0.5);
        doc.set_section_plane(slid).unwrap();
        let saved = resave(&doc, &bytes, &src);
        assert_eq!(
            pids(&saved.export.bytes),
            pids(&bytes),
            "{target:?}: one plane"
        );
        let (back, _) = open(&saved.export.bytes);
        assert!(
            opt_same(&back.section_plane(), &Some(slid), true),
            "{target:?}: {:?}",
            back.section_plane()
        );
    }
}

#[test]
fn a_recorded_origin_off_a_plane_that_moved_is_not_used() {
    // Guard. SketchUp moves the plane in the file to 1.5 m; the recorded
    // origin (if any) no longer lies on it, so the cut opens at the nearest
    // point of the plane the file holds.
    for target in BOTH {
        let bytes = export_bytes(&build(Some(z_cut_at(1.0, 2.0, 0.5)), &[]), target);
        let moved = edited(&bytes, |m| {
            let root = m
                .geometry
                .iter_mut()
                .find(|r| r.def_index.is_none())
                .unwrap();
            root.sections[0].plane = file_plane_z(1.5);
        });
        let (doc, _) = open(&moved);
        let got = doc.section_plane().expect("the cut");
        assert!(
            opt_same(&Some(got), &Some(z_cut(1.5)), true),
            "{target:?}: {got:?}"
        );
    }
}

#[test]
fn a_file_without_the_keys_opens_at_the_nearest_point_of_each_plane() {
    // Guard: a file that never had the keys, or lost them, opens as before.
    for target in TARGETS {
        for (what, c) in off_foot_cuts() {
            let doc = build(Some(c), &[sc("S").cut(c)]);
            let bytes = edited(&export_bytes(&doc, target), |m| {
                strip_section_keys(m);
            });
            assert_eq!(section_keys(&bytes), 0);
            let (back, _) = open(&bytes);
            let foot = Point3::ORIGIN + c.normal * c.normal.dot(c.origin.to_vec());
            let foot_cut = cut(foot, c.normal, true);
            let got = back.section_plane().expect("the cut");
            assert!(
                opt_same(&Some(got), &Some(foot_cut), true),
                "{target:?} {what}: opened at {got:?}, expected the nearest point {foot_cut:?}"
            );
            let held = back.scenes()[0].section.flatten().expect("the scene's cut");
            assert!(
                opt_same(&Some(held), &Some(foot_cut), true),
                "{target:?} {what}: the scene's cut opened at {held:?}"
            );
        }
    }
}

#[test]
fn a_file_whose_keys_were_dropped_still_loads_and_saves() {
    // Guard. The same file with and without the keys: both open with the
    // same planes, and a save back of the stripped one succeeds, keeps the
    // planes and reopens with the same cuts.
    for target in TARGETS {
        let label = format!("{target:?}");
        let with = export_bytes(&reference(), target);
        let without = edited(&with, |m| {
            strip_section_keys(m);
        });
        let (a, _) = open(&with);
        let (b, src) = open(&without);
        assert_snap(&label, &snap(&b), &snap(&a), false, true);
        let saved = resave(&b, &without, &src);
        assert_eq!(pids(&saved.export.bytes), pids(&without), "{label}");
        let (back, _) = open(&saved.export.bytes);
        assert_snap(
            &format!("{label} saved"),
            &snap(&back),
            &snap(&b),
            false,
            true,
        );
    }
}

// ── The digest ────────────────────────────────────────────────────────────

#[test]
fn a_scene_cut_facing_the_other_way_is_a_difference_in_the_digest() {
    // FAILS today: the scenes line of the digest holds a scene cut's origin
    // and switch, not its normal, so a cut turned over reads as the same.
    let a = build(None, &[sc("S").cut(x_cut(0.25, 1.0))]);
    let b = build(None, &[sc("S").cut(x_cut(0.25, -1.0))]);
    assert_ne!(
        common::digest(&a),
        common::digest(&b),
        "the scene's cut faces the other way and the digest does not show it"
    );
}

#[test]
fn the_models_cut_facing_the_other_way_is_a_difference_in_the_digest() {
    // Guard: the model's cut already prints its normal.
    let a = build(Some(z_cut(0.5)), &[]);
    let b = build(Some(cut(p(0., 0., 0.5), Vec3::new(0., 0., -1.), true)), &[]);
    assert_ne!(common::digest(&a), common::digest(&b));
}

// ── 2017 and older streams note the dropped fill ──────────────────────────

fn notes(bytes: &[u8], doc: &Document, target: Target, src: Option<&SkpSource>) -> Vec<String> {
    let _ = bytes;
    save(doc, target, env(), src).unwrap().export.simplified
}
fn fill_notes(n: &[String]) -> usize {
    n.iter().filter(|s| s.as_str() == FILL_NOTE).count()
}

#[test]
fn an_export_for_2017_notes_the_dropped_fill_once() {
    // Guard (the note exists on the export path).
    let t17 = Target::Release(Release::R2017);
    assert_eq!(
        fill_notes(&export(&reference(), t17, env()).unwrap().simplified),
        1
    );
}

#[test]
fn a_save_for_2017_from_the_document_alone_notes_the_dropped_fill_once() {
    // FAILS today: `save` builds its writer without the 2017 switch that
    // `export` sets (`no_section_fill`), so a save notes nothing.
    let t17 = Target::Release(Release::R2017);
    assert_eq!(fill_notes(&notes(&[], &reference(), t17, None)), 1);
}

#[test]
fn a_save_for_2017_over_a_2018_file_notes_the_dropped_fill_once() {
    // FAILS today, for the same reason: the save back to a 2017 target
    // loses the fill without a word.
    let t17 = Target::Release(Release::R2017);
    let bytes = export_bytes(&reference(), Target::Release(Release::R2018));
    let (d18, src) = open(&bytes);
    assert_eq!(
        d18.scenes()[0].view_style.and_then(|v| v.section.fill),
        Some(true)
    );
    assert_eq!(fill_notes(&notes(&bytes, &d18, t17, Some(&src))), 1);
}

#[test]
fn a_save_for_a_release_that_keeps_the_fill_notes_nothing() {
    // Guard.
    let doc = reference();
    for target in [
        Target::Release(Release::R2018),
        Target::Release(Release::R2020),
        Target::ByContent,
    ] {
        let bytes = export_bytes(&doc, target);
        let (d, src) = open(&bytes);
        assert_eq!(
            fill_notes(&notes(&bytes, &d, target, Some(&src))),
            0,
            "{target:?}"
        );
        assert_eq!(
            fill_notes(&notes(&bytes, &doc, target, None)),
            0,
            "{target:?}"
        );
    }
}

#[test]
fn a_2017_file_with_no_fill_to_lose_is_saved_back_without_the_note() {
    // Guard: the 2017 file reads back with fill false; saving it back
    // loses nothing and says nothing.
    let t17 = Target::Release(Release::R2017);
    let bytes = export_bytes(&reference(), t17);
    let (d, src) = open(&bytes);
    assert_eq!(fill_notes(&notes(&bytes, &d, t17, Some(&src))), 0);
}

#[test]
fn a_2017_save_of_a_document_with_no_filled_scene_notes_nothing() {
    // Guard: no fill, no note.
    let doc = build(Some(z_cut(0.5)), &[sc("S").cut(z_cut(0.5)).fill(false)]);
    let t17 = Target::Release(Release::R2017);
    assert_eq!(fill_notes(&notes(&[], &doc, t17, None)), 0);
}
