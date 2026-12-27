//! Fuzz (DEVELOPMENT.md rule 3): corrupted and generated PNG and JPEG
//! headers, with arbitrary placements, must never panic or hang. A recipe
//! `import` returns must be placed whole by `Document::ingest`, and the
//! document must save and reopen.

mod fuzz_support;

use fuzz_support::run_bounded;
use image_import::{Placement, import, picture_name, placed};
use kernel::{Point3, Vec3};
use proptest::prelude::*;

/// A PNG of this size: its first row's data behind the header, which is all
/// `import` decodes, or the header alone for a size no row is made for.
fn png(w: u32, h: u32) -> Vec<u8> {
    if !(1..=5000).contains(&w) || h == 0 {
        return png_header(w, h);
    }
    let encode = |h: u32, data: Option<&[u8]>| {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, w, h);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        match data {
            Some(d) => writer.write_chunk(png::chunk::IDAT, d).unwrap(),
            None => writer.write_image_data(&vec![9; w as usize * 4]).unwrap(),
        }
        drop(writer);
        out
    };
    let one_row = encode(1, None);
    let at = one_row.windows(4).position(|c| c == b"IDAT").unwrap();
    let len = u32::from_be_bytes(one_row[at - 4..at].try_into().unwrap()) as usize;
    encode(h, Some(&one_row[at + 4..at + 4 + len]))
}

fn png_header(w: u32, h: u32) -> Vec<u8> {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    b.extend_from_slice(&13u32.to_be_bytes());
    b.extend_from_slice(b"IHDR");
    b.extend_from_slice(&w.to_be_bytes());
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    b
}

fn segment(marker: u8, body: &[u8]) -> Vec<u8> {
    let mut b = vec![0xff, marker];
    b.extend_from_slice(&((body.len() + 2) as u16).to_be_bytes());
    b.extend_from_slice(body);
    b
}

/// An Exif block whose directory offset, entry count and entries are free.
fn exif(big: bool, ifd: u32, count: u16, entries: &[(u16, u16, u32, u16)]) -> Vec<u8> {
    let p16 = |v: u16| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let p32 = |v: u32| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let mut t = b"Exif\0\0".to_vec();
    t.extend_from_slice(if big { b"MM" } else { b"II" });
    t.extend_from_slice(&p16(42));
    t.extend_from_slice(&p32(ifd));
    t.extend_from_slice(&p16(count));
    for &(tag, ty, n, value) in entries {
        t.extend_from_slice(&p16(tag));
        t.extend_from_slice(&p16(ty));
        t.extend_from_slice(&p32(n));
        t.extend_from_slice(&p16(value));
        t.extend_from_slice(&[0, 0]);
    }
    t
}

fn jpeg_seed() -> Vec<u8> {
    let mut b = vec![0xff, 0xd8];
    b.extend(segment(0xe1, &exif(true, 8, 1, &[(0x0112, 3, 1, 6)])));
    b.extend(segment(0xdb, &[0, 0]));
    b.extend(segment(0xc0, &[8, 1, 0xe0, 2, 0x80, 3, 1, 0x22, 0]));
    b.extend(scan());
    b
}

/// A scan header and a few bytes of picture data.
fn scan() -> Vec<u8> {
    let mut b = segment(0xda, &[1, 1, 0, 0, 63, 0]);
    b.extend_from_slice(&[0x5a, 0x5a, 0xff, 0xd9]);
    b
}

