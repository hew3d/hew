//! Executable specs for the native file format — `Document::save`/`load`
//! (HEW_FILE_FORMAT.md, ARCHITECTURE.md). The whole-document contract;
//! the per-object geometry buffer is spec'd in `op_specs.rs` (`serialize_*`).
//!
//! Every test is `#[ignore]`d because `save`/`load` are `todo!()` stubs. The
//! implementer (docs/dev/DEVELOPMENT.md) un-ignores each in the SAME PR that makes
//! it pass, and never weakens an assertion to make it green (DEVELOPMENT.md rule 5).
//!
//! Cross-save/load identity is judged by *structure*, never by handle value:
//! slotmap handles and dense ids are free to differ; geometry, tree shape,
//! poses, materials, and sketch contents are not.

use kernel::trig;
use kernel::{
    Anchor, Annotation, CameraProjection, CameraState, CapturedCurve, CurveGeom, DecodeError,
    Document, Guide, ImageFormat, Material, NodeId, Object, Plane, Point3, Profile, RadialKind,
    Rgba8, SurfaceRef, Texture, Transform, Vec3, WatertightState, tol,
};
use kernel::{ImportNode, ImportScene, MeshRecipe};

// ----------------------------------------------------------------- helpers

fn ground() -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .expect("ground plane")
}

/// Extrude an axis-aligned box (base on `z = z_base`, swept up by `height`).
fn extrude_box(
    doc: &mut Document,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    z_base: f64,
    height: f64,
) -> kernel::ObjectId {
    let plane = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, z_base),
        Point3::new(1.0, 0.0, z_base),
        Point3::new(0.0, 1.0, z_base),
    ])
    .expect("offset plane");
    let s = doc.add_sketch(plane);
    let corners = [
        (Point3::new(x0, y0, z_base), Point3::new(x1, y0, z_base)),
        (Point3::new(x1, y0, z_base), Point3::new(x1, y1, z_base)),
        (Point3::new(x1, y1, z_base), Point3::new(x0, y1, z_base)),
        (Point3::new(x0, y1, z_base), Point3::new(x0, y0, z_base)),
    ];
    {
        let sk = doc.sketch_mut(s).expect("sketch live");
        for (a, b) in corners {
            sk.add_segment(a, b).expect("box segment");
        }
    }
    let r = doc.extrudable_regions(s).expect("regions")[0];
    doc.extrude_region(s, r, height).expect("extrude box").0
}

/// Multiset-of-faces equality (cyclic position match, winding preserved), the
/// same notion `op_specs`/`document_specs` use.
fn objects_equivalent(x: &Object, y: &Object) -> bool {
    fn polygons_of(obj: &Object) -> Vec<Vec<Point3>> {
        obj.faces()
            .iter()
            .map(|(_, f)| obj.loop_positions(f.outer_loop).collect::<Vec<_>>())
            .collect()
    }
    fn cyclic_match(a: &[Point3], b: &[Point3]) -> bool {
        if a.len() != b.len() {
            return false;
        }
        let n = a.len();
        (0..n).any(|off| {
            (0..n).all(|i| {
                let p = a[i];
                let q = b[(i + off) % n];
                (p.x - q.x).abs() < kernel::tol::POINT_MERGE
                    && (p.y - q.y).abs() < kernel::tol::POINT_MERGE
                    && (p.z - q.z).abs() < kernel::tol::POINT_MERGE
            })
        })
    }
    let xs = polygons_of(x);
    let mut ys = polygons_of(y);
    if xs.len() != ys.len() {
        return false;
    }
    for poly in &xs {
        match ys.iter().position(|cand| cyclic_match(poly, cand)) {
            Some(i) => {
                ys.swap_remove(i);
            }
            None => return false,
        }
    }
    true
}

/// The lone visible object of a freshly loaded single-object document.
fn only_visible(doc: &Document) -> &Object {
    let ids = doc.visible_object_ids();
    assert_eq!(ids.len(), 1, "expected exactly one visible object");
    doc.object(ids[0]).expect("visible object live")
}

fn affine_approx(a: [f64; 12], b: [f64; 12]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
}

// --------------------------------------------------------- geometry round-trip

#[test]
//#[ignore = "spec for Document::save/load: a single box round-trips"]
fn save_load_round_trips_a_single_box() {
    let mut doc = Document::new();
    let id = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let original = doc.object(id).unwrap().clone();

    let bytes = doc.save();
    let loaded = Document::load(&bytes).expect("load");

    let restored = only_visible(&loaded);
    assert!(objects_equivalent(restored, &original));
    assert_eq!(restored.watertight(), WatertightState::Watertight);
}

#[test]
//#[ignore = "spec for Document::save/load: multiple objects (separate buffers) round-trip"]
fn save_load_preserves_multiple_objects() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 5.0, 5.0, 7.0, 6.0, 0.0, 3.0);
    let oa = doc.object(a).unwrap().clone();
    let ob = doc.object(b).unwrap().clone();

    let loaded = Document::load(&doc.save()).expect("load");
    let ids = loaded.visible_object_ids();
    assert_eq!(ids.len(), 2, "both objects round-trip");

    // Each original reappears exactly once (geometry preserved; handles differ).
    let loaded_objs: Vec<&Object> = ids.iter().map(|&i| loaded.object(i).unwrap()).collect();
    for want in [&oa, &ob] {
        assert!(
            loaded_objs.iter().any(|got| objects_equivalent(got, want)),
            "object geometry preserved across the round-trip"
        );
    }
}

/// A 4×4 square with a centered 2×2 hole (hole wound CW seen from +z), on the
/// ground plane — its extrusion is a holed solid (top & bottom faces carry an
/// inner loop).
fn washer_profile() -> Profile {
    Profile::new(
        ground(),
        vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(4.0, 4.0, 0.0),
            Point3::new(0.0, 4.0, 0.0),
        ],
        vec![vec![
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(1.0, 3.0, 0.0),
            Point3::new(3.0, 3.0, 0.0),
            Point3::new(3.0, 1.0, 0.0),
        ]],
    )
    .expect("washer profile")
}

/// Adversarial coverage the architect added in review: every spec/golden object
/// is hole-free, leaving the geometry buffer's inner-loop (hole) encode/decode
/// path and `from_faces_with_holes`' hole rebuild completely untested. A holed
/// solid must round-trip through the *object buffer* with its holes intact.
#[test]
fn geometry_buffer_round_trips_a_holed_solid() {
    let washer = Object::from_extrusion(&washer_profile(), 1.0).expect("extrude washer");
    assert_eq!(washer.watertight(), WatertightState::Watertight);
    let holed_faces = washer
        .faces()
        .iter()
        .filter(|(_, f)| !f.inner_loops.is_empty())
        .count();
    assert!(holed_faces >= 2, "washer has holed top and bottom faces");

    // No materials -> the dense-material closures are never invoked.
    let bytes = washer.encode(&|_| 0);
    assert_eq!(bytes, washer.encode(&|_| 0), "encode is deterministic");
    let decoded = Object::decode(&bytes, &|_| None).expect("decode washer");
    decoded.validate().expect("rebuilt washer is valid");

    assert!(
        objects_equivalent(&decoded, &washer),
        "holed geometry (incl. inner loops) survives the round-trip"
    );
    assert_eq!(decoded.watertight(), WatertightState::Watertight);
    assert_eq!(
        decoded
            .faces()
            .iter()
            .filter(|(_, f)| !f.inner_loops.is_empty())
            .count(),
        holed_faces,
        "the same number of holed faces survive"
    );
}

#[test]
fn imprinted_circle_edge_claim_round_trips_through_geometry_buffer_v5() {
    // A circle imprinted on a solid face carries its analytic identity onto
    // the solid edges (playtest fix C3). Geometry buffer v5 persists that
    // claim so a save between the imprint and its push-through does not lose
    // the circle — verified both directly and end-to-end (the reloaded disk
    // still pushes through as a smooth cylinder).
    let h = 1.0;
    let radius = 0.5;
    let center = Point3::new(0.0, 0.0, h);
    let rect = vec![
        Point3::new(-2.0, -2.0, 0.0),
        Point3::new(2.0, -2.0, 0.0),
        Point3::new(2.0, 2.0, 0.0),
        Point3::new(-2.0, 2.0, 0.0),
    ];
    let mut obj =
        Object::from_extrusion(&Profile::new(ground(), rect, vec![]).unwrap(), h).unwrap();
    let top = obj
        .faces()
        .iter()
        .find(|(_, f)| {
            f.plane
                .normal()
                .approx_eq(Vec3::new(0.0, 0.0, 1.0), tol::NORMAL_DIRECTION)
                && obj
                    .loop_positions(f.outer_loop)
                    .all(|p| (p.z - h).abs() < tol::POINT_MERGE)
        })
        .map(|(id, _)| id)
        .expect("top cap");
    let circle: Vec<Point3> = (0..24)
        .map(|i| {
            let a = 2.0 * std::f64::consts::PI * (i as f64) / 24.0;
            Point3::new(radius * trig::cos(a), radius * trig::sin(a), h)
        })
        .collect();
    obj.split_face_inner_with_curve(top, &circle, Some(CurveGeom { center, radius }))
        .unwrap();
    assert_eq!(
        obj.edges().values().filter(|e| e.curve.is_some()).count(),
        24,
        "the imprinted circle's 24 edges carry the claim"
    );

    let bytes = obj.encode(&|_| 0);
    assert_eq!(bytes, obj.encode(&|_| 0), "encode is deterministic");
    let decoded = Object::decode(&bytes, &|_| None).expect("decode");
    decoded.validate().unwrap();

    // The claim survives, bitwise.
    assert_eq!(
        decoded
            .edges()
            .values()
            .filter(|e| e.curve.is_some())
            .count(),
        24,
        "the edge claim survives the geometry-buffer v5 round-trip"
    );
    let g = decoded.edges().values().find_map(|e| e.curve).unwrap();
    assert_eq!(g.radius, radius);
    assert!(g.center.approx_eq(center, tol::POINT_MERGE));

    // End-to-end: the RELOADED disk still pushes through as a cylinder.
    let disk = decoded
        .faces()
        .iter()
        .find(|(_, f)| {
            f.inner_loops.is_empty()
                && f.plane
                    .normal()
                    .approx_eq(Vec3::new(0.0, 0.0, 1.0), tol::NORMAL_DIRECTION)
                && decoded.loop_positions(f.outer_loop).count() == 24
        })
        .map(|(id, _)| id)
        .expect("the reloaded disk sub-face");
    let drilled = decoded.push_through(disk, -(h + 1.0)).unwrap();
    let attributed = drilled
        .faces()
        .values()
        .filter(|f| matches!(f.surface, Some(SurfaceRef::Cylinder { .. })))
        .count();
    assert_eq!(
        attributed, 24,
        "the reloaded imprint drills a smooth tunnel"
    );
}

#[test]
fn disagreeing_shared_edge_claims_are_rejected_on_load() {
    // Validating loader (adversarial review, major): a v5 buffer stores each
    // edge claim twice — once per incident face. A tampered/inconsistent file
    // whose two incident faces claim DIFFERENT circles for one shared edge
    // must be rejected typed, never silently resolved to whichever face loads
    // last. The circle center is offset so the (distinctive) radius appears in
    // the bytes ONLY as an edge-curve radius, never as a coordinate.
    let h = 1.0;
    let radius = 0.4321;
    let center = Point3::new(1.234, 0.567, h);
    let rect = vec![
        Point3::new(-2.0, -2.0, 0.0),
        Point3::new(2.0, -2.0, 0.0),
        Point3::new(2.0, 2.0, 0.0),
        Point3::new(-2.0, 2.0, 0.0),
    ];
    let mut obj =
        Object::from_extrusion(&Profile::new(ground(), rect, vec![]).unwrap(), h).unwrap();
    let top = obj
        .faces()
        .iter()
        .find(|(_, f)| {
            f.plane
                .normal()
                .approx_eq(Vec3::new(0.0, 0.0, 1.0), tol::NORMAL_DIRECTION)
                && obj
                    .loop_positions(f.outer_loop)
                    .all(|p| (p.z - h).abs() < tol::POINT_MERGE)
        })
        .map(|(id, _)| id)
        .expect("top cap");
    let circle: Vec<Point3> = (0..24)
        .map(|i| {
            let a = 2.0 * std::f64::consts::PI * (i as f64) / 24.0;
            Point3::new(
                center.x + radius * trig::cos(a),
                center.y + radius * trig::sin(a),
                h,
            )
        })
        .collect();
    obj.split_face_inner_with_curve(top, &circle, Some(CurveGeom { center, radius }))
        .unwrap();

    let mut bytes = obj.encode(&|_| 0);
    // A clean round-trip loads.
    assert!(Object::decode(&bytes, &|_| None).is_ok());

    // Tamper the LAST stored radius so one incident face disagrees with its
    // twin. (The radius appears only in edge-curve blocks with this center.)
    let pat = radius.to_le_bytes();
    let pos = bytes
        .windows(8)
        .rposition(|w| w == pat)
        .expect("the stored radius is present in the buffer");
    bytes[pos..pos + 8].copy_from_slice(&(radius + 0.1).to_le_bytes());

    // The loader rejects the disagreement typed — not silent last-writer-wins.
    match Object::decode(&bytes, &|_| None) {
        Err(DecodeError::Corrupt { what, .. }) => {
            assert!(
                what.contains("disagreeing"),
                "rejected for the wrong reason: {what}"
            );
        }
        other => panic!("expected a typed corruption error, got {other:?}"),
    }
}

#[test]
//#[ignore = "spec for Document::save: byte-for-byte determinism (golden-file contract)"]
fn save_is_byte_deterministic() {
    let mut doc = Document::new();
    extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    extrude_box(&mut doc, 3.0, 3.0, 4.0, 4.0, 0.0, 2.0);
    assert_eq!(doc.save(), doc.save(), "save must be byte-deterministic");
}

#[test]
//#[ignore = "spec for Document::load: undo history is not persisted"]
fn loaded_document_has_empty_undo_stack() {
    let mut doc = Document::new();
    extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    assert!(doc.can_undo());

    let loaded = Document::load(&doc.save()).expect("load");
    assert!(
        !loaded.can_undo(),
        "a freshly loaded document has no undo history"
    );
}

// ----------------------------------------------------------------- camera (docs/design/camera.md §5)

fn a_camera_state() -> CameraState {
    CameraState {
        projection: CameraProjection::Parallel,
        fov_deg: 62.5,
        // Not what the eye distance and fov would give: the field must
        // round-trip on its own.
        parallel_height: 2.5,
        eye: Point3::new(1.0, 2.0, 3.0),
        target: Point3::new(-1.0, 0.5, 0.0),
        up: Vec3::new(0.0, 0.0, 1.0),
        image_width: None,
        aspect_ratio: None,
    }
}

/// A document that never called `set_camera_state` has no camera state —
/// before AND after a save/load round-trip. This is the default-framing
/// contract every pre-v13 file (and every v13+ document that never saved a
/// view) relies on: absent block means "use today's home framing"
/// (docs/design/camera.md §5), never a manufactured default view.
#[test]
fn absent_camera_state_round_trips_as_none() {
    let mut doc = Document::new();
    extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    assert_eq!(doc.camera_state(), None);

    let loaded = Document::load(&doc.save()).expect("load");
    assert_eq!(
        loaded.camera_state(),
        None,
        "no camera was ever set, so none should appear after a round-trip"
    );
}

/// `set_camera_state` round-trips every field through save/load exactly,
/// for both projections.
#[test]
fn camera_state_round_trips_through_save_load() {
    for projection in [CameraProjection::Perspective, CameraProjection::Parallel] {
        let mut doc = Document::new();
        extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
        let state = CameraState {
            projection,
            ..a_camera_state()
        };
        doc.set_camera_state(state);
        assert_eq!(doc.camera_state(), Some(state));

        let loaded = Document::load(&doc.save()).expect("load");
        assert_eq!(
            loaded.camera_state(),
            Some(state),
            "camera view survives a save/load round-trip"
        );
    }
}

/// Setting the camera state does not disturb `can_undo`/`can_redo` — it is
/// deliberately outside document history (docs/design/camera.md §5, matching
/// SketchUp's own camera posture), unlike every geometry-mutating op in this
/// suite.
#[test]
fn setting_camera_state_is_not_undoable() {
    let mut doc = Document::new();
    extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    assert!(doc.can_undo());
    doc.undo().expect("undo the extrusion");
    assert!(!doc.can_undo());

    doc.set_camera_state(a_camera_state());
    assert!(
        !doc.can_undo(),
        "setting the camera must not push an undo step"
    );
    assert_eq!(doc.camera_state(), Some(a_camera_state()));
}

/// Re-saving a document that set its camera state is still byte-deterministic
/// (mirrors `save_is_byte_deterministic`) — the camera block participates in
/// the same golden-file/state-hash contract as everything else `save` emits.
#[test]
fn save_with_camera_state_is_byte_deterministic() {
    let mut doc = Document::new();
    extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.set_camera_state(a_camera_state());
    assert_eq!(doc.save(), doc.save());
}

/// The smuggle gate (`serialize.rs`'s `CAMERA_MANIFEST_VERSION` check) is
/// also unit-tested at the struct level, directly against a hand-built
/// `Manifest`. This is the same contract proven through the REAL wire
/// format — mirroring `consumed_field_smuggled_into_a_v11_file_is_rejected`'s
/// byte-level pattern below: a genuine save with a real camera block, its
/// declared version rolled back by patching the zipped manifest.json
/// directly, must still refuse to load.
#[test]
fn camera_block_smuggled_into_a_downgraded_manifest_is_rejected() {
    let mut doc = Document::new();
    extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.set_camera_state(a_camera_state());
    let bytes = doc.save();

    let smuggled = patch_manifest(&bytes, |m| {
        m["format_version"] = serde_json::json!(12);
        strip_sids(m);
    });
    assert!(
        matches!(
            Document::load(&smuggled),
            Err(kernel::LoadError::MalformedManifest { .. })
        ),
        "a v12 file carrying a camera block is malformed, not repaired"
    );
}

// --------------------------------------------------------------- tree round-trip

#[test]
//#[ignore = "spec for Document::save/load: merge-group membership round-trips"]
fn save_load_preserves_group_structure() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 3.0, 0.0, 4.0, 1.0, 0.0, 1.0);
    doc.group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .expect("group");

    let loaded = Document::load(&doc.save()).expect("load");

    assert_eq!(
        loaded.group_ids().len(),
        1,
        "one group survives the round-trip"
    );
    let g = loaded.group_ids()[0];
    assert_eq!(
        loaded.group_members(g).expect("members").len(),
        2,
        "the group still has both members"
    );
    assert_eq!(loaded.visible_object_ids().len(), 2);
}

