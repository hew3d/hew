//! Glyph outlines from `glyf` through `loca` (docs/design/pdf-fonts.md
//! decision 14), for marks drawn as filled paths.
//!
//! Every read is bounds-checked and nothing here panics on any input. A
//! glyph that cannot be read (bad offsets, a point-matched component,
//! composites nested past [`MAX_DEPTH`]) is [`Outline::Unreadable`] and the
//! caller falls back to a text glyph.
//!
//! The path is in font units: `m`, `l`, `c` and `h`, each quadratic segment
//! converted exactly to a cubic (control points at two thirds), numbers with
//! at most two decimals. The same glyph always gives the same bytes.

use std::fmt::Write as _;

use crate::fonts;

/// Deepest composite nesting followed (the top glyph is depth 0).
const MAX_DEPTH: u32 = 8;

/// Most points plus glyphs visited an outline may take, composites
/// included, so a hostile composite tree can blow up neither the output nor
/// the time spent.
const MAX_POINTS: usize = 1 << 16;

/// What a glyph's `glyf` entry gives.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Outline {
    /// No contours: an empty entry, or zero contours.
    Empty,
    /// Path operators, ending with `h` (no fill operator).
    Path(String),
    Unreadable,
}

#[derive(Clone, Copy, PartialEq)]
struct Pt {
    x: f64,
    y: f64,
}

impl Pt {
    fn mid(self, o: Pt) -> Pt {
        Pt {
            x: (self.x + o.x) / 2.0,
            y: (self.y + o.y) / 2.0,
        }
    }
    /// Two thirds of the way from `self` to `o`.
    fn two_thirds_to(self, o: Pt) -> Pt {
        Pt {
            x: self.x + (o.x - self.x) * 2.0 / 3.0,
            y: self.y + (o.y - self.y) * 2.0 / 3.0,
        }
    }
}

enum Seg {
    Move(Pt),
    Line(Pt),
    Cubic(Pt, Pt, Pt),
    Close,
}

