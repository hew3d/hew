// Test-only: no document a user keeps is built here.
#![allow(clippy::disallowed_methods)]

//! SketchUp draws a face that has no paint of its own in the paint of the
//! nearest painted container around it, a group and a component placement
//! alike; a face's own paint wins over every container. The importer hands
//! a painted group's paint to the placements inside it as their instance
//! material, and an unchanged save leaves the placement's matref at 0.

use kernel::{Document, Material, MaterialId, NodeId, Plane, Point3, Rgba8};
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

/// Rewrites the file so each group placement `pick` names (its depth: 0 =
/// in the world list) carries the paint of material `name`, as SketchUp
/// paints a group.
fn paint_groups(bytes: &[u8], pick: &[(usize, &str)]) -> Vec<u8> {
    let mut model = skpwright::Model::parse(bytes).unwrap();
    let slot_of = |model: &skpwright::Model, name: &str| {
        model
            .material_links
            .iter()
            .find(|(_, i)| format!("{:?}", model.materials[*i]).contains(name))
            .map(|(s, _)| *s)
            .unwrap_or_else(|| panic!("the file holds {name}"))
    };
    // Depth of each run: a run no placement refers to is the world's.
    let n = model.geometry.len();
    let mut depth: Vec<Option<usize>> = vec![None; n];
    let referenced: std::collections::BTreeSet<usize> = model
        .geometry
        .iter()
        .flat_map(|r| r.placed.iter().map(|p| p.defref as usize))
        .collect();
    for (i, r) in model.geometry.iter().enumerate() {
        if r.def_index.is_none_or(|d| !referenced.contains(&d)) {
            depth[i] = Some(0);
        }
    }
    for _ in 0..n {
        for i in 0..n {
            let Some(d) = depth[i] else { continue };
            for p in &model.geometry[i].placed {
                if let Some(j) = model
                    .geometry
                    .iter()
                    .position(|r| r.def_index == Some(p.defref as usize))
                    && depth[j].is_none()
                {
                    depth[j] = Some(d + 1);
                }
            }
        }
    }
    let mut painted = 0;
    for i in 0..n {
        let d = depth[i].unwrap_or(0);
        for pi in 0..model.geometry[i].placed.len() {
            if !model.geometry[i].placed[pi].is_group {
                continue;
            }
            if let Some((_, name)) = pick.iter().find(|(pd, _)| *pd == d) {
                let slot = slot_of(&model, name);
                model.geometry[i].placed[pi].material = slot;
                painted += 1;
            }
        }
    }
    assert!(painted > 0, "a group was painted");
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

fn by_name(d: &Document, name: &str) -> MaterialId {
    d.materials()
        .iter()
        .find(|(_, m)| m.name == name)
        .map(|(id, _)| id)
        .unwrap_or_else(|| panic!("{name} opened"))
}

/// The instances whose definition holds geometry, nested ones included.
fn parts(d: &Document) -> Vec<kernel::InstanceId> {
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
    let top = d.instance_ids().into_iter().map(NodeId::Instance);
    let groups = d.group_ids().into_iter().map(NodeId::Group);
    walk(d, top.chain(groups).collect(), &mut out);
    out.sort();
    out.dedup();
    out
}

/// What a part draws: its placement's paint unless an Object's base paint
/// or a face's own wins, per face.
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

fn all_are(d: &Document, i: kernel::InstanceId, m: MaterialId) -> bool {
    let v = draws(d, i);
    !v.is_empty() && v.iter().all(|x| *x == Some(m))
}

/// Part, in a group, in a group; plus the paints the file must hold.
fn doc_two_groups(part_paint: Option<&str>) -> Document {
    let mut d = Document::new();
    keep(&mut d, "Steel", [236, 238, 234], 5.0);
    keep(&mut d, "Blue", [0, 0, 255], 7.0);
    let part = add_box(&mut d, 0.0);
    if let Some(n) = part_paint {
        let m = solid(&mut d, n, [255, 0, 0]);
        d.set_object_material(part, Some(m)).unwrap();
    }
    let (_, inst, _) = d.make_component(&[NodeId::Object(part)]).unwrap();
    let (g, _) = d.group_nodes(&[NodeId::Instance(inst)]).unwrap();
    d.group_nodes(&[NodeId::Group(g)]).unwrap();
    d
}

#[test]
fn an_unpainted_group_inside_a_painted_one_passes_the_paint_down() {
    let bytes = export(
        &doc_two_groups(None),
        Target::Release(skpwright::Release::R2021),
        env(),
    )
    .unwrap()
    .bytes;
    let painted = paint_groups(&bytes, &[(0, "Steel")]);
    let (d, _) = open(&painted);
    let p = parts(&d);
    assert_eq!(p.len(), 1);
    assert!(
        all_are(&d, p[0], by_name(&d, "Steel")),
        "{:?}",
        draws(&d, p[0])
    );
}

#[test]
fn a_nearer_painted_group_wins_over_a_farther_one() {
    let bytes = export(
        &doc_two_groups(None),
        Target::Release(skpwright::Release::R2021),
        env(),
    )
    .unwrap()
    .bytes;
    let painted = paint_groups(&bytes, &[(0, "Steel"), (1, "Blue")]);
    let (d, _) = open(&painted);
    let p = parts(&d);
    assert!(
        all_are(&d, p[0], by_name(&d, "Blue")),
        "{:?}",
        draws(&d, p[0])
    );
}

#[test]
fn a_placement_with_its_own_paint_keeps_it_inside_a_painted_group() {
    let mut d = Document::new();
    keep(&mut d, "Steel", [236, 238, 234], 5.0);
    let blue = solid(&mut d, "Blue", [0, 0, 255]);
    let part = add_box(&mut d, 0.0);
    let (_, inst, _) = d.make_component(&[NodeId::Object(part)]).unwrap();
    d.set_instance_material(inst, Some(blue)).unwrap();
    d.group_nodes(&[NodeId::Instance(inst)]).unwrap();
    let bytes = export(&d, Target::Release(skpwright::Release::R2021), env())
        .unwrap()
        .bytes;
    let painted = paint_groups(&bytes, &[(0, "Steel")]);
    let (d, _) = open(&painted);
    let p = parts(&d);
    assert!(
        all_are(&d, p[0], by_name(&d, "Blue")),
        "{:?}",
        draws(&d, p[0])
    );
}

#[test]
fn a_faces_own_paint_wins_over_a_painted_group() {
    let bytes = export(
        &doc_two_groups(Some("Red")),
        Target::Release(skpwright::Release::R2021),
        env(),
    )
    .unwrap()
    .bytes;
    let painted = paint_groups(&bytes, &[(0, "Steel")]);
    let (d, _) = open(&painted);
    let p = parts(&d);
    assert!(
        all_are(&d, p[0], by_name(&d, "Red")),
        "{:?}",
        draws(&d, p[0])
    );
}

#[test]
fn a_painted_group_inside_a_painted_placement_takes_the_groups_paint() {
    let mut d = Document::new();
    keep(&mut d, "Blue", [0, 0, 255], 5.0);
    let red = solid(&mut d, "Red", [255, 0, 0]);
    let part = add_box(&mut d, 0.0);
    let (_, inst, _) = d.make_component(&[NodeId::Object(part)]).unwrap();
    let (g, _) = d.group_nodes(&[NodeId::Instance(inst)]).unwrap();
    let (_, outer, _) = d.make_component(&[NodeId::Group(g)]).unwrap();
    d.set_instance_material(outer, Some(red)).unwrap();
    let bytes = export(&d, Target::Release(skpwright::Release::R2021), env())
        .unwrap()
        .bytes;
    let painted = paint_groups(&bytes, &[(1, "Blue")]);
    let (d, _) = open(&painted);
    let p = parts(&d);
    assert_eq!(p.len(), 1);
    assert!(
        all_are(&d, p[0], by_name(&d, "Blue")),
        "{:?}",
        draws(&d, p[0])
    );
}

#[test]
fn an_unchanged_save_keeps_the_placements_matref_at_zero() {
    let bytes = export(
        &doc_two_groups(None),
        Target::Release(skpwright::Release::R2021),
        env(),
    )
    .unwrap()
    .bytes;
    let painted = paint_groups(&bytes, &[(0, "Steel")]);
    let (d, src) = open(&painted);
    let saved = save(&d, target_of(&painted), env(), Some(&src)).unwrap();
    let model = skpwright::Model::parse(&saved.export.bytes).unwrap();
    let mut groups = Vec::new();
    for r in &model.geometry {
        for p in &r.placed {
            if p.is_group {
                groups.push(p.material);
            } else {
                assert_eq!(p.material, 0, "the part's placement gained a matref");
            }
        }
    }
    assert!(
        groups.contains(
            &model
                .material_links
                .iter()
                .find(|(_, i)| format!("{:?}", model.materials[*i]).contains("Steel"))
                .map(|(s, _)| *s)
                .unwrap()
        )
    );
    // The reread gives the paint in the same form.
    let (back, _) = open(&saved.export.bytes);
    let p = parts(&back);
    assert!(all_are(&back, p[0], by_name(&back, "Steel")));
}
