// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no document a user keeps is built here).
#![allow(clippy::disallowed_methods)]

//! Faces painted through their placement (SketchUp's inherited paint), with
//! a texture position (`uv_frame`) of their own, through an export and a
//! reopen.
//!
//! * One component placed twice under two different textured paints: after
//!   an export and a reopen each placement shows its own paint, no face has a
//!   material of its own (the paint belongs to the placement, never written
//!   on the shared faces), and the frames are the document's.
//! * The note: `a texture's position on faces painted through their group or
//!   component is set by SketchUp`. The writer adds it "only when such a face
//!   has a frame that differs from the position SketchUp will choose, if the
//!   writer can compute that position from the reader's own rule; if it
//!   cannot, whenever such a face has a frame". This spec is the second, looser
//!   form: the note is present whenever a face painted only through its
//!   placement has a frame, and absent when no such face has one. The fixture's
//!   frame is a mirror of SketchUp's choice, so it also satisfies the first
//!   form; an implementation that computes the position may still pass this
//!   spec, but a case where the frame equals SketchUp's choice is not pinned
//!   either way here.
//! * Probe: whether skpwright can hold a texture position on a face with no
//!   material, which the first step of the fix needs.
mod common;

use kernel::*;
use skp_export::{Target, WriteEnv, export};

const NOTE: &str =
    "a texture's position on faces painted through their group or component is set by SketchUp";

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn png_bytes(seed: u8) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, 2, 2);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().unwrap();
        w.write_image_data(&[seed, 0, 0, 0, seed, 0, 0, 0, 255 - seed, 255, 255, 255])
            .unwrap();
    }
    out
}

fn tex(name: &str, seed: u8, size: [f64; 2]) -> Material {
    Material::textured(
        name.to_string(),
        Rgba8::rgba(255, 255, 255, 255),
        Texture {
            image: png_bytes(seed),
            format: ImageFormat::Png,
            world_size: size,
        },
    )
}

/// A unit box whose top face carries the default frame for `size`.
fn panel(base: u32, size: [f64; 2], framed: bool) -> MeshRecipe {
    let mut m = MeshRecipe {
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
        base_material: base,
        tags: Vec::new(),
        extra: Default::default(),
    };
    // The top face's frame runs u backward, as a texture read from the
    // back of a SketchUp face does.
    if framed {
        m.face_uv_frames[1] = Some(UvFrame {
            s: Vec3::new(-1.0 / size[0], 0.0, 0.0),
            t: Vec3::new(0.0, 1.0 / size[1], 0.0),
            u0: 0.25,
            v0: 0.0,
        });
    }
    m
}

const SIZE: [f64; 2] = [0.254, 0.508];

