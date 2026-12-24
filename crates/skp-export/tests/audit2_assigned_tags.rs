// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no document a user keeps is built here).
#![allow(clippy::disallowed_methods)]

//! A tag assigned to something without being registered first (typed in
//! Object Info) is written to the `.skp` and is still assigned after a
//! reopen: in a fresh file and in a save back over an opened one. The
//! document's registry never lists such a tag; the entity alone carries it.

use kernel::*;
use skp_export::{SkpSource, Target, WriteEnv, export_with_slot_limit, save, save_with_slot_limit};
use skpwright::{Model, Release};

const TARGETS: [Target; 3] = [
    Target::ByContent,
    Target::Release(Release::R2017),
    Target::Release(Release::R8),
];

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

fn tag(path: &str) -> Vec<String> {
    path.split('/').map(str::to_string).collect()
}

/// A unit cube with its low corner at (x, 0, 0).
fn add_box(doc: &mut Document, x: f64) -> ObjectId {
    let c = [
        p(x, 0., 0.),
        p(x + 1., 0., 0.),
        p(x + 1., 1., 0.),
        p(x, 1., 0.),
    ];
    let s = doc.add_sketch(Plane::from_polygon(&c[..3]).unwrap());
    for i in 0..4 {
        doc.sketch_mut(s)
            .unwrap()
            .add_segment(c[i], c[(i + 1) % 4])
            .unwrap();
    }
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, 1.0).unwrap().0
}

fn open(bytes: &[u8]) -> (Document, SkpSource) {
    let out = skp_import::import(bytes).expect("imports");
    let prov = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc
        .ingest(out.scene, out.textures_missing)
        .expect("ingests");
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &prov, &report);
    (doc, src)
}

/// A solid, a group of two solids, and a component placed twice, untagged.
fn untagged() -> Document {
    let mut doc = Document::new();
    add_box(&mut doc, 0.0);
    let (a, b) = (add_box(&mut doc, 3.0), add_box(&mut doc, 5.0));
    doc.group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
        .unwrap();
    let c = add_box(&mut doc, 9.0);
    let (def, _, _) = doc.make_component(&[NodeId::Object(c)]).unwrap();
    doc.place_instance(def, Transform::translation(Vec3::new(3.0, 0.0, 0.0)))
        .unwrap();
    doc
}

/// One tag on the root solid, the group, a solid inside the group and one
/// of the two placements; the one on the group is nested.
fn assign(doc: &mut Document) {
    let roots = doc.top_level_nodes();
    let find = |f: fn(&NodeId) -> bool| *roots.iter().find(|n| f(n)).unwrap();
    let solid = find(|n| matches!(n, NodeId::Object(_)));
    let group = find(|n| matches!(n, NodeId::Group(_)));
    let placed = find(|n| matches!(n, NodeId::Instance(_)));
    let NodeId::Group(g) = group else {
        unreachable!()
    };
    let member = doc.group_members(g).unwrap()[0];
    for (node, path) in [
        (solid, "Solid tag"),
        (group, "House/Walls"),
        (member, "Member tag"),
        (placed, "Placed tag"),
    ] {
        doc.add_node_tag(node, tag(path)).unwrap();
    }
    assert_eq!(doc.tag_meta().count(), 0, "assigning registers nothing");
}

/// Every node that has a tag: its kind and its tags.
fn assigned(doc: &Document) -> Vec<(&'static str, Vec<Vec<String>>)> {
    let objects = doc.live_object_ids().into_iter().map(NodeId::Object);
    let groups = doc.group_ids().into_iter().map(NodeId::Group);
    let placed = doc.instance_ids().into_iter().map(NodeId::Instance);
    let mut out: Vec<_> = objects
        .chain(groups)
        .chain(placed)
        .filter(|&n| !doc.node_tags(n).is_empty())
        .map(|n| {
            let kind = match n {
                NodeId::Object(_) => "solid",
                NodeId::Group(_) => "group",
                NodeId::Instance(_) => "placement",
            };
            (kind, doc.node_tags(n).to_vec())
        })
        .collect();
    out.sort();
    out
}

#[test]
fn assigned_tags_survive_a_fresh_write() {
    for target in TARGETS {
        let mut doc = untagged();
        assign(&mut doc);
        let out = save(&doc, target, env(), None).unwrap();
        let (back, _) = open(&out.export.bytes);
        assert_eq!(assigned(&back), assigned(&doc), "{target:?}");
    }
}

