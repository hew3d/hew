// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no document a user keeps is built here).
#![allow(clippy::disallowed_methods)]

//! Beside `audit2_skp.rs`: a linked set stays one through saves over its own
//! file, a radius dimension finds its circle wherever it is drawn, a painted
//! back keeps its texture position beside any front, and a base paint named
//! "" is saved back.

mod common;

use kernel::*;
use skp_export::{SkpSource, Target, WriteEnv, export, save};
use skpwright::{Model, Release};

const R2017: Target = Target::Release(Release::R2017);

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn ground() -> Plane {
    Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap()
}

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

// ── Linked sets ───────────────────────────────────────────────────────────

/// (linked, name) of each definition.
fn sets(doc: &Document) -> Vec<(bool, Option<String>)> {
    let mut out: Vec<_> = doc
        .component_ids()
        .into_iter()
        .map(|c| {
            (
                doc.is_linked_set(c),
                doc.component_name(c).map(str::to_string),
            )
        })
        .collect();
    out.sort();
    out
}

#[test]
fn linked_sets_and_components_stay_what_they_are_over_saves() {
    for target in [Target::ByContent, R2017] {
        let mut doc = Document::new();
        let a = add_box(&mut doc, 0.0);
        doc.wrap_linked(NodeId::Object(a)).unwrap();
        let b = add_box(&mut doc, 3.0);
        doc.make_component(&[NodeId::Object(b)]).unwrap();
        let first = save(&doc, target, env(), None).unwrap();
        let (mut d, src) = open(&first.export.bytes);
        let linked: Vec<_> = sets(&d).into_iter().filter(|s| s.0).collect();
        assert_eq!(linked, [(true, None)], "{target:?}: {:?}", sets(&d));
        assert_eq!(sets(&d).len(), 2);

        // Over its own file, untouched and with the set rewritten.
        let set = d
            .component_ids()
            .into_iter()
            .find(|&c| d.is_linked_set(c))
            .unwrap();
        d.place_instance(set, Transform::translation(Vec3::new(0.0, 4.0, 0.0)))
            .unwrap();
        let red = d.add_material(Material::solid("Red", Rgba8::rgba(200, 0, 0, 255)));
        let NodeId::Object(o) = d.def_member_nodes(set).unwrap()[0] else {
            panic!("the set's solid")
        };
        d.set_object_material(o, Some(red)).unwrap();
        let second = save(&d, target, env(), Some(&src)).unwrap();
        let (back, _) = open(&second.export.bytes);
        assert_eq!(sets(&back), sets(&d), "{target:?}");
    }
}

/// A plain component keeps the name Hew gave it in the file: only a linked
/// set gives the placeholder up.
#[test]
fn a_plain_component_is_not_read_as_a_linked_set() {
    let mut doc = Document::new();
    let o = add_box(&mut doc, 0.0);
    doc.make_component(&[NodeId::Object(o)]).unwrap();
    let out = export(&doc, Target::ByContent, env()).unwrap();
    let (back, _) = open(&out.bytes);
    assert!(sets(&back).iter().all(|s| !s.0));
}

// ── Radius dimensions ─────────────────────────────────────────────────────

const C: Point3 = Point3 {
    x: 2.0,
    y: 1.0,
    z: 0.0,
};
const R: f64 = 0.5;

fn draw_circle(doc: &mut Document) -> SketchId {
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).unwrap();
    let sk = doc.sketch_mut(s).unwrap();
    sk.begin_curve_with(CurveGeom {
        center: C,
        radius: R,
    })
    .unwrap();
    let at = |i: usize| {
        let t = std::f64::consts::TAU * (i % 24) as f64 / 24.0;
        p(C.x + R * t.cos(), C.y + R * t.sin(), 0.0)
    };
    for i in 0..24 {
        sk.add_segment(at(i), at(i + 1)).unwrap();
    }
    sk.end_curve();
    doc.end_sketch_gesture(s).unwrap();
    s
}

fn dimension(doc: &mut Document) {
    doc.add_radial_dimension(
        Anchor {
            node: None,
            point: p(C.x + R, C.y, 0.0),
        },
        RadialKind::Diameter,
        CapturedCurve {
            center: C,
            radius: R,
            plane: ground(),
        },
        Vec3::new(1.0, 0.0, 0.0),
        None,
    )
    .unwrap();
}

