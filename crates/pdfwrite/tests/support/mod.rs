//! Shared test support for `pdfwrite` (work package F0 of
//! docs/design/pdf-fonts.md). Each integration test file that wants it says
//! `mod support;`. Nothing here is compiled into the library, and it needs
//! no crates beyond `pdfwrite`'s own `miniz_oxide`.
//!
//! - [`pdf`]: a small PDF reader (objects, streams, fonts, `/W`, ToUnicode).
//! - [`shape`]: loader for `fixtures/shape/*.tsv` (HarfBuzz oracle rows).
//! - [`oracle`]: finds Chromium, prints and screenshots, runs `pdftoppm`.
//! - [`raster`]: PNG and PPM decoding and the mean pixel error metric.
//! - [`sha256`]: a hash for the byte-pin test.
#![allow(dead_code)]

pub mod japanese;
pub mod oracle;
pub mod pdf;
pub mod raster;
pub mod render;
pub mod sha256;
pub mod shape;
