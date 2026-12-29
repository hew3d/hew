//! Hidden-line removal for printed and exported line drawings
//! (docs/design/printing.md §7b).
//!
//! Given tessellated, posed solids and a camera, `line_drawing` returns the
//! line work a draftsperson would ink: every **hard** edge, the
//! **silhouettes** of curved walls (soft facet seams where the surface turns
//! away from the viewer), and the **section-cut outline** where an active
//! section plane slices geometry — each split into its visible pieces (and,
//! on request, its hidden pieces, for dashed hidden-line drawings). Output is
//! 2D, in view-plane metres, y up, origin at the camera target, so a caller
//! at drawing scale `r` (paper/model) multiplies by `r` and is on paper.
//!
//! Approach (analytic, not raster): project everything to the view plane;
//! for each candidate segment gather the triangles whose projected bounding
//! box overlaps it (uniform grid), clip the segment's parameter range against
//! the triangle's 2D footprint, and inside that range compare the segment's
//! depth with the occluder plane's depth — both are linear in the projected
//! parameter (parallel: depth itself; perspective: 1/depth, the classic
//! perspective-correct interpolation), so a hidden run is a single sub-interval
//! found by one root. A segment lying ON an occluder's plane (its own face, a
//! coplanar neighbour, the shared face of two touching solids) is never hidden
//! by it: "behind" means behind by more than a depth tolerance proportional
//! to the scene size. Hidden intervals are unioned and subtracted.
//!
//! Determinism: f64 arithmetic in a fixed traversal order; tolerances are the
//! named constants below. Every input triangle counts against a
//! candidate×occluder budget, so a pathological model returns
//! `HlrError::TooComplex` instead of spinning. A caller that prints a bitmap
//! instead ([`Options::bitmap_fallback`]) gives up sooner: the walk over the
//! grid counts too, the grid's memory is capped, and a model over
//! `MAX_TRIANGLES` returns `HlrError::TooManyTriangles` before anything is
//! allocated for it.
//!
//! Kernel purity (DEVELOPMENT.md rule 1): depends on `kernel` and
//! `tessellate` only. Which items to draw — hidden nodes, hidden tags, a
//! Scene's leaf sets — is the caller's decision (softrender's
//! `document_items_hiding` already resolves it for snapshots).

pub mod drawn;
pub mod svg;

use kernel::{Point3, Transform, Vec3};
use tessellate::RenderMesh;

/// One drawable: a tessellated mesh at a pose, tagged with the stable id its
/// segments report.
pub struct Item<'a> {
    pub mesh: &'a RenderMesh,
    pub pose: Transform,
    pub sid: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Projection {
    /// Orthographic along the view direction (the drawing-scale case).
    Parallel,
    /// Perspective from `eye`; output coordinates are on the plane through
    /// `target` perpendicular to the view direction.
    Perspective,
}

/// A view: eye, target, up, projection (same shape as softrender's camera).
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    pub eye: Point3,
    pub target: Point3,
    pub up: Vec3,
    pub projection: Projection,
}

/// A section cut: the side `normal` points toward is REMOVED (the viewport's
/// convention — lowering a horizontal section removes the top and exposes
/// the interior below); points with `(p - origin) · normal <= 0` are kept.
#[derive(Debug, Clone, Copy)]
pub struct Section {
    pub origin: Point3,
    pub normal: Vec3,
}

#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub section: Option<Section>,
    /// Also return the hidden pieces (kind `Hidden`) for dashed hidden lines.
    pub include_hidden: bool,
    /// Also return non-silhouette soft facet seams (kind `Soft`).
    pub include_soft: bool,
    /// Maximum candidate×occluder pair tests before `TooComplex`. The tests
    /// of an item with no triangles (a drawn line) count only with
    /// `bitmap_fallback`.
    pub budget: u64,
    /// The caller prints a bitmap when there is no drawing, so a huge model
    /// is given up early: over [`MAX_TRIANGLES`], or once the walk over the
    /// acceleration grid passes the budget. Off, as for an SVG export, which
    /// has nothing to fall back to, only the solids' own pairs refuse.
    pub bitmap_fallback: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            section: None,
            include_hidden: false,
            include_soft: false,
            budget: DEFAULT_BUDGET,
            bitmap_fallback: false,
        }
    }
}

/// Default pair budget: comfortably above a room-sized furniture model
/// (~50k edges × ~200 nearby triangles), well below anything that hangs.
pub const DEFAULT_BUDGET: u64 = 40_000_000;

/// The most triangles a line drawing with a bitmap to fall back to takes
/// ([`Options::bitmap_fallback`]). Each costs several hundred bytes while the
/// drawing is made, so a larger model is answered
/// [`HlrError::TooManyTriangles`] before any of that is allocated.
pub const MAX_TRIANGLES: u64 = 1_000_000;

/// The most entries (triangle, cell) the acceleration grid holds: 64 MB of
/// indices. Long diagonal triangles each cover many cells; past this the grid
/// is made coarser until it fits. A coarser grid finds more pairs to test, so
/// it applies only with [`Options::bitmap_fallback`].
const MAX_GRID_ENTRIES: u64 = 16_000_000;

/// Grid cells and entries read per unit of the pair budget: reading one is
/// that much cheaper than testing a pair.
const GRID_READS_PER_PAIR: u64 = 16;

/// Depth tolerance as a fraction of the scene's projected diagonal: a
/// segment counts as hidden only when it lies deeper than the occluder by
/// more than this. `tessellate` positions are `f32` (≈1e-7 relative), so 1e-5
/// leaves two decades of margin for a coplanar edge on its own face while
/// still resolving any step a printer could show.
pub const DEPTH_TOL_REL: f64 = 1e-5;
/// Projected pieces shorter than this fraction of the diagonal are dropped,
/// and a hidden run that ends within it of a segment's end is snapped to the
/// end. This is where the depth tolerance would otherwise leave slivers: an
/// edge disappearing behind a face at a shared vertex is "not yet deeper
/// than the tolerance" for its first few tolerances of length. 5e-5 of the
/// diagonal is 50 µm on a metre — a tenth of the finest printed stroke.
pub const MIN_PIECE_REL: f64 = 5e-5;
/// Projected triangles with less area than (diagonal × this)² are edge-on and
/// occlude nothing.
pub const MIN_AREA_REL: f64 = 1e-6;
/// A segment within this fraction of an occluder's largest coordinate (as
/// magnified by perspective) of its footprint edge is on that edge, split from it by rounding: the camera's, a
/// pose's, or `tessellate`'s `f32` positions. A billionth of the diagonal is
/// the least, for the camera's own rounding about a part at the origin.
/// Far tighter than [`DEPTH_TOL_REL`], because past a silhouette it decides
/// what a face hides, and there a fraction of a micrometer is a real offset.
pub const ON_EDGE_REL: f64 = f32::EPSILON as f64;
/// Perspective near plane, as a fraction of the eye–target distance.
pub const NEAR_REL: f64 = 1e-3;
/// A vertex lies ON the section plane when its distance from it is within
/// this fraction of the scene's largest absolute coordinate. `tessellate`
/// positions are `f32` while the plane is `f64`, so a face the plane was
/// placed on scatters about it by f32 rounding (≈6e-8 relative per
/// coordinate); sixteen f32 epsilons cover that with margin and are far
/// below any step a printer could show.
pub const SECTION_TOL_REL: f64 = 16.0 * f32::EPSILON as f64;

/// What kind of line a segment is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A hard edge (every real edge except curved-wall facet seams).
    Hard,
    /// A soft seam where the curved wall turns away from the viewer.
    Silhouette,
    /// A soft seam that is not a silhouette (only with `include_soft`).
    Soft,
    /// Where the section plane cuts a face.
    Section,
    /// A hidden piece of any of the above (only with `include_hidden`).
    Hidden,
}

