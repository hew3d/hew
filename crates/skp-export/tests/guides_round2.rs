// Test-only: transcendentals are not used here; the workspace ban is moot.
#![allow(clippy::disallowed_methods)]

//! The walk over the file
//! being written passes its limit, so no definition guide can claim a
//! document guide, and the save must match them against the source file's
//! poses instead. It needs the walk's limit passed in as a parameter, as
//! `skp_export::save_with_guide_walk_limit(doc, target, env, source,
//! limit)` (a `#[doc(hidden)]` sibling of `save_with_slot_limit`; the limit
//! replaces `4 * MAX_EXPANDED_PLACEMENTS` in the walk that `guides_on_source`
//! makes after the merge, and in no other). That function is new, so this
//! file does not build until it is added; it is its own test binary so that
//! `resave.rs` still builds. If the function is named differently, rename the
//! one call below, and nothing else.

use kernel::{Document, NodeId};
use skp_export::{SkpSource, Target, WriteEnv, save};
use skpwright::Model;

const BOTH: [Target; 2] = [
    Target::Release(skpwright::Release::R2017),
    Target::ByContent,
];

/// Open `bytes` as the app does.
fn open(bytes: &[u8]) -> Option<(Document, SkpSource)> {
    let out = skp_import::import(bytes).ok()?;
    let provenance = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &provenance, &report);
    Some((doc, src))
}

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

/// `doc` saved as a fresh `.skp` for `target`, then `edit` made to the
/// file's model and written again with Hew's dictionaries kept, as a
/// SketchUp save of the file would.
fn hew_file_edited(doc: &Document, target: Target, edit: impl Fn(&mut Model)) -> Vec<u8> {
    let bytes = save(doc, target, env(), None).unwrap().export.bytes;
    let mut model = Model::parse(&bytes).unwrap();
    edit(&mut model);
    match target {
        Target::Release(r) if r.container() == skpwright::Container::Stream => {
            skpwright::StreamDocument::from_model_with(&model, r, env())
                .unwrap()
                .write()
        }
        _ => skpwright::Document::from_model_with(&model, env())
            .unwrap()
            .write()
            .unwrap(),
    }
}

/// A named 1 m cube with its low corner at (x, 0, 0).
fn gd_cube(doc: &mut Document, x: f64, name: &str) -> NodeId {
    use kernel::{Point3, Vec3};
    let s = doc.add_sketch(
        kernel::Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap(),
    );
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
    let o = *doc.live_object_ids().last().unwrap();
    doc.set_node_name(NodeId::Object(o), Some(name.into()))
        .unwrap();
    NodeId::Object(o)
}

fn gd_group(doc: &mut Document, members: &[NodeId], name: &str) -> NodeId {
    let (g, _) = doc.group_nodes(members).unwrap();
    doc.set_node_name(NodeId::Group(g), Some(name.into()))
        .unwrap();
    NodeId::Group(g)
}

/// One component of one cube, and a group H (so a delete leaves a model).
fn gd_doc_component() -> Document {
    let mut d = Document::new();
    let a = gd_cube(&mut d, 0.0, "A");
    let b = gd_cube(&mut d, 4.0, "B");
    d.make_component(&[a]).unwrap();
    gd_group(&mut d, &[b], "H");
    d
}

/// The definition of the file's first component.
fn gd_component_def(m: &Model) -> usize {
    m.definitions
        .iter()
        .find(|d| d.kind == skpwright::DefinitionKind::Component)
        .expect("a component definition")
        .map_index
        .unwrap()
}

/// Add a guide of `kind` to `def`'s definition (`None`: the model's own),
/// at `local` (metres, in the owner's frame), running along z for a line.
/// A line is dashed, so its dash is something to keep.
fn gd_add(
    m: &mut Model,
    def: Option<usize>,
    kind: GdKind,
    local: [f64; 3],
    pid: u32,
    hidden: bool,
) {
    match kind {
        GdKind::Line => m.guides.push(skpwright::Guide {
            def_index: def,
            point_m: local,
            direction: [0.0, 0.0, 1.0],
            pid,
            bounds: [-1e30, 1e30],
            layer: 0,
            material: None,
            hidden,
            casts_shadows: true,
            receives_shadows: true,
            stipple: 0x3333,
        }),
        GdKind::Point => {
            let run = m
                .geometry
                .iter_mut()
                .find(|r| r.def_index == def)
                .expect("the owner's run");
            run.guide_points.push(skpwright::GuidePoint {
                pid,
                point_m: local,
                anchor_m: local,
                hidden,
                ..Default::default()
            });
        }
    }
}

const GD_LOCAL: [f64; 3] = [0.25, 0.5, 0.0];

#[derive(Clone, Copy, Debug)]
enum GdKind {
    Line,
    Point,
}

#[test]
fn a_walk_past_its_limit_does_not_show_a_guide_twice() {
    // The source holds one component placement and a group, two shown
    // placements; the limit is 1, so the walk over the file being written
    // runs out. The definition's guide is kept and claims the document's
    // copy at the source's pose, so nothing is written at the model level
    // and the reopened file shows the guide once. Traced only: at fd329494
    // the `None` path keeps the definition's guide and writes the
    // document's copy again at the model level, so the guide shows twice.
    let mut wrong = Vec::new();
    for target in BOTH {
        for kind in [GdKind::Line, GdKind::Point] {
            let label = format!("{target:?} {kind:?}");
            let bytes = hew_file_edited(&gd_doc_component(), target, |m| {
                let c = gd_component_def(m);
                gd_add(m, Some(c), kind, GD_LOCAL, 900_101, false);
            });
            let (doc, src) = open(&bytes).unwrap();
            assert_eq!(doc.guide_ids().len(), 1, "{label}");
            let saved =
                skp_export::save_with_guide_walk_limit(&doc, target, env(), Some(&src), 1).unwrap();
            let (back, _) = open(&saved.export.bytes).unwrap();
            if back.guide_ids().len() != 1 {
                wrong.push(format!(
                    "{label}: the reopened file shows {} guides, want 1",
                    back.guide_ids().len()
                ));
            }
            let m = Model::parse(&saved.export.bytes).unwrap();
            let at_model = match kind {
                GdKind::Line => m.guides.iter().filter(|g| g.def_index.is_none()).count(),
                GdKind::Point => m
                    .geometry
                    .iter()
                    .filter(|r| r.def_index.is_none())
                    .map(|r| r.guide_points.len())
                    .sum(),
            };
            if at_model != 0 {
                wrong.push(format!(
                    "{label}: {at_model} written at the model level, want 0"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
