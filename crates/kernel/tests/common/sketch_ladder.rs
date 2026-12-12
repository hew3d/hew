//! Ladders of nested definitions whose leaf is a solid or a drawing, for
//! the specs of the placement count (`MAX_EXPANDED_PLACEMENTS`).
//!
//! A ladder doubles a one-leaf definition level by level: `defs[k]` holds
//! two placements of `defs[k - 1]` and so places `2^k` leaves. A spec that
//! needs an exact total adds world placements of the lower levels, one per
//! set bit of what is missing. Every scenario written over [`Leaf`] reads
//! the same for both kinds, so the solid form checks its arithmetic.

#![allow(dead_code)]

use kernel::{
    ComponentId, Document, InstanceId, LinkPolicy, NodeId, ObjectId, Plane, Point3, SketchId,
    Transform, Vec3,
};

/// The kernel's `MAX_EXPANDED_PLACEMENTS`, which it does not export.
pub const MAX: usize = 1_000_000;

/// What the innermost definition of a ladder holds: one solid, or one
/// drawing and nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leaf {
    Solid,
    Drawing,
}

/// The horizontal plane at height `z`.
pub fn plane_at(z: f64) -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, z),
        Point3::new(1.0, 0.0, z),
        Point3::new(0.0, 1.0, z),
    ])
    .expect("a horizontal plane is well-defined")
}

fn add_rect(doc: &mut Document, s: SketchId, x: f64, y: f64, w: f64, z: f64) {
    let c = [
        Point3::new(x, y, z),
        Point3::new(x + w, y, z),
        Point3::new(x + w, y + w, z),
        Point3::new(x, y + w, z),
    ];
    let sk = doc.sketch_mut(s).expect("sketch is live");
    for i in 0..4 {
        sk.add_segment(c[i], c[(i + 1) % 4]).expect("segment");
    }
}

/// A unit box on the ground at `(x, y)`.
pub fn solid(doc: &mut Document, x: f64, y: f64) -> ObjectId {
    let s = doc.add_sketch(plane_at(0.0));
    add_rect(doc, s, x, y, 1.0, 0.0);
    let region = doc.extrudable_regions(s).expect("sketch is live")[0];
    doc.extrude_region(s, region, 1.0).expect("extrude").0
}

/// A unit square drawn on the ground at `(x, y)`, as one undoable gesture.
pub fn drawing(doc: &mut Document, x: f64, y: f64) -> SketchId {
    let s = doc.add_sketch(plane_at(0.0));
    doc.begin_sketch_gesture(s).expect("gesture opens");
    add_rect(doc, s, x, y, 1.0, 0.0);
    doc.end_sketch_gesture(s).expect("gesture closes");
    s
}

/// One more leaf of the given kind in the open session, as one undo step:
/// a copy of a solid already there, shifted by `(x, y)`, or a new drawing
/// at `(x, y)`. A copy, not an extrusion, so undo leaves no outline behind.
pub fn unit(doc: &mut Document, leaf: Leaf, x: f64, y: f64) {
    match leaf {
        Leaf::Solid => {
            let o = doc.explode_session_objects().expect("a session")[0];
            doc.duplicate_node(NodeId::Object(o), &at(x, y), LinkPolicy::Independent)
                .expect("copy");
        }
        Leaf::Drawing => {
            drawing(doc, x, y);
        }
    }
}

/// A loose unit box at `(x, y)` that owns a drawing on its top face.
pub fn solid_with_drawing(doc: &mut Document, x: f64, y: f64) -> (ObjectId, SketchId) {
    let o = solid(doc, x, y);
    let s = doc.add_sketch(plane_at(1.0));
    add_rect(doc, s, x + 0.25, y + 0.25, 0.5, 1.0);
    if doc.sketch_owner_object(s) != Some(o) {
        doc.set_sketch_object_owner(s, Some(o))
            .expect("the box owns the drawing on its top");
    }
    assert_eq!(doc.sketch_owner_object(s), Some(o));
    (o, s)
}

/// A definition holding one leaf, and its one world placement at the
/// identity pose.
pub fn unit_component(doc: &mut Document, leaf: Leaf) -> (ComponentId, InstanceId) {
    let o = solid(doc, 0.0, 0.0);
    let (def, inst, _) = doc.make_component(&[NodeId::Object(o)]).expect("component");
    if leaf == Leaf::Drawing {
        doc.open_explode_session(inst).expect("open the component");
        drawing(doc, 3.0, 0.0);
        doc.delete_node(NodeId::Object(o)).expect("delete the box");
        doc.close_explode_session().expect("close");
        assert_eq!(doc.def_member_sketches(def).expect("live").len(), 1);
        assert!(doc.def_members(def).expect("live").is_empty());
    }
    (def, inst)
}