/// A visible (or hidden) piece of line, view-plane metres, y up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seg {
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub kind: Kind,
    pub sid: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LineDrawing {
    pub segs: Vec<Seg>,
    /// Bounding box of every returned segment (min, max), or None when empty.
    pub bounds: Option<([f64; 2], [f64; 2])>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HlrError {
    /// More candidate×occluder tests than the budget allows.
    TooComplex { pairs: u64, budget: u64 },
    /// More triangles than [`MAX_TRIANGLES`], with
    /// [`Options::bitmap_fallback`] only. Callers treat it as
    /// [`HlrError::TooComplex`].
    TooManyTriangles { triangles: u64, limit: u64 },
    /// Eye on the target, or up parallel to the view direction with no
    /// perpendicular to fall back to.
    DegenerateCamera,
}

impl std::fmt::Display for HlrError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HlrError::TooComplex { pairs, budget } => {
                write!(
                    f,
                    "line drawing too complex: {pairs} candidate/occluder pairs (budget {budget})"
                )
            }
            HlrError::TooManyTriangles { triangles, limit } => {
                write!(
                    f,
                    "line drawing too complex: {triangles} triangles (limit {limit})"
                )
            }
            HlrError::DegenerateCamera => write!(f, "degenerate camera"),
        }
    }
}

impl std::error::Error for HlrError {}

// ---------------------------------------------------------------- frame

/// The camera frame: orthonormal `right`/`upv`/`dir` and the eye→target
/// distance. `project` maps world points to (x, y, z) where x/y are
/// view-plane metres about the target and z is the depth along `dir` FROM THE
/// EYE for perspective (so 1/z is the perspective-correct interpolant) and
/// from the target plane for parallel.
#[derive(Debug, Clone, Copy)]
struct Frame {
    eye: Point3,
    target: Point3,
    right: Vec3,
    upv: Vec3,
    dir: Vec3,
    /// Eye→target distance (perspective's projection-plane distance).
    dist: f64,
    perspective: bool,
}

/// A world point in the camera frame.
#[derive(Debug, Clone, Copy)]
struct V {
    /// View-plane coords (metres about the target) — for perspective these
    /// are the *unprojected* offsets; use `px()`/`py()` for the projection.
    x: f64,
    y: f64,
    /// Depth: perspective — distance from the eye along `dir`; parallel —
    /// signed distance from the target plane along `dir`.
    z: f64,
}

/// The view-plane basis `(right, up)` of a view along the unit vector `dir`:
/// the one rule the line drawing and the pages laid out around it share.
///
/// Only the direction of `up` matters, not its length. An `up` that names no
/// direction across the view (parallel to `dir`, zero, or with a non-finite
/// component) takes world +X as "right" (else +Y when the view runs along X),
/// orthogonalized against `dir`: the same rule the app's print pass uses, so
/// vector and raster pages agree.
pub fn view_basis(dir: Vec3, up: Vec3) -> (Vec3, Vec3) {
    // Bring the largest component to 1 first: the squares in `length`
    // overflow for a long vector (from about 1e154), and a short one would
    // fail the parallel test below. Divided, not multiplied by the
    // reciprocal, which overflows for the smallest numbers.
    let longest = up.x.abs().max(up.y.abs()).max(up.z.abs());
    let up = if longest > 0.0 && longest.is_finite() {
        Vec3::new(up.x / longest, up.y / longest, up.z / longest)
    } else {
        up
    };
    let mut right = cross(dir, up);
    let len = right.length();
    if len.is_nan() || len < 1e-9 {
        let seed = if dir.x.abs() < 0.9 {
            Vec3::new(1.0, 0.0, 0.0)
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        };
        right = seed - dir * dot(seed, dir);
    }
    let right = right * (1.0 / right.length());
    (right, cross(right, dir))
}

impl Frame {
    fn new(cam: &Camera) -> Result<Frame, HlrError> {
        let to_target = cam.target - cam.eye;
        let dist = to_target.length();
        if dist <= 0.0 || !dist.is_finite() {
            return Err(HlrError::DegenerateCamera);
        }
        let dir = to_target * (1.0 / dist);
        let (right, upv) = view_basis(dir, cam.up);
        Ok(Frame {
            eye: cam.eye,
            target: cam.target,
            right,
            upv,
            dir,
            dist,
            perspective: cam.projection == Projection::Perspective,
        })
    }

    fn view(&self, p: Point3) -> V {
        let rel = p - self.target;
        let x = dot(rel, self.right);
        let y = dot(rel, self.upv);
        let d = dot(rel, self.dir);
        let z = if self.perspective { d + self.dist } else { d };
        V { x, y, z }
    }

    /// Projected view-plane coordinates (metres about the target).
    #[inline]
    fn proj(&self, v: &V) -> [f64; 2] {
        if self.perspective {
            let s = self.dist / v.z;
            [v.x * s, v.y * s]
        } else {
            [v.x, v.y]
        }
    }

    /// The depth metric that is linear along a projected segment: z for
    /// parallel, -dist/z for perspective. Larger = farther.
    #[inline]
    fn metric(&self, z: f64) -> f64 {
        if self.perspective { -self.dist / z } else { z }
    }
}

#[inline]
fn dot(a: Vec3, b: Vec3) -> f64 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

#[inline]
fn cross(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}

// ------------------------------------------------------------ geometry

/// A world-space triangle after posing (and section clipping).
#[derive(Debug, Clone, Copy)]
struct Tri {
    a: Point3,
    b: Point3,
    c: Point3,
}

/// A candidate line in world space.
#[derive(Debug, Clone, Copy)]
struct Cand {
    a: Point3,
    b: Point3,
    kind: Kind,
    sid: u64,
    /// From an item with no triangles: a drawn line, not a solid's.
    drawn: bool,
}

/// A projected occluder: 2D footprint + plane in the frame's (x, y, metric)
/// space, where metric is linear over the footprint.
#[derive(Debug, Clone, Copy)]
struct Occ {
    p: [[f64; 2]; 3],
    /// Bounding box of the footprint.
    min: [f64; 2],
    max: [f64; 2],
    /// Metric as an affine function of projected (x, y): m = k0 + kx·x + ky·y.
    k0: f64,
    kx: f64,
    ky: f64,
    /// Plane in world space for the "segment lies on the plane" test.
    n: Vec3,
    /// n · p for points on the plane.
    c: f64,
    /// The triangle's corners in world space.
    w: [Point3; 3],
    /// The metric at each footprint corner.
    m: [f64; 3],
    /// The largest absolute world coordinate of the corners.
    reach: f64,
    /// Winding sign of the 2D footprint (+1 CCW, -1 CW).
    sign: f64,
    /// Per footprint edge (`p[e]` to `p[e + 1]`): whether a coplanar
    /// triangle continues the surface across it. Only such an edge is given
    /// the rounding slack of the footprint clip: past it this triangle's
    /// plane is the neighbor's own depth, while past a silhouette or a
    /// crease it is not the depth of anything. A coplanar triangle on the
    /// same side of the edge does not count, and the edge then clips exactly.
    /// One whose vertices do not match bit for bit (the next part in a row)
    /// is found per segment, by its plane ([`joint_cover`]).
    shared_flat: [bool; 3],
}

/// Triangles by world edge (sorted endpoint bits): (triangle index, index
/// of the vertex opposite that edge).
type EdgeTris = std::collections::BTreeMap<WorldEdgeKey, Vec<(usize, usize)>>;

/// A world edge by the exact bits of its endpoints, in either direction.
type WorldEdgeKey = ([u64; 3], [u64; 3]);

fn world_edge_key(a: Point3, b: Point3) -> WorldEdgeKey {
    // `+ 0.0` turns -0.0 into 0.0 so the two zeros share a key.
    let bits = |p: Point3| {
        [
            (p.x + 0.0).to_bits(),
            (p.y + 0.0).to_bits(),
            (p.z + 0.0).to_bits(),
        ]
    };
    let (a, b) = (bits(a), bits(b));
    if a <= b { (a, b) } else { (b, a) }
}

fn tri_normal(t: &Tri) -> Vec3 {
    cross(t.b - t.a, t.c - t.a)
}

