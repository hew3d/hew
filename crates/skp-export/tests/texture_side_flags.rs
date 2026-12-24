// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no document a user keeps is built here).
#![allow(clippy::disallowed_methods)]

//! Each side of a face texture placement carries a flag, front then back
//! (`skpwright::FaceTexture::flags`). SketchUp sets it on every side whose
//! placement differs from its default and obeys a side's matrix only when
//! it is set: at 0 it draws that side at its default position. Every
//! SketchUp-authored file seen sets it on each non-identity side, and leaves
//! it clear on an identity side of a painted face's unpainted or plain
//! side. A side Hew positions must carry it; a side Hew does not position
//! (a plain or unpainted side, a texture at SketchUp's own default, or an
//! unpainted front holding only Hew's frame) keeps it clear.
mod common;

use std::collections::BTreeMap;

use kernel::*;
use skp_export::{SkpSource, Target, WriteEnv, export, save};
use skpwright::{FaceTexture, Model, Release};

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

fn doc_of(meshes: Vec<MeshRecipe>) -> Document {
    let mut d = Document::new();
    d.ingest(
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
        },
        Vec::new(),
    )
    .unwrap();
    d.forget_history().unwrap();
    d
}

const N: u32 = NO_MATERIAL;

/// One box, a face for each case:
/// - bottom: a positioned textured front, an unpainted back;
/// - top: a plain front, a positioned textured back;
/// - y = 0: an unpainted front holding Hew's frame, a positioned textured
///   back;
/// - x = 1: positioned textures on both sides;
/// - y = 1: a plain front and nothing else (no placement at all);
/// - x = 0: an unpainted front holding Hew's frame and nothing else.
fn cases() -> Document {
    doc_of(vec![panel(
        0.0,
        [OAK, PLAIN, N, OAK, PLAIN, N],
        [N, OAK, OAK, WALNUT, N, N],
        [true, true, true, true, false, true],
    )])
}

/// The flags each face is written with, by its normal rounded to a unit
/// axis; `None` for a face written with no placement.
type Flags = BTreeMap<[i64; 3], Option<([u32; 2], bool, bool)>>;

fn is_identity(k: &[f64; 9]) -> bool {
    let id = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    k.iter().zip(id).all(|(a, b)| (a / k[8] - b).abs() < 1e-9)
}

fn flags_of(bytes: &[u8]) -> Flags {
    let m = Model::parse(bytes).unwrap();
    let mut out = Flags::new();
    for f in m.geometry.iter().flat_map(|r| r.mesh.faces.iter()) {
        let key = f.normal.map(|c| c.round() as i64);
        let t: Option<&FaceTexture> = f.texture.as_deref();
        let v = t.map(|t| (t.flags, is_identity(&t.front), is_identity(&t.back)));
        // Another box's face with no placement never hides this one's.
        let e = out.entry(key).or_insert(v);
        if e.is_none() {
            *e = v;
        }
    }
    out
}

const BOTTOM: [i64; 3] = [0, 0, -1];
const TOP: [i64; 3] = [0, 0, 1];
const SOUTH: [i64; 3] = [0, -1, 0];
const EAST: [i64; 3] = [1, 0, 0];
const NORTH: [i64; 3] = [0, 1, 0];
const WEST: [i64; 3] = [-1, 0, 0];

fn every_release() -> Vec<Target> {
    let mut v = vec![Target::ByContent];
    v.extend(Release::ALL.into_iter().map(Target::Release));
    v.extend(Release::ARCHIVE.into_iter().map(Target::Release));
    v
}

/// What each face of [`cases`] must be written with: (flags, front matrix
/// is the identity, back matrix is the identity).
fn want_cases(got: &Flags, what: &str) {
    want_cases_but_west(got, what);
    assert_eq!(got[&WEST], Some(([0, 0], false, true)), "{what}: x = 0");
}

/// [`want_cases`] but for the x = 0 face, which Hew's own reopen leaves
/// without a frame (an unpainted face no placement paints).
fn want_cases_but_west(got: &Flags, what: &str) {
    // A positioned side is flagged; the other side of the record holds the
    // identity with its flag clear, as SketchUp writes an unpositioned
    // side.
    assert_eq!(got[&BOTTOM], Some(([1, 0], false, true)), "{what}: bottom");
    assert_eq!(got[&TOP], Some(([0, 1], true, false)), "{what}: top");
    // An unpainted front holding Hew's frame stays unflagged.
    assert_eq!(got[&SOUTH], Some(([0, 1], false, false)), "{what}: y = 0");
    assert_eq!(got[&EAST], Some(([1, 1], false, false)), "{what}: x = 1");
    // No placement: no record, as SketchUp writes for such a face.
    assert_eq!(got[&NORTH], None, "{what}: y = 1");
}

#[test]
fn a_positioned_side_is_flagged_and_an_unpositioned_one_is_not_in_every_release() {
    let d = cases();
    for t in every_release() {
        let got = flags_of(&export(&d, t, env()).unwrap().bytes);
        if t == Target::Release(Release::R3) {
            // Release 3 has no placement record at all.
            assert!(got.values().all(Option::is_none), "{got:?}");
            continue;
        }
        want_cases(&got, &format!("{t:?}"));
    }
}

