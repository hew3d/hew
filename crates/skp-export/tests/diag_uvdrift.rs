//! A face with a texture frame but no paint of its own, painted only
//! through its placement (SketchUp's inherited paint), is written without
//! its frame: `Author` computes a placement (`face_texture`) only for the
//! face's own or its Object's paint. A reader then draws the texture by
//! SketchUp's default placement, which is not Hew's frame, so the UV of
//! such a face moves (a mirror, where the frame came from the back of a
//! SketchUp face) through one export and reopen.
#![allow(clippy::disallowed_methods)]
mod common;

use kernel::*;
use skp_export::{Target, WriteEnv, export};

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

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

fn tex(name: &str, size: [f64; 2]) -> Material {
    Material::textured(
        name.to_string(),
        Rgba8::rgba(255, 255, 255, 255),
        Texture {
            image: png_bytes(),
            format: ImageFormat::Png,
            world_size: size,
        },
    )
}

/// A unit box whose top face carries the default frame for `size`.
fn panel(base: u32, size: [f64; 2]) -> MeshRecipe {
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
    m.face_uv_frames[1] = Some(UvFrame {
        s: Vec3::new(-1.0 / size[0], 0.0, 0.0),
        t: Vec3::new(0.0, 1.0 / size[1], 0.0),
        u0: 0.25,
        v0: 0.0,
    });
    m
}

fn doc(base: u32, lent: Option<u32>) -> Document {
    let mut d = Document::new();
    d.ingest(
        ImportScene {
            materials: vec![tex("Brick", [0.254, 0.508])],
            defs: vec![DefRecipe::from_meshes(
                Some("PanelDef".into()),
                vec![panel(base, [0.254, 0.508])],
            )],
            roots: vec![ImportNode::Instance {
                def: 0,
                pose: Transform::translation(Vec3::new(0.0, 0.0, 0.0)),
                name: None,
                tags: Vec::new(),
                hidden: false,
                key: None,
                material: lent,
            }],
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

/// Control: the same frame on a face of an Object that owns the paint
/// survives (the writer places it).
#[test]
fn a_frame_under_the_objects_own_paint_survives_an_export() {
    let d = doc(0, None);
    assert_eq!(drawn(&d), drawn(&reopen(&d)));
}

/// The cause: the paint comes only from the placement, so no frame is
/// written for the face.
#[test]
fn a_frame_on_a_face_painted_only_by_its_placement_survives_an_export() {
    let d = doc(NO_MATERIAL, Some(0));
    let before = drawn(&d);
    assert!(
        !before.is_empty(),
        "the placement's paint must draw a texture"
    );
    assert_eq!(before, drawn(&reopen(&d)));
}
