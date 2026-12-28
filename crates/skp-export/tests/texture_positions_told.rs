// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no document a user keeps is built here).
#![allow(clippy::disallowed_methods)]

//! Two gaps in what SketchUp is told about where a texture lies:
//!
//! * a face whose back is textured, whose front has no paint and which has no
//!   texture frame. Hew draws the back by the solid's texture axes, which
//!   are SketchUp's default only until the solid moves, so the file must say
//!   where it lies;
//! * a file an earlier Hew wrote, whose placements all carry clear flags, so
//!   SketchUp draws every texture at its default position. Saving over such a
//!   file flags the faces that Hew built and this save carries over.

use kernel::*;
use skp_export::{SkpSource, Target, WriteEnv, export, save};
use skpwright::{MeshFace, Model, Owner, Release, Side, Value};

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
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

const OAK: u32 = 0;
const WALNUT: u32 = 1;
const PLAIN: u32 = 2;
const OAK_SIZE: [f64; 2] = [0.254, 0.508];

/// A frame on a face with in-plane axes `a` and `b`, one tile per
/// `OAK_SIZE`, shifted by a quarter and a half tile: never SketchUp's
/// default placement.
fn shifted(a: Vec3, b: Vec3) -> Option<UvFrame> {
    Some(UvFrame {
        s: a * (1.0 / OAK_SIZE[0]),
        t: b * (1.0 / OAK_SIZE[1]),
        u0: 0.25,
        v0: 0.5,
    })
}

/// A unit box at `x`, its faces in the order bottom, top, y = 0, x = 1,
/// y = 1, x = 0, painted and framed by the arguments.
fn panel(x: f64, front: [u32; 6], back: [u32; 6], framed: [bool; 6]) -> MeshRecipe {
    let (ex, ey, ez) = (
        Vec3::new(1., 0., 0.),
        Vec3::new(0., 1., 0.),
        Vec3::new(0., 0., 1.),
    );
    let axes = [(ex, ey), (ex, ey), (ex, ez), (ey, ez), (ex, ez), (ey, ez)];
    let extra = kernel::MeshExtra {
        face_back_materials: back.to_vec(),
        ..Default::default()
    };
    MeshRecipe {
        name: "Panel".to_string(),
        positions: vec![
            p(x, 0., 0.),
            p(x + 1., 0., 0.),
            p(x + 1., 1., 0.),
            p(x, 1., 0.),
            p(x, 0., 1.),
            p(x + 1., 0., 1.),
            p(x + 1., 1., 1.),
            p(x, 1., 1.),
        ],
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: front.to_vec(),
        face_uv_frames: (0..6)
            .map(|i| {
                if framed[i] {
                    shifted(axes[i].0, axes[i].1)
                } else {
                    None
                }
            })
            .collect(),
        face_holes: vec![Vec::new(); 6],
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra,
    }
}

fn scene_of(meshes: Vec<MeshRecipe>) -> ImportScene {
    ImportScene {
        materials: vec![
            tex("Oak", 200, OAK_SIZE),
            tex("Walnut", 60, [0.127, 0.254]),
            Material::solid("Plain".to_string(), Rgba8::rgba(10, 200, 10, 255)),
        ],
        defs: Vec::new(),
        roots: meshes.into_iter().map(ImportNode::Mesh).collect(),
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: Default::default(),
    }
}

fn doc_of(meshes: Vec<MeshRecipe>) -> Document {
    let mut d = Document::new();
    d.ingest(scene_of(meshes), Vec::new()).unwrap();
    d.forget_history().unwrap();
    d
}

/// Opens `bytes` as the app does, with the source a save back needs.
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

/// `bytes` with its model changed by `f`.
fn rewrite(bytes: &[u8], f: impl FnOnce(&mut Model)) -> Vec<u8> {
    let mut m = Model::parse(bytes).unwrap();
    f(&mut m);
    skpwright::Document::from_model_with(
        &m,
        skpwright::WriteEnv {
            unix_time: 1_800_000_000,
            seed: 3,
        },
    )
    .and_then(|d| d.write())
    .unwrap()
}

