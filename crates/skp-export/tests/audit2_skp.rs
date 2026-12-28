// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no document a user keeps is built here).
#![allow(clippy::disallowed_methods)]

//! What a document holds must reach the written `.skp` and come back.

use kernel::*;
use skp_export::{SkpSource, Target, WriteEnv, export, save};
use skpwright::{Model, Release};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

const R2017: Target = Target::Release(Release::R2017);

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

/// A unit cube with its low corner at (x, 0, 0).
fn add_box(doc: &mut Document, x: f64) -> ObjectId {
    let c = [
        p(x, 0., 0.),
        p(x + 1., 0., 0.),
        p(x + 1., 1., 0.),
        p(x, 1., 0.),
    ];
    let s = doc.add_sketch(Plane::from_polygon(&c[..3]).unwrap());
    for i in 0..4 {
        doc.sketch_mut(s)
            .unwrap()
            .add_segment(c[i], c[(i + 1) % 4])
            .unwrap();
    }
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, 1.0).unwrap().0
}

fn reopen(bytes: &[u8]) -> Document {
    open(bytes).0
}

fn open(bytes: &[u8]) -> (Document, SkpSource) {
    let out = skp_import::import(bytes).expect("imports");
    let prov = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc
        .ingest(out.scene, out.textures_missing)
        .expect("ingests");
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &prov, &report);
    (doc, src)
}

fn first_object(d: &Document) -> ObjectId {
    *d.live_object_ids().first().unwrap()
}

// SKP-5: a material named "" hashes like no material at all.
#[test]
fn painting_a_face_with_an_unnamed_material_is_saved_back() {
    let mut d = Document::new();
    add_box(&mut d, 0.0);
    let file = save(&d, R2017, env(), None).unwrap().export.bytes;
    let (mut d, src) = open(&file);
    let m = d.add_material(Material::solid(String::new(), Rgba8::rgba(255, 0, 0, 255)));
    let o = first_object(&d);
    let face = d.object(o).unwrap().faces().iter().next().unwrap().0;
    d.paint_face(o, face, Some(m)).unwrap();

    let out = save(&d, R2017, env(), Some(&src)).unwrap();
    let back = reopen(&out.export.bytes);
    let painted = back
        .object(first_object(&back))
        .unwrap()
        .faces()
        .iter()
        .filter(|(_, f)| f.material.is_some())
        .count();
    assert_eq!(painted, 1, "painted faces after save back and reopen");
}

// SKP-7: the linked mark is written but the reader drops it.
#[test]
fn a_linked_set_reopens_as_a_linked_set() {
    let mut doc = Document::new();
    let o = add_box(&mut doc, 0.0);
    let (def, _, _) = doc.wrap_linked(NodeId::Object(o)).unwrap();
    assert!(doc.is_linked_set(def));
    let out = export(&doc, Target::ByContent, env()).unwrap();
    let back = reopen(&out.bytes);
    let ids = back.component_ids();
    assert_eq!(ids.len(), 1);
    assert!(
        back.is_linked_set(ids[0]),
        "reopened as an ordinary component named {:?}",
        back.component_name(ids[0])
    );
}

// SKP-8: only Objects' circles are registered as dimension sites.
#[test]
fn a_diameter_dimension_on_an_unextruded_circle_is_written() {
    let mut doc = Document::new();
    let plane = Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let c = p(2.0, 1.0, 0.0);
    let r = 0.5;
    let s = doc.add_sketch(plane);
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        sk.begin_curve_with(CurveGeom {
            center: c,
            radius: r,
        })
        .unwrap();
        let at = |i: usize| {
            let t = std::f64::consts::TAU * (i % 24) as f64 / 24.0;
            p(c.x + r * t.cos(), c.y + r * t.sin(), 0.0)
        };
        for i in 0..24 {
            sk.add_segment(at(i), at(i + 1)).unwrap();
        }
        sk.end_curve();
    }
    doc.end_sketch_gesture(s).unwrap();
    doc.add_radial_dimension(
        Anchor {
            node: None,
            point: p(c.x + r, c.y, 0.0),
        },
        RadialKind::Diameter,
        CapturedCurve {
            center: c,
            radius: r,
            plane,
        },
        Vec3::new(1.0, 0.0, 0.0),
        None,
    )
    .unwrap();
    for target in [R2017, Target::ByContent] {
        let out = export(&doc, target, env()).unwrap();
        let m = Model::parse(&out.bytes).unwrap();
        assert_eq!(
            m.radial_dimensions.len(),
            1,
            "{target:?}: radial dimensions in the file; notes {:?}",
            out.simplified
        );
    }
}

