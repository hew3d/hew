//! Where shells lie in each other: whether two surfaces cut through each
//! other, whether a point is inside a closed shell, and which boxes hold a
//! box, each answered from a tree of boxes rather than by a full scan.
//!
//! A shell can have every vertex inside another and still not lie inside
//! it: a bar whose ends sit in the two prongs of a U crosses the gap
//! between them. A caller that takes one shell for another's cavity asks
//! [`ShellSurface::crosses`] after its vertex test.

use kernel::{Point3, Vec3, tol, trig};

/// Items per leaf of a [`BoxTree`].
const LEAF_ITEMS: usize = 8;

/// An axis-aligned box.
#[derive(Debug, Clone, Copy)]
pub struct Aabb {
    min: [f64; 3],
    max: [f64; 3],
}

impl Aabb {
    const EMPTY: Aabb = Aabb {
        min: [f64::INFINITY; 3],
        max: [f64::NEG_INFINITY; 3],
    };

    /// The box around `points`; an empty one, holding nothing, for none.
    pub fn around(points: impl IntoIterator<Item = Point3>) -> Self {
        let mut out = Aabb::EMPTY;
        for p in points {
            out.add(p);
        }
        out
    }

    fn add(&mut self, p: Point3) {
        for (k, v) in [p.x, p.y, p.z].into_iter().enumerate() {
            self.min[k] = self.min[k].min(v);
            self.max[k] = self.max[k].max(v);
        }
    }

    fn join(&mut self, other: &Aabb) {
        for k in 0..3 {
            self.min[k] = self.min[k].min(other.min[k]);
            self.max[k] = self.max[k].max(other.max[k]);
        }
    }

    fn meets(&self, other: &Aabb) -> bool {
        (0..3).all(|k| self.min[k] <= other.max[k] && other.min[k] <= self.max[k])
    }

    /// Whether `inner` lies in this box, its walls included.
    pub fn contains(&self, inner: &Aabb) -> bool {
        (0..3).all(|k| self.min[k] <= inner.min[k] && inner.max[k] <= self.max[k])
    }

    /// Whether the segment `a`-`b` comes within `pad` of this box on every
    /// axis at once. Never false for one that does; a segment that cannot
    /// be measured meets everything.
    pub(crate) fn meets_segment(&self, a: Point3, b: Point3, pad: f64) -> bool {
        /// Slack on the segment's parameter for rounding.
        const SLACK: f64 = 1e-12;
        let (mut enter, mut leave) = (0.0_f64, 1.0_f64);
        for (k, (from, to)) in [(a.x, b.x), (a.y, b.y), (a.z, b.z)].into_iter().enumerate() {
            let (lo, hi) = (self.min[k] - pad, self.max[k] + pad);
            let run = to - from;
            if run == 0.0 {
                if from < lo || from > hi {
                    return false;
                }
                continue;
            }
            let (t0, t1) = ((lo - from) / run, (hi - from) / run);
            enter = enter.max(t0.min(t1));
            leave = leave.min(t0.max(t1));
        }
        enter <= leave + SLACK
    }

    fn middle(&self, axis: usize) -> f64 {
        0.5 * self.min[axis] + 0.5 * self.max[axis]
    }
}

enum Node {
    Leaf { start: usize, end: usize },
    Split { children: [usize; 2] },
}

/// Boxes in a tree, so a question about a place looks only at the boxes
/// near it.
pub struct BoxTree {
    /// Each box with its index in the list the tree was built from.
    items: Vec<(Aabb, usize)>,
    /// The root is the last node.
    nodes: Vec<(Aabb, Node)>,
}

impl BoxTree {
    pub fn new(boxes: impl IntoIterator<Item = Aabb>) -> Self {
        let mut items: Vec<(Aabb, usize)> = boxes
            .into_iter()
            .enumerate()
            .map(|(i, bounds)| (bounds, i))
            .collect();
        let mut nodes = Vec::new();
        if !items.is_empty() {
            let count = items.len();
            build_tree(&mut items, 0, count, &mut nodes);
        }
        BoxTree { items, nodes }
    }

    /// The box around every item.
    fn bounds(&self) -> Aabb {
        self.nodes.last().map_or(Aabb::EMPTY, |(bounds, _)| *bounds)
    }