/// An affine map `x' = a x + c y + e`, `y' = b x + d y + f`.
#[derive(Clone, Copy)]
struct Affine {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Affine {
    const IDENTITY: Affine = Affine {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };
    fn apply(&self, p: Pt) -> Pt {
        Pt {
            x: self.a * p.x + self.c * p.y + self.e,
            y: self.b * p.x + self.d * p.y + self.f,
        }
    }
    /// `self` after `inner`: a point goes through `inner` first.
    fn then(&self, inner: &Affine) -> Affine {
        Affine {
            a: self.a * inner.a + self.c * inner.b,
            b: self.b * inner.a + self.d * inner.b,
            c: self.a * inner.c + self.c * inner.d,
            d: self.b * inner.c + self.d * inner.d,
            e: self.a * inner.e + self.c * inner.f + self.e,
            f: self.b * inner.e + self.d * inner.f + self.f,
        }
    }
}

/// `glyf` and `loca` of one font, located once.
#[derive(Clone, Copy)]
pub(crate) struct Glyf<'a> {
    glyf: &'a [u8],
    loca: &'a [u8],
    long: bool,
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    let s = b.get(o..o.checked_add(2)?)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

fn i16_at(b: &[u8], o: usize) -> Option<i16> {
    u16_at(b, o).map(|v| v as i16)
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    let s = b.get(o..o.checked_add(4)?)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

/// A 2.14 fixed-point number.
fn f2dot14(b: &[u8], o: usize) -> Option<f64> {
    i16_at(b, o).map(|v| v as f64 / 16384.0)
}

impl<'a> Glyf<'a> {
    /// `None` when the font has no usable `head`, `loca` or `glyf`.
    pub(crate) fn new(font: &'a [u8]) -> Option<Self> {
        let head = fonts::table(font, b"head")?;
        let long = match i16_at(head, 50)? {
            0 => false,
            1 => true,
            _ => return None,
        };
        Some(Glyf {
            glyf: fonts::table(font, b"glyf")?,
            loca: fonts::table(font, b"loca")?,
            long,
        })
    }

    /// Glyph `gid`'s bytes in `glyf`; `None` when `loca` cannot place it.
    fn entry(&self, gid: u16) -> Option<&'a [u8]> {
        let i = gid as usize;
        let (a, b) = if self.long {
            (
                u32_at(self.loca, i * 4)? as usize,
                u32_at(self.loca, (i + 1) * 4)? as usize,
            )
        } else {
            (
                u16_at(self.loca, i * 2)? as usize * 2,
                u16_at(self.loca, (i + 1) * 2)? as usize * 2,
            )
        };
        if a > b {
            return None;
        }
        self.glyf.get(a..b)
    }

    /// The outline of glyph `gid`.
    pub(crate) fn outline(&self, gid: u16) -> Outline {
        let Some(entry) = self.entry(gid) else {
            return Outline::Unreadable;
        };
        if entry.is_empty() {
            return Outline::Empty;
        }
        if entry.len() < 10 {
            return Outline::Unreadable;
        }
        if i16_at(entry, 0) == Some(0) {
            return Outline::Empty;
        }
        let mut segs = Vec::new();
        let mut points = 0;
        if self
            .append(gid, &Affine::IDENTITY, 0, &mut segs, &mut points)
            .is_none()
        {
            return Outline::Unreadable;
        }
        if segs.is_empty() {
            return Outline::Empty;
        }
        Outline::Path(format_path(&segs))
    }

    /// Append glyph `gid`'s contours, mapped by `m`, to `out`.
    fn append(
        &self,
        gid: u16,
        m: &Affine,
        depth: u32,
        out: &mut Vec<Seg>,
        points: &mut usize,
    ) -> Option<()> {
        *points = points.checked_add(1).filter(|&p| p <= MAX_POINTS)?;
        let g = self.entry(gid)?;
        if g.is_empty() {
            return Some(());
        }
        let contours = i16_at(g, 0)?;
        if contours >= 0 {
            simple(g, contours as usize, m, out, points)
        } else {
            self.composite(g, m, depth, out, points)
        }
    }

    fn composite(
        &self,
        g: &[u8],
        m: &Affine,
        depth: u32,
        out: &mut Vec<Seg>,
        points: &mut usize,
    ) -> Option<()> {
        const WORDS: u16 = 0x0001;
        const XY_VALUES: u16 = 0x0002;
        const SCALE: u16 = 0x0008;
        const MORE: u16 = 0x0020;
        const XY_SCALE: u16 = 0x0040;
        const TWO_BY_TWO: u16 = 0x0080;
        const SCALED_OFFSET: u16 = 0x0800;
        const UNSCALED_OFFSET: u16 = 0x1000;
        if depth >= MAX_DEPTH {
            return None;
        }
        let mut o = 10;
        loop {
            let flags = u16_at(g, o)?;
            let child = u16_at(g, o + 2)?;
            o += 4;
            // Point-matched components are not followed.
            if flags & XY_VALUES == 0 {
                return None;
            }
            let (dx, dy) = if flags & WORDS != 0 {
                let v = (i16_at(g, o)? as f64, i16_at(g, o + 2)? as f64);
                o += 4;
                v
            } else {
                let s = g.get(o..o + 2)?;
                o += 2;
                (s[0] as i8 as f64, s[1] as i8 as f64)
            };
            let (a, b, c, d) = if flags & SCALE != 0 {
                let s = f2dot14(g, o)?;
                o += 2;
                (s, 0.0, 0.0, s)
            } else if flags & XY_SCALE != 0 {
                let v = (f2dot14(g, o)?, 0.0, 0.0, f2dot14(g, o + 2)?);
                o += 4;
                v
            } else if flags & TWO_BY_TWO != 0 {
                let v = (
                    f2dot14(g, o)?,
                    f2dot14(g, o + 2)?,
                    f2dot14(g, o + 4)?,
                    f2dot14(g, o + 6)?,
                );
                o += 8;
                v
            } else {
                (1.0, 0.0, 0.0, 1.0)
            };
            // The offset is in the parent's space unless the component
            // asks for it to be scaled too.
            let (e, f) = if flags & SCALED_OFFSET != 0 && flags & UNSCALED_OFFSET == 0 {
                (a * dx + c * dy, b * dx + d * dy)
            } else {
                (dx, dy)
            };
            let local = Affine { a, b, c, d, e, f };
            self.append(child, &m.then(&local), depth + 1, out, points)?;
            if flags & MORE == 0 {
                return Some(());
            }
        }
    }
}

/// A simple glyph's contours.
fn simple(
    g: &[u8],
    contours: usize,
    m: &Affine,
    out: &mut Vec<Seg>,
    points: &mut usize,
) -> Option<()> {
    let mut ends = Vec::with_capacity(contours);
    for k in 0..contours {
        let e = u16_at(g, 10 + 2 * k)? as usize;
        if ends.last().is_some_and(|&p| e <= p) {
            return None;
        }
        ends.push(e);
    }
    let n = match ends.last() {
        Some(&e) => e + 1,
        None => return Some(()),
    };
    *points = points.checked_add(n)?;
    if *points > MAX_POINTS {
        return None;
    }
    let ins = 10 + 2 * contours;
    let mut o = ins.checked_add(2 + u16_at(g, ins)? as usize)?;
    let mut flags = Vec::with_capacity(n);
    while flags.len() < n {
        let f = *g.get(o)?;
        o += 1;
        flags.push(f);
        if f & 0x08 != 0 {
            let r = *g.get(o)? as usize;
            o += 1;
            if flags.len() + r > n {
                return None;
            }
            flags.extend(std::iter::repeat_n(f, r));
        }
    }
    let mut coords = |short: u8, same: u8| -> Option<Vec<f64>> {
        let mut v = Vec::with_capacity(n);
        let mut at = 0i32;
        for &f in &flags {
            if f & short != 0 {
                let d = *g.get(o)? as i32;
                o += 1;
                at += if f & same != 0 { d } else { -d };
            } else if f & same == 0 {
                at += i16_at(g, o)? as i32;
                o += 2;
            }
            v.push(at as f64);
        }
        Some(v)
    };
    let xs = coords(0x02, 0x10)?;
    let ys = coords(0x04, 0x20)?;
    let mut start = 0;
    for &end in &ends {
        let pts: Vec<(Pt, bool)> = (start..=end)
            .map(|i| (m.apply(Pt { x: xs[i], y: ys[i] }), flags[i] & 0x01 != 0))
            .collect();
        start = end + 1;
        contour(&pts, out);
    }
    Some(())
}

/// One closed contour of on- and off-curve points.
fn contour(pts: &[(Pt, bool)], out: &mut Vec<Seg>) {
    let (Some(&(first, first_on)), Some(&(last, last_on))) = (pts.first(), pts.last()) else {
        return;
    };
    // Where the contour starts, and which points follow it.
    let (s, rest): (Pt, &[(Pt, bool)]) = if first_on {
        (first, &pts[1..])
    } else if last_on {
        (last, &pts[..pts.len() - 1])
    } else {
        (last.mid(first), pts)
    };
    out.push(Seg::Move(s));
    let mut cur = s;
    let mut ctrl: Option<Pt> = None;
    let quad = |out: &mut Vec<Seg>, from: Pt, q: Pt, to: Pt| {
        out.push(Seg::Cubic(from.two_thirds_to(q), to.two_thirds_to(q), to));
    };
    for &(p, on) in rest {
        match (on, ctrl) {
            (true, Some(q)) => {
                quad(out, cur, q, p);
                cur = p;
                ctrl = None;
            }
            (true, None) => {
                out.push(Seg::Line(p));
                cur = p;
            }
            (false, Some(q)) => {
                let mid = q.mid(p);
                quad(out, cur, q, mid);
                cur = mid;
                ctrl = Some(p);
            }
            (false, None) => ctrl = Some(p),
        }
    }
    match ctrl {
        Some(q) => quad(out, cur, q, s),
        None if cur != s => out.push(Seg::Line(s)),
        None => {}
    }
    out.push(Seg::Close);
}

/// A number with at most two decimals, no trailing zeros, never `-0`.
fn num(v: f64) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() {
        "0".to_string()
    } else {
        s.to_string()
    }
}

