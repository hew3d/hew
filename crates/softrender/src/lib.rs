// Outside the determinism-critical kernel scope (kernel / inference /
// tessellate / mesh-heal). Transcendentals here only project a rendered
// image; nothing computed here reaches a document, so the platform math
// library's last bit cannot move one. The workspace clippy.toml ban is
// suppressed here deliberately.
#![allow(clippy::disallowed_methods)]

//! The headless render device (docs/design/headless-snapshot.md): a pure
//! software rasterizer over `tessellate`'s renderer-agnostic buffers —
//! the second "device" behind the same primitives the WebGL2 viewport
//! draws. Deterministic by construction (plain f32 arithmetic, fixed
//! traversal order), so rendered bytes are golden-testable artifacts.
//!
//! Outputs both a shaded RGBA image and an **id-buffer**: a per-pixel
//! index into a palette of entity stable ids, so a caller can ask "what
//! object is at pixel (x, y)" without computer vision.

pub mod png;
pub mod texture;

pub use texture::{Image, TextureSet};

use std::collections::BTreeMap;
use std::sync::Arc;

use kernel::{MaterialId, MaterialPalette, Point3, Transform, Vec3};

/// Camera projection.
#[derive(Debug, Clone, Copy)]
pub enum Projection {
    /// Vertical field of view, degrees.
    Perspective { fov_y_deg: f64 },
    /// Half the world-space height visible at the target.
    Parallel { half_height: f64 },
}

/// A render camera.
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    pub eye: Point3,
    pub target: Point3,
    pub up: Vec3,
    pub projection: Projection,
}

/// A named standard view (docs/agents/HEW_API.md §7 — `hew.view.snapshot`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StandardView {
    Iso,
    Front,
    Back,
    Left,
    Right,
    Top,
    Bottom,
}

impl StandardView {
    pub fn from_name(name: &str) -> Option<StandardView> {
        Some(match name {
            "iso" => StandardView::Iso,
            "front" => StandardView::Front,
            "back" => StandardView::Back,
            "left" => StandardView::Left,
            "right" => StandardView::Right,
            "top" => StandardView::Top,
            "bottom" => StandardView::Bottom,
            _ => return None,
        })
    }
}

impl Camera {
    /// The document's saved working camera, as a render camera.
    pub fn from_kernel(state: &kernel::CameraState) -> Camera {
        Camera {
            eye: state.eye,
            target: state.target,
            up: state.up,
            projection: match state.projection {
                kernel::CameraProjection::Perspective => Projection::Perspective {
                    fov_y_deg: state.fov_deg,
                },
                kernel::CameraProjection::Parallel => Projection::Parallel {
                    half_height: state.parallel_height / 2.0,
                },
            },
        }
    }

    /// A standard view fitted to a scene bounding box.
    pub fn standard_view(view: StandardView, bbox: (Point3, Point3)) -> Camera {
        let (min, max) = bbox;
        let center = Point3::new(
            (min.x + max.x) * 0.5,
            (min.y + max.y) * 0.5,
            (min.z + max.z) * 0.5,
        );
        let extent = ((max.x - min.x).powi(2) + (max.y - min.y).powi(2) + (max.z - min.z).powi(2))
            .sqrt()
            .max(1e-6);
        let dist = extent * 1.8;
        let (dir, up) = match view {
            // The app's own isometric corner: +X, -Y, above.
            StandardView::Iso => (Vec3::new(1.0, -1.0, 1.0), Vec3::new(0.0, 0.0, 1.0)),
            StandardView::Front => (Vec3::new(0.0, -1.0, 0.0), Vec3::new(0.0, 0.0, 1.0)),
            StandardView::Back => (Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0)),
            StandardView::Left => (Vec3::new(-1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)),
            StandardView::Right => (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)),
            StandardView::Top => (Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 1.0, 0.0)),
            StandardView::Bottom => (Vec3::new(0.0, 0.0, -1.0), Vec3::new(0.0, -1.0, 0.0)),
        };
        let dirn = dir.normalized().expect("standard view dirs are non-zero");
        Camera {
            eye: center + dirn * dist,
            target: center,
            up,
            projection: Projection::Perspective { fov_y_deg: 35.0 },
        }
    }
}

/// One scene item: a tessellated mesh at a pose, tagged with the entity
/// stable id its pixels report in the id-buffer.
pub struct RenderItem<'a> {
    pub mesh: &'a tessellate::RenderMesh,
    pub pose: Transform,
    pub sid: u64,
    /// Decoded images of the mesh's textured materials; `None` renders
    /// every face in its base color.
    pub textures: Option<&'a TextureSet>,
}

/// Why a render was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderError {
    /// More items than the u16 id-buffer can index (65535). A scene this
    /// large should be snapshotted in parts or without ids.
    TooManyItems,
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::TooManyItems => {
                write!(
                    f,
                    "more than 65535 renderable items — the id-buffer cannot index them"
                )
            }
        }
    }
}

impl std::error::Error for RenderError {}

/// A finished render.
pub struct Rendered {
    pub width: u32,
    pub height: u32,
    /// RGBA8, row-major, top row first.
    pub rgba: Vec<u8>,
    /// Per-pixel index into `id_palette_sids`; 0 = background. A pixel that
    /// shows an edge line reports the edge's item, also where the line lies
    /// over another item's face. Where two edge lines lie at exactly the
    /// same depth, the later item's. A see-through face counts here, in
    /// [`Rendered::depth`] and in [`Rendered::normals`] as an opaque one
    /// does: only the colors show what is behind it.
    pub ids: Vec<u16>,
    /// `id_palette_sids[index - 1]` is the stable id under that pixel.
    pub id_palette_sids: Vec<u64>,
    /// Per-pixel SURFACE depth: distance from the eye along the view axis
    /// (camera-space z, metres), `f32::INFINITY` where nothing was drawn.
    /// Face fills only — edge lines are not in it.
    pub depth: Vec<f32>,
    /// Per-pixel camera-space surface normal, RGB8, `(n * 0.5 + 0.5) * 255`
    /// per axis with x right, y up, z toward the viewer; background pixels
    /// are `(128, 128, 255)`, a normal facing the viewer straight on. A
    /// triangle seen from behind (judged along the eye's own ray to it) has
    /// its normals turned around. The normals are interpolated vertex
    /// normals and are reported as they are: on a softened shape z can be
    /// well below zero, in parallel projection as well as perspective, and
    /// under perspective a grazing flat face can report z just below zero.
    pub normals: Vec<u8>,
}

/// A depth image: the PNG and the metric range it encodes.
pub struct DepthImage {
    pub png: Vec<u8>,
    /// Surface depth (metres along the view axis) of the nearest and
    /// farthest drawn pixel; the image's full range maps onto it.
    pub near: f64,
    pub far: f64,
}

impl Rendered {
    /// The depth pass as a grayscale PNG (8 or 16 bits per pixel): NEAR is
    /// WHITE and far is dark — the convention depth-conditioned image
    /// models expect. Background pixels are 0; every drawn surface maps
    /// into `1..=max` linearly between the nearest and farthest drawn
    /// depth, so `depth = far - (v - 1) / (max - 1) * (far - near)`. A
    /// scene whose surfaces are all at one depth (a face-on parallel view)
    /// is a flat `max` — "one depth" meaning within single-precision
    /// interpolation noise (a perspective view of a wall face-on differs by
    /// ~1e-7 relative from pixel to pixel; stretching that over the whole
    /// range would render a flat wall as speckle). A render that drew
    /// nothing is all background with a zero range.
    pub fn depth_image(&self, bits: u8) -> DepthImage {
        let (mut near, mut far) = (f32::INFINITY, f32::NEG_INFINITY);
        for &z in &self.depth {
            if z.is_finite() {
                near = near.min(z);
                far = far.max(z);
            }
        }
        if !near.is_finite() {
            // Nothing was drawn (every triangle clipped): a depth pass is
            // still owed — an all-background image over a zero range.
            near = 0.0;
            far = 0.0;
        }
        let max: f64 = if bits == 16 { 65_535.0 } else { 255.0 };
        let span = (far - near) as f64;
        let flat = span <= 1e-5 * (far.abs() as f64).max(1.0);
        let level = |z: f32| -> f64 {
            if !z.is_finite() {
                return 0.0;
            }
            if flat {
                return max;
            }
            1.0 + ((far - z) as f64 / span) * (max - 1.0)
        };
        let png = if bits == 16 {
            let samples: Vec<u16> = self
                .depth
                .iter()
                .map(|&z| level(z).round() as u16)
                .collect();
            png::encode_gray16(&samples, self.width, self.height)
        } else {
            let samples: Vec<u8> = self.depth.iter().map(|&z| level(z).round() as u8).collect();
            png::encode_gray8(&samples, self.width, self.height)
        };
        DepthImage {
            png,
            near: near as f64,
            far: far as f64,
        }
    }

    /// The normals pass as an RGB PNG (see [`Rendered::normals`]).
    pub fn normals_png(&self) -> Vec<u8> {
        png::encode_rgb(&self.normals, self.width, self.height)
    }
}

const BACKGROUND: [u8; 4] = [245, 246, 248, 255];
/// The background pixel a render fills untouched pixels with (public so a
/// print composer can recolour it to paper white).
pub const BACKGROUND_RGBA: [u8; 4] = BACKGROUND;
const AMBIENT: f32 = 0.35;
const EDGE_COLOR: [u8; 4] = [40, 44, 52, 255];
/// Where two edge lines share a pixel their depths are compared, each pulled
/// toward the viewer by this much (relative). It does not decide whether a
/// face hides a line: see [`FacePlanes::hides`].
const EDGE_DEPTH_BIAS: f32 = 2e-3;
/// How far behind a face's plane a line may lie, relative to its depth, and
/// still count as lying on it: the round-off of `f32` positions, no more. A
/// part thicker than this hides its far edges.
const ON_FACE_REL: f32 = 1e-4;
/// The same allowance for round-off in a face's screen-space slope, in
/// pixels of that slope.
const ON_FACE_PIXELS: f32 = 0.05;
/// How far in front of its stored depth a painted back is tested, relative as
/// [`EDGE_DEPTH_BIAS`] is and well under it: enough to beat the face it lies
/// on through interpolation round-off, not enough to hide that face's edges.
const BACK_DEPTH_BIAS: f32 = 1e-5;

/// Perspective near plane, metres from the eye: geometry nearer than this is
/// cut away (and a triangle straddling it is clipped to it). Content smaller
/// than [`SMALL_CONTENT`] can have a nearer one (see [`near_plane`]), so a
/// view fitted to a part a few millimetres across still shows it.
const NEAR_PLANE: f64 = 0.01;
/// Content with a bounding-box diagonal under this, in metres, is small.
/// Larger content always clips at [`NEAR_PLANE`]: a vertex clipped much
/// nearer than its distance from the view axis projects so far off the image
/// that `f32` screen coordinates lose whole pixels.
const SMALL_CONTENT: f64 = 2.0;
/// Small content's near plane as a fraction of the eye-target distance. The
/// fraction is `hlr::NEAR_REL`'s; hlr applies it at every size, with no
/// [`NEAR_PLANE`] cap, so the two do not clip alike.
const NEAR_REL: f64 = 1e-3;
/// Small content's near plane is never under this fraction of its diagonal,
/// however close the eye is to its target.
const NEAR_SIZE_REL: f64 = 5e-4;

/// The near plane for a view of `items`.
fn near_plane(camera: &Camera, items: &[RenderItem]) -> f64 {
    let by_distance = (camera.target - camera.eye).length() * NEAR_REL;
    if by_distance >= NEAR_PLANE {
        return NEAR_PLANE;
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for item in items {
        let mesh = item.mesh;
        for c in
            (mesh.positions.as_chunks::<3>().0.iter()).chain(mesh.edge_positions.as_chunks::<3>().0)
        {
            let p = item
                .pose
                .apply_point(Point3::new(c[0] as f64, c[1] as f64, c[2] as f64));
            for (k, v) in [p.x, p.y, p.z].into_iter().enumerate() {
                lo[k] = lo[k].min(v);
                hi[k] = hi[k].max(v);
            }
        }
    }
    let size = Vec3::new(hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]).length();
    // Nothing drawn, or a single point, has no size to scale by.
    if size > 0.0 && size < SMALL_CONTENT {
        by_distance.max(size * NEAR_SIZE_REL).min(NEAR_PLANE)
    } else {
        NEAR_PLANE
    }
}

/// A vertex lies ON the section plane when its distance from it is within
/// this fraction of the scene's largest absolute coordinate. Copied from
/// `hlr::SECTION_TOL_REL` (softrender does not depend on hlr); a spec in
/// headless-render asserts the two agree.
pub const SECTION_TOL_REL: f64 = 16.0 * f32::EPSILON as f64;

