// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no document a user keeps is built here).
#![allow(clippy::disallowed_methods)]

//! Saving back over an opened `.skp` keeps every part of it where it was.

use kernel::*;
use skp_export::{SkpSource, Target, WriteEnv, save};
use skpwright::{Attributes, Dictionary, MeshEdge, Model, Owner, Release, Value};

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

// ---- A second save on a release that stores no persistent ids ----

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

// SKP-1: the source a save hands back records ids the written file does not
// hold, so the next save puts another group's records in a group's place.
#[test]
fn a_second_save_to_an_old_release_leaves_every_group_as_the_document_has_it() {
    for release in [Release::R2016, Release::R2013, Release::R8] {
        let target = Target::Release(release);
        let (mut doc, src) = open(&copied_group_file(release));
        let copy = doc
            .group_ids()
            .into_iter()
            .filter(|&g| doc.group_name(g) == Some("G0"))
            .nth(1)
            .unwrap();
        doc.delete_node(NodeId::Group(copy)).unwrap();
        let want = objects_by_name(&doc);

        let one = save(&doc, target, env(), Some(&src)).unwrap();
        assert_eq!(
            objects_by_name(&open(&one.export.bytes).0),
            want,
            "{release:?}: first save"
        );
        // Nothing changes before the second save.
        let two = save(&doc, target, env(), Some(&one.source)).unwrap();
        assert_eq!(
            objects_by_name(&open(&two.export.bytes).0),
            want,
            "{release:?}: second save"
        );
    }
}

// ---- Content Hew does not read, in a placed group ----

/// Holder { box O, box Direct (a face crossing itself, left out on open),
/// group Inner } plus a polyline, Holder placed 100 m along x.
fn posed_holder_file() -> Vec<u8> {
    let d = document(vec![group(
        "Holder",
        vec![
            box_at("O", 20.0, 1.0),
            box_at("Direct", 40.0, 1.0),
            group(
                "Inner",
                vec![box_at("I", 30.0, 1.0), box_at("J", 33.0, 1.0)],
            ),
        ],
    )]);
    let mut m = foreign_model(&d);
    let direct = run_of(&m, "Direct");
    let mesh = &mut m.geometry[direct].mesh;
    let ring = mesh.faces[0].outer.clone();
    mesh.vertices.swap(ring[0] as usize, ring[1] as usize);
    mesh.vertices[ring[2] as usize][2] += 0.2;
    mesh.vertices_in.clear();

    let holder = run_of(&m, "Holder");
    m.geometry[holder].polylines.push(skpwright::Polyline {
        pid: 900_001,
        points_m: vec![[10., 0., 0.], [11., 0., 0.], [11., 1., 0.5]],
        ..Default::default()
    });
    let holder_map = m.geometry[holder].def_index.unwrap() as u32;
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    for p in &mut m.geometry[root].placed {
        if p.defref == holder_map {
            p.transform[9] += 100.0 / 0.0254;
        }
    }
    write26(&m)
}

