// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no document a user keeps is built here).
#![allow(clippy::disallowed_methods)]

//! One component placed three times (unpainted, Oak,
//! Walnut at half Oak's tile size) through an export and a reopen. The
//! reader splits a definition whose placements carry textured paints of
//! different tile sizes (`RunPaint::Split` in skp-import convert.rs), baking
//! each paint into its copy's faces. The first four tests fail today for
//! that reason; the UV test is a separate assertion that the nominal
//! tile-size change is expected to fix by itself.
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

const OAK: [f64; 2] = [0.254, 0.508];
const WALNUT: [f64; 2] = [0.127, 0.254];

fn three() -> Document {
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
            materials: vec![tex("Oak", 200, OAK), tex("Walnut", 60, WALNUT)],
            defs: vec![DefRecipe::from_meshes(
                Some("PanelDef".into()),
                vec![panel(NO_MATERIAL, OAK, true)],
            )],
            roots: vec![place(0.0, None), place(3.0, Some(0)), place(6.0, Some(1))],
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

fn targets() -> [Target; 2] {
    [
        Target::Release(skpwright::Release::R2021),
        Target::Release(skpwright::Release::R2017),
    ]
}

fn reopen(d: &Document, t: Target) -> Document {
    let bytes = export(d, t, env()).unwrap().bytes;
    let out = skp_import::import(&bytes).unwrap();
    let mut r = Document::new();
    r.ingest(out.scene, out.textures_missing).unwrap();
    r.forget_history().unwrap();
    r
}

fn paints(d: &Document) -> Vec<(i64, Option<String>)> {
    let mut out: Vec<_> = d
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

fn definitions(d: &Document) -> usize {
    let mut ids: Vec<_> = d
        .instance_ids()
        .into_iter()
        .map(|i| d.instance_def(i).unwrap())
        .collect();
    ids.sort();
    ids.dedup();
    ids.len()
}

/// Per placement, every textured face's corners (world) with their uv under
/// the frame (or the default position in the effective paint's size).
fn uvs(d: &Document) -> Vec<(String, [f64; 2])> {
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
                for h in ob.loop_half_edges(f.outer_loop) {
                    let q = pose.apply_point(v[he[h].origin].position);
                    let w = match f.uv_frame {
                        Some(fr) => fr.apply(q),
                        None => [
                            q.to_vec().dot(a) / t.world_size[0],
                            q.to_vec().dot(b) / t.world_size[1],
                        ],
                    };
                    out.push((format!("{:.4},{:.4},{:.4}", q.x, q.y, q.z), w));
                }
            }
        }
    }
    out.sort_by(|x, y| x.0.cmp(&y.0).then(x.1[0].total_cmp(&y.1[0])));
    out
}

#[test]
fn fixture_is_one_definition_with_no_paint_on_shapes() {
    let d = three();
    assert_eq!(definitions(&d), 1);
    assert_eq!(materials_on_the_shapes(&d), 0);
}

#[test]
fn one_definition_after_reopen() {
    for t in targets() {
        assert_eq!(definitions(&reopen(&three(), t)), 1, "{t:?}");
    }
}

#[test]
fn each_placement_keeps_its_paint_as_an_instance_material() {
    let want = vec![
        (0, None),
        (3000, Some("Oak".to_string())),
        (6000, Some("Walnut".to_string())),
    ];
    for t in targets() {
        assert_eq!(paints(&reopen(&three(), t)), want, "{t:?}");
    }
}

#[test]
fn no_face_or_object_gets_a_material_of_its_own() {
    for t in targets() {
        assert_eq!(materials_on_the_shapes(&reopen(&three(), t)), 0, "{t:?}");
    }
}

/// SEPARATE ASSERTION: expected to be fixed by the nominal-tile-size change
/// alone, not by the paint-move fix.
#[test]
fn uvs_equal_the_documents_to_1e_9() {
    let before = uvs(&three());
    assert!(!before.is_empty());
    for t in targets() {
        let after = uvs(&reopen(&three(), t));
        assert_eq!(before.len(), after.len(), "{t:?}");
        for (a, b) in before.iter().zip(&after) {
            assert_eq!(a.0, b.0, "{t:?}");
            assert!(
                (a.1[0] - b.1[0]).abs() < 1e-9 && (a.1[1] - b.1[1]).abs() < 1e-9,
                "{t:?} at {}: {:?} vs {:?}",
                a.0,
                a.1,
                b.1
            );
        }
    }
}

/// Control: the exported file itself holds one placed definition ("PanelDef",
/// three placements, three different paint slots), so the split is not in
/// the writer. Passes today.
#[test]
fn the_written_file_has_one_definition_and_painted_instances() {
    for t in targets() {
        let bytes = export(&three(), t, env()).unwrap().bytes;
        let m = skpwright::Model::parse(&bytes).unwrap();
        let placed: Vec<_> = m
            .instances
            .iter()
            .filter(|i| i.definition.as_deref() == Some("PanelDef"))
            .collect();
        assert_eq!(placed.len(), 3, "{t:?}: placements of PanelDef");
        let mats: std::collections::BTreeSet<_> = placed.iter().map(|i| i.material).collect();
        assert_eq!(mats.len(), 3, "{t:?}: {mats:?}");
    }
}