struct Frame {
    view: [[f64; 4]; 3], // world → camera (rotation+translation rows)
    proj: Projection,
    width: u32,
    height: u32,
    focal: f64, // pixels per unit at z=1 (perspective) or per world unit (parallel)
    /// The section cut in camera space as `(normal, offset)`: a camera-space
    /// point `c` is removed when `normal . c - offset > 0`.
    section: Option<([f64; 3], f64)>,
    /// A point within this distance of the section plane counts as on it
    /// (kept); see [`SECTION_TOL_REL`].
    section_tol: f64,
    /// Perspective near plane, camera-space z (see [`NEAR_PLANE`]).
    near: f64,
}

/// `(right, up)` of a view along the unit vector `f`: the rule of
/// `hlr::view_basis` (softrender does not depend on hlr). An `up` that names
/// no direction across the view takes world +X as "right" (else +Y when the
/// view runs along X), orthogonalized against `f`.
fn view_basis(f: Vec3, up: Vec3) -> (Vec3, Vec3) {
    let longest = up.x.abs().max(up.y.abs()).max(up.z.abs());
    let up = if longest > 0.0 && longest.is_finite() {
        Vec3::new(up.x / longest, up.y / longest, up.z / longest)
    } else {
        up
    };
    let cross = f.cross(up);
    let across = (cross.length() >= 1e-9)
        .then(|| cross.normalized().ok())
        .flatten();
    let r = across.unwrap_or_else(|| {
        let seed = if f.x.abs() < 0.9 {
            Vec3::new(1.0, 0.0, 0.0)
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        };
        let right = seed - f * seed.dot(f);
        right * (1.0 / right.length())
    });
    (r, r.cross(f))
}

impl Frame {
    fn new(camera: &Camera, width: u32, height: u32) -> Frame {
        let f = (camera.target - camera.eye)
            .normalized()
            .unwrap_or(Vec3::new(0.0, -1.0, 0.0));
        let (r, u) = view_basis(f, camera.up);
        let e = camera.eye.to_vec();
        // Camera space: x right, y up, z forward (into the scene).
        let view = [
            [r.x, r.y, r.z, -r.dot(e)],
            [u.x, u.y, u.z, -u.dot(e)],
            [f.x, f.y, f.z, -f.dot(e)],
        ];
        // Last line of defense: a field of view a view cannot span (0°, a
        // negative one, 180° or more) is clamped here as well.
        let projection = match camera.projection {
            Projection::Perspective { fov_y_deg } => Projection::Perspective {
                fov_y_deg: kernel::CameraState::usable_fov(fov_y_deg),
            },
            parallel => parallel,
        };
        let focal = match projection {
            Projection::Perspective { fov_y_deg } => {
                (height as f64 * 0.5) / (fov_y_deg.to_radians() * 0.5).tan()
            }
            Projection::Parallel { half_height } => (height as f64 * 0.5) / half_height.max(1e-9),
        };
        Frame {
            view,
            proj: projection,
            width,
            height,
            focal,
            section: None,
            section_tol: 0.0,
            near: NEAR_PLANE,
        }
    }

    /// Installs a section cut given in world space; the side `normal`
    /// points toward is removed (the convention of `hlr::Section`).
    fn with_section(mut self, section: Option<(Point3, Vec3)>, scale: f64) -> Frame {
        if let Some((o, _)) = section {
            let scale = scale.max(o.x.abs()).max(o.y.abs()).max(o.z.abs());
            self.section_tol = scale * SECTION_TOL_REL;
        }
        self.section = section.and_then(|(origin, normal)| {
            let n = normal.normalized().ok()?;
            let nc = [
                self.view[0][0] * n.x + self.view[0][1] * n.y + self.view[0][2] * n.z,
                self.view[1][0] * n.x + self.view[1][1] * n.y + self.view[1][2] * n.z,
                self.view[2][0] * n.x + self.view[2][1] * n.y + self.view[2][2] * n.z,
            ];
            let oc = self.camera(origin);
            Some((nc, nc[0] * oc[0] + nc[1] * oc[1] + nc[2] * oc[2]))
        });
        self
    }

    /// Signed distance of a camera-space point past the section plane
    /// (positive = removed side).
    fn section_dist(&self, c: [f64; 3]) -> f64 {
        match self.section {
            Some((n, k)) => {
                let d = n[0] * c[0] + n[1] * c[1] + n[2] * c[2] - k;
                // On the plane counts as kept, as in hlr: tessellate's f32
                // positions scatter a face placed on the plane about it.
                if d.abs() <= self.section_tol { 0.0 } else { d }
            }
            None => -1.0,
        }
    }

    /// Cuts the triangles at the section plane (Sutherland-Hodgman, then a
    /// fan); every extra component is interpolated with the position.
    fn clip_section<const N: usize>(&self, tris: Vec<[[f64; N]; 3]>) -> Vec<[[f64; N]; 3]> {
        if self.section.is_none() {
            return tris;
        }
        let mut out = Vec::with_capacity(tris.len());
        for tri in tris {
            let d: Vec<f64> = tri
                .iter()
                .map(|v| self.section_dist([v[0], v[1], v[2]]))
                .collect();
            if d.iter().all(|&x| x <= 0.0) {
                out.push(tri);
                continue;
            }
            let mut poly: Vec<[f64; N]> = Vec::with_capacity(4);
            for i in 0..3 {
                let j = (i + 1) % 3;
                let (cur_in, next_in) = (d[i] <= 0.0, d[j] <= 0.0);
                if cur_in {
                    poly.push(tri[i]);
                }
                if cur_in != next_in {
                    let t = d[i] / (d[i] - d[j]);
                    let mut v = tri[i];
                    for (k, slot) in v.iter_mut().enumerate() {
                        *slot = tri[i][k] + (tri[j][k] - tri[i][k]) * t;
                    }
                    poly.push(v);
                }
            }
            match poly.len() {
                3 => out.push([poly[0], poly[1], poly[2]]),
                4 => {
                    out.push([poly[0], poly[1], poly[2]]);
                    out.push([poly[0], poly[2], poly[3]]);
                }
                _ => {}
            }
        }
        out
    }

    /// The part of a camera-space segment on the kept side of the section.
    fn clip_segment_section(&self, a: [f64; 3], b: [f64; 3]) -> Option<([f64; 3], [f64; 3])> {
        if self.section.is_none() {
            return Some((a, b));
        }
        let (da, db) = (self.section_dist(a), self.section_dist(b));
        let lerp = |t: f64| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t);
        match (da <= 0.0, db <= 0.0) {
            (true, true) => Some((a, b)),
            (true, false) => Some((a, lerp(da / (da - db)))),
            (false, true) => Some((lerp(da / (da - db)), b)),
            (false, false) => None,
        }
    }

    /// World point → camera space (x right, y up, z forward).
    fn camera(&self, p: Point3) -> [f64; 3] {
        let v = [p.x, p.y, p.z, 1.0];
        [
            dot4(&self.view[0], &v),
            dot4(&self.view[1], &v),
            dot4(&self.view[2], &v),
        ]
    }

    /// Camera-space point (already at or beyond the near plane under
    /// perspective) → (screen x, screen y, camera-space depth).
    fn screen(&self, c: [f64; 3]) -> (f32, f32, f32) {
        let (sx, sy) = match self.proj {
            Projection::Perspective { .. } => {
                let z = c[2].max(self.near);
                (c[0] / z * self.focal, c[1] / z * self.focal)
            }
            Projection::Parallel { .. } => (c[0] * self.focal, c[1] * self.focal),
        };
        (
            (self.width as f64 * 0.5 + sx) as f32,
            (self.height as f64 * 0.5 - sy) as f32,
            c[2] as f32,
        )
    }

    /// The part of a camera-space triangle in front of the near plane, as
    /// 0, 1 or 2 triangles (Sutherland–Hodgman against `z >= self.near`,
    /// then a fan). A triangle with a vertex behind the eye — a long
    /// ceiling sheet in a close view — is CUT at the plane, not dropped:
    /// dropping it made whatever lay behind it show through. Parallel
    /// projection has no behind-the-eye, so nothing is clipped there.
    fn clip_triangle<const N: usize>(&self, tri: [[f64; N]; 3]) -> Vec<[[f64; N]; 3]> {
        if matches!(self.proj, Projection::Parallel { .. }) || tri.iter().all(|v| v[2] >= self.near)
        {
            return vec![tri];
        }
        let mut poly: Vec<[f64; N]> = Vec::with_capacity(4);
        for i in 0..3 {
            let (cur, next) = (tri[i], tri[(i + 1) % 3]);
            let (cur_in, next_in) = (cur[2] >= self.near, next[2] >= self.near);
            if cur_in {
                poly.push(cur);
            }
            if cur_in != next_in {
                poly.push(lerp_to_plane(cur, next, self.near));
            }
        }
        match poly.len() {
            3 => vec![[poly[0], poly[1], poly[2]]],
            4 => vec![[poly[0], poly[1], poly[2]], [poly[0], poly[2], poly[3]]],
            _ => Vec::new(),
        }
    }

    /// The part of a camera-space segment in front of the near plane.
    fn clip_segment(&self, a: [f64; 3], b: [f64; 3]) -> Option<([f64; 3], [f64; 3])> {
        if matches!(self.proj, Projection::Parallel { .. }) {
            return Some((a, b));
        }
        match (a[2] >= self.near, b[2] >= self.near) {
            (true, true) => Some((a, b)),
            (true, false) => Some((a, lerp_to_plane(a, b, self.near))),
            (false, true) => Some((lerp_to_plane(a, b, self.near), b)),
            (false, false) => None,
        }
    }
}

/// Where the segment `a → b` crosses `z = near`.
/// Every extra component (the UV and normal a clipped triangle carries) is
/// interpolated along with the position.
fn lerp_to_plane<const N: usize>(a: [f64; N], b: [f64; N], near: f64) -> [f64; N] {
    let t = (near - a[2]) / (b[2] - a[2]);
    let mut out = a;
    for i in 0..N {
        out[i] = a[i] + (b[i] - a[i]) * t;
    }
    out[2] = near;
    out
}

fn dot4(row: &[f64; 4], v: &[f64; 4]) -> f64 {
    row[0] * v[0] + row[1] * v[1] + row[2] * v[2] + row[3] * v[3]
}

/// Renders the items. Deterministic: identical inputs give identical
/// bytes, whatever the platform.
pub fn render(
    items: &[RenderItem],
    camera: &Camera,
    width: u32,
    height: u32,
) -> Result<Rendered, RenderError> {
    render_with_background(items, camera, width, height, BACKGROUND)
}

/// [`render`] with a chosen fill for untouched pixels. Only the color
/// buffer sees `background`; the id buffer (0 = background), depth, and
/// normals passes are unchanged.
pub fn render_with_background(
    items: &[RenderItem],
    camera: &Camera,
    width: u32,
    height: u32,
    background: [u8; 4],
) -> Result<Rendered, RenderError> {
    render_section(items, camera, width, height, background, None, None)
}

/// [`render_with_background`] with an optional section cut `(origin,
/// normal)`: geometry on the side `normal` points toward is removed, and a
/// triangle the plane crosses is cut at it before rasterizing (the side
/// convention of `hlr::Section`: points with `(p - origin) . normal <= 0`
/// are kept). No cap face is drawn. `None` renders exactly as
/// [`render_with_background`].
///
/// With `see_through`, the palette the meshes' materials come from, a
/// surface whose material has alpha below 255 is blended in the color
/// buffer: opaque surfaces and every item's edges first, then the
/// see-through surfaces back to front, pixel by pixel and across items.
/// Texture alpha is not sampled. The id, depth and normals passes report
/// the nearest surface, see-through or not. `None` draws every surface
/// opaque.
pub fn render_section(
    items: &[RenderItem],
    camera: &Camera,
    width: u32,
    height: u32,
    background: [u8; 4],
    section: Option<(Point3, Vec3)>,
    see_through: Option<&MaterialPalette>,
) -> Result<Rendered, RenderError> {
    if items.len() > u16::MAX as usize {
        // One past this and `palette.len() as u16` would wrap to the
        // background sentinel — refuse typed instead.
        return Err(RenderError::TooManyItems);
    }
    let scene_scale = if section.is_some() {
        let mut m = 0.0f64;
        for item in items {
            for c in item.mesh.positions.as_chunks::<3>().0 {
                let q = item
                    .pose
                    .apply_point(Point3::new(c[0] as f64, c[1] as f64, c[2] as f64));
                m = m.max(q.x.abs()).max(q.y.abs()).max(q.z.abs());
            }
        }
        m
    } else {
        0.0
    };

    let mut frame = Frame::new(camera, width, height).with_section(section, scene_scale);
    frame.near = near_plane(camera, items);
    let palette: Vec<u64> = items.iter().map(|item| item.sid).collect();

    let mut out = draw_surfaces(items, camera, &frame, background, see_through, false);
    // The passes above are the nearest surface's, see-through or not; only
    // the picture is drawn again when something in it is see-through.
    if let Some(materials) = see_through
        && items.iter().any(|item| has_see_through(item, materials))
    {
        let mut picture = draw_surfaces(items, camera, &frame, background, see_through, true);
        blend_see_through(items, camera, &frame, materials, &mut picture);
        out.rgba = picture.rgba;
    }

    Ok(Rendered {
        width,
        height,
        rgba: out.rgba,
        ids: out.ids,
        id_palette_sids: palette,
        depth: out.depth,
        normals: out.normals,
    })
}

