//! Saving a document back over the `.skp` it came from: the model starts
//! as the source file's own, and the document's tree is written into it
//! reusing the source's records for everything that has not changed.
//!
//! - **Kept as the file has them**: styles, rendering and shadow settings,
//!   fonts and annotation defaults, units, classifications, watermarks,
//!   texts and dimensions, every definition (a component SketchUp keeps in
//!   its library stays, placed or not), images, polylines, section planes,
//!   layer colors, materials' undecoded parts, and every dictionary the
//!   document has no say over.
//! - **Reused**: an unchanged Object keeps its group's definition and
//!   placement (pid, GUID) — every soft edge, curve, texture placement,
//!   back material and per-face layer of it; an unchanged group keeps its
//!   whole subtree; an instance of an unchanged definition places the
//!   file's definition, with the paint its placement passed down; the
//!   model's loose geometry stays when every Object standing for it is
//!   unchanged and present.
//! - **Rewritten from the document**: anything changed or new, written as
//!   [`crate::author`] writes it (a changed definition in place of its
//!   file record, keeping its name and GUID), with the persistent ids of
//!   the placements it replaces, so scenes keep naming them.
//! - **Merged**: materials and layers by name, or the record each stood
//!   for before a rename, one record apiece (the document's colors,
//!   visibility and attributes win, and what was deleted goes unless
//!   kept content uses it); scenes by name (the document's
//!   camera, hidden nodes, hidden layers and cut; the file's style,
//!   shadows, axes, thumbnail and hidden faces stay); guides and section
//!   planes by position.

use std::collections::{BTreeMap, BTreeSet};

use kernel::{
    AttrTarget, ComponentId, Document, EntityRef, Guide, GuideId, NodeId, Point3, SectionPlaneState,
};
use skpwright::{Model, Owner, PlacedInstance, SceneProperties, Value};

use crate::source::{DefSource, NodeSource, entity};
use crate::{
    Author, Export, ExportError, Frame, Origin, PlacementRef, RunBuf, SkpSource, Target, WriteEnv,
    camera, dicts, same_look, same_plane, skp_plane, transform13,
};

/// Where a placement sits in a file: its list (a geometry run) and its
/// position in that list.
pub(crate) type Site = (usize, usize);

/// A placement inside a component definition ([`Reuse::in_defs`]).
pub(crate) struct InDefinition {
    placed: PlacedInstance,
    /// Its pose in the component definition's frame (row-major 4×4, meters).
    pose: [f64; 16],
    /// The component definition's list.
    base: usize,
}

/// What the merge knows about the source file.
pub(crate) struct Reuse {
    /// The hatch pattern of each hatched placement of the file, by the
    /// placement's pid: the file names one by its place among the runs'
    /// placements, which the save moves, so the hatches are set aside at
    /// the open and put back by pid ([`Author::instance_hatch_on_source`]).
    pub(crate) hatch_by_pid: BTreeMap<u32, usize>,
    /// Persistent ids of the file's placements the document never read in
    /// ([`SkpSource::unread`]): the file's, carried as they are wherever
    /// their list is rewritten.
    pub(crate) unread: BTreeSet<u32>,
    /// The root list's placements never read in, with their dictionaries.
    pub(crate) carried_root: Vec<(PlacedInstance, Vec<skpwright::Dictionary>)>,
    /// A rewritten definition's placements never read in, by its run.
    pub(crate) carried_runs: BTreeMap<usize, Vec<(PlacedInstance, Vec<skpwright::Dictionary>)>>,
    pub(crate) source: SkpSource,
    /// The source's root list.
    pub(crate) root: usize,
    /// Every placement reached from the root through groups, by pid. One
    /// inside a group definition placed several times is reached once per
    /// copy, under the same pid: its pose per copy is in `poses`.
    pub(crate) placements: BTreeMap<u32, PlacedInstance>,
    /// The same placements by where they sit in the file, its list and its
    /// position in that list: a placement is addressed by these, and the
    /// pid is data it carries, which another placement may carry too.
    pub(crate) placements_at: BTreeMap<Site, PlacedInstance>,
    /// Every placement of the file by the pid it carries: the sites, in
    /// file order. A pid with more than one is carried by several.
    pub(crate) sites_of_pid: BTreeMap<u32, Vec<Site>>,
    /// Where the placement the world pose in `poses` is for sits: the
    /// pose of a placement by its pid path and its own site, which tells
    /// apart two placements of one list that carry one pid.
    pub(crate) poses_at: BTreeMap<(Site, Vec<u32>), [f64; 16]>,
    /// Placements of a pid several placements carry that were put back:
    /// each is put back once, whatever its pid.
    pub(crate) used_sites: BTreeSet<Site>,
    /// The world pose (row-major 4×4, meters) of each placement reached
    /// from the root through groups, by the pids of the group placements
    /// on the way to it and its own, outermost first.
    pub(crate) poses: BTreeMap<Vec<u32>, [f64; 16]>,
    /// Every placement inside a component definition, in its own list or
    /// down the groups placed once there, by where it sits.
    pub(crate) in_defs: BTreeMap<Site, InDefinition>,
    /// Map indexes of the group definitions other copies share: placed more
    /// than once, or placed inside a definition that is.
    pub(crate) copied_defs: BTreeSet<u32>,
    /// Pids of the placements and placed images inside a group definition
    /// placed more than once (directly, or inside another such definition):
    /// that definition stays in the file for the copies left as they are,
    /// with these pids in it, so a node written anywhere else takes a fresh
    /// pid rather than one of these, which the writer would renumber.
    pub(crate) copied: BTreeSet<u32>,
    /// The file's placed images, by pid, wherever they were: what an
    /// image's instance is written back as when its list is rewritten.
    pub(crate) images: BTreeMap<u32, skpwright::ImagePlacement>,
    /// Pids written so far: one placement per pid.
    pub(crate) used: BTreeSet<u32>,
    /// Pids some other entity of the file also carries (a 2017 file reuses
    /// ids inside definitions). The writer would renumber a root placement
    /// that took one; such a placement takes a fresh id here instead, so
    /// the next save knows it.
    pub(crate) shared: BTreeSet<u32>,
    /// Component definitions by name, for the names only one has.
    pub(crate) def_by_name: BTreeMap<String, usize>,
    /// Component definitions by name and place among their namesakes in
    /// file order ([`DefSource::nth`]).
    pub(crate) def_by_place: BTreeMap<(String, usize), usize>,
    /// The name each file component definition a live Hew component stands
    /// for takes in this save: the component's name. What a definition is
    /// numbered apart from is the names the others will have, not the ones
    /// they hold before their own rewrite.
    pub(crate) def_name_after: BTreeMap<usize, String>,
    /// The hidden edges bounding no face of each definition rewritten in
    /// place, by its run: the document never held them.
    pub(crate) def_hidden_edges: BTreeMap<usize, HiddenEdges>,
    /// Definitions rewritten in place: map index -> their run.
    pub(crate) replace_runs: BTreeMap<u32, usize>,
    /// Source definitions already claimed for an in-place rewrite.
    pub(crate) claimed_defs: BTreeSet<usize>,
    /// The paint a reused definition's placements pass down.
    pub(crate) def_paint: BTreeMap<ComponentId, u16>,
    /// Keep the source's loose geometry as it is.
    pub(crate) keep_loose: bool,
    /// Objects standing for the source's loose geometry that are written
    /// loose again (when it is not kept).
    pub(crate) loose_objects: Vec<kernel::ObjectId>,
    /// What the source's loose faces and edges carried that a document
    /// does not, for the ones written again where they were.
    pub(crate) loose_attrs: LooseAttrs,
    /// The world poses of the shown placements, in the source, of the
    /// definitions that hold guides: what the importer turned into world
    /// guides. A definition without an entry had no shown placement.
    pub(crate) guides_source_poses: BTreeMap<usize, Vec<kernel::Transform>>,
    /// The most shown placements the walk over the file being written
    /// (`guides_on_source`) goes through before it gives up.
    pub(crate) guide_walk_limit: usize,
    /// The world poses of the shown placements of the definitions that hold
    /// a dimension or a text in the source: where the importer showed those
    /// annotations from.
    pub(crate) annotation_open_poses: BTreeMap<usize, Vec<kernel::Transform>>,
    /// The world pose, in the source, of the placement each anchor path of
    /// a dimension or text names: where an anchored record was attached
    /// when the importer showed it.
    pub(crate) annotation_open_paths: BTreeMap<Vec<u32>, [f64; 16]>,
    /// The source's loose geometry is Hew's own (`loose_built`).
    pub(crate) source_loose_built: bool,
    /// Group definitions rewritten in place whose placement moved to the
    /// identity (the file posed the group elsewhere), by map index: the
    /// records left in them — dimensions, texts, guides, guide points —
    /// were in the old frame, so the document's own are
    /// written instead.
    pub(crate) reframed_defs: BTreeSet<usize>,
    /// The root list's hidden edges that bound no face, set aside when the
    /// loose geometry is rewritten: the document never held them.
    pub(crate) hidden_edges: HiddenEdges,
    /// The file's dictionaries of each placement, by its site: what of them
    /// the import could not read goes back on the placement that is
    /// rewritten.
    pub(crate) placement_dicts: BTreeMap<Site, Vec<skpwright::Dictionary>>,
    /// The file's dictionaries of each definition rewritten in place, by
    /// map index, for the same.
    pub(crate) rewritten_def_dicts: BTreeMap<u32, Vec<skpwright::Dictionary>>,
    /// What the root list's drawing carried that Hew cannot model, when
    /// it is rewritten ([`SketchCarry`]).
    pub(crate) sketch_carry: SketchCarry,
    /// The section plane the document opened with.
    pub(crate) opened_section: Option<SectionPlaneState>,
    /// Its id in the file: the plane Hew took, which a twin lying on the
    /// same plane is not.
    pub(crate) opened_section_pid: Option<u32>,
    /// For each document scene whose cut is still the one its file scene
    /// shows, in order: the file scene's own active planes.
    pub(crate) scene_cuts: Vec<Option<Vec<u32>>>,
}

impl Reuse {
    /// The file component definition `ds` stands for: by its name and
    /// place among namesakes when the source knows the place, else by a
    /// name no other component definition has.
    fn file_def(&self, ds: &DefSource) -> Option<usize> {
        match ds.nth {
            Some(n) => self.def_by_place.get(&(ds.name.clone(), n)).copied(),
            None => self.def_by_name.get(&ds.name).copied(),
        }
    }
}

/// Edges of a list that bound no face, with what they need to be written
/// again: each edge's ends, its curve and its dictionaries.
#[derive(Default)]
pub(crate) struct HiddenEdges {
    edges: Vec<(
        [[f64; 3]; 2],
        skpwright::MeshEdge,
        Vec<skpwright::Dictionary>,
    )>,
    curves: BTreeMap<u32, skpwright::Curve>,
}

impl HiddenEdges {
    fn of(model: &Model, ri: usize) -> Self {
        let run = &model.geometry[ri];
        let mesh = &run.mesh;
        let key = |a: u32, b: u32| (a.min(b), a.max(b));
        let mut on_face = BTreeSet::new();
        for f in &mesh.faces {
            for ring in std::iter::once(&f.outer).chain(f.holes.iter()) {
                for k in 0..ring.len() {
                    on_face.insert(key(ring[k], ring[(k + 1) % ring.len()]));
                }
            }
        }
        let mut out = Self::default();
        for (ei, e) in mesh.edges.iter().enumerate() {
            if !e.hidden || on_face.contains(&key(e.v0, e.v1)) {
                continue;
            }
            let ends = [mesh.vertices[e.v0 as usize], mesh.vertices[e.v1 as usize]];
            if !ends.iter().flatten().all(|c| c.is_finite()) {
                continue;
            }
            if let Some(c) = e.curve
                && let Some(curve) = run.curves.get(c as usize)
            {
                out.curves.insert(c, curve.clone());
            }
            let dicts = model
                .dictionaries
                .iter()
                .filter(|a| a.owner == Owner::Edge(ri, ei))
                .flat_map(|a| a.dictionaries.iter())
                // (Hew's own names a sketch of the list as it was.)
                .filter(|d| d.name != dicts::HEW)
                .cloned()
                .collect();
            out.edges.push((ends, *e, dicts));
        }
        out
    }

    /// The same edges moved by the row-major pose `w` (meters).
    fn posed(mut self, w: &[f64; 16]) -> Self {
        let at = |p: [f64; 3]| -> [f64; 3] {
            std::array::from_fn(|r| {
                w[r * 4] * p[0] + w[r * 4 + 1] * p[1] + w[r * 4 + 2] * p[2] + w[r * 4 + 3]
            })
        };
        let turn = |v: [f64; 3]| -> [f64; 3] {
            std::array::from_fn(|r| w[r * 4] * v[0] + w[r * 4 + 1] * v[1] + w[r * 4 + 2] * v[2])
        };
        for (ends, _, _) in &mut self.edges {
            *ends = ends.map(at);
        }
        // An arc keeps its shape and turn under a rotation only; under any
        // other pose its edges stay, as a plain curve.
        let det = w[0] * (w[5] * w[10] - w[6] * w[9]) - w[1] * (w[4] * w[10] - w[6] * w[8])
            + w[2] * (w[4] * w[9] - w[5] * w[8]);
        let rigid = det > 0.0
            && (0..3).all(|i| {
                (0..3).all(|j| {
                    let dot: f64 = (0..3).map(|k| w[k * 4 + i] * w[k * 4 + j]).sum();
                    (dot - if i == j { 1.0 } else { 0.0 }).abs() < 1e-9
                })
            });
        for c in self.curves.values_mut() {
            c.arc = c.arc.take().filter(|_| rigid).map(|a| skpwright::Arc {
                center_m: at(a.center_m),
                normal: turn(a.normal),
                x_axis_m: turn(a.x_axis_m),
                y_axis_m: turn(a.y_axis_m),
                ..a
            });
        }
        self
    }
}

/// Whether an Object read from loose geometry now has state that only a
/// placement can carry: a lock (OW-1), a name of its own, attributes, a
/// scene that hides it, or lines drawn on it.
fn needs_placement(doc: &Document, o: kernel::ObjectId) -> bool {
    let entity = EntityRef::Object(o);
    doc.node_locked(NodeId::Object(o))
        || doc.object_name(o) != Some(skp_import::LOOSE_NAME)
        || !doc.object_owned_sketches(o).is_empty()
        || doc
            .attr_get(&AttrTarget::Entity(entity.clone()))
            .ok()
            .flatten()
            .is_some_and(|d| !d.is_empty())
        || doc.sid_of(&entity).is_some_and(|sid| {
            doc.scenes()
                .iter()
                .any(|s| s.hidden_nodes.as_ref().is_some_and(|n| n.contains(&sid)))
        })
}

/// How many line styles skpwright's writer accepts for a tag: its
/// `LINE_STYLE_COUNT` in `build26x.rs`, which the crate does not export.
/// A style at this index or later is a custom one it cannot write.
const WRITABLE_LINE_STYLES: usize = 12;

/// The most placements the save-back walk ([`Author::on_source`]) may go
/// through: the importer's own bound on the tree it composes.
const WALK_BUDGET: usize = 4 * kernel::MAX_EXPANDED_PLACEMENTS;

/// Whether the walk `Author::on_source` makes from the root list, down
/// every path of group placements (one that places a list already above it
/// left out), goes through no more than [`WALK_BUDGET`] placements. The
/// importer composes a cyclic file the cheap way once its own work budget
/// is spent, a tree smaller than the paths the walk takes; a file over this
/// budget is saved as a new one, never refused. Counts without building
/// anything.
fn walk_within_budget(model: &Model) -> bool {
    let Some(root) = model.geometry.iter().position(|r| r.def_index.is_none()) else {
        return true;
    };
    let run_of: BTreeMap<usize, usize> = model
        .geometry
        .iter()
        .enumerate()
        .filter_map(|(ri, r)| Some((r.def_index?, ri)))
        .collect();
    enum Step {
        Enter(usize),
        Leave(usize),
    }
    let mut above = vec![false; model.geometry.len()];
    let mut stack = vec![Step::Enter(root)];
    let mut work = 0usize;
    while let Some(step) = stack.pop() {
        match step {
            Step::Leave(ri) => above[ri] = false,
            Step::Enter(ri) => {
                above[ri] = true;
                stack.push(Step::Leave(ri));
                let placed = &model.geometry[ri].placed;
                work = work.saturating_add(placed.len());
                if work > WALK_BUDGET {
                    return false;
                }
                for p in placed.iter().filter(|p| p.is_group) {
                    if let Some(&child) = run_of.get(&(p.defref as usize))
                        && !above[child]
                    {
                        stack.push(Step::Enter(child));
                    }
                }
            }
        }
    }
    true
}

/// The world pose of each list's first placement, walking the placements
/// from the root list `root` in order, as an open of the written file does.
fn first_poses(model: &Model, root: usize) -> BTreeMap<usize, kernel::Transform> {
    let run_of: BTreeMap<u32, usize> = model
        .geometry
        .iter()
        .enumerate()
        .filter_map(|(ri, r)| Some((r.def_index? as u32, ri)))
        .collect();
    fn walk(
        model: &Model,
        run_of: &BTreeMap<u32, usize>,
        ri: usize,
        world: &[f64; 16],
        depth: usize,
        out: &mut BTreeMap<usize, kernel::Transform>,
    ) {
        for p in &model.geometry[ri].placed {
            let Some(&child) = run_of.get(&p.defref) else {
                continue;
            };
            if depth >= 64 || out.contains_key(&child) {
                continue;
            }
            let at = mat_mul(world, &mat_of(&p.transform));
            let rows: [f64; 12] = at[..12].try_into().expect("12 affine entries");
            out.insert(child, kernel::Transform::from_affine(&rows));
            walk(model, run_of, child, &at, depth + 1, out);
        }
    }
    let mut out = BTreeMap::new();
    walk(model, &run_of, root, &IDENTITY, 0, &mut out);
    out
}

/// Every placement's dictionaries, by where it sits.
fn placement_dictionaries(model: &Model) -> BTreeMap<Site, Vec<skpwright::Dictionary>> {
    let mut out: BTreeMap<Site, Vec<skpwright::Dictionary>> = BTreeMap::new();
    for a in &model.dictionaries {
        if let Owner::Instance(ri, pi) = a.owner
            && model
                .geometry
                .get(ri)
                .and_then(|r| r.placed.get(pi))
                .is_some_and(|p| p.pid != 0)
        {
            out.entry((ri, pi))
                .or_insert_with(|| a.dictionaries.clone());
        }
    }
    out
}

/// `ours`, with what the import could not read of the file's dictionaries
/// `theirs` for the same owner put back ([`dicts::with_unread`]).
pub(crate) fn keep_unread(
    theirs: &[skpwright::Dictionary],
    ours: Vec<skpwright::Dictionary>,
) -> Vec<skpwright::Dictionary> {
    let owner = Owner::Model;
    let old = [skpwright::Attributes {
        owner,
        dictionaries: theirs.to_vec(),
    }];
    dicts::with_unread(&old, &owner, ours)
}

/// Whether two cuts are one: the same plane, keeping the same side,
/// switched the same way.
fn same_cut(a: Option<SectionPlaneState>, b: Option<SectionPlaneState>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.active == b.active
                && (a.normal - b.normal).length() < 1e-6
                && a.normal.dot(a.origin - b.origin).abs() < 1e-6
        }
        _ => false,
    }
}

/// Per-face and per-edge state of the source's loose geometry — layer,
/// hidden, shadows — keyed by where each is (Hew keeps a tag per Object,
/// not per face, and no hidden faces). Rewritten loose geometry takes it
/// back wherever a face or an edge is still where it was.
#[derive(Default)]
pub(crate) struct LooseAttrs {
    faces: BTreeMap<Vec<[i64; 3]>, LooseFace>,
    edges: BTreeMap<[[i64; 3]; 2], (u16, bool)>,
}

/// A loose face's layer, hidden flag, casts and receives shadows, and
/// whether every face of its connected piece was hidden (what made an open
/// read the piece as a hidden Object).
type LooseFace = (u16, bool, bool, bool, bool);

fn micron(p: [f64; 3]) -> [i64; 3] {
    p.map(|v| (v * 1e6).round() as i64)
}

impl LooseAttrs {
    fn face_key(mesh: &skpwright::Mesh, outer: &[u32]) -> Vec<[i64; 3]> {
        let mut k: Vec<[i64; 3]> = outer
            .iter()
            .map(|&i| micron(mesh.vertices[i as usize]))
            .collect();
        k.sort();
        k
    }

    fn edge_key(mesh: &skpwright::Mesh, a: u32, b: u32) -> [[i64; 3]; 2] {
        let mut k = [
            micron(mesh.vertices[a as usize]),
            micron(mesh.vertices[b as usize]),
        ];
        k.sort();
        k
    }

    pub(crate) fn of(mesh: &skpwright::Mesh) -> Self {
        // Connected pieces, as an open splits loose geometry: vertices
        // joined through each face's rings.
        let mut parent: Vec<usize> = (0..mesh.vertices.len()).collect();
        fn find(p: &mut [usize], mut x: usize) -> usize {
            while p[x] != x {
                p[x] = p[p[x]];
                x = p[x];
            }
            x
        }
        for f in &mesh.faces {
            let mut ring = f.outer.iter().chain(f.holes.iter().flatten());
            let Some(&first) = ring.next() else { continue };
            for &v in ring {
                let (a, b) = (
                    find(&mut parent, first as usize),
                    find(&mut parent, v as usize),
                );
                parent[a] = b;
            }
        }
        let piece_of = |parent: &mut [usize], f: &skpwright::MeshFace| {
            f.outer.first().map(|&v| find(parent, v as usize))
        };
        let mut piece_hidden: BTreeMap<usize, bool> = BTreeMap::new();
        for f in &mesh.faces {
            if let Some(p) = piece_of(&mut parent, f) {
                *piece_hidden.entry(p).or_insert(true) &= f.hidden;
            }
        }
        let mut out = Self::default();
        for f in &mesh.faces {
            let whole = piece_of(&mut parent, f)
                .and_then(|p| piece_hidden.get(&p).copied())
                .unwrap_or(false);
            out.faces.insert(
                Self::face_key(mesh, &f.outer),
                (
                    f.layer,
                    f.hidden,
                    f.casts_shadows,
                    f.receives_shadows,
                    whole,
                ),
            );
        }
        for e in &mesh.edges {
            out.edges
                .insert(Self::edge_key(mesh, e.v0, e.v1), (e.layer, e.hidden));
        }
        out
    }

    /// The source's state on an Object's geometry written inside a group of
    /// its own: faces and edges keep their own layer, hidden flag and
    /// shadows where they are still where they were. An Object read from a
    /// piece whose every face was hidden was a hidden Object, which its
    /// placement says now.
    pub(crate) fn apply_in_group(&self, mesh: &mut skpwright::Mesh, layer: u16) {
        let found: Vec<bool> = mesh
            .faces
            .iter()
            .filter_map(|f| self.faces.get(&Self::face_key(mesh, &f.outer)))
            .map(|s| s.4)
            .collect();
        let all_hidden = !found.is_empty() && found.iter().all(|&h| h);
        self.apply(mesh, 0, 0, layer, false);
        if all_hidden {
            mesh.faces.iter_mut().for_each(|f| f.hidden = false);
            mesh.edges.iter_mut().for_each(|e| e.hidden = false);
        }
    }

    /// Faces from `faces` and edges from `edges` on — one Object's, tagged
    /// `layer` and `hidden` or not — take the source's state where they
    /// are still where they were. The Object's tag wins when it no longer
    /// names the one layer its source faces shared (retagged in Hew, or a
    /// tag given to faces that were on several), and hiding the Object
    /// hides them all.
    pub(crate) fn apply(
        &self,
        mesh: &mut skpwright::Mesh,
        faces: usize,
        edges: usize,
        layer: u16,
        hidden: bool,
    ) {
        let found: Vec<Option<LooseFace>> = (faces..mesh.faces.len())
            .map(|i| {
                self.faces
                    .get(&Self::face_key(mesh, &mesh.faces[i].outer))
                    .copied()
            })
            .collect();
        let source_layers: BTreeSet<u16> = found.iter().flatten().map(|s| s.0).collect();
        let retagged = match source_layers.len() {
            0 => true,
            1 => source_layers.first() != Some(&layer),
            _ => layer != 0,
        };
        for (i, s) in (faces..mesh.faces.len()).zip(found) {
            let f = &mut mesh.faces[i];
            f.layer = layer;
            if let Some((l, h, casts, receives, _)) = s {
                if !retagged {
                    f.layer = l;
                }
                f.hidden = h;
                f.casts_shadows = casts;
                f.receives_shadows = receives;
            }
            f.hidden |= hidden;
        }
        for i in edges..mesh.edges.len() {
            let key = Self::edge_key(mesh, mesh.edges[i].v0, mesh.edges[i].v1);
            let e = &mut mesh.edges[i];
            e.layer = layer;
            if let Some(&(l, h)) = self.edges.get(&key) {
                if !retagged {
                    e.layer = l;
                }
                e.hidden = h;
            }
            e.hidden |= hidden;
        }
    }
}

