//! Headless printing for `CliHost` (docs/design/printing.md §9b):
//! `hew.view.line_drawing` through `crates/hlr`, and `hew.print.pdf` through
//! `api::print_layout` + `hlr` (line art) / `softrender` (shaded) +
//! `pdfwrite`. Follows the app's print pipeline for the pages it makes: the
//! same layout numbers, the same furniture, the same stroke weights. It does
//! not make every page the app can: pages a plugin adds in the Print dialog
//! are left out, as is the dialog's "Drawing pages" choice. Dimensions and
//! leader texts are not drawn either; a warning names them.

use api::print_layout::{
    self as pl, Furniture, FurnitureContext, LayoutInput, Orientation, Paper, RectM,
};
use api::{PrintPdfParams, PrintPdfResult, PrintPdfWarning, Refusal};
use headless_render::{basis, eval_scene, hlr_error, hlr_section, projected_extent, resolve_view};
use kernel::{Annotation, Document, Point3};
use pdfwrite::sysfont::{
    Candidate, FaceEntry, Os, check_japanese_face, extract_ttc_face, has_wght_axis,
    japanese_candidates,
};
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Print stroke weights (mm) — the app's `LINE_ART_WEIGHTS_MM`.
const HARD_MM: f64 = 0.35;
const SOFT_MM: f64 = 0.18;
const HIDDEN_MM: f64 = 0.25;
const SECTION_MM: f64 = 0.5;
const PRINT_DPI: u32 = 300;

fn furniture_to_pdf(items: &[Furniture]) -> Vec<pdfwrite::Item> {
    items
        .iter()
        .map(|f| match f {
            Furniture::Line {
                x1,
                y1,
                x2,
                y2,
                width_mm,
                gray,
                dash,
            } => pdfwrite::Item::Path {
                segs: vec![[*x1, *y1, *x2, *y2]],
                width_mm: *width_mm,
                dash: dash.clone(),
                gray: *gray,
                clip: None,
            },
            Furniture::Text {
                x,
                y,
                size_mm,
                text,
                gray,
                bold,
                align,
                rotate_deg,
                builtin,
            } => pdfwrite::Item::Text {
                x: *x,
                y: *y,
                size_mm: *size_mm,
                bold: *bold,
                text: text.clone(),
                gray: *gray,
                align: match align {
                    pl::TextAlign::Left => pdfwrite::Align::Left,
                    pl::TextAlign::Center => pdfwrite::Align::Center,
                    pl::TextAlign::Right => pdfwrite::Align::Right,
                },
                rotate_deg: *rotate_deg,
                builtin: *builtin,
            },
            Furniture::Rect {
                x,
                y,
                w,
                h,
                stroke_mm,
                fill_gray,
                gray,
            } => pdfwrite::Item::Rect {
                rect: pdfwrite::Rect {
                    x: *x,
                    y: *y,
                    w: *w,
                    h: *h,
                },
                stroke_mm: *stroke_mm,
                fill_gray: *fill_gray,
                gray: *gray,
            },
        })
        .collect()
}

pub fn print_pdf(
    doc: &Document,
    params: &PrintPdfParams,
    document_name: &str,
) -> Result<PrintPdfResult, Refusal> {
    print_pdf_within(doc, params, document_name, hlr::DEFAULT_BUDGET)
}