/// The buffers of one drawing of the items.
struct Buffers {
    rgba: Vec<u8>,
    /// The faces' depth.
    depth: Vec<f32>,
    /// The faces' planes, which hide the edge lines behind them.
    planes: FacePlanes,
    /// The depth of the edge line at each pixel that has one.
    lines: Vec<f32>,
    normals: Vec<u8>,
    ids: Vec<u16>,
    /// Where the surface drawn is a face's painted back.
    painted_back: Vec<bool>,
}

/// Draws every item's faces and edge lines. `opaque_only` leaves out the
/// see-through surfaces of `see_through`.
fn draw_surfaces(
    items: &[RenderItem],
    camera: &Camera,
    frame: &Frame,
    background: [u8; 4],
    see_through: Option<&MaterialPalette>,
    opaque_only: bool,
) -> Buffers {
    let (width, height) = (frame.width, frame.height);
    let n = (width as usize) * (height as usize);
    let mut out = Buffers {
        rgba: background.repeat(n),
        depth: vec![f32::INFINITY; n],
        planes: FacePlanes {
            slopes: vec![[0.0; 2]; n],
        },
        lines: vec![f32::INFINITY; n],
        normals: [128u8, 128, 255].repeat(n),
        ids: vec![0u16; n],
        painted_back: vec![false; n],
    };
    // Every face first and every edge line after, so a line is tested
    // against the whole picture whichever item it belongs to.
    for (index, item) in items.iter().enumerate() {
        let mut target = Target::Surfaces {
            opaque_only,
            id_index: index as u16 + 1, // 0 is background
            out: &mut out,
        };
        draw_faces(item, camera, frame, see_through, &mut target);
    }
    let mut lines = std::mem::take(&mut out.lines);
    for (index, item) in items.iter().enumerate() {
        draw_lines(item, index, frame, &mut lines, &mut out);
    }
    out.lines = lines;
    out
}

/// The alpha of a material that lets what lies behind it show.
fn see_through_alpha(materials: &MaterialPalette, material: Option<MaterialId>) -> Option<u8> {
    let alpha = materials.get(material?)?.color.a;
    (alpha < u8::MAX).then_some(alpha)
}

fn has_see_through(item: &RenderItem, materials: &MaterialPalette) -> bool {
    item.mesh
        .groups
        .iter()
        .any(|g| see_through_alpha(materials, g.material).is_some())
}

/// One see-through surface's share of one pixel.
struct Fragment {
    pixel: u32,
    z: f32,
    color: [u8; 3],
    alpha: u8,
    /// A face's painted back.
    back: bool,
}

/// The pixels [`blend_see_through`] holds fragments for at a time, which
/// bounds its memory at any picture size.
const BLEND_BAND_PIXELS: u32 = 1 << 18;

/// Blends the see-through surfaces over `picture`, which holds the opaque
/// ones and the edge lines: in each pixel, those nearer than what is there,
/// farthest first. Nothing writes depth.
fn blend_see_through(
    items: &[RenderItem],
    camera: &Camera,
    frame: &Frame,
    materials: &MaterialPalette,
    picture: &mut Buffers,
) {
    let (width, height) = (frame.width, frame.height);
    // A line on a pane or in front of it stays as drawn.
    let under: Vec<f32> = picture
        .depth
        .iter()
        .zip(&picture.lines)
        .map(|(face, line)| face.min(*line))
        .collect();
    let band = (BLEND_BAND_PIXELS / width.max(1)).max(1);
    let mut fragments: Vec<Fragment> = Vec::new();
    for first_row in (0..height).step_by(band as usize) {
        fragments.clear();
        for item in items.iter().filter(|i| has_see_through(i, materials)) {
            let mut target = Target::Glass {
                opaque: &under,
                opaque_back: &picture.painted_back,
                first_row,
                end_row: first_row.saturating_add(band).min(height),
                alpha: u8::MAX,
                back: false,
                fragments: &mut fragments,
            };
            draw_faces(item, camera, frame, Some(materials), &mut target);
        }
        // Stable: surfaces at one depth blend in the order drawn.
        fragments.sort_by(|a, b| a.pixel.cmp(&b.pixel).then(b.z.total_cmp(&a.z)));
        for pixel in fragments.chunk_by(|a, b| a.pixel == b.pixel) {
            let idx = pixel[0].pixel as usize;
            let out = &mut picture.rgba[idx * 4..idx * 4 + 4];
            for f in pixel {
                // A painted back stands in for the face's own back side.
                let covered = !f.back
                    && pixel.iter().any(|b| {
                        b.back && (b.z - f.z).abs() <= BACK_DEPTH_BIAS * (1.0 + f.z.abs())
                    });
                if !covered {
                    blend_over(out, f.color, f.alpha);
                }
            }
        }
    }
}

/// `color` at `alpha` (above 0) over one straight-alpha RGBA pixel.
fn blend_over(under: &mut [u8], color: [u8; 3], alpha: u8) {
    let a = f32::from(alpha) / 255.0;
    let kept = f32::from(under[3]) / 255.0 * (1.0 - a);
    let total = a + kept;
    for i in 0..3 {
        under[i] = ((f32::from(color[i]) * a + f32::from(under[i]) * kept) / total).round() as u8;
    }
    under[3] = (total * 255.0).round() as u8;
}

/// Fills one item's triangles into `target`.
fn draw_faces(
    item: &RenderItem,
    camera: &Camera,
    frame: &Frame,
    see_through: Option<&MaterialPalette>,
    target: &mut Target,
) {
    let (width, height) = (frame.width, frame.height);
    let mesh = item.mesh;
    // Pose every vertex into camera space once.
    let mut cams: Vec<[f64; 3]> = Vec::with_capacity(mesh.positions.len() / 3);
    let mut world_normals: Vec<Vec3> = Vec::with_capacity(mesh.normals.len() / 3);
    for i in (0..mesh.positions.len()).step_by(3) {
        let p = item.pose.apply_point(Point3::new(
            mesh.positions[i] as f64,
            mesh.positions[i + 1] as f64,
            mesh.positions[i + 2] as f64,
        ));
        cams.push(frame.camera(p));
    }
    for i in (0..mesh.normals.len()).step_by(3) {
        // Inverse-transpose, so a group or instance posed with a
        // non-uniform scale keeps normals perpendicular to its faces.
        let v = item.pose.apply_normal(Vec3::new(
            mesh.normals[i] as f64,
            mesh.normals[i + 1] as f64,
            mesh.normals[i + 2] as f64,
        ));
        world_normals.push(v.normalized().unwrap_or(Vec3::new(0.0, 0.0, 1.0)));
    }
    let view_dir = (camera.target - camera.eye)
        .normalized()
        .unwrap_or(Vec3::new(0.0, -1.0, 0.0));
    let perspective = matches!(frame.proj, Projection::Perspective { .. });

    // A Smooth surface (the only mesh with a cage wire) is made of child
    // quads that are not flat.
    let smoothed = !mesh.cage_edge_positions.is_empty();

    // Painted backs follow the faces they lie on (tessellate orders the
    // groups so), and win the depth tie with them where they are seen.
    for group in &mesh.groups {
        let alpha = see_through.and_then(|p| see_through_alpha(p, group.material));
        match target {
            Target::Surfaces {
                opaque_only: true, ..
            } if alpha.is_some() => continue,
            Target::Glass { .. } if alpha.is_none_or(|a| a == 0) => continue,
            _ => {}
        }
        // A textured material's decoded image, sampled by UV below.
        let texture = group
            .material
            .and_then(|m| item.textures.and_then(|t| t.get(m)));
        let tris = mesh.indices[group.start as usize..(group.start + group.count) as usize]
            .as_chunks::<3>()
            .0
            .iter();
        for tri in tris {
            let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            let uv_of = |i: usize| -> [f64; 2] {
                match (mesh.uvs.get(i * 2), mesh.uvs.get(i * 2 + 1)) {
                    (Some(&u), Some(&v)) => [u as f64, v as f64],
                    _ => [0.0, 0.0],
                }
            };
            // Camera-space position, UV and world normal: whatever the
            // clips interpolate stays with its corner.
            let corner = |i: usize| {
                let uv = uv_of(i);
                let n = world_normals[i];
                [
                    cams[i][0], cams[i][1], cams[i][2], uv[0], uv[1], n.x, n.y, n.z,
                ]
            };
            let clipped =
                frame.clip_section(frame.clip_triangle([corner(a), corner(b), corner(c)]));
            if clipped.is_empty() {
                continue; // wholly behind the near plane
            }
            let local = |i: usize| {
                Point3::new(
                    mesh.positions[i * 3] as f64,
                    mesh.positions[i * 3 + 1] as f64,
                    mesh.positions[i * 3 + 2] as f64,
                )
            };
            // The triangle's own normal, from its winding: it says which
            // side the viewer sees. A triangle too thin to have one takes
            // its first corner's.
            let own = || {
                let u = (local(b) - local(a)).normalized().ok()?;
                let v = (local(c) - local(a)).normalized().ok()?;
                item.pose.apply_normal(u.cross(v)).normalized().ok()
            };
            let geom = own().unwrap_or(world_normals[a]);
            let toward = if perspective {
                item.pose.apply_point(local(a)) - camera.eye
            } else {
                view_dir
            };
            // A painted back draws one-sided: only where its own winding
            // faces the viewer. Faces themselves are two-sided. A Smooth
            // surface's quad is judged by its first corner's normal,
            // which both its triangles share.
            if group.back {
                let facing = if smoothed { world_normals[a] } else { geom };
                if facing.dot(toward) >= 0.0 {
                    continue;
                }
            }
            let surface = Surface {
                color: [
                    mesh.colors[a * 3],
                    mesh.colors[a * 3 + 1],
                    mesh.colors[a * 3 + 2],
                ],
                view: &frame.view,
                view_dir,
                // Seen from behind, the whole triangle's normals turn to
                // the viewer together.
                side: if geom.dot(toward) > 0.0 { -1.0 } else { 1.0 },
            };
            // Equal corner normals (a flat face) give one value for the
            // whole triangle, exact in every pixel.
            let flat = (world_normals[a] == world_normals[b]
                && world_normals[a] == world_normals[c])
                .then(|| surface.lit(world_normals[a], true));
            for piece in &clipped {
                let (pa, pb, pc) = (
                    frame.screen([piece[0][0], piece[0][1], piece[0][2]]),
                    frame.screen([piece[1][0], piece[1][1], piece[1][2]]),
                    frame.screen([piece[2][0], piece[2][1], piece[2][2]]),
                );
                let shading = Shading {
                    surface: &surface,
                    flat,
                    normals: piece.map(|v| Vec3::new(v[5], v[6], v[7])),
                    fallback: geom,
                };
                let sampler = texture.map(|image| TextureFill {
                    image,
                    uv: piece.map(|v| [v[3] as f32, v[4] as f32]),
                });
                if let Target::Glass {
                    alpha: a, back: b, ..
                } = target
                {
                    *a = alpha.unwrap_or(u8::MAX);
                    *b = group.back;
                }
                fill_triangle(
                    pa,
                    pb,
                    pc,
                    &shading,
                    sampler.as_ref(),
                    perspective,
                    width,
                    height,
                    target,
                    if group.back { BACK_DEPTH_BIAS } else { 0.0 },
                );
            }
        }
    }
}

/// The plane of the face that shows at each pixel, as its change per pixel
/// in x and y: of `1/z` under perspective, of `z` under parallel projection.
/// With the depth at the pixel's center it gives the face's depth anywhere
/// near.
struct FacePlanes {
    slopes: Vec<[f32; 2]>,
}

impl FacePlanes {
    /// Whether the face at pixel `idx`, `depth` deep at the pixel's center,
    /// lies in front of a point `offset` pixels from that center at depth
    /// `z`. The face's plane is taken AT the point, so a line on the face is
    /// never behind it however edge-on the face is seen, and a line any real
    /// distance behind it always is.
    fn hides(&self, idx: usize, depth: f32, offset: (f32, f32), z: f32, perspective: bool) -> bool {
        if !depth.is_finite() {
            return false;
        }
        let [gx, gy] = self.slopes[idx];
        let along = gx * offset.0 + gy * offset.1;
        let slack = ON_FACE_PIXELS * (gx.abs() + gy.abs());
        let behind = z - ON_FACE_REL * (1.0 + z.abs());
        if perspective {
            // In 1/z, where a face is linear; larger is nearer. A plane run
            // past its horizon there is behind the eye and hides nothing.
            (1.0 / depth + along - slack) * behind > 1.0
        } else {
            behind > depth + along + slack
        }
    }
}

