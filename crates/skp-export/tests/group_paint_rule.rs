// Test-only: no document a user keeps is built here.
#![allow(clippy::disallowed_methods)]
#![allow(dead_code)]

//! A rewritten group the file paints keeps that paint only when every
//! member that would fall through to it (written with no paint of its
//! own, this group the nearest one written painted) shows it in Hew.
//! Otherwise the group is written unpainted and each member Hew shows in
//! the paint takes it as its own. Nested groups settle from the inside
//! out, on what is written. The helpers are copies of the ones in
//! `group_paint_kept.rs`.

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

// =====================================================================
// The three shapes of the save-back paint case, and the shared pid.

fn places_a_part(m: &skpwright::Model, defref: u32) -> bool {
    m.geometry
        .iter()
        .find(|r| r.def_index == Some(defref as usize))
        .is_some_and(|r| r.placed.iter().any(|p| !p.is_group))
}

/// Paints world groups placing a part with `outer`, and groups in other
/// runs placing a part with `inner` (when given).
fn paint_nested(bytes: &[u8], outer: &str, inner: Option<&str>) -> Vec<u8> {
    let mut m = skpwright::Model::parse(bytes).unwrap();
    let world = world_run(&m);
    let so = slot_of(&m, outer).unwrap();
    let si = inner.map(|n| slot_of(&m, n).unwrap());
    let mut todo = Vec::new();
    for (ri, r) in m.geometry.iter().enumerate() {
        for (pi, p) in r.placed.iter().enumerate() {
            if p.is_group && places_a_part(&m, p.defref) {
                if ri == world {
                    todo.push((ri, pi, so));
                } else if let Some(s) = si {
                    todo.push((ri, pi, s));
                }
            }
        }
    }
    assert!(!todo.is_empty());
    for (ri, pi, s) in todo {
        m.geometry[ri].placed[pi].material = s;
    }
    write(&m)
}

fn comp(d: &mut Document, x: f64) -> kernel::InstanceId {
    let o = add_box(d, x);
    d.make_component(&[NodeId::Object(o)]).unwrap().1
}

fn x_of(d: &Document, i: kernel::InstanceId) -> f64 {
    let def = d.instance_def(i).unwrap();
    let o = d.def_members(def).unwrap()[0];
    let ob = d.object(o).unwrap();
    let p = ob.vertices().iter().next().unwrap().1.position;
    let t = d.instance_pose(i).unwrap();
    let w = t.apply_point(p);
    let _ = &ob;
    w.x
}

/// Two sibling parts in one painted group; one is cleared in Hew.
#[test]
fn t1_sibling_cleared_while_other_keeps_paint() {
    for move_it in [false, true] {
        let mut d = Document::new();
        keep(&mut d, "Steel", [236, 238, 234], 9.0);
        let a = comp(&mut d, 0.0);
        let b = comp(&mut d, 3.0);
        d.group_nodes(&[NodeId::Instance(a), NodeId::Instance(b)])
            .unwrap();
        let bytes = export(&d, Target::Release(skpwright::Release::R2021), env())
            .unwrap()
            .bytes;
        let painted = paint_nested(&bytes, "Steel", None);
        let (mut d, src) = open(&painted);
        let steel = by_name(&d, "Steel");
        let ps = parts(&d);
        assert_eq!(ps.len(), 2);
        assert!(ps.iter().all(|&p| all_are(&d, p, steel)));
        let cleared = *ps
            .iter()
            .max_by(|x, y| x_of(&d, **x).total_cmp(&x_of(&d, **y)))
            .unwrap();
        if move_it {
            moved(&mut d, cleared);
        }
        d.set_instance_material(cleared, None).unwrap();
        assert!(all_are(&d, cleared, None));
        let out = saved(&d, &src, &painted);
        let (back, _) = open(&out);
        let bsteel = by_name(&back, "Steel");
        let bp = parts(&back);
        let far = *bp
            .iter()
            .max_by(|x, y| x_of(&back, **x).total_cmp(&x_of(&back, **y)))
            .unwrap();
        let near = *bp
            .iter()
            .min_by(|x, y| x_of(&back, **x).total_cmp(&x_of(&back, **y)))
            .unwrap();
        eprintln!(
            "sibling parts, move {move_it}: kept {:?} cleared {:?}",
            draws(&back, near),
            draws(&back, far)
        );
        assert!(
            all_are(&back, near, bsteel),
            "sibling parts, move {move_it}: the other part keeps Steel"
        );
        assert!(
            all_are(&back, far, None),
            "sibling parts, move {move_it}: the cleared part reopens unpainted: {:?}",
            draws(&back, far)
        );
    }
}