/// [`print_pdf`] with the hidden-line pass's pair budget given.
fn print_pdf_within(
    doc: &Document,
    params: &PrintPdfParams,
    document_name: &str,
    budget: u64,
) -> Result<PrintPdfResult, Refusal> {
    // Geometry and member visibility come from the Scene (applied to a
    // clone only when it hides members); camera and section read `doc`.
    let eval = eval_scene(doc, params.scene)?;
    let (scene, hidden) = (eval.scene, eval.hidden);
    let sdoc: &Document = &eval.doc;
    let mut items = softrender::document_geometry_hiding(sdoc, &hidden);
    // Only a shaded page samples textures.
    if !params.line_art {
        softrender::attach_textures(sdoc, &mut items);
    }
    // Line art shows drawn lines too: solids hide them like any edge. The
    // shaded renderer draws surfaces only.
    let lines = if params.line_art {
        let mut lines = hlr::drawn::world_lines(sdoc);
        lines.extend(hlr::drawn::instance_lines(sdoc, &hidden.instances));
        let solids: Vec<hlr::Item> = items.iter().map(hlr_item).collect();
        hlr::drawn::without_drawn_edges(lines, &solids)
    } else {
        Vec::new()
    };
    if items.is_empty() && lines.is_empty() {
        return Err(Refusal::api(
            "nothing_to_render",
            "This document has no visible solids to print. Check that something is unhidden and un-tagged-away.",
        ));
    }
    let solids = (!items.is_empty()).then(|| softrender::document_bbox_hiding(sdoc, &hidden));
    let bbox = hlr::drawn::grow_bbox(solids, &lines)
        .unwrap_or_else(|| softrender::document_bbox_hiding(sdoc, &hidden));
    let view = resolve_view(doc, &params.camera, params.view, scene.as_ref(), bbox)?;
    let (right, upv) = basis(view.dir, view.up);
    let bbox_center = Point3::new(
        (bbox.0.x + bbox.1.x) / 2.0,
        (bbox.0.y + bbox.1.y) / 2.0,
        (bbox.0.z + bbox.1.z) / 2.0,
    );
    let (ext0, depth0) = projected_extent(bbox, bbox_center, view.dir, right, upv);
    // Re-centre so the extent is symmetric about the print camera centre.
    let cx = ext0.x + ext0.w / 2.0;
    let cy = ext0.y + ext0.h / 2.0;
    let cd = (depth0.0 + depth0.1) / 2.0;
    let center = bbox_center + right * cx + upv * cy + view.dir * cd;
    let extent = RectM {
        x: -ext0.w / 2.0,
        y: -ext0.h / 2.0,
        w: ext0.w,
        h: ext0.h,
    };
    let depth = (depth0.0 - cd, depth0.1 - cd);

    let paper = Paper {
        w: params.paper_w_mm,
        h: params.paper_h_mm,
    };
    let input = LayoutInput {
        scaled: params.scaled,
        paper,
        orientation: match params.landscape {
            None => Orientation::Auto,
            Some(false) => Orientation::Portrait,
            Some(true) => Orientation::Landscape,
        },
        margin_mm: params.margin_mm,
        title_block_mm: if params.title_block {
            pl::DEFAULT_TITLE_BLOCK_MM
        } else {
            0.0
        },
        overlap_mm: params.overlap_mm,
        dpi: PRINT_DPI,
        // Headless Standard mode has no viewport: frame the extent's aspect.
        viewport_aspect: extent.w / extent.h,
        ratio: params.ratio,
        extent,
        scale_bar_metric: if params.scale_bar {
            Some(params.metric)
        } else {
            None
        },
    };
    let layout = pl::layout_checked(&input).map_err(|e| Refusal::api(e.name(), &e.to_string()))?;
    let title = params
        .title
        .clone()
        .unwrap_or_else(|| document_name.to_string());
    let view_label = match params.view {
        Some(v) => format!("{v:?} view"),
        None => "Current view".to_string(),
    };
    let ctx = FurnitureContext {
        document_name: title.clone(),
        subtitle: if params.scaled {
            format!("{view_label} · Model")
        } else if view.perspective {
            "Perspective view".to_string()
        } else {
            "Parallel view".to_string()
        },
        scale_text: if params.scaled {
            Some(params.scale_label.clone())
        } else {
            None
        },
        date_text: String::new(),
        marks: params.marks,
        title_block: params.title_block,
        scale_bar: params.scale_bar,
    };

    let section = hlr_section(doc, scene.as_ref());
    let range = (depth.1 - depth.0).max(1e-3);
    let pad = (range * 0.1).max(0.05);
    let eye = center + view.dir * (depth.0 - pad);

    // A Standard perspective page shows what the camera's lens covers, as
    // the shaded page does: the view-plane window at the target, half height
    // `dist · tan(fov / 2)`, its width by the image's aspect.
    let lens_window: Option<hlr::Window> = match layout.tiles.first() {
        Some(tile) if params.line_art && !params.scaled && view.perspective => {
            let img = tile.image_rect_mm;
            let fov = kernel::CameraState::usable_fov(view.fov_deg);
            let half_h =
                (view.target - view.eye).length() * kernel::trig::tan(fov.to_radians() / 2.0);
            let half_w = half_h * img.w / img.h.max(1e-9);
            Some(([-half_w, -half_h], [half_w, half_h]))
        }
        _ => None,
    };

    // One drawing for every tile (Scaled), or the single Standard page. A
    // model too complex for vector line work prints as a bitmap, with a
    // warning, as the app's Print dialog does.
    let mut fallback: Option<PrintPdfWarning> = None;
    let drawing = if params.line_art {
        let hlr_items: Vec<hlr::Item> = items
            .iter()
            .map(hlr_item)
            .chain(lines.iter().map(hlr::drawn::DrawnLines::as_item))
            .collect();
        let camera = if params.scaled {
            hlr::Camera {
                eye,
                target: center,
                up: view.up,
                projection: hlr::Projection::Parallel,
            }
        } else {
            hlr::Camera {
                eye: view.eye,
                target: view.target,
                up: view.up,
                projection: if view.perspective {
                    hlr::Projection::Perspective
                } else {
                    hlr::Projection::Parallel
                },
            }
        };
        let opts = hlr::Options {
            section,
            include_hidden: params.include_hidden,
            include_soft: false,
            budget,
            bitmap_fallback: true,
        };
        match match lens_window {
            Some(w) => hlr::line_drawing_in_window(&hlr_items, &camera, &opts, w),
            None => hlr::line_drawing(&hlr_items, &camera, &opts),
        } {
            Ok(d) => Some(d),
            Err(hlr::HlrError::TooComplex { .. } | hlr::HlrError::TooManyTriangles { .. }) => {
                fallback = Some(line_art_as_bitmap(!lines.is_empty()));
                None
            }
            Err(e) => return Err(hlr_error(e)),
        }
    } else {
        None
    };
    // Only a shaded page samples textures; a print that asked for one has
    // them already.
    if fallback.is_some() {
        softrender::attach_textures(sdoc, &mut items);
    }
    let render_items: Vec<softrender::RenderItem> = items
        .iter()
        .map(softrender::DocumentItem::as_render_item)
        .collect();

    let mut blobs: Vec<Vec<u8>> = Vec::new();
    let mut pages: Vec<pdfwrite::PageSpec> = Vec::with_capacity(layout.tiles.len());
    for tile in &layout.tiles {
        let mut items_pdf: Vec<pdfwrite::Item> = Vec::new();
        let img = tile.image_rect_mm;
        let clip = pdfwrite::Rect {
            x: img.x,
            y: img.y,
            w: img.w,
            h: img.h,
        };
        match (&drawing, tile.model_rect) {
            (Some(d), Some(mr)) => {
                // Scaled vector: view-plane metres → page mm through the tile's model rect.
                let k = params.ratio * 1000.0;
                push_vector(&mut items_pdf, d, params.include_hidden, clip, |x, y| {
                    (img.x + (x - mr.x) * k, img.y + (mr.y + mr.h - y) * k)
                });
            }
            (Some(d), None) => {
                // Standard vector: fit the lens window (perspective) or the
                // drawing's bounds (parallel) into the image rect.
                if let Some((mn, mx)) = lens_window.or(d.bounds) {
                    let w = (mx[0] - mn[0]).max(1e-9);
                    let h = (mx[1] - mn[1]).max(1e-9);
                    let k = (img.w / w).min(img.h / h);
                    let ox = img.x + (img.w - w * k) / 2.0;
                    let oy = img.y + (img.h - h * k) / 2.0;
                    push_vector(&mut items_pdf, d, params.include_hidden, clip, |x, y| {
                        (ox + (x - mn[0]) * k, oy + (mx[1] - y) * k)
                    });
                }
            }
            (None, model_rect) => {
                // Shaded raster through softrender.
                let (w_px, h_px) = tile.image_px;
                let camera = match model_rect {
                    Some(mr) => {
                        let tile_center =
                            center + right * (mr.x + mr.w / 2.0) + upv * (mr.y + mr.h / 2.0);
                        softrender::Camera {
                            eye: tile_center + view.dir * (depth.0 - pad),
                            target: tile_center,
                            up: view.up,
                            projection: softrender::Projection::Parallel {
                                half_height: mr.h / 2.0,
                            },
                        }
                    }
                    None => {
                        if view.perspective {
                            softrender::Camera {
                                eye: view.eye,
                                target: view.target,
                                up: view.up,
                                projection: softrender::Projection::Perspective {
                                    fov_y_deg: kernel::CameraState::usable_fov(view.fov_deg),
                                },
                            }
                        } else {
                            softrender::Camera {
                                eye,
                                target: center,
                                up: view.up,
                                projection: softrender::Projection::Parallel {
                                    half_height: extent.h / 2.0 * 1.05,
                                },
                            }
                        }
                    }
                };
                let rendered = softrender::render_section(
                    &render_items,
                    &camera,
                    w_px.max(1),
                    h_px.max(1),
                    softrender::BACKGROUND_RGBA,
                    section.map(|s| (s.origin, s.normal)),
                    None,
                )
                .map_err(|e| Refusal::api("too_many_objects", &e.to_string()))?;
                // Paper is white: softrender's own background tint becomes white.
                // Held compressed: a 300 dpi A4 tile is ~26 MB raw.
                blobs.push(paper_rgb_flate(&rendered.rgba));
                items_pdf.push(pdfwrite::Item::RgbFlate {
                    data: blobs.len() - 1,
                    w: rendered.width,
                    h: rendered.height,
                    rect: clip,
                });
            }
        }
        items_pdf.extend(furniture_to_pdf(&pl::page_furniture(&layout, tile, &ctx)));
        pages.push(pdfwrite::PageSpec {
            w_mm: layout.page.paper_w,
            h_mm: layout.page.paper_h,
            items: items_pdf,
        });
    }
    let (fonts, mut warnings) = plan_fonts(&title, &pages, &mut blobs, &mut installed_japanese);
    // Line art is vector, so only a shaded page is coarser for a lower dpi.
    if drawing.is_none() && layout.dpi < PRINT_DPI {
        warnings.push(PrintPdfWarning {
            code: "pdf_dpi_reduced".to_string(),
            strings: vec![format!("{} dpi", layout.dpi)],
        });
    }
    // Line art draws no textures, and attached none.
    if let Some(item) = items.first()
        && !item.textures.undecodable.is_empty()
    {
        warnings.push(PrintPdfWarning {
            code: "pdf_textures_not_drawn".to_string(),
            strings: item.textures.undecodable.clone(),
        });
    }
    warnings.extend(fallback);
    warnings.extend(annotations_not_drawn(sdoc));
    let mut spec = pdfwrite::PdfSpec {
        title,
        pages,
        fonts,
    };
    let pdf = build_pdf(&mut spec, &blobs, &mut warnings)
        .map_err(|e| Refusal::api("save_failed", &e.to_string()))?;
    Ok(PrintPdfResult {
        pdf,
        pages: layout.tiles.len(),
        cols: layout.cols,
        rows: layout.rows,
        warnings,
    })
}