#[test]
//#[ignore = "spec for Document::save/load: component def + instance poses round-trip"]
fn save_load_preserves_component_instances_with_poses() {
    let mut doc = Document::new();
    let base = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (component, inst0, _) = doc
        .make_component(&[NodeId::Object(base)])
        .expect("component");

    // A second instance with a mirrored (det < 0) pose — a pose is never baked,
    // so reflection must survive.
    let mirror =
        Transform::from_affine(&[-1.0, 0.0, 0.0, 5.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let (inst1, _) = doc
        .place_instance(component, mirror)
        .expect("place mirrored");

    let pose0 = doc.instance_pose(inst0).unwrap().to_affine();
    let pose1 = doc.instance_pose(inst1).unwrap().to_affine();

    let loaded = Document::load(&doc.save()).expect("load");

    assert_eq!(
        loaded.component_ids().len(),
        1,
        "the definition round-trips"
    );
    let mut poses: Vec<[f64; 12]> = loaded
        .instance_ids()
        .iter()
        .map(|&i| loaded.instance_pose(i).unwrap().to_affine())
        .collect();
    assert_eq!(poses.len(), 2, "both instances round-trip");
    // Each saved pose must reappear (order is not guaranteed).
    for want in [pose0, pose1] {
        let idx = poses
            .iter()
            .position(|p| affine_approx(*p, want))
            .expect("pose preserved exactly (incl. the mirror)");
        poses.swap_remove(idx);
    }
}

// ----------------------------------------------------------- materials round-trip

#[test]
//#[ignore = "spec for Document::save/load: palette, per-face material, and object base round-trip"]
fn save_load_preserves_materials_and_base() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);

    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 50, 40)));
    let blue = doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 60, 200)));

    let face = doc.object(o).unwrap().faces().keys().next().unwrap();
    doc.paint_face(o, face, Some(red)).expect("paint");
    doc.set_object_material(o, Some(blue))
        .expect("base material");

    let loaded = Document::load(&doc.save()).expect("load");
    let obj_id = loaded.visible_object_ids()[0];
    let obj = loaded.object(obj_id).unwrap();

    // Palette preserved by content (handles differ).
    let names: Vec<&str> = loaded
        .material_ids()
        .iter()
        .map(|&m| loaded.material(m).unwrap().name.as_str())
        .collect();
    assert!(names.contains(&"Red") && names.contains(&"Blue"));

    // Exactly one painted face, resolving to a "Red" material.
    let painted: Vec<_> = obj.faces().iter().filter_map(|(_, f)| f.material).collect();
    assert_eq!(painted.len(), 1, "the one painted face survives");
    assert_eq!(
        loaded.material(painted[0]).unwrap().color,
        Rgba8::rgb(220, 50, 40)
    );

    // Object base material resolves to "Blue".
    let base = obj.default_material().expect("base material set");
    assert_eq!(loaded.material(base).unwrap().name, "Blue");
}

#[test]
//#[ignore = "spec for Document::save/load: texture image bytes + world_size round-trip verbatim"]
fn save_load_preserves_textured_material() {
    let mut doc = Document::new();
    let o = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let image = vec![0x89u8, 0x50, 0x4e, 0x47, 1, 2, 3, 4, 5]; // opaque blob to the kernel
    let tex = Texture {
        image: image.clone(),
        format: ImageFormat::Png,
        world_size: [0.5, 1.5],
    };
    let wood = doc.add_material(Material::textured("Wood", Rgba8::rgb(180, 120, 60), tex));
    let face = doc.object(o).unwrap().faces().keys().next().unwrap();
    doc.paint_face(o, face, Some(wood)).expect("paint");

    let loaded = Document::load(&doc.save()).expect("load");
    let m = loaded
        .material_ids()
        .into_iter()
        .map(|id| loaded.material(id).unwrap())
        .find(|m| m.name == "Wood")
        .expect("textured material survives");
    let t = m.texture.as_ref().expect("texture survives");
    assert_eq!(t.image, image, "image bytes are stored verbatim");
    assert_eq!(t.format, ImageFormat::Png);
    assert_eq!(t.world_size, [0.5, 1.5]);
}

// ------------------------------------------------------------ curve round-trip

/// Curve-chain membership survives save → load: the arc's facets come back
/// sharing one curve id, distinct from a second curve's, and plain lines
/// stay plain (manifest v7).
#[test]
fn curve_chains_round_trip_through_save_load() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    {
        let sk = doc.sketch_mut(s).unwrap();
        sk.add_segment(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0))
            .unwrap(); // plain
        sk.begin_curve();
        sk.add_segment(Point3::new(0.0, 1.0, 0.0), Point3::new(0.5, 1.2, 0.0))
            .unwrap();
        sk.add_segment(Point3::new(0.5, 1.2, 0.0), Point3::new(1.0, 1.0, 0.0))
            .unwrap();
        sk.end_curve();
        sk.begin_curve();
        sk.add_segment(Point3::new(0.0, 2.0, 0.0), Point3::new(0.5, 2.2, 0.0))
            .unwrap();
        sk.end_curve();
    }

    let bytes = doc.save();
    let doc2 = Document::load(&bytes).expect("round-trip");
    let s2 = doc2.sketch_ids()[0];
    let sk2 = doc2.sketch(s2).expect("live");

    let mut by_curve: std::collections::BTreeMap<Option<kernel::SketchCurveId>, usize> =
        std::collections::BTreeMap::new();
    for e in sk2.edges().values() {
        *by_curve.entry(e.curve).or_insert(0) += 1;
    }
    assert_eq!(by_curve.get(&None), Some(&1), "one plain line");
    let curve_sizes: Vec<usize> = by_curve
        .iter()
        .filter(|(k, _)| k.is_some())
        .map(|(_, &n)| n)
        .collect();
    assert_eq!(
        curve_sizes.iter().sum::<usize>(),
        3,
        "three curve-tagged edges"
    );
    assert!(
        curve_sizes.contains(&2) && curve_sizes.contains(&1),
        "two DISTINCT curves of sizes 2 and 1, not merged"
    );

    // Byte-stable: saving the loaded doc reproduces the bytes.
    assert_eq!(doc2.save(), bytes, "deterministic re-save");
}

// --------------------------------------------------------------- sketch round-trip

#[test]
fn save_load_preserves_sketch_after_partial_consumption() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    // Two disjoint rectangles -> two regions; extrude (consume) one.
    {
        let sk = doc.sketch_mut(s).unwrap();
        for (a, b) in [
            (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)),
            (Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 1.0, 0.0)),
            (Point3::new(1.0, 1.0, 0.0), Point3::new(0.0, 1.0, 0.0)),
            (Point3::new(0.0, 1.0, 0.0), Point3::new(0.0, 0.0, 0.0)),
            (Point3::new(2.0, 0.0, 0.0), Point3::new(3.0, 0.0, 0.0)),
            (Point3::new(3.0, 0.0, 0.0), Point3::new(3.0, 1.0, 0.0)),
            (Point3::new(3.0, 1.0, 0.0), Point3::new(2.0, 1.0, 0.0)),
            (Point3::new(2.0, 1.0, 0.0), Point3::new(2.0, 0.0, 0.0)),
        ] {
            sk.add_segment(a, b).expect("segment");
        }
    }
    let regions = doc.extrudable_regions(s).expect("regions");
    assert_eq!(regions.len(), 2);
    doc.extrude_region(s, regions[0], 1.0).expect("extrude one");
    // The extruded region's scaffolding is deleted; the sibling remains.
    assert_eq!(doc.extrudable_regions(s).unwrap().len(), 1);

    let loaded = Document::load(&doc.save()).expect("load");

    let ls = loaded.sketch_ids();
    assert_eq!(ls.len(), 1, "the sketch round-trips");
    assert_eq!(
        loaded.sketch(ls[0]).expect("live").edges().len(),
        4,
        "only the surviving rectangle's edges persist"
    );
    assert_eq!(
        loaded.extrudable_regions(ls[0]).unwrap().len(),
        1,
        "the surviving region is extrudable after load"
    );
}

// ------------------------------------------------------------------- rejection

#[test]
//#[ignore = "spec for Document::load: non-container bytes are rejected, never panic"]
fn load_rejects_garbage() {
    assert!(Document::load(&[]).is_err());
    assert!(Document::load(b"not a zip at all").is_err());
}

#[test]
//#[ignore = "spec for Document::load: a truncated container is rejected, never panic"]
fn load_rejects_truncation() {
    let mut doc = Document::new();
    extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let bytes = doc.save();
    assert!(Document::load(&bytes[..bytes.len() / 2]).is_err());
}

// ──────────────────────────────────────────── tags round-trip (WS3+WS4) ──────

/// Helper: build a simple box MeshRecipe with given tags.
fn box_recipe_with_tags(name: &str, tags: Vec<Vec<String>>) -> MeshRecipe {
    let (a, b) = (Point3::ORIGIN, Point3::new(1.0, 1.0, 1.0));
    MeshRecipe {
        name: name.to_string(),
        positions: vec![
            Point3::new(a.x, a.y, a.z),
            Point3::new(b.x, a.y, a.z),
            Point3::new(b.x, b.y, a.z),
            Point3::new(a.x, b.y, a.z),
            Point3::new(a.x, a.y, b.z),
            Point3::new(b.x, a.y, b.z),
            Point3::new(b.x, b.y, b.z),
            Point3::new(a.x, b.y, b.z),
        ],
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![kernel::NO_MATERIAL; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: kernel::NO_MATERIAL,
        tags,
        extra: Default::default(),
    }
}

/// Tags on object/group/instance survive `save`→`load` (manifest v3 round-trip).
#[test]
fn tags_round_trip_through_save_load() {
    let mut doc = Document::new();

    // Object with tags: import a box mesh that carries tags.
    let obj_tags = vec![
        vec!["Structure".to_string(), "Roof".to_string()],
        vec!["Exported".to_string()],
    ];
    let scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(box_recipe_with_tags(
            "roof_box",
            obj_tags.clone(),
        ))],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let (_, _) = doc.ingest(scene, vec![]).unwrap();

    // Group with tags.
    let box2 = extrude_box(&mut doc, 3.0, 0.0, 4.0, 1.0, 0.0, 1.0);
    let group_tags = vec![vec!["Walls".to_string()]];
    doc.group_nodes(&[NodeId::Object(box2)]).unwrap();
    let gid = *doc.group_ids().first().unwrap();
    doc.add_node_tag(NodeId::Group(gid), group_tags[0].clone())
        .unwrap();

    // Instance with tags.
    let def_box = extrude_box(&mut doc, 6.0, 0.0, 7.0, 1.0, 0.0, 1.0);
    let (comp, iid, _) = doc.make_component(&[NodeId::Object(def_box)]).unwrap();
    let _ = comp;
    let inst_tags = vec![vec!["Furniture".to_string(), "Chair".to_string()]];
    doc.add_node_tag(NodeId::Instance(iid), inst_tags[0].clone())
        .unwrap();

    // Round-trip.
    let bytes = doc.save();
    let loaded = Document::load(&bytes).expect("load");

    // Object tags survived.
    let loaded_oid = *loaded
        .visible_object_ids()
        .iter()
        .find(|&&id| loaded.node_tags(NodeId::Object(id)) == obj_tags.as_slice())
        .expect("object with the expected tags should survive round-trip");
    assert_eq!(
        loaded.node_tags(NodeId::Object(loaded_oid)),
        obj_tags.as_slice()
    );

    // Group tags survived.
    let loaded_gid = *loaded.group_ids().first().unwrap();
    assert_eq!(
        loaded.node_tags(NodeId::Group(loaded_gid)),
        group_tags.as_slice()
    );

    // Instance tags survived.
    let loaded_iid = *loaded.instance_ids().first().unwrap();
    assert_eq!(
        loaded.node_tags(NodeId::Instance(loaded_iid)),
        inst_tags.as_slice()
    );
}

/// Tag METADATA (the registry of known tags + hidden flags, manifest v5)
/// round-trips: registered tags — including ones no node carries — survive
/// save/load with their hidden-by-default flags.
#[test]
fn tag_metadata_round_trips_through_save_load() {
    let mut doc = Document::new();

    let mock = vec!["Mock Walls".to_string()];
    let carpet = vec!["Carpet".to_string()];
    let scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(box_recipe_with_tags(
            "carpet_box",
            vec![carpet.clone()],
        ))],
        guides: Vec::new(),
        tags: vec![
            kernel::ImportTag {
                path: mock.clone(),
                hidden: true,
            },
            kernel::ImportTag {
                path: carpet.clone(),
                hidden: false,
            },
        ],
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    doc.ingest(scene, vec![]).unwrap();
    assert!(doc.tag_hidden(&mock));
    assert!(!doc.tag_hidden(&carpet));

    // A user toggle persists too (registering unknown paths on the way).
    doc.set_tag_hidden(vec!["Later".to_string()], true);

    let loaded = Document::load(&doc.save()).expect("load");
    assert!(loaded.tag_hidden(&mock), "hidden flag survives reload");
    assert!(!loaded.tag_hidden(&carpet));
    assert!(loaded.tag_hidden(&["Later".to_string()]));
    // The empty "Mock Walls" layer survives even with no content on it.
    assert_eq!(loaded.tag_meta().count(), 3);
}

/// Undoing an import unregisters exactly the tags it added; redo restores
/// them. A pre-existing tag's hidden flag is never clobbered by an import.
#[test]
fn import_tag_registration_is_undone_and_never_clobbers() {
    let mut doc = Document::new();
    // The user already decided "Carpet" is hidden.
    doc.set_tag_hidden(vec!["Carpet".to_string()], true);

    let scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(box_recipe_with_tags(
            "b",
            vec![vec!["Carpet".to_string()]],
        ))],
        guides: Vec::new(),
        tags: vec![
            kernel::ImportTag {
                path: vec!["Carpet".to_string()],
                hidden: false, // visible in the source — must NOT clobber
            },
            kernel::ImportTag {
                path: vec!["Mock".to_string()],
                hidden: true,
            },
        ],
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    doc.ingest(scene, vec![]).unwrap();
    assert!(
        doc.tag_hidden(&["Carpet".to_string()]),
        "import must not flip a user-chosen hidden flag"
    );
    assert!(doc.tag_hidden(&["Mock".to_string()]));

    doc.undo().unwrap();
    assert_eq!(
        doc.tag_meta().count(),
        1,
        "undo removes only the import-registered tag"
    );
    assert!(doc.tag_hidden(&["Carpet".to_string()]));

    doc.redo().unwrap();
    assert!(doc.tag_hidden(&["Mock".to_string()]));
    assert_eq!(doc.tag_meta().count(), 2);
}

/// USER-hidden view state (manifest v6) round-trips: a node hidden via
/// set_node_user_hidden stays hidden across save/load, and an import
/// carrying hidden nodes seeds the registry.
#[test]
fn user_hidden_round_trips_through_save_load() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 3.0, 0.0, 4.0, 1.0, 0.0, 1.0);
    doc.set_node_user_hidden(NodeId::Object(a), true);
    assert!(doc.node_user_hidden(NodeId::Object(a)));
    assert!(!doc.node_user_hidden(NodeId::Object(b)));

    let loaded = Document::load(&doc.save()).expect("load");
    let hidden_nodes = loaded.user_hidden_nodes();
    assert_eq!(hidden_nodes.len(), 1, "exactly one node stays user-hidden");
    assert!(matches!(hidden_nodes[0], NodeId::Object(_)));
    // Unhide persists too.
    let mut loaded = loaded;
    loaded.set_node_user_hidden(hidden_nodes[0], false);
    let again = Document::load(&loaded.save()).expect("reload");
    assert!(again.user_hidden_nodes().is_empty());
}

/// An import whose nodes carry `hidden` (a `.skp` hidden group/component)
/// materializes them user-hidden — imported, never dropped.
#[test]
fn import_hidden_nodes_arrive_user_hidden() {
    let mut doc = Document::new();
    let scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Group {
            name: "Drains".into(),
            children: vec![ImportNode::Mesh(box_recipe_with_tags("pipe", vec![]))],
            tags: Vec::new(),
            hidden: true,
            key: None,
            locked: false,
        }],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let (report, _) = doc.ingest(scene, vec![]).unwrap();
    assert_eq!(report.objects_created, 1, "hidden content still imports");
    let hidden = doc.user_hidden_nodes();
    assert_eq!(hidden.len(), 1);
    assert!(matches!(hidden[0], NodeId::Group(_)));
    // And it persists.
    let loaded = Document::load(&doc.save()).expect("load");
    assert_eq!(loaded.user_hidden_nodes().len(), 1);
}

/// A v2-style manifest (no `tags` field) loads with empty tags — back-compat.
#[test]
fn v2_manifest_loads_with_empty_tags() {
    // The name_compat_tests in serialize.rs already cover DTO deserialization
    // defaults; this test verifies the full Document::load path.
    // Build a doc, save it, patch the manifest to remove all `tags` keys and
    // set format_version=2, then reload.
    use std::io::{Cursor, Read as _, Write as _};

    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    // Give the object a tag first so we can verify it's gone after the v2 load.
    doc.add_node_tag(NodeId::Object(obj), vec!["Structure".to_string()])
        .unwrap();
    let bytes = doc.save();

    // Re-open the zip and strip `tags` from the manifest + set format_version=2.
    let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let mut manifest_bytes = Vec::new();
    zip.by_name("manifest.json")
        .unwrap()
        .read_to_end(&mut manifest_bytes)
        .unwrap();

    // Parse as generic JSON Value, remove "tags" fields, set format_version=2.
    let mut manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).unwrap();
    manifest["format_version"] = serde_json::json!(2);
    strip_sids(&mut manifest);
    // Strip `tags` from objects, groups, instances.
    for arr_key in ["objects", "groups", "instances"] {
        if let Some(arr) = manifest[arr_key].as_array_mut() {
            for entry in arr.iter_mut() {
                entry.as_object_mut().map(|m| m.remove("tags"));
            }
        }
    }
    let patched_manifest = serde_json::to_vec_pretty(&manifest).unwrap();

    // Re-pack the zip with the patched manifest.
    let out_cursor = Cursor::new(Vec::<u8>::new());
    let mut new_zip = zip::ZipWriter::new(out_cursor);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default());
    new_zip.start_file("manifest.json", opts).unwrap();
    new_zip.write_all(&patched_manifest).unwrap();
    // Re-add all other entries.
    let bytes2 = bytes.clone(); // keep the original bytes alive
    let mut zip2 = zip::ZipArchive::new(Cursor::new(&bytes2)).unwrap();
    for i in 0..zip2.len() {
        let mut entry = zip2.by_index(i).unwrap();
        if entry.name().unwrap() == "manifest.json" {
            continue;
        }
        let name = entry.name().unwrap().to_string();
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).unwrap();
        let opts2 = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default());
        new_zip.start_file(&name, opts2).unwrap();
        new_zip.write_all(&buf).unwrap();
    }
    let patched_bytes = new_zip.finish().unwrap().into_inner();

    // Load should succeed and tags should be empty.
    let loaded = Document::load(&patched_bytes).expect("v2 manifest should load");
    for oid in loaded.visible_object_ids() {
        assert_eq!(
            loaded.node_tags(NodeId::Object(oid)),
            &[] as &[Vec<String>],
            "tags default to empty for v2 files"
        );
    }
}