/// Draws the hard edges of `items[index]` over the faces in `out`; soft
/// edges are deliberately suppressed. `lines` holds the depth of the line at
/// each pixel that has one.
fn draw_lines(
    item: &RenderItem,
    index: usize,
    frame: &Frame,
    lines: &mut [f32],
    out: &mut Buffers,
) {
    let perspective = matches!(frame.proj, Projection::Perspective { .. });
    for (p0, p1) in item_edges(item.mesh) {
        let c0 = frame.camera(item.pose.apply_point(p0));
        let c1 = frame.camera(item.pose.apply_point(p1));
        let cut = frame
            .clip_segment(c0, c1)
            .and_then(|(a, b)| frame.clip_segment_section(a, b));
        if let Some((c0, c1)) = cut {
            draw_edge(
                frame.screen(c0),
                frame.screen(c1),
                perspective,
                frame.width,
                frame.height,
                &mut out.rgba,
                lines,
                Some((&out.planes, &out.depth)),
                &mut out.ids,
                index as u16 + 1,
            );
        }
    }
}

fn item_edges(mesh: &tessellate::RenderMesh) -> impl Iterator<Item = (Point3, Point3)> + '_ {
    mesh.edge_positions.as_chunks::<6>().0.iter().map(|s| {
        (
            Point3::new(s[0] as f64, s[1] as f64, s[2] as f64),
            Point3::new(s[3] as f64, s[4] as f64, s[5] as f64),
        )
    })
}

/// What a textured triangle samples per pixel.
struct TextureFill<'a> {
    image: &'a Image,
    /// UV of the (possibly clipped) triangle's three corners.
    uv: [[f32; 2]; 3],
}

/// What one triangle's pixels share: its material color and how a normal
/// is seen.
struct Surface<'a> {
    color: [f32; 3],
    /// World to camera.
    view: &'a [[f64; 4]; 3],
    view_dir: Vec3,
    /// `-1` when the triangle is seen from behind.
    side: f64,
}

/// One pixel's light: the material color times the headlight shade
/// (0..=1), and the normals pass's bytes.
#[derive(Clone, Copy)]
struct Lit {
    tint: [f32; 3],
    normal: [u8; 3],
}

impl Surface<'_> {
    /// Lights a unit world normal. `flat` says the whole triangle has it.
    fn lit(&self, n: Vec3, flat: bool) -> Lit {
        // Headlight shade. A flat face is lit from whichever side shows. An
        // interpolated normal turned from the viewer takes no headlight:
        // mirroring it back would band the inside of a face.
        let toward = -self.side * n.dot(self.view_dir);
        let lambert = if flat { toward.abs() } else { toward.max(0.0) } as f32;
        let shade = AMBIENT + (1.0 - AMBIENT) * lambert.clamp(0.0, 1.0);
        // Camera space for the normals pass: x right, y up, z toward the
        // viewer.
        let row = |r: usize| {
            self.side * (self.view[r][0] * n.x + self.view[r][1] * n.y + self.view[r][2] * n.z)
        };
        let to_byte = |v: f64| ((v * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
        Lit {
            tint: self.color.map(|c| c * shade),
            normal: [to_byte(row(0)), to_byte(row(1)), to_byte(-row(2))],
        }
    }
}

/// The smooth shading of one (possibly clipped) triangle.
struct Shading<'a> {
    surface: &'a Surface<'a>,
    /// Set when every pixel is lit alike.
    flat: Option<Lit>,
    /// World normals of the three corners.
    normals: [Vec3; 3],
    /// Used where the corner normals cancel out.
    fallback: Vec3,
}

impl Shading<'_> {
    /// The light at a pixel with these corner weights (summing to 1).
    fn at(&self, w: [f32; 3]) -> Lit {
        self.flat.unwrap_or_else(|| {
            let [a, b, c] = self.normals;
            let n = a * w[0] as f64 + b * w[1] as f64 + c * w[2] as f64;
            self.surface
                .lit(n.normalized().unwrap_or(self.fallback), false)
        })
    }
}

/// Where [`fill_triangle`]'s pixels go.
enum Target<'a> {
    /// Depth tested and written, with every pass.
    Surfaces {
        opaque_only: bool,
        id_index: u16,
        out: &'a mut Buffers,
    },
    /// See-through: tested against the opaque depth in rows
    /// `first_row..end_row`, and kept to be blended.
    Glass {
        opaque: &'a [f32],
        /// Where that opaque surface is a face's painted back.
        opaque_back: &'a [bool],
        first_row: u32,
        end_row: u32,
        alpha: u8,
        back: bool,
        fragments: &'a mut Vec<Fragment>,
    },
}

#[allow(clippy::too_many_arguments)]
fn fill_triangle(
    a: (f32, f32, f32),
    b: (f32, f32, f32),
    c: (f32, f32, f32),
    shading: &Shading,
    texture: Option<&TextureFill>,
    perspective: bool,
    width: u32,
    height: u32,
    target: &mut Target,
    depth_bias: f32,
) {
    let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as i64;
    let max_x = (a.0.max(b.0).max(c.0).ceil() as i64).min(width as i64 - 1);
    let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as i64;
    let max_y = (a.1.max(b.1).max(c.1).ceil() as i64).min(height as i64 - 1);
    let (min_y, max_y) = match target {
        Target::Surfaces { .. } => (min_y, max_y),
        Target::Glass {
            first_row, end_row, ..
        } => (
            min_y.max(i64::from(*first_row)),
            max_y.min(i64::from(*end_row) - 1),
        ),
    };
    if min_x > max_x || min_y > max_y {
        return;
    }
    let area = edge_fn(a, b, (c.0, c.1));
    if area.abs() < 1e-12 {
        return;
    }
    // The plane's change per pixel (see [`FacePlanes`]).
    let slope = {
        let at = |z: f32| if perspective { 1.0 / z } else { z };
        let (za, zb, zc) = (at(a.2), at(b.2), at(c.2));
        [
            (za * (b.1 - c.1) + zb * (c.1 - a.1) + zc * (a.1 - b.1)) / area,
            (za * (c.0 - b.0) + zb * (a.0 - c.0) + zc * (b.0 - a.0)) / area,
        ]
    };
    for y in min_y..=max_y {
        let Some((from, to)) = row_span([a, b, c], area, y, (min_x, max_x)) else {
            continue;
        };
        for x in from..=to {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = edge_fn(b, c, p) / area;
            let w1 = edge_fn(c, a, p) / area;
            let w2 = edge_fn(a, b, p) / area;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            // Screen-space barycentric weights are affine in 1/z, not z,
            // under perspective (linear z here provably misorders steeply
            // tilted triangles); parallel projection is affine in z itself.
            let z = if perspective {
                1.0 / (w0 / a.2 + w1 / b.2 + w2 / c.2)
            } else {
                w0 * a.2 + w1 * b.2 + w2 * c.2
            };
            let idx = (y as usize) * (width as usize) + (x as usize);
            let (limit, bias) = match target {
                Target::Surfaces { out, .. } => (out.depth[idx], depth_bias),
                Target::Glass {
                    opaque,
                    opaque_back,
                    back,
                    ..
                } => {
                    // An opaque painted back stands in for the back of the
                    // face it lies on, so that face's glass front must be
                    // clearly in front of it to show.
                    let under_back = opaque_back[idx] && !*back;
                    let bias = if under_back {
                        -BACK_DEPTH_BIAS
                    } else {
                        depth_bias
                    };
                    (opaque[idx], bias)
                }
            };
            if z - bias * (1.0 + z.abs()) < limit {
                // Corner values are affine in 1/z under perspective: weight
                // each corner by w/z, then renormalize.
                let k = if perspective {
                    let (k0, k1, k2) = (w0 / a.2, w1 / b.2, w2 / c.2);
                    let inv = 1.0 / (k0 + k1 + k2);
                    [k0 * inv, k1 * inv, k2 * inv]
                } else {
                    [w0, w1, w2]
                };
                let lit = shading.at(k);
                let base = match texture {
                    None => [1.0; 3],
                    Some(t) => {
                        let u = k[0] * t.uv[0][0] + k[1] * t.uv[1][0] + k[2] * t.uv[2][0];
                        let v = k[0] * t.uv[0][1] + k[1] * t.uv[1][1] + k[2] * t.uv[2][1];
                        let texel = t.image.sample(u, v);
                        [texel[0], texel[1], texel[2]]
                    }
                };
                let px = [0, 1, 2].map(|i| (base[i] * lit.tint[i] * 255.0).clamp(0.0, 255.0) as u8);
                match target {
                    Target::Surfaces { id_index, out, .. } => {
                        out.depth[idx] = z;
                        out.planes.slopes[idx] = slope;
                        out.ids[idx] = *id_index;
                        out.rgba[idx * 4..idx * 4 + 4].copy_from_slice(&[px[0], px[1], px[2], 255]);
                        // Only a painted back is drawn with a bias.
                        out.painted_back[idx] = depth_bias > 0.0;
                        out.normals[idx * 3..idx * 3 + 3].copy_from_slice(&lit.normal);
                    }
                    Target::Glass {
                        alpha,
                        back,
                        fragments,
                        ..
                    } => fragments.push(Fragment {
                        pixel: idx as u32,
                        z,
                        color: px,
                        alpha: *alpha,
                        back: *back,
                    }),
                }
            }
        }
    }
}

/// The pixels of row `y` within `min_x..=max_x` a triangle can cover, or
/// `None` for none: what keeps a long thin triangle from costing its whole
/// bounding box. It never leaves out a pixel [`fill_triangle`]'s own test
/// takes: each edge is solved for x with room for the rounding that test
/// makes in `f32`, and a pixel to spare. `area` is the triangle's
/// [`edge_fn`] value.
fn row_span(
    corners: [(f32, f32, f32); 3],
    area: f32,
    y: i64,
    (min_x, max_x): (i64, i64),
) -> Option<(i64, i64)> {
    let finite = |p: &(f32, f32, f32)| p.0.is_finite() && p.1.is_finite();
    if !area.is_finite() || !corners.iter().all(finite) {
        return Some((min_x, max_x));
    }
    let side = f64::from(area.signum());
    let py = y as f64 + 0.5;
    let (first, last) = (min_x as f64 + 0.5, max_x as f64 + 0.5);
    let (mut from, mut to) = (min_x, max_x);
    for i in 0..3 {
        let (a, b) = (corners[i], corners[(i + 1) % 3]);
        let (ax, ay) = (f64::from(a.0), f64::from(a.1));
        let (dx, dy) = (f64::from(b.0) - ax, f64::from(b.1) - ay);
        // The edge function is `dx * (py - ay) - dy * (px - ax)`; the pixel
        // is inside while it has the area's sign, give or take `slack`.
        let reach = (first - ax).abs().max((last - ax).abs());
        let slack = 8.0 * f64::from(f32::EPSILON) * ((dx * (py - ay)).abs() + dy.abs() * reach)
            + f64::from(f32::MIN_POSITIVE) * (1.0 + f64::from(area).abs());
        let at_a = side * dx * (py - ay) + slack;
        let slope = -side * dy;
        if slope == 0.0 {
            if at_a < 0.0 {
                return None;
            }
            continue;
        }
        let cross = ax - at_a / slope - 0.5;
        if slope > 0.0 {
            from = from.max((cross.floor() as i64).saturating_sub(1));
        } else {
            to = to.min((cross.ceil() as i64).saturating_add(1));
        }
    }
    (from <= to).then_some((from, to))
}

fn edge_fn(a: (f32, f32, f32), b: (f32, f32, f32), p: (f32, f32)) -> f32 {
    (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
}

/// The parameter span `[t0, t1]` of the segment `a → b` inside the image
/// rectangle (Liang–Barsky), or `None` when it misses it or is not finite.
fn visible_span(
    a: (f32, f32, f32),
    b: (f32, f32, f32),
    width: u32,
    height: u32,
) -> Option<(f64, f64)> {
    let (ax, ay) = (a.0 as f64, a.1 as f64);
    let (dx, dy) = (b.0 as f64 - ax, b.1 as f64 - ay);
    if !(ax.is_finite() && ay.is_finite() && dx.is_finite() && dy.is_finite()) {
        return None;
    }
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [
        (-dx, ax),
        (dx, width as f64 - ax),
        (-dy, ay),
        (dy, height as f64 - ay),
    ] {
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
        }
    }
    (t0 <= t1).then_some((t0, t1))
}

