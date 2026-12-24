// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no document a user keeps is built here).
#![allow(clippy::disallowed_methods)]

//! Saves over a file whose records Hew cannot name by a lasting id, or does
//! not read: a chain of saves to a release without persistent ids, unread
//! content of a group placed at any pose, and ids at the top of the range.

use kernel::*;
use skp_export::{SkpSource, Target, WriteEnv, save};
use skpwright::{Model, Owner, Release};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

fn file_env() -> skpwright::WriteEnv {
    skpwright::WriteEnv {
        unix_time: 1_800_000_000,
        seed: 3,
    }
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

fn write26(m: &Model) -> Vec<u8> {
    skpwright::Document::from_model_with(m, file_env())
        .unwrap()
        .write()
        .unwrap()
}

/// A 1 m box whose low corner is at (x0, 0, 0).
fn box_at(name: &str, x0: f64, width: f64) -> ImportNode {
    let p = Point3::new;
    let x1 = x0 + width;
    ImportNode::Mesh(MeshRecipe {
        name: name.to_string(),
        positions: vec![
            p(x0, 0., 0.),
            p(x1, 0., 0.),
            p(x1, 1., 0.),
            p(x0, 1., 0.),
            p(x0, 0., 1.),
            p(x1, 0., 1.),
            p(x1, 1., 1.),
            p(x0, 1., 1.),
        ],
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![NO_MATERIAL; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    })
}

fn group(name: &str, children: Vec<ImportNode>) -> ImportNode {
    ImportNode::Group {
        name: name.to_string(),
        children,
        tags: Vec::new(),
        hidden: false,
        locked: false,
        key: None,
    }
}

fn document(roots: Vec<ImportNode>) -> Document {
    let mut d = Document::new();
    d.ingest(
        ImportScene {
            materials: Vec::new(),
            defs: Vec::new(),
            roots,
            guides: Vec::new(),
            tags: Vec::new(),
            camera: None,
            scenes: Vec::new(),
            section: None,
            view_style: None,
            geo: None,
            extra: Default::default(),
        },
        Vec::new(),
    )
    .unwrap();
    d
}

/// The writer's own bytes for `d`, with Hew's record removed: a file of
/// SketchUp's own.
fn foreign_model(d: &Document) -> Model {
    let out = save(d, Target::ByContent, env(), None).unwrap();
    let mut m = Model::parse(&out.export.bytes).unwrap();
    for a in &mut m.dictionaries {
        if a.owner == Owner::Model {
            a.dictionaries.retain(|d| d.name != "hew");
        }
    }
    m
}

fn run_of(m: &Model, definition: &str) -> usize {
    let map = m
        .definitions
        .iter()
        .find(|d| d.name == definition)
        .unwrap_or_else(|| panic!("no definition {definition}"))
        .map_index;
    m.geometry.iter().position(|r| r.def_index == map).unwrap()
}

// ---- A chain of saves on a release that stores no persistent ids ----

/// Every live object by name with its x range in mm.
fn objects_by_name(doc: &Document) -> Vec<(String, i64, i64)> {
    let mut v: Vec<_> = doc
        .live_object_ids()
        .into_iter()
        .map(|o| {
            let ob = doc.object(o).unwrap();
            let xs: Vec<f64> = ob.vertices().iter().map(|(_, v)| v.position.x).collect();
            let lo = xs.iter().copied().fold(f64::MAX, f64::min);
            let hi = xs.iter().copied().fold(f64::MIN, f64::max);
            (
                doc.object_name(o).unwrap_or("").to_string(),
                (lo * 1e3).round() as i64,
                (hi * 1e3).round() as i64,
            )
        })
        .collect();
    v.sort();
    v
}

/// Groups G0..G3 of two boxes each, G0 copied twice more without Make Unique
/// (one shared definition), written for `release`.
fn copied_group_file(release: Release) -> Vec<u8> {
    let roots = (0..4)
        .map(|i| {
            let n = f64::from(i);
            group(
                &format!("G{i}"),
                vec![
                    box_at(&format!("A{i}"), 5.0 * n, 1.0 + 0.1 * n),
                    box_at(&format!("B{i}"), 5.0 * n + 3.0, 0.5 + 0.01 * n),
                ],
            )
        })
        .collect();
    let out = skp_export::export(&document(roots), Target::Release(release), env()).unwrap();
    let mut m = Model::parse(&out.bytes).unwrap();
    let root = m
        .geometry
        .iter()
        .position(|g| g.def_index.is_none())
        .unwrap();
    m.dictionaries.clear();
    let first = m.geometry[root].placed[0].clone();
    for k in 1..=2u32 {
        let mut copy = first.clone();
        copy.pid = 90_000 + k;
        copy.guid = String::new();
        copy.transform[10] += 400.0 * f64::from(k);
        m.geometry[root].placed.insert(k as usize, copy);
    }
    skpwright::StreamDocument::from_model_with(&m, release, file_env())
        .unwrap()
        .write()
}

const NO_PIDS: [Release; 3] = [Release::R2016, Release::R2013, Release::R8];

fn delete_first(doc: &mut Document, name: &str) {
    let g = doc
        .group_ids()
        .into_iter()
        .find(|&g| doc.group_name(g) == Some(name))
        .unwrap();
    doc.delete_node(NodeId::Group(g)).unwrap();
}

/// Every placement's GUID, sorted.
fn guids(bytes: &[u8]) -> Vec<String> {
    let m = Model::parse(bytes).unwrap();
    let mut v: Vec<String> = m
        .geometry
        .iter()
        .flat_map(|r| r.placed.iter().map(|p| p.guid.clone()))
        .collect();
    v.sort();
    v
}

#[test]
fn a_chain_of_edited_saves_to_an_old_release_follows_the_document() {
    for release in NO_PIDS {
        let target = Target::Release(release);
        let (mut doc, mut src) = open(&copied_group_file(release));
        // A copy, a group between others, then a member of what is left.
        for step in 0..4 {
            match step {
                0 => delete_first(&mut doc, "G0"),
                1 => delete_first(&mut doc, "G2"),
                2 => {
                    let o = doc
                        .live_object_ids()
                        .into_iter()
                        .find(|&o| doc.object_name(o) == Some("A3"))
                        .unwrap();
                    doc.transform_object(o, &Transform::translation(Vec3::new(0.0, 0.0, 2.0)))
                        .unwrap();
                }
                _ => {}
            }
            let saved = save(&doc, target, env(), Some(&src)).unwrap();
            assert_eq!(
                objects_by_name(&open(&saved.export.bytes).0),
                objects_by_name(&doc),
                "{release:?}: save {step}"
            );
            src = saved.source;
        }
    }
}

#[test]
fn a_file_first_written_for_an_old_release_keeps_its_records_when_saved_again() {
    let roots = (0..12)
        .map(|i| {
            let x = 5.0 * f64::from(i);
            group(
                &format!("G{i}"),
                vec![
                    box_at(&format!("A{i}"), x, 1.0),
                    box_at(&format!("B{i}"), x + 2.0, 1.0),
                ],
            )
        })
        .collect();
    let doc = document(roots);
    for release in NO_PIDS {
        let target = Target::Release(release);
        let one = save(&doc, target, env(), None).unwrap();
        let two = save(&doc, target, env(), Some(&one.source)).unwrap();
        assert_eq!(
            objects_by_name(&open(&two.export.bytes).0),
            objects_by_name(&doc)
        );
        assert_eq!(
            guids(&two.export.bytes),
            guids(&one.export.bytes),
            "{release:?}: every placement is still the file's own"
        );
    }
}

/// Points that tell a pose: its origin and the ends of its axes.
const BASIS: [[f64; 3]; 4] = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];

/// The world points of what Hew does not read, by kind.
fn unread(bytes: &[u8]) -> Vec<(&'static str, [f64; 3])> {
    type Pose = [[f64; 4]; 3];
    fn pose(t: &[f64; 13]) -> Pose {
        std::array::from_fn(|r| {
            [
                t[r * 3] / t[12],
                t[r * 3 + 1] / t[12],
                t[r * 3 + 2] / t[12],
                t[9 + r] * 0.0254 / t[12],
            ]
        })
    }
    fn at(w: &Pose, p: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|r| w[r][0] * p[0] + w[r][1] * p[1] + w[r][2] * p[2] + w[r][3])
    }
    fn then(w: &Pose, l: &Pose) -> Pose {
        std::array::from_fn(|r| {
            std::array::from_fn(|c| {
                (0..3).map(|k| w[r][k] * l[k][c]).sum::<f64>() + if c == 3 { w[r][3] } else { 0.0 }
            })
        })
    }
    fn walk(m: &Model, run: usize, w: &Pose, out: &mut Vec<(&'static str, [f64; 3])>) {
        let r = &m.geometry[run];
        for q in r.polylines.iter().flat_map(|l| &l.points_m) {
            out.push(("polyline", at(w, *q)));
        }
        for im in &r.images {
            let w = then(w, &pose(&im.transform));
            for q in BASIS {
                out.push(("image", at(&w, q)));
            }
        }
        for p in &r.placed {
            let w = then(w, &pose(&p.transform));
            let map = Some(p.defref as usize);
            let def = m.definitions.iter().find(|d| d.map_index == map).unwrap();
            let child = m.geometry.iter().position(|g| g.def_index == map).unwrap();
            if def.name == "Empty" {
                for q in BASIS {
                    out.push(("empty group", at(&w, q)));
                }
            }
            walk(m, child, &w, out);
        }
    }
    let m = Model::parse(bytes).unwrap();
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    let mut out = Vec::new();
    let id: Pose = std::array::from_fn(|r| std::array::from_fn(|c| f64::from(u8::from(r == c))));
    walk(&m, root, &id, &mut out);
    out
}

fn assert_same_places(
    after: &[(&'static str, [f64; 3])],
    before: &[(&'static str, [f64; 3])],
    what: &str,
) {
    assert_eq!(after.len(), before.len(), "{what}");
    for (kind, p) in before {
        assert!(
            after
                .iter()
                .any(|(k, q)| k == kind && (0..3).all(|i| (p[i] - q[i]).abs() < 1e-6)),
            "{what}: {kind} at {p:?} moved; now {after:?}"
        );
    }
}

/// Holder { box O, group Empty, group Inner } plus a
/// polyline and an image with no picture, Holder placed by `t`.
fn holder_file(t: [f64; 13]) -> Model {
    holder_model(t, false)
}

/// [`holder_file`], with Holder and a box Side in a component, placed twice,
/// when `in_component`.
fn holder_model(t: [f64; 13], in_component: bool) -> Model {
    let mut d = document(vec![group(
        "Holder",
        vec![
            box_at("O", 20.0, 1.0),
            box_at("Empty", 40.0, 1.0),
            group(
                "Inner",
                vec![box_at("I", 30.0, 1.0), box_at("J", 33.0, 1.0)],
            ),
        ],
    )]);
    if in_component {
        let NodeId::Group(holder) = d.top_level_nodes()[0] else {
            unreachable!()
        };
        add_box(&mut d, 90.0);
        let nodes = d.top_level_nodes();
        assert!(nodes.contains(&NodeId::Group(holder)) && nodes.len() == 2);
        let (def, _, _) = d.make_component(&nodes).unwrap();
        d.place_instance(def, Transform::translation(Vec3::new(3.0, 60.0, 1.0)))
            .unwrap();
    }
    let mut m = foreign_model(&d);
    // A group holding nothing: no open reads it.
    let empty = run_of(&m, "Empty");
    m.geometry[empty].mesh = Default::default();

    let map = 1 + m
        .definitions
        .iter()
        .filter_map(|d| d.map_index)
        .max()
        .unwrap();
    m.definitions.push(skpwright::Definition {
        name: "Picture".into(),
        kind: skpwright::DefinitionKind::Image,
        map_index: Some(map),
        ..Default::default()
    });
    m.definition_links
        .push((map as u32, m.definitions.len() - 1));
    m.geometry.push(skpwright::GeometryRun {
        def_index: Some(map),
        ..Default::default()
    });

    let holder = run_of(&m, "Holder");
    m.geometry[holder].polylines.push(skpwright::Polyline {
        pid: 900_001,
        points_m: vec![[10., 0., 0.], [11., 0., 0.], [11., 1., 0.5]],
        ..Default::default()
    });
    m.geometry[holder].images.push(skpwright::ImagePlacement {
        pid: 900_002,
        defref: map as u32,
        transform: [0., -2., 0., 2., 0., 0., 0., 0., 2., 100., 200., 300., 1.],
        hidden: false,
        layer: 0,
        casts_shadows: false,
        receives_shadows: true,
    });
    let holder_map = m.geometry[holder].def_index.unwrap() as u32;
    for r in &mut m.geometry {
        for p in r.placed.iter_mut().filter(|p| p.defref == holder_map) {
            p.transform = t;
        }
    }
    m
}

#[test]
fn unread_content_of_a_group_stays_put_at_any_pose() {
    let (s, c) = 0.5_f64.sin_cos();
    let poses = [
        (
            "moved",
            [1., 0., 0., 0., 1., 0., 0., 0., 1., 4000., 50., -7., 1.],
        ),
        (
            "turned",
            [c, -s, 0., s, c, 0., 0., 0., 1., 40., 50., 60., 1.],
        ),
        (
            "scaled",
            [2., 0., 0., 0., 3., 0., 0., 0., 0.5, 40., 0., 0., 1.],
        ),
        (
            "turned, scaled and mirrored",
            [
                -2. * c,
                -s,
                0.,
                -2. * s,
                c,
                0.,
                0.,
                0.,
                1.5,
                40.,
                50.,
                60.,
                1.,
            ],
        ),
        (
            "scaled by its weight",
            [1., 0., 0., 0., 1., 0., 0., 0., 1., 40., 50., 60., 0.5],
        ),
    ];
    for (what, t) in poses {
        let m = holder_file(t);
        let files = [
            (Target::ByContent, write26(&m)),
            (
                Target::Release(Release::R2016),
                skpwright::StreamDocument::from_model_with(&m, Release::R2016, file_env())
                    .unwrap()
                    .write(),
            ),
        ];
        for (target, bytes) in files {
            let what = format!("{what}, {target:?}");
            let before = unread(&bytes);
            for kind in ["polyline", "image", "empty group"] {
                assert!(before.iter().any(|b| b.0 == kind), "{what}: no {kind}");
            }
            let (mut doc, src) = open(&bytes);
            assert_eq!(
                doc.live_object_ids().len(),
                3,
                "{what}: the solids are read"
            );
            assert!(doc.instance_ids().is_empty(), "{what}: the image is unread");
            let holder = doc
                .group_ids()
                .into_iter()
                .find(|&g| doc.group_name(g) == Some("Holder"))
                .unwrap();
            doc.set_node_name(NodeId::Group(holder), Some("Renamed".into()))
                .unwrap();
            let one = save(&doc, target, env(), Some(&src)).unwrap();
            assert_same_places(&unread(&one.export.bytes), &before, &what);
            // Again, now from the identity, on what the first save recorded.
            doc.transform_group(holder, &Transform::translation(Vec3::new(0., 0., 1.)))
                .unwrap();
            let two = save(&doc, target, env(), Some(&one.source)).unwrap();
            assert_same_places(&unread(&two.export.bytes), &before, &what);
            assert_eq!(
                objects_by_name(&open(&two.export.bytes).0),
                objects_by_name(&doc),
                "{what}"
            );
        }
    }
}

/// The component's group Holder.
fn holder_in_component(doc: &Document) -> kernel::GroupId {
    let def = doc.component_ids()[0];
    let groups = doc.def_member_nodes(def).unwrap();
    groups
        .into_iter()
        .find_map(|n| match n {
            NodeId::Group(g) if doc.group_name(g) == Some("Holder") => Some(g),
            _ => None,
        })
        .expect("the group is in the component")
}

#[test]
fn unread_content_of_a_group_in_a_component_stays_put() {
    let (s, c) = 0.5_f64.sin_cos();
    let poses = [
        [1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0., 1.],
        [c, -2. * s, 0., s, 2. * c, 0., 0., 0., 1., 40., 50., 60., 1.],
    ];
    for t in poses {
        let m = holder_model(t, true);
        for target in [Target::ByContent, Target::Release(Release::R2016)] {
            let bytes = match target {
                Target::Release(r) => skpwright::StreamDocument::from_model_with(&m, r, file_env())
                    .unwrap()
                    .write(),
                _ => write26(&m),
            };
            let what = format!("{t:?}, {target:?}");
            let before = unread(&bytes);
            assert_eq!(before.len(), 2 * (3 + 4 + 4), "{what}: each placement's");
            let (mut doc, src) = open(&bytes);
            let holder = holder_in_component(&doc);
            doc.set_node_name(NodeId::Group(holder), Some("Renamed".into()))
                .unwrap();
            let one = save(&doc, target, env(), Some(&src)).unwrap();
            assert_same_places(&unread(&one.export.bytes), &before, &what);
            assert!(
                !left_behind(&one.export.simplified),
                "{what}: nothing moved: {:?}",
                one.export.simplified
            );
            doc.set_node_name(NodeId::Group(holder), Some("Again".into()))
                .unwrap();
            let two = save(&doc, target, env(), Some(&one.source)).unwrap();
            assert_same_places(&unread(&two.export.bytes), &before, &what);
            assert_eq!(
                objects_by_name(&open(&two.export.bytes).0),
                objects_by_name(&doc),
                "{what}"
            );
        }
    }
}

#[test]
fn unread_content_of_a_group_made_a_component_stays_put() {
    let t = [0., -1., 0., 1., 0., 0., 0., 0., 1., 40., 50., 60., 1.];
    let bytes = write26(&holder_file(t));
    let before = unread(&bytes);
    let (mut doc, src) = open(&bytes);
    let holder = doc.top_level_nodes()[0];
    doc.make_component(&[holder]).unwrap();
    let out = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    assert_same_places(&unread(&out.export.bytes), &before, "made a component");
}

fn left_behind(notes: &[String]) -> bool {
    notes
        .iter()
        .any(|n| n.contains("in a moved or edited group"))
}

#[test]
fn a_save_says_when_a_moved_group_leaves_unread_content_behind() {
    let t = [1., 0., 0., 0., 1., 0., 0., 0., 1., 400., 50., 0., 1.];
    let bytes = write26(&holder_file(t));
    let up = Transform::translation(Vec3::new(0., 0., 1.));
    type Edit = fn(&mut Document, kernel::GroupId, &Transform);
    let edits: [(&str, bool, Edit); 4] = [
        ("moved", true, |d, g, up| {
            d.transform_group(g, up).unwrap();
        }),
        ("renamed", false, |d, g, _| {
            d.set_node_name(NodeId::Group(g), Some("New".into()))
                .unwrap();
        }),
        ("one member moved", false, |d, _, up| {
            let o = d.live_object_ids()[0];
            d.transform_object(o, up).unwrap();
        }),
        ("every member painted", false, |d, _, _| {
            let red = d.add_material(Material::solid("Red", Rgba8::rgb(200, 0, 0)));
            for o in d.live_object_ids() {
                d.set_object_material(o, Some(red)).unwrap();
                let f = d.object(o).unwrap().faces().keys().next().unwrap();
                d.paint_face(o, f, Some(red)).unwrap();
            }
        }),
    ];
    for (what, noted, edit) in edits {
        let (mut doc, src) = open(&bytes);
        let holder = doc
            .group_ids()
            .into_iter()
            .find(|&g| doc.group_name(g) == Some("Holder"))
            .unwrap();
        edit(&mut doc, holder, &up);
        let out = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
        let notes = &out.export.simplified;
        assert_eq!(left_behind(notes), noted, "{what}: {notes:?}");
        // Saved again unmoved, there is nothing to say.
        let again = save(&doc, Target::ByContent, env(), Some(&out.source)).unwrap();
        assert!(!left_behind(&again.export.simplified), "{what}, again");
    }
}

// ---- Annotations ----

fn texts(doc: &Document) -> Vec<String> {
    let mut v: Vec<String> = doc
        .annotations()
        .into_iter()
        .filter_map(|(_, a, _)| match a {
            Annotation::LeaderText { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    v.sort();
    v
}

#[test]
fn a_text_edited_after_a_save_to_an_old_release_is_not_doubled() {
    for release in [Release::R2016, Release::R2013, Release::R2017] {
        let target = Target::Release(release);
        let mut m = Model::parse(&copied_group_file(release)).unwrap();
        for i in 0..3 {
            m.texts.push(skpwright::Text {
                content: format!("note {i}"),
                anchor: skpwright::Anchor {
                    kind: 1,
                    point_m: [f64::from(i), 0.0, 3.0],
                    ..Default::default()
                },
                leader: skpwright::Leader::Pushpin,
                leader_offset: [0.0, 0.1, 0.1],
                ..Default::default()
            });
        }
        let bytes = skpwright::StreamDocument::from_model_with(&m, release, file_env())
            .unwrap()
            .write();
        let (mut doc, src) = open(&bytes);
        assert_eq!(texts(&doc), ["note 0", "note 1", "note 2"]);
        delete_first(&mut doc, "G0");
        let one = save(&doc, target, env(), Some(&src)).unwrap();
        let (id, mut a) = doc
            .annotations()
            .into_iter()
            .find_map(|(id, a, _)| match &a {
                Annotation::LeaderText { text, .. } if text == "note 1" => Some((id, a)),
                _ => None,
            })
            .unwrap();
        if let Annotation::LeaderText { text, .. } = &mut a {
            *text = "changed".into();
        }
        doc.update_annotation(id, a).unwrap();
        let two = save(&doc, target, env(), Some(&one.source)).unwrap();
        assert_eq!(
            texts(&open(&two.export.bytes).0),
            ["changed", "note 0", "note 2"],
            "{release:?}"
        );
    }
}

/// Texts that say the same, written to a release and saved again, are each
/// there once, whatever that release keeps beside them.
#[test]
fn texts_are_not_doubled_by_a_second_save_to_any_old_release() {
    for release in Release::ALL {
        if release >= Release::R2017 {
            continue;
        }
        let target = Target::Release(release);
        let mut doc = document(vec![box_at("A", 0.0, 1.0)]);
        for x in 0..3 {
            doc.add_leader_text(
                Anchor {
                    node: None,
                    point: Point3::new(f64::from(x), 0.0, 2.0),
                },
                Vec3::new(0.0, 0.1, 0.1),
                "same".into(),
            )
            .unwrap();
        }
        let one = save(&doc, target, env(), None).unwrap();
        let first = Model::parse(&one.export.bytes).unwrap().texts.len();
        let two = save(&doc, target, env(), Some(&one.source)).unwrap();
        let second = Model::parse(&two.export.bytes).unwrap().texts.len();
        assert_eq!((first, second), (3, 3), "{release:?}");
    }
}

// ---- Ids at the top of the range ----

fn add_box(doc: &mut Document, x: f64) {
    let up = Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let s = doc.add_sketch(up);
    let c = [(x, 0.0), (x + 1.0, 0.0), (x + 1.0, 1.0), (x, 1.0)];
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
}

const TOP: u32 = u32::MAX - 1000;

#[test]
fn an_id_at_the_top_of_the_range_leaves_room_for_what_a_save_adds() {
    let d = document(vec![
        group("G", vec![box_at("A", 0.0, 1.0), box_at("B", 3.0, 1.0)]),
        group("H", vec![box_at("C", 6.0, 1.0), box_at("D", 9.0, 1.0)]),
    ]);
    for target in [Target::Release(Release::R2017), Target::ByContent] {
        let mut m = foreign_model(&d);
        // The top of the range, on a placement a scene hides and another.
        let root = m
            .geometry
            .iter()
            .position(|r| r.def_index.is_none())
            .unwrap();
        let g = m.geometry[root].placed[1].pid;
        m.geometry[root].placed[1].pid = TOP;
        for i in m.instances.iter_mut().filter(|i| i.pid == g) {
            i.pid = TOP;
        }
        m.geometry[root].placed[0].pid = TOP - 1;
        m.scenes.push(skpwright::Scene {
            name: "S".into(),
            hidden_entities: vec![TOP],
            saved: skpwright::SceneProperties(skpwright::SceneProperties::HIDDEN_GEOMETRY),
            ..Default::default()
        });
        // (The writers number on from the highest id, so the fixture leaves
        // them a little room.)
        let bytes = write26(&m);
        let held = Model::parse(&bytes).unwrap();
        assert!(
            held.geometry
                .iter()
                .any(|r| r.placed.iter().any(|p| p.pid == TOP)),
            "the file holds the id"
        );
        let (mut doc, src) = open(&bytes);
        assert_eq!(doc.live_object_ids().len(), 4);
        let moved = doc.live_object_ids()[0];
        doc.transform_object(moved, &Transform::translation(Vec3::new(0.0, 0.0, 2.0)))
            .unwrap();
        add_box(&mut doc, 20.0);
        let mut source = src;
        for round in 0..2 {
            let saved = save(&doc, target, env(), Some(&source)).unwrap();
            let m = Model::parse(&saved.export.bytes).unwrap();
            let pids: Vec<u32> = m
                .geometry
                .iter()
                .flat_map(|r| {
                    r.placed
                        .iter()
                        .map(|p| p.pid)
                        .chain(r.mesh.edges.iter().map(|e| e.pid))
                        .chain(r.mesh.faces.iter().map(|f| f.pid))
                })
                .collect();
            let unique: std::collections::BTreeSet<u32> = pids.iter().copied().collect();
            assert!(!unique.contains(&0), "{target:?}: a zero id, save {round}");
            assert_eq!(unique.len(), pids.len(), "{target:?}: save {round}");
            let root = m.geometry.iter().find(|r| r.def_index.is_none()).unwrap();
            let scene = m.scenes.iter().find(|s| s.name == "S").unwrap();
            assert_eq!(scene.hidden_entities.len(), 1, "{target:?}: save {round}");
            assert!(
                root.placed
                    .iter()
                    .any(|p| p.pid == scene.hidden_entities[0]),
                "{target:?}: the scene still names its group, save {round}"
            );
            assert_eq!(
                objects_by_name(&open(&saved.export.bytes).0),
                objects_by_name(&doc),
                "{target:?}: save {round}"
            );
            source = saved.source;
        }
    }
}