fn hlr_item(it: &softrender::DocumentItem) -> hlr::Item<'_> {
    hlr::Item {
        mesh: &it.mesh,
        pose: it.pose,
        sid: it.sid,
    }
}

/// The warning on a line-art print whose pages are a bitmap instead. The
/// bitmap shows surfaces only, so `lines` says whether drawn lines are
/// missing from it.
fn line_art_as_bitmap(lines: bool) -> PrintPdfWarning {
    let mut strings = vec!["the model is too complex for vector line work".to_string()];
    if lines {
        strings.push("the bitmap leaves out the drawn lines".to_string());
    }
    PrintPdfWarning {
        code: "pdf_line_art_bitmap".to_string(),
        strings,
    }
}

/// Dimensions and leader texts are not drawn here (the app's Save PDF draws
/// them): when the document shows any, the warning that names them.
fn annotations_not_drawn(doc: &Document) -> Option<PrintPdfWarning> {
    let (mut dimensions, mut texts) = (0usize, Vec::new());
    for id in doc.shown_annotation_ids() {
        match doc.annotation(id) {
            Some(Annotation::LinearDimension { .. } | Annotation::RadialDimension { .. }) => {
                dimensions += 1;
            }
            Some(Annotation::LeaderText { text, .. }) => texts.push(text.clone()),
            None => {}
        }
    }
    let mut strings = Vec::new();
    if dimensions > 0 {
        let s = if dimensions == 1 { "" } else { "s" };
        strings.push(format!("{dimensions} dimension{s}"));
    }
    strings.extend(texts.iter().map(|t| format!("leader text {t:?}")));
    (!strings.is_empty()).then(|| PrintPdfWarning {
        code: "pdf_annotations_not_drawn".to_string(),
        strings,
    })
}

