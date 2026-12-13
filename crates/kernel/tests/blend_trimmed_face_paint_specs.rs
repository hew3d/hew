//! Executable specs for edits made to a face after a blend has trimmed it,
//! kept when the blend is removed or resized.
//!
//! A single base edge's blend beside a true curved wall grows an ear on the
//! wall's end facet, and the facet leaves the circle's claim. It is still
//! the same face to the user: paint put on it, or a pocket pushed into it,
//! stays when the blend goes or changes size, and the claim comes back when
//! the blend goes.
//!
//! The fixture is a 60 mm plate 4 mm thick with a half-round boss 5 mm tall
//! on it, its straight wall toward -y and its curved wall 12 facets.
//!
//! Lengths are meters unless named in millimeters.

use crate::common;

use common::curves::*;
use kernel::{
    BlendId, BlendProfile, BlendSpec, BooleanOp, CornerStyle, Document, FaceId, MaterialId, Object,
    ObjectId, Plane, Point3, Vec3,
};

const MM: f64 = 1e-3;

fn mm(x: f64, y: f64, z: f64) -> Point3 {
    p3(x * MM, y * MM, z * MM)
}

fn half_round_boss() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let up = Vec3::new(0.0, 0.0, 1.0);
    let s = doc.add_sketch(Plane::from_point_normal(mm(0.0, 0.0, 0.0), up).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let c = [(-30.0, -30.0), (30.0, -30.0), (30.0, 30.0), (-30.0, 30.0)];
        for i in 0..4 {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            sk.add_segment(mm(a.0, a.1, 0.0), mm(b.0, b.1, 0.0))
                .unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    let plate = doc.extrude_region(s, r, 4.0 * MM).unwrap().0;
    let s = doc.add_sketch(Plane::from_point_normal(mm(0.0, 0.0, 2.0), up).unwrap());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        add_arc(
            sk,
            mm(0.0, 0.0, 2.0),
            10.0 * MM,
            0.0,
            std::f64::consts::PI,
            12,
        );
        sk.add_segment(mm(-10.0, 0.0, 2.0), mm(10.0, 0.0, 2.0))
            .unwrap();
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    let half = doc.extrude_region(s, r, 7.0 * MM).unwrap().0;
    let o = doc.boolean(BooleanOp::Union, plate, half).unwrap().0;
    (doc, o)
}

/// The curved wall's end facet at +x: its two corners on the plate's top.
fn facet_corners() -> (Point3, Point3) {
    let a = std::f64::consts::PI / 12.0;
    (
        mm(10.0, 0.0, 4.0),
        mm(
            10.0 * kernel::trig::cos(a),
            10.0 * kernel::trig::sin(a),
            4.0,
        ),
    )
}

/// The face in the end facet's plane that reaches the boss's top.
fn end_facet(obj: &Object) -> FaceId {
    let (p, q) = facet_corners();
    let n = (q - p)
        .cross(Vec3::new(0.0, 0.0, 1.0))
        .normalized()
        .unwrap();
    let hits: Vec<FaceId> = obj
        .faces()
        .iter()
        .filter(|(_, f)| {
            f.blend.is_none()
                && f.plane.normal().approx_eq(n, 1e-9)
                && obj
                    .loop_positions(f.outer_loop)
                    .all(|v| (v - p).dot(n).abs() < 1e-9)
                && obj
                    .loop_positions(f.outer_loop)
                    .any(|v| (v.z - 9.0 * MM).abs() < 1e-9)
        })
        .map(|(id, _)| id)
        .collect();
    assert_eq!(hits.len(), 1, "one end facet");
    hits[0]
}

fn straight_base_spec(obj: &Object, profile: BlendProfile) -> BlendSpec {
    BlendSpec {
        pick: None,
        edges: vec![edge_between(obj, mm(-10.0, 0.0, 4.0), mm(10.0, 0.0, 4.0))],
        profile,
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

fn round(r: f64) -> BlendProfile {
    BlendProfile::Round {
        radius: r * MM,
        segments: 6,
    }
}

fn chamfer(d: f64) -> BlendProfile {
    BlendProfile::Chamfer {
        setback_a: d * MM,
        setback_b: d * MM,
    }
}

/// The boss blended with `profile`, its end facet then painted red.
fn blended_then_painted(profile: BlendProfile) -> (Document, ObjectId, MaterialId, BlendId) {
    let (mut doc, o) = half_round_boss();
    let spec = straight_base_spec(doc.object(o).unwrap(), profile);
    let (report, _) = doc.blend_edges(o, &spec).unwrap();
    let red = doc.add_material(kernel::Material::solid(
        "red",
        kernel::Rgba8::rgb(200, 30, 30),
    ));
    let facet = end_facet(doc.object(o).unwrap());
    assert!(
        doc.object(o).unwrap().faces()[facet].surface.is_none(),
        "the end facet left the circle's claim"
    );
    doc.paint_face(o, facet, Some(red)).unwrap();
    (doc, o, red, report.blends[0])
}

fn paint_stays_through_remove(profile: BlendProfile) {
    let (mut doc, o, red, id) = blended_then_painted(profile);
    doc.remove_blend(o, id).unwrap();
    let obj = doc.object(o).unwrap();
    assert_valid_solid(obj);
    let (plain, p) = half_round_boss();
    assert!(kernel::same_geometry_for_test(
        obj,
        plain.object(p).unwrap(),
        1e-9
    ));
    let facet = end_facet(obj);
    assert_eq!(obj.faces()[facet].material, Some(red), "the paint is gone");
    assert!(
        obj.faces()[facet].surface.is_some(),
        "the claim is not back"
    );
}

fn paint_stays_through_resize(profile: BlendProfile, to: BlendProfile) {
    let (mut doc, o, red, id) = blended_then_painted(profile);
    doc.resize_blend(o, id, &to).unwrap();
    let obj = doc.object(o).unwrap();
    assert_valid_solid(obj);
    assert_eq!(
        obj.faces()[end_facet(obj)].material,
        Some(red),
        "the paint is gone"
    );
}

#[test]
fn removing_a_base_round_keeps_paint_put_on_the_trimmed_facet() {
    paint_stays_through_remove(round(1.0));
}

#[test]
fn removing_a_base_chamfer_keeps_paint_put_on_the_trimmed_facet() {
    paint_stays_through_remove(chamfer(1.0));
}

#[test]
fn resizing_a_base_round_keeps_paint_put_on_the_trimmed_facet() {
    paint_stays_through_resize(round(1.0), round(0.5));
}

#[test]
fn resizing_a_base_chamfer_keeps_paint_put_on_the_trimmed_facet() {
    paint_stays_through_resize(chamfer(1.0), chamfer(0.5));
}

/// Pushes a pocket 0.3 mm into the end facet of a blended boss, above the
/// blend's ear: 30% of the facet's chord wide and 1 mm tall. Returns the
/// volume it takes, in cubic meters.
fn push_a_pocket(obj: &mut Object) -> f64 {
    let (p, q) = facet_corners();
    let along = q - p;
    let at = |s: f64, z: f64| {
        let v = p + along * s;
        p3(v.x, v.y, z * MM)
    };
    let ring = [at(0.35, 6.5), at(0.65, 6.5), at(0.65, 7.5), at(0.35, 7.5)];
    let before = signed_volume(obj);
    let facet = end_facet(obj);
    let split = obj.split_face_inner(facet, &ring).unwrap();
    obj.push_pull(split.sub_face, -0.3 * MM).unwrap();
    assert_valid_solid(obj);
    let taken = before - signed_volume(obj);
    let want = 0.3 * along.length() * MM * 0.3 * MM;
    assert!(
        (taken - want).abs() < 1e-15,
        "the pocket takes {taken}, not {want}"
    );
    taken
}

fn a_pocket_stays_through_remove(profile: BlendProfile) {
    let (doc, o) = half_round_boss();
    let plain = doc.object(o).unwrap();
    let (mut blended, report) = plain
        .blend_edges(&straight_base_spec(plain, profile))
        .unwrap();
    let taken = push_a_pocket(&mut blended);
    let (back, _) = blended
        .remove_blend_for_test(report.blends[0])
        .unwrap_or_else(|e| panic!("remove: {e:?}"));
    assert_valid_solid(&back);
    assert!(back.blend_features().is_empty());
    let (got, want) = (signed_volume(&back), signed_volume(plain) - taken);
    assert!((got - want).abs() < 1e-14, "{got}, wants {want}");
    // The facet is whole again below the pocket, down to the plate.
    let (p, q) = facet_corners();
    let facet = end_facet(&back);
    for corner in [p, q] {
        assert!(
            back.loop_positions(back.faces()[facet].outer_loop)
                .any(|v| v.approx_eq(corner, 1e-9)),
            "no corner at {corner:?}"
        );
    }
    assert_eq!(
        back.faces()[facet].inner_loops.len(),
        1,
        "the pocket's mouth"
    );
}

#[test]
fn removing_a_base_round_keeps_a_pocket_pushed_into_the_trimmed_facet() {
    a_pocket_stays_through_remove(round(1.0));
}

#[test]
fn removing_a_base_chamfer_keeps_a_pocket_pushed_into_the_trimmed_facet() {
    a_pocket_stays_through_remove(chamfer(1.0));
}