    /// Whether `test` holds for an item whose box `near` accepts, asked in
    /// no particular order and stopping at the first. `near` must accept
    /// every box around a box it accepts.
    pub(crate) fn any(
        &self,
        near: impl Fn(&Aabb) -> bool,
        mut test: impl FnMut(usize) -> bool,
    ) -> bool {
        let Some(root) = self.nodes.len().checked_sub(1) else {
            return false;
        };
        let mut stack = vec![root];
        while let Some(at) = stack.pop() {
            let (bounds, node) = &self.nodes[at];
            if !near(bounds) {
                continue;
            }
            match node {
                Node::Split { children } => stack.extend(children),
                Node::Leaf { start, end } => {
                    if self.items[*start..*end]
                        .iter()
                        .any(|(bounds, i)| near(bounds) && test(*i))
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// The boxes `inner` lies in, ascending.
    pub fn containing(&self, inner: &Aabb) -> Vec<usize> {
        let mut out = Vec::new();
        self.any(
            |bounds| bounds.contains(inner),
            |i| {
                out.push(i);
                false
            },
        );
        out.sort_unstable();
        out
    }
}

/// One face: its rings (outer, then holes) and the plane through them.
struct Patch<'a> {
    rings: Vec<&'a [usize]>,
    bounds: Aabb,
    center: Point3,
    normal: Vec3,
    /// How far from the plane a point must be to count as on one side: the
    /// face's own farthest corner, so an imported face that is not quite
    /// flat is not pierced by what only grazes it.
    margin: f64,
}

/// A shell's faces, indexed for [`ShellSurface::crosses`].
pub struct ShellSurface<'a> {
    positions: &'a [Point3],
    patches: Vec<Patch<'a>>,
    tree: BoxTree,
}

impl<'a> ShellSurface<'a> {
    /// Index the faces given as (outer loop, hole loops) into `positions`.
    /// A face with no plane is left out.
    pub fn new(
        positions: &'a [Point3],
        faces: impl IntoIterator<Item = (&'a [usize], &'a [Vec<usize>])>,
    ) -> Self {
        let patches: Vec<Patch<'a>> = faces
            .into_iter()
            .filter_map(|(outer, holes)| patch(positions, outer, holes))
            .collect();
        ShellSurface {
            positions,
            tree: BoxTree::new(patches.iter().map(|p| p.bounds)),
            patches,
        }
    }

    /// Whether an edge of either shell passes through a face of the other.
    /// Surfaces that only touch do not cross.
    pub fn crosses(&self, other: &ShellSurface) -> bool {
        self.pierced_by(other) || other.pierced_by(self)
    }

    /// Whether an edge of `other` passes through a face of this shell.
    fn pierced_by(&self, other: &ShellSurface) -> bool {
        other.any_meeting(&self.tree.bounds(), |patch| {
            patch.rings.iter().any(|ring| {
                (0..ring.len()).any(|k| {
                    let a = other.positions[ring[k]];
                    let b = other.positions[ring[(k + 1) % ring.len()]];
                    let mut span = Aabb::EMPTY;
                    span.add(a);
                    span.add(b);
                    self.any_meeting(&span, |face| self.pierces(a, b, face))
                })
            })
        })
    }

    /// Whether `test` holds for any face whose box meets `span`.
    fn any_meeting(&self, span: &Aabb, mut test: impl FnMut(&Patch) -> bool) -> bool {
        self.tree
            .any(|bounds| bounds.meets(span), |i| test(&self.patches[i]))
    }

    /// Whether the segment `a`-`b` runs from one side of `face` to the
    /// other through its material.
    fn pierces(&self, a: Point3, b: Point3, face: &Patch) -> bool {
        let da = (a - face.center).dot(face.normal);
        let db = (b - face.center).dot(face.normal);
        let through =
            (da > face.margin && db < -face.margin) || (da < -face.margin && db > face.margin);
        through && self.covers(face, a + (b - a) * (da / (da - db)))
    }

    /// Whether `p`, on the plane of `face`, lies in the region its rings
    /// bound (even-odd over every ring, so a hole is not material).
    fn covers(&self, face: &Patch, p: Point3) -> bool {
        let n = face.normal;
        let (x, y, z) = (n.x.abs(), n.y.abs(), n.z.abs());
        let flat = |q: Point3| {
            if x >= y && x >= z {
                (q.y, q.z)
            } else if y >= z {
                (q.z, q.x)
            } else {
                (q.x, q.y)
            }
        };
        let (px, py) = flat(p);
        let mut inside = false;
        for ring in &face.rings {
            for k in 0..ring.len() {
                let (ax, ay) = flat(self.positions[ring[k]]);
                let (bx, by) = flat(self.positions[ring[(k + 1) % ring.len()]]);
                if (ay > py) != (by > py) && px < (bx - ax) * (py - ay) / (by - ay) + ax {
                    inside = !inside;
                }
            }
        }
        inside
    }
}

fn patch<'a>(
    positions: &[Point3],
    outer: &'a [usize],
    holes: &'a [Vec<usize>],
) -> Option<Patch<'a>> {
    let first = positions[*outer.first()?];
    let mut newell = Vec3::new(0.0, 0.0, 0.0);
    let mut sum = Vec3::new(0.0, 0.0, 0.0);
    for k in 0..outer.len() {
        let a = positions[outer[k]] - first;
        let b = positions[outer[(k + 1) % outer.len()]] - first;
        newell = newell + a.cross(b);
        sum = sum + a;
    }
    let length = newell.length();
    if !(length.is_finite() && length > 0.0) {
        return None;
    }
    let normal = newell * (1.0 / length);
    let center = first + sum * (1.0 / outer.len() as f64);
    let rings: Vec<&[usize]> = std::iter::once(outer)
        .chain(holes.iter().map(Vec::as_slice))
        .collect();
    let mut bounds = Aabb::EMPTY;
    let mut off = 0.0_f64;
    for &v in rings.iter().copied().flatten() {
        bounds.add(positions[v]);
        off = off.max((positions[v] - center).dot(normal).abs());
    }
    Some(Patch {
        rings,
        bounds,
        center,
        normal,
        margin: off + tol::POINT_MERGE,
    })
}

