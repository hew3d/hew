// Test-only, and outside the determinism-critical kernel scope (kernel /
// inference / tessellate / mesh-heal): transcendentals here build the
// inputs and expectations of a native test, never a document a user keeps.
// Suppress the workspace clippy.toml ban for this integration-test crate.
#![allow(clippy::disallowed_methods)]

//! Property test (docs/design/printing.md §7b): random boxes and cylinders in
//! random poses under random parallel and perspective views — every piece
//! `line_drawing` calls VISIBLE must not be behind any triangle by more than
//! the depth tolerance at its sample points, and every piece it calls HIDDEN
//! must be behind some triangle. The oracle is a brute-force 3D ray test
//! against EVERY triangle (no grid, no interval clipping, no per-plane
//! affine metric) — an independent check of the engine's acceleration and
//! interval machinery.

mod common;

use common::*;
use hlr::{Item, Kind, Options};
use kernel::{Point3, Transform, Vec3};
use proptest::prelude::*;

/// World-space triangles of an item.
fn triangles(mesh: &tessellate::RenderMesh, pose: &Transform) -> Vec<[Point3; 3]> {
    let pos = |i: usize| {
        pose.apply_point(Point3::new(
            mesh.positions[i * 3] as f64,
            mesh.positions[i * 3 + 1] as f64,
            mesh.positions[i * 3 + 2] as f64,
        ))
    };
    mesh.indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| [pos(t[0] as usize), pos(t[1] as usize), pos(t[2] as usize)])
        .collect()
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}

/// Depth along the view ray through the sample of the nearest triangle
/// strictly in front (by more than `tol`) of the sample — None if nothing
/// occludes it. `origin`/`dir` describe the ray for the sample.
fn nearest_occluder_depth(
    origin: Point3,
    dir: Vec3,
    sample_depth: f64,
    tris: &[[Point3; 3]],
    tol: f64,
) -> Option<f64> {
    let mut best: Option<f64> = None;
    for t in tris {
        // Möller–Trumbore.
        let e1 = t[1] - t[0];
        let e2 = t[2] - t[0];
        let p = cross(dir, e2);
        let det = e1.dot(p);
        if det.abs() < 1e-14 {
            continue;
        }
        let inv = 1.0 / det;
        let s = origin - t[0];
        let u = s.dot(p) * inv;
        if !(-1e-9..=1.0 + 1e-9).contains(&u) {
            continue;
        }
        let q = cross(s, e1);
        let v = dir.dot(q) * inv;
        if v < -1e-9 || u + v > 1.0 + 1e-9 {
            continue;
        }
        let d = e2.dot(q) * inv;
        if d < sample_depth - tol {
            best = Some(best.map_or(d, |b: f64| b.min(d)));
        }
    }
    best
}

/// Whether `p` lies within `band` of some triangle edge segment.
fn on_some_edge(p: Point3, tris: &[[Point3; 3]], band: f64) -> bool {
    tris.iter().any(|t| {
        (0..3).any(|k| {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let ab = b - a;
            let l2 = ab.dot(ab);
            if l2 < 1e-18 {
                return false;
            }
            let u = ((p - a).dot(ab) / l2).clamp(0.0, 1.0);
            (p - (a + ab * u)).length() <= band
        })
    })
}

/// The grazing case of the visible check. A visible edge can lie a hair
/// inside a face it touches (a box corner within the tolerance of a
/// cylinder facet), and when the view grazes that face the hair becomes a
/// long run along the ray, so the first hit lands far from any edge even
/// though nothing really covers the edge. True when the ray meets a triangle
/// edge (the source edge, hit exactly) and every surface it crosses before
/// that edge passes within `band` of the edge point, measured across the
/// surface's plane rather than along the ray.
fn grazes_only(origin: Point3, dir: Vec3, tris: &[[Point3; 3]], diag: f64, band: f64) -> bool {
    let mut hits: Vec<(f64, usize)> = tris
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            nearest_occluder_depth(origin, dir, f64::INFINITY, std::slice::from_ref(t), 0.0)
                .map(|d| (d, i))
        })
        .collect();
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    let Some(&(edge_depth, _)) = hits
        .iter()
        .find(|(d, _)| on_some_edge(origin + dir * *d, tris, diag * 1e-6))
    else {
        return false;
    };
    let edge_pt = origin + dir * edge_depth;
    hits.iter()
        .take_while(|(d, _)| *d < edge_depth)
        .all(|&(_, i)| {
            let t = tris[i];
            let n = cross(t[1] - t[0], t[2] - t[0]);
            let len = n.length();
            len > 0.0 && ((edge_pt - t[0]).dot(n) / len).abs() <= band
        })
}

