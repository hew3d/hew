//! `hew.view.snapshot`: the software-rasterized picture of a document, or
//! of a selection of it (docs/design/headless-snapshot.md).

use api::{
    Refusal, SnapshotCamera, SnapshotParams, SnapshotProjection, SnapshotResult, StandardView,
};
use kernel::{Document, EntityRef, Point3};
use std::collections::BTreeMap;

use crate::view::eval_scene;

/// Renders `doc` through [`softrender`]: the shared
/// [`softrender::document_items_hiding`] traversal builds the scene (world
/// objects at identity pose; instance members at the instance's own pose,
/// tagged with the INSTANCE's stable id so pixels report the instance, not
/// the shared definition; user-hidden nodes skipped; an object that fails to
/// tessellate skipped, not fatal). With `selection`, only those roots'
/// leaves render ([`softrender::selection_items_hiding`]; a definition root
/// at the identity pose, tagged with the definition's id) and a camera the
/// caller did not give is fitted to them. If nothing renders at all, refuses
/// typed rather than returning a background-only image. That check is on the
/// model before any section cut: a section whose kept side holds no model
/// yields a blank (background-only) image with status ok.
pub fn snapshot(doc: &Document, params: &SnapshotParams) -> Result<SnapshotResult, Refusal> {
    // `scene` renders through the Scene's OWN resolved hidden set (the
    // Scenes section of HEW_API.md) instead of the document's live one;
    // a Scene that captures neither hidden property renders with the
    // DOCUMENT's own hidden state, exactly as activating it in the app
    // would show.
    // Geometry and member visibility come from the Scene applied to a
    // clone; ids and the camera still read the real document.
    let eval = eval_scene(doc, params.scene)?;
    let (scene, hidden) = (eval.scene, eval.hidden);
    let sdoc: &Document = &eval.doc;
    // Counted before anything is tessellated: a model past the id-buffer's
    // reach is refused without first building every item.
    let limit = usize::from(u16::MAX);
    let too_many = match &params.selection {
        Some(roots) => softrender::selection_items_exceed(sdoc, roots, &hidden, limit)
            .map_err(|e| Refusal::from_document_error(&e))?,
        None => softrender::document_items_exceed(sdoc, &hidden, limit),
    };
    if too_many {
        return Err(too_many_objects(&softrender::RenderError::TooManyItems));
    }
    let items = match &params.selection {
        Some(roots) => softrender::selection_items_hiding(sdoc, roots, &hidden)
            .map_err(|e| Refusal::from_document_error(&e))?,
        None => softrender::document_items_hiding(sdoc, &hidden),
    };

    if items.is_empty() {
        return Err(Refusal::api(
            "nothing_to_render",
            "This document has no visible solids to render. Check that something is unhidden and un-tagged-away.",
        ));
    }

    let render_items: Vec<softrender::RenderItem> = items
        .iter()
        .map(softrender::DocumentItem::as_render_item)
        .collect();

    let camera = resolve_camera(doc, sdoc, params, scene.as_ref(), &hidden, &items)?;
    let section = crate::view::hlr_section(doc, scene.as_ref()).map(|s| (s.origin, s.normal));
    let rendered = softrender::render_section(
        &render_items,
        &camera,
        params.width,
        params.height,
        params.background,
        section,
        params.transparency.then(|| sdoc.materials()),
    )
    .map_err(|e| too_many_objects(&e))?;
    let png = softrender::png::encode(&rendered.rgba, rendered.width, rendered.height);

    let (id_buffer, id_palette) = if params.include_ids {
        let by_sid: BTreeMap<u64, EntityRef> = doc.sids().map(|(e, s)| (s, e.clone())).collect();
        let mut buffer = Vec::with_capacity(rendered.ids.len() * 2);
        for id in &rendered.ids {
            buffer.extend_from_slice(&id.to_le_bytes());
        }
        let palette = rendered
            .id_palette_sids
            .iter()
            .map(|sid| match by_sid.get(sid) {
                Some(entity) => api::ids::public_id(entity, *sid),
                // A sid whose entity has since been retired (a tombstone)
                // still needs a stable-shaped palette entry — this never
                // happens for a sid this render just used, but stay
                // typed rather than panic on a future edge case.
                None => format!("sid_{sid:x}"),
            })
            .collect();
        (Some(buffer), palette)
    } else {
        (None, Vec::new())
    };

    let depth = if params.include_depth {
        let d = rendered.depth_image(params.depth_bits);
        Some(api::DepthPass {
            png: d.png,
            bits: params.depth_bits,
            near: d.near,
            far: d.far,
        })
    } else {
        None
    };
    let normals_png = params.include_normals.then(|| rendered.normals_png());

    Ok(SnapshotResult {
        png,
        width: rendered.width,
        height: rendered.height,
        id_buffer,
        id_palette,
        depth,
        normals_png,
        // One texture set is shared by every item.
        undecodable_textures: items
            .first()
            .map(|i| i.textures.undecodable.clone())
            .unwrap_or_default(),
    })
}

