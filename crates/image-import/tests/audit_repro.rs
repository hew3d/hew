//! Failing tests for audit findings; each is ignored until its finding is
//! fixed. Run with `--ignored`.

use image_import::{Placement, import};
use kernel::Document;

/// The first bytes of a 1 x 1 PNG.
const PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0,
    1, 0, 0, 0, 1, 8, 6, 0, 0, 0,
];

/// A whole 1 x 1 PNG.
fn whole_png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[10, 20, 30, 255]).unwrap();
    writer.finish().unwrap();
    out
}

#[test]
fn a_finite_up_direction_near_f64_max_is_refused_or_leaves_a_document_that_reopens() {
    let at = Placement::from_parts(
        None,
        Some([0.0, -5.156928078746875, 1e6]),
        Some([0.0, f64::MAX, f64::MAX]),
        None,
    );
    let Ok(out) = import(&whole_png(), None, "picture", &at) else {
        return;
    };
    let mut doc = Document::new();
    doc.ingest(out.scene, Vec::new()).expect("ingests");
    Document::load(&doc.save()).expect("the saved document reopens");
}

/// A JPEG frame header for a 4 x 2 one-component picture.
const SOF: &[u8] = &[0xff, 0xc0, 0, 11, 8, 0, 2, 0, 4, 1, 1, 0x11, 0];

#[test]
fn a_png_with_a_damaged_body_is_not_placed_as_a_blank_face() {
    let mut png = PNG.to_vec();
    // The header's checksum, then picture data that is not compressed data.
    png.extend_from_slice(&[0, 0, 0, 0]);
    png.extend_from_slice(&[0, 0, 0, 4, b'I', b'D', b'A', b'T', 1, 2, 3, 4, 0, 0, 0, 0]);
    let out = import(&png, None, "picture", &Placement::ground(1.0));
    assert!(out.is_err(), "placed a picture that cannot be shown");
}

#[test]
fn a_jpeg_with_no_picture_data_is_not_placed_as_a_blank_face() {
    let mut jpeg = vec![0xff, 0xd8];
    jpeg.extend_from_slice(SOF);
    jpeg.extend_from_slice(&[0xff, 0xd9]);
    let out = import(&jpeg, None, "picture", &Placement::ground(1.0));
    assert!(out.is_err(), "placed a picture that cannot be shown");
}

#[test]
#[ignore = "audit2-import I7"]
fn a_jpeg_with_a_stray_byte_between_header_segments_is_read() {
    // Browsers and decoders skip to the next marker.
    let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0x00];
    jpeg.extend_from_slice(SOF);
    let info = image_import::read_info(&jpeg).expect("the size is read");
    assert_eq!((info.width, info.height), (4, 2));
}