/// Remove every `sid` key (manifest v14+, stable ids) from a manifest
/// value — required by any test that patches `format_version` below 14:
/// the loader rejects a sid smuggled under an older declared version
/// (reject-not-repair), which would mask the behavior under test.
fn strip_sids(manifest: &mut serde_json::Value) {
    for arr_key in [
        "objects",
        "groups",
        "components",
        "instances",
        "sketches",
        "guides",
        "materials",
        "tags",
    ] {
        if let Some(arr) = manifest.get_mut(arr_key).and_then(|v| v.as_array_mut()) {
            for entry in arr.iter_mut() {
                if let Some(m) = entry.as_object_mut() {
                    m.remove("sid");
                }
            }
        }
    }
}

/// Rewrites a saved container's manifest through `patch` and returns the
/// re-zipped bytes — the shared scaffolding for old-manifest-shape specs.
fn patch_manifest(bytes: &[u8], patch: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    use std::io::{Cursor, Read as _, Write as _};

    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut manifest_bytes = Vec::new();
    zip.by_name("manifest.json")
        .unwrap()
        .read_to_end(&mut manifest_bytes)
        .unwrap();
    let mut manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).unwrap();
    patch(&mut manifest);
    let patched_manifest = serde_json::to_vec_pretty(&manifest).unwrap();

    let out_cursor = Cursor::new(Vec::<u8>::new());
    let mut new_zip = zip::ZipWriter::new(out_cursor);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default());
    new_zip.start_file("manifest.json", opts).unwrap();
    new_zip.write_all(&patched_manifest).unwrap();
    let mut zip2 = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    for i in 0..zip2.len() {
        let mut entry = zip2.by_index(i).unwrap();
        if entry.name().unwrap() == "manifest.json" {
            continue;
        }
        let name = entry.name().unwrap().to_string();
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).unwrap();
        let opts2 = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default());
        new_zip.start_file(&name, opts2).unwrap();
        new_zip.write_all(&buf).unwrap();
    }
    new_zip.finish().unwrap().into_inner()
}

/// Older manifests (≤ v10) stored sketch–solid claim data: a top-level
/// `consumed` list, per-object `footprints` polygons (v9/v10), and a v8
/// `source` pair — and they persisted consumed outlines as ordinary sketch
/// edges (tombstoned at runtime, not deleted). A v11 loader honors the
/// `consumed` index ONE final time by applying "becoming" retroactively:
/// each consumed region's exclusive scaffolding is deleted on load (shared
/// edges with surviving regions survive, exactly as at extrusion), an
/// emptied sketch ceases to exist, and the index itself is then discarded
/// — consumption is becoming, so nothing about re-extrusion is stored.
/// `footprints` and `source` are ignored outright. Without this, every previously extruded
/// outline would resurrect as live, drawable geometry at load — the exact
/// zombie the model exists to kill.
#[test]
fn older_files_consumed_claims_become_deletion_on_load() {
    // Build the OLD file shape: sketches still carrying their consumed
    // outlines. Sketch 0 (dense 0): two rects sharing the x=2 wall — the
    // LEFT one will be marked consumed, so its 3 exclusive edges must go
    // while the shared wall survives with the live right region. Sketch 1
    // (dense 1): one lone rect, marked consumed — the emptied sketch must
    // cease to exist. A standing box (from a consumed-at-runtime sketch)
    // provides the solid the claims pointed at.
    let mut doc = Document::new();
    let s0 = doc.add_sketch(ground());
    {
        let sk = doc.sketch_mut(s0).unwrap();
        for (a, b) in [
            (Point3::new(0.0, 0.0, 0.0), Point3::new(2.0, 0.0, 0.0)),
            (Point3::new(2.0, 0.0, 0.0), Point3::new(2.0, 2.0, 0.0)),
            (Point3::new(2.0, 2.0, 0.0), Point3::new(0.0, 2.0, 0.0)),
            (Point3::new(0.0, 2.0, 0.0), Point3::new(0.0, 0.0, 0.0)),
            (Point3::new(2.0, 0.0, 0.0), Point3::new(4.0, 0.0, 0.0)),
            (Point3::new(4.0, 0.0, 0.0), Point3::new(4.0, 2.0, 0.0)),
            (Point3::new(4.0, 2.0, 0.0), Point3::new(2.0, 2.0, 0.0)),
        ] {
            sk.add_segment(a, b).expect("segment");
        }
    }
    let s1 = doc.add_sketch(ground());
    {
        let sk = doc.sketch_mut(s1).unwrap();
        for (a, b) in [
            (Point3::new(6.0, 0.0, 0.0), Point3::new(7.0, 0.0, 0.0)),
            (Point3::new(7.0, 0.0, 0.0), Point3::new(7.0, 1.0, 0.0)),
            (Point3::new(7.0, 1.0, 0.0), Point3::new(6.0, 1.0, 0.0)),
            (Point3::new(6.0, 1.0, 0.0), Point3::new(6.0, 0.0, 0.0)),
        ] {
            sk.add_segment(a, b).expect("segment");
        }
    }
    extrude_box(&mut doc, 10.0, 10.0, 12.0, 12.0, 0.0, 1.0);
    let bytes = doc.save();

    // The dense region index of s0's LEFT rect (outer vertices at x <= 2).
    let left_dense = {
        let sk = doc.sketch(s0).unwrap();
        sk.regions()
            .values()
            .enumerate()
            .find(|(_, r)| {
                r.outer
                    .iter()
                    .all(|&v| sk.vertices()[v].position.x <= 2.0 + 1e-9)
            })
            .map(|(i, _)| i)
            .expect("left region")
    };

    let patched_bytes = patch_manifest(&bytes, |manifest| {
        manifest["format_version"] = serde_json::json!(10);
        strip_sids(manifest);
        manifest["consumed"] = serde_json::json!([[0, left_dense], [1, 0]]);
        // Retired per-object fields ride along and must be ignored.
        let objs = manifest["objects"].as_array_mut().unwrap();
        let m = objs[0].as_object_mut().unwrap();
        m.insert("source".to_string(), serde_json::json!([0, 0]));
        m.insert(
            "footprints".to_string(),
            serde_json::json!([{
                "sketch": 0,
                "outer": [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 2.0, 0.0], [0.0, 2.0, 0.0]],
            }]),
        );
    });

    let loaded = Document::load(&patched_bytes).expect("old manifest loads");
    assert_eq!(loaded.visible_object_ids().len(), 1, "the solid loads");

    // Becoming, retroactively: the left rect's exclusive scaffolding is
    // gone, the shared wall survives with the live right region, and the
    // fully consumed second sketch ceased to exist.
    let sketches = loaded.sketch_ids();
    assert_eq!(sketches.len(), 1, "the emptied sketch is gone");
    let sk = loaded.sketch(sketches[0]).expect("live");
    assert_eq!(
        sk.edges().len(),
        4,
        "left rect deleted; shared wall + right rect's own edges survive"
    );
    assert_eq!(sk.regions().len(), 1, "the right region still closes");
    assert_eq!(
        loaded.extrudable_regions(sketches[0]).unwrap().len(),
        1,
        "the surviving region is extrudable (no frozen claim)"
    );

    // Nothing resurrected: no region overlapping the old consumed areas
    // exists, and no stored claim survived — resaving emits clean v13.
    //
    // The version is a LITERAL on purpose. Writing it as
    // `MANIFEST_FORMAT_VERSION` would make the assertion tautological — the
    // writer emits that same constant — and would quietly retire the
    // forcing-function this line also serves: a schema change that forgets to
    // bump the version has to fail something, and this is that something.
    let resaved = loaded.save();
    let resaved_manifest = {
        use std::io::Read as _;
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&resaved[..])).unwrap();
        let mut s = String::new();
        zip.by_name("manifest.json")
            .unwrap()
            .read_to_string(&mut s)
            .unwrap();
        s
    };
    assert!(resaved_manifest.contains(&format!(
        "\"format_version\": {}",
        kernel::MANIFEST_FORMAT_VERSION
    )));
    assert!(!resaved_manifest.contains("\"consumed\""));
    assert!(!resaved_manifest.contains("\"footprints\""));
    assert!(!resaved_manifest.contains("\"source\""));

    // And the resave is byte-stable: load(save) reproduces the bytes.
    let reloaded = Document::load(&resaved).expect("the clean resave reloads");
    assert_eq!(reloaded.save(), resaved, "deterministic clean-v11 resave");
}

/// The one-time retroactive consumption is VERSION-gated, not
/// presence-gated: `consumed` is meaningful only in files declaring a
/// format older than 11. A file that declares v11+ AND carries a
/// `consumed` field is malformed for its own version — hand-edited or
/// produced by a broken writer — and is rejected typed, never silently
/// "repaired" by deleting sketch geometry no standing solid claims.
#[test]
fn consumed_field_smuggled_into_a_v11_file_is_rejected() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    {
        let sk = doc.sketch_mut(s).unwrap();
        for (a, b) in [
            (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)),
            (Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 1.0, 0.0)),
            (Point3::new(1.0, 1.0, 0.0), Point3::new(0.0, 1.0, 0.0)),
            (Point3::new(0.0, 1.0, 0.0), Point3::new(0.0, 0.0, 0.0)),
        ] {
            sk.add_segment(a, b).expect("segment");
        }
    }
    let bytes = doc.save();

    // Add a resolvable consumed pair but LEAVE format_version at 11.
    let smuggled = patch_manifest(&bytes, |m| {
        m["consumed"] = serde_json::json!([[0, 0]]);
    });
    assert!(
        matches!(
            Document::load(&smuggled),
            Err(kernel::LoadError::MalformedManifest { .. })
        ),
        "a v11 file carrying consumed data is malformed, not repaired"
    );
}

/// `sketches[].owner` (`SketchOwner`, component-edit-parity.md phase K1,
/// manifest v13+) is likewise VERSION-gated, not presence-gated, mirroring
/// the `consumed` precedent just above: a v12-declared manifest carrying a
/// smuggled `owner` field — even one resolving to a real component — must be
/// rejected typed, never silently honored (a pre-v13 writer could never have
/// produced it).
#[test]
fn sketch_owner_smuggled_into_a_v12_file_is_rejected() {
    let mut doc = Document::new();
    let base = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.make_component(&[NodeId::Object(base)])
        .expect("make_component");
    let s = doc.add_sketch(ground());
    {
        let sk = doc.sketch_mut(s).unwrap();
        for (a, b) in [
            (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)),
            (Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 1.0, 0.0)),
            (Point3::new(1.0, 1.0, 0.0), Point3::new(0.0, 1.0, 0.0)),
            (Point3::new(0.0, 1.0, 0.0), Point3::new(0.0, 0.0, 0.0)),
        ] {
            sk.add_segment(a, b).expect("segment");
        }
    }
    let bytes = doc.save();

    // A resolvable owner (component dense id 0 exists) but rolled back to a
    // pre-K1 declared version.
    let smuggled = patch_manifest(&bytes, |m| {
        m["format_version"] = serde_json::json!(12);
        strip_sids(m);
        m["sketches"][0]["owner"] = serde_json::json!(0);
    });
    assert!(
        matches!(
            Document::load(&smuggled),
            Err(kernel::LoadError::MalformedManifest { .. })
        ),
        "a v12 file carrying a sketch owner is malformed, not honored"
    );
}

/// A pre-v11 `consumed` pair that does not resolve — a dense sketch or
/// region index out of range — is a dangling reference and fails typed,
/// exactly like every other dangling id (never silently repaired, never a
/// partial load).
#[test]
fn older_files_dangling_consumed_pairs_are_rejected() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    {
        let sk = doc.sketch_mut(s).unwrap();
        for (a, b) in [
            (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)),
            (Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 1.0, 0.0)),
            (Point3::new(1.0, 1.0, 0.0), Point3::new(0.0, 1.0, 0.0)),
            (Point3::new(0.0, 1.0, 0.0), Point3::new(0.0, 0.0, 0.0)),
        ] {
            sk.add_segment(a, b).expect("segment");
        }
    }
    let bytes = doc.save();

    let bad_region = patch_manifest(&bytes, |m| {
        m["format_version"] = serde_json::json!(10);
        strip_sids(m);
        m["consumed"] = serde_json::json!([[0, 5]]);
    });
    assert!(
        matches!(
            Document::load(&bad_region),
            Err(kernel::LoadError::DanglingReference { .. })
        ),
        "out-of-range region index fails typed"
    );

    let bad_sketch = patch_manifest(&bytes, |m| {
        m["format_version"] = serde_json::json!(10);
        strip_sids(m);
        m["consumed"] = serde_json::json!([[7, 0]]);
    });
    assert!(
        matches!(
            Document::load(&bad_sketch),
            Err(kernel::LoadError::DanglingReference { .. })
        ),
        "out-of-range sketch index fails typed"
    );
}

// ─────────────────────────────────────────── guides round-trip (v4) ─────

/// A document with one construction line and one construction point survives
/// `save`→`load` intact (manifest v4).
#[test]
fn guides_round_trip_through_save_load() {
    let mut doc = Document::new();
    // Non-unit input direction to also exercise normalize-on-store across the
    // save/load boundary (the in-memory normalization is covered separately
    // in document_specs.rs; here we only care that the *stored* unit vector
    // round-trips byte-for-byte through the manifest).
    let line_origin = Point3::new(1.0, 2.0, 3.0);
    let line_dir = Vec3::new(1.0, 0.0, 0.0);
    doc.add_guide_line(line_origin, line_dir).unwrap();
    let point_pos = Point3::new(-4.0, 5.5, 6.25);
    doc.add_guide_point(point_pos).unwrap();

    let bytes = doc.save();
    let loaded = Document::load(&bytes).expect("load");

    let ids = loaded.guide_ids();
    assert_eq!(ids.len(), 2, "both guides round-trip");

    let mut saw_line = false;
    let mut saw_point = false;
    for id in ids {
        match loaded.guide(id).unwrap() {
            Guide::Line {
                origin, direction, ..
            } => {
                saw_line = true;
                assert!(origin.approx_eq(line_origin, 1e-9));
                assert!(direction.approx_eq(line_dir, 1e-9));
                assert!(
                    (direction.length() - 1.0).abs() < 1e-9,
                    "stored direction is unit length"
                );
            }
            Guide::Point { position } => {
                saw_point = true;
                assert!(position.approx_eq(point_pos, 1e-9));
            }
        }
    }
    assert!(saw_line && saw_point, "both guide kinds round-trip");
}

/// `save` is byte-deterministic with guides present (same as the existing
/// `save_is_byte_deterministic` coverage, but exercising the guides array).
#[test]
fn guides_save_is_byte_deterministic() {
    let mut doc = Document::new();
    doc.add_guide_line(Point3::ORIGIN, Vec3::new(0.0, 1.0, 0.0))
        .unwrap();
    doc.add_guide_point(Point3::new(1.0, 1.0, 1.0)).unwrap();

    let bytes_a = doc.save();
    let bytes_b = doc.save();
    assert_eq!(bytes_a, bytes_b, "save() is deterministic with guides");
}

/// A manifest entry for a `"line"` guide with no `dir` field is a typed load
/// error, never a panic and never silently repaired (DEVELOPMENT.md rule 4).
#[test]
fn load_rejects_line_guide_missing_direction() {
    use std::io::{Cursor, Read as _, Write as _};

    let mut doc = Document::new();
    doc.add_guide_line(Point3::ORIGIN, Vec3::new(1.0, 0.0, 0.0))
        .unwrap();
    let bytes = doc.save();

    let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let mut manifest_bytes = Vec::new();
    zip.by_name("manifest.json")
        .unwrap()
        .read_to_end(&mut manifest_bytes)
        .unwrap();

    let mut manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).unwrap();
    let guides = manifest["guides"]
        .as_array_mut()
        .expect("guides array present");
    assert_eq!(guides.len(), 1);
    guides[0].as_object_mut().unwrap().remove("dir");
    let patched_manifest = serde_json::to_vec_pretty(&manifest).unwrap();

    let out_cursor = Cursor::new(Vec::<u8>::new());
    let mut new_zip = zip::ZipWriter::new(out_cursor);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default());
    new_zip.start_file("manifest.json", opts).unwrap();
    new_zip.write_all(&patched_manifest).unwrap();
    let bytes2 = bytes.clone();
    let mut zip2 = zip::ZipArchive::new(Cursor::new(&bytes2)).unwrap();
    for i in 0..zip2.len() {
        let mut entry = zip2.by_index(i).unwrap();
        if entry.name().unwrap() == "manifest.json" {
            continue;
        }
        let name = entry.name().unwrap().to_string();
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).unwrap();
        let opts2 = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default());
        new_zip.start_file(&name, opts2).unwrap();
        new_zip.write_all(&buf).unwrap();
    }
    let patched_bytes = new_zip.finish().unwrap().into_inner();

    // Must be a typed load error, never a panic.
    let result = Document::load(&patched_bytes);
    assert!(
        result.is_err(),
        "a line guide missing `dir` must be rejected, not silently repaired"
    );
}

/// A non-axis-aligned guide direction must round-trip *bit-exactly*, not just
/// within tolerance. `add_guide_line` normalizes exactly once at creation and
/// `decode_guide` must take that stored direction verbatim on load — a
/// redundant renormalize (the bug this test guards) flips low mantissa bits,
/// which breaks the exact `state_hash` save/load round trip the format
/// promises. Mirrors the sketch-plane decode fix for
/// `Plane::from_unit_normal_offset`.
#[test]
fn guide_line_direction_round_trips_bit_exactly_for_non_axis_aligned_directions() {
    let mut doc = Document::new();
    let origin = Point3::new(1.0, 2.0, 3.0);
    // (3, 4, 5) normalized does not land on a bit-exact unit vector: a second
    // (redundant) normalize of the already-normalized result measurably moves
    // the last mantissa bit of at least one component, reproducing the
    // reviewers' repro exactly.
    doc.add_guide_line(origin, Vec3::new(3.0, 4.0, 5.0))
        .unwrap();
    let stored_direction = match doc.guide(doc.guide_ids()[0]).unwrap() {
        Guide::Line { direction, .. } => *direction,
        Guide::Point { .. } => unreachable!("just created a line guide"),
    };

    let before_hash = doc.state_hash();
    let bytes = doc.save();
    let loaded = Document::load(&bytes).expect("load");

    let loaded_direction = match loaded.guide(loaded.guide_ids()[0]).unwrap() {
        Guide::Line { direction, .. } => *direction,
        Guide::Point { .. } => unreachable!("just created a line guide"),
    };

    assert_eq!(
        stored_direction.x.to_bits(),
        loaded_direction.x.to_bits(),
        "x component must round-trip bit-exactly"
    );
    assert_eq!(
        stored_direction.y.to_bits(),
        loaded_direction.y.to_bits(),
        "y component must round-trip bit-exactly"
    );
    assert_eq!(
        stored_direction.z.to_bits(),
        loaded_direction.z.to_bits(),
        "z component must round-trip bit-exactly"
    );

    assert_eq!(
        before_hash,
        loaded.state_hash(),
        "state_hash must be preserved across the save/load round trip"
    );
}