/// Outer painted Steel holds part A and inner group painted Blue
/// holding part B; B is cleared (or Blue deleted) in Hew.
#[test]
fn t2_nested_inner_loses_witness() {
    for (delete, move_it) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut d = Document::new();
        keep(&mut d, "Steel", [236, 238, 234], 9.0);
        keep(&mut d, "Blue", [0, 0, 255], 11.0);
        let a = comp(&mut d, 0.0);
        let b = comp(&mut d, 3.0);
        let (inner, _) = d.group_nodes(&[NodeId::Instance(b)]).unwrap();
        d.group_nodes(&[NodeId::Instance(a), NodeId::Group(inner)])
            .unwrap();
        let bytes = export(&d, Target::Release(skpwright::Release::R2021), env())
            .unwrap()
            .bytes;
        let painted = paint_nested(&bytes, "Steel", Some("Blue"));
        let (mut d, src) = open(&painted);
        let steel = by_name(&d, "Steel");
        let blue = by_name(&d, "Blue");
        let ps = parts(&d);
        assert_eq!(ps.len(), 2);
        let pb = *ps
            .iter()
            .max_by(|x, y| x_of(&d, **x).total_cmp(&x_of(&d, **y)))
            .unwrap();
        let pa = *ps
            .iter()
            .min_by(|x, y| x_of(&d, **x).total_cmp(&x_of(&d, **y)))
            .unwrap();
        assert!(all_are(&d, pa, steel), "A opens Steel {:?}", draws(&d, pa));
        assert!(all_are(&d, pb, blue), "B opens Blue {:?}", draws(&d, pb));
        if move_it {
            moved(&mut d, pb);
        }
        if delete {
            d.delete_material(blue.unwrap()).unwrap();
        } else {
            d.set_instance_material(pb, None).unwrap();
        }
        assert!(all_are(&d, pb, None), "Hew draws B unpainted");
        let out = saved(&d, &src, &painted);
        let (back, _) = open(&out);
        let bsteel = by_name(&back, "Steel");
        let bp = parts(&back);
        let bb = *bp
            .iter()
            .max_by(|x, y| x_of(&back, **x).total_cmp(&x_of(&back, **y)))
            .unwrap();
        let ba = *bp
            .iter()
            .min_by(|x, y| x_of(&back, **x).total_cmp(&x_of(&back, **y)))
            .unwrap();
        eprintln!(
            "nested groups, delete {delete} move {move_it}: A {:?} B {:?} blue-in-file {:?}",
            draws(&back, ba),
            draws(&back, bb),
            by_name(&back, "Blue").is_some()
        );
        assert!(all_are(&back, ba, bsteel), "nested groups: A keeps Steel");
        assert!(
            all_are(&back, bb, None),
            "nested groups, delete {delete} move {move_it}: B reopens unpainted: {:?}",
            draws(&back, bb)
        );
    }
}

fn obj_draws(d: &Document, o: kernel::ObjectId) -> Vec<Option<MaterialId>> {
    let ob = d.object(o).unwrap();
    ob.faces()
        .iter()
        .map(|(_, f)| f.material.or(ob.default_material()))
        .collect()
}

fn loose_objects(d: &Document) -> Vec<kernel::ObjectId> {
    let mut out = Vec::new();
    for g in d.group_ids() {
        for n in d.group_members(g).unwrap() {
            if let NodeId::Object(o) = n {
                out.push(o);
            }
        }
    }
    out
}