const N: u32 = NO_MATERIAL;

/// A textured back on every face, nothing in front, no frame.
fn bare_backs() -> MeshRecipe {
    panel(0.0, [N; 6], [OAK; 6], [false; 6])
}

/// The largest distance, in tiles, between where a reader of the file puts
/// the back's texture and where Hew draws it in `d`, which holds one solid:
/// by the solid's texture axes, as the tessellator does.
fn worst_miss(d: &Document, bytes: &[u8]) -> (usize, f64) {
    let axes = *d.object(d.live_object_ids()[0]).unwrap().texture_axes();
    let m = Model::parse(bytes).unwrap();
    let size = (OAK_SIZE[0] / 0.0254, OAK_SIZE[1] / 0.0254);
    let (mut faces, mut worst) = (0, 0.0f64);
    for r in &m.geometry {
        for f in &r.mesh.faces {
            faces += 1;
            let x = f.uv_xform(Side::Back, size).unwrap();
            let n = Vec3::new(f.normal[0], f.normal[1], f.normal[2]);
            let own = axes.projection(n);
            for &v in &f.outer {
                let q = r.mesh.vertices[v as usize];
                let got = x.apply(q);
                let want = own.uv(p(q[0], q[1], q[2]), OAK_SIZE);
                worst = worst
                    .max((got[0] - want[0]).abs())
                    .max((got[1] - want[1]).abs());
            }
        }
    }
    (faces, worst)
}

/// Every release that holds a placement (SketchUp 3 has none).
fn placing_releases() -> Vec<Target> {
    let mut v = vec![Target::ByContent];
    v.extend(
        Release::ALL
            .into_iter()
            .chain(Release::ARCHIVE)
            .filter(|&r| r != Release::R3)
            .map(Target::Release),
    );
    v
}

fn frames(d: &Document) -> usize {
    d.live_object_ids()
        .into_iter()
        .chain(
            d.instance_ids()
                .into_iter()
                .flat_map(|i| d.def_members(d.instance_def(i).unwrap()).unwrap()),
        )
        .map(|o| {
            let ob = d.object(o).unwrap();
            ob.faces()
                .iter()
                .filter(|(_, f)| f.uv_frame.is_some())
                .count()
        })
        .sum()
}

#[test]
fn a_textured_back_behind_a_bare_front_says_where_it_lies() {
    let d = doc_of(vec![bare_backs()]);
    for t in placing_releases() {
        let bytes = export(&d, t, env()).unwrap().bytes;
        let (faces, worst) = worst_miss(&d, &bytes);
        assert_eq!(faces, 6, "{t:?}");
        assert!(worst < 1e-6, "{t:?}: off by {worst} tiles");
        // SketchUp obeys a moved side only when it is flagged.
        for f in Model::parse(&bytes)
            .unwrap()
            .geometry
            .iter()
            .flat_map(|r| &r.mesh.faces)
        {
            let t = f.texture.as_deref().expect("a placement record");
            assert_eq!(t.flags, [0, u32::from(!is_identity(&t.back))]);
            assert!(is_identity(&t.front));
        }
    }
}

#[test]
fn a_textured_back_behind_a_bare_front_reopens_without_a_frame() {
    // The document held no frame, so none may come back: a frame would also
    // place whatever paint the front takes later.
    let d = doc_of(vec![bare_backs()]);
    for t in [Target::Release(Release::R2017), Target::ByContent] {
        let bytes = export(&d, t, env()).unwrap().bytes;
        assert_eq!(frames(&open(&bytes).0), 0, "{t:?}");
    }
}