/// The one radius dimension of the file names an edge that is in the list
/// the dimension is in, on the measured circle.
fn check_dimension(bytes: &[u8], what: &str) {
    let m = Model::parse(bytes).unwrap();
    assert_eq!(m.radial_dimensions.len(), 1, "{what}");
    let d = &m.radial_dimensions[0];
    let run = m
        .geometry
        .iter()
        .find(|r| r.def_index == d.def_index)
        .unwrap();
    let e = run
        .mesh
        .edges
        .iter()
        .find(|e| Some(e.pid) == d.edge)
        .unwrap_or_else(|| panic!("{what}: no edge {:?}", d.edge));
    let arc = run.curves[e.curve.expect("a curve") as usize]
        .arc
        .as_ref()
        .expect("an arc");
    assert!((arc.radius_m - R).abs() < 1e-6, "{what}");
    let (back, _) = open(bytes);
    assert_eq!(back.annotation_ids().len(), 1, "{what}: after a reopen");
}

#[test]
fn a_dimension_on_a_drawn_circle_is_written_to_every_release() {
    let mut doc = Document::new();
    draw_circle(&mut doc);
    dimension(&mut doc);
    for target in common::all_targets() {
        let out = export(&doc, target, env()).unwrap();
        check_dimension(&out.bytes, &format!("{target:?}"));
        assert!(
            !out.simplified.iter().any(|n| n.contains("kept for Hew")),
            "{target:?}: {:?}",
            out.simplified
        );
    }
}

/// The circle comes from the file and stays its record; the dimension is new.
#[test]
fn a_dimension_added_to_an_opened_circle_is_saved_back() {
    for target in [Target::ByContent, R2017] {
        let mut doc = Document::new();
        draw_circle(&mut doc);
        let file = save(&doc, target, env(), None).unwrap();
        let (mut d, src) = open(&file.export.bytes);
        dimension(&mut d);
        let out = save(&d, target, env(), Some(&src)).unwrap();
        check_dimension(&out.export.bytes, &format!("{target:?}"));

        // And stays one through a save after more drawing.
        let s = d.add_sketch(ground());
        d.sketch_mut(s)
            .unwrap()
            .add_segment(p(8.0, 0.0, 0.0), p(9.0, 0.0, 0.0))
            .unwrap();
        let again = save(&d, target, env(), Some(&out.source)).unwrap();
        check_dimension(&again.export.bytes, &format!("{target:?}, again"));
    }
}

/// The solid the dimension measures is left as the file has it by the second
/// save, and the dimension stays: loose, in a group, and with its solid
/// changed.
#[test]
fn a_dimension_on_a_solid_stays_through_saves_to_any_release() {
    for grouped in [false, true] {
        let mut doc = Document::new();
        let s = draw_circle(&mut doc);
        let r = doc.extrudable_regions(s).unwrap()[0];
        let solid = doc.extrude_region(s, r, 1.0).unwrap().0;
        if grouped {
            let other = add_box(&mut doc, 7.0);
            doc.group_nodes(&[NodeId::Object(solid), NodeId::Object(other)])
                .unwrap();
        }
        dimension(&mut doc);
        for target in common::all_targets() {
            let what = format!("{target:?}, grouped: {grouped}");
            let one = save(&doc, target, env(), None).unwrap();
            check_dimension(&one.export.bytes, &what);
            let two = save(&doc, target, env(), Some(&one.source)).unwrap();
            check_dimension(&two.export.bytes, &format!("{what}, again"));
            let three = save(&doc, target, env(), Some(&two.source)).unwrap();
            check_dimension(&three.export.bytes, &format!("{what}, a third time"));
        }
    }
}

/// The model names an edge of an arc only for a dimension on it. (The writer
/// numbers every other entity itself.)
#[test]
fn an_arc_no_dimension_measures_gets_no_ids() {
    let named = |doc: &Document| {
        let m = skp_export::author(doc).model;
        let edges = m.geometry.iter().flat_map(|r| &r.mesh.edges);
        edges.filter(|e| e.curve.is_some() && e.pid != 0).count()
    };
    let mut doc = Document::new();
    let s = draw_circle(&mut doc);
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, 1.0).unwrap();
    assert_eq!(named(&doc), 0);
    dimension(&mut doc);
    assert_eq!(named(&doc), 1);
}