/// Painted group holds a part and a loose Object; the Object is
/// cleared in Hew while the part keeps the paint. No part at all.
#[test]
fn t3_t4_objects_in_painted_group() {
    for with_part in [true, false] {
        let mut d = Document::new();
        keep(&mut d, "Steel", [236, 238, 234], 9.0);
        let o = add_box(&mut d, 3.0);
        let mut members = vec![NodeId::Object(o)];
        if with_part {
            members.push(NodeId::Instance(comp(&mut d, 0.0)));
        }
        d.group_nodes(&members).unwrap();
        let bytes = export(&d, Target::Release(skpwright::Release::R2021), env())
            .unwrap()
            .bytes;
        let painted = if with_part {
            paint_nested(&bytes, "Steel", None)
        } else {
            // paint every world group placing loose geometry only: the group
            // whose run holds a group placement (the Object).
            let mut m = skpwright::Model::parse(&bytes).unwrap();
            let world = world_run(&m);
            let s = slot_of(&m, "Steel").unwrap();
            let holds_group = |defref: u32| {
                m.geometry
                    .iter()
                    .find(|r| r.def_index == Some(defref as usize))
                    .is_some_and(|r| r.placed.iter().any(|p| p.is_group))
            };
            let idx: Vec<usize> = (0..m.geometry[world].placed.len())
                .filter(|&pi| {
                    let p = &m.geometry[world].placed[pi];
                    p.is_group && holds_group(p.defref)
                })
                .collect();
            assert!(!idx.is_empty());
            for pi in idx {
                m.geometry[world].placed[pi].material = s;
            }
            write(&m)
        };
        let (mut d, src) = open(&painted);
        let steel = by_name(&d, "Steel");
        let objs = loose_objects(&d);
        eprintln!(
            "loose object, with_part {with_part}: loose objects {} draws {:?}",
            objs.len(),
            objs.iter().map(|&o| obj_draws(&d, o)).collect::<Vec<_>>()
        );
        assert_eq!(objs.len(), 1, "one loose object in a group");
        let o = objs[0];
        assert!(
            obj_draws(&d, o).iter().all(|m| *m == steel),
            "object opens Steel"
        );
        if with_part {
            let p = parts(&d)[0];
            moved(&mut d, p);
            d.set_object_material(o, None).unwrap();
            // also clear per-face paint so Hew draws it unpainted
            let fs: Vec<_> = d
                .object(o)
                .unwrap()
                .faces()
                .iter()
                .map(|(f, _)| f)
                .collect();
            for f in fs {
                let _ = d.paint_face(o, f, None);
            }
            eprintln!("loose object hew draws {:?}", obj_draws(&d, o));
            assert!(
                obj_draws(&d, o).iter().all(Option::is_none),
                "Hew draws the object unpainted"
            );
        } else {
            d.transform_object(o, &Transform::translation(Vec3::new(0.5, 0.0, 0.0)))
                .unwrap();
        }
        let out = saved(&d, &src, &painted);
        let (back, _) = open(&out);
        let bsteel = by_name(&back, "Steel");
        let bo = loose_objects(&back);
        eprintln!(
            "loose object, with_part {with_part}: reopened {:?}",
            bo.iter().map(|&o| obj_draws(&back, o)).collect::<Vec<_>>()
        );
        let want = if with_part { None } else { bsteel };
        assert!(
            bo.len() == 1 && obj_draws(&back, bo[0]).iter().all(|m| *m == want),
            "loose object, with_part {with_part}: object reopens as Hew drew it"
        );
    }
}