/// A solid's texture axes ride with it, so a turned solid's backs are away
/// from SketchUp's default: each is flagged, and comes back where it was.
#[test]
fn a_textured_back_on_a_turned_solid_keeps_its_place() {
    let mut d = doc_of(vec![bare_backs()]);
    let o = d.live_object_ids()[0];
    let turn = Transform::rotation(Vec3::new(1.0, 2.0, 3.0), 0.7)
        .unwrap()
        .then(&Transform::translation(Vec3::new(0.1, 0.2, 0.3)));
    d.transform_object(o, &turn).unwrap();
    let axes = *d.object(o).unwrap().texture_axes();
    for t in placing_releases() {
        let bytes = export(&d, t, env()).unwrap().bytes;
        let (faces, worst) = worst_miss(&d, &bytes);
        assert_eq!(faces, 6, "{t:?}");
        assert!(worst < 1e-6, "{t:?}: off by {worst} tiles");
        for f in Model::parse(&bytes)
            .unwrap()
            .geometry
            .iter()
            .flat_map(|r| &r.mesh.faces)
        {
            let t = f.texture.as_deref().expect("a placement record");
            assert_eq!(t.flags, [0, 1]);
            assert!(is_identity(&t.front));
        }
    }
    for t in [Target::Release(Release::R2017), Target::ByContent] {
        let (back, _) = open(&export(&d, t, env()).unwrap().bytes);
        let ob = back.object(back.live_object_ids()[0]).unwrap();
        assert_eq!(ob.faces().len(), 6, "{t:?}");
        for (_, f) in ob.faces().iter() {
            let frame = f.uv_frame.expect("a frame holds the position");
            let own = axes.projection(f.plane.normal());
            for h in ob.loop_half_edges(f.outer_loop) {
                let q = ob.vertices()[ob.half_edges()[h].origin].position;
                let (got, want) = (frame.apply(q), own.uv(q, OAK_SIZE));
                for i in 0..2 {
                    assert!((got[i] - want[i]).abs() < 1e-6, "{t:?}: {got:?} {want:?}");
                }
            }
        }
    }
}

#[test]
fn a_bare_front_under_painted_placements_is_not_moved_by_its_back() {
    let place = |x: f64, material: Option<u32>| ImportNode::Instance {
        def: 0,
        pose: Transform::translation(Vec3::new(x, 0.0, 0.0)),
        name: None,
        tags: Vec::new(),
        hidden: false,
        key: None,
        material,
    };
    let mut scene = scene_of(Vec::new());
    scene.defs = vec![DefRecipe::from_meshes(
        Some("PanelDef".into()),
        vec![bare_backs()],
    )];
    scene.roots = vec![place(0.0, Some(OAK)), place(3.0, Some(WALNUT))];
    let mut d = Document::new();
    d.ingest(scene, Vec::new()).unwrap();
    d.forget_history().unwrap();
    for t in [Target::Release(Release::R2017), Target::ByContent] {
        let (back, _) = open(&export(&d, t, env()).unwrap().bytes);
        assert_eq!(frames(&back), 0, "{t:?}");
        let ids = back.instance_ids();
        assert_eq!(ids.len(), 2);
        assert_eq!(
            back.instance_def(ids[0]),
            back.instance_def(ids[1]),
            "{t:?}: one component still"
        );
    }
}

#[test]
fn a_back_moved_in_sketchup_is_read_where_it_was_put() {
    let d = doc_of(vec![bare_backs()]);
    let bytes = export(&d, Target::Release(Release::R2017), env())
        .unwrap()
        .bytes;
    let moved = rewrite(&bytes, |m| {
        for f in m.geometry.iter_mut().flat_map(|r| &mut r.mesh.faces) {
            let t = f.texture.as_mut().unwrap();
            t.back = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 3.0, 4.0, 1.0];
            t.flags = [0, 1];
        }
    });
    assert_eq!(frames(&open(&moved).0), 6);
}

// ── Files an earlier Hew wrote ────────────────────────────────────────────

