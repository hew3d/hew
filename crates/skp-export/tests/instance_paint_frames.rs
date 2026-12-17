// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no document a user keeps is built here).
#![allow(clippy::disallowed_methods)]

//! Ruling d1: a textured placement paint, read back from a .skp, draws with
//! SketchUp's own default frame.
//!
//! SketchUp draws a face that only inherits a textured paint with a fixed
//! frame of its own, a function of the face's normal in definition space
//! (frame-facts section 1: +Z u=+X v=+Y, -Z u=-X v=+Y, +X u=+Y v=+Z,
//! -X u=-Y v=+Z, +Y u=-X v=+Z, -Y u=+X v=+Z; u = (p . u_axis) / tile, origin
//! at the definition's origin). Hew's default is `plane_basis`, which turns
//! every one of those frames. The importer writes SketchUp's frame as
//! per-corner UVs where it keeps the paint as an instance material:
//!
//! * case 1 (clause 1): every textured placement paint of the definition has
//!   one tile size: one shared definition, instance materials, the frame on
//!   each face with no material and no face texture of its own;
//! * case 2 (clause 2): textured paints of different tile sizes: one
//!   definition per distinct paint, the paint on the faces, the frame baked
//!   into each copy, no instance material (what main does);
//! * clause 3: solid-color placement paints never force a split and never
//!   block case 1.
//!
//! The source files are written by the exporter from a Hew document (two
//! placements of one box, each painted), which is the one way to get a
//! textured instance paint over unpainted faces with a chosen tile size.

use kernel::{
    Document, ImageFormat, InstanceId, Material, MaterialId, NodeId, ObjectId, Plane, Point3,
    Rgba8, Texture, Transform, Vec3,
};
use skp_export::{Target, WriteEnv, export};

// Hew's meters throughout. Sizes in meters, deliberately not round in inches.
const SIZE_A: f64 = 0.5;
const SIZE_B: f64 = 0.8;

fn open(bytes: &[u8]) -> Document {
    let out = skp_import::import(bytes).expect("imports");
    let mut doc = Document::new();
    doc.ingest(out.scene, out.textures_missing)
        .expect("ingests");
    doc.forget_history().unwrap();
    doc
}

fn png_bytes(seed: u8) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, 2, 2);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().unwrap();
        w.write_image_data(&[seed, 0, 0, 0, seed, 0, 0, 0, seed, 255 - seed, 255, 255])
            .unwrap();
    }
    out
}

fn tex(doc: &mut Document, name: &str, size: f64, seed: u8) -> MaterialId {
    doc.add_material(Material::textured(
        name.to_string(),
        Rgba8::rgba(255, 255, 255, 255),
        Texture {
            image: png_bytes(seed),
            format: ImageFormat::Png,
            world_size: [size, size],
        },
    ))
}

fn solid(doc: &mut Document, name: &str, r: u8) -> MaterialId {
    doc.add_material(Material::solid(
        name.to_string(),
        Rgba8::rgba(r, 20, 20, 255),
    ))
}

fn boxed() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let c = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.3, 0.0, 0.0),
        Point3::new(1.3, 0.7, 0.0),
        Point3::new(0.0, 0.7, 0.0),
    ];
    let s = doc.add_sketch(Plane::from_polygon(&c[..3]).unwrap());
    for i in 0..4 {
        doc.sketch_mut(s)
            .unwrap()
            .add_segment(c[i], c[(i + 1) % 4])
            .unwrap();
    }
    let r = doc.extrudable_regions(s).unwrap()[0];
    let (id, _) = doc.extrude_region(s, r, 0.9).unwrap();
    (doc, id)
}

/// One box as a component placed twice, copy 1 painted `a`, copy 2 `b`.
fn pair(
    paint: impl FnOnce(&mut Document) -> (MaterialId, MaterialId),
) -> (Document, [InstanceId; 2], ObjectId) {
    let (mut doc, id) = boxed();
    let (def, first, _) = doc.make_component(&[NodeId::Object(id)]).unwrap();
    let (second, _) = doc
        .place_instance(def, Transform::translation(Vec3::new(3.0, 0.0, 0.0)))
        .unwrap();
    let (a, b) = paint(&mut doc);
    doc.set_instance_material(first, Some(a)).unwrap();
    doc.set_instance_material(second, Some(b)).unwrap();
    (doc, [first, second], id)
}

fn written(doc: &Document) -> Vec<u8> {
    export(doc, Target::ByContent, WriteEnv::system())
        .unwrap()
        .bytes
}