/// Build the tree over `items[start..end]`, reordering them, and return
/// its root's index. Halving keeps the recursion logarithmic.
fn build_tree(
    items: &mut [(Aabb, usize)],
    start: usize,
    end: usize,
    nodes: &mut Vec<(Aabb, Node)>,
) -> usize {
    let mut bounds = Aabb::EMPTY;
    for (b, _) in &items[start..end] {
        bounds.join(b);
    }
    let node = if end - start <= LEAF_ITEMS {
        Node::Leaf { start, end }
    } else {
        let extent = |k: usize| bounds.max[k] - bounds.min[k];
        let axis = (0..3)
            .max_by(|&a, &b| extent(a).total_cmp(&extent(b)))
            .unwrap_or(0);
        let half = (end - start) / 2;
        items[start..end]
            .select_nth_unstable_by(half, |a, b| a.0.middle(axis).total_cmp(&b.0.middle(axis)));
        let children = [
            build_tree(items, start, start + half, nodes),
            build_tree(items, start + half, end, nodes),
        ];
        Node::Split { children }
    };
    nodes.push((bounds, node));
    nodes.len() - 1
}

/// Winding-number magnitude above which a point counts as enclosed by a
/// closed shell. The generalized winding number is ±1 for a point strictly
/// inside a closed oriented shell and 0 strictly outside; the half-integer
/// midpoint discriminates the two robustly (this is a topological threshold,
/// not a length tolerance).
const WINDING_ENCLOSED: f64 = 0.5;

/// A closed shell, indexed to say whether points lie inside it.
pub struct ClosedShell {
    /// The rings' fan triangles.
    triangles: Vec<[Point3; 3]>,
    tree: BoxTree,
    /// Every directed edge is met by as many the other way, so a ray counts
    /// the same crossings whichever way it runs.
    paired: bool,
}

