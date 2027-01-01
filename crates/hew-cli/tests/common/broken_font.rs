//! A Japanese font that passes the probe and fails the build
//! (docs/design/japanese-pdf-font.md D15): the fixture's face with one glyph
//! outside the probe broken.

fn be16(d: &[u8], o: usize) -> usize {
    u16::from_be_bytes([d[o], d[o + 1]]) as usize
}

fn be32(d: &[u8], o: usize) -> usize {
    u32::from_be_bytes(d[o..o + 4].try_into().unwrap()) as usize
}

fn table(d: &[u8], tag: &[u8]) -> usize {
    (0..be16(d, 4))
        .map(|i| 12 + 16 * i)
        .find(|&r| &d[r..r + 4] == tag)
        .map(|r| be32(d, r + 8))
        .expect("the table")
}

/// The glyph a BMP character maps to, from the font's format 4 subtable.
fn glyph_of(d: &[u8], ch: char) -> usize {
    let cmap = table(d, b"cmap");
    let sub = cmap + be32(d, cmap + 8);
    assert_eq!(be16(d, sub), 4, "format 4");
    let (segs, code) = (be16(d, sub + 6) / 2, ch as usize);
    for i in 0..segs {
        let end = sub + 14 + 2 * i;
        let start = end + 2 * segs + 2;
        let (delta, range) = (start + 2 * segs, start + 4 * segs);
        if code <= be16(d, end) && code >= be16(d, start) {
            let gid = match be16(d, range) {
                0 => code,
                r => be16(d, range + r + 2 * (code - be16(d, start))),
            };
            return (gid + be16(d, delta)) & 0xFFFF;
        }
    }
    panic!("{ch:?} is not mapped")
}

/// A CFF INDEX at `at`: each item's range, and where the INDEX ends.
fn cff_index(d: &[u8], at: usize) -> (Vec<std::ops::Range<usize>>, usize) {
    let count = be16(d, at);
    if count == 0 {
        return (Vec::new(), at + 2);
    }
    let size = usize::from(d[at + 2]);
    let offset = |i: usize| {
        d[at + 3 + size * i..at + 3 + size * (i + 1)]
            .iter()
            .fold(0usize, |n, &b| (n << 8) | usize::from(b))
    };
    let data = at + 3 + size * (count + 1) - 1;
    let items = (0..count)
        .map(|i| data + offset(i)..data + offset(i + 1))
        .collect();
    (items, data + offset(count))
}

/// The CharStrings offset (operator 17) of a Top DICT.
fn charstrings_offset(dict: &[u8]) -> usize {
    let (mut i, mut last) = (0, 0i64);
    while i < dict.len() {
        let b = i64::from(dict[i]);
        match dict[i] {
            17 => return usize::try_from(last).unwrap(),
            12 => i += 2,
            0..=21 => i += 1,
            28 => {
                last = i64::from(i16::from_be_bytes([dict[i + 1], dict[i + 2]]));
                i += 3;
            }
            29 => {
                last = i64::from(i32::from_be_bytes(dict[i + 1..i + 5].try_into().unwrap()));
                i += 5;
            }
            30 => {
                while dict[i] & 0x0F != 0x0F && dict[i] >> 4 != 0x0F {
                    i += 1;
                }
                i += 1;
            }
            32..=246 => {
                last = b - 139;
                i += 1;
            }
            247..=250 => {
                last = (b - 247) * 256 + i64::from(dict[i + 1]) + 108;
                i += 2;
            }
            _ => {
                last = -(b - 251) * 256 - i64::from(dict[i + 1]) - 108;
                i += 2;
            }
        }
    }
    panic!("no CharStrings")
}

/// `font` with the outline of `ch` broken: its charstring is filled with
/// `callsubr`, which has no operand to take.
pub fn break_glyph(font: &mut [u8], ch: char) {
    let gid = glyph_of(font, ch);
    let cff = table(font, b"CFF ");
    let (_, names_end) = cff_index(font, cff + usize::from(font[cff + 2]));
    let (tops, _) = cff_index(font, names_end);
    let strings = cff + charstrings_offset(&font[tops[0].clone()]);
    let range = cff_index(font, strings).0[gid].clone();
    font[range].fill(10);
}

/// Face `index` of a collection as a standalone font.
pub fn ttc_face(d: &[u8], index: usize) -> Vec<u8> {
    let dir = be32(d, 12 + 4 * index);
    let n = be16(d, dir + 4);
    let mut out = d[dir..dir + 12].to_vec();
    let mut tables = Vec::new();
    let mut at = 12 + n * 16;
    for i in 0..n {
        let r = dir + 12 + i * 16;
        let (off, len) = (be32(d, r + 8), be32(d, r + 12));
        out.extend_from_slice(&d[r..r + 8]);
        out.extend_from_slice(&(at as u32).to_be_bytes());
        out.extend_from_slice(&(len as u32).to_be_bytes());
        tables.extend_from_slice(&d[off..off + len]);
        tables.resize(tables.len().next_multiple_of(4), 0);
        at = 12 + n * 16 + tables.len();
    }
    out.extend(tables);
    out
}
