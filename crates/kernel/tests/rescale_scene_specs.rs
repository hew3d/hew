//! Resize model (`Document::rescale_document`) and saved views: the lengths
//! every Scene captured, and the document's own section plane, scale with
//! the model, and the resize's undo puts them back. The one place undo
//! writes to a Scene (`scenes.rs`, module note). What the person changed
//! after the resize is theirs: neither undo nor redo writes over it.

use kernel::{
    CameraProjection, CameraState, DisplayState, Document, Plane, Point3, Scene, SceneProps,
    SectionPlaneState, Vec3,
};

/// Not a power of two, so `(p * f) / f` does not give `p` back.
const FACTOR: f64 = 3.7;

fn ground() -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .expect("ground plane")
}

fn unit_box(doc: &mut Document) -> kernel::ObjectId {
    let s = doc.add_sketch(ground());
    let c = [
        Point3::new(1.0, 1.0, 0.0),
        Point3::new(2.0, 1.0, 0.0),
        Point3::new(2.0, 2.0, 0.0),
        Point3::new(1.0, 2.0, 0.0),
    ];
    let sk = doc.sketch_mut(s).expect("sketch is live");
    for i in 0..4 {
        sk.add_segment(c[i], c[(i + 1) % 4]).expect("segment");
    }
    let r = doc.extrudable_regions(s).expect("regions")[0];
    doc.extrude_region(s, r, 1.0).expect("extrude").0
}

fn camera(projection: CameraProjection, x: f64) -> CameraState {
    CameraState {
        projection,
        fov_deg: 37.3,
        parallel_height: 2.9,
        eye: Point3::new(x, -4.7, 3.1),
        target: Point3::new(0.13, 0.7, -0.3),
        up: Vec3::new(0.0, 0.0, 1.0),
        image_width: Some(0.77),
        aspect_ratio: Some(1.5),
    }
}

fn plane(x: f64, active: bool) -> SectionPlaneState {
    SectionPlaneState {
        origin: Point3::new(x, 1.1, 0.7),
        normal: Vec3::new(0.6, 0.0, 0.8),
        active,
    }
}

fn section_only() -> SceneProps {
    SceneProps {
        section: true,
        ..SceneProps::NONE
    }
}

fn camera_only() -> SceneProps {
    SceneProps {
        camera: true,
        ..SceneProps::NONE
    }
}

struct Fixture {
    doc: Document,
    /// Captures everything, with a perspective camera and an active plane.
    full: u64,
    /// Captures a parallel camera and that there was no section plane.
    parallel: u64,
    /// Captures no length at all.
    bare: u64,
}

fn fixture() -> Fixture {
    let mut doc = Document::new();
    let object = unit_box(&mut doc);
    let show = DisplayState {
        grid: false,
        axes: true,
        guides: false,
    };
    let parallel = doc
        .add_scene(
            Some("Top".into()),
            SceneProps {
                camera: true,
                section: true,
                ..SceneProps::NONE
            },
            Some(camera(CameraProjection::Parallel, 5.3)),
            None,
            None,
        )
        .unwrap();
    doc.set_node_user_hidden(kernel::NodeId::Object(object), true);
    doc.set_section_plane(plane(1.3, true)).unwrap();
    let full = doc
        .add_scene(
            Some("Cut".into()),
            SceneProps::ALL,
            Some(camera(CameraProjection::Perspective, 6.1)),
            Some(show),
            None,
        )
        .unwrap();
    doc.set_scene_description(full, "the joint".into()).unwrap();
    doc.set_scene_transition(full, Some(2.0)).unwrap();
    doc.set_scene_delay(full, Some(1.5)).unwrap();
    let bare = doc
        .add_scene(
            Some("Shown".into()),
            SceneProps {
                hidden_nodes: true,
                hidden_tags: true,
                ..SceneProps::NONE
            },
            None,
            None,
            None,
        )
        .unwrap();
    // The live plane stands elsewhere than the one the Scene holds.
    doc.set_section_plane(plane(2.3, true)).unwrap();
    Fixture {
        doc,
        full,
        parallel,
        bare,
    }
}