/// What the source's root drawing carried that Hew cannot model — each
/// edge's and face's hidden flag, layer, shadow flags and attribute
/// dictionaries (Hew's own `hew` dictionary aside) — keyed by where each
/// is: an edge by its two ends, a face by its outer ring, to a micron. The
/// free sketches written again give each piece still where it was its own
/// state back ([`Author::sketch_carry_on_source`]). Taken from the file
/// at every save, so the next save works from the file just written.
#[derive(Default)]
pub(crate) struct SketchCarry {
    edges: BTreeMap<[[i64; 3]; 2], Carried>,
    faces: BTreeMap<Vec<[i64; 3]>, Carried>,
}

/// One carried piece's state.
#[derive(Clone)]
struct Carried {
    hidden: bool,
    layer: u16,
    casts: bool,
    receives: bool,
    dicts: Vec<skpwright::Dictionary>,
}

impl SketchCarry {
    /// The pieces of the file's list `ri`. Two faces (or edges) at one key
    /// are coincident: neither is carried.
    fn of(model: &Model, ri: usize) -> Self {
        let mesh = &model.geometry[ri].mesh;
        let mut edge_dicts: BTreeMap<usize, Vec<skpwright::Dictionary>> = BTreeMap::new();
        let mut face_dicts: BTreeMap<usize, Vec<skpwright::Dictionary>> = BTreeMap::new();
        for a in &model.dictionaries {
            let (list, i) = match a.owner {
                Owner::Edge(r, i) if r == ri => (&mut edge_dicts, i),
                Owner::Face(r, i) if r == ri => (&mut face_dicts, i),
                _ => continue,
            };
            list.entry(i).or_default().extend(
                a.dictionaries
                    .iter()
                    // (Hew's own names sketches of the list as it was; the
                    // writer makes it afresh.)
                    .filter(|d| d.name != dicts::HEW)
                    .cloned(),
            );
        }
        let finite = |v: &u32| {
            mesh.vertices
                .get(*v as usize)
                .is_some_and(|p| p.iter().all(|c| c.is_finite()))
        };
        // The file's hidden edges that bound no face are `HiddenEdges`'s
        // to write, once, unless the document drew there; a line drawn over
        // one is the person's, so none of them is carried.
        let mut on_face = BTreeSet::new();
        for f in &mesh.faces {
            for ring in std::iter::once(&f.outer).chain(f.holes.iter()) {
                for k in 0..ring.len() {
                    let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
                    on_face.insert((a.min(b), a.max(b)));
                }
            }
        }
        let mut out = Self::default();
        let mut twice_e = BTreeSet::new();
        for (ei, e) in mesh.edges.iter().enumerate() {
            if ![e.v0, e.v1].iter().all(finite) {
                continue;
            }
            if e.hidden && !on_face.contains(&(e.v0.min(e.v1), e.v0.max(e.v1))) {
                continue;
            }
            let key = LooseAttrs::edge_key(mesh, e.v0, e.v1);
            let c = Carried {
                hidden: e.hidden,
                layer: e.layer,
                casts: e.casts_shadows,
                receives: e.receives_shadows,
                dicts: edge_dicts.remove(&ei).unwrap_or_default(),
            };
            if out.edges.insert(key, c).is_some() {
                twice_e.insert(key);
            }
        }
        let mut twice_f = BTreeSet::new();
        for (fi, f) in mesh.faces.iter().enumerate() {
            if f.outer.len() < 3 || !f.outer.iter().all(finite) {
                continue;
            }
            let key = LooseAttrs::face_key(mesh, &f.outer);
            let c = Carried {
                hidden: f.hidden,
                layer: f.layer,
                casts: f.casts_shadows,
                receives: f.receives_shadows,
                dicts: face_dicts.remove(&fi).unwrap_or_default(),
            };
            if out.faces.insert(key.clone(), c).is_some() {
                twice_f.insert(key);
            }
        }
        for k in twice_e {
            out.edges.remove(&k);
        }
        for k in twice_f {
            out.faces.remove(&k);
        }
        out
    }
}

/// A save: the file, and the source the next save builds on.
pub struct Saved {
    pub export: Export,
    pub source: SkpSource,
}

/// Save `doc` as a `.skp` in `target`. With `source` (the file the
/// document was opened from or last saved as, and its provenance) the save
/// builds on that file — see the module docs; without one, or when the
/// source cannot be read, it authors the file from the document alone, as
/// [`crate::export`] does. Either way the result carries the source for the
/// next save.
pub fn save(
    doc: &Document,
    target: Target,
    env: WriteEnv,
    source: Option<&SkpSource>,
) -> Result<Saved, ExportError> {
    save_in(doc, target, env, source, SaveUnits::Keep)
}

/// The display units a save writes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SaveUnits {
    /// A save back keeps the file's own units; a file written from the
    /// document alone takes SketchUp's defaults.
    #[default]
    Keep,
    /// A save back keeps the file's own units; a file written from the
    /// document alone takes these (the app's display units).
    New(crate::DisplayUnits),
    /// These, over a file's own units too (asked for by name).
    Set(crate::DisplayUnits),
}

/// [`save`] with the display units the file opens in ([`SaveUnits`]).
pub fn save_in(
    doc: &Document,
    target: Target,
    env: WriteEnv,
    source: Option<&SkpSource>,
    units: SaveUnits,
) -> Result<Saved, ExportError> {
    save_limited(
        doc,
        target,
        env,
        source,
        units,
        crate::SLOT_LIMIT,
        WALK_BUDGET,
    )
}

/// [`save`] with the slot ceiling replaced by `limit`, for specs (see
/// [`crate::export_with_slot_limit`]).
#[doc(hidden)]
pub fn save_with_slot_limit(
    doc: &Document,
    target: Target,
    env: WriteEnv,
    source: Option<&SkpSource>,
    limit: usize,
) -> Result<Saved, ExportError> {
    save_limited(
        doc,
        target,
        env,
        source,
        SaveUnits::Keep,
        limit.min(crate::SLOT_LIMIT),
        WALK_BUDGET,
    )
}

/// [`save`] with the limit on the walk that decides which guides a
/// definition keeps replaced by `limit`, for specs: a small file can then
/// reach the path a walk past the importer's bound takes.
#[doc(hidden)]
pub fn save_with_guide_walk_limit(
    doc: &Document,
    target: Target,
    env: WriteEnv,
    source: Option<&SkpSource>,
    limit: usize,
) -> Result<Saved, ExportError> {
    save_limited(
        doc,
        target,
        env,
        source,
        SaveUnits::Keep,
        crate::SLOT_LIMIT,
        limit,
    )
}

fn save_limited(
    doc: &Document,
    target: Target,
    env: WriteEnv,
    source: Option<&SkpSource>,
    units: SaveUnits,
    limit: usize,
    walk_limit: usize,
) -> Result<Saved, ExportError> {
    let doc = doc.session_closed();
    let source_in = source;
    let base = source.and_then(|s| {
        let m = Model::parse(&s.bytes).ok()?;
        // A model read only in part cannot be written back as the whole.
        // An opener that finds this never binds the file. (An opener also
        // leaves unbound a file whose reading ran out of data, which this
        // test does not see: a save never reaches such a file unless it
        // names it.)
        let partial = skp_import::read_in_part(&m);
        // Nor can one placed past what a document holds: no open read it,
        // and composing its tree does not end.
        let partial =
            partial || !skp_import::placements_within_limit(&m) || !walk_within_budget(&m);
        // Without provenance nothing can be told unchanged: building on a
        // file with content of its own would keep it beside the document's
        // copy of it. (A file whose content the document could not take —
        // loose edges only, or nothing — has none to double, nor has a
        // Hew file whose loose geometry is its drawing, taken whole by the
        // document, which is rewritten.)
        // `SkpSource::drops_file_content` mirrors `!(known || !content)`
        // for the openers: change the two together.
        let known = !s.nodes.is_empty() || !s.defs.is_empty();
        let content = skp_import::has_root_content(&m, s.root_drawing);
        (!partial && (known || !content)).then_some((m, s.clone()))
    });
    // Each placement a pid of its own, while the model is the file as the
    // source's sites were recorded against: before anything reads it.
    let base = base.map(|(mut m, mut s)| {
        crate::pids::lower_high_pids(&mut m, &mut s);
        unshare_placement_pids(&mut m, &mut s);
        (m, s)
    });
    // The earlier source's records in step with that, for what this save
    // leaves as it was (below).
    let earlier = base
        .as_ref()
        .map(|(_, s)| (s.nodes.clone(), s.defs.clone(), s.annotations.clone()));
    let fresh = base.is_none();
    let mut a = match base {
        Some((model, src)) => Author::on_source(&doc, model, src),
        None => Author::new(&doc),
    };
    a.folders = target.holds_folders();
    a.no_section_fill = target.release().is_some_and(|r| r.number() <= 17);
    a.slot_limit = limit;
    if let Some(r) = a.reuse.as_mut() {
        r.guide_walk_limit = walk_limit;
    }
    let mut authored = crate::author_with(a);
    let units = match units {
        SaveUnits::Set(u) => Some(u),
        SaveUnits::New(u) if fresh => Some(u),
        _ => None,
    };
    if let Some(u) = units {
        authored.model.units = u.over(authored.model.units.clone());
    }
    let (bytes, mut writer_notes) = crate::write(&authored.model, target, env)?;
    if let (Some(s), Target::Release(r)) = (source_in, target)
        && r.container() == skpwright::Container::Stream
    {
        writer_notes.extend(crate::unlisted_note(&s.bytes, r));
    }
    // Every stable id's entity, for the lookups below.
    let mut entities: BTreeMap<u64, &EntityRef> = BTreeMap::new();
    for (e, sid) in doc.sids() {
        entities.entry(sid).or_insert(e);
    }
    // Each written component definition's place among its namesakes, by
    // map index, in the order the file lists them.
    let mut nth_of: BTreeMap<usize, usize> = BTreeMap::new();
    let mut seen_names: BTreeMap<&str, usize> = BTreeMap::new();
    for d in &authored.model.definitions {
        if d.kind == skpwright::DefinitionKind::Component {
            let n = seen_names.entry(d.name.as_str()).or_insert(0);
            if let Some(map) = d.map_index {
                nth_of.insert(map, *n);
            }
            *n += 1;
        }
    }
    let gsk = crate::GroupSketches::of(&doc);
    let doc_sketch_sids: BTreeSet<u64> = doc
        .sketch_ids()
        .into_iter()
        .filter_map(|x| doc.sid_of(&EntityRef::Sketch(x)))
        .collect();
    let mut source = SkpSource {
        materials: authored.material_sources.clone(),
        nodes: authored
            .origins
            .iter()
            .filter_map(|(&sid, &origin)| {
                let node = node_of(&entities, sid)?;
                Some((
                    sid,
                    NodeSource {
                        origin,
                        geometry: match node {
                            NodeId::Object(o) => crate::object_hash(&doc, &gsk, o),
                            _ => 0,
                        },
                        node: crate::node_hash(&doc, &gsk, node),
                        path: Vec::new(),
                        at: None,
                    },
                ))
            })
            .collect(),
        defs: authored
            .def_sources
            .iter()
            .filter_map(|(&sid, (name, slot))| {
                let def = component_of(&entities, sid)?;
                Some((
                    sid,
                    DefSource {
                        name: name.clone(),
                        nth: authored
                            .def_maps
                            .get(&sid)
                            .and_then(|&map| nth_of.get(&(map as usize)))
                            .copied(),
                        slot: *slot,
                        hash: crate::def_hash(&doc, &gsk, def),
                    },
                ))
            })
            .collect(),
        loose: authored.loose_written,
        // The placements carried as the file's stay unread for the next
        // save, which cannot tell them from the document's own otherwise.
        unread: Some({
            let written: BTreeSet<u32> = authored
                .model
                .geometry
                .iter()
                .flat_map(|r| r.placed.iter().map(|p| p.pid))
                .collect();
            authored.unread.intersection(&written).copied().collect()
        }),
        // The file's records left in place still stand for the annotations
        // read from them.
        annotations: earlier
            .as_ref()
            .map(|(_, _, annotations)| {
                annotations
                    .iter()
                    .filter(|(sid, _)| {
                        crate::source::annotation_of(&doc, **sid)
                            .is_some_and(|id| authored.kept_annotations.contains(&id))
                    })
                    .map(|(&h, a)| (h, a.clone()))
                    .collect()
            })
            .unwrap_or_default(),
        layers: authored.tag_layers.clone(),
        scenes: authored
            .scene_sids
            .iter()
            .enumerate()
            .map(|(i, &sid)| (sid, i))
            .collect(),
        // The file's loose edges still standing for the document's drawing.
        loose_sketches: source
            .filter(|_| authored.loose_kept)
            .map(|s| {
                s.loose_sketches
                    .iter()
                    .filter(|(sid, _)| doc_sketch_sids.contains(*sid))
                    .map(|(&sid, &h)| (sid, h))
                    .collect()
            })
            .unwrap_or_default(),
        // What this save wrote as the file's drawing is the document's.
        root_drawing: true,
        // The tags the drawing was written under: the next save's record.
        sketch_tags: Some(crate::source::free_sketch_tags(&doc)),
        saved_as: None,
        bytes: bytes.clone(),
    };
    // What the earlier source knew and this save left as it was: a
    // definition reused whole, the definitions and placements inside it,
    // a group put back with its members. This save wrote none of them, so
    // it recorded nothing about them; without the earlier record the next
    // save could not tell an untouched nested definition from a new one
    // and would write it again under another name.
    if let Some((old_nodes, old_defs, _)) = earlier.as_ref() {
        let in_file: BTreeSet<u32> = authored
            .model
            .geometry
            .iter()
            .flat_map(|r| {
                r.placed
                    .iter()
                    .map(|p| p.pid)
                    .chain(r.images.iter().map(|im| im.pid))
            })
            .collect();
        let def_names: BTreeSet<&str> = authored
            .model
            .definitions
            .iter()
            .map(|d| d.name.as_str())
            .collect();
        for (&sid, ds) in old_defs {
            if !source.defs.contains_key(&sid)
                && component_of(&entities, sid).is_some()
                && def_names.contains(ds.name.as_str())
            {
                source.defs.insert(sid, ds.clone());
            }
        }
        for (&sid, ns) in old_nodes {
            // (Kept loose geometry records its Objects as it is written.)
            let still_placed = origin_pid(ns.origin).is_some_and(|p| in_file.contains(&p));
            if !source.nodes.contains_key(&sid) && still_placed && node_of(&entities, sid).is_some()
            {
                source.nodes.insert(sid, ns.clone());
            }
        }
    }
    // A release before 5 stores no dictionary to mark an annotation as the
    // document's, and the next save would leave its record beside the one it
    // writes. It is recorded under the hash no annotation has, so that save
    // writes it anew in the record's place.
    if let Target::Release(r) = target
        && r < skpwright::Release::R5
    {
        for (&id, &origin) in &authored.written_annotations {
            if let Some(sid) = doc.sid_of(&EntityRef::Annotation(id)) {
                let read = crate::source::AnnotationSource { origin, hash: 0 };
                source.annotations.insert(sid, read);
            }
        }
    }
    // A release before 2017 stores no persistent ids, so the file does not
    // hold the ones recorded above: the next save finds the entities under
    // those the file is read back with.
    // Where each node now is in the file written is recorded with them: the
    // document tree is what was written, its groups under those pids.
    match target {
        Target::Release(r) if r < skpwright::Release::R2017 => {
            let earlier = source_in.filter(|_| !fresh);
            source = crate::pids::rebound(source, &doc, target, &authored.model, &bytes, earlier);
        }
        _ => crate::source::record_paths(&doc, &mut source.nodes),
    }
    Ok(Saved {
        export: Export {
            bytes,
            simplified: authored.simplified.into_iter().collect(),
            writer_notes,
            pids: authored.pids,
        },
        source,
    })
}

/// Gives each placement of `model`, the file as read, a pid of its own,
/// and brings `source`, recorded against that same file, in step with it.
///
/// A placement whose pid another placement carries too has no stable
/// name: a save prunes and reorders the lists that hold it, and the writer
/// numbers it anew. So before anything reads the model, the first carrier
/// of each such pid (in list, then position, order) keeps it and each
/// later one takes a fresh pid past every pid the model holds. The
/// model's records that name a placement by pid follow: an annotation
/// anchor's paths, resolved a step at a time from the list the annotation
/// is in (the first carrier in each list), a scene's hidden set (every
/// carrier of a pid it hides), a list's relationships (the first carrier
/// in that list), and the name records (by GUID, else by definition and
/// transform). Dictionaries of a placement are owned by list and position
/// and need nothing.
///
/// The source's nodes follow by the site the open recorded for them; a
/// node of a shared pid with no site (an older blob) loses its record, so
/// it is written from the document rather than guessed. Its other paths
/// are resolved as an anchor's. Every node's site is then cleared: sites
/// are in the numbering of the file as read, which the save goes on to
/// change, and from here on each pid names one placement.
fn unshare_placement_pids(model: &mut Model, source: &mut SkpSource) {
    let mut sites_of: BTreeMap<u32, Vec<Site>> = BTreeMap::new();
    for (ri, r) in model.geometry.iter().enumerate() {
        for (pi, p) in r.placed.iter().enumerate() {
            if p.pid != 0 {
                sites_of.entry(p.pid).or_default().push((ri, pi));
            }
        }
    }
    sites_of.retain(|_, sites| sites.len() > 1);
    if !sites_of.is_empty() {
        unshare_with(model, source, &sites_of);
    }
    for ns in source.nodes.values_mut() {
        ns.at = None;
    }
}

fn unshare_with(model: &mut Model, source: &mut SkpSource, sites_of: &BTreeMap<u32, Vec<Site>>) {
    // Fresh pids start past every pid the model holds.
    let mut next = max_pid(model).saturating_add(1);
    let mut later: Vec<Site> = sites_of
        .values()
        .flat_map(|s| s[1..].iter().copied())
        .collect();
    later.sort();
    let mut fresh: BTreeMap<Site, u32> = BTreeMap::new();
    for site in later {
        fresh.insert(site, next);
        next = next.saturating_add(1);
    }
    // Each list's placements before the renumbering: (old pid, new pid,
    // definition reference).
    let lists: Vec<Vec<(u32, u32, u32)>> = model
        .geometry
        .iter()
        .enumerate()
        .map(|(ri, r)| {
            r.placed
                .iter()
                .enumerate()
                .map(|(pi, p)| {
                    (
                        p.pid,
                        fresh.get(&(ri, pi)).copied().unwrap_or(p.pid),
                        p.defref,
                    )
                })
                .collect()
        })
        .collect();
    let run_of: BTreeMap<u32, usize> = model
        .geometry
        .iter()
        .enumerate()
        .filter_map(|(ri, r)| Some((r.def_index? as u32, ri)))
        .collect();
    let root = model.geometry.iter().position(|r| r.def_index.is_none());
    // Rewrites `path` from list `start` a step at a time, each step the
    // first placement of the list carrying the step's pid; the list the
    // path ends in, if it resolves throughout.
    let resolve = |start: Option<usize>, path: &mut [u32]| -> Option<usize> {
        let mut run = start;
        for step in path.iter_mut() {
            let ri = run?;
            let pi = lists[ri].iter().position(|&(old, _, _)| old == *step)?;
            let (_, new, defref) = lists[ri][pi];
            *step = new;
            run = run_of.get(&defref).copied();
        }
        run
    };
    // The first carrier of a shared `pid` in list `ri`, renumbered.
    let in_list = |ri: Option<usize>, pid: u32| -> Option<u32> {
        if !sites_of.contains_key(&pid) {
            return None;
        }
        lists[ri?]
            .iter()
            .find(|&&(old, _, _)| old == pid)
            .map(|&(_, new, _)| new)
    };
    // The placements.
    for (&(ri, pi), &pid) in &fresh {
        model.geometry[ri].placed[pi].pid = pid;
    }
    // Annotation anchors, from the list the annotation is in.
    let start_of = |def: Option<usize>| match def {
        Some(d) => run_of.get(&(d as u32)).copied(),
        None => root,
    };
    let anchor = |a: &mut skpwright::Anchor, start: Option<usize>| {
        let end = resolve(start, &mut a.path);
        if let Some(e) = a.entity.and_then(|e| in_list(end, e)) {
            a.entity = Some(e);
        }
        let end = resolve(start, &mut a.second_path);
        if let Some(e) = a.second.and_then(|e| in_list(end, e)) {
            a.second = Some(e);
        }
    };
    for t in &mut model.texts {
        anchor(&mut t.anchor, start_of(t.def_index));
    }
    for d in &mut model.dimensions {
        let start = start_of(d.def_index);
        anchor(&mut d.start, start);
        anchor(&mut d.end, start);
    }
    // A scene hiding a shared pid hides every carrier, as the open reads it.
    for scene in &mut model.scenes {
        let mut add = Vec::new();
        for pid in &scene.hidden_entities {
            if let Some(sites) = sites_of.get(pid) {
                add.extend(sites[1..].iter().filter_map(|s| fresh.get(s).copied()));
            }
        }
        for pid in add {
            if !scene.hidden_entities.contains(&pid) {
                scene.hidden_entities.push(pid);
            }
        }
    }
    // A list's relationships name placements of that list.
    for (ri, r) in model.geometry.iter_mut().enumerate() {
        for pair in &mut r.relationships {
            for pid in pair.iter_mut() {
                if let Some(new) = in_list(Some(ri), *pid) {
                    *pid = new;
                }
            }
        }
    }
    // The name records, one per placement as read.
    let mut claimed: BTreeSet<Site> = BTreeSet::new();
    for inst in &mut model.instances {
        let Some(sites) = sites_of.get(&inst.pid) else {
            continue;
        };
        let free = || sites.iter().filter(|s| !claimed.contains(s));
        let placed = |s: &Site| &model.geometry[s.0].placed[s.1];
        let site = free()
            .find(|s| !inst.guid.is_empty() && placed(s).guid == inst.guid)
            .or_else(|| {
                free().find(|s| {
                    placed(s).defref == inst.defref && placed(s).transform == inst.transform
                })
            })
            .or_else(|| free().next())
            .copied();
        if let Some(s) = site {
            claimed.insert(s);
            inst.pid = model.geometry[s.0].placed[s.1].pid;
        }
    }
    // The source: placements read once, then each node by its site.
    if let Some(unread) = source.unread.as_mut() {
        let add: Vec<u32> = sites_of
            .iter()
            .filter(|(pid, _)| unread.contains(pid))
            .flat_map(|(_, sites)| sites[1..].iter().filter_map(|s| fresh.get(s).copied()))
            .collect();
        unread.extend(add);
    }
    // The carriers of a pid whose node is dropped below: they were read,
    // and the document writes the node again in its own place.
    let mut dropped_read: BTreeSet<u32> = BTreeSet::new();
    source.nodes.retain(|_, ns| {
        let Some(pid) = placement_origin_pid(ns.origin) else {
            return true;
        };
        let Some(sites) = sites_of.get(&pid) else {
            return true;
        };
        // Nothing says which carrier a node without its site was.
        let Some(site) = ns.at.filter(|at| sites.contains(at)) else {
            dropped_read.extend(
                sites
                    .iter()
                    .filter_map(|&(ri, pi)| lists[ri].get(pi).map(|l| l.1)),
            );
            return false;
        };
        let new = fresh.get(&site).copied().unwrap_or(pid);
        ns.origin = match ns.origin {
            Origin::Group { .. } => Origin::Group { pid: new },
            Origin::GroupGeometry { .. } => Origin::GroupGeometry { pid: new },
            Origin::GroupOwnGeometry { .. } => Origin::GroupOwnGeometry { pid: new },
            _ => Origin::Instance { pid: new },
        };
        true
    });
    // First save after an open: the placements the document never read are
    // told by the nodes (`Author::on_source`), which no longer name the
    // carriers of a dropped node. Worked out here, while they are known.
    if source.unread.is_none() && !dropped_read.is_empty() {
        let read: BTreeSet<u32> = source
            .nodes
            .values()
            .filter_map(|n| origin_pid(n.origin))
            .chain(dropped_read)
            .collect();
        source.unread = Some(
            model
                .geometry
                .iter()
                .flat_map(|r| r.placed.iter().map(|p| p.pid))
                .filter(|p| *p != 0 && !read.contains(p))
                .collect(),
        );
    }
    for ns in source.nodes.values_mut() {
        if ns.path.is_empty() {
            continue;
        }
        resolve(root, &mut ns.path);
        // The node's own placement is the one its site named, wherever
        // the first carrier in its list stands.
        if let (Some(&(ri, pi)), Some(last)) = (ns.at.as_ref(), ns.path.last_mut())
            && placement_origin_pid(ns.origin).is_some()
            && lists
                .get(ri)
                .and_then(|l| l.get(pi))
                .is_some_and(|&(old, _, _)| sites_of.contains_key(&old))
        {
            *last = lists[ri][pi].1;
        }
    }
}

/// The pid of the placement a node was read from, for the origins that
/// name one (not an image's).
fn placement_origin_pid(o: Origin) -> Option<u32> {
    match o {
        Origin::GroupGeometry { pid }
        | Origin::GroupOwnGeometry { pid }
        | Origin::Group { pid }
        | Origin::Instance { pid } => Some(pid),
        _ => None,
    }
}

fn node_of(entities: &BTreeMap<u64, &EntityRef>, sid: u64) -> Option<NodeId> {
    match entities.get(&sid)? {
        EntityRef::Object(id) => Some(NodeId::Object(*id)),
        EntityRef::Group(id) => Some(NodeId::Group(*id)),
        EntityRef::Instance(id) => Some(NodeId::Instance(*id)),
        _ => None,
    }
}

