//! Follow Me paths that replace or place a solid must respect where it
//! lives and who it is:
//!
//! - A merging sweep inside a definition refuses a base member that sits
//!   in one of the definition's groups, as the world merge refuses a
//!   grouped base ([`DocumentError::GroupedOperand`]); the document stays
//!   untouched and saveable.
//! - A merging sweep keeps the consumed solid's name, tags, attributes,
//!   Smooth level and imported mark on the result, as
//!   [`Document::boolean`] keeps its first operand's, through undo and
//!   redo.
//! - A grouped birth refuses a group owned by a definition
//!   ([`DocumentError::UnknownGroup`], as every other world-group entry
//!   point refuses one).

use kernel::{
    AttrTarget, AttrValue, BooleanOp, ComponentId, Document, DocumentError, EntityRef, FaceId,
    FollowMePath, ImportNode, ImportScene, InstanceId, MeshRecipe, NodeId, ObjectId, Plane, Point3,
    SketchEdgeId, SketchId, SketchRegionId, Vec3,
};

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn ground() -> Plane {
    Plane::from_polygon(&[p(0., 0., 0.), p(1., 0., 0.), p(0., 1., 0.)]).unwrap()
}

/// The vertical plane x = `x`.
fn plane_x(x: f64) -> Plane {
    Plane::from_polygon(&[p(x, 0., 0.), p(x, 1., 0.), p(x, 0., 1.)]).unwrap()
}

fn rect(doc: &mut Document, s: SketchId, c: [Point3; 4]) -> SketchRegionId {
    let sk = doc.sketch_mut(s).unwrap();
    for i in 0..4 {
        sk.add_segment(c[i], c[(i + 1) % 4]).unwrap();
    }
    doc.extrudable_regions(s).unwrap()[0]
}

fn slab(doc: &mut Document, x0: f64, y0: f64, x1: f64, y1: f64, h: f64) -> ObjectId {
    let s = doc.add_sketch(ground());
    let r = rect(
        doc,
        s,
        [p(x0, y0, 0.), p(x1, y0, 0.), p(x1, y1, 0.), p(x0, y1, 0.)],
    );
    doc.extrude_region(s, r, h).unwrap().0
}

fn slab_in_instance(
    doc: &mut Document,
    inst: InstanceId,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    h: f64,
) -> ObjectId {
    let (s, _) = doc
        .begin_sketch_on_plane_in_instance(inst, ground())
        .unwrap();
    let r = rect(
        doc,
        s,
        [p(x0, y0, 0.), p(x1, y0, 0.), p(x1, y1, 0.), p(x0, y1, 0.)],
    );
    doc.extrude_region_in_instance(inst, s, r, h).unwrap().0
}

/// The face whose normal points most nearly along `dir`; among ties, the
/// one with the largest (or smallest) extent.
fn face_along(doc: &Document, o: ObjectId, dir: Vec3, smallest: bool) -> FaceId {
    let obj = doc.object(o).unwrap();
    let best = obj
        .faces()
        .values()
        .map(|f| f.plane.normal().dot(dir))
        .fold(f64::MIN, f64::max);
    obj.faces()
        .iter()
        .filter(|(_, f)| (f.plane.normal().dot(dir) - best).abs() < 1e-6)
        .map(|(id, f)| {
            let pts: Vec<Point3> = obj.loop_positions(f.outer_loop).collect();
            let (mut lo, mut hi) = (pts[0], pts[0]);
            for q in &pts {
                lo = p(lo.x.min(q.x), lo.y.min(q.y), lo.z.min(q.z));
                hi = p(hi.x.max(q.x), hi.y.max(q.y), hi.z.max(q.z));
            }
            (id, (hi.x - lo.x).max(hi.y - lo.y).max(hi.z - lo.z))
        })
        .max_by(|(_, a), (_, b)| {
            let (a, b) = if smallest { (*b, *a) } else { (*a, *b) };
            a.partial_cmp(&b).unwrap()
        })
        .unwrap()
        .0
}