/// The four Noto files (docs/design/pdf-fonts.md decision 23), embedded by a
/// path into the app's asset folder. `pdfwrite` carries no fonts of its own.
const SANS_REGULAR: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../app/src/assets/pdf-fonts/noto-sans/NotoSans-Regular.ttf"
));
const SANS_BOLD: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../app/src/assets/pdf-fonts/noto-sans/NotoSans-Bold.ttf"
));
const ARABIC_REGULAR: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../app/src/assets/pdf-fonts/noto-sans-arabic/NotoSansArabic-Regular.ttf"
));
const ARABIC_BOLD: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../app/src/assets/pdf-fonts/noto-sans-arabic/NotoSansArabic-Bold.ttf"
));

fn font_file(face: pdfwrite::Face, bold: bool) -> &'static [u8] {
    match (face, bold) {
        (pdfwrite::Face::Sans, false) => SANS_REGULAR,
        (pdfwrite::Face::Sans, true) => SANS_BOLD,
        (pdfwrite::Face::Arabic, false) => ARABIC_REGULAR,
        (pdfwrite::Face::Arabic, true) => ARABIC_BOLD,
        // Never bundled: `plan_fonts` takes it from the installed font.
        (pdfwrite::Face::Japanese, _) => &[],
    }
}

/// The installed Japanese font chosen for one print
/// (docs/design/japanese-pdf-font.md D11): a standalone face per weight, or
/// `bold: None` when the regular bytes serve both.
#[derive(Clone)]
struct JapaneseFiles {
    regular: Vec<u8>,
    bold: Option<Vec<u8>>,
}