/// One panel definition placed twice (x = 0 and x = 3), the placements
/// painted `lent` (or left unpainted), the faces painted `base`.
fn doc_of(base: u32, lent: [Option<u32>; 2], framed: bool) -> Document {
    let mut d = Document::new();
    let place = |x: f64, material: Option<u32>| ImportNode::Instance {
        def: 0,
        pose: Transform::translation(Vec3::new(x, 0.0, 0.0)),
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: None,
        material,
    };
    d.ingest(
        ImportScene {
            materials: vec![tex("Oak", 200, SIZE), tex("Walnut", 60, SIZE)],
            defs: vec![DefRecipe::from_meshes(
                Some("PanelDef".into()),
                vec![panel(base, SIZE, framed)],
            )],
            roots: vec![place(0.0, lent[0]), place(3.0, lent[1])],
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
    d.forget_history().unwrap();
    d
}

fn two_paints() -> Document {
    doc_of(NO_MATERIAL, [Some(0), Some(1)], true)
}

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

fn reopen(d: &Document) -> Document {
    let bytes = export(d, Target::Release(skpwright::Release::R2021), env())
        .unwrap()
        .bytes;
    let out = skp_import::import(&bytes).unwrap();
    let mut r = Document::new();
    r.ingest(out.scene, out.textures_missing).unwrap();
    r.forget_history().unwrap();
    r
}

/// What each placement draws: its Object's faces' (corners, paint, uv),
/// with the paint a placement lends to a face with none of its own.
fn drawn(d: &Document) -> Vec<String> {
    let mut out = Vec::new();
    for i in d.instance_ids() {
        let pose = d.instance_pose(i).unwrap();
        let lent = d.instance_material(i).flatten();
        let c = d.instance_def(i).unwrap();
        for o in d.def_members(c).unwrap() {
            let ob = d.object(o).unwrap();
            let he = ob.half_edges();
            let v = ob.vertices();
            for (_, f) in ob.faces().iter() {
                let eff = f.material.or(ob.default_material()).or(lent);
                let Some(t) = eff
                    .and_then(|m| d.materials().get(m))
                    .and_then(|m| m.texture.as_ref())
                else {
                    continue;
                };
                let (a, b) = tessellate::plane_basis(f.plane.normal());
                let mut rows: Vec<(String, [i64; 2])> = ob
                    .loop_half_edges(f.outer_loop)
                    .map(|h| pose.apply_point(v[he[h].origin].position))
                    .map(|q| {
                        let w = match f.uv_frame {
                            Some(fr) => fr.apply(q),
                            None => [
                                q.to_vec().dot(a) / t.world_size[0],
                                q.to_vec().dot(b) / t.world_size[1],
                            ],
                        };
                        (
                            format!("{:.4},{:.4},{:.4}", q.x, q.y, q.z),
                            [(w[0] * 1e4).round() as i64, (w[1] * 1e4).round() as i64],
                        )
                    })
                    .collect();
                rows.sort();
                out.push(format!("{rows:?}"));
            }
        }
    }
    out.sort();
    out
}

/// Each placement's own paint, by name, in x order.
fn paints(d: &Document) -> Vec<(i64, Option<String>)> {
    let mut out: Vec<(i64, Option<String>)> = d
        .instance_ids()
        .into_iter()
        .map(|i| {
            let x = d.instance_pose(i).unwrap().apply_point(Point3::ORIGIN).x;
            let name = d
                .instance_material(i)
                .flatten()
                .and_then(|m| d.materials().get(m))
                .map(|m| m.name.clone());
            ((x * 1000.0).round() as i64, name)
        })
        .collect();
    out.sort();
    out
}

/// Every face and Object of every definition: does anything carry a
/// material of its own?
fn materials_on_the_shapes(d: &Document) -> usize {
    let mut n = 0;
    for i in d.instance_ids() {
        let c = d.instance_def(i).unwrap();
        for o in d.def_members(c).unwrap() {
            let ob = d.object(o).unwrap();
            n += usize::from(ob.default_material().is_some());
            n += ob
                .faces()
                .iter()
                .filter(|(_, f)| f.material.is_some())
                .count();
        }
    }
    n
}

#[test]
fn each_placement_keeps_its_own_paint_and_no_face_gets_one() {
    let d = two_paints();
    let want = vec![
        (0, Some("Oak".to_string())),
        (3000, Some("Walnut".to_string())),
    ];
    assert_eq!(paints(&d), want, "the fixture");
    assert_eq!(materials_on_the_shapes(&d), 0, "the fixture");
    let r = reopen(&d);
    assert_eq!(paints(&r), want);
    assert_eq!(materials_on_the_shapes(&r), 0);
}

#[test]
fn the_frames_of_faces_painted_through_two_placements_are_the_documents() {
    let d = two_paints();
    let before = drawn(&d);
    assert!(
        !before.is_empty(),
        "the placements' paint must draw a texture"
    );
    assert_eq!(before, drawn(&reopen(&d)));
}

fn notes(d: &Document) -> Vec<Vec<String>> {
    [
        Target::Release(skpwright::Release::R2021),
        Target::Release(skpwright::Release::R2017),
    ]
    .into_iter()
    .map(|t| export(d, t, env()).unwrap().simplified)
    .collect()
}

#[test]
fn the_note_is_added_when_a_face_painted_through_its_placement_has_a_frame() {
    for (i, n) in notes(&two_paints()).iter().enumerate() {
        assert!(n.iter().any(|s| s == NOTE), "target {i}: {n:?}");
    }
}

#[test]
fn the_note_is_not_added_when_no_such_face_has_a_frame() {
    // Paint through the placements, but no face has a frame.
    for n in notes(&doc_of(NO_MATERIAL, [Some(0), Some(1)], false)) {
        assert!(!n.iter().any(|s| s == NOTE), "{n:?}");
    }
    // A frame under the Object's own paint is written exactly: no note.
    for n in notes(&doc_of(0, [None, None], true)) {
        assert!(!n.iter().any(|s| s == NOTE), "{n:?}");
    }
}

/// Probe for the first step of the fix: can skpwright write a face that has
/// a texture position and no material, and read it back? The export writes
/// the position only on a painted face today, so the face is painted by the
/// exporter, then its material is removed in the model and the file is
/// written and read again.
#[test]
fn skpwright_can_hold_a_texture_position_on_an_unpainted_face() {
    let d = doc_of(0, [None, None], true);
    let bytes = export(&d, Target::Release(skpwright::Release::R2017), env())
        .unwrap()
        .bytes;
    let mut m = skpwright::Model::parse(&bytes).unwrap();
    let mut stripped = 0;
    for r in &mut m.geometry {
        for f in &mut r.mesh.faces {
            if f.texture.is_some() {
                f.front_material = None;
                f.back_material = None;
                stripped += 1;
            }
        }
    }
    assert!(
        stripped > 0,
        "the export writes a position on the painted face"
    );
    let held = |bytes: &[u8]| {
        skpwright::Model::parse(bytes)
            .unwrap()
            .geometry
            .iter()
            .flat_map(|r| r.mesh.faces.iter())
            .filter(|f| f.texture.is_some() && f.front_material.is_none())
            .count()
    };
    let stream = skpwright::StreamDocument::from_model_with(&m, skpwright::Release::R2017, env())
        .unwrap()
        .write();
    assert_eq!(held(&stream), stripped, "stream container");
    let zip = skpwright::Document::from_model_with(&m, env())
        .unwrap()
        .write()
        .unwrap();
    assert_eq!(held(&zip), stripped, "2026 container");
}