fn component_of(entities: &BTreeMap<u64, &EntityRef>, sid: u64) -> Option<ComponentId> {
    match entities.get(&sid)? {
        EntityRef::Component(id) => Some(*id),
        _ => None,
    }
}

/// The 13-f64 transform as a row-major 4×4, translation in meters, with
/// the weight (`t[12]`) applied as the importer applies it: a placement of
/// weight `w` is scaled by `1 / w`. A weight that is not a number or is
/// zero is read as 1.
fn mat_of(t: &[f64; 13]) -> [f64; 16] {
    let m = 0.0254;
    let mut out = [
        t[0],
        t[1],
        t[2],
        t[9] * m,
        t[3],
        t[4],
        t[5],
        t[10] * m,
        t[6],
        t[7],
        t[8],
        t[11] * m,
        0.0,
        0.0,
        0.0,
        1.0,
    ];
    let w = t[12];
    if w.is_finite() && w != 0.0 && w != 1.0 {
        for v in &mut out[..12] {
            *v /= w;
        }
    }
    out
}

fn mat_mul(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut out = [0.0; 16];
    for r in 0..4 {
        for c in 0..4 {
            out[r * 4 + c] = (0..4).map(|k| a[r * 4 + k] * b[k * 4 + c]).sum();
        }
    }
    out
}

/// A row-major 4×4 world pose (meters) as a `.skp` 13-f64 transform.
fn transform13_of(w: &[f64; 16]) -> [f64; 13] {
    let rows: [f64; 12] = w[..12].try_into().expect("12 affine entries");
    transform13(&kernel::Transform::from_affine(&rows))
}

/// The `.skp` transform `t` moved by the row-major pose `w` (meters).
fn posed13(w: &[f64; 16], t: &[f64; 13]) -> [f64; 13] {
    transform13_of(&mat_mul(w, &mat_of(t)))
}

/// The section plane `[a, b, c, d]` (`a x + b y + c z + d = 0`, inches) moved
/// by the row-major pose `w` (meters).
fn posed_plane(w: &[f64; 16], [a, b, c, d]: [f64; 4]) -> [f64; 4] {
    // The normal goes by the inverse transpose (the cofactors over the
    // determinant); a point of the plane as a point. The offset is in
    // inches, the pose in meters.
    let row = |r: usize| [w[r * 4], w[r * 4 + 1], w[r * 4 + 2]];
    let cross = |u: [f64; 3], v: [f64; 3]| {
        [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ]
    };
    let dot = |u: [f64; 3], v: [f64; 3]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
    let (r0, r1, r2) = (row(0), row(1), row(2));
    let n = [a, b, c];
    let side = dot(r0, cross(r1, r2)).signum();
    let m = [cross(r1, r2), cross(r2, r0), cross(r0, r1)].map(|r| side * dot(r, n));
    let (len, old) = (dot(m, m).sqrt(), dot(n, n));
    if !(len > 0.0 && len.is_finite() && old > 0.0) {
        return [a, b, c, d];
    }
    let m = m.map(|x| x / len);
    let at = posed_point(w, n.map(|x| -d * x / old / skpwright::INCH));
    [m[0], m[1], m[2], -dot(m, at) * skpwright::INCH]
}

/// `p` moved by the row-major pose `w` (meters).
fn posed_point(w: &[f64; 16], p: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| {
        w[r * 4] * p[0] + w[r * 4 + 1] * p[1] + w[r * 4 + 2] * p[2] + w[r * 4 + 3]
    })
}

/// What a save says when what Hew does not read in a group may no longer lie
/// where the group does.
const LEFT_BEHIND_NOTE: &str = "content Hew does not show in a moved or edited group (lines, empty groups, images without a picture) stays where it was";