fn box_strategy() -> impl Strategy<Value = (f64, f64, f64, f64, f64, f64)> {
    (
        0.2f64..2.0,
        0.2f64..2.0,
        0.2f64..2.0,
        -2.0f64..2.0,
        -2.0f64..2.0,
        -1.0f64..1.0,
    )
}

/// A box as (width, depth, height, x, y, z): its size, then its low corner.
type BoxSpec = (f64, f64, f64, f64, f64, f64);

/// Runs the oracle over one scene: `boxes`, an optional 24-sided cylinder
/// (radius, height, center x, center y) standing on z = 0, viewed from
/// azimuth/elevation `eye_dir` toward (0.5, 0.5, 0.5).
fn check_scene(
    boxes: &[BoxSpec],
    cyl: Option<(f64, f64, f64, f64)>,
    eye_dir: (f64, f64),
    perspective: bool,
) -> Result<(), TestCaseError> {
    let mut doc = kernel::Document::new();
    let mut meshes = Vec::new();
    for (i, (w, d, h, x, y, z)) in boxes.iter().enumerate() {
        let (_, m) = box_mesh(&mut doc, *x, *y, *z, x + w, y + d, z + h);
        meshes.push((m, i as u64 + 1));
    }
    if let Some((r, h, cx, cy)) = cyl {
        let (_, m) = cylinder_mesh(&mut doc, cx, cy, 0.0, r, h, 24);
        meshes.push((m, 100));
    }
    let items: Vec<Item> = meshes
        .iter()
        .map(|(m, sid)| Item {
            mesh: m,
            pose: Transform::IDENTITY,
            sid: *sid,
        })
        .collect();
    let (az, el) = eye_dir;
    let dir_to_eye = Vec3::new(az.cos() * el.cos(), az.sin() * el.cos(), el.sin());
    let target = Point3::new(0.5, 0.5, 0.5);
    let eye = target + dir_to_eye * 12.0;
    let cam = hlr::Camera {
        eye,
        target,
        up: Vec3::new(0.0, 0.0, 1.0),
        projection: if perspective {
            hlr::Projection::Perspective
        } else {
            hlr::Projection::Parallel
        },
    };
    let d = hlr::line_drawing(
        &items,
        &cam,
        &Options {
            include_hidden: true,
            ..Options::default()
        },
    )
    .unwrap();

    // Frame for un-projecting samples: rebuild the same basis hlr uses.
    let view_dir = (target - eye).normalized().unwrap();
    let mut right = cross(view_dir, Vec3::new(0.0, 0.0, 1.0));
    if right.length() < 1e-9 {
        right = cross(view_dir, Vec3::new(1.0, 0.0, 0.0));
    }
    let right = right.normalized().unwrap();
    let upv = cross(right, view_dir);
    let all_tris: Vec<[Point3; 3]> = meshes
        .iter()
        .flat_map(|(m, _)| triangles(m, &Transform::IDENTITY))
        .collect();
    // Scene diagonal in the view plane, as hlr computes its tolerance
    // (approximate: use the drawing's own bounds).
    let (mn, mx) = d.bounds.unwrap_or(([0.0, 0.0], [0.0, 0.0]));
    let diag = ((mx[0] - mn[0]).powi(2) + (mx[1] - mn[1]).powi(2))
        .sqrt()
        .max(1e-9);
    // Independent of the engine's own constants on purpose (an oracle
    // that borrows the tolerance it is checking would pass a broken
    // engine): a band of 1e-3 of the diagonal, and pieces shorter than
    // 1e-3 of it are not sampled.
    let min_piece = diag * 1e-3;

    // The output is 2D, so a sample's 3D position is recovered through
    // its view ray: a VISIBLE piece is a real edge that nothing covers,
    // so the FIRST surface the ray meets must be that edge — the first
    // hit point lies within `band` of some triangle edge (or, where the
    // view grazes a face the edge lies against, that face passes within
    // a hair of the edge across its plane). A HIDDEN piece
    // has a surface in front of it AND its own edge behind that surface
    // — the ray meets a triangle edge deeper than the first hit.
    let band = diag * 1e-3;
    let mut checked = 0usize;
    for s in &d.segs {
        let len = ((s.b[0] - s.a[0]).powi(2) + (s.b[1] - s.a[1]).powi(2)).sqrt();
        if len < 4.0 * min_piece {
            continue;
        }
        for f in [0.25, 0.5, 0.75] {
            let x = s.a[0] + (s.b[0] - s.a[0]) * f;
            let y = s.a[1] + (s.b[1] - s.a[1]) * f;
            // Ray through the view-plane sample.
            let plane_pt = target + right * x + upv * y;
            let (origin, ray_dir) = if perspective {
                (eye, (plane_pt - eye).normalized().unwrap())
            } else {
                (plane_pt - view_dir * 100.0, view_dir)
            };
            // First hit along the ray.
            let first = nearest_occluder_depth(origin, ray_dir, f64::INFINITY, &all_tris, 0.0);
            match s.kind {
                Kind::Hidden => {
                    // Something must be in front: at least one hit exists,
                    // and the hidden edge itself must lie behind that first
                    // surface — some triangle is hit deeper than the first
                    // hit, at a point on a triangle edge (every candidate
                    // line is a mesh edge, so the ray meets its source edge
                    // exactly there).
                    prop_assert!(
                        first.is_some(),
                        "hidden piece with nothing along its ray: {s:?}"
                    );
                    let f1 = first.unwrap();
                    // How much deeper counts as "behind". Not `band`: an
                    // edge can sit any small distance behind an occluder
                    // that runs parallel to it (two boxes whose faces are
                    // offset by a fraction of a millimeter), and that edge is
                    // genuinely hidden. 1e-7 of the diagonal is far above
                    // the f64 noise between adjacent triangles' hits at a
                    // shared point and two decades below the engine's own
                    // depth tolerance, so it neither borrows that constant
                    // nor rejects an edge the engine rightly hides.
                    let behind = diag * 1e-7;
                    let second = all_tris.iter().any(|t| {
                        nearest_occluder_depth(
                            origin,
                            ray_dir,
                            f64::INFINITY,
                            std::slice::from_ref(t),
                            0.0,
                        )
                        .is_some_and(|dd| {
                            dd > f1 + behind && on_some_edge(origin + ray_dir * dd, &all_tris, band)
                        })
                    });
                    prop_assert!(
                        second,
                        "hidden piece whose ray meets no edge behind the front surface: {s:?}"
                    );
                }
                _ => {
                    // Visible: the first hit must be the piece's own
                    // surface — the first hit point must lie within `band`
                    // of some triangle edge.
                    prop_assert!(first.is_some(), "visible piece off every surface: {s:?}");
                    let f1 = first.unwrap();
                    // The grazing allowance is far tighter than `band`:
                    // it measures how far a face in front lies from the
                    // edge across the face's plane, the very offset an
                    // engine's on-plane tolerance forgives, so it must
                    // sit near that tolerance (twice the engine's 1e-5
                    // of the diagonal, written out rather than borrowed)
                    // for a loosened one to fail here.
                    let graze = diag * 2e-5;
                    let on_edge = on_some_edge(origin + ray_dir * f1, &all_tris, band)
                        || grazes_only(origin, ray_dir, &all_tris, diag, graze);
                    prop_assert!(
                        on_edge,
                        "visible piece sample is not on a surface edge (occluded?): kind {:?} sample ({x}, {y}) hit depth {f1}",
                        s.kind
                    );
                }
            }
            checked += 1;
        }
    }
    prop_assert!(checked > 0);
    Ok(())
}