/// Every Scene and the section plane, exact to the bit: `{:?}` of an `f64`
/// is the shortest text that reads back as the same number, and tells -0
/// from 0.
fn views(doc: &Document) -> String {
    format!("{:?} {:?}", doc.scenes(), doc.section_plane())
}

fn scaled(p: Point3, f: f64) -> Point3 {
    Point3::new(p.x * f, p.y * f, p.z * f)
}

/// `scene` with every length it captures times `f`, and nothing else.
fn expect_scaled(scene: &Scene, f: f64) -> Scene {
    let mut s = scene.clone();
    if let Some(c) = &mut s.camera {
        c.eye = scaled(c.eye, f);
        c.target = scaled(c.target, f);
        c.parallel_height *= f;
        c.image_width = c.image_width.map(|w| w * f);
    }
    if let Some(Some(p)) = &mut s.section {
        p.origin = scaled(p.origin, f);
    }
    s
}

#[test]
fn a_resize_scales_the_lengths_a_scene_holds_and_nothing_else() {
    let mut f = fixture();
    let before = f.doc.scenes().to_vec();
    let plane_before = f.doc.section_plane().unwrap();

    f.doc.rescale_document(FACTOR).unwrap();

    let want: Vec<Scene> = before.iter().map(|s| expect_scaled(s, FACTOR)).collect();
    assert_eq!(f.doc.scenes(), want.as_slice());
    let bare = before.iter().find(|s| s.sid == f.bare).unwrap();
    assert_eq!(f.doc.scene(f.bare).unwrap(), bare);
    assert_eq!(f.doc.scene(f.parallel).unwrap().section, Some(None));
    assert_eq!(
        f.doc.section_plane(),
        Some(SectionPlaneState {
            origin: scaled(plane_before.origin, FACTOR),
            ..plane_before
        })
    );
}

#[test]
fn undo_and_redo_of_a_resize_are_exact_for_every_view() {
    let mut f = fixture();
    let start = views(&f.doc);
    let start_bytes = f.doc.save();

    f.doc.rescale_document(FACTOR).unwrap();
    let resized = views(&f.doc);
    let resized_bytes = f.doc.save();
    assert_ne!(resized, start);

    for _ in 0..3 {
        f.doc.undo().unwrap();
        assert_eq!(views(&f.doc), start);
        assert_eq!(f.doc.save(), start_bytes);
        f.doc.redo().unwrap();
        assert_eq!(views(&f.doc), resized);
        assert_eq!(f.doc.save(), resized_bytes);
    }
    f.doc.undo().unwrap();
    assert_eq!(views(&f.doc), start);
}

#[test]
fn two_resizes_undo_one_at_a_time() {
    let mut f = fixture();
    let start = views(&f.doc);
    f.doc.rescale_document(FACTOR).unwrap();
    let once = views(&f.doc);
    f.doc.rescale_document(0.3).unwrap();
    let twice = views(&f.doc);

    f.doc.undo().unwrap();
    assert_eq!(views(&f.doc), once);
    f.doc.undo().unwrap();
    assert_eq!(views(&f.doc), start);
    f.doc.redo().unwrap();
    f.doc.redo().unwrap();
    assert_eq!(views(&f.doc), twice);
}

/// A Scene made after the resize was never scaled, so neither its undo nor
/// a redo writes to it.
#[test]
fn a_scene_added_after_the_resize_is_left_alone() {
    let mut f = fixture();
    let start = views(&f.doc);
    f.doc.rescale_document(FACTOR).unwrap();
    let late = f
        .doc
        .add_scene(
            Some("Late".into()),
            SceneProps::ALL,
            Some(camera(CameraProjection::Perspective, 21.0)),
            None,
            None,
        )
        .unwrap();
    let captured = f.doc.scene(late).unwrap().clone();

    f.doc.undo().unwrap();
    assert_eq!(f.doc.scene(late).unwrap(), &captured);
    f.doc.redo().unwrap();
    assert_eq!(f.doc.scene(late).unwrap(), &captured);
    f.doc.undo().unwrap();
    f.doc.remove_scene(late).unwrap();
    assert_eq!(views(&f.doc), start);
}