/// An annotation plane whose stored normal is not unit length (a file from
/// another writer) is renormalized on load, as every reader has always
/// done; only a normal with no direction (zero) is refused.
#[test]
fn annotation_plane_with_a_non_unit_normal_is_renormalized_and_a_zero_one_refused() {
    let mut doc = Document::new();
    let a = Anchor {
        node: None,
        point: Point3::new(0.0, 0.0, 0.0),
    };
    let b = Anchor {
        node: None,
        point: Point3::new(1.0, 0.0, 0.0),
    };
    let plane = Plane::from_point_normal(a.point, Vec3::new(0.0, 0.0, 1.0)).unwrap();
    doc.add_linear_dimension(a, b, Vec3::new(0.0, 1.0, 0.0), plane, None)
        .unwrap();
    let bytes = doc.save();

    let with_plane = |p: [f64; 4]| {
        patch_manifest(&bytes, |m| {
            m["annotations"][0]["plane"] = serde_json::json!(p);
        })
    };
    let loaded = Document::load(&with_plane([0.0, 0.0, 2.0, 4.0])).expect("renormalized");
    let Annotation::LinearDimension { plane, .. } = loaded.annotations()[0].1 else {
        unreachable!()
    };
    assert_eq!(plane.normal(), Vec3::new(0.0, 0.0, 1.0));
    assert_eq!(plane.offset(), 2.0);
    assert!(Document::load(&with_plane([0.0, 0.0, 0.0, 1.0])).is_err());
}

/// A manifest entry for a `"line"` guide whose `dir` is not unit length is a
/// typed load error, never a silent renormalize-and-repair (DEVELOPMENT.md
/// rule 4) and never a panic.
#[test]
fn load_rejects_line_guide_with_non_unit_direction() {
    use std::io::{Cursor, Read as _, Write as _};

    let mut doc = Document::new();
    doc.add_guide_line(Point3::ORIGIN, Vec3::new(1.0, 0.0, 0.0))
        .unwrap();
    let bytes = doc.save();

    let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let mut manifest_bytes = Vec::new();
    zip.by_name("manifest.json")
        .unwrap()
        .read_to_end(&mut manifest_bytes)
        .unwrap();

    let mut manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).unwrap();
    let guides = manifest["guides"]
        .as_array_mut()
        .expect("guides array present");
    assert_eq!(guides.len(), 1);
    guides[0]["dir"] = serde_json::json!([2.0, 0.0, 0.0]);
    let patched_manifest = serde_json::to_vec_pretty(&manifest).unwrap();

    let out_cursor = Cursor::new(Vec::<u8>::new());
    let mut new_zip = zip::ZipWriter::new(out_cursor);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default());
    new_zip.start_file("manifest.json", opts).unwrap();
    new_zip.write_all(&patched_manifest).unwrap();
    let bytes2 = bytes.clone();
    let mut zip2 = zip::ZipArchive::new(Cursor::new(&bytes2)).unwrap();
    for i in 0..zip2.len() {
        let mut entry = zip2.by_index(i).unwrap();
        if entry.name().unwrap() == "manifest.json" {
            continue;
        }
        let name = entry.name().unwrap().to_string();
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).unwrap();
        let opts2 = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default());
        new_zip.start_file(&name, opts2).unwrap();
        new_zip.write_all(&buf).unwrap();
    }
    let patched_bytes = new_zip.finish().unwrap().into_inner();

    // Must be a typed load error, never a panic, never silently renormalized.
    let result = Document::load(&patched_bytes);
    assert!(
        result.is_err(),
        "a non-unit-length line guide direction must be rejected, not silently repaired"
    );
}

/// A pre-v4 manifest (no `guides` key at all) still loads, with zero guides —
/// back-compat, mirroring `v2_manifest_loads_with_empty_tags`.
#[test]
fn pre_v4_manifest_loads_with_no_guides() {
    use std::io::{Cursor, Read as _, Write as _};

    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let _ = obj;
    let bytes = doc.save();

    let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let mut manifest_bytes = Vec::new();
    zip.by_name("manifest.json")
        .unwrap()
        .read_to_end(&mut manifest_bytes)
        .unwrap();

    let mut manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).unwrap();
    manifest["format_version"] = serde_json::json!(3);
    strip_sids(&mut manifest);
    // This doc has no guides, so `skip_serializing_if = "Vec::is_empty"` already
    // omitted the key — exactly the pre-v4 shape we want to test. Assert that
    // omission here (rather than removing the key ourselves) so the test fails
    // loudly if that serde attribute is ever dropped.
    assert!(
        manifest.as_object().unwrap().get("guides").is_none(),
        "an empty guides Vec should be omitted from the manifest entirely"
    );
    let patched_manifest = serde_json::to_vec_pretty(&manifest).unwrap();

    let out_cursor = Cursor::new(Vec::<u8>::new());
    let mut new_zip = zip::ZipWriter::new(out_cursor);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default());
    new_zip.start_file("manifest.json", opts).unwrap();
    new_zip.write_all(&patched_manifest).unwrap();
    let bytes2 = bytes.clone();
    let mut zip2 = zip::ZipArchive::new(Cursor::new(&bytes2)).unwrap();
    for i in 0..zip2.len() {
        let mut entry = zip2.by_index(i).unwrap();
        if entry.name().unwrap() == "manifest.json" {
            continue;
        }
        let name = entry.name().unwrap().to_string();
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).unwrap();
        let opts2 = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default());
        new_zip.start_file(&name, opts2).unwrap();
        new_zip.write_all(&buf).unwrap();
    }
    let patched_bytes = new_zip.finish().unwrap().into_inner();

    let loaded =
        Document::load(&patched_bytes).expect("pre-v4 manifest (no guides key) should load");
    assert!(
        loaded.guide_ids().is_empty(),
        "guides default to empty when the manifest predates v4"
    );
}

// ────────────────────────────────────── annotations round-trip (v13) ─────

fn point_anchor(node: Option<NodeId>, p: Point3) -> Anchor {
    Anchor { node, point: p }
}

/// A document with all three annotation kinds — one anchored to a live
/// object, one free-floating, one detached — survives `save`→`load` intact
/// (manifest v13).
#[test]
fn annotations_round_trip_through_save_load() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);

    let dim_a = Point3::new(0.0, 0.0, 0.0);
    let dim_b = Point3::new(1.0, 0.0, 0.0);
    let dim_offset = Vec3::new(0.0, -0.5, 0.0);
    let dim = doc
        .add_linear_dimension(
            point_anchor(Some(NodeId::Object(obj)), dim_a),
            point_anchor(Some(NodeId::Object(obj)), dim_b),
            dim_offset,
            ground(),
            Some("custom".to_string()),
        )
        .expect("add linear dimension");

    let curve = CapturedCurve {
        center: Point3::new(0.5, 0.5, 0.0),
        radius: 0.5,
        plane: ground(),
    };
    let radial = doc
        .add_radial_dimension(
            point_anchor(Some(NodeId::Object(obj)), Point3::new(1.0, 0.5, 0.0)),
            RadialKind::Diameter,
            curve,
            Vec3::new(1.0, 0.0, 0.0),
            None,
        )
        .expect("add radial dimension");

    let leader_point = Point3::new(3.0, 3.0, 3.0);
    let leader = doc
        .add_leader_text(
            point_anchor(None, leader_point),
            Vec3::new(0.1, 0.2, 0.0),
            "free leader".to_string(),
        )
        .expect("add leader text");

    // A detached annotation: its anchor names a node that is about to be
    // deleted, so it round-trips as `node: None` (the node genuinely does
    // not exist in the saved file — see `encode_document`'s
    // `anchor_node_to_dto`) while the point and `detached` flag survive.
    let detached_obj = extrude_box(&mut doc, 5.0, 5.0, 6.0, 6.0, 0.0, 1.0);
    let stale_point = Point3::new(5.0, 5.0, 0.0);
    let detached = doc
        .add_leader_text(
            point_anchor(Some(NodeId::Object(detached_obj)), stale_point),
            Vec3::ZERO,
            "stale".to_string(),
        )
        .expect("add leader text");
    doc.delete_node(NodeId::Object(detached_obj)).unwrap();
    assert_eq!(doc.annotation_detached(detached), Some(true));

    let bytes = doc.save();
    let loaded = Document::load(&bytes).expect("load");

    assert_eq!(
        loaded.annotation_ids().len(),
        4,
        "all four annotations round-trip"
    );

    match loaded.annotation(dim).expect("linear dimension live") {
        Annotation::LinearDimension {
            a,
            b,
            offset,
            text_override,
            ..
        } => {
            assert!(a.point.approx_eq(dim_a, 1e-9));
            assert!(b.point.approx_eq(dim_b, 1e-9));
            assert!(offset.approx_eq(dim_offset, 1e-9));
            assert_eq!(text_override.as_deref(), Some("custom"));
            assert!(
                matches!(a.node, Some(NodeId::Object(_))),
                "the live anchor's node reference survives"
            );
        }
        other => panic!("expected LinearDimension, got {other:?}"),
    }
    assert_eq!(loaded.annotation_detached(dim), Some(false));

    match loaded.annotation(radial).expect("radial dimension live") {
        Annotation::RadialDimension { kind, curve, .. } => {
            assert_eq!(*kind, RadialKind::Diameter);
            assert!((curve.radius - 0.5).abs() < 1e-9);
            assert!(curve.center.approx_eq(Point3::new(0.5, 0.5, 0.0), 1e-9));
        }
        other => panic!("expected RadialDimension, got {other:?}"),
    }

    match loaded.annotation(leader).expect("leader text live") {
        Annotation::LeaderText { anchor, text, .. } => {
            assert_eq!(text, "free leader");
            assert_eq!(anchor.node, None, "a free-floating anchor stays free");
            assert!(anchor.point.approx_eq(leader_point, 1e-9));
        }
        other => panic!("expected LeaderText, got {other:?}"),
    }

    match loaded
        .annotation(detached)
        .expect("detached annotation persists, not deleted")
    {
        Annotation::LeaderText { anchor, .. } => {
            assert_eq!(
                anchor.node, None,
                "the deleted node doesn't exist in the file, so the anchor degrades to free"
            );
            assert!(
                anchor.point.approx_eq(stale_point, 1e-9),
                "the last-known point survives"
            );
        }
        other => panic!("expected LeaderText, got {other:?}"),
    }
    assert_eq!(
        loaded.annotation_detached(detached),
        Some(true),
        "the detached flag round-trips — it does not silently clear on load"
    );
}

/// `save` is byte-deterministic with annotations present.
#[test]
fn annotations_save_is_byte_deterministic() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.add_linear_dimension(
        point_anchor(Some(NodeId::Object(obj)), Point3::new(0.0, 0.0, 0.0)),
        point_anchor(Some(NodeId::Object(obj)), Point3::new(1.0, 0.0, 0.0)),
        Vec3::new(0.0, -0.5, 0.0),
        ground(),
        None,
    )
    .unwrap();

    let bytes_a = doc.save();
    let bytes_b = doc.save();
    assert_eq!(bytes_a, bytes_b, "save() is deterministic with annotations");
}

/// A manifest annotation entry with an unknown `kind` is a typed load error
/// (the §4.2 unknown-kind refusal posture, applied to annotations), never a
/// panic and never silently repaired.
#[test]
fn load_rejects_annotation_with_unknown_kind() {
    use std::io::{Cursor, Read as _, Write as _};

    let mut doc = Document::new();
    doc.add_leader_text(
        point_anchor(None, Point3::ORIGIN),
        Vec3::ZERO,
        "x".to_string(),
    )
    .unwrap();
    let bytes = doc.save();

    let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let mut manifest_bytes = Vec::new();
    zip.by_name("manifest.json")
        .unwrap()
        .read_to_end(&mut manifest_bytes)
        .unwrap();

    let mut manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).unwrap();
    let annotations = manifest["annotations"]
        .as_array_mut()
        .expect("annotations array present");
    assert_eq!(annotations.len(), 1);
    annotations[0]["kind"] = serde_json::json!("not-a-real-kind");
    let patched_manifest = serde_json::to_vec_pretty(&manifest).unwrap();

    let out_cursor = Cursor::new(Vec::<u8>::new());
    let mut new_zip = zip::ZipWriter::new(out_cursor);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default());
    new_zip.start_file("manifest.json", opts).unwrap();
    new_zip.write_all(&patched_manifest).unwrap();
    let mut zip2 = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    for i in 0..zip2.len() {
        let mut entry = zip2.by_index(i).unwrap();
        if entry.name().unwrap() == "manifest.json" {
            continue;
        }
        let name = entry.name().unwrap().to_string();
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).unwrap();
        let opts2 = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default());
        new_zip.start_file(&name, opts2).unwrap();
        new_zip.write_all(&buf).unwrap();
    }
    let patched_bytes = new_zip.finish().unwrap().into_inner();

    let err = Document::load(&patched_bytes).expect_err("unknown annotation kind must be rejected");
    assert!(
        matches!(err, kernel::LoadError::MalformedManifest { .. }),
        "expected MalformedManifest, got {err:?}"
    );
}

/// A pre-v13 manifest (no `annotations` key at all) still loads, with zero
/// annotations — back-compat, mirroring `pre_v4_manifest_loads_with_no_guides`.
#[test]
fn pre_v13_manifest_loads_with_no_annotations() {
    let mut doc = Document::new();
    let obj = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let _ = obj;
    let bytes = doc.save();

    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
    let mut manifest_bytes = Vec::new();
    std::io::Read::read_to_end(
        &mut zip.by_name("manifest.json").unwrap(),
        &mut manifest_bytes,
    )
    .unwrap();
    let manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).unwrap();
    assert!(
        manifest.as_object().unwrap().get("annotations").is_none(),
        "an empty annotations Vec should be omitted from the manifest entirely"
    );

    // This doc has no annotations at all, so the manifest as saved already IS
    // the pre-v13 shape (no `annotations` key) — load it back directly.
    let loaded = Document::load(&bytes).expect("loads with no annotations key");
    assert!(loaded.annotation_ids().is_empty());
}

// ------------------------------------------------------------ state_hash
//
// `Document::state_hash` is the canonical deterministic oracle (docs/dev/DEVELOPMENT.md):
// a digest of the canonical `save` bytes. These pin the contract everything
// downstream (replay, log stamps, the guard) relies on.

#[test]
fn state_hash_is_stable_within_a_process() {
    let mut doc = Document::new();
    extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    extrude_box(&mut doc, 3.0, 3.0, 4.0, 4.0, 0.0, 2.0);
    assert_eq!(
        doc.state_hash(),
        doc.state_hash(),
        "state_hash must be deterministic for an unchanged document"
    );
}

#[test]
fn state_hash_distinguishes_distinct_states() {
    let empty = Document::new().state_hash();

    let mut doc = Document::new();
    extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let one = doc.state_hash();
    assert_ne!(empty, one, "adding a box must change the state_hash");

    extrude_box(&mut doc, 3.0, 3.0, 4.0, 4.0, 0.0, 2.0);
    let two = doc.state_hash();
    assert_ne!(one, two, "adding a second box must change the state_hash");
}

#[test]
fn a_hew_cut_short_loads_as_incomplete_and_other_bytes_as_not_a_container() {
    let mut doc = Document::new();
    extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let bytes = doc.save();
    for keep in [bytes.len() / 10, bytes.len() / 2, bytes.len() - 1] {
        assert_eq!(
            Document::load(&bytes[..keep]).err(),
            Some(kernel::LoadError::Incomplete),
            "cut to {keep} of {} bytes",
            bytes.len()
        );
    }
    assert_eq!(
        Document::load(b"not a zip at all").err(),
        Some(kernel::LoadError::NotAContainer)
    );
}

#[test]
fn save_names_the_writing_release() {
    use std::io::{Cursor, Read as _};

    let bytes = Document::new().save();
    let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let mut manifest_bytes = Vec::new();
    zip.by_name("manifest.json")
        .unwrap()
        .read_to_end(&mut manifest_bytes)
        .unwrap();
    let manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).unwrap();
    assert_eq!(manifest["app_version"], env!("CARGO_PKG_VERSION"));
}

#[test]
fn state_hash_does_not_follow_the_release_version() {
    // Pinned from before the manifest named its release: the hashes frozen
    // into replay fixtures and bug-report recordings must stay valid across
    // version bumps (the hashed bytes carry `HASHED_FORMAT_VERSION`, not the
    // writer's own version).
    assert_eq!(Document::new().state_hash(), 219_183_841_381_781_821);
}

#[test]
fn state_hash_survives_save_load_round_trip() {
    // The oracle is replay-stable: deserializing canonical bytes and re-hashing
    // reproduces the original hash (dense-id remap is itself deterministic), so a
    // golden hash frozen against a recorded session stays valid after reload.
    let mut doc = Document::new();
    extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    extrude_box(&mut doc, 5.0, 5.0, 7.0, 6.0, 0.0, 3.0);
    let before = doc.state_hash();

    let loaded = Document::load(&doc.save()).expect("load");
    assert_eq!(
        before,
        loaded.state_hash(),
        "state_hash is preserved across a save/load round-trip"
    );
}

#[test]
fn state_hash_is_undo_redo_identity() {
    // `state_hash` tracks live, visible state, and undo/redo is an identity on
    // that state (document_specs::undo_redo_is_identity_on_visible_state), so a
    // round trip through the undo log must return to the exact same hash — the
    // property that lets a recorded session replay to a golden hash.
    let mut doc = Document::new();
    extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    extrude_box(&mut doc, 5.0, 5.0, 7.0, 6.0, 0.0, 3.0);
    let full = doc.state_hash();

    doc.undo().expect("undo the second box");
    assert_ne!(full, doc.state_hash(), "undo changes the visible state");

    doc.redo().expect("redo the second box");
    assert_eq!(
        full,
        doc.state_hash(),
        "undo+redo restores the exact state_hash"
    );
}