const IDENTITY: [f64; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// Flags the texture placements an earlier Hew wrote into `model`, the file
/// a save goes over. That Hew left both flags of every placement clear, and
/// SketchUp draws a side whose flag is clear at its default position, so a
/// face this save carries over would stay misplaced there.
///
/// Only Hew's own records are touched: the file must be one Hew wrote with
/// no `placed_flags` mark, the list one Hew built (`built`, `loose_built`),
/// and the placement as that Hew wrote them (both flags clear, no pins).
/// Within one, a side is flagged as a fresh write flags it: painted with a
/// texture, and not at the default. SketchUp itself flags every side it
/// moved, so none of its own placements looks like this.
fn flag_earlier_placements(model: &mut Model) {
    let says = |owner: Owner, key: &str, want: &Value| {
        model
            .dictionaries
            .iter()
            .filter(|a| a.owner == owner)
            .flat_map(|a| a.dictionaries.iter())
            .filter(|d| d.name == dicts::HEW)
            .any(|d| d.entries.iter().any(|(k, v)| k == key && v == want))
    };
    let yes = Value::Bool(true);
    if !says(Owner::Model, "version", &Value::Int(1)) || says(Owner::Model, "placed_flags", &yes) {
        return;
    }
    let built_defs: BTreeSet<usize> = model
        .dictionaries
        .iter()
        .filter(|a| {
            a.dictionaries.iter().any(|d| {
                d.name == dicts::HEW && d.entries.iter().any(|(k, v)| k == "built" && *v == yes)
            })
        })
        .filter_map(|a| match a.owner {
            Owner::Definition(i) => Some(i),
            _ => None,
        })
        .collect();
    // A list names its definition by the archive's number for it.
    let built_lists: BTreeSet<usize> = model
        .definition_links
        .iter()
        .filter(|(_, i)| built_defs.contains(i))
        .map(|&(map, _)| map as usize)
        .collect();
    let loose_built = says(Owner::Model, "loose_built", &yes);
    let textured: BTreeSet<u16> = model
        .material_links
        .iter()
        .filter(|&&(_, i)| {
            matches!(
                model.materials.get(i),
                Some(skpwright::Material::Textured { .. })
            )
        })
        .map(|&(slot, _)| slot)
        .collect();
    let lists = model.geometry.iter_mut().filter(|r| match r.def_index {
        None => loose_built,
        Some(map) => built_lists.contains(&map),
    });
    for f in lists.flat_map(|r| r.mesh.faces.iter_mut()) {
        let shows = |slot: Option<u16>| slot.is_some_and(|s| textured.contains(&s));
        let (front, back) = (shows(f.front_material), shows(f.back_material));
        let Some(t) = f.texture.as_mut() else {
            continue;
        };
        if t.flags != [0, 0] || !t.front_pins.is_empty() || !t.back_pins.is_empty() {
            continue;
        }
        if front {
            t.flags[0] = crate::side_flag(&t.front);
        }
        if back {
            t.flags[1] = crate::side_flag(&t.back);
        }
    }
}

impl<'d> Author<'d> {
    /// An author that writes `doc` into `model`, the source file's own,
    /// reusing what `source` says is unchanged.
    pub(crate) fn on_source(doc: &'d Document, mut model: Model, source: SkpSource) -> Self {
        flag_earlier_placements(&mut model);
        let root = match model.geometry.iter().position(|r| r.def_index.is_none()) {
            Some(r) => r,
            None => {
                model.geometry.push(skpwright::GeometryRun::default());
                model.geometry.len() - 1
            }
        };
        let guides_source_poses: BTreeMap<usize, Vec<kernel::Transform>> =
            shown_guide_poses(&model, root, WALK_BUDGET)
                .map(|g| g.shown)
                .unwrap_or_default();
        let annotation_open_poses =
            shown_poses(&model, root, &annotated_defs(&model), WALK_BUDGET, true)
                .map(|g| g.shown)
                .unwrap_or_default();
        let annotation_open_paths = path_poses(&model, root, &anchor_paths(&model));
        // Placements reachable from the root through groups, with world
        // poses: where an unchanged Object or group is put back.
        let run_of: BTreeMap<usize, usize> = model
            .geometry
            .iter()
            .enumerate()
            .filter_map(|(ri, r)| Some((r.def_index?, ri)))
            .collect();
        let mut placements = BTreeMap::new();
        let mut placements_at: BTreeMap<Site, PlacedInstance> = BTreeMap::new();
        let mut poses_at: BTreeMap<(Site, Vec<u32>), [f64; 16]> = BTreeMap::new();
        let mut sites_of_pid: BTreeMap<u32, Vec<Site>> = BTreeMap::new();
        for (ri, r) in model.geometry.iter().enumerate() {
            for (pi, p) in r.placed.iter().enumerate() {
                if p.pid != 0 {
                    sites_of_pid.entry(p.pid).or_default().push((ri, pi));
                }
            }
        }
        let mut poses = BTreeMap::new();
        let mut group_copies: BTreeMap<u32, usize> = BTreeMap::new();
        let mut visited: BTreeSet<usize> = BTreeSet::new();
        // `above` holds the lists on the path down to the one walked: a
        // group placing a list already above it is the repeat, left out as
        // the importer leaves it. ([`walk_within_budget`] has kept a file
        // whose paths outgrow the budget from getting here.)
        type Walk = (usize, [f64; 16], Vec<u32>, Vec<usize>);
        let mut stack: Vec<Walk> = vec![(root, IDENTITY, Vec::new(), vec![root])];
        while let Some((ri, world, path, above)) = stack.pop() {
            visited.insert(ri);
            for (pi, p) in model.geometry[ri].placed.iter().enumerate() {
                let w = mat_mul(&world, &mat_of(&p.transform));
                let mut at = path.clone();
                at.push(p.pid);
                placements.insert(p.pid, p.clone());
                placements_at.insert((ri, pi), p.clone());
                poses_at.insert(((ri, pi), at.clone()), w);
                poses.insert(at.clone(), w);
                if p.is_group {
                    *group_copies.entry(p.defref).or_insert(0) += 1;
                    if let Some(&child) = run_of.get(&(p.defref as usize))
                        && !above.contains(&child)
                    {
                        let mut down = above.clone();
                        down.push(child);
                        stack.push((child, w, at, down));
                    }
                }
            }
        }
        // A placement in a list no walk from the root reaches (inside a
        // component definition) is a copy too, however often its list is
        // placed.
        for (ri, r) in model.geometry.iter().enumerate() {
            if !visited.contains(&ri) {
                for p in r.placed.iter().filter(|p| p.is_group) {
                    *group_copies.entry(p.defref).or_insert(0) += 1;
                }
            }
        }
        // The lists of group definitions placed more than once, and of the
        // group definitions placed inside them: every copy shares them.
        let mut copied_runs: BTreeSet<usize> = run_of
            .iter()
            .filter(|&(&map, _)| group_copies.get(&(map as u32)).copied().unwrap_or(0) > 1)
            .map(|(_, &ri)| ri)
            .collect();
        let mut todo: Vec<usize> = copied_runs.iter().copied().collect();
        while let Some(ri) = todo.pop() {
            for p in model.geometry[ri].placed.iter().filter(|p| p.is_group) {
                if let Some(&child) = run_of.get(&(p.defref as usize))
                    && copied_runs.insert(child)
                {
                    todo.push(child);
                }
            }
        }
        let copied_defs: BTreeSet<u32> = run_of
            .iter()
            .filter(|&(_, ri)| copied_runs.contains(ri))
            .map(|(&map, _)| map as u32)
            .collect();
        // The pose, in its component definition's frame, of every placement
        // the groups inside that definition lead to. A list placed once is
        // reached one way, and the copied ones, whose pose is not one, are
        // left out.
        let mut in_defs: BTreeMap<Site, InDefinition> = BTreeMap::new();
        let mut stack: Vec<(usize, [f64; 16], usize)> = model
            .definitions
            .iter()
            .filter(|d| d.kind == skpwright::DefinitionKind::Component)
            .filter_map(|d| run_of.get(&d.map_index?).copied())
            .map(|ri| (ri, IDENTITY, ri))
            .collect();
        while let Some((ri, frame, base)) = stack.pop() {
            if !visited.insert(ri) {
                continue;
            }
            for (pi, p) in model.geometry[ri].placed.iter().enumerate() {
                let pose = mat_mul(&frame, &mat_of(&p.transform));
                let placed = p.clone();
                in_defs.insert((ri, pi), InDefinition { placed, pose, base });
                if p.is_group
                    && let Some(&child) = run_of.get(&(p.defref as usize))
                    && !copied_runs.contains(&child)
                {
                    stack.push((child, pose, base));
                }
            }
        }
        let copied: BTreeSet<u32> = copied_runs
            .iter()
            .flat_map(|&ri| {
                let r = &model.geometry[ri];
                r.placed
                    .iter()
                    .map(|p| p.pid)
                    .chain(r.images.iter().map(|im| im.pid))
            })
            .collect();
        // Every pid carried by anything but a root placement, and how often
        // root placements carry each.
        let mut seen: BTreeMap<u32, usize> = BTreeMap::new();
        for (ri, r) in model.geometry.iter().enumerate() {
            let placed = r.placed.iter().map(|p| p.pid).filter(|_| ri != root);
            for pid in r
                .mesh
                .vertex_pids
                .iter()
                .copied()
                .chain(r.mesh.edges.iter().map(|e| e.pid))
                .chain(r.mesh.faces.iter().map(|f| f.pid))
                .chain(r.curves.iter().map(|c| c.pid))
                .chain(r.sections.iter().map(|x| x.pid))
                .chain(r.guide_points.iter().map(|x| x.pid))
                .chain(r.polylines.iter().map(|x| x.pid))
                .chain(r.images.iter().map(|x| x.pid))
                .chain(placed)
            {
                *seen.entry(pid).or_insert(0) += 1;
            }
            if ri == root {
                for p in &r.placed {
                    *seen.entry(p.pid).or_insert(0) += 1;
                }
            }
        }
        for pid in model
            .texts
            .iter()
            .map(|x| x.pid)
            .chain(model.dimensions.iter().map(|x| x.pid))
            .chain(model.radial_dimensions.iter().map(|x| x.pid))
            .chain(model.guides.iter().map(|x| x.pid))
        {
            *seen.entry(pid).or_insert(0) += 1;
        }
        let shared: BTreeSet<u32> = seen
            .into_iter()
            .filter(|&(pid, n)| pid != 0 && n > 1)
            .map(|(pid, _)| pid)
            .collect();
        // A name several component definitions share identifies none of
        // them: what stood for one of those is written again.
        // (A source that knows each definition's place among its namesakes
        // tells them apart by it.)
        let mut named: BTreeMap<&str, Option<usize>> = BTreeMap::new();
        let mut def_by_place: BTreeMap<(String, usize), usize> = BTreeMap::new();
        let mut namesakes: BTreeMap<&str, usize> = BTreeMap::new();
        for (i, d) in model.definitions.iter().enumerate() {
            if d.kind == skpwright::DefinitionKind::Component {
                named
                    .entry(&d.name)
                    .and_modify(|at| *at = None)
                    .or_insert(Some(i));
                let nth = namesakes.entry(&d.name).or_insert(0);
                def_by_place.insert((d.name.clone(), *nth), i);
                *nth += 1;
            }
        }
        let def_by_name: BTreeMap<String, usize> = named
            .into_iter()
            .filter_map(|(name, at)| Some((name.to_string(), at?)))
            .collect();
        let mut def_name_after = BTreeMap::new();
        for c in doc.component_ids() {
            let Some(ds) = doc
                .sid_of(&EntityRef::Component(c))
                .and_then(|sid| source.defs.get(&sid))
            else {
                continue;
            };
            let di = match ds.nth {
                Some(n) => def_by_place.get(&(ds.name.clone(), n)),
                None => def_by_name.get(&ds.name),
            };
            let variants = source
                .defs
                .values()
                .filter(|d| d.name == ds.name && d.nth == ds.nth)
                .count();
            if let (Some(&di), 1) = (di, variants)
                && let Some(name) = doc.component_name(c).filter(|n| !n.is_empty())
            {
                def_name_after.insert(di, name.to_string());
            }
        }
        let source_loose_built = model
            .dictionaries
            .iter()
            .filter(|a| a.owner == Owner::Model)
            .flat_map(|a| a.dictionaries.iter())
            .filter(|d| d.name == dicts::HEW)
            .any(|d| {
                d.entries
                    .iter()
                    .any(|(k, v)| k == "loose_built" && *v == Value::Bool(true))
            });
        let loose_is_sketches = model
            .dictionaries
            .iter()
            .filter(|a| a.owner == Owner::Model)
            .flat_map(|a| a.dictionaries.iter())
            .filter(|d| d.name == dicts::HEW)
            .any(|d| {
                d.entries
                    .iter()
                    .any(|(k, v)| k == "loose" && *v == Value::Text("sketches".into()))
            });
        // The source's loose geometry stays when every Object standing for
        // it is still at the top level, unchanged.
        let loose_now: Vec<kernel::ObjectId> = doc
            .top_level_nodes()
            .into_iter()
            .filter_map(|n| match n {
                NodeId::Object(o) => Some(o),
                _ => None,
            })
            .filter(|&o| {
                let sid = doc.sid_of(&EntityRef::Object(o));
                sid.and_then(|s| source.nodes.get(&s))
                    .is_some_and(|n| n.origin == Origin::Loose)
            })
            .collect();
        let unchanged = |o: kernel::ObjectId| {
            let Some(n) = doc
                .sid_of(&EntityRef::Object(o))
                .and_then(|s| source.nodes.get(&s))
            else {
                return false;
            };
            // The whole node: a loose Object retagged or hidden in place
            // rewrites the loose geometry too (its faces carry both). One
            // with state only a placement can carry cannot stay loose: it
            // is written as a group (`needs_placement`, `reuse_node`).
            crate::node_hash(doc, &crate::GroupSketches::default(), NodeId::Object(o)) == n.node
                && !needs_placement(doc, o)
        };
        let has_loose = !model.geometry[root].mesh.faces.is_empty();
        // The file's loose edges the document read as drawing stay with
        // the loose geometry while each is still a free sketch, unchanged.
        let sketch_of_sid: BTreeMap<u64, kernel::SketchId> = doc
            .sketch_ids()
            .into_iter()
            .filter_map(|s| Some((doc.sid_of(&EntityRef::Sketch(s))?, s)))
            .collect();
        let loose_drawing_kept = source.loose_sketches.iter().all(|(&sid, &hash)| {
            sketch_of_sid.get(&sid).is_some_and(|&s| {
                crate::source::is_free(doc, s) && crate::source::sketch_hash(doc, s) == Some(hash)
            })
        });
        // Drawing new at the root is written beside the loose geometry,
        // which then goes as a group per solid (`loose_on_source`): the
        // file's loose geometry is kept only while every free root sketch
        // is one of its own.
        let root_drawing_new = doc.sketch_ids().into_iter().any(|s| {
            crate::source::is_free(doc, s)
                && !doc
                    .sid_of(&EntityRef::Sketch(s))
                    .is_some_and(|sid| source.loose_sketches.contains_key(&sid))
        });
        let keep_loose = !loose_is_sketches
            && (source.loose > 0 || !has_loose)
            && loose_now.len() == source.loose
            && loose_now.iter().all(|&o| unchanged(o))
            && loose_drawing_kept
            && !root_drawing_new;

        let images: BTreeMap<u32, skpwright::ImagePlacement> = model
            .geometry
            .iter()
            .flat_map(|r| r.images.iter().map(|im| (im.pid, im.clone())))
            .collect();
        let next_pid = max_pid(&model).saturating_add(1);
        // New definitions are numbered past the file's, or, when it numbers
        // one near the top of the range, with the numbers it leaves free.
        let mut taken_defs: BTreeSet<u32> = model
            .definitions
            .iter()
            .filter_map(|d| d.map_index)
            .map(|m| m as u32)
            .chain(model.definition_links.iter().map(|l| l.0))
            .collect();
        let next_def = match taken_defs.last().copied().unwrap_or(0) {
            top if top <= crate::pids::CEILING => {
                taken_defs.clear();
                top + 1
            }
            _ => 1,
        };

        // The placements the document never read in stay the file's: as
        // an earlier save handed them on, or (first after an open) every
        // placement but those the document's nodes came from.
        let unread = source.unread.clone().unwrap_or_else(|| {
            let read: BTreeSet<u32> = source
                .nodes
                .values()
                .filter_map(|n| origin_pid(n.origin))
                .collect();
            model
                .geometry
                .iter()
                .flat_map(|r| r.placed.iter().map(|p| p.pid))
                .filter(|p| *p != 0 && !read.contains(p))
                .collect()
        });
        let carried_root = carry_unread(&model, root, &unread);

        let hidden_edges = if keep_loose {
            HiddenEdges::default()
        } else {
            HiddenEdges::of(&model, root)
        };
        let placement_dicts = placement_dictionaries(&model);
        let (opened_section_pid, opened_section) = match skp_import::saved_section_plane(&model) {
            Some((pid, s)) => (Some(pid), Some(s)),
            None => (None, None),
        };

        // What the document rewrites is dropped from the file's records:
        // the root list's placements (rewritten from the tree), its loose
        // geometry when not kept, and the dictionaries hanging on them.
        let hatch_by_pid: BTreeMap<u32, usize> = std::mem::take(&mut model.features.instance_hatch)
            .into_iter()
            .filter_map(|(i, h)| Some((model.instances.get(i)?.pid, h)))
            .filter(|&(pid, _)| pid != 0)
            .collect();
        let root_pids: BTreeSet<u32> = model.geometry[root]
            .placed
            .iter()
            .map(|p| p.pid)
            .filter(|p| !unread.contains(p))
            .collect();
        drop_instances(&mut model, |i| root_pids.contains(&i.pid));
        let (loose_attrs, sketch_carry) = if keep_loose {
            (LooseAttrs::default(), SketchCarry::default())
        } else {
            (
                LooseAttrs::of(&model.geometry[root].mesh),
                SketchCarry::of(&model, root),
            )
        };
        let r = &mut model.geometry[root];
        r.placed.clear();
        if !keep_loose {
            r.mesh = skpwright::Mesh::default();
            r.curves.clear();
            r.curve_members.clear();
            r.relationships.clear();
        }
        model.dictionaries.retain(|a| match a.owner {
            Owner::Instance(ri, _) => ri != root,
            Owner::Face(ri, _)
            | Owner::Edge(ri, _)
            | Owner::Curve(ri, _)
            | Owner::Vertex(ri, _) => ri != root || keep_loose,
            _ => true,
        });
        // (Names live on the instance list, by pid: the root placements'
        // were dropped above and are rewritten with them; the names of
        // placements inside definitions stay with those definitions.)

        let mut a = Author::new(doc);
        a.model = model;
        a.next_pid = next_pid;
        a.next_def = next_def;
        a.taken_defs = taken_defs;
        a.reuse = Some(Reuse {
            hatch_by_pid,
            unread,
            carried_root,
            carried_runs: BTreeMap::new(),
            source,
            root,
            placements,
            placements_at,
            sites_of_pid,
            poses_at,
            used_sites: BTreeSet::new(),
            poses,
            in_defs,
            copied_defs,
            copied,
            images,
            used: BTreeSet::new(),
            shared,
            def_by_name,
            def_by_place,
            def_name_after,
            def_hidden_edges: BTreeMap::new(),
            replace_runs: BTreeMap::new(),
            claimed_defs: BTreeSet::new(),
            def_paint: BTreeMap::new(),
            keep_loose,
            loose_objects: Vec::new(),
            loose_attrs,
            source_loose_built,
            guides_source_poses,
            guide_walk_limit: WALK_BUDGET,
            annotation_open_poses,
            annotation_open_paths,
            reframed_defs: BTreeSet::new(),
            hidden_edges,
            placement_dicts,
            rewritten_def_dicts: BTreeMap::new(),
            sketch_carry,
            opened_section,
            opened_section_pid,
            scene_cuts: Vec::new(),
        });
        a
    }

    fn source_of(&self, node: NodeId) -> Option<&NodeSource> {
        let sid = self.doc.sid_of(&entity(node))?;
        self.reuse.as_ref()?.source.nodes.get(&sid)
    }

    /// Where in the file the placement `node` was read from sits: the
    /// site the open recorded, or, for a source that has none (written by
    /// a save, or an older blob), the only placement carrying its pid (the
    /// first, when several do).
    pub(crate) fn site_of(&self, node: NodeId) -> Option<Site> {
        let ns = self.source_of(node)?;
        ns.at.or_else(|| {
            let pid = origin_pid(ns.origin)?;
            self.reuse
                .as_ref()?
                .sites_of_pid
                .get(&pid)?
                .first()
                .copied()
        })
    }

    /// The paint the nearest group around `node` (as the document nests it
    /// now) that this save writes painted hands down, when the file's
    /// placement `node` was read from has none of its own: what the open
    /// gave it as its instance material without its being
    /// the placement's paint. `None` when no group around it is written
    /// painted, or the file's placement has paint of its own.
    pub(crate) fn inherited_slot(&self, node: NodeId) -> Option<u16> {
        self.reuse.as_ref()?;
        if self.file_paint(node) != 0 {
            return None;
        }
        self.nearest_slot(node, |g| self.group_paint_kept(g))
    }

    /// The paint the file handed `node` down: that of the nearest group
    /// around it whose file placement has paint, when its own has none.
    fn file_inherited_slot(&self, node: NodeId) -> Option<u16> {
        if self.file_paint(node) != 0 {
            return None;
        }
        self.nearest_slot(node, |g| self.group_file_paint(g))
    }

    /// The first nonzero `paint` of the groups around `node`, nearest
    /// first.
    fn nearest_slot(&self, node: NodeId, paint: impl Fn(kernel::GroupId) -> u16) -> Option<u16> {
        let mut at = self.doc.node_parent(node);
        while let Some(g) = at {
            let slot = paint(g);
            if slot != 0 {
                return Some(slot);
            }
            at = self.doc.node_parent(NodeId::Group(g));
        }
        None
    }

    /// A node put back as the file has it keeps the file's placement, so
    /// what it inherits must not change: the paint the groups around it
    /// will be written with hands it what the file's did.
    fn inherits_as_the_file(&self, node: NodeId) -> bool {
        self.file_inherited_slot(node) == self.inherited_slot(node)
    }

    /// The paint group `g` is written with (a group the save rewrites;
    /// one put back keeps the file's). Hew gives a group no paint, so the
    /// file's paint on the group it was read from stays only while every
    /// member that falls through to it shows that paint in Hew. A member
    /// falls through when it is written with no paint of its own and `g`
    /// is the nearest group around it written painted: an inner group that
    /// keeps its paint shields its members, one written unpainted passes
    /// them on, so inner groups are settled first. A member with paint of
    /// its own counts neither way. At least one member must show the paint
    /// by falling through: otherwise nothing draws in it, and a material
    /// deleted in Hew is not kept alive by the group. When the paint is
    /// not kept the group is written 0, and `instance` then writes the
    /// paint on each placement that shows it (`inherited_slot`); an
    /// Object's base paint is written as its own already.
    pub(crate) fn group_paint_kept(&self, g: kernel::GroupId) -> u16 {
        if let Some(&p) = self.group_paint_memo.borrow().get(&g) {
            return p;
        }
        let p = self.settle_group_paint(g);
        self.group_paint_memo.borrow_mut().insert(g, p);
        p
    }

    /// The paint `instance` writes on a placement of `def` that has none of
    /// its own: the file definition's, when the definition is put back
    /// unchanged (`reuse_component`, which records it in `def_paint` as it
    /// writes it), else 0. Worked out here without writing, since a group
    /// is settled before all its members are written.
    fn def_paint_of(&self, def: ComponentId) -> u16 {
        if let Some(&p) = self.def_paint_memo.borrow().get(&def) {
            return p;
        }
        let p = (|| {
            let sid = self.doc.sid_of(&EntityRef::Component(def))?;
            let r = self.reuse.as_ref()?;
            let ds = r.source.defs.get(&sid)?;
            let di = r.file_def(ds)?;
            self.model.definitions[di].map_index?;
            (crate::def_hash(self.doc, &self.group_sketches, def) == ds.hash).then_some(ds.slot)
        })()
        .unwrap_or(0);
        self.def_paint_memo.borrow_mut().insert(def, p);
        p
    }

    fn settle_group_paint(&self, g: kernel::GroupId) -> u16 {
        let slot = self.group_file_paint(g);
        if slot == 0 {
            return 0;
        }
        let mut shown = false;
        let mut stack = self.doc.group_members(g).unwrap_or_default();
        while let Some(n) = stack.pop() {
            match n {
                NodeId::Group(inner) => {
                    if self.group_paint_kept(inner) == 0 {
                        stack.extend(self.doc.group_members(inner).unwrap_or_default());
                    }
                }
                NodeId::Instance(i) => {
                    let own = self
                        .doc
                        .instance_material(i)
                        .flatten()
                        .and_then(|m| self.mat(Some(m)));
                    match own {
                        // Written unpainted under a group written in it.
                        Some(s) if s == slot && self.file_paint(n) == 0 => shown = true,
                        // Its own paint, written as such.
                        Some(_) => {}
                        // Written with its definition's paint, else none.
                        None => {
                            let def_paint =
                                self.doc.instance_def(i).map_or(0, |d| self.def_paint_of(d));
                            if def_paint == 0 {
                                return 0;
                            }
                        }
                    }
                }
                NodeId::Object(o) => {
                    let Some(ob) = self.doc.object(o) else {
                        continue;
                    };
                    let unpainted = self.mat(ob.default_material()).is_none()
                        && ob
                            .faces()
                            .iter()
                            .any(|(_, f)| self.mat(f.material).is_none());
                    if unpainted {
                        return 0;
                    }
                }
            }
        }
        if shown { slot } else { 0 }
    }

    /// The paint on the file's placement `node` was read from; 0 when it
    /// has none or was not read from the file.
    fn file_paint(&self, node: NodeId) -> u16 {
        let Some(r) = self.reuse.as_ref() else {
            return 0;
        };
        self.site_of(node)
            .and_then(|s| r.placements_at.get(&s))
            .map_or(0, |p| p.material)
    }

    /// [`Author::file_paint`] of group `g`: the paint on the file's group
    /// placement it was read from (what a rewrite writes is
    /// [`Author::group_paint_kept`]).
    pub(crate) fn group_file_paint(&self, g: kernel::GroupId) -> u16 {
        self.file_paint(NodeId::Group(g))
    }

    /// The file's dictionaries of the placement `node` was read from.
    pub(crate) fn source_placement_dicts(&self, node: NodeId) -> Option<&[skpwright::Dictionary]> {
        let site = self.site_of(node)?;
        let theirs = self.reuse.as_ref()?.placement_dicts.get(&site)?;
        Some(theirs)
    }

    /// The source pid a node may take back: its placement's, when no other
    /// node has taken it yet, and it is not inside a definition other
    /// copies keep (`Reuse::copied`).
    pub(crate) fn claim_pid(&mut self, node: NodeId) -> Option<u32> {
        let pid = match self.source_of(node)?.origin {
            Origin::GroupGeometry { pid } | Origin::Group { pid } | Origin::Instance { pid } => pid,
            _ => return None,
        };
        let r = self.reuse.as_mut()?;
        (!r.shared.contains(&pid) && !r.copied.contains(&pid) && r.used.insert(pid)).then_some(pid)
    }

    /// Put an unchanged node back as the file has it; `true` when done.
    /// Only at the world level, where the file's world poses apply: inside
    /// a definition being rewritten, nodes are rewritten too.
    #[inline(never)]
    pub(crate) fn reuse_node(&mut self, run: &mut RunBuf, node: NodeId, frame: Frame) -> bool {
        if !matches!(frame, Frame::World) {
            return false;
        }
        let Some(src) = self.source_of(node).cloned() else {
            return false;
        };
        match (node, src.origin) {
            // Loose geometry still at the top level: kept as the file has
            // it, or written loose again with the rest of it. (Grouped in
            // Hew since, it is written in its group.) With state only a
            // placement can carry (`needs_placement`), it is written as a
            // group, as a new file writes an Object; such an Object never
            // leaves the loose geometry kept.
            (NodeId::Object(o), Origin::Loose)
                if self.doc.node_parent(node).is_none() && needs_placement(self.doc, o) =>
            {
                false
            }
            (NodeId::Object(o), Origin::Loose) if self.doc.node_parent(node).is_none() => {
                let r = self.reuse.as_mut().expect("reuse mode");
                if !r.keep_loose {
                    r.loose_objects.push(o);
                }
                true
            }
            (NodeId::Object(o), Origin::GroupGeometry { pid }) => {
                let unchanged =
                    crate::object_hash(self.doc, &self.group_sketches, o) == src.geometry;
                unchanged && self.inherits_as_the_file(node) && self.put_back(run, node, pid)
            }
            (NodeId::Group(_), Origin::Group { pid }) => {
                let unchanged = crate::node_hash(self.doc, &self.group_sketches, node) == src.node;
                unchanged && self.inherits_as_the_file(node) && self.put_back(run, node, pid)
            }
            // A placed image still at the top level stays the file's:
            // moved, tagged and hidden as the document has it when that
            // has changed. (Grouped in Hew since, it is written into its
            // group, `image_into`.)
            (NodeId::Instance(i), Origin::Image { pid })
                if self.doc.node_parent(node).is_none() =>
            {
                let changed = crate::node_hash(self.doc, &self.group_sketches, node) != src.node;
                let pose = self.doc.instance_pose(i);
                let layer = self.node_layer(node);
                let hidden = self.doc.node_user_hidden(node);
                let Some(r) = self.reuse.as_mut() else {
                    return false;
                };
                let root = r.root;
                // Only an image still in the root list is handled here;
                // one inside a group or definition is written back by
                // `image_into` when its list is rewritten.
                if !self.model.geometry[root]
                    .images
                    .iter()
                    .any(|im| im.pid == pid)
                {
                    return false;
                }
                if !r.used.insert(pid) {
                    return false;
                }
                if let Some(im) = self.model.geometry[root]
                    .images
                    .iter_mut()
                    .find(|im| im.pid == pid)
                {
                    if changed {
                        if let Some(pose) = pose {
                            im.transform = transform13(&pose);
                        }
                        im.layer = layer;
                        im.hidden = hidden;
                    }
                    if let Some(sid) = self.doc.sid_of(&entity(node)) {
                        self.pids.insert(sid, pid);
                        self.origins.insert(sid, Origin::Image { pid });
                    }
                    self.note_image_lock(node);
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    /// An instance read from one of the file's placed images, written
    /// back as that image (its definition, shadows) at the document's pose,
    /// layer and visibility into the list being written — a group or
    /// definition rewritten around it, or a root image grouped since.
    /// `true` when done.
    #[inline(never)]
    pub(crate) fn image_into(&mut self, run: &mut RunBuf, node: NodeId) -> bool {
        let NodeId::Instance(i) = node else {
            return false;
        };
        let Some(Origin::Image { pid }) = self.source_of(node).map(|s| s.origin) else {
            return false;
        };
        let Some(pose) = self.doc.instance_pose(i) else {
            return false;
        };
        let layer = self.node_layer(node);
        let hidden = self.doc.node_user_hidden(node);
        let Some(r) = self.reuse.as_mut() else {
            return false;
        };
        let Some(template) = r.images.get(&pid).cloned() else {
            return false;
        };
        // One inside a definition other copies keep stays there under its
        // pid: written anywhere else, it takes a fresh one.
        let copied = r.copied.contains(&pid);
        if !copied && !r.used.insert(pid) {
            return false;
        }
        // The root list's copy, if the image was there, goes with it.
        self.remove_root_images(|im| im.pid == pid);
        let pid = if copied { self.pid() } else { pid };
        run.images.push(skpwright::ImagePlacement {
            pid,
            defref: template.defref,
            transform: transform13(&pose),
            hidden,
            layer,
            casts_shadows: template.casts_shadows,
            receives_shadows: template.receives_shadows,
        });
        if let Some(sid) = self.doc.sid_of(&entity(node)) {
            self.pids.insert(sid, pid);
            self.origins.insert(sid, Origin::Image { pid });
        }
        self.note_image_lock(node);
        true
    }

    /// A placed image has no lock in a `.skp` (SketchUp's image record
    /// carries none): a locked one is written unlocked, and the notes say
    /// so (OW-1).
    fn note_image_lock(&mut self, node: NodeId) {
        if self.doc.node_locked(node) {
            self.note(
                "placed images cannot be locked in SketchUp; locked images are saved unlocked",
            );
        }
    }

    /// The file's placed images the document read in and has since
    /// deleted go; the rest stay (see [`Author::reuse_node`]).
    pub(crate) fn images_on_source(&mut self) {
        let Some(r) = self.reuse.as_ref() else {
            return;
        };
        let read_in: BTreeSet<u32> = r
            .source
            .nodes
            .values()
            .filter_map(|n| match n.origin {
                Origin::Image { pid } => Some(pid),
                _ => None,
            })
            .collect();
        let gone: BTreeSet<u32> = read_in.difference(&r.used).copied().collect();
        self.remove_root_images(|im| gone.contains(&im.pid));
    }

    /// Removes the root list's placed images `gone` picks. Their attribute
    /// dictionaries are keyed by position in that list, so the removed
    /// images' go and the later ones' keys close up.
    fn remove_root_images(&mut self, gone: impl Fn(&skpwright::ImagePlacement) -> bool) {
        let Some(root) = self.reuse.as_ref().map(|r| r.root) else {
            return;
        };
        let removed: Vec<usize> = self.model.geometry[root]
            .images
            .iter()
            .enumerate()
            .filter(|(_, im)| gone(im))
            .map(|(k, _)| k)
            .collect();
        if removed.is_empty() {
            return;
        }
        self.model.geometry[root].images.retain(|im| !gone(im));
        self.model.dictionaries.retain_mut(|a| match &mut a.owner {
            Owner::Image(x, k) if *x == root => match removed.binary_search(k) {
                Ok(_) => false,
                Err(before) => {
                    *k -= before;
                    true
                }
            },
            _ => true,
        });
    }

    /// Puts the file's instance hatches back on the placements that still
    /// carry their pid, by their place among the runs' placements as the
    /// written file has them; a hatch whose placement is gone goes too.
    pub(crate) fn instance_hatch_on_source(&mut self) {
        let Some(r) = self.reuse.as_ref() else {
            return;
        };
        let patterns = self.model.features.hatch_patterns.len();
        self.model.features.instance_hatch = self
            .model
            .geometry
            .iter()
            .flat_map(|run| run.placed.iter())
            .enumerate()
            .filter_map(|(i, p)| Some((i, *r.hatch_by_pid.get(&p.pid)?)))
            .filter(|&(_, h)| h < patterns)
            .collect();
    }

    /// The file's placement `pid` (its definition, and so its whole
    /// content, as the file has it), at its world pose, with the node's
    /// name, tag, hidden state, paint and attributes.
    fn put_back(&mut self, run: &mut RunBuf, node: NodeId, pid: u32) -> bool {
        // A group put back whole takes its members with it, as the file has
        // them: their ids are the file's, which scenes hiding them name and
        // the next save builds on.
        let mut members: Vec<(u64, Origin)> = Vec::new();
        if let (NodeId::Group(g), Some(r)) = (node, self.reuse.as_ref()) {
            let mut stack = self.doc.group_members(g).unwrap_or_default();
            while let Some(m) = stack.pop() {
                if let NodeId::Group(inner) = m {
                    stack.extend(self.doc.group_members(inner).unwrap_or_default());
                }
                if let Some(sid) = self.doc.sid_of(&entity(m))
                    && let Some(src) = r.source.nodes.get(&sid)
                {
                    members.push((sid, src.origin));
                }
            }
        }
        let site = self.site_of(node);
        let Some(world) = self.file_world(node, pid) else {
            return false;
        };
        let Some(r) = self.reuse.as_mut() else {
            return false;
        };
        let Some(placed) = site.and_then(|s| r.placements_at.get(&s)).cloned() else {
            return false;
        };
        // A placement inside a definition other copies keep stays there
        // under its pid; this one is written in another list (its parent
        // was rewritten), so it takes a fresh pid. Its definition, and so
        // its members' pids, are the file's still. A pid several
        // placements carry is claimed by site: each is put back once.
        let copied = r.copied.contains(&pid);
        let several = r.sites_of_pid.get(&pid).is_some_and(|s| s.len() > 1);
        let first_claim = match site {
            Some(s) if several => {
                r.used.insert(pid);
                r.used_sites.insert(s)
            }
            _ => r.used.insert(pid),
        };
        if !copied && !first_claim {
            return false;
        }
        let new_pid = if r.shared.contains(&pid) || copied {
            None
        } else {
            Some(pid)
        };
        for &(sid, origin) in &members {
            if let Origin::GroupGeometry { pid }
            | Origin::Group { pid }
            | Origin::Instance { pid } = origin
            {
                r.used.insert(pid);
                self.pids.insert(sid, pid);
            }
            self.origins.insert(sid, origin);
        }
        let material = match node {
            NodeId::Object(o) => self
                .doc
                .object(o)
                .and_then(|ob| self.mat(ob.default_material()))
                .unwrap_or(0),
            _ => placed.material,
        };
        let name = match node {
            NodeId::Object(o) => self.doc.object_name(o).map(str::to_string),
            NodeId::Group(g) => self.doc.group_name(g).map(str::to_string),
            NodeId::Instance(i) => self.doc.instance_name(i).map(str::to_string),
        };
        let pid = new_pid.unwrap_or_else(|| self.pid());
        let fresh = self.placement_with_pid(
            node,
            placed.defref,
            transform13_of(&world),
            placed.is_group,
            material,
            name.as_deref(),
            pid,
        );
        run.placed.push(PlacedInstance {
            // Everything of the file's placement the document has no say
            // over (GUID, shadows) stays. The lock is the document's now
            // (OW-1): `fresh` carries the shape's, which a save back writes
            // over the file's, as it does on every placement it writes. An
            // open locks a component when any of its copies was locked, so
            // its unlocked copies come back locked. (What a save leaves as
            // the file's own records keeps the file's locks: the members
            // of a group put back whole, the placements inside a
            // definition reused unchanged, and placements the document
            // never read in. A lock changed in Hew on any of those makes
            // its group or definition count as changed (`source::
            // member_hash`), so it is rewritten with the document's.)
            guid: placed.guid.clone(),
            casts_shadows: placed.casts_shadows,
            receives_shadows: placed.receives_shadows,
            ..fresh
        });
        true
    }

    /// The world pose in the file of the placement `pid` that `node` was
    /// read from: along the path the source recorded for it, so a member of
    /// one copy of a shared group definition takes that copy's pose, even
    /// when it was moved into another copy since. Without a recorded path
    /// (an older source), along the file placements its document ancestors
    /// were read from; when that no longer leads to it (the node was
    /// regrouped since), the pose is the placement's only one, and unknown
    /// when the file reaches it along several paths.
    fn file_world(&self, node: NodeId, pid: u32) -> Option<[f64; 16]> {
        let r = self.reuse.as_ref()?;
        if let Some(ns) = self
            .source_of(node)
            .filter(|ns| ns.path.last() == Some(&pid))
        {
            // The site tells apart two placements of one list that carry
            // one pid, which the path of pids cannot.
            if let Some(w) = self
                .site_of(node)
                .and_then(|s| r.poses_at.get(&(s, ns.path.clone())))
            {
                return Some(*w);
            }
            if let Some(w) = r.poses.get(&ns.path) {
                return Some(*w);
            }
        }
        let path = crate::source::placement_path(self.doc, node, pid, |s| r.source.nodes.get(&s));
        if let Some(w) = r.poses.get(&path) {
            return Some(*w);
        }
        let mut ends = r.poses.iter().filter(|(p, _)| p.last() == Some(&pid));
        match (ends.next(), ends.next()) {
            (Some((_, w)), None) => Some(*w),
            _ => None,
        }
    }

    /// An Object read from loose geometry and written as a group keeps the
    /// per-face and per-edge state its loose geometry had.
    pub(crate) fn loose_state_into_group(&mut self, run: &mut RunBuf, id: kernel::ObjectId) {
        let node = NodeId::Object(id);
        if self.source_of(node).map(|s| s.origin) != Some(Origin::Loose) {
            return;
        }
        let layer = self.node_layer(node);
        if let Some(r) = self.reuse.as_ref() {
            r.loose_attrs.apply_in_group(&mut run.mesh, layer);
        }
    }

    /// The file's definition (its index) that holds an unchanged Hew
    /// definition, when there is one.
    pub(crate) fn file_component(&self, def: ComponentId) -> Option<usize> {
        let sid = self.doc.sid_of(&EntityRef::Component(def))?;
        let r = self.reuse.as_ref()?;
        let ds = r.source.defs.get(&sid)?;
        let di = r.file_def(ds)?;
        (crate::def_hash(self.doc, &self.group_sketches, def) == ds.hash).then_some(di)
    }

    /// The file's definition for an unchanged Hew definition, when there
    /// is one: its map index (the paint is in `def_paint`).
    pub(crate) fn reuse_component(&mut self, def: ComponentId) -> Option<u32> {
        let sid = self.doc.sid_of(&EntityRef::Component(def))?;
        let di = self.file_component(def)?;
        let ds = self.reuse.as_ref()?.source.defs.get(&sid)?;
        let map = self.model.definitions[di].map_index? as u32;
        let (name, slot) = (ds.name.clone(), ds.slot);
        let r = self.reuse.as_mut()?;
        r.def_paint.insert(def, slot);
        self.def_sources.insert(sid, (name, slot));
        self.def_maps.insert(sid, map);
        Some(map)
    }

    /// A changed Hew definition that is the only claimant of its file
    /// definition is rewritten in that definition's place (keeping its
    /// record: name, GUID, behavior, dictionaries the document has no say
    /// over). Returns the map index and the run to replace.
    pub(crate) fn in_place(&mut self, def: ComponentId) -> Option<(u32, usize)> {
        let sid = self.doc.sid_of(&EntityRef::Component(def))?;
        let r = self.reuse.as_ref()?;
        let ds = r.source.defs.get(&sid)?;
        let di = r.file_def(ds)?;
        // A file definition several Hew definitions stand for (one per
        // paint its placements passed down, as an import recorded before
        // a placement's paint became its instance's material) stays as it
        // is for the unchanged ones: an edited one gets a definition of its
        // own.
        let variants = r
            .source
            .defs
            .values()
            .filter(|d| d.name == ds.name && d.nth == ds.nth)
            .count();
        if r.claimed_defs.contains(&di) || variants > 1 {
            return None;
        }
        let map = self.model.definitions[di].map_index? as u32;
        let ri = self
            .model
            .geometry
            .iter()
            .position(|g| g.def_index == Some(map as usize))?;
        let carried = carry_unread(&self.model, ri, &self.reuse.as_ref()?.unread);
        let hidden = HiddenEdges::of(&self.model, ri);
        self.names_forget(di);
        let r = self.reuse.as_mut()?;
        r.claimed_defs.insert(di);
        self.names_remember(di);
        let r = self.reuse.as_mut()?;
        r.replace_runs.insert(map, ri);
        r.carried_runs.insert(ri, carried);
        r.def_hidden_edges.insert(ri, hidden);
        self.drop_run_dictionaries(ri, di);
        if let Some(name) = self.doc.component_name(def).filter(|n| !n.is_empty()) {
            let name = self.unique_def_name_beside(name.to_string(), Some(di));
            self.names_forget(di);
            self.model.definitions[di].name = name;
            self.names_remember(di);
        }
        Some((map, ri))
    }

    /// A changed Hew group, or an Object standing for a group of one solid,
    /// that came from one of the file's group placements is rewritten in that group's own definition (keeping its
    /// record: name, GUID, dictionaries the document has no say over)
    /// rather than as a new definition beside it. Returns the map index.
    ///
    /// The group is written at the identity in the frame its members are in:
    /// the world, or (`frame`) its component's. A component made in Hew
    /// starts with the world's frame, so a group taken into one keeps its
    /// world pose; one the file has in a component has its pose there.
    pub(crate) fn group_in_place(&mut self, node: NodeId, frame: Frame) -> Option<u32> {
        let pid = match (node, self.source_of(node)?.origin) {
            (NodeId::Group(_), Origin::Group { pid })
            | (NodeId::Object(_), Origin::GroupGeometry { pid }) => pid,
            _ => return None,
        };
        let site = self.site_of(node)?;
        let r = self.reuse.as_ref()?;
        let (defref, world) = match (r.placements_at.get(&site), frame) {
            (Some(p), _) => (p.defref, self.file_world(node, pid)),
            // (While its component is rewritten in place too: otherwise the
            // file's component stays, and the group in it.)
            (None, Frame::Definition) => {
                let p = r.in_defs.get(&site)?;
                if !r.replace_runs.values().any(|&ri| ri == p.base) {
                    return None;
                }
                (p.placed.defref, Some(p.pose))
            }
            (None, Frame::World) => return None,
        };
        let di = self.model.definitions.iter().position(|d| {
            d.map_index == Some(defref as usize) && d.kind == skpwright::DefinitionKind::Group
        })?;
        if r.claimed_defs.contains(&di) {
            return None;
        }
        // A definition other copies share (a group copied without Make
        // Unique, or placed inside a group so copied) stays as it is for
        // them: this group gets a definition of its own. Copies are counted
        // in the file as it was read, before the root list was cleared for
        // rewriting.
        if r.copied_defs.contains(&defref) {
            return None;
        }
        let map = defref;
        let ri = self
            .model
            .geometry
            .iter()
            .position(|g| g.def_index == Some(map as usize))?;
        let mut carried = carry_unread(&self.model, ri, &r.unread);
        // A placement that was posed elsewhere (or whose pose is not known)
        // leaves the guides, guide points and annotations kept in its
        // definition in the old frame, so they are not kept: the document
        // has its own of them.
        let moved = world.is_none_or(|world| {
            world
                .iter()
                .zip(IDENTITY.iter())
                .any(|(a, b)| (a - b).abs() > 1e-9)
        });
        // Its hidden edges bounding no face were in the placement's frame:
        // they go where the placement put them, or (its pose not known)
        // stay out rather than land elsewhere.
        let hidden = world.map(|w| HiddenEdges::of(&self.model, ri).posed(&w));
        // So does the rest of what the document never read in: the
        // placements, polylines, images and section planes the definition
        // keeps. (An image
        // it did read is written from the document, `image_into`.) With no
        // pose known they stay as the definition has them, and the notes
        // say so: nothing else holds them.
        if moved && let Some(w) = world {
            for (p, _) in &mut carried {
                p.transform = posed13(&w, &p.transform);
            }
            let run = &mut self.model.geometry[ri];
            for q in run.polylines.iter_mut().flat_map(|l| &mut l.points_m) {
                *q = posed_point(&w, *q);
            }
            for im in &mut run.images {
                im.transform = posed13(&w, &im.transform);
            }
            for sp in &mut run.sections {
                sp.plane = posed_plane(&w, sp.plane);
            }
        }
        let run = &self.model.geometry[ri];
        let holds_unread = !carried.is_empty()
            || !run.polylines.is_empty()
            || !run.sections.is_empty()
            || run.images.iter().any(|im| !self.image_read_in(im.pid));
        if holds_unread && (world.is_none() || self.moved_since_read(node)) {
            self.note(LEFT_BEHIND_NOTE);
        }
        self.names_forget(di);
        let r = self.reuse.as_mut()?;
        r.claimed_defs.insert(di);
        self.names_remember(di);
        let r = self.reuse.as_mut()?;
        r.replace_runs.insert(map, ri);
        r.carried_runs.insert(ri, carried);
        if let Some(hidden) = hidden {
            r.def_hidden_edges.insert(ri, hidden);
        }
        if moved {
            r.reframed_defs.insert(map as usize);
        }
        self.drop_run_dictionaries(ri, di);
        let name = match node {
            NodeId::Object(o) => self.doc.object_name(o),
            NodeId::Group(g) => self.doc.group_name(g),
            NodeId::Instance(_) => None,
        };
        if let Some(name) = name.filter(|n| !n.is_empty()) {
            self.names_forget(di);
            self.model.definitions[di].name = name.to_string();
            self.names_remember(di);
        }
        Some(map)
    }

    /// Whether the document read in the file's placed image `pid`.
    fn image_read_in(&self, pid: u32) -> bool {
        self.reuse.as_ref().is_some_and(|r| {
            r.source
                .nodes
                .values()
                .any(|n| n.origin == Origin::Image { pid })
        })
    }

    /// Whether `node`, a group or a solid standing for one, looks moved as a
    /// whole since its file was read: nothing read in with it is still where the file has it. (Hew keeps no
    /// pose for a group, only where its members are now.)
    fn moved_since_read(&self, node: NodeId) -> bool {
        let mut moved = false;
        let mut stack = vec![node];
        while let Some(node) = stack.pop() {
            if let NodeId::Group(g) = node {
                stack.extend(self.doc.group_members(g).unwrap_or_default());
                continue;
            }
            let Some(src) = self.source_of(node) else {
                continue;
            };
            let stays = match node {
                NodeId::Object(o) => self.doc.object(o).is_none_or(|ob| {
                    crate::object_hash(self.doc, &self.group_sketches, o) == src.geometry
                        || self.fills_the_same_box(ob, node, src.origin)
                }),
                NodeId::Instance(i) => {
                    let Some(pid) = origin_pid(src.origin) else {
                        continue;
                    };
                    let file = self.file_pose(node, pid);
                    let (Some(file), Some(now)) = (file, self.doc.instance_pose(i)) else {
                        continue;
                    };
                    let now = now.to_affine();
                    file.iter().zip(&now).all(|(a, b)| (a - b).abs() < 1e-6)
                }
                NodeId::Group(_) => continue,
            };
            if stays {
                return false;
            }
            moved = true;
        }
        moved
    }

    /// The file's pose of the placement `pid` that `node` was read from: in
    /// the world, or in the frame of the component definition it is in.
    fn file_pose(&self, node: NodeId, pid: u32) -> Option<[f64; 16]> {
        self.file_world(node, pid).or_else(|| {
            let site = self.site_of(node)?;
            Some(self.reuse.as_ref()?.in_defs.get(&site)?.pose)
        })
    }

    /// Whether `ob`, read from a group's geometry and changed since (it may
    /// be repainted only), still fills the box the file's geometry does.
    fn fills_the_same_box(&self, ob: &kernel::Object, node: NodeId, origin: Origin) -> bool {
        let Origin::GroupGeometry { pid } = origin else {
            return false;
        };
        let run = || {
            let site = self.site_of(node)?;
            let r = self.reuse.as_ref()?;
            let placed = r
                .placements_at
                .get(&site)
                .or_else(|| Some(&r.in_defs.get(&site)?.placed))?;
            let map = Some(placed.defref as usize);
            self.model.geometry.iter().find(|g| g.def_index == map)
        };
        let (Some(w), Some(run)) = (self.file_pose(node, pid), run()) else {
            return false;
        };
        let bounds = |pts: &mut dyn Iterator<Item = [f64; 3]>| {
            pts.fold([[f64::MAX; 3], [f64::MIN; 3]], |[lo, hi], p| {
                [
                    std::array::from_fn(|k| lo[k].min(p[k])),
                    std::array::from_fn(|k| hi[k].max(p[k])),
                ]
            })
        };
        // (The faces' corners: a line in the list may reach past the solid.)
        let corners = run
            .mesh
            .faces
            .iter()
            .flat_map(|f| f.outer.iter())
            .filter_map(|&v| run.mesh.vertices.get(v as usize));
        let file = bounds(&mut corners.map(|&p| posed_point(&w, p)));
        let now = bounds(&mut ob.vertices().iter().map(|(_, v)| {
            let p = v.position;
            [p.x, p.y, p.z]
        }));
        (0..2).all(|e| (0..3).all(|k| (file[e][k] - now[e][k]).abs() < 1e-6))
    }

    /// A rewritten run's old dictionaries go with it, and the definition's
    /// own are the document's now.
    fn drop_run_dictionaries(&mut self, ri: usize, di: usize) {
        // (A definition's guide points stay unless it is reframed, which
        // leaves it none: their dictionaries stay with them.)
        let reframed = self.model.definitions[di].map_index.is_some_and(|map| {
            self.reuse
                .as_ref()
                .is_some_and(|r| r.reframed_defs.contains(&map))
        });
        if let Some(map) = self.model.definitions[di].map_index
            && let Some(r) = self.reuse.as_mut()
        {
            let theirs = self
                .model
                .dictionaries
                .iter()
                .filter(|a| a.owner == Owner::Definition(di))
                .flat_map(|a| a.dictionaries.iter().cloned())
                .collect();
            r.rewritten_def_dicts.insert(map as u32, theirs);
        }
        self.model.dictionaries.retain(|a| match a.owner {
            Owner::Face(x, _)
            | Owner::Edge(x, _)
            | Owner::Curve(x, _)
            | Owner::Vertex(x, _)
            | Owner::Instance(x, _)
            | Owner::Image(x, _)
            | Owner::SectionPlane(x, _)
            | Owner::Polyline(x, _) => x != ri,
            Owner::GuidePoint(x, _) => x != ri || !reframed,
            Owner::Definition(x) => x != di,
            _ => true,
        });
    }

    /// A new component definition's name, unique among the file's
    /// components.
    pub(crate) fn unique_def_name(&self, name: String) -> String {
        self.unique_def_name_beside(name, None)
    }

    /// The name definition `i` holds among the file's components, or
    /// `None` for one that is not a component. A file definition not yet
    /// rewritten is taken under the name its component gives it in this
    /// save.
    fn def_taken_name(&self, i: usize) -> Option<&str> {
        let d = self.model.definitions.get(i)?;
        if d.kind != skpwright::DefinitionKind::Component {
            return None;
        }
        Some(
            self.reuse
                .as_ref()
                .filter(|r| !r.claimed_defs.contains(&i))
                .and_then(|r| r.def_name_after.get(&i))
                .map_or(d.name.as_str(), String::as_str),
        )
    }

    /// Takes definition `i`'s name out of the names counted, before
    /// something that changes it.
    pub(crate) fn names_forget(&mut self, i: usize) {
        let Some(name) = self.def_taken_name(i).map(str::to_string) else {
            return;
        };
        if let Some(counts) = self.def_names.get_mut() {
            match counts.get_mut(&name) {
                Some(n) if *n > 1 => *n -= 1,
                _ => {
                    counts.remove(&name);
                }
            }
        }
    }

    /// Counts definition `i`'s name, after [`Author::names_forget`] and
    /// the change, or for a definition just added.
    pub(crate) fn names_remember(&mut self, i: usize) {
        let Some(name) = self.def_taken_name(i).map(str::to_string) else {
            return;
        };
        if let Some(counts) = self.def_names.get_mut() {
            *counts.entry(name).or_insert(0) += 1;
        }
    }

    /// `name` made unique among the component definitions other than
    /// `own` (the one being named).
    fn unique_def_name_beside(&self, name: String, own: Option<usize>) -> String {
        let mut cache = self.def_names.borrow_mut();
        let counts = cache.get_or_insert_with(|| {
            let mut counts = BTreeMap::new();
            for i in 0..self.model.definitions.len() {
                if let Some(n) = self.def_taken_name(i) {
                    *counts.entry(n.to_string()).or_insert(0u32) += 1;
                }
            }
            counts
        });
        let own_name = own.and_then(|i| self.def_taken_name(i));
        let taken = |n: &str| {
            let held = counts.get(n).copied().unwrap_or(0);
            held > u32::from(own_name == Some(n))
        };
        if !taken(&name) {
            return name;
        }
        (1..)
            .map(|n| format!("{name}#{n}"))
            .find(|c| !taken(c))
            .expect("a free name")
    }

    // ── Materials and layers onto the file's ──────────────────────────────

    /// The file's materials under the document's: each live document
    /// material takes a record of its own ([`Author::claim_materials`]),
    /// or gets a new one under a name no other record has. A record no
    /// material took goes at the end of the save when nothing written uses
    /// it ([`Author::prune_materials_on_source`]).
    pub(crate) fn materials_on_source(&mut self) {
        let mut last_slot = self
            .model
            .material_links
            .iter()
            .map(|l| l.0)
            .max()
            .unwrap_or(0);
        let mats: Vec<(kernel::MaterialId, kernel::Material)> = self
            .doc
            .material_ids()
            .into_iter()
            .filter_map(|id| Some((id, self.doc.material(id)?.clone())))
            .collect();
        let claims = self.claim_materials(&mats);
        // Past the slot limit the materials something is painted with get
        // the slots, before the unused ones, and a material that looks like
        // an earlier one takes that one's slot when it has none of its own:
        // as a fresh save does ([`Author::palette_to_write`]).
        let unused: BTreeSet<kernel::MaterialId> =
            self.doc.unused_materials().into_iter().collect();
        // (Twins are told apart only when the new records do not all fit.)
        let wanted = claims.iter().filter(|c| c.is_none()).count();
        let over = usize::from(last_slot).saturating_add(wanted) > self.slot_limit;
        let twin_of: BTreeMap<kernel::MaterialId, kernel::MaterialId> = if over {
            self.palette_to_write(0).1.into_iter().collect()
        } else {
            BTreeMap::new()
        };
        let mut order: Vec<_> = mats.into_iter().zip(claims).collect();
        order.sort_by_key(|((id, _), _)| unused.contains(id));
        let used = order
            .iter()
            .filter(|((id, _), _)| !unused.contains(id))
            .count();
        let mut left_out = 0usize;
        let mut riders: Vec<(kernel::MaterialId, kernel::MaterialId)> = Vec::new();
        for ((id, m), claim) in order {
            // A material with no slot to take: a rider on its twin's, or
            // left out. (An unused one leaves nothing unpainted: it is
            // dropped without a word, as a fresh save drops it.)
            let mut no_slot = |left_out: &mut usize| {
                if unused.contains(&id) {
                    return;
                }
                match twin_of.get(&id) {
                    Some(&twin) => riders.push((id, twin)),
                    None => *left_out += 1,
                }
            };
            let index = match claim {
                Some((i, renamed)) => {
                    if renamed {
                        let name = held_material_name(&m.name).to_string();
                        set_material_record_name(&mut self.model.materials[i], name);
                    }
                    // The document's color, opacity and texture win; the
                    // rest of the file's record stays.
                    let record = &mut self.model.materials[i];
                    let written = crate::material_record(material_name(record), &m);
                    update_material(record, &written);
                    i
                }
                // A twin of an earlier material takes no slot while the
                // distinct ones need them: it rides on its stand-in's, as in
                // a fresh save.
                None if twin_of.contains_key(&id) => {
                    riders.push((id, twin_of[&id]));
                    continue;
                }
                None => {
                    // A new record needs a slot of its own; with none left
                    // the material is not written and paints nothing.
                    if usize::from(last_slot) >= self.slot_limit {
                        no_slot(&mut left_out);
                        continue;
                    }
                    let name = held_material_name(&m.name).to_string();
                    self.model.materials.push(crate::material_record(&name, &m));
                    self.model.materials.len() - 1
                }
            };
            self.pbr_on_source(index, m.pbr.as_ref());
            let slot = match self.model.material_links.iter().find(|l| l.1 == index) {
                Some(l) => l.0,
                None => {
                    let Some(next) = last_slot
                        .checked_add(1)
                        .filter(|&n| usize::from(n) <= self.slot_limit)
                    else {
                        no_slot(&mut left_out);
                        continue;
                    };
                    last_slot = next;
                    self.model.material_links.push((next, index));
                    next
                }
            };
            self.mat_slot.insert(id, slot);
            let d = dicts::with_unread(
                &self.model.dictionaries,
                &Owner::Material(index),
                self.attrs(AttrTarget::Entity(EntityRef::Material(id))),
            );
            self.model
                .dictionaries
                .retain(|a| a.owner != Owner::Material(index));
            if !d.is_empty() {
                self.model.dictionaries.push(skpwright::Attributes {
                    owner: Owner::Material(index),
                    dictionaries: d,
                });
            }
        }
        for (id, twin) in riders {
            match self.mat_slot.get(&twin).copied() {
                Some(slot) => {
                    self.mat_slot.insert(id, slot);
                }
                None => left_out += 1,
            }
        }
        self.model.material_links.sort_by_key(|l| l.0);
        if left_out > 0 {
            let fit = self.slot_limit;
            self.note_slots_left_out("materials", fit, used, left_out, "are left unpainted");
        }
    }

    /// The file record each of `mats` takes, no record taken twice, and
    /// whether the record is to be renamed for it. In order of preference:
    /// the record unchanged geometry painted with a material of this
    /// identity refers to; a record of the material's name; the record the
    /// material stood for under another name (it was renamed).
    fn claim_materials(
        &self,
        mats: &[(kernel::MaterialId, kernel::Material)],
    ) -> Vec<Option<(usize, bool)>> {
        let known = self.reuse.as_ref().map(|r| &r.source.materials);
        let mut claimed: BTreeSet<usize> = BTreeSet::new();
        let mut claims: Vec<Option<(usize, bool)>> = vec![None; mats.len()];
        let mut pass = |renamed: bool, wanted: &dyn Fn(usize) -> Option<String>| {
            for (k, claim) in claims.iter_mut().enumerate() {
                if claim.is_some() {
                    continue;
                }
                let Some(name) = wanted(k) else { continue };
                let found = (0..self.model.materials.len()).find(|i| {
                    !claimed.contains(i) && material_name(&self.model.materials[*i]) == name
                });
                if let Some(i) = found {
                    claimed.insert(i);
                    *claim = Some((i, renamed));
                }
            }
        };
        pass(false, &|k| {
            let identity = crate::source::material_hash(self.doc, Some(mats[k].0));
            known?
                .values()
                .find(|s| s.identity == identity)
                .map(|s| s.record.clone())
        });
        pass(false, &|k| Some(mats[k].1.name.clone()));
        pass(true, &|k| {
            let sid = self.doc.sid_of(&EntityRef::Material(mats[k].0))?;
            known?.get(&sid).map(|s| s.record.clone())
        });
        claims
    }

    /// Drops the file's materials no material of the document stands for
    /// (one deleted in Hew), when nothing written uses them — content the
    /// document never read in may still be painted with one, and then it
    /// stays. A record without a slot was never read and stays too. Runs
    /// once everything is written, and renumbers what refers to materials
    /// by position.
    pub(crate) fn prune_materials_on_source(&mut self) {
        let m = &self.model;
        let claimed: BTreeSet<usize> = self
            .mat_slot
            .values()
            .filter_map(|&s| m.material_links.iter().find(|l| l.0 == s).map(|l| l.1))
            .collect();
        let used = used_material_slots(m);
        let gone: BTreeSet<usize> = m
            .material_links
            .iter()
            .map(|l| l.1)
            .filter(|i| !claimed.contains(i))
            .filter(|&i| {
                !m.material_links
                    .iter()
                    .any(|l| l.1 == i && used.contains(&l.0))
            })
            .collect();
        if gone.is_empty() {
            return;
        }
        let mut remap: Vec<Option<usize>> = Vec::with_capacity(m.materials.len());
        let mut next = 0usize;
        for i in 0..m.materials.len() {
            if gone.contains(&i) {
                remap.push(None);
            } else {
                remap.push(Some(next));
                next += 1;
            }
        }
        let new_index = |i: usize| remap.get(i).copied().flatten();
        let m = &mut self.model;
        // An instance record no list places any more may still name one.
        let dropped: BTreeSet<u16> = m
            .material_links
            .iter()
            .filter(|l| gone.contains(&l.1))
            .map(|l| l.0)
            .collect();
        for i in &mut m.instances {
            if i.material.is_some_and(|s| dropped.contains(&s)) {
                i.material = None;
            }
        }
        let mut k = 0;
        m.materials.retain(|_| {
            let keep = remap[k].is_some();
            k += 1;
            keep
        });
        m.material_links = m
            .material_links
            .iter()
            .filter_map(|&(s, i)| Some((s, new_index(i)?)))
            .collect();
        m.current_material = m.current_material.and_then(new_index);
        m.features.material_pbr = std::mem::take(&mut m.features.material_pbr)
            .into_iter()
            .filter_map(|(i, p)| Some((new_index(i)?, p)))
            .collect();
        m.features.material_hatch = m
            .features
            .material_hatch
            .iter()
            .filter_map(|&(i, h)| Some((new_index(i)?, h)))
            .collect();
        m.dictionaries
            .retain(|a| !matches!(a.owner, Owner::Material(i) if gone.contains(&i)));
        for a in &mut m.dictionaries {
            if let Owner::Material(i) = a.owner
                && let Some(n) = new_index(i)
            {
                a.owner = Owner::Material(n);
            }
        }
    }

    /// The document's physically based properties onto the file's record
    /// for material `index`: only what changed, a new record when the file
    /// had none and the document has properties.
    fn pbr_on_source(&mut self, index: usize, doc: Option<&kernel::Pbr>) {
        let list = &mut self.model.features.material_pbr;
        match list.iter_mut().find(|(i, _)| *i == index) {
            Some((_, rec)) => crate::pbr::apply(rec, doc, false),
            None if doc.is_some() => {
                let mut rec = skpwright::PbrMaterial::default();
                crate::pbr::apply(&mut rec, doc, true);
                list.push((index, rec));
            }
            None => {}
        }
    }

    /// The file's layers under the document's tags. A tag stands for the
    /// layer it was read from (by stable id), else for the layer whose
    /// recorded tag path or name it matches, else gets a layer of its own.
    /// A tag renamed in the document renames its layer in place, keeping
    /// the layer's slot and every scene's and entity's reference to it; a
    /// layer no tag stands for any more goes at the end of the save when
    /// nothing written uses it ([`Author::prune_layers_on_source`]).
    pub(crate) fn layers_on_source(&mut self) {
        // A layer stands for the tag path a Hew-written file recorded for
        // it, else its own name.
        let recorded: BTreeMap<String, Vec<String>> = self
            .model
            .dictionaries
            .iter()
            .filter(|a| a.owner == Owner::Model)
            .flat_map(|a| a.dictionaries.iter())
            .filter(|d| d.name == dicts::HEW)
            .flat_map(|d| d.entries.iter())
            .filter(|(k, _)| k == "tag_paths")
            .flat_map(|(_, v)| match v {
                Value::Array(items) => items.clone(),
                _ => Vec::new(),
            })
            .filter_map(|item| match item {
                Value::Array(pair) => match pair.as_slice() {
                    [Value::Text(name), Value::Array(segs)] => Some((
                        name.clone(),
                        segs.iter()
                            .filter_map(|s| match s {
                                Value::Text(t) => Some(t.clone()),
                                _ => None,
                            })
                            .collect(),
                    )),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        // (A file's own folders name the rest: the path of their names,
        // then the layer's.)
        let (in_folders, src_pre) = crate::folders::source_paths(&self.model);
        self.src_folder_paths = src_pre;
        let by_path: BTreeMap<Vec<String>, usize> = self
            .model
            .layers
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, l)| {
                (
                    recorded
                        .get(&l.name)
                        .or_else(|| in_folders.get(&l.name))
                        .cloned()
                        .unwrap_or_else(|| vec![l.name.clone()]),
                    i,
                )
            })
            .collect();
        // The layer each tag was read from, by its stable id. Layers are
        // matched by name because the import itself reads a tag per name: two
        // layers of one name (which SketchUp does not normally allow) are one
        // tag in the document, so the first of them stands for it and the
        // other is left to the unused-layer pruning at the end of the save.
        let by_sid: BTreeMap<u64, usize> = self
            .reuse
            .as_ref()
            .map(|r| {
                r.source
                    .layers
                    .iter()
                    .filter_map(|(&sid, name)| {
                        let i = self
                            .model
                            .layers
                            .iter()
                            .skip(1)
                            .position(|l| &l.name == name)?
                            + 1;
                        Some((sid, i))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let tags: Vec<(Vec<String>, bool, Option<u64>)> = self
            .tags
            .iter()
            .map(|(p, &hidden)| {
                let sid = self.doc.sid_of(&EntityRef::Tag(p.clone()));
                (p.clone(), hidden, sid)
            })
            .collect();
        let mut taken: BTreeSet<String> =
            self.model.layers.iter().map(|l| l.name.clone()).collect();
        let mut claimed: BTreeSet<usize> = BTreeSet::new();
        // Each tag's layer: the one it was read from, for every tag that
        // has one, then by path for the rest — so a tag renamed keeps its
        // layer when a new tag has taken its old name.
        let mut found: Vec<Option<usize>> = Vec::with_capacity(tags.len());
        for (_, _, sid) in &tags {
            let i = sid
                .and_then(|s| by_sid.get(&s).copied())
                .filter(|i| claimed.insert(*i));
            found.push(i);
        }
        for (k, (path, _, _)) in tags.iter().enumerate() {
            if found[k].is_none()
                && let Some(&i) = by_path.get(path)
                && claimed.insert(i)
            {
                found[k] = Some(i);
            }
        }
        let mut tag_paths = Vec::new();
        // A layer no tag stands for any more (a deleted tag's, pruned at
        // the end of the save when nothing uses it) gives its name up to a
        // tag that wants it, and takes a numbered one meanwhile.
        for k in 1..self.model.layers.len() {
            if claimed.contains(&k) {
                continue;
            }
            let name = self.model.layers[k].name.clone();
            let wanted_by_tag = tags
                .iter()
                .any(|(path, _, _)| self.layer_name_for(path) == name);
            if wanted_by_tag {
                taken.remove(&name);
                let fresh = crate::unique_name(&format!("{name} (unused)"), "Tag", &mut taken);
                self.model.layers[k].name = fresh;
            }
        }
        // Tags with a layer first, so a renamed layer has given its old
        // name up before a new tag spelled that way takes a layer.
        // Where the new ones do not all fit, those something is on come
        // before the unused, as in a fresh save.
        let mut order: Vec<_> = tags.into_iter().zip(found).collect();
        let new = order.iter().filter(|(_, found)| found.is_none()).count();
        let top = self.model.layer_links.iter().map(|l| l.0).max();
        let over = usize::from(top.unwrap_or(0)) + new >= self.slot_limit;
        let carried = if over {
            crate::carried_tags(self.doc)
        } else {
            BTreeSet::new()
        };
        order.sort_by_key(|((path, _, _), found)| {
            (found.is_none(), over && !carried.contains(path.as_slice()))
        });
        let (mut used, mut left_out) = (0usize, 0usize);
        for ((path, hidden, _), found) in order {
            if path.is_empty() {
                continue;
            }
            used += 1;
            let top = self
                .model
                .layer_links
                .iter()
                .map(|l| l.0)
                .max()
                .unwrap_or(0);
            if found.is_none() && usize::from(top) + 1 >= self.slot_limit {
                // No slot left for a new layer: what is on this tag stays
                // on Layer0.
                left_out += 1;
                continue;
            }
            let i = match found {
                Some(i) => {
                    self.model.layers[i].visible = self.tag_visible(&path, hidden);
                    // A renamed tag renames its layer, in place: the name
                    // its path spells, unless another layer has it.
                    // (With folders, a layer named by the last segment or by
                    // the joined path already stands for its tag.)
                    let wanted = self.layer_name_for(&path);
                    let current = &self.model.layers[i].name;
                    let stands = *current == wanted || (self.folders && *current == path.join("/"));
                    if !stands {
                        taken.remove(&self.model.layers[i].name);
                        let name = crate::unique_name(&wanted, "Tag", &mut taken);
                        self.model.layers[i].name = name;
                    }
                    i
                }
                None => {
                    let name = crate::unique_name(&self.layer_name_for(&path), "Tag", &mut taken);
                    self.new_tag_layers.insert(path.clone());
                    let visible = self.tag_visible(&path, hidden);
                    self.model.layers.push(skpwright::Layer {
                        name,
                        visible,
                        rgba: crate::layer_color(self.model.layers.len()),
                    });
                    self.model.layers.len() - 1
                }
            };
            claimed.insert(i);
            let slot = match self.model.layer_links.iter().find(|l| l.1 == i) {
                Some(l) => l.0,
                None => {
                    let last = self.model.layer_links.iter().map(|l| l.0).max();
                    let Some(s) = last
                        .unwrap_or(0)
                        .checked_add(1)
                        .filter(|&n| usize::from(n) < self.slot_limit)
                    else {
                        // No slot left: what is on this tag stays on Layer0.
                        left_out += 1;
                        continue;
                    };
                    self.model.layer_links.push((s, i));
                    s
                }
            };
            self.layer_slot.insert(path.clone(), slot);
            tag_paths.push(Value::Array(vec![
                Value::Text(self.model.layers[i].name.clone()),
                dicts::path_value(&path),
            ]));
            let d = dicts::with_unread(
                &self.model.dictionaries,
                &Owner::Layer(i),
                self.attrs(AttrTarget::Entity(EntityRef::Tag(path))),
            );
            self.model
                .dictionaries
                .retain(|a| a.owner != Owner::Layer(i));
            if !d.is_empty() {
                self.model.dictionaries.push(skpwright::Attributes {
                    owner: Owner::Layer(i),
                    dictionaries: d,
                });
            }
        }
        if left_out > 0 {
            let fit = self.slot_limit - 1;
            self.note_slots_left_out("tags", fit, used, left_out, "are left on Layer0");
        }
        if !tag_paths.is_empty() {
            self.model_hew.set("tag_paths", Value::Array(tag_paths));
        }
    }

    /// Drops the file's group definitions nothing places any more (a
    /// group deleted in Hew): a SketchUp group is its one placement, and
    /// its definition is nothing on its own. Component definitions stay
    /// placed or not, as SketchUp keeps them. Runs once everything is
    /// written, and renumbers what refers to definitions and lists by
    /// position (the links and the dictionaries).
    pub(crate) fn prune_unplaced_groups_on_source(&mut self) {
        // A group's definition places the groups nested in it: once it
        // goes, theirs are unplaced too, so the pass repeats until
        // nothing more goes.
        loop {
            let placed: BTreeSet<u32> = self
                .model
                .geometry
                .iter()
                .flat_map(|r| {
                    r.placed
                        .iter()
                        .map(|p| p.defref)
                        .chain(r.images.iter().map(|im| im.defref))
                })
                .collect();
            let gone: Vec<usize> = self
                .model
                .definitions
                .iter()
                .enumerate()
                .filter(|(_, d)| {
                    d.kind == skpwright::DefinitionKind::Group
                        && d.map_index.is_some_and(|m| !placed.contains(&(m as u32)))
                })
                .map(|(i, _)| i)
                .rev()
                .collect();
            if gone.is_empty() {
                return;
            }
            for di in gone {
                self.remove_definition(di);
            }
        }
    }

    /// Removes definition `di` and its list from the model, renumbering
    /// every reference to the ones after it.
    fn remove_definition(&mut self, di: usize) {
        *self.def_names.get_mut() = None;
        let m = &mut self.model;
        let map = m.definitions[di].map_index;
        m.definitions.remove(di);
        // The features keyed by definition index: a removed definition's
        // snaps and procedure go with it, the rest move down.
        let down = |d: usize| if d > di { d - 1 } else { d };
        m.features.snaps.retain(|s| s.definition != Some(di));
        for s in &mut m.features.snaps {
            s.definition = s.definition.map(down);
        }
        m.features
            .procedures
            .retain(|p| p.definition != di && p.results.iter().all(|r| r.definition != di));
        for p in &mut m.features.procedures {
            p.definition = down(p.definition);
            for r in &mut p.results {
                r.definition = down(r.definition);
            }
        }
        m.definition_links.retain(|l| l.1 != di);
        for l in &mut m.definition_links {
            if l.1 > di {
                l.1 -= 1;
            }
        }
        // The records of its list go with it: annotations and guides in
        // the definition, and the placement entries of its instance list.
        // Their dictionaries are keyed by index, so the survivors'
        // dictionaries move down with them.
        if let Some(map) = map {
            fn drop_where<T>(v: &mut Vec<T>, gone: impl Fn(&T) -> bool) -> Vec<Option<usize>> {
                let mut remap = Vec::with_capacity(v.len());
                let mut next = 0;
                for item in v.iter() {
                    if gone(item) {
                        remap.push(None);
                    } else {
                        remap.push(Some(next));
                        next += 1;
                    }
                }
                let mut i = 0;
                v.retain(|_| {
                    let keep = remap[i].is_some();
                    i += 1;
                    keep
                });
                remap
            }
            let dims = drop_where(&mut m.dimensions, |d| d.def_index == Some(map));
            let radials = drop_where(&mut m.radial_dimensions, |d| d.def_index == Some(map));
            let texts = drop_where(&mut m.texts, |t| t.def_index == Some(map));
            let guides = drop_where(&mut m.guides, |g| g.def_index == Some(map));
            m.dictionaries.retain_mut(|a| {
                let (remap, i) = match a.owner {
                    Owner::Dimension(i) => (&dims, i),
                    Owner::RadialDimension(i) => (&radials, i),
                    Owner::Text(i) => (&texts, i),
                    Owner::Guide(i) => (&guides, i),
                    _ => return true,
                };
                match remap.get(i).copied().flatten() {
                    Some(n) => {
                        a.owner = match a.owner {
                            Owner::Dimension(_) => Owner::Dimension(n),
                            Owner::RadialDimension(_) => Owner::RadialDimension(n),
                            Owner::Text(_) => Owner::Text(n),
                            _ => Owner::Guide(n),
                        };
                        true
                    }
                    None => false,
                }
            });
        }
        let run = map.and_then(|map| m.geometry.iter().position(|r| r.def_index == Some(map)));
        if let Some(ri) = run {
            let pids: BTreeSet<u32> = m.geometry[ri].placed.iter().map(|p| p.pid).collect();
            drop_instances(m, |i| pids.contains(&i.pid));
            m.geometry.remove(ri);
            m.dictionaries.retain(|a| {
                !matches!(a.owner,
                    Owner::Face(x, _)
                    | Owner::Edge(x, _)
                    | Owner::Curve(x, _)
                    | Owner::Vertex(x, _)
                    | Owner::Instance(x, _)
                    | Owner::Image(x, _)
                    | Owner::SectionPlane(x, _)
                    | Owner::GuidePoint(x, _)
                    | Owner::Polyline(x, _) if x == ri)
            });
            for a in &mut m.dictionaries {
                match &mut a.owner {
                    Owner::Face(x, _)
                    | Owner::Edge(x, _)
                    | Owner::Curve(x, _)
                    | Owner::Vertex(x, _)
                    | Owner::Instance(x, _)
                    | Owner::Image(x, _)
                    | Owner::SectionPlane(x, _)
                    | Owner::GuidePoint(x, _)
                    | Owner::Polyline(x, _)
                        if *x > ri =>
                    {
                        *x -= 1;
                    }
                    _ => {}
                }
            }
        }
        if let Some(ri) = run {
            self.renumber_runs_after(ri);
        }
        let m = &mut self.model;
        m.dictionaries
            .retain(|a| !matches!(a.owner, Owner::Definition(x) if x == di));
        for a in &mut m.dictionaries {
            if let Owner::Definition(x) = &mut a.owner
                && *x > di
            {
                *x -= 1;
            }
        }
    }

    /// Moves three holders of a run index down past run `ri`, which
    /// [`Author::remove_definition`] took out: the carried placements'
    /// dictionaries waiting on their run and position
    /// (`PlacementRef::At`; those of `ri` go with it), `Reuse::root`, and
    /// the keys of `Reuse::carried_runs`. Nothing else is moved. The other
    /// run-keyed fields (`Reuse::def_hidden_edges`, the values of
    /// `Reuse::replace_runs`), the definition indexes in
    /// `Reuse::claimed_defs`, and the maps keyed by a site of the file as
    /// read (`placements_at`, `sites_of_pid`, `poses_at`, `used_sites`,
    /// `Reuse::placement_dicts`) keep their old numbers: the prune that
    /// calls this runs after the last list is written, when none of them
    /// is read again. A prune moved earlier must move them too.
    fn renumber_runs_after(&mut self, ri: usize) {
        self.placement_dicts.retain_mut(|(owner, _)| match owner {
            PlacementRef::At(x, _) if *x == ri => false,
            PlacementRef::At(x, _) => {
                if *x > ri {
                    *x -= 1;
                }
                true
            }
            PlacementRef::Pid(_) => true,
        });
        if let Some(r) = self.reuse.as_mut() {
            if r.root > ri {
                r.root -= 1;
            }
            r.carried_runs = std::mem::take(&mut r.carried_runs)
                .into_iter()
                .filter(|(x, _)| *x != ri)
                .map(|(x, v)| (if x > ri { x - 1 } else { x }, v))
                .collect();
        }
    }

    /// Drops the file's layers no tag of the document stands for (a tag
    /// deleted in Hew; a tag renamed is its layer renamed), when nothing
    /// written uses them — content the document never read in may still
    /// be on one, and then it stays. Runs once everything is written, and
    /// renumbers what refers to layers by position: the slot links,
    /// scenes' hidden-layer lists, and the layers' own dictionaries.
    pub(crate) fn prune_layers_on_source(&mut self) {
        let claimed: BTreeSet<usize> = self
            .layer_slot
            .values()
            .filter_map(|&s| {
                self.model
                    .layer_links
                    .iter()
                    .find(|l| l.0 == s)
                    .map(|l| l.1)
            })
            .collect();
        let m = &self.model;
        let used = crate::folders::used_slots(m);
        let slot_of = |i: usize| m.layer_links.iter().find(|l| l.1 == i).map(|l| l.0);
        let gone: BTreeSet<usize> = (1..m.layers.len())
            .filter(|i| !claimed.contains(i))
            .filter(|&i| slot_of(i).is_none_or(|s| !used.contains(&s)))
            .collect();
        if gone.is_empty() {
            return;
        }
        let mut remap: Vec<Option<usize>> = Vec::with_capacity(m.layers.len());
        let mut next = 0usize;
        for i in 0..m.layers.len() {
            if gone.contains(&i) {
                remap.push(None);
            } else {
                remap.push(Some(next));
                next += 1;
            }
        }
        let m = &mut self.model;
        let layers = std::mem::take(&mut m.layers);
        m.layers = layers
            .into_iter()
            .enumerate()
            .filter(|(i, _)| !gone.contains(i))
            .map(|(_, l)| l)
            .collect();
        m.layer_links = m
            .layer_links
            .iter()
            .filter_map(|&(s, i)| Some((s, remap[i]?)))
            .collect();
        // The active layer follows its layer (a pruned one leaves the
        // writers' default, layer 0).
        m.active_layer = m.active_layer.and_then(|i| remap.get(i).copied().flatten());
        for sc in &mut m.scenes {
            sc.hidden_layers = sc
                .hidden_layers
                .iter()
                .filter_map(|&i| remap.get(i).copied().flatten())
                .collect();
        }
        // The features keyed by layer index follow their layers; a folder
        // loses the layers that are gone.
        fn remap_folders(list: &mut [skpwright::LayerFolder], remap: &[Option<usize>]) {
            for f in list {
                f.layers = f
                    .layers
                    .iter()
                    .filter_map(|&i| remap.get(i).copied().flatten())
                    .collect();
                remap_folders(&mut f.folders, remap);
            }
        }
        remap_folders(&mut m.features.layer_folders, &remap);
        m.features.layer_line_styles = m
            .features
            .layer_line_styles
            .iter()
            .filter_map(|&(l, s)| Some((remap.get(l).copied().flatten()?, s)))
            .collect();
        m.features.layer_page_behavior = m
            .features
            .layer_page_behavior
            .iter()
            .filter_map(|&(l, v)| Some((remap.get(l).copied().flatten()?, v)))
            .collect();
        m.dictionaries
            .retain(|a| !matches!(a.owner, Owner::Layer(i) if gone.contains(&i)));
        for a in &mut m.dictionaries {
            if let Owner::Layer(i) = a.owner
                && let Some(Some(n)) = remap.get(i)
            {
                a.owner = Owner::Layer(*n);
            }
        }
    }

    /// The file's line styles a tag uses that the writer cannot write go,
    /// and the notes say so. skpwright writes only its twelve stock styles
    /// and refuses a tag naming any later one, which the reader returns
    /// for a style the file's maker defined; keeping it would make every
    /// save of the file fail.
    pub(crate) fn drop_unwritable_line_styles(&mut self) {
        let before = self.model.features.layer_line_styles.len();
        self.model
            .features
            .layer_line_styles
            .retain(|&(_, s)| s < WRITABLE_LINE_STYLES);
        if self.model.features.layer_line_styles.len() != before {
            self.note("a tag's custom line style is saved as a solid line");
        }
    }

    // ── The root list ─────────────────────────────────────────────────────

    /// The root list under construction: the file's loose geometry when it
    /// is kept (new loose geometry welds onto it), else empty.
    pub(crate) fn root_on_source(&mut self) -> RunBuf {
        let r = self.reuse.as_mut().expect("reuse mode");
        let run = &self.model.geometry[r.root];
        let mut buf = RunBuf::default();
        if r.keep_loose {
            buf.seed(&run.mesh, &run.curves);
        }
        for (p, dicts) in std::mem::take(&mut r.carried_root) {
            r.used.insert(p.pid);
            if !dicts.is_empty() {
                self.placement_dicts
                    .push((PlacementRef::At(r.root, buf.placed.len()), dicts));
            }
            buf.placed.push(p);
        }
        buf
    }

    /// A rewritten definition's placements the document never read in,
    /// put back after its own (see [`Reuse::unread`]).
    pub(crate) fn carried_into(&mut self, ri: usize) -> Vec<PlacedInstance> {
        let Some(r) = self.reuse.as_mut() else {
            return Vec::new();
        };
        let carried = r.carried_runs.remove(&ri).unwrap_or_default();
        let mut out = Vec::with_capacity(carried.len());
        // They are put after the placements the run holds now.
        let base = self.model.geometry[ri].placed.len();
        for (p, dicts) in carried {
            r.used.insert(p.pid);
            if !dicts.is_empty() {
                self.placement_dicts
                    .push((PlacementRef::At(ri, base + out.len()), dicts));
            }
            out.push(p);
        }
        out
    }

    /// The Objects standing for the file's loose geometry, written loose
    /// again (the loose geometry was not kept as it was).
    pub(crate) fn loose_on_source(&mut self, root: &mut RunBuf) {
        let objs = std::mem::take(&mut self.reuse.as_mut().expect("reuse mode").loose_objects);
        // Loose geometry rewritten beside drawing is written as a group
        // per solid, as a new file is: a list whose loose geometry is
        // drawn sketches reads back as those sketches alone.
        let drawing_written = self
            .doc
            .sketch_ids()
            .into_iter()
            .any(|s| crate::source::is_free(self.doc, s));
        if drawing_written {
            for o in objs {
                if let Some(p) = self.object_group(o, Frame::World) {
                    root.placed.push(p);
                }
            }
            return;
        }
        for o in objs {
            if let Some(obj) = self.doc.object(o) {
                let base = self.mat(obj.default_material());
                let (faces, edges) = (root.mesh.faces.len(), root.mesh.edges.len());
                self.object_into_with_base(root, obj, base);
                // Loose geometry has no placement to carry the Object's tag:
                // its faces and edges carry the layer — each the file's own
                // where it is still where it was.
                let layer = self.node_layer(NodeId::Object(o));
                let hidden = self.doc.node_user_hidden(NodeId::Object(o));
                self.reuse.as_ref().expect("reuse mode").loose_attrs.apply(
                    &mut root.mesh,
                    faces,
                    edges,
                    layer,
                    hidden,
                );
                if let Some(sid) = self.doc.sid_of(&EntityRef::Object(o)) {
                    self.origins.insert(sid, Origin::Loose);
                    self.loose_written += 1;
                }
            }
        }
        if self.reuse.as_ref().is_some_and(|r| r.keep_loose) {
            // Kept loose geometry: its Objects keep their origin.
            let kept: Vec<u64> = self
                .reuse
                .as_ref()
                .expect("reuse mode")
                .source
                .nodes
                .iter()
                .filter(|(_, n)| n.origin == Origin::Loose)
                .map(|(&s, _)| s)
                .collect();
            self.loose_written += kept.len();
            for s in kept {
                self.origins.insert(s, Origin::Loose);
            }
        }
    }

    /// The free sketches just written into the rewritten root list take
    /// back what the file's drawing carried ([`SketchCarry`]): each edge
    /// and face still where it was gets its hidden flag, shadow flags and
    /// dictionaries, and its layer too while every sketch that writes it
    /// has the tags the source recorded for it ([`SkpSource::sketch_tags`]);
    /// a sketch retagged in Hew is written on its own tag. Only what the
    /// sketches wrote is touched: no edge is added here.
    pub(crate) fn sketch_carry_on_source(&self, root: &mut RunBuf) {
        let Some(r) = self.reuse.as_ref() else {
            return;
        };
        let carry = &r.sketch_carry;
        if carry.edges.is_empty() && carry.faces.is_empty() {
            return;
        }
        let doc = self.doc;
        // Whether each sketch written (by its index in the list) still has
        // the tags recorded for it.
        let unchanged: Vec<bool> = root
            .sketch_ids
            .iter()
            .map(|&s| match r.source.sketch_tags.as_ref() {
                None => true,
                Some(record) => doc
                    .sid_of(&EntityRef::Sketch(s))
                    .and_then(|sid| record.get(&sid))
                    .is_some_and(|tags| tags.as_slice() == doc.sketch_tags(s)),
            })
            .collect();
        // A carried layer is written only while a tag of the document still
        // stands for it (or it is layer 0): a tag the person deleted does
        // not come back through its pieces.
        let stands = |layer: u16| layer == 0 || self.layer_slot.values().any(|&s| s == layer);
        let mut edges: BTreeMap<usize, bool> = BTreeMap::new();
        for &(ei, si) in &root.sketch_edges {
            *edges.entry(ei).or_insert(true) &= unchanged.get(si).copied().unwrap_or(false);
        }
        for (ei, layer_kept) in edges {
            let e = &root.mesh.edges[ei];
            let Some(c) = carry
                .edges
                .get(&LooseAttrs::edge_key(&root.mesh, e.v0, e.v1))
            else {
                continue;
            };
            let e = &mut root.mesh.edges[ei];
            e.hidden = c.hidden;
            e.casts_shadows = c.casts;
            e.receives_shadows = c.receives;
            if layer_kept && stands(c.layer) {
                e.layer = c.layer;
            }
            if !c.dicts.is_empty() {
                root.edge_dicts.push((ei, c.dicts.clone()));
            }
        }
        for &(fi, si) in &root.sketch_faces {
            let f = &root.mesh.faces[fi];
            let Some(c) = carry.faces.get(&LooseAttrs::face_key(&root.mesh, &f.outer)) else {
                continue;
            };
            let f = &mut root.mesh.faces[fi];
            f.hidden = c.hidden;
            f.casts_shadows = c.casts;
            f.receives_shadows = c.receives;
            if unchanged.get(si).copied().unwrap_or(false) && stands(c.layer) {
                f.layer = c.layer;
            }
            root.face_dicts
                .extend(c.dicts.iter().cloned().map(|d| (fi, d)));
        }
    }

    /// The file's hidden edges that bound no face, back in the rewritten
    /// root list after everything the document wrote: one whose place the
    /// document has drawn on is the document's now.
    pub(crate) fn hidden_edges_on_source(&mut self, root: &mut RunBuf) {
        let Some(r) = self.reuse.as_mut() else {
            return;
        };
        Self::hidden_edges_into(root, std::mem::take(&mut r.hidden_edges));
    }

    /// The hidden edges bounding no face of the definition rewritten in
    /// the file's run `ri`, back in its list after everything the document
    /// wrote there.
    pub(crate) fn def_hidden_edges_into(&mut self, run: &mut RunBuf, ri: usize) {
        if let Some(hidden) = self
            .reuse
            .as_mut()
            .and_then(|r| r.def_hidden_edges.remove(&ri))
        {
            Self::hidden_edges_into(run, hidden);
        }
    }

    /// `hidden` written into the list `root`: one whose place the document
    /// has drawn on is the document's now.
    fn hidden_edges_into(root: &mut RunBuf, hidden: HiddenEdges) {
        let mut curve_at: BTreeMap<u32, u32> = BTreeMap::new();
        for ([a, b], edge, dicts) in hidden.edges {
            let v0 = root.vertex(Point3::new(a[0], a[1], a[2]));
            let v1 = root.vertex(Point3::new(b[0], b[1], b[2]));
            let before = root.mesh.edges.len();
            let Some(i) = root.edge(v0, v1, false) else {
                continue;
            };
            if i < before {
                continue;
            }
            let curve = edge.curve.and_then(|c| {
                let theirs = hidden.curves.get(&c)?;
                let at = *curve_at.entry(c).or_insert_with(|| {
                    root.curves.push(skpwright::Curve {
                        members: 0,
                        ..theirs.clone()
                    });
                    root.curves.len() as u32 - 1
                });
                root.curves[at as usize].members += 1;
                Some(at)
            });
            root.mesh.edges[i] = skpwright::MeshEdge {
                v0,
                v1,
                curve,
                ..edge
            };
            if !dicts.is_empty() {
                root.edge_dicts.push((i, dicts));
            }
        }
    }

    /// Guides: the file's model-level guides the document still has stay
    /// (with their dictionaries), the others go; a definition's guides
    /// stay (the document sees them once per placement); the document's
    /// new guides are added. Guide points likewise, in the root list.
    pub(crate) fn guides_on_source(&mut self, root: &mut RunBuf) {
        let doc_guide_ids: Vec<GuideId> = self
            .doc
            .guide_ids()
            .into_iter()
            .filter(|&g| self.doc.guide(g).is_some())
            .collect();
        let doc_guides: Vec<Guide> = doc_guide_ids
            .iter()
            .filter_map(|&g| self.doc.guide(g).copied())
            .collect();
        // Each document guide's layer: its first tag's. A file guide the
        // document still has goes on that layer (a tag deleted or renamed in
        // Hew moves the guide), and a file guide on the line of two document
        // guides takes the one on its own layer first.
        let doc_layers: Vec<u16> = doc_guide_ids.iter().map(|&g| self.guide_layer(g)).collect();
        // Each document guide's dash: what the file's guide is drawn with
        // once matched (the document carries the file's stipple from
        // opening, so an untouched guide keeps its own).
        let doc_dashes: Vec<u16> = doc_guide_ids
            .iter()
            .map(|&g| self.doc.guide_dash(g).mask())
            .collect();
        // The file as it will be saved: the root's new placements are still
        // in `root`, the definitions' are in the model.
        let ri = self.reuse.as_ref().expect("reuse mode").root;
        let walk_limit = self.reuse.as_ref().expect("reuse mode").guide_walk_limit;
        let poses = {
            let run = &mut self.model.geometry[ri];
            let placed = std::mem::replace(&mut run.placed, root.placed.clone());
            let poses = shown_guide_poses(&self.model, ri, walk_limit);
            self.model.geometry[ri].placed = placed;
            poses
        };
        let near = |a: Point3, b: [f64; 3]| (a - Point3::new(b[0], b[1], b[2])).length() < 1e-6;
        let line_matches = |g: &skpwright::Guide, h: &Guide| match *h {
            Guide::Line {
                origin,
                direction,
                span,
            } => {
                let d = kernel::Vec3::new(g.direction[0], g.direction[1], g.direction[2]);
                let p = Point3::new(g.point_m[0], g.point_m[1], g.point_m[2]);
                d.normalized().is_ok_and(|u| {
                    crate::same_guide_line(
                        p,
                        u,
                        crate::file_guide_span(g.bounds, d.length()),
                        origin,
                        direction,
                        span,
                    )
                })
            }
            Guide::Point { .. } => false,
        };
        // Which of the document's guides the file already has. A guide the
        // file holds inside a definition stays there only when the document
        // has a guide at every pose of every shown placement of the
        // definition in the file as it will be written (one to one, in
        // definition order); otherwise it leaves, and the document's are
        // written as the model's own. Then the file's model-level guides
        // claim, one to one.
        let mut matched = vec![false; doc_guides.len()];
        // (A reframed group definition's guides are not in the file any
        // more: the document's are written as its own.)
        let reframed = self
            .reuse
            .as_ref()
            .expect("reuse mode")
            .reframed_defs
            .clone();
        let mut removed_lines: BTreeSet<usize> = BTreeSet::new();
        let mut removed_points: BTreeSet<(usize, usize)> = BTreeSet::new();
        let source_poses = self
            .reuse
            .as_ref()
            .expect("reuse mode")
            .guides_source_poses
            .clone();
        let defs: BTreeSet<usize> = self
            .model
            .guides
            .iter()
            .filter_map(|g| g.def_index)
            .chain(
                self.model
                    .geometry
                    .iter()
                    .filter(|r| !r.guide_points.is_empty())
                    .filter_map(|r| r.def_index),
            )
            .filter(|m| !reframed.contains(m))
            .collect();
        for m in defs {
            // Where the definition's guides are tested: its shown
            // placements in the file as it will be written, or, when the
            // walk over that file passed its limit, those of the source.
            // A definition with no shown placement there keeps its guides,
            // and they claim nothing.
            let poses: &[kernel::Transform] = match &poses {
                Some(p) => p.shown.get(&m),
                None => source_poses.get(&m),
            }
            .map_or(&[], Vec::as_slice);
            if poses.is_empty() {
                continue;
            }
            // A guide fails at a pose with no document guide to claim, and
            // then leaves its definition (the document's copies are written
            // as the model's own) only when the source showed the
            // definition: the document held the guide then. Otherwise the
            // importer never showed it, the person cannot have erased it,
            // and it stays, keeping the claims it made.
            let removable = source_poses.contains_key(&m);
            for (gi, g) in self.model.guides.iter().enumerate() {
                // (A guide hidden in the file was never shown.)
                if g.def_index != Some(m) || g.hidden {
                    continue;
                }
                let mut claimed: Vec<usize> = Vec::new();
                let mut ok = true;
                for t in poses {
                    let p = t.apply_point(Point3::new(g.point_m[0], g.point_m[1], g.point_m[2]));
                    let posed = t.apply_vector(kernel::Vec3::new(
                        g.direction[0],
                        g.direction[1],
                        g.direction[2],
                    ));
                    let Ok(d) = posed.normalized() else { continue };
                    let span = crate::file_guide_span(g.bounds, posed.length());
                    let hit = doc_guides.iter().enumerate().position(|(hi, h)| {
                        !matched[hi]
                            && !claimed.contains(&hi)
                            && matches!(*h, Guide::Line { origin, direction, span: s }
                                if crate::same_guide_line(p, d, span, origin, direction, s))
                    });
                    match hit {
                        Some(hi) => claimed.push(hi),
                        None if removable => {
                            ok = false;
                            break;
                        }
                        None => {}
                    }
                }
                if ok {
                    for hi in claimed {
                        matched[hi] = true;
                    }
                } else {
                    removed_lines.insert(gi);
                }
            }
            for (ri2, run) in self.model.geometry.iter().enumerate() {
                if run.def_index != Some(m) {
                    continue;
                }
                for (pi, gp) in run.guide_points.iter().enumerate() {
                    if gp.hidden {
                        continue;
                    }
                    let mut claimed: Vec<usize> = Vec::new();
                    let mut ok = true;
                    for t in poses {
                        let p =
                            t.apply_point(Point3::new(gp.point_m[0], gp.point_m[1], gp.point_m[2]));
                        let hit = doc_guides.iter().enumerate().position(|(hi, h)| {
                            !matched[hi]
                                && !claimed.contains(&hi)
                                && matches!(*h, Guide::Point { position } if near(position, [p.x, p.y, p.z]))
                        });
                        match hit {
                            Some(hi) => claimed.push(hi),
                            None if removable => {
                                ok = false;
                                break;
                            }
                            None => {}
                        }
                    }
                    if ok {
                        for hi in claimed {
                            matched[hi] = true;
                        }
                    } else {
                        removed_points.insert((ri2, pi));
                    }
                }
            }
        }
        // A guide hidden with Edit > Hide was never in the document (a
        // Hew guide has no hidden state; one on a hidden layer opens tagged
        // and is matched like any other): the file keeps it as it is.
        let unseen = |_layer: u16, hidden: bool| hidden;
        let mut keep: Vec<bool> = Vec::new();
        let mut relayer: Vec<(usize, u16, u16)> = Vec::new();
        for (gi, g) in self.model.guides.iter().enumerate() {
            if let Some(m) = g.def_index {
                keep.push(!reframed.contains(&m) && !removed_lines.contains(&gi));
                continue;
            }
            // (Kept before any matching: an unseen guide on the line of a
            // seen one, or of one drawn in Hew, must not take its match.)
            if unseen(g.layer, g.hidden) {
                keep.push(true);
                continue;
            }
            let candidates = || {
                doc_guides
                    .iter()
                    .enumerate()
                    .filter(|(hi, h)| !matched[*hi] && line_matches(g, h))
            };
            let hit = candidates()
                .find(|(hi, _)| doc_layers[*hi] == g.layer)
                .or_else(|| candidates().next());
            match hit {
                Some((hi, _)) => {
                    matched[hi] = true;
                    relayer.push((gi, doc_layers[hi], doc_dashes[hi]));
                    keep.push(true);
                }
                None => keep.push(false),
            }
        }
        for (gi, layer, stipple) in relayer {
            self.model.guides[gi].layer = layer;
            self.model.guides[gi].stipple = stipple;
        }
        // Guide points among the root list's own. Each one that stays
        // keeps its dictionaries under its new index.
        let points = std::mem::take(&mut self.model.geometry[ri].guide_points);
        let mut root_point_at: Vec<Option<usize>> = Vec::with_capacity(points.len());
        for mut gp in points {
            if unseen(gp.layer, gp.hidden) {
                root_point_at.push(Some(root.guide_points.len()));
                root.guide_points.push(gp);
                continue;
            }
            let candidates = || {
                doc_guides.iter().enumerate().filter(|(hi, h)| {
                    !matched[*hi]
                        && matches!(**h, Guide::Point { position } if near(position, gp.point_m))
                })
            };
            let hit = candidates()
                .find(|(hi, _)| doc_layers[*hi] == gp.layer)
                .or_else(|| candidates().next());
            if let Some((hi, _)) = hit {
                matched[hi] = true;
                gp.layer = doc_layers[hi];
                root_point_at.push(Some(root.guide_points.len()));
                root.guide_points.push(gp);
            } else {
                root_point_at.push(None);
            }
        }
        // Drop the unmatched model-level guides, remapping the guide
        // dictionaries' indices.
        let mut new_index = Vec::with_capacity(keep.len());
        let mut n = 0;
        for &k in &keep {
            new_index.push(k.then_some(n));
            if k {
                n += 1;
            }
        }
        let mut i = 0;
        self.model.guides.retain(|_| {
            let k = keep[i];
            i += 1;
            k
        });
        self.model.dictionaries.retain_mut(|a| match a.owner {
            Owner::Guide(g) => match new_index.get(g).copied().flatten() {
                Some(ng) => {
                    a.owner = Owner::Guide(ng);
                    true
                }
                None => false,
            },
            Owner::GuidePoint(x, i) if x == ri => match root_point_at.get(i).copied().flatten() {
                Some(ni) => {
                    a.owner = Owner::GuidePoint(x, ni);
                    true
                }
                None => false,
            },
            Owner::GuidePoint(x, i) => {
                if removed_points.contains(&(x, i)) {
                    return false;
                }
                let before = removed_points.range((x, 0)..(x, i)).count();
                a.owner = Owner::GuidePoint(x, i - before);
                true
            }
            _ => true,
        });
        // A definition's guide points that left.
        for &(x, i) in removed_points.iter().rev() {
            self.model.geometry[x].guide_points.remove(i);
        }
        // The document's new guides.
        for (hi, h) in doc_guides.into_iter().enumerate() {
            if matched[hi] {
                continue;
            }
            let pid = self.pid();
            // (On its first tag's layer, as a fresh write puts it.)
            let layer = doc_layers[hi];
            match h {
                Guide::Line {
                    origin,
                    direction,
                    span,
                } => {
                    let d = self.attrs(AttrTarget::Entity(EntityRef::Guide(doc_guide_ids[hi])));
                    if !d.is_empty() {
                        self.model.dictionaries.push(skpwright::Attributes {
                            owner: Owner::Guide(self.model.guides.len()),
                            dictionaries: d,
                        });
                    }
                    self.model.guides.push(skpwright::Guide {
                        def_index: None,
                        point_m: [origin.x, origin.y, origin.z],
                        direction: [direction.x, direction.y, direction.z],
                        pid,
                        bounds: crate::guide_bounds(span),
                        layer,
                        material: None,
                        hidden: false,
                        casts_shadows: true,
                        receives_shadows: true,
                        stipple: doc_dashes[hi],
                    });
                }
                Guide::Point { position } => {
                    let p = [position.x, position.y, position.z];
                    root.guide_points.push(skpwright::GuidePoint {
                        pid,
                        point_m: p,
                        anchor_m: p,
                        layer,
                        ..Default::default()
                    });
                }
            }
        }
    }

    /// Section planes: the file's stay; the document's cut (and each
    /// scene's) names a file plane at the same place, or a new one.
    pub(crate) fn sections_on_source(
        &mut self,
        root: &mut RunBuf,
    ) -> Vec<(SectionPlaneState, u32)> {
        let ri = self.reuse.as_ref().expect("reuse mode").root;
        root.sections = std::mem::take(&mut self.model.geometry[ri].sections);
        // The file's dictionaries of the root list's planes, by plane id:
        // the planes' indices change below.
        let mut theirs: BTreeMap<u32, Vec<skpwright::Dictionary>> = BTreeMap::new();
        self.model.dictionaries.retain_mut(|a| match a.owner {
            Owner::SectionPlane(x, k) if x == ri => {
                if let Some(sp) = root.sections.get(k) {
                    theirs
                        .entry(sp.pid)
                        .or_default()
                        .extend(std::mem::take(&mut a.dictionaries));
                }
                false
            }
            _ => true,
        });
        let mut planes: Vec<(SectionPlaneState, u32)> = Vec::new();
        // A file plane is the cut when it holds the cut's origin and keeps
        // the side the cut keeps (its normal is the cut's turned over).
        let file_plane = |sp: &skpwright::SectionPlane, s: &SectionPlaneState| {
            let [a, b, c, d] = sp.plane;
            let n = kernel::Vec3::new(a, b, c);
            let on = (n.dot(s.origin.to_vec()) * 39.37007874015748 + d).abs() < 1e-4;
            on && (n + s.normal).length() < 1e-6
        };
        let doc_plane = self.doc.section_plane();
        let kept = self.kept_scene_cuts(root);
        // The cut the document opened with, when it is a scene's own plane
        // inside a component and that scene still shows it from the
        // document's saved view: the reopened file takes it from the scene,
        // and the model's own planes stay as they are.
        let opened = self.reuse.as_ref().expect("reuse mode").opened_section;
        let from_scene = doc_plane.is_some_and(|d| {
            same_cut(opened, Some(d))
                && !root.sections.iter().any(|sp| file_plane(sp, &d))
                && self.doc.scenes().iter().zip(&kept).any(|(s, k)| {
                    k.is_some()
                        && s.camera.is_some()
                        && s.camera == self.doc.camera_state()
                        && same_cut(s.section.flatten(), Some(d))
                })
        });
        let scene_planes: Vec<SectionPlaneState> = self
            .doc
            .scenes()
            .iter()
            .enumerate()
            .filter(|&(k, _)| kept.get(k).is_none_or(Option::is_none))
            .filter_map(|(_, s)| s.section.flatten())
            .collect();
        self.reuse.as_mut().expect("reuse mode").scene_cuts = kept;
        let doc_cut = doc_plane.filter(|_| !from_scene);
        // The plane Hew took when the file was opened goes when nothing
        // holds it any more: the cut was deleted or moved off it, and no
        // scene shows it. (It is known by its id: a plane Hew never took,
        // even one lying on the same plane, stays.)
        if let Some(old) = self.reuse.as_ref().expect("reuse mode").opened_section_pid
            && let Some(old_sp) = root.sections.iter().find(|sp| sp.pid == old)
        {
            let listed = self
                .reuse
                .as_ref()
                .expect("reuse mode")
                .scene_cuts
                .iter()
                .flatten()
                .flatten()
                .any(|&pid| pid == old);
            let held = listed
                || doc_plane
                    .iter()
                    .copied()
                    .chain(self.doc.scenes().iter().filter_map(|s| s.section.flatten()))
                    .any(|s| file_plane(old_sp, &s));
            if !held {
                root.sections.retain(|sp| sp.pid != old);
            }
        }
        for s in doc_cut.iter().chain(scene_planes.iter()) {
            if planes.iter().any(|(p, _)| same_plane(p, s)) {
                continue;
            }
            let pid = match root.sections.iter().find(|sp| file_plane(sp, s)) {
                Some(sp) => sp.pid,
                None => {
                    let pid = self.pid();
                    root.sections.push(skpwright::SectionPlane {
                        pid,
                        plane: skp_plane(s),
                        ..Default::default()
                    });
                    pid
                }
            };
            planes.push((*s, pid));
        }
        // Each plane a cut holds records that cut's origin (the document's
        // before a scene's); a plane nothing holds keeps what it had.
        let mut cut_of: BTreeMap<u32, SectionPlaneState> = BTreeMap::new();
        for (s, pid) in &planes {
            cut_of.entry(*pid).or_insert(*s);
        }
        for (k, sp) in root.sections.iter().enumerate() {
            let mut ds = theirs.remove(&sp.pid).unwrap_or_default();
            if let Some(cut) = cut_of.get(&sp.pid) {
                for d in ds.iter_mut().filter(|d| d.name == crate::dicts::HEW) {
                    d.entries.retain(|(key, _)| key != "section_origin");
                }
                ds.retain(|d| d.name != crate::dicts::HEW || !d.entries.is_empty());
                ds.extend(crate::dicts::section_origin_dict(cut));
            }
            if !ds.is_empty() {
                self.model.dictionaries.push(skpwright::Attributes {
                    owner: Owner::SectionPlane(ri, k),
                    dictionaries: ds,
                });
            }
        }
        root.active_section = if from_scene {
            self.model.geometry[ri].active_section
        } else {
            doc_plane.filter(|s| s.active).and_then(|s| {
                planes
                    .iter()
                    .find(|(p, _)| same_plane(p, &s))
                    .map(|&(_, pid)| pid)
            })
        };
        planes
    }

    /// The file scene each document scene stands for, in the document's
    /// order: by identity (the scene the document's own came from), else
    /// by name for a scene the source has no record of. A file scene the
    /// source accounts for goes only to its own scene: one the document
    /// deleted donates nothing to a new scene that reuses its name.
    fn file_scene_matches(&self, file_scenes: &[skpwright::Scene]) -> Vec<Option<usize>> {
        let scenes = self.doc.scenes();
        let src = &self.reuse.as_ref().expect("reuse mode").source;
        let accounted: BTreeSet<usize> = src.scenes.values().copied().collect();
        let mut taken: BTreeSet<usize> = BTreeSet::new();
        let mut matched: Vec<Option<usize>> = vec![None; scenes.len()];
        for (s, m) in scenes.iter().zip(matched.iter_mut()) {
            if let Some(&fi) = src.scenes.get(&s.sid)
                && fi < file_scenes.len()
                && taken.insert(fi)
            {
                *m = Some(fi);
            }
        }
        for (s, m) in scenes.iter().zip(matched.iter_mut()) {
            if m.is_some() || src.scenes.contains_key(&s.sid) {
                continue;
            }
            if let Some(fi) = file_scenes.iter().enumerate().position(|(fi, f)| {
                f.name == s.name && !accounted.contains(&fi) && !taken.contains(&fi)
            }) {
                taken.insert(fi);
                *m = Some(fi);
            }
        }
        matched
    }

    /// The file scenes whose own section planes still show the cut their
    /// document scene holds, once `root` and the definitions are as written:
    /// each keeps the file's list, planes inside definitions included.
    fn kept_scene_cuts(&mut self, root: &RunBuf) -> Vec<Option<Vec<u32>>> {
        let ri = self.reuse.as_ref().expect("reuse mode").root;
        let file_scenes = self.model.scenes.clone();
        if file_scenes.is_empty() {
            return Vec::new();
        }
        let matched = self.file_scene_matches(&file_scenes);
        // The placements decide where a definition's plane lands, and the
        // root list's are still in `root`.
        let run = &mut self.model.geometry[ri];
        let placed = std::mem::replace(&mut run.placed, root.placed.clone());
        let sections = std::mem::replace(&mut run.sections, root.sections.clone());
        let world = skp_import::section_planes_world(&self.model, &first_poses(&self.model, ri));
        let run = &mut self.model.geometry[ri];
        run.placed = placed;
        run.sections = sections;
        self.doc
            .scenes()
            .iter()
            .zip(matched)
            .map(|(s, m)| {
                let f = &file_scenes[m?];
                let cut = s.section?;
                if !f.saved.has(SceneProperties::ACTIVE_SECTION_PLANES) {
                    return None;
                }
                let theirs: Vec<u32> = f
                    .active_section_planes
                    .iter()
                    .copied()
                    .filter(|pid| world.contains_key(pid))
                    .collect();
                let shown = theirs.first().and_then(|pid| world.get(pid).copied());
                same_cut(shown, cut).then_some(theirs)
            })
            .collect()
    }

    /// Scenes, by identity (by name for one the source has no record of): the document's camera, hidden nodes, hidden layers
    /// and cut over the file's scene of the same name (whose style,
    /// shadows, axes, thumbnail and hidden faces and edges stay); the
    /// document's order; a scene the document dropped goes.
    pub(crate) fn scenes_on_source(&mut self, planes: &[(SectionPlaneState, u32)]) {
        let file_scenes = std::mem::take(&mut self.model.scenes);
        // Pids the document's tree speaks for: a file scene's hidden pid
        // that names none of them (a face, an edge) stays hidden.
        let node_pids: BTreeSet<u32> = self
            .reuse
            .as_ref()
            .expect("reuse mode")
            .placements
            .keys()
            .copied()
            .chain(self.pids.values().copied())
            .collect();
        // Layers the document's tags speak for: a file scene's hidden layer
        // that is none of them (the default layer) stays hidden.
        let tag_layers: BTreeSet<usize> = self
            .layer_slot
            .values()
            .filter_map(|&slot| Some(self.model.layer_links.iter().find(|l| l.0 == slot)?.1))
            .collect();
        let matched = self.file_scene_matches(&file_scenes);
        let scene_cuts = self.reuse.as_ref().expect("reuse mode").scene_cuts.clone();
        self.scenes(planes);
        let authored = std::mem::take(&mut self.model.scenes);
        // Where each file scene lands in the written list, for what is
        // keyed by scene index.
        let mut landing: Vec<Option<usize>> = vec![None; file_scenes.len()];
        for (k, m) in matched.iter().enumerate() {
            if let Some(fi) = *m {
                landing[fi] = Some(k);
            }
        }
        for (k, mut s) in authored.into_iter().enumerate() {
            if let Some(f) = matched[k].map(|fi| &file_scenes[fi]) {
                let mut merged = f.clone();
                merged.name = s.name.clone();
                // The properties the document captures, in the file's own
                // terms: a hidden set the file already saves keeps the
                // file's bits for it (2017 has one, 2026 two).
                let ours = s.saved;
                let mut bits = f.saved.0;
                let mut set = |bit: u32, on: bool| {
                    if on {
                        bits |= bit;
                    } else {
                        bits &= !bit;
                    }
                };
                set(SceneProperties::CAMERA, ours.has(SceneProperties::CAMERA));
                set(
                    SceneProperties::VISIBLE_LAYERS,
                    ours.has(SceneProperties::VISIBLE_LAYERS),
                );
                set(
                    SceneProperties::ACTIVE_SECTION_PLANES,
                    ours.has(SceneProperties::ACTIVE_SECTION_PLANES),
                );
                set(
                    SceneProperties::STYLE_AND_FOG,
                    ours.has(SceneProperties::STYLE_AND_FOG),
                );
                // The scene's look as the document has it goes onto the
                // file's style for the scene (the rest of it stays).
                if let Some(theirs) = s.rendering.take() {
                    match &mut merged.rendering {
                        Some(r) => {
                            r.background = theirs.background;
                            r.sky = theirs.sky;
                            r.sky_color = theirs.sky_color;
                            r.ground = theirs.ground;
                            r.ground_color = theirs.ground_color;
                            r.model_axes = theirs.model_axes;
                        }
                        None => merged.rendering = Some(theirs),
                    }
                }
                let hidden = SceneProperties::HIDDEN_GEOMETRY
                    | SceneProperties::HIDDEN_GEOMETRY_2
                    | SceneProperties::HIDDEN_OBJECTS;
                if !ours.has(SceneProperties::HIDDEN_GEOMETRY) {
                    bits &= !hidden;
                } else if bits & hidden == 0 {
                    bits |= SceneProperties::HIDDEN_GEOMETRY;
                }
                merged.saved = SceneProperties(bits);
                merged.description = std::mem::take(&mut s.description);
                // The scene's own camera, with what Hew holds no state for
                // (two-point perspective, 2D zoom and pan) kept while its
                // view is the file's own.
                let file_camera = merged.camera.take();
                merged.camera = s.camera.take();
                if let (Some(old), Some(new)) = (file_camera.as_ref(), merged.camera.as_mut())
                    && same_look(old, new)
                {
                    new.two_point_perspective = old.two_point_perspective;
                    new.scale_2d = old.scale_2d;
                    new.offset_2d = old.offset_2d;
                    new.description = old.description.clone();
                    new.undecoded = old.undecoded;
                }
                let kept: Vec<u32> = f
                    .hidden_entities
                    .iter()
                    .copied()
                    .filter(|p| !node_pids.contains(p))
                    .collect();
                merged.hidden_entities = kept
                    .into_iter()
                    .chain(s.hidden_entities.drain(..))
                    .collect();
                merged.hidden_layers = f
                    .hidden_layers
                    .iter()
                    .copied()
                    .filter(|i| !tag_layers.contains(i))
                    .chain(s.hidden_layers.drain(..))
                    .collect();
                merged.active_section_planes = match scene_cuts.get(k).cloned().flatten() {
                    Some(theirs) => theirs,
                    None => std::mem::take(&mut s.active_section_planes),
                };
                self.model.scenes.push(merged);
            } else {
                self.model.scenes.push(s);
            }
        }
        let m = &mut self.model;
        m.features.scene_pages = m
            .features
            .scene_pages
            .iter()
            .filter_map(|(i, e)| Some((landing.get(*i).copied().flatten()?, e.clone())))
            .collect();
        m.features.scene_environment = m
            .features
            .scene_environment
            .iter()
            .filter_map(|(i, e)| Some((landing.get(*i).copied().flatten()?, e.clone())))
            .collect();
        m.dictionaries.retain(|a| match a.owner {
            Owner::Scene(i)
            | Owner::SceneRendering(i)
            | Owner::SceneShadowInfo(i)
            | Owner::SceneAxes(i) => landing.get(i).copied().flatten().is_some(),
            _ => true,
        });
        for a in &mut m.dictionaries {
            match a.owner {
                Owner::Scene(i) => a.owner = Owner::Scene(landing[i].unwrap_or(i)),
                Owner::SceneRendering(i) => {
                    a.owner = Owner::SceneRendering(landing[i].unwrap_or(i))
                }
                Owner::SceneShadowInfo(i) => {
                    a.owner = Owner::SceneShadowInfo(landing[i].unwrap_or(i))
                }
                Owner::SceneAxes(i) => a.owner = Owner::SceneAxes(landing[i].unwrap_or(i)),
                _ => {}
            }
        }
        m.selected_scene = m
            .selected_scene
            .and_then(|i| landing.get(i).copied().flatten());
    }

    /// The model's dictionaries: the file's own (SketchUp's and anything
    /// the document does not hold) with the document's attributes over
    /// them.
    pub(crate) fn model_dictionaries_on_source(&mut self) {
        let doc_attrs = self.attrs(AttrTarget::Document);
        let theirs: Vec<skpwright::Dictionary> = self
            .model
            .dictionaries
            .iter()
            .filter(|a| a.owner == Owner::Model)
            .flat_map(|a| a.dictionaries.iter())
            .filter(|d| !is_sketchup_owned(&d.name))
            .cloned()
            .collect();
        let doc_attrs = keep_unread(&theirs, doc_attrs);
        let ours: BTreeSet<String> = doc_attrs.iter().map(|d| d.name.clone()).collect();
        for a in self
            .model
            .dictionaries
            .iter_mut()
            .filter(|a| a.owner == Owner::Model)
        {
            // What the document imported from the file it now owns: a
            // dictionary it no longer has was deleted in it.
            a.dictionaries.retain(|d| {
                d.name != dicts::HEW && !ours.contains(&d.name) && is_sketchup_owned(&d.name)
            });
        }
        self.model
            .dictionaries
            .retain(|a| a.owner != Owner::Model || !a.dictionaries.is_empty());
        if !doc_attrs.is_empty() {
            self.model.dictionaries.push(skpwright::Attributes {
                owner: Owner::Model,
                dictionaries: doc_attrs,
            });
        }
    }

    /// The file's dimensions and texts Hew wrote (marked in their `hew`
    /// dictionary) go: the document's own annotations are written in their
    /// place. SketchUp's own stay as the file has them, except one the
    /// document read in and has since changed or deleted, which goes too
    /// (a changed one is written from the document); one it read in and
    /// left alone stays the file's and is not written again.
    pub(crate) fn annotations_on_source(&mut self, root: &RunBuf) {
        // The file as it will be saved: the root's new placements are still
        // in `root`, the definitions' are in the model.
        let now = self.reuse.as_ref().map(|r| r.root).and_then(|ri| {
            let run = &mut self.model.geometry[ri];
            let placed = std::mem::replace(&mut run.placed, root.placed.clone());
            let wanted = annotated_defs(&self.model);
            let poses = shown_poses(&self.model, ri, &wanted, WALK_BUDGET, true);
            let paths = path_poses(&self.model, ri, &anchor_paths(&self.model));
            self.model.geometry[ri].placed = placed;
            poses.map(|p| (p, paths))
        });
        let (now, now_paths) = match now {
            Some((p, q)) => (Some(p), Some(q)),
            None => (None, None),
        };
        let open_paths = self
            .reuse
            .as_ref()
            .map(|r| r.annotation_open_paths.clone())
            .unwrap_or_default();
        let open_poses = self
            .reuse
            .as_ref()
            .map(|r| r.annotation_open_poses.clone())
            .unwrap_or_default();
        // A record kept in a definition rides the placements of that
        // definition in the saved file, while the document shows the
        // annotation free, where the file's placement was when it was
        // opened. It stays the file's only while the definition's shown
        // placements are where they were; one moved or deleted (or added
        // to) leaves the document's annotation to be written as the
        // model's own.
        let posed = |def: usize| -> bool {
            let (Some(now), Some(open)) = (&now, open_poses.get(&def)) else {
                return true;
            };
            let here = now.shown.get(&def).map(Vec::as_slice).unwrap_or(&[]);
            if here.len() != open.len() {
                return false;
            }
            // The importer reads a record in a definition only when the
            // definition has one placement in all, hidden ones and
            // everything under a hidden placement included: a hidden copy
            // added since would leave the record unread on reopen.
            if now.total.get(&def).copied().unwrap_or(0) != 1 {
                return false;
            }
            let mut used = vec![false; here.len()];
            open.iter().all(|o| {
                let oa = o.to_affine();
                let hit = here.iter().enumerate().position(|(i, h)| {
                    !used[i]
                        && h.to_affine()
                            .iter()
                            .zip(oa.iter())
                            .all(|(x, y)| (x - y).abs() < 1e-6)
                });
                hit.is_some_and(|i| {
                    used[i] = true;
                    true
                })
            })
        };
        let marked = |m: &Model, owner: Owner| {
            m.dictionaries
                .iter()
                .filter(|a| a.owner == owner)
                .flat_map(|a| a.dictionaries.iter())
                .any(|d| d.name == dicts::HEW && d.entries.iter().any(|(k, _)| k == "annotation"))
        };
        // Where an anchor lands in what the file will hold: from the root
        // list as it is being rewritten, through the placements its path
        // names (each into the run its definition now has), to the list
        // holding its entity, as a writer resolves it; a run no placement
        // reaches (a rewritten definition's old record) holds nothing.
        let model = &self.model;
        let at_root = self.reuse.as_ref().map(|r| r.root);
        let run_of_ref = |defref: u32| -> Option<usize> {
            let &(_, di) = model.definition_links.iter().find(|l| l.0 == defref)?;
            let map = model.definitions.get(di)?.map_index?;
            model
                .geometry
                .iter()
                .position(|r| r.def_index == Some(map))
                .filter(|&ri| Some(ri) != at_root)
        };
        let placed = |list: Option<usize>| -> &[PlacedInstance] {
            match list {
                None => &root.placed,
                Some(ri) => &model.geometry[ri].placed,
            }
        };
        let holds = |list: Option<usize>, e: u32| {
            let (mesh, curves) = match list {
                None => (&root.mesh, &root.curves[..]),
                Some(ri) => (&model.geometry[ri].mesh, &model.geometry[ri].curves[..]),
            };
            mesh.vertex_pids.contains(&e)
                || mesh.edges.iter().any(|x| x.pid == e)
                || mesh.faces.iter().any(|x| x.pid == e)
                || curves.iter().any(|x| x.pid == e)
        };
        let mut reachable: BTreeSet<usize> = BTreeSet::new();
        let mut todo = vec![None];
        while let Some(list) = todo.pop() {
            for p in placed(list) {
                if let Some(ri) = run_of_ref(p.defref)
                    && reachable.insert(ri)
                {
                    todo.push(Some(ri));
                }
            }
        }
        let lands = |entity: Option<u32>, path: &[u32]| -> bool {
            let Some(e) = entity else {
                return path.is_empty();
            };
            let mut list = None;
            for &step in path {
                let Some(next) = placed(list)
                    .iter()
                    .find(|p| p.pid == step)
                    .and_then(|p| run_of_ref(p.defref))
                else {
                    return false;
                };
                list = Some(next);
            }
            // With no path a writer looks in the root list, then through
            // its placements.
            holds(list, e) || (path.is_empty() && reachable.iter().any(|&ri| holds(Some(ri), e)))
        };
        // The placements an anchor path goes through are where they were
        // when the record was shown: the document's annotation is free, and
        // a record riding a moved placement would move on reopen.
        let path_stays = |path: &[u32]| -> bool {
            if path.is_empty() {
                return true;
            }
            match (&now_paths, open_paths.get(path)) {
                // Within the tolerance the sibling `posed` check uses: a
                // rewritten pose does not come back bit for bit.
                (Some(n), Some(o)) => n
                    .get(path)
                    .is_some_and(|w| w.iter().zip(o.iter()).all(|(x, y)| (x - y).abs() < 1e-6)),
                _ => true,
            }
        };
        let held = |a: &skpwright::Anchor| {
            (a.entity.is_none() || (lands(a.entity, &a.path) && path_stays(&a.path)))
                && (a.second.is_none()
                    || (lands(a.second, &a.second_path) && path_stays(&a.second_path)))
        };
        // A record in a group definition rewritten at the identity from
        // elsewhere is in the old frame: the document's own is written.
        let reframed = self
            .reuse
            .as_ref()
            .map(|r| r.reframed_defs.clone())
            .unwrap_or_default();
        // A group definition nothing places any more goes at the end of
        // the save (`prune_unplaced_groups_on_source`), its records with
        // it: an annotation kept there would be written nowhere.
        let placed_now: BTreeSet<u32> = model
            .geometry
            .iter()
            .flat_map(|r| r.placed.iter().map(|p| p.defref))
            .chain(root.placed.iter().map(|p| p.defref))
            .collect();
        let pruned: BTreeSet<usize> = model
            .definitions
            .iter()
            .filter(|d| d.kind == skpwright::DefinitionKind::Group)
            .filter_map(|d| d.map_index)
            .filter(|m| !placed_now.contains(&(*m as u32)))
            .collect();
        let in_frame = |def_index: Option<usize>| {
            def_index.is_none_or(|m| !reframed.contains(&m) && !pruned.contains(&m) && posed(m))
        };
        let anchored = |key: (u8, u32)| -> bool {
            match key {
                (0, pid) => model
                    .texts
                    .iter()
                    .filter(|t| t.pid == pid)
                    .all(|t| in_frame(t.def_index) && held(&t.anchor)),
                (1, pid) => model
                    .dimensions
                    .iter()
                    .filter(|d| d.pid == pid)
                    .all(|d| in_frame(d.def_index) && held(&d.start) && held(&d.end)),
                // A radius dimension hangs on an edge of its own list.
                (_, pid) => model
                    .radial_dimensions
                    .iter()
                    .filter(|d| d.pid == pid)
                    .all(|d| {
                        let list = d.def_index.and_then(|map| {
                            model
                                .geometry
                                .iter()
                                .position(|r| r.def_index == Some(map))
                                .filter(|ri| reachable.contains(ri))
                        });
                        in_frame(d.def_index)
                            && match (d.def_index, list, d.edge) {
                                (_, _, None) => true,
                                (None, _, Some(e)) => holds(None, e),
                                (Some(_), Some(ri), Some(e)) => holds(Some(ri), e),
                                (Some(_), None, Some(_)) => false,
                            }
                    }),
            }
        };
        // The file's records the document read in, by list and pid: kept
        // when the annotation is unchanged and what it is attached to is
        // still written, dropped otherwise (the document writes its own:
        // a record whose entity is gone would be left out, or attached
        // elsewhere).
        let mut dropped: BTreeSet<(u8, u32)> = BTreeSet::new();
        let read_in: Vec<(u64, crate::source::AnnotationSource)> = self
            .reuse
            .as_ref()
            .map(|r| {
                r.source
                    .annotations
                    .iter()
                    .map(|(&h, a)| (h, a.clone()))
                    .collect()
            })
            .unwrap_or_default();
        for (sid, src) in read_in {
            let key = match src.origin {
                skp_import::AnnotationOrigin::Text { pid, .. } => (0, pid),
                skp_import::AnnotationOrigin::Dimension { pid, .. } => (1, pid),
                skp_import::AnnotationOrigin::RadialDimension { pid, .. } => (2, pid),
            };
            let live = crate::source::annotation_of(self.doc, sid);
            let kept = live.filter(|&id| {
                crate::source::annotation_hash(self.doc, id) == src.hash && anchored(key)
            });
            match kept {
                Some(id) => {
                    self.kept_annotations.insert(id);
                }
                None => {
                    dropped.insert(key);
                    // The document still has the annotation and writes it
                    // anew: the record's other dictionaries go with it.
                    if let Some(id) = live {
                        let owners: Vec<Owner> = match key {
                            (0, pid) => (0..self.model.texts.len())
                                .filter(|&i| self.model.texts[i].pid == pid)
                                .map(Owner::Text)
                                .collect(),
                            (1, pid) => (0..self.model.dimensions.len())
                                .filter(|&i| self.model.dimensions[i].pid == pid)
                                .map(Owner::Dimension)
                                .collect(),
                            (_, pid) => (0..self.model.radial_dimensions.len())
                                .filter(|&i| self.model.radial_dimensions[i].pid == pid)
                                .map(Owner::RadialDimension)
                                .collect(),
                        };
                        for a in self
                            .model
                            .dictionaries
                            .iter()
                            .filter(|a| owners.contains(&a.owner))
                        {
                            for d in a.dictionaries.iter().filter(|d| d.name != dicts::HEW) {
                                self.carried_annotation_dicts
                                    .entry(id)
                                    .or_default()
                                    .push(d.clone());
                            }
                        }
                    }
                }
            }
        }
        // Index maps for the survivors, per list.
        let keep_texts: Vec<bool> = (0..self.model.texts.len())
            .map(|i| {
                !marked(&self.model, Owner::Text(i))
                    && !dropped.contains(&(0, self.model.texts[i].pid))
            })
            .collect();
        let keep_dims: Vec<bool> = (0..self.model.dimensions.len())
            .map(|i| {
                !marked(&self.model, Owner::Dimension(i))
                    && !dropped.contains(&(1, self.model.dimensions[i].pid))
            })
            .collect();
        let keep_radials: Vec<bool> = (0..self.model.radial_dimensions.len())
            .map(|i| {
                !marked(&self.model, Owner::RadialDimension(i))
                    && !dropped.contains(&(2, self.model.radial_dimensions[i].pid))
            })
            .collect();
        let remap = |keep: &[bool]| -> Vec<Option<usize>> {
            let mut n = 0;
            keep.iter()
                .map(|&k| {
                    let r = k.then_some(n);
                    n += usize::from(k);
                    r
                })
                .collect()
        };
        let (rt, rd, rr) = (remap(&keep_texts), remap(&keep_dims), remap(&keep_radials));
        fn retain<T>(v: &mut Vec<T>, keep: &[bool]) {
            let mut i = 0;
            v.retain(|_| {
                let k = keep[i];
                i += 1;
                k
            });
        }
        retain(&mut self.model.texts, &keep_texts);
        retain(&mut self.model.dimensions, &keep_dims);
        retain(&mut self.model.radial_dimensions, &keep_radials);
        self.model.dictionaries.retain_mut(|a| {
            let (map, i) = match a.owner {
                Owner::Text(i) => (&rt, i),
                Owner::Dimension(i) => (&rd, i),
                Owner::RadialDimension(i) => (&rr, i),
                _ => return true,
            };
            match map.get(i).copied().flatten() {
                Some(n) => {
                    a.owner = match a.owner {
                        Owner::Text(_) => Owner::Text(n),
                        Owner::Dimension(_) => Owner::Dimension(n),
                        _ => Owner::RadialDimension(n),
                    };
                    true
                }
                None => false,
            }
        });
    }

    pub(crate) fn camera_on_source(&mut self) {
        if let Some(c) = self.doc.camera_state() {
            let mut cam = camera(&c);
            // The file's camera keeps what Hew holds no state for (two-point
            // perspective, the 2D zoom and pan, the description) for as long
            // as the view is the file's own; a camera the user moved starts
            // again from the defaults, with no image width or ratio unless
            // the document still holds them.
            if let Some(file) = self.model.camera.as_ref().filter(|f| same_look(f, &cam)) {
                cam.two_point_perspective = file.two_point_perspective;
                cam.scale_2d = file.scale_2d;
                cam.offset_2d = file.offset_2d;
                cam.description = file.description.clone();
                cam.undecoded = file.undecoded;
            }
            self.model.camera = Some(cam);
        } else {
            self.model.camera = None;
        }
    }
}

/// The placement persistent id an origin names, if any.
fn origin_pid(o: Origin) -> Option<u32> {
    match o {
        Origin::GroupGeometry { pid }
        | Origin::GroupOwnGeometry { pid }
        | Origin::Group { pid }
        | Origin::Instance { pid }
        | Origin::Image { pid } => Some(pid),
        Origin::Loose | Origin::DefinitionGeometry { .. } => None,
    }
}

/// The placements of run `ri` the document never read in, each with its
/// dictionaries.
fn carry_unread(
    model: &Model,
    ri: usize,
    unread: &BTreeSet<u32>,
) -> Vec<(PlacedInstance, Vec<skpwright::Dictionary>)> {
    model.geometry[ri]
        .placed
        .iter()
        .enumerate()
        .filter(|(_, p)| unread.contains(&p.pid))
        .map(|(pi, p)| {
            let dicts = model
                .dictionaries
                .iter()
                .filter(|a| a.owner == Owner::Instance(ri, pi))
                .flat_map(|a| a.dictionaries.iter().cloned())
                .collect();
            (p.clone(), dicts)
        })
        .collect()
}

/// As `skp-import` judges it: a model dictionary SketchUp keeps for itself.
fn is_sketchup_owned(name: &str) -> bool {
    matches!(name, "ModelProperties" | "GeoReference")
        || name.starts_with("GSU_")
        || name.starts_with("SU_")
}

/// Every material slot something in the model is painted with. An instance
/// record counts while a list still places it.
fn used_material_slots(m: &Model) -> BTreeSet<u16> {
    let mut used: BTreeSet<u16> = BTreeSet::new();
    let mut placed: BTreeSet<u32> = BTreeSet::new();
    for r in &m.geometry {
        for f in &r.mesh.faces {
            used.extend(f.front_material);
            used.extend(f.back_material);
        }
        used.extend(r.mesh.edges.iter().filter_map(|e| e.material));
        used.extend(r.placed.iter().map(|p| p.material));
        used.extend(r.sections.iter().filter_map(|s| s.material));
        used.extend(r.guide_points.iter().filter_map(|g| g.material));
        used.extend(r.polylines.iter().filter_map(|p| p.material));
        placed.extend(r.placed.iter().map(|p| p.pid));
    }
    used.extend(
        m.instances
            .iter()
            .filter(|i| placed.contains(&i.pid))
            .filter_map(|i| i.material),
    );
    used.extend(m.texts.iter().filter_map(|t| t.material));
    used.extend(m.dimensions.iter().filter_map(|d| d.material));
    used.extend(m.radial_dimensions.iter().filter_map(|d| d.material));
    used.extend(m.guides.iter().filter_map(|g| g.material));
    used.extend(
        m.features
            .procedures
            .iter()
            .flat_map(|p| p.results.iter().map(|r| r.material)),
    );
    used
}

/// A material's name as the document holds it: the format allows repeats and
/// nothing finds a material by name. Only an empty name takes the fallback.
fn held_material_name(name: &str) -> &str {
    if name.trim().is_empty() {
        "Material"
    } else {
        name
    }
}

fn set_material_record_name(m: &mut skpwright::Material, to: String) {
    match m {
        skpwright::Material::Solid { name, .. } | skpwright::Material::Textured { name, .. } => {
            *name = to;
        }
    }
}

fn material_name(m: &skpwright::Material) -> &str {
    match m {
        skpwright::Material::Solid { name, .. } | skpwright::Material::Textured { name, .. } => {
            name
        }
    }
}

/// The document's color, opacity and texture onto the file's record; a
/// texture the document changed (or added, or removed) replaces the
/// record's shape.
fn update_material(file: &mut skpwright::Material, doc: &skpwright::Material) {
    use skpwright::Material::{Solid, Textured};
    match (&mut *file, doc) {
        (
            Solid { rgba, opacity, .. },
            Solid {
                rgba: r,
                opacity: o,
                ..
            },
        ) => {
            if rgba[..3] != r[..3] {
                *rgba = *r;
            }
            if (*opacity - o).abs() > 1.0 / 255.0 {
                *opacity = *o;
            }
        }
        (
            Textured {
                texture,
                image_bytes,
                applied_size_in,
                avg_rgba,
                opacity,
                ..
            },
            Textured {
                texture: t,
                image_bytes: ib,
                applied_size_in: asi,
                avg_rgba: ar,
                opacity: o,
                ..
            },
        ) => {
            // The file's average color (what SketchUp draws with textures
            // off) stays with its image: Hew keeps none of its own (its
            // tint is white), so only a new image takes the document's —
            // and with it a file name that fits its format.
            if image_bytes != ib {
                *texture = t.clone();
                *image_bytes = ib.clone();
                *avg_rgba = *ar;
            }
            let close = |a: Option<(f64, f64)>, b: Option<(f64, f64)>| match (a, b) {
                (Some(a), Some(b)) => (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6,
                _ => a.is_none() && b.is_none(),
            };
            if !close(*applied_size_in, *asi) {
                *applied_size_in = *asi;
            }
            if (*opacity - o).abs() > 1.0 / 255.0 {
                *opacity = *o;
            }
        }
        _ => *file = doc.clone(),
    }
}

/// The highest persistent id anywhere in the model, the writers' own
/// count included (snaps and procedure results): the one base every fresh
/// pid of a save starts past.
fn max_pid(m: &Model) -> u32 {
    m.geometry
        .iter()
        .flat_map(|r| {
            r.mesh
                .vertex_pids
                .iter()
                .copied()
                .chain(r.mesh.edges.iter().map(|e| e.pid))
                .chain(r.mesh.faces.iter().map(|f| f.pid))
                .chain(r.placed.iter().map(|p| p.pid))
                .chain(r.sections.iter().map(|s| s.pid))
                .chain(r.curves.iter().map(|c| c.pid))
                .chain(r.guide_points.iter().map(|g| g.pid))
                .chain(r.polylines.iter().map(|g| g.pid))
                .chain(r.images.iter().map(|i| i.pid))
        })
        .chain(m.texts.iter().map(|x| x.pid))
        .chain(m.dimensions.iter().map(|d| d.pid))
        .chain(m.radial_dimensions.iter().map(|d| d.pid))
        .chain(m.guides.iter().map(|g| g.pid))
        .chain(m.instances.iter().map(|i| i.pid))
        .chain(m.features.snaps.iter().map(|s| s.pid))
        .chain(
            m.features
                .procedures
                .iter()
                .flat_map(|p| p.results.iter().map(|r| r.pid)),
        )
        .max()
        .unwrap_or(0)
}

/// Where the placements of the definitions that hold guides are in a file.
#[derive(Default)]
pub(crate) struct GuidePoses {
    /// The world poses of the shown placements, by definition map index.
    pub(crate) shown: BTreeMap<usize, Vec<kernel::Transform>>,
    /// How many placements each definition has in all, hidden ones and
    /// those under a hidden placement included (only when the walk was
    /// asked to count them).
    pub(crate) total: BTreeMap<usize, usize>,
}

/// The world poses of every shown placement of each definition that holds
/// a guide, through every level of nesting, as the importer shows them
/// (`world_guides`): a placement hidden with Edit > Hide, and everything
/// under it, is left out, as is a placement of a list already above it.
/// The walk starts at the root list `root` of `model` as it stands. `None`
/// when the walk outgrows the importer's own limit on placements.
fn shown_guide_poses(model: &Model, root: usize, limit: usize) -> Option<GuidePoses> {
    // Only a definition that holds a guide has its placements kept.
    let guided: BTreeSet<usize> = model
        .guides
        .iter()
        .filter_map(|g| g.def_index)
        .chain(
            model
                .geometry
                .iter()
                .filter(|r| !r.guide_points.is_empty())
                .filter_map(|r| r.def_index),
        )
        .collect();
    shown_poses(model, root, &guided, limit, false)
}

/// The definitions that hold a dimension or a text of the file's own.
fn annotated_defs(model: &Model) -> BTreeSet<usize> {
    model
        .dimensions
        .iter()
        .filter_map(|d| d.def_index)
        .chain(model.texts.iter().filter_map(|t| t.def_index))
        .chain(model.radial_dimensions.iter().filter_map(|d| d.def_index))
        .collect()
}

/// Every non-empty anchor path of the file's dimensions and texts.
fn anchor_paths(model: &Model) -> BTreeSet<Vec<u32>> {
    let mut out = BTreeSet::new();
    let mut add = |a: &skpwright::Anchor| {
        for p in [&a.path, &a.second_path] {
            if !p.is_empty() {
                out.insert(p.clone());
            }
        }
    };
    for t in &model.texts {
        add(&t.anchor);
    }
    for d in &model.dimensions {
        add(&d.start);
        add(&d.end);
    }
    out
}

/// The world pose of the placement each of `paths` ends at, walking from
/// the root list `root`; a path that does not resolve has no entry.
fn path_poses(
    model: &Model,
    root: usize,
    paths: &BTreeSet<Vec<u32>>,
) -> BTreeMap<Vec<u32>, [f64; 16]> {
    let run_of: BTreeMap<u32, usize> = model
        .geometry
        .iter()
        .enumerate()
        .filter_map(|(ri, r)| Some((r.def_index? as u32, ri)))
        .collect();
    let mut out = BTreeMap::new();
    for path in paths {
        let (mut list, mut world) = (root, IDENTITY);
        let mut ok = true;
        for &step in path {
            let Some(p) = model.geometry[list].placed.iter().find(|p| p.pid == step) else {
                ok = false;
                break;
            };
            let Some(&next) = run_of.get(&p.defref) else {
                ok = false;
                break;
            };
            world = mat_mul(&world, &mat_of(&p.transform));
            list = next;
        }
        if ok {
            out.insert(path.clone(), world);
        }
    }
    out
}

/// [`shown_guide_poses`] for the definitions `guided` names.
fn shown_poses(
    model: &Model,
    root: usize,
    guided: &BTreeSet<usize>,
    limit: usize,
    count_hidden: bool,
) -> Option<GuidePoses> {
    let mut out = GuidePoses::default();
    if guided.is_empty() {
        return Some(out);
    }
    let run_of: BTreeMap<u32, usize> = model
        .geometry
        .iter()
        .enumerate()
        .filter_map(|(ri, r)| Some((r.def_index? as u32, ri)))
        .collect();
    let mut visited = 0usize;
    // (list, its world pose, the lists above it)
    let mut stack: Vec<(usize, [f64; 16], Vec<usize>, bool)> =
        vec![(root, IDENTITY, vec![root], false)];
    while let Some((ri, world, above, under_hidden)) = stack.pop() {
        for p in &model.geometry[ri].placed {
            let Some(&child) = run_of.get(&p.defref) else {
                continue;
            };
            if above.contains(&child) {
                continue;
            }
            let hidden = under_hidden || p.hidden;
            if hidden && !count_hidden {
                continue;
            }
            visited += 1;
            if visited > limit {
                return None;
            }
            let at = mat_mul(&world, &mat_of(&p.transform));
            if let Some(di) = model.geometry[child]
                .def_index
                .filter(|di| guided.contains(di))
            {
                *out.total.entry(di).or_default() += 1;
                if !hidden {
                    let rows: [f64; 12] = at[..12].try_into().expect("12 entries");
                    out.shown
                        .entry(di)
                        .or_default()
                        .push(kernel::Transform::from_affine(&rows));
                }
            }
            let mut down = above.clone();
            down.push(child);
            stack.push((child, at, down, hidden));
        }
    }
    Some(out)
}

/// Removes the instances `gone` names from the model, renumbering the
/// features keyed by instance index.
fn drop_instances(m: &mut skpwright::Model, gone: impl Fn(&skpwright::Instance) -> bool) {
    let mut remap = Vec::with_capacity(m.instances.len());
    let mut next = 0usize;
    for i in &m.instances {
        if gone(i) {
            remap.push(None);
        } else {
            remap.push(Some(next));
            next += 1;
        }
    }
    let mut k = 0;
    m.instances.retain(|_| {
        let keep = remap[k].is_some();
        k += 1;
        keep
    });
    m.features.instance_hatch = m
        .features
        .instance_hatch
        .iter()
        .filter_map(|&(i, h)| Some((remap.get(i).copied().flatten()?, h)))
        .collect();
}

#[cfg(test)]
mod walk_tests {
    use super::*;

    /// `n` group definitions that each place all the others (a model the
    /// writer will not write, so built in memory), placed once at the root.
    fn all_place_each_other(n: usize) -> Model {
        let bytes = std::fs::read(
            std::path::PathBuf::from(
                std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
            )
            .join("../skp-import/tests/fixtures/box-component-two-instances.skp"),
        )
        .unwrap();
        let mut m = Model::parse(&bytes).unwrap();
        let t = [1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0., 1.];
        let ids: Vec<u32> = (1000..1000 + n as u32).collect();
        for &id in &ids {
            let mut run = m.geometry[0].clone();
            run.mesh = Default::default();
            run.def_index = Some(id as usize);
            run.placed = ids
                .iter()
                .filter(|&&o| o != id)
                .enumerate()
                .map(|(k, &o)| skpwright::PlacedInstance {
                    pid: 6_000_000 + id * 100 + k as u32,
                    defref: o,
                    transform: t,
                    is_group: true,
                    ..skpwright::PlacedInstance::default()
                })
                .collect();
            m.geometry.push(run);
        }
        let root = m
            .geometry
            .iter()
            .position(|r| r.def_index.is_none())
            .unwrap();
        m.geometry[root].placed = vec![skpwright::PlacedInstance {
            pid: 5_000_000,
            defref: ids[0],
            transform: t,
            is_group: true,
            ..skpwright::PlacedInstance::default()
        }];
        m
    }

    /// Every simple path through twelve mutually placing groups is far
    /// more than the importer composes: the file is saved as a new one.
    #[test]
    fn a_walk_over_every_path_of_a_dense_cycle_is_over_budget() {
        assert!(!walk_within_budget(&all_place_each_other(12)));
        assert!(walk_within_budget(&all_place_each_other(4)));
    }
}