/// One installed face, as `fontdb` reports it.
struct InstalledFace {
    path: PathBuf,
    index: u32,
    families: Vec<String>,
    weight: u16,
    italic: bool,
}

/// The installed Japanese font, if one passes the native check (D10). When
/// `HEW_PDF_FONT_DIR` is set, only that directory is searched (D16). The
/// desktop app does the same in `shells/tauri/src-tauri/src/fonts.rs`.
///
/// The first answer, "none" included, is kept for the life of the process,
/// so a long-lived server scans once.
fn installed_japanese() -> Option<JapaneseFiles> {
    static ANSWER: OnceLock<Option<JapaneseFiles>> = OnceLock::new();
    ANSWER.get_or_init(find_japanese).clone()
}

fn find_japanese() -> Option<JapaneseFiles> {
    let font_dir = std::env::var_os("HEW_PDF_FONT_DIR").map(PathBuf::from);
    // The font libraries may panic on a damaged font.
    let faces = catch_unwind(|| installed_faces(font_dir.as_deref())).ok()?;
    pick_japanese(&faces)
}

fn installed_faces(font_dir: Option<&Path>) -> Vec<InstalledFace> {
    let mut db = fontdb::Database::new();
    match font_dir {
        Some(dir) => db.load_fonts_dir(dir),
        None => db.load_system_fonts(),
    }
    db.faces()
        .filter_map(|face| {
            let path = match &face.source {
                fontdb::Source::File(p) | fontdb::Source::SharedFile(p, _) => p.clone(),
                fontdb::Source::Binary(_) => return None,
            };
            Some(InstalledFace {
                path,
                index: face.index,
                families: face.families.iter().map(|(name, _)| name.clone()).collect(),
                weight: face.weight.0,
                italic: face.style != fontdb::Style::Normal,
            })
        })
        .collect()
}

/// The first candidate that passes, in this system's order (D11). A panic
/// costs that candidate only.
fn pick_japanese(faces: &[InstalledFace]) -> Option<JapaneseFiles> {
    let os = if cfg!(target_os = "macos") {
        Os::Mac
    } else if cfg!(windows) {
        Os::Windows
    } else {
        Os::Linux
    };
    let entries: Vec<FaceEntry> = faces
        .iter()
        .enumerate()
        .map(|(id, face)| FaceEntry {
            id,
            families: face.families.clone(),
            weight: face.weight,
            italic: face.italic,
        })
        .collect();
    japanese_candidates(os, &entries)
        .iter()
        .find_map(|candidate| catch_unwind(|| read_candidate(faces, candidate)).ok()?.ok())
}

/// Reads one candidate and checks it. A regular file with a `wght` axis
/// serves both weights (D11).
fn read_candidate(faces: &[InstalledFace], candidate: &Candidate) -> Result<JapaneseFiles, String> {
    let regular = face_bytes(&faces[candidate.regular])?;
    let bold = candidate
        .bold
        .filter(|_| !has_wght_axis(&regular))
        .map(|id| face_bytes(&faces[id]))
        .transpose()?;
    check_japanese_face(&regular, bold.as_deref())?;
    Ok(JapaneseFiles { regular, bold })
}