/// Cases per property: PROPTEST_CASES when it is set, else 48.
fn proptest_cases() -> u32 {
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(48)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: proptest_cases(), .. ProptestConfig::default() })]

    #[test]
    fn visible_pieces_are_unoccluded_and_hidden_pieces_are_occluded(
        boxes in prop::collection::vec(box_strategy(), 1..4),
        cyl in prop::option::of((0.2f64..0.8, 0.3f64..1.5, -1.5f64..1.5, -1.5f64..1.5)),
        eye_dir in (0.0f64..std::f64::consts::TAU, 0.15f64..1.4),
        perspective in any::<bool>(),
    ) {
        check_scene(&boxes, cyl, eye_dir, perspective)?;
    }
}

/// A box's top edges a millimeter under another box's top face, seen at a
/// grazing angle, are hidden: the ray toward one meets the top face several
/// millimeters before the edge, along the ray. The grazing allowance of the
/// visible check must not forgive that millimeter, or an engine that draws
/// such an edge visible (a loose on-plane tolerance) would pass.
#[test]
fn grazing_edge_a_millimeter_under_a_face_is_checked_hidden() {
    let outer = (1.0, 1.0, 1.0, 0.0, 0.0, 0.0);
    let inner = (0.4, 0.4, 0.499, 0.3, 0.3, 0.5);
    for perspective in [false, true] {
        check_scene(
            &[outer, inner],
            None,
            (-std::f64::consts::FRAC_PI_2, 0.15),
            perspective,
        )
        .unwrap();
    }
}