// ── Reading a reopened document ────────────────────────────────────────

/// One rendered corner of a member Object, in definition space.
struct Corner {
    pos: [f64; 3],
    normal: [i64; 3],
    uv: [f64; 2],
}

/// The members' corners as the viewport draws them for `inst`: positions in
/// the definition's own frame (no pose), the paint through the same
/// tessellator call.
fn corners(doc: &Document, inst: InstanceId) -> Vec<Corner> {
    let def = doc.instance_def(inst).unwrap();
    let mut out = Vec::new();
    for n in doc.def_member_nodes(def).unwrap() {
        let NodeId::Object(o) = n else { continue };
        let m = tessellate::tessellate_with(
            doc.object(o).unwrap(),
            doc.materials(),
            doc.inherited_material(&[inst]),
        )
        .unwrap();
        for k in 0..m.positions.len() / 3 {
            out.push(Corner {
                pos: [0, 1, 2].map(|d| m.positions[3 * k + d] as f64),
                normal: [0, 1, 2].map(|d| m.normals[3 * k + d].round() as i64),
                uv: [m.uvs[2 * k] as f64, m.uvs[2 * k + 1] as f64],
            });
        }
    }
    out
}

/// SketchUp's default frame axes for an axis normal (frame-facts section 1).
fn axes(n: [i64; 3]) -> ([f64; 3], [f64; 3]) {
    match n {
        [0, 0, 1] => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        [0, 0, -1] => ([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        [1, 0, 0] => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        [-1, 0, 0] => ([0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
        [0, 1, 0] => ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        [0, -1, 0] => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        other => panic!("not an axis normal: {other:?}"),
    }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn same_mod_1(a: f64, b: f64) -> bool {
    let d = a - b;
    (d - d.round()).abs() < 1e-5
}

/// Every corner of `cs` carries SketchUp's default frame at tile `size`,
/// for each of the six axis normals (whole tiles allowed).
fn assert_sketchup_frame(cs: &[Corner], size: f64, what: &str) {
    assert!(cs.len() >= 24, "{what}: all six faces drawn");
    let mut seen = std::collections::BTreeSet::new();
    for c in cs {
        seen.insert(c.normal);
        let (ua, va) = axes(c.normal);
        let want = [dot(c.pos, ua) / size, dot(c.pos, va) / size];
        assert!(
            same_mod_1(c.uv[0], want[0]) && same_mod_1(c.uv[1], want[1]),
            "{what}: normal {:?} corner {:.4?}: drawn uv {:.5?}, SketchUp's {:.5?}",
            c.normal,
            c.pos,
            c.uv,
            want
        );
    }
    assert_eq!(seen.len(), 6, "{what}: all six axis normals checked");
}

fn members(doc: &Document, inst: InstanceId) -> Vec<ObjectId> {
    let def = doc.instance_def(inst).unwrap();
    doc.def_member_nodes(def)
        .unwrap()
        .into_iter()
        .filter_map(|n| match n {
            NodeId::Object(o) => Some(o),
            _ => None,
        })
        .collect()
}

/// How many faces of the definition carry a frame of their own.
fn framed_faces(doc: &Document, inst: InstanceId) -> (usize, usize) {
    let (mut framed, mut all) = (0, 0);
    for o in members(doc, inst) {
        for (f, _) in doc.object(o).unwrap().faces().iter() {
            all += 1;
            if doc.face_uv_frame(o, f).flatten().is_some() {
                framed += 1;
            }
        }
    }
    (framed, all)
}

fn face_materials(doc: &Document, inst: InstanceId) -> Vec<Option<MaterialId>> {
    members(doc, inst)
        .into_iter()
        .flat_map(|o| {
            let obj = doc.object(o).unwrap();
            let base = obj.default_material();
            obj.faces()
                .iter()
                .map(|(_, f)| f.material.or(base))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn name_of(doc: &Document, m: MaterialId) -> String {
    doc.materials().get(m).unwrap().name.clone()
}

// ── a. Same tile size, two textures: case 1 ────────────────────────────

fn same_size_pair() -> Document {
    pair(|d| (tex(d, "TexA", SIZE_A, 40), tex(d, "TexB", SIZE_A, 200))).0
}

/// Ruling clause 1 (case 1): equal tile sizes keep one shared definition and
/// each placement's own instance material, and every inheriting face carries
/// SketchUp's default frame at that size, all six normals, corner for corner.
#[test]
fn a_same_size_textured_paints_keep_one_definition_and_write_sketchups_frame() {
    let back = open(&written(&same_size_pair()));
    assert_eq!(back.component_ids().len(), 1, "one shared definition");
    let insts = back.instance_ids();
    assert_eq!(insts.len(), 2);
    let mut names = Vec::new();
    for &i in &insts {
        let m = back
            .instance_material(i)
            .flatten()
            .expect("each placement keeps its own paint as an instance material");
        names.push(name_of(&back, m));
    }
    names.sort();
    assert_eq!(names, ["TexA", "TexB"]);
    assert!(
        face_materials(&back, insts[0]).iter().all(Option::is_none),
        "the paint is not baked into the shared definition's faces"
    );
    for &i in &insts {
        let (framed, all) = framed_faces(&back, i);
        assert_eq!(
            framed, all,
            "every inheriting face carries an explicit frame"
        );
        assert_sketchup_frame(&corners(&back, i), SIZE_A, "same size");
    }
}

// ── b. Different tile sizes: case 2 ────────────────────────────────────

/// Ruling clause 2 (case 2): textured paints of different sizes split per
/// paint (as main does): two definitions, no instance material, the paint on
/// the faces, the frame baked into each copy at THAT paint's own size.
#[test]
fn b_different_sizes_split_per_paint_and_bake_each_paints_own_frame() {
    let (doc, _, _) = pair(|d| (tex(d, "TexA", SIZE_A, 40), tex(d, "TexB", SIZE_B, 200)));
    let back = open(&written(&doc));
    assert_eq!(back.component_ids().len(), 2, "one definition per paint");
    let insts = back.instance_ids();
    assert_eq!(insts.len(), 2);
    for &i in &insts {
        assert!(
            back.instance_material(i).flatten().is_none(),
            "a split definition carries no instance material"
        );
        let mats = face_materials(&back, i);
        let first = mats[0].expect("the paint is on the faces");
        assert!(
            mats.iter().all(|&m| m == Some(first)),
            "all six faces painted"
        );
        let size = match name_of(&back, first).as_str() {
            "TexA" => SIZE_A,
            "TexB" => SIZE_B,
            other => panic!("unexpected paint {other}"),
        };
        assert_sketchup_frame(&corners(&back, i), size, "different sizes");
    }
}

// ── c. One textured, one solid: case 1 ─────────────────────────────────

/// Ruling clause 3: a solid placement paint never forces a split and never
/// blocks case 1. One textured plus one solid keeps one definition, both
/// instance materials, and the textured placement draws SketchUp's frame.
#[test]
fn c_one_textured_and_one_solid_is_case_1() {
    let (doc, _, _) = pair(|d| (tex(d, "TexA", SIZE_A, 40), solid(d, "Red", 255)));
    let back = open(&written(&doc));
    assert_eq!(back.component_ids().len(), 1, "one shared definition");
    let mut names = Vec::new();
    let mut textured = None;
    for i in back.instance_ids() {
        let m = back
            .instance_material(i)
            .flatten()
            .expect("both placements keep their paint as an instance material");
        names.push(name_of(&back, m));
        if back.materials().get(m).unwrap().texture.is_some() {
            textured = Some(i);
        }
    }
    names.sort();
    assert_eq!(names, ["Red", "TexA"]);
    let (framed, all) = framed_faces(&back, textured.unwrap());
    assert_eq!(framed, all, "the faces carry the frame");
    assert_sketchup_frame(
        &corners(&back, textured.unwrap()),
        SIZE_A,
        "textured + solid",
    );
}

/// Clause 3 again, with solids in the majority: one textured and two solid
/// placements are still one definition.
#[test]
fn c_one_textured_and_two_solid_is_still_case_1() {
    let (mut doc, id) = boxed();
    let (def, first, _) = doc.make_component(&[NodeId::Object(id)]).unwrap();
    let at = |x: f64| Transform::translation(Vec3::new(x, 0.0, 0.0));
    let (second, _) = doc.place_instance(def, at(3.0)).unwrap();
    let (third, _) = doc.place_instance(def, at(6.0)).unwrap();
    let t = tex(&mut doc, "TexA", SIZE_A, 40);
    let r = solid(&mut doc, "Red", 255);
    let g = solid(&mut doc, "Green", 90);
    doc.set_instance_material(first, Some(t)).unwrap();
    doc.set_instance_material(second, Some(r)).unwrap();
    doc.set_instance_material(third, Some(g)).unwrap();
    let back = open(&written(&doc));
    assert_eq!(back.component_ids().len(), 1);
    assert_eq!(back.instance_ids().len(), 3);
    assert!(
        back.instance_ids()
            .iter()
            .all(|&i| back.instance_material(i).flatten().is_some())
    );
}

// ── d. Hew -> .skp -> Hew round trips ──────────────────────────────────

type Drawn = Vec<([i64; 3], [i64; 3], [f64; 2])>;

/// World position, normal and drawn uv of every corner of every placement.
fn drawn(doc: &Document) -> Drawn {
    let mut out = Vec::new();
    for i in doc.instance_ids() {
        let pose = doc.instance_pose(i);
        for c in corners(doc, i) {
            let mut p = Point3::new(c.pos[0], c.pos[1], c.pos[2]);
            if let Some(t) = pose {
                p = t.apply_point(p);
            }
            let q = |v: f64| (v * 1e3).round() as i64;
            out.push(([q(p.x), q(p.y), q(p.z)], c.normal, c.uv));
        }
    }
    out
}

/// Corners whose texture lands elsewhere beyond 1e-6 once one whole-tile
/// shift per face (here per normal and placement position) is allowed.
fn moved(a: &Drawn, b: &Drawn) -> usize {
    assert_eq!(a.len(), b.len(), "the same corners are drawn");
    let mut shift: std::collections::BTreeMap<([i64; 3], [i64; 3]), [f64; 2]> = Default::default();
    let mut bad = 0;
    for (p, n, uv) in a {
        let Some((_, _, got)) = b.iter().find(|(q, m, _)| q == p && m == n) else {
            bad += 1;
            continue;
        };
        // A face is one normal at one placement: key on the normal and the
        // placement's x block.
        let key = (*n, [p[0].div_euclid(2000), 0, 0]);
        let d = *shift
            .entry(key)
            .or_insert([(got[0] - uv[0]).round(), (got[1] - uv[1]).round()]);
        if (got[0] - uv[0] - d[0]).abs() > 1e-6 || (got[1] - uv[1] - d[1]).abs() > 1e-6 {
            println!("pos {p:?} n {n:?}: first {uv:.6?} second {got:.6?}");
            bad += 1;
        }
    }
    bad
}

fn assert_round_trip_is_stable(doc: &Document, what: &str) {
    let first_bytes = written(doc);
    let first = open(&first_bytes);
    let second = open(&written(&first));
    assert_eq!(
        first.component_ids().len(),
        second.component_ids().len(),
        "{what}: definitions"
    );
    assert_eq!(first.instance_ids().len(), second.instance_ids().len());
    let mats = |d: &Document| {
        let mut v: Vec<String> = d.materials().iter().map(|(_, m)| m.name.clone()).collect();
        v.sort();
        v
    };
    assert_eq!(mats(&first), mats(&second), "{what}: materials");
    assert_eq!(
        moved(&drawn(&first), &drawn(&second)),
        0,
        "{what}: the second trip moved a texture"
    );
}

/// Round trip, case 1 (clause 1). Two trips draw the same, with the frame
/// SketchUp's at each trip.
#[test]
fn d_round_trip_same_size() {
    let doc = same_size_pair();
    assert_round_trip_is_stable(&doc, "same size");
    let second = open(&written(&open(&written(&doc))));
    assert_eq!(second.component_ids().len(), 1);
    for i in second.instance_ids() {
        assert_sketchup_frame(&corners(&second, i), SIZE_A, "same size, second trip");
    }
}

/// Round trip, case 2 (clause 2).
#[test]
fn d_round_trip_different_sizes() {
    let (doc, _, _) = pair(|d| (tex(d, "TexA", SIZE_A, 40), tex(d, "TexB", SIZE_B, 200)));
    assert_round_trip_is_stable(&doc, "different sizes");
}

/// Round trip, clause 3.
#[test]
fn d_round_trip_one_textured_one_solid() {
    let (doc, _, _) = pair(|d| (tex(d, "TexA", SIZE_A, 40), solid(d, "Red", 255)));
    assert_round_trip_is_stable(&doc, "textured + solid");
    let second = open(&written(&open(&written(&doc))));
    assert_eq!(second.component_ids().len(), 1);
}

// ── f. Solid color unchanged ───────────────────────────────────────────

/// Clause 3 / "solid-color unchanged": two solid placement paints import as
/// on 747cd418: one definition, instance materials, and no frame written on
/// any face (nothing is textured, so there is nothing to place).
#[test]
fn f_solid_paints_import_without_any_uvs() {
    let (doc, _, _) = pair(|d| (solid(d, "Red", 255), solid(d, "Blue", 60)));
    let back = open(&written(&doc));
    assert_eq!(back.component_ids().len(), 1);
    for i in back.instance_ids() {
        assert!(back.instance_material(i).flatten().is_some());
        let (framed, _) = framed_faces(&back, i);
        assert_eq!(framed, 0, "a solid paint writes no UVs");
        assert!(face_materials(&back, i).iter().all(Option::is_none));
    }
}

// ── g. A face with its own paint is untouched ──────────────────────────

/// Ruling clause 1: "faces with an own material ... are untouched". One face
/// of the box carries its own textured paint (a different size from the
/// placement paint) before the file is written; it reopens with that paint
/// and the frame Hew wrote for it, while the other five faces take
/// SketchUp's default at the placement paint's size.
///
/// (A face with its own face texture and no material of its own cannot be
/// made in Hew, so that half of clause 1 is not specified here: see the
/// results file.)
#[test]
fn g_a_face_with_its_own_paint_keeps_it_and_its_frame() {
    let (mut doc, id) = boxed();
    // Paint the top face before componentizing: its own material.
    let own = tex(&mut doc, "Own", SIZE_B, 120);
    let top = doc
        .object(id)
        .unwrap()
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.9)
        .map(|(fid, _)| fid)
        .unwrap();
    doc.paint_face(id, top, Some(own)).unwrap();
    let (def, first, _) = doc.make_component(&[NodeId::Object(id)]).unwrap();
    let (second, _) = doc
        .place_instance(def, Transform::translation(Vec3::new(3.0, 0.0, 0.0)))
        .unwrap();
    let a = tex(&mut doc, "TexA", SIZE_A, 40);
    let b = tex(&mut doc, "TexB", SIZE_A, 200);
    doc.set_instance_material(first, Some(a)).unwrap();
    doc.set_instance_material(second, Some(b)).unwrap();
    // What Hew drew for the own-painted top, in definition space.
    let before: Vec<([i64; 3], [f64; 2])> = corners(&doc, first)
        .into_iter()
        .filter(|c| c.normal == [0, 0, 1])
        .map(|c| ([0, 1, 2].map(|d| (c.pos[d] * 1e4).round() as i64), c.uv))
        .collect();
    assert!(!before.is_empty());

    let back = open(&written(&doc));
    assert_eq!(back.component_ids().len(), 1, "one shared definition");
    for i in back.instance_ids() {
        let cs = corners(&back, i);
        let rest: Vec<Corner> = cs
            .iter()
            .filter(|c| c.normal != [0, 0, 1])
            .map(|c| Corner {
                pos: c.pos,
                normal: c.normal,
                uv: c.uv,
            })
            .collect();
        for c in &rest {
            let (ua, va) = axes(c.normal);
            let want = [dot(c.pos, ua) / SIZE_A, dot(c.pos, va) / SIZE_A];
            assert!(
                same_mod_1(c.uv[0], want[0]) && same_mod_1(c.uv[1], want[1]),
                "inheriting face {:?} is not SketchUp's frame",
                c.normal
            );
        }
        // The own-painted top: its paint survives and so does its frame.
        let mats = face_materials(&back, i);
        assert_eq!(
            mats.iter()
                .filter(|m| m.is_some_and(|m| name_of(&back, m) == "Own"))
                .count(),
            1,
            "the face keeps its own paint"
        );
        let mut seen = 0;
        for c in cs.iter().filter(|c| c.normal == [0, 0, 1]) {
            let key = [0, 1, 2].map(|d| (c.pos[d] * 1e4).round() as i64);
            let (_, uv) = before
                .iter()
                .find(|(p, _)| *p == key)
                .expect("the same corner");
            assert!(
                same_mod_1(c.uv[0], uv[0]) && same_mod_1(c.uv[1], uv[1]),
                "the own-painted top's frame changed: {:?} vs {:?}",
                c.uv,
                uv
            );
            seen += 1;
        }
        assert_eq!(seen, before.len());
    }
}

// ── e. A nested placement's own paint that equals its parent's ─────────

/// Audit finding F6. Inner is placed inside Outer with its own paint P;
/// Outer is placed twice, the first copy painted P, the second Q. Inner's
/// paint is its own and must read back as P inside BOTH copies. The first
/// copy's paint equals Inner's, which must not make Inner "inherit" (and
/// so lose its paint, leaving the second copy's Q to show through).
#[test]
fn f6_a_nested_paint_equal_to_its_parents_stays_its_own_in_every_copy() {
    let (mut doc, id) = boxed();
    let (_inner, inner_inst, _) = doc.make_component(&[NodeId::Object(id)]).unwrap();
    let (outer, first, _) = doc.make_component(&[NodeId::Instance(inner_inst)]).unwrap();
    let (second, _) = doc
        .place_instance(outer, Transform::translation(Vec3::new(3.0, 0.0, 0.0)))
        .unwrap();
    let p = solid(&mut doc, "PaintP", 255);
    let q = solid(&mut doc, "PaintQ", 90);
    // Inner's placement inside Outer: the one member instance.
    let nested: Vec<InstanceId> = doc
        .def_member_nodes(outer)
        .unwrap()
        .into_iter()
        .filter_map(|n| match n {
            NodeId::Instance(i) => Some(i),
            _ => None,
        })
        .collect();
    assert_eq!(nested.len(), 1, "Outer holds one placement of Inner");
    doc.set_instance_material(nested[0], Some(p)).unwrap();
    doc.set_instance_material(first, Some(p)).unwrap();
    doc.set_instance_material(second, Some(q)).unwrap();

    let back = open(&written(&doc));
    // Every placement of a definition that itself holds a placement is a
    // copy of Outer; the placement it holds is Inner's.
    let mut copies = Vec::new();
    for i in back.instance_ids() {
        let def = back.instance_def(i).unwrap();
        let inner_paints: Vec<Option<String>> = back
            .def_member_nodes(def)
            .unwrap()
            .into_iter()
            .filter_map(|n| match n {
                NodeId::Instance(m) => Some(
                    back.instance_material(m)
                        .flatten()
                        .map(|fm| fm_name(&back, fm)),
                ),
                _ => None,
            })
            .collect();
        if !inner_paints.is_empty() {
            let own = back
                .instance_material(i)
                .flatten()
                .map(|fm| fm_name(&back, fm));
            copies.push((own, inner_paints));
        }
    }
    assert_eq!(copies.len(), 2, "two copies of Outer: {copies:?}");
    let mut outer_paints: Vec<_> = copies.iter().map(|c| c.0.clone()).collect();
    outer_paints.sort();
    assert_eq!(
        outer_paints,
        vec![Some("PaintP".to_string()), Some("PaintQ".to_string())],
        "each Outer copy keeps its own paint"
    );
    for (own, inner_paints) in &copies {
        assert_eq!(
            inner_paints,
            &vec![Some("PaintP".to_string())],
            "Inner keeps its own paint P inside the Outer copy painted {own:?}"
        );
    }
}

/// The other side of F6: Inner's placement inside Outer has no paint of
/// its own. It must read back with no instance material in either copy, so
/// that it inherits P in one and Q in the other.
#[test]
fn f7_an_unpainted_nested_placement_inherits_each_copys_paint() {
    let (mut doc, id) = boxed();
    let (_inner, inner_inst, _) = doc.make_component(&[NodeId::Object(id)]).unwrap();
    let (outer, first, _) = doc.make_component(&[NodeId::Instance(inner_inst)]).unwrap();
    let (second, _) = doc
        .place_instance(outer, Transform::translation(Vec3::new(3.0, 0.0, 0.0)))
        .unwrap();
    let p = solid(&mut doc, "PaintP", 255);
    let q = solid(&mut doc, "PaintQ", 90);
    doc.set_instance_material(first, Some(p)).unwrap();
    doc.set_instance_material(second, Some(q)).unwrap();

    let back = open(&written(&doc));
    let mut inherited = Vec::new();
    for i in back.instance_ids() {
        let def = back.instance_def(i).unwrap();
        for n in back.def_member_nodes(def).unwrap() {
            let NodeId::Instance(m) = n else { continue };
            assert!(
                back.instance_material(m).flatten().is_none(),
                "Inner gained an instance material of its own"
            );
            let got = back.inherited_material(&[i, m]).expect("inherits a paint");
            inherited.push(fm_name(&back, got));
        }
    }
    inherited.sort();
    assert_eq!(inherited, ["PaintP", "PaintQ"]);
}

fn fm_name(doc: &Document, fm: MaterialId) -> String {
    name_of(doc, fm)
}