/// [`draw_edge`] over a picture with no id-buffer.
#[cfg(test)]
fn draw_line(
    a: (f32, f32, f32),
    b: (f32, f32, f32),
    perspective: bool,
    width: u32,
    height: u32,
    rgba: &mut [u8],
    depth: &mut [f32],
) {
    let mut ids = vec![1; depth.len()];
    draw_edge(
        a,
        b,
        perspective,
        width,
        height,
        rgba,
        depth,
        None,
        &mut ids,
        1,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_edge(
    a: (f32, f32, f32),
    b: (f32, f32, f32),
    perspective: bool,
    width: u32,
    height: u32,
    rgba: &mut [u8],
    lines: &mut [f32],
    faces: Option<(&FacePlanes, &[f32])>,
    ids: &mut [u16],
    id_index: u16,
) {
    let steps = (b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil().max(1.0) as usize;
    // Visit only the steps whose point can land on the image. A segment
    // that grazes the camera plane projects to coordinates in the millions
    // (or, before the near-plane clip, the trillions: KB-23, a snapshot
    // that never returned), and walking every step of it to discard all but
    // a few hundred is the hang. Each step's point is placed in f64, as the
    // span is found: the step index and count are exact there (to 2^53
    // steps, where f32 stops at 2^24) and the point lands within a hair of
    // the true line, so a step outside the span's one-step margin is off
    // the image and the pixels drawn are the ones walking every step draws.
    let Some((t0, t1)) = visible_span(a, b, width, height) else {
        return;
    };
    let first = ((t0 * steps as f64).floor() as usize).saturating_sub(1);
    let last = (((t1 * steps as f64).ceil() as usize).saturating_add(1)).min(steps);
    let (a, b) = (
        (a.0 as f64, a.1 as f64, a.2 as f64),
        (b.0 as f64, b.1 as f64, b.2 as f64),
    );
    for i in first..=last {
        let t = i as f64 / steps as f64;
        let x = a.0 + (b.0 - a.0) * t;
        let y = a.1 + (b.1 - a.1) * t;
        let z_surface = if perspective {
            1.0 / ((1.0 - t) / a.2 + t / b.2)
        } else {
            a.2 + (b.2 - a.2) * t
        } as f32;
        let z = z_surface - EDGE_DEPTH_BIAS * (1.0 + z_surface.abs());
        if x < 0.0 || y < 0.0 || x >= width as f64 || y >= height as f64 {
            continue;
        }
        let idx = (y as usize) * (width as usize) + (x as usize);
        let hidden = faces.is_some_and(|(planes, depth)| {
            let offset = (
                (x - (x.floor() + 0.5)) as f32,
                (y - (y.floor() + 0.5)) as f32,
            );
            planes.hides(idx, depth[idx], offset, z_surface, perspective)
        });
        if !hidden && z <= lines[idx] {
            lines[idx] = z;
            rgba[idx * 4..idx * 4 + 4].copy_from_slice(&EDGE_COLOR);
            // The line is what shows here, so the pixel is its item's.
            ids[idx] = id_index;
        }
    }
}

// ------------------------------------------------------------ document scenes

/// One document scene item, OWNING its tessellated mesh —
/// [`RenderItem`] only borrows one, so this is what lives long enough to
/// build a render list from. Shared by every headless caller that renders a
/// whole [`kernel::Document`] (`hew-cli`'s snapshot host, the library
/// thumbnail path) so the traversal cannot drift between them.
pub struct DocumentItem {
    pub mesh: tessellate::RenderMesh,
    pub pose: Transform,
    pub sid: u64,
    /// The document's decoded textures, shared by every item of one
    /// [`document_items`] call.
    pub textures: Arc<TextureSet>,
}

impl DocumentItem {
    /// This item as a render item.
    pub fn as_render_item(&self) -> RenderItem<'_> {
        RenderItem {
            mesh: &self.mesh,
            pose: self.pose,
            sid: self.sid,
            textures: Some(&self.textures),
        }
    }
}

/// Whether a node, or any group above it, is user-hidden (SketchUp "Hide" —
/// view state a headless render must respect, both for pixels and for view
/// fitting).
fn node_or_ancestor_hidden(doc: &kernel::Document, node: kernel::NodeId) -> bool {
    if doc.node_user_hidden(node) {
        return true;
    }
    let mut cursor = doc.node_parent(node);
    // A parent cycle (malformed data) ends the climb: a group met twice.
    let mut seen = std::collections::BTreeSet::new();
    while let Some(group) = cursor {
        if !seen.insert(group) {
            break;
        }
        if doc.node_user_hidden(kernel::NodeId::Group(group)) {
            return true;
        }
        cursor = doc.node_parent(kernel::NodeId::Group(group));
    }
    false
}

/// The hidden leaf sets a render skips: object handles and instance
/// handles, as `kernel::Document::hidden_leaves` (the document's own view
/// state — user-hidden nodes AND hidden tags) or a Scene's
/// `ResolvedScene` (docs/design/scenes.md §7) produce them.
#[derive(Debug, Clone, Default)]
pub struct HiddenLeaves {
    pub objects: std::collections::BTreeSet<kernel::ObjectId>,
    pub instances: std::collections::BTreeSet<kernel::InstanceId>,
}

impl HiddenLeaves {
    /// The document's current hidden state.
    pub fn of_document(doc: &kernel::Document) -> HiddenLeaves {
        let (objects, instances) = doc.hidden_leaves();
        HiddenLeaves {
            objects: objects.into_iter().collect(),
            instances: instances.into_iter().collect(),
        }
    }

    /// From explicit lists (a resolved Scene's leaf sets).
    pub fn from_lists(
        objects: &[kernel::ObjectId],
        instances: &[kernel::InstanceId],
    ) -> HiddenLeaves {
        HiddenLeaves {
            objects: objects.iter().copied().collect(),
            instances: instances.iter().copied().collect(),
        }
    }
}

/// Tessellates every visible scene item of `doc`: each visible world object
/// at identity pose, and each placed instance's definition members at the
/// instance's own pose — tagged with the INSTANCE's stable id, so pixels
/// report the instance, not the shared definition. Hidden geometry — the
/// document's user-hidden nodes (and nodes under user-hidden groups) AND
/// nodes under a hidden tag, exactly the set the app's own viewport hides —
/// is skipped; an object that fails to tessellate is skipped, not fatal,
/// so one bad object cannot blank a whole render.
pub fn document_items(doc: &kernel::Document) -> Vec<DocumentItem> {
    document_items_hiding(doc, &HiddenLeaves::of_document(doc))
}

/// [`document_items`] with an explicit hidden set — a Scene's resolved
/// leaf sets (docs/design/scenes.md §7) instead of the document's own.
/// `hidden` is authoritative: the document's live user-hidden flags are
/// not applied on top (build it with [`HiddenLeaves::of_document`] for the
/// live view).
pub fn document_items_hiding(doc: &kernel::Document, hidden: &HiddenLeaves) -> Vec<DocumentItem> {
    let mut items = document_geometry_hiding(doc, hidden);
    attach_textures(doc, &mut items);
    items
}

/// [`document_items_hiding`] without decoding any texture, for callers that
/// never sample one (line drawings, ghost meshes).
pub fn document_geometry_hiding(
    doc: &kernel::Document,
    hidden: &HiddenLeaves,
) -> Vec<DocumentItem> {
    let mut items = Vec::new();
    document_placements(doc, hidden, &mut |p| items.extend(p.item(doc)));
    items
}

/// Whether [`document_items_hiding`] would give more than `limit` items,
/// found without building them.
pub fn document_items_exceed(doc: &kernel::Document, hidden: &HiddenLeaves, limit: usize) -> bool {
    let mut count = 0usize;
    document_placements(doc, hidden, &mut |_| count += 1);
    if count <= limit {
        return false;
    }
    // An object that fails to tessellate gives no item: count again, trying
    // each object once.
    let mut draws = BTreeMap::new();
    let mut drawn = 0usize;
    document_placements(doc, hidden, &mut |p| {
        drawn += usize::from(p.draws(doc, &mut draws));
    });
    drawn > limit
}

/// One leaf placement a render draws, before it is tessellated.
struct Placement {
    object: kernel::ObjectId,
    pose: Transform,
    sid: u64,
    /// The material the placements pass down; `None` for a world object.
    inherited: Option<kernel::FaceMaterial>,
}

impl Placement {
    fn mesh(&self, doc: &kernel::Document) -> Option<tessellate::RenderMesh> {
        let obj = doc.object(self.object)?;
        match self.inherited {
            Some(inherited) => tessellate::render_mesh_with(doc, self.object, obj, inherited).ok(),
            None => tessellate::render_mesh(doc, self.object, obj).ok(),
        }
    }

    /// The placement's item, or `None` when it fails to tessellate.
    fn item(&self, doc: &kernel::Document) -> Option<DocumentItem> {
        Some(DocumentItem {
            mesh: self.mesh(doc)?,
            pose: self.pose,
            sid: self.sid,
            textures: Arc::default(),
        })
    }

    /// Whether [`Placement::item`] gives one, remembered per object.
    fn draws(&self, doc: &kernel::Document, memo: &mut BTreeMap<kernel::ObjectId, bool>) -> bool {
        *memo
            .entry(self.object)
            .or_insert_with(|| self.mesh(doc).is_some())
    }
}

fn document_placements(
    doc: &kernel::Document,
    hidden: &HiddenLeaves,
    visit: &mut dyn FnMut(Placement),
) {
    for id in doc.visible_object_ids() {
        if hidden.objects.contains(&id) {
            continue;
        }
        let Some(sid) = doc.sid_of(&kernel::EntityRef::Object(id)) else {
            continue;
        };
        visit(Placement {
            object: id,
            pose: Transform::IDENTITY,
            sid,
            inherited: None,
        });
    }
    for instance in doc.instance_ids() {
        if hidden.instances.contains(&instance) {
            continue;
        }
        let (Some(def), Some(pose)) = (doc.instance_def(instance), doc.instance_pose(instance))
        else {
            continue;
        };
        let Some(sid) = doc.sid_of(&kernel::EntityRef::Instance(instance)) else {
            continue;
        };
        // Nested definitions expand recursively: every leaf placement
        // composes its def-local pose with this instance's own — still
        // tagged with the OUTERMOST instance's sid.
        // Each leaf also carries the material its placements pass down
        // (an unpainted member face shows the nearest painted placement).
        let shown = doc.expanded_def_placements_shown(def);
        let inherited = doc.instance_expanded_inherited(instance);
        for (((member, local), shown), inherited) in doc
            .expanded_def_placements(def)
            .into_iter()
            .zip(shown)
            .zip(inherited)
        {
            // A user-hidden definition member is hidden in every instance
            // (the per-node flag's documented semantics), and so is one
            // under a hidden member or tag.
            if !shown || hidden.objects.contains(&member) {
                continue;
            }
            visit(Placement {
                object: member,
                pose: local.then(&pose),
                sid,
                inherited: Some(inherited),
            });
        }
    }
}

/// Decode each textured material `items` actually draw, once, and share
/// the set across every item. For a renderer that samples them, over items
/// built by [`document_geometry_hiding`].
pub fn attach_textures(doc: &kernel::Document, items: &mut [DocumentItem]) {
    let used = items
        .iter()
        .flat_map(|it| it.mesh.groups.iter().filter_map(|g| g.material));
    let textures = TextureSet::for_materials(doc.materials(), used);
    if !textures.is_empty() || !textures.undecodable.is_empty() {
        let shared = Arc::new(textures);
        for it in items.iter_mut() {
            it.textures = Arc::clone(&shared);
        }
    }
}

/// The items a `selection` draws (`hew.view.line_drawing`'s `selection`):
/// each root's visible leaf placements at their world poses — a
/// definition root at the identity pose — minus anything `hidden` holds.
/// A definition root ignores `hidden` (tags, instance visibility) and
/// honors only its members' own user-hidden flags, as
/// [`kernel::Document::definition_preview`] does.
/// Segments report the outermost placement, as [`document_items_hiding`]'s
/// do: the world instance a leaf sits under, else the leaf object itself,
/// or the definition for a definition root. A leaf placement two roots
/// reach (a group and one of its members, an id named twice) is drawn once.
///
/// # Errors
/// [`kernel::DocumentError::TooManyOccurrences`] — a root holds more leaf
/// placements than one occurrence walk lists.
pub fn selection_items_hiding(
    doc: &kernel::Document,
    roots: &[kernel::RenderRoot],
    hidden: &HiddenLeaves,
) -> Result<Vec<DocumentItem>, kernel::DocumentError> {
    let mut items = selection_geometry_hiding(doc, roots, hidden)?;
    attach_textures(doc, &mut items);
    Ok(items)
}

/// [`selection_items_hiding`] without decoding any texture.
///
/// # Errors
/// As [`selection_items_hiding`].
pub fn selection_geometry_hiding(
    doc: &kernel::Document,
    roots: &[kernel::RenderRoot],
    hidden: &HiddenLeaves,
) -> Result<Vec<DocumentItem>, kernel::DocumentError> {
    let mut items = Vec::new();
    selection_placements(doc, roots, hidden, &mut |p| items.extend(p.item(doc)))?;
    Ok(items)
}

/// Whether [`selection_items_hiding`] would give more than `limit` items,
/// found without building them.
///
/// # Errors
/// As [`selection_items_hiding`].
pub fn selection_items_exceed(
    doc: &kernel::Document,
    roots: &[kernel::RenderRoot],
    hidden: &HiddenLeaves,
    limit: usize,
) -> Result<bool, kernel::DocumentError> {
    let mut count = 0usize;
    selection_placements(doc, roots, hidden, &mut |_| count += 1)?;
    if count <= limit {
        return Ok(false);
    }
    let mut draws = BTreeMap::new();
    let mut drawn = 0usize;
    selection_placements(doc, roots, hidden, &mut |p| {
        drawn += usize::from(p.draws(doc, &mut draws));
    })?;
    Ok(drawn > limit)
}

fn selection_placements(
    doc: &kernel::Document,
    roots: &[kernel::RenderRoot],
    hidden: &HiddenLeaves,
    visit: &mut dyn FnMut(Placement),
) -> Result<(), kernel::DocumentError> {
    let mut seen = std::collections::BTreeSet::new();
    for root in roots {
        let marker = match root {
            kernel::RenderRoot::Definition(def) => Some(*def),
            kernel::RenderRoot::Occurrence(_) => None,
        };
        // A definition root shows what `Document::definition_preview`
        // shows: tags and instance visibility are ignored, a member's own
        // user-hidden flag (and its groups' and nested instances') is
        // honored. An occurrence root follows `hidden`.
        for (object, pose, path) in doc.render_root_leaves(root, marker.is_some())? {
            if !seen.insert((marker, path.clone(), object)) {
                continue;
            }
            let skipped = if marker.is_some() {
                node_or_ancestor_hidden(doc, kernel::NodeId::Object(object))
                    || path
                        .iter()
                        .any(|&i| node_or_ancestor_hidden(doc, kernel::NodeId::Instance(i)))
            } else {
                hidden.objects.contains(&object)
                    || path.first().is_some_and(|i| hidden.instances.contains(i))
            };
            if skipped {
                continue;
            }
            let owner = match (root, path.first()) {
                (kernel::RenderRoot::Definition(def), _) => kernel::EntityRef::Component(*def),
                (_, Some(&i)) => kernel::EntityRef::Instance(i),
                (_, None) => kernel::EntityRef::Object(object),
            };
            let Some(sid) = doc.sid_of(&owner) else {
                continue;
            };
            visit(Placement {
                object,
                pose,
                sid,
                inherited: Some(doc.inherited_material(&path)),
            });
        }
    }
    Ok(())
}

/// The world-space bounds of `items`' vertices, or `None` when empty.
pub fn items_bbox(items: &[DocumentItem]) -> Option<(Point3, Point3)> {
    let mut acc: Option<(Point3, Point3)> = None;
    for it in items {
        for v in it.mesh.positions.as_chunks::<3>().0 {
            let p = it.pose.apply_point(Point3::new(
                f64::from(v[0]),
                f64::from(v[1]),
                f64::from(v[2]),
            ));
            acc = Some(match acc {
                None => (p, p),
                Some((min, max)) => (
                    Point3::new(min.x.min(p.x), min.y.min(p.y), min.z.min(p.z)),
                    Point3::new(max.x.max(p.x), max.y.max(p.y), max.z.max(p.z)),
                ),
            });
        }
    }
    acc
}

/// The axis-aligned bounds of everything [`document_items`] would render
/// (exact object vertices, not tessellation output — cheaper, same box).
/// Falls back to a unit box about the origin for an empty scene, so view
/// fitting always has something to frame.
pub fn document_bbox(doc: &kernel::Document) -> (Point3, Point3) {
    document_bbox_hiding(doc, &HiddenLeaves::of_document(doc))
}

/// [`document_bbox`] with an explicit hidden set (a resolved Scene's).
pub fn document_bbox_hiding(doc: &kernel::Document, hidden: &HiddenLeaves) -> (Point3, Point3) {
    let mut acc: Option<(Point3, Point3)> = None;
    let mut extend = |p: Point3| {
        acc = Some(match acc {
            None => (p, p),
            Some((min, max)) => (
                Point3::new(min.x.min(p.x), min.y.min(p.y), min.z.min(p.z)),
                Point3::new(max.x.max(p.x), max.y.max(p.y), max.z.max(p.z)),
            ),
        });
    };
    for id in doc.visible_object_ids() {
        if hidden.objects.contains(&id) {
            continue;
        }
        if let Some(obj) = doc.object(id) {
            for v in obj.vertices().values() {
                extend(v.position);
            }
        }
    }
    for instance in doc.instance_ids() {
        if hidden.instances.contains(&instance) {
            continue;
        }
        let (Some(def), Some(pose)) = (doc.instance_def(instance), doc.instance_pose(instance))
        else {
            continue;
        };
        let shown = doc.expanded_def_placements_shown(def);
        for ((member, local), shown) in doc.expanded_def_placements(def).into_iter().zip(shown) {
            if !shown || hidden.objects.contains(&member) {
                continue;
            }
            let composed = local.then(&pose);
            if let Some(obj) = doc.object(member) {
                for v in obj.vertices().values() {
                    extend(composed.apply_point(v.position));
                }
            }
        }
    }
    acc.unwrap_or((Point3::new(-0.5, -0.5, -0.5), Point3::new(0.5, 0.5, 0.5)))
}

/// Renders `doc` to a square PNG thumbnail from a fitted isometric view —
/// the library's offline thumbnail recipe. See-through materials let what is
/// behind them show, as in the viewport ([`render_section`]). `None` when the document has
/// nothing visible to render (an honest "no thumbnail", never a
/// background-only image passed off as one) or when the scene exceeds the
/// renderer's item budget.
pub fn render_document_thumbnail(doc: &kernel::Document, size: u32) -> Option<Vec<u8>> {
    if document_items_exceed(doc, &HiddenLeaves::of_document(doc), usize::from(u16::MAX)) {
        return None;
    }
    let items = document_items(doc);
    if items.is_empty() {
        return None;
    }
    let render_items: Vec<RenderItem> = items.iter().map(DocumentItem::as_render_item).collect();
    let camera = Camera::standard_view(StandardView::Iso, document_bbox(doc));
    let rendered = render_section(
        &render_items,
        &camera,
        size,
        size,
        BACKGROUND,
        None,
        Some(doc.materials()),
    )
    .ok()?;
    Some(png::encode(&rendered.rgba, rendered.width, rendered.height))
}

#[cfg(test)]
mod tests {
    use super::perspective_tests::tri_mesh;
    use super::*;

    fn box_mesh() -> (tessellate::RenderMesh, kernel::MaterialPalette) {
        let mut doc = kernel::Document::new();
        let plane = kernel::Plane::from_polygon(&[
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ])
        .unwrap();
        let s = doc.add_sketch(plane);
        doc.begin_sketch_gesture(s).unwrap();
        {
            let sk = doc.sketch_mut(s).unwrap();
            for (a, b) in [
                (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)),
                (Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 1.0, 0.0)),
                (Point3::new(1.0, 1.0, 0.0), Point3::new(0.0, 1.0, 0.0)),
                (Point3::new(0.0, 1.0, 0.0), Point3::new(0.0, 0.0, 0.0)),
            ] {
                sk.add_segment(a, b).unwrap();
            }
        }
        doc.end_sketch_gesture(s).unwrap();
        let region = doc.extrudable_regions(s).unwrap()[0];
        let (obj, _) = doc.extrude_region(s, region, 1.0).unwrap();
        let mesh = tessellate::tessellate(doc.object(obj).unwrap(), doc.materials()).unwrap();
        (mesh, doc.materials().clone())
    }

    fn box_at(doc: &mut kernel::Document, x0: f64) -> kernel::ObjectId {
        let plane = kernel::Plane::from_polygon(&[
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ])
        .unwrap();
        let s = doc.add_sketch(plane);
        doc.begin_sketch_gesture(s).unwrap();
        {
            let sk = doc.sketch_mut(s).unwrap();
            for (a, b) in [
                (Point3::new(x0, 0.0, 0.0), Point3::new(x0 + 1.0, 0.0, 0.0)),
                (
                    Point3::new(x0 + 1.0, 0.0, 0.0),
                    Point3::new(x0 + 1.0, 1.0, 0.0),
                ),
                (Point3::new(x0 + 1.0, 1.0, 0.0), Point3::new(x0, 1.0, 0.0)),
                (Point3::new(x0, 1.0, 0.0), Point3::new(x0, 0.0, 0.0)),
            ] {
                sk.add_segment(a, b).unwrap();
            }
        }
        doc.end_sketch_gesture(s).unwrap();
        let region = doc.extrudable_regions(s).unwrap()[0];
        doc.extrude_region(s, region, 1.0).unwrap().0
    }

    /// Headless renders hide what the app's own viewport hides: user-hidden
    /// nodes AND tag-hidden nodes (docs/design/scenes.md §7) — and a Scene's
    /// resolved leaf sets override the document's own state.
    #[test]
    fn document_items_skip_tag_hidden_and_honor_a_scene_override() {
        let mut doc = kernel::Document::new();
        let a = box_at(&mut doc, 0.0);
        let b = box_at(&mut doc, 3.0);
        let c = box_at(&mut doc, 6.0);
        doc.add_node_tag(kernel::NodeId::Object(b), vec!["Hardware".to_string()])
            .unwrap();
        let sid_of =
            |doc: &kernel::Document, id| doc.sid_of(&kernel::EntityRef::Object(id)).unwrap();
        assert_eq!(document_items(&doc).len(), 3);

        doc.set_tag_hidden(vec!["Hardware".to_string()], true);
        let sids: Vec<u64> = document_items(&doc).iter().map(|i| i.sid).collect();
        assert_eq!(
            sids,
            vec![sid_of(&doc, a), sid_of(&doc, c)],
            "tag-hidden b is skipped"
        );
        let (lo, hi) = document_bbox(&doc);
        assert!(lo.x >= -1e-9 && hi.x <= 7.0 + 1e-9);

        // A Scene captured with c hidden and the tag visible: rendering
        // through its resolution shows a and b, not c — regardless of the
        // document's current tag state.
        doc.set_tag_hidden(vec!["Hardware".to_string()], false);
        doc.set_node_user_hidden(kernel::NodeId::Object(c), true);
        let scene = doc
            .add_scene(None, kernel::SceneProps::ALL, None, None, None)
            .unwrap();
        doc.set_node_user_hidden(kernel::NodeId::Object(c), false);
        doc.set_tag_hidden(vec!["Hardware".to_string()], true);
        let resolved = doc.resolve_scene(scene).unwrap();
        let hidden = HiddenLeaves::from_lists(
            resolved.hidden_object_ids.as_deref().unwrap_or(&[]),
            resolved.hidden_instance_ids.as_deref().unwrap_or(&[]),
        );
        let sids: Vec<u64> = document_items_hiding(&doc, &hidden)
            .iter()
            .map(|i| i.sid)
            .collect();
        assert_eq!(sids, vec![sid_of(&doc, a), sid_of(&doc, b)]);
        let (_, hi) = document_bbox_hiding(&doc, &hidden);
        assert!(hi.x <= 4.0 + 1e-9, "bbox excludes the Scene-hidden c");
    }

    fn render_box(view: StandardView) -> Rendered {
        let (mesh, _) = box_mesh();
        let camera = Camera::standard_view(
            view,
            (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 1.0, 1.0)),
        );
        render(
            &[RenderItem {
                mesh: &mesh,
                pose: Transform::IDENTITY,
                sid: 1,
                textures: None,
            }],
            &camera,
            128,
            128,
        )
        .expect("renders")
    }

    #[test]
    fn the_depth_pass_is_near_white_far_dark_with_a_metric_range() {
        let r = render_box(StandardView::Iso);
        let img = r.depth_image(8);
        assert!(
            img.near > 0.0 && img.near < img.far,
            "{} {}",
            img.near,
            img.far
        );
        // Read the PNG itself back: the encoder's output, not a copy of its
        // formula, must put near at 255, far at 1 and the background at 0.
        let pixels = decode_gray(&img.png, r.width, r.height, 8);
        let nearest = r.depth.iter().copied().fold(f32::INFINITY, f32::min);
        let farthest = r
            .depth
            .iter()
            .copied()
            .filter(|z| z.is_finite())
            .fold(f32::NEG_INFINITY, f32::max);
        let at = |target: f32| {
            let i = r.depth.iter().position(|&z| z == target).unwrap();
            pixels[i]
        };
        assert_eq!(at(nearest), 255, "nearest is white");
        assert_eq!(at(farthest), 1, "farthest is dark but not background");
        assert_eq!(pixels[0], 0, "the corner is background");
        assert!(
            pixels
                .iter()
                .zip(&r.depth)
                .all(|(&v, z)| (v == 0) == !z.is_finite()),
            "only background is 0"
        );
        // And the documented inverse recovers the metric depth.
        let i = r.depth.iter().position(|&z| z == farthest).unwrap();
        let recovered = img.far - (pixels[i] as f64 - 1.0) / 254.0 * (img.far - img.near);
        assert!(
            (recovered - farthest as f64).abs() < 1e-3,
            "{recovered} vs {farthest}"
        );
        // 16-bit uses the same mapping at finer steps.
        let wide = r.depth_image(16);
        assert_eq!(&wide.png[24..26], &[16, 0]);
        assert!((wide.near - img.near).abs() < 1e-9 && (wide.far - img.far).abs() < 1e-9);
        let wide_pixels = decode_gray(&wide.png, r.width, r.height, 16);
        let j = r.depth.iter().position(|&z| z == nearest).unwrap();
        assert_eq!(wide_pixels[j], 65_535);
    }

    /// Decodes a gray PNG this crate's encoder wrote (deflate,
    /// filter 0) back into samples — enough to test what a viewer would see.
    fn decode_gray(png: &[u8], width: u32, height: u32, bits: u8) -> Vec<u16> {
        let mut i = 8;
        let mut idat = Vec::new();
        while i < png.len() {
            let len = u32::from_be_bytes(png[i..i + 4].try_into().unwrap()) as usize;
            if &png[i + 4..i + 8] == b"IDAT" {
                idat.extend_from_slice(&png[i + 8..i + 8 + len]);
            }
            i += 12 + len;
        }
        let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&idat).expect("inflates");
        let bytes = if bits == 16 { 2 } else { 1 };
        let stride = width as usize * bytes;
        let mut out = Vec::new();
        for row in raw.chunks_exact(stride + 1).take(height as usize) {
            assert_eq!(row[0], 0, "filter 0");
            for px in row[1..].chunks_exact(bytes) {
                out.push(if bits == 16 {
                    u16::from_be_bytes([px[0], px[1]])
                } else {
                    px[0] as u16
                });
            }
        }
        out
    }

    fn ceiling_camera() -> Camera {
        // Standing under a ceiling, looking forward and up at it.
        Camera {
            eye: Point3::new(0.0, 0.0, 1.5),
            target: Point3::new(0.0, 5.0, 2.5),
            up: Vec3::new(0.0, 0.0, 1.0),
            projection: Projection::Perspective { fov_y_deg: 60.0 },
        }
    }

    /// A long ceiling sheet (two triangles reaching 100 m in every
    /// direction, so vertices lie behind the eye) at z = 2.5.
    fn ceiling_sheet() -> [tessellate::RenderMesh; 2] {
        [
            tri_mesh([
                (-100.0, -100.0, 2.5),
                (100.0, -100.0, 2.5),
                (100.0, 100.0, 2.5),
            ]),
            tri_mesh([
                (-100.0, -100.0, 2.5),
                (100.0, 100.0, 2.5),
                (-100.0, 100.0, 2.5),
            ]),
        ]
    }

    #[test]
    fn a_sheet_reaching_behind_the_eye_is_clipped_not_dropped() {
        let sheet = ceiling_sheet();
        // Joists ABOVE the ceiling (farther along the view): they must stay
        // hidden wherever the ceiling covers them.
        let joists = tri_mesh([(-100.0, 0.5, 3.0), (100.0, 0.5, 3.0), (0.0, 100.0, 3.0)]);
        let items = [
            RenderItem {
                mesh: &joists,
                pose: Transform::IDENTITY,
                sid: 9,
                textures: None,
            },
            RenderItem {
                mesh: &sheet[0],
                pose: Transform::IDENTITY,
                sid: 1,
                textures: None,
            },
            RenderItem {
                mesh: &sheet[1],
                pose: Transform::IDENTITY,
                sid: 1,
                textures: None,
            },
        ];
        let r = render(&items, &ceiling_camera(), 128, 128).expect("renders");
        // The view centre looks at (0, 5, 2.5), on the ceiling: 26^0.5 m
        // along the view axis (the sheet meets the view at a shallow angle,
        // so half a pixel off-centre moves the depth by a tenth of a metre).
        let centre = 64 * 128 + 64;
        assert_eq!(
            r.id_palette_sids[r.ids[centre] as usize - 1],
            1,
            "the ceiling is there, and the joists above it are not"
        );
        assert!(
            (r.depth[centre] as f64 - 26f64.sqrt()).abs() < 0.5,
            "{}",
            r.depth[centre]
        );
        // Every row that looks up at the ceiling is covered, right to the
        // top of the frame (rays pointing below the horizon never meet a
        // ceiling, so the lower rows are legitimately background).
        for row in [10, 40, 70, 80] {
            assert!(r.ids[row * 128 + 64] != 0, "row {row} sees the ceiling");
        }
    }

    #[test]
    fn an_edge_with_an_endpoint_behind_the_eye_is_cut_at_the_near_plane() {
        let mut mesh = tri_mesh([(50.0, 50.0, 50.0), (51.0, 50.0, 50.0), (50.0, 51.0, 50.0)]);
        // A line along the ceiling from behind the camera to far ahead.
        mesh.edge_positions = vec![0.0, -50.0, 2.5, 0.0, 50.0, 2.5];
        let items = [RenderItem {
            mesh: &mesh,
            pose: Transform::IDENTITY,
            sid: 1,
            textures: None,
        }];
        let r = render(&items, &ceiling_camera(), 128, 128).expect("renders");
        let ink = [EDGE_COLOR[0], EDGE_COLOR[1], EDGE_COLOR[2], 255];
        assert!(
            r.rgba.as_chunks::<4>().0.contains(&ink),
            "the edge is drawn, not dropped with its behind-the-eye endpoint"
        );
    }

    #[test]
    fn a_triangle_wholly_behind_the_eye_still_draws_nothing() {
        let behind = tri_mesh([(-1.0, -5.0, 2.0), (1.0, -5.0, 2.0), (0.0, -9.0, 2.0)]);
        let items = [RenderItem {
            mesh: &behind,
            pose: Transform::IDENTITY,
            sid: 1,
            textures: None,
        }];
        let r = render(&items, &ceiling_camera(), 64, 64).expect("renders");
        assert!(r.ids.iter().all(|&i| i == 0));
    }

    #[test]
    fn a_face_on_perspective_view_of_a_flat_wall_is_one_flat_depth_not_speckle() {
        let (mesh, _) = box_mesh();
        let camera = Camera {
            eye: Point3::new(0.5, 0.5, 10.0),
            target: Point3::new(0.5, 0.5, 0.0),
            up: Vec3::new(0.0, 1.0, 0.0),
            projection: Projection::Perspective { fov_y_deg: 40.0 },
        };
        let r = render(
            &[RenderItem {
                mesh: &mesh,
                pose: Transform::IDENTITY,
                sid: 1,
                textures: None,
            }],
            &camera,
            64,
            64,
        )
        .expect("renders");
        let img = r.depth_image(8);
        let pixels = decode_gray(&img.png, 64, 64, 8);
        let drawn: Vec<u16> = pixels.iter().copied().filter(|&v| v != 0).collect();
        assert!(!drawn.is_empty());
        assert!(
            drawn.iter().all(|&v| v == 255),
            "every pixel of a single-depth face is the flat max, not noise"
        );
    }

    #[test]
    fn an_empty_render_still_owes_a_depth_image() {
        let camera = Camera::standard_view(
            StandardView::Iso,
            (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 1.0, 1.0)),
        );
        let r = render(&[], &camera, 16, 16).expect("renders nothing");
        let img = r.depth_image(8);
        assert_eq!((img.near, img.far), (0.0, 0.0));
        assert!(decode_gray(&img.png, 16, 16, 8).iter().all(|&v| v == 0));
    }

    #[test]
    fn a_face_on_parallel_view_is_one_flat_depth() {
        let (mesh, _) = box_mesh();
        let camera = Camera {
            eye: Point3::new(0.5, 0.5, 10.0),
            target: Point3::new(0.5, 0.5, 0.0),
            up: Vec3::new(0.0, 1.0, 0.0),
            projection: Projection::Parallel { half_height: 1.0 },
        };
        let r = render(
            &[RenderItem {
                mesh: &mesh,
                pose: Transform::IDENTITY,
                sid: 1,
                textures: None,
            }],
            &camera,
            64,
            64,
        )
        .expect("renders");
        let img = r.depth_image(8);
        // The box's top (z = 1) is 9 m from an eye at z = 10.
        assert!((img.near - 9.0).abs() < 1e-3 && (img.far - 9.0).abs() < 1e-3);
        // Its normal, seen from above, faces the viewer straight on.
        let centre = (32 * 64 + 32) * 3;
        assert_eq!(&r.normals[centre..centre + 3], &[128, 128, 255]);
    }

    #[test]
    fn the_normals_pass_distinguishes_the_visible_faces_and_fills_the_background() {
        let r = render_box(StandardView::Iso);
        assert_eq!(
            &r.normals[0..3],
            &[128, 128, 255],
            "background faces the viewer"
        );
        let mut distinct: Vec<[u8; 3]> = r
            .normals
            .as_chunks::<3>()
            .0
            .iter()
            .zip(&r.depth)
            .filter(|(_, z)| z.is_finite())
            .map(|(n, _)| [n[0], n[1], n[2]])
            .collect();
        distinct.sort();
        distinct.dedup();
        assert_eq!(
            distinct.len(),
            3,
            "an iso view of a box shows three faces: {distinct:?}"
        );
        // Every drawn normal faces the viewer (z at or above the midpoint).
        assert!(distinct.iter().all(|n| n[2] >= 127), "{distinct:?}");
    }

    #[test]
    fn a_box_renders_with_ids_and_background() {
        let (mesh, _) = box_mesh();
        let camera = Camera::standard_view(
            StandardView::Iso,
            (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 1.0, 1.0)),
        );
        let r = render(
            &[RenderItem {
                mesh: &mesh,
                pose: Transform::IDENTITY,
                sid: 42,
                textures: None,
            }],
            &camera,
            128,
            128,
        )
        .expect("renders");
        assert_eq!(r.id_palette_sids, vec![42]);
        let center = r.ids[64 * 128 + 64];
        assert_eq!(center, 1, "the box covers the view center");
        assert_eq!(r.ids[0], 0, "the corner is background");
        assert_eq!(&r.rgba[0..4], &BACKGROUND, "background color at corner");
        // Some pixel got edge ink.
        assert!(
            r.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|px| *px == [EDGE_COLOR[0], EDGE_COLOR[1], EDGE_COLOR[2], 255]),
            "hard edges drawn"
        );
    }

    #[test]
    fn a_transparent_background_leaves_the_shading_alone() {
        let (mesh, _) = box_mesh();
        let camera = Camera::standard_view(
            StandardView::Iso,
            (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 1.0, 1.0)),
        );
        let item = RenderItem {
            mesh: &mesh,
            pose: Transform::IDENTITY,
            sid: 42,
            textures: None,
        };
        let opaque = render(&[item], &camera, 128, 128).expect("renders");
        let item = RenderItem {
            mesh: &mesh,
            pose: Transform::IDENTITY,
            sid: 42,
            textures: None,
        };
        let clear =
            render_with_background(&[item], &camera, 128, 128, [0, 0, 0, 0]).expect("renders");
        assert_eq!(&clear.rgba[0..4], &[0, 0, 0, 0], "corner is transparent");
        assert_eq!(clear.ids[0], 0, "the id buffer still reads background");
        let c = (64 * 128 + 64) * 4;
        assert_eq!(&clear.rgba[c..c + 4], &opaque.rgba[c..c + 4]);
        assert_eq!(clear.ids, opaque.ids);
        assert_eq!(clear.depth_image(8).png, opaque.depth_image(8).png);
        assert_eq!(clear.normals_png(), opaque.normals_png());
        // Every pixel the box touches is opaque; none is half-covered.
        for (px, id) in clear.rgba.as_chunks::<4>().0.iter().zip(&clear.ids) {
            assert_eq!(
                px[3],
                if *id == 0 && *px == [0, 0, 0, 0] {
                    0
                } else {
                    255
                }
            );
        }
    }

    #[test]
    fn rendering_is_deterministic() {
        let (mesh, _) = box_mesh();
        let camera = Camera::standard_view(
            StandardView::Iso,
            (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 1.0, 1.0)),
        );
        let items = [RenderItem {
            mesh: &mesh,
            pose: Transform::IDENTITY,
            sid: 1,
            textures: None,
        }];
        let a = render(&items, &camera, 96, 96).expect("renders");
        let b = render(&items, &camera, 96, 96).expect("renders");
        assert_eq!(a.rgba, b.rgba);
        assert_eq!(a.ids, b.ids);
    }

    #[test]
    fn nearer_object_wins_the_id_buffer() {
        let (mesh, _) = box_mesh();
        let camera = Camera {
            eye: Point3::new(0.5, -4.0, 0.5),
            target: Point3::new(0.5, 0.5, 0.5),
            up: Vec3::new(0.0, 0.0, 1.0),
            projection: Projection::Perspective { fov_y_deg: 35.0 },
        };
        // Same box twice: one two units behind the other.
        let items = [
            RenderItem {
                mesh: &mesh,
                pose: Transform::translation(Vec3::new(0.0, 2.0, 0.0)),
                sid: 7,
                textures: None,
            },
            RenderItem {
                mesh: &mesh,
                pose: Transform::IDENTITY,
                sid: 9,
                textures: None,
            },
        ];
        let r = render(&items, &camera, 96, 96).expect("renders");
        let center = r.ids[48 * 96 + 48] as usize;
        assert_eq!(r.id_palette_sids[center - 1], 9, "front box owns the pixel");
    }
}

