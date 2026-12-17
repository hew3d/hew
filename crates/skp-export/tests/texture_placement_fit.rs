//! A projective SketchUp texture placement opens as the least-squares affine
//! fit of its corner UVs, with a warning saying the distortion was
//! approximated; an exactly affine placement is unchanged and unreported.

use kernel::{ImportNode, Point3, UvFrame};
use skp_import::skpwright;

// ---- S-F22: projective texture placement ------------------------------

fn texture_png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, 2, 2);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.write_header()
        .unwrap()
        .write_image_data(&[255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255])
        .unwrap();
    out
}

/// A .skp (2026) of a textured unit box (1 m material), every face's
/// texture placement set to `k` (3x3 by rows).
fn with_placement(k: [f64; 9]) -> Vec<u8> {
    use kernel::*;
    let p = Point3::new;
    let mut mat = Material::solid("T".to_string(), Rgba8::rgba(255, 255, 255, 255));
    mat.texture = Some(Texture {
        image: texture_png(),
        format: ImageFormat::Png,
        world_size: [1.0, 1.0],
    });
    let (a, b) = (p(0., 0., 0.), p(1., 1., 1.));
    let mesh = MeshRecipe {
        name: "A".to_string(),
        positions: vec![
            p(a.x, a.y, a.z),
            p(b.x, a.y, a.z),
            p(b.x, b.y, a.z),
            p(a.x, b.y, a.z),
            p(a.x, a.y, b.z),
            p(b.x, a.y, b.z),
            p(b.x, b.y, b.z),
            p(a.x, b.y, b.z),
        ],
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![0; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    };
    let scene = ImportScene {
        materials: vec![mat],
        defs: Vec::new(),
        roots: vec![ImportNode::Mesh(mesh)],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let mut d = Document::new();
    d.ingest(scene, Vec::new()).unwrap();
    let first = skp_export::export(
        &d,
        skp_export::Target::ByContent,
        skp_export::WriteEnv {
            unix_time: 1_800_000_000,
            seed: 11,
        },
    )
    .unwrap();
    let mut m = skpwright::Model::parse(&first.bytes).unwrap();
    for g in &mut m.geometry {
        for f in &mut g.mesh.faces {
            f.texture = Some(Box::new(skpwright::FaceTexture {
                front: k,
                back: k,
                front_extra: [0.0; 3],
                back_extra: [0.0; 3],
                front_pins: Vec::new(),
                back_pins: Vec::new(),
                flags: [0, 1],
            }));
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

/// Every (face corners in metres, frame) of the opened mesh.
fn faces_of(out: &skp_import::SkpScene) -> Vec<(Vec<Point3>, Option<UvFrame>)> {
    let mut v = Vec::new();
    for n in &out.scene.roots {
        if let ImportNode::Mesh(m) = n {
            for (f, fr) in m.faces.iter().zip(&m.face_uv_frames) {
                v.push((f.iter().map(|&i| m.positions[i]).collect(), *fr));
            }
        }
    }
    v
}

/// Solves the 3x3 system `m x = r` (Gaussian elimination, partial pivots).
fn solve3(mut m: [[f64; 3]; 3], mut r: [f64; 3]) -> [f64; 3] {
    for c in 0..3 {
        let p = (c..3)
            .max_by(|&a, &b| m[a][c].abs().total_cmp(&m[b][c].abs()))
            .unwrap();
        m.swap(c, p);
        r.swap(c, p);
        for row in c + 1..3 {
            let f = m[row][c] / m[c][c];
            for k in c..3 {
                m[row][k] -= f * m[c][k];
            }
            r[row] -= f * r[c];
        }
    }
    let mut x = [0.0; 3];
    for c in (0..3).rev() {
        let mut v = r[c];
        for k in c + 1..3 {
            v -= m[c][k] * x[k];
        }
        x[c] = v / m[c][c];
    }
    x
}

/// Independent least-squares affine fit of `uvs` over a planar face's
/// `pts`: the fitted (u, v) at each corner.
fn lsq_at_corners(pts: &[Point3], uvs: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let d = |a: Point3, b: Point3| [a.x - b.x, a.y - b.y, a.z - b.z];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let unit = |a: [f64; 3]| {
        let l = dot(a, a).sqrt();
        [a[0] / l, a[1] / l, a[2] / l]
    };
    let e1 = unit(d(pts[1], pts[0]));
    let w = d(pts[2], pts[0]);
    let n = unit([
        e1[1] * w[2] - e1[2] * w[1],
        e1[2] * w[0] - e1[0] * w[2],
        e1[0] * w[1] - e1[1] * w[0],
    ]);
    let e2 = [
        n[1] * e1[2] - n[2] * e1[1],
        n[2] * e1[0] - n[0] * e1[2],
        n[0] * e1[1] - n[1] * e1[0],
    ];
    let ab: Vec<[f64; 2]> = pts
        .iter()
        .map(|&p| [dot(d(p, pts[0]), e1), dot(d(p, pts[0]), e2)])
        .collect();
    let mut m = [[0.0; 3]; 3];
    for q in &ab {
        let row = [q[0], q[1], 1.0];
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += row[i] * row[j];
            }
        }
    }
    let rhs = |sel: usize| {
        let mut r = [0.0; 3];
        for (q, uv) in ab.iter().zip(uvs) {
            for (i, v) in [q[0], q[1], 1.0].iter().enumerate() {
                r[i] += v * uv[sel];
            }
        }
        solve3(m, r)
    };
    let (cu, cv) = (rhs(0), rhs(1));
    ab.iter()
        .map(|q| {
            [
                cu[0] * q[0] + cu[1] * q[1] + cu[2],
                cv[0] * q[0] + cv[1] * q[1] + cv[2],
            ]
        })
        .collect()
}

/// For every face of the opened box: the corners (metres), the corner UVs
/// SketchUp's placement gives them, and the frame the open produced.
type FaceRow = (Vec<Point3>, Vec<[f64; 2]>, Option<UvFrame>);

fn opened(bytes: &[u8]) -> (skp_import::SkpScene, Vec<FaceRow>) {
    let out = skp_import::import(bytes).unwrap();
    let model = skpwright::Model::parse(bytes).unwrap();
    let size = (skpwright::INCH, skpwright::INCH); // a 1 m material, in inches
    let mut rows = Vec::new();
    for (pts, frame) in faces_of(&out) {
        let nrm = {
            let (a, b, c) = (pts[0], pts[1], pts[2]);
            let (u, v) = (
                [b.x - a.x, b.y - a.y, b.z - a.z],
                [c.x - a.x, c.y - a.y, c.z - a.z],
            );
            [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ]
        };
        let len = (nrm[0] * nrm[0] + nrm[1] * nrm[1] + nrm[2] * nrm[2]).sqrt();
        let faces = || model.geometry.iter().flat_map(|g| g.mesh.faces.iter());
        let along = |f: &skpwright::MeshFace| {
            (f.normal[0] * nrm[0] + f.normal[1] * nrm[1] + f.normal[2] * nrm[2]) / len
        };
        // A face wound the same way as its model face is the front side;
        // wound the other way, the open turned it and it is the back.
        let (mf, side) = faces()
            .find(|f| along(f) > 0.999)
            .map(|f| (f, skpwright::Side::Front))
            .or_else(|| {
                faces()
                    .find(|f| along(f) < -0.999)
                    .map(|f| (f, skpwright::Side::Back))
            })
            .expect("a model face with this normal");
        let x = mf.uv_xform(side, size).unwrap();
        let uvs = pts.iter().map(|p| x.apply([p.x, p.y, p.z])).collect();
        rows.push((pts, uvs, frame));
    }
    (out, rows)
}

const AFFINE: [f64; 9] = [10.0, 0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 0.0, 1.0];
const MILD_PROJECTIVE: [f64; 9] = [10.0, 0.0, 0.01, 0.0, 10.0, 0.004, 0.0, 0.0, 1.0];

#[test]
fn an_exactly_affine_texture_placement_is_unchanged_and_not_reported() {
    let (out, rows) = opened(&with_placement(AFFINE));
    assert!(!rows.is_empty());
    for (pts, uvs, frame) in &rows {
        let f = frame.expect("an affine placement keeps its frame");
        for (p, uv) in pts.iter().zip(uvs) {
            let got = f.apply(*p);
            assert!(
                (got[0] - uv[0]).abs() < 1e-6 && (got[1] - uv[1]).abs() < 1e-6,
                "{got:?} vs {uv:?}"
            );
        }
    }
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
}

#[test]
fn a_projective_texture_placement_opens_as_its_least_squares_affine_fit() {
    let (out, rows) = opened(&with_placement(MILD_PROJECTIVE));
    assert!(!rows.is_empty());
    let mut genuinely_projective = false;
    for (pts, uvs, frame) in &rows {
        let f =
            frame.expect("a projective placement is fitted, not dropped to the default mapping");
        let lsq = lsq_at_corners(pts, uvs);
        for ((p, uv), want) in pts.iter().zip(uvs).zip(&lsq) {
            let got = f.apply(*p);
            assert!(
                (got[0] - want[0]).abs() < 1e-6 && (got[1] - want[1]).abs() < 1e-6,
                "frame {got:?} is not the least-squares fit {want:?}"
            );
            if (got[0] - uv[0]).abs() > 1e-4 || (got[1] - uv[1]).abs() > 1e-4 {
                genuinely_projective = true;
            }
        }
    }
    assert!(
        genuinely_projective,
        "the fixture placement must not be exactly affine"
    );
    assert!(
        out.warnings
            .iter()
            .any(|w| w.contains("texture distortion approximated")),
        "no 'texture distortion approximated' warning: {:?}",
        out.warnings
    );
}