/// Analytic curve geometry (manifest v10) round-trips exactly: a chain
/// opened with `begin_curve_with` comes back carrying its circle, an
/// identity-only chain comes back with none, and the re-save is
/// byte-stable.
#[test]
fn curve_geometry_round_trips_through_save_load() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    {
        let sk = doc.sketch_mut(s).unwrap();
        sk.begin_curve_with(kernel::CurveGeom {
            center: Point3::new(1.0, 2.0, 0.0),
            radius: 0.75,
        })
        .unwrap();
        sk.add_segment(Point3::new(1.75, 2.0, 0.0), Point3::new(1.0, 2.75, 0.0))
            .unwrap();
        sk.add_segment(Point3::new(1.0, 2.75, 0.0), Point3::new(0.25, 2.0, 0.0))
            .unwrap();
        sk.end_curve();
        // Identity-only chain alongside (pre-capture behavior).
        sk.begin_curve();
        sk.add_segment(Point3::new(5.0, 0.0, 0.0), Point3::new(6.0, 0.5, 0.0))
            .unwrap();
        sk.end_curve();
    }

    let bytes = doc.save();
    let doc2 = Document::load(&bytes).expect("round-trip");
    let s2 = doc2.sketch_ids()[0];
    let sk2 = doc2.sketch(s2).expect("live");

    let mut with_geom = 0;
    let mut without_geom = 0;
    let mut seen: std::collections::BTreeSet<kernel::SketchCurveId> =
        std::collections::BTreeSet::new();
    for e in sk2.edges().values() {
        let Some(cid) = e.curve else { continue };
        if !seen.insert(cid) {
            continue;
        }
        match sk2.curve_geom(cid) {
            Some(g) => {
                assert!(g.center.approx_eq(Point3::new(1.0, 2.0, 0.0), 1e-12));
                assert_eq!(g.radius, 0.75, "radius is exact through the manifest");
                with_geom += 1;
            }
            None => without_geom += 1,
        }
    }
    assert_eq!((with_geom, without_geom), (1, 1));

    assert_eq!(doc2.save(), bytes, "deterministic re-save");
}

/// The manifest of a saved document, parsed.
fn manifest_json(bytes: &[u8]) -> serde_json::Value {
    use std::io::Read as _;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut raw = Vec::new();
    zip.by_name("manifest.json")
        .unwrap()
        .read_to_end(&mut raw)
        .unwrap();
    serde_json::from_slice(&raw).unwrap()
}

/// A document holding one circle chain and one polygon chain, for the
/// `sketches[].curves[].kind` tests (manifest v12).
fn circle_and_polygon_doc() -> Document {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    let sk = doc.sketch_mut(s).unwrap();

    // A circle chain (two facets is enough — the record, not the density, is
    // what is being serialized).
    sk.begin_curve_with(kernel::CurveGeom {
        center: Point3::new(1.0, 2.0, 0.0),
        radius: 0.75,
    })
    .unwrap();
    sk.add_segment(Point3::new(1.75, 2.0, 0.0), Point3::new(1.0, 2.75, 0.0))
        .unwrap();
    sk.end_curve();

    // A polygon chain: an equilateral triangle about (10, 0) with
    // circumradius 1.
    sk.begin_curve_with_kind(
        kernel::CurveGeom {
            center: Point3::new(10.0, 0.0, 0.0),
            radius: 1.0,
        },
        kernel::SketchCurveKind::Polygon,
    )
    .unwrap();
    let corner = |k: i32| {
        let a = std::f64::consts::TAU * (k as f64) / 3.0;
        Point3::new(10.0 + trig::cos(a), trig::sin(a), 0.0)
    };
    for k in 0..3 {
        sk.add_segment(corner(k), corner(k + 1)).unwrap();
    }
    sk.end_curve();
    doc
}

/// The kind discriminant round-trips, and only a polygon writes a token:
/// a circle's record is byte-identical to what v10/v11 wrote, which is what
/// makes the absent-means-circle default honest rather than convenient.
#[test]
fn curve_kind_round_trips_and_only_polygons_write_a_token() {
    let doc = circle_and_polygon_doc();
    let bytes = doc.save();

    let manifest = manifest_json(&bytes);
    let text = serde_json::to_string(&manifest).unwrap();
    assert_eq!(
        text.matches("\"kind\":\"polygon\"").count(),
        1,
        "exactly the one polygon chain writes a kind token"
    );
    assert!(
        !text.contains("\"kind\":\"circle\""),
        "a circle writes no token at all, so its record stays v11-shaped"
    );

    let loaded = Document::load(&bytes).expect("round-trip");
    let sk = loaded.sketch(loaded.sketch_ids()[0]).unwrap();

    let mut circles = 0;
    let mut polygons = 0;
    let mut seen: std::collections::BTreeSet<kernel::SketchCurveId> =
        std::collections::BTreeSet::new();
    for e in sk.edges().values() {
        let Some(cid) = e.curve else { continue };
        if !seen.insert(cid) {
            continue;
        }
        match sk
            .curve_analytic(cid)
            .expect("both chains carry geometry")
            .kind
        {
            kernel::SketchCurveKind::Circle => {
                circles += 1;
                assert!(sk.curve_geom(cid).is_some(), "a circle answers curve_geom");
            }
            kernel::SketchCurveKind::Polygon => {
                polygons += 1;
                assert!(
                    sk.curve_geom(cid).is_none(),
                    "a polygon must NOT answer the circle-only accessor"
                );
            }
        }
    }
    assert_eq!((circles, polygons), (1, 1));

    // The polygon's center survives, exactly, and it is the only one
    // published as a polygon center (the circle's rides its rim instead).
    let centers = sk.polygon_centers();
    assert_eq!(centers.len(), 1);
    assert!(centers[0].1.approx_eq(Point3::new(10.0, 0.0, 0.0), 1e-12));
    assert_eq!(sk.curve_rims().len(), 1, "and the circle still has its rim");

    assert_eq!(loaded.save(), bytes, "deterministic re-save");
}

/// A v11 manifest — no `kind` anywhere — loads with every chain a circle.
/// This is the back-compatibility claim of the v12 bump, stated as a test
/// rather than as a comment.
#[test]
fn manifest_without_curve_kind_loads_every_chain_as_a_circle() {
    let bytes = circle_and_polygon_doc().save();
    let downgraded = with_patched_manifest(&bytes, |m| {
        m["format_version"] = serde_json::json!(11);
        strip_sids(m);
        for sk in m["sketches"].as_array_mut().unwrap() {
            for c in sk["curves"].as_array_mut().unwrap() {
                c.as_object_mut().unwrap().remove("kind");
            }
        }
    });

    let loaded = Document::load(&downgraded).expect("a v11-shaped manifest still loads");
    let sk = loaded.sketch(loaded.sketch_ids()[0]).unwrap();
    assert!(
        sk.polygon_centers().is_empty(),
        "no chain claims to be a polygon"
    );
    assert_eq!(
        sk.curve_rims().len(),
        2,
        "both chains read back as circles, so both have rims"
    );
}

/// An unrecognized `kind` is a malformed manifest, not a silent fall back to
/// circle: guessing would hand a shape quadrants, tangents and a swept
/// cylinder it has no claim to (rule 4).
#[test]
fn unknown_curve_kind_is_rejected() {
    let bytes = circle_and_polygon_doc().save();
    let tampered = with_patched_manifest(&bytes, |m| {
        for sk in m["sketches"].as_array_mut().unwrap() {
            for c in sk["curves"].as_array_mut().unwrap() {
                c["kind"] = serde_json::json!("ellipse");
            }
        }
    });
    assert!(
        Document::load(&tampered).is_err(),
        "an unknown curve kind must refuse the load"
    );
}

/// A saved two-chain document for the curve tamper tests below: chain 0 has
/// analytic geometry, chain 1 is identity-only. One edge each.
fn saved_two_chain_doc() -> Vec<u8> {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    {
        let sk = doc.sketch_mut(s).unwrap();
        sk.begin_curve_with(kernel::CurveGeom {
            center: Point3::new(0.0, 0.0, 0.0),
            radius: 1.0,
        })
        .unwrap();
        sk.add_segment(Point3::new(1.0, 0.0, 0.0), Point3::new(0.0, 1.0, 0.0))
            .unwrap();
        sk.end_curve();
        sk.begin_curve();
        sk.add_segment(Point3::new(5.0, 0.0, 0.0), Point3::new(6.0, 0.0, 0.0))
            .unwrap();
        sk.end_curve();
    }
    doc.save()
}

/// Re-packs `bytes` with its manifest JSON transformed by `patch`.
fn with_patched_manifest(bytes: &[u8], patch: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    use std::io::{Cursor, Read as _, Write as _};
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut manifest_bytes = Vec::new();
    zip.by_name("manifest.json")
        .unwrap()
        .read_to_end(&mut manifest_bytes)
        .unwrap();
    let mut manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).unwrap();
    patch(&mut manifest);
    let patched_manifest = serde_json::to_vec_pretty(&manifest).unwrap();

    let out_cursor = Cursor::new(Vec::<u8>::new());
    let mut new_zip = zip::ZipWriter::new(out_cursor);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default());
    new_zip.start_file("manifest.json", opts).unwrap();
    new_zip.write_all(&patched_manifest).unwrap();
    let mut zip2 = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    for i in 0..zip2.len() {
        let mut entry = zip2.by_index(i).unwrap();
        if entry.name().unwrap() == "manifest.json" {
            continue;
        }
        let name = entry.name().unwrap().to_string();
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).unwrap();
        let opts2 = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default());
        new_zip.start_file(&name, opts2).unwrap();
        new_zip.write_all(&buf).unwrap();
    }
    new_zip.finish().unwrap().into_inner()
}

/// A v10 manifest whose curve entry carries a non-positive radius is a
/// malformed file: rejected with a typed error, never defaulted or dropped.
#[test]
fn degenerate_curve_radius_in_manifest_is_rejected() {
    let bytes = saved_two_chain_doc();
    let patched = with_patched_manifest(&bytes, |m| {
        m["sketches"][0]["curves"][0]["radius"] = serde_json::json!(0.0);
    });
    assert!(
        Document::load(&patched).is_err(),
        "degenerate curve radius must be a typed load failure"
    );
}

/// A `curves[]` entry whose id no edge references — PAST the referenced
/// range — is a dangling definition: typed load failure, never silently
/// accepted.
#[test]
fn curves_entry_past_referenced_range_is_rejected() {
    let bytes = saved_two_chain_doc();
    let patched = with_patched_manifest(&bytes, |m| {
        m["sketches"][0]["curves"][0]["id"] = serde_json::json!(5);
    });
    assert!(
        Document::load(&patched).is_err(),
        "a curves[] entry no edge references must be a typed load failure"
    );
}

/// The gap case the naive `id < max_referenced` check misses: retag the
/// edges so their curve indices skip an id (0 and 2, no 1). Non-dense first
/// appearance is malformed per the spec — gap-filling a phantom chain would
/// also let a `curves[]` entry at the gap index load silently as a dangling
/// definition.
#[test]
fn non_dense_curve_indices_are_rejected() {
    let bytes = saved_two_chain_doc();
    let patched = with_patched_manifest(&bytes, |m| {
        // Second chain's edge: curve 1 -> 2, leaving index 1 a gap.
        let edges = m["sketches"][0]["edges"].as_array_mut().unwrap();
        for e in edges.iter_mut() {
            if e.get("curve").and_then(|c| c.as_u64()) == Some(1) {
                e["curve"] = serde_json::json!(2);
            }
        }
    });
    assert!(
        Document::load(&patched).is_err(),
        "a curve index skipping ahead of first-appearance density must be          a typed load failure"
    );
}

/// And a `curves[]` definition sitting IN such a gap must never load: the
/// combination the gap-filling loader accepted silently. With density
/// enforced the file already fails on the edge index; this pins the whole
/// tampered shape (gap indices + gap-addressed definition) as a load error.
#[test]
fn curves_entry_in_a_gap_is_rejected() {
    let bytes = saved_two_chain_doc();
    let patched = with_patched_manifest(&bytes, |m| {
        let edges = m["sketches"][0]["edges"].as_array_mut().unwrap();
        for e in edges.iter_mut() {
            if e.get("curve").and_then(|c| c.as_u64()) == Some(1) {
                e["curve"] = serde_json::json!(2);
            }
        }
        // Point the analytic definition at the gap index.
        m["sketches"][0]["curves"][0]["id"] = serde_json::json!(1);
    });
    assert!(
        Document::load(&patched).is_err(),
        "a curves[] definition in an index gap must be a typed load failure"
    );
}

#[test]
fn soft_edges_round_trip_v6() {
    // A smooth-ring sweep's SOFT joints (geometry buffer v6) survive a
    // save/load round trip exactly — same count, all interior — and the
    // canonical bytes are stable across a re-save.
    let mut doc = kernel::Document::new();
    let gs = doc.add_sketch(
        kernel::Plane::from_point_normal(kernel::Point3::ORIGIN, kernel::Vec3::new(0.0, 0.0, 1.0))
            .unwrap(),
    );
    {
        let sk = doc.sketch_mut(gs).expect("sketch live");
        sk.begin_curve_with(kernel::CurveGeom {
            center: kernel::Point3::ORIGIN,
            radius: 2.0,
        })
        .expect("curve begin");
        let n = 24;
        let pt = |i: usize| {
            let a = i as f64 / n as f64 * std::f64::consts::TAU;
            kernel::Point3::new(2.0 * trig::cos(a), 2.0 * trig::sin(a), 0.0)
        };
        for i in 0..n {
            sk.add_segment(pt(i), pt((i + 1) % n)).expect("facet");
        }
        sk.end_curve();
    }
    let path_edges: Vec<kernel::SketchEdgeId> =
        doc.sketch(gs).expect("live").edges().keys().collect();
    let ps = doc.add_sketch(
        kernel::Plane::from_point_normal(
            kernel::Point3::new(0.0, 0.0, 0.0),
            kernel::Vec3::new(0.0, 1.0, 0.0),
        )
        .unwrap(),
    );
    {
        let sk = doc.sketch_mut(ps).expect("sketch live");
        let c = [
            (
                kernel::Point3::new(1.7, 0.0, -0.25),
                kernel::Point3::new(2.3, 0.0, -0.25),
            ),
            (
                kernel::Point3::new(2.3, 0.0, -0.25),
                kernel::Point3::new(2.3, 0.0, 0.25),
            ),
            (
                kernel::Point3::new(2.3, 0.0, 0.25),
                kernel::Point3::new(1.7, 0.0, 0.25),
            ),
            (
                kernel::Point3::new(1.7, 0.0, 0.25),
                kernel::Point3::new(1.7, 0.0, -0.25),
            ),
        ];
        for (a, b) in c {
            sk.add_segment(a, b).expect("profile");
        }
    }
    let region = doc
        .sketch(ps)
        .expect("live")
        .regions()
        .keys()
        .next()
        .expect("one region");
    let (ring, _) = doc
        .follow_me(
            ps,
            region,
            &kernel::FollowMePath::SketchEdges {
                sketch: gs,
                edges: path_edges,
            },
        )
        .expect("smooth ring sweeps");
    let soft_before = doc
        .object(ring)
        .expect("ring live")
        .edges()
        .values()
        .filter(|e| e.soft)
        .count();
    assert!(soft_before >= 24, "ring is soft-jointed, got {soft_before}");

    let bytes = doc.save();
    let loaded = kernel::Document::load(&bytes).expect("load v6");
    let loaded_ring = *loaded
        .visible_object_ids()
        .first()
        .expect("ring survives the trip");
    let soft_after = loaded
        .object(loaded_ring)
        .expect("live")
        .edges()
        .values()
        .filter(|e| e.soft)
        .count();
    assert_eq!(soft_before, soft_after, "soft marks round-trip exactly");
    assert_eq!(loaded.save(), bytes, "canonical bytes stable");
}

// ------------------------------------------------------- movable drawing axes

/// A document whose axes were never moved from identity writes a manifest
/// with NO `axes` key at all — the absent-field-means-identity contract
/// (manifest v13, tool-parity design §4), so a pre-v13-shaped save is
/// byte-for-byte unaffected by this field's existence.
#[test]
fn unmoved_axes_write_no_manifest_key() {
    use std::io::{Cursor, Read as _};

    let mut doc = Document::new();
    let _a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    assert_eq!(doc.axes(), kernel::AxesFrame::IDENTITY);
    let bytes = doc.save();

    let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let mut manifest_bytes = Vec::new();
    zip.by_name("manifest.json")
        .unwrap()
        .read_to_end(&mut manifest_bytes)
        .unwrap();
    let manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).unwrap();
    assert!(
        manifest.get("axes").is_none(),
        "an unmoved document must not write an axes key"
    );
    assert_eq!(
        manifest["format_version"],
        serde_json::json!(kernel::MANIFEST_FORMAT_VERSION)
    );
}

/// Moving the axes round-trips exactly through save/load: origin, x, y, and
/// the derived z all survive, and the reloaded document's canonical bytes
/// match the original (determinism, HEW_FILE_FORMAT.md).
#[test]
fn moved_axes_round_trip_exactly() {
    use std::io::{Cursor, Read as _};

    let mut doc = Document::new();
    let origin = Point3::new(1.5, -2.0, 0.25);
    let x = Vec3::new(0.0, 1.0, 0.0);
    let y = Vec3::new(-1.0, 0.0, 0.0);
    doc.set_axes(origin, x, y).expect("valid frame");
    let bytes = doc.save();

    let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let mut manifest_bytes = Vec::new();
    zip.by_name("manifest.json")
        .unwrap()
        .read_to_end(&mut manifest_bytes)
        .unwrap();
    let manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).unwrap();
    assert!(manifest.get("axes").is_some(), "a moved frame must persist");

    let loaded = Document::load(&bytes).expect("load v13 axes");
    let frame = loaded.axes();
    assert_eq!(frame.origin, origin);
    assert_eq!(frame.x, x);
    assert_eq!(frame.y, y);
    assert!((frame.z() - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-12);
    assert_eq!(loaded.save(), bytes, "canonical bytes stable");
}

