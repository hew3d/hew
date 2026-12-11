//! Specs for one contract of the native format: whatever state a public
//! operation leaves a document in, `save` writes a file `Document::load`
//! opens. The loader's checks (HEW_FILE_FORMAT.md) are the add-time checks
//! re-run against the file, so a value an operation accepts that the
//! loader refuses makes the user's work unopenable after a plain save.
//! Each operation here must refuse such a value (a typed error, the way
//! its `add_*` sibling does) or never store it.

use kernel::{
    Anchor, Annotation, AttrDict, AttrValue, CameraProjection, CameraState, CapturedCurve,
    Document, DocumentError, ImageFormat, ImportAttrTarget, ImportGuide, ImportScene,
    ImportSceneExtra, ImportSceneRecipe, ImportTag, Material, NodeId, Plane, Point3, RadialKind,
    Rgba8, SceneProps, SectionPlaneState, Texture, Transform, Vec3, tol,
};

// ----------------------------------------------------------------- helpers

fn ground() -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .expect("ground plane")
}

/// A 0.5 m box with its near corner at `(x0, y0, 0)`.
fn cube(doc: &mut Document, x0: f64, y0: f64) -> kernel::ObjectId {
    let s = doc.add_sketch(ground());
    let (x1, y1) = (x0 + 0.5, y0 + 0.5);
    let sk = doc.sketch_mut(s).expect("sketch");
    for (a, b) in [
        ((x0, y0), (x1, y0)),
        ((x1, y0), (x1, y1)),
        ((x1, y1), (x0, y1)),
        ((x0, y1), (x0, y0)),
    ] {
        sk.add_segment(Point3::new(a.0, a.1, 0.0), Point3::new(b.0, b.1, 0.0))
            .expect("segment");
    }
    let r = doc.extrudable_regions(s).expect("regions")[0];
    doc.extrude_region(s, r, 0.5).expect("extrude").0
}

fn empty_scene() -> ImportScene {
    ImportScene {
        geo: None,
        materials: Vec::new(),
        defs: Vec::new(),
        roots: Vec::new(),
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: ImportSceneExtra::default(),
    }
}

/// `Err` text when the document's saved bytes do not reopen.
fn reopen_failure(doc: &Document) -> Option<String> {
    Document::load(&doc.save()).err().map(|e| e.to_string())
}

