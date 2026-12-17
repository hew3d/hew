// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no document a user keeps is built here).
#![allow(clippy::disallowed_methods)]

//! The inherited-paint frames: one component whose definition
//! holds two Objects, one with a frame on a face ("Panel") and one with no
//! frames at all ("Plain"), placed under textured paints of different tile
//! sizes. The framed Object keeps the definition shared, so the frameless
//! Object must come back frameless too: drawn by Hew's own default under
//! each placement's paint, never with one paint's SketchUp default frames
//! baked into the shared faces. Checked on a 2017 stream and on the 2026
//! container, with either Object written first.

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

const OAK: [f64; 2] = [0.254, 0.508];
const WALNUT: [f64; 2] = [0.127, 0.254];

/// A unit box at `dy` along y, with no material of its own. When `framed`,
/// its top face carries a frame with u running backward, as a texture read
/// from the back of a SketchUp face does.
fn boxed(name: &str, dy: f64, framed: bool) -> MeshRecipe {
    let mut m = MeshRecipe {
        name: name.to_string(),
        positions: vec![
            p(0., dy, 0.),
            p(1., dy, 0.),
            p(1., 1. + dy, 0.),
            p(0., 1. + dy, 0.),
            p(0., dy, 1.),
            p(1., dy, 1.),
            p(1., 1. + dy, 1.),
            p(0., 1. + dy, 1.),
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
    if framed {
        m.face_uv_frames[1] = Some(UvFrame {
            s: Vec3::new(-1.0 / OAK[0], 0.0, 0.0),
            t: Vec3::new(0.0, 1.0 / OAK[1], 0.0),
            u0: 0.25,
            v0: 0.0,
        });
    }
    m
}

/// One definition holding the framed Panel and the frameless Plain (in
/// the given order), placed once per paint along x.
fn doc_of(plain_first: bool, paints: &[Option<u32>]) -> Document {
    let panel = boxed("Panel", 0.0, true);
    let plain = boxed("Plain", 2.0, false);
    let meshes = if plain_first {
        vec![plain, panel]
    } else {
        vec![panel, plain]
    };
    let place = |x: f64, material: Option<u32>| ImportNode::Instance {
        def: 0,
        pose: Transform::translation(Vec3::new(x, 0.0, 0.0)),
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: None,
        material,
    };
    let mut d = Document::new();
    d.ingest(
        ImportScene {
            materials: vec![tex("Oak", 200, OAK), tex("Walnut", 60, WALNUT)],
            defs: vec![DefRecipe::from_meshes(Some("PanelDef".into()), meshes)],
            roots: paints
                .iter()
                .enumerate()
                .map(|(i, &m)| place(3.0 * i as f64, m))
                .collect(),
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

fn targets() -> [Target; 2] {
    [
        Target::Release(skpwright::Release::R2021),
        Target::Release(skpwright::Release::R2017),
    ]
}

fn reopen(d: &Document, t: Target) -> Document {
    let env = WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    };
    let bytes = export(d, t, env).unwrap().bytes;
    let out = skp_import::import(&bytes).unwrap();
    let mut r = Document::new();
    r.ingest(out.scene, out.textures_missing).unwrap();
    r.forget_history().unwrap();
    r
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

fn materials_on_the_shapes(d: &Document) -> usize {
    let mut n = 0;
    for i in d.instance_ids() {
        for o in d.def_members(d.instance_def(i).unwrap()).unwrap() {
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

/// One textured corner as drawn: placement x (mm), corner (world), uv
/// under the face's frame or Hew's default in the effective paint's size.
type Corner = (i64, String, [f64; 2]);

/// One textured face: placement x (mm), first corner (definition space),
/// and the area scale |duv| / |dq| over its first three corners (x100).
type Scale = (i64, String, i64);

fn drawn(d: &Document) -> (Vec<Corner>, Vec<Scale>) {
    let mut corners = Vec::new();
    let mut scales = Vec::new();
    for i in d.instance_ids() {
        let pose = d.instance_pose(i).unwrap();
        let x0 = pose.apply_point(Point3::ORIGIN).x;
        let xk = (x0 * 1000.0).round() as i64;
        let lent = d.instance_material(i).flatten();
        for o in d.def_members(d.instance_def(i).unwrap()).unwrap() {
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
                let uv = |q: Point3| match f.uv_frame {
                    Some(fr) => fr.apply(q),
                    None => [
                        q.to_vec().dot(a) / t.world_size[0],
                        q.to_vec().dot(b) / t.world_size[1],
                    ],
                };
                let pts: Vec<Point3> = ob
                    .loop_half_edges(f.outer_loop)
                    .map(|h| pose.apply_point(v[he[h].origin].position))
                    .collect();
                for &q in &pts {
                    corners.push((xk, format!("{:.4},{:.4},{:.4}", q.x, q.y, q.z), uv(q)));
                }
                let (u0, u1, u2) = (uv(pts[0]), uv(pts[1]), uv(pts[2]));
                let a_uv =
                    ((u1[0] - u0[0]) * (u2[1] - u0[1]) - (u1[1] - u0[1]) * (u2[0] - u0[0])).abs();
                let a_q = (pts[1] - pts[0]).cross(pts[2] - pts[0]).length();
                let key = format!("{:.2},{:.2},{:.2}", pts[0].x - x0, pts[0].y, pts[0].z);
                scales.push((xk, key, (a_uv / a_q * 100.0).round() as i64));
            }
        }
    }
    corners.sort_by(|x, y| {
        x.0.cmp(&y.0)
            .then(x.1.cmp(&y.1))
            .then(x.2[0].total_cmp(&y.2[0]))
    });
    scales.sort();
    (corners, scales)
}

/// After a whole export to each target and a reopen: one definition, no
/// material on the shapes, every textured face's scale and corner UVs the
/// document's under each placement.
fn assert_round_trip(what: &str, d: &Document) {
    let (before, before_scales) = drawn(d);
    let mut bad = Vec::new();
    for t in targets() {
        let r = reopen(d, t);
        let defs = definitions(&r);
        let own = materials_on_the_shapes(&r);
        if defs != 1 || own != 0 {
            bad.push(format!(
                "{what} {t:?}: {defs} definitions, {own} materials on the shapes"
            ));
        }
        let (after, after_scales) = drawn(&r);
        let off: Vec<_> = before_scales
            .iter()
            .zip(&after_scales)
            .filter(|(a, b)| a != b)
            .collect();
        if before_scales.len() != after_scales.len() || !off.is_empty() {
            bad.push(format!(
                "{what} {t:?}: {} of {} face scales differ, e.g. {:?}",
                off.len(),
                before_scales.len(),
                off.first()
            ));
        }
        if before.len() != after.len() {
            bad.push(format!(
                "{what} {t:?}: {} corners vs {}",
                after.len(),
                before.len()
            ));
            continue;
        }
        let worst = before
            .iter()
            .zip(&after)
            .map(|(a, b)| (a.2[0] - b.2[0]).abs().max((a.2[1] - b.2[1]).abs()))
            .fold(0.0f64, f64::max);
        if worst > 1e-9 {
            bad.push(format!("{what} {t:?}: worst corner uv error {worst}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// The case of Oak and Walnut (half Oak's tile size) copies. The
/// plain Object under the Oak copy must not come back at Walnut's scale.
#[test]
fn a_frameless_object_beside_a_framed_one_keeps_each_paints_scale() {
    assert_round_trip("panel first", &doc_of(false, &[Some(0), Some(1)]));
    assert_round_trip("plain first", &doc_of(true, &[Some(0), Some(1)]));
}

/// The same with the Walnut copy and an unpainted copy written before Oak.
#[test]
fn a_frameless_object_keeps_its_scale_whatever_the_write_order() {
    assert_round_trip(
        "walnut, none, oak",
        &doc_of(true, &[Some(1), None, Some(0)]),
    );
    assert_round_trip(
        "none, oak, walnut",
        &doc_of(false, &[None, Some(0), Some(1)]),
    );
}

/// Control: two copies under one paint. The definition stays shared and
/// the frameless Object comes back frameless.
#[test]
fn a_frameless_object_beside_a_framed_one_under_one_paint() {
    assert_round_trip("one paint", &doc_of(false, &[Some(0), Some(0)]));
}