fn too_many_objects(e: &softrender::RenderError) -> Refusal {
    Refusal::api("too_many_objects", &e.to_string())
        .with_detail(serde_json::json!({ "max_items": u16::MAX }))
}

/// The camera resolution `docs/design/headless-snapshot.md` calls for,
/// extended with `scene` (mutually exclusive with `camera`/`view`, already
/// enforced by `crates/api/src/commands/doc.rs`) and `selection`: an
/// explicit `camera` param, a named `view` fitted to what renders, a
/// Scene's own captured camera, or, given none of those and no selection,
/// the document's saved working camera. A selection never uses the saved
/// camera (it frames the whole model, not the part): with no camera or
/// view it gets a fitted isometric over the selection. The fit always
/// accounts for what is actually rendered: the items' posed bounds under a
/// selection, else the visible document under `hidden`.
fn resolve_camera(
    doc: &Document,
    sdoc: &Document,
    params: &SnapshotParams,
    scene: Option<&kernel::ResolvedScene>,
    hidden: &softrender::HiddenLeaves,
    items: &[softrender::DocumentItem],
) -> Result<softrender::Camera, Refusal> {
    let fitted = || match &params.selection {
        Some(_) => softrender::items_bbox(items)
            .unwrap_or_else(|| softrender::document_bbox_hiding(sdoc, hidden)),
        None => softrender::document_bbox_hiding(sdoc, hidden),
    };
    if let Some(cam) = &params.camera {
        return build_camera(cam);
    }
    if let Some(view) = params.view {
        return Ok(softrender::Camera::standard_view(
            to_softrender_view(view),
            fitted(),
        ));
    }
    if params.selection.is_some() {
        return Ok(softrender::Camera::standard_view(
            softrender::StandardView::Iso,
            fitted(),
        ));
    }
    if let Some(resolved) = scene
        && let Some(cam) = resolved.camera
    {
        return Ok(softrender::Camera::from_kernel(&cam));
    }
    Ok(match doc.camera_state() {
        Some(state) => softrender::Camera::from_kernel(&state),
        None => softrender::Camera::standard_view(softrender::StandardView::Iso, fitted()),
    })
}

/// An explicit `camera` param resolved to a `softrender::Camera`
/// (docs/design/headless-snapshot.md): `up` defaults to +Z, `projection`
/// to perspective, `fov_deg` to 35°; under `parallel`, the half-height is
/// derived from the eye-target distance and that same fov, mirroring
/// `softrender::Camera::from_kernel`'s own parallel derivation so a
/// parallel snapshot frames the same way a parallel document camera would.
/// An eye on its target is refused, as the line drawing refuses it.
fn build_camera(cam: &SnapshotCamera) -> Result<softrender::Camera, Refusal> {
    let eye = Point3::new(cam.eye[0], cam.eye[1], cam.eye[2]);
    let target = Point3::new(cam.target[0], cam.target[1], cam.target[2]);
    crate::view::view_direction(eye, target)?;
    let up = cam.up.unwrap_or([0.0, 0.0, 1.0]);
    let fov_deg = kernel::CameraState::usable_fov(cam.fov_deg.unwrap_or(35.0));
    let projection = match cam.projection.unwrap_or(SnapshotProjection::Perspective) {
        SnapshotProjection::Perspective => {
            softrender::Projection::Perspective { fov_y_deg: fov_deg }
        }
        // The height the view spans at the target when the camera says,
        // else what the perspective view spans there.
        SnapshotProjection::Parallel => {
            let distance = (target - eye).length();
            let height = cam
                .parallel_height
                .filter(|h| h.is_finite() && *h > 0.0)
                .unwrap_or_else(|| 2.0 * distance * (fov_deg.to_radians() * 0.5).tan());
            softrender::Projection::Parallel {
                half_height: height * 0.5,
            }
        }
    };
    Ok(softrender::Camera {
        eye,
        target,
        up: kernel::Vec3::new(up[0], up[1], up[2]),
        projection,
    })
}

fn to_softrender_view(view: StandardView) -> softrender::StandardView {
    match view {
        StandardView::Iso => softrender::StandardView::Iso,
        StandardView::Front => softrender::StandardView::Front,
        StandardView::Back => softrender::StandardView::Back,
        StandardView::Left => softrender::StandardView::Left,
        StandardView::Right => softrender::StandardView::Right,
        StandardView::Top => softrender::StandardView::Top,
        StandardView::Bottom => softrender::StandardView::Bottom,
    }
}