#[cfg(test)]
mod perspective_tests {
    use super::*;

    pub(crate) fn tri_mesh(verts: [(f32, f32, f32); 3]) -> tessellate::RenderMesh {
        let mut positions = Vec::new();
        for v in verts {
            positions.extend_from_slice(&[v.0, v.1, v.2]);
        }
        tessellate::RenderMesh {
            positions,
            normals: vec![0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
            indices: vec![0, 1, 2],
            colors: vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            uvs: vec![0.0; 6],
            groups: vec![tessellate::MaterialGroup {
                material: None,
                back: false,
                start: 0,
                count: 3,
            }],
            edge_positions: vec![],
            soft_edge_positions: vec![],
            tangent_edge_positions: vec![],
            face_ranges: vec![],
            cage_edge_positions: vec![],
        }
    }

    /// The review's hand-computed misorder case: a steeply depth-spanning
    /// triangle (true surface depth ≈2.93 at the tested pixel) must beat a
    /// flat triangle at depth 8 there. Linear screen-space z said 14.67
    /// and lost; perspective-correct 1/z interpolation wins.
    #[test]
    fn steep_triangle_occludes_a_farther_flat_one() {
        let near_steep = tri_mesh([(1.0, -1.0, 2.0), (-1.0, -1.0, 2.0), (0.0, 1.0, 40.0)]);
        let far_flat = tri_mesh([(-50.0, -50.0, 8.0), (50.0, -50.0, 8.0), (0.0, 50.0, 8.0)]);
        let camera = Camera {
            eye: Point3::new(0.0, 0.0, 0.0),
            target: Point3::new(0.0, 0.0, 1.0),
            up: Vec3::new(0.0, 1.0, 0.0),
            projection: Projection::Perspective { fov_y_deg: 90.0 },
        };
        let items = [
            RenderItem {
                mesh: &near_steep,
                pose: Transform::IDENTITY,
                sid: 111,
                textures: None,
            },
            RenderItem {
                mesh: &far_flat,
                pose: Transform::IDENTITY,
                sid: 222,
                textures: None,
            },
        ];
        let r = render(&items, &camera, 400, 400).expect("renders");
        // The projected-vertex centroid of the steep triangle (screen
        // mean), where the linear interpolation was provably wrong.
        let (px, py) = (200usize, 265usize);
        let idx = r.ids[py * 400 + px] as usize;
        assert_eq!(
            r.id_palette_sids[idx - 1],
            111,
            "the truly nearer steep triangle owns the pixel"
        );
    }
}

/// KB-23: `hew.view.snapshot` never returned for some interior cameras. An
/// edge that touched the camera plane projected to coordinates in the
/// trillions, and `draw_line` walked every step of it.
#[cfg(test)]
mod line_hang_tests {
    use super::*;

