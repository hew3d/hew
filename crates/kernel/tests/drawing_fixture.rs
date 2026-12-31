//! The drawing fixture the app's picture comparison opens: components that
//! hold drawings (free sketches with filled and unfilled regions, imported
//! plain linework), nested three levels deep and placed several times with
//! different transforms.
//!
//! The committed files are `app/e2e/fixtures/drawings.hew` and
//! `drawings-far.hew` (the same model 1 km from the origin). Rewrite them
//! with:
//!
//! ```text
//! cargo test -p kernel --test all drawing_fixture::write_drawing_fixtures -- --ignored --exact
//! ```

use std::path::PathBuf;

use kernel::trig;
use kernel::{
    CameraProjection, CameraState, DefRecipe, Document, ImportNode, ImportScene, ImportSketch,
    MeshRecipe, Plane, Point3, Transform, Vec3,
};

/// Where the camera looks, and from where, relative to the model's origin.
const TARGET: [f64; 3] = [9.8, 4.0, 0.0];
const EYE: [f64; 3] = [4.0, -12.0, 17.5];
const FOV_DEG: f64 = 45.0;

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn ground() -> Plane {
    Plane::from_point_normal(p(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).expect("ground plane")
}

/// A vertical plane facing -Y at `y`.
fn upright(y: f64) -> Plane {
    Plane::from_point_normal(p(0.0, y, 0.0), Vec3::new(0.0, -1.0, 0.0)).expect("upright plane")
}

fn closed(ring: &[Point3]) -> Vec<[Point3; 2]> {
    (0..ring.len())
        .map(|i| [ring[i], ring[(i + 1) % ring.len()]])
        .collect()
}

fn open_chain(pts: &[Point3]) -> Vec<[Point3; 2]> {
    pts.windows(2).map(|w| [w[0], w[1]]).collect()
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Point3> {
    vec![
        p(x0, y0, 0.0),
        p(x1, y0, 0.0),
        p(x1, y1, 0.0),
        p(x0, y1, 0.0),
    ]
}

fn polygon(cx: f64, cy: f64, r: f64, n: usize) -> Vec<Point3> {
    (0..n)
        .map(|i| {
            let t = std::f64::consts::TAU * i as f64 / n as f64;
            p(cx + r * trig::cos(t), cy + r * trig::sin(t), 0.0)
        })
        .collect()
}

/// A sketch owned by definition `def`. `plain` marks it imported linework,
/// which draws as plain ink with no fill.
fn sketch(
    def: Option<usize>,
    plane: Plane,
    segments: Vec<[Point3; 2]>,
    filled: Vec<Vec<Point3>>,
    plain: bool,
) -> ImportSketch {
    ImportSketch {
        plane,
        def,
        group: None,
        segments,
        curves: Vec::new(),
        filled,
        tags: Vec::new(),
        imported: plain,
    }
}

fn block(name: &str, x0: f64, y0: f64, x1: f64, y1: f64, h: f64) -> MeshRecipe {
    let positions = vec![
        p(x0, y0, 0.0),
        p(x1, y0, 0.0),
        p(x1, y1, 0.0),
        p(x0, y1, 0.0),
        p(x0, y0, h),
        p(x1, y0, h),
        p(x1, y1, h),
        p(x0, y1, h),
    ];
    let faces = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ];
    MeshRecipe {
        name: name.into(),
        positions,
        faces,
        face_materials: vec![kernel::NO_MATERIAL; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

fn place(def: usize, name: &str, pose: Transform) -> ImportNode {
    ImportNode::Instance {
        def,
        pose,
        name: Some(name.into()),
        tags: Vec::new(),
        hidden: false,
        key: None,
        material: None,
    }
}

/// Rotate about +Z by `degrees`, then move by `(x, y, 0)`.
fn at(degrees: f64, x: f64, y: f64) -> Transform {
    Transform::rotation(Vec3::new(0.0, 0.0, 1.0), degrees.to_radians())
        .expect("rotation about Z")
        .then(&Transform::translation(Vec3::new(x, y, 0.0)))
}

const LEAF: usize = 0;
const MID: usize = 1;
const TOP: usize = 2;

fn leaf_sketches() -> Vec<ImportSketch> {
    let d = Some(LEAF);
    // A rectangle with a rectangular hole.
    let outer = rect(0.0, 0.0, 1.2, 0.8);
    let hole = rect(0.3, 0.2, 0.9, 0.6);
    let mut holed = closed(&outer);
    holed.extend(closed(&hole));
    // A circle, an L and an open zigzag.
    let circle = polygon(1.9, 0.4, 0.36, 24);
    let ell = vec![
        p(0.0, 1.0, 0.0),
        p(1.1, 1.0, 0.0),
        p(1.1, 1.3, 0.0),
        p(0.5, 1.3, 0.0),
        p(0.5, 1.75, 0.0),
        p(0.0, 1.75, 0.0),
    ];
    let zigzag = [
        p(0.7, 1.45, 0.0),
        p(0.85, 1.75, 0.0),
        p(1.0, 1.45, 0.0),
        p(1.15, 1.75, 0.0),
        p(1.3, 1.45, 0.0),
    ];
    // A standing triangle.
    let tri = vec![p(1.4, 1.8, 0.0), p(2.3, 1.8, 0.0), p(1.85, 1.8, 0.9)];
    // Imported linework: a small grid.
    let mut grid = Vec::new();
    for i in 0..4 {
        let x = 1.5 + 0.25 * i as f64;
        grid.push([p(x, 0.95, 0.0), p(x, 1.5, 0.0)]);
    }
    for j in 0..3 {
        let y = 1.0 + 0.2 * j as f64;
        grid.push([p(1.45, y, 0.0), p(2.3, y, 0.0)]);
    }
    vec![
        sketch(d, ground(), holed, vec![outer], false),
        sketch(d, ground(), closed(&circle), vec![circle], false),
        sketch(d, ground(), closed(&ell), vec![ell], false),
        sketch(d, ground(), open_chain(&zigzag), Vec::new(), false),
        sketch(d, upright(1.8), closed(&tri), vec![tri], false),
        sketch(d, ground(), grid, Vec::new(), true),
    ]
}

fn mid_sketches() -> Vec<ImportSketch> {
    let d = Some(MID);
    let penta = polygon(0.9, 2.9, 0.55, 5);
    let gate = vec![
        p(1.9, 2.5, 0.0),
        p(2.7, 2.5, 0.0),
        p(2.7, 2.5, 0.7),
        p(1.9, 2.5, 0.7),
    ];
    let frame = [
        p(3.2, 3.0, 0.0),
        p(4.8, 3.0, 0.0),
        p(4.8, 3.6, 0.0),
        p(4.0, 3.2, 0.0),
        p(3.2, 3.6, 0.0),
    ];
    vec![
        sketch(d, ground(), closed(&penta), vec![penta], false),
        sketch(d, upright(2.5), closed(&gate), vec![gate], false),
        sketch(d, ground(), open_chain(&frame), Vec::new(), true),
    ]
}

fn top_sketches() -> Vec<ImportSketch> {
    let d = Some(TOP);
    let hex = polygon(1.2, 4.0, 0.35, 6);
    let arrow = [p(2.2, 4.0, 0.0), p(4.2, 4.0, 0.0), p(3.8, 4.25, 0.0)];
    vec![
        sketch(d, ground(), closed(&hex), vec![hex], false),
        sketch(d, ground(), open_chain(&arrow), Vec::new(), false),
    ]
}

/// The whole model, with every world placement and the camera moved by
/// `shift`.
fn scene(shift: Vec3) -> ImportScene {
    let world = |t: Transform| t.then(&Transform::translation(shift));
    let leaf = DefRecipe {
        name: Some("Leaf".into()),
        children: vec![ImportNode::Mesh(block("Peg", 2.45, 0.0, 2.75, 0.3, 0.5))],
        locked: false,
    };
    let mid = DefRecipe {
        name: Some("Mid".into()),
        children: vec![
            place(LEAF, "Left leaf", Transform::IDENTITY),
            place(LEAF, "Turned leaf", at(90.0, 5.2, 0.0)),
            ImportNode::Mesh(block("Rail", 2.9, 1.9, 4.4, 2.2, 0.35)),
        ],
        locked: false,
    };
    let top = DefRecipe {
        name: Some("Top".into()),
        children: vec![
            place(MID, "Near mid", Transform::IDENTITY),
            place(MID, "Far mid", at(180.0, 5.0, 8.4)),
            ImportNode::Mesh(block("Post", 4.6, 3.8, 4.9, 4.1, 1.0)),
        ],
        locked: false,
    };
    let stretched = Transform::scale(Vec3::new(1.2, 0.85, 1.0));
    let roots = vec![
        place(TOP, "Alpha", world(Transform::IDENTITY)),
        place(TOP, "Beta", world(at(12.0, 7.2, -0.8))),
        place(MID, "Gamma", world(stretched.then(&at(-8.0, 12.9, 0.8)))),
        place(LEAF, "Delta", world(at(30.0, 14.0, 5.0))),
        ImportNode::Mesh({
            // The section tool is clicked on this block's -Y face.
            let mut m = block("Cutter", 5.4, 2.6, 6.4, 3.0, 1.8);
            for q in &mut m.positions {
                *q = *q + shift;
            }
            m
        }),
    ];
    let mut sketches = leaf_sketches();
    sketches.extend(mid_sketches());
    sketches.extend(top_sketches());
    let eye = p(EYE[0], EYE[1], EYE[2]) + shift;
    let target = p(TARGET[0], TARGET[1], TARGET[2]) + shift;
    ImportScene {
        materials: Vec::new(),
        defs: vec![leaf, mid, top],
        roots,
        guides: Vec::new(),
        tags: Vec::new(),
        camera: Some(CameraState {
            projection: CameraProjection::Perspective,
            fov_deg: FOV_DEG,
            parallel_height: CameraState::height_at_target(eye, target, FOV_DEG),
            eye,
            target,
            up: Vec3::new(0.0, 0.0, 1.0),
            image_width: None,
            aspect_ratio: None,
        }),
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: kernel::ImportSceneExtra {
            sketches,
            // Hew's own work: each sketch is marked imported only where its
            // recipe says so.
            native: true,
            ..Default::default()
        },
    }
}

fn build(shift: Vec3) -> Vec<u8> {
    let mut doc = Document::new();
    let wanted = leaf_sketches().len() + mid_sketches().len() + top_sketches().len();
    let (report, _) = doc
        .ingest(scene(shift), Vec::new())
        .expect("the scene ingests");
    assert!(report.skipped.is_empty(), "nothing is skipped");
    assert_eq!(report.sketches.iter().flatten().count(), wanted);
    doc.save()
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"))
        .join("../../app/e2e/fixtures")
        .join(name)
}

const FILES: [(&str, f64); 2] = [("drawings.hew", 0.0), ("drawings-far.hew", 1000.0)];

#[test]
#[ignore = "writes the committed fixtures; run with --ignored to regenerate them"]
fn write_drawing_fixtures() {
    for (name, x) in FILES {
        std::fs::write(fixture(name), build(Vec3::new(x, 0.0, 0.0))).expect("write the fixture");
    }
}

#[test]
fn the_committed_drawing_fixtures_hold_nested_drawings() {
    for (name, _) in FILES {
        let bytes = std::fs::read(fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let doc = Document::load(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(doc.component_ids().len(), 3, "{name}");
        // Top places Mid twice, each Mid places Leaf twice: every depth
        // holds its own drawing.
        let per_def: Vec<usize> = doc
            .component_ids()
            .into_iter()
            .map(|d| doc.expanded_def_sketch_placements(d).len())
            .collect();
        let leaf = leaf_sketches().len();
        let mid = mid_sketches().len() + 2 * leaf;
        let top = top_sketches().len() + 2 * mid;
        let mut sorted = per_def.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, vec![leaf, mid, top], "{name}");
    }
}
