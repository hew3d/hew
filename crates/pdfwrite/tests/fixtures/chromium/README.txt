sample.pdf was printed by headless Chromium (Skia/PDF) from sample.html (with @FONTS@ replaced by the pdf-fonts directory) of
200 mm x 20 mm with Noto Sans Regular and Noto Sans Arabic Regular as web
fonts, direction ltr, 24px text:

  AVATAR To Wa fi ffi 12:30 Müller <span arabic>قائمة القطع</span>

It lets the reader in tests/support/pdf.rs be proven without Chromium.
tests/pdf_fonts_support.rs also prints the same page live when Chromium is
installed. Note for the font design: Chromium's ToUnicode maps the fi and
ffi ligature glyphs to the presentation forms U+FB01 and U+FB03, not to the
letters "fi" and "ffi".
