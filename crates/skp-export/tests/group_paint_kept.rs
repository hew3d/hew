// Test-only: no document a user keeps is built here.
#![allow(clippy::disallowed_methods)]
#![allow(dead_code)]

//! A group the file paints, rewritten by a save, keeps the file's paint
//! only while a placement inside it still draws in that paint by
//! inheritance (a moved part, `new7_moved.rs`). When nothing in it shows
//! the paint any more (the part was cleared of paint in Hew, or the
//! material was deleted in Hew), the group is written unpainted, as Hew
//! shows it, and a deleted material is not brought back. Each copy of a
//! group whose placements share one pid reads its own paint. The helpers
//! are copies of the ones in `new7_moved.rs`.

use kernel::{Document, Material, MaterialId, NodeId, Plane, Point3, Rgba8, Transform, Vec3};
use skp_export::{SkpSource, Target, WriteEnv, export, save, target_of};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

fn add_box(doc: &mut Document, x: f64) -> kernel::ObjectId {
    let c = [
        Point3::new(x, 0.0, 0.0),
        Point3::new(x + 1.0, 0.0, 0.0),
        Point3::new(x + 1.0, 1.0, 0.0),
        Point3::new(x, 1.0, 0.0),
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

fn solid(doc: &mut Document, name: &str, rgb: [u8; 3]) -> MaterialId {
    doc.add_material(Material::solid(
        name.to_string(),
        Rgba8::rgba(rgb[0], rgb[1], rgb[2], 255),
    ))
}

/// Keeps `name` in the file by painting a separate box with it.
fn keep(doc: &mut Document, name: &str, rgb: [u8; 3], x: f64) -> MaterialId {
    let m = solid(doc, name, rgb);
    let o = add_box(doc, x);
    doc.set_object_material(o, Some(m)).unwrap();
    m
}

fn slot_of(model: &skpwright::Model, name: &str) -> Option<u16> {
    model
        .material_links
        .iter()
        .find(|(_, i)| format!("{:?}", model.materials[*i]).contains(name))
        .map(|(s, _)| *s)
}

fn write(model: &skpwright::Model) -> Vec<u8> {
    model
        .to_archive_with(
            skpwright::ArchiveTarget::Revision(skpwright::Revision::R17),
            skpwright::WriteEnv {
                unix_time: env().unix_time,
                seed: env().seed,
            },
        )
        .unwrap()
        .0
}

/// Paints every group placement of the world list with `name`.
fn paint_world_groups(bytes: &[u8], name: &str) -> Vec<u8> {
    let mut model = skpwright::Model::parse(bytes).unwrap();
    let slot = slot_of(&model, name).expect("the file holds the paint");
    let world = world_run(&model);
    let mut painted = 0;
    for p in &mut model.geometry[world].placed {
        if p.is_group {
            p.material = slot;
            painted += 1;
        }
    }
    assert!(painted > 0);
    write(&model)
}

/// The world list: the run no placement refers to.
fn world_run(model: &skpwright::Model) -> usize {
    let referenced: std::collections::BTreeSet<usize> = model
        .geometry
        .iter()
        .flat_map(|r| r.placed.iter().map(|p| p.defref as usize))
        .collect();
    model
        .geometry
        .iter()
        .position(|r| r.def_index.is_none_or(|d| !referenced.contains(&d)))
        .unwrap()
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

fn by_name(d: &Document, name: &str) -> Option<MaterialId> {
    d.materials()
        .iter()
        .find(|(_, m)| m.name == name)
        .map(|(id, _)| id)
}

/// The instances whose definition holds geometry under `nodes`.
fn parts_under(d: &Document, nodes: Vec<NodeId>) -> Vec<kernel::InstanceId> {
    fn walk(d: &Document, nodes: Vec<NodeId>, out: &mut Vec<kernel::InstanceId>) {
        for n in nodes {
            match n {
                NodeId::Instance(i) => {
                    let def = d.instance_def(i).unwrap();
                    if !d.def_members(def).unwrap().is_empty() {
                        out.push(i);
                    }
                    walk(d, d.def_member_nodes(def).unwrap(), out);
                }
                NodeId::Group(g) => walk(d, d.group_members(g).unwrap(), out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(d, nodes, &mut out);
    out.sort();
    out.dedup();
    out
}

fn parts(d: &Document) -> Vec<kernel::InstanceId> {
    let top = d.instance_ids().into_iter().map(NodeId::Instance);
    let groups = d.group_ids().into_iter().map(NodeId::Group);
    parts_under(d, top.chain(groups).collect())
}

/// What a part draws, per face.
fn draws(d: &Document, i: kernel::InstanceId) -> Vec<Option<MaterialId>> {
    let lent = d.instance_material(i).flatten();
    let mut out = Vec::new();
    for o in d.def_members(d.instance_def(i).unwrap()).unwrap() {
        let ob = d.object(o).unwrap();
        for (_, f) in ob.faces() {
            out.push(f.material.or(ob.default_material()).or(lent));
        }
    }
    out
}

fn all_are(d: &Document, i: kernel::InstanceId, m: Option<MaterialId>) -> bool {
    let v = draws(d, i);
    !v.is_empty() && v.iter().all(|x| *x == m)
}

/// Part, in a group, in a group; plus the paints the file must hold.
fn doc_two_groups() -> Document {
    let mut d = Document::new();
    keep(&mut d, "Steel", [236, 238, 234], 5.0);
    keep(&mut d, "Blue", [0, 0, 255], 7.0);
    let part = add_box(&mut d, 0.0);
    let (_, inst, _) = d.make_component(&[NodeId::Object(part)]).unwrap();
    let (g, _) = d.group_nodes(&[NodeId::Instance(inst)]).unwrap();
    d.group_nodes(&[NodeId::Group(g)]).unwrap();
    d
}

/// The two-group file with the outer group painted Steel, opened.
fn painted_open() -> (Document, SkpSource, Vec<u8>) {
    let bytes = export(
        &doc_two_groups(),
        Target::Release(skpwright::Release::R2021),
        env(),
    )
    .unwrap()
    .bytes;
    let painted = paint_world_groups(&bytes, "Steel");
    let (d, src) = open(&painted);
    let p = parts(&d);
    assert_eq!(p.len(), 1, "one part");
    assert!(
        all_are(&d, p[0], by_name(&d, "Steel")),
        "the part opens in the group's paint"
    );
    (d, src, painted)
}

fn saved(d: &Document, src: &SkpSource, painted: &[u8]) -> Vec<u8> {
    save(d, target_of(painted), env(), Some(src))
        .unwrap()
        .export
        .bytes
}

fn moved(d: &mut Document, p: kernel::InstanceId) {
    d.transform_instance(p, &Transform::translation(Vec3::new(0.5, 0.0, 0.0)))
        .unwrap();
}

#[test]
fn a_part_cleared_of_paint_in_hew_reopens_unpainted() {
    for move_it in [false, true] {
        let (mut d, src, painted) = painted_open();
        let p = parts(&d)[0];
        if move_it {
            moved(&mut d, p);
        }
        d.set_instance_material(p, None).unwrap();
        assert!(all_are(&d, p, None), "Hew draws the part unpainted");
        let out = saved(&d, &src, &painted);
        let (back, _) = open(&out);
        let bp = parts(&back);
        assert_eq!(bp.len(), 1);
        assert!(
            all_are(&back, bp[0], None),
            "moved {move_it}: the part reopens as Hew drew it, unpainted: {:?}",
            draws(&back, bp[0])
        );
    }
}

#[test]
fn a_material_deleted_in_hew_stays_deleted_and_the_part_reopens_unpainted() {
    for move_it in [false, true] {
        let (mut d, src, painted) = painted_open();
        let p = parts(&d)[0];
        if move_it {
            moved(&mut d, p);
        }
        let steel = by_name(&d, "Steel").unwrap();
        d.delete_material(steel).unwrap();
        assert!(all_are(&d, p, None), "Hew draws the part unpainted");
        let out = saved(&d, &src, &painted);
        let model = skpwright::Model::parse(&out).unwrap();
        assert_eq!(
            slot_of(&model, "Steel"),
            None,
            "moved {move_it}: the deleted material is not in the saved file"
        );
        let (back, _) = open(&out);
        assert!(by_name(&back, "Steel").is_none(), "moved {move_it}");
        let bp = parts(&back);
        assert!(all_are(&back, bp[0], None), "moved {move_it}");
    }
}

/// Guard (the case that motivated keeping the group's paint): a moved part
/// still drawing in it keeps the group painted, and the part reopens Steel.
#[test]
fn a_moved_part_still_in_the_groups_paint_keeps_the_group_painted() {
    let (mut d, src, painted) = painted_open();
    let p = parts(&d)[0];
    moved(&mut d, p);
    let out = saved(&d, &src, &painted);
    let (back, _) = open(&out);
    let bp = parts(&back);
    assert!(all_are(&back, bp[0], by_name(&back, "Steel")));
}

// ---------------------------------------------------------------------
// Two copies of a group whose placements share one pid.

const A: u32 = 0x00A1_B2C3;
const B: u32 = 0x00D4_E5F6;

/// Two groups, "First" and "Second", side by side at the world level, each
/// holding a part of its own.
fn doc_group_pair() -> Document {
    let mut d = Document::new();
    keep(&mut d, "Steel", [236, 238, 234], 9.0);
    for (x, name) in [(0.0, "First"), (3.0, "Second")] {
        let part = add_box(&mut d, x);
        let (_, inst, _) = d.make_component(&[NodeId::Object(part)]).unwrap();
        let (g, _) = d.group_nodes(&[NodeId::Instance(inst)]).unwrap();
        d.set_node_name(NodeId::Group(g), Some(name.into()))
            .unwrap();
    }
    d
}

/// The pair's file with the world list's group placement at position
/// `painted` (0 = the first group placement) painted Steel, and both group
/// placements carrying one pid.
fn pair_file(painted: usize) -> Vec<u8> {
    let bytes = export(
        &doc_group_pair(),
        Target::Release(skpwright::Release::R2017),
        env(),
    )
    .unwrap()
    .bytes;
    let mut m = skpwright::Model::parse(&bytes).unwrap();
    let world = world_run(&m);
    let steel = slot_of(&m, "Steel").unwrap();
    // The two groups that place a part (an Object is a group too).
    let places_a_part = |defref: u32| {
        m.geometry
            .iter()
            .find(|r| r.def_index == Some(defref as usize))
            .is_some_and(|r| r.placed.iter().any(|p| !p.is_group))
    };
    let groups: Vec<usize> = (0..m.geometry[world].placed.len())
        .filter(|&pi| {
            let p = &m.geometry[world].placed[pi];
            p.is_group && places_a_part(p.defref)
        })
        .collect();
    assert_eq!(groups.len(), 2);
    m.geometry[world].placed[groups[painted]].material = steel;
    // B is rewritten to A in the bytes; a painted placement's record does
    // not hold its pid as plain bytes, so B goes on the unpainted one.
    // Which carrier comes first is told by position, not by pid.
    m.geometry[world].placed[groups[painted]].pid = A;
    m.geometry[world].placed[groups[1 - painted]].pid = B;
    let mut out = skpwright::StreamDocument::from_model_with(
        &m,
        skpwright::Release::R2017,
        skpwright::WriteEnv {
            unix_time: env().unix_time,
            seed: env().seed,
        },
    )
    .unwrap()
    .write();
    let (from, to) = (B.to_le_bytes(), A.to_le_bytes());
    let mut n = 0;
    for i in 0..out.len().saturating_sub(3) {
        if out[i..i + 4] == from {
            out[i..i + 4].copy_from_slice(&to);
            n += 1;
        }
    }
    assert!(n > 0, "the pid is not in the file");
    let again = skpwright::Model::parse(&out).unwrap();
    let carriers = again
        .geometry
        .iter()
        .flat_map(|r| r.placed.iter())
        .filter(|p| p.pid == A)
        .count();
    assert_eq!(carriers, 2, "two placements carry one pid");
    out
}

/// The part of the group named `name`.
fn part_of(d: &Document, name: &str) -> kernel::InstanceId {
    let g = d
        .group_ids()
        .into_iter()
        .find(|&g| d.group_name(g) == Some(name))
        .unwrap_or_else(|| panic!("group {name} opened"));
    let p = parts_under(d, vec![NodeId::Group(g)]);
    assert_eq!(p.len(), 1);
    p[0]
}

#[test]
fn each_copy_of_a_shared_pid_group_keeps_its_own_paint_through_a_save() {
    for (painted, edit) in [(0usize, true), (1, true), (0, false), (1, false)] {
        let file = pair_file(painted);
        let (mut d, src) = open(&file);
        let steel = by_name(&d, "Steel");
        // Which group the paint went to, as opened.
        let painted_name = ["First", "Second"]
            .into_iter()
            .find(|n| all_are(&d, part_of(&d, n), steel))
            .unwrap_or_else(|| panic!("painted {painted}: one copy opens in Steel"));
        let plain_name = if painted_name == "First" {
            "Second"
        } else {
            "First"
        };
        assert!(
            all_are(&d, part_of(&d, plain_name), None),
            "painted {painted}: the other copy opens unpainted"
        );
        // Rewrite both groups (move each part), or save unchanged.
        if edit {
            for n in ["First", "Second"] {
                let p = part_of(&d, n);
                moved(&mut d, p);
            }
        }
        let out = save(&d, target_of(&file), env(), Some(&src))
            .unwrap()
            .export
            .bytes;
        let (back, _) = open(&out);
        let steel = by_name(&back, "Steel");
        assert!(
            all_are(&back, part_of(&back, painted_name), steel),
            "painted {painted}, edit {edit}: {painted_name} keeps the group's paint: {:?}",
            draws(&back, part_of(&back, painted_name))
        );
        assert!(
            all_are(&back, part_of(&back, plain_name), None),
            "painted {painted}, edit {edit}: {plain_name} stays unpainted: {:?}",
            draws(&back, part_of(&back, plain_name))
        );
    }
}
