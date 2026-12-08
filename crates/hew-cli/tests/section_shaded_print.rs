//! A shaded headless print honors the document's active section plane, as
//! the line-art print already does. Pixel-level coverage of the cut is in
//! `headless-render/tests/section_snapshot.rs` and the softrender specs.

use api::{PrintPdfParams, StandardView};
use kernel::{Document, Point3, SectionPlaneState, Vec3};
use serde_json::json;

fn cube() -> Document {
    let dir = std::env::temp_dir().join(format!("hew-f14-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = json!([
        { "jsonrpc": "2.0", "id": 1, "method": "hew.meta.hello", "params": { "protocol": 1 } },
        { "jsonrpc": "2.0", "id": 2, "method": "hew.doc.new", "params": {} },
        { "jsonrpc": "2.0", "id": 3, "method": "hew.doc.transact", "params": { "label": "c", "commands": [
            { "method": "hew.sketch.draw_rect", "as": "r", "params": { "plane": { "ground": true }, "corner_a": [0.0, 0.0, 0.0], "corner_b": [1.0, 1.0, 0.0] } },
            { "method": "hew.solid.extrude", "params": { "region": { "$ref": "r#/region_id" }, "distance": 1.0 } } ] } },
    ]);
    let s = dir.join("s.json");
    let out = dir.join("c.hew");
    std::fs::write(&s, serde_json::to_vec(&script).unwrap()).unwrap();
    let o = hew_cli::run::run_script(&s, Some(&out), None);
    for r in &o.responses {
        assert!(r.get("error").is_none(), "{r}");
    }
    let bytes = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    Document::load(&bytes).unwrap()
}

fn print(doc: &Document, line_art: bool) -> Vec<u8> {
    let p = PrintPdfParams {
        paper_w_mm: 210.0,
        paper_h_mm: 297.0,
        landscape: None,
        margin_mm: 12.7,
        scaled: true,
        ratio: 0.1,
        scale_label: "1:10".into(),
        camera: None,
        view: Some(StandardView::Front),
        scene: None,
        line_art,
        include_hidden: false,
        title_block: false,
        scale_bar: false,
        marks: false,
        overlap_mm: 10.0,
        metric: true,
        title: None,
        path: None,
    };
    hew_cli::print::print_pdf(doc, &p, "c").unwrap().pdf
}

#[test]
fn a_shaded_print_honors_the_active_section() {
    let mut doc = cube();
    let (s0, l0) = (print(&doc, false), print(&doc, true));
    doc.set_section_plane(SectionPlaneState {
        origin: Point3::new(0.0, 0.0, 0.5),
        normal: Vec3::new(0.0, 0.0, 1.0),
        active: true,
    })
    .unwrap();
    let (s1, l1) = (print(&doc, false), print(&doc, true));
    assert!(l0 != l1);
    assert!(
        s0 != s1,
        "shaded page identical with and without the active section"
    );
}
