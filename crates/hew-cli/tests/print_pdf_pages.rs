//! `hew.print.pdf` pages through `hew_cli::print::print_pdf`:
//! - A Standard page frames the camera's view in line art as it does
//!   shaded: a perspective camera's field of view decides what is on the
//!   page, not the bounds of everything in front of the eye.
//! - A Scaled print covers the whole drawing (up to the page ceiling) or
//!   returns the typed `print_too_many_pages`; it never returns a grid that
//!   leaves part of the drawing off every page.

use api::{PrintPdfParams, SnapshotCamera, SnapshotProjection, StandardView};
use kernel::{Document, Plane, Point3};

fn slab(doc: &mut Document, x0: f64, y0: f64, w: f64, d: f64, h: f64) -> kernel::ObjectId {
    let ground = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .unwrap();
    let s = doc.add_sketch(ground);
    let sk = doc.sketch_mut(s).unwrap();
    let c = [
        Point3::new(x0, y0, 0.0),
        Point3::new(x0 + w, y0, 0.0),
        Point3::new(x0 + w, y0 + d, 0.0),
        Point3::new(x0, y0 + d, 0.0),
    ];
    for k in 0..4 {
        sk.add_segment(c[k], c[(k + 1) % 4]).unwrap();
    }
    let regions = doc.extrudable_regions(s).unwrap();
    doc.extrude_region(s, regions[0], h).unwrap().0
}

fn params() -> PrintPdfParams {
    PrintPdfParams {
        paper_w_mm: 210.0,
        paper_h_mm: 297.0,
        landscape: Some(false),
        margin_mm: 10.0,
        scaled: false,
        ratio: 1.0,
        scale_label: "1:1".to_string(),
        camera: None,
        view: None,
        scene: None,
        line_art: true,
        include_hidden: false,
        title_block: false,
        scale_bar: false,
        marks: false,
        overlap_mm: 0.0,
        metric: true,
        title: None,
        path: None,
    }
}

// ------------------------------------------------------------ PDF reading

/// Every stream of the PDF with its dictionary text, inflated.
fn streams(pdf: &[u8]) -> Vec<(String, Vec<u8>)> {
    let find = |from: usize, pat: &[u8]| {
        pdf[from..]
            .windows(pat.len())
            .position(|w| w == pat)
            .map(|p| p + from)
    };
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(s) = find(at, b">>\nstream\n") {
        let start = s + b">>\nstream\n".len();
        let dict_start = pdf[..s].windows(3).rposition(|w| w == b"obj").unwrap();
        let dict = String::from_utf8_lossy(&pdf[dict_start..s]).into_owned();
        let key = "/Length ";
        let len: usize = dict[dict.find(key).unwrap() + key.len()..]
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let data = miniz_oxide::inflate::decompress_to_vec_zlib(&pdf[start..start + len]).unwrap();
        out.push((dict, data));
        at = start + len;
    }
    out
}

/// x0, y0, x1, y1 in PDF points.
type Bb = [f64; 4];
const EMPTY: Bb = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];

fn grow(b: &mut Bb, x: f64, y: f64) {
    b[0] = b[0].min(x);
    b[1] = b[1].min(y);
    b[2] = b[2].max(x);
    b[3] = b[3].max(y);
}

/// The bounding box of the stroked model segments (paths drawn under a
/// clip rectangle), each clipped to its rectangle.
fn vector_ink(pdf: &[u8]) -> Bb {
    let mut bb = EMPTY;
    for (_, d) in streams(pdf) {
        for line in String::from_utf8_lossy(&d).lines() {
            if !line.contains(" re W n ") {
                continue;
            }
            let t: Vec<&str> = line.split_whitespace().collect();
            let n = |i: usize| t[i].parse::<f64>().unwrap();
            let re = t.iter().position(|&s| s == "re").unwrap();
            let (cx, cy, cw, ch) = (n(re - 4), n(re - 3), n(re - 2), n(re - 1));
            for i in t
                .iter()
                .enumerate()
                .filter(|(_, s)| **s == "m")
                .map(|(i, _)| i)
            {
                let (a, b) = ([n(i - 2), n(i - 1)], [n(i + 1), n(i + 2)]);
                for k in 0..=400 {
                    let f = f64::from(k) / 400.0;
                    let x = a[0] + (b[0] - a[0]) * f;
                    let y = a[1] + (b[1] - a[1]) * f;
                    if x >= cx && x <= cx + cw && y >= cy && y <= cy + ch {
                        grow(&mut bb, x, y);
                    }
                }
            }
        }
    }
    bb
}

