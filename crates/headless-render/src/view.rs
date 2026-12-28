//! The view and hidden-line helpers behind `hew.view.line_drawing` and
//! `hew-cli`'s `hew.print.pdf`: a camera resolved to a view, the Scene's
//! hidden set, the section plane, and the projected extent of a box.
//! Shared so the print path and the line-drawing path can never drift.

use api::print_layout::RectM;
use api::{Refusal, SnapshotCamera, SnapshotProjection, StandardView};
use kernel::{Document, Point3, Vec3};

/// The unit direction from `eye` to `target`, or the `nothing_to_render`
/// refusal when the two coincide: such a camera names no view.
pub(crate) fn view_direction(eye: Point3, target: Point3) -> Result<Vec3, Refusal> {
    let d = target - eye;
    if d.length() < kernel::tol::NORMALIZE_MIN_LENGTH {
        return Err(Refusal::api(
            "nothing_to_render",
            "The camera's eye sits on its target.",
        ));
    }
    Ok(d * (1.0 / d.length()))
}

/// A resolved print view: unit direction (eye → target), up, and whether
/// the request was perspective.
pub struct View {
    pub dir: Vec3,
    pub up: Vec3,
    pub perspective: bool,
    /// Explicit eye/target when the caller gave a camera (Standard mode
    /// keeps them; Scaled only keeps the direction).
    pub eye: Point3,
    pub target: Point3,
    pub fov_deg: f64,
}

pub fn dot(a: Vec3, b: Vec3) -> f64 {
    a.x * b.x + a.y * b.y + a.z * b.z
}
pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}

/// The view-plane basis `(right, up)` a page is laid out in: the line
/// drawing's own, so the two can never disagree.
pub fn basis(dir: Vec3, up: Vec3) -> (Vec3, Vec3) {
    hlr::view_basis(dir, up)
}

pub fn resolve_view(
    doc: &Document,
    camera: &Option<SnapshotCamera>,
    view: Option<StandardView>,
    scene: Option<&kernel::ResolvedScene>,
    bbox: (Point3, Point3),
) -> Result<View, Refusal> {
    let from_points = |eye: Point3,
                       target: Point3,
                       up: Vec3,
                       perspective: bool,
                       fov: f64|
     -> Result<View, Refusal> {
        let dir = view_direction(eye, target)?;
        Ok(View {
            dir,
            up,
            perspective,
            eye,
            target,
            fov_deg: kernel::CameraState::usable_fov(fov),
        })
    };
    if let Some(cam) = camera {
        let eye = Point3::new(cam.eye[0], cam.eye[1], cam.eye[2]);
        let target = Point3::new(cam.target[0], cam.target[1], cam.target[2]);
        let up = cam
            .up
            .map(|u| Vec3::new(u[0], u[1], u[2]))
            .unwrap_or(Vec3::new(0.0, 0.0, 1.0));
        let perspective = !matches!(cam.projection, Some(SnapshotProjection::Parallel));
        return from_points(eye, target, up, perspective, cam.fov_deg.unwrap_or(35.0));
    }
    if let Some(v) = view {
        // Standard views: the app's print directions (world up +Z; top and
        // bottom are exact axis views — the basis rule reads x → right).
        let (eye_dir, up): ([f64; 3], [f64; 3]) = match v {
            StandardView::Top => ([0.0, 0.0, 1.0], [0.0, 0.0, 1.0]),
            StandardView::Bottom => ([0.0, 0.0, -1.0], [0.0, 0.0, 1.0]),
            StandardView::Front => ([0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
            StandardView::Back => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
            StandardView::Right => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            StandardView::Left => ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            StandardView::Iso => ([1.0, -1.0, 1.0], [0.0, 0.0, 1.0]),
        };
        let center = Point3::new(
            (bbox.0.x + bbox.1.x) / 2.0,
            (bbox.0.y + bbox.1.y) / 2.0,
            (bbox.0.z + bbox.1.z) / 2.0,
        );
        let ed = Vec3::new(eye_dir[0], eye_dir[1], eye_dir[2]);
        let extent = (bbox.1 - bbox.0).length().max(1e-6);
        let eye = center + ed * (1.0 / ed.length()) * (extent * 1.8);
        return from_points(eye, center, Vec3::new(up[0], up[1], up[2]), false, 35.0);
    }
    if let Some(resolved) = scene
        && let Some(cam) = resolved.camera
    {
        return from_points(
            cam.eye,
            cam.target,
            cam.up,
            matches!(cam.projection, kernel::CameraProjection::Perspective),
            cam.fov_deg,
        );
    }
    match doc.camera_state() {
        Some(state) => from_points(
            state.eye,
            state.target,
            state.up,
            matches!(state.projection, kernel::CameraProjection::Perspective),
            state.fov_deg,
        ),
        None => {
            let center = Point3::new(
                (bbox.0.x + bbox.1.x) / 2.0,
                (bbox.0.y + bbox.1.y) / 2.0,
                (bbox.0.z + bbox.1.z) / 2.0,
            );
            let ed = Vec3::new(1.0, -1.0, 1.0);
            let extent = (bbox.1 - bbox.0).length().max(1e-6);
            let eye = center + ed * (1.0 / ed.length()) * (extent * 1.8);
            from_points(eye, center, Vec3::new(0.0, 0.0, 1.0), false, 35.0)
        }
    }
}

/// What a headless render of an optional Scene draws from: the Scene
/// evaluated the way activating it in the app would show it.
pub struct SceneEval<'a> {
    /// The document to read geometry and member visibility from: `doc`
    /// itself with no Scene, else a clone with the Scene applied (its
    /// hidden tags and nodes written into the live flags, which is the
    /// only place a definition member's visibility is read from).
    pub doc: std::borrow::Cow<'a, Document>,
    pub scene: Option<kernel::ResolvedScene>,
    /// The hidden leaves of `doc`: authoritative for the render.
    pub hidden: softrender::HiddenLeaves,
}

/// Scene resolution shared with `snapshot`, `line_drawing` and print. A
/// Scene that captures neither hidden property leaves the document's own
/// hidden state in place, exactly as activating it would.
///
/// The document is cloned only when the Scene captures hidden nodes or
/// hidden tags: those are the only captured state the render reads from
/// the document's flags (member visibility inside definitions). Camera,
/// section and display come back in the resolution and are read from
/// there, so any other Scene renders from `doc` itself and skips the
/// clone, which carries the whole undo history.
pub fn eval_scene(doc: &Document, scene: Option<u64>) -> Result<SceneEval<'_>, Refusal> {
    let Some(sid) = scene else {
        return Ok(SceneEval {
            hidden: softrender::HiddenLeaves::of_document(doc),
            doc: std::borrow::Cow::Borrowed(doc),
            scene: None,
        });
    };
    let resolved = doc
        .resolve_scene(sid)
        .map_err(|e| Refusal::from_document_error(&e))?;
    if resolved.hidden_nodes.is_none() && resolved.hidden_tag_paths.is_none() {
        return Ok(SceneEval {
            hidden: softrender::HiddenLeaves::of_document(doc),
            doc: std::borrow::Cow::Borrowed(doc),
            scene: Some(resolved),
        });
    }
    let mut applied = doc.clone();
    let resolved = applied
        .apply_scene(sid)
        .map_err(|e| Refusal::from_document_error(&e))?;
    Ok(SceneEval {
        hidden: softrender::HiddenLeaves::of_document(&applied),
        doc: std::borrow::Cow::Owned(applied),
        scene: Some(resolved),
    })
}

