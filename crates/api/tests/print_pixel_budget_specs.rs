//! `clamp_dpi` on sheets the audit spec does not reach.

use api::print_layout as pl;

#[test]
fn a_sheet_too_large_at_150_dpi_goes_lower_and_small_sheets_keep_300() {
    for (w, h) in [
        (2000.0, 2000.0),
        (2000.0, 50.0),
        (50.0, 2000.0),
        (1200.0, 1200.0),
    ] {
        let paper = pl::Paper { w, h };
        let dpi = pl::clamp_dpi(300, &paper);
        let (pw, ph) = (pl::mm_to_px(w, dpi), pl::mm_to_px(h, dpi));
        assert!(
            u64::from(pw) * u64::from(ph) <= pl::MAX_PAGE_PIXELS,
            "{w}x{h} at {dpi}"
        );
        assert!(pw.max(ph) <= pl::MAX_PAGE_SIDE_PX, "{w}x{h} at {dpi}");
    }
    assert!(
        pl::clamp_dpi(
            300,
            &pl::Paper {
                w: 2000.0,
                h: 2000.0
            }
        ) < pl::MIN_DPI
    );
    for name in ["letter", "legal", "tabloid", "a5", "a4", "a3"] {
        assert_eq!(
            pl::clamp_dpi(300, &pl::Paper::named(name).unwrap()),
            300,
            "{name}"
        );
    }
}