/// The shared-pid pair saved once (unshared), reopened from the saved
/// bytes, edited and saved again; and with only one copy edited.
#[test]
fn t5_shared_pid_through_unshare_then_again() {
    for painted in [0usize, 1] {
        for which in [0usize, 1, 2] {
            let file = pair_file(painted);
            let (mut d, src) = open(&file);
            let steel = by_name(&d, "Steel");
            let pn = ["First", "Second"]
                .into_iter()
                .find(|n| all_are(&d, part_of(&d, n), steel))
                .unwrap();
            let qn = if pn == "First" { "Second" } else { "First" };
            let edit: Vec<&str> = match which {
                0 => vec![pn],
                1 => vec![qn],
                _ => vec![pn, qn],
            };
            for n in &edit {
                let p = part_of(&d, n);
                moved(&mut d, p);
            }
            let out1 = save(&d, target_of(&file), env(), Some(&src))
                .unwrap()
                .export
                .bytes;
            let (mut d2, src2) = open(&out1);
            let s2 = by_name(&d2, "Steel");
            assert!(
                all_are(&d2, part_of(&d2, pn), s2),
                "first save: {pn} Steel (painted {painted} which {which})"
            );
            assert!(
                all_are(&d2, part_of(&d2, qn), None),
                "first save: {qn} plain (painted {painted} which {which}) {:?}",
                draws(&d2, part_of(&d2, qn))
            );
            for n in &edit {
                let p = part_of(&d2, n);
                moved(&mut d2, p);
            }
            // second save, same session's doc also saved again with old src
            let again = save(&d, target_of(&file), env(), Some(&src))
                .unwrap()
                .export
                .bytes;
            let out2 = save(&d2, target_of(&out1), env(), Some(&src2))
                .unwrap()
                .export
                .bytes;
            for (lbl, bytes) in [("resave-old-src", again), ("second", out2)] {
                let (back, _) = open(&bytes);
                let s = by_name(&back, "Steel");
                assert!(
                    all_are(&back, part_of(&back, pn), s),
                    "{lbl}: {pn} Steel (painted {painted} which {which}) {:?}",
                    draws(&back, part_of(&back, pn))
                );
                assert!(
                    all_are(&back, part_of(&back, qn), None),
                    "{lbl}: {qn} plain (painted {painted} which {which}) {:?}",
                    draws(&back, part_of(&back, qn))
                );
            }
        }
    }
}

// =====================================================================
// Guards and the cases the rule adds.

/// The paint of every group placement that places a part, in any list.
fn part_group_paints(m: &skpwright::Model) -> Vec<u16> {
    let mut v: Vec<u16> = m
        .geometry
        .iter()
        .flat_map(|r| r.placed.iter())
        .filter(|p| p.is_group && places_a_part(m, p.defref))
        .map(|p| p.material)
        .collect();
    v.sort_unstable();
    v
}

/// The paint of every component placement (the parts).
fn part_paints(m: &skpwright::Model) -> Vec<u16> {
    m.geometry
        .iter()
        .flat_map(|r| r.placed.iter())
        .filter(|p| !p.is_group)
        .map(|p| p.material)
        .collect()
}

/// Two parts in one group the file paints Steel.
fn sibling_file() -> Vec<u8> {
    let mut d = Document::new();
    keep(&mut d, "Steel", [236, 238, 234], 9.0);
    let a = comp(&mut d, 0.0);
    let b = comp(&mut d, 3.0);
    d.group_nodes(&[NodeId::Instance(a), NodeId::Instance(b)])
        .unwrap();
    let bytes = export(&d, Target::Release(skpwright::Release::R2021), env())
        .unwrap()
        .bytes;
    paint_nested(&bytes, "Steel", None)
}

/// Outer group (Steel) holding part A and an inner group holding part B,
/// the inner group painted `inner` in the file (unpainted when `None`).
fn nested_file(inner: Option<&str>) -> Vec<u8> {
    let mut d = Document::new();
    keep(&mut d, "Steel", [236, 238, 234], 9.0);
    keep(&mut d, "Blue", [0, 0, 255], 11.0);
    let a = comp(&mut d, 0.0);
    let b = comp(&mut d, 3.0);
    let (g, _) = d.group_nodes(&[NodeId::Instance(b)]).unwrap();
    d.group_nodes(&[NodeId::Instance(a), NodeId::Group(g)])
        .unwrap();
    let bytes = export(&d, Target::Release(skpwright::Release::R2021), env())
        .unwrap()
        .bytes;
    paint_nested(&bytes, "Steel", inner)
}

