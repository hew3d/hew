//! Copies of one component painted with textured paints of different tile
//! sizes read as one definition per paint with the paint baked in as the
//! Object's base paint. Deleting one placement lets a save back merge the
//! rest into one shared definition with the paint on the placements. Every
//! placement draws as before; the sweep's checker, which reads each
//! Object's own face paint and not the paint a placement lends it, reports
//! a face that lost its texture.
#![allow(clippy::disallowed_methods)]
mod common;

use kernel::*;
use skp_export::{SkpSource, Target, WriteEnv, export, save, target_of};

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
    if base != NO_MATERIAL {
        m.face_uv_frames[1] = Some(UvFrame {
            s: Vec3::new(1.0 / size[0], 0.0, 0.0),
            t: Vec3::new(0.0, 1.0 / size[1], 0.0),
            u0: 0.0,
            v0: 0.0,
        });
    }
    m
}

fn instance(def: usize, x: f64) -> ImportNode {
    ImportNode::Instance {
        def,
        pose: Transform::translation(Vec3::new(x, 0.0, 0.0)),
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: None,
        material: None,
    }
}

/// One "PanelDef" placed three times: painted Brick, painted Wood (a tile
/// of another size), and unpainted, as SketchUp stores painted copies.
fn doc() -> Document {
    let mut d = Document::new();
    let place = |def: usize, x: f64, material: Option<u32>| match instance(def, x) {
        ImportNode::Instance {
            def,
            pose,
            name,
            tags,
            hidden,
            key,
            ..
        } => ImportNode::Instance {
            def,
            pose,
            name,
            tags,
            hidden,
            key,
            material,
        },
        n => n,
    };
    let roots = vec![
        place(0, 0.0, Some(0)),
        place(0, 2.0, Some(1)),
        place(0, 4.0, None),
    ];
    d.ingest(
        ImportScene {
            materials: vec![tex("Brick", [0.254, 0.508]), tex("Wood", [0.1016, 0.2032])],
            defs: vec![DefRecipe::from_meshes(
                Some("PanelDef".into()),
                vec![panel(NO_MATERIAL, [1.0, 1.0])],
            )],
            roots,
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

fn open(bytes: &[u8]) -> (Document, SkpSource) {
    let out = skp_import::import(bytes).unwrap();
    let prov = out.provenance.clone();
    let mut d = Document::new();
    let (report, _) = d.ingest(out.scene, out.textures_missing).unwrap();
    d.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &d, &prov, &report);
    (d, src)
}

/// What each placement draws: its Object's faces' (corners, paint, uv) with
/// the paint a placement lends to a face with none of its own.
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
                let m = eff.and_then(|m| d.materials().get(m));
                let pts: Vec<Point3> = ob
                    .loop_half_edges(f.outer_loop)
                    .map(|h| pose.apply_point(v[he[h].origin].position))
                    .collect();
                let uv: Vec<[i64; 2]> = match m.and_then(|m| m.texture.as_ref()) {
                    Some(t) => {
                        let (a, b) = tessellate::plane_basis(f.plane.normal());
                        pts.iter()
                            .map(|&q| {
                                let w = match f.uv_frame {
                                    Some(fr) => fr.apply(q),
                                    None => [
                                        q.to_vec().dot(a) / t.world_size[0],
                                        q.to_vec().dot(b) / t.world_size[1],
                                    ],
                                };
                                [(w[0] * 1e4).round() as i64, (w[1] * 1e4).round() as i64]
                            })
                            .collect()
                    }
                    None => Vec::new(),
                };
                let mut q: Vec<String> = pts
                    .iter()
                    .map(|q| format!("{:.4},{:.4},{:.4}", q.x, q.y, q.z))
                    .collect();
                q.sort();
                out.push(format!("{q:?} {:?} {uv:?}", m.map(|m| m.name.clone())));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn deleting_one_painted_copy_leaves_the_others_drawing_as_before_and_the_checker_agrees() {
    let bytes = export(&doc(), Target::Release(skpwright::Release::R2021), env())
        .unwrap()
        .bytes;
    let (mut edited, src) = open(&bytes);
    // The first copy (Brick) goes; Wood and the unpainted copy remain.
    eprintln!(
        "COMPS {} OBJ {:?}",
        edited.component_ids().len(),
        edited
            .live_object_ids()
            .iter()
            .map(|&o| edited.object(o).unwrap().default_material())
            .collect::<Vec<_>>()
    );
    let first = edited.instance_ids()[0];
    edited.delete_node(NodeId::Instance(first)).unwrap();
    let saved = save(&edited, target_of(&bytes), env(), Some(&src)).unwrap();
    let (reread, _) = open(&saved.export.bytes);
    assert_eq!(
        drawn(&edited),
        drawn(&reread),
        "every placement draws as before"
    );
    let diffs = common::sweep::compare(&edited, &reread);
    assert!(diffs.is_empty(), "the checker reports: {diffs:#?}");
}