fn good_camera() -> CameraState {
    CameraState::framed(
        CameraProjection::Perspective,
        35.0,
        Point3::new(0.0, -5.0, 5.0),
        Point3::new(0.0, 0.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
    )
}

fn bad_cameras() -> Vec<(&'static str, CameraState)> {
    let good = good_camera();
    vec![
        (
            "fov NaN",
            CameraState {
                fov_deg: f64::NAN,
                ..good
            },
        ),
        (
            "fov +inf",
            CameraState {
                fov_deg: f64::INFINITY,
                ..good
            },
        ),
        (
            "eye NaN",
            CameraState {
                eye: Point3::new(f64::NAN, 0.0, 5.0),
                ..good
            },
        ),
        (
            "target +inf",
            CameraState {
                target: Point3::new(f64::INFINITY, 0.0, 0.0),
                ..good
            },
        ),
        (
            "up NaN",
            CameraState {
                up: Vec3::new(0.0, f64::NAN, 1.0),
                ..good
            },
        ),
    ]
}

// ------------------------------------- linear dimension carried far away

/// One end of a linear dimension rides a box corner, the other is free.
/// The box is moved so the corner lands on the free end, far from the
/// origin where the move leaves a rounding residual. `add_linear_dimension`
/// and the loader both refuse anchors within `tol::POINT_MERGE`; the carry
/// must not store what they refuse (the degenerate case freezes the record,
/// detached, at its pre-move values), and the saved file must reopen.
#[test]
fn moving_a_dimension_anchor_onto_the_other_far_from_the_origin_saves_a_file_that_reopens() {
    let mut failures = Vec::new();
    for base in [1.0e4, 2.0e4, 1.0e5, 3.0e5] {
        for k in 1..8 {
            let x0 = base + 0.1 * k as f64;
            let target = base + 0.1 * (2 * k + 2) as f64;
            let gap = 0.1 * (k + 2) as f64;
            let mut doc = Document::new();
            let o = cube(&mut doc, x0, 0.0);
            let a = Anchor {
                node: Some(NodeId::Object(o)),
                point: Point3::new(x0, 0.0, 0.0),
            };
            let b = Anchor {
                node: None,
                point: Point3::new(target, 0.0, 0.0),
            };
            let plane = Plane::from_point_normal(a.point, Vec3::new(0.0, 0.0, 1.0)).unwrap();
            let id = doc
                .add_linear_dimension(a, b, Vec3::new(0.0, -1.0, 0.0), plane, None)
                .expect("dimension");
            doc.transform_object(o, &Transform::translation(Vec3::new(gap, 0.0, 0.0)))
                .expect("move");
            let (ann, detached) = doc
                .annotations()
                .into_iter()
                .find(|r| r.0 == id)
                .map(|r| (r.1, r.2))
                .expect("annotation");
            let Annotation::LinearDimension { a, b, .. } = ann else {
                unreachable!()
            };
            let gap_left = (a.point - b.point).length();
            if a.point.approx_eq(b.point, tol::POINT_MERGE) {
                failures.push(format!(
                    "base {base} k {k}: stored anchors {gap_left:e} m apart \
                     (detached={detached}); add_linear_dimension refuses that"
                ));
            }
            if let Some(e) = reopen_failure(&doc) {
                failures.push(format!(
                    "base {base} k {k}: saved file does not reopen: {e}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

// --------------------------------------------------------------- camera

/// `CameraState::usable` documents that every path storing a camera goes
/// through it "so a saved document always loads"; the loader refuses a
/// non-finite fov or coordinate, so the working camera must never hold one.
#[test]
fn set_camera_state_with_a_non_finite_value_leaves_a_file_that_reopens() {
    let mut failures = Vec::new();
    for (name, bad) in bad_cameras() {
        // A camera is held first, so the bad value has something to be
        // replaced by; each bad camera differs from it in one field only.
        let mut doc = Document::new();
        let good = good_camera();
        doc.set_camera_state(good);
        doc.set_camera_state(bad);
        let now = doc.camera_state().expect("held camera");
        if (now.fov_deg, now.eye, now.target, now.up)
            != (good.fov_deg, good.eye, good.target, good.up)
        {
            failures.push(format!("{name}: the held camera was not kept: {now:?}"));
        }
        if let Some(e) = reopen_failure(&doc) {
            failures.push(format!("{name}: {e}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// A scene captures the camera it is given. A camera the loader would
/// refuse is not refused: the scene takes the held camera for each bad
/// field, and the saved file reopens. With nothing held, the scene is still
/// added and no camera is invented.
#[test]
fn add_and_update_scene_hold_the_last_good_camera_for_a_non_finite_one() {
    let mut failures = Vec::new();
    for (name, bad) in bad_cameras() {
        let mut doc = Document::new();
        doc.set_camera_state(good_camera());
        let added = doc.add_scene(None, SceneProps::ALL, Some(bad), None, None);
        let Ok(sid) = added else {
            failures.push(format!("add_scene {name}: refused"));
            continue;
        };
        let held = doc.camera_state().expect("held camera");
        let cam = doc.scenes().iter().find(|s| s.sid == sid).unwrap().camera;
        if !cam.is_some_and(|c| c.fov_deg.is_finite() && c.eye.x.is_finite()) {
            failures.push(format!("add_scene {name}: scene camera not usable"));
        }
        // Each bad camera differs from the held one in one field, so every
        // field of the scene's camera must equal the held value.
        if !cam.is_some_and(|c| {
            c.fov_deg == held.fov_deg
                && c.eye == held.eye
                && c.target == held.target
                && c.up == held.up
        }) {
            failures.push(format!(
                "add_scene {name}: held camera not taken: {cam:?} vs {held:?}"
            ));
        }
        if let Some(e) = reopen_failure(&doc) {
            failures.push(format!("add_scene {name}: saved file does not reopen: {e}"));
        }

        // Nothing held: no camera is invented; the scene is still added.
        let mut doc = Document::new();
        if doc
            .add_scene(None, SceneProps::ALL, Some(bad), None, None)
            .is_err()
        {
            failures.push(format!("add_scene (no held) {name}: refused"));
        }
        if let Some(e) = reopen_failure(&doc) {
            failures.push(format!("add_scene (no held) {name}: does not reopen: {e}"));
        }

        let mut doc = Document::new();
        let sid = doc
            .add_scene(None, SceneProps::ALL, Some(good_camera()), None, None)
            .expect("scene with a good camera");
        if doc
            .update_scene(sid, SceneProps::ALL, Some(bad), None)
            .is_err()
        {
            failures.push(format!("update_scene {name}: refused"));
        }
        if let Some(e) = reopen_failure(&doc) {
            failures.push(format!(
                "update_scene {name}: saved file does not reopen: {e}"
            ));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// `set_camera_state` replaces only the bad field with the held one.
#[test]
fn set_camera_state_keeps_the_held_value_of_only_the_bad_field() {
    let mut doc = Document::new();
    let good = good_camera();
    doc.set_camera_state(good);
    let moved = CameraState {
        eye: Point3::new(1.0, -6.0, 5.0),
        fov_deg: f64::NAN,
        ..good
    };
    doc.set_camera_state(moved);
    let now = doc.camera_state().expect("camera");
    assert_eq!(now.fov_deg, good.fov_deg, "the bad field is held");
    assert_eq!(now.eye, moved.eye, "the good field is taken");
    assert!(reopen_failure(&doc).is_none());
}

/// An imported working camera (a `.skp` with a NaN eye) is not stored with
/// nothing held (the camera stays unset); the imported document saves a file
/// that reopens.
#[test]
fn an_imported_non_finite_camera_is_not_kept_and_leaves_a_file_that_reopens() {
    let mut failures = Vec::new();
    for (name, bad) in bad_cameras() {
        let mut scene = empty_scene();
        scene.camera = Some(bad);
        let mut doc = Document::new();
        doc.ingest(scene, Vec::new()).expect("ingest");
        if doc.camera_state().is_some() {
            failures.push(format!("{name}: a non-finite camera was kept"));
        }
        if let Some(e) = reopen_failure(&doc) {
            failures.push(format!("{name}: {e}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

// ------------------------------------------------ imported attribute keys

/// `attr_set` refuses an empty key and so does the loader. An imported
/// dictionary holding one is refused at ingest like a namespace holding a
/// value Hew cannot store: the whole namespace is skipped and reported.
#[test]
fn ingest_skips_an_attribute_namespace_with_an_empty_key() {
    let mut entries = std::collections::BTreeMap::new();
    entries.insert(String::new(), AttrValue::Int(1));
    entries.insert("ok".to_string(), AttrValue::Int(2));
    let mut dict = AttrDict::new();
    dict.insert("my_plugin".to_string(), entries);
    let mut scene = empty_scene();
    scene.extra.attrs.push((ImportAttrTarget::Document, dict));
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, Vec::new()).expect("ingest");
    let failure = reopen_failure(&doc);
    assert!(failure.is_none(), "saved file does not reopen: {failure:?}");
    assert_eq!(
        report.skipped.len(),
        1,
        "the namespace with the empty key is skipped and reported"
    );
}

// ------------------------------------------------- imported tag segments

/// The loader refuses a guide or annotation tag path with an empty segment
/// (`rename_tag` refuses one with `InvalidTagPath`). An import carrying
/// one (a `.skp` layer in an unnamed folder) must not store it: the
/// imported document saves a file that reopens, with every guide and
/// annotation the live document showed.
#[test]
fn imported_guide_and_annotation_tags_with_an_empty_segment_leave_a_file_that_reopens() {
    let path = vec![String::new(), "Walls".to_string()];
    let mut scene = empty_scene();
    scene.tags.push(ImportTag {
        path: path.clone(),
        hidden: false,
    });
    scene.guides.push(ImportGuide::Point {
        position: Point3::ORIGIN,
        tags: vec![path.clone()],
    });
    scene.extra.annotations.push(Annotation::LinearDimension {
        a: Anchor {
            node: None,
            point: Point3::new(0.0, 0.0, 0.0),
        },
        b: Anchor {
            node: None,
            point: Point3::new(1.0, 0.0, 0.0),
        },
        offset: Vec3::new(0.0, 1.0, 0.0),
        plane: ground(),
        text_override: None,
    });
    scene.extra.annotation_tags.push(vec![path]);
    let mut doc = Document::new();
    doc.ingest(scene, Vec::new()).expect("ingest");
    let loaded = Document::load(&doc.save());
    let loaded = match loaded {
        Ok(d) => d,
        Err(e) => panic!("saved file does not reopen: {e}"),
    };
    assert_eq!(loaded.guide_ids().len(), doc.guide_ids().len());
    assert_eq!(loaded.annotation_ids().len(), doc.annotation_ids().len());
}

// --------------------------------------------------- update_annotation

fn linear_setup() -> (Document, kernel::AnnotationId, Anchor, Anchor, Plane) {
    let mut doc = Document::new();
    let a = Anchor {
        node: None,
        point: Point3::new(0.0, 0.0, 0.0),
    };
    let b = Anchor {
        node: None,
        point: Point3::new(1.0, 0.0, 0.0),
    };
    let plane = Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let id = doc
        .add_linear_dimension(a, b, Vec3::new(0.0, 1.0, 0.0), plane, None)
        .unwrap();
    (doc, id, a, b, plane)
}

/// `update_annotation` must refuse what `add_linear_dimension` refuses
/// (`DegenerateAnnotation`), leaving the document untouched, so an edit
/// can never make the file unopenable.
#[test]
fn update_annotation_refuses_what_add_linear_dimension_refuses() {
    type Make = fn(Anchor, Anchor, Plane) -> Annotation;
    let cases: [(&str, Make); 3] = [
        ("coincident anchors", |a, _, plane| {
            Annotation::LinearDimension {
                a,
                b: a,
                offset: Vec3::new(0.0, 1.0, 0.0),
                plane,
                text_override: None,
            }
        }),
        ("NaN offset", |a, b, plane| Annotation::LinearDimension {
            a,
            b,
            offset: Vec3::new(f64::NAN, 1.0, 0.0),
            plane,
            text_override: None,
        }),
        ("infinite anchor", |a, mut b, plane| {
            b.point.x = f64::INFINITY;
            Annotation::LinearDimension {
                a,
                b,
                offset: Vec3::new(0.0, 1.0, 0.0),
                plane,
                text_override: None,
            }
        }),
    ];
    let mut failures = Vec::new();
    for (name, make) in cases {
        let (mut doc, id, a, b, plane) = linear_setup();
        let before = doc.annotation(id).cloned();
        let r = doc.update_annotation(id, make(a, b, plane));
        if !matches!(r, Err(DocumentError::DegenerateAnnotation)) {
            failures.push(format!("{name}: expected DegenerateAnnotation, got {r:?}"));
        }
        if doc.annotation(id).cloned() != before {
            failures.push(format!("{name}: the annotation changed"));
        }
        if let Some(e) = reopen_failure(&doc) {
            failures.push(format!("{name}: saved file does not reopen: {e}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The same for a leader text: `add_leader_text` refuses a non-finite
/// anchor or offset.
#[test]
fn update_annotation_refuses_a_non_finite_leader_text() {
    let mut doc = Document::new();
    let anchor = Anchor {
        node: None,
        point: Point3::new(0.0, 0.0, 0.0),
    };
    let id = doc
        .add_leader_text(anchor, Vec3::new(1.0, 1.0, 0.0), "note".to_string())
        .expect("leader");
    let before = doc.annotation(id).cloned();
    let Some(Annotation::LeaderText { text, .. }) = before.clone() else {
        panic!("leader text");
    };
    let r = doc.update_annotation(
        id,
        Annotation::LeaderText {
            anchor,
            offset: Vec3::new(f64::NAN, 1.0, 0.0),
            text,
        },
    );
    assert!(
        matches!(r, Err(DocumentError::DegenerateAnnotation)),
        "expected DegenerateAnnotation, got {r:?}"
    );
    assert_eq!(doc.annotation(id).cloned(), before);
    let failure = reopen_failure(&doc);
    assert!(failure.is_none(), "{failure:?}");
}

/// The same for a radial dimension: `add_radial_dimension` refuses a
/// non-positive or non-finite radius and a non-finite leader direction.
#[test]
fn update_annotation_refuses_a_degenerate_radial_dimension() {
    let mut doc = Document::new();
    let anchor = Anchor {
        node: None,
        point: Point3::new(1.0, 0.0, 0.0),
    };
    let curve = CapturedCurve {
        center: Point3::ORIGIN,
        radius: 1.0,
        plane: ground(),
    };
    let id = doc
        .add_radial_dimension(
            anchor,
            RadialKind::Radius,
            curve,
            Vec3::new(1.0, 0.0, 0.0),
            None,
        )
        .expect("radial");
    let before = doc.annotation(id).cloned();
    let mut failures = Vec::new();
    for (name, radius, leader_dir) in [
        ("zero radius", 0.0, Vec3::new(1.0, 0.0, 0.0)),
        ("negative radius", -1.0, Vec3::new(1.0, 0.0, 0.0)),
        ("NaN radius", f64::NAN, Vec3::new(1.0, 0.0, 0.0)),
        ("NaN leader", 1.0, Vec3::new(f64::NAN, 0.0, 0.0)),
    ] {
        let r = doc.update_annotation(
            id,
            Annotation::RadialDimension {
                anchor,
                kind: RadialKind::Radius,
                curve: CapturedCurve { radius, ..curve },
                leader_dir,
                text_override: None,
            },
        );
        if !matches!(r, Err(DocumentError::DegenerateAnnotation)) {
            failures.push(format!("{name}: expected DegenerateAnnotation, got {r:?}"));
            // Put the good value back so the next case starts clean.
            doc.undo().expect("undo the accepted edit");
        }
        if doc.annotation(id).cloned() != before {
            failures.push(format!("{name}: the annotation changed"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

// --------------------------------------------------------- texture size

fn png_bytes() -> Vec<u8> {
    // Opaque to the kernel: the bytes are stored, never decoded.
    b"\x89PNG\r\n\x1a\n-not-decoded-".to_vec()
}

/// A texture tile size must be two finite positive lengths (`Texture`'s
/// documented contract; the writer turns a non-finite one into JSON
/// `null`, which the loader cannot read back). An import carrying one (a
/// `.skp` whose texture width is +inf reaches `ingest` this way) keeps the
/// texture with the unusable component clamped to 1 m, reports nothing
/// missing, and saves a file that reopens.
#[test]
fn an_imported_texture_with_an_unusable_world_size_is_clamped_to_one_meter() {
    let mut failures = Vec::new();
    for (name, size, want) in [
        ("+inf width", [f64::INFINITY, 3.0], [1.0, 3.0]),
        ("NaN height", [2.0, f64::NAN], [2.0, 1.0]),
        ("zero width", [0.0, 1.0], [1.0, 1.0]),
        ("negative height", [1.0, -2.0], [1.0, 1.0]),
    ] {
        let mut scene = empty_scene();
        scene.materials.push(Material::textured(
            "Tex",
            Rgba8::rgba(200, 100, 50, 255),
            Texture {
                image: png_bytes(),
                format: ImageFormat::Png,
                world_size: size,
            },
        ));
        let mut doc = Document::new();
        let (report, _) = doc.ingest(scene, Vec::new()).expect("ingest");
        if let Some(e) = reopen_failure(&doc) {
            failures.push(format!("{name}: saved file does not reopen: {e}"));
        }
        let mats: Vec<&Material> = doc.materials().iter().map(|(_, m)| m).collect();
        match mats.as_slice() {
            [m] => match m.texture.as_ref() {
                Some(t) if t.world_size == want => {}
                other => failures.push(format!("{name}: texture is {other:?}, want {want:?}")),
            },
            other => failures.push(format!(
                "{name}: expected one material, got {}",
                other.len()
            )),
        }
        if !report.textures_missing.is_empty() {
            failures.push(format!("{name}: reported missing"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// `add_material` stays infallible: an unusable size is stored as 1 m, the
/// saved file reopens, and a file already holding a zero size still loads
/// exactly as it was written.
#[test]
fn add_material_clamps_a_texture_size_and_a_stored_zero_size_still_loads() {
    let mut doc = Document::new();
    let id = doc.add_material(Material::textured(
        "Tex",
        Rgba8::rgba(255, 255, 255, 255),
        Texture {
            image: png_bytes(),
            format: ImageFormat::Png,
            world_size: [f64::NAN, f64::INFINITY],
        },
    ));
    let size = |d: &Document, id| d.material(id).unwrap().texture.as_ref().unwrap().world_size;
    assert_eq!(size(&doc, id), [1.0, 1.0]);
    let loaded = Document::load(&doc.save()).expect("reopens");
    let (lid, _) = loaded.materials().iter().next().unwrap();
    assert_eq!(size(&loaded, lid), [1.0, 1.0]);

    // A file written before the clamp: patch the saved size to zero.
    let bytes = doc.save();
    let patched = {
        use std::io::{Cursor, Read as _, Write as _};
        let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::<u8>::new()));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default());
        for i in 0..zip.len() {
            let mut e = zip.by_index(i).unwrap();
            let name = e.name().unwrap().to_string();
            let mut buf = Vec::new();
            e.read_to_end(&mut buf).unwrap();
            if name == "manifest.json" {
                let mut m: serde_json::Value = serde_json::from_slice(&buf).unwrap();
                let text = m.to_string();
                assert!(text.contains("\"world_size\""), "manifest key name");
                fn zero(v: &mut serde_json::Value) {
                    match v {
                        serde_json::Value::Object(o) => {
                            for (k, x) in o.iter_mut() {
                                if k == "world_size" {
                                    *x = serde_json::json!([0.0, 0.0]);
                                } else {
                                    zero(x);
                                }
                            }
                        }
                        serde_json::Value::Array(a) => a.iter_mut().for_each(zero),
                        _ => {}
                    }
                }
                zero(&mut m);
                buf = serde_json::to_vec_pretty(&m).unwrap();
            }
            out.start_file(&name, opts).unwrap();
            out.write_all(&buf).unwrap();
        }
        out.finish().unwrap().into_inner()
    };
    let loaded = Document::load(&patched).expect("a stored zero size still loads");
    let (lid, _) = loaded.materials().iter().next().unwrap();
    assert_eq!(size(&loaded, lid), [0.0, 0.0]);
}

/// A usable size passes through untouched and reports nothing.
#[test]
fn an_imported_texture_with_a_usable_world_size_is_kept() {
    let mut scene = empty_scene();
    let tex = Texture {
        image: png_bytes(),
        format: ImageFormat::Png,
        world_size: [0.5, 2.0],
    };
    scene.materials.push(Material::textured(
        "Tex",
        Rgba8::rgba(255, 255, 255, 255),
        tex.clone(),
    ));
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, Vec::new()).expect("ingest");
    assert!(report.textures_missing.is_empty());
    let (_, m) = doc.materials().iter().next().expect("material");
    assert_eq!(m.texture.as_ref(), Some(&tex));
    assert!(reopen_failure(&doc).is_none());
}

// ------------------------------------------------ annotation plane offset

/// A plane through a non-finite point has a finite unit normal and a
/// non-finite offset; the loader refuses it (`decode_plane`).
fn plane_with_offset(offset: f64) -> Plane {
    let p = Plane::from_point_normal(Point3::new(0.0, 0.0, offset), Vec3::new(0.0, 0.0, 1.0))
        .expect("the normal is fine");
    assert_eq!(p.offset().is_finite(), offset.is_finite());
    p
}

/// `add_linear_dimension` refuses a dimension plane the loader refuses,
/// as it refuses a non-finite anchor or offset.
#[test]
fn add_linear_dimension_refuses_a_non_finite_plane_offset() {
    let mut failures = Vec::new();
    for (name, off) in [("NaN offset", f64::NAN), ("+inf offset", f64::INFINITY)] {
        let mut doc = Document::new();
        let r = doc.add_linear_dimension(
            Anchor {
                node: None,
                point: Point3::new(0.0, 0.0, 0.0),
            },
            Anchor {
                node: None,
                point: Point3::new(1.0, 0.0, 0.0),
            },
            Vec3::new(0.0, 1.0, 0.0),
            plane_with_offset(off),
            None,
        );
        if !matches!(r, Err(DocumentError::DegenerateAnnotation)) {
            failures.push(format!("{name}: expected DegenerateAnnotation, got {r:?}"));
        }
        if let Some(e) = reopen_failure(&doc) {
            failures.push(format!("{name}: saved file does not reopen: {e}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The same for a radial dimension's captured circle plane.
#[test]
fn add_radial_dimension_refuses_a_non_finite_plane_offset() {
    let mut failures = Vec::new();
    for (name, off) in [("NaN offset", f64::NAN), ("-inf offset", f64::NEG_INFINITY)] {
        let mut doc = Document::new();
        let r = doc.add_radial_dimension(
            Anchor {
                node: None,
                point: Point3::new(1.0, 0.0, 0.0),
            },
            RadialKind::Radius,
            CapturedCurve {
                center: Point3::ORIGIN,
                radius: 1.0,
                plane: plane_with_offset(off),
            },
            Vec3::new(1.0, 0.0, 0.0),
            None,
        );
        if !matches!(r, Err(DocumentError::DegenerateAnnotation)) {
            failures.push(format!("{name}: expected DegenerateAnnotation, got {r:?}"));
        }
        if let Some(e) = reopen_failure(&doc) {
            failures.push(format!("{name}: saved file does not reopen: {e}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// `update_annotation` shares the add-time check, so it refuses the same
/// plane and leaves the annotation as it was.
#[test]
fn update_annotation_refuses_a_non_finite_plane_offset() {
    let (mut doc, id, a, b, _) = linear_setup();
    let before = doc.annotation(id).cloned();
    let r = doc.update_annotation(
        id,
        Annotation::LinearDimension {
            a,
            b,
            offset: Vec3::new(0.0, 2.0, 0.0),
            plane: plane_with_offset(f64::NAN),
            text_override: None,
        },
    );
    assert!(
        matches!(r, Err(DocumentError::DegenerateAnnotation)),
        "expected DegenerateAnnotation, got {r:?}"
    );
    assert_eq!(doc.annotation(id).cloned(), before);
    let failure = reopen_failure(&doc);
    assert!(failure.is_none(), "{failure:?}");
}

/// An imported dimension whose plane the loader refuses is skipped and
/// reported like any other degenerate imported annotation, and the
/// imported document saves a file that reopens.
#[test]
fn an_imported_dimension_with_a_non_finite_plane_offset_is_skipped() {
    let mut scene = empty_scene();
    scene.extra.annotations.push(Annotation::LinearDimension {
        a: Anchor {
            node: None,
            point: Point3::new(0.0, 0.0, 0.0),
        },
        b: Anchor {
            node: None,
            point: Point3::new(1.0, 0.0, 0.0),
        },
        offset: Vec3::new(0.0, 1.0, 0.0),
        plane: plane_with_offset(f64::INFINITY),
        text_override: None,
    });
    scene.extra.annotations.push(Annotation::RadialDimension {
        anchor: Anchor {
            node: None,
            point: Point3::new(1.0, 0.0, 0.0),
        },
        kind: RadialKind::Diameter,
        curve: CapturedCurve {
            center: Point3::ORIGIN,
            radius: 1.0,
            plane: plane_with_offset(f64::NAN),
        },
        leader_dir: Vec3::new(1.0, 0.0, 0.0),
        text_override: None,
    });
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, Vec::new()).expect("ingest");
    let failure = reopen_failure(&doc);
    assert!(failure.is_none(), "saved file does not reopen: {failure:?}");
    assert!(
        doc.annotation_ids().is_empty(),
        "neither annotation is stored"
    );
    assert_eq!(
        report.skipped.len(),
        2,
        "both are reported: {:?}",
        report
            .skipped
            .iter()
            .map(|m| (&m.name, &m.reason))
            .collect::<Vec<_>>()
    );
}

// ------------------------------------------------ imported section planes

/// What `set_section_plane` and the loader accept: finite, with a unit
/// normal.
fn section_is_valid(p: SectionPlaneState) -> bool {
    let finite = [p.origin.x, p.origin.y, p.origin.z]
        .into_iter()
        .chain([p.normal.x, p.normal.y, p.normal.z])
        .all(f64::is_finite);
    finite && (p.normal.length() - 1.0).abs() < 1e-6
}

fn bad_sections() -> Vec<(&'static str, SectionPlaneState)> {
    let good = SectionPlaneState {
        origin: Point3::ORIGIN,
        normal: Vec3::new(0.0, 0.0, 1.0),
        active: true,
    };
    vec![
        (
            "NaN origin",
            SectionPlaneState {
                origin: Point3::new(f64::NAN, 0.0, 0.0),
                ..good
            },
        ),
        (
            "+inf normal",
            SectionPlaneState {
                normal: Vec3::new(0.0, 0.0, f64::INFINITY),
                ..good
            },
        ),
        (
            "non-unit normal",
            SectionPlaneState {
                normal: Vec3::new(0.0, 0.0, 2.0),
                ..good
            },
        ),
    ]
}

/// `set_section_plane` refuses a non-finite or non-unit plane with
/// `InvalidSectionPlane`, and so does the loader. An import's own section
/// plane must not be stored unchecked: the imported document saves a file
/// that reopens.
#[test]
fn an_imported_invalid_section_plane_leaves_a_file_that_reopens() {
    let mut failures = Vec::new();
    for (name, bad) in bad_sections() {
        let mut scene = empty_scene();
        scene.section = Some(bad);
        let mut doc = Document::new();
        doc.ingest(scene, Vec::new()).expect("ingest");
        if let Some(e) = reopen_failure(&doc) {
            failures.push(format!("{name}: {e}"));
        }
        if doc.section_plane().is_some_and(|p| !section_is_valid(p)) {
            failures.push(format!("{name}: the invalid plane was stored"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The same for a section plane captured by an imported scene
/// (`ingest_scene`).
#[test]
fn an_imported_scene_with_an_invalid_section_plane_leaves_a_file_that_reopens() {
    let mut failures = Vec::new();
    for (name, bad) in bad_sections() {
        let mut scene = empty_scene();
        scene.scenes.push(ImportSceneRecipe {
            name: "View".to_string(),
            description: String::new(),
            camera: None,
            hidden_keys: None,
            hidden_tags: None,
            section: Some(Some(bad)),
            display: None,
            view_style: None,
            transition_s: None,
            delay_s: None,
        });
        let mut doc = Document::new();
        doc.ingest(scene, Vec::new()).expect("ingest");
        if let Some(e) = reopen_failure(&doc) {
            failures.push(format!("{name}: {e}"));
        }
        if doc
            .scenes()
            .iter()
            .any(|s| matches!(s.section, Some(Some(p)) if !section_is_valid(p)))
        {
            failures.push(format!("{name}: the invalid plane was stored on the scene"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