/// The parts of `d` as (near, far) by x.
fn near_far(d: &Document) -> (kernel::InstanceId, kernel::InstanceId) {
    let ps = parts(d);
    assert_eq!(ps.len(), 2);
    let far = *ps
        .iter()
        .max_by(|x, y| x_of(d, **x).total_cmp(&x_of(d, **y)))
        .unwrap();
    let near = *ps
        .iter()
        .min_by(|x, y| x_of(d, **x).total_cmp(&x_of(d, **y)))
        .unwrap();
    (near, far)
}

/// Guard: every member still shows the group's paint, one is moved: the
/// group is written painted and its parts unpainted, so the paint still
/// flows from the group, and both reopen Steel.
#[test]
fn a_group_whose_members_all_show_its_paint_keeps_it_after_a_move() {
    let painted = sibling_file();
    let (mut d, src) = open(&painted);
    let (_, far) = near_far(&d);
    moved(&mut d, far);
    let out = saved(&d, &src, &painted);
    let m = skpwright::Model::parse(&out).unwrap();
    let steel = slot_of(&m, "Steel").unwrap();
    assert_eq!(part_group_paints(&m), vec![steel], "the group keeps Steel");
    assert!(
        part_paints(&m).iter().all(|&p| p == 0),
        "the parts take it from the group: {:?}",
        part_paints(&m)
    );
    let (back, _) = open(&out);
    let s = by_name(&back, "Steel");
    let (n, f) = near_far(&back);
    assert!(all_are(&back, n, s) && all_are(&back, f, s));
}

/// Guard: an outer and an inner painted group whose members all still
/// show their paints, the inner part moved: both groups keep their
/// paints, the parts stay unpainted.
#[test]
fn nested_groups_whose_members_show_their_paints_keep_them_after_a_move() {
    let painted = nested_file(Some("Blue"));
    let (mut d, src) = open(&painted);
    let (_, pb) = near_far(&d);
    moved(&mut d, pb);
    let out = saved(&d, &src, &painted);
    let m = skpwright::Model::parse(&out).unwrap();
    let steel = slot_of(&m, "Steel").unwrap();
    let blue = slot_of(&m, "Blue").unwrap();
    let mut want = vec![steel, blue];
    want.sort_unstable();
    assert_eq!(part_group_paints(&m), want);
    assert!(
        part_paints(&m).iter().all(|&p| p == 0),
        "{:?}",
        part_paints(&m)
    );
    let (back, _) = open(&out);
    let (a, b) = near_far(&back);
    assert!(all_are(&back, a, by_name(&back, "Steel")));
    assert!(all_are(&back, b, by_name(&back, "Blue")));
}

/// The inner part cleared: the inner group goes to 0 and its part falls
/// through to the outer group, which goes to 0 too; part A then carries
/// Steel as its own paint.
#[test]
fn a_cleared_inner_part_sends_both_groups_to_unpainted_and_paints_the_other_part() {
    let painted = nested_file(Some("Blue"));
    let (mut d, src) = open(&painted);
    let (_, pb) = near_far(&d);
    d.set_instance_material(pb, None).unwrap();
    let out = saved(&d, &src, &painted);
    let m = skpwright::Model::parse(&out).unwrap();
    let steel = slot_of(&m, "Steel").unwrap();
    assert!(
        part_group_paints(&m).iter().all(|&p| p == 0),
        "{:?}",
        part_group_paints(&m)
    );
    let mut pp = part_paints(&m);
    pp.sort_unstable();
    assert_eq!(pp, vec![0, steel], "A carries Steel, B none");
}

/// An unpainted inner group put back unchanged, inside a painted group
/// the save writes unpainted (its other part was cleared): the inner
/// part Hew shows in Steel reopens Steel, the cleared part unpainted.
#[test]
fn an_unchanged_inner_group_keeps_the_paint_it_showed_when_the_outer_goes_unpainted() {
    for clear in [true, false] {
        let painted = nested_file(None);
        let (mut d, src) = open(&painted);
        let steel = by_name(&d, "Steel");
        let (a, c) = near_far(&d);
        assert!(all_are(&d, a, steel) && all_are(&d, c, steel));
        if clear {
            d.set_instance_material(a, None).unwrap();
        } else {
            moved(&mut d, a);
        }
        let out = saved(&d, &src, &painted);
        let (back, _) = open(&out);
        let s = by_name(&back, "Steel");
        let (ba, bc) = near_far(&back);
        let want_a = if clear { None } else { s };
        assert!(
            all_are(&back, ba, want_a),
            "clear {clear}: A reopens as Hew drew it: {:?}",
            draws(&back, ba)
        );
        assert!(
            all_are(&back, bc, s),
            "clear {clear}: the inner part reopens Steel: {:?}",
            draws(&back, bc)
        );
    }
}