/// The bytes of one face, split out of its collection if it is in one.
fn face_bytes(face: &InstalledFace) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(&face.path).map_err(|e| e.to_string())?;
    if bytes.starts_with(b"ttcf") {
        extract_ttc_face(&bytes, face.index)
    } else {
        Ok(bytes)
    }
}

/// Decision 24, the headless order of work: plan with no fonts. When no
/// string needs a font and none is uncovered, the document is built as it
/// always was (no fonts, byte for byte). Otherwise pass `sans` in the
/// weights the text items use plus every planned face, plan again, and
/// report the second plan's uncovered strings as warnings (decision 25).
/// `japanese` is asked for the installed font only when the first plan lists
/// the Japanese face (docs/design/japanese-pdf-font.md D15); with none, that
/// face gets no `FontRef`. The font files are appended to `blobs`, which the
/// returned `FontRef`s index.
fn plan_fonts(
    title: &str,
    pages: &[pdfwrite::PageSpec],
    blobs: &mut Vec<Vec<u8>>,
    japanese: &mut dyn FnMut() -> Option<JapaneseFiles>,
) -> (Vec<pdfwrite::FontRef>, Vec<PrintPdfWarning>) {
    let mut spec = pdfwrite::PdfSpec {
        title: title.to_string(),
        pages: pages.to_vec(),
        fonts: Vec::new(),
    };
    let first = {
        let refs: Vec<&[u8]> = blobs.iter().map(|b| b.as_slice()).collect();
        pdfwrite::plan(&spec, &refs)
    };
    if first.faces.is_empty() && first.uncovered.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut needs: BTreeSet<(pdfwrite::Face, bool)> =
        first.faces.iter().map(|n| (n.face, n.bold)).collect();
    for item in pages.iter().flat_map(|p| &p.items) {
        if let pdfwrite::Item::Text {
            bold,
            builtin: false,
            ..
        } = item
        {
            needs.insert((pdfwrite::Face::Sans, *bold));
        }
    }
    let files = if needs
        .iter()
        .any(|(face, _)| *face == pdfwrite::Face::Japanese)
    {
        japanese()
    } else {
        None
    };
    // One blob per distinct Japanese file: a bold weight without a file of
    // its own shares the regular one.
    let japanese_blobs = files.map(|f| {
        blobs.push(f.regular);
        let regular = blobs.len() - 1;
        let bold = f.bold.map_or(regular, |b| {
            blobs.push(b);
            blobs.len() - 1
        });
        (regular, bold)
    });
    let mut fonts: Vec<pdfwrite::FontRef> = Vec::new();
    for (face, bold) in needs {
        let blob = if face == pdfwrite::Face::Japanese {
            let Some((regular, heavy)) = japanese_blobs else {
                continue;
            };
            if bold { heavy } else { regular }
        } else {
            blobs.push(font_file(face, bold).to_vec());
            blobs.len() - 1
        };
        fonts.push(pdfwrite::FontRef { face, bold, blob });
    }
    spec.fonts = fonts.clone();
    let refs: Vec<&[u8]> = blobs.iter().map(|b| b.as_slice()).collect();
    let warnings = text_not_drawn(&spec, &refs).into_iter().collect();
    (fonts, warnings)
}

/// The warning naming the strings `spec`'s fonts cannot draw, if any.
fn text_not_drawn(spec: &pdfwrite::PdfSpec, blobs: &[&[u8]]) -> Option<PrintPdfWarning> {
    let mut strings: Vec<String> = Vec::new();
    for u in pdfwrite::plan(spec, blobs).uncovered {
        if !strings.contains(&u.text) {
            strings.push(u.text);
        }
    }
    (!strings.is_empty()).then(|| PrintPdfWarning {
        code: "pdf_text_not_drawn".to_string(),
        strings,
    })
}