fn top_face(doc: &Document, o: ObjectId) -> FaceId {
    face_along(doc, o, Vec3::new(0., 0., 1.), false)
}

/// A small square profile on the plane x = `x`, straddling the rim at
/// height 1 of a slab that spans y = 0.
fn rim_profile(doc: &mut Document, s: SketchId, x: f64) -> SketchRegionId {
    rect(
        doc,
        s,
        [
            p(x, -0.2, 0.8),
            p(x, 0.2, 0.8),
            p(x, 0.2, 1.2),
            p(x, -0.2, 1.2),
        ],
    )
}

/// A slab with a boss on top, unioned into one solid: its small top face
/// (the boss cap) merges as a face profile around its big top face.
fn bossed(doc: &mut Document) -> ObjectId {
    let base = slab(doc, 0.0, 0.0, 4.0, 2.0, 1.0);
    let boss = slab(doc, 1.5, 0.5, 1.9, 0.9, 1.3);
    doc.boolean(BooleanOp::Union, base, boss).unwrap().0
}

fn bossed_in_instance(doc: &mut Document, comp: ComponentId, inst: InstanceId) -> ObjectId {
    let base = slab_in_instance(doc, inst, 0.0, 0.0, 4.0, 2.0, 1.0);
    let boss = slab_in_instance(doc, inst, 1.5, 0.5, 1.9, 0.9, 1.3);
    doc.boolean_in_component(comp, base, boss, BooleanOp::Union)
        .unwrap()
        .0
}

// ---------------------------------------------------------------------
// A merge inside a definition on a member of a definition group.
// ---------------------------------------------------------------------

/// `b1` and `b2` grouped, then the group and `b3` made into a component:
/// `b1` is a member of the definition sitting inside a definition group.
fn grouped_member_component(doc: &mut Document, member: ObjectId) -> (kernel::GroupId, InstanceId) {
    let other = slab(doc, 6.0, 0.0, 10.0, 2.0, 1.0);
    let (g, _) = doc
        .group_nodes(&[NodeId::Object(member), NodeId::Object(other)])
        .unwrap();
    let loose = slab(doc, 12.0, 0.0, 16.0, 2.0, 1.0);
    let (_c, inst, _) = doc
        .make_component(&[NodeId::Group(g), NodeId::Object(loose)])
        .unwrap();
    assert_eq!(doc.node_parent(NodeId::Object(member)), Some(g));
    (g, inst)
}

#[test]
fn merged_region_in_instance_refuses_a_member_inside_a_definition_group() {
    let mut doc = Document::new();
    let b1 = slab(&mut doc, 0.0, 0.0, 4.0, 2.0, 1.0);
    let (g, inst) = grouped_member_component(&mut doc, b1);
    let members_before = doc.group_members(g);
    let path = FollowMePath::FaceLoop {
        object: b1,
        face: top_face(&doc, b1),
    };
    let (s, _) = doc
        .begin_sketch_on_plane_in_instance(inst, plane_x(2.0))
        .unwrap();
    let r = rim_profile(&mut doc, s, 2.0);

    let res = doc.follow_me_merged_in_instance(inst, s, r, &path, None);
    assert!(
        matches!(res, Err(DocumentError::GroupedOperand)),
        "a grouped base member refuses as the world merge does: {res:?}"
    );
    assert!(doc.object(b1).is_some(), "the base stays live");
    assert_eq!(doc.group_members(g), members_before);
    assert_eq!(doc.node_parent(NodeId::Object(b1)), Some(g));
    Document::load(&doc.save()).expect("the document still saves and loads");
}

#[test]
fn merged_face_in_instance_refuses_a_member_inside_a_definition_group() {
    let mut doc = Document::new();
    let member = bossed(&mut doc);
    let (g, inst) = grouped_member_component(&mut doc, member);
    let members_before = doc.group_members(g);
    let cap = face_along(&doc, member, Vec3::new(0., 0., 1.), true);
    let path = FollowMePath::FaceLoop {
        object: member,
        face: top_face(&doc, member),
    };

    let res = doc.follow_me_face_in_instance(inst, member, cap, &path, None);
    assert!(
        matches!(res, Err(DocumentError::GroupedOperand)),
        "a grouped base member refuses as the world merge does: {res:?}"
    );
    assert!(doc.object(member).is_some(), "the base stays live");
    assert_eq!(doc.group_members(g), members_before);
    Document::load(&doc.save()).expect("the document still saves and loads");
}

