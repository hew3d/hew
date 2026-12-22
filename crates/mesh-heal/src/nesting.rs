//! Whether two shells' surfaces cut through each other.
//!
//! A shell can have every vertex inside another and still not lie inside
//! it: a bar whose ends sit in the two prongs of a U crosses the gap
//! between them. A caller that takes one shell for another's cavity asks
//! [`ShellSurface::crosses`] after its vertex test.

use kernel::{Point3, Vec3, tol};

/// Faces per leaf of the box tree.
const LEAF_FACES: usize = 8;

/// An axis-aligned box.
#[derive(Debug, Clone, Copy)]
struct Aabb {
    min: [f64; 3],
    max: [f64; 3],
}

impl Aabb {
    const EMPTY: Aabb = Aabb {
        min: [f64::INFINITY; 3],
        max: [f64::NEG_INFINITY; 3],
    };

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

    fn middle(&self, axis: usize) -> f64 {
        0.5 * self.min[axis] + 0.5 * self.max[axis]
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

enum Node {
    Leaf { start: usize, end: usize },
    Split { children: [usize; 2] },
}

/// A shell's faces, indexed for [`ShellSurface::crosses`].
pub struct ShellSurface<'a> {
    positions: &'a [Point3],
    patches: Vec<Patch<'a>>,
    bounds: Aabb,
    /// Box tree over `patches`; the root is the last node.
    nodes: Vec<(Aabb, Node)>,
}

impl<'a> ShellSurface<'a> {
    /// Index the faces given as (outer loop, hole loops) into `positions`.
    /// A face with no plane is left out.
    pub fn new(
        positions: &'a [Point3],
        faces: impl IntoIterator<Item = (&'a [usize], &'a [Vec<usize>])>,
    ) -> Self {
        let mut patches: Vec<Patch<'a>> = faces
            .into_iter()
            .filter_map(|(outer, holes)| patch(positions, outer, holes))
            .collect();
        let mut nodes = Vec::new();
        let mut bounds = Aabb::EMPTY;
        if !patches.is_empty() {
            let count = patches.len();
            build_tree(&mut patches, 0, count, &mut nodes);
            bounds = nodes[nodes.len() - 1].0;
        }
        ShellSurface {
            positions,
            patches,
            bounds,
            nodes,
        }
    }

    /// Whether an edge of either shell passes through a face of the other.
    /// Surfaces that only touch do not cross.
    pub fn crosses(&self, other: &ShellSurface) -> bool {
        self.pierced_by(other) || other.pierced_by(self)
    }

    /// Whether an edge of `other` passes through a face of this shell.
    fn pierced_by(&self, other: &ShellSurface) -> bool {
        other.any_meeting(&self.bounds, |patch| {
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
        let Some(root) = self.nodes.len().checked_sub(1) else {
            return false;
        };
        let mut stack = vec![root];
        while let Some(at) = stack.pop() {
            let (bounds, node) = &self.nodes[at];
            if !bounds.meets(span) {
                continue;
            }
            match node {
                Node::Split { children } => stack.extend(children),
                Node::Leaf { start, end } => {
                    if self.patches[*start..*end]
                        .iter()
                        .any(|p| p.bounds.meets(span) && test(p))
                    {
                        return true;
                    }
                }
            }
        }
        false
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

/// Build the tree over `patches[start..end]`, reordering them, and return
/// its root's index. Halving keeps the recursion logarithmic.
fn build_tree(
    patches: &mut [Patch],
    start: usize,
    end: usize,
    nodes: &mut Vec<(Aabb, Node)>,
) -> usize {
    let mut bounds = Aabb::EMPTY;
    for p in &patches[start..end] {
        bounds.join(&p.bounds);
    }
    let node = if end - start <= LEAF_FACES {
        Node::Leaf { start, end }
    } else {
        let extent = |k: usize| bounds.max[k] - bounds.min[k];
        let axis = (0..3)
            .max_by(|&a, &b| extent(a).total_cmp(&extent(b)))
            .unwrap_or(0);
        let half = (end - start) / 2;
        patches[start..end].select_nth_unstable_by(half, |a, b| {
            a.bounds.middle(axis).total_cmp(&b.bounds.middle(axis))
        });
        let children = [
            build_tree(patches, start, start + half, nodes),
            build_tree(patches, start + half, end, nodes),
        ];
        Node::Split { children }
    };
    nodes.push((bounds, node));
    nodes.len() - 1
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
