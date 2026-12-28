// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no document a user keeps is built here).
#![allow(clippy::disallowed_methods)]

//! Lines drawn on a solid are written inside its group and come back as the
//! solid's own, exactly as they were.

use kernel::*;
use skp_export::{SkpSource, Target, WriteEnv, export, save};
use skpwright::{Model, Owner, Release, Value};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

const TARGETS: [Target; 3] = [
    Target::ByContent,
    Target::Release(Release::R2017),
    Target::Release(Release::R8),
];

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

/// A unit cube with its low corner at (x, 0, 0).
fn add_box(doc: &mut Document, x: f64, name: &str) -> ObjectId {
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
    let o = doc.extrude_region(s, r, 1.0).unwrap().0;
    doc.set_node_name(NodeId::Object(o), Some(name.into()))
        .unwrap();
    o
}

fn top() -> Plane {
    Plane::from_point_normal(p(0., 0., 1.), Vec3::new(0., 0., 1.)).unwrap()
}

/// Lines on the top of `o`, through the drawing tools' own gesture.
fn draw_on(doc: &mut Document, o: ObjectId, lines: &[[Point3; 2]]) -> SketchId {
    doc.begin_draft(top(), None, &[o], "Line").unwrap();
    for [a, b] in lines {
        doc.draft_sketch_mut().unwrap().add_segment(*a, *b).unwrap();
    }
    let s = doc.end_draft().unwrap().0.sketches[0];
    assert_eq!(doc.sketch_owner_object(s), Some(o));
    s
}

/// A drawing built directly and given to `o`.
fn give(doc: &mut Document, o: ObjectId, build: impl FnOnce(&mut Sketch)) -> SketchId {
    let s = doc.add_sketch(top());
    doc.begin_sketch_gesture(s).unwrap();
    build(doc.sketch_mut(s).unwrap());
    doc.end_sketch_gesture(s).unwrap();
    doc.set_sketch_object_owner(s, Some(o)).unwrap();
    s
}

fn ring(sk: &mut Sketch, kind: SketchCurveKind, c: Point3, r: f64, n: usize) {
    let geom = CurveGeom {
        center: c,
        radius: r,
    };
    sk.begin_curve_with_kind(geom, kind).unwrap();
    let at = |i: usize| {
        let t = std::f64::consts::TAU * (i % n) as f64 / n as f64;
        p(c.x + r * t.cos(), c.y + r * t.sin(), c.z)
    };
    for i in 0..n {
        sk.add_segment(at(i), at(i + 1)).unwrap();
    }
    sk.end_curve();
}

/// All a document says about the drawing solids own, whatever order it is
/// held in: one line per drawing. Positions to a hundredth of a nanometer.
fn drawing(d: &Document) -> Vec<String> {
    let at = |v: Point3| [v.x, v.y, v.z].map(|c| (c * 1e11).round() as i64);
    let in_defs = d
        .component_ids()
        .into_iter()
        .flat_map(|c| d.def_member_sketches(c).unwrap_or_default());
    let mut out: Vec<String> = d
        .sketch_ids()
        .into_iter()
        .chain(in_defs)
        .map(|s| {
            let sk = d.sketch(s).unwrap();
            let owner = d
                .sketch_owner_object(s)
                .map(|o| d.object_name(o).unwrap_or("").to_string());
            let seg = |e: &SketchEdge| {
                let mut ends = [
                    at(sk.vertices()[e.from].position),
                    at(sk.vertices()[e.to].position),
                ];
                ends.sort();
                ends
            };
            let mut plain = Vec::new();
            let mut curves = std::collections::BTreeMap::new();
            for e in sk.edges().values() {
                match e.curve {
                    Some(c) => curves.entry(c).or_insert_with(Vec::new).push(seg(e)),
                    None => plain.push(seg(e)),
                }
            }
            plain.sort();
            let mut curves: Vec<String> = curves
                .into_iter()
                .map(|(c, mut m)| {
                    m.sort();
                    let a = sk.curve_analytic(c).map(|a| {
                        let r = (a.geom.radius * 1e11).round() as i64;
                        (at(a.geom.center), r, a.kind)
                    });
                    format!("{m:?} {a:?}")
                })
                .collect();
            curves.sort();
            let mut faced: Vec<Vec<[i64; 3]>> = sk
                .regions()
                .values()
                .filter(|r| !r.faceless)
                .map(|r| {
                    let mut ring: Vec<_> = r
                        .outer
                        .iter()
                        .map(|&v| at(sk.vertices()[v].position))
                        .collect();
                    ring.sort();
                    ring
                })
                .collect();
            faced.sort();
            format!(
                "{owner:?} group {:?} def {} n {:?} tags {:?} imported {} lines {plain:?} curves {curves:?} faces {faced:?}",
                d.sketch_owner_group(s).is_some(),
                d.sketch_owner_component(s).is_some(),
                at(p(0., 0., 0.) + sk.plane().normal()),
                d.sketch_tags(s),
                d.sketch_is_imported(s),
            )
        })
        .collect();
    out.sort();
    out
}

