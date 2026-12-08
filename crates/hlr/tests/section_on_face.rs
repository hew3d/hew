// Test-only, and outside the determinism-critical kernel scope (kernel /
// inference / tessellate / mesh-heal): transcendentals here build the
// inputs and expectations of a native test, never a document a user keeps.
// Suppress the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! A section plane lying on a face (the Section Plane tool places it on the
//! clicked face) keeps that face whole: no cut lines across its interior,
//! no holes, and the same drawing whatever the face's height or tilt.

mod common;

use common::*;
use hlr::{Camera, Item, Kind, LineDrawing, Options, Projection, Section};
use kernel::{Point3, Transform, Vec3};

fn draw(m: &tessellate::RenderMesh, cam: &Camera, section: Option<Section>) -> LineDrawing {
    let items = [Item {
        mesh: m,
        pose: Transform::IDENTITY,
        sid: 1,
    }];
    hlr::line_drawing(
        &items,
        cam,
        &Options {
            section,
            ..Default::default()
        },
    )
    .unwrap()
}

fn len(d: &LineDrawing) -> f64 {
    d.segs
        .iter()
        .map(|s| (s.b[0] - s.a[0]).hypot(s.b[1] - s.a[1]))
        .sum()
}

/// In a view centered on a 2 × 2 face with `up` along one side, the face's
/// outline is the square |x| = 1, |y| = 1.
fn on_outline(s: &hlr::Seg) -> bool {
    let side = |k: usize, v: f64| (s.a[k] - v).abs() < 1e-3 && (s.b[k] - v).abs() < 1e-3;
    side(0, 1.0) || side(0, -1.0) || side(1, 1.0) || side(1, -1.0)
}

#[derive(Debug)]
struct Judge {
    /// Segments that are not on the square's outline.
    interior: usize,
    /// Length of the outline covered by at least one segment (of 8).
    covered: f64,
}

fn judge(d: &LineDrawing) -> Judge {
    let mut covered = 0.0;
    for k in 0..2 {
        for v in [-1.0f64, 1.0] {
            let mut iv: Vec<(f64, f64)> = d
                .segs
                .iter()
                .filter(|s| (s.a[k] - v).abs() < 1e-3 && (s.b[k] - v).abs() < 1e-3)
                .map(|s| (s.a[1 - k].min(s.b[1 - k]), s.a[1 - k].max(s.b[1 - k])))
                .collect();
            iv.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut end = f64::NEG_INFINITY;
            for (lo, hi) in iv {
                covered += (hi - lo.max(end)).max(0.0);
                end = end.max(hi);
            }
        }
    }
    Judge {
        interior: d.segs.iter().filter(|s| !on_outline(s)).count(),
        covered,
    }
}

/// Rotated 2 × 2 × 1 boxes, sectioned on the top face (origin and normal
/// from the kernel's own face), viewed straight at that face: the drawing
/// is the square, as it is with no section.
#[test]
fn a_section_on_a_tilted_face_draws_the_face_unbroken() {
    let mut bad = Vec::new();
    for k in 0..30 {
        let mut doc = kernel::Document::new();
        let (id, _) = box_mesh(&mut doc, 0.3, 0.2, 0.0, 2.3, 2.2, 1.0);
        let r = Transform::rotation(Vec3::new(1.0, 2.0, 0.5), 0.37 + 0.13 * k as f64).unwrap();
        let top = doc
            .object(id)
            .unwrap()
            .faces()
            .iter()
            .find(|(_, f)| f.plane.normal().z > 0.9)
            .map(|(i, _)| i)
            .unwrap();
        doc.transform_object(id, &r).unwrap();
        let obj = doc.object(id).unwrap();
        let face = &obj.faces()[top];
        let n = face.plane.normal();
        let ps: Vec<Point3> = obj.loop_positions(face.outer_loop).collect();
        let mut c = Point3::ORIGIN;
        for p in &ps {
            c = c + (*p - Point3::ORIGIN) * (1.0 / ps.len() as f64);
        }
        let up = ps[1] - ps[0];
        let cam = Camera {
            eye: c + n * 10.0,
            target: c,
            up,
            projection: Projection::Parallel,
        };
        let m = tessellate::tessellate(obj, doc.materials()).unwrap();
        let base = judge(&draw(&m, &cam, None));
        assert!(
            base.interior == 0 && (base.covered - 8.0).abs() < 1e-2,
            "k{k} control {base:?}"
        );
        let d = draw(
            &m,
            &cam,
            Some(Section {
                origin: c,
                normal: n,
            }),
        );
        let j = judge(&d);
        if j.interior > 0 || (j.covered - 8.0).abs() > 1e-2 {
            let inner: Vec<Kind> = d
                .segs
                .iter()
                .filter(|s| !on_outline(s))
                .map(|s| s.kind)
                .collect();
            bad.push(format!("k{k}: {j:?} interior kinds {inner:?}"));
        }
    }
    assert!(
        bad.is_empty(),
        "{}/30 drawn wrong:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// Axis-aligned: a box whose top carries a drawn line, sectioned exactly at
/// its top, draws the same as with no section, whatever the height value.
#[test]
fn a_section_on_a_level_face_keeps_it_at_any_height() {
    let mut diffs = Vec::new();
    for h in [0.1f64, 0.3, 0.5, 0.7, 0.9, 2.4] {
        let mut doc = kernel::Document::new();
        let (id, _) = box_mesh(&mut doc, 0.0, 0.0, 0.0, 1.0, 1.0, h);
        let top = doc
            .object(id)
            .unwrap()
            .faces()
            .iter()
            .find(|(_, f)| f.plane.normal().z > 0.9)
            .map(|(i, _)| i)
            .unwrap();
        doc.apply_object_op(
            id,
            kernel::KernelOp::SplitFace {
                face: top,
                path: vec![Point3::new(0.5, 0.0, h), Point3::new(0.5, 1.0, h)],
                curves: Vec::new(),
                restore: Default::default(),
            },
        )
        .unwrap();
        let m = tessellate::tessellate(doc.object(id).unwrap(), doc.materials()).unwrap();
        let cam = Camera {
            eye: Point3::new(0.5, 0.5, 10.0),
            target: Point3::new(0.5, 0.5, h),
            up: Vec3::new(0.0, 1.0, 0.0),
            projection: Projection::Parallel,
        };
        let plain = draw(&m, &cam, None);
        let cut = draw(
            &m,
            &cam,
            Some(Section {
                origin: Point3::new(0.5, 0.5, h),
                normal: Vec3::new(0.0, 0.0, 1.0),
            }),
        );
        // The face stays: the drawn line across it and the square outline
        // are drawn as with no section, and no cut runs across the face.
        let interior_cut = cut
            .segs
            .iter()
            .filter(|s| {
                s.kind == Kind::Section
                    && !(0..2).any(|k| {
                        [0.0, 1.0].iter().any(|&v| {
                            (s.a[k] - (v - 0.5)).abs() < 1e-3 && (s.b[k] - (v - 0.5)).abs() < 1e-3
                        })
                    })
            })
            .count();
        let (lp, lc) = (len(&plain), len(&cut) - total_len(&cut, Kind::Section));
        if (lp - lc).abs() > 1e-3 || interior_cut > 0 {
            diffs.push(format!(
                "h {h}: no section {lp:.4}, section on top (non-section) {lc:.4}, \
                 section segs {}, interior cuts {interior_cut}",
                count(&cut, Kind::Section)
            ));
        }
    }
    assert!(diffs.is_empty(), "{}", diffs.join("\n"));
}