/// `axes` is version-gated, not presence-gated, the mirror image of the
/// retired `consumed` field: a file that declares a format OLDER than the
/// field's introduction (v13) but carries an `axes` key is malformed for its
/// own declared version — hand-edited or produced by a broken writer — and
/// is rejected typed, never silently honored.
#[test]
fn axes_field_smuggled_into_an_older_file_is_rejected() {
    let mut doc = Document::new();
    let _a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.set_axes(
        Point3::new(1.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    )
    .expect("valid frame");
    let bytes = doc.save();

    let smuggled = patch_manifest(&bytes, |m| {
        m["format_version"] = serde_json::json!(12);
        strip_sids(m);
    });
    assert!(
        matches!(
            Document::load(&smuggled),
            Err(kernel::LoadError::MalformedManifest { .. })
        ),
        "a v12-declared file carrying axes is malformed, not repaired"
    );
}

/// A present-but-invalid `axes` field (non-orthonormal, hand-edited) is
/// rejected typed rather than silently renormalized or dropped — the same
/// reject-not-repair posture as every other manifest validation.
#[test]
fn non_orthonormal_axes_field_is_rejected() {
    let mut doc = Document::new();
    let _a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    doc.set_axes(
        Point3::new(1.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    )
    .expect("valid frame");
    let bytes = doc.save();

    let corrupted = patch_manifest(&bytes, |m| {
        // Stretch x to length 2 — no longer unit, so no longer orthonormal.
        m["axes"]["x"] = serde_json::json!([2.0, 0.0, 0.0]);
    });
    assert!(
        matches!(
            Document::load(&corrupted),
            Err(kernel::LoadError::MalformedManifest { .. })
        ),
        "a non-orthonormal axes field is malformed, not repaired"
    );
}

#[test]
fn annotation_tags_are_gated_at_v18() {
    use kernel::{Anchor, Annotation, ImportSceneExtra};
    let text = Annotation::LeaderText {
        anchor: Anchor {
            node: None,
            point: kernel::Point3::new(0.0, 0.0, 0.0),
        },
        offset: kernel::Vec3::new(0.0, 0.0, 1.0),
        text: "note".into(),
    };
    let scene = |tags: Vec<Vec<Vec<String>>>| ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: Vec::new(),
        guides: Vec::new(),
        tags: vec![kernel::ImportTag {
            path: vec!["Notes".into()],
            hidden: false,
        }],
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: ImportSceneExtra {
            annotations: vec![text.clone()],
            annotation_tags: tags,
            ..Default::default()
        },
    };
    let version = |bytes: &[u8]| {
        let mut v = 0;
        let _ = patch_manifest(bytes, |m| v = m["format_version"].as_u64().unwrap());
        v
    };
    // An untagged annotation writes no `tags` field.
    let mut plain = Document::new();
    plain.ingest(scene(Vec::new()), Vec::new()).unwrap();
    let mut has_tags = true;
    let _ = patch_manifest(&plain.save(), |m| {
        has_tags = m["annotations"][0].get("tags").is_some()
    });
    assert!(!has_tags);
    // A tag: v18, and a file claiming v17 with one is refused.
    let mut tagged = Document::new();
    tagged
        .ingest(scene(vec![vec![vec!["Notes".into()]]]), Vec::new())
        .unwrap();
    let bytes = tagged.save();
    assert_eq!(version(&bytes), 33);
    assert!(Document::load(&bytes).is_ok());
    let smuggled = patch_manifest(&bytes, |m| m["format_version"] = serde_json::json!(17));
    assert!(Document::load(&smuggled).is_err());
    let empty = patch_manifest(&bytes, |m| {
        m["annotations"][0]["tags"] = serde_json::json!([[]])
    });
    assert!(Document::load(&empty).is_err());
}

/// `sketches[].tags` came at v20: an untagged sketch writes no field, a
/// tagged one loads back, a v19 file carrying one is refused, and so is an
/// empty tag path.
#[test]
fn sketch_tags_are_gated_at_v20() {
    use kernel::{ImportSceneExtra, ImportSketch};
    let ground = Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let scene = |tags: Vec<Vec<String>>| ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: Vec::new(),
        guides: Vec::new(),
        tags: vec![kernel::ImportTag {
            path: vec!["Site".into()],
            hidden: false,
        }],
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: ImportSceneExtra {
            sketches: vec![ImportSketch {
                plane: ground,
                def: None,
                group: None,
                segments: vec![[Point3::ORIGIN, Point3::new(1.0, 0.0, 0.0)]],
                curves: Vec::new(),
                filled: Vec::new(),
                tags,
                imported: false,
            }],
            // Unmarked, so only the tags gate a smuggled older version.
            native: true,
            ..Default::default()
        },
    };
    let version = |bytes: &[u8]| {
        let mut v = 0;
        let _ = patch_manifest(bytes, |m| v = m["format_version"].as_u64().unwrap());
        v
    };
    // An untagged sketch writes no `tags` field.
    let mut plain = Document::new();
    plain.ingest(scene(Vec::new()), Vec::new()).unwrap();
    let mut has_tags = true;
    let _ = patch_manifest(&plain.save(), |m| {
        has_tags = m["sketches"][0].get("tags").is_some()
    });
    assert!(!has_tags);
    // A tag: v20, loads back, and a file claiming v19 with one is refused.
    let mut tagged = Document::new();
    tagged
        .ingest(scene(vec![vec!["Site".into()]]), Vec::new())
        .unwrap();
    let bytes = tagged.save();
    assert_eq!(version(&bytes), 33);
    let loaded = Document::load(&bytes).unwrap();
    let s = loaded.sketch_ids()[0];
    assert_eq!(loaded.sketch_tags(s), [vec!["Site".to_string()]]);
    let smuggled = patch_manifest(&bytes, |m| m["format_version"] = serde_json::json!(19));
    assert!(Document::load(&smuggled).is_err());
    let empty = patch_manifest(&bytes, |m| {
        m["sketches"][0]["tags"] = serde_json::json!([[]])
    });
    assert!(Document::load(&empty).is_err());
}

/// A v14–v18 manifest records every entity's stable id but the
/// annotations' (theirs came at v19): loading one mints those past the
/// ids in use, never at 0, 1, 2… where recorded ids already sit.
#[test]
fn a_v18_file_mints_annotation_ids_past_the_recorded_ones() {
    use kernel::{Anchor, EntityRef};
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    doc.sketch_mut(s)
        .unwrap()
        .add_segment(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0))
        .unwrap();
    let a = doc
        .add_leader_text(
            Anchor {
                node: None,
                point: Point3::new(0.5, 0.0, 0.0),
            },
            Vec3::new(0.0, 0.0, 1.0),
            "note".into(),
        )
        .unwrap();
    let _ = a;
    let bytes = patch_manifest(&doc.save(), |m| {
        m["format_version"] = serde_json::json!(18);
        for ann in m["annotations"].as_array_mut().unwrap() {
            ann.as_object_mut().unwrap().remove("sid");
        }
    });
    let loaded = Document::load(&bytes).unwrap();
    let sketch_sid = loaded.sid_of(&EntityRef::Sketch(loaded.sketch_ids()[0]));
    let ann_sid = loaded.sid_of(&EntityRef::Annotation(loaded.annotation_ids()[0]));
    assert!(sketch_sid.is_some() && ann_sid.is_some());
    assert_ne!(sketch_sid, ann_sid, "the minted id is not a recorded one");
}

/// A camera whose eye sits on its target, or whose field of view spans
/// nothing, still carries a height a view can span: what is saved loads.
#[test]
fn a_camera_spanning_nothing_saves_a_height_that_loads() {
    use kernel::{CameraProjection, CameraState};
    let mut doc = Document::new();
    let eye = Point3::new(1.0, 2.0, 3.0);
    doc.set_camera_state(CameraState::framed(
        CameraProjection::Perspective,
        35.0,
        eye,
        eye,
        Vec3::new(0.0, 0.0, 1.0),
    ));
    let h = doc.camera_state().unwrap().parallel_height;
    assert!(h.is_finite() && h > 0.0, "{h}");
    let loaded = Document::load(&doc.save()).unwrap();
    assert_eq!(loaded.camera_state(), doc.camera_state());
    // A height given as nothing is replaced the same way.
    doc.set_camera_state(CameraState {
        parallel_height: 0.0,
        ..doc.camera_state().unwrap()
    });
    assert_eq!(doc.camera_state().unwrap().parallel_height, h);
    assert!(Document::load(&doc.save()).is_ok());
}

// ------------------------------------------- faceless loops and guide tags (v21)

/// A loop with no face and a guide's tags round-trip through save and load
/// (manifest v21), and a manifest declaring an older version that carries
/// either is malformed, not repaired.
#[test]
fn faceless_loops_and_guide_tags_round_trip_and_are_gated_at_v21() {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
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
        sk.make_regions_faceless();
    }
    doc.add_guide_line(Point3::ORIGIN, kernel::Vec3::new(1.0, 0.0, 0.0))
        .unwrap();
    let bytes = doc.save();

    let loaded = Document::load(&bytes).expect("load");
    let s2 = loaded.sketch_ids()[0];
    assert!(
        loaded
            .sketch(s2)
            .unwrap()
            .regions()
            .values()
            .all(|r| r.faceless),
        "the loop stays faceless across a save"
    );

    // The field is written only when set, and only at v21+.
    let downgraded = patch_manifest(&bytes, |m| {
        m["format_version"] = serde_json::json!(20);
        strip_sids(m);
    });
    assert!(
        matches!(
            Document::load(&downgraded),
            Err(kernel::LoadError::MalformedManifest { .. })
        ),
        "a v20 file carrying a faceless loop is malformed"
    );
    let tagged = patch_manifest(&bytes, |m| {
        m["sketches"][0]["regions"][0]["faceless"] = serde_json::json!(false);
        m["guides"][0]["tags"] = serde_json::json!([["Rig"]]);
    });
    let loaded = Document::load(&tagged).expect("v21 guide tags load");
    let g = loaded.guide_ids()[0];
    assert_eq!(loaded.guide_tags(g), &[vec!["Rig".to_string()]]);
    assert!(loaded.guide_shown(g), "a tag nothing hides shows the guide");
    let smuggled = patch_manifest(&bytes, |m| {
        m["sketches"][0]["regions"][0]["faceless"] = serde_json::json!(false);
        m["guides"][0]["tags"] = serde_json::json!([["Rig"]]);
        m["format_version"] = serde_json::json!(20);
        strip_sids(m);
    });
    assert!(
        matches!(
            Document::load(&smuggled),
            Err(kernel::LoadError::MalformedManifest { .. })
        ),
        "a v20 file carrying guide tags is malformed"
    );
    let empty_path = patch_manifest(&bytes, |m| {
        m["guides"][0]["tags"] = serde_json::json!([[""]]);
    });
    assert!(matches!(
        Document::load(&empty_path),
        Err(kernel::LoadError::MalformedManifest { .. })
    ));
}

// --------------------------------------------------- guide stretches (v22)

/// A scene of one guide segment, one ray and one whole line.
fn guide_span_scene() -> ImportScene {
    let line = |span: kernel::GuideSpan| kernel::ImportGuide::Line {
        dash: kernel::GuideDash::default(),
        origin: Point3::new(1.0, 2.0, 0.0),
        direction: kernel::Vec3::new(0.0, 2.0, 0.0),
        span,
        tags: Vec::new(),
    };
    ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![],
        guides: vec![
            line(kernel::GuideSpan {
                from: Some(0.0),
                to: Some(0.0127),
            }),
            line(kernel::GuideSpan {
                from: Some(-0.5),
                to: None,
            }),
            line(kernel::GuideSpan::INFINITE),
        ],
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    }
}

/// A guide segment and a ray keep their stretch through save and load
/// (manifest v22), a whole line writes no stretch at all, and a manifest
/// declaring v21 with one, a point with one, or a stretch of no length is
/// malformed, not repaired.
#[test]
fn guide_stretches_round_trip_and_are_gated_at_v22() {
    let mut doc = Document::new();
    doc.ingest(guide_span_scene(), Vec::new()).unwrap();
    let spans = |d: &Document| -> Vec<kernel::GuideSpan> {
        d.guide_ids()
            .iter()
            .filter_map(|&g| match *d.guide(g)? {
                kernel::Guide::Line { span, .. } => Some(span),
                kernel::Guide::Point { .. } => None,
            })
            .collect()
    };
    let before = spans(&doc);
    assert_eq!(before.len(), 3);
    let bytes = doc.save();
    let m = manifest_json(&bytes);
    assert_eq!(m["format_version"], 33);
    let written: Vec<(serde_json::Value, serde_json::Value)> = m["guides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| (g["from"].clone(), g["to"].clone()))
        .collect();
    assert!(
        written.contains(&(serde_json::Value::Null, serde_json::Value::Null)),
        "a whole line writes neither end: {written:?}"
    );
    let loaded = Document::load(&bytes).expect("load");
    assert_eq!(spans(&loaded), before, "the stretches load back exactly");
    assert_eq!(
        loaded.state_hash(),
        Document::load(&bytes).unwrap().state_hash()
    );

    let seg = m["guides"]
        .as_array()
        .unwrap()
        .iter()
        .position(|g| g["to"].is_number())
        .expect("a segment is written");
    let refused = |patch: &dyn Fn(&mut serde_json::Value)| {
        let bytes = patch_manifest(&bytes, |m| patch(m));
        matches!(
            Document::load(&bytes),
            Err(kernel::LoadError::MalformedManifest { .. })
        )
    };
    assert!(
        refused(&|m| m["format_version"] = serde_json::json!(21)),
        "a v21 file carrying a stretch is malformed"
    );
    assert!(
        refused(&|m| m["guides"][seg]["to"] = m["guides"][seg]["from"].clone()),
        "a stretch of no length is malformed"
    );
    assert!(
        refused(&|m| m["guides"][seg]["to"] = serde_json::json!(-1.0)),
        "a stretch that ends before it starts is malformed"
    );
    let mut with_point = Document::new();
    with_point.add_guide_point(Point3::ORIGIN).unwrap();
    let point_bytes = with_point.save();
    let smuggled = patch_manifest(&point_bytes, |m| {
        m["guides"][0]["from"] = serde_json::json!(0.0)
    });
    assert!(
        matches!(
            Document::load(&smuggled),
            Err(kernel::LoadError::MalformedManifest { .. })
        ),
        "a point carries no stretch"
    );
}

// ------------------------------------------- camera image width and ratio (v24)

/// A Match Photo camera's image width and ratio survive save and load,
/// write no key when unset, and are version-gated and checked at load.
#[test]
fn camera_image_width_and_ratio_round_trip_and_are_gated_at_v24() {
    let mut doc = Document::new();
    let photo = CameraState {
        image_width: Some(25.4),
        aspect_ratio: Some(1.5),
        ..a_camera_state()
    };
    doc.set_camera_state(photo);
    let bytes = doc.save();
    let m = manifest_json(&bytes);
    assert_eq!(m["camera"]["image_width"], 25.4);
    assert_eq!(m["camera"]["aspect_ratio"], 1.5);
    assert_eq!(
        Document::load(&bytes).unwrap().camera_state(),
        Some(photo),
        "both come back exactly"
    );

    let mut plain = Document::new();
    plain.set_camera_state(a_camera_state());
    let m = manifest_json(&plain.save());
    assert!(m["camera"].get("image_width").is_none());
    assert!(m["camera"].get("aspect_ratio").is_none());

    let refused = |patch: &dyn Fn(&mut serde_json::Value)| {
        matches!(
            Document::load(&patch_manifest(&bytes, |m| patch(m))),
            Err(kernel::LoadError::MalformedManifest { .. })
        )
    };
    assert!(refused(&|m| m["format_version"] = serde_json::json!(23)));
    assert!(refused(
        &|m| m["camera"]["image_width"] = serde_json::json!(0.0)
    ));
    assert!(refused(
        &|m| m["camera"]["aspect_ratio"] = serde_json::json!(-1.0)
    ));
}

/// A camera recorded at a save that looks the way the held one does keeps
/// the held image width and ratio; one that moved drops them.
#[test]
fn a_camera_that_has_not_moved_keeps_its_image_width_and_ratio() {
    let mut doc = Document::new();
    let photo = CameraState {
        image_width: Some(25.4),
        aspect_ratio: Some(1.5),
        ..a_camera_state()
    };
    doc.set_camera_state(photo);
    // The app records its view, which holds neither.
    doc.set_camera_state(a_camera_state());
    assert_eq!(doc.camera_state(), Some(photo), "an untouched view");
    // Moved: replaced.
    let moved = CameraState {
        eye: Point3::new(1.0, 2.0, 3.5),
        ..a_camera_state()
    };
    doc.set_camera_state(moved);
    assert_eq!(doc.camera_state(), Some(moved));
    assert_eq!(moved.image_width, None);
    // And a camera that names its own width keeps it.
    doc.set_camera_state(photo);
    assert_eq!(doc.camera_state(), Some(photo));
}

// ------------------------------------- section and guide display settings (v24)

/// A style's section cut and guide settings survive save and load, in the
/// document's style and a Scene's, write no key when unset, and are gated
/// at v24.
#[test]
fn view_style_section_and_guide_settings_round_trip_and_are_gated_at_v24() {
    let styled = kernel::ViewStyle {
        background: [1, 2, 3],
        sky: None,
        ground: None,
        axes: true,
        section: kernel::SectionLook {
            cut_color: Some([200, 0, 10]),
            cut_width: Some(5),
            fill: Some(true),
            fill_color: Some([4, 5, 6]),
            active_color: Some([0, 200, 0]),
        },
        guides_color: Some([0, 0, 255]),
        guides_hidden: Some(true),
    };
    let mut doc = Document::new();
    doc.set_view_style(Some(styled));
    let bytes = doc.save();
    let m = manifest_json(&bytes);
    assert_eq!(
        m["view_style"]["section_cut_color"],
        serde_json::json!([200, 0, 10])
    );
    assert_eq!(m["view_style"]["section_cut_width"], 5);
    assert_eq!(m["view_style"]["guides_hidden"], true);
    assert_eq!(Document::load(&bytes).unwrap().view_style(), Some(styled));

    // A Scene that captures the look keeps it too.
    let sid = doc
        .add_scene(
            None,
            kernel::SceneProps::ALL,
            Some(a_camera_state()),
            Some(kernel::DisplayState {
                grid: true,
                axes: true,
                guides: true,
            }),
            None,
        )
        .unwrap();
    assert_eq!(doc.scene(sid).unwrap().view_style, Some(styled));
    let loaded = Document::load(&doc.save()).unwrap();
    assert_eq!(loaded.scenes()[0].view_style, Some(styled));

    // Unset writes no key.
    let plain = kernel::ViewStyle {
        section: Default::default(),
        guides_color: None,
        guides_hidden: None,
        ..styled
    };
    let mut doc2 = Document::new();
    doc2.set_view_style(Some(plain));
    let m = manifest_json(&doc2.save());
    for key in [
        "section_cut_color",
        "section_cut_width",
        "section_fill",
        "section_fill_color",
        "active_section_color",
        "guides_color",
        "guides_hidden",
    ] {
        assert!(
            m["view_style"].get(key).is_none(),
            "{key} is omitted when unset"
        );
    }

    let refused = |patch: &dyn Fn(&mut serde_json::Value)| {
        matches!(
            Document::load(&patch_manifest(&bytes, |m| patch(m))),
            Err(kernel::LoadError::MalformedManifest { .. })
        )
    };
    assert!(refused(&|m| m["format_version"] = serde_json::json!(23)));
}

// ------------------------------------------------------ guide dashes (v24)

/// A scene of guide lines with each of the named stipple masks.
fn guide_dash_scene(masks: &[u16]) -> ImportScene {
    let mut scene = guide_span_scene();
    scene.guides = masks
        .iter()
        .enumerate()
        .map(|(i, &m)| kernel::ImportGuide::Line {
            dash: kernel::GuideDash(m),
            origin: Point3::new(i as f64, 0.0, 0.0),
            direction: kernel::Vec3::new(0.0, 1.0, 0.0),
            span: kernel::GuideSpan::INFINITE,
            tags: Vec::new(),
        })
        .collect();
    scene
}

/// A guide line's dash, any 16-bit mask, survives save and load; the
/// default dash writes no key; a v23 file carrying one, or a point with
/// one, is malformed.
#[test]
fn guide_dashes_round_trip_and_are_gated_at_v24() {
    let masks = [0xFFFF, 0x3333, 0x8888, 0xF0F0, 0x1C47, 0x0001];
    let mut doc = Document::new();
    doc.ingest(guide_dash_scene(&masks), Vec::new()).unwrap();
    let dashes = |d: &Document| -> Vec<u16> {
        d.guide_ids()
            .iter()
            .map(|&g| d.guide_dash(g).mask())
            .collect()
    };
    assert_eq!(dashes(&doc), masks);
    let bytes = doc.save();
    let m = manifest_json(&bytes);
    let written: Vec<serde_json::Value> = m["guides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["dash"].clone())
        .collect();
    assert_eq!(
        written[1],
        serde_json::Value::Null,
        "the default is omitted"
    );
    assert_eq!(written[4], serde_json::json!(0x1C47));
    let loaded = Document::load(&bytes).expect("load");
    assert_eq!(dashes(&loaded), masks);
    assert_eq!(loaded.state_hash(), doc.state_hash());

    let refused = |patch: &dyn Fn(&mut serde_json::Value)| {
        matches!(
            Document::load(&patch_manifest(&bytes, |m| patch(m))),
            Err(kernel::LoadError::MalformedManifest { .. })
        )
    };
    assert!(refused(&|m| m["format_version"] = serde_json::json!(23)));
    let mut with_point = Document::new();
    with_point.add_guide_point(Point3::ORIGIN).unwrap();
    let smuggled = patch_manifest(&with_point.save(), |m| {
        m["guides"][0]["dash"] = serde_json::json!(0x8888)
    });
    assert!(matches!(
        Document::load(&smuggled),
        Err(kernel::LoadError::MalformedManifest { .. })
    ));
    // A file from before v24 loads with the default dash.
    let mut plain = Document::new();
    plain
        .add_guide_line(Point3::ORIGIN, Vec3::new(1.0, 0.0, 0.0))
        .unwrap();
    let old = patch_manifest(&plain.save(), |m| {
        m["format_version"] = serde_json::json!(23)
    });
    let old = Document::load(&old).expect("v23 loads");
    assert_eq!(dashes(&old), vec![0x3333]);
}

/// A copy of a guide keeps its dash.
#[test]
fn a_duplicated_guide_keeps_its_dash() {
    let mut doc = Document::new();
    doc.ingest(guide_dash_scene(&[0x1C47]), Vec::new()).unwrap();
    let g = doc.guide_ids()[0];
    let step = kernel::Transform::translation(kernel::Vec3::new(1.0, 0.0, 0.0));
    let (copies, _) = doc
        .duplicate_guide_array(g, &step, std::num::NonZeroU32::new(2).unwrap())
        .unwrap();
    assert!(copies.iter().all(|&c| doc.guide_dash(c).mask() == 0x1C47));
}

/// An import's guide of no length is skipped and reported, and a
/// rescale stretches a guide's span with it.
#[test]
fn a_guide_of_no_length_is_skipped_and_a_rescale_stretches_the_span() {
    let mut scene = guide_span_scene();
    scene.guides.push(kernel::ImportGuide::Line {
        dash: kernel::GuideDash::default(),
        origin: Point3::ORIGIN,
        direction: kernel::Vec3::new(1.0, 0.0, 0.0),
        span: kernel::GuideSpan {
            from: Some(0.3),
            to: Some(0.3),
        },
        tags: Vec::new(),
    });
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, Vec::new()).unwrap();
    assert_eq!(doc.guide_ids().len(), 3);
    assert!(
        report
            .skipped
            .iter()
            .any(|s| s.name == "construction guide"),
        "the guide of no length is reported"
    );
    doc.rescale_document(2.0).unwrap();
    let segment = doc
        .guide_ids()
        .iter()
        .find_map(|&g| match *doc.guide(g)? {
            kernel::Guide::Line { span, .. } if span.to.is_some() && span.from.is_some() => {
                Some(span)
            }
            _ => None,
        })
        .unwrap();
    assert!((segment.to.unwrap() - 0.0254).abs() < 1e-12, "{segment:?}");
    assert_eq!(segment.from, Some(0.0));
}

// ------------------------------------------------- detached sketches (v23)

/// A box with plain drawing (a free sketch past its top edge and an owned
/// loose line on the top) and, when `detached`, a detached circle on its
/// top: the shapes the v23 field sits beside.
fn detached_doc(detached: bool) -> (Document, kernel::ObjectId, Option<kernel::SketchId>) {
    let mut doc = Document::new();
    let b = extrude_box(&mut doc, 0.0, 0.0, 4.0, 3.0, 0.0, 2.0);
    let top = Plane::from_point_normal(Point3::new(0.0, 0.0, 2.0), Vec3::new(0.0, 0.0, 1.0))
        .expect("top plane");
    doc.draft(top, None, &[b], "Rectangle", |w| {
        for (a, c) in [
            (Point3::new(5.0, 0.0, 2.0), Point3::new(6.0, 0.0, 2.0)),
            (Point3::new(6.0, 0.0, 2.0), Point3::new(6.0, 1.0, 2.0)),
            (Point3::new(6.0, 1.0, 2.0), Point3::new(5.0, 1.0, 2.0)),
            (Point3::new(5.0, 1.0, 2.0), Point3::new(5.0, 0.0, 2.0)),
        ] {
            w.add_segment(a, c)?;
        }
        Ok(())
    })
    .expect("free drawing");
    doc.draft(top, None, &[b], "Line", |w| {
        w.add_segment(Point3::new(1.0, 1.0, 2.0), Point3::new(2.0, 1.0, 2.0))
            .map(|_| ())
    })
    .expect("owned drawing");
    let s = detached.then(|| {
        let g = CurveGeom {
            center: Point3::new(4.0, 3.0, 2.0),
            radius: 0.5,
        };
        let (report, _) = doc
            .draft_detached_new(top, None, "Circle", |w| {
                w.begin_curve_with(g)?;
                let n = 24;
                let at = |i: usize| {
                    let a = std::f64::consts::TAU * i as f64 / n as f64;
                    Point3::new(
                        g.center.x + 0.5 * trig::cos(a),
                        g.center.y + 0.5 * trig::sin(a),
                        2.0,
                    )
                };
                for i in 0..n {
                    w.add_segment(at(i), at(i + 1))?;
                }
                w.end_curve();
                Ok(())
            })
            .expect("detached circle");
        report.sketches[0]
    });
    (doc, b, s)
}

/// The container's manifest text exactly as written.
fn manifest_text(bytes: &[u8]) -> String {
    use std::io::Read as _;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut s = String::new();
    zip.by_name("manifest.json")
        .unwrap()
        .read_to_string(&mut s)
        .unwrap();
    s
}

/// `bytes` with its manifest TEXT replaced by `edit` of it (no JSON
/// re-serialization, so every other byte of the manifest stays as written).
fn edit_manifest_text(bytes: &[u8], edit: impl FnOnce(String) -> String) -> Vec<u8> {
    use std::io::{Cursor, Read as _, Write as _};
    let text = edit(manifest_text(bytes));
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::<u8>::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default());
    let mut src = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    for i in 0..src.len() {
        let mut entry = src.by_index(i).unwrap();
        let name = entry.name().unwrap().to_string();
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).unwrap();
        if name == "manifest.json" {
            buf = text.clone().into_bytes();
        }
        out.start_file(name, opts).unwrap();
        out.write_all(&buf).unwrap();
    }
    out.finish().unwrap().into_inner()
}

