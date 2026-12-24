//! The headless print layout keeps each page within the pixel budget the
//! app's `clampDpi` applies (24 Mpx per page, stepping the dpi down to 150).

use api::print_layout as pl;

// PDF-3
#[test]
fn a_large_sheet_steps_the_dpi_down_to_stay_within_the_page_pixel_budget() {
    let input = pl::LayoutInput {
        scaled: false,
        paper: pl::Paper { w: 600.0, h: 900.0 },
        orientation: pl::Orientation::Portrait,
        margin_mm: 10.0,
        title_block_mm: 0.0,
        overlap_mm: 0.0,
        dpi: 300,
        viewport_aspect: 2.0 / 3.0,
        ratio: 1.0,
        extent: pl::RectM {
            x: 0.0,
            y: 0.0,
            w: 0.4,
            h: 0.6,
        },
        scale_bar_metric: None,
    };
    let layout = pl::layout_checked(&input).unwrap();
    let (w, h) = layout.tiles[0].image_px;
    let pixels = u64::from(w) * u64::from(h);
    assert!(
        pixels <= 24_000_000,
        "page image is {w}x{h} = {pixels} px at {} dpi; the budget is 24000000",
        layout.dpi
    );
}
