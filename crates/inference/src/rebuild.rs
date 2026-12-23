//! Registering a [`Document`]'s objects, instances and sketches.
//!
//! The rest of the crate takes candidates one owner at a time. These are the
//! rules for which of a document's owners become candidates, and in what
//! order, so that every host of an [`InferenceScene`] picks alike.
//!
//! Registration order participates in candidate ranking tie-breaks, so it is
//! part of the behavior: owners go in the document's own deterministic order
//! (DEVELOPMENT.md rule 7).
//!
//! The document is only read (rule 1). Guides are not registered here, and
//! neither is the posed drawing of a definition open for editing: both
//! belong to the caller.

use std::collections::BTreeSet;

use kernel::{
    Document, InstanceId, ObjectId, Point3, Sketch, SketchCurveId, SketchEdgeId, SketchId,
    SketchVertexId,
};

use crate::{InferenceScene, SketchRegionFace};

/// Sketch `id`'s edges as `(edge id, curve, world endpoints)`, or `None` if
/// the sketch is unknown or gone. The edge id becomes snap provenance, and
/// the curve is the drawn curve chain the facet belongs to (`None` for a
/// plain line or a rectangle side), carried so a facet vertex's Endpoint
/// snap can name its curve for selection. Also what a renderer draws the
/// sketch's lines from. A definition's sketch answers in its own
/// definition-local coordinates.
#[allow(clippy::type_complexity)]
pub fn live_sketch_segments(
    doc: &Document,
    id: SketchId,
) -> Option<Vec<(SketchEdgeId, Option<SketchCurveId>, Point3, Point3)>> {
    let s = doc.sketch(id)?;
    let mut out = Vec::with_capacity(s.edges().len());
    for (eid, edge) in s.edges() {
        let a = s.vertices()[edge.from].position;
        let b = s.vertices()[edge.to].position;
        out.push((eid, edge.curve, a, b));
    }
    Some(out)
}

/// Sketch `id`'s vertices as `(vertex id, position)` pairs for per-vertex
/// picking, or `None` if the sketch is unknown or gone. Every sketch edge is
/// real, visible geometry, so every edge endpoint is pickable, each once, in
/// the order the edges first name them.
fn live_sketch_vertices(doc: &Document, id: SketchId) -> Option<Vec<(SketchVertexId, Point3)>> {
    let s = doc.sketch(id)?;
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for edge in s.edges().values() {
        for vid in [edge.from, edge.to] {
            if seen.insert(vid) {
                out.push((vid, s.vertices()[vid].position));
            }
        }
    }
    Some(out)
}

/// Face candidates for sketch `s`'s closed regions: the outer boundary and
/// every hole, on the sketch plane
/// (see [`InferenceScene::add_sketch_faces`]). A loop with no face
/// (`kernel` sketch module, rule 6) is no face to snap to. Region iteration
/// is `SlotMap` slot order, which is deterministic (DEVELOPMENT.md rule 7),
/// so the registered face order, and thus any OnFace tie-break, is
/// reproducible.
fn live_sketch_faces(s: &Sketch) -> Vec<SketchRegionFace> {
    let plane = s.plane();
    s.regions()
        .iter()
        .filter(|(_, r)| !r.faceless)
        .map(|(rid, r)| {
            let pos = |vid: &SketchVertexId| s.vertices()[*vid].position;
            SketchRegionFace {
                region: rid,
                plane,
                boundary: r.outer.iter().map(pos).collect(),
                holes: r
                    .holes
                    .iter()
                    .map(|h| h.iter().map(pos).collect())
                    .collect(),
            }
        })
        .collect()
}

impl InferenceScene {
    /// An empty scene that keeps this one's view settings: whether guides
    /// and axes snap, the face policy, and the editing scope. Those are the
    /// window's, not the document's, so rebuilding the candidates must not
    /// quietly change them. A caller replacing the document drops the scope
    /// itself, since its ids name the old document.
    pub fn fresh_with_view_settings(&self) -> InferenceScene {
        let mut fresh = InferenceScene::new();
        fresh.set_guides_enabled(self.guides_enabled());
        fresh.set_axes_enabled(self.axes_enabled());
        fresh.set_face_policy(self.face_policy());
        fresh.set_pick_scope(self.pick_scope().cloned());
        fresh
    }