// SKP-9: only placed definitions are written, and the notes say so.
#[test]
fn a_component_with_no_placements_is_reported_as_left_out() {
    const NOTE: &str = "components with no copies in the model are not kept in a SketchUp file";
    let mut doc = Document::new();
    let o = add_box(&mut doc, 0.0);
    let (_, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let placed = export(&doc, Target::ByContent, env()).unwrap();
    assert!(!placed.simplified.iter().any(|n| n == NOTE));
    let (mut opened, src) = open(&placed.bytes);

    doc.delete_node(NodeId::Instance(inst)).unwrap();
    assert_eq!(doc.component_ids().len(), 1);
    let out = export(&doc, Target::ByContent, env()).unwrap();
    assert!(
        out.simplified.iter().any(|n| n == NOTE),
        "{:?}",
        out.simplified
    );

    // Saved back over a file that has the component, it stays in the file.
    let inst = opened.instance_ids()[0];
    opened.delete_node(NodeId::Instance(inst)).unwrap();
    let out = save(&opened, Target::ByContent, env(), Some(&src)).unwrap();
    assert!(!out.export.simplified.iter().any(|n| n == NOTE));
    let kept = Model::parse(&out.export.bytes).unwrap();
    assert!(
        kept.definitions
            .iter()
            .any(|d| d.kind == skpwright::DefinitionKind::Component)
    );
}

// SKP-10: an Object's own drawing was written loose in the model.
#[test]
fn a_line_drawn_on_a_grouped_solid_still_belongs_to_it_after_reopen() {
    let mut doc = Document::new();
    let o = add_box(&mut doc, 0.0);
    doc.group_nodes(&[NodeId::Object(o)]).unwrap();
    let up = Vec3::new(0.0, 0.0, 1.0);
    let top = Plane::from_point_normal(p(0.0, 0.0, 1.0), up).unwrap();
    doc.begin_draft(top, None, &[o], "Line").unwrap();
    doc.draft_sketch_mut()
        .unwrap()
        .add_segment(p(0.25, 0.25, 1.0), p(0.75, 0.6, 1.0))
        .unwrap();
    let (rep, _) = doc.end_draft().unwrap();
    assert_eq!(doc.sketch_owner_object(rep.sketches[0]), Some(o));

    let out = export(&doc, R2017, env()).unwrap();
    let back = reopen(&out.bytes);
    assert!(
        back.sketch_ids()
            .iter()
            .any(|&s| back.sketch_owner_object(s).is_some()),
        "no reopened drawing belongs to the solid ({} free sketches); notes {:?}",
        back.sketch_ids().len(),
        out.simplified
    );
}

// SKP-12: a file may number an entity at the top of the u32 range.
#[test]
fn saving_back_a_file_with_a_persistent_id_near_the_maximum_keeps_ids_unique() {
    let mut d = Document::new();
    let o = add_box(&mut d, 0.0);
    d.group_nodes(&[NodeId::Object(o)]).unwrap();
    let file = export(&d, R2017, env()).unwrap().bytes;
    let mut m = Model::parse(&file).unwrap();
    let placed = m
        .geometry
        .iter_mut()
        .flat_map(|r| r.placed.iter_mut())
        .next()
        .expect("a placement");
    placed.pid = u32::MAX - 1;
    let file = skpwright::StreamDocument::from_model_with(
        &m,
        Release::R2017,
        skpwright::WriteEnv {
            unix_time: 1_800_000_000,
            seed: 11,
        },
    )
    .unwrap()
    .write();

    let (mut d, src) = open(&file);
    add_box(&mut d, 3.0);
    let out = save(&d, R2017, env(), Some(&src)).unwrap();
    let m = Model::parse(&out.export.bytes).unwrap();
    let pids: Vec<u32> = m
        .geometry
        .iter()
        .flat_map(|r| r.placed.iter().map(|p| p.pid))
        .collect();
    let unique: std::collections::BTreeSet<u32> = pids.iter().copied().collect();
    assert!(!unique.contains(&0), "a zero id in {pids:?}");
    assert_eq!(unique.len(), pids.len(), "repeated ids in {pids:?}");
    assert_eq!(reopen(&out.export.bytes).live_object_ids().len(), 2);
}

/// A box whose top face has one texture on its front and another of the
/// same tile size on its back, with `frame` as the face's frame.
fn two_sided_panel(frame: Option<UvFrame>) -> Document {
    let tex = |name: &str, shade: u8| {
        let mut image = Vec::new();
        {
            let mut e = png::Encoder::new(&mut image, 2, 2);
            e.set_color(png::ColorType::Rgb);
            e.set_depth(png::BitDepth::Eight);
            let mut w = e.write_header().unwrap();
            w.write_image_data(&[shade, 0, 0, 0, shade, 0, 0, 0, shade, 255, 255, 255])
                .unwrap();
        }
        Material::textured(
            name.to_string(),
            Rgba8::rgba(255, 255, 255, 255),
            Texture {
                image,
                format: ImageFormat::Png,
                // Both sides share one tile size, so one frame places
                // both textures identically.
                world_size: [0.254, 0.508],
            },
        )
    };
    let mut mesh = MeshRecipe {
        name: "Panel".to_string(),
        positions: vec![
            p(0., 0., 0.),
            p(1., 0., 0.),
            p(1., 1., 0.),
            p(0., 1., 0.),
            p(0., 0., 1.),
            p(1., 0., 1.),
            p(1., 1., 1.),
            p(0., 1., 1.),
        ],
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![NO_MATERIAL; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    };
    mesh.face_materials[1] = 0;
    mesh.extra.face_back_materials = vec![NO_MATERIAL; 6];
    mesh.extra.face_back_materials[1] = 1;
    mesh.face_uv_frames[1] = frame;
    let mut d = Document::new();
    d.ingest(
        ImportScene {
            materials: vec![tex("Front", 200), tex("Back", 60)],
            defs: Vec::new(),
            roots: vec![ImportNode::Mesh(mesh)],
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            geo: None,
            extra: Default::default(),
        },
        Vec::new(),
    )
    .unwrap();
    d
}

/// Both sides of the one placed face of `d`'s export lie alike.
fn assert_sides_lie_alike(d: &Document) {
    let out = export(d, R2017, env()).unwrap();
    let m = Model::parse(&out.bytes).unwrap();
    let t = m
        .geometry
        .iter()
        .flat_map(|r| r.mesh.faces.iter())
        .find_map(|f| f.texture.as_ref())
        .expect("the textured face has a placement");
    let close = t
        .front
        .iter()
        .zip(&t.back)
        .all(|(a, b)| (a - b).abs() < 1e-9);
    assert!(
        close,
        "back texture placement {:?}, front {:?}",
        t.back, t.front
    );
}

// SKP-17: a textured back gets no placement of its own.
#[test]
fn a_textured_back_face_is_written_with_its_texture_position() {
    assert_sides_lie_alike(&two_sided_panel(Some(UvFrame {
        s: Vec3::new(1.0 / 0.254, 0.0, 0.0),
        t: Vec3::new(0.0, 1.0 / 0.508, 0.0),
        u0: 0.25,
        v0: 0.5,
    })));
}

/// Without a frame both sides lie by the Object's texture axes, wherever it
/// was turned to.
#[test]
fn a_textured_back_without_a_frame_is_written_on_the_solids_own_axes() {
    let mut d = two_sided_panel(None);
    let turn = Transform::rotation(Vec3::new(1.0, 2.0, 3.0), 0.7)
        .unwrap()
        .then(&Transform::translation(Vec3::new(0.1, 0.2, 0.3)));
    let o = first_object(&d);
    d.transform_object(o, &turn).unwrap();
    assert_sides_lie_alike(&d);
}
