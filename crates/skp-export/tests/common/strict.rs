//! The sweep's strict digest and comparison of two documents.
//!
//! It is separate from [`super::digest`], [`super::DocD`] and
//! [`super::near`], which the test suites keep: those print text and
//! forgive one on any number, which a sweep that hunts lost entities
//! cannot afford. Here every value is typed and each kind has its own rule:
//!
//! - lengths and positions agree to `tol::MAKING` (0.01 mm), per axis;
//! - values with no length unit (normals, directions, pose rotation and
//!   scale terms, UVs, the field of view) agree to a float-noise epsilon,
//!   [`NUM_TOL`];
//! - names, counts, indices, flags, colors and attributes agree exactly;
//! - siblings (roots, a group's children, an instance's members, a
//!   container's sketches, a face's holes, a sketch's segments) are matched
//!   one to one as sets, whatever their order, a face's ring from any
//!   starting corner (its direction is compared).
//!
//! A definition's digest is built once and shared by every placement of
//! it, and a comparison of two shared digests is made once.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use kernel::{
    Annotation, AttrTarget, CameraState, ComponentId, Document, EntityRef, Guide, NodeId, Object,
    Point3, SectionPlaneState, Vec3, tol,
};

use super::{Digester, effective_claims};

/// How far two lengths or positions may be apart and still be the same.
const LEN_TOL: f64 = tol::MAKING;
/// How far two values with no length unit may be apart: float noise.
const NUM_TOL: f64 = 1e-6;
/// The window within which a matched pair's anchors lie when nothing but
/// float noise separates them.
const NARROW: f64 = 4.0 * LEN_TOL;

// ── Values ────────────────────────────────────────────────────────────────

/// One typed value of the digest, with the hash of its exact content and
/// the sum of its lengths, which find a sibling's match without comparing
/// against every other.
#[derive(Debug)]
pub struct V {
    k: K,
    /// A hash of the structure and every exact leaf; ignores tolerant
    /// leaves and the order of an unordered set.
    sig: u64,
    /// A weighted sum of the lengths and positions within.
    anc: f64,
    /// The weights of those leaves added: how far two matching values'
    /// `anc` may be apart.
    w: f64,
}

#[derive(Debug)]
enum K {
    /// Text, a count, a flag: exact.
    X(String),
    /// A length.
    L(f64),
    /// A position, or a vector in length units.
    P([f64; 3]),
    /// A number with no unit.
    N(f64),
    /// Several numbers with no unit (a direction, a pose's rotation).
    NV(Vec<f64>),
    /// A face's corner: its position and, on a textured face, its UV.
    Corner([f64; 3], Option<[f64; 2]>),
    /// Two positions, either end first.
    Seg([f64; 3], [f64; 3]),
    /// A whole line: the foot of the perpendicular from the origin and a
    /// direction, either way round.
    Axis([f64; 3], [f64; 3]),
    /// Named fields, in order.
    R(&'static str, Vec<(&'static str, V)>),
    /// A list, in order.
    S(Vec<V>),
    /// A set, matched one to one.
    U(Vec<V>),
    /// A ring, from any start, in its direction.
    Ring(Vec<V>),
    /// A value shared by several parents.
    Rc(Rc<V>),
}