#[test]
fn tags_assigned_after_an_open_survive_the_save_back() {
    for target in TARGETS {
        let file = save(&untagged(), target, env(), None).unwrap();
        let (mut doc, src) = open(&file.export.bytes);
        assign(&mut doc);
        let out = save(&doc, target, env(), Some(&src)).unwrap();
        let (back, _) = open(&out.export.bytes);
        assert_eq!(assigned(&back), assigned(&doc), "{target:?}");

        // Saved again over what that save wrote, with one more tag.
        let node = doc.top_level_nodes()[0];
        for t in doc.node_tags(node).to_vec() {
            doc.remove_node_tag(node, &t).unwrap();
        }
        doc.add_node_tag(node, tag("Later")).unwrap();
        let again = save(&doc, target, env(), Some(&out.source)).unwrap();
        let (back, _) = open(&again.export.bytes);
        assert_eq!(assigned(&back), assigned(&doc), "{target:?}, saved again");
    }
}

/// Drawings, guides and annotations take tags too.
fn drawing(tags: &[&str; 4]) -> Document {
    let up = Vec3::new(0.0, 0.0, 1.0);
    let on = |t: &str| {
        if t.is_empty() {
            Vec::new()
        } else {
            vec![tag(t)]
        }
    };
    let scene = ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: Vec::new(),
        guides: vec![
            ImportGuide::Line {
                origin: p(0.0, 5.0, 0.0),
                direction: Vec3::new(1.0, 0.0, 0.0),
                span: GuideSpan::INFINITE,
                dash: GuideDash::default(),
                tags: on(tags[1]),
            },
            ImportGuide::Point {
                position: p(1.0, 7.0, 0.0),
                tags: on(tags[2]),
            },
        ],
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        geo: None,
        extra: ImportSceneExtra {
            sketches: vec![ImportSketch {
                plane: Plane::from_point_normal(Point3::ORIGIN, up).unwrap(),
                def: None,
                group: None,
                segments: vec![[p(0.0, 0.0, 0.0), p(2.0, 0.0, 0.0)]],
                curves: Vec::new(),
                filled: Vec::new(),
                tags: on(tags[0]),
                imported: false,
            }],
            annotations: vec![Annotation::LeaderText {
                anchor: Anchor {
                    node: None,
                    point: p(1.0, 1.0, 1.0),
                },
                offset: Vec3::new(1.0, 0.0, 1.0),
                text: "Note".to_string(),
            }],
            annotation_tags: vec![on(tags[3])],
            native: true,
            ..Default::default()
        },
    };
    let mut doc = Document::new();
    doc.ingest(scene, Vec::new()).unwrap();
    doc
}

fn drawing_tags(doc: &Document) -> [Vec<Vec<Vec<String>>>; 3] {
    let mut out = [
        doc.sketch_ids()
            .into_iter()
            .map(|s| doc.sketch_tags(s).to_vec())
            .collect::<Vec<_>>(),
        doc.guide_ids()
            .into_iter()
            .map(|g| doc.guide_tags(g).to_vec())
            .collect(),
        doc.annotation_ids()
            .into_iter()
            .map(|a| doc.annotation_tags(a).to_vec())
            .collect(),
    ];
    out.iter_mut().for_each(|v| v.sort());
    out
}

#[test]
fn unregistered_tags_on_drawings_guides_and_texts_survive() {
    for target in [Target::ByContent, Target::Release(Release::R2017)] {
        let doc = drawing(&["Lines", "Axes", "Points", "Notes"]);
        assert_eq!(doc.tag_meta().count(), 0);
        let out = save(&doc, target, env(), None).unwrap();
        let (back, _) = open(&out.export.bytes);
        assert_eq!(drawing_tags(&back), drawing_tags(&doc), "{target:?}");

        // Over a file that had none of it.
        let file = save(&untagged(), target, env(), None).unwrap();
        let (_, src) = open(&file.export.bytes);
        let out = save(&doc, target, env(), Some(&src)).unwrap();
        let (back, _) = open(&out.export.bytes);
        assert_eq!(drawing_tags(&back), drawing_tags(&doc), "{target:?} merged");
    }
}

/// A registered tag with only an assigned one under it is a folder in the
/// file, not a folder and a layer.
#[test]
fn a_parent_of_an_assigned_tag_is_only_a_folder() {
    let mut doc = Document::new();
    let o = add_box(&mut doc, 0.0);
    doc.set_tag_hidden(tag("House"), true);
    doc.add_node_tag(NodeId::Object(o), tag("House/Walls"))
        .unwrap();
    let out = save(&doc, Target::ByContent, env(), None).unwrap();
    let m = Model::parse(&out.export.bytes).unwrap();
    let layers: Vec<&str> = m.layers.iter().skip(1).map(|l| l.name.as_str()).collect();
    assert_eq!(layers, ["Walls"]);
    assert_eq!(m.features.layer_folders.len(), 1);
    assert!(m.features.layer_folders[0].hidden);
    let (back, _) = open(&out.export.bytes);
    assert_eq!(assigned(&back), assigned(&doc));
    assert!(back.tag_hidden(&tag("House")));

    // Flat layers say so, and the hidden parent hides the layer.
    let out = save(&doc, Target::Release(Release::R2017), env(), None).unwrap();
    assert!(
        out.export
            .simplified
            .iter()
            .any(|n| n.contains("nested tags")),
        "{:?}",
        out.export.simplified
    );
    let m = Model::parse(&out.export.bytes).unwrap();
    let l = m.layers.iter().find(|l| l.name == "House/Walls").unwrap();
    assert!(!l.visible);
}