/// What was captured again after the resize stays as captured, through undo
/// and redo; a name, a description, a timing and the tab order stay too.
/// Lengths the person did not capture again go back.
#[test]
fn undo_and_redo_keep_a_scene_camera_or_section_changed_after_the_resize() {
    let mut f = fixture();
    let before = f.doc.scene(f.full).unwrap().clone();
    f.doc.rescale_document(FACTOR).unwrap();

    let view = camera(CameraProjection::Perspective, 30.0);
    f.doc
        .update_scene(f.full, camera_only(), Some(view), None)
        .unwrap();
    f.doc.rename_scene(f.full, "Joint".into()).unwrap();
    f.doc.set_scene_description(f.full, "after".into()).unwrap();
    f.doc.set_scene_transition(f.full, None).unwrap();
    f.doc.move_scene(f.full, 0).unwrap();
    f.doc
        .set_scene_props(f.parallel, section_only(), None, None)
        .unwrap();
    let resized = views(&f.doc);

    f.doc.undo().unwrap();
    assert_eq!(f.doc.scenes()[0].sid, f.full);
    let full = f.doc.scene(f.full).unwrap();
    assert_eq!(full.camera, Some(view));
    assert_eq!(full.section, before.section);
    assert_eq!(
        (full.name.as_str(), full.description.as_str()),
        ("Joint", "after")
    );
    assert_eq!(full.transition_s, None);
    // A camera no longer captured is not brought back.
    assert_eq!(f.doc.scene(f.parallel).unwrap().camera, None);

    f.doc.redo().unwrap();
    assert_eq!(views(&f.doc), resized);
}

/// Turning the cut off after the resize is not a move of the plane: undo
/// puts the plane back where it stood and leaves it off.
#[test]
fn a_plane_switched_off_after_the_resize_goes_back_and_stays_off() {
    let mut f = fixture();
    let before = f.doc.section_plane().unwrap();
    f.doc.rescale_document(FACTOR).unwrap();
    let now = f.doc.section_plane().unwrap();
    f.doc
        .set_section_plane(SectionPlaneState {
            active: false,
            ..now
        })
        .unwrap();

    f.doc.undo().unwrap();
    assert_eq!(
        f.doc.section_plane(),
        Some(SectionPlaneState {
            active: false,
            ..before
        })
    );
}

#[test]
fn undo_and_redo_keep_a_section_plane_moved_or_removed_after_the_resize() {
    let mut f = fixture();
    f.doc.rescale_document(FACTOR).unwrap();
    let moved = plane(9.0, true);
    f.doc.set_section_plane(moved).unwrap();
    f.doc.undo().unwrap();
    assert_eq!(f.doc.section_plane(), Some(moved));
    f.doc.redo().unwrap();
    assert_eq!(f.doc.section_plane(), Some(moved));

    // Moved between the undo and the redo.
    let mut f = fixture();
    f.doc.rescale_document(FACTOR).unwrap();
    f.doc.undo().unwrap();
    f.doc.set_section_plane(moved).unwrap();
    f.doc.redo().unwrap();
    assert_eq!(f.doc.section_plane(), Some(moved));

    let mut f = fixture();
    f.doc.rescale_document(FACTOR).unwrap();
    f.doc.clear_section_plane();
    f.doc.undo().unwrap();
    assert_eq!(f.doc.section_plane(), None);
}

/// Deleting a Scene is not a history step, so no undo brings it back: undo
/// past the resize, and past the edit before it, passes over the Scene and
/// still restores the others.
#[test]
fn a_scene_deleted_after_the_resize_stays_deleted() {
    let mut f = fixture();
    let parallel = f.doc.scene(f.parallel).unwrap().clone();
    f.doc.rescale_document(FACTOR).unwrap();
    f.doc.remove_scene(f.full).unwrap();
    let resized = views(&f.doc);
    assert_ne!(f.doc.scene(f.parallel).unwrap(), &parallel);

    f.doc.undo().unwrap();
    assert!(f.doc.scene(f.full).is_err());
    assert_eq!(f.doc.scene(f.parallel).unwrap(), &parallel);
    f.doc.undo().unwrap();
    assert!(f.doc.scene(f.full).is_err());
    assert_eq!(f.doc.scene(f.parallel).unwrap(), &parallel);

    f.doc.redo().unwrap();
    f.doc.redo().unwrap();
    assert_eq!(views(&f.doc), resized);
}