/// A group the file paints whose only content is raw faces (an Object in
/// Hew), saved unchanged, moved, and inside a painted group that is
/// renamed (rewritten, the Object itself unchanged): the faces reopen in
/// the group's paint each time.
#[test]
fn raw_geometry_in_a_painted_group_keeps_the_paint_it_showed() {
    // At the world level: the kept box is such a group.
    for move_it in [false, true] {
        let mut d = Document::new();
        keep(&mut d, "Steel", [236, 238, 234], 0.0);
        let bytes = export(&d, Target::Release(skpwright::Release::R2021), env())
            .unwrap()
            .bytes;
        let (mut d, src) = open(&bytes);
        let steel = by_name(&d, "Steel");
        let o = d.live_object_ids()[0];
        assert!(obj_draws(&d, o).iter().all(|m| *m == steel));
        if move_it {
            d.transform_object(o, &Transform::translation(Vec3::new(0.5, 0.0, 0.0)))
                .unwrap();
        }
        let out = saved(&d, &src, &bytes);
        let (back, _) = open(&out);
        let s = by_name(&back, "Steel");
        let bo = back.live_object_ids();
        assert_eq!(bo.len(), 1);
        assert!(
            obj_draws(&back, bo[0]).iter().all(|m| *m == s),
            "world, moved {move_it}: {:?}",
            obj_draws(&back, bo[0])
        );
    }
    // In a painted group: G{O}, G painted Steel in the file.
    for edit in [false, true] {
        let mut d = Document::new();
        keep(&mut d, "Steel", [236, 238, 234], 9.0);
        let o = add_box(&mut d, 3.0);
        d.group_nodes(&[NodeId::Object(o)]).unwrap();
        let bytes = export(&d, Target::Release(skpwright::Release::R2021), env())
            .unwrap()
            .bytes;
        let mut m = skpwright::Model::parse(&bytes).unwrap();
        let world = world_run(&m);
        let s = slot_of(&m, "Steel").unwrap();
        let holds_group = |defref: u32| {
            m.geometry
                .iter()
                .find(|r| r.def_index == Some(defref as usize))
                .is_some_and(|r| r.placed.iter().any(|p| p.is_group))
        };
        let idx: Vec<usize> = (0..m.geometry[world].placed.len())
            .filter(|&pi| {
                let p = &m.geometry[world].placed[pi];
                p.is_group && holds_group(p.defref)
            })
            .collect();
        assert_eq!(idx.len(), 1);
        m.geometry[world].placed[idx[0]].material = s;
        let painted = write(&m);
        let (mut d, src) = open(&painted);
        let steel = by_name(&d, "Steel");
        let objs = loose_objects(&d);
        assert_eq!(objs.len(), 1);
        assert!(obj_draws(&d, objs[0]).iter().all(|m| *m == steel));
        if edit {
            let g = d.group_ids()[0];
            d.set_node_name(NodeId::Group(g), Some("Renamed".into()))
                .unwrap();
        }
        let out = saved(&d, &src, &painted);
        let (back, _) = open(&out);
        let s = by_name(&back, "Steel");
        let bo = loose_objects(&back);
        assert_eq!(bo.len(), 1);
        assert!(
            obj_draws(&back, bo[0]).iter().all(|m| *m == s),
            "in a group, renamed {edit}: {:?}",
            obj_draws(&back, bo[0])
        );
    }
}

