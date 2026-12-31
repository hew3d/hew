// Test-only: the inputs are built with transcendentals, never a document a
// user keeps.
#![allow(clippy::disallowed_methods)]

//! The sketch-plane normal flip.
//!
//! A drawing the importer fits a plane to (a welded curve's edges) takes
//! its normal's sign from the order and direction of the edges
//! (`fit_plane` in `convert.rs`). The same circle, written in another
//! order or another direction, comes back as the same segments on the
//! negated plane. These tests state the intended result:
//! the plane's normal follows one sign rule, the first of z, x, y
//! whose magnitude is above 0.001 is positive, and the distance is
//! negated with it, so the order of the edges does not matter.

use kernel::{Document, Point3};
use skp_import::skpwright::{Curve, Mesh, MeshEdge, Model, Release, StreamDocument};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("tests/fixtures")
        .join(name),
    )
    .unwrap()
}

/// How the circle's edges are listed.
#[derive(Clone, Copy, Debug)]
enum Order {
    /// Around the circle one way, from the first vertex.
    Forward,
    /// Around the other way, each edge turned over.
    Backward,
    /// Forward from a vertex other than the first.
    ForwardFrom(usize),
    /// Backward from a vertex other than the first.
    BackwardFrom(usize),
    /// The edges in a fixed scramble, as a file's own list can have them,
    /// every other edge turned over.
    Scrambled,
}

const ALL: [Order; 5] = [
    Order::Forward,
    Order::Backward,
    Order::ForwardFrom(7),
    Order::BackwardFrom(11),
    Order::Scrambled,
];

/// A file whose root list is one welded circle of 32 edges: `center`,
/// `radius` in metres, in the plane through `center` spanned by the unit
/// vectors `u` and `v`.
fn circle_file(center: [f64; 3], radius: f64, u: [f64; 3], v: [f64; 3], order: Order) -> Vec<u8> {
    const N: usize = 32;
    let mut m = Model::parse(&fixture("box.skp")).unwrap();
    let run = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    let vertices: Vec<[f64; 3]> = (0..N)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / N as f64;
            std::array::from_fn(|k| center[k] + radius * (a.cos() * u[k] + a.sin() * v[k]))
        })
        .collect();
    let n = N as u32;
    let edge = |a: u32, b: u32| MeshEdge {
        v0: a,
        v1: b,
        curve: Some(0),
        ..Default::default()
    };
    let rot = |k: usize| move |i: u32| (i + k as u32) % n;
    let edges: Vec<MeshEdge> = match order {
        Order::Forward => (0..n).map(|i| edge(i, (i + 1) % n)).collect(),
        Order::Backward => (0..n).rev().map(|i| edge((i + 1) % n, i)).collect(),
        Order::ForwardFrom(k) => (0..n).map(|i| edge(rot(k)(i), rot(k)(i + 1))).collect(),
        Order::BackwardFrom(k) => (0..n)
            .rev()
            .map(|i| edge(rot(k)(i + 1), rot(k)(i)))
            .collect(),
        Order::Scrambled => (0..n)
            .map(|j| (j * 11) % n)
            .enumerate()
            .map(|(j, i)| {
                if j % 2 == 0 {
                    edge(i, (i + 1) % n)
                } else {
                    edge((i + 1) % n, i)
                }
            })
            .collect(),
    };
    m.geometry[run].mesh = Mesh {
        vertices,
        edges,
        ..Default::default()
    };
    m.geometry[run].curves = vec![Curve {
        pid: 1,
        members: n,
        arc: None,
    }];
    StreamDocument::from_model(&m, Release::R2017)
        .unwrap()
        .write()
}