fn jpeg() -> impl Strategy<Value = Vec<u8>> {
    let app1 = (
        any::<bool>(),
        prop_oneof![3 => Just(8u32), 1 => any::<u32>(), 1 => 0u32..64],
        any::<u16>(),
        prop::collection::vec(
            (
                prop_oneof![Just(0x0112u16), any::<u16>()],
                prop_oneof![Just(3u16), any::<u16>()],
                any::<u32>(),
                0u16..12,
            ),
            0..4,
        ),
    )
        .prop_map(|(big, ifd, count, e)| segment(0xe1, &exif(big, ifd, count, &e)));
    let frame = (
        prop::sample::select(vec![0xc0u8, 0xc2, 0xc4, 0xcf]),
        prop::collection::vec(any::<u8>(), 0..12),
    )
        .prop_map(|(m, body)| segment(m, &body));
    let other = (any::<u8>(), prop::collection::vec(any::<u8>(), 0..12))
        .prop_map(|(m, body)| segment(m, &body));
    let bare = prop::collection::vec(prop_oneof![Just(0xffu8), any::<u8>()], 0..6);
    let tail = prop_oneof![
        Just(Vec::new()),
        Just([segment(0xdb, &[0, 0]), scan()].concat())
    ];
    let parts = prop::collection::vec(
        prop_oneof![3 => app1, 3 => frame, 2 => other, 1 => bare],
        0..6,
    );
    (parts, tail).prop_map(|(parts, tail)| [vec![0xff, 0xd8], parts.concat(), tail].concat())
}

fn picture() -> impl Strategy<Value = Vec<u8>> {
    let side =
        || prop_oneof![4 => 1u32..5000, 1 => any::<u32>(), 1 => 0u32..3, 1 => Just(64_000_000u32)];
    prop_oneof![
        (side(), side()).prop_map(|(w, h)| png(w, h)),
        jpeg(),
        (
            any::<bool>(),
            prop::collection::vec((any::<usize>(), any::<u8>()), 1..16),
            prop::option::of(any::<usize>()),
        )
            .prop_map(|(use_png, muts, cut)| {
                let mut b = if use_png { png(640, 480) } else { jpeg_seed() };
                for (pos, val) in muts {
                    let i = pos % b.len();
                    b[i] = val;
                }
                if let Some(c) = cut {
                    b.truncate(c % (b.len() + 1));
                }
                b
            }),
    ]
}

fn number() -> impl Strategy<Value = f64> {
    prop_oneof![
        6 => -100.0f64..100.0,
        4 => prop::sample::select(vec![0.0, 1.0, -1.0]),
        2 => prop::sample::select(vec![
            1e-9, 1e-6, 1e-12, 1e-38, 1e6, 1e9, 1e12, 1e38, 1e300,
            f64::MAX, f64::INFINITY, f64::NEG_INFINITY, f64::NAN,
        ]),
    ]
}

fn placement() -> impl Strategy<Value = Placement> {
    let v3 = || prop::array::uniform3(number());
    (v3(), v3(), v3(), number(), any::<bool>()).prop_map(|(o, u, v, width, ground)| {
        if ground {
            Placement::ground(width)
        } else {
            Placement {
                origin: Point3::new(o[0], o[1], o[2]),
                u: Vec3::new(u[0], u[1], u[2]),
                v: Vec3::new(v[0], v[1], v[2]),
                width,
            }
        }
    })
}

fn drive(bytes: Vec<u8>, name: String, at: Placement) {
    let input = bytes.clone();
    let shown = format!("{at:?}");
    let ((), panics) = run_bounded("image", &input, move || {
        let Ok(out) = import(&bytes, None, &picture_name(&name), &at) else {
            return;
        };
        let mut doc = kernel::Document::new();
        let (report, _) = doc
            .ingest(out.scene, Vec::new())
            .expect("a checked picture ingests");
        assert!(
            placed(&report).is_some(),
            "not placed: {} skipped",
            report.skipped.len()
        );
        let _ = doc.undo();
        let _ = doc.redo();
        let saved = doc.save();
        kernel::Document::load(&saved).expect("the saved document reopens");
    });
    assert!(panics.is_empty(), "{panics:?} at {shown}");
}

proptest! {
    #[test]
    fn generated_pictures_never_panic(bytes in picture(), name in ".{0,12}", at in placement()) {
        drive(bytes, name, at);
    }
}