/// A cylinder's bottom rim edge on the silhouette, beside a wall facet seen
/// almost edge-on, stays visible. The rim edge's far end lies a hair outside
/// that facet's projected footprint, within the footprint slack; the facet's
/// plane is so steep in the view that extrapolating it to that point put it
/// well in front of the rim, and a short visible piece was drawn hidden.
#[test]
fn rim_edge_beside_an_edge_on_wall_facet_is_not_hidden() {
    let boxes = [(0.2, 0.2, 0.2, 0.0, 0.0, 0.0)];
    let cyl = Some((0.2, 0.3, 0.0, 0.0));
    let eye_dir: (f64, f64) = (6.152185789074156, 0.15);
    // Pin the reported piece itself: no Hidden piece of the cylinder lies
    // on the sliver of the bottom rim that was wrongly hidden.
    let mut doc = kernel::Document::new();
    let (_, bm) = box_mesh(&mut doc, 0.0, 0.0, 0.0, 0.2, 0.2, 0.2);
    let (_, cm) = cylinder_mesh(&mut doc, 0.0, 0.0, 0.0, 0.2, 0.3, 24);
    let items = [
        Item {
            mesh: &bm,
            pose: Transform::IDENTITY,
            sid: 1,
        },
        Item {
            mesh: &cm,
            pose: Transform::IDENTITY,
            sid: 100,
        },
    ];
    let (az, el) = eye_dir;
    let target = Point3::new(0.5, 0.5, 0.5);
    let eye = target + Vec3::new(az.cos() * el.cos(), az.sin() * el.cos(), el.sin()) * 12.0;
    let cam = hlr::Camera {
        eye,
        target,
        up: Vec3::new(0.0, 0.0, 1.0),
        projection: hlr::Projection::Parallel,
    };
    let d = hlr::line_drawing(
        &items,
        &cam,
        &Options {
            include_hidden: true,
            ..Options::default()
        },
    )
    .unwrap();
    let (a, b) = ([-0.759320, -0.426169], [-0.759315, -0.433971]);
    let near = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).abs() < 1e-4 && (p[1] - q[1]).abs() < 1e-4;
    for s in &d.segs {
        let same = (near(s.a, a) && near(s.b, b)) || (near(s.a, b) && near(s.b, a));
        assert!(
            !(s.kind == Kind::Hidden && s.sid == 100 && same),
            "rim sliver drawn hidden: {s:?}"
        );
    }
    // The oracle then judges the whole drawing.
    check_scene(&boxes, cyl, eye_dir, false).unwrap();
}

/// Three scenes the property found, each with a piece drawn Hidden that
/// nothing covers. Pinned because a random run meets such a scene rarely.
#[test]
fn pieces_nothing_covers_are_not_drawn_hidden() {
    check_scene(
        &[(
            0.2,
            1.4994174979654014,
            0.2,
            1.8125917307721966,
            -0.12407914615769063,
            -0.22569796549772048,
        )],
        Some((
            0.5175830304169404,
            0.4878435079201882,
            1.1536081845313835,
            1.2642735598717347,
        )),
        (4.194512510947628, 0.15),
        false,
    )
    .unwrap();
    check_scene(
        &[(0.2, 0.2, 0.2, 0.0, 0.0, 0.0)],
        Some((0.2, 0.3, 0.0, 1.2997815385761966)),
        (5.62851717679948, 0.15),
        false,
    )
    .unwrap();
    check_scene(
        &[(0.2, 0.2, 0.2, 0.0, 0.7860947583168454, 0.0)],
        Some((
            0.22951696065075236,
            1.1476199771100672,
            -0.6624156576715309,
            -0.14112493776493332,
        )),
        (2.635337911372578, 0.6159965682157985),
        true,
    )
    .unwrap();
}