fn mix(a: u64, b: u64) -> u64 {
    (a ^ b.wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .rotate_left(27)
        .wrapping_mul(0x94D0_49BB_1331_11EB)
}

fn hash_str(s: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// How much each axis counts toward a position's anchor: unequal, so that
/// positions on a diagonal do not all collide.
const AXIS_W: [f64; 3] = [1.0, 0.7123, 0.3271];

fn anchor_of(p: &[f64; 3]) -> f64 {
    p[0] * AXIS_W[0] + p[1] * AXIS_W[1] + p[2] * AXIS_W[2]
}

const AXIS_WSUM: f64 = AXIS_W[0] + AXIS_W[1] + AXIS_W[2];

impl V {
    fn leaf(k: K, sig: u64, anc: f64, w: f64) -> V {
        V { k, sig, anc, w }
    }

    fn x(s: impl Into<String>) -> V {
        let s = s.into();
        let sig = mix(1, hash_str(&s));
        V::leaf(K::X(s), sig, 0.0, 0.0)
    }

    fn l(v: f64) -> V {
        V::leaf(K::L(v), 2, v, 1.0)
    }

    fn p(p: [f64; 3]) -> V {
        V::leaf(K::P(p), 3, anchor_of(&p), AXIS_WSUM)
    }

    fn pt(p: Point3) -> V {
        V::p([p.x, p.y, p.z])
    }

    fn vec(v: Vec3) -> V {
        V::p([v.x, v.y, v.z])
    }

    fn n(v: f64) -> V {
        V::leaf(K::N(v), 4, 0.0, 0.0)
    }

    fn nv(v: &[f64]) -> V {
        V::leaf(K::NV(v.to_vec()), mix(5, v.len() as u64), 0.0, 0.0)
    }

    fn dir(v: Vec3) -> V {
        V::nv(&[v.x, v.y, v.z])
    }

    fn corner(p: [f64; 3], uv: Option<[f64; 2]>) -> V {
        let sig = mix(6, uv.is_some() as u64);
        V::leaf(K::Corner(p, uv), sig, anchor_of(&p), AXIS_WSUM)
    }

    fn seg(a: [f64; 3], b: [f64; 3]) -> V {
        V::leaf(
            K::Seg(a, b),
            7,
            anchor_of(&a) + anchor_of(&b),
            2.0 * AXIS_WSUM,
        )
    }

    /// The whole line through `origin` along `direction`.
    fn axis(origin: Point3, direction: Vec3) -> V {
        let d = direction.dot(direction).max(f64::MIN_POSITIVE);
        let foot = origin.to_vec() - direction * (origin.to_vec().dot(direction) / d);
        let foot = [foot.x, foot.y, foot.z];
        V::leaf(
            K::Axis(foot, [direction.x, direction.y, direction.z]),
            8,
            anchor_of(&foot),
            AXIS_WSUM,
        )
    }

    fn rec(kind: &'static str, fields: Vec<(&'static str, V)>) -> V {
        let mut sig = mix(9, hash_str(kind));
        let (mut anc, mut w) = (0.0, 0.0);
        for (name, v) in &fields {
            sig = mix(mix(sig, hash_str(name)), v.sig);
            anc += v.anc;
            w += v.w;
        }
        V::leaf(K::R(kind, fields), sig, anc, w)
    }

    fn list(items: Vec<V>) -> V {
        let mut sig = mix(10, items.len() as u64);
        let (mut anc, mut w) = (0.0, 0.0);
        for v in &items {
            sig = mix(sig, v.sig);
            anc += v.anc;
            w += v.w;
        }
        V::leaf(K::S(items), sig, anc, w)
    }

    /// Sums rather than a chain, so the order of the items is not in the
    /// hash.
    fn sums(items: &[V]) -> (u64, f64, f64) {
        let mut sig = 0u64;
        let (mut anc, mut w) = (0.0, 0.0);
        for v in items {
            sig = sig.wrapping_add(mix(0x5851_F42D_4C95_7F2D, v.sig));
            anc += v.anc;
            w += v.w;
        }
        (mix(sig, items.len() as u64), anc, w)
    }

    fn set(items: Vec<V>) -> V {
        let (sig, anc, w) = V::sums(&items);
        V::leaf(K::U(items), mix(11, sig), anc, w)
    }

    fn ring(items: Vec<V>) -> V {
        let (sig, anc, w) = V::sums(&items);
        V::leaf(K::Ring(items), mix(12, sig), anc, w)
    }

    fn shared(inner: &Rc<V>) -> V {
        V::leaf(K::Rc(inner.clone()), inner.sig, inner.anc, inner.w)
    }

    /// `None` or one value.
    fn opt(item: Option<V>) -> V {
        V::list(item.into_iter().collect())
    }

    /// The value with shared parts looked through.
    fn open(&self) -> &V {
        match &self.k {
            K::Rc(inner) => inner.open(),
            _ => self,
        }
    }
}

// ── Comparison ────────────────────────────────────────────────────────────

fn near3(a: &[f64; 3], b: &[f64; 3], tol: f64) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() <= tol)
}

