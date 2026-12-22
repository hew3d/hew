//! Executable specs: snap occlusion under a parallel projection
//! (`ApertureMode::Cylinder`) follows each candidate's own sight line,
//! which runs parallel to the pick ray, not the slanted line from the
//! ray's origin to the candidate (DEVELOPMENT.md rule 3).
//!
//! A parallel pick ray starts on the camera plane under the cursor. A
//! candidate admitted by the cylinder sits up to the aperture radius off
//! that ray; what hides it is whatever lies on the line through it along
//! the ray direction.

use inference::{ApertureMode, InferenceScene, PickRay, Snap, SnapKind, SnapQuery, SnapWeights};
use kernel::{Object, ObjectId, Point3, Transform, Vec3};
use slotmap::SlotMap;

fn boxobj(x0: f64, x1: f64, y0: f64, y1: f64, z0: f64, z1: f64) -> Object {
    let p = [
        Point3::new(x0, y0, z0),
        Point3::new(x1, y0, z0),
        Point3::new(x1, y1, z0),
        Point3::new(x0, y1, z0),
        Point3::new(x0, y0, z1),
        Point3::new(x1, y0, z1),
        Point3::new(x1, y1, z1),
        Point3::new(x0, y1, z1),
    ];
    let f = vec![
        vec![0, 3, 2, 1],
        vec![4, 5, 6, 7],
        vec![0, 1, 5, 4],
        vec![1, 2, 6, 5],
        vec![2, 3, 7, 6],
        vec![3, 0, 4, 7],
    ];
    Object::from_polygons(&p, &f).expect("box")
}

fn scene(objs: &[&Object]) -> InferenceScene {
    let mut ids: SlotMap<ObjectId, ()> = SlotMap::with_key();
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    for o in objs {
        s.add_object(ids.insert(()), o, &Transform::IDENTITY);
    }
    s
}

/// Parallel top view: the ray starts on the camera plane z = `eye` under
/// the cursor at (x, 0) and points straight down.
fn top(x: f64, eye: f64, radius: f64) -> SnapQuery {
    SnapQuery {
        ray: PickRay {
            origin: Point3::new(x, 0.0, eye),
            direction: Vec3::new(0.0, 0.0, -1.0),
        },
        anchor: None,
        lock: None,
        aperture: radius,
        aperture_mode: ApertureMode::Cylinder,
        constraint_plane: None,
        weights: SnapWeights::default(),
        soft_axis_aperture_scale: None,
        off_plane_points: false,
        see_through_points: false,
    }
}

/// Resolves through both the indexed path and the linear reference, and
/// requires them to agree.
fn resolve(s: &InferenceScene, q: &SnapQuery) -> Option<Snap> {
    let r = s.resolve(q);
    let l = s.resolve_linear(q);
    assert_eq!(
        r.as_ref().map(|s| (s.kind, s.position)),
        l.as_ref().map(|s| (s.kind, s.position)),
        "indexed and linear resolve disagree"
    );
    r
}

/// A box corner under a roof slab: its vertical sight line hits the roof,
/// so it must not snap even when the cursor sits just beside the roof
/// (where the slanted origin-to-corner line misses the roof).
#[test]
fn parallel_view_corner_under_a_roof_does_not_snap() {
    let roof = boxobj(-5.0, 0.0, -5.0, 7.0, 3.0, 3.1);
    let under = boxobj(-1.0, -0.02, -1.0, 0.0, 0.0, 0.5);
    let corner = Point3::new(-0.02, 0.0, 0.5);
    let s = scene(&[&roof, &under]);
    // Control: the cursor right over the corner does not reach it.
    let over = resolve(&s, &top(-0.02, 20.0, 0.2));
    assert!(
        !over.is_some_and(|r| r.position.approx_eq(corner, 1e-9)),
        "control: the corner is hidden when aimed at directly"
    );
    let r = resolve(&s, &top(0.15, 20.0, 0.2));
    assert!(
        !r.as_ref()
            .is_some_and(|r| r.position.approx_eq(corner, 1e-9)),
        "snapped to a corner hidden under the roof: {:?}",
        r.map(|r| (r.kind, r.position))
    );
}

/// A visible box corner beside a high roof slab: its vertical sight line
/// is clear, so it snaps even with the cursor over the roof (where the
/// slanted origin-to-corner line crosses the roof).
#[test]
fn parallel_view_visible_corner_beside_a_roof_snaps() {
    let roof = boxobj(-5.0, 0.0, -5.0, 7.0, 18.0, 18.1);
    let low = boxobj(0.02, 1.0, -1.0, 0.0, 0.0, 0.5);
    let corner = Point3::new(0.02, 0.0, 0.5);
    let q = top(-0.1, 20.0, 0.2);
    // Controls: without the roof, and with the cursor dead over the corner.
    let alone = resolve(&scene(&[&low]), &q);
    assert!(
        alone.is_some_and(|r| r.kind == SnapKind::Endpoint && r.position.approx_eq(corner, 1e-9)),
        "control: the corner snaps without the roof"
    );
    let s = scene(&[&roof, &low]);
    let direct = resolve(&s, &top(0.021, 20.0, 0.2));
    assert!(
        direct.is_some_and(|r| r.kind == SnapKind::Endpoint && r.position.approx_eq(corner, 1e-9)),
        "control: the corner snaps with the cursor over it"
    );
    let r = resolve(&s, &q);
    assert!(
        r.as_ref()
            .is_some_and(|r| r.kind == SnapKind::Endpoint && r.position.approx_eq(corner, 1e-9)),
        "visible corner refused: {:?}",
        r.map(|r| (r.kind, r.position))
    );
}