    /// Every pixel the fill's own test takes is in its row's span, for
    /// triangles inside, across and far outside the image, thin ones and
    /// ones with corners on pixel centers included.
    #[test]
    fn a_row_span_holds_every_covered_pixel() {
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 40) as f32 / (1u32 << 24) as f32
        };
        let (size, mut covered) = (48i64, 0usize);
        for case in 0..20_000 {
            let scale = [48.0, 500.0, 1e6, 3e9][case % 4];
            let mut corner = |near: Option<(f32, f32, f32)>| match near {
                Some(p) => (p.0 + next() * 0.01, p.1 + next() * 0.01, 1.0),
                None if case % 3 == 0 => (
                    (next() * 48.0).floor() + 0.5,
                    (next() * 48.0).floor() + 0.5,
                    1.0,
                ),
                None => (
                    (next() - 0.5) * scale + 24.0,
                    (next() - 0.5) * scale + 24.0,
                    1.0,
                ),
            };
            let a = corner(None);
            let b = corner(None);
            let c = corner((case % 5 == 0).then_some(b));
            let area = edge_fn(a, b, (c.0, c.1));
            if area.abs() < 1e-12 {
                continue;
            }
            for y in 0..size {
                let span = row_span([a, b, c], area, y, (0, size - 1));
                for x in 0..size {
                    let p = (x as f32 + 0.5, y as f32 + 0.5);
                    let inside = [(b, c), (c, a), (a, b)]
                        .iter()
                        .all(|(s, e)| edge_fn(*s, *e, p) / area >= 0.0);
                    if inside {
                        covered += 1;
                        assert!(
                            span.is_some_and(|(from, to)| (from..=to).contains(&x)),
                            "{a:?} {b:?} {c:?} covers ({x}, {y}), span {span:?}"
                        );
                    }
                }
            }
        }
        assert!(covered > 100_000, "only {covered} covered pixels tried");
    }

    /// A sliver across the whole image tests a few pixels a row, not its
    /// bounding box (4 million of them at this size).
    #[test]
    fn a_diagonal_sliver_does_not_cost_its_bounding_box() {
        let corners = [
            (0.0, 0.0, 1.0),
            (2048.0, 2047.0, 1.0),
            (2048.0, 2048.0, 1.0),
        ];
        let area = edge_fn(corners[0], corners[1], (corners[2].0, corners[2].1));
        let tested: i64 = (0..2048)
            .filter_map(|y| row_span(corners, area, y, (0, 2047)))
            .map(|(from, to)| to - from + 1)
            .sum();
        assert!(tested < 2048 * 8, "{tested} pixels tested");
    }
    use std::sync::mpsc;
    use std::time::Duration;

    /// Runs `f` on a thread and fails the test if it takes over 20 s, so a
    /// regression is a red test and not a stuck CI job.
    fn within_deadline<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        rx.recv_timeout(Duration::from_secs(20))
            .expect("render did not finish: a line walks every step of an off-screen span")
    }

    #[test]
    fn a_line_that_grazes_the_camera_plane_finishes() {
        // Endpoints a hair in front of the eye, metres to either side: the
        // screen-space segment is millions to trillions of pixels long, and
        // only a few dozen of them are on the image.
        within_deadline(|| {
            for reach in [5.0e6f32, 3.0e15] {
                let (w, h) = (100u32, 100u32);
                let mut rgba = vec![0u8; (w * h * 4) as usize];
                let mut depth = vec![f32::INFINITY; (w * h) as usize];
                draw_line(
                    (-reach, 50.0, 1.0),
                    (reach, 50.0, 1.0),
                    false,
                    w,
                    h,
                    &mut rgba,
                    &mut depth,
                );
                if reach < 1.0e7 {
                    // Still resolvable in f32: the line crosses the image.
                    assert!(
                        (0..100).any(|x| rgba[(50 * 100 + x) * 4..(50 * 100 + x) * 4 + 4]
                            == EDGE_COLOR),
                        "the line shows on row 50"
                    );
                }
            }
        });
    }

    #[test]
    fn a_non_finite_line_draws_nothing() {
        let (w, h) = (10u32, 10u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        let mut depth = vec![f32::INFINITY; (w * h) as usize];
        within_deadline(move || {
            draw_line(
                (f32::NEG_INFINITY, 5.0, 1.0),
                (f32::INFINITY, 5.0, 1.0),
                false,
                w,
                h,
                &mut rgba,
                &mut depth,
            );
            assert!(rgba.iter().all(|&b| b == 0));
        });
    }

    /// Every step of a line, the walk `draw_line` restricts to the image.
    fn full_walk(
        a: (f32, f32, f32),
        b: (f32, f32, f32),
        perspective: bool,
        w: u32,
        h: u32,
        rgba: &mut [u8],
        depth: &mut [f32],
    ) {
        let steps = (b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil().max(1.0) as usize;
        let (a, b) = (
            (a.0 as f64, a.1 as f64, a.2 as f64),
            (b.0 as f64, b.1 as f64, b.2 as f64),
        );
        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            let x = a.0 + (b.0 - a.0) * t;
            let y = a.1 + (b.1 - a.1) * t;
            let zs = if perspective {
                1.0 / ((1.0 - t) / a.2 + t / b.2)
            } else {
                a.2 + (b.2 - a.2) * t
            } as f32;
            let z = zs - EDGE_DEPTH_BIAS * (1.0 + zs.abs());
            if x < 0.0 || y < 0.0 || x >= w as f64 || y >= h as f64 {
                continue;
            }
            let idx = (y as usize) * (w as usize) + (x as usize);
            if z <= depth[idx] {
                depth[idx] = z;
                rgba[idx * 4..idx * 4 + 4].copy_from_slice(&EDGE_COLOR);
            }
        }
    }

    /// A line of more than 2^24 steps: an f32 step parameter cannot tell
    /// neighboring steps apart there, nor place a point to the pixel. The
    /// walk still draws a solid run across the image, and the very pixels
    /// walking every step draws.
    #[test]
    fn a_line_of_more_than_two_to_the_24_steps_draws_as_the_full_walk() {
        let (w, h) = (64u32, 48u32);
        let n = (w * h) as usize;
        for (a, b) in [
            ((-3.0e7f32, 24.5f32, 1.0f32), (3.0e7f32, 24.5f32, 2.0f32)),
            ((-2.1e7f32, 3.25, 1.0), (2.3e7f32, 40.75, 3.0)),
            ((40.5f32, -1.9e7, 2.0), (12.5f32, 2.2e7, 1.0)),
        ] {
            let steps = (b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil() as usize;
            assert!(steps > 1 << 24, "{steps}");
            for perspective in [false, true] {
                let (mut r1, mut d1) = (vec![0u8; n * 4], vec![f32::INFINITY; n]);
                let (mut r2, mut d2) = (r1.clone(), d1.clone());
                draw_line(a, b, perspective, w, h, &mut r1, &mut d1);
                full_walk(a, b, perspective, w, h, &mut r2, &mut d2);
                assert!(r1 == r2, "{a:?} -> {b:?} perspective={perspective}");
                assert_eq!(d1, d2);
            }
        }
        // The horizontal one runs across its row: a column missed where a
        // whole-pixel step rounds just short of it, never two side by side
        // (an f32 step there lands every fourth pixel or so).
        let (a, b) = ((-3.0e7f32, 24.5f32, 1.0f32), (3.0e7f32, 24.5f32, 2.0f32));
        let (mut rgba, mut depth) = (vec![0u8; n * 4], vec![f32::INFINITY; n]);
        draw_line(a, b, false, w, h, &mut rgba, &mut depth);
        let drawn = |x: usize| rgba[(24 * w as usize + x) * 4..][..4] == EDGE_COLOR;
        let gaps: Vec<usize> = (1..w as usize)
            .filter(|&x| !drawn(x - 1) && !drawn(x))
            .collect();
        assert!(
            gaps.is_empty(),
            "two columns in a row not drawn at {gaps:?}"
        );
    }

    /// Walking only the visible span draws exactly the pixels the full walk
    /// does.
    #[test]
    fn restricting_the_walk_does_not_change_a_pixel() {
        let (w, h) = (64u32, 48u32);
        // A fixed pseudo-random spread of segments: inside, crossing,
        // outside, axis-aligned, single-point, and far off the image.
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f32 / (1u64 << 53) as f32
        };
        for case in 0..400 {
            let span = if case % 5 == 0 { 4000.0 } else { 160.0 };
            let mut pt = |z0: f32| {
                (
                    (next() - 0.5) * span + 32.0,
                    (next() - 0.5) * span + 24.0,
                    z0 + next() * 4.0,
                )
            };
            let (a, b) = (pt(0.5), pt(0.5));
            let (a, b) = match case % 7 {
                0 => ((a.0, a.1, a.2), (b.0, a.1, b.2)),
                1 => ((a.0, a.1, a.2), (a.0, b.1, b.2)),
                2 => (a, a),
                _ => (a, b),
            };
            for perspective in [false, true] {
                let n = (w * h) as usize;
                let (mut r1, mut d1) = (vec![0u8; n * 4], vec![f32::INFINITY; n]);
                let (mut r2, mut d2) = (r1.clone(), d1.clone());
                draw_line(a, b, perspective, w, h, &mut r1, &mut d1);
                full_walk(a, b, perspective, w, h, &mut r2, &mut d2);
                assert_eq!(
                    r1, r2,
                    "case {case} {a:?} -> {b:?} perspective={perspective}"
                );
                assert_eq!(d1, d2);
            }
        }
    }
}