impl ClosedShell {
    /// Index the surface `rings` bound: outer loops, and hole loops wound
    /// against them.
    pub fn new<'a>(positions: &[Point3], rings: impl IntoIterator<Item = &'a [usize]>) -> Self {
        let mut edges: Vec<(usize, usize, bool)> = Vec::new();
        let mut triangles = Vec::new();
        for ring in rings {
            for k in 0..ring.len() {
                let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
                edges.push((a.min(b), a.max(b), a < b));
            }
            for k in 1..ring.len().saturating_sub(1) {
                triangles.push([ring[0], ring[k], ring[k + 1]].map(|i| positions[i]));
            }
        }
        edges.sort_unstable();
        let paired = edges
            .chunk_by(|x, y| (x.0, x.1) == (y.0, y.1))
            .all(|uses| 2 * uses.iter().filter(|u| u.2).count() == uses.len());
        ClosedShell {
            tree: BoxTree::new(triangles.iter().map(|t| Aabb::around(*t))),
            triangles,
            paired,
        }
    }

    /// Whether `p` lies strictly inside, whichever way the shell is wound.
    pub fn encloses(&self, p: Point3) -> bool {
        self.winding(p).abs() > WINDING_ENCLOSED
    }

    /// Generalized winding number of `p`: ±1 strictly inside (sign per
    /// orientation) and 0 strictly outside.
    fn winding(&self, p: Point3) -> f64 {
        /// Directions no modeled edge or face is likely to run along.
        const RAYS: [Vec3; 3] = [
            Vec3::new(0.531_7, 0.327_1, 0.781_3),
            Vec3::new(-0.218_9, 0.871_3, -0.439_7),
            Vec3::new(0.713_9, -0.619_3, -0.326_9),
        ];
        let bounds = self.tree.bounds();
        if !bounds.contains(&Aabb::around([p])) {
            return 0.0;
        }
        if self.paired
            && let Some(crossings) = RAYS.iter().find_map(|&ray| self.crossings(p, ray, &bounds))
        {
            return crossings as f64;
        }
        self.solid_angle(p) / (4.0 * std::f64::consts::PI)
    }

    /// How many times the surface is crossed outward, less inward, on the
    /// way from `p` along `ray`. `None` when the ray passes too near an
    /// edge, or `p` too near a face, to tell.
    fn crossings(&self, p: Point3, ray: Vec3, bounds: &Aabb) -> Option<i64> {
        /// Relative size below which a determinant's sign is not trusted.
        const NOISE: f64 = 1e-12;
        let reach = (0..3)
            .map(|k| bounds.max[k] - bounds.min[k])
            .fold(0.0, f64::max);
        let far = p + ray * (4.0 * reach);
        let pad = 1e-9 * reach;
        let mut total = 0i64;
        let unclear = self.tree.any(
            |b| b.meets_segment(p, far, pad),
            |i| {
                let [u, v, w] = self.triangles[i].map(|q| q - p);
                let (lu, lv, lw) = (u.length(), v.length(), w.length());
                // Which side of each edge the ray passes, as a sign.
                let sides = [(u, v, lu * lv), (v, w, lv * lw), (w, u, lw * lu)].map(|(a, b, s)| {
                    let d = ray.dot(a.cross(b));
                    if d.abs() > NOISE * s {
                        d.signum()
                    } else if d.is_nan() {
                        f64::NAN
                    } else {
                        0.0
                    }
                });
                if sides.contains(&1.0) && sides.contains(&-1.0) {
                    return false; // passes beside it
                }
                if sides.iter().any(|&s| s == 0.0 || s.is_nan()) {
                    return true;
                }
                let depth = u.dot(v.cross(w));
                if depth.is_nan() || depth.abs() <= NOISE * lu * lv * lw {
                    return true;
                }
                if depth.signum() == sides[0] {
                    total += sides[0] as i64;
                }
                false
            },
        );
        (!unclear).then_some(total)
    }

    /// The signed solid angle the triangles subtend at `p` (Van
    /// Oosterom–Strackee). It needs no ray, so nothing to miss an edge by.
    fn solid_angle(&self, p: Point3) -> f64 {
        let mut total = 0.0;
        for t in &self.triangles {
            let [a, b, c] = t.map(|q| q - p);
            let (la, lb, lc) = (a.length(), b.length(), c.length());
            let det = a.dot(b.cross(c));
            let denom = la * lb * lc + a.dot(b) * lc + b.dot(c) * la + c.dot(a) * lb;
            total += 2.0 * trig::atan2(det, denom);
        }
        total
    }
}

#[cfg(test)]
mod specs {
    use super::*;

    type Mesh = (Vec<Point3>, Vec<Vec<usize>>);

    fn cuboid(min: [f64; 3], max: [f64; 3]) -> Mesh {
        let at = |i: usize| {
            Point3::new(
                if [1, 2, 5, 6].contains(&i) {
                    max[0]
                } else {
                    min[0]
                },
                if [2, 3, 6, 7].contains(&i) {
                    max[1]
                } else {
                    min[1]
                },
                if i >= 4 { max[2] } else { min[2] },
            )
        };
        let faces = [
            [0, 3, 2, 1],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [1, 2, 6, 5],
            [2, 3, 7, 6],
            [3, 0, 4, 7],
        ];
        (
            (0..8).map(at).collect(),
            faces.iter().map(|f| f.to_vec()).collect(),
        )
    }