/// World x (mm) of the left-out part and of every polyline's first point.
fn unread_positions(bytes: &[u8]) -> Vec<(&'static str, i64)> {
    fn walk(m: &Model, run: usize, x: f64, out: &mut Vec<(&'static str, i64)>) {
        let r = &m.geometry[run];
        for line in &r.polylines {
            out.push(("polyline", ((line.points_m[0][0] + x) * 1e3).round() as i64));
        }
        for p in &r.placed {
            let at = x + p.transform[9] * 0.0254;
            let def = m
                .definitions
                .iter()
                .find(|d| d.map_index == Some(p.defref as usize))
                .unwrap();
            let child = m
                .geometry
                .iter()
                .position(|g| g.def_index == Some(p.defref as usize))
                .unwrap();
            if def.name == "Direct" {
                let low = m.geometry[child]
                    .mesh
                    .vertices
                    .iter()
                    .map(|v| v[0])
                    .fold(f64::MAX, f64::min);
                out.push(("left-out part", ((low + at) * 1e3).round() as i64));
            }
            walk(m, child, at, out);
        }
    }
    let m = Model::parse(bytes).unwrap();
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    let mut out = Vec::new();
    walk(&m, root, 0.0, &mut out);
    out.sort();
    out
}

// SKP-2: the rewritten group is placed at identity, but what Hew did not read
// keeps its group-local coordinates.
#[test]
fn renaming_a_placed_group_leaves_its_unread_content_where_it_was() {
    let bytes = posed_holder_file();
    let before = unread_positions(&bytes);
    assert_eq!(before.len(), 2, "the file holds both: {before:?}");

    let (mut doc, src) = open(&bytes);
    let holder = doc
        .group_ids()
        .into_iter()
        .find(|&g| doc.group_name(g) == Some("Holder"))
        .unwrap();
    doc.set_node_name(NodeId::Group(holder), Some("Renamed".into()))
        .unwrap();
    let out = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    assert_eq!(unread_positions(&out.export.bytes), before);
}

// ---- Definition content of a group that reads as one solid ----

/// A group holding one solid, whose definition also holds a hidden free edge,
/// a section plane, a polyline and a plugin's dictionary.
fn one_solid_group_file() -> Vec<u8> {
    let d = document(vec![group("Solid", vec![box_at("S", 0.0, 1.0)])]);
    let mut m = foreign_model(&d);
    let def = m
        .definitions
        .iter()
        .position(|d| {
            d.kind == skpwright::DefinitionKind::Group
                && m.geometry
                    .iter()
                    .any(|r| r.def_index == d.map_index && !r.mesh.faces.is_empty())
        })
        .unwrap();
    let map = m.definitions[def].map_index;
    let run = m.geometry.iter().position(|r| r.def_index == map).unwrap();
    let run = &mut m.geometry[run];
    let v = run.mesh.vertices.len() as u32;
    run.mesh.vertices.push([200., 200., 0.]);
    run.mesh.vertices.push([240., 200., 0.]);
    if !run.mesh.vertex_pids.is_empty() {
        run.mesh.vertex_pids.extend([900_001, 900_002]);
    }
    run.mesh.edges.push(MeshEdge {
        pid: 900_003,
        v0: v,
        v1: v + 1,
        hidden: true,
        ..MeshEdge::default()
    });
    run.sections.push(skpwright::SectionPlane {
        pid: 900_010,
        plane: [0., 0., 1., -10.],
        ..Default::default()
    });
    run.polylines.push(skpwright::Polyline {
        pid: 900_011,
        points_m: vec![[0., 0., 2.], [1., 0., 2.], [1., 1., 3.]],
        ..Default::default()
    });
    m.dictionaries.push(Attributes {
        owner: Owner::Definition(def),
        dictionaries: vec![Dictionary {
            name: "plug".into(),
            entries: vec![("good".into(), Value::Int(7))],
            flag: 0,
            children: Vec::new(),
        }],
    });
    write26(&m)
}

/// What the definition holding the solid's faces also holds.
#[derive(Debug, PartialEq)]
struct Held {
    hidden_edges: usize,
    sections: usize,
    polylines: usize,
    dictionary: bool,
}

fn held_beside_the_solid(bytes: &[u8]) -> Held {
    let m = Model::parse(bytes).unwrap();
    let run = m
        .geometry
        .iter()
        .find(|r| r.def_index.is_some() && !r.mesh.faces.is_empty())
        .expect("the solid's definition");
    let def = m
        .definitions
        .iter()
        .position(|d| d.map_index == run.def_index)
        .unwrap();
    Held {
        hidden_edges: run.mesh.edges.iter().filter(|e| e.hidden).count(),
        sections: run.sections.len(),
        polylines: run.polylines.len(),
        dictionary: m.dictionaries.iter().any(|a| {
            a.owner == Owner::Definition(def) && a.dictionaries.iter().any(|d| d.name == "plug")
        }),
    }
}

// SKP-6: any change to the solid wrote it into a bare new definition and the
// old one was pruned.
#[test]
fn painting_a_one_solid_group_keeps_what_its_definition_also_holds() {
    let bytes = one_solid_group_file();
    let before = held_beside_the_solid(&bytes);
    assert_eq!(
        before,
        Held {
            hidden_edges: 1,
            sections: 1,
            polylines: 1,
            dictionary: true,
        }
    );

    let (mut doc, src) = open(&bytes);
    let o = doc.live_object_ids()[0];
    let red = doc.add_material(Material::solid("Red".to_string(), Rgba8::rgb(255, 0, 0)));
    let face = doc.object(o).unwrap().faces().keys().next().unwrap();
    doc.paint_face(o, face, Some(red)).unwrap();
    let out = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    assert_eq!(held_beside_the_solid(&out.export.bytes), before);
}

/// World positions of what the definitions hold beside the solid, by kind:
/// the hidden line's and the polyline's points, and the section plane as its
/// nearest point to the world origin and its normal. Tenths of a millimeter.
fn beside_in_the_world(bytes: &[u8]) -> Vec<(&'static str, Vec<[i64; 3]>)> {
    let m = Model::parse(bytes).unwrap();
    let at = |t: &[f64; 13], p: [f64; 3]| -> [f64; 3] {
        std::array::from_fn(|r| {
            t[3 * r] * p[0] + t[3 * r + 1] * p[1] + t[3 * r + 2] * p[2] + t[9 + r] * 0.0254
        })
    };
    let round = |p: [f64; 3]| p.map(|c| (c * 1e4).round() as i64);
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    let mut out = Vec::new();
    let mut todo = vec![(root, Vec::<[f64; 13]>::new())];
    while let Some((ri, path)) = todo.pop() {
        let run = &m.geometry[ri];
        let world = |p: [f64; 3]| path.iter().rev().fold(p, |p, t| at(t, p));
        for e in run.mesh.edges.iter().filter(|e| e.hidden) {
            let mut ends = [e.v0, e.v1].map(|v| round(world(run.mesh.vertices[v as usize])));
            ends.sort();
            out.push(("hidden line", ends.to_vec()));
        }
        for l in &run.polylines {
            out.push((
                "polyline",
                l.points_m.iter().map(|&p| round(world(p))).collect(),
            ));
        }
        for s in &run.sections {
            // Three points of the plane, and one on its normal's side.
            let [a, b, c, d] = s.plane;
            let n = Vec3::new(a, b, c);
            let on = Point3::ORIGIN + n * (-d / 39.37007874015748);
            let u = n.cross(if a.abs() < 0.9 {
                Vec3::new(1., 0., 0.)
            } else {
                Vec3::new(0., 1., 0.)
            });
            let v = n.cross(u);
            let w = |p: Point3| {
                let q = world([p.x, p.y, p.z]);
                Point3::new(q[0], q[1], q[2])
            };
            let (o, pu, pv, front) = (w(on), w(on + u), w(on + v), w(on + n));
            let mut k = (pu - o).cross(pv - o).normalized().unwrap();
            if k.dot(front - o) < 0.0 {
                k = -k;
            }
            let near = k * k.dot(o.to_vec());
            out.push((
                "section",
                vec![round([near.x, near.y, near.z]), round([k.x, k.y, k.z])],
            ));
        }
        for p in &run.placed {
            if let Some(child) = m
                .geometry
                .iter()
                .position(|r| r.def_index == Some(p.defref as usize))
            {
                let mut down = path.clone();
                down.push(p.transform);
                todo.push((child, down));
            }
        }
    }
    out.sort();
    out
}

/// [`one_solid_group_file`] with the solid's group turned, stretched and
/// mirrored in place, as SketchUp may hold it.
fn posed_one_solid_group_file() -> Vec<u8> {
    let mut m = Model::parse(&one_solid_group_file()).unwrap();
    let map = m
        .geometry
        .iter()
        .find(|r| r.def_index.is_some() && !r.mesh.faces.is_empty())
        .unwrap()
        .def_index
        .unwrap();
    for p in m.geometry.iter_mut().flat_map(|r| &mut r.placed) {
        if p.defref as usize == map {
            let (s, c) = 0.5f64.sin_cos();
            p.transform = [c, 0., s, 0., -2., 0., -s, 0., c, 30., 40., 50., 1.];
        }
    }
    write26(&m)
}

fn paint_one_face(doc: &mut Document) {
    let o = doc.live_object_ids()[0];
    let red = doc.add_material(Material::solid("Red".to_string(), Rgba8::rgb(255, 0, 0)));
    let face = doc.object(o).unwrap().faces().keys().next().unwrap();
    doc.paint_face(o, face, Some(red)).unwrap();
}

#[test]
fn what_a_posed_one_solid_group_also_holds_stays_where_it_was() {
    let bytes = posed_one_solid_group_file();
    let before = beside_in_the_world(&bytes);
    assert_eq!(before.len(), 3, "{before:?}");
    let (mut doc, src) = open(&bytes);
    paint_one_face(&mut doc);
    let out = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    assert_eq!(beside_in_the_world(&out.export.bytes), before);
    assert_eq!(
        held_beside_the_solid(&out.export.bytes),
        held_beside_the_solid(&bytes)
    );
    assert!(
        !out.export
            .simplified
            .iter()
            .any(|n| n.contains("stays where it was"))
    );

    // Edited again after that save: still there, still once.
    let again = {
        let o = doc.live_object_ids()[0];
        doc.set_node_name(NodeId::Object(o), Some("Renamed".into()))
            .unwrap();
        let face = doc.object(o).unwrap().faces().keys().nth(2).unwrap();
        let blue = doc.add_material(Material::solid("Blue".to_string(), Rgba8::rgb(0, 0, 255)));
        doc.paint_face(o, face, Some(blue)).unwrap();
        save(&doc, Target::ByContent, env(), Some(&out.source)).unwrap()
    };
    assert_eq!(beside_in_the_world(&again.export.bytes), before);
}

#[test]
fn a_line_drawn_on_a_one_solid_group_keeps_what_its_definition_also_holds() {
    let bytes = one_solid_group_file();
    let before = beside_in_the_world(&bytes);
    let (mut doc, src) = open(&bytes);
    let o = doc.live_object_ids()[0];
    let up = Vec3::new(0.0, 0.0, 1.0);
    let top = Plane::from_point_normal(Point3::new(0., 0., 1.), up).unwrap();
    doc.begin_draft(top, None, &[o], "Line").unwrap();
    doc.draft_sketch_mut()
        .unwrap()
        .add_segment(Point3::new(0.25, 0.25, 1.), Point3::new(0.75, 0.6, 1.))
        .unwrap();
    doc.end_draft().unwrap();
    let out = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    assert_eq!(beside_in_the_world(&out.export.bytes), before);
    let (back, _) = open(&out.export.bytes);
    let s = back.sketch_ids()[0];
    assert!(back.sketch_owner_object(s).is_some());
}

/// Moved in Hew, the solid leaves behind what Hew never showed, and the
/// save says so, as it does for a group.
#[test]
fn a_moved_one_solid_group_says_what_stays_behind() {
    let bytes = posed_one_solid_group_file();
    let before = beside_in_the_world(&bytes);
    let (mut doc, src) = open(&bytes);
    let o = doc.live_object_ids()[0];
    doc.transform_object(o, &Transform::translation(Vec3::new(9., 0., 0.)))
        .unwrap();
    let out = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    assert_eq!(beside_in_the_world(&out.export.bytes), before);
    assert!(
        out.export
            .simplified
            .iter()
            .any(|n| n.contains("stays where it was")),
        "{:?}",
        out.export.simplified
    );
}