/// A translation.
pub fn at(x: f64, y: f64) -> Transform {
    Transform::translation(Vec3::new(x, y, 0.0))
}

/// Where the second placement of level `level` goes, so the leaves of a
/// ladder tile a grid instead of piling up.
fn spread(level: usize) -> Transform {
    let d = 2.0 * (1u64 << (level / 2)) as f64;
    if level.is_multiple_of(2) {
        at(d, 0.0)
    } else {
        at(0.0, d)
    }
}

pub struct Ladder {
    /// `defs[k]` places `2^k` leaves.
    pub defs: Vec<ComponentId>,
    /// The one world placement of the last definition.
    pub top: InstanceId,
}

impl Ladder {
    /// Doubles `def`, whose one world placement is `inst`, `levels` times.
    pub fn from(doc: &mut Document, def: ComponentId, inst: InstanceId, levels: usize) -> Ladder {
        let mut defs = vec![def];
        let mut top = inst;
        for k in 0..levels {
            let (second, _) = doc.place_instance(defs[k], spread(k)).expect("place");
            let (d, i, _) = doc
                .make_component(&[NodeId::Instance(top), NodeId::Instance(second)])
                .expect("double");
            defs.push(d);
            top = i;
        }
        Ladder { defs, top }
    }

    pub fn build(doc: &mut Document, leaf: Leaf, levels: usize) -> Ladder {
        let (def, inst) = unit_component(doc, leaf);
        Ladder::from(doc, def, inst, levels)
    }

    /// Adds world placements of the ladder's levels that together place
    /// `leaves` leaves; `leaves` must be below twice the top level's count.
    pub fn fill(&self, doc: &mut Document, leaves: usize) {
        assert!(leaves < 1 << self.defs.len(), "{leaves} does not fit");
        for (k, &def) in self.defs.iter().enumerate() {
            if leaves & (1 << k) != 0 {
                doc.place_instance(def, at(0.0, -20_000.0 - 10.0 * k as f64))
                    .expect("place");
            }
        }
    }

    /// A ladder and fill that place exactly `total` leaves in the world.
    pub fn totaling(doc: &mut Document, leaf: Leaf, total: usize) -> Ladder {
        let levels = total.ilog2() as usize;
        let ladder = Ladder::build(doc, leaf, levels);
        ladder.fill(doc, total - (1 << levels));
        ladder
    }
}

/// `bytes` with its manifest rewritten by `patch`.
pub fn patch_manifest(bytes: &[u8], patch: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let mut zip = super::format_scan::read_zip(bytes).expect("a container");
    let (_, data) = zip
        .iter_mut()
        .find(|(name, _)| name == "manifest.json")
        .expect("a manifest");
    let mut manifest: serde_json::Value = serde_json::from_slice(data).expect("json");
    patch(&mut manifest);
    *data = serde_json::to_vec_pretty(&manifest).expect("json");
    super::format_scan::write_zip(&zip)
}

/// A stable id no entry of the manifest uses yet, plus `n`.
pub fn fresh_sid(manifest: &serde_json::Value, n: u64) -> u64 {
    fn walk(v: &serde_json::Value, max: &mut u64) {
        match v {
            serde_json::Value::Object(map) => {
                if let Some(s) = map.get("sid").and_then(serde_json::Value::as_u64) {
                    *max = (*max).max(s);
                }
                map.values().for_each(|c| walk(c, max));
            }
            serde_json::Value::Array(a) => a.iter().for_each(|c| walk(c, max)),
            _ => {}
        }
    }
    let mut max = 0;
    walk(manifest, &mut max);
    max + 1 + n
}

/// Appends another world placement like the manifest's instance `like`.
pub fn add_world_instance(manifest: &mut serde_json::Value, like: usize) {
    let sid = fresh_sid(manifest, 0);
    let instances = manifest["instances"].as_array_mut().expect("instances");
    let mut dup = instances[like].clone();
    let id = instances.len() as u64;
    dup["id"] = serde_json::json!(id);
    dup["sid"] = serde_json::json!(sid);
    dup.as_object_mut().expect("entry").remove("owner");
    instances.push(dup);
    manifest["roots"]
        .as_array_mut()
        .expect("roots")
        .push(serde_json::json!({"kind": "instance", "id": id}));
}

/// The manifest id of the first world (unowned) instance.
pub fn first_world_instance(manifest: &serde_json::Value) -> usize {
    manifest["instances"]
        .as_array()
        .expect("instances")
        .iter()
        .position(|i| i.get("owner").is_none_or(serde_json::Value::is_null))
        .expect("a world instance")
}