/// Builds the PDF. A failed Japanese font costs only the Japanese text (D15):
/// when a build with one errs or panics, the PDF is built again without it,
/// and `warnings` names the strings that are then boxes.
fn build_pdf(
    spec: &mut pdfwrite::PdfSpec,
    blobs: &[Vec<u8>],
    warnings: &mut Vec<PrintPdfWarning>,
) -> Result<Vec<u8>, pdfwrite::PdfError> {
    let refs: Vec<&[u8]> = blobs.iter().map(|b| b.as_slice()).collect();
    let japanese = |f: &pdfwrite::FontRef| f.face == pdfwrite::Face::Japanese;
    if spec.fonts.iter().any(japanese) {
        if let Ok(Ok(pdf)) = catch_unwind(AssertUnwindSafe(|| pdfwrite::build(spec, &refs))) {
            return Ok(pdf);
        }
        spec.fonts.retain(|f| !japanese(f));
        // The new list replaces the first plan's, in the same first place.
        warnings.retain(|w| w.code != "pdf_text_not_drawn");
        if let Some(warning) = text_not_drawn(spec, &refs) {
            warnings.insert(0, warning);
        }
    }
    pdfwrite::build(spec, &refs)
}

/// A rendered tile as paper RGB (softrender's background tint becomes
/// white), Flate-compressed for `pdfwrite::Item::RgbFlate`.
fn paper_rgb_flate(rgba: &[u8]) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(rgba.len() / 4 * 3);
    for px in rgba.as_chunks::<4>().0 {
        if px[..4] == softrender::BACKGROUND_RGBA {
            rgb.extend_from_slice(&[255, 255, 255]);
        } else {
            rgb.extend_from_slice(&px[..3]);
        }
    }
    pdfwrite::compress_rgb(&rgb)
}