/// A world-space triangle cut to `view z > clip_z` (`zs` are its vertices'
/// view depths): 0, 1 or 2 triangles. Linear interpolation of world points
/// along an edge matches the camera's affine map, so the cut is exact.
fn clip_tri_near(t: &Tri, zs: [f64; 3], clip_z: f64) -> Vec<Tri> {
    let pts = [t.a, t.b, t.c];
    let mut poly: Vec<Point3> = Vec::with_capacity(4);
    for i in 0..3 {
        let j = (i + 1) % 3;
        let (in_i, in_j) = (zs[i] > clip_z, zs[j] > clip_z);
        if in_i {
            poly.push(pts[i]);
        }
        if in_i != in_j {
            let f = (clip_z - zs[i]) / (zs[j] - zs[i]);
            poly.push(pts[i] + (pts[j] - pts[i]) * f);
        }
    }
    match poly.len() {
        3 => vec![Tri {
            a: poly[0],
            b: poly[1],
            c: poly[2],
        }],
        4 => vec![
            Tri {
                a: poly[0],
                b: poly[1],
                c: poly[2],
            },
            Tri {
                a: poly[0],
                b: poly[2],
                c: poly[3],
            },
        ],
        _ => Vec::new(),
    }
}

/// A world-space segment cut to `view z > clip_z`, or `None` if wholly behind.
fn clip_seg_near(a: Point3, b: Point3, za: f64, zb: f64, clip_z: f64) -> Option<(Point3, Point3)> {
    match (za > clip_z, zb > clip_z) {
        (true, true) => Some((a, b)),
        (true, false) => Some((a, a + (b - a) * ((clip_z - za) / (zb - za)))),
        (false, true) => Some((a + (b - a) * ((clip_z - za) / (zb - za)), b)),
        (false, false) => None,
    }
}

/// Liang–Barsky: the parameter range `[t0, t1]` of the 2D segment `a → b`
/// that lies inside the box, or `None` if none does.
fn clip_params_to_window(
    a: [f64; 2],
    b: [f64; 2],
    min: [f64; 2],
    max: [f64; 2],
) -> Option<(f64, f64)> {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for k in 0..2 {
        let d = b[k] - a[k];
        for (p, q) in [(-d, a[k] - min[k]), (d, max[k] - a[k])] {
            if p == 0.0 {
                if q < 0.0 {
                    return None;
                }
            } else {
                let r = q / p;
                if p < 0.0 {
                    t0 = t0.max(r);
                } else {
                    t1 = t1.min(r);
                }
                if t0 > t1 {
                    return None;
                }
            }
        }
    }
    Some((t0, t1))
}

/// Signed distance of `p` from the section plane, snapped to exactly zero
/// within `tol` (see `SECTION_TOL_REL`).
fn section_dist(p: Point3, sec: &Section, tol: f64) -> f64 {
    let d = dot(p - sec.origin, sec.normal);
    if d.abs() <= tol { 0.0 } else { d }
}

/// The on-plane tolerance of a section for a scene whose largest absolute
/// coordinate is `scale`.
fn section_tol(sec: &Section, scale: f64) -> f64 {
    let o = sec.origin;
    let scale = scale.max(o.x.abs()).max(o.y.abs()).max(o.z.abs());
    scale * SECTION_TOL_REL * sec.normal.length()
}

/// Clip a triangle to the kept half-space of a section (`(p - o)·n <= 0`,
/// with vertices within `tol` of the plane counted as on it). Returns 0, 1,
/// or 2 triangles plus the cut segment (where the plane crosses the
/// triangle, or runs along its edge with the rest removed). A triangle with
/// no vertex beyond the plane is kept whole and cuts nothing.
fn clip_tri(t: &Tri, sec: &Section, tol: f64) -> (Vec<Tri>, Option<(Point3, Point3)>) {
    let pts = [t.a, t.b, t.c];
    let ds = [
        section_dist(t.a, sec, tol),
        section_dist(t.b, sec, tol),
        section_dist(t.c, sec, tol),
    ];
    if ds.iter().all(|&d| d <= 0.0) {
        return (vec![*t], None);
    }
    if ds.iter().all(|&d| d > 0.0) {
        return (Vec::new(), None);
    }
    // Walk the polygon, emitting kept vertices and strict edge crossings;
    // the cut runs through the crossings and the vertices on the plane.
    let mut poly: Vec<Point3> = Vec::with_capacity(4);
    let mut cut: Vec<Point3> = Vec::with_capacity(2);
    for i in 0..3 {
        let j = (i + 1) % 3;
        let (pi, pj) = (pts[i], pts[j]);
        let (di, dj) = (ds[i], ds[j]);
        if di <= 0.0 {
            poly.push(pi);
        }
        if di == 0.0 {
            cut.push(pi);
        }
        if (di < 0.0 && dj > 0.0) || (di > 0.0 && dj < 0.0) {
            let t = di / (di - dj);
            let x = pi + (pj - pi) * t;
            poly.push(x);
            cut.push(x);
        }
    }
    let mut out = Vec::with_capacity(2);
    if poly.len() >= 3 {
        out.push(Tri {
            a: poly[0],
            b: poly[1],
            c: poly[2],
        });
        if poly.len() == 4 {
            out.push(Tri {
                a: poly[0],
                b: poly[2],
                c: poly[3],
            });
        }
    }
    let seg = if cut.len() == 2 {
        Some((cut[0], cut[1]))
    } else {
        None
    };
    (out, seg)
}

/// Clip a candidate segment to the kept half-space (same on-plane rule as
/// `clip_tri`).
fn clip_seg(a: Point3, b: Point3, sec: &Section, tol: f64) -> Option<(Point3, Point3)> {
    let da = section_dist(a, sec, tol);
    let db = section_dist(b, sec, tol);
    match (da <= 0.0, db <= 0.0) {
        (true, true) => Some((a, b)),
        (false, false) => None,
        (true, false) => {
            let t = da / (da - db);
            Some((a, a + (b - a) * t))
        }
        (false, true) => {
            let t = da / (da - db);
            Some((a + (b - a) * t, b))
        }
    }
}

// ------------------------------------------------------------- grid

struct Grid {
    min: [f64; 2],
    inv_cell: f64,
    nx: usize,
    ny: usize,
    cells: Vec<Vec<u32>>,
}

impl Grid {
    fn new(occs: &[Occ], max_entries: u64) -> Grid {
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for o in occs {
            for k in 0..2 {
                min[k] = min[k].min(o.min[k]);
                max[k] = max[k].max(o.max[k]);
            }
        }
        if occs.is_empty() || !min[0].is_finite() {
            return Grid {
                min: [0.0, 0.0],
                inv_cell: 1.0,
                nx: 1,
                ny: 1,
                cells: vec![Vec::new()],
            };
        }
        let w = (max[0] - min[0]).max(1e-12);
        let h = (max[1] - min[1]).max(1e-12);
        // Aim for ~4 triangles per cell, capped so the grid stays small, and
        // coarser while the triangles would fill too many cells. At one cell
        // each triangle has one entry.
        let mut n = ((occs.len() as f64 / 4.0).sqrt().ceil() as usize).clamp(1, 512);
        let mut grid = loop {
            let cell = (w.max(h)) / n as f64;
            let grid = Grid {
                min,
                inv_cell: 1.0 / cell,
                nx: ((w / cell).ceil() as usize).clamp(1, 1024),
                ny: ((h / cell).ceil() as usize).clamp(1, 1024),
                cells: Vec::new(),
            };
            let entries: u64 = occs
                .iter()
                .map(|o| {
                    let (x0, y0, x1, y1) = grid.span(o.min, o.max);
                    ((x1 - x0 + 1) * (y1 - y0 + 1)) as u64
                })
                .sum();
            if n == 1 || entries <= max_entries {
                break grid;
            }
            n /= 2;
        };
        let mut cells = vec![Vec::new(); grid.nx * grid.ny];
        for (i, o) in occs.iter().enumerate() {
            let (x0, y0, x1, y1) = grid.span(o.min, o.max);
            for cy in y0..=y1 {
                for cx in x0..=x1 {
                    cells[cy * grid.nx + cx].push(i as u32);
                }
            }
        }
        grid.cells = cells;
        grid
    }