pub fn hlr_section(doc: &Document, scene: Option<&kernel::ResolvedScene>) -> Option<hlr::Section> {
    // A Scene's captured section plane (Some(None) = captured as "no
    // plane") wins; else the document's live one.
    let plane = match scene.and_then(|s| s.section) {
        Some(captured) => captured,
        None => doc.section_plane(),
    };
    match plane {
        Some(p) if p.active => Some(hlr::Section {
            origin: p.origin,
            normal: p.normal,
        }),
        _ => None,
    }
}

pub fn hlr_error(e: hlr::HlrError) -> Refusal {
    match e {
        hlr::HlrError::TooComplex { pairs, budget } => Refusal::api("too_complex", &format!("This model is too complex for a vector line drawing ({pairs} candidate/occluder pairs, budget {budget}). Use a shaded print instead."))
            .with_detail(serde_json::json!({ "pairs": pairs, "budget": budget })),
        hlr::HlrError::TooManyTriangles { triangles, limit } => Refusal::api("too_complex", &format!("This model is too complex for a vector line drawing ({triangles} triangles, limit {limit}). Use a shaded print instead."))
            .with_detail(serde_json::json!({ "triangles": triangles, "limit": limit })),
        hlr::HlrError::DegenerateCamera => Refusal::api("nothing_to_render", "The camera is degenerate (eye on target)."),
    }
}

pub fn kind_name(k: hlr::Kind) -> &'static str {
    match k {
        hlr::Kind::Hard => "hard",
        hlr::Kind::Silhouette => "silhouette",
        hlr::Kind::Soft => "soft",
        hlr::Kind::Section => "section",
        hlr::Kind::Hidden => "hidden",
    }
}

/// Project the world bbox onto the view plane about `center`; returns the
/// rect (metres, y up) and the depth range along `dir`.
pub fn projected_extent(
    bbox: (Point3, Point3),
    center: Point3,
    dir: Vec3,
    right: Vec3,
    upv: Vec3,
) -> (RectM, (f64, f64)) {
    let (mut minx, mut maxx, mut miny, mut maxy, mut mind, mut maxd) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for i in 0..8 {
        let p = Point3::new(
            if i & 1 == 1 { bbox.1.x } else { bbox.0.x },
            if i & 2 == 2 { bbox.1.y } else { bbox.0.y },
            if i & 4 == 4 { bbox.1.z } else { bbox.0.z },
        );
        let rel = p - center;
        let x = dot(rel, right);
        let y = dot(rel, upv);
        let d = dot(rel, dir);
        minx = minx.min(x);
        maxx = maxx.max(x);
        miny = miny.min(y);
        maxy = maxy.max(y);
        mind = mind.min(d);
        maxd = maxd.max(d);
    }
    (
        RectM {
            x: minx,
            y: miny,
            w: (maxx - minx).max(1e-6),
            h: (maxy - miny).max(1e-6),
        },
        (mind, maxd),
    )
}