#[test]
fn a_resize_inside_an_open_group_leaves_every_view_alone() {
    let mut doc = Document::new();
    let object = unit_box(&mut doc);
    let (group, _) = doc.group_nodes(&[kernel::NodeId::Object(object)]).unwrap();
    doc.set_section_plane(plane(1.3, true)).unwrap();
    doc.add_scene(
        None,
        SceneProps::ALL,
        Some(camera(CameraProjection::Parallel, 5.3)),
        None,
        None,
    )
    .unwrap();
    let start = views(&doc);

    doc.open_group_session(group).unwrap();
    doc.rescale_session(FACTOR, Point3::new(1.0, 1.0, 0.0))
        .unwrap();
    assert_eq!(views(&doc), start);
    doc.undo().unwrap();
    assert_eq!(views(&doc), start);
    doc.redo().unwrap();
    assert_eq!(views(&doc), start);
}

#[test]
fn a_refused_resize_leaves_every_view_alone() {
    let mut f = fixture();
    let start = views(&f.doc);
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(f.doc.rescale_document(bad).is_err());
        assert_eq!(views(&f.doc), start);
    }
}

#[test]
fn resized_scenes_survive_save_and_reopen() {
    let mut f = fixture();
    let start = views(&f.doc);
    f.doc.rescale_document(FACTOR).unwrap();
    assert_ne!(views(&f.doc), start);
    let back = Document::load(&f.doc.save()).expect("the file opens");
    assert_eq!(views(&back), views(&f.doc));
}

/// A factor that would take a length past what a file can hold leaves that
/// Scene's camera and plane as they are, so the file still opens.
#[test]
fn a_view_too_big_to_store_is_left_as_it_was() {
    let mut doc = Document::new();
    doc.set_section_plane(plane(1.0e300, true)).unwrap();
    doc.add_scene(
        None,
        SceneProps::ALL,
        Some(camera(CameraProjection::Parallel, 1.0e300)),
        None,
        None,
    )
    .unwrap();
    let start = views(&doc);
    doc.rescale_document(1.0e10).unwrap();
    assert_eq!(views(&doc), start);
    Document::load(&doc.save()).expect("the file opens");
    doc.undo().unwrap();
    assert_eq!(views(&doc), start);
}

/// What visiting a Scene does: the live plane takes the Scene's.
fn visit(doc: &mut Document, sid: u64) {
    match doc.scene(sid).expect("the Scene is there").section {
        Some(Some(plane)) => doc.set_section_plane(plane).expect("a valid plane"),
        Some(None) => doc.clear_section_plane(),
        None => {}
    }
}

/// Visiting a Scene is not moving the plane: the plane it brought goes back
/// with the resize, to where that Scene's now stands, and comes again with
/// the redo.
#[test]
fn a_plane_brought_by_visiting_a_scene_follows_undo_and_redo() {
    let mut f = fixture();
    let before = f.doc.scene(f.full).unwrap().section.flatten().unwrap();
    f.doc.rescale_document(FACTOR).unwrap();
    visit(&mut f.doc, f.full);
    let resized = f.doc.section_plane().unwrap();

    f.doc.undo().unwrap();
    assert_eq!(f.doc.section_plane(), Some(before));
    f.doc.redo().unwrap();
    assert_eq!(f.doc.section_plane(), Some(resized));

    // Visited between the undo and the redo.
    let mut f = fixture();
    f.doc.rescale_document(FACTOR).unwrap();
    f.doc.undo().unwrap();
    visit(&mut f.doc, f.full);
    f.doc.redo().unwrap();
    assert_eq!(f.doc.section_plane(), Some(resized));
}

/// The same where there was no plane to resize, and across two resizes.
#[test]
fn a_visited_plane_goes_back_when_the_resize_found_none() {
    let mut f = fixture();
    let before = f.doc.scene(f.full).unwrap().section.flatten().unwrap();
    f.doc.clear_section_plane();
    f.doc.rescale_document(FACTOR).unwrap();
    f.doc.rescale_document(0.3).unwrap();
    visit(&mut f.doc, f.full);

    f.doc.undo().unwrap();
    f.doc.undo().unwrap();
    assert_eq!(f.doc.section_plane(), Some(before));
}