/// A circle drawn in a group is an arc of that group's list.
#[test]
fn a_dimension_on_a_circle_of_a_group_is_written() {
    let n = Vec3::new(0.0, 0.0, 1.0);
    let ring: Vec<Point3> = (0..24)
        .map(|i| {
            let t = std::f64::consts::TAU * f64::from(i) / 24.0;
            p(C.x + R * t.cos(), C.y + R * t.sin(), 0.0)
        })
        .collect();
    let mut src = Document::new();
    let a = add_box(&mut src, 5.0);
    let b = add_box(&mut src, 7.0);
    src.group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let mut doc = src;
    let g = doc.group_ids()[0];
    doc.open_group_session(g).unwrap();
    let plane = Plane::from_point_normal(Point3::ORIGIN, n).unwrap();
    doc.begin_draft(plane, None, &[], "Circle").unwrap();
    let sk = doc.draft_sketch_mut().unwrap();
    sk.begin_curve_with(CurveGeom {
        center: C,
        radius: R,
    })
    .unwrap();
    for i in 0..24 {
        sk.add_segment(ring[i], ring[(i + 1) % 24]).unwrap();
    }
    sk.end_curve();
    doc.end_draft().unwrap();
    doc.close_group_session().unwrap();
    assert!(
        doc.sketch_ids()
            .iter()
            .any(|&s| doc.sketch_owner_group(s).is_some()),
        "the circle is the group's"
    );
    dimension(&mut doc);
    for target in [Target::ByContent, R2017] {
        let out = export(&doc, target, env()).unwrap();
        check_dimension(&out.bytes, &format!("{target:?}"));
        let m = Model::parse(&out.bytes).unwrap();
        assert!(m.radial_dimensions[0].def_index.is_some());
    }
}

// ── A painted back ────────────────────────────────────────────────────────

fn png2() -> Vec<u8> {
    let mut image = Vec::new();
    let mut e = png::Encoder::new(&mut image, 2, 2);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    let mut w = e.write_header().unwrap();
    w.write_image_data(&[9, 0, 0, 0, 9, 0, 0, 0, 9, 255, 255, 255])
        .unwrap();
    drop(w);
    image
}

