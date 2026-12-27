//! A picture with a readable header is placed only if something behind the
//! header can be shown (`check_contents`). What browsers show in part is
//! placed: only a picture that would be a blank face is refused.

use image_import::{ImageError, Placement, check_contents, import};

const SIDE: u32 = 16;

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8], bad_sum: bool) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let from = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = !0u32;
    for b in &out[from..] {
        crc ^= u32::from(*b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
        }
    }
    out.extend_from_slice(&(!crc ^ u32::from(bad_sum)).to_be_bytes());
}

/// A PNG of `SIDE` x `SIDE` RGB pixels around this picture data.
fn png(idat: Option<&[u8]>, bad_header_sum: bool, bad_data_sum: bool) -> Vec<u8> {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut header = [SIDE.to_be_bytes(), SIDE.to_be_bytes()].concat();
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut b, b"IHDR", &header, bad_header_sum);
    if let Some(data) = idat {
        chunk(&mut b, b"IDAT", data, bad_data_sum);
    }
    chunk(&mut b, b"IEND", &[], false);
    b
}

/// The rows of a picture, each behind `filter`, as an uncompressed zlib
/// stream (its checksum left at zero: decoders do not ask for it).
fn data(filter: u8) -> Vec<u8> {
    let rows: Vec<u8> = (0..SIDE)
        .flat_map(|y| {
            std::iter::once(filter).chain((0..SIDE * 3).map(move |x| (x * 7 + y * 13) as u8))
        })
        .collect();
    let len = rows.len() as u16;
    let mut z = vec![0x78, 0x01, 0x01];
    z.extend_from_slice(&len.to_le_bytes());
    z.extend_from_slice(&(!len).to_le_bytes());
    z.extend_from_slice(&rows);
    z.extend_from_slice(&[0, 0, 0, 0]);
    z
}

fn segment(marker: u8, body: &[u8]) -> Vec<u8> {
    let mut b = vec![0xff, marker];
    b.extend_from_slice(&((body.len() + 2) as u16).to_be_bytes());
    b.extend_from_slice(body);
    b
}

fn jpeg(parts: &[&[u8]]) -> Vec<u8> {
    [&[0xff, 0xd8][..], &parts.concat()].concat()
}

fn placed(bytes: &[u8]) -> bool {
    let checked = check_contents(bytes);
    let imported = import(bytes, None, "p", &Placement::ground(1.0));
    // What the app asks before the clicks is what the placement does.
    assert_eq!(checked.is_ok(), imported.is_ok());
    if let Err(e) = &checked {
        assert!(matches!(e, ImageError::Unreadable(_)), "{e}");
        assert_eq!(e.code(), "ImageUnreadable");
        assert!(
            e.to_string().starts_with("the picture can't be read ("),
            "{e}"
        );
    }
    checked.is_ok()
}

#[test]
fn a_png_is_placed_when_any_of_it_shows() {
    let good = data(0);
    let whole = png(Some(&good), false, false);
    assert!(placed(&whole));
    // Data whose own checksum is wrong, and a file cut short part way.
    assert!(placed(&png(Some(&good), false, true)));
    assert!(placed(&whole[..whole.len() / 2]));

    let blank: [(&str, Vec<u8>); 6] = [
        ("header alone", whole[..33].to_vec()),
        ("cut inside the first row", whole[..60].to_vec()),
        ("no picture data", png(None, false, false)),
        (
            "data that is not compressed",
            png(Some(&[1, 2, 3, 4]), false, false),
        ),
        ("rows no filter reads", png(Some(&data(9)), false, false)),
        ("damaged header", png(Some(&good), true, false)),
    ];
    for (what, bytes) in blank {
        assert!(!placed(&bytes), "{what}");
    }
}

/// A picture too wide for the decoder's memory limit is not judged damaged.
#[test]
fn a_very_wide_png_is_not_called_damaged() {
    let mut out = Vec::new();
    let w = 40_000_000;
    let mut encoder = png::Encoder::new(&mut out, w, 1);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&vec![0; w as usize * 4]).unwrap();
    writer.finish().unwrap();
    assert!(check_contents(&out).is_ok());
}

#[test]
fn a_jpeg_is_placed_when_it_has_picture_data() {
    let tables = segment(0xdb, &[0; 65]);
    let frame = segment(0xc0, &[8, 0, 16, 0, 16, 1, 1, 0x11, 0]);
    let scan = segment(0xda, &[1, 1, 0, 0, 63, 0]);
    let end: &[u8] = &[0xff, 0xd9];
    let shown: &[u8] = &[0x12, 0x34, 0x56];
    assert!(placed(&jpeg(&[&tables, &frame, &scan, shown, end])));
    // Cut short in the data, and bytes between segments that are no marker.
    assert!(placed(&jpeg(&[&tables, &frame, &scan, shown])));
    assert!(placed(&jpeg(&[
        &tables,
        &frame,
        &[0, 0, 0xff, 0],
        &scan,
        shown
    ])));

    let zeros = [0u8; 500];
    let blank: [(&str, Vec<u8>); 6] = [
        ("ends at the frame", jpeg(&[&tables, &frame])),
        ("no scan", jpeg(&[&tables, &frame, end])),
        ("zeros after the frame", jpeg(&[&tables, &frame, &zeros])),
        ("a scan with no data", jpeg(&[&tables, &frame, &scan])),
        (
            "a scan that ends at once",
            jpeg(&[&tables, &frame, &scan, end]),
        ),
        ("no quantization table", jpeg(&[&frame, &scan, shown, end])),
    ];
    for (what, bytes) in blank {
        assert!(!placed(&bytes), "{what}");
    }
}