/// A detached sketch round-trips through save and load (manifest v23):
/// written as `"detached": true` on that sketch alone, loaded back
/// detached with its drawing, still out of its plane's arrangement, and
/// the save is a fixed point.
#[test]
fn detached_sketches_round_trip_at_v29() {
    let (doc, b, s) = detached_doc(true);
    let s = s.unwrap();
    let bytes = doc.save();
    let m = manifest_json(&bytes);
    assert_eq!(m["format_version"], 33);
    let flagged: Vec<&serde_json::Value> = m["sketches"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|sk| sk.get("detached").is_some())
        .collect();
    assert_eq!(flagged.len(), 1, "only the detached sketch writes the key");
    assert_eq!(flagged[0]["detached"], true);
    assert!(flagged[0].get("owner_object").is_none());

    let loaded = Document::load(&bytes).expect("v29 loads");
    assert_eq!(
        loaded.save(),
        bytes,
        "save -> load -> save is byte-identical"
    );
    assert_eq!(loaded.state_hash(), doc.state_hash());
    let seps: Vec<kernel::SketchId> = loaded
        .sketch_ids()
        .into_iter()
        .filter(|&x| loaded.sketch(x).unwrap().detached())
        .collect();
    assert_eq!(seps.len(), 1);
    let (orig, back) = (doc.sketch(s).unwrap(), loaded.sketch(seps[0]).unwrap());
    assert_eq!(back.plane(), orig.plane());
    assert_eq!(back.edges().len(), orig.edges().len());
    assert_eq!(back.regions().len(), 1);
    assert!(loaded.sketch_owner_object(seps[0]).is_none());
    // Loaded, it is still its own context: the top's listing ignores it.
    let top = orig.plane();
    let units = loaded
        .plane_units(top, None, &loaded.drawable_objects_on_plane(top, None))
        .unwrap();
    assert!(
        units
            .units
            .iter()
            .flat_map(|u| &u.edges)
            .all(|e| { !matches!(e.store, kernel::DraftStore::Free(x) if x == seps[0]) })
    );
    assert_eq!(
        loaded.detached_sketch_units(seps[0]).unwrap().regions.len(),
        1
    );
    let _ = b;
}

/// Both optional fields that the two sides added at different versions
/// coexist: a detached sketch (v23) and an instance material (v27) in one
/// document write the current manifest (v29) and load back; each field is
/// rejected below its own minimum version (reject-not-repair).
#[test]
fn a_document_with_a_detached_sketch_and_an_instance_material_round_trips_at_v29() {
    let (mut doc, b, s) = detached_doc(true);
    assert!(s.is_some());
    let (_, inst, _) = doc.make_component(&[NodeId::Object(b)]).unwrap();
    let red = doc.add_material(Material::solid("Red", Rgba8::rgb(220, 50, 40)));
    doc.set_instance_material(inst, Some(red)).unwrap();
    let bytes = doc.save();
    let m = manifest_json(&bytes);
    assert_eq!(m["format_version"], 33);
    let loaded = Document::load(&bytes).expect("v29 loads");
    assert_eq!(
        loaded.save(),
        bytes,
        "save -> load -> save is a fixed point"
    );
    assert_eq!(loaded.instance_material(inst), Some(Some(red)));
    assert!(
        loaded
            .sketch_ids()
            .into_iter()
            .any(|x| loaded.sketch(x).unwrap().detached())
    );

    // Declared v23: the detached sketch is accepted, the instance material
    // (introduced at v27) is malformed.
    let v23 = patch_manifest(&bytes, |m| m["format_version"] = serde_json::json!(23));
    assert!(matches!(
        Document::load(&v23),
        Err(kernel::LoadError::MalformedManifest { .. })
    ));
    let (plain, _, _) = detached_doc(true);
    let bytes = plain.save();
    let v23 = patch_manifest(&bytes, |m| m["format_version"] = serde_json::json!(23));
    assert!(Document::load(&v23).is_ok(), "detached is legal at v23");
    // Declared v22 with a detached sketch: malformed.
    let v22 = patch_manifest(&bytes, |m| m["format_version"] = serde_json::json!(22));
    assert!(matches!(
        Document::load(&v22),
        Err(kernel::LoadError::MalformedManifest { .. })
    ));
}

/// A document with no detached sketch writes exactly what a v22 writer
/// wrote, apart from the version number: no `detached` key anywhere, and a
/// copy declaring v22 loads and saves back to the same bytes.
#[test]
fn a_document_without_detached_sketches_is_v22_content() {
    let (doc, _, _) = detached_doc(false);
    let bytes = doc.save();
    let text = manifest_text(&bytes);
    assert!(!text.contains("\"detached\""), "no detached key is written");
    const V33: &str = "\"format_version\": 33,";
    assert_eq!(text.matches(V33).count(), 1);
    let v22 = edit_manifest_text(&bytes, |t| t.replacen(V33, "\"format_version\": 22,", 1));
    let loaded = Document::load(&v22).expect("the same content declared v22 loads");
    assert_eq!(
        loaded.save(),
        bytes,
        "a v22 file of it saves back identically apart from the version"
    );
}

/// `detached` in a manifest declaring v22 is malformed (introduced at v23),
/// never honored or dropped.
#[test]
fn detached_is_rejected_below_v23() {
    let (doc, _, _) = detached_doc(true);
    let bytes = doc.save();
    let old = patch_manifest(&bytes, |m| m["format_version"] = serde_json::json!(22));
    match Document::load(&old) {
        Err(kernel::LoadError::MalformedManifest { what }) => {
            assert!(what.contains("detached"), "{what}");
        }
        other => panic!("a v22 file carrying detached must be malformed: {other:?}"),
    }
}

/// A sketch both detached and object-owned is malformed (I9): the reader
/// rejects it rather than picking one.
#[test]
fn detached_with_owner_object_is_rejected() {
    let (doc, _, _) = detached_doc(true);
    let bytes = doc.save();
    let m = manifest_json(&bytes);
    let i = m["sketches"]
        .as_array()
        .unwrap()
        .iter()
        .position(|sk| sk.get("detached").is_some())
        .expect("the detached sketch");
    let both = patch_manifest(&bytes, |m| {
        m["sketches"][i]["owner_object"] = serde_json::json!(0);
    });
    match Document::load(&both) {
        Err(kernel::LoadError::MalformedManifest { what }) => {
            assert!(what.contains("both detached and owned"), "{what}");
        }
        other => panic!("detached + owner_object must be malformed: {other:?}"),
    }
}

