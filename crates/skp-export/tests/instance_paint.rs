// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no document a user keeps is built here).
#![allow(clippy::disallowed_methods)]

//! A placement's paint is an INSTANCE material, and it stays one through a
//! .skp round trip: painting one of two copies of a component and saving as
//! .skp must reopen as one definition, both copies still linked, the paint
//! on the copy as its own material (not baked into the shared definition as
//! the Objects' base paint, which beats instance paint), and a textured
//! paint drawing with the same frame. A save back of an unchanged file
//! keeps all of it.

use kernel::{
    Document, ImageFormat, InstanceId, Material, MaterialId, NodeId, Plane, Point3, Rgba8, Texture,
};
use skp_export::{SkpSource, Target, WriteEnv, export, save, target_of};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

fn fixture() -> Vec<u8> {
    std::fs::read(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("../skp-import/tests/fixtures/box-component-two-instances.skp"),
    )
    .unwrap()
}

/// Open `bytes` as the app does.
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

fn paint_one_copy() -> (Document, SkpSource, InstanceId, MaterialId) {
    let (mut doc, src) = open(&fixture());
    assert_eq!(doc.component_ids().len(), 1, "one definition to start");
    assert_eq!(doc.instance_ids().len(), 2, "two copies to start");
    let red = doc.add_material(Material::solid(
        "Red".to_string(),
        Rgba8::rgba(255, 0, 0, 255),
    ));
    let first = doc.instance_ids()[0];
    doc.set_instance_material(first, Some(red)).unwrap();
    (doc, src, first, red)
}

fn mat_name(doc: &Document, m: MaterialId) -> String {
    doc.materials().get(m).unwrap().name.clone()
}

/// Everything the paint spec asks of a reopened document.
fn assert_paint_is_an_instance_material(back: &Document, what: &str) {
    assert_eq!(
        back.component_ids().len(),
        1,
        "{what}: the copies were split into separate definitions"
    );
    let insts = back.instance_ids();
    assert_eq!(insts.len(), 2, "{what}: two copies");
    assert_eq!(
        back.instance_def(insts[0]),
        back.instance_def(insts[1]),
        "{what}: the copies are no longer linked"
    );
    let painted: Vec<_> = insts
        .iter()
        .copied()
        .filter(|&i| back.instance_material(i).flatten().is_some())
        .collect();
    assert_eq!(
        painted.len(),
        1,
        "{what}: exactly one copy carries its own material"
    );
    let m = back.instance_material(painted[0]).flatten().unwrap();
    assert_eq!(mat_name(back, m), "Red", "{what}: the copy's own paint");
    // The paint must not be baked into the shared definition: no member
    // face and no member Object base carries any material.
    let def = back.instance_def(painted[0]).unwrap();
    for n in back.def_member_nodes(def).unwrap() {
        if let NodeId::Object(o) = n {
            let obj = back.object(o).unwrap();
            assert!(
                obj.default_material().is_none(),
                "{what}: the paint became the Object's base paint"
            );
            assert!(
                obj.faces().iter().all(|(_, f)| f.material.is_none()),
                "{what}: the paint became face paint in the shared definition"
            );
        }
    }
}

#[test]
fn painted_copy_round_trips_as_one_definition_with_an_instance_material() {
    let (doc, _, _, _) = paint_one_copy();
    let w = export(&doc, Target::ByContent, WriteEnv::system()).unwrap();
    let (back, _) = open(&w.bytes);
    assert_paint_is_an_instance_material(&back, "export");
}

#[test]
fn the_reopened_painted_copy_repaints_visibly() {
    let (doc, _, _, _) = paint_one_copy();
    let w = export(&doc, Target::ByContent, WriteEnv::system()).unwrap();
    let (mut back, _) = open(&w.bytes);
    let painted = back
        .instance_ids()
        .into_iter()
        .find(|&i| back.instance_material(i).flatten().is_some())
        .expect("a painted copy");
    let blue = back.add_material(Material::solid(
        "Blue".to_string(),
        Rgba8::rgba(0, 0, 255, 255),
    ));
    back.set_instance_material(painted, Some(blue)).unwrap();
    // What the copy's members resolve to is the new paint: nothing in the
    // definition outranks it.
    assert_eq!(
        back.inherited_material(&[painted]),
        Some(blue),
        "repainting the copy has no visible effect"
    );
}

#[test]
fn a_save_back_over_the_original_keeps_the_instance_paint() {
    let bytes = fixture();
    let (doc, src, _, _) = paint_one_copy();
    let saved = save(&doc, target_of(&bytes), env(), Some(&src)).unwrap();
    let (back, _) = open(&saved.export.bytes);
    assert_paint_is_an_instance_material(&back, "save back over the original");
}