fn format_path(segs: &[Seg]) -> String {
    let mut s = String::new();
    let pt = |s: &mut String, p: Pt| {
        let _ = write!(s, "{} {} ", num(p.x), num(p.y));
    };
    for seg in segs {
        match *seg {
            Seg::Move(p) => {
                pt(&mut s, p);
                s.push_str("m ");
            }
            Seg::Line(p) => {
                pt(&mut s, p);
                s.push_str("l ");
            }
            Seg::Cubic(a, b, c) => {
                pt(&mut s, a);
                pt(&mut s, b);
                pt(&mut s, c);
                s.push_str("c ");
            }
            Seg::Close => s.push_str("h "),
        }
    }
    s.truncate(s.trim_end().len());
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-glyph `glyf` + short `loca` reader over raw glyph bytes.
    fn reader(glyphs: &[Vec<u8>]) -> (Vec<u8>, Vec<u8>) {
        let mut glyf = Vec::new();
        let mut loca = Vec::new();
        for g in glyphs {
            loca.extend(((glyf.len() / 2) as u16).to_be_bytes());
            glyf.extend(g);
            if glyf.len() % 2 == 1 {
                glyf.push(0);
            }
        }
        loca.extend(((glyf.len() / 2) as u16).to_be_bytes());
        (glyf, loca)
    }

    fn outline_of(glyphs: &[Vec<u8>], gid: u16) -> Outline {
        let (glyf, loca) = reader(glyphs);
        Glyf {
            glyf: &glyf,
            loca: &loca,
            long: false,
        }
        .outline(gid)
    }

    /// A simple glyph from (x, y, on) points of one contour, all coordinates
    /// as 16-bit deltas.
    fn simple_glyph(pts: &[(i16, i16, bool)]) -> Vec<u8> {
        let mut g = Vec::new();
        g.extend(1i16.to_be_bytes());
        g.extend([0u8; 8]);
        g.extend((pts.len() as u16 - 1).to_be_bytes());
        g.extend(0u16.to_be_bytes());
        for p in pts {
            g.push(p.2 as u8);
        }
        let (mut px, mut py) = (0, 0);
        for p in pts {
            g.extend((p.0 - px).to_be_bytes());
            px = p.0;
        }
        for p in pts {
            g.extend((p.1 - py).to_be_bytes());
            py = p.1;
        }
        g
    }

    #[test]
    fn a_truncated_entry_is_unreadable_not_empty() {
        for len in 1..10 {
            let entry = vec![0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9][..len].to_vec();
            assert!(
                matches!(outline_of(&[entry], 0), Outline::Unreadable),
                "len {len}"
            );
        }
        assert!(matches!(outline_of(&[Vec::new()], 0), Outline::Empty));
    }

    #[test]
    fn lines_and_quadratics_become_m_l_c_h() {
        let g = simple_glyph(&[(0, 0, true), (300, 0, false), (300, 300, true)]);
        assert_eq!(
            outline_of(&[g], 0),
            Outline::Path("0 0 m 200 0 300 100 300 300 c 0 0 l h".into())
        );
    }

    #[test]
    fn an_all_off_curve_contour_starts_at_an_implied_midpoint() {
        let g = simple_glyph(&[
            (0, 0, false),
            (100, 0, false),
            (100, 100, false),
            (0, 100, false),
        ]);
        let Outline::Path(p) = outline_of(&[g], 0) else {
            panic!("a path");
        };
        assert!(p.starts_with("0 50 m "), "{p}");
        assert_eq!(p.matches(" c").count(), 4, "{p}");
        assert!(p.ends_with("0 50 c h"), "{p}");
    }

    #[test]
    fn composites_follow_offsets_and_scale_and_stop_at_depth_eight() {
        let base = simple_glyph(&[(0, 0, true), (10, 0, true), (10, 10, true)]);
        // Component: flags WORDS|XY|SCALE, glyph 0, offset (100, -20), 0.5.
        let mut comp = Vec::new();
        comp.extend((-1i16).to_be_bytes());
        comp.extend([0u8; 8]);
        comp.extend((0x0001u16 | 0x0002 | 0x0008).to_be_bytes());
        comp.extend(0u16.to_be_bytes());
        comp.extend(100i16.to_be_bytes());
        comp.extend((-20i16).to_be_bytes());
        comp.extend(0x2000u16.to_be_bytes());
        assert_eq!(
            outline_of(&[base.clone(), comp], 1),
            Outline::Path("100 -20 m 105 -20 l 105 -15 l 100 -20 l h".into())
        );
        // A chain of composites, each pointing at the next: 9 deep fails.
        let link = |child: u16| {
            let mut c = Vec::new();
            c.extend((-1i16).to_be_bytes());
            c.extend([0u8; 8]);
            c.extend(0x0002u16.to_be_bytes());
            c.extend(child.to_be_bytes());
            c.extend([0u8, 0]);
            c
        };
        let mut glyphs = vec![base];
        for k in 0..9u16 {
            glyphs.push(link(k));
        }
        assert!(matches!(outline_of(&glyphs, 8), Outline::Path(_)));
        assert_eq!(outline_of(&glyphs, 9), Outline::Unreadable);
    }

    #[test]
    fn a_wide_composite_tree_stops_at_the_budget() {
        // Glyph k + 1 holds 200 copies of glyph k; glyph 0 is empty.
        let fan = |child: u16| {
            let mut c = Vec::new();
            c.extend((-1i16).to_be_bytes());
            c.extend([0u8; 8]);
            for k in 0..200 {
                let more = if k < 199 { 0x0020u16 } else { 0 };
                c.extend((0x0002u16 | more).to_be_bytes());
                c.extend(child.to_be_bytes());
                c.extend([0u8, 0]);
            }
            c
        };
        let mut glyphs = vec![Vec::new()];
        for k in 0..8u16 {
            glyphs.push(fan(k));
        }
        assert_eq!(outline_of(&glyphs, 8), Outline::Unreadable);
        assert_eq!(outline_of(&glyphs, 1), Outline::Empty);
    }

    #[test]
    fn garbage_never_panics() {
        let base = simple_glyph(&[(0, 0, true), (300, 0, false), (300, 300, true)]);
        for cut in 0..base.len() {
            let _ = outline_of(&[base[..cut].to_vec()], 0);
        }
        let mut x = 0x1234_5678u32;
        for _ in 0..2000 {
            let len = (x % 64) as usize;
            let g: Vec<u8> = (0..len)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    x as u8
                })
                .collect();
            let _ = outline_of(&[g.clone(), g], 1);
        }
        assert_eq!(outline_of(&[Vec::new()], 3), Outline::Unreadable);
        assert_eq!(outline_of(&[vec![0; 12]], 0), Outline::Empty);
    }
}
