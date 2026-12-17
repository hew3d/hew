// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no document a user keeps is built here).
#![allow(clippy::disallowed_methods)]

//! The inherited-paint frames: a component placed twice, the
//! first placement written unpainted and the second painted with a
//! texture. The painted copy's frames must come back the document's
//! whichever placement is written first, on a 2017 stream and on the 2026
//! container.
//!
//! Structural note on cost: the definition-to-tile-size map the writer
//! falls back on is built once per export, not scanned per definition.
mod common;

use kernel::*;
use skp_export::{Target, WriteEnv, export};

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

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

fn reopen(d: &Document, t: Target) -> Document {
    let bytes = export(d, t, env()).unwrap().bytes;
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

fn targets() -> [Target; 2] {
    [
        Target::Release(skpwright::Release::R2021),
        Target::Release(skpwright::Release::R2017),
    ]
}

#[test]
fn a_painted_copy_written_second_keeps_its_frames() {
    for (i, lent) in [[None, Some(1)], [Some(1), None]].into_iter().enumerate() {
        let d = doc_of(NO_MATERIAL, lent, true);
        let before = drawn(&d);
        assert!(!before.is_empty(), "the paint must draw a texture");
        for (k, t) in targets().into_iter().enumerate() {
            assert_eq!(before, drawn(&reopen(&d, t)), "order {i}, target {k}");
        }
    }
}