/// App-scale numbers: 1 px = 6.25 mm, an 8 px radius is 0.05 m, the eye
/// plane 8 m up, a 0.75 m table top over a block on the floor. No cursor
/// position beside the table reaches the block corner under it.
#[test]
fn parallel_view_block_under_a_table_does_not_snap() {
    let table = boxobj(-1.0, 0.0, -1.0, 1.0, 0.70, 0.75);
    let block = boxobj(-0.5, -0.004, -0.5, 0.0, 0.0, 0.1);
    let s = scene(&[&table, &block]);
    for x in [0.005, 0.015, 0.025, 0.035, 0.044] {
        let r = resolve(&s, &top(x, 8.0, 0.05));
        assert!(
            !r.as_ref().is_some_and(|r| r.position.z < 0.5),
            "cursor x={x}: snapped to geometry under the table: {:?}",
            r.map(|r| (r.kind, r.position))
        );
    }
}

// ---------------------------------------------------------------------------
// The same views with every box registered deferred, as the app registers
// world objects: the occluders are then placements walked from each
// candidate's own eye.
// ---------------------------------------------------------------------------

/// Resolves `q` over `objs`, each registered by `add_object_deferred`.
fn resolve_deferred(objs: &[&Object], q: &SnapQuery) -> Option<Snap> {
    let mut ids: SlotMap<ObjectId, ()> = SlotMap::with_key();
    let mut s = InferenceScene::new();
    s.set_axes_enabled(false);
    let mut owned: Vec<ObjectId> = Vec::new();
    for o in objs {
        let id = ids.insert(());
        s.add_object_deferred(id, o);
        owned.push(id);
    }
    s.resolve_from(q, &|id: ObjectId| {
        owned.iter().position(|&i| i == id).map(|k| objs[k])
    })
}

#[test]
fn deferred_parallel_view_corner_under_a_roof_does_not_snap() {
    let roof = boxobj(-5.0, 0.0, -5.0, 7.0, 3.0, 3.1);
    let under = boxobj(-1.0, -0.02, -1.0, 0.0, 0.0, 0.5);
    let corner = Point3::new(-0.02, 0.0, 0.5);
    let objs = [&roof, &under];
    let over = resolve_deferred(&objs, &top(-0.02, 20.0, 0.2));
    assert!(
        !over.is_some_and(|r| r.position.approx_eq(corner, 1e-9)),
        "control: the corner is hidden when aimed at directly"
    );
    let r = resolve_deferred(&objs, &top(0.15, 20.0, 0.2));
    assert!(
        !r.as_ref()
            .is_some_and(|r| r.position.approx_eq(corner, 1e-9)),
        "snapped to a corner hidden under the roof: {:?}",
        r.map(|r| (r.kind, r.position))
    );
}

#[test]
fn deferred_parallel_view_visible_corner_beside_a_roof_snaps() {
    let roof = boxobj(-5.0, 0.0, -5.0, 7.0, 18.0, 18.1);
    let low = boxobj(0.02, 1.0, -1.0, 0.0, 0.0, 0.5);
    let corner = Point3::new(0.02, 0.0, 0.5);
    let q = top(-0.1, 20.0, 0.2);
    let alone = resolve_deferred(&[&low], &q);
    assert!(
        alone.is_some_and(|r| r.kind == SnapKind::Endpoint && r.position.approx_eq(corner, 1e-9)),
        "control: the corner snaps without the roof"
    );
    let objs = [&roof, &low];
    let direct = resolve_deferred(&objs, &top(0.021, 20.0, 0.2));
    assert!(
        direct.is_some_and(|r| r.kind == SnapKind::Endpoint && r.position.approx_eq(corner, 1e-9)),
        "control: the corner snaps with the cursor over it"
    );
    let r = resolve_deferred(&objs, &q);
    assert!(
        r.as_ref()
            .is_some_and(|r| r.kind == SnapKind::Endpoint && r.position.approx_eq(corner, 1e-9)),
        "visible corner refused: {:?}",
        r.map(|r| (r.kind, r.position))
    );
}

#[test]
fn deferred_parallel_view_block_under_a_table_does_not_snap() {
    let table = boxobj(-1.0, 0.0, -1.0, 1.0, 0.70, 0.75);
    let block = boxobj(-0.5, -0.004, -0.5, 0.0, 0.0, 0.1);
    let objs = [&table, &block];
    for x in [0.005, 0.015, 0.025, 0.035, 0.044] {
        let r = resolve_deferred(&objs, &top(x, 8.0, 0.05));
        assert!(
            !r.as_ref().is_some_and(|r| r.position.z < 0.5),
            "cursor x={x}: snapped to geometry under the table: {:?}",
            r.map(|r| (r.kind, r.position))
        );
    }
}