/// The bounding box of the non-white pixels of the page's image, in points.
fn raster_ink(pdf: &[u8]) -> Bb {
    let all = streams(pdf);
    let content = all
        .iter()
        .map(|(_, d)| String::from_utf8_lossy(d).into_owned())
        .find(|s| s.contains(" Do Q"))
        .unwrap();
    let line = content.lines().find(|l| l.contains(" Do Q")).unwrap();
    let t: Vec<&str> = line.split_whitespace().collect();
    let n = |i: usize| t[i].parse::<f64>().unwrap();
    let (rw, rh, rx, ry) = (n(1), n(4), n(5), n(6));
    let (dict, rgb) = all.iter().find(|(d, _)| d.contains("/Image")).unwrap();
    let dim = |k: &str| -> usize {
        dict[dict.find(k).unwrap() + k.len()..]
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    let (w, h) = (dim("/Width "), dim("/Height "));
    let mut bb = EMPTY;
    for y in 0..h {
        for x in 0..w {
            if rgb[(y * w + x) * 3..][..3] != [255, 255, 255] {
                grow(
                    &mut bb,
                    rx + x as f64 / w as f64 * rw,
                    ry + rh - y as f64 / h as f64 * rh,
                );
            }
        }
    }
    bb
}

// ------------------------------------------------ Standard line-art framing

/// A 0.2 m cube about the origin plus `extra` cubes at (x, y).
fn cubes(extra: &[(f64, f64)]) -> Document {
    let mut doc = Document::new();
    slab(&mut doc, -0.1, -0.1, 0.2, 0.2, 0.2);
    for &(x, y) in extra {
        slab(&mut doc, x, y, 0.2, 0.2, 0.2);
    }
    doc
}

fn standard_page(doc: &Document, fov: f64, line_art: bool) -> Vec<u8> {
    let p = PrintPdfParams {
        camera: Some(SnapshotCamera {
            eye: [0.0, -3.0, 0.1],
            target: [0.0, 0.0, 0.1],
            up: Some([0.0, 0.0, 1.0]),
            projection: Some(SnapshotProjection::Perspective),
            fov_deg: Some(fov),
            parallel_height: None,
        }),
        line_art,
        ..params()
    };
    hew_cli::print::print_pdf(doc, &p, "framing").unwrap().pdf
}

/// The line-art page's ink and the shaded page's ink, (w, h) in points.
fn inks(doc: &Document, fov: f64) -> ((f64, f64), (f64, f64)) {
    let v = vector_ink(&standard_page(doc, fov, true));
    let r = raster_ink(&standard_page(doc, fov, false));
    ((v[2] - v[0], v[3] - v[1]), (r[2] - r[0], r[3] - r[1]))
}

fn assert_frames_like_shaded(label: &str, doc: &Document, fov: f64) {
    let ((vw, vh), (rw, rh)) = inks(doc, fov);
    assert!(
        (vw - rw).abs() < 0.05 * rw && (vh - rh).abs() < 0.05 * rh,
        "{label}: line art ink {vw:.1} x {vh:.1} pt, shaded ink {rw:.1} x {rh:.1} pt; \
         a Standard page frames the camera's view either way"
    );
}

#[test]
fn a_standard_perspective_line_art_page_frames_the_cameras_view() {
    // One small cube through a wide lens: it fills a small part of the view.
    assert_frames_like_shaded("lone cube, 60 degree view", &cubes(&[]), 60.0);
}

#[test]
fn a_standard_perspective_line_art_page_follows_the_field_of_view() {
    // The same cube through two lenses: the narrower one shows it larger,
    // in line art as in shaded.
    let doc = cubes(&[]);
    let ((wide, _), _) = inks(&doc, 60.0);
    let ((narrow, _), _) = inks(&doc, 15.0);
    assert!(
        narrow > 2.0 * wide,
        "the cube is {wide:.1} pt wide at 60 degrees and {narrow:.1} pt at 15"
    );
}

#[test]
fn a_standard_perspective_line_art_page_leaves_out_what_is_out_of_view() {
    // Zoomed on the centre cube; a second cube 4 m to the side is out of view.
    assert_frames_like_shaded("cube out to the side", &cubes(&[(4.0, -0.1)]), 15.0);
    // A cube just beside the eye (a camera inside a room) is out of view too.
    assert_frames_like_shaded("cube beside the eye", &cubes(&[(0.5, -2.95)]), 15.0);
}

// ---------------------------------------------- Scaled coverage at the cap

#[test]
fn a_scaled_print_too_large_for_one_grid_axis_covers_the_whole_drawing() {
    // A 100 m rail printed at 1:1, top view, on A4 portrait with 10 mm
    // margins and no title block: 100 000 mm over a 190 mm drawing width is
    // 527 pages, vector. The old per-axis cap of 500 cropped both ends.
    let mut doc = Document::new();
    slab(&mut doc, 0.0, 0.0, 100.0, 0.1, 0.1);
    let p = PrintPdfParams {
        scaled: true,
        view: Some(StandardView::Top),
        ..params()
    };
    let r = hew_cli::print::print_pdf(&doc, &p, "rail")
        .unwrap_or_else(|e| panic!("a coverable print was refused: {e:?}"));
    assert_eq!((r.cols, r.rows, r.pages), (527, 1, 527));
}

// hew-cli's print.rs calls `layout_checked` and returns its error as
// `Refusal::api(e.name(), &e.to_string())`, rather than the tile-less grid
// the `layout` wrapper hands back for an over-ceiling print.
#[test]
fn a_scaled_print_beyond_the_page_ceiling_returns_the_typed_error() {
    // 10 m x 10 m at 1:1 on A4 is 53 x 37 = 1961 pages, past the 1000 limit.
    let mut doc = Document::new();
    slab(&mut doc, 0.0, 0.0, 10.0, 10.0, 0.1);
    let p = PrintPdfParams {
        scaled: true,
        view: Some(StandardView::Top),
        ..params()
    };
    let e = hew_cli::print::print_pdf(&doc, &p, "site").expect_err("must refuse, not crop");
    let text = format!("{e:?}");
    assert!(text.contains("print_too_many_pages"), "{text}");
    assert!(text.contains("1961") && text.contains("1000"), "{text}");
}

// ------------------------------------------------------ Scene visibility

/// A print through a Scene that hides a tag shows what activating the Scene
/// shows, including members inside a component definition.
#[test]
fn a_print_through_a_scene_hiding_a_member_tag_omits_that_member() {
    use kernel::{NodeId, SceneProps};
    let mut doc = cubes(&[]);
    let a = slab(&mut doc, 3.0, 0.0, 0.2, 0.2, 0.2);
    let b = slab(&mut doc, 6.0, 0.0, 0.2, 0.2, 0.2);
    doc.add_node_tag(NodeId::Object(a), vec!["T".to_string()])
        .unwrap();
    doc.make_component(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    doc.set_tag_hidden(vec!["T".to_string()], true);
    let sid = doc
        .add_scene(
            None,
            SceneProps {
                camera: false,
                hidden_nodes: true,
                hidden_tags: true,
                section: false,
                display: false,
            },
            None,
            None,
            None,
        )
        .unwrap();
    doc.set_tag_hidden(vec!["T".to_string()], false);

    let print = |d: &Document, scene: Option<u64>| {
        let p = PrintPdfParams { scene, ..params() };
        hew_cli::print::print_pdf(d, &p, "scene").unwrap().pdf
    };
    let mut applied = doc.clone();
    applied.apply_scene(sid).unwrap();
    let through = print(&doc, Some(sid));
    assert_eq!(
        through,
        print(&applied, None),
        "a Scene's print differs from printing after activating it"
    );
    assert_ne!(
        through,
        print(&doc, None),
        "the Scene's hidden member is still printed"
    );
}