#[test]
fn a_save_back_of_an_unchanged_reopened_file_keeps_the_instance_paint() {
    let (doc, _, _, _) = paint_one_copy();
    let first = export(&doc, Target::ByContent, env()).unwrap().bytes;
    let (reopened, src) = open(&first);
    assert_paint_is_an_instance_material(&reopened, "first reopen");
    let again = save(&reopened, target_of(&first), env(), Some(&src)).unwrap();
    let (back, _) = open(&again.export.bytes);
    assert_paint_is_an_instance_material(&back, "unchanged save back");
}

// ── A textured instance paint ───────────────────────────────────────────

fn png_bytes() -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, 2, 2);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().unwrap();
        w.write_image_data(&[255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255])
            .unwrap();
    }
    out
}

fn boxed() -> (Document, kernel::ObjectId) {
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

type Corner = ([i64; 3], [i64; 3], [f64; 2]);

/// (world position, normal, drawn uv) of every rendered vertex, through the
/// tessellator call the viewport uses for a placement.
fn drawn(doc: &Document) -> Vec<Corner> {
    let mut out = Vec::new();
    for i in doc.instance_ids() {
        let def = doc.instance_def(i).unwrap();
        let pose = doc.instance_pose(i);
        for n in doc.def_member_nodes(def).unwrap() {
            let NodeId::Object(o) = n else { continue };
            let m = tessellate::tessellate_with(
                doc.object(o).unwrap(),
                doc.materials(),
                doc.inherited_material(&[i]),
            )
            .unwrap();
            for k in 0..m.positions.len() / 3 {
                let mut p = Point3::new(
                    m.positions[3 * k] as f64,
                    m.positions[3 * k + 1] as f64,
                    m.positions[3 * k + 2] as f64,
                );
                if let Some(t) = pose {
                    p = t.apply_point(p);
                }
                let q = |v: f64| (v * 1e4).round() as i64;
                out.push((
                    [q(p.x), q(p.y), q(p.z)],
                    [0, 1, 2].map(|d| m.normals[3 * k + d].round() as i64),
                    [m.uvs[2 * k] as f64, m.uvs[2 * k + 1] as f64],
                ));
            }
        }
    }
    out
}

/// Corners whose texture lands elsewhere beyond 1e-6. One whole-tile shift
/// per face looks identical and is allowed.
fn moved_corners(a: &[Corner], b: &[Corner]) -> usize {
    assert!(a.len() >= 24, "all six faces drawn");
    let mut offset: std::collections::BTreeMap<[i64; 3], [f64; 2]> = Default::default();
    let mut bad = 0;
    for (p, n, uv) in a {
        let (_, _, got) = b
            .iter()
            .find(|(q, m, _)| q == p && m == n)
            .expect("corner survives");
        let d = *offset
            .entry(*n)
            .or_insert([(got[0] - uv[0]).round(), (got[1] - uv[1]).round()]);
        if (got[0] - uv[0] - d[0]).abs() > 1e-6 || (got[1] - uv[1] - d[1]).abs() > 1e-6 {
            println!("pos {p:?} n {n:?}: source uv {uv:.6?} reopened {got:.6?}");
            bad += 1;
        }
    }
    bad
}

fn textured_component() -> Document {
    let (mut doc, id) = boxed();
    let (_, inst, _) = doc.make_component(&[NodeId::Object(id)]).unwrap();
    let m = doc.add_material(Material::textured(
        "Tex".to_string(),
        Rgba8::rgba(255, 255, 255, 255),
        Texture {
            image: png_bytes(),
            format: ImageFormat::Png,
            world_size: [0.5, 0.5],
        },
    ));
    doc.set_instance_material(inst, Some(m)).unwrap();
    doc
}

#[test]
fn a_textured_instance_paint_keeps_its_frame_through_a_round_trip() {
    // Ruling d1: a reopened case-1 file draws SketchUp's default frame (not
    // the solid's own axes), so the first reopen is the reference; a second
    // trip must not move it.
    let doc = textured_component();
    let w = export(&doc, Target::ByContent, WriteEnv::system()).unwrap();
    let (first, _) = open(&w.bytes);
    let i = first.instance_ids()[0];
    assert!(
        first.instance_material(i).flatten().is_some(),
        "the textured paint is still the copy's own material"
    );
    let w2 = export(&first, Target::ByContent, WriteEnv::system()).unwrap();
    let (back, _) = open(&w2.bytes);
    assert_eq!(
        moved_corners(&drawn(&first), &drawn(&back)),
        0,
        "the texture comes back rotated or moved"
    );
}

#[test]
fn a_textured_instance_paint_keeps_its_frame_through_a_save_back() {
    // Ruling d1: the first reopen (SketchUp's default frame) is the reference.
    let doc = textured_component();
    let first = export(&doc, Target::ByContent, env()).unwrap().bytes;
    let (reopened, src) = open(&first);
    let again = save(&reopened, target_of(&first), env(), Some(&src)).unwrap();
    let (back, _) = open(&again.export.bytes);
    assert_eq!(moved_corners(&drawn(&reopened), &drawn(&back)), 0);
}