    /// The cells a box covers: first column and row, last column and row.
    fn span(&self, min: [f64; 2], max: [f64; 2]) -> (usize, usize, usize, usize) {
        (
            cell_index(min[0], self.min[0], self.inv_cell, self.nx),
            cell_index(min[1], self.min[1], self.inv_cell, self.ny),
            cell_index(max[0], self.min[0], self.inv_cell, self.nx),
            cell_index(max[1], self.min[1], self.inv_cell, self.ny),
        )
    }

    /// Add each occluder index near the box that `stamp_id` has not marked
    /// yet. Returns how many cells and entries it read; it stops early past
    /// `max_reads`.
    fn query(
        &self,
        min: [f64; 2],
        max: [f64; 2],
        stamp: &mut [u32],
        stamp_id: u32,
        out: &mut Vec<u32>,
        max_reads: u64,
    ) -> u64 {
        let (x0, y0, x1, y1) = self.span(min, max);
        let mut reads = 0u64;
        for cy in y0..=y1 {
            for cx in x0..=x1 {
                let cell = &self.cells[cy * self.nx + cx];
                reads += 1 + cell.len() as u64;
                if reads > max_reads {
                    return reads;
                }
                for &i in cell {
                    if stamp[i as usize] != stamp_id {
                        stamp[i as usize] = stamp_id;
                        out.push(i);
                    }
                }
            }
        }
        reads
    }
}

#[inline]
fn cell_index(v: f64, min: f64, inv_cell: f64, n: usize) -> usize {
    let i = ((v - min) * inv_cell).floor();
    if i.is_nan() || i < 0.0 {
        0
    } else {
        (i as usize).min(n - 1)
    }
}

// ---------------------------------------------------------- footprints

/// The parameter range of the projected segment `pa → pb` inside `o`'s
/// footprint, or `None` if none is.
///
/// Across an edge marked in `slack`, one that another occluder in the same
/// plane continues or one the segment runs along ([`runs_along`]), a segment with both ends within `tol` of the edge line,
/// or inside it, satisfies the edge whole: a line projecting onto that edge
/// is then covered by both despite rounding, while a segment crossing the
/// edge is still cut at the exact crossing. Any other edge is exact: past a
/// silhouette or a crease this plane extrapolated is not the surface, and a
/// segment just outside it is not behind it.
fn clip_to_footprint(
    o: &Occ,
    slack: [bool; 3],
    pa: [f64; 2],
    pb: [f64; 2],
    tol: f64,
) -> Option<(f64, f64)> {
    let (mut s0, mut s1) = (0.0f64, 1.0f64);
    for (e, slack) in slack.into_iter().enumerate() {
        // Half-plane: f(s) = fa + (fb - fa) s >= 0 is inside.
        let (fa, fb, len) = edge_sides(o, e, pa, pb);
        let limit = if slack { -tol * len } else { 0.0 };
        if fa >= limit && fb >= limit {
            continue;
        }
        if fa < 0.0 && fb < 0.0 {
            return None;
        }
        let root = fa / (fa - fb);
        if fa < 0.0 {
            s0 = s0.max(root);
        } else {
            s1 = s1.min(root);
        }
        if s0 >= s1 {
            return None;
        }
    }
    Some((s0, s1))
}

/// Which side of footprint edge `e` two points lie on, as distances scaled
/// by the edge's length (positive inside), and that length.
fn edge_sides(o: &Occ, e: usize, a: [f64; 2], b: [f64; 2]) -> (f64, f64, f64) {
    let (p, q) = (o.p[e], o.p[(e + 1) % 3]);
    let (ex, ey) = (q[0] - p[0], q[1] - p[1]);
    let side = |x: [f64; 2]| o.sign * (ex * (x[1] - p[1]) - ey * (x[0] - p[0]));
    (side(a), side(b), (ex * ex + ey * ey).sqrt())
}

/// Whether the segment `pa → pb` lies along footprint edge `e`: each end
/// within its tolerance of the edge's line, so on paper the two are one line.
/// An edge too short to draw (`min_len`) has no line to lie on.
///
/// `rounding` is a world distance, and perspective magnifies it on paper by
/// `dist / z`: each end allows it at the nearer of its own depth (`mags`, that
/// factor per end, `None` in a parallel view) and the edge's depth there.
/// `floor` is the least distance on paper.
fn runs_along(
    o: &Occ,
    e: usize,
    [pa, pb]: [[f64; 2]; 2],
    mags: Option<[f64; 2]>,
    rounding: f64,
    floor: f64,
    min_len: f64,
) -> bool {
    let (fa, fb, len) = edge_sides(o, e, pa, pb);
    if len < min_len {
        return false;
    }
    let near = |f: f64, x: [f64; 2], end: usize| {
        let mag = mags.map_or(1.0, |mags| {
            // The edge's metric is -dist/z, held to its own corners' range.
            let (m, n) = (o.m[e], o.m[(e + 1) % 3]);
            mags[end].max(-edge_metric(o, e, x).clamp(m.min(n), m.max(n)))
        });
        f.abs() <= (rounding * mag).max(floor) * len
    };
    near(fa, pa, 0) && near(fb, pb, 1)
}

/// The metric of footprint edge `e` where it passes closest to `x`. Taken
/// from the edge's own corners: the plane of a face seen nearly edge-on is so
/// steep that a hair to one side of its edge is a different depth.
fn edge_metric(o: &Occ, e: usize, x: [f64; 2]) -> f64 {
    let f = (e + 1) % 3;
    let (p, q) = (o.p[e], o.p[f]);
    let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
    let u = ((x[0] - p[0]) * dx + (x[1] - p[1]) * dy) / (dx * dx + dy * dy);
    o.m[e] + (o.m[f] - o.m[e]) * u
}

/// The parameter range of the segment `pa → pb`, which runs along footprint
/// edge `e` of `o`, over which `other` continues `o`'s surface across that
/// edge: `other` lies in `o`'s plane, on the far side of the edge, with an
/// edge of its own on the same line, all within `tol`.
fn joint_cover(
    o: &Occ,
    e: usize,
    other: &Occ,
    pa: [f64; 2],
    pb: [f64; 2],
    tol: f64,
) -> Option<(f64, f64)> {
    let nlen = o.n.length();
    let in_plane = |p: Point3| ((dot(o.n, p - Point3::ORIGIN) - o.c) / nlen).abs() <= tol;
    if nlen <= 0.0 || !other.w.into_iter().all(in_plane) {
        return None;
    }
    let (dx, dy) = (pb[0] - pa[0], pb[1] - pa[1]);
    let along = |p: [f64; 2]| ((p[0] - pa[0]) * dx + (p[1] - pa[1]) * dy) / (dx * dx + dy * dy);
    (0..3).find_map(|k| {
        let (p, q, far) = (other.p[k], other.p[(k + 1) % 3], other.p[(k + 2) % 3]);
        let (fp, fq, len) = edge_sides(o, e, p, q);
        let (ff, _, _) = edge_sides(o, e, far, far);
        let on_line = fp.abs() <= tol * len && fq.abs() <= tol * len;
        (on_line && ff < -tol * len).then(|| {
            let (s, t) = (along(p), along(q));
            (s.min(t), s.max(t))
        })
    })
}

// ------------------------------------------------------ main routine

/// Compute the line drawing. See the module doc.
pub fn line_drawing(
    items: &[Item<'_>],
    camera: &Camera,
    opts: &Options,
) -> Result<LineDrawing, HlrError> {
    line_drawing_impl(items, camera, opts, None)
}

/// A view-plane window: `(min, max)` corners in view-plane metres about the
/// target, y up (the coordinates of [`Seg`]).
pub type Window = ([f64; 2], [f64; 2]);

/// The aspect a window assumes when the caller has no image shape: wide
/// enough that no real view is trimmed along its long axis, while the window
/// still bounds the geometry beside the eye that projects far off the page.
pub const UNKNOWN_ASPECT: f64 = 4.0;

/// The window a perspective lens covers at the target: half height
/// `dist · tan(fov / 2)` (`dist` the eye-target distance, `fov_deg` taken
/// through `CameraState::usable_fov`), half width that times `aspect`
/// (width over height; a non-finite or non-positive aspect is 1).
pub fn lens_window(eye: Point3, target: Point3, fov_deg: f64, aspect: f64) -> Window {
    let fov = kernel::CameraState::usable_fov(fov_deg);
    let half_h = (target - eye).length() * kernel::trig::tan(fov.to_radians() / 2.0);
    let aspect = if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        1.0
    };
    let half_w = half_h * aspect;
    ([-half_w, -half_h], [half_w, half_h])
}

