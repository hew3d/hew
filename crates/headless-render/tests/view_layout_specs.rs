//! Snapshots lay a view out as the line drawing and printed pages do.

use api::StandardView;
use headless_render::{basis, resolve_view};
use kernel::{Document, Point3, Vec3};

#[test]
fn six_standard_views_share_right_and_up_with_the_line_drawing() {
    let doc = Document::new();
    let bbox = (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 1.0, 1.0));
    // Iso is not listed: the two hosts stand at different corners.
    for (drawing, snapshot) in [
        (StandardView::Front, softrender::StandardView::Front),
        (StandardView::Back, softrender::StandardView::Back),
        (StandardView::Left, softrender::StandardView::Left),
        (StandardView::Right, softrender::StandardView::Right),
        (StandardView::Top, softrender::StandardView::Top),
        (StandardView::Bottom, softrender::StandardView::Bottom),
    ] {
        let view = resolve_view(&doc, &None, Some(drawing), None, bbox).unwrap();
        let camera = softrender::Camera::standard_view(snapshot, bbox);
        let dir: Vec3 = (camera.target - camera.eye).normalized().unwrap();
        let (right, up) = basis(view.dir, view.up);
        let (their_right, their_up) = basis(dir, camera.up);
        assert!((right - their_right).length() < 1e-9, "{snapshot:?} right");
        assert!((up - their_up).length() < 1e-9, "{snapshot:?} up");
    }
}