fn is_identity(k: &[f64; 9]) -> bool {
    let id = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    k.iter().zip(id).all(|(a, b)| (a / k[8] - b).abs() < 1e-9)
}

fn hew_entries(m: &mut Model) -> impl Iterator<Item = (Owner, &mut Vec<(String, Value)>)> {
    m.dictionaries.iter_mut().flat_map(|a| {
        let owner = a.owner;
        a.dictionaries
            .iter_mut()
            .filter(|d| d.name == "hew")
            .map(move |d| (owner, &mut d.entries))
    })
}

/// Clears every flag and takes out the mark today's Hew leaves: the file as
/// a Hew before the flags wrote it.
fn as_an_earlier_hew(m: &mut Model) {
    for f in m.geometry.iter_mut().flat_map(|r| &mut r.mesh.faces) {
        if let Some(t) = f.texture.as_mut() {
            t.flags = [0, 0];
        }
    }
    for (owner, entries) in hew_entries(m) {
        if owner == Owner::Model {
            entries.retain(|(k, _)| k != "placed_flags");
        }
    }
}

/// A textured box, one face for each case (bottom: textured front; top:
/// plain front, textured back; y = 0: bare front with a frame, textured
/// back; x = 1: both textured; y = 1: plain; x = 0: bare front with a
/// frame), and a plain box beside it.
fn two_boxes() -> Document {
    doc_of(vec![
        panel(
            0.0,
            [OAK, PLAIN, N, OAK, PLAIN, N],
            [N, OAK, OAK, WALNUT, N, N],
            [true, true, true, true, false, true],
        ),
        panel(3.0, [PLAIN; 6], [N; 6], [false; 6]),
    ])
}

/// The flags of every face that has a placement record, by its normal.
fn flags(bytes: &[u8]) -> Vec<([i64; 3], [u32; 2])> {
    let m = Model::parse(bytes).unwrap();
    let mut out: Vec<_> = m
        .geometry
        .iter()
        .flat_map(|r| &r.mesh.faces)
        .filter_map(|f: &MeshFace| {
            let t = f.texture.as_deref()?;
            Some((f.normal.map(|c| c.round() as i64), t.flags))
        })
        .collect();
    out.sort();
    out
}

/// Opens `bytes`, moves the plain box only, and saves back: the textured
/// box is carried over as the file has it.
fn save_back(bytes: &[u8], t: Target) -> Vec<u8> {
    let (mut d, src) = open(bytes);
    let plain = d
        .live_object_ids()
        .into_iter()
        .find(|&o| {
            let ob = d.object(o).unwrap();
            ob.faces().iter().all(|(_, f)| f.uv_frame.is_none())
        })
        .unwrap();
    d.transform_object(plain, &Transform::translation(Vec3::new(0.0, 2.0, 0.0)))
        .unwrap();
    save(&d, t, env(), Some(&src)).unwrap().export.bytes
}

const CLEAR: [([i64; 3], [u32; 2]); 5] = [
    ([-1, 0, 0], [0, 0]),
    ([0, -1, 0], [0, 0]),
    ([0, 0, -1], [0, 0]),
    ([0, 0, 1], [0, 0]),
    ([1, 0, 0], [0, 0]),
];

/// What a fresh write flags: textured sides that are not at the default. A
/// bare front (x = 0, y = 0) stays clear.
const FLAGGED: [([i64; 3], [u32; 2]); 5] = [
    ([-1, 0, 0], [0, 0]),
    ([0, -1, 0], [0, 1]),
    ([0, 0, -1], [1, 0]),
    ([0, 0, 1], [0, 1]),
    ([1, 0, 0], [1, 1]),
];

/// The releases tried: a dictionary marks the file as Hew's from
/// SketchUp 5 on.
fn marked_releases() -> [Target; 5] {
    [
        Target::Release(Release::R5),
        Target::Release(Release::R8),
        Target::Release(Release::R2013),
        Target::Release(Release::R2017),
        Target::ByContent,
    ]
}