/// A solid front keeps no texture position of its own; the back's is
/// written from the face's frame in the back's tile size.
#[test]
fn a_textured_back_keeps_its_position_beside_a_plain_or_unpainted_front() {
    let size = [0.254, 0.508];
    let frame = UvFrame {
        s: Vec3::new(1.0 / size[0], 0.0, 0.0),
        t: Vec3::new(0.0, 1.0 / size[1], 0.0),
        u0: 0.25,
        v0: 0.5,
    };
    for front in [Some(0u32), None] {
        let mut mesh = MeshRecipe {
            name: "Panel".to_string(),
            positions: vec![p(0., 0., 0.), p(1., 0., 0.), p(1., 1., 0.), p(0., 1., 0.)],
            faces: vec![vec![0, 1, 2, 3]],
            face_materials: vec![front.unwrap_or(NO_MATERIAL)],
            face_uv_frames: vec![Some(frame)],
            face_holes: vec![Vec::new()],
            base_material: NO_MATERIAL,
            tags: Vec::new(),
            extra: Default::default(),
        };
        mesh.extra.face_back_materials = vec![1];
        let mut d = Document::new();
        d.ingest(
            ImportScene {
                materials: vec![
                    Material::solid("Front", Rgba8::rgba(1, 2, 3, 255)),
                    Material::textured(
                        "Back".to_string(),
                        Rgba8::rgba(255, 255, 255, 255),
                        Texture {
                            image: png2(),
                            format: ImageFormat::Png,
                            world_size: size,
                        },
                    ),
                ],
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
        for target in [Target::ByContent, R2017] {
            let out = export(&d, target, env()).unwrap();
            let m = Model::parse(&out.bytes).unwrap();
            let f = m
                .geometry
                .iter()
                .flat_map(|r| r.mesh.faces.iter())
                .find(|f| f.back_material.is_some_and(|b| b != 0))
                .expect("a painted back");
            let x = f
                .uv_xform(skpwright::Side::Back, (10.0, 20.0))
                .expect("a placement");
            for q in [p(0., 0., 0.), p(1., 0., 0.), p(1., 1., 0.)] {
                let (got, want) = (x.apply([q.x, q.y, q.z]), frame.apply(q));
                assert!(
                    (got[0] - want[0]).abs() < 1e-9 && (got[1] - want[1]).abs() < 1e-9,
                    "{target:?}, front {front:?}: {got:?}, want {want:?}"
                );
            }
        }
    }
}

/// A panel at z = 0.5 with a textured back placed by `frame`, its front
/// painted `own` (0 plain, 1 the back's texture's twin) and its Object `base`.
fn panel(own: u32, base: u32, frame: Option<UvFrame>) -> Document {
    let mut mesh = MeshRecipe {
        name: "Panel".to_string(),
        positions: vec![
            p(0., 0., 0.5),
            p(1., 0., 0.5),
            p(1., 1., 0.5),
            p(0., 1., 0.5),
        ],
        faces: vec![vec![0, 1, 2, 3]],
        face_materials: vec![own],
        face_uv_frames: vec![frame],
        face_holes: vec![Vec::new()],
        base_material: base,
        tags: Vec::new(),
        extra: Default::default(),
    };
    mesh.extra.face_back_materials = vec![1];
    let mut d = Document::new();
    d.ingest(
        ImportScene {
            materials: vec![
                Material::solid("Front", Rgba8::rgba(1, 2, 3, 255)),
                Material::textured(
                    "Back".to_string(),
                    Rgba8::rgba(255, 255, 255, 255),
                    Texture {
                        image: png2(),
                        format: ImageFormat::Png,
                        world_size: [0.254, 0.508],
                    },
                ),
            ],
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

/// A face has one frame in Hew: with no texture in front, the back's
/// position in the file is it, whatever paints the front.
#[test]
fn a_textured_back_reopens_where_it_was_beside_any_front() {
    let frame = UvFrame {
        s: Vec3::new(3.0, 1.0, 0.0),
        t: Vec3::new(-0.5, 2.0, 0.0),
        u0: 0.25,
        v0: 0.5,
    };
    let fronts = [
        ("plain", 0, NO_MATERIAL),
        ("unpainted", NO_MATERIAL, NO_MATERIAL),
        ("plain by the Object", NO_MATERIAL, 0),
    ];
    for (what, own, base) in fronts {
        let d = panel(own, base, Some(frame));
        for target in [Target::ByContent, R2017] {
            let out = export(&d, target, env()).unwrap();
            let (back, _) = open(&out.bytes);
            let ob = back.object(back.live_object_ids()[0]).unwrap();
            let f = ob.faces().values().next().unwrap();
            assert!(f.back_material.is_some(), "{what}, {target:?}");
            let got = f
                .uv_frame
                .unwrap_or_else(|| panic!("{what}, {target:?}: no position"));
            for q in [p(0., 0., 0.5), p(1., 0., 0.5), p(1., 1., 0.5)] {
                let (a, b) = (got.apply(q), frame.apply(q));
                assert!(
                    (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6,
                    "{what}, {target:?}: {a:?}, want {b:?}"
                );
            }
        }
    }
}

// ── A material named "" ───────────────────────────────────────────────────

/// The Object's own paint, in a group, where the file's record would
/// otherwise be put back.
#[test]
fn a_base_paint_with_an_empty_name_is_saved_back() {
    let mut d = Document::new();
    let (a, b) = (add_box(&mut d, 0.0), add_box(&mut d, 3.0));
    d.group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let file = save(&d, R2017, env(), None).unwrap().export.bytes;
    let (mut d, src) = open(&file);
    let m = d.add_material(Material::solid(String::new(), Rgba8::rgba(255, 0, 0, 255)));
    let o = d.live_object_ids()[0];
    d.set_object_material(o, Some(m)).unwrap();
    let out = save(&d, R2017, env(), Some(&src)).unwrap();
    let (back, _) = open(&out.export.bytes);
    let painted = back
        .live_object_ids()
        .into_iter()
        .filter(|&o| {
            let ob = back.object(o).unwrap();
            ob.faces().iter().any(|(f, _)| {
                let (own, base) = back.face_material_pair(o, f).unwrap();
                own.or(base).is_some()
            })
        })
        .count();
    assert_eq!(painted, 1);
}
