//! Drawn lines (sketch edges) as items of a line drawing.
//!
//! A sketch has edges and no surface here, so it becomes an [`Item`] whose
//! mesh holds only hard edges: solids hide it, the section cuts it, and it
//! hides nothing (a line-art print leaves the fills of drawn regions out).
//! Which lines are shown follows the viewport: the kernel's
//! [`Document::visible_sketch_ids`] for world drawing, and the drawing inside
//! each placed component that is not hidden.

use crate::Item;
use kernel::{Document, EntityRef, InstanceId, NodeId, Point3, RenderRoot, SketchId, Transform};
use std::collections::BTreeSet;
use tessellate::RenderMesh;

/// The lines of one sketch at one placement.
pub struct DrawnLines {
    pub mesh: RenderMesh,
    pub pose: Transform,
    /// The sketch's stable id, or the outermost instance's for drawing
    /// inside a component.
    pub sid: u64,
}

impl DrawnLines {
    pub fn as_item(&self) -> Item<'_> {
        Item {
            mesh: &self.mesh,
            pose: self.pose,
            sid: self.sid,
        }
    }
}

fn push_lines(
    doc: &Document,
    sketch: SketchId,
    pose: Transform,
    owner: &EntityRef,
    out: &mut Vec<DrawnLines>,
) {
    let (Some(s), Some(sid)) = (doc.sketch(sketch), doc.sid_of(owner)) else {
        return;
    };
    let edge_positions: Vec<f32> = s
        .edges()
        .values()
        .flat_map(|e| [e.from, e.to])
        .flat_map(|v| {
            let p = s.vertices()[v].position;
            [p.x as f32, p.y as f32, p.z as f32]
        })
        .collect();
    if edge_positions.is_empty() {
        return;
    }
    out.push(DrawnLines {
        mesh: RenderMesh {
            edge_positions,
            ..RenderMesh::default()
        },
        pose,
        sid,
    });
}

/// The shown world sketches of `doc`: what the viewport draws outside any
/// component.
pub fn world_lines(doc: &Document) -> Vec<DrawnLines> {
    let mut out = Vec::new();
    for s in doc.visible_sketch_ids() {
        push_lines(doc, s, Transform::IDENTITY, &EntityRef::Sketch(s), &mut out);
    }
    out
}

/// The drawing inside every placed component except the `hidden` instances,
/// nested components included.
pub fn instance_lines(doc: &Document, hidden: &BTreeSet<InstanceId>) -> Vec<DrawnLines> {
    let mut out = Vec::new();
    if !doc.has_definition_drawing() {
        return out;
    }
    for i in doc.instance_ids() {
        if hidden.contains(&i) {
            continue;
        }
        let (Some(def), Some(pose)) = (doc.instance_def(i), doc.instance_pose(i)) else {
            continue;
        };
        for (s, local) in doc.expanded_def_sketch_placements(def) {
            push_lines(doc, s, local.then(&pose), &EntityRef::Instance(i), &mut out);
        }
    }
    out
}

/// The drawing inside the components under `roots`. World sketches belong to
/// no root and are left out, as a print of the selection leaves them out.
///
/// # Errors
/// [`kernel::DocumentError`] as [`Document::occurrences`].
pub fn selection_lines(
    doc: &Document,
    roots: &[RenderRoot],
    hidden: &BTreeSet<InstanceId>,
) -> Result<Vec<DrawnLines>, kernel::DocumentError> {
    let mut out = Vec::new();
    if !doc.has_definition_drawing() {
        return Ok(out);
    }
    let mut seen = BTreeSet::new();
    for root in roots {
        let occ = match root {
            RenderRoot::Definition(def) => {
                for (s, local) in doc.expanded_def_sketch_placements(*def) {
                    push_lines(doc, s, local, &EntityRef::Component(*def), &mut out);
                }
                continue;
            }
            RenderRoot::Occurrence(occ) => occ,
        };
        for row in doc.occurrences(Some(&[(occ.path.clone(), occ.node)]), false)? {
            let (NodeId::Instance(i), Some(def)) = (row.node, row.definition) else {
                continue;
            };
            let top = row.path.first().copied().unwrap_or(i);
            if hidden.contains(&top) || !seen.insert((row.path.clone(), i)) {
                continue;
            }
            let Some((_, frame)) = doc.def_rendered_sketches(def) else {
                continue;
            };
            for s in doc.shown_def_rendered_sketches(def) {
                push_lines(
                    doc,
                    s,
                    frame.then(&row.pose),
                    &EntityRef::Instance(top),
                    &mut out,
                );
            }
        }
    }
    Ok(out)
}

/// Drops from `lines` every segment that one of `items` (or an earlier line)
/// already draws as a hard edge at the same pose: an edge a solid kept from
/// its profile is one line on paper, and one cut for a laser.
pub fn without_drawn_edges(mut lines: Vec<DrawnLines>, items: &[Item<'_>]) -> Vec<DrawnLines> {
    if lines.is_empty() {
        return lines;
    }
    let key = |pose: &Transform, seg: &[f32; 6]| {
        // `+ 0.0` gives the two zeros one key.
        let end = |i: usize| [0, 1, 2].map(|k| (seg[i + k] + 0.0).to_bits());
        (
            pose.to_affine().map(|v| (v + 0.0).to_bits()),
            crate::edge_key(end(0), end(3)),
        )
    };
    let mut drawn = BTreeSet::new();
    for item in items {
        for seg in item.mesh.edge_positions.as_chunks::<6>().0 {
            drawn.insert(key(&item.pose, seg));
        }
    }
    for l in &mut lines {
        let pose = l.pose;
        l.mesh.edge_positions = l
            .mesh
            .edge_positions
            .as_chunks::<6>()
            .0
            .iter()
            .filter(|seg| drawn.insert(key(&pose, seg)))
            .flatten()
            .copied()
            .collect();
    }
    lines.retain(|l| !l.mesh.edge_positions.is_empty());
    lines
}

/// `bbox` grown to hold `lines`; `None` stands for no box yet.
pub fn grow_bbox(bbox: Option<(Point3, Point3)>, lines: &[DrawnLines]) -> Option<(Point3, Point3)> {
    let mut acc = bbox;
    for l in lines {
        for v in l.mesh.edge_positions.as_chunks::<3>().0 {
            let p = l
                .pose
                .apply_point(Point3::new(v[0].into(), v[1].into(), v[2].into()));
            let (lo, hi) = acc.unwrap_or((p, p));
            acc = Some((
                Point3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z)),
                Point3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z)),
            ));
        }
    }
    acc
}
