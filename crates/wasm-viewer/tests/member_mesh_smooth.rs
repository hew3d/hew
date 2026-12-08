//! A definition member with a Smooth level draws its Smooth surface through
//! `member_mesh` as it does through `object_mesh`: the material its
//! placements pass down changes the member's colors, never its geometry.
//! Asked of both boundary crates, since the app draws a painted placement's
//! members through `member_mesh` and an unpainted one's through
//! `object_mesh`.

use kernel::{Document, Material, NodeId, ObjectId, Plane, Point3, Rgba8};
use slotmap::Key;
use wasm_api::Scene as Oracle;
use wasm_viewer::Scene as Viewer;

fn extrude_box(doc: &mut Document) -> ObjectId {
    let ground = Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .unwrap();
    let s = doc.add_sketch(ground);
    let sk = doc.sketch_mut(s).unwrap();
    let c = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(1.0, 1.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ];
    for k in 0..4 {
        sk.add_segment(c[k], c[(k + 1) % 4]).unwrap();
    }
    let regions = doc.extrudable_regions(s).unwrap();
    doc.extrude_region(s, regions[0], 1.0).unwrap().0
}

/// A painted instance of a component whose only member is a unit box at
/// Smooth level 2. Returns the bytes, the member's handle and the handle of
/// the material the instance passes down to it.
fn painted_smooth_instance() -> (Vec<u8>, u64, u64) {
    let mut doc = Document::new();
    let a = extrude_box(&mut doc);
    let (def, inst, _) = doc.make_component(&[NodeId::Object(a)]).unwrap();
    let member = doc.expanded_def_placements(def)[0].0;
    doc.set_smooth_level(member, 2).unwrap();
    let red = doc.add_material(Material {
        name: "Red".into(),
        color: Rgba8 {
            r: 220,
            g: 30,
            b: 30,
            a: 255,
        },
        texture: None,
        pbr: None,
    });
    doc.set_instance_material(inst, Some(red)).unwrap();
    let bytes = doc.save();
    let truth = Document::load(&bytes).unwrap();
    let inst = truth.instance_ids()[0];
    let inherited = truth.instance_expanded_inherited(inst);
    assert_eq!(inherited, vec![Some(red)], "the member inherits the paint");
    assert_eq!(truth.smooth_level(member), 2);
    (bytes, member.data().as_ffi(), red.data().as_ffi())
}

#[test]
fn wasm_api_member_mesh_draws_a_painted_members_smooth_surface() {
    let (bytes, member, red) = painted_smooth_instance();
    let mut scene = Oracle::new();
    assert!(scene.load(&bytes).is_ok());
    let unpainted = scene.object_mesh(member).unwrap().positions();
    let painted = scene.member_mesh(member, red).unwrap().positions();
    assert_eq!(
        painted.len(),
        unpainted.len(),
        "inherited paint must not swap the Smooth surface for the cage"
    );
    assert_eq!(painted, unpainted);
}

#[test]
fn wasm_viewer_member_mesh_draws_a_painted_members_smooth_surface() {
    let (bytes, member, red) = painted_smooth_instance();
    let mut scene = Viewer::new();
    assert!(scene.load(&bytes).is_ok());
    let unpainted = scene.object_mesh(member).unwrap().positions();
    let painted = scene.member_mesh(member, red).unwrap().positions();
    assert_eq!(
        painted.len(),
        unpainted.len(),
        "inherited paint must not swap the Smooth surface for the cage"
    );
    assert_eq!(painted, unpainted);
}