fn open(bytes: &[u8]) -> (Document, SkpSource) {
    let out = skp_import::import(bytes).expect("imports");
    let prov = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc
        .ingest(out.scene, out.textures_missing)
        .expect("ingests");
    assert!(report.skipped.is_empty(), "something was skipped");
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &prov, &report);
    (doc, src)
}

/// `doc` through each kind of file, then saved back over it: unchanged, and
/// with the solids' drawing rewritten (one more line on each).
fn survives(doc: &Document) {
    let before = drawing(doc);
    assert!(before.iter().any(|s| s.starts_with("Some")), "{before:#?}");
    let solids = |d: &Document| {
        d.live_object_ids()
            .iter()
            .filter(|&&o| d.object(o).unwrap().watertight() == WatertightState::Watertight)
            .count()
    };
    for target in TARGETS {
        let file = export(doc, target, env()).unwrap().bytes;
        let (back, src) = open(&file);
        assert_eq!(drawing(&back), before, "{target:?}");
        assert_eq!(solids(&back), solids(doc), "{target:?}");
        assert_eq!(back.group_ids().len(), doc.group_ids().len(), "{target:?}");

        // Saved back as it is.
        let again = save(&back, target, env(), Some(&src)).unwrap();
        let (twice, src) = open(&again.export.bytes);
        assert_eq!(drawing(&twice), before, "{target:?} saved back");

        // And with one more line on each solid that has some.
        let mut edited = twice;
        let owned: Vec<SketchId> = edited
            .sketch_ids()
            .into_iter()
            .filter(|&s| edited.sketch_owner_object(s).is_some())
            .collect();
        for s in owned {
            edited.begin_sketch_gesture(s).unwrap();
            edited
                .sketch_mut(s)
                .unwrap()
                .add_segment(p(0.9, 0.9, 1.), p(0.95, 0.8, 1.))
                .unwrap();
            edited.end_sketch_gesture(s).unwrap();
        }
        let now = drawing(&edited);
        let out = save(&edited, target, env(), Some(&src)).unwrap();
        let (last, _) = open(&out.export.bytes);
        assert_eq!(drawing(&last), now, "{target:?} edited and saved back");
        assert_eq!(solids(&last), solids(doc), "{target:?}");
    }
}

const LINE: [[Point3; 2]; 2] = [
    [Point3::new(0.25, 0.25, 1.), Point3::new(0.75, 0.6, 1.)],
    [Point3::new(0.75, 0.6, 1.), Point3::new(0.3, 0.8, 1.)],
];

#[test]
fn a_line_on_a_solid_at_the_top_level() {
    let mut d = Document::new();
    let o = add_box(&mut d, 0., "Box");
    draw_on(&mut d, o, &LINE);
    survives(&d);
}

#[test]
fn a_line_on_a_solid_in_a_group_beside_free_drawing_and_the_groups_own() {
    let mut d = Document::new();
    let o = add_box(&mut d, 0., "Box");
    let other = add_box(&mut d, 3., "Other");
    d.group_nodes(&[NodeId::Object(o), NodeId::Object(other)])
        .unwrap();
    draw_on(&mut d, o, &LINE);
    let s = d.add_sketch(top());
    d.sketch_mut(s)
        .unwrap()
        .add_segment(p(5., 5., 1.), p(6., 5., 1.))
        .unwrap();
    survives(&d);
}

#[test]
fn a_line_on_the_solid_of_a_component() {
    let mut d = Document::new();
    let o = add_box(&mut d, 0., "Box");
    draw_on(&mut d, o, &LINE);
    d.make_component(&[NodeId::Object(o)]).unwrap();
    survives(&d);
}