fn cross(a: &[f64; 3], b: &[f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(a: &[f64; 3]) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// What a comparison remembers: which pairs of shared digests it has judged.
#[derive(Default)]
struct Cx {
    shared: RefCell<BTreeMap<(usize, usize), bool>>,
}

fn same(a: &V, b: &V, cx: &Cx) -> bool {
    if a.sig != b.sig {
        return false;
    }
    if let (K::Rc(x), K::Rc(y)) = (&a.k, &b.k) {
        let key = (Rc::as_ptr(x) as usize, Rc::as_ptr(y) as usize);
        if let Some(&r) = cx.shared.borrow().get(&key) {
            return r;
        }
        let r = same(x, y, cx);
        cx.shared.borrow_mut().insert(key, r);
        return r;
    }
    let (a, b) = (a.open(), b.open());
    match (&a.k, &b.k) {
        (K::X(x), K::X(y)) => x == y,
        (K::L(x), K::L(y)) => (x - y).abs() <= LEN_TOL,
        (K::P(x), K::P(y)) => near3(x, y, LEN_TOL),
        (K::N(x), K::N(y)) => (x - y).abs() <= NUM_TOL,
        (K::NV(x), K::NV(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| (p - q).abs() <= NUM_TOL)
        }
        (K::Corner(p, u), K::Corner(q, v)) => {
            near3(p, q, LEN_TOL)
                && match (u, v) {
                    (None, None) => true,
                    (Some(u), Some(v)) => (0..2).all(|i| (u[i] - v[i]).abs() <= NUM_TOL),
                    _ => false,
                }
        }
        (K::Seg(a0, a1), K::Seg(b0, b1)) => {
            (near3(a0, b0, LEN_TOL) && near3(a1, b1, LEN_TOL))
                || (near3(a0, b1, LEN_TOL) && near3(a1, b0, LEN_TOL))
        }
        (K::Axis(pa, da), K::Axis(pb, db)) => {
            let (la, lb) = (norm(da), norm(db));
            if la == 0.0 || lb == 0.0 {
                return false;
            }
            let (ua, ub) = (
                [da[0] / la, da[1] / la, da[2] / la],
                [db[0] / lb, db[1] / lb, db[2] / lb],
            );
            let off = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
            norm(&cross(&ua, &ub)) <= NUM_TOL && norm(&cross(&off, &ua)) <= LEN_TOL
        }
        (K::R(ka, fa), K::R(kb, fb)) => {
            ka == kb
                && fa.len() == fb.len()
                && fa
                    .iter()
                    .zip(fb)
                    .all(|((na, va), (nb, vb))| na == nb && same(va, vb, cx))
        }
        (K::S(x), K::S(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q, cx)),
        (K::U(x), K::U(y)) => match_sets(x, y, cx).complete(),
        (K::Ring(x), K::Ring(y)) => ring_start(x, y, cx).is_some(),
        _ => false,
    }
}

/// The offset in `b` at which `a` reads the same ring.
fn ring_start(a: &[V], b: &[V], cx: &Cx) -> Option<usize> {
    if a.len() != b.len() {
        return None;
    }
    let n = a.len();
    if n == 0 {
        return Some(0);
    }
    (0..n).find(|&s| same(&a[0], &b[s], cx) && (1..n).all(|i| same(&a[i], &b[(i + s) % n], cx)))
}

/// How a set of `a`'s items pair with a set of `b`'s.
struct Matching {
    /// For each item of `a`, the item of `b` it is matched with.
    of_a: Vec<Option<usize>>,
    of_b: Vec<Option<usize>>,
}

impl Matching {
    fn complete(&self) -> bool {
        self.of_a.len() == self.of_b.len() && self.of_a.iter().all(Option::is_some)
    }
}

/// Pair each item of `a` with a different item of `b` that is the same,
/// one to one. Items are looked up by their hash and the sum of their
/// lengths; a first pass takes the near-exact pairs, a second pass looks
/// wider for what is left, moving an earlier pairing when that frees a
/// match.
fn match_sets(a: &[V], b: &[V], cx: &Cx) -> Matching {
    let mut m = Matching {
        of_a: vec![None; a.len()],
        of_b: vec![None; b.len()],
    };
    // `b` by hash, then by anchor.
    let mut order: Vec<usize> = (0..b.len()).collect();
    order.sort_by(|&i, &j| {
        b[i].sig.cmp(&b[j].sig).then(
            b[i].anc
                .partial_cmp(&b[j].anc)
                .unwrap_or(std::cmp::Ordering::Equal),
        )
    });
    let at = |k: usize| &b[order[k]];
    // The range of `order` holding the items of `b` with this hash and an
    // anchor within `win` of `anc`.
    let range = |sig: u64, anc: f64, win: f64| -> (usize, usize) {
        let lo = order.partition_point(|&i| {
            let v = &b[i];
            v.sig < sig || (v.sig == sig && v.anc < anc - win)
        });
        let hi = order.partition_point(|&i| {
            let v = &b[i];
            v.sig < sig || (v.sig == sig && v.anc <= anc + win)
        });
        (lo, hi.max(lo))
    };
    // Skips what the first pass has used.
    let mut next: Vec<usize> = (0..=order.len()).collect();
    fn find(next: &mut [usize], mut i: usize) -> usize {
        let mut root = i;
        while next[root] != root {
            root = next[root];
        }
        while next[i] != root {
            let up = next[i];
            next[i] = root;
            i = up;
        }
        root
    }
    for (ia, va) in a.iter().enumerate() {
        let (lo, hi) = range(va.sig, va.anc, NARROW);
        let mut k = find(&mut next, lo);
        while k < hi {
            if same(va, at(k), cx) {
                m.of_a[ia] = Some(order[k]);
                m.of_b[order[k]] = Some(ia);
                next[k] = k + 1;
                break;
            }
            k = find(&mut next, k + 1);
        }
    }
    // What is left looks wider, and may move an earlier pairing.
    let left: Vec<usize> = (0..a.len()).filter(|&i| m.of_a[i].is_none()).collect();
    for ia in left {
        let mut seen = vec![false; b.len()];
        augment(ia, a, b, &order, &range, &mut m, &mut seen, cx);
    }
    m
}

#[allow(clippy::too_many_arguments)]
fn augment(
    ia: usize,
    a: &[V],
    b: &[V],
    order: &[usize],
    range: &dyn Fn(u64, f64, f64) -> (usize, usize),
    m: &mut Matching,
    seen: &mut [bool],
    cx: &Cx,
) -> bool {
    let va = &a[ia];
    let win = va.w * LEN_TOL * 1.01 + 1e-9;
    let (lo, hi) = range(va.sig, va.anc, win.max(NARROW));
    for &ib in &order[lo..hi] {
        if seen[ib] || !same(va, &b[ib], cx) {
            continue;
        }
        seen[ib] = true;
        let holder = m.of_b[ib];
        if holder.is_none_or(|other| augment(other, a, b, order, range, m, seen, cx)) {
            m.of_a[ia] = Some(ib);
            m.of_b[ib] = Some(ia);
            return true;
        }
    }
    false
}

// ── Reporting ─────────────────────────────────────────────────────────────

fn show(v: &V) -> String {
    fn go(v: &V, out: &mut String, budget: &mut usize) {
        if *budget == 0 {
            return;
        }
        let put = |s: &str, out: &mut String, budget: &mut usize| {
            let take = s.len().min(*budget);
            out.push_str(&s[..s.floor_char_boundary(take)]);
            *budget -= take;
        };
        match &v.open().k {
            K::X(s) => put(&format!("{s:?}"), out, budget),
            K::L(x) => put(&format!("{x}"), out, budget),
            K::N(x) => put(&format!("{x}"), out, budget),
            K::P(p) => put(&format!("{p:?}"), out, budget),
            K::NV(p) => put(&format!("{p:?}"), out, budget),
            K::Corner(p, uv) => put(&format!("{p:?} uv {uv:?}"), out, budget),
            K::Seg(a, b) => put(&format!("{a:?}-{b:?}"), out, budget),
            K::Axis(p, d) => put(&format!("line {p:?} along {d:?}"), out, budget),
            K::R(kind, fields) => {
                put(kind, out, budget);
                put("{", out, budget);
                for (n, f) in fields {
                    put(&format!("{n}="), out, budget);
                    go(f, out, budget);
                    put(" ", out, budget);
                }
                put("}", out, budget);
            }
            K::S(items) | K::U(items) | K::Ring(items) => {
                let (open, close) = match &v.open().k {
                    K::S(_) => ("[", "]"),
                    K::U(_) => ("{", "}"),
                    _ => ("(", ")"),
                };
                put(open, out, budget);
                for (i, f) in items.iter().enumerate() {
                    if i > 0 {
                        put(", ", out, budget);
                    }
                    go(f, out, budget);
                }
                put(close, out, budget);
            }
            K::Rc(_) => unreachable!(),
        }
    }
    let mut out = String::new();
    let mut budget = 300;
    go(v, &mut out, &mut budget);
    if budget == 0 {
        out.push('…');
    }
    out
}

/// The first place `a` and `b` differ, as a path and the two values there.
fn explain(a: &V, b: &V, path: &str, cx: &Cx) -> (String, String, String) {
    let (a, b) = (a.open(), b.open());
    let here = || (path.to_string(), show(a), show(b));
    match (&a.k, &b.k) {
        (K::R(ka, fa), K::R(kb, fb)) if ka == kb && fa.len() == fb.len() => {
            for ((name, va), (_, vb)) in fa.iter().zip(fb) {
                if !same(va, vb, cx) {
                    return explain(va, vb, &format!("{path}/{ka}.{name}"), cx);
                }
            }
            here()
        }
        (K::S(x), K::S(y)) if x.len() == y.len() => {
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                if !same(p, q, cx) {
                    return explain(p, q, &format!("{path}[{i}]"), cx);
                }
            }
            here()
        }
        (K::S(x), K::S(y)) => (
            format!("{path} (list length {} vs {})", x.len(), y.len()),
            show(a),
            show(b),
        ),
        (K::U(x), K::U(y)) => {
            let m = match_sets(x, y, cx);
            let (ua, ub): (Vec<usize>, Vec<usize>) = (
                (0..x.len()).filter(|&i| m.of_a[i].is_none()).collect(),
                (0..y.len()).filter(|&i| m.of_b[i].is_none()).collect(),
            );
            let head = format!(
                "{path} (set: {} want, {} got, {} want unmatched, {} got unmatched)",
                x.len(),
                y.len(),
                ua.len(),
                ub.len()
            );
            // The unmatched pair that looks most alike, to say how.
            let mut best: Option<(usize, usize, f64)> = None;
            for &i in ua.iter().take(8) {
                for &j in ub.iter().take(64) {
                    let (p, q) = (x[i].open(), y[j].open());
                    let same_kind = std::mem::discriminant(&p.k) == std::mem::discriminant(&q.k);
                    let d = (p.anc - q.anc).abs()
                        + if p.sig == q.sig { 0.0 } else { 1e6 }
                        + if same_kind { 0.0 } else { 1e9 };
                    if best.is_none_or(|(_, _, bd)| d < bd) {
                        best = Some((i, j, d));
                    }
                }
            }
            match best {
                Some((i, j, _)) => explain(&x[i], &y[j], &head, cx),
                None => match (ua.first(), ub.first()) {
                    (Some(&i), _) => (format!("{head}, first want"), show(&x[i]), "(none)".into()),
                    (_, Some(&j)) => (format!("{head}, first got"), "(none)".into(), show(&y[j])),
                    _ => (head, show(a), show(b)),
                },
            }
        }
        (K::Ring(x), K::Ring(y)) if x.len() == y.len() => {
            // From the corner that matches the first best.
            let s = (0..y.len()).find(|&s| same(&x[0], &y[s], cx)).unwrap_or(0);
            for i in 0..x.len() {
                let q = &y[(i + s) % y.len()];
                if !same(&x[i], q, cx) {
                    return explain(&x[i], q, &format!("{path} (ring, corner {i})"), cx);
                }
            }
            (
                format!("{path} (ring: the same corners, the other way round)"),
                show(a),
                show(b),
            )
        }
        (K::Ring(x), K::Ring(y)) => (
            format!("{path} (ring of {} corners vs {})", x.len(), y.len()),
            show(a),
            show(b),
        ),
        _ => here(),
    }
}

// ── The digest of a document ──────────────────────────────────────────────

/// What the sweep keeps of a document to compare it with another.
pub struct Strict {
    fields: Vec<(&'static str, V)>,
    /// The scenes as a release with no section-fill byte (SketchUp 2017
    /// and older) can hold them, when any scene's style fills the cut and
    /// so reads back differently there. `None` when none does.
    scenes_without_fill: Option<V>,
    /// The guides as a release with no dash byte (SketchUp 2017 and older)
    /// holds them: every guide solid. `None` when every guide is solid
    /// already.
    guides_without_dash: Option<V>,
}

/// The paint a placement lends to the faces under it that have none of their
/// own and sit on an Object with no base paint: the document draws them with
/// it, so a face is read with it, whichever side of the file holds the paint.
type Lent = Option<kernel::MaterialId>;

struct Builder<'d> {
    doc: &'d Document,
    d: Digester<'d>,
    defs: RefCell<BTreeMap<(ComponentId, Lent), Rc<V>>>,
    nodes: RefCell<BTreeMap<(NodeId, Lent), Rc<V>>>,
}

fn names(paths: &[Vec<String>]) -> V {
    V::list(paths.iter().map(|p| V::x(p.join("|"))).collect())
}

impl<'d> Builder<'d> {
    fn flag(b: bool) -> V {
        V::x(if b { "true" } else { "false" })
    }

    fn name(&self, n: Option<&str>) -> V {
        V::x(self.d.name(n).unwrap_or_default())
    }

    fn faces(&self, obj: &Object, lent: Lent) -> V {
        let he = obj.half_edges();
        let v = obj.vertices();
        let corners = |l| -> Vec<Point3> {
            obj.loop_half_edges(l)
                .map(|h| v[he[h].origin].position)
                .collect()
        };
        let faces = obj
            .faces()
            .iter()
            .map(|(_, f)| {
                let effective = f.material.or(obj.default_material()).or(lent);
                let tex = effective
                    .and_then(|m| self.doc.materials().get(m))
                    .and_then(|m| m.texture.as_ref());
                let pts = corners(f.outer_loop);
                // The UV each outer corner renders with: the face's frame,
                // else Hew's planar projection of the texture.
                let uv: Vec<Option<[f64; 2]>> = match tex {
                    Some(t) => {
                        let (a, b) = tessellate::plane_basis(f.plane.normal());
                        pts.iter()
                            .map(|&p| {
                                Some(match f.uv_frame {
                                    Some(fr) => fr.apply(p),
                                    None => [
                                        p.to_vec().dot(a) / t.world_size[0],
                                        p.to_vec().dot(b) / t.world_size[1],
                                    ],
                                })
                            })
                            .collect()
                    }
                    None => vec![None; pts.len()],
                };
                let outer = V::ring(
                    pts.iter()
                        .zip(uv)
                        .map(|(p, uv)| V::corner([p.x, p.y, p.z], uv))
                        .collect(),
                );
                let holes = V::set(
                    f.inner_loops
                        .iter()
                        .map(|&l| V::ring(corners(l).into_iter().map(V::pt).collect()))
                        .collect(),
                );
                V::rec(
                    "face",
                    vec![
                        ("outer", outer),
                        ("holes", holes),
                        (
                            "material",
                            V::x(self.d.mat_name(effective).unwrap_or_default()),
                        ),
                        (
                            "back_material",
                            V::x(
                                self.d
                                    .mat_name(self.d.back_paint(f.back_material, effective))
                                    .unwrap_or_default(),
                            ),
                        ),
                    ],
                )
            })
            .collect();
        V::set(faces)
    }

    fn sketch(&self, id: kernel::SketchId) -> V {
        let sk = self.doc.sketch(id).unwrap();
        let pl = sk.plane();
        let n = pl.normal();
        let pos = |v| {
            let p = sk.vertices()[v].position;
            [p.x, p.y, p.z]
        };
        let segs = V::set(
            sk.edges()
                .iter()
                .map(|(_, e)| V::seg(pos(e.from), pos(e.to)))
                .collect(),
        );
        let mut chains: BTreeMap<kernel::SketchCurveId, Vec<V>> = BTreeMap::new();
        for (_, e) in sk.edges().iter() {
            if let Some(c) = e.curve {
                chains
                    .entry(c)
                    .or_default()
                    .push(V::seg(pos(e.from), pos(e.to)));
            }
        }
        let curves = V::set(
            chains
                .into_iter()
                .map(|(c, members)| {
                    let claim = match sk.curve_analytic(c) {
                        Some(a) => V::rec(
                            "claim",
                            vec![
                                ("kind", V::x(format!("{:?}", a.kind))),
                                ("center", V::pt(a.geom.center)),
                                ("radius", V::l(a.geom.radius)),
                            ],
                        ),
                        None => V::x("none"),
                    };
                    V::rec(
                        "curve",
                        vec![("members", V::set(members)), ("claim", claim)],
                    )
                })
                .collect(),
        );
        V::rec(
            "sketch",
            vec![
                // With its sign.
                ("normal", V::dir(n)),
                ("distance", V::l(pl.signed_distance(Point3::ORIGIN))),
                ("segments", segs),
                ("regions", V::x(sk.regions().len().to_string())),
                (
                    "filled",
                    V::x(
                        sk.regions()
                            .values()
                            .filter(|r| !r.faceless)
                            .count()
                            .to_string(),
                    ),
                ),
                ("curves", curves),
                ("tags", names(self.doc.sketch_tags(id))),
            ],
        )
    }

    /// Whether a face under `nodes` takes the paint a placement lends.
    fn takes_paint(&self, nodes: &[NodeId]) -> bool {
        nodes.iter().any(|&n| match n {
            NodeId::Object(id) => self.doc.object(id).is_some_and(|o| {
                o.default_material().is_none()
                    && o.faces().iter().any(|(_, f)| f.material.is_none())
            }),
            NodeId::Group(id) => self
                .doc
                .group_members(id)
                .is_some_and(|m| self.takes_paint(&m)),
            NodeId::Instance(id) => {
                self.doc.instance_material(id).flatten().is_none()
                    && self.doc.instance_def(id).is_some_and(|d| {
                        self.doc
                            .def_member_nodes(d)
                            .is_some_and(|m| self.takes_paint(&m))
                    })
            }
        })
    }

    fn def(&self, def: ComponentId, lent: Lent) -> Rc<V> {
        if let Some(d) = self.defs.borrow().get(&(def, lent)) {
            return d.clone();
        }
        let members = V::set(
            self.doc
                .def_member_nodes(def)
                .unwrap()
                .into_iter()
                .map(|m| V::shared(&self.node_in(m, lent)))
                .collect(),
        );
        let sketches = V::set(
            self.doc
                .def_member_sketches(def)
                .unwrap_or_default()
                .into_iter()
                .map(|s| self.sketch(s))
                .collect(),
        );
        let d = Rc::new(V::rec(
            "def",
            vec![
                ("name", self.name(self.doc.component_name(def))),
                ("members", members),
                ("sketches", sketches),
                ("attrs", V::x(self.d.attrs(EntityRef::Component(def)))),
                ("locked", Self::flag(self.doc.component_locked(def))),
            ],
        ));
        self.defs.borrow_mut().insert((def, lent), d.clone());
        d
    }

    fn node(&self, node: NodeId) -> Rc<V> {
        self.node_in(node, None)
    }

    fn node_in(&self, node: NodeId, lent: Lent) -> Rc<V> {
        if let Some(n) = self.nodes.borrow().get(&(node, lent)) {
            return n.clone();
        }
        let hidden = Self::flag(self.doc.node_user_hidden(node));
        let tags = names(self.doc.node_tags(node));
        let v = match node {
            NodeId::Object(id) => {
                let obj = self.doc.object(id).unwrap();
                V::rec(
                    "Object",
                    vec![
                        ("name", self.name(self.doc.object_name(id))),
                        ("tags", tags),
                        ("hidden", hidden),
                        ("faces", self.faces(obj, lent)),
                        // Soft edges, circle-claimed edges, curved faces.
                        ("claims", V::x(format!("{:?}", effective_claims(obj)))),
                        ("attrs", V::x(self.d.attrs(EntityRef::Object(id)))),
                        ("locked", Self::flag(self.doc.node_locked(node))),
                    ],
                )
            }
            NodeId::Group(id) => {
                let children = V::set(
                    self.doc
                        .group_members(id)
                        .unwrap()
                        .into_iter()
                        .map(|m| V::shared(&self.node_in(m, lent)))
                        .collect(),
                );
                V::rec(
                    "Group",
                    vec![
                        ("name", self.name(self.doc.group_name(id))),
                        ("tags", tags),
                        ("hidden", hidden),
                        ("children", children),
                        ("attrs", V::x(self.d.attrs(EntityRef::Group(id)))),
                        ("locked", Self::flag(self.doc.node_locked(node))),
                    ],
                )
            }
            NodeId::Instance(id) => {
                let def = self.doc.instance_def(id).unwrap();
                let pose = self.doc.instance_pose(id).unwrap().to_affine();
                // The placement's own paint, whether or not it is hidden.
                let own = self.doc.instance_material(id).flatten();
                let inner = own.or(lent);
                // Where a face under it takes the paint, the face carries
                // it (read per placement above); only a paint that no face
                // takes is a field of the placement.
                let members = self.doc.def_member_nodes(def).unwrap_or_default();
                let paint = own
                    .filter(|_| !self.takes_paint(&members))
                    .and_then(|m| self.d.mat_name(Some(m)))
                    .unwrap_or_default();
                V::rec(
                    "Instance",
                    vec![
                        ("def", V::shared(&self.def(def, inner))),
                        (
                            "rotation",
                            V::nv(&[
                                pose[0], pose[1], pose[2], pose[4], pose[5], pose[6], pose[8],
                                pose[9], pose[10],
                            ]),
                        ),
                        ("at", V::p([pose[3], pose[7], pose[11]])),
                        ("paint", V::x(paint)),
                        ("name", self.name(self.doc.instance_name(id))),
                        ("tags", tags),
                        ("hidden", hidden),
                        ("attrs", V::x(self.d.attrs(EntityRef::Instance(id)))),
                    ],
                )
            }
        };
        let v = Rc::new(v);
        self.nodes.borrow_mut().insert((node, lent), v.clone());
        v
    }

    fn cut(p: &SectionPlaneState) -> V {
        // A plane: a normal and a distance. The format keeps no origin.
        let o = p.origin.to_vec();
        V::rec(
            "cut",
            vec![
                ("normal", V::dir(p.normal)),
                ("distance", V::l(p.normal.dot(o))),
                ("active", Self::flag(p.active)),
            ],
        )
    }

    fn camera(c: &CameraState) -> V {
        // The view as it shows: eye, direction, up square to it, and the
        // lens. Not the target's depth: a `.skp` camera's target lands on
        // the model at the next open, and a parallel view's height is
        // what it spans, so that is compared instead.
        let view = (c.target - c.eye)
            .normalized()
            .unwrap_or(Vec3::new(0.0, 0.0, 0.0));
        let up = (c.up - view * c.up.dot(view))
            .normalized()
            .unwrap_or(Vec3::new(0.0, 0.0, 0.0));
        let height = match c.projection {
            kernel::CameraProjection::Parallel => c.parallel_height,
            kernel::CameraProjection::Perspective => 0.0,
        };
        V::rec(
            "camera",
            vec![
                ("projection", V::x(format!("{:?}", c.projection))),
                ("eye", V::pt(c.eye)),
                ("view", V::dir(view)),
                ("up", V::dir(up)),
                ("fov", V::n(c.fov_deg)),
                ("height", V::l(height)),
            ],
        )
    }

    /// A guide as the document holds it, or with `solid` as a release with
    /// no dash byte holds it.
    fn guide(&self, id: kernel::GuideId, solid: bool) -> Option<V> {
        let g = self.doc.guide(id)?;
        let geometry = match *g {
            Guide::Point { position } => V::pt(position),
            Guide::Line {
                origin,
                direction,
                span,
            } => {
                let at = |t: f64| origin + direction * t;
                match (span.from, span.to) {
                    (None, None) => V::axis(origin, direction),
                    (Some(f), Some(t)) => V::seg(
                        {
                            let p = at(f);
                            [p.x, p.y, p.z]
                        },
                        {
                            let p = at(t);
                            [p.x, p.y, p.z]
                        },
                    ),
                    // A ray: its end and the way it runs.
                    (Some(f), None) => V::rec(
                        "ray",
                        vec![("end", V::pt(at(f))), ("dir", V::dir(direction))],
                    ),
                    (None, Some(t)) => V::rec(
                        "ray",
                        vec![("end", V::pt(at(t))), ("dir", V::dir(direction * -1.0))],
                    ),
                }
            }
        };
        let kind = match g {
            Guide::Point { .. } => "point",
            Guide::Line { span, .. } if span.is_infinite() => "line",
            Guide::Line { span, .. } if span.from.is_some() && span.to.is_some() => "segment",
            Guide::Line { .. } => "ray",
        };
        // A `.skp` guide has one layer: only the first tag is compared.
        let tag = self
            .doc
            .guide_tags(id)
            .first()
            .map(|p| p.join("|"))
            .unwrap_or_default();
        Some(V::rec(
            "guide",
            vec![
                ("kind", V::x(kind)),
                ("geometry", geometry),
                ("tag", V::x(tag)),
                (
                    "dash",
                    V::x(format!(
                        "{:04x}",
                        // A point has no dash to store: one fixed value on
                        // both sides, whatever the document's default is.
                        if solid || matches!(g, Guide::Point { .. }) {
                            kernel::GuideDash::SOLID.mask()
                        } else {
                            self.doc.guide_dash(id).mask()
                        }
                    )),
                ),
            ],
        ))
    }

    fn annotation(a: &Annotation) -> V {
        match a {
            Annotation::LinearDimension {
                a,
                b,
                offset,
                plane,
                text_override,
            } => V::rec(
                "linear",
                vec![
                    ("a", V::pt(a.point)),
                    ("b", V::pt(b.point)),
                    ("offset", V::vec(*offset)),
                    ("plane", V::dir(plane.normal())),
                    ("text", V::x(format!("{text_override:?}"))),
                ],
            ),
            Annotation::LeaderText {
                anchor,
                offset,
                text,
            } => V::rec(
                "text",
                vec![
                    ("anchor", V::pt(anchor.point)),
                    ("offset", V::vec(*offset)),
                    ("text", V::x(text.clone())),
                ],
            ),
            Annotation::RadialDimension {
                anchor,
                kind,
                curve,
                leader_dir,
                text_override,
            } => V::rec(
                "radial",
                vec![
                    ("anchor", V::pt(anchor.point)),
                    ("kind", V::x(format!("{kind:?}"))),
                    ("center", V::pt(curve.center)),
                    ("radius", V::l(curve.radius)),
                    ("plane", V::dir(curve.plane.normal())),
                    ("leader", V::dir(*leader_dir)),
                    ("text", V::x(format!("{text_override:?}"))),
                ],
            ),
        }
    }

    fn scenes(&self, without_fill: bool) -> V {
        // What a scene's stable ids name, found only if a scene hides any.
        let by_sid: std::cell::OnceCell<BTreeMap<u64, EntityRef>> = std::cell::OnceCell::new();
        let map =
            || by_sid.get_or_init(|| self.doc.sids().map(|(e, sid)| (sid, e.clone())).collect());
        let label = |sid: u64| -> Option<V> {
            // Live entities only: the id table keeps undone ones.
            let node = match map().get(&sid)? {
                EntityRef::Object(id) if self.doc.object(*id).is_some() => NodeId::Object(*id),
                EntityRef::Group(id) if self.doc.group_members(*id).is_some() => NodeId::Group(*id),
                EntityRef::Instance(id) if self.doc.instance_def(*id).is_some() => {
                    NodeId::Instance(*id)
                }
                EntityRef::Tag(p) => return Some(V::x(format!("tag {}", p.join("/")))),
                _ => return None,
            };
            Some(V::shared(&self.node(node)))
        };
        let mut scenes = Vec::new();
        for s in self.doc.scenes() {
            let set = |ids: &Option<std::collections::BTreeSet<u64>>| match ids {
                None => V::x("not captured"),
                Some(ids) => V::set(ids.iter().filter_map(|&i| label(i)).collect()),
            };
            let style = if without_fill {
                s.view_style.map(without_section_fill)
            } else {
                s.view_style
            };
            let hidden_nodes = set(&s.hidden_nodes);
            // A tag under a hidden tag is hidden with it, so a file lists it
            // as well; the tag under it is left out, and the hidden one stays.
            let tag_path = |sid: &u64| match map().get(sid) {
                Some(EntityRef::Tag(p)) => Some(p.clone()),
                _ => None,
            };
            let hidden_tags = match &s.hidden_tags {
                None => V::x("not captured"),
                Some(ids) => {
                    let hidden: Vec<Vec<String>> = ids.iter().filter_map(tag_path).collect();
                    let kept = ids.iter().filter(|&&sid| match tag_path(&sid) {
                        Some(p) => !hidden.iter().any(|q| q.len() < p.len() && p.starts_with(q)),
                        None => true,
                    });
                    V::set(kept.filter_map(|&i| label(i)).collect())
                }
            };
            let section = match &s.section {
                None => V::x("not captured"),
                Some(None) => V::x("captured, none"),
                Some(Some(p)) => Self::cut(p),
            };
            scenes.push(V::rec(
                "scene",
                vec![
                    ("name", V::x(s.name.clone())),
                    ("description", V::x(s.description.clone())),
                    ("camera", V::opt(s.camera.as_ref().map(Self::camera))),
                    ("hidden_nodes", hidden_nodes),
                    ("hidden_tags", hidden_tags),
                    ("section", section),
                    ("display", V::x(format!("{:?}", s.display))),
                    ("style", V::x(format!("{:?}", style))),
                ],
            ));
        }
        V::set(scenes)
    }
}

/// A scene style as a release with no section-fill bytes holds it (the
/// 2017 display-settings block ends before the fill colour and switch, at
/// byte 206; skpwright `rendering_parts_of`): the fill off and its colour
/// the default a reader supplies. The block's other later bytes, the
/// dashes and hidden-objects switches, are not in `ViewStyle`.
fn without_section_fill(mut v: kernel::ViewStyle) -> kernel::ViewStyle {
    v.section.fill = v.section.fill.map(|_| false);
    v.section.fill_color = v.section.fill_color.map(|_| [0, 0, 0]);
    v
}

/// The strict digest of `doc`.
pub fn digest(doc: &Document) -> Strict {
    let b = Builder {
        doc,
        d: Digester { doc },
        defs: RefCell::default(),
        nodes: RefCell::default(),
    };
    let roots = V::set(
        doc.top_level_nodes()
            .into_iter()
            .map(|n| V::shared(&b.node(n)))
            .collect(),
    );
    // A visible tag that only has tags under it is implied by them: a reader
    // declares a visible folder from its children's paths, and the tags
    // panel builds the parents the same way. A hidden parent stays, since
    // it hides its subtree. Only the implied entry is left out.
    let registry: Vec<(Vec<String>, bool)> = doc.tag_meta().map(|(p, h)| (p.to_vec(), h)).collect();
    let tags = V::set(
        registry
            .iter()
            .filter(|(p, h)| {
                *h || !registry
                    .iter()
                    .any(|(q, _)| q.len() > p.len() && q.starts_with(p))
            })
            .map(|(p, h)| V::x(format!("{}={h}", p.join("|"))))
            .collect(),
    );
    let guides_of = |solid: bool| {
        V::set(
            doc.guide_ids()
                .into_iter()
                .filter_map(|g| b.guide(g, solid))
                .collect(),
        )
    };
    let guides = guides_of(false);
    let dashes = doc
        .guide_ids()
        .into_iter()
        .filter(|&g| matches!(doc.guide(g), Some(Guide::Line { .. })))
        .any(|g| doc.guide_dash(g).mask() != kernel::GuideDash::SOLID.mask());
    let guides_without_dash = dashes.then(|| guides_of(true));
    let section = V::opt(doc.section_plane().as_ref().map(Builder::cut));
    let camera = V::opt(doc.camera_state().as_ref().map(Builder::camera));
    let scenes = b.scenes(false);
    let fills = doc
        .scenes()
        .iter()
        .any(|s| s.view_style.is_some_and(|v| without_section_fill(v) != v));
    let scenes_without_fill = fills.then(|| b.scenes(true));
    let sketches = V::set(doc.sketch_ids().into_iter().map(|s| b.sketch(s)).collect());
    let mut attrs = vec![V::x(format!(
        "doc {:?}",
        doc.attr_get(&AttrTarget::Document).ok().flatten()
    ))];
    for (id, m) in doc.materials().iter() {
        let a = b.d.attrs(EntityRef::Material(id));
        if a != "None" {
            attrs.push(V::x(format!("material {} {a}", m.name)));
        }
    }
    // A material's texture is judged by its image bytes, keyed by the
    // material's name. How many images a file embeds is not judged: model
    // and definition thumbnails, previews and textures all count there.
    let textures = V::set(
        doc.materials()
            .iter()
            .filter_map(|(_, m)| m.texture.as_ref().map(|t| (&m.name, t)))
            .map(|(name, t)| {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                t.image.hash(&mut h);
                V::x(format!(
                    "texture {name} {} bytes hash {:016x}",
                    t.image.len(),
                    h.finish()
                ))
            })
            .collect(),
    );
    for (p, _) in doc.tag_meta() {
        let a = b.d.attrs(EntityRef::Tag(p.to_vec()));
        if a != "None" {
            attrs.push(V::x(format!("tag {p:?} {a}")));
        }
    }
    let annotations = V::set(
        doc.annotation_ids()
            .into_iter()
            .filter_map(|id| doc.annotation(id).map(Builder::annotation))
            .collect(),
    );
    Strict {
        fields: vec![
            ("roots", roots),
            ("tags", tags),
            ("guides", guides),
            ("section", section),
            ("camera", camera),
            ("scenes", scenes),
            ("sketches", sketches),
            ("attrs", V::set(attrs)),
            ("textures", textures),
            ("annotations", annotations),
        ],
        scenes_without_fill,
        guides_without_dash,
    }
}

/// One line per field of `got` that is not `want`'s: the field, where it
/// first differs, and the two values there. With `no_section_fill`, the
/// target is a release that has no place for a scene style's section fill
/// or a guide's dash (SketchUp 2017 and older), so `want`'s scenes are taken
/// with that fill off and its colour at the default, and its guides solid,
/// which is what such a file holds. Nothing else is relaxed.
pub fn differences(want: &Strict, got: &Strict, no_section_fill: bool) -> Vec<String> {
    let cx = Cx::default();
    let mut out = Vec::new();
    for ((name, a), (_, b)) in want.fields.iter().zip(&got.fields) {
        let a = match (*name, no_section_fill) {
            ("scenes", true) => want.scenes_without_fill.as_ref().unwrap_or(a),
            ("guides", true) => want.guides_without_dash.as_ref().unwrap_or(a),
            _ => a,
        };
        if !same(a, b, &cx) {
            let (at, w, g) = explain(a, b, "", &cx);
            out.push(format!(
                "{name} differs at {}:\n       want: {w}\n       got:  {g}",
                at.trim_start()
            ));
        }
    }
    out
}