    /// Registers a world instance's definition members, one lightweight
    /// placement each at the instance pose. Adds only: the caller has
    /// cleared the instance's earlier placements, and leaves out an instance
    /// it hides. A no-op for a stale instance.
    ///
    /// Nested definitions register every leaf placement at its fully
    /// composed pose, all owned by the outermost instance, so a pick still
    /// reports the world instance and [`InferenceScene::remove_instance`]
    /// drops the whole family at once. A member hidden in the definition
    /// (user-hidden, or on a hidden tag) is neither drawn nor snapped to.
    ///
    /// A member's definition-space geometry is registered (deferred, see
    /// [`InferenceScene::set_def_member_deferred`]) only if the scene does
    /// not hold it yet, so a caller whose definition geometry changed drops
    /// it with [`InferenceScene::remove_def_member`] first, and registering
    /// N instances of one definition takes its geometry once.
    pub fn register_instance(&mut self, doc: &Document, instance: InstanceId) {
        // A definition-owned member instance never registers directly: its
        // pose is def-local, not world, and its geometry arrives through the
        // outer world instances' expanded placements below. Touch lists from
        // definition edits legitimately include member instances, so this is
        // a skip, not a bug.
        if !doc.instance_is_world(instance) {
            return;
        }
        let (Some(def), Some(pose)) = (doc.instance_def(instance), doc.instance_pose(instance))
        else {
            return;
        };
        let shown = doc.expanded_def_placements_shown(def);
        // The occurrence counts every entry of a member, hidden ones too,
        // before the shown check: it is the index `Document::member_placements`
        // gives, so a hidden leg never renumbers the others.
        let mut seen: std::collections::BTreeMap<ObjectId, u32> = std::collections::BTreeMap::new();
        for ((m, local), shown) in doc.expanded_def_placements(def).into_iter().zip(shown) {
            let counter = seen.entry(m).or_insert(0);
            let occurrence = *counter;
            *counter += 1;
            if !shown {
                continue;
            }
            if !self.has_def_member(m) {
                let Some(object) = doc.object(m) else {
                    continue;
                };
                self.set_def_member_deferred(m, object);
            }
            self.add_placement_at(instance, m, &local.then(&pose), occurrence);
        }
    }

    /// Registers every visible world object (at identity, its geometry
    /// deferred: [`InferenceScene::add_object_deferred`]) and then every
    /// instance ([`InferenceScene::register_instance`]), leaving out the
    /// ones in the hidden sets. Definition members reach the scene only
    /// through their instances. The scene holds no solid candidates on entry:
    /// it is fresh, or [`InferenceScene::reregister_solids`] cleared it.
    pub fn register_solids(
        &mut self,
        doc: &Document,
        hidden_objects: &BTreeSet<ObjectId>,
        hidden_instances: &BTreeSet<InstanceId>,
    ) {
        for id in doc.visible_object_ids() {
            if !hidden_objects.contains(&id)
                && let Some(object) = doc.object(id)
            {
                self.add_object_deferred(id, object);
            }
        }
        for iid in doc.instance_ids() {
            if !hidden_instances.contains(&iid) {
                self.register_instance(doc, iid);
            }
        }
    }

    /// Rebuilds the object and instance candidates to match new hidden sets,
    /// which replace whatever the last call held. Hidden geometry is neither
    /// snapped to nor picked. Guides and sketches are unaffected.
    pub fn reregister_solids(
        &mut self,
        doc: &Document,
        hidden_objects: &BTreeSet<ObjectId>,
        hidden_instances: &BTreeSet<InstanceId>,
    ) {
        // One wholesale clear. Per-id removal would scan the candidate
        // vectors once per registered owner, quadratic on documents with
        // many instances.
        self.clear_solids();
        self.register_solids(doc, hidden_objects, hidden_instances);
    }

    /// Registers sketch `id`'s edges, vertices, curve rims, polygon centers
    /// and region faces, replacing what it registered before. An unknown or
    /// gone sketch, or one that is not shown ([`Document::sketch_shown`]:
    /// hidden by its tags or by a holding group), is only removed.
    ///
    /// Returns `true` for a definition's sketch, which is also only removed:
    /// it has no world position of its own, and registering its
    /// definition-local coordinates would make a phantom at the origin. A
    /// caller that shows it posed through an instance registers that itself.
    pub fn register_sketch(&mut self, doc: &Document, id: SketchId) -> bool {
        self.remove_sketch(id);
        if doc.sketch_owner_component(id).is_some() {
            return true;
        }
        if !doc.sketch_shown(id) {
            return false;
        }
        if let Some(segments) = live_sketch_segments(doc, id) {
            self.add_sketch_edges(id, &segments);
        }
        if let Some(vertices) = live_sketch_vertices(doc, id) {
            self.add_sketch_vertices(id, &vertices);
        }
        if let Some(s) = doc.sketch(id) {
            self.set_sketch_detached(id, s.detached());
            // Curve rims: a drawn circle or arc's exact center, quadrants
            // and tangents snap before any extrusion.
            self.add_sketch_curves(id, &s.curve_rims());
            // Polygon centers ride the same registration. The two sets are
            // disjoint (`curve_rims` is circles only, `polygon_centers`
            // polygons only), so no center is offered twice.
            self.add_sketch_polygon_centers(id, &s.polygon_centers());
            // Each closed region is a hoverable, occluding face: the cursor
            // snaps on its fill, and it hides what is behind it.
            self.add_sketch_faces(id, &live_sketch_faces(s));
        }
        false
    }

    /// Registers every visible sketch ([`Document::visible_sketch_ids`],
    /// which holds no definition's sketch).
    pub fn register_sketches(&mut self, doc: &Document) {
        for sid in doc.visible_sketch_ids() {
            self.register_sketch(doc, sid);
        }
    }

    /// Drops every sketch candidate and registers the visible sketches
    /// again ([`InferenceScene::register_sketches`]). Run after anything
    /// that changes which sketches are shown outside a `DocChange` (a node
    /// hidden or shown, a tag toggled, a Scene applied). A caller that
    /// registers a definition's sketches posed through an instance
    /// registers those again itself.
    pub fn reregister_sketches(&mut self, doc: &Document) {
        self.clear_sketches();
        self.register_sketches(doc);
    }
}