/// Past the tag limit, an assigned tag comes before an unused one.
#[test]
fn an_assigned_tag_gets_a_slot_before_unused_ones() {
    let mut doc = Document::new();
    let o = add_box(&mut doc, 0.0);
    for i in 0..4 {
        doc.set_tag_hidden(tag(&format!("Unused {i}")), false);
    }
    doc.add_node_tag(NodeId::Object(o), tag("Walls")).unwrap();
    let out = export_with_slot_limit(&doc, Target::ByContent, env(), 3).unwrap();
    let (back, _) = open(&out.bytes);
    assert_eq!(assigned(&back), assigned(&doc));
}

/// A group, a placement and a drawing inside a component definition carry
/// tags only the definition lists.
#[test]
fn assigned_tags_inside_a_component_survive() {
    fn inside(doc: &Document) -> Vec<(&'static str, Vec<Vec<String>>)> {
        let mut out = Vec::new();
        for c in doc.component_ids() {
            let mut stack = doc.def_member_nodes(c).unwrap();
            while let Some(n) = stack.pop() {
                let kind = match n {
                    NodeId::Object(_) => "solid",
                    NodeId::Group(g) => {
                        stack.extend(doc.group_members(g).unwrap());
                        "group"
                    }
                    NodeId::Instance(_) => "placement",
                };
                out.push((kind, doc.node_tags(n).to_vec()));
            }
            for s in doc.def_member_sketches(c).unwrap() {
                out.push(("drawing", doc.sketch_tags(s).to_vec()));
            }
        }
        out.retain(|(_, t)| !t.is_empty());
        out.sort();
        out
    }
    let tagged = |doc: &mut Document| {
        let mut left = vec![("In group", true), ("In placement", false)];
        for c in doc.component_ids() {
            for n in doc.def_member_nodes(c).unwrap() {
                let group = matches!(n, NodeId::Group(_));
                if let NodeId::Object(_) = n {
                    continue;
                }
                if let Some(i) = left.iter().position(|l| l.1 == group) {
                    doc.add_node_tag(n, tag(left.remove(i).0)).unwrap();
                }
            }
        }
        assert!(left.is_empty(), "both were there to tag");
    };
    let build = || {
        let mut doc = drawing(&["Lines", "", "", ""]);
        let (a, b) = (add_box(&mut doc, 3.0), add_box(&mut doc, 5.0));
        let (g, _) = doc
            .group_nodes(&[NodeId::Object(a), NodeId::Object(b)])
            .unwrap();
        let c = add_box(&mut doc, 9.0);
        let (_, i, _) = doc.make_component(&[NodeId::Object(c)]).unwrap();
        doc.make_component(&[NodeId::Group(g), NodeId::Instance(i)])
            .unwrap();
        doc
    };
    for target in TARGETS {
        let mut doc = build();
        tagged(&mut doc);
        let out = save(&doc, target, env(), None).unwrap();
        let (back, _) = open(&out.export.bytes);
        assert_eq!(inside(&back), inside(&doc), "{target:?}");

        let file = save(&build(), target, env(), None).unwrap();
        let (mut doc, src) = open(&file.export.bytes);
        tagged(&mut doc);
        let out = save(&doc, target, env(), Some(&src)).unwrap();
        let (back, _) = open(&out.export.bytes);
        assert_eq!(inside(&back), inside(&doc), "{target:?}, saved back");
    }
}

/// The same order over a file that has room for one more layer only.
#[test]
fn an_assigned_tag_gets_a_slot_before_unused_ones_in_a_save_back() {
    let mut doc = Document::new();
    add_box(&mut doc, 0.0);
    let file = save(&doc, Target::ByContent, env(), None).unwrap();
    let (mut doc, src) = open(&file.export.bytes);
    for i in 0..4 {
        doc.set_tag_hidden(tag(&format!("Unused {i}")), false);
    }
    let o = doc.live_object_ids()[0];
    doc.add_node_tag(NodeId::Object(o), tag("Walls")).unwrap();
    let out = save_with_slot_limit(&doc, Target::ByContent, env(), Some(&src), 3).unwrap();
    let (back, _) = open(&out.export.bytes);
    assert_eq!(assigned(&back), assigned(&doc));
}