#[test]
fn a_save_back_flags_the_faces_an_earlier_hew_wrote() {
    for t in marked_releases() {
        let new = export(&two_boxes(), t, env()).unwrap().bytes;
        assert_eq!(flags(&new), FLAGGED, "{t:?}: written today");
        let old = rewrite(&new, as_an_earlier_hew);
        assert_eq!(flags(&old), CLEAR, "{t:?}: the earlier file");
        let saved = save_back(&old, t);
        assert_eq!(flags(&saved), FLAGGED, "{t:?}: saved back");
        // Only the flags: every matrix is the file's.
        let matrices = |b: &[u8]| {
            let mut v: Vec<String> = Model::parse(b)
                .unwrap()
                .geometry
                .iter()
                .flat_map(|r| &r.mesh.faces)
                .filter_map(|f| f.texture.as_deref())
                .map(|t| format!("{:?} {:?}", t.front, t.back))
                .collect();
            v.sort();
            v
        };
        assert_eq!(matrices(&saved), matrices(&old), "{t:?}");
    }
}

#[test]
fn a_save_back_flags_loose_geometry_an_earlier_hew_built() {
    let new = export(&two_boxes(), Target::Release(Release::R2017), env())
        .unwrap()
        .bytes;
    // The textured box's faces moved out of its group into the model.
    let loose = |m: &mut Model, built: bool| {
        let root = m
            .geometry
            .iter()
            .position(|r| r.def_index.is_none())
            .unwrap();
        let from = m
            .geometry
            .iter()
            .position(|r| r.mesh.faces.iter().any(|f| f.texture.is_some()))
            .unwrap();
        let map = m.geometry[from].def_index.unwrap() as u32;
        m.geometry[root].mesh = std::mem::take(&mut m.geometry[from].mesh);
        m.geometry[root].placed.retain(|p| p.defref != map);
        m.dictionaries
            .retain(|a| matches!(a.owner, Owner::Model | Owner::Definition(_)));
        for (owner, entries) in hew_entries(m) {
            if owner == Owner::Model {
                entries.retain(|(k, _)| k != "loose_built");
                if built {
                    entries.push(("loose_built".into(), Value::Bool(true)));
                }
            }
        }
        as_an_earlier_hew(m);
    };
    for (built, want) in [(true, FLAGGED), (false, CLEAR)] {
        let old = rewrite(&new, |m| loose(m, built));
        let saved = save_back(&old, Target::Release(Release::R2017));
        assert_eq!(flags(&saved), want, "built: {built}");
    }
}

#[test]
fn a_save_back_leaves_the_flags_of_faces_hew_did_not_write() {
    let t = Target::Release(Release::R2017);
    let new = export(&two_boxes(), t, env()).unwrap().bytes;
    type Change = fn(&mut Model);
    let cases: [(&str, Change); 4] = [
        ("a file with no mark of Hew's", |m| {
            m.dictionaries.clear();
        }),
        ("a group carried from another program's file", |m| {
            for (owner, entries) in hew_entries(m) {
                if matches!(owner, Owner::Definition(_)) {
                    entries.retain(|(k, _)| k != "built");
                }
            }
        }),
        ("a file today's Hew has already written", |m| {
            for (owner, entries) in hew_entries(m) {
                if owner == Owner::Model {
                    entries.push(("placed_flags".into(), Value::Bool(true)));
                }
            }
        }),
        ("a side positioned with pins", |m| {
            for f in m.geometry.iter_mut().flat_map(|r| &mut r.mesh.faces) {
                if let Some(t) = f.texture.as_mut() {
                    t.front_pins = vec![[0.0, 0.0, 0.0, 0.0]];
                }
            }
        }),
    ];
    for (what, change) in cases {
        let old = rewrite(&new, |m| {
            as_an_earlier_hew(m);
            change(m);
        });
        assert_eq!(flags(&save_back(&old, t)), CLEAR, "{what}");
    }
}