// ---------------------------------------------------------------------
// A merge keeps the consumed solid's identity.
// ---------------------------------------------------------------------

const NS: &str = "com.example.shop";

fn dress(doc: &mut Document, o: ObjectId) {
    doc.set_node_name(NodeId::Object(o), Some("Tabletop".into()))
        .unwrap();
    doc.add_node_tag(NodeId::Object(o), vec!["Furniture".into()])
        .unwrap();
    doc.attr_set(
        AttrTarget::Entity(EntityRef::Object(o)),
        NS,
        "sku",
        AttrValue::Int(42),
    )
    .unwrap();
    doc.set_smooth_level(o, 1).unwrap();
}

#[derive(Debug, PartialEq)]
struct Identity {
    name: Option<String>,
    tags: Vec<Vec<String>>,
    sku: Option<AttrValue>,
    smooth: u8,
    imported: bool,
}

fn identity(doc: &Document, o: ObjectId) -> Identity {
    let sku = doc
        .attr_get(&AttrTarget::Entity(EntityRef::Object(o)))
        .unwrap()
        .and_then(|d| d.get(NS))
        .and_then(|ns| ns.get("sku"))
        .cloned();
    Identity {
        name: doc.object_name(o).map(str::to_string),
        tags: doc.node_tags(NodeId::Object(o)).to_vec(),
        sku,
        smooth: doc.smooth_level(o),
        imported: doc.object_is_imported(o),
    }
}

/// The result carries `before`, and still does after an undo and a redo.
fn assert_carries(doc: &mut Document, label: &str, result: ObjectId, before: &Identity) {
    assert_eq!(
        &identity(doc, result),
        before,
        "{label}: result after the merge"
    );
    doc.undo().unwrap();
    doc.redo().unwrap();
    assert_eq!(
        &identity(doc, result),
        before,
        "{label}: result after undo + redo"
    );
}

fn imported_box(doc: &mut Document) -> ObjectId {
    let (a, b) = (Point3::ORIGIN, p(4.0, 2.0, 1.0));
    let recipe = MeshRecipe {
        name: "box".to_string(),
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
        face_materials: vec![kernel::NO_MATERIAL; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    };
    let scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(recipe)],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    doc.ingest(scene, vec![]).unwrap();
    let ids = doc.visible_object_ids();
    assert_eq!(ids.len(), 1);
    assert!(doc.object_is_imported(ids[0]));
    ids[0]
}

fn merged_region_world(doc: &mut Document, base: ObjectId, label: &str) {
    dress(doc, base);
    let before = identity(doc, base);
    let path = FollowMePath::FaceLoop {
        object: base,
        face: top_face(doc, base),
    };
    let s = doc.add_sketch(plane_x(2.0));
    let r = rim_profile(doc, s, 2.0);
    let (m, _) = doc.follow_me_merged(s, r, &path, None).unwrap();
    assert_ne!(m, base);
    assert_carries(doc, label, m, &before);
}

#[test]
fn merged_region_keeps_the_base_identity() {
    let mut doc = Document::new();
    let base = slab(&mut doc, 0.0, 0.0, 4.0, 2.0, 1.0);
    merged_region_world(&mut doc, base, "follow_me_merged");
}

#[test]
fn merged_region_keeps_the_imported_mark() {
    let mut doc = Document::new();
    let base = imported_box(&mut doc);
    merged_region_world(&mut doc, base, "follow_me_merged on an imported base");
}