/// A linked set is an ordinary definition with one attribute (`hew` /
/// `linked`): it needs no record field, so a document holding one encodes
/// the same manifest version as one holding a named component with an
/// ordinary attribute — and the key round-trips.
#[test]
fn a_document_with_a_linked_set_encodes_the_same_manifest_version() {
    let mut linked = Document::new();
    let o = extrude_box(&mut linked, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (def, _, _) = linked.wrap_linked(NodeId::Object(o)).unwrap();

    let mut named = Document::new();
    let p = extrude_box(&mut named, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let (c, _, _) = named.make_component(&[NodeId::Object(p)]).unwrap();
    named
        .attr_set(
            kernel::AttrTarget::Entity(kernel::EntityRef::Component(c)),
            "com.example",
            "role",
            kernel::AttrValue::Bool(true),
        )
        .unwrap();

    let linked_bytes = linked.save();
    let version = manifest_json(&linked_bytes)["format_version"].clone();
    assert_eq!(version, manifest_json(&named.save())["format_version"]);
    assert_eq!(
        version,
        serde_json::json!(kernel::serialize::MANIFEST_FORMAT_VERSION)
    );
    let re = Document::load(&linked_bytes).unwrap();
    let back = re.component_ids()[0];
    assert!(re.is_linked_set(back));
    assert!(linked.is_linked_set(def));
}

// ------------------------------------------------ physically based materials (v26)

fn pbr_doc() -> (Document, Vec<u8>) {
    let map = |b: &[u8]| kernel::PbrMap {
        image: b.to_vec(),
        format: kernel::ImageFormat::Png,
    };
    let mut doc = Document::new();
    let mut steel = kernel::Material::solid("Steel", kernel::Rgba8::rgb(180, 180, 190));
    steel.pbr = Some(kernel::Pbr {
        metallic: 0.9,
        roughness: 0.25,
        normal_scale: 0.6,
        occlusion_strength: 0.4,
        metallic_map: Some(map(b"metal-bytes")),
        roughness_map: None,
        normal_map: Some(map(b"normal-bytes")),
        occlusion_map: Some(map(b"ao-bytes")),
    });
    doc.add_material(steel);
    doc.add_material(kernel::Material::solid(
        "Plain",
        kernel::Rgba8::rgb(1, 2, 3),
    ));
    let bytes = doc.save();
    (doc, bytes)
}

#[test]
fn pbr_round_trips_with_its_maps_and_a_plain_material_writes_none() {
    let (doc, bytes) = pbr_doc();
    let m = manifest_json(&bytes);
    assert_eq!(m["format_version"], 33);
    assert!(m["materials"][0]["pbr"].is_object());
    assert!(m["materials"][1].get("pbr").is_none(), "plain: omitted");
    let loaded = Document::load(&bytes).unwrap();
    for name in ["Steel", "Plain"] {
        let find = |d: &Document| {
            d.material_ids()
                .into_iter()
                .map(|id| d.material(id).unwrap().clone())
                .find(|m| m.name == name)
                .unwrap()
        };
        assert_eq!(find(&loaded), find(&doc), "{name}");
    }
}

#[test]
fn pbr_is_gated_at_v26_and_range_checked() {
    let (_, bytes) = pbr_doc();
    let old = patch_manifest(&bytes, |m| m["format_version"] = serde_json::json!(25));
    assert!(Document::load(&old).is_err(), "a v25 file cannot hold pbr");
    let bad = patch_manifest(&bytes, |m| {
        m["materials"][0]["pbr"]["roughness"] = serde_json::json!(2.0)
    });
    assert!(Document::load(&bad).is_err(), "out of range is rejected");
    let unknown = patch_manifest(&bytes, |m| {
        m["materials"][0]["pbr"]["sheen"] = serde_json::json!(1.0)
    });
    assert!(Document::load(&unknown).is_err(), "unknown key is rejected");
}

#[test]
fn set_material_pbr_is_one_undo_step_and_plain_values_clear_it() {
    let mut doc = Document::new();
    let id = doc.add_material(kernel::Material::solid("M", kernel::Rgba8::rgb(9, 9, 9)));
    let before = doc.save();
    doc.set_material_pbr(id, 0.5, 0.5).unwrap();
    assert_eq!(
        doc.material(id).unwrap().pbr.as_ref().unwrap().metallic,
        0.5
    );
    assert!(doc.set_material_pbr(id, 1.5, 0.5).is_err());
    doc.undo().unwrap();
    assert!(doc.material(id).unwrap().pbr.is_none());
    assert_eq!(doc.save(), before);
    doc.redo().unwrap();
    doc.set_material_pbr(id, 0.0, 1.0).unwrap();
    assert!(doc.material(id).unwrap().pbr.is_none(), "plain clears it");
}

// ------------------------------------------------- world tree shape on load
//
// §4.9: expanding `roots` through `groups[].members` reaches every
// world-placed object and instance exactly once. The writer emits the
// in-memory tree, which is a forest with one parent per node, so a file
// whose world groups form a cycle or list a node under two groups was not
// written by any build; walks over such a tree recurse or loop without end.
// The reader keeps the file and repairs the tree (§4.4): a node listed
// twice stays in one list, once, and each loop is cut at one entry; the
// load notes count both. A group listing one node more than once is the
// defect of builds up to 1.3.0: the reader reads it once.

/// One world-tree member reference in a crafted manifest: the `n`th world
/// object or instance (in the saved `roots` order), or dense group `n`.
#[derive(Clone, Copy)]
enum Member {
    Obj(usize),
    Inst(usize),
    Grp(usize),
}

/// A saved file with three world boxes and one world instance whose world
/// groups are replaced by `groups` (member lists, dense group id = index).
/// `roots` lists the world objects and instances no group names, plus
/// `group_roots`.
fn world_tree_file(groups: &[&[Member]], group_roots: &[usize]) -> Vec<u8> {
    let mut doc = Document::new();
    for i in 0..3 {
        let x = 3.0 * i as f64;
        extrude_box(&mut doc, x, 0.0, x + 1.0, 1.0, 0.0, 1.0);
    }
    let d = extrude_box(&mut doc, 20.0, 0.0, 21.0, 1.0, 0.0, 1.0);
    doc.make_component(&[NodeId::Object(d)]).expect("component");
    let bytes = doc.save();
    let groups: Vec<Vec<Member>> = groups.iter().map(|g| g.to_vec()).collect();
    let group_roots = group_roots.to_vec();
    patch_manifest(&bytes, move |m| {
        assert!(m["groups"].as_array().is_none_or(|g| g.is_empty()));
        let roots = m["roots"].as_array().expect("roots").clone();
        let dense_of = |kind: &str| -> Vec<u64> {
            roots
                .iter()
                .filter(|r| r["kind"] == kind)
                .map(|r| r["id"].as_u64().expect("dense id"))
                .collect()
        };
        let (objs, insts) = (dense_of("object"), dense_of("instance"));
        assert_eq!((objs.len(), insts.len()), (3, 1), "base tree shape");
        let node = |mem: Member| match mem {
            Member::Obj(n) => serde_json::json!({"kind": "object", "id": objs[n]}),
            Member::Inst(n) => serde_json::json!({"kind": "instance", "id": insts[n]}),
            Member::Grp(n) => serde_json::json!({"kind": "group", "id": n}),
        };
        let max_sid = [
            "materials",
            "objects",
            "components",
            "instances",
            "sketches",
            "guides",
            "tags",
        ]
        .iter()
        .filter_map(|k| m[*k].as_array())
        .flatten()
        .filter_map(|e| e["sid"].as_u64())
        .max()
        .unwrap_or(0);
        let mut listed = Vec::new();
        let mut out = Vec::new();
        for (i, members) in groups.iter().enumerate() {
            listed.extend(members.iter().map(|&mem| node(mem)));
            out.push(serde_json::json!({
                "id": i,
                "sid": max_sid + 1 + i as u64,
                "members": members.iter().map(|&mem| node(mem)).collect::<Vec<_>>(),
            }));
        }
        let mut new_roots: Vec<serde_json::Value> =
            roots.into_iter().filter(|r| !listed.contains(r)).collect();
        new_roots.extend(group_roots.iter().map(|&g| node(Member::Grp(g))));
        m["groups"] = serde_json::Value::Array(out);
        m["roots"] = serde_json::Value::Array(new_roots);
    })
}

/// The crafted tree must refuse with a typed malformed-manifest error. A
/// document that loaded is dropped unwalked: walking it is what overflows
/// the stack or never returns.
fn assert_world_tree_refused(bytes: &[u8], case: &str) {
    match Document::load(bytes) {
        Err(kernel::LoadError::MalformedManifest { .. }) => {}
        Err(e) => panic!("{case}: refused, but not as a malformed manifest: {e:?}"),
        Ok(_) => panic!("{case}: Document::load accepted a tree that is not a forest"),
    }
}

/// The crafted world tree opens repaired: the load notes count `moved`
/// nodes kept in one group and `cuts` loop entries removed; every one of
/// the file's `groups` groups is still there, reached once from the top
/// level, and the tree holds the three world boxes and the instance once
/// each; the repaired tree saves, and reopens with no notes to the same
/// bytes.
fn assert_world_tree_repaired(bytes: &[u8], case: &str, groups: usize, moved: usize, cuts: usize) {
    let doc = Document::load(bytes).unwrap_or_else(|e| panic!("{case}: refused: {e:?}"));
    assert_eq!(
        doc.items_in_two_groups_on_load(),
        moved,
        "{case}: nodes moved"
    );
    assert_eq!(
        doc.groups_untangled_on_load(),
        cuts,
        "{case}: loop entries cut"
    );
    let mut reached = std::collections::BTreeSet::new();
    let mut stack = doc.top_level_nodes();
    let mut leaves = Vec::new();
    while let Some(n) = stack.pop() {
        match n {
            NodeId::Group(g) => {
                assert!(reached.insert(g), "{case}: group reached twice");
                stack.extend(doc.group_members(g).expect("group members"));
            }
            other => leaves.push(other),
        }
    }
    assert_eq!(reached.len(), groups, "{case}: every group kept, once");
    let unique: std::collections::BTreeSet<NodeId> = leaves.iter().copied().collect();
    assert_eq!(unique.len(), leaves.len(), "{case}: no node reached twice");
    let objects = leaves
        .iter()
        .filter(|n| matches!(n, NodeId::Object(_)))
        .count();
    assert_eq!(
        (objects, leaves.len() - objects),
        (3, 1),
        "{case}: world nodes"
    );
    let saved = doc.save();
    let reopened = Document::load(&saved).unwrap_or_else(|e| panic!("{case}: reopen: {e:?}"));
    assert_eq!(
        (
            reopened.items_in_two_groups_on_load(),
            reopened.groups_untangled_on_load()
        ),
        (0, 0),
        "{case}: the saved tree needs no repair"
    );
    assert_eq!(
        reopened.save(),
        saved,
        "{case}: save then reopen is identical"
    );
}

/// Control: the crafting helper writes loadable files when the tree it is
/// given is a well-formed forest, so the repairs below are about shape.
#[test]
fn world_tree_helper_writes_a_loadable_forest() {
    use Member::*;
    let bytes = world_tree_file(&[&[Grp(1), Obj(0)], &[Obj(1), Inst(0)]], &[0]);
    let doc = Document::load(&bytes).expect("a well-formed nested tree loads");
    let top = doc.top_level_nodes();
    let outer = top
        .iter()
        .copied()
        .find(|n| matches!(n, NodeId::Group(_)))
        .expect("outer group is top-level");
    assert_eq!(doc.leaf_objects_under(outer).len(), 2);
    assert_eq!(doc.leaf_instances_under(outer).len(), 1);
}

/// A cycle reachable from a root: T lists A, A lists B, B lists A. A is
/// listed by T and by B, so it stays in B (the last lister) and leaves T;
/// then the entry B -> A closes the loop and is cut.
#[test]
fn load_repairs_a_world_group_cycle_reachable_from_a_root() {
    use Member::*;
    let bytes = world_tree_file(&[&[Grp(1)], &[Grp(2)], &[Grp(1), Obj(0)]], &[0]);
    assert_world_tree_repaired(&bytes, "reachable cycle", 3, 1, 1);
}

/// A group that lists itself: the entry is cut.
#[test]
fn load_repairs_a_world_group_listing_itself() {
    use Member::*;
    let bytes = world_tree_file(&[&[Grp(0), Obj(0)]], &[0]);
    assert_world_tree_repaired(&bytes, "self-listing group", 1, 0, 1);
}

/// A cycle no root reaches: A lists B, B lists A and an object. The entry
/// B -> A is cut, so A becomes top-level and the object is reached again.
#[test]
fn load_repairs_a_world_group_cycle_no_root_reaches() {
    use Member::*;
    let bytes = world_tree_file(&[&[Grp(1)], &[Grp(0), Obj(0)]], &[]);
    assert_world_tree_repaired(&bytes, "unreachable cycle", 2, 0, 1);
}

/// Loads a crafted file whose groups repeat a member inside one group and
/// checks the repeat reads as one listing, in its first position, and that
/// the collapsed tree saves and reopens unchanged.
fn assert_same_group_repeat_collapses(bytes: &[u8], case: &str, expected_members: usize) {
    let doc = Document::load(bytes).unwrap_or_else(|e| panic!("{case}: refused: {e:?}"));
    let groups: Vec<kernel::GroupId> = doc
        .top_level_nodes()
        .into_iter()
        .filter_map(|n| {
            if let NodeId::Group(g) = n {
                Some(g)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(groups.len(), 1, "{case}: one top-level group");
    let members = doc.group_members(groups[0]).expect("group members");
    assert_eq!(
        members.len(),
        expected_members,
        "{case}: member list collapsed"
    );
    let unique: std::collections::BTreeSet<NodeId> = members.iter().copied().collect();
    assert_eq!(unique.len(), members.len(), "{case}: no node listed twice");
    let saved = doc.save();
    let reopened = Document::load(&saved).unwrap_or_else(|e| panic!("{case}: reopen: {e:?}"));
    assert_eq!(
        reopened.save(),
        saved,
        "{case}: save then reopen is identical"
    );
}

#[test]
fn load_collapses_an_object_listed_twice_by_one_world_group() {
    use Member::*;
    let bytes = world_tree_file(&[&[Obj(0), Obj(0)]], &[0]);
    assert_same_group_repeat_collapses(&bytes, "object twice in one group", 1);
}

/// The object stays in the second group, the last to list it.
#[test]
fn load_repairs_an_object_listed_by_two_world_groups() {
    use Member::*;
    let bytes = world_tree_file(&[&[Obj(0)], &[Obj(0)]], &[0, 1]);
    assert_world_tree_repaired(&bytes, "object in two groups", 2, 1, 0);
}

#[test]
fn load_collapses_an_instance_listed_twice_by_one_world_group() {
    use Member::*;
    let bytes = world_tree_file(&[&[Inst(0), Inst(0)]], &[0]);
    assert_same_group_repeat_collapses(&bytes, "instance twice in one group", 1);
}

/// The instance stays in the second group, the last to list it.
#[test]
fn load_repairs_an_instance_listed_by_two_world_groups() {
    use Member::*;
    let bytes = world_tree_file(&[&[Inst(0)], &[Inst(0)]], &[0, 1]);
    assert_world_tree_repaired(&bytes, "instance in two groups", 2, 1, 0);
}

/// The group stays in the second group, the last to list it.
#[test]
fn load_repairs_a_group_listed_by_two_world_groups() {
    use Member::*;
    let bytes = world_tree_file(&[&[Grp(2)], &[Grp(2)], &[Obj(0)]], &[0, 1]);
    assert_world_tree_repaired(&bytes, "group in two groups", 3, 1, 0);
}

#[test]
fn load_collapses_a_group_listed_twice_by_one_world_group() {
    use Member::*;
    let bytes = world_tree_file(&[&[Grp(1), Grp(1)], &[Obj(0)]], &[0]);
    assert_same_group_repeat_collapses(&bytes, "group twice in one group", 1);
}

/// The shape builds from v0.5.0 to v1.3.0 could write: one group listing
/// several members more than once each. The repeats collapse to the first
/// position and the order of first listings is kept.
#[test]
fn load_collapses_the_v1_3_0_shape_of_a_group_listing_members_twice() {
    use Member::*;
    let bytes = world_tree_file(&[&[Obj(0), Obj(1), Obj(0), Inst(0), Obj(1), Inst(0)]], &[0]);
    assert_same_group_repeat_collapses(&bytes, "v1.3.0 shape", 3);
    let doc = Document::load(&bytes).unwrap();
    let g = doc
        .top_level_nodes()
        .into_iter()
        .find_map(|n| {
            if let NodeId::Group(g) = n {
                Some(g)
            } else {
                None
            }
        })
        .unwrap();
    let kinds: Vec<&str> = doc
        .group_members(g)
        .unwrap()
        .iter()
        .map(|m| match m {
            NodeId::Object(_) => "object",
            NodeId::Instance(_) => "instance",
            NodeId::Group(_) => "group",
        })
        .collect();
    assert_eq!(
        kinds,
        ["object", "object", "instance"],
        "first positions kept"
    );
}

/// A saved file whose one component definition holds two groups, A (dense
/// group 0, listing two objects) and B (dense group 1, listing one object).
/// `edit` receives the manifest's `groups` array and the three objects'
/// `NodeRef`s (A's two, then B's one) to rewrite the member lists; the
/// definition's own `members` and every `owner` field stay as saved.
fn definition_groups_file(
    edit: impl FnOnce(&mut Vec<serde_json::Value>, [serde_json::Value; 3]),
) -> Vec<u8> {
    let mut doc = Document::new();
    let o: Vec<_> = (0..3)
        .map(|i| {
            let x = 3.0 * i as f64;
            extrude_box(&mut doc, x, 0.0, x + 1.0, 1.0, 0.0, 1.0)
        })
        .collect();
    let (a, _) = doc
        .group_nodes(&[NodeId::Object(o[0]), NodeId::Object(o[1])])
        .expect("group A");
    let (b, _) = doc.group_nodes(&[NodeId::Object(o[2])]).expect("group B");
    doc.make_component(&[NodeId::Group(a), NodeId::Group(b)])
        .expect("component holding both groups");
    patch_manifest(&doc.save(), move |m| {
        assert_eq!(
            m["groups"].as_array().map(|g| g.len()),
            Some(2),
            "two groups"
        );
        let groups = m["groups"].as_array().unwrap().clone();
        let refs: Vec<serde_json::Value> = groups
            .iter()
            .flat_map(|g| g["members"].as_array().unwrap().clone())
            .collect();
        assert_eq!(refs.len(), 3, "three object members");
        assert!(
            groups.iter().all(|g| g.get("owner").is_some()),
            "both groups are definition-owned"
        );
        let mut groups = groups;
        edit(
            &mut groups,
            [refs[0].clone(), refs[1].clone(), refs[2].clone()],
        );
        m["groups"] = serde_json::Value::Array(groups);
    })
}

fn set_members(groups: &mut [serde_json::Value], at: usize, members: Vec<serde_json::Value>) {
    groups[at]["members"] = serde_json::Value::Array(members);
}

/// Control: the unedited definition file loads, so the refusals below are
/// about the edited member lists.
#[test]
fn definition_groups_helper_writes_a_loadable_file() {
    let bytes = definition_groups_file(|_, _| {});
    Document::load(&bytes).expect("the unedited definition-owned groups load");
}

/// A definition-owned group listing one member twice reads it once, like a
/// world group does, and the collapsed file saves and reopens unchanged.
#[test]
fn load_collapses_a_member_listed_twice_by_a_definition_owned_group() {
    let bytes = definition_groups_file(|g, [o0, o1, _]| {
        set_members(g, 0, vec![o0.clone(), o1, o0]);
    });
    let doc = Document::load(&bytes).expect("a repeat inside one definition-owned group loads");
    let saved = doc.save();
    let mut sizes = Vec::new();
    patch_manifest(&saved, |m| {
        sizes = m["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["members"].as_array().unwrap().len())
            .collect();
    });
    assert_eq!(sizes, [2, 1], "A collapsed to two members, B holds one");
    let reopened = Document::load(&saved).expect("reopen");
    assert_eq!(reopened.save(), saved, "save then reopen is identical");
}

/// A node listed by two definition-owned groups has no single parent.
#[test]
fn load_rejects_a_node_listed_by_two_definition_owned_groups() {
    let bytes = definition_groups_file(|g, [o0, o1, o2]| {
        set_members(g, 0, vec![o0.clone(), o1]);
        set_members(g, 1, vec![o2, o0]);
    });
    assert_world_tree_refused(&bytes, "object in two definition-owned groups");
}

/// Two definition-owned groups listing each other form a cycle.
#[test]
fn load_rejects_a_definition_owned_group_cycle() {
    let bytes = definition_groups_file(|g, [o0, o1, o2]| {
        let node = |n: usize| serde_json::json!({"kind": "group", "id": n});
        set_members(g, 0, vec![o0, o1, node(1)]);
        set_members(g, 1, vec![o2, node(0)]);
    });
    assert_world_tree_refused(&bytes, "cycle between definition-owned groups");
}

/// Control for the nested shape: a group inside a group, both inside one
/// definition, is what a writer emits and loads back identically.
#[test]
fn a_definition_owned_group_nested_in_another_round_trips() {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0);
    let b = extrude_box(&mut doc, 3.0, 0.0, 4.0, 1.0, 0.0, 1.0);
    let (inner, _) = doc.group_nodes(&[NodeId::Object(a)]).expect("inner group");
    let (outer, _) = doc
        .group_nodes(&[NodeId::Group(inner), NodeId::Object(b)])
        .expect("outer group");
    doc.make_component(&[NodeId::Group(outer)])
        .expect("component");
    let saved = doc.save();
    let reopened = Document::load(&saved).expect("nested definition-owned groups load");
    assert_eq!(reopened.save(), saved, "save then reopen is identical");
}

/// An annotation's plane (a linear dimension's, and a radial dimension's
/// captured-curve plane) is read back verbatim, like a sketch plane: an
/// untouched save → load → save is byte-identical and the loaded plane is
/// bit-for-bit the saved one. Rebuilding it through `from_point_normal`
/// renormalizes an oblique normal by a few ULPs and drifts on every reopen.
#[test]
fn annotation_planes_round_trip_bit_exactly() {
    fn key(p: Plane) -> [u64; 4] {
        let n = p.normal();
        [
            n.x.to_bits(),
            n.y.to_bits(),
            n.z.to_bits(),
            p.offset().to_bits(),
        ]
    }
    fn planes(d: &Document) -> Vec<[u64; 4]> {
        d.annotations()
            .into_iter()
            .map(|(_, a, _)| match a {
                Annotation::LinearDimension { plane, .. } => key(plane),
                Annotation::RadialDimension { curve, .. } => key(curve.plane),
                Annotation::LeaderText { .. } => unreachable!(),
            })
            .collect()
    }
    let (mut drifted, mut differ) = (Vec::new(), 0);
    for i in 1..200 {
        let t = i as f64 * 0.0371;
        let n = Vec3::new(
            kernel::trig::sin(t) * kernel::trig::cos(1.3 * t),
            kernel::trig::sin(t) * kernel::trig::sin(1.3 * t),
            kernel::trig::cos(t),
        );
        let a = Anchor {
            node: None,
            point: Point3::new(3.1 * t, 1.7, 2.9),
        };
        let b = Anchor {
            node: None,
            point: Point3::new(4.1 * t + 1.0, 2.2, 0.3),
        };
        let plane = Plane::from_point_normal(a.point, n).unwrap();
        let mut doc = Document::new();
        doc.add_linear_dimension(a, b, Vec3::new(0.0, 1.0, 0.0), plane, None)
            .unwrap();
        doc.add_radial_dimension(
            a,
            RadialKind::Radius,
            CapturedCurve {
                center: b.point,
                radius: 0.5,
                plane,
            },
            Vec3::new(1.0, 0.0, 0.0),
            None,
        )
        .unwrap();
        let s1 = doc.save();
        let loaded = Document::load(&s1).unwrap();
        if planes(&loaded) != planes(&doc) {
            drifted.push(i);
        }
        if loaded.save() != s1 {
            differ += 1;
        }
    }
    assert!(
        drifted.is_empty() && differ == 0,
        "{} of 199 oblique planes changed bits on load (first at i={:?}); \
         {differ} re-saves differ from the saved bytes",
        drifted.len(),
        drifted.first()
    );
}