/// The drawing a file opens as: its one sketch's plane normal, and how far
/// its first segment's ends sit off that plane (zero when the distance
/// goes with the normal).
fn opened_plane(bytes: &[u8]) -> ([f64; 3], f64) {
    let out = skp_import::import(bytes).unwrap();
    let mut doc = Document::new();
    doc.ingest(out.scene, out.textures_missing).unwrap();
    let ids = doc.sketch_ids();
    assert_eq!(ids.len(), 1, "one drawing");
    let sk = doc.sketch(ids[0]).unwrap();
    let plane = sk.plane();
    let n = plane.normal();
    let (_, e) = sk.edges().iter().next().unwrap();
    let off = [e.from, e.to]
        .into_iter()
        .map(|v| {
            let p = sk.vertices()[v].position;
            plane.signed_distance(Point3::new(p.x, p.y, p.z)).abs()
        })
        .fold(0.0, f64::max);
    ([n.x, n.y, n.z], off)
}

/// The sign rule applied to a unit normal.
fn ruled(n: [f64; 3]) -> [f64; 3] {
    for k in [2, 0, 1] {
        if n[k].abs() > 0.001 {
            return if n[k] > 0.0 { n } else { n.map(|c| -c) };
        }
    }
    n
}

fn unit(v: [f64; 3]) -> [f64; 3] {
    let l = v.iter().map(|c| c * c).sum::<f64>().sqrt();
    v.map(|c| c / l)
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Every listing of one circle opens on the plane the sign rule names.
fn check(name: &str, center: [f64; 3], radius: f64, u: [f64; 3], v: [f64; 3]) {
    let want = ruled(unit(cross(u, v)));
    let mut failures = Vec::new();
    for order in ALL {
        let (n, off) = opened_plane(&circle_file(center, radius, u, v, order));
        let close = n.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6);
        if !close || off > 1e-6 {
            failures.push(format!(
                "{order:?}: normal {n:?} (want {want:?}), off plane {off}"
            ));
        }
    }
    assert!(failures.is_empty(), "{name}:\n  {}", failures.join("\n  "));
}

/// The corpus file `Ansluta_wall_mount.skp`: a circle 87 mm across in the
/// plane x = 0, which a save and reopen turned from -x to +x.
#[test]
fn a_circle_in_the_plane_x_zero_opens_facing_plus_x_in_any_edge_order() {
    check(
        "x = 0, 87 mm",
        [0.0, 0.0, 0.0],
        0.0435,
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
    );
}

/// The same circle drawn the other way round has the opposite handedness
/// of u and v, which is what a reversed edge list is.
#[test]
fn the_same_circle_with_its_axes_swapped_opens_on_the_same_plane() {
    check(
        "x = 0, 87 mm, axes swapped",
        [0.0, 0.0, 0.0],
        0.0435,
        [0.0, 0.0, 1.0],
        [0.0, 1.0, 0.0],
    );
}

/// A circle 5 mm across: the fit's noise floor is nearest here.
#[test]
fn a_circle_five_millimeters_across_opens_on_one_plane_in_any_edge_order() {
    check(
        "x = 0, 5 mm",
        [0.0, 0.0, 0.0],
        0.0025,
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
    );
    check(
        "y = 0, 5 mm, off the origin",
        [0.01, 0.0, 0.02],
        0.0025,
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
    );
    check(
        "z = 0, 5 mm",
        [0.0, 0.0, 0.0],
        0.0025,
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
    );
}

/// A tilted plane takes the first of z, x, y that is clearly nonzero.
#[test]
fn a_circle_on_a_slanted_plane_opens_on_one_plane_in_any_edge_order() {
    // Normal (0.6, 0, 0.8) up to sign: z decides.
    check(
        "slanted, z decides",
        [0.01, 0.02, 0.03],
        0.0025,
        [0.0, 1.0, 0.0],
        [0.8, 0.0, -0.6],
    );
    // Normal (0.6, -0.8, 0) up to sign: z is zero, x decides.
    check(
        "vertical slant, x decides",
        [0.01, 0.02, 0.03],
        0.0435,
        [0.0, 0.0, 1.0],
        [0.8, 0.6, 0.0],
    );
}