#[test]
fn merged_face_keeps_the_base_identity() {
    let mut doc = Document::new();
    let member = bossed(&mut doc);
    dress(&mut doc, member);
    let before = identity(&doc, member);
    let cap = face_along(&doc, member, Vec3::new(0., 0., 1.), true);
    let path = FollowMePath::FaceLoop {
        object: member,
        face: top_face(&doc, member),
    };
    let (m, _) = doc.follow_me_face(member, cap, &path, None).unwrap();
    assert_ne!(m, member, "the face profile merges with its own solid");
    assert_carries(&mut doc, "follow_me_face (merging)", m, &before);
}

fn simple_component(doc: &mut Document) -> (ComponentId, InstanceId, ObjectId) {
    let o = slab(doc, 0.0, 0.0, 4.0, 2.0, 1.0);
    let (comp, inst, _) = doc.make_component(&[NodeId::Object(o)]).unwrap();
    let member = doc.def_members(comp).unwrap()[0];
    (comp, inst, member)
}

#[test]
fn merged_region_in_instance_keeps_the_base_identity() {
    let mut doc = Document::new();
    let (_comp, inst, member) = simple_component(&mut doc);
    dress(&mut doc, member);
    let before = identity(&doc, member);
    let path = FollowMePath::FaceLoop {
        object: member,
        face: top_face(&doc, member),
    };
    let (s, _) = doc
        .begin_sketch_on_plane_in_instance(inst, plane_x(2.0))
        .unwrap();
    let r = rim_profile(&mut doc, s, 2.0);
    let (m, _) = doc
        .follow_me_merged_in_instance(inst, s, r, &path, None)
        .unwrap();
    assert_ne!(m, member);
    assert_carries(&mut doc, "follow_me_merged_in_instance", m, &before);
}

#[test]
fn merged_face_in_instance_keeps_the_base_identity() {
    let mut doc = Document::new();
    let (comp, inst, _) = simple_component(&mut doc);
    let member = bossed_in_instance(&mut doc, comp, inst);
    dress(&mut doc, member);
    let before = identity(&doc, member);
    let cap = face_along(&doc, member, Vec3::new(0., 0., 1.), true);
    let path = FollowMePath::FaceLoop {
        object: member,
        face: top_face(&doc, member),
    };
    let (m, _) = doc
        .follow_me_face_in_instance(inst, member, cap, &path, None)
        .unwrap();
    assert_ne!(m, member, "the face profile merges with its own member");
    assert_carries(&mut doc, "follow_me_face_in_instance (merging)", m, &before);
}

// ---------------------------------------------------------------------
// A grouped birth into a definition's group.
// ---------------------------------------------------------------------

#[test]
fn grouped_follow_me_refuses_a_definition_group() {
    let mut doc = Document::new();
    let b1 = slab(&mut doc, 0.0, 0.0, 4.0, 2.0, 1.0);
    let (g, _inst) = grouped_member_component(&mut doc, b1);
    let members_before = doc.group_members(g);

    let ps = doc.add_sketch(ground());
    doc.sketch_mut(ps)
        .unwrap()
        .add_segment(p(20., 0., 0.), p(23., 0., 0.))
        .unwrap();
    let edges: Vec<SketchEdgeId> = doc.sketch(ps).unwrap().edges().keys().collect();
    let s = doc.add_sketch(plane_x(20.0));
    let r = rect(
        &mut doc,
        s,
        [
            p(20., -0.2, -0.2),
            p(20., 0.2, -0.2),
            p(20., 0.2, 0.2),
            p(20., -0.2, 0.2),
        ],
    );
    let objects_before = doc.visible_object_ids();
    let path = FollowMePath::SketchEdges { sketch: ps, edges };

    let res = doc.follow_me_grouped(s, r, &path, None, g);
    assert!(
        matches!(res, Err(DocumentError::UnknownGroup)),
        "a definition's group is not a world group to birth into: {res:?}"
    );
    assert_eq!(doc.group_members(g), members_before);
    assert_eq!(doc.visible_object_ids(), objects_before);
    assert_eq!(
        doc.extrudable_regions(s).unwrap(),
        vec![r],
        "the profile stays"
    );
}