/// Compute the line drawing of what the camera shows inside `window`: the
/// page a caller frames, for a perspective camera the view-plane rectangle
/// its lens covers (half height `dist · tan(fov / 2)` at the target, where
/// `dist` is the eye–target distance; the width by the page's aspect).
///
/// Lines are trimmed to the window, so `bounds` never exceed it, and the
/// scale every tolerance derives from is the drawing's extent inside it:
/// geometry beside the eye, which projects far off the page, neither shows
/// nor coarsens the tolerances for what is in view. When everything lies
/// inside the window the result is the same as [`line_drawing`]'s. The
/// corners may be given in either order; a window with a non-finite corner
/// is no window, and the whole drawing is returned.
pub fn line_drawing_in_window(
    items: &[Item<'_>],
    camera: &Camera,
    opts: &Options,
    window: Window,
) -> Result<LineDrawing, HlrError> {
    let (a, b) = window;
    let window = if a.iter().chain(b.iter()).all(|v| v.is_finite()) {
        Some((
            [a[0].min(b[0]), a[1].min(b[1])],
            [a[0].max(b[0]), a[1].max(b[1])],
        ))
    } else {
        None
    };
    line_drawing_impl(items, camera, opts, window)
}

fn line_drawing_impl(
    items: &[Item<'_>],
    camera: &Camera,
    opts: &Options,
    window: Option<Window>,
) -> Result<LineDrawing, HlrError> {
    let frame = Frame::new(camera)?;
    if opts.bitmap_fallback {
        let triangles: u64 = items
            .iter()
            .flat_map(|item| item.mesh.groups.iter().filter(|g| !g.back))
            .map(|g| u64::from(g.count / 3))
            .sum();
        if triangles > MAX_TRIANGLES {
            return Err(HlrError::TooManyTriangles {
                triangles,
                limit: MAX_TRIANGLES,
            });
        }
    }

    // The section's on-plane tolerance, from the largest posed coordinate.
    let section_tol = opts.section.as_ref().map(|sec| {
        let mut scale = 0.0f64;
        for item in items {
            for p in item.mesh.positions.as_chunks::<3>().0 {
                let q = item
                    .pose
                    .apply_point(Point3::new(p[0] as f64, p[1] as f64, p[2] as f64));
                scale = scale.max(q.x.abs()).max(q.y.abs()).max(q.z.abs());
            }
        }
        section_tol(sec, scale)
    });

    // ---- 1. world-space triangles + candidates, per item
    let mut tris: Vec<Tri> = Vec::new();
    let mut cands: Vec<Cand> = Vec::new();
    for item in items {
        let m = item.mesh;
        let drawn = m.indices.is_empty();
        let pos = |i: usize| -> Point3 {
            item.pose.apply_point(Point3::new(
                m.positions[i * 3] as f64,
                m.positions[i * 3 + 1] as f64,
                m.positions[i * 3 + 2] as f64,
            ))
        };
        // Triangles (before section clipping) with facing, for silhouettes.
        let mut item_tris: Vec<Tri> = Vec::with_capacity(m.indices.len() / 3);
        for t in m.front_triangles() {
            item_tris.push(Tri {
                a: pos(t[0] as usize),
                b: pos(t[1] as usize),
                c: pos(t[2] as usize),
            });
        }
        // Silhouettes: soft and tangent edges whose two facets face opposite
        // ways (a tangent fillet rail is treated exactly like a soft seam).
        // Edge
        // key = exact f32 endpoint bits (shared vertices come from the same
        // kernel point, so they match bit-for-bit) in DEFINITION space,
        // before posing.
        // A smoothed (subdivided) mesh carries its cage wire and lists no
        // soft seams: every facet edge that is not a crease is a seam of
        // its curved surface, and is drawn where it is a silhouette.
        // BTreeMap, not HashMap: iterated for a smoothed mesh, so its order
        // must be deterministic.
        let smoothed = !m.cage_edge_positions.is_empty();
        let mut adjacency: std::collections::BTreeMap<[u32; 6], Vec<(usize, bool)>> =
            std::collections::BTreeMap::new();
        if smoothed || !m.soft_edge_positions.is_empty() || !m.tangent_edge_positions.is_empty() {
            let raw = |i: usize| -> [u32; 3] {
                [
                    m.positions[i * 3].to_bits(),
                    m.positions[i * 3 + 1].to_bits(),
                    m.positions[i * 3 + 2].to_bits(),
                ]
            };
            for (ti, t) in m.front_triangles().enumerate() {
                let tri = &item_tris[ti];
                let n = tri_normal(tri);
                let facing = if frame.perspective {
                    let centroid = Point3::new(
                        (tri.a.x + tri.b.x + tri.c.x) / 3.0,
                        (tri.a.y + tri.b.y + tri.c.y) / 3.0,
                        (tri.a.z + tri.b.z + tri.c.z) / 3.0,
                    );
                    dot(n, centroid - frame.eye) < 0.0
                } else {
                    dot(n, frame.dir) < 0.0
                };
                for e in 0..3 {
                    let (i, j) = (t[e] as usize, t[(e + 1) % 3] as usize);
                    adjacency
                        .entry(edge_key(raw(i), raw(j)))
                        .or_default()
                        .push((ti, facing));
                }
            }
        }
        for seg in m.edge_positions.as_chunks::<6>().0 {
            let a = item
                .pose
                .apply_point(Point3::new(seg[0] as f64, seg[1] as f64, seg[2] as f64));
            let b = item
                .pose
                .apply_point(Point3::new(seg[3] as f64, seg[4] as f64, seg[5] as f64));
            cands.push(Cand {
                a,
                b,
                kind: Kind::Hard,
                sid: item.sid,
                drawn,
            });
        }
        for seg in m
            .soft_edge_positions
            .as_chunks::<6>()
            .0
            .iter()
            .chain(m.tangent_edge_positions.as_chunks::<6>().0.iter())
        {
            let ka = [seg[0].to_bits(), seg[1].to_bits(), seg[2].to_bits()];
            let kb = [seg[3].to_bits(), seg[4].to_bits(), seg[5].to_bits()];
            let kind = match adjacency.get(&edge_key(ka, kb)) {
                Some(list) if list.iter().any(|(_, f)| *f) && list.iter().any(|(_, f)| !*f) => {
                    Kind::Silhouette
                }
                _ => Kind::Soft,
            };
            if kind == Kind::Soft && !opts.include_soft {
                continue;
            }
            let a = item
                .pose
                .apply_point(Point3::new(seg[0] as f64, seg[1] as f64, seg[2] as f64));
            let b = item
                .pose
                .apply_point(Point3::new(seg[3] as f64, seg[4] as f64, seg[5] as f64));
            cands.push(Cand {
                a,
                b,
                kind,
                sid: item.sid,
                drawn,
            });
        }
        if smoothed {
            let creases: std::collections::BTreeSet<[u32; 6]> = m
                .edge_positions
                .as_chunks::<6>()
                .0
                .iter()
                .map(|seg| {
                    edge_key(
                        [seg[0].to_bits(), seg[1].to_bits(), seg[2].to_bits()],
                        [seg[3].to_bits(), seg[4].to_bits(), seg[5].to_bits()],
                    )
                })
                .collect();
            for (key, list) in &adjacency {
                let flips = list.iter().any(|(_, f)| *f) && list.iter().any(|(_, f)| !*f);
                if !flips || creases.contains(key) {
                    continue;
                }
                let at = |k: usize| {
                    item.pose.apply_point(Point3::new(
                        f32::from_bits(key[k]) as f64,
                        f32::from_bits(key[k + 1]) as f64,
                        f32::from_bits(key[k + 2]) as f64,
                    ))
                };
                cands.push(Cand {
                    a: at(0),
                    b: at(3),
                    kind: Kind::Silhouette,
                    sid: item.sid,
                    drawn,
                });
            }
        }
        // Section clipping.
        if let (Some(sec), Some(tol)) = (&opts.section, section_tol) {
            // Every removed triangle on an edge that lies in the plane reports
            // that whole edge as its cut (both sides of a valley, each in its
            // own direction); it is one line.
            let mut cuts = std::collections::BTreeSet::new();
            for t in &item_tris {
                let (kept, cut) = clip_tri(t, sec, tol);
                tris.extend(kept);
                if let Some((a, b)) = cut
                    && cuts.insert(world_edge_key(a, b))
                {
                    cands.push(Cand {
                        a,
                        b,
                        kind: Kind::Section,
                        sid: item.sid,
                        drawn,
                    });
                }
            }
        } else {
            tris.extend(item_tris);
        }
    }
    if let (Some(sec), Some(tol)) = (&opts.section, section_tol) {
        cands = cands
            .into_iter()
            .filter_map(|c| {
                if c.kind == Kind::Section {
                    return Some(c);
                }
                clip_seg(c.a, c.b, sec, tol).map(|(a, b)| Cand { a, b, ..c })
            })
            .collect();
    }

    // ---- 2. project occluders
    let near = frame.dist * NEAR_REL;
    // Cut a hair in front of `near`, so the pieces are strictly in front of it.
    let clip_z = near * 1.0001;
    // Extent of the drawing. A caller's window bounds it: what projects past
    // it is off the page and must not set the scale of anything on it.
    // Without one, a point beside the eye projects up to 1000x off-page and
    // would swamp every tolerance, so a point counts only as far as a limit
    // that follows its depth: +-2 x the eye-target distance at the near plane
    // (`beside_eye`, where the cut below leaves its ends), growing in
    // proportion to the depth. By the target's depth that is 1000x wider, so
    // nothing a normal distance ahead is held back, and moving a part through
    // the near plane never makes the extent jump.
    let beside_eye = window.unwrap_or((
        [-2.0 * frame.dist, -2.0 * frame.dist],
        [2.0 * frame.dist, 2.0 * frame.dist],
    ));
    // Kept for the solids alone too: their tolerances, and so their lines and
    // what they cost, do not depend on what is drawn beside them.
    let mut all_min = [f64::INFINITY; 2];
    let mut all_max = [f64::NEG_INFINITY; 2];
    let mut solid_min = all_min;
    let mut solid_max = all_max;
    let mut note = |p: Point3, drawn: bool| {
        let v = frame.view(p);
        let mut q = frame.proj(&v);
        if frame.perspective || window.is_some() {
            let grow = if window.is_some() {
                1.0
            } else {
                (v.z / clip_z).max(1.0)
            };
            for k in 0..2 {
                q[k] = q[k].clamp(beside_eye.0[k] * grow, beside_eye.1[k] * grow);
            }
        }
        for k in 0..2 {
            all_min[k] = all_min[k].min(q[k]);
            all_max[k] = all_max[k].max(q[k]);
            if !drawn {
                solid_min[k] = solid_min[k].min(q[k]);
                solid_max[k] = solid_max[k].max(q[k]);
            }
        }
    };
    // Cut everything at the perspective near plane instead of dropping what
    // straddles it: a long ceiling sheet in a close view has vertices
    // behind the eye, and dropping it let whatever lay above show through.
    // The pieces count toward the extent: an edge running past the eye
    // reaches the border of the page.
    let mut kept_tris: Vec<Tri> = Vec::with_capacity(tris.len());
    for t in &tris {
        let zs = [frame.view(t.a).z, frame.view(t.b).z, frame.view(t.c).z];
        if !frame.perspective || zs.iter().all(|&z| z > clip_z) {
            for p in [t.a, t.b, t.c] {
                note(p, false);
            }
            kept_tris.push(*t);
            continue;
        }
        for piece in clip_tri_near(t, zs, clip_z) {
            for p in [piece.a, piece.b, piece.c] {
                note(p, false);
            }
            kept_tris.push(piece);
        }
    }
    let tris = kept_tris;
    // Candidates contribute to the extent too (a lone segment scene).
    let mut kept_cands: Vec<Cand> = Vec::with_capacity(cands.len());
    for c in cands {
        let (za, zb) = (frame.view(c.a).z, frame.view(c.b).z);
        if !frame.perspective {
            note(c.a, c.drawn);
            note(c.b, c.drawn);
            kept_cands.push(c);
        } else if let Some((a, b)) = clip_seg_near(c.a, c.b, za, zb, clip_z) {
            note(a, c.drawn);
            note(b, c.drawn);
            kept_cands.push(Cand { a, b, ..c });
        }
    }
    let mut cands = kept_cands;
    let diagonal = |min: [f64; 2], max: [f64; 2]| {
        ((max[0] - min[0]).powi(2) + (max[1] - min[1]).powi(2))
            .sqrt()
            .max(1e-9)
    };
    let all_diag = if all_min[0].is_finite() {
        diagonal(all_min, all_max)
    } else {
        1.0
    };
    let diag = if solid_min[0].is_finite() {
        diagonal(solid_min, solid_max)
    } else {
        all_diag
    };
    // The page: the drawing's extent (inside the caller's window, if any).
    // What runs past it is trimmed here (the drawing's `bounds` therefore
    // never exceed the extent a caller frames the page by) and its footprint
    // is clamped for the acceleration grid.
    let (win_min, win_max) = if all_min[0].is_finite() {
        (all_min, all_max)
    } else {
        beside_eye
    };
    // Trim what runs off the page to the window BEFORE the occlusion test:
    // in perspective the near-plane cut leaves pieces running far off the
    // page, and an unbounded footprint would query the whole grid and spend
    // the pair budget on invisible work; with a caller's window, what lies
    // outside it is out of view.
    let page_eps = diag * 1e-9;
    if frame.perspective || window.is_some() {
        cands = cands
            .into_iter()
            .filter_map(|c| {
                let (va, vb) = (frame.view(c.a), frame.view(c.b));
                let (pa, pb) = (frame.proj(&va), frame.proj(&vb));
                let outside = |p: [f64; 2]| {
                    (0..2).any(|k| p[k] < win_min[k] - page_eps || p[k] > win_max[k] + page_eps)
                };
                if !outside(pa) && !outside(pb) {
                    return Some(c);
                }
                let (s0, s1) = clip_params_to_window(pa, pb, win_min, win_max)?;
                // Projected parameter → world parameter: depth z is linear
                // in the world parameter, 1/z in the projected one (parallel
                // projection is linear in both).
                let world_t = |s: f64| {
                    if !frame.perspective {
                        return s;
                    }
                    let z = 1.0 / ((1.0 - s) / va.z + s / vb.z);
                    if (vb.z - va.z).abs() < 1e-12 {
                        s
                    } else {
                        (z - va.z) / (vb.z - va.z)
                    }
                };
                let (t0, t1) = (world_t(s0), world_t(s1));
                let (a, b) = (c.a + (c.b - c.a) * t0, c.a + (c.b - c.a) * t1);
                Some(Cand { a, b, ..c })
            })
            .collect();
    }
    let mut occs: Vec<Occ> = Vec::with_capacity(tris.len());
    let mut pending: Vec<(Tri, [V; 3])> = Vec::with_capacity(tris.len());
    for t in &tris {
        pending.push((*t, [frame.view(t.a), frame.view(t.b), frame.view(t.c)]));
    }
    let depth_tol = diag * DEPTH_TOL_REL;
    let min_area = (diag * MIN_AREA_REL).powi(2);
    let min_piece = diag * MIN_PIECE_REL;

    // Triangle edges by exact world endpoint bits (a vertex shared by two
    // triangles is posed from the same mesh point, so it matches bit for
    // bit), for the coplanar-neighbor test below.
    let mut by_edge: EdgeTris = std::collections::BTreeMap::new();
    for (ti, (t, _)) in pending.iter().enumerate() {
        let pts = [t.a, t.b, t.c];
        for e in 0..3 {
            by_edge
                .entry(world_edge_key(pts[e], pts[(e + 1) % 3]))
                .or_default()
                .push((ti, (e + 2) % 3));
        }
    }

    for (ti, (t, vs)) in pending.iter().enumerate() {
        let ps = [frame.proj(&vs[0]), frame.proj(&vs[1]), frame.proj(&vs[2])];
        // Wholly off the page: it covers no trimmed candidate. Clamped to the
        // border it would only be queried by, and billed to, the lines there.
        let off_page = (0..2).any(|k| {
            ps.iter().all(|p| p[k] < win_min[k] - page_eps)
                || ps.iter().all(|p| p[k] > win_max[k] + page_eps)
        });
        if off_page {
            continue;
        }
        let area2 = (ps[1][0] - ps[0][0]) * (ps[2][1] - ps[0][1])
            - (ps[2][0] - ps[0][0]) * (ps[1][1] - ps[0][1]);
        if area2.abs() * 0.5 < min_area {
            continue;
        }
        // Metric as affine function of projected coords: solve from the three
        // vertices (m_i = k0 + kx x_i + ky y_i).
        let ms = [
            frame.metric(vs[0].z),
            frame.metric(vs[1].z),
            frame.metric(vs[2].z),
        ];
        let det = area2;
        let (x0, y0, x1, y1, x2, y2) = (ps[0][0], ps[0][1], ps[1][0], ps[1][1], ps[2][0], ps[2][1]);
        // Solve [x1-x0 y1-y0; x2-x0 y2-y0] [kx ky]^T = [m1-m0; m2-m0]
        let (dx1, dy1, dx2, dy2) = (x1 - x0, y1 - y0, x2 - x0, y2 - y0);
        let (dm1, dm2) = (ms[1] - ms[0], ms[2] - ms[0]);
        let kx = (dm1 * dy2 - dm2 * dy1) / det;
        let ky = (dx1 * dm2 - dx2 * dm1) / det;
        let k0 = ms[0] - kx * x0 - ky * y0;
        let n = tri_normal(t);
        let c = dot(n, t.a - Point3::ORIGIN);
        // An edge is shared flat when another triangle on it lies in this
        // plane (its far vertex within the depth tolerance) on the other
        // side of the edge.
        let nlen = n.length();
        let pts = [t.a, t.b, t.c];
        let mut shared_flat = [false; 3];
        for (e, flat) in shared_flat.iter_mut().enumerate() {
            let (a, b, own) = (pts[e], pts[(e + 1) % 3], pts[(e + 2) % 3]);
            let side = cross(b - a, own - a);
            *flat = nlen > 0.0
                && by_edge[&world_edge_key(a, b)].iter().any(|&(tj, k)| {
                    if tj == ti {
                        return false;
                    }
                    let nt = &pending[tj].0;
                    let q = [nt.a, nt.b, nt.c][k];
                    ((dot(n, q - Point3::ORIGIN) - c) / nlen).abs() <= depth_tol
                        && dot(side, cross(b - a, q - a)) < 0.0
                });
        }
        occs.push(Occ {
            p: ps,
            // Clamped to the page window so a footprint stretched by the
            // near-plane cut cannot stretch the grid with it (the exact
            // footprint `p` is untouched; queries clamp the same way).
            min: [
                x0.min(x1).min(x2).clamp(win_min[0], win_max[0]),
                y0.min(y1).min(y2).clamp(win_min[1], win_max[1]),
            ],
            max: [
                x0.max(x1).max(x2).clamp(win_min[0], win_max[0]),
                y0.max(y1).max(y2).clamp(win_min[1], win_max[1]),
            ],
            k0,
            kx,
            ky,
            n,
            c,
            w: pts,
            m: ms,
            reach: pts
                .iter()
                .flat_map(|p| [p.x, p.y, p.z])
                .fold(0.0, |r, v| r.max(v.abs())),
            sign: if area2 >= 0.0 { 1.0 } else { -1.0 },
            shared_flat,
        });
    }
    let max_entries = if opts.bitmap_fallback {
        MAX_GRID_ENTRIES
    } else {
        u64::MAX
    };
    let grid = Grid::new(&occs, max_entries);

    // ---- 3. per candidate: hidden intervals → pieces
    let mut out: Vec<Seg> = Vec::new();
    let mut stamp = vec![0u32; occs.len()];
    let mut stamp_id = 0u32;
    let mut hits: Vec<u32> = Vec::new();
    let mut hidden: Vec<(f64, f64)> = Vec::new();
    let mut pairs: u64 = 0;
    let mut reads: u64 = 0;
    // Tests of a joint between two occluders ([`joint_cover`]).
    let mut joints: u64 = 0;
    let max_reads = opts.budget.saturating_mul(GRID_READS_PER_PAIR);
    for c in &cands {
        let (va, vb) = (frame.view(c.a), frame.view(c.b));
        if frame.perspective && (va.z <= near || vb.z <= near) {
            // Crossing the near plane: drop (off-page for any sane framing).
            continue;
        }
        let (pa, pb) = (frame.proj(&va), frame.proj(&vb));
        let len = ((pb[0] - pa[0]).powi(2) + (pb[1] - pa[1]).powi(2)).sqrt();
        // A drawn line is as long, and as coarse, as the whole drawing.
        let (scale, depth_tol, min_piece) = if c.drawn {
            (all_diag, all_diag * DEPTH_TOL_REL, all_diag * MIN_PIECE_REL)
        } else {
            (diag, depth_tol, min_piece)
        };
        if len < min_piece {
            continue;
        }
        let (ma, mb) = (frame.metric(va.z), frame.metric(vb.z));
        // How much perspective magnifies a world distance at each end.
        let mags = frame.perspective.then_some([-ma, -mb]);
        // Segment plane-distance helper (world space) for the on-plane test.
        let smin = [pa[0].min(pb[0]), pa[1].min(pb[1])];
        let smax = [pa[0].max(pb[0]), pa[1].max(pb[1])];
        stamp_id = stamp_id.wrapping_add(1);
        if stamp_id == 0 {
            stamp.iter_mut().for_each(|s| *s = 0);
            stamp_id = 1;
        }
        let mut query = |min, max, hits: &mut Vec<u32>| {
            let left = if opts.bitmap_fallback {
                max_reads.saturating_sub(reads)
            } else {
                u64::MAX
            };
            reads += grid.query(min, max, &mut stamp, stamp_id, hits, left);
        };
        hits.clear();
        query(smin, smax, &mut hits);
        hidden.clear();
        // With no bitmap to fall back to, the solids alone spend the budget.
        if opts.bitmap_fallback || !c.drawn {
            pairs += hits.len() as u64;
        }
        // A depth tolerance wider than the segment, so a line on the joint of
        // two occluders meets both, whichever side of it rounding put them.
        // What only the wider box finds is not counted as pairs.
        let wmin = smin.map(|v| v - depth_tol);
        let wmax = smax.map(|v| v + depth_tol);
        if grid.span(wmin, wmax) != grid.span(smin, smax) {
            query(wmin, wmax, &mut hits);
        }
        // Tests keep to the budget; with a bitmap to fall back to, reads and
        // joint tests do too, and `spent` is the larger.
        let over_budget = |pairs: u64, reads: u64| {
            let spent = if opts.bitmap_fallback {
                pairs.max(reads.div_ceil(GRID_READS_PER_PAIR))
            } else {
                pairs
            };
            (spent > opts.budget).then_some(HlrError::TooComplex {
                pairs: spent,
                budget: opts.budget,
            })
        };
        if let Some(e) = over_budget(pairs, reads.saturating_add(joints)) {
            return Err(e);
        }
        for &oi in &hits {
            let o = &occs[oi as usize];
            // On the occluder's plane (own face, coplanar neighbour): never
            // hidden by it.
            let nlen = o.n.length();
            if nlen > 0.0 {
                let da = (dot(o.n, c.a - Point3::ORIGIN) - o.c) / nlen;
                let db = (dot(o.n, c.b - Point3::ORIGIN) - o.c) / nlen;
                if da.abs() <= depth_tol && db.abs() <= depth_tol {
                    continue;
                }
            }
            // Depth comparison on [s0, s1]: g(s) = m_seg(s) - m_occ(s) - thr(s),
            // where m_occ is the occluder's plane, or its edge `along`.
            let g = |s: f64, along: Option<usize>| -> f64 {
                let x = pa[0] + (pb[0] - pa[0]) * s;
                let y = pa[1] + (pb[1] - pa[1]) * s;
                let m_seg = ma + (mb - ma) * s;
                let m_occ = match along {
                    Some(e) => edge_metric(o, e, [x, y]),
                    None => o.k0 + o.kx * x + o.ky * y,
                };
                let thr = if frame.perspective {
                    // m = -dist/z → Δm ≈ dist·Δz/z²; z along the segment via 1/z linear.
                    let inv_z = (1.0 / va.z) + ((1.0 / vb.z) - (1.0 / va.z)) * s;
                    frame.dist * depth_tol * inv_z * inv_z
                } else {
                    depth_tol
                };
                m_seg - m_occ - thr
            };
            let mut hide = |s0: f64, s1: f64, along: Option<usize>| {
                let (g0, g1) = (g(s0, along), g(s1, along));
                match (g0 > 0.0, g1 > 0.0) {
                    (true, true) => hidden.push((s0, s1)),
                    (false, false) => {}
                    (true, false) => {
                        let r = s0 + (s1 - s0) * (g0 / (g0 - g1));
                        hidden.push((s0, r));
                    }
                    (false, true) => {
                        let r = s0 + (s1 - s0) * (g0 / (g0 - g1));
                        hidden.push((r, s1));
                    }
                }
            };
            // A segment along an edge of the footprint is one line with it on
            // paper, so it is behind the face if it is behind that edge,
            // whichever side of the edge rounding put it.
            let along = [0, 1, 2].map(|e| {
                runs_along(
                    o,
                    e,
                    [pa, pb],
                    mags,
                    o.reach * ON_EDGE_REL,
                    scale * 1e-9,
                    min_piece,
                )
            });
            if along == [false; 3] {
                if let Some((s0, s1)) = clip_to_footprint(o, o.shared_flat, pa, pb, depth_tol)
                    && s0 < s1
                {
                    hide(s0, s1, None);
                }
            } else {
                // The edges it runs along are satisfied whole; the others
                // still cut it where it passes them.
                let slack = [0, 1, 2].map(|e| o.shared_flat[e] || along[e]);
                if let Some((s0, s1)) = clip_to_footprint(o, slack, pa, pb, depth_tol)
                    && s0 < s1
                {
                    for e in (0..3).filter(|&e| along[e]) {
                        hide(s0, s1, Some(e));
                    }
                }
            }
            // A segment along an edge no triangle shares bit for bit: where
            // another part in this plane continues the surface past it, the
            // edge has the same slack. Once these tests pass what the budget
            // allows, a drawing with no bitmap to fall back to goes on
            // without them: a line may then show at such a joint.
            for e in 0..3 {
                if joints > max_reads {
                    break;
                }
                let (fa, fb, len) = edge_sides(o, e, pa, pb);
                let limit = -depth_tol * len;
                if o.shared_flat[e] || fa.min(fb) >= 0.0 || fa < limit || fb < limit {
                    continue;
                }
                let mut slack = o.shared_flat;
                slack[e] = true;
                let Some((s0, s1)) = clip_to_footprint(o, slack, pa, pb, depth_tol) else {
                    continue;
                };
                joints += hits.len() as u64;
                for &j in &hits {
                    if let Some((t0, t1)) = joint_cover(o, e, &occs[j as usize], pa, pb, depth_tol)
                        && s0.max(t0) < s1.min(t1)
                    {
                        hide(s0.max(t0), s1.min(t1), None);
                    }
                }
                if let Some(e) = over_budget(pairs, reads.saturating_add(joints)) {
                    return Err(e);
                }
            }
        }
        // Union hidden intervals, subtract from [0,1]. Snap run ends that
        // fall within a piece-length of the segment's ends (see MIN_PIECE_REL).
        let snap = min_piece / len;
        for h in hidden.iter_mut() {
            if h.0 < snap {
                h.0 = 0.0;
            }
            if h.1 > 1.0 - snap {
                h.1 = 1.0;
            }
        }
        hidden.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut merged: Vec<(f64, f64)> = Vec::with_capacity(hidden.len());
        for &(a, b) in &hidden {
            if let Some(last) = merged.last_mut()
                && a <= last.1
            {
                last.1 = last.1.max(b);
                continue;
            }
            merged.push((a, b));
        }
        let emit = |out: &mut Vec<Seg>, s0: f64, s1: f64, kind: Kind| {
            if (s1 - s0) * len < min_piece {
                return;
            }
            let a = [pa[0] + (pb[0] - pa[0]) * s0, pa[1] + (pb[1] - pa[1]) * s0];
            let b = [pa[0] + (pb[0] - pa[0]) * s1, pa[1] + (pb[1] - pa[1]) * s1];
            out.push(Seg {
                a,
                b,
                kind,
                sid: c.sid,
            });
        };
        let mut cursor = 0.0;
        for &(a, b) in &merged {
            if a > cursor {
                emit(&mut out, cursor, a, c.kind);
            }
            if opts.include_hidden {
                emit(&mut out, a.max(cursor), b, Kind::Hidden);
            }
            cursor = cursor.max(b);
        }
        if cursor < 1.0 {
            emit(&mut out, cursor, 1.0, c.kind);
        }
    }

    let bounds = if out.is_empty() {
        None
    } else {
        let mut mn = [f64::INFINITY; 2];
        let mut mx = [f64::NEG_INFINITY; 2];
        for s in &out {
            for p in [s.a, s.b] {
                for k in 0..2 {
                    mn[k] = mn[k].min(p[k]);
                    mx[k] = mx[k].max(p[k]);
                }
            }
        }
        Some((mn, mx))
    };
    Ok(LineDrawing { segs: out, bounds })
}

#[inline]
fn edge_key(a: [u32; 3], b: [u32; 3]) -> [u32; 6] {
    if a <= b {
        [a[0], a[1], a[2], b[0], b[1], b[2]]
    } else {
        [b[0], b[1], b[2], a[0], a[1], a[2]]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Occluders with these bounding boxes; the grid reads nothing else.
    fn occs(boxes: &[([f64; 2], [f64; 2])]) -> Vec<Occ> {
        boxes
            .iter()
            .map(|&(min, max)| Occ {
                p: [min, max, min],
                min,
                max,
                k0: 0.0,
                kx: 0.0,
                ky: 0.0,
                n: Vec3::new(0.0, 0.0, 1.0),
                c: 0.0,
                w: [Point3::ORIGIN; 3],
                m: [0.0; 3],
                reach: 0.0,
                sign: 1.0,
                shared_flat: [false; 3],
            })
            .collect()
    }

    /// Triangles that each cover the whole drawing coarsen the grid until its
    /// entries fit, and every one is still found.
    #[test]
    fn a_grid_of_long_triangles_is_coarsened_to_its_entry_limit() {
        let all = occs(&[([0.0, 0.0], [1.0, 0.8]); 4_000]);
        let entries = |g: &Grid| g.cells.iter().map(Vec::len).sum::<usize>();
        let fine = Grid::new(&all, u64::MAX);
        assert!(entries(&fine) > 3_000_000);
        for limit in [100_000u64, 1] {
            let grid = Grid::new(&all, limit);
            assert!(entries(&grid) as u64 <= limit.max(all.len() as u64));
            let mut hits = Vec::new();
            let mut stamp = vec![0; all.len()];
            grid.query([0.4, 0.4], [0.5, 0.5], &mut stamp, 1, &mut hits, u64::MAX);
            assert_eq!(hits.len(), all.len());
        }
    }
}
