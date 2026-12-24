//! Line-drawing behavior: perspective trimming, section cuts, extreme camera
//! input and the pair budget.
#![allow(clippy::disallowed_methods)]

mod common;

use common::*;
use hlr::{Camera, Item, Kind, Options, Projection, Section};
use kernel::{Point3, Transform, Vec3};
use tessellate::{MaterialGroup, RenderMesh};

fn mesh(tris: &[[[f64; 3]; 3]], edges: &[[[f64; 3]; 2]]) -> RenderMesh {
    let positions: Vec<f32> = tris.iter().flatten().flatten().map(|&v| v as f32).collect();
    let indices: Vec<u32> = (0..tris.len() as u32 * 3).collect();
    let count = indices.len() as u32;
    RenderMesh {
        positions,
        indices,
        groups: vec![MaterialGroup {
            material: None,
            back: false,
            start: 0,
            count,
        }],
        edge_positions: edges
            .iter()
            .flatten()
            .flatten()
            .map(|&v| v as f32)
            .collect(),
        ..Default::default()
    }
}

fn item(m: &RenderMesh) -> [Item<'_>; 1] {
    [Item {
        mesh: m,
        pose: Transform::IDENTITY,
        sid: 1,
    }]
}

fn cam(eye: [f64; 3], up: [f64; 3], projection: Projection) -> Camera {
    Camera {
        eye: Point3::new(eye[0], eye[1], eye[2]),
        target: Point3::new(0.0, 0.0, 0.0),
        up: Vec3::new(up[0], up[1], up[2]),
        projection,
    }
}

// HLR-2
#[test]
fn perspective_edges_running_past_the_eye_reach_the_window_border() {
    let mut doc = kernel::Document::new();
    let (_, bar) = box_mesh(&mut doc, -0.1, -30.0, -0.5, 0.1, 30.0, -0.4);
    let cam = perspective([0.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 1.0]);
    let window = hlr::lens_window(
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(0.0, 3.0, 0.0),
        60.0,
        1.0,
    );
    let d = hlr::line_drawing_in_window(&item(&bar), &cam, &Options::default(), window).unwrap();
    let lowest = d
        .segs
        .iter()
        .flat_map(|s| [s.a[1], s.b[1]])
        .fold(f64::INFINITY, f64::min);
    assert!(
        lowest <= window.0[1] + 0.01,
        "the bar's long edges must run down to the window border {}, lowest point drawn is {lowest}",
        window.0[1]
    );
}

// HLR-9
#[test]
fn section_cut_on_a_valley_edge_is_drawn_once() {
    let (a, b) = ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
    let m = mesh(&[[a, b, [0.5, 1.0, 1.0]], [b, a, [0.5, -1.0, 1.0]]], &[]);
    let opts = Options {
        section: Some(Section {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vec3::new(0.0, 0.0, 1.0),
        }),
        ..Default::default()
    };
    let cam = cam([0.0, 0.0, 10.0], [0.0, 1.0, 0.0], Projection::Parallel);
    let d = hlr::line_drawing(&item(&m), &cam, &opts).unwrap();
    let cuts = d.segs.iter().filter(|s| s.kind == Kind::Section).count();
    assert_eq!(cuts, 1, "one shared edge lies on the cut: {:?}", d.segs);
}

// HLR-11
#[test]
fn a_huge_up_vector_does_not_return_an_empty_drawing() {
    let m = mesh(&[], &[[[0.0, 0.0, 0.0], [1.0, 0.0, 1.0]]]);
    let cam = cam([0.0, -10.0, 0.0], [0.0, 0.0, 1e308], Projection::Parallel);
    let r = hlr::line_drawing(&item(&m), &cam, &Options::default());
    assert!(
        !matches!(&r, Ok(d) if d.segs.is_empty()),
        "expected the line or an error, got an empty drawing with no error"
    );
}

// HLR-12
#[test]
fn triangles_wholly_off_the_page_do_not_spend_the_pair_budget() {
    let edges: Vec<_> = (0..200)
        .map(|i| {
            let z = -0.5 + f64::from(i) * 0.005;
            [[-0.5, 0.0, z], [1.5, 0.0, z]]
        })
        .collect();
    let off_page: Vec<_> = (0..2000)
        .map(|i| {
            let z = -0.5 + f64::from(i) * 0.0005;
            [[5.0, -1.0, z], [6.0, -1.0, z], [5.0, -1.0, z + 0.01]]
        })
        .collect();
    let cam = cam([0.0, -10.0, 0.0], [0.0, 0.0, 1.0], Projection::Perspective);
    let opts = Options {
        budget: 10_000,
        ..Default::default()
    };
    let window = ([-1.0, -1.0], [1.0, 1.0]);
    let segs = |tris: &[[[f64; 3]; 3]]| {
        let m = mesh(tris, &edges);
        hlr::line_drawing_in_window(&item(&m), &cam, &opts, window).map(|d| d.segs.len())
    };
    let alone = segs(&[]).expect("the lines alone are within budget");
    match segs(&off_page) {
        Ok(n) => assert_eq!(n, alone),
        Err(e) => panic!("geometry that is not on the page caused a refusal: {e:?}"),
    }
}