fn push_vector(
    out: &mut Vec<pdfwrite::Item>,
    d: &hlr::LineDrawing,
    include_hidden: bool,
    clip: pdfwrite::Rect,
    to_mm: impl Fn(f64, f64) -> (f64, f64),
) {
    let mut by_kind: BTreeMap<u8, Vec<[f64; 4]>> = BTreeMap::new();
    for s in &d.segs {
        let k = match s.kind {
            hlr::Kind::Hidden if !include_hidden => continue,
            hlr::Kind::Hidden => 4,
            hlr::Kind::Soft => 2,
            hlr::Kind::Hard => 0,
            hlr::Kind::Silhouette => 1,
            hlr::Kind::Section => 3,
        };
        let a = to_mm(s.a[0], s.a[1]);
        let b = to_mm(s.b[0], s.b[1]);
        // Cheap cull: keep segments touching the clip rect (with a hair).
        let (minx, maxx) = (a.0.min(b.0), a.0.max(b.0));
        let (miny, maxy) = (a.1.min(b.1), a.1.max(b.1));
        if maxx < clip.x - 1.0
            || minx > clip.x + clip.w + 1.0
            || maxy < clip.y - 1.0
            || miny > clip.y + clip.h + 1.0
        {
            continue;
        }
        by_kind.entry(k).or_default().push([a.0, a.1, b.0, b.1]);
    }
    for (k, width, dash) in [
        (4u8, HIDDEN_MM, Some(vec![1.5, 1.0])),
        (2, SOFT_MM, None),
        (0, HARD_MM, None),
        (1, HARD_MM, None),
        (3, SECTION_MM, None),
    ] {
        if let Some(segs) = by_kind.remove(&k) {
            out.push(pdfwrite::Item::Path {
                segs,
                width_mm: width,
                dash,
                gray: 0.0,
                clip: Some(clip),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JAPANESE_TTC: &[u8] =
        include_bytes!("../../pdfwrite/tests/fixtures/japanese/noto-sans-jp-cff.ttc");

    fn page_of(texts: &[&str]) -> Vec<pdfwrite::PageSpec> {
        let furniture: Vec<Furniture> = texts
            .iter()
            .map(|t| Furniture::Text {
                x: 10.0,
                y: 10.0,
                size_mm: 4.0,
                text: t.to_string(),
                gray: 0.0,
                bold: false,
                align: pl::TextAlign::Left,
                rotate_deg: 0.0,
                builtin: false,
            })
            .collect();
        vec![pdfwrite::PageSpec {
            w_mm: 210.0,
            h_mm: 297.0,
            items: furniture_to_pdf(&furniture),
        }]
    }

    /// The installed fonts are searched only when the first plan lists the
    /// Japanese face (docs/design/japanese-pdf-font.md D15).
    #[test]
    fn text_with_no_japanese_never_looks_for_a_japanese_font() {
        for texts in [
            &["Table Leg"][..],
            &["\u{062a}\u{062d}\u{0642}\u{0642}", "\u{0416}"],
        ] {
            let mut blobs = Vec::new();
            plan_fonts("t", &page_of(texts), &mut blobs, &mut || {
                panic!("looked for a Japanese font")
            });
        }
    }

    #[test]
    fn japanese_text_looks_once_and_passes_the_font_to_the_writer() {
        let mut looked = 0;
        let mut blobs = Vec::new();
        let pages = page_of(&["\u{65e5}\u{672c}", "\u{8a9e}"]);
        let (fonts, warnings) = plan_fonts("t", &pages, &mut blobs, &mut || {
            looked += 1;
            Some(JapaneseFiles {
                regular: pdfwrite::sysfont::extract_ttc_face(JAPANESE_TTC, 0).unwrap(),
                bold: None,
            })
        });
        assert_eq!(looked, 1);
        assert_eq!(warnings, Vec::new());
        assert!(
            fonts.iter().any(|f| f.face == pdfwrite::Face::Japanese),
            "{fonts:?}"
        );
    }

    /// A box and a drawn line beside it.
    fn box_and_line() -> Document {
        let ground = kernel::Plane::from_polygon(&[
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ])
        .unwrap();
        let mut doc = Document::new();
        let s = doc.add_sketch(ground);
        let c =
            [[0.0, 0.0], [0.5, 0.0], [0.5, 0.3], [0.0, 0.3]].map(|[x, y]| Point3::new(x, y, 0.0));
        for k in 0..4 {
            doc.sketch_mut(s)
                .unwrap()
                .add_segment(c[k], c[(k + 1) % 4])
                .unwrap();
        }
        let region = doc.extrudable_regions(s).unwrap()[0];
        doc.extrude_region(s, region, 0.2).unwrap();
        let line = doc.add_sketch(ground);
        doc.sketch_mut(line)
            .unwrap()
            .add_segment(Point3::new(0.8, 0.1, 0.0), Point3::new(0.9, 0.4, 0.0))
            .unwrap();
        doc
    }

    /// Line art over the hidden-line budget prints as a bitmap with a
    /// warning, scaled or not, and within it stays vector with none.
    #[test]
    fn line_art_too_complex_for_vectors_prints_as_a_bitmap_and_says_so() {
        let doc = box_and_line();
        for scaled in [false, true] {
            let params = PrintPdfParams {
                paper_w_mm: 210.0,
                paper_h_mm: 297.0,
                landscape: Some(false),
                margin_mm: 10.0,
                scaled,
                ratio: 0.1,
                scale_label: "1:10".to_string(),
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
            };
            let images = |r: &PrintPdfResult| {
                let key = b"/Subtype /Image";
                r.pdf.windows(key.len()).filter(|w| w == key).count()
            };
            let vector = print_pdf_within(&doc, &params, "t", hlr::DEFAULT_BUDGET).unwrap();
            assert_eq!((images(&vector), vector.warnings), (0, Vec::new()));
            let bitmap = print_pdf_within(&doc, &params, "t", 1).unwrap();
            assert_eq!(images(&bitmap), bitmap.pages, "scaled {scaled}");
            assert_eq!(bitmap.warnings, vec![line_art_as_bitmap(true)]);
        }
    }

    /// A shaded tile is held as its Flate stream, not as raw pixels: a
    /// mostly white A4 tile at 300 dpi compresses to a few KB, and the
    /// stream decodes to the same paper-white RGB the raw path produced.
    #[test]
    fn a_shaded_tile_is_retained_compressed_and_decodes_to_the_same_pixels() {
        let (w, h) = (2480usize, 3508usize);
        let mut rgba = Vec::with_capacity(w * h * 4);
        for i in 0..w * h {
            let ink = i % w < 40 && i / w < 40;
            if ink {
                rgba.extend_from_slice(&[10, 120, 200, 255]);
            } else {
                rgba.extend_from_slice(&softrender::BACKGROUND_RGBA);
            }
        }
        let blob = paper_rgb_flate(&rgba);
        let raw = w * h * 3;
        assert!(blob.len() < raw / 100, "{} of {raw}", blob.len());
        let rgb = miniz_oxide::inflate::decompress_to_vec_zlib(&blob).unwrap();
        assert_eq!(rgb.len(), raw);
        for (i, px) in rgb.as_chunks::<3>().0.iter().enumerate() {
            let ink = i % w < 40 && i / w < 40;
            let want: [u8; 3] = if ink { [10, 120, 200] } else { [255, 255, 255] };
            assert_eq!(*px, want, "pixel {i}");
        }
    }
}