#[test]
fn an_open_shells_back_is_flagged_like_its_front() {
    // A positioned textured box with no top: an open shell, so each
    // face's back carries the front's material and placement, flag
    // included.
    let mut m = panel(0.0, [OAK; 6], [N; 6], [true; 6]);
    m.faces.remove(1);
    m.face_materials.remove(1);
    m.face_uv_frames.remove(1);
    m.face_holes.remove(1);
    m.extra.face_back_materials.remove(1);
    let d = doc_of(vec![m]);
    for t in [Target::Release(Release::R2017), Target::ByContent] {
        let got = flags_of(&export(&d, t, env()).unwrap().bytes);
        assert_eq!(got[&BOTTOM], Some(([1, 1], false, false)), "{t:?}: {got:?}");
    }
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

/// `bytes` with every face placement replaced by `f(placement)`.
fn rewrite(bytes: &[u8], f: impl Fn(&mut skpwright::MeshFace)) -> Vec<u8> {
    let mut m = Model::parse(bytes).unwrap();
    for g in &mut m.geometry {
        for face in &mut g.mesh.faces {
            f(face);
        }
    }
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

#[test]
fn a_texture_at_sketchups_default_position_keeps_its_flags_clear() {
    // A box textured on every face at SketchUp's own default position: in
    // the file, painted faces with no placement record, as SketchUp writes
    // them. Hew opens it with each face's frame at that position, and
    // writes it back as the identity, unflagged.
    let d = doc_of(vec![panel(0.0, [OAK; 6], [N; 6], [true; 6])]);
    let first = export(&d, Target::Release(Release::R2017), env())
        .unwrap()
        .bytes;
    let sketchups = rewrite(&first, |f| f.texture = None);
    let (d, _) = open(&sketchups);
    for t in [Target::Release(Release::R2017), Target::ByContent] {
        let got = flags_of(&export(&d, t, env()).unwrap().bytes);
        assert_eq!(got.len(), 6, "{t:?}");
        for (n, v) in got {
            let (flags, front_id, _) = v.expect("Hew writes a record on each textured face");
            assert!(front_id, "{t:?} {n:?}: a default placement is the identity");
            assert_eq!(flags, [0, 0], "{t:?} {n:?}");
        }
    }
}

#[test]
fn a_save_back_flags_rewritten_faces_and_keeps_carried_ones() {
    // Two boxes: the first holds every case, the second is plain. Both are
    // in the source file; its placements carry a flag pattern SketchUp
    // writes (both bits on a positioned side) that Hew never makes, so a
    // carried face is told from a rewritten one.
    let d = doc_of(vec![
        panel(
            0.0,
            [OAK, PLAIN, N, OAK, PLAIN, N],
            [N, OAK, OAK, WALNUT, N, N],
            [true, true, true, true, false, true],
        ),
        panel(3.0, [PLAIN; 6], [N; 6], [false; 6]),
    ]);
    let first = save(&d, Target::Release(Release::R2017), env(), None)
        .unwrap()
        .export
        .bytes;
    let source = rewrite(&first, |f| {
        if let Some(t) = f.texture.as_mut() {
            t.flags = [3, 3];
        }
    });
    let textured = |d: &Document| {
        d.live_object_ids()
            .into_iter()
            .find(|&o| {
                let ob = d.object(o).unwrap();
                ob.faces().iter().any(|(_, f)| f.uv_frame.is_some())
            })
            .unwrap()
    };
    let plain = |d: &Document| {
        let t = textured(d);
        d.live_object_ids().into_iter().find(|&o| o != t).unwrap()
    };

    // The textured box unchanged: its faces are the file's, flags too.
    let (mut d, src) = open(&source);
    let o = plain(&d);
    d.transform_object(o, &Transform::translation(Vec3::new(0.0, 2.0, 0.0)))
        .unwrap();
    let out = save(&d, Target::Release(Release::R2017), env(), Some(&src)).unwrap();
    let got = flags_of(&out.export.bytes);
    for n in [BOTTOM, TOP, SOUTH, EAST, WEST] {
        assert_eq!(got[&n].map(|v| v.0), Some([3, 3]), "carried {n:?}");
    }

    // The textured box changed: its faces are rewritten by the rule.
    let (mut d, src) = open(&source);
    let o = textured(&d);
    d.transform_object(o, &Transform::translation(Vec3::new(0.0, 0.0, 2.0)))
        .unwrap();
    let out = save(&d, Target::Release(Release::R2017), env(), Some(&src)).unwrap();
    want_cases_but_west(&flags_of(&out.export.bytes), "rewritten");
}

#[test]
fn a_file_written_with_positioned_sides_unflagged_opens_with_its_positions() {
    // Files Hew wrote before the flags were set hold every positioned side
    // with its flag clear. Hew reads the matrix, not the flag, so such a
    // file opens with the same texture positions as one flagged.
    let d = cases();
    for t in [Target::Release(Release::R2017), Target::ByContent] {
        let flagged = export(&d, t, env()).unwrap().bytes;
        let unflagged = rewrite(&flagged, |f| {
            if let Some(t) = f.texture.as_mut() {
                t.flags = [0, 0];
            }
        });
        let frames = |bytes: &[u8]| {
            let (d, _) = open(bytes);
            let mut v: Vec<(i64, i64, i64, [i64; 6])> = Vec::new();
            for o in d.live_object_ids() {
                let ob = d.object(o).unwrap();
                for (_, f) in ob.faces().iter() {
                    let n = f.plane.normal();
                    let r = |x: f64| (x * 1e6).round() as i64;
                    let fr = f
                        .uv_frame
                        .map(|u| [r(u.s.x), r(u.s.y), r(u.s.z), r(u.t.z), r(u.u0), r(u.v0)])
                        .unwrap_or_default();
                    v.push((r(n.x), r(n.y), r(n.z), fr));
                }
            }
            v.sort();
            v
        };
        let want = frames(&flagged);
        assert!(
            want.iter().filter(|f| f.3 != [0; 6]).count() >= 4,
            "{t:?}: the positioned faces open with frames: {want:?}"
        );
        assert_eq!(frames(&unflagged), want, "{t:?}");
    }
}