    fn surface(m: &Mesh) -> ShellSurface<'_> {
        ShellSurface::new(&m.0, m.1.iter().map(|f| (f.as_slice(), &[][..])))
    }

    fn cross(a: &Mesh, b: &Mesh) -> bool {
        let (a, b) = (surface(a), surface(b));
        assert_eq!(a.crosses(&b), b.crosses(&a), "the question is symmetric");
        a.crosses(&b)
    }

    /// A U, 3 wide, 3 high and 1 deep, its slot 1 wide and 2 high.
    fn u_shape() -> Mesh {
        let outline = [
            [0.0, 0.0],
            [3.0, 0.0],
            [3.0, 3.0],
            [2.0, 3.0],
            [2.0, 1.0],
            [1.0, 1.0],
            [1.0, 3.0],
            [0.0, 3.0],
        ];
        let n = outline.len();
        let positions = [1.0, 0.0]
            .iter()
            .flat_map(|&y| outline.map(|[x, z]| Point3::new(x, y, z)))
            .collect();
        let mut faces = vec![(0..n).rev().collect(), (n..2 * n).collect()];
        faces.extend((0..n).map(|i| {
            let j = (i + 1) % n;
            vec![i, j, n + j, n + i]
        }));
        (positions, faces)
    }

    proptest::proptest! {
        /// The ray count is the winding number: the same answer as the sum
        /// of solid angles, on, beside and away from edges and faces.
        #[test]
        fn rays_and_solid_angles_agree(
            at in proptest::array::uniform3(-2i32..14),
            off in proptest::array::uniform3(-1.0..1.0f64),
            nudge in proptest::sample::select(vec![0.0, 1e-7, 0.1]),
        ) {
            let (positions, faces) = u_shape();
            let shell = ClosedShell::new(&positions, faces.iter().map(Vec::as_slice));
            proptest::prop_assert!(shell.paired);
            let c = [0, 1, 2].map(|k| f64::from(at[k]) * 0.25 + off[k] * nudge);
            let p = Point3::new(c[0], c[1], c[2]);
            let exact = shell.solid_angle(p) / (4.0 * std::f64::consts::PI);
            if (exact.abs() - exact.abs().round()).abs() < 1e-6 {
                proptest::prop_assert_eq!(shell.winding(p).abs().round(), exact.abs().round());
            }
            let inside = [0.0, 1.0, 2.0].iter().zip([1.0, 2.0, 3.0]).enumerate().any(|(i, (&a, b))| {
                let top = if i == 1 { 1.0 } else { 3.0 };
                let within = |v: f64, lo: f64, hi: f64| v > lo + 1e-9 && v < hi - 1e-9;
                within(c[0], a, b) && within(c[1], 0.0, 1.0) && within(c[2], 0.0, top)
            });
            if inside {
                proptest::prop_assert!(shell.encloses(p));
            }
        }
    }

    #[test]
    fn a_box_is_found_in_the_boxes_around_it() {
        let cube =
            |lo: f64, hi: f64| Aabb::around([Point3::new(lo, lo, lo), Point3::new(hi, hi, hi)]);
        let tree = BoxTree::new((0..40).map(|i| cube(-f64::from(i), f64::from(i))));
        assert_eq!(
            tree.containing(&cube(-36.5, 36.5)),
            (37..40).collect::<Vec<_>>()
        );
        assert_eq!(tree.containing(&cube(-39.0, 39.0)), [39]);
        assert!(BoxTree::new([]).containing(&cube(0.0, 1.0)).is_empty());
    }

    #[test]
    fn a_nested_box_does_not_cross_and_a_straddling_one_does() {
        let outer = cuboid([0.0; 3], [3.0; 3]);
        assert!(!cross(&outer, &cuboid([1.0; 3], [2.0; 3])));
        assert!(!cross(&outer, &cuboid([5.0; 3], [6.0; 3])));
        assert!(cross(&outer, &cuboid([1.0; 3], [2.0, 2.0, 4.0])));
    }

    #[test]
    fn a_box_sharing_a_wall_only_touches() {
        let outer = cuboid([0.0; 3], [3.0; 3]);
        assert!(!cross(&outer, &cuboid([0.0, 1.0, 1.0], [1.0, 2.0, 2.0])));
        assert!(!cross(&outer, &cuboid([3.0, 1.0, 1.0], [4.0, 2.0, 2.0])));
    }

    /// A post through a hole in a plate touches no material.
    #[test]
    fn a_post_in_a_hole_does_not_cross_the_plate() {
        let mut plate: Mesh = (
            [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]]
                .iter()
                .chain(&[[1.0, 1.0], [1.0, 3.0], [3.0, 3.0], [3.0, 1.0]])
                .map(|p| Point3::new(p[0], p[1], 0.0))
                .collect(),
            vec![vec![0, 1, 2, 3]],
        );
        let post = cuboid([1.5, 1.5, -1.0], [2.5, 2.5, 1.0]);
        assert!(cross(&plate, &post), "a whole plate is pierced");
        let hole = vec![vec![4, 5, 6, 7]];
        let holed = ShellSurface::new(
            &plate.0,
            plate.1.iter().map(|f| (f.as_slice(), hole.as_slice())),
        );
        assert!(!holed.crosses(&surface(&post)));
        plate.1.clear();
        assert!(!cross(&plate, &post), "no faces, nothing to cross");
    }
}
