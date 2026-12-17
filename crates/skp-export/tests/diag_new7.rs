// Test-only: no document a user keeps is built here.
#![allow(clippy::disallowed_methods)]

//! A component placed inside a group that is painted, the placement itself
//! carrying no paint of its own (matref 0), draws in the group's paint in
//! SketchUp. The importer reads a nested placement's own matref as
//! "no paint" and the group's paint is not handed down to it, so the copy
//! opens unpainted. A save back that rewrites the group then writes the
//! paint onto the part's faces, so the next open differs from the first.

use kernel::{Document, Material, MaterialId, NodeId, Plane, Point3, Rgba8};
use skp_export::{Target, WriteEnv, export};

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

/// A "Part" component (one unpainted box) placed once inside a group, and a
/// separate box painted "Steel" so the file has the material.
fn doc() -> (Document, MaterialId) {
    let mut d = Document::new();
    let steel = d.add_material(Material::solid(
        "Steel".to_string(),
        Rgba8::rgba(236, 238, 234, 255),
    ));
    let part = add_box(&mut d, 0.0);
    let (_, inst, _) = d.make_component(&[NodeId::Object(part)]).unwrap();
    d.group_nodes(&[NodeId::Instance(inst)]).unwrap();
    let other = add_box(&mut d, 5.0);
    d.set_object_material(other, Some(steel)).unwrap();
    (d, steel)
}

/// Whether every face of the placed part draws in `steel`: its placement's
/// paint, else its Object's base paint, else its face's own.
fn part_draws(d: &Document, steel: MaterialId) -> bool {
    d.instance_ids().into_iter().all(|i| {
        let lent = d.instance_material(i).flatten();
        d.def_members(d.instance_def(i).unwrap())
            .unwrap()
            .into_iter()
            .all(|o| {
                let ob = d.object(o).unwrap();
                ob.faces()
                    .iter()
                    .all(|(_, f)| f.material.or(ob.default_material()).or(lent) == Some(steel))
            })
    })
}

#[test]
fn a_placement_inside_a_painted_group_keeps_the_groups_paint() {
    let (d, _) = doc();
    let bytes = export(&d, Target::Release(skpwright::Release::R2021), env())
        .unwrap()
        .bytes;

    // Paint the group, the way SketchUp does: the group placement's own
    // matref, the part's matref staying 0 and its faces unpainted.
    let mut model = skpwright::Model::parse(&bytes).unwrap();
    let slot = model
        .material_links
        .iter()
        .find(|(_, i)| format!("{:?}", model.materials[*i]).contains("Steel"))
        .map(|(s, _)| *s)
        .expect("the file holds the Steel material");
    let mut painted = 0;
    for r in &mut model.geometry {
        for p in &mut r.placed {
            if p.is_group {
                p.material = slot;
                painted += 1;
            }
        }
    }
    assert!(painted > 0, "the file places a group");
    let (bytes, _) = model
        .to_archive_with(
            skpwright::ArchiveTarget::Revision(skpwright::Revision::R17),
            skpwright::WriteEnv {
                unix_time: env().unix_time,
                seed: env().seed,
            },
        )
        .unwrap();

    let out = skp_import::import(&bytes).unwrap();
    let mut opened = Document::new();
    opened.ingest(out.scene, out.textures_missing).unwrap();
    let steel = opened
        .materials()
        .iter()
        .find(|(_, m)| m.name == "Steel")
        .map(|(id, _)| id)
        .unwrap();
    // The part sits in the painted group: it draws in Steel, as in SketchUp.
    let part_instances = opened.instance_ids();
    assert!(!part_instances.is_empty(), "the part is placed");
    assert!(
        part_draws(&opened, steel),
        "the part opens unpainted inside a painted group"
    );
}
