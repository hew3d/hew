// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no transcendentals are used to build a kept document).
#![allow(clippy::disallowed_methods)]

//! Components that share a name in Hew read back under that name. A `.skp`
//! numbers namesake definitions apart (`W`, `W#1`); that number is the
//! file's, not the person's, so opening the file in Hew again gives each
//! component, and the solid it draws, the name it had.

use kernel::{Document, NodeId, Plane, Point3, Vec3};
use skp_export::{Target, WriteEnv, export};

/// A unit box named `name` with its corner at the origin.
fn named_cube(doc: &mut Document, name: &str) -> NodeId {
    let s =
        doc.add_sketch(Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap());
    let c = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    doc.begin_sketch_gesture(s).unwrap();
    for i in 0..4 {
        let (a, b) = (c[i], c[(i + 1) % 4]);
        doc.sketch_mut(s)
            .unwrap()
            .add_segment(Point3::new(a.0, a.1, 0.0), Point3::new(b.0, b.1, 0.0))
            .unwrap();
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, 1.0).unwrap();
    let o = *doc.live_object_ids().last().unwrap();
    doc.set_node_name(NodeId::Object(o), Some(name.into()))
        .unwrap();
    NodeId::Object(o)
}

/// Each top-level instance's (component name, member solid names), sorted.
fn names(doc: &Document) -> Vec<(Option<String>, Vec<Option<String>>)> {
    let mut out: Vec<_> = doc
        .top_level_nodes()
        .into_iter()
        .filter_map(|n| match n {
            NodeId::Instance(i) => doc.instance_def(i),
            _ => None,
        })
        .map(|def| {
            let members = doc
                .def_member_nodes(def)
                .unwrap()
                .into_iter()
                .filter_map(|m| match m {
                    NodeId::Object(o) => Some(doc.object_name(o).map(str::to_string)),
                    _ => None,
                })
                .collect();
            (doc.component_name(def).map(str::to_string), members)
        })
        .collect();
    out.sort();
    out
}

#[test]
fn namesake_components_read_back_under_their_own_name() {
    let mut doc = Document::new();
    let solid = named_cube(&mut doc, "W");
    let (def, first, _) = doc.make_component(&[solid]).unwrap();
    doc.set_component_name(def, Some("W".into())).unwrap();
    let pose = doc.instance_pose(first).unwrap();
    let (second, _) = doc.place_instance(def, pose).unwrap();
    doc.make_unique(second).unwrap();
    let want = names(&doc);
    assert_eq!(want.len(), 2);
    assert!(want.iter().all(|(n, _)| n.as_deref() == Some("W")));

    for target in [
        Target::ByContent,
        Target::Release(skpwright::Release::R2017),
    ] {
        let bytes = export(&doc, target, WriteEnv::system()).unwrap().bytes;
        let out = skp_import::import(&bytes).unwrap();
        let mut back = Document::new();
        back.ingest(out.scene, out.textures_missing).unwrap();
        assert_eq!(names(&back), want, "{target:?}");
    }
}
