//! Just enough image decoding to compare a Chromium screenshot (PNG) with a
//! `pdftoppm` raster (PPM/PGM), and the error metric the render check uses.

/// An 8-bit luma image, row-major, top row first.
#[derive(Debug, Clone)]
pub struct Gray {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

fn luma(r: u8, g: u8, b: u8) -> u8 {
    // Rec. 601, integer.
    ((299 * r as u32 + 587 * g as u32 + 114 * b as u32 + 500) / 1000) as u8
}

/// Decode a non-interlaced 8-bit gray, gray+alpha, RGB or RGBA PNG to luma.
/// Alpha is composited over white.
pub fn decode_png(bytes: &[u8]) -> Result<Gray, String> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("not a PNG".into());
    }
    let (mut w, mut h, mut ct) = (0usize, 0usize, 0u8);
    let mut idat = Vec::new();
    let mut i = 8;
    while i + 8 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[i..i + 4].try_into().unwrap()) as usize;
        let kind = &bytes[i + 4..i + 8];
        let data = &bytes[i + 8..i + 8 + len];
        match kind {
            b"IHDR" => {
                w = u32::from_be_bytes(data[0..4].try_into().unwrap()) as usize;
                h = u32::from_be_bytes(data[4..8].try_into().unwrap()) as usize;
                if data[8] != 8 || data[12] != 0 {
                    return Err("only 8-bit non-interlaced PNG".into());
                }
                ct = data[9];
            }
            b"IDAT" => idat.extend_from_slice(data),
            _ => {}
        }
        i += 12 + len;
    }
    let ch = match ct {
        0 => 1,
        4 => 2,
        2 => 3,
        6 => 4,
        o => return Err(format!("PNG color type {o} not supported")),
    };
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&idat).map_err(|e| format!("{e:?}"))?;
    let stride = w * ch;
    if raw.len() != (stride + 1) * h {
        return Err("PNG size mismatch".into());
    }
    let mut cur = vec![0u8; stride];
    let mut prev = vec![0u8; stride];
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        let f = raw[y * (stride + 1)];
        let line = &raw[y * (stride + 1) + 1..(y + 1) * (stride + 1)];
        for x in 0..stride {
            let a = if x >= ch { cur[x - ch] as i32 } else { 0 };
            let b = prev[x] as i32;
            let c = if x >= ch { prev[x - ch] as i32 } else { 0 };
            let v = line[x] as i32;
            cur[x] = match f {
                0 => v,
                1 => v + a,
                2 => v + b,
                3 => v + (a + b) / 2,
                4 => {
                    let p = a + b - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                    v + if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                _ => return Err("bad PNG filter".into()),
            } as u8;
        }
        for x in 0..w {
            let q = &cur[x * ch..x * ch + ch];
            let over_white =
                |v: u8, a: u8| ((v as u32 * a as u32 + 255 * (255 - a as u32) + 127) / 255) as u8;
            px.push(match ch {
                1 => q[0],
                2 => over_white(q[0], q[1]),
                3 => luma(q[0], q[1], q[2]),
                _ => luma(
                    over_white(q[0], q[3]),
                    over_white(q[1], q[3]),
                    over_white(q[2], q[3]),
                ),
            });
        }
        std::mem::swap(&mut cur, &mut prev);
    }
    Ok(Gray { w, h, px })
}

/// Decode a binary PPM (P6) or PGM (P5), 8-bit, to luma.
pub fn decode_pnm(bytes: &[u8]) -> Result<Gray, String> {
    let mut i = 2;
    let kind = &bytes[..2];
    let mut nums = [0usize; 3];
    for n in nums.iter_mut() {
        while bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if bytes[i] == b'#' {
            while bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let s = i;
        while bytes[i].is_ascii_digit() {
            i += 1;
        }
        *n = std::str::from_utf8(&bytes[s..i])
            .unwrap()
            .parse()
            .map_err(|_| "pnm header")?;
    }
    i += 1; // one whitespace byte after maxval
    let [w, h, maxv] = nums;
    if maxv != 255 {
        return Err("pnm maxval".into());
    }
    let data = &bytes[i..];
    let px = match kind {
        b"P6" => data
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| luma(c[0], c[1], c[2]))
            .collect(),
        b"P5" => data.to_vec(),
        _ => return Err("not P5/P6".into()),
    };
    Ok(Gray { w, h, px })
}

/// Mean absolute luma difference per pixel, on a 0..255 scale. The two
/// images must have the same size. This is the number F6's threshold is
/// expressed in.
pub fn mean_abs_error(a: &Gray, b: &Gray) -> Result<f64, String> {
    if (a.w, a.h) != (b.w, b.h) {
        return Err(format!("size mismatch {}x{} vs {}x{}", a.w, a.h, b.w, b.h));
    }
    let sum: u64 =
        a.px.iter()
            .zip(&b.px)
            .map(|(x, y)| (*x as i32 - *y as i32).unsigned_abs() as u64)
            .sum();
    Ok(sum as f64 / a.px.len() as f64)
}
