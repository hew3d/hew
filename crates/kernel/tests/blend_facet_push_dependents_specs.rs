//! Push/Pull on a blend facet resizes that blend. No other blend is left
//! tagged and broken by it: each is carried, or removed with its faces, tags
//! and record. Undo, redo and a reopened file give the same states.

use crate::common;

use common::curves::*;
use kernel::{
    BlendId, BlendProfile, BlendPush, BlendSpec, CornerStyle, Document, FaceId, ObjectId, Plane,
    Point3, PushSite,
};

const MM: f64 = 1e-3;

fn mm(x: f64, y: f64, z: f64) -> Point3 {
    p3(x * MM, y * MM, z * MM)
}

/// A 100 x 60 x 40 mm box with four blends, all intact.
fn four_blends() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let s = doc.add_sketch(ground());
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let c = [(0.0, 0.0), (100.0, 0.0), (100.0, 60.0), (0.0, 60.0)];
        for i in 0..4 {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            sk.add_segment(mm(a.0, a.1, 0.0), mm(b.0, b.1, 0.0))
                .unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let r = doc.extrudable_regions(s).unwrap()[0];
    let o = doc.extrude_region(s, r, 40.0 * MM).unwrap().0;
    let chamfer = |a: f64, b: f64| BlendProfile::Chamfer {
        setback_a: a * MM,
        setback_b: b * MM,
    };
    let round = BlendProfile::Round {
        radius: 5.0 * MM,
        segments: 6,
    };
    for (at, profile, propagate) in [
        (mm(100.0, 0.0, 20.0), chamfer(1.0, 3.0), true),
        (mm(50.0, 0.0, 0.0), chamfer(1.0, 1.0), true),
        (mm(100.0, 30.0, 0.0), chamfer(2.0, 2.0), false),
        (mm(100.0, 30.0, 40.0), round, false),
    ] {
        let obj = doc.object(o).unwrap();
        let edge = obj
            .edges()
            .keys()
            .find(|&e| {
                let (a, b) = obj.edge_endpoints(e).unwrap();
                let d = b - a;
                let t = (at - a).dot(d) / d.dot(d);
                (0.0..=1.0).contains(&t) && (at - (a + d * t)).length() < 1e-7
            })
            .unwrap_or_else(|| panic!("no edge through {at:?}"));
        let spec = BlendSpec {
            pick: None,
            edges: obj.picked_edge(edge, propagate),
            profile,
            primary: None,
            corners: CornerStyle::Default,
            stops: None,
            handles: Vec::new(),
        };
        doc.blend_edges(o, &spec).unwrap();
    }
    let built = listed(&doc, o);
    assert!(built.len() == 4 && built.iter().all(|b| b.1), "{built:?}");
    (doc, o)
}

fn listed(doc: &Document, o: ObjectId) -> Vec<(BlendId, bool)> {
    doc.blend_features(o)
        .unwrap()
        .iter()
        .map(|f| (f.id, f.intact))
        .collect()
}

fn faces_of(doc: &Document, o: ObjectId, b: BlendId) -> Vec<(FaceId, Plane)> {
    doc.object(o)
        .unwrap()
        .faces()
        .iter()
        .filter(|(_, f)| f.blend.is_some_and(|t| t.id == b))
        .map(|(id, f)| (id, f.plane))
        .collect()
}

fn assert_no_blend_is_left_broken(distance: f64) {
    let (mut doc, o) = four_blends();
    let before_list = listed(&doc, o);
    let before = doc.state_hash();
    let pushed = before_list[0].0;
    let old: Vec<(BlendId, Vec<(FaceId, Plane)>)> = before_list
        .iter()
        .map(|b| (b.0, faces_of(&doc, o, b.0)))
        .collect();
    let facet = old[0].1[0].0;

    let got = doc
        .push_pull_near_blend(PushSite::World, o, facet, distance)
        .expect("the facet push");
    assert!(matches!(got, BlendPush::Edited(_)), "{got:?}");
    let obj = doc.object(o).unwrap();
    assert_valid_solid(obj);
    let after_list = listed(&doc, o);
    assert!(
        after_list.iter().all(|b| b.1),
        "a blend is left broken: {after_list:?}"
    );
    assert!(
        after_list.iter().any(|b| b.0 == pushed),
        "the pushed blend is resized: {after_list:?}"
    );
    for (id, faces) in &old {
        if after_list.iter().any(|b| b.0 == *id) {
            continue;
        }
        assert!(!obj.has_blend_record(*id), "{id:?}: record left");
        assert!(faces_of(&doc, o, *id).is_empty(), "{id:?}: tags left");
        for (_, plane) in faces {
            assert!(
                !obj.faces().values().any(|f| {
                    f.plane.normal().approx_eq(plane.normal(), 1e-9)
                        && (f.plane.offset() - plane.offset()).abs() < 1e-9
                }),
                "{id:?} was not carried, yet a face of it stands"
            );
        }
    }
    for f in obj.faces().values() {
        if let Some(tag) = f.blend {
            assert!(after_list.iter().any(|b| b.0 == tag.id), "{tag:?}");
        }
    }

    let after = doc.state_hash();
    let again = Document::load(&doc.save()).expect("the saved document opens");
    assert_eq!(
        listed(&again, again.live_object_ids()[0]),
        after_list,
        "after reopening"
    );
    doc.undo().unwrap();
    assert_eq!(doc.state_hash(), before, "undo");
    assert_eq!(listed(&doc, o), before_list, "undo");
    doc.redo().unwrap();
    assert_eq!(doc.state_hash(), after, "redo");
    assert_eq!(listed(&doc, o), after_list, "redo");
}

#[test]
fn a_chamfer_facet_pulled_half_a_millimeter_leaves_no_blend_broken() {
    assert_no_blend_is_left_broken(0.5 * MM);
}

#[test]
fn a_chamfer_facet_pulled_a_tenth_of_a_millimeter_leaves_no_blend_broken() {
    assert_no_blend_is_left_broken(0.1 * MM);
}