/// An Object beside a part in a painted group: whenever Hew shows the
/// Object in the group's paint, the saved file reopens it in that paint,
/// whether the group itself is written painted or not.
#[test]
fn an_object_shown_painted_in_a_painted_group_reopens_painted() {
    #[derive(Debug, Clone, Copy)]
    enum Edit {
        Nothing,
        MovePart,
        ClearPart,
        MoveObject,
        MoveObjectClearPart,
        RenameGroupClearPart,
        MakeComponentClearPart,
    }
    use Edit::*;
    for edit in [
        Nothing,
        MovePart,
        ClearPart,
        MoveObject,
        MoveObjectClearPart,
        RenameGroupClearPart,
        MakeComponentClearPart,
    ] {
        let mut d = Document::new();
        keep(&mut d, "Steel", [236, 238, 234], 9.0);
        let o = add_box(&mut d, 3.0);
        let part = comp(&mut d, 0.0);
        d.group_nodes(&[NodeId::Object(o), NodeId::Instance(part)])
            .unwrap();
        let bytes = export(&d, Target::Release(skpwright::Release::R2021), env())
            .unwrap()
            .bytes;
        let painted = paint_nested(&bytes, "Steel", None);
        let (mut d, src) = open(&painted);
        let steel = by_name(&d, "Steel");
        let o = loose_objects(&d)[0];
        let p = parts(&d)[0];
        assert!(obj_draws(&d, o).iter().all(|m| *m == steel));

        match edit {
            Nothing => {}
            MovePart => moved(&mut d, p),
            ClearPart => {
                d.set_instance_material(p, None).unwrap();
            }
            MoveObject | MoveObjectClearPart => {
                d.transform_object(o, &Transform::translation(Vec3::new(0.0, 2.0, 0.0)))
                    .unwrap();
                if matches!(edit, MoveObjectClearPart) {
                    d.set_instance_material(p, None).unwrap();
                }
            }
            RenameGroupClearPart => {
                let g = d.group_ids()[0];
                d.set_node_name(NodeId::Group(g), Some("Renamed".into()))
                    .unwrap();
                d.set_instance_material(p, None).unwrap();
            }
            MakeComponentClearPart => {
                d.make_component(&[NodeId::Object(o)]).unwrap();
                d.set_instance_material(p, None).unwrap();
            }
        }

        let out = saved(&d, &src, &painted);
        if matches!(
            edit,
            ClearPart | MoveObjectClearPart | RenameGroupClearPart | MakeComponentClearPart
        ) {
            // The part is cleared, so the group must be written unpainted;
            // otherwise the Object would reopen in the group's paint trivially.
            let m = skpwright::Model::parse(&out).unwrap();
            let gp = part_group_paints(&m);
            assert!(
                !gp.is_empty() && gp.iter().all(|&p| p == 0),
                "{edit:?}: the group is written unpainted: {gp:?}"
            );
        }
        let (back, _) = open(&out);
        let steel = by_name(&back, "Steel");
        assert!(steel.is_some(), "{edit:?}: the paint is in the saved file");
        if matches!(edit, MakeComponentClearPart) {
            // The Object is a part now: of the two, one draws Steel.
            let painted_parts = parts(&back)
                .into_iter()
                .filter(|&i| all_are(&back, i, steel))
                .count();
            assert_eq!(parts(&back).len(), 2, "{edit:?}");
            assert_eq!(painted_parts, 1, "{edit:?}: the Object reopens painted");
            // The Object sat at x=3; the cleared part sits at x=0.
            let steel_part = parts(&back)
                .into_iter()
                .find(|&i| all_are(&back, i, steel))
                .unwrap();
            assert!(
                x_of(&back, steel_part) > 2.0,
                "{edit:?}: the Object's part (x=3) draws Steel, not the cleared part: x {}",
                x_of(&back, steel_part)
            );
        } else {
            let bo = loose_objects(&back);
            assert_eq!(bo.len(), 1, "{edit:?}");
            assert!(
                obj_draws(&back, bo[0]).iter().all(|m| *m == steel),
                "{edit:?}: the Object reopens painted: {:?}",
                obj_draws(&back, bo[0])
            );
        }
    }
}