#[test]
fn a_circle_a_polygon_a_face_and_an_edge_along_the_solids_own() {
    let mut d = Document::new();
    let o = add_box(&mut d, 0., "Box");
    give(&mut d, o, |sk| {
        ring(sk, SketchCurveKind::Circle, p(0.3, 0.3, 1.), 0.1, 24);
        ring(sk, SketchCurveKind::Polygon, p(0.7, 0.3, 1.), 0.1, 6);
        // Exactly on an edge of the top face.
        sk.add_segment(p(0., 0., 1.), p(1., 0., 1.)).unwrap();
    });
    // A second drawing on the same face, sharing a line with nothing.
    give(&mut d, o, |sk| {
        sk.add_segment(p(0.2, 0.8, 1.), p(0.4, 0.9, 1.)).unwrap();
    });
    survives(&d);
}

/// (Only an import tags a drawing.)
#[test]
fn a_tagged_drawing_keeps_its_tags() {
    let c: Vec<Point3> = (0..8)
        .map(|i| {
            let b = |k: usize| f64::from(u8::from(i >> k & 1 == 1));
            p(b(0), b(1), b(2))
        })
        .collect();
    let mesh = || MeshRecipe {
        name: "Box".into(),
        positions: c.clone(),
        faces: vec![
            vec![0, 2, 3, 1],
            vec![4, 5, 7, 6],
            vec![0, 1, 5, 4],
            vec![1, 3, 7, 5],
            vec![3, 2, 6, 7],
            vec![2, 0, 4, 6],
        ],
        face_materials: vec![NO_MATERIAL; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra: MeshExtra {
            key: Some(9),
            ..Default::default()
        },
    };
    for tags in [
        vec![vec!["Marks".to_string()]],
        vec![vec!["Marks".to_string()], vec!["Cuts".to_string()]],
    ] {
        let mut d = Document::new();
        d.ingest(
            ImportScene {
                materials: Vec::new(),
                defs: Vec::new(),
                roots: vec![ImportNode::Mesh(mesh())],
                guides: Vec::new(),
                tags: tags
                    .iter()
                    .map(|t| ImportTag {
                        path: t.clone(),
                        hidden: false,
                    })
                    .collect(),
                camera: None,
                scenes: Vec::new(),
                section: None,
                view_style: None,
                geo: None,
                extra: ImportSceneExtra {
                    sketches: vec![ImportSketch {
                        plane: top(),
                        def: None,
                        group: Some(9),
                        segments: LINE.to_vec(),
                        curves: Vec::new(),
                        filled: Vec::new(),
                        tags,
                        imported: false,
                    }],
                    native: true,
                    ..Default::default()
                },
            },
            Vec::new(),
        )
        .unwrap();
        assert!(d.sketch_owner_object(d.sketch_ids()[0]).is_some());
        survives(&d);
    }
}

#[test]
fn the_line_is_in_the_list_that_holds_the_solids_faces() {
    let mut d = Document::new();
    let o = add_box(&mut d, 0., "Box");
    d.group_nodes(&[NodeId::Object(o)]).unwrap();
    draw_on(&mut d, o, &LINE[..1]);
    let m = Model::parse(&export(&d, TARGETS[1], env()).unwrap().bytes).unwrap();
    let edges: Vec<(usize, usize)> = m
        .geometry
        .iter()
        .map(|r| (r.mesh.faces.len(), r.mesh.edges.len()))
        .filter(|&(_, e)| e > 0)
        .collect();
    assert_eq!(edges, [(6, 13)]);
}

/// A SketchUp file with no `hew` record: the lines are the group's own.
#[test]
fn without_hews_record_the_line_is_a_line_of_the_group() {
    let mut d = Document::new();
    let o = add_box(&mut d, 0., "Box");
    draw_on(&mut d, o, &LINE);
    let mut m = Model::parse(&export(&d, TARGETS[1], env()).unwrap().bytes).unwrap();
    for a in &mut m.dictionaries {
        if a.owner == Owner::Model {
            a.dictionaries.retain(|d| d.name != "hew");
        }
    }
    let (bytes, _) = m.to_release_with(Release::R2017, env()).unwrap();
    let (back, _) = open(&bytes);
    let s = back.sketch_ids()[0];
    assert!(back.sketch_owner_object(s).is_none());
    assert!(back.sketch_owner_group(s).is_some());
}

/// A record that does not hold up is ignored, never trusted.
#[test]
fn a_damaged_record_leaves_the_lines_to_the_group() {
    let mut d = Document::new();
    let o = add_box(&mut d, 0., "Box");
    draw_on(&mut d, o, &LINE);
    let file = export(&d, TARGETS[1], env()).unwrap().bytes;
    let wrong = [
        Value::Nil,
        Value::Array(vec![Value::Nil]),
        Value::Array(vec![]),
        Value::Array(vec![Value::Int(7), Value::Int(-1)]),
    ];
    for on_edges in [false, true] {
        for bad in &wrong {
            let mut m = Model::parse(&file).unwrap();
            for a in &mut m.dictionaries {
                if matches!(a.owner, Owner::Edge(..)) != on_edges {
                    continue;
                }
                for (k, v) in a.dictionaries.iter_mut().flat_map(|d| &mut d.entries) {
                    if k == "drawing" {
                        *v = bad.clone();
                    }
                }
            }
            let (bytes, _) = m.to_release_with(Release::R2017, env()).unwrap();
            let (back, _) = open(&bytes);
            let lines: usize = back
                .sketch_ids()
                .iter()
                .map(|&s| back.sketch(s).unwrap().edges().len())
                .sum();
            assert_eq!(lines, 2, "{bad:?} on edges: {on_edges}");
            assert_eq!(back.live_object_ids().len(), 1);
        }
    }
}

/// A group copied in SketchUp shares its definition: each copy's solid gets
/// its own lines.
#[test]
fn each_copy_of_a_group_in_sketchup_keeps_its_own_lines() {
    let mut d = Document::new();
    let o = add_box(&mut d, 0., "Box");
    let other = add_box(&mut d, 3., "Other");
    d.group_nodes(&[NodeId::Object(o), NodeId::Object(other)])
        .unwrap();
    draw_on(&mut d, o, &LINE);
    let mut m = Model::parse(&export(&d, TARGETS[1], env()).unwrap().bytes).unwrap();
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    let mut copy = m.geometry[root].placed[0].clone();
    copy.pid = 700_001;
    copy.transform[10] += 5.0 / 0.0254; // inches
    m.geometry[root].placed.push(copy);
    let (bytes, _) = m.to_release_with(Release::R2017, env()).unwrap();
    let (back, src) = open(&bytes);
    let check = |d: &Document| {
        let mut owners: Vec<(ObjectId, f64)> = d
            .sketch_ids()
            .into_iter()
            .map(|s| {
                let o = d.sketch_owner_object(s).expect("a solid owns it");
                let y = |ps: &mut dyn Iterator<Item = Point3>| ps.map(|p| p.y).fold(1e9, f64::min);
                let line = y(&mut d.sketch(s).unwrap().vertices().values().map(|v| v.position));
                let solid = y(&mut d.object(o).unwrap().vertices().values().map(|v| v.position));
                assert!((line - solid - 0.25).abs() < 1e-9, "{line} on {solid}");
                (o, solid)
            })
            .collect();
        owners.sort_by(|a, b| a.1.total_cmp(&b.1));
        assert_eq!(owners.len(), 2);
        assert_ne!(owners[0].0, owners[1].0);
    };
    check(&back);
    let out = save(&back, TARGETS[1], env(), Some(&src)).unwrap();
    check(&open(&out.export.bytes).0);
}

/// Loose geometry has no group of its own to hold a line: the solid is
/// written as a group once something is drawn on it.
#[test]
fn a_line_on_a_solid_read_from_loose_geometry_is_saved_with_it() {
    let mut d = Document::new();
    add_box(&mut d, 0., "Box");
    let mut m = Model::parse(&export(&d, TARGETS[1], env()).unwrap().bytes).unwrap();
    m.dictionaries.clear();
    let from = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_some() && !r.mesh.faces.is_empty())
        .unwrap();
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    m.geometry[root].mesh = m.geometry[from].mesh.clone();
    m.geometry[root].placed.clear();
    let (bytes, _) = m.to_release_with(Release::R2017, env()).unwrap();
    let (mut back, src) = open(&bytes);
    let o = back.live_object_ids()[0];
    draw_on(&mut back, o, &LINE);
    let now = drawing(&back);
    let out = save(&back, TARGETS[1], env(), Some(&src)).unwrap();
    let (last, _) = open(&out.export.bytes);
    assert_eq!(drawing(&last), now);
    assert_eq!(last.live_object_ids().len(), 1);
}
