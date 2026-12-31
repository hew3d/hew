//! `skpwright::Model` -> `kernel::ImportScene`.
//!
//! Mapping:
//! - a node's [`skpwright::Node::is_group`] tells apart SketchUp's two
//!   placement classes, which Hew maps very differently:
//!   - `Some(false)` (a `CComponentInstance`) OR `None` (the legacy
//!     byte-scan path, which cannot tell them apart — treated as a
//!     component for backward compatibility): each **definition geometry
//!     run** becomes one [`DefRecipe`], and the placement becomes an
//!     [`ImportNode::Instance`] carrying the placement's own paint as its
//!     material (SketchUp's default-material faces render with the placing
//!     instance's paint, as Hew's members resolve to their instance's
//!     material), so differently painted copies stay copies of one
//!     definition. The exception is a definition placed with textured paints
//!     of different tile sizes: it is split, one definition per paint, with
//!     the texture frame baked in. With one tile size it stays shared, and
//!     SketchUp's default frame is written on the faces that have no paint
//!     or texture frame of their own
//!     — a definition's in-definition child placements are NESTED member
//!     instances of its `DefRecipe` (poses rebased to the definition's
//!     local frame), so a SketchUp assembly's sharing survives: N
//!     placements stay N instances of one definition;
//!   - `Some(true)` (a `CGroup`): SketchUp groups are independent
//!     containers, not shared definitions — Hew has no equivalent of "one
//!     group definition, many placements" (that IS what a component is).
//!     Each placement converts (and re-heals) independently: the node's own
//!     run meshes bake the node's pose into their positions (world pose at
//!     the world level; rebased into the enclosing definition's local frame
//!     when nested inside one, since a Hew `ImportNode::Mesh` carries no
//!     pose of its own) and children convert recursively (components become
//!     Instances, nested groups become Groups the same way), producing an
//!     [`ImportNode::Group`]. A group with exactly one resulting mesh and no
//!     children collapses to a bare [`ImportNode::Mesh`] instead — SketchUp
//!     needs wrapper groups to isolate geometry; Hew's solids-first model
//!     doesn't — unless the group itself is hidden (a bare mesh has nowhere
//!     to carry that).
//! - locks: SketchUp locks a placement, Hew a shape. A group placement's
//!   lock lands on its Group (or the Object it collapses to); a component
//!   placement's lands on the definition recipe it places, so a definition
//!   is locked when any copy of it was, and the open report says so
//!   ([`crate::LOCKED_COPIES_NOTE`]) when that locks copies the file left
//!   unlocked;
//! - pure containers without geometry runs become [`ImportNode::Group`]s
//!   with **absolute world poses** exactly like `dae-import`;
//! - a definition of drawing alone (a wire-frame component, a light rig of
//!   edges) opens as a definition of its sketches, placed as the file
//!   places it; a loop its edges close is a loop with no face, as in
//!   SketchUp (the kernel's sketch rule 6);
//! - the **root run** (loose model geometry) becomes a world
//!   [`ImportNode::Mesh`];
//! - layers map to tags — the FULL layer list (empty and hidden layers
//!   included) is declared as [`ImportTag`]s so the document keeps it, with
//!   hidden layers becoming hidden-by-default tags;
//! - hidden-layer CONTENT imports (tagged with its hidden tag, hidden by
//!   default in the UI, never dropped — a layer is visibility state, not
//!   existence); hidden *instances* (per-entity hide) import too, as hidden
//!   nodes, and faces always import — hidden faces are display state, and
//!   dropping them would open solids;
//! - guides map to [`ImportGuide`]s: a guide among the model's own
//!   entities as it is, a guide inside a definition once per placement of
//!   that definition, carried through the placement's world pose (that is
//!   where SketchUp draws it), tagged with its own layer and then each
//!   container's above it, so it shows and hides with the layers the way
//!   SketchUp shows it scene by scene; one hidden with Edit > Hide, or
//!   inside a placement hidden that way, stays out, as a Hew guide has no
//!   hidden state to carry it in;
//! - dimensions and labels become annotations: the model's own as they
//!   are, one inside a group or component placed once through that
//!   placement's world pose, tagged with its own layer and then each
//!   container's above it (SketchUp shows it only while the group shows);
//!   one under a hidden container, or in a definition placed more than
//!   once, stays out (the file keeps it).
//!
//! Both containers Skpwright reads (the 2026 ZIP container every current
//! SketchUp saves, and the 2017 `CArchive` stream) come out as the same
//! `Model`, so nothing here is container-specific. Everything Skpwright hands
//! us is already metres; poses come from the composed row-major world
//! matrices, whose first 12 entries are exactly `Transform::from_affine`'s
//! layout.
//!
//! Importer keys: scene hidden sets and active section cuts name entities
//! by SketchUp **persistent id**, the one identity both containers carry.
//! The composed [`skpwright::Node`] tree does not carry pids itself, but it is
//! built in the exact order of the reader's instance lists — top-level
//! nodes from `Model::instances` outside every geometry run, children from
//! the placing run's `GeometryRun::placed` — so the converter walks those
//! lists in step with the tree to recover each node's pid. A pid of 0 (the
//! 2017 legacy byte-scan path, which cannot resolve them) yields no key.
//!
//! A placement is addressed by where it sits (its list and its position in
//! that list); its pid is data it carries. A pid carried by one placement is
//! that placement's key. SketchUp's copies of a group with its parent leave
//! placements that carry one pid: each of those gets a key of its own past
//! [`DUP_KEYS`], numbered in list and position order so that two opens of
//! one file agree. The names, Hew dictionaries, explicit paints and
//! attribute targets of placements are by that key, and the provenance
//! records each key's list and position beside the pid.

use kernel::trig;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use kernel::{
    AttrDict, CameraProjection, CameraState, CurveAnalytic, CurveGeom, DefRecipe, ImportAttrTarget,
    ImportGuide, ImportNode, ImportScene, ImportSceneExtra, ImportSceneRecipe, ImportSketch,
    ImportTag, MeshExtra, MeshRecipe, Plane, Point3, SectionPlaneState, SketchCurveKind,
    SurfaceRef, Transform, UvFrame, Vec3,
};
use mesh_heal::uv::{UV_AFFINE_RESIDUAL_TOL, fit_uv_frame_approx};
use mesh_heal::{HealOptions, VertexMap, heal_mesh_as_written_mapped, heal_mesh_noted};
use skpwright::{Owner, Value};

use crate::extras::{self, Dicts, HewModel, Mapped};
use crate::material::MatTable;
use crate::placements::Shape;
use crate::{AnnotationOrigin, Origin, Provenance, SkpError};

/// Importer keys past every persistent id: the keys of meshes no placement
/// names (a definition's own geometry, the model's loose geometry, a
/// group's own geometry beside its children).
const SYNTHETIC_KEYS: u64 = 1 << 40;

/// Importer keys of the placements whose persistent id another placement
/// also carries (SketchUp's copies of a group with its parent leave
/// that): one per such placement, past [`SYNTHETIC_KEYS`] so no counted key
/// reaches them.
const DUP_KEYS: u64 = 1 << 41;

/// Where a file's placement sits: its list (a geometry run) and its
/// position in that list.
type Site = (usize, usize);

/// A placement as the converter walks it: the persistent id it carries
/// (0 = unknown) and where it sits. The site is its address; the id is data
/// it carries, which another placement may carry too.
#[derive(Clone, Copy, Debug)]
struct Pl {
    pid: u32,
    at: Option<Site>,
}

/// How the file's placements are addressed: the placements whose pid is
/// carried by others get a key of their own, derived from list and position.
#[derive(Default)]
struct Sites {
    /// Site -> node key, for a placement whose pid another placement also
    /// carries.
    dup_key: BTreeMap<Site, u64>,
    /// A pid carried by several placements -> their keys.
    keys_of_pid: BTreeMap<u32, Vec<u64>>,
    /// Each top-level placement's site, when the root list holds it as the
    /// placements outside every run do.
    top: Vec<Option<Site>>,
    /// Each of `model.instances`' site, when known.
    instance: Vec<Option<Site>>,
}

impl Sites {
    fn of(model: &skpwright::Model) -> Sites {
        let mut carriers: BTreeMap<u32, Vec<Site>> = BTreeMap::new();
        for (ri, r) in model.geometry.iter().enumerate() {
            for (pi, p) in r.placed.iter().enumerate() {
                if p.pid != 0 {
                    carriers.entry(p.pid).or_default().push((ri, pi));
                }
            }
        }
        let mut sites = Sites::default();
        let mut dups: Vec<(Site, u32)> = carriers
            .iter()
            .filter(|(_, c)| c.len() > 1)
            .flat_map(|(&pid, c)| c.iter().map(move |&s| (s, pid)))
            .collect();
        dups.sort_unstable();
        for (n, (site, pid)) in dups.into_iter().enumerate() {
            let key = DUP_KEYS + n as u64;
            sites.dup_key.insert(site, key);
            sites.keys_of_pid.entry(pid).or_default().push(key);
        }
        // Which run each instance lies in, and its place among that run's
        // instances: the instance list and the runs' `placed` lists are in
        // step, which the pids confirm.
        let mut spans: Vec<(usize, usize, usize)> = model
            .geometry
            .iter()
            .enumerate()
            .map(|(ri, r)| (r.start, r.end, ri))
            .collect();
        spans.sort_unstable();
        let root = model.geometry.iter().position(|r| r.def_index.is_none());
        let mut next: BTreeMap<usize, usize> = BTreeMap::new();
        let mut next_top = 0;
        for i in &model.instances {
            let at = spans.partition_point(|&(start, _, _)| start <= i.offset);
            let run = at
                .checked_sub(1)
                .map(|k| spans[k])
                .filter(|&(_, end, _)| i.offset < end)
                .map(|(_, _, ri)| ri);
            let (list, ord) = match run {
                Some(ri) => {
                    let n = next.entry(ri).or_insert(0);
                    *n += 1;
                    (Some(ri), *n - 1)
                }
                None => {
                    next_top += 1;
                    (root, next_top - 1)
                }
            };
            let site = list
                .filter(|&ri| {
                    model.geometry[ri]
                        .placed
                        .get(ord)
                        .is_some_and(|p| p.pid == i.pid)
                })
                .map(|ri| (ri, ord));
            sites.instance.push(site);
            if run.is_none() {
                sites.top.push(site);
            }
        }
        sites
    }

    /// The node key of the placement `pid` at `at`: the pid, unless another
    /// placement carries it too.
    fn key(&self, pid: u32, at: Option<Site>) -> Option<u64> {
        if pid == 0 {
            return None;
        }
        Some(
            at.and_then(|s| self.dup_key.get(&s))
                .copied()
                .unwrap_or_else(|| u64::from(pid)),
        )
    }
}

/// The line styles a save back can write: the twelve stock styles, in
/// SketchUp's order. A style at this index or later is a custom one. This is
/// skpwright's `LINE_STYLE_COUNT` in `build26x.rs`, which the crate does not
/// export; the writer refuses a custom style, so only the stock ones count as
/// kept. (`skp-export` names the same limit in `merge.rs`.)
const WRITABLE_LINE_STYLES: usize = 12;

/// One informational line naming the features the file holds that Hew
/// keeps through a save back but cannot show or edit, one count per kind
/// present; `None` when the file has none.
pub(crate) fn kept_unshown_note(f: &skpwright::Features) -> Option<String> {
    // (A material's or an instance's hatch names a pattern in
    // `hatch_patterns`, so those are counted with the patterns.)
    // A layer line style counts only when the save back keeps it: a custom
    // one (style index at or above `WRITABLE_LINE_STYLES`) is not kept.
    let kept_line_styles = f
        .layer_line_styles
        .iter()
        .filter(|&&(_, style)| style < WRITABLE_LINE_STYLES)
        .count();
    let kinds: [(usize, &str, &str); 10] = [
        (f.hatch_patterns.len(), "hatch pattern", "hatch patterns"),
        (f.environments.len(), "environment", "environments"),
        (f.snaps.len(), "snap", "snaps"),
        (f.procedures.len(), "procedure", "procedures"),
        (kept_line_styles, "layer line style", "layer line styles"),
        (
            usize::from(f.current_style.is_some()),
            "current style record",
            "current style records",
        ),
        (
            f.layer_page_behavior.len(),
            "layer page behavior",
            "layer page behaviors",
        ),
        (
            usize::from(f.render_hatch.is_some()),
            "hatch rendering setting",
            "hatch rendering settings",
        ),
        (
            f.scene_environment.len(),
            "scene environment setting",
            "scene environment settings",
        ),
        (f.procedure_kinds.len(), "procedure kind", "procedure kinds"),
    ];
    let items: Vec<String> = kinds
        .iter()
        .filter(|(n, _, _)| *n > 0)
        .map(|&(n, one, many)| format!("{n} {}", if n == 1 { one } else { many }))
        .collect();
    (!items.is_empty()).then(|| format!("Kept but not shown or editable: {}", items.join(", ")))
}

/// What the `hew` dictionary says about one placement.
#[derive(Default, Clone)]
struct PlacementHew {
    unnamed: bool,
    tags: Option<Vec<Vec<String>>>,
}

pub(crate) struct Output {
    pub scene: ImportScene,
    pub textures_missing: Vec<String>,
    pub warnings: Vec<String>,
    pub provenance: Provenance,
}

#[cfg(test)]
pub(crate) fn convert(model: Rc<skpwright::Model>) -> Output {
    let mut job = ConvertJob::begin(model).expect("a model within the placement limit");
    job.step(usize::MAX);
    job.finish()
}

/// A conversion under way: the runs of loose geometry and the top-level
/// placements still to read, a few at a time ([`ConvertJob::step`]) so an
/// open can say how far it has come; [`ConvertJob::finish`] reads the
/// rest (images, guides, tags, scenes, annotations) and hands the recipe
/// over.
pub(crate) struct ConvertJob {
    cv: Converter,
    def_indexes: BTreeSet<usize>,
    roots: Vec<ImportNode>,
    tree: Rc<Vec<skpwright::Node>>,
    /// Each top-level placement's own name, persistent id and lock.
    top_level: Vec<(Option<String>, Pl, bool)>,
    /// Runs of loose world geometry, in file order.
    loose: Vec<usize>,
    next_loose: usize,
    next_top: usize,
}

impl ConvertJob {
    pub(crate) fn begin(model: Rc<skpwright::Model>) -> Result<ConvertJob, SkpError> {
        // Before anything composes the tree (see `placements`).
        let shape = Shape::of(&model);
        if shape.too_large {
            return Err(SkpError::TooManyPlacements);
        }
        let mut warnings = Vec::new();
        if let Some(name) = &shape.places_itself {
            let n = shape.left_out;
            warnings.push(format!(
                "'{name}' places itself, directly or through other components, which \
                 only a damaged file does; {n} cop{} left out",
                if n == 1 { "y was" } else { "ies were" }
            ));
        }

        if shape.budget_exceeded {
            warnings.push(
                "some definitions place each other, which only a damaged file does; \
                 past a work budget the repeats were left out as the walk met them, \
                 so some placements that sit under a different path may be missing"
                    .to_string(),
            );
        }

        let mats = MatTable::build(&model);

        // Declared archive-map indexes that belong to component/group definitions;
        // geometry runs carrying one of these are definition runs, everything else
        // is loose world geometry.
        let def_indexes: BTreeSet<usize> = model
            .definition_links
            .iter()
            .map(|&(dr, _)| dr as usize)
            .collect();

        // Every persistent id some scene hides: such a group must stay a Group
        // node (a bare Mesh carries no key for the scene's hidden set to name).
        let scene_hidden: BTreeSet<u32> = model
            .scenes
            .iter()
            .flat_map(|s| s.hidden_entities.iter().copied())
            .collect();

        let dicts = Dicts::of(&model);
        let hew = HewModel::of(&dicts);
        // Every placement's own name and Hew dictionary, by persistent id.
        let sites = Sites::of(&model);
        let names: BTreeMap<u64, String> = model
            .instances
            .iter()
            .zip(&sites.instance)
            .filter_map(|(i, &at)| {
                Some((
                    sites.key(i.pid, at)?,
                    i.name.clone().filter(|n| !n.is_empty())?,
                ))
            })
            .collect();
        let mut folders = Box::<Folders>::default();
        folders.walk(&model, &model.features.layer_folders, &[]);
        let mut placement_hew: BTreeMap<u64, PlacementHew> = BTreeMap::new();
        if hew.written_by_hew {
            for (ri, run) in model.geometry.iter().enumerate() {
                for (pi, p) in run.placed.iter().enumerate() {
                    let Some(d) = dicts.hew(Owner::Instance(ri, pi)) else {
                        continue;
                    };
                    let tags = match extras::entry(d, "tags") {
                        Some(Value::Array(paths)) => {
                            Some(paths.iter().filter_map(extras::path_of).collect())
                        }
                        _ => None,
                    };
                    let Some(key) = sites.key(p.pid, Some((ri, pi))) else {
                        continue;
                    };
                    placement_hew.insert(
                        key,
                        PlacementHew {
                            unnamed: extras::entry(d, "unnamed") == Some(&Value::Bool(true)),
                            tags,
                        },
                    );
                }
            }
        }

        let mut cv = Converter {
            model: model.clone(),
            mats,
            scene_hidden,
            def_variants: BTreeMap::new(),
            def_references: BTreeMap::new(),
            tree: Rc::new(Vec::new()),
            tree_links: Vec::new(),
            placed_slot: 0,
            explicit_paint: model
                .geometry
                .iter()
                .enumerate()
                .flat_map(|(ri, r)| {
                    r.placed
                        .iter()
                        .enumerate()
                        .map(move |(pi, p)| ((ri, pi), p))
                })
                .filter_map(|(at, p)| Some((sites.key(p.pid, Some(at))?, p.material)))
                .collect(),
            frame_slot: 0,
            run_paint: BTreeMap::new(),
            inherited: Inherited::default(),
            image_defs: BTreeMap::new(),
            def_sketch_frames: Vec::new(),
            hidden_lines_left: BTreeSet::new(),
            unplaceable_lines: 0,
            far_lines: BTreeSet::new(),
            unplaceable_placements: BTreeSet::new(),
            face_losses: BTreeMap::new(),
            image_warned: BTreeSet::new(),
            vanished_warned: BTreeSet::new(),
            piece_vanished: false,
            defs: Vec::new(),
            warnings,
            dicts,
            hew: Box::new(hew),
            folders,
            names,
            placement_hew,
            sites,
            next_key: SYNTHETIC_KEYS,
            sketches: Vec::new(),
            run_variants: BTreeMap::new(),
            copy_locks: BTreeMap::new(),
            def_frames: Vec::new(),
            drawing_group_pids: BTreeSet::new(),
            drawing_group_aliases: BTreeMap::new(),
            component_depth: 0,
            depth_warned: false,
            provenance: Provenance::default(),
            root_drawing_left: false,
            faces_lost: false,
            claims: None,
        };

        // ── The composed instance tree ─────────────────────────────────────────
        // `scene()` maps the top-level instances in filter order; zip against the
        // same filter to recover each root placement's own name (nested placements
        // have no names — they fall back to their def's name), its persistent
        // id (the importer key; see the module docs) and its lock (the composed
        // tree does not carry it).
        let top_level: Vec<(Option<String>, Pl, bool)> = model
            .instances
            .iter()
            .filter(|i| {
                !model
                    .geometry
                    .iter()
                    .any(|r| r.start <= i.offset && i.offset < r.end)
            })
            .zip(&cv.sites.top)
            .map(|(i, &at)| {
                (
                    i.name.clone().filter(|n| !n.is_empty()),
                    Pl { pid: i.pid, at },
                    i.locked.unwrap_or(false),
                )
            })
            .collect();
        let tree = Rc::new(shape.scene(&model));
        debug_assert_eq!(tree.len(), top_level.len());
        cv.inherited = cv.scan_inherited(&tree);
        cv.run_paint = cv.scan_run_paint(&tree);
        cv.tree = Rc::clone(&tree);
        cv.scan_def_references();
        let loose: Vec<usize> = (0..model.geometry.len())
        .filter(|&ri| !matches!(model.geometry[ri].def_index, Some(di) if def_indexes.contains(&di)))
        .collect();
        Ok(ConvertJob {
            cv,
            def_indexes,
            roots: Vec::new(),
            tree,
            top_level,
            loose,
            next_loose: 0,
            next_top: 0,
        })
    }

    /// Items read so far, out of all of them: the runs of loose geometry
    /// and the top-level placements.
    pub(crate) fn progress(&self) -> (usize, usize) {
        (
            self.next_loose + self.next_top,
            self.loose.len() + self.top_level.len(),
        )
    }

    /// Definition recipes built so far.
    pub(crate) fn shapes(&self) -> usize {
        self.cv.defs.len()
    }

    /// Read up to `items` more; true once everything is read.
    pub(crate) fn step(&mut self, items: usize) -> bool {
        let mut done = 0usize;
        let model = self.cv.model.clone();
        while done < items && self.next_loose < self.loose.len() {
            let ri = self.loose[self.next_loose];
            self.next_loose += 1;
            let run = &model.geometry[ri];
            // A file Hew wrote says when its loose geometry is drawn sketches.
            if self.cv.hew.loose_sketches {
                let planes = self.cv.sketch_planes(Owner::Model);
                let (sketches, whole) =
                    self.cv
                        .run_sketches(ri, &planes, None, &Transform::IDENTITY);
                if run.def_index.is_none() {
                    self.cv.root_drawing_left |= !whole;
                    let from = self.cv.sketches.len();
                    self.cv
                        .provenance
                        .drawing_sketches
                        .get_or_insert_with(Vec::new)
                        .extend(from..from + sketches.len());
                }
                self.cv.sketches.extend(sketches);
                done += 1;
                continue;
            }
            let key = self.cv.synthetic_key();
            self.cv.provenance.nodes.push((key, Origin::Loose));
            // Loose edges that bound no face are drafting lines; a save back
            // keeps them as the file's while they are unchanged.
            let lines =
                self.cv
                    .free_edge_sketches(ri, &Transform::IDENTITY, None, &BTreeSet::new());
            let from = self.cv.sketches.len();
            self.cv.sketches.extend(lines);
            self.cv
                .provenance
                .loose_sketches
                .extend(from..self.cv.sketches.len());
            // Loose geometry has no placement to carry a layer or a hidden
            // flag, so its faces carry them: each connected piece on one layer
            // is a mesh with that layer's tag, and a piece whose every face is
            // hidden a hidden mesh (a run of one visible kind is read whole).
            match loose_pieces(&run.mesh) {
                Some(parts) => {
                    let before = self.roots.len();
                    for ((slot, hidden), faces) in parts {
                        let tags = slot.map(|s| self.cv.layer_tags(s)).unwrap_or_default();
                        for recipe in self.cv.mesh_recipes_of(
                            ri,
                            crate::LOOSE_NAME.to_string(),
                            0,
                            &Transform::IDENTITY,
                            Some(key),
                            Some(LoosePart {
                                faces: &faces,
                                tags,
                                hidden,
                            }),
                        ) {
                            self.roots.push(ImportNode::Mesh(recipe));
                        }
                    }
                    if std::mem::take(&mut self.cv.piece_vanished) {
                        let built = self.roots.len() > before;
                        self.cv.note_vanished(ri, "Model", built);
                    }
                }
                None => {
                    for recipe in self.cv.mesh_recipes(
                        ri,
                        crate::LOOSE_NAME.to_string(),
                        0,
                        &Transform::IDENTITY,
                        Some(key),
                    ) {
                        self.roots.push(ImportNode::Mesh(recipe));
                    }
                }
            }
            done += 1;
        }
        while done < items && self.next_top < self.top_level.len() {
            let i = self.next_top;
            self.next_top += 1;
            let (own_name, pl, locked) = self.top_level[i].clone();
            if let Some(n) = self.cv.convert_node(&self.tree[i], own_name, pl, locked) {
                self.roots.push(n);
            }
            done += 1;
        }
        let (read, all) = self.progress();
        read >= all
    }

    /// Read the rest and hand the recipe over.
    pub(crate) fn finish(mut self) -> Output {
        self.step(usize::MAX);
        let ConvertJob {
            mut cv,
            def_indexes,
            mut roots,
            tree,
            ..
        } = self;
        let model = cv.model.clone();
        let model: &skpwright::Model = &model;

        // ── Placed images ──────────────────────────────────────────────────────
        // An image among the model's own entities is a placement of its image
        // definition, whose one face is painted with the picture: it comes in
        // as an Instance of that definition, keyed by its persistent id (a
        // scene hiding it names it). Images inside groups and components come
        // in with them (`image_children`).
        for (ri, geom) in model.geometry.iter().enumerate() {
            let is_def = matches!(geom.def_index, Some(di) if def_indexes.contains(&di));
            if !is_def {
                roots.extend(cv.image_children(ri, None));
            }
        }

        // ── Guides ─────────────────────────────────────────────────────────────
        let guides = world_guides(model, &tree, &|slot| cv.layer_tags(slot));

        if cv.unplaceable_lines > 0 {
            cv.warnings.push(format!(
                "{} line{} with coordinates that are not numbers {} left out",
                cv.unplaceable_lines,
                if cv.unplaceable_lines == 1 { "" } else { "s" },
                if cv.unplaceable_lines == 1 {
                    "was"
                } else {
                    "were"
                }
            ));
        }
        let far = cv.far_lines.len();
        if far > 0 {
            cv.warnings.push(format!(
                "{far} line{} more than 10,000 km from the origin {} left out",
                if far == 1 { "" } else { "s" },
                if far == 1 { "was" } else { "were" },
            ));
        }
        let placements = cv.unplaceable_placements.len();
        if placements > 0 {
            cv.warnings.push(format!(
                "{placements} placement{} with a position that is not a number {} left out",
                if placements == 1 { "" } else { "s" },
                if placements == 1 { "was" } else { "were" },
            ));
        }
        for loss in cv.face_losses.values() {
            loss.report(&mut cv.warnings);
        }
        let hidden_lines = cv.hidden_lines_left.len();
        if hidden_lines > 0 {
            cv.warnings.push(format!(
            "{} hidden line{} {} left out (SketchUp shows them only with hidden geometry on); a save back over the file keeps {}",
            hidden_lines,
            if hidden_lines == 1 { "" } else { "s" },
            if hidden_lines == 1 { "was" } else { "were" },
            if hidden_lines == 1 { "it" } else { "them" },
        ));
        }

        // ── Parse anomalies -> user-visible warnings ───────────────────────────
        // Clean files parse with zero desync diagnostics on either container (an
        // Skpwright regression guarantee); anything else means content may be
        // missing and is said out loud, never papered over (rule 4 spirit; fixes
        // go upstream). Converter-emitted warnings (non-manifold splits) come
        // first — they are per-object and actionable. Reader notes AGGREGATE
        // past a handful: a badly damaged file can desync tens of thousands of
        // times, and 32k warning strings help nobody (a damaged production model
        // produced 32k).
        const DESYNC_DETAIL_CAP: usize = 8;
        let mut warnings = std::mem::take(&mut cv.warnings);
        let desyncs: Vec<&skpwright::Diagnostic> =
            model.diagnostics.iter().filter(|d| d.is_desync()).collect();
        warnings.extend(desyncs.iter().take(DESYNC_DETAIL_CAP).map(|d| match d {
            // A 2026 record the reader skipped: damaged, or a tag it does not
            // know (what a newer release's addition looks like).
            skpwright::Diagnostic::Skipped { class, at, bytes } => format!(
                "reader skipped a record it could not decode ({class}, {bytes} \
             bytes at 0x{at:x}); content from it may be missing"
            ),
            other => format!("parser recovered from a malformed section: {other:?}"),
        }));
        if desyncs.len() > DESYNC_DETAIL_CAP {
            warnings.push(format!(
                "parser recovered from {} more malformed sections (content from \
             them may be missing)",
                desyncs.len() - DESYNC_DETAIL_CAP
            ));
        }

        // ── The declared tag list: every named non-default layer ──────────────
        // Hidden layers become hidden-by-default tags; empty layers survive too
        // (the document keeps the full source layer list).
        let mut tags: Vec<ImportTag> = cv.folder_tags();
        tags.extend(
            model
                .layers
                .iter()
                .enumerate()
                // The list-first layer is the default (Layer0) — it maps to
                // "untagged", exactly as `layer_tags` treats slot 0.
                .filter(|(i, l)| *i > 0 && !l.name.is_empty())
                .map(|(_, l)| ImportTag {
                    path: cv.tag_path(&l.name),
                    hidden: !l.visible,
                }),
        );
        // A folder and a layer can name one tag path (a root layer of a
        // folder's name, or a layer of that name beside a folder in a
        // folder): the tag is hidden when either is.
        let mut merged: Vec<ImportTag> = Vec::with_capacity(tags.len());
        for t in tags {
            match merged.iter_mut().find(|m| m.path == t.path) {
                Some(m) => m.hidden |= t.hidden,
                None => merged.push(t),
            }
        }
        let tags = merged;
        for l in model.layers.iter().skip(1).filter(|l| !l.name.is_empty()) {
            cv.provenance
                .tags
                .push((cv.tag_path(&l.name), l.name.clone()));
        }

        // ── Saved view + scenes ────────────────────────────────────────────────
        // The document camera and every page: name, camera, and the hidden
        // entity / hidden layer sets as node keys (persistent ids) and tag
        // paths. Ids that name faces or edges carry no node and drop out in
        // `ingest`; the default layer (list-first) has no tag to hide.
        let camera = model.camera.as_ref().filter(|c| camera_is_finite(c));
        if model.camera.is_some() && camera.is_none() {
            warnings.push(
                "the saved view holds values that are not numbers, so the default view \
                 is used"
                    .to_string(),
            );
        }
        let camera = camera.map(|c| camera_state(c, &cv.hew));
        for s in &model.scenes {
            if s.camera.as_ref().is_some_and(|c| !camera_is_finite(c)) {
                warnings.push(format!(
                    "the camera of scene '{}' holds values that are not numbers and was \
                     left out",
                    s.name
                ));
            }
        }
        let tag_paths: BTreeSet<&Vec<String>> = tags.iter().map(|t| &t.path).collect();
        // Section planes live in their owning entity list's local frame; a
        // scene's active-section id resolves through the run holding it and
        // that run's FIRST placement's world pose (the model root for loose
        // planes). A plane inside a multiply placed definition is ambiguous in
        // SketchUp too; the first placement is the documented choice.
        let section_world = section_planes_world(model, &first_placements(&tree));
        let bad_planes = model
            .geometry
            .iter()
            .flat_map(|r| &r.sections)
            .filter(|sp| !sp.plane.iter().all(|v| v.is_finite()))
            .count();
        if bad_planes > 0 {
            warnings.push(format!(
                "{bad_planes} section plane{} with a value that is not a number {} left out",
                if bad_planes == 1 { "" } else { "s" },
                if bad_planes == 1 { "was" } else { "were" },
            ));
        }
        let saves_hidden_geometry = |s: &skpwright::Scene| -> bool {
            s.saved.has(
                skpwright::SceneProperties::HIDDEN_GEOMETRY
                    | skpwright::SceneProperties::HIDDEN_GEOMETRY_2
                    | skpwright::SceneProperties::HIDDEN_OBJECTS,
            )
        };
        let saves_visible_layers = |s: &skpwright::Scene| -> bool {
            s.saved.has(skpwright::SceneProperties::VISIBLE_LAYERS)
        };
        let page_of = |si: usize| {
            model
                .features
                .scene_pages
                .iter()
                .find(|(i, _)| *i == si)
                .map(|(_, e)| e)
        };
        let scenes: Vec<ImportSceneRecipe> = model
            .scenes
            .iter()
            .enumerate()
            .map(|(si, s)| ImportSceneRecipe {
                name: s.name.clone(),
                transition_s: page_of(si).and_then(|e| e.transition_s),
                delay_s: page_of(si).and_then(|e| e.delay_s),
                description: s.description.clone(),
                camera: s
                    .camera
                    .as_ref()
                    .filter(|c| camera_is_finite(c))
                    .map(|c| camera_state(c, &cv.hew)),
                // A hidden set is captured only when the page saved it; a
                // page that did not leaves visibility alone (`None`).
                hidden_keys: saves_hidden_geometry(s).then(|| {
                    s.hidden_entities
                        .iter()
                        .flat_map(|&k| {
                            // A pid several placements carry names each of
                            // them (their keys are not the pid).
                            let keys: Vec<u64> = match cv.sites.keys_of_pid.get(&k) {
                                Some(many) => many.clone(),
                                None => vec![k as u64],
                            };
                            keys.into_iter().flat_map(|k| {
                                std::iter::once(k).chain(
                                    cv.drawing_group_aliases
                                        .get(&k)
                                        .into_iter()
                                        .flatten()
                                        .copied(),
                                )
                            })
                        })
                        .collect()
                }),
                hidden_tags: saves_visible_layers(s).then(|| {
                    s.hidden_layers
                        .iter()
                        .filter(|&&i| i != 0)
                        .filter_map(|&i| model.layers.get(i))
                        .map(|l| cv.tag_path(&l.name))
                        .chain(
                            // The folders the page hides hide their
                            // whole subtree.
                            page_of(si)
                                .into_iter()
                                .flat_map(|e| e.hidden_layer_folders.iter())
                                .filter_map(|&f| cv.folders.preorder.get(f))
                                // A folder that is no tag of its own (its
                                // layers' paths imply it) hides each tag
                                // under it.
                                .flat_map(|p| {
                                    if tag_paths.contains(p) {
                                        vec![p.clone()]
                                    } else {
                                        tag_paths
                                            .iter()
                                            .filter(|q| q.starts_with(p))
                                            .map(|q| (*q).clone())
                                            .collect()
                                    }
                                }),
                        )
                        .filter(|p| tag_paths.contains(p))
                        .collect()
                }),
                // A scene captures its cut only when it saved the section-planes
                // property; a scene that did not leaves the cut alone (`None`),
                // and one that did with nothing active captures "no cut".
                section: saves_section(s).then(|| scene_cut(s, &section_world)),
                display: cv.hew.scene_display.get(&s.name).copied(),
                // The scene's saved style: its backdrop and axes.
                view_style: s
                    .rendering
                    .as_ref()
                    .filter(|_| s.saved.has(skpwright::SceneProperties::STYLE_AND_FOG))
                    .map(view_style_of),
            })
            .collect();
        cv.provenance.scenes = (0..scenes.len()).map(|i| (i, i)).collect();
        // The scene active at save time is the one whose camera the saved view
        // repeats exactly; its section cut is what SketchUp showed, so the
        // document adopts it (the hidden state already lives in the entities'
        // and layers' own flags) — provided the scene saved the section-planes
        // property at all; a scene that did not leaves the model's own cut in
        // force. With no such scene the model's own state decides: the root
        // entity list's active plane cuts (both containers record which plane
        // that is), and failing that — a file with planes but none active, or
        // the legacy byte-scan path, which resolves no ids — the first plane
        // placed at the root arrives placed but not cutting, ready to switch
        // on. Hew has one section plane, so planes inside definitions (which
        // cut only their own contents) are not adopted.
        let section = adopted_section(model, &section_world);

        // How the model is shown: its display settings' backdrop and axes
        // (`kernel::ViewStyle`). A Hew-written file says whether those came
        // from a view style at all; a document without one keeps Hew's look.
        let view_style = model
            .rendering
            .as_ref()
            .filter(|_| !cv.hew.written_by_hew || cv.hew.view_style)
            .map(view_style_of);

        let attrs = cv.attributes();
        let (mut annotations, mut annotation_tags) = cv.hew_annotations();
        // Only a dimension or text looks a placement up by its path; a file
        // with none never walks every path (a wide file has millions).
        let annotated = !(model.dimensions.is_empty()
            && model.texts.is_empty()
            && model.radial_dimensions.is_empty());
        let places = Placements::of(&cv, if annotated { &tree } else { &[] }, model);
        let (theirs, left) = cv.sketchup_annotations(&places);
        for (a, tags, origin) in theirs {
            cv.provenance.annotations.push((annotations.len(), origin));
            annotations.push(a);
            annotation_tags.push(tags);
        }
        if left > 0 {
            warnings.push(format!(
                "{left} of SketchUp's dimensions and texts are attached in a way Hew cannot \
             place yet and were left out; a save back over the file keeps them"
            ));
        }
        if let Some(note) = kept_unshown_note(&model.features) {
            warnings.push(note);
        }
        // A component some copies of which were locked and some not opens
        // with all of them locked (a lock is the shape's in Hew).
        if cv
            .copy_locks
            .values()
            .any(|&[unlocked, locked]| unlocked && locked)
        {
            warnings.push(crate::LOCKED_COPIES_NOTE.to_string());
        }
        // A file Hew wrote holds the user's own work: nothing it builds is
        // marked imported (`ImportSceneExtra::native`).
        let native = cv.hew.written_by_hew;
        // What the root holds that the document did not take, judged by
        // what the reading above took of it.
        let drawing_taken = !cv.root_drawing_left;
        cv.provenance.root_content = crate::has_root_content(model, drawing_taken);
        // A face lost anywhere makes the file not the document's own: the
        // open says so and a save back builds nothing on it.
        cv.provenance.incomplete = cv.faces_lost;
        cv.provenance.root_content |= cv.faces_lost;
        if !drawing_taken {
            cv.provenance.drawing_sketches = None;
        }
        let Converter {
            mats,
            defs,
            sketches,
            provenance,
            ..
        } = cv;
        let mut out = Output {
            scene: ImportScene {
                materials: mats.materials,
                defs,
                roots,
                guides,
                tags,
                camera,
                scenes,
                section,
                view_style,
                geo: model.features.crs.as_ref().map(geo_of),
                extra: ImportSceneExtra {
                    sketches,
                    attrs,
                    annotations,
                    annotation_tags,
                    native,
                },
            },
            textures_missing: mats.textures_missing,
            warnings,
            provenance,
        };
        out.warnings
            .extend(mesh_heal::holes::hole_repair_notes(&out.scene));
        out
    }
}

/// The layer folders of a file as tag paths: a layer in folders takes the
/// path of their names followed by its own.
#[derive(Default)]
struct Folders {
    /// Layer name -> its tag path, for the layers in a folder.
    layer_paths: BTreeMap<String, Vec<String>>,
    /// Every folder's path in pre-order (each folder before its
    /// subfolders), the order a page's hidden folders index.
    preorder: Vec<Vec<String>>,
    /// Per folder (same order): hidden, and the layer names in it or any
    /// folder below it.
    info: Vec<(bool, Vec<String>)>,
}

impl Folders {
    fn walk(
        &mut self,
        model: &skpwright::Model,
        list: &[skpwright::LayerFolder],
        prefix: &[String],
    ) {
        let segments =
            crate::folder_segments(&list.iter().map(|f| f.name.as_str()).collect::<Vec<_>>());
        for (f, segment) in list.iter().zip(segments) {
            let mut path = prefix.to_vec();
            path.push(segment);
            let at = self.preorder.len();
            self.preorder.push(path.clone());
            self.info.push((f.hidden, Vec::new()));
            for &i in &f.layers {
                let Some(l) = model.layers.get(i).filter(|_| i > 0) else {
                    continue;
                };
                if l.name.is_empty() {
                    continue;
                }
                let mut lp = path.clone();
                lp.push(l.name.clone());
                self.layer_paths.entry(l.name.clone()).or_insert(lp);
                self.info[at].1.push(l.name.clone());
            }
            self.walk(model, &f.folders, &path);
            // The subtree's layers belong to every folder above them.
            let below: Vec<String> = self.info[at + 1..]
                .iter()
                .zip(&self.preorder[at + 1..])
                .filter(|(_, p)| p.starts_with(&path))
                .flat_map(|((_, ls), _)| ls.iter().cloned())
                .collect();
            self.info[at].1.extend(below);
        }
    }
}

/// What one run's faces lost on the way in, by face index: a run read
/// more than once (per copy of a group, per inherited paint) counts each
/// face once.
#[derive(Default)]
struct FaceLoss {
    /// The mesh's name where it was first read.
    name: String,
    /// Faces left out for a corner that is not a number.
    unplaceable: BTreeSet<usize>,
    /// Faces whose texture placement no affine frame holds.
    unfitted: BTreeSet<usize>,
    /// Faces whose texture placement is not affine, held as the
    /// least-squares affine fit of its corner UVs.
    approximated: BTreeSet<usize>,
}

impl FaceLoss {
    fn report(&self, warnings: &mut Vec<String>) {
        let mesh = if self.name.is_empty() {
            "unnamed mesh"
        } else {
            &self.name
        };
        let n = self.unplaceable.len();
        if n > 0 {
            warnings.push(format!(
                "'{mesh}' had {n} face{} with a corner that is not a number; {} left out, \
                 so the shape may be open there",
                if n == 1 { "" } else { "s" },
                if n == 1 { "it was" } else { "they were" },
            ));
        }
        let n = self.approximated.len();
        if n > 0 {
            warnings.push(format!(
                "'{mesh}' had {n} face{} with a distorted texture placement; texture \
                 distortion approximated on {} (Hew holds a placement as a flat frame)",
                if n == 1 { "" } else { "s" },
                if n == 1 { "it" } else { "them" },
            ));
        }
        let n = self.unfitted.len();
        if n > 0 {
            warnings.push(format!(
                "'{mesh}' had {n} face{} with a distorted texture placement Hew cannot \
                 hold; {} the default placement",
                if n == 1 { "" } else { "s" },
                if n == 1 { "it uses" } else { "they use" },
            ));
        }
    }
}

struct Converter {
    model: Rc<skpwright::Model>,
    mats: MatTable,
    /// Persistent ids named by any scene's hidden-entity list.
    scene_hidden: BTreeSet<u32>,
    /// (geometry-run index, baked paint slot) -> def index in `defs` (`None` =
    /// the run has no importable faces). The slot is 0 except for a run whose
    /// placements carry textured paints of different tile sizes
    /// ([`RunPaint::Split`]), which has one definition per paint.
    def_variants: BTreeMap<(usize, u16), Option<usize>>,
    /// Per definition run, how its placements' textured paints compare
    /// (see [`RunPaint`]); a run with no textured paint is absent.
    run_paint: BTreeMap<usize, RunPaint>,
    /// Which runs read Hew's nominal texture positions.
    inherited: Inherited,
    /// The textured paint whose tile size frames the unpainted faces of the
    /// definition being built (0 = none): SketchUp draws a face that
    /// inherits a textured paint in its default frame at that size.
    frame_slot: u16,
    /// The effective paint of the component placement whose definition is
    /// being built (0 at world level): a node below it whose effective
    /// paint is this one inherits it through the instance's material, so
    /// it is not its own paint.
    placed_slot: u16,
    /// Each nested placement's own explicit paint (its drawbase matref, 0
    /// = none), by node key: the composed node carries only the
    /// effective paint, which cannot tell a placement painted the same as
    /// its parent from one that inherits.
    explicit_paint: BTreeMap<u64, u16>,
    /// Per variant with a placement too small or too flat to rebase its
    /// nested placements well, its best-conditioned placement when that
    /// one is clearly better (see [`Converter::scan_def_references`]), as
    /// the node's position in a walk of `tree` (an index into
    /// `tree_links`). The recipe is built through it whichever placement
    /// comes first.
    def_references: BTreeMap<(usize, u16), u32>,
    /// The composed scene tree the job converts, shared with it.
    tree: Rc<Vec<skpwright::Node>>,
    /// Each node of `tree` in the walk `def_references` numbers: its
    /// parent's number (`u32::MAX` at the top) and its index among the
    /// parent's children (or the top level). Empty when no definition has
    /// a reference placement.
    tree_links: Vec<(u32, u32)>,
    /// Image definition (by map index) -> its recipe in `defs`, built on
    /// first use (`None` when it holds no face to show the picture on).
    image_defs: BTreeMap<u32, Option<usize>>,
    /// The sketches of the definitions being built, innermost last: a
    /// group's drawing inside a definition joins the definition once its
    /// index is known (`offer_sketches`).
    def_sketch_frames: Vec<Vec<ImportSketch>>,
    /// Hidden edges bounding no face, left out (SketchUp shows them only
    /// with hidden geometry on, and a drafting line has no hidden state),
    /// by list and edge: each counted once however many times its list
    /// is built.
    hidden_lines_left: BTreeSet<(usize, usize)>,
    /// Edges left out because a coordinate of theirs is not a number (a
    /// run the reader misread), counted for the open report.
    unplaceable_lines: usize,
    /// Edges left out because an end is farther from the origin than
    /// [`FARTHEST_LINE`], by list and edge: each counted once however many
    /// times its list is built.
    far_lines: BTreeSet<(usize, usize)>,
    /// Placements left out for a pose that is not a number, by the run
    /// placed and the placement's persistent id.
    unplaceable_placements: BTreeSet<(Option<usize>, u32)>,
    /// What each run's faces lost, by run index.
    face_losses: BTreeMap<usize, FaceLoss>,
    /// Images already reported as having no picture, by placement id.
    image_warned: BTreeSet<u32>,
    /// Geometry runs already reported as left out because the heal kept
    /// none of their faces (a run is read once per inherited material).
    vanished_warned: BTreeSet<usize>,
    /// The heal kept no face of some piece of the loose run being read;
    /// reported once the run's other pieces are read.
    piece_vanished: bool,
    defs: Vec<DefRecipe>,
    /// User-visible conversion warnings (non-manifold splits — rule 4:
    /// decomposition happens loudly, never silently).
    warnings: Vec<String>,
    dicts: Dicts,
    hew: Box<HewModel>,
    /// The layer folders of a 2026 file, as tag paths.
    folders: Box<Folders>,
    /// Every placement's own name, by node key.
    names: BTreeMap<u64, String>,
    /// What a Hew-written file says about each placement, by node key.
    placement_hew: BTreeMap<u64, PlacementHew>,
    /// How the file's placements are addressed.
    sites: Sites,
    next_key: u64,
    /// Sketches a Hew-written file's loose geometry was drawn as.
    sketches: Vec<ImportSketch>,
    /// Geometry run -> the definition recipes built from it (one per
    /// inherited-material variant).
    run_variants: BTreeMap<usize, Vec<usize>>,
    /// Definition recipe -> whether some placement of it was unlocked
    /// (`[0]`) and whether some was locked (`[1]`) in the file: a recipe
    /// with both opens with every copy locked, which the open report says.
    copy_locks: BTreeMap<usize, [bool; 2]>,
    provenance: Provenance,
    /// Some of the root's loose geometry, in a file whose loose geometry
    /// is drawn sketches, is not in the sketches read from it
    /// ([`Converter::run_sketches`]).
    root_drawing_left: bool,
    /// A face of some drawing run, at any level, that no sketch of the run
    /// can form ([`Converter::run_sketches`]): the file is read in part.
    faces_lost: bool,
    /// The claims of the run last read, under its bake, for the pieces
    /// still to come from it (see [`RunClaims`]).
    claims: Option<RunClaims>,
    /// While a definition's children convert: the inverse of the
    /// definition placement's world pose, innermost last. A group's own
    /// geometry inside one bakes straight into the definition's frame.
    def_frames: Vec<Transform>,
    /// Placement ids of groups already built holding drawing: a placement
    /// inside a definition several placed groups share keeps one id for all
    /// of them, and a sketch finds its group by key.
    drawing_group_pids: BTreeSet<u64>,
    /// A drawing group's placement id -> the synthetic keys later copies of
    /// it were given, so a scene naming the placement hides them too.
    drawing_group_aliases: BTreeMap<u64, Vec<u64>>,
    /// How many components deep the definition being built sits.
    component_depth: usize,
    depth_warned: bool,
}

/// A child placement with what [`Converter::convert_node`] needs of it.
struct Kid<'n> {
    node: &'n skpwright::Node,
    name: Option<String>,
    pl: Pl,
    locked: bool,
}

/// A group or container waiting on its children.
enum Pending<'n> {
    Group {
        run_idx: usize,
        node: &'n skpwright::Node,
        name: String,
        tags: Vec<Vec<String>>,
        hidden: bool,
        locked: bool,
        pl: Pl,
        bake: Transform,
    },
    Container {
        node: &'n skpwright::Node,
        own_name: Option<String>,
        tags: Vec<Vec<String>>,
        hidden: bool,
        locked: bool,
        pl: Pl,
    },
}

/// Where a Hew file's nominal texture positions apply (see
/// [`Converter::scan_inherited`]).
#[derive(Default)]
struct Inherited {
    /// Runs whose faces with no material of its own read as Hew wrote
    /// them: a position in the nominal tile size, or no frame at all.
    runs: BTreeSet<usize>,
    /// Per run in the scene, whether it or a run nested under it holds a
    /// nominal position (which keeps its definition shared).
    subtree: BTreeMap<usize, bool>,
}

/// How the textured paints of one definition run's placements compare.
#[derive(Clone, Copy)]
enum RunPaint {
    /// One tile size throughout: a paint of it and that size. The
    /// definition stays shared; unpainted faces get SketchUp's frame at it.
    One(u16, (f64, f64)),
    /// Several tile sizes: one definition per paint, the paint baked in.
    Split,
}

struct Frame<'n> {
    pending: Pending<'n>,
    kids: std::vec::IntoIter<Kid<'n>>,
    done: Vec<ImportNode>,
}

enum Step<'n> {
    Done(Option<ImportNode>),
    Open(Frame<'n>),
}

impl Converter {
    /// A node's children paired with their persistent ids: the composed
    /// tree lists a node's children in exactly the order of its run's
    /// `placed` list (see the module docs), and a node without a run has
    /// no children.
    fn children_with_pids<'n>(
        &self,
        node: &'n skpwright::Node,
    ) -> impl Iterator<Item = (&'n skpwright::Node, Pl)> + use<'_, 'n> {
        let list = node.run;
        let pids = list
            .map(|ri| self.model.geometry[ri].placed.as_slice())
            .unwrap_or(&[]);
        debug_assert!(node.children.is_empty() || node.children.len() == pids.len());
        node.children
            .iter()
            .zip(pids.iter())
            .enumerate()
            .map(move |(pi, (c, p))| {
                (
                    c,
                    Pl {
                        pid: p.pid,
                        at: list.map(|ri| (ri, pi)),
                    },
                )
            })
    }

    /// The node key of a placement ([`Sites::key`]).
    fn key(&self, pl: Pl) -> Option<u64> {
        self.sites.key(pl.pid, pl.at)
    }

    /// `node`'s children with each one's own name, persistent id and lock:
    /// the lock is its placement's in the run's `placed` list, read in
    /// step with the pids (the composed tree does not carry it).
    fn kids_of<'n>(&self, node: &'n skpwright::Node) -> Vec<Kid<'n>> {
        let locks: Vec<bool> = node
            .run
            .map(|ri| {
                self.model.geometry[ri]
                    .placed
                    .iter()
                    .map(|p| p.locked)
                    .collect()
            })
            .unwrap_or_default();
        self.children_with_pids(node)
            .enumerate()
            .map(|(i, (c, pl))| Kid {
                node: c,
                name: self.key(pl).and_then(|k| self.names.get(&k)).cloned(),
                pl,
                locked: locks.get(i).copied().unwrap_or(false),
            })
            .collect()
    }

    /// Every child of `node` converted (pruned children drop out).
    fn convert_children(&mut self, node: &skpwright::Node) -> Vec<ImportNode> {
        let kids = self.kids_of(node);
        kids.into_iter()
            .filter_map(|k| self.convert_node(k.node, k.name, k.pl, k.locked))
            .collect()
    }

    /// The children of the placement a definition is built from, converted
    /// in the definition's frame. A definition is built where it is first
    /// placed, a level deeper for each definition above it, so this is as
    /// deep as the components nest; the kernel holds no more than
    /// [`kernel::MAX_COMPONENT_DEPTH`] levels of them, and what lies below
    /// is left out with a note.
    fn convert_definition_children(&mut self, node: &skpwright::Node) -> Vec<ImportNode> {
        if self.component_depth >= kernel::MAX_COMPONENT_DEPTH {
            if !node.children.is_empty() && !self.depth_warned {
                self.depth_warned = true;
                self.warnings.push(format!(
                    "components are nested more than {} deep, more than a document \
                     holds; everything below that depth was left out",
                    kernel::MAX_COMPONENT_DEPTH
                ));
            }
            return Vec::new();
        }
        self.component_depth += 1;
        let out = self.convert_children(node);
        self.component_depth -= 1;
        out
    }

    /// One composed scene node -> an import node, `None` when pruned
    /// (hidden instance, hidden layer, or nothing importable below).
    /// `pid` is the placing object's persistent id (0 = unknown), `locked`
    /// the placement's own lock.
    ///
    /// Locks (OW-1): SketchUp locks one placement at a time, Hew locks a
    /// shape. A group placement is a shape of its own, so its lock carries
    /// over as it is (onto the Group, or the Object a one-solid group
    /// becomes). A component placement's lock goes onto the definition it
    /// places, so a definition is locked when ANY of its copies was, and
    /// every copy then opens locked (`copy_locks` notes it for the report).
    ///
    /// Groups and pure containers nest without a bound, so they are walked
    /// with a stack of their own ([`Converter::enter`], [`Converter::close`])
    /// and not by recursion.
    fn convert_node(
        &mut self,
        node: &skpwright::Node,
        own_name: Option<String>,
        pl: Pl,
        locked: bool,
    ) -> Option<ImportNode> {
        let mut stack: Vec<Frame<'_>> = Vec::new();
        let mut step = self.enter(node, own_name, pl, locked);
        loop {
            let finished = match step {
                Step::Open(frame) => {
                    stack.push(frame);
                    None
                }
                Step::Done(n) => Some(n),
            };
            let Some(top) = stack.last_mut() else {
                return finished.flatten();
            };
            if let Some(n) = finished.flatten() {
                top.done.push(n);
            }
            step = match top.kids.next() {
                Some(k) => self.enter(k.node, k.name, k.pl, k.locked),
                None => {
                    let frame = stack.pop().expect("a frame");
                    Step::Done(self.close(frame.pending, frame.done))
                }
            };
        }
    }

    /// The first half of [`Converter::convert_node`]: a node with nothing
    /// to wait for is converted; a group or container is opened, its
    /// children still to come.
    fn enter<'n>(
        &mut self,
        node: &'n skpwright::Node,
        own_name: Option<String>,
        pl: Pl,
        locked: bool,
    ) -> Step<'n> {
        // NOTHING visibility-related is dropped: a hidden INSTANCE
        // (per-entity hide) imports as a user-hidden node (persisted view
        // state, manifest v6), and hidden-LAYER content imports carrying
        // its layer tag whose hidden-by-default flag keeps it invisible
        // until the user shows the tag. Hidden is visibility state, not
        // existence.
        let hidden = node.hidden;

        let pose = pose_of(&node.world);
        // A pose that is not a number places nothing, and a document that
        // held one would save as a file that cannot be opened. Everything
        // below composes from it, so the whole subtree goes.
        if !transform_is_finite(&pose) || (node.run.is_some() && !self.rebases(&pose)) {
            self.unplaceable_placements.insert((node.run, pl.pid));
            return Step::Done(None);
        }
        let mut tags = self.layer_tags(node.layer);
        // A Hew-written placement says when the node had no name (its
        // definition's name is SketchUp's own then) and when it had more
        // tags than the one layer holds.
        let mut own_name = own_name;
        if let Some(h) = self
            .key(pl)
            .and_then(|k| self.placement_hew.get(&k))
            .cloned()
        {
            if h.unnamed {
                own_name = Some(String::new());
            }
            if let Some(t) = h.tags {
                tags = t;
            }
        }

        match node.run {
            // A SketchUp GROUP placement (`is_group == Some(true)`): groups
            // are independent containers, not shared definitions — each
            // placement converts on its own (deep copy, no shared def).
            Some(ri) if matches!(node.is_group, Some(true)) => {
                let name = own_name
                    .or_else(|| node.definition.clone())
                    .unwrap_or_default();
                // World geometry for a group at the top; inside a
                // definition, the definition's frame (world, then the
                // definition placement's inverse) — one transform, so a
                // circle claim survives whenever the group's own placement
                // is a similarity, however the definition itself is placed.
                let bake = match self.def_frames.last() {
                    Some(inv) => pose_of(&node.world).then(inv),
                    None => pose_of(&node.world),
                };
                Step::Open(Frame {
                    kids: self.kids_of(node).into_iter(),
                    done: Vec::new(),
                    pending: Pending::Group {
                        run_idx: ri,
                        node,
                        name,
                        tags,
                        hidden,
                        locked,
                        pl,
                        bake,
                    },
                })
            }
            // A placement of a definition — with or without in-definition
            // child placements. The whole subtree is ONE nested definition
            // (children become member instances with def-local poses), so
            // N placements of a SketchUp assembly stay N instances of one
            // shared definition — the nested-component parity fix.
            // `is_group == Some(false)` (component) or `None` (legacy
            // byte-scan path, which cannot tell components and groups
            // apart — kept on this path for backward compatibility).
            Some(ri) => {
                let Some(def) = self.assembly_variant(ri, node) else {
                    return Step::Done(None);
                };
                // A split run's paint is baked into its copy's faces.
                let own = if self.is_split(ri) {
                    0
                } else {
                    self.own_placement_slot(node, pl)
                };
                let material = (own != 0)
                    .then(|| self.mats.dense(own))
                    .filter(|&m| m != kernel::NO_MATERIAL);
                self.defs[def].locked |= locked;
                self.copy_locks.entry(def).or_default()[usize::from(locked)] = true;
                self.origin(pl, |pid| Origin::Instance { pid });
                Step::Done(Some(ImportNode::Instance {
                    def,
                    pose,
                    name: own_name.filter(|n| !n.is_empty()),
                    tags,
                    hidden,
                    key: self.key(pl),
                    material,
                }))
            }
            // A pure container with no geometry run of its own: a world
            // group wrapping its converted children (world poses).
            None => Step::Open(Frame {
                kids: self.kids_of(node).into_iter(),
                done: Vec::new(),
                pending: Pending::Container {
                    node,
                    own_name,
                    tags,
                    hidden,
                    locked,
                    pl,
                },
            }),
        }
    }

    /// Whether a world pose is still a number in the frame of the definition
    /// being converted, where its placement is kept ([`rebase_to_local`]).
    fn rebases(&self, pose: &Transform) -> bool {
        self.def_frames
            .last()
            .is_none_or(|inv| transform_is_finite(&pose.then(inv)))
    }

    /// The second half of [`Converter::convert_node`]: a group or
    /// container whose children are converted.
    fn close(&mut self, pending: Pending<'_>, children: Vec<ImportNode>) -> Option<ImportNode> {
        match pending {
            Pending::Group {
                run_idx,
                node,
                name,
                tags,
                hidden,
                locked,
                pl,
                bake,
            } => self.group_node(
                run_idx, node, name, tags, hidden, locked, pl, bake, children,
            ),
            // A pure container with no geometry run of its own: a world
            // group wrapping its converted children (world poses).
            Pending::Container {
                node,
                own_name,
                tags,
                hidden,
                locked,
                pl,
            } => {
                if children.is_empty() {
                    return None;
                }
                let name = own_name
                    .or_else(|| node.definition.clone())
                    .unwrap_or_default();
                self.origin(pl, |pid| Origin::Group { pid });
                Some(ImportNode::Group {
                    name,
                    children,
                    tags,
                    hidden,
                    key: self.key(pl),
                    locked,
                })
            }
        }
    }

    /// A SketchUp GROUP node with a geometry run: converts to a Hew `Group`
    /// (own meshes + recursively converted children) or, in the common
    /// "wrapper around one solid" case, a bare `Mesh` — never a shared
    /// `DefRecipe`, since SketchUp groups are logically unique (unlike
    /// components, a group is not "one definition, many placements").
    ///
    /// The node's own run bakes its pose into its mesh positions (group
    /// geometry is def-local in the source; a Hew `ImportNode::Mesh`
    /// carries no pose): `pose_of(&node.world)` at the top, and inside a
    /// component definition that pose composed with the definition
    /// placement's inverse, landing the positions in def-local coordinates
    /// in one step.
    #[allow(clippy::too_many_arguments)]
    fn group_node(
        &mut self,
        run_idx: usize,
        node: &skpwright::Node,
        name: String,
        tags: Vec<Vec<String>>,
        hidden: bool,
        locked: bool,
        pl: Pl,
        bake: Transform,
        mut children: Vec<ImportNode>,
    ) -> Option<ImportNode> {
        // The group's own images come in with its children, at their
        // world poses.
        children.extend(self.image_children(run_idx, Some(&pose_of(&node.world))));
        // The group's own drawing: edges bounding no face, as sketches the
        // group holds (by its key; a placement without an id leaves them
        // free drawing).
        let pid = pl.pid;
        let own_id = self.key(pl);
        // (Lines Hew wrote as the solid's own drawing go to the solid, not
        // to the group.)
        let (mut drawn, taken) = match own_id {
            Some(_) => self.object_drawing(run_idx, &bake),
            None => Default::default(),
        };
        let mut sketches = self.run_drawing(run_idx, &bake, own_id, &taken);
        // The key this group goes by: its placement id, except for a copy
        // of a group of drawing already built. The groups of a definition
        // placed more than once share their placement ids, so by that id
        // every copy's lines would land in the first copy (and show or hide
        // with its scene); a later copy takes a key of its own, which the
        // scenes naming the placement are told of.
        let mut gkey = own_id;
        if !sketches.is_empty()
            && let Some(p) = gkey
            && !self.drawing_group_pids.insert(p)
        {
            let k = self.synthetic_key();
            self.drawing_group_aliases.entry(p).or_default().push(k);
            self.provenance.nodes.push((k, Origin::Group { pid }));
            self.site_of_key(k, pl);
            for s in &mut sketches {
                s.group = Some(k);
            }
            gkey = Some(k);
        }
        // Alone, the group's geometry stands for the group and takes its
        // key; beside children it is geometry of its own.
        // (A later copy of a solid with drawing takes a key of its own, for
        // the reason a group of drawing does above. So does a solid beside
        // lines of its group: the placement's key is the group's then.)
        let own_key = if children.is_empty() && (drawn.is_empty() || sketches.is_empty()) {
            match own_id {
                Some(p) if !drawn.is_empty() && !self.drawing_group_pids.insert(p) => {
                    let k = self.synthetic_key();
                    self.drawing_group_aliases.entry(p).or_default().push(k);
                    self.provenance
                        .nodes
                        .push((k, Origin::GroupGeometry { pid }));
                    self.site_of_key(k, pl);
                    Some(k)
                }
                _ => {
                    self.origin(pl, |pid| Origin::GroupGeometry { pid });
                    own_id
                }
            }
        } else {
            let k = self.synthetic_key();
            self.provenance
                .nodes
                .push((k, Origin::GroupOwnGeometry { pid }));
            self.site_of_key(k, pl);
            Some(k)
        };
        // A Hew-written group whose list is drawn sketches: its faces are
        // the regions those sketches close, not a solid.
        let mut own_meshes = if self.list_is_sketches(run_idx) {
            Vec::new()
        } else {
            self.mesh_recipes(
                run_idx,
                name.clone(),
                self.own_slot(node.material),
                &bake,
                own_key,
            )
        };

        // The "simple solid" special case: SketchUp needs a wrapper group to
        // isolate geometry; Hew's solids-first model doesn't. The mesh
        // carries the group's hidden flag and its key (so a scene that hides
        // the group hides it) — except where the placement has no id for
        // the key, when a hidden or scene-hidden group stays a group rather
        // than lose that state quietly (rule 4 spirit).
        let scene_hidden = pid != 0 && self.scene_hidden.contains(&pid);
        if children.is_empty()
            && sketches.is_empty()
            && own_meshes.len() == 1
            && (own_key.is_some() || (!hidden && !scene_hidden))
        {
            let mut mesh = own_meshes.pop().expect("len checked above");
            mesh.tags = tags;
            mesh.extra.hidden = hidden;
            mesh.extra.locked = locked;
            for s in &mut drawn {
                s.group = mesh.extra.key;
            }
            self.offer_sketches(drawn);
            return Some(ImportNode::Mesh(mesh));
        }
        // Several meshes (a non-manifold split) under one group: the group
        // takes the placement's key, its meshes one of their own.
        if children.is_empty() && own_meshes.len() > 1 {
            let k = self.synthetic_key();
            self.provenance
                .nodes
                .push((k, Origin::GroupOwnGeometry { pid }));
            self.site_of_key(k, pl);
            for m in &mut own_meshes {
                m.extra.key = Some(k);
            }
        }

        for s in &mut drawn {
            s.group = own_meshes.first().and_then(|m| m.extra.key);
        }
        self.offer_sketches(drawn);
        let mut all_children: Vec<ImportNode> =
            own_meshes.into_iter().map(ImportNode::Mesh).collect();
        all_children.extend(children);
        // A group with no members is a foreign file's nothing to show, but
        // one Hew built and wrote is the user's own group, kept as it was
        // saved (a file's own records a save back carried stay foreign).
        if all_children.is_empty()
            && sketches.is_empty()
            && !(self.hew.written_by_hew && !self.carried_as_files_own(run_idx))
        {
            return None;
        }
        // A group of lines alone is a group with no members holding its
        // drawing.
        self.offer_sketches(sketches);
        self.origin(pl, |pid| Origin::Group { pid });
        Some(ImportNode::Group {
            name,
            children: all_children,
            tags,
            hidden,
            key: gkey,
            locked,
        })
    }

    /// A run's drawing, as sketches held by `group` (a key) — `None` for
    /// free drawing — in the frame `bake` carries the run into. A
    /// Hew-written list comes back as the sketches it was drawn as; any
    /// other list's edges bounding no face are fitted to planes.
    fn run_drawing(
        &mut self,
        run_idx: usize,
        bake: &Transform,
        group: Option<u64>,
        taken: &BTreeSet<usize>,
    ) -> Vec<ImportSketch> {
        let planes = if self.hew.written_by_hew {
            self.def_owner(run_idx)
                .map(|o| self.sketch_planes(o))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        // (A list Hew carried as the file's own records no planes, and is
        // read like any SketchUp list.)
        let mut out = if planes.is_empty() {
            self.free_edge_sketches(run_idx, bake, None, taken)
        } else {
            let (mut sketches, _) = self.run_sketches(run_idx, &planes, None, bake);
            if sketches.iter_mut().all(|s| bake_sketch(s, bake)) {
                sketches
            } else {
                // (A placement with no inverse: fitted from the edges.)
                self.free_edge_sketches(run_idx, bake, None, taken)
            }
        };
        for s in &mut out {
            s.group = group;
        }
        out
    }

    /// Sketches made while a definition is being built join that
    /// definition once its index is known; outside one they are free.
    fn offer_sketches(&mut self, sketches: Vec<ImportSketch>) {
        match self.def_sketch_frames.last_mut() {
            Some(frame) => frame.extend(sketches),
            None => self.sketches.extend(sketches),
        }
    }

    /// A run's edges that bound no face, as drafting sketches. A welded
    /// curve's members go together onto the plane fitted through them (a
    /// circle on a roof slope is one sketch, not a chord per vertical
    /// plane); every other edge joins the first plane holding both its
    /// ends, else starts one of its own (an axis plane where one holds the
    /// edge, else the vertical plane through it). Ends are set onto their
    /// plane ([`DRAWING_ON_PLANE`]); an arc's circle claim rides along
    /// when its center is on the plane too. An edge's layer becomes its
    /// sketch's tag, so edges on different layers go to different sketches
    /// of the same plane (a welded curve takes its first edge's layer).
    /// Hidden edges are left out and counted (`hidden_lines_left`).
    /// The edges in `taken` (a solid's own drawing, [`Self::object_drawing`])
    /// are not read here. Coordinates carried through `bake`.
    fn free_edge_sketches(
        &mut self,
        run_idx: usize,
        bake: &Transform,
        group: Option<u64>,
        taken: &BTreeSet<usize>,
    ) -> Vec<ImportSketch> {
        let run = &self.model.geometry[run_idx];
        let mesh = &run.mesh;
        let on_face = face_edges(mesh);
        let at = |i: u32| {
            let v = mesh.vertices[i as usize];
            bake.apply_point(Point3::new(v[0], v[1], v[2]))
        };
        // The free edges, each with its welded curve and its layer.
        let mut free: Vec<([Point3; 2], Option<u32>, u16)> = Vec::new();
        let mut hidden: Vec<(usize, usize)> = Vec::new();
        for (ei, e) in mesh.edges.iter().enumerate() {
            if on_face.contains(&(e.v0.min(e.v1), e.v0.max(e.v1))) || taken.contains(&ei) {
                continue;
            }
            if e.hidden {
                hidden.push((run_idx, ei));
                continue;
            }
            let (p, q) = (at(e.v0), at(e.v1));
            // A coordinate that is not a number comes from a stray run the
            // reader misread, never from SketchUp: such an edge has no
            // place to be, and is counted rather than drawn as nothing.
            if ![p, q]
                .iter()
                .all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite())
            {
                self.unplaceable_lines += 1;
                continue;
            }
            // Nothing real is that far off: such a point is damage, and
            // arranging lines that reach it can take the kernel minutes.
            if too_far(p) || too_far(q) {
                self.far_lines.insert((run_idx, ei));
                continue;
            }
            if p.approx_eq(q, 1e-9) {
                continue;
            }
            free.push(([p, q], e.curve, e.layer));
        }
        // In a file that records imported marks, edges read this way are a
        // list Hew carried as the file's own: still the file's drawing.
        let imported = self.carried_as_files_own(run_idx);

        // Which sketch each edge goes to, and each sketch's plane, are
        // decided over the edges in a canonical order (each edge's ends
        // sorted, then the edges sorted by their ends), so the same edges
        // listed in any order, either way round, open as the same
        // sketches: an unchanged save that lists them otherwise reopens
        // as it was.
        let ends = |i: usize| -> [Point3; 2] {
            let [p, q] = free[i].0;
            if cmp_points(p, q).is_le() {
                [p, q]
            } else {
                [q, p]
            }
        };
        let mut order: Vec<usize> = (0..free.len()).collect();
        order.sort_by(|&i, &j| {
            let ([a, b], [c, d]) = (ends(i), ends(j));
            cmp_points(a, c)
                .then(cmp_points(b, d))
                .then(free[i].2.cmp(&free[j].2))
                .then(free[i].1.cmp(&free[j].1))
        });
        let mut rank = vec![0; free.len()];
        for (r, &i) in order.iter().enumerate() {
            rank[i] = r;
        }
        // Each sketch's plane and layer (a sketch holds one layer's edges,
        // so the layer can be its tag), in the order decided.
        let mut planes: Vec<(Plane, u16)> = Vec::new();
        // Each edge's sketch, `None` for one left out.
        let mut home: Vec<Option<usize>> = vec![None; free.len()];
        // The curves that went whole onto a plane, with their sketch.
        let mut whole: BTreeMap<u32, usize> = BTreeMap::new();
        let mut index = SketchPlaneIndex::default();
        let new_sketch = |planes: &mut Vec<(Plane, u16)>,
                          index: &mut SketchPlaneIndex,
                          plane: Plane,
                          layer: u16| {
            index.insert(planes.len(), &plane, layer);
            planes.push((plane, layer));
            planes.len() - 1
        };
        // Curves first, whole: one plane through all of a curve's ends.
        let mut by_curve: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for (i, (_, c, _)) in free.iter().enumerate() {
            if let Some(c) = c {
                by_curve.entry(*c).or_default().push(i);
            }
        }
        let mut curves: Vec<(u32, Vec<usize>)> = by_curve
            .iter()
            .map(|(&c, members)| {
                let mut m = members.clone();
                m.sort_by_key(|&i| rank[i]);
                (c, m)
            })
            .collect();
        curves.sort_by_key(|(_, m)| rank[m[0]]);
        for (c, members) in &curves {
            let pts: Vec<Point3> = members.iter().flat_map(|&i| ends(i)).collect();
            let Some(plane) = fit_plane(&pts).filter(|pl| pts.iter().all(|&p| on_plane(pl, p)))
            else {
                // Not one plane's curve (a welded 3D polyline): its edges
                // go one by one, as plain lines.
                continue;
            };
            // The layer of its first edge in the canonical order.
            let layer = free[members[0]].2;
            let si = index
                .find(&planes, layer, &pts)
                .unwrap_or_else(|| new_sketch(&mut planes, &mut index, plane, layer));
            for &i in members {
                home[i] = Some(si);
            }
            whole.insert(*c, si);
        }
        for &i in &order {
            if home[i].is_some() || free[i].1.is_some_and(|c| whole.contains_key(&c)) {
                continue;
            }
            let ([p, q], layer) = (ends(i), free[i].2);
            home[i] = match index.find(&planes, layer, &[p, q]) {
                Some(si) => Some(si),
                None => plane_through(p, q)
                    .map(|plane| new_sketch(&mut planes, &mut index, plane, layer)),
            };
        }

        // The sketches come out in the order the file's listing makes
        // them: those of whole curves by curve, then the rest by their
        // first edge in the file; their segments in the file's order.
        let mut born: Vec<(u8, usize)> = vec![(2, 0); planes.len()];
        for (&c, &si) in &whole {
            born[si] = born[si].min((0, c as usize));
        }
        for (i, h) in home.iter().enumerate() {
            if let Some(si) = *h {
                born[si] = born[si].min((1, i));
            }
        }
        let mut by_birth: Vec<usize> = (0..planes.len()).collect();
        by_birth.sort_by_key(|&si| born[si]);
        let mut pos = vec![0; planes.len()];
        let mut out: Vec<ImportSketch> = Vec::with_capacity(planes.len());
        for (k, &si) in by_birth.iter().enumerate() {
            pos[si] = k;
            let (plane, layer) = planes[si];
            out.push(ImportSketch {
                plane,
                def: None,
                group,
                segments: Vec::new(),
                curves: Vec::new(),
                filled: Vec::new(),
                tags: self.layer_tags(layer),
                imported,
            });
        }
        // A segment set onto its sketch's plane; `None` when that leaves
        // nothing of it.
        let add = |out: &mut Vec<ImportSketch>, si: usize, p: Point3, q: Point3| {
            let (p, q) = (onto(&out[si].plane, p), onto(&out[si].plane, q));
            if p.approx_eq(q, 1e-9) {
                return None;
            }
            out[si].segments.push([p, q]);
            Some(out[si].segments.len() - 1)
        };
        let mut chains: BTreeMap<(usize, u32), Vec<usize>> = BTreeMap::new();
        for (&c, &si) in &whole {
            let si = pos[si];
            for &i in &by_curve[&c] {
                let [p, q] = free[i].0;
                if let Some(seg) = add(&mut out, si, p, q) {
                    chains.entry((si, c)).or_default().push(seg);
                }
            }
        }
        for (i, h) in home.iter().enumerate() {
            let Some(si) = *h else { continue };
            if free[i].1.is_some_and(|c| whole.contains_key(&c)) {
                continue;
            }
            let [p, q] = free[i].0;
            add(&mut out, pos[si], p, q);
        }
        let scale = uniform_scale(bake);
        for ((si, c), members) in chains {
            let plane = out[si].plane;
            let analytic = run
                .curves
                .get(c as usize)
                .and_then(|cv| cv.arc.as_ref())
                .and_then(|a| {
                    let scale = scale?;
                    let center =
                        bake.apply_point(Point3::new(a.center_m[0], a.center_m[1], a.center_m[2]));
                    // A circle claim stands only where its center is on
                    // the sketch's plane.
                    on_plane(&plane, center).then(|| CurveAnalytic {
                        geom: CurveGeom {
                            center: onto(&plane, center),
                            radius: a.radius_m * scale,
                        },
                        kind: SketchCurveKind::Circle,
                    })
                });
            out[si].curves.push((members, analytic));
        }
        self.hidden_lines_left.extend(hidden);
        out
    }

    /// Whether a Hew-written list says its own loose geometry is drawn
    /// sketches (`loose=sketches` on its definition): its faces are the
    /// regions those sketches close, not a solid.
    fn list_is_sketches(&self, run_idx: usize) -> bool {
        self.hew.written_by_hew
            && self.def_owner(run_idx).is_some_and(|o| {
                self.dicts.hew_entry(o, "loose") == Some(&Value::Text("sketches".into()))
            })
    }

    /// A node's own paint: its effective paint unless that is only what
    /// the enclosing component placement passes down (which the instance's
    /// material carries instead).
    fn own_slot(&self, effective: u16) -> u16 {
        if effective == self.placed_slot {
            0
        } else {
            effective
        }
    }

    /// A placement's paint as the instance's material: its own matref
    /// where a nested placement has one (even when it equals the enclosing
    /// placement's); where it has none, the paint a painted group above it
    /// hands down (SketchUp draws the nearest painted container's paint on
    /// what has none of its own), unless that is only what the enclosing
    /// component placement passes down; otherwise as
    /// [`Converter::own_slot`]. The matref itself is not changed: the
    /// inherited paint is not recorded as the placement's explicit paint.
    fn own_placement_slot(&self, node: &skpwright::Node, pl: Pl) -> u16 {
        match self.key(pl).and_then(|k| self.explicit_paint.get(&k)) {
            Some(&0) => self.own_slot(node.material),
            Some(_) => node.material,
            None => self.own_slot(node.material),
        }
    }

    /// [`Converter::convert_definition_children`] with `node`'s paint as
    /// the one its definition's contents inherit.
    fn convert_placed_children(
        &mut self,
        node: &skpwright::Node,
        placed: u16,
        frame: u16,
    ) -> Vec<ImportNode> {
        let outer = std::mem::replace(&mut self.placed_slot, placed);
        let outer_frame = std::mem::replace(&mut self.frame_slot, frame);
        let out = self.convert_definition_children(node);
        self.placed_slot = outer;
        self.frame_slot = outer_frame;
        out
    }

    /// Whether a run Hew built holds a texture position on a face with no
    /// material of its own: its frames are then in the nominal tile size
    /// ([`crate::NOMINAL_TILE_IN`]), so no paint's size splits it.
    fn has_inherited_positions(&self, run_idx: usize) -> bool {
        self.hew.written_by_hew
            && self.run_built(run_idx)
            && self.model.geometry[run_idx]
                .mesh
                .faces
                .iter()
                .any(|f| f.texture.is_some() && f.front_material.is_none_or(|s| s == 0))
    }

    /// Which runs read their unpainted faces as Hew wrote them, and which
    /// runs' subtrees hold a nominal position. A placement whose subtree
    /// holds one (a Hew-built definition's geometry is a run placed inside
    /// the definition's own, one run per Object) keeps its definition
    /// shared under paints of any tile size, so every Hew-built run under
    /// it reads alike: a face with no material of its own takes its
    /// position in the nominal size, and one without a position has no
    /// frame (Hew's default under each paint). Decided per run, not per
    /// Object, so a frameless Object beside a framed one never gets one
    /// paint's SketchUp default baked into the shared faces.
    ///
    /// Each run's faces are scanned once, and each run's subtree is walked
    /// once (every placement of a run has the same children).
    fn scan_inherited(&self, tree: &[skpwright::Node]) -> Inherited {
        fn holds(n: &skpwright::Node, own: &[bool], memo: &mut BTreeMap<usize, bool>) -> bool {
            if let Some(ri) = n.run
                && let Some(&h) = memo.get(&ri)
            {
                return h;
            }
            let mut h = n.run.is_some_and(|ri| own[ri]);
            for c in &n.children {
                h |= holds(c, own, memo);
            }
            if let Some(ri) = n.run {
                memo.insert(ri, h);
            }
            h
        }
        let own: Vec<bool> = (0..self.model.geometry.len())
            .map(|ri| self.has_inherited_positions(ri))
            .collect();
        let mut subtree = BTreeMap::new();
        for n in tree {
            holds(n, &own, &mut subtree);
        }
        let mut runs: BTreeSet<usize> = (0..own.len()).filter(|&ri| own[ri]).collect();
        let mut seen = BTreeSet::new();
        let mut stack: Vec<&skpwright::Node> = tree
            .iter()
            .filter(|n| n.run.is_some_and(|ri| subtree.get(&ri) == Some(&true)))
            .collect();
        while let Some(n) = stack.pop() {
            if let Some(ri) = n.run {
                if !seen.insert(ri) {
                    continue;
                }
                if self.hew.written_by_hew && self.run_built(ri) {
                    runs.insert(ri);
                }
            }
            stack.extend(n.children.iter());
        }
        Inherited { runs, subtree }
    }

    /// Whether a run's placements carry textured paints of different tile
    /// sizes, so one frame cannot serve every copy.
    fn is_split(&self, run_idx: usize) -> bool {
        matches!(self.run_paint.get(&run_idx), Some(RunPaint::Split))
    }

    /// How the textured paints of every placement of each definition run
    /// compare (effective paint, nested placements included): one tile size
    /// among them keeps the definition shared; solid paints do not count.
    fn scan_run_paint(&self, tree: &[skpwright::Node]) -> BTreeMap<usize, RunPaint> {
        let mut out: BTreeMap<usize, RunPaint> = BTreeMap::new();
        let mut stack: Vec<&skpwright::Node> = tree.iter().collect();
        while let Some(n) = stack.pop() {
            if let Some(ri) = n.run
                && !matches!(n.is_group, Some(true))
                && n.material != 0
                && self.mats.is_textured(n.material)
            {
                let size = self.mats.applied_size_in(n.material).unwrap_or((1.0, 1.0));
                match out.get(&ri) {
                    None => {
                        out.insert(ri, RunPaint::One(n.material, size));
                    }
                    Some(&RunPaint::One(_, first))
                        if first != size && self.inherited.subtree.get(&ri) != Some(&true) =>
                    {
                        out.insert(ri, RunPaint::Split);
                    }
                    _ => {}
                }
            }
            stack.extend(n.children.iter());
        }
        out
    }

    /// For each definition variant (the key of `def_variants`) with a
    /// placement below [`WELL_CONDITIONED`], its best-conditioned
    /// placement, the first listed among equals, when that one is better
    /// than the worst by more than [`CONDITIONING_MARGIN`]. Every placement
    /// of a definition holds the same children; only their composed poses
    /// and paints differ. A placement is kept as its position in the walk,
    /// never as a copy: nested definitions would copy one subtree per level.
    fn scan_def_references(&mut self) {
        let tree = Rc::clone(&self.tree);
        let mut links: Vec<(u32, u32)> = Vec::new();
        let mut seen: BTreeMap<(usize, u16), (f64, f64, u32)> = BTreeMap::new();
        let mut stack: Vec<(&skpwright::Node, u32, u32)> = tree
            .iter()
            .enumerate()
            .rev()
            .map(|(i, n)| (n, u32::MAX, i as u32))
            .collect();
        while let Some((n, parent, index)) = stack.pop() {
            let id = links.len() as u32;
            links.push((parent, index));
            stack.extend(
                n.children
                    .iter()
                    .enumerate()
                    .rev()
                    .map(|(i, c)| (c, id, i as u32)),
            );
            let Some(ri) = n.run else { continue };
            if matches!(n.is_group, Some(true)) {
                continue;
            }
            let slot = if self.is_split(ri) { n.material } else { 0 };
            let c = conditioning(&pose_of(&n.world));
            let e = seen.entry((ri, slot)).or_insert((c, c, id));
            e.0 = e.0.min(c);
            if c > e.1 {
                e.1 = c;
                e.2 = id;
            }
        }
        self.def_references = seen
            .into_iter()
            .filter(|(_, (worst, best, _))| {
                *worst < WELL_CONDITIONED && *best > CONDITIONING_MARGIN * worst
            })
            .map(|(k, (_, _, id))| (k, id))
            .collect();
        if !self.def_references.is_empty() {
            self.tree_links = links;
        }
    }

    /// The node of `tree` numbered `id` in [`Converter::tree_links`].
    fn reference_node<'t>(
        tree: &'t [skpwright::Node],
        links: &[(u32, u32)],
        id: u32,
    ) -> &'t skpwright::Node {
        let mut path = Vec::new();
        let mut at = id;
        while at != u32::MAX {
            let (parent, index) = links[at as usize];
            path.push(index as usize);
            at = parent;
        }
        let mut n = &tree[path.pop().expect("a node has a top-level ancestor")];
        while let Some(i) = path.pop() {
            n = &n.children[i];
        }
        n
    }

    /// Def index for a run, building the `DefRecipe`
    /// on first use — its own (possibly split non-manifold) meshes PLUS its
    /// in-definition child placements as nested member instances, rebased
    /// from the composed tree's absolute poses into the definition's local
    /// frame. Every placement of the definition shares the one recipe.
    ///
    /// A `None` placeholder is cached before recursing so a (malformed,
    /// impossible-in-SketchUp) self-referential subtree drops the cyclic
    /// child instead of recursing forever; `ingest` would refuse the cycle
    /// typed anyway.
    fn assembly_variant(&mut self, run_idx: usize, node: &skpwright::Node) -> Option<usize> {
        let (bake_slot, frame) = match self.run_paint.get(&run_idx) {
            Some(RunPaint::Split) => (node.material, 0),
            Some(&RunPaint::One(slot, _)) => (0, slot),
            None => (0, 0),
        };
        let vkey = (run_idx, bake_slot);
        if let Some(&cached) = self.def_variants.get(&vkey) {
            return cached;
        }
        self.def_variants.insert(vkey, None);
        let outer_frame = std::mem::replace(&mut self.frame_slot, frame);
        self.def_sketch_frames.push(Vec::new());
        let name = self.def_name(run_idx);
        // A Hew-written definition says what its own loose geometry is: a
        // solid (that may have had no name of its own), or drawn sketches.
        let def_owner = self.def_owner(run_idx);
        let def_hew =
            |cv: &Self, k: &str| def_owner.and_then(|o| cv.dicts.hew_entry(o, k).cloned());
        let sketches_here = self.list_is_sketches(run_idx);
        let mesh_name =
            if self.hew.written_by_hew && def_hew(self, "unnamed") == Some(Value::Bool(true)) {
                String::new()
            } else {
                name.clone().unwrap_or_default()
            };
        let key = self.synthetic_key();
        if let Some(Owner::Definition(definition)) = def_owner {
            self.provenance.nodes.push((
                key,
                Origin::DefinitionGeometry {
                    definition,
                    slot: bake_slot,
                },
            ));
        }
        let meshes = if sketches_here {
            Vec::new()
        } else {
            self.mesh_recipes(
                run_idx,
                mesh_name,
                bake_slot,
                &Transform::IDENTITY,
                Some(key),
            )
        };
        let mut children: Vec<ImportNode> = meshes.into_iter().map(ImportNode::Mesh).collect();
        // The definition's own images, in its frame.
        children.extend(self.image_children(run_idx, None));
        // Its own edges bounding no face, as drafting (a Hew-written
        // definition's drawing comes back through its recorded planes
        // below instead).
        if !sketches_here {
            // (A solid Hew wrote with its drawing, made a component since.)
            let (mut drawn, taken) = self.object_drawing(run_idx, &Transform::IDENTITY);
            for s in &mut drawn {
                s.group = Some(key);
            }
            self.offer_sketches(drawn);
            let own = self.free_edge_sketches(run_idx, &Transform::IDENTITY, None, &taken);
            self.offer_sketches(own);
        }
        // Child placements rebase to the definition's local frame:
        // local = world_def⁻¹ ∘ world_child, a difference of world
        // coordinates magnified by the inverse of the placement's scale.
        // So the rebase goes through the best-conditioned placement when
        // this one is poorly conditioned and a better one exists: through
        // a tiny placement the shared recipe, and with it every full-size
        // placement, would carry that rounding. A world pose no placement
        // can invert cannot be rebased: its children are dropped loudly,
        // never guessed at.
        let tree = Rc::clone(&self.tree);
        let own = conditioning(&pose_of(&node.world));
        let reference = (own < WELL_CONDITIONED)
            .then(|| self.def_references.get(&vkey))
            .flatten()
            .map(|&id| Self::reference_node(&tree, &self.tree_links, id))
            .filter(|r| conditioning(&pose_of(&r.world)) > CONDITIONING_MARGIN * own);
        let node = reference.unwrap_or(node);
        match frame_inverse(&pose_of(&node.world)) {
            Ok(inv) => {
                self.def_frames.push(inv);
                let placed = if bake_slot != 0 { 0 } else { node.material };
                let converted = self.convert_placed_children(node, placed, frame);
                self.def_frames.pop();
                for mut n in converted {
                    rebase_to_local(&mut n, &inv);
                    children.push(n);
                }
            }
            Err(_) => {
                if !node.children.is_empty() {
                    self.warnings.push(format!(
                        "'{}' has a singular placement matrix; its {} nested \
                         placement(s) were left out (no placement of it can \
                         express them)",
                        name.as_deref().unwrap_or("unnamed component"),
                        node.children.len(),
                    ));
                }
            }
        }
        let planes = match (sketches_here, def_owner) {
            (true, Some(o)) => self.sketch_planes(o),
            _ => Vec::new(),
        };
        let mut drawing = self.def_sketch_frames.pop().unwrap_or_default();
        let built = if children.is_empty() && planes.is_empty() && drawing.is_empty() {
            None
        } else {
            // (A definition of drawing alone — a wire-frame component, a
            // light rig of edges — is a definition of its sketches; the
            // kernel keeps it as it keeps a group of lines alone.)
            // (Locked by its placements, `convert_node`.)
            // A linked set has no name until the user gives it one; the
            // writer's stand-in for it is not one.
            let linked = def_owner.is_some_and(|o| self.hew.written_by_hew && self.dicts.linked(o));
            self.defs.push(DefRecipe {
                name: name.filter(|n| !(linked && extras::is_stand_in_name(n))),
                children,
                locked: false,
            });
            let di = self.defs.len() - 1;
            if let Some(Owner::Definition(definition)) = def_owner {
                let name = self.model.definitions[definition].name.clone();
                let nth = self.model.definitions[..definition]
                    .iter()
                    .filter(|d| d.kind == skpwright::DefinitionKind::Component && d.name == name)
                    .count();
                self.provenance.defs.push((di, name, nth, bake_slot));
            }
            if !planes.is_empty() {
                let (sketches, _) =
                    self.run_sketches(run_idx, &planes, Some(di), &Transform::IDENTITY);
                self.sketches.extend(sketches);
            }
            for s in &mut drawing {
                s.def = Some(di);
            }
            self.sketches.extend(drawing);
            self.run_variants.entry(run_idx).or_default().push(di);
            Some(di)
        };
        self.def_variants.insert(vkey, built);
        self.frame_slot = outer_frame;
        built
    }

    /// The definition name behind a geometry run, when linked.
    fn def_name(&self, run_idx: usize) -> Option<String> {
        let di = self.model.geometry[run_idx].def_index?;
        self.model
            .definition_links
            .iter()
            .find(|&&(dr, _)| dr as usize == di)
            .map(|&(_, k)| self.model.definitions[k].name.clone())
            .filter(|n| !n.is_empty())
    }

    /// One geometry run's mesh -> a healed `MeshRecipe`. `None` when no face
    /// survives (empty run, or everything hidden).
    ///
    /// `eff_slot` is the placing instance's inherited material (0 = none): it
    /// becomes `base_material`, which default-material faces resolve to.
    ///
    /// `bake` is baked into the resulting positions (and, transitively, the
    /// fitted UV frames): `Transform::IDENTITY` for definition-owned and
    /// loose-world runs (already in the right coordinate space), or a
    /// SketchUp GROUP's own world pose (`group_node`) — matching how
    /// `dae-import` bakes world-mesh transforms.
    ///
    /// Usually one recipe. A NON-MANIFOLD run (which `from_polygons` would
    /// reject whole) is decomposed by [`mesh_heal::split::split_non_manifold`]
    /// into several open-shell recipes — loudly (a warning names the mesh
    /// and the piece count), never silently (rule 4).
    fn mesh_recipes(
        &mut self,
        run_idx: usize,
        name: String,
        eff_slot: u16,
        bake: &Transform,
        key: Option<u64>,
    ) -> Vec<MeshRecipe> {
        self.mesh_recipes_of(run_idx, name, eff_slot, bake, key, None)
    }

    /// [`Self::mesh_recipes`] over some of the run's faces only (by index),
    /// tagged as given. In a file that records imported marks, each recipe
    /// says whether its solid is still a foreign file's: the list says so
    /// (`imported`), or it is a list Hew carried as the file's own.
    fn mesh_recipes_of(
        &mut self,
        run_idx: usize,
        name: String,
        eff_slot: u16,
        bake: &Transform,
        key: Option<u64>,
        part: Option<LoosePart<'_>>,
    ) -> Vec<MeshRecipe> {
        let imported = self.carried_as_files_own(run_idx)
            || (self.hew.written_by_hew
                && self.hew.imported_marks
                && self
                    .def_owner(run_idx)
                    .and_then(|o| self.dicts.hew_entry(o, "imported"))
                    == Some(&Value::Bool(true)));
        let mut recipes = self.mesh_recipes_built(run_idx, name, eff_slot, bake, key, part);
        for r in &mut recipes {
            r.extra.imported = imported;
        }
        recipes
    }

    /// Whether run `run_idx` is geometry Hew built and wrote itself (its
    /// definition says `built`, or the loose geometry `loose_built`), not
    /// a file's own records a save back carried.
    fn run_built(&self, run_idx: usize) -> bool {
        match self.model.geometry[run_idx].def_index {
            None => self.hew.loose_built,
            Some(_) => {
                self.def_owner(run_idx)
                    .and_then(|o| self.dicts.hew_entry(o, "built"))
                    == Some(&Value::Bool(true))
            }
        }
    }

    /// In a Hew-written file that records imported marks, whether run
    /// `run_idx` is a list Hew carried as the file's own records — the
    /// source file's geometry, still a foreign file's.
    fn carried_as_files_own(&self, run_idx: usize) -> bool {
        self.hew.written_by_hew && self.hew.imported_marks && !self.run_built(run_idx)
    }

    /// [`Self::mesh_recipes_of`] before the imported mark.
    fn mesh_recipes_built(
        &mut self,
        run_idx: usize,
        name: String,
        eff_slot: u16,
        bake: &Transform,
        key: Option<u64>,
        part: Option<LoosePart<'_>>,
    ) -> Vec<MeshRecipe> {
        self.ensure_claims(run_idx, bake);
        let mesh = &self.model.geometry[run_idx].mesh;

        let positions: Vec<Point3> = mesh
            .vertices
            .iter()
            .map(|v| Point3::new(v[0], v[1], v[2]))
            .collect();

        let mut faces: Vec<Vec<usize>> = Vec::new();
        // Each face's own index rides through the heal in place of its
        // material: the heal may turn a face over, and which of its two
        // SketchUp sides faces front decides its paint and its texture
        // placement (`face_paints`).
        let mut labels: Vec<u32> = Vec::new();
        let mut holes: Vec<Vec<Vec<usize>>> = Vec::new();
        // Faces with a corner that is not a number have no shape to give
        // the heal, which would drop them without a count.
        let mut unplaceable: Vec<usize> = Vec::new();

        for (fi, f) in mesh.faces.iter().enumerate() {
            if part.as_ref().is_some_and(|p| !p.faces.contains(&fi)) {
                continue;
            }
            if f.outer
                .iter()
                .chain(f.holes.iter().flatten())
                .any(|&vi| !point_is_finite(bake.apply_point(positions[vi as usize])))
            {
                unplaceable.push(fi);
                continue;
            }
            // Faces always import — hidden faces and hidden-layer faces
            // included. Dropping them would open closed solids (a hidden face
            // on a box is display state, not geometry), and SketchUp's own
            // exports keep them (the  `.dae` ground truth: layers.dae
            // ships its hidden-layer box; hidden-entities.dae is watertight).
            // Visibility pruning applies at the INSTANCE level only, matching
            // the export rule.
            labels.push(fi as u32);
            faces.push(f.outer.iter().map(|&vi| vi as usize).collect());
            holes.push(
                f.holes
                    .iter()
                    .map(|ring| ring.iter().map(|&vi| vi as usize).collect())
                    .collect(),
            );
        }
        // Their corners go with them.
        let (positions, faces, holes, unplaced_map) = if unplaceable.is_empty() {
            (positions, faces, holes, None)
        } else {
            self.face_loss(run_idx, &name)
                .unplaceable
                .extend(unplaceable);
            let (positions, faces, holes, map) =
                mesh_heal::compact_unused_mapped(&positions, &faces, &holes);
            (positions, faces, holes, Some(map))
        };
        let no_uvs: Vec<Vec<[f64; 2]>> = vec![Vec::new(); faces.len()];

        if faces.is_empty() {
            return Vec::new();
        }

        // Native tolerances: `.skp` coordinates are exact f64, like COLLADA
        // text (the glTF f32 relaxation does not apply). SketchUp's faces
        // are the faces the user drew, so coplanar neighbors stay apart: a
        // line drawn across a face survives, and a file Hew wrote reads
        // back as the faces it wrote.
        // Geometry Hew built (its definition, or the loose geometry, says
        // so): read as written, so it reads back exactly — no repair, which
        // would turn faces over or merge duplicates Hew kept; a mesh that is
        // not manifold still splits below, faces as they are. A file's own
        // geometry a save back carried is repaired as on any open.
        let as_written = self.hew.written_by_hew && self.run_built(run_idx);
        // Where each of the run's vertices went, kept so a claim can be
        // followed to the edge it names ([`RunClaims::follow`]).
        let ((positions, faces, healed_labels, healed_uvs, healed_holes), heal_map) = if as_written
        {
            heal_mesh_as_written_mapped(&positions, &faces, &labels, &no_uvs, &holes, bake)
        } else {
            // Of a sheet drawn as two faces back to back one is kept: the
            // painted one, on either of its sides.
            let source = &self.model.geometry[run_idx].mesh.faces;
            let painted = |label: u32| {
                let f = &source[label as usize];
                [f.front_material, f.back_material]
                    .iter()
                    .any(|m| m.is_some_and(|slot| slot != 0))
            };
            let healed = heal_mesh_noted(
                &positions,
                &faces,
                &labels,
                &no_uvs,
                &holes,
                bake,
                &HealOptions {
                    painted: Some(&painted),
                    ..HealOptions::default()
                },
            );
            self.note_rings_drawn_twice(&name, &healed.notes.rings_drawn_twice);
            self.note_not_joined(&name, healed.notes.faces_not_joined);
            (healed.mesh, healed.vertex_map)
        };
        if faces.is_empty() {
            // Some faces went in and none came out: said out loud (rule 4).
            if part.is_some() {
                self.piece_vanished = true;
            } else {
                self.note_vanished(run_idx, &name, false);
            }
            return Vec::new();
        }
        let (positions, faces, healed_labels, healed_uvs, healed_holes, settled_map) = self
            .settle_overlapping_holes(
                &name,
                positions,
                faces,
                healed_labels,
                healed_uvs,
                healed_holes,
            );
        if faces.is_empty() {
            return Vec::new();
        }
        let healed_of = |v: u32| -> Option<usize> {
            let v = v as usize;
            let v = match &unplaced_map {
                Some(m) => (*m.get(v)?)?,
                None => v,
            };
            let v = (*heal_map.get(v)?)?;
            match &settled_map {
                Some(m) => *m.get(v)?,
                None => Some(v),
            }
        };
        let claim_edges = self
            .claims
            .as_ref()
            .expect("the run's claims are built above")
            .follow(healed_of);

        let (tags, hidden) = match part {
            Some(p) => (p.tags, p.hidden),
            None => (self.mesh_layer_tags(run_idx), false),
        };
        let base_material = if eff_slot != 0 {
            self.mats.dense(eff_slot)
        } else {
            kernel::NO_MATERIAL
        };

        // Non-manifold runs split into buildable open shells (rule 4: the
        // decomposition is reported, the geometry is never repaired).
        if let Some(pieces) = mesh_heal::split::split_non_manifold_mapped(
            &positions,
            &faces,
            &healed_labels,
            &healed_uvs,
            &healed_holes,
        ) {
            self.warnings.push(format!(
                "'{}' came in as {} separate piece{} because some of its edges \
                 are shared by more than two faces; the shape itself is unchanged",
                if name.is_empty() {
                    "unnamed mesh"
                } else {
                    &name
                },
                pieces.len(),
                if pieces.len() == 1 { "" } else { "s" },
            ));
            // A piece that closes on its own faces outward, as a whole mesh
            // that closes does (the mesh it came from could not tell: the
            // closed-shell test needs it whole) — a cavity a closed piece
            // encloses keeping its inward faces. A run Hew built keeps
            // every face as the file holds it, split or not.
            let claims = self
                .claims
                .as_ref()
                .expect("the run's claims are built above");
            let mut unfitted: Vec<usize> = Vec::new();
            let mut approximated: Vec<usize> = Vec::new();
            let (pieces, origins): (Vec<_>, Vec<_>) = pieces.into_iter().unzip();
            // Turning a piece over keeps its positions as they are.
            let pieces = if as_written {
                pieces
            } else {
                mesh_heal::split::orient_pieces_outward(pieces)
            };
            let recipes: Vec<MeshRecipe> = pieces
                .into_iter()
                .zip(origins)
                .map(|(piece, origins)| {
                    let paints = self.face_paints(
                        run_idx,
                        eff_slot,
                        bake,
                        &piece.positions,
                        &piece.faces,
                        &piece.face_materials,
                    );
                    let mut extra = claims.narrow(
                        &claim_edges,
                        &piece.positions,
                        &piece.faces,
                        &piece.face_holes,
                        Some(&origins),
                    );
                    extra.native = Some(as_written);
                    extra.key = key;
                    extra.hidden = hidden;
                    extra.face_back_materials = paints.back;
                    let (recipe, lost, approx) = recipe_from_arrays(
                        name.clone(),
                        piece.positions,
                        piece.faces,
                        paints.front,
                        paints.uvs,
                        piece.face_holes,
                        base_material,
                        tags.clone(),
                        extra,
                    );
                    unfitted.extend(lost.iter().map(|&i| piece.face_materials[i] as usize));
                    approximated.extend(approx.iter().map(|&i| piece.face_materials[i] as usize));
                    recipe
                })
                .collect();
            if !unfitted.is_empty() || !approximated.is_empty() {
                let loss = self.face_loss(run_idx, &name);
                loss.unfitted.extend(unfitted);
                loss.approximated.extend(approximated);
            }
            return recipes;
        }

        let paints = self.face_paints(run_idx, eff_slot, bake, &positions, &faces, &healed_labels);
        let mut extra = self
            .claims
            .as_ref()
            .expect("the run's claims are built above")
            .narrow(&claim_edges, &positions, &faces, &healed_holes, None);
        extra.native = Some(as_written);
        extra.key = key;
        extra.hidden = hidden;
        extra.face_back_materials = paints.back;
        let (recipe, lost, approx) = recipe_from_arrays(
            name,
            positions,
            faces,
            paints.front,
            paints.uvs,
            healed_holes,
            base_material,
            tags,
            extra,
        );
        if !lost.is_empty() || !approx.is_empty() {
            let loss = self.face_loss(run_idx, &recipe.name);
            loss.unfitted
                .extend(lost.iter().map(|&i| healed_labels[i] as usize));
            loss.approximated
                .extend(approx.iter().map(|&i| healed_labels[i] as usize));
        }
        vec![recipe]
    }

    /// The record of what run `run_idx`'s faces lost, named `name` where
    /// it is first needed.
    fn face_loss(&mut self, run_idx: usize, name: &str) -> &mut FaceLoss {
        self.face_losses.entry(run_idx).or_insert_with(|| FaceLoss {
            name: name.to_string(),
            ..FaceLoss::default()
        })
    }

    /// Report a mesh whose faces the heal pass all removed, once per
    /// geometry run. `partly` says other pieces of the run did build.
    fn note_vanished(&mut self, run_idx: usize, name: &str, partly: bool) {
        if !self.vanished_warned.insert(run_idx) {
            return;
        }
        let mesh = if name.is_empty() {
            "unnamed mesh"
        } else {
            name
        };
        let part = if partly { "Part of " } else { "" };
        self.warnings.push(format!(
            "{part}'{mesh}' was left out because none of its faces could be built"
        ));
    }

    /// Report the faces the heal removed as one outline drawn twice
    /// ([`mesh_heal::holes::join_rings_drawn_twice`]), as a hole drawn
    /// twice is reported (rule 4: never silent).
    fn note_rings_drawn_twice(&mut self, name: &str, twice: &mesh_heal::holes::RingsDrawnTwice) {
        let mesh = if name.is_empty() {
            "unnamed mesh"
        } else {
            name
        };
        if !twice.joined.is_empty() {
            let n = twice.joined.len();
            self.warnings.push(if n == 1 {
                format!(
                    "'{mesh}' had 1 face with one outline drawn twice, a hair apart, as both \
                     its outer edge and its hole; it covered nothing and was left out, and \
                     the faces on each side were joined"
                )
            } else {
                format!(
                    "'{mesh}' had {n} faces with one outline drawn twice, a hair apart, as \
                     both their outer edge and their hole; they covered nothing and were left \
                     out, and the faces on each side were joined"
                )
            });
        }
        if !twice.left_out.is_empty() {
            let n = twice.left_out.len();
            self.warnings.push(if n == 1 {
                format!(
                    "'{mesh}' had 1 face with one outline drawn twice, a hair apart, as both \
                     its outer edge and its hole; it was left out, so the shape may be open \
                     there"
                )
            } else {
                format!(
                    "'{mesh}' had {n} faces with one outline drawn twice, a hair apart, as \
                     both their outer edge and their hole; they were left out, so the shape \
                     may be open there"
                )
            });
        }
    }

    /// Report the `n` faces the heal left apart from points along their
    /// edges, the mesh having too many such points to join them all.
    fn note_not_joined(&mut self, name: &str, n: usize) {
        if n == 0 {
            return;
        }
        let mesh = if name.is_empty() {
            "unnamed mesh"
        } else {
            name
        };
        self.warnings.push(if n == 1 {
            format!(
                "'{mesh}' had 1 face that was not joined to every point along its edges \
                 because there are too many of them, so the shape may have gaps there"
            )
        } else {
            format!(
                "'{mesh}' had {n} faces that were not joined to every point along their \
                 edges because there are too many of them, so the shape may have gaps there"
            )
        });
    }

    /// Settle the healed faces whose hole loops overlap
    /// ([`mesh_heal::holes::resolve_overlapping_holes`]), which the kernel
    /// would refuse the whole mesh for: a hole drawn twice keeps one copy,
    /// and a face whose holes overlap otherwise is left out. Either is
    /// reported in a warning naming the mesh (rule 4: never silent). The
    /// arrays come back compacted, unchanged when nothing overlapped, with
    /// where each vertex went when they were compacted.
    #[allow(clippy::type_complexity)]
    fn settle_overlapping_holes(
        &mut self,
        name: &str,
        positions: Vec<Point3>,
        faces: Vec<Vec<usize>>,
        labels: Vec<u32>,
        uvs: Vec<Vec<[f64; 2]>>,
        mut holes: Vec<Vec<Vec<usize>>>,
    ) -> (
        Vec<Point3>,
        Vec<Vec<usize>>,
        Vec<u32>,
        Vec<Vec<[f64; 2]>>,
        Vec<Vec<Vec<usize>>>,
        Option<VertexMap>,
    ) {
        let out = mesh_heal::holes::resolve_overlapping_holes(&positions, &faces, &mut holes);
        if out.is_empty() {
            return (positions, faces, labels, uvs, holes, None);
        }
        let mesh = if name.is_empty() {
            "unnamed mesh"
        } else {
            name
        };
        let plural = |n: usize| if n == 1 { "" } else { "s" };
        if out.duplicates_dropped > 0 {
            let n = out.duplicates_dropped;
            self.warnings.push(format!(
                "'{mesh}' had {n} hole{} drawn twice, a hair apart, in the same face; \
                 the extra cop{} left out",
                plural(n),
                if n == 1 { "y was" } else { "ies were" },
            ));
        }
        if !out.faces_left_out.is_empty() {
            let n = out.faces_left_out.len();
            self.warnings.push(format!(
                "'{mesh}' had {n} face{} whose holes overlap each other; {} left out, \
                 so the shape may be open there",
                plural(n),
                if n == 1 { "it was" } else { "they were" },
            ));
        }
        let keep = |i: &usize| out.faces_left_out.binary_search(i).is_err();
        let faces: Vec<Vec<usize>> = faces
            .into_iter()
            .enumerate()
            .filter(|(i, _)| keep(i))
            .map(|(_, f)| f)
            .collect();
        let labels: Vec<u32> = labels
            .into_iter()
            .enumerate()
            .filter(|(i, _)| keep(i))
            .map(|(_, l)| l)
            .collect();
        let uvs: Vec<Vec<[f64; 2]>> = uvs
            .into_iter()
            .enumerate()
            .filter(|(i, _)| keep(i))
            .map(|(_, u)| u)
            .collect();
        let holes: Vec<Vec<Vec<usize>>> = holes
            .into_iter()
            .enumerate()
            .filter(|(i, _)| keep(i))
            .map(|(_, h)| h)
            .collect();
        let (positions, faces, holes, map) =
            mesh_heal::compact_unused_mapped(&positions, &faces, &holes);
        (positions, faces, labels, uvs, holes, Some(map))
    }

    /// Each healed face's paint, front and back, and its corner UVs, from
    /// the SketchUp face its label names. A face the heal turned over shows
    /// its SketchUp back in front: its paints swap, and its texture is
    /// placed as that side's. An unpainted front takes what the placement
    /// passes down (`base_material`), and a back painted like its front is
    /// no back paint at all.
    fn face_paints(
        &self,
        run_idx: usize,
        eff_slot: u16,
        bake: &Transform,
        positions: &[Point3],
        faces: &[Vec<usize>],
        labels: &[u32],
    ) -> FacePaints {
        let mesh = &self.model.geometry[run_idx].mesh;
        let inherited_run = self.inherited.runs.contains(&run_idx);
        let local = frame_inverse(bake).ok();
        // Under a mirroring bake a ring's winding turns over with it: the
        // side it winds counter-clockwise about is then the SketchUp face's
        // back.
        let mirrored = bake.determinant() < 0.0;
        let mut out = FacePaints::default();
        for (ring, &label) in faces.iter().zip(labels) {
            let f = &mesh.faces[label as usize];
            let source: Vec<Point3> = f
                .outer
                .iter()
                .map(|&vi| {
                    let v = mesh.vertices[vi as usize];
                    bake.apply_point(Point3::new(v[0], v[1], v[2]))
                })
                .collect();
            let healed: Vec<Point3> = ring.iter().map(|&i| positions[i]).collect();
            let turned = (newell(&healed).dot(newell(&source)) < 0.0) != mirrored;
            use skpwright::Side;
            let (front, back, side, other) = if turned {
                (f.back_material, f.front_material, Side::Back, Side::Front)
            } else {
                (f.front_material, f.back_material, Side::Front, Side::Back)
            };
            let slot = |s: Option<u16>| s.filter(|&s| s != 0);
            let (front, back) = (slot(front), slot(back));
            let dense = |s: Option<u16>| s.map_or(kernel::NO_MATERIAL, |s| self.mats.dense(s));
            out.front.push(dense(front));
            out.back.push(if back == front {
                kernel::NO_MATERIAL
            } else {
                dense(back)
            });
            // Corner UVs whenever the face's front shows a texture: its own
            // placement on that side, or SketchUp's identity placement. A
            // face has one frame in Hew, for both its sides: with no texture
            // in front, a textured back's placement is the face's.
            let tex_slot = front.unwrap_or(if eff_slot != 0 {
                eff_slot
            } else {
                self.frame_slot
            });
            // A face of a run Hew built with no material of its own holds
            // its position in the one nominal tile size, whatever paint a
            // placement lends; a face of such a run without a position had
            // no frame, and draws by Hew's own default under each paint.
            let inherited_here = inherited_run && front.is_none();
            let size_of = |slot| self.mats.applied_size_in(slot).unwrap_or((1.0, 1.0));
            // Beside a textured back, an unmoved front in such a run is one
            // that had no frame: the record is there for the back.
            let bare = inherited_here
                && back.is_some_and(|b| self.mats.is_textured(b))
                && f.texture.as_deref().is_some_and(|t| match side {
                    Side::Front => t.flags[0] == 0 && is_identity_placement(&t.front),
                    Side::Back => t.flags[1] == 0 && is_identity_placement(&t.back),
                });
            let shown = if self.mats.is_textured(tex_slot) && !bare {
                let size = if inherited_here {
                    crate::NOMINAL_TILE_IN
                } else {
                    size_of(tex_slot)
                };
                Some((side, size))
            } else {
                back.filter(|&b| self.mats.is_textured(b))
                    .map(|b| (other, size_of(b)))
            };
            let uvs = match (local, shown) {
                _ if inherited_here && f.texture.is_none() => Vec::new(),
                (Some(local), Some((side, size))) => match f.uv_xform(side, size) {
                    Some(x) => healed
                        .iter()
                        .map(|&p| {
                            let q = local.apply_point(p);
                            x.apply([q.x, q.y, q.z])
                        })
                        .collect(),
                    None => Vec::new(),
                },
                _ => Vec::new(),
            };
            // A back where Hew draws it with no frame needs none, and a
            // frame would move whatever paint shows in front.
            let uvs = match back.filter(|_| bare) {
                Some(b) if at_default_position(&healed, &uvs, size_of(b)) => Vec::new(),
                _ => uvs,
            };
            out.uvs.push(uvs);
        }
        if out.back.iter().all(|&b| b == kernel::NO_MATERIAL) {
            out.back.clear();
        }
        out
    }

    /// SketchUp's own dimensions and texts (not Hew's, which
    /// [`Converter::hew_annotations`] reads) as Hew annotations, each with
    /// its layer's tag and its origin; and how many were left in the file.
    /// What Hew places: a linear dimension whose frame is decoded (`variant`
    /// 0, 1 or 2) between anchors it can find, a text with a pushpin leader,
    /// a radius or diameter dimension on an arc. An anchor is a point, a
    /// vertex, an edge's midpoint, a point along an edge, or an arc's
    /// center, of the model's own geometry or of
    /// geometry placed exactly once (or named by its instance path). Each
    /// linear dimension measures along its axis, as SketchUp's does.
    #[allow(clippy::type_complexity)]
    fn sketchup_annotations(
        &self,
        places: &Placements<'_>,
    ) -> (
        Vec<(kernel::Annotation, Vec<Vec<String>>, AnnotationOrigin)>,
        usize,
    ) {
        let m = &*self.model;
        let ours = |o: Owner| self.dicts.hew_entry(o, "annotation").is_some();
        let p3 = |v: [f64; 3]| Point3::new(v[0], v[1], v[2]);
        let v3 = |v: [f64; 3]| Vec3::new(v[0], v[1], v[2]);
        let free = |point: Point3| kernel::Anchor { node: None, point };
        // The world pose of the list a record is in, and the layers of the
        // containers above it: the model's own (none), or a group's or
        // component's placed exactly once (a record in a definition placed
        // several times would need one annotation per placement, and is
        // left out). A record under a hidden container is left out too:
        // SketchUp shows it only while every container above it shows.
        let frame_of = |def_index: Option<usize>| -> Option<(Transform, &[u16])> {
            match def_index {
                None => Some((Transform::IDENTITY, &[][..])),
                Some(di) => {
                    let ri = m.geometry.iter().position(|r| r.def_index == Some(di))?;
                    let (layers, hidden) = places.only_chain(ri)?;
                    let pose = places.only_pose(ri)?;
                    (!hidden).then_some((pose, layers.as_slice()))
                }
            }
        };
        // A record's tags: its own layer first (what SketchUp shows for it,
        // and what a save back writes), then each container's above it,
        // so it hides with the group it is in the way the group's own
        // drawing does.
        let tags_through = |own: u16, chain: &[u16]| -> Vec<Vec<String>> {
            let mut tags = self.layer_tags(own);
            for &slot in chain {
                for t in self.layer_tags(slot) {
                    if !tags.contains(&t) {
                        tags.push(t);
                    }
                }
            }
            tags
        };
        // A free anchor is in its list's frame; an anchored one resolves
        // through its entity's own placement.
        // `own` is the geometry list of the record's own definition, which
        // settles an id that several lists hold (`Placements::locate`).
        let anchor_in =
            |frame: &Transform, a: &skpwright::Anchor, own: Option<usize>| -> Option<Point3> {
                match (a.kind, a.entity) {
                    (0 | 1, None) => Some(frame.apply_point(p3(a.point_m))),
                    _ => places.anchor(a, own),
                }
            };
        let mut out = Vec::new();
        let mut left = 0usize;
        for (i, d) in m.dimensions.iter().enumerate() {
            if ours(Owner::Dimension(i)) {
                continue;
            }
            let made = (|| {
                if d.hidden {
                    return None;
                }
                let (frame, chain) = frame_of(d.def_index)?;
                let own = m.geometry.iter().position(|r| r.def_index == d.def_index);
                let a = anchor_in(&frame, &d.start, own)?;
                let b = anchor_in(&frame, &d.end, own)?;
                let (along, offset, n) = dimension_geometry(
                    &frame,
                    d.variant,
                    v3(d.normal),
                    v3(d.x_axis),
                    b - a,
                    d.offset_m,
                )?;
                let b = a + along * (b - a).dot(along);
                Some((
                    kernel::Annotation::LinearDimension {
                        a: free(a),
                        b: free(b),
                        offset,
                        plane: Plane::from_point_normal(a, n).ok()?,
                        text_override: dimension_override(&d.text_override),
                    },
                    tags_through(d.layer, chain),
                ))
            })();
            match made {
                Some((a, tags)) => out.push((
                    a,
                    tags,
                    AnnotationOrigin::Dimension {
                        index: i,
                        pid: d.pid,
                    },
                )),
                None => left += 1,
            }
        }
        for (i, t) in m.texts.iter().enumerate() {
            if ours(Owner::Text(i)) {
                continue;
            }
            let made = (|| {
                // A screen text (kind 0 anchor, placed in the view) has no
                // place in the model.
                if t.hidden || t.anchor.kind == 0 {
                    return None;
                }
                let (frame, chain) = frame_of(t.def_index)?;
                Some((
                    kernel::Annotation::LeaderText {
                        anchor: free(anchor_in(&frame, &t.anchor, None)?),
                        offset: frame.apply_vector(v3(t.leader_offset)),
                        text: t.content.clone(),
                    },
                    tags_through(t.layer, chain),
                ))
            })();
            match made {
                Some((a, tags)) => out.push((
                    a,
                    tags,
                    AnnotationOrigin::Text {
                        index: i,
                        pid: t.pid,
                    },
                )),
                None => left += 1,
            }
        }
        for (i, r) in m.radial_dimensions.iter().enumerate() {
            if ours(Owner::RadialDimension(i)) {
                continue;
            }
            let made = (|| {
                if r.hidden {
                    return None;
                }
                let (_, chain) = frame_of(r.def_index)?;
                let (ri, world) = places.edge_list(r.def_index, r.edge?)?;
                let run = &m.geometry[ri];
                let e = run.mesh.edges.iter().find(|e| Some(e.pid) == r.edge)?;
                let arc = run.curves.get(e.curve? as usize)?.arc.as_ref()?;
                let c = world.apply_point(p3(arc.center_m));
                let xa = world.apply_vector(v3(arc.x_axis_m)).normalized().ok()?;
                let ya = world.apply_vector(v3(arc.y_axis_m)).normalized().ok()?;
                let n = world.apply_vector(v3(arc.normal)).normalized().ok()?;
                let radius = world.apply_vector(v3(arc.x_axis_m)).length() * arc.radius_m
                    / v3(arc.x_axis_m).length().max(f64::MIN_POSITIVE);
                let radial = xa * trig::cos(r.leader[0]) + ya * trig::sin(r.leader[0]);
                let a = kernel::Annotation::RadialDimension {
                    anchor: free(c + radial * radius),
                    kind: if r.diameter {
                        kernel::RadialKind::Diameter
                    } else {
                        kernel::RadialKind::Radius
                    },
                    curve: kernel::CapturedCurve {
                        center: c,
                        radius,
                        plane: Plane::from_point_normal(c, n).ok()?,
                    },
                    // The leader runs from the rim to its end, which lies at
                    // `radius - leader[1]` from the center (§10.12): outward
                    // when negative, inward otherwise, its length in inches
                    // as stored. Hew places the label at `anchor + leader_dir`,
                    // so the vector carries the length too.
                    leader_dir: radial * (-r.leader[1] / skpwright::INCH),
                    text_override: dimension_override(&r.text_override),
                };
                Some((a, tags_through(r.layer, chain)))
            })();
            match made {
                Some((a, tags)) => out.push((
                    a,
                    tags,
                    AnnotationOrigin::RadialDimension {
                        index: i,
                        pid: r.pid,
                    },
                )),
                None => left += 1,
            }
        }
        (out, left)
    }

    /// The images placed in a run, as instances of their image definitions
    /// (`image_def`): in the run's own frame, or carried `to_world` by the
    /// placement the run is reached through (a group's children are world
    /// nodes). Each keyed by its persistent id and tagged by its layer.
    fn image_children(&mut self, run_idx: usize, to_world: Option<&Transform>) -> Vec<ImportNode> {
        let images: Vec<skpwright::ImagePlacement> = self.model.geometry[run_idx].images.clone();
        let mut out = Vec::new();
        for im in images {
            let Some(def) = self.image_def(im.defref) else {
                if self.image_warned.insert(im.pid) {
                    self.warnings.push(format!(
                        "an image (id {}) has no picture to show and was left out; a save back \
                         over the file keeps it",
                        im.pid
                    ));
                }
                continue;
            };
            let local = pose_of(&matrix_of(&im.transform));
            let pose = match to_world {
                Some(w) => local.then(w),
                None => local,
            };
            // Only a pose given in the world is rebased later.
            if !transform_is_finite(&pose) || (to_world.is_some() && !self.rebases(&pose)) {
                self.unplaceable_placements.insert((None, im.pid));
                continue;
            }
            self.origin(
                Pl {
                    pid: im.pid,
                    at: None,
                },
                |pid| Origin::Image { pid },
            );
            out.push(ImportNode::Instance {
                def,
                pose,
                name: None,
                tags: self.layer_tags(im.layer),
                hidden: im.hidden,
                key: key_of(im.pid),
                material: None,
            });
        }
        out
    }

    /// The definition recipe for an image definition (by map index), built
    /// once: its face, painted with the picture.
    fn image_def(&mut self, defref: u32) -> Option<usize> {
        if let Some(&d) = self.image_defs.get(&defref) {
            return d;
        }
        let ri = self
            .model
            .geometry
            .iter()
            .position(|r| r.def_index == Some(defref as usize));
        let built = ri.and_then(|ri| {
            let name = self.def_name(ri);
            let key = self.synthetic_key();
            let meshes = self.mesh_recipes(
                ri,
                name.clone().unwrap_or_default(),
                0,
                &Transform::IDENTITY,
                Some(key),
            );
            if meshes.is_empty() {
                return None;
            }
            self.defs.push(DefRecipe {
                name,
                children: meshes.into_iter().map(ImportNode::Mesh).collect(),
                locked: false,
            });
            Some(self.defs.len() - 1)
        });
        self.image_defs.insert(defref, built);
        built
    }

    /// The dimensions and texts a Hew-written file carries, as the Hew
    /// annotations they were written from (SketchUp's own annotations are
    /// not read: a save back over the file keeps them as they are).
    /// Each with its record's layer's tag.
    #[allow(clippy::type_complexity)]
    fn hew_annotations(&self) -> (Vec<kernel::Annotation>, Vec<Vec<Vec<String>>>) {
        if !self.hew.written_by_hew {
            return (Vec::new(), Vec::new());
        }
        let m = &*self.model;
        let owners = (0..m.texts.len())
            .map(|i| (Owner::Text(i), m.texts[i].layer))
            .chain((0..m.dimensions.len()).map(|i| (Owner::Dimension(i), m.dimensions[i].layer)))
            .chain(
                (0..m.radial_dimensions.len())
                    .map(|i| (Owner::RadialDimension(i), m.radial_dimensions[i].layer)),
            );
        let (mut out, mut tags): (Vec<kernel::Annotation>, Vec<Vec<Vec<String>>>) = owners
            .filter_map(|(o, layer)| {
                let a = extras::decode_annotation(self.dicts.hew_entry(o, "annotation")?)?;
                Some((a, self.layer_tags(layer)))
            })
            .unzip();
        if let Some(Value::Array(rest)) = self.dicts.hew_entry(Owner::Model, "annotations") {
            for a in rest.iter().filter_map(extras::decode_annotation) {
                out.push(a);
                tags.push(Vec::new());
            }
        }
        (out, tags)
    }

    /// Record the origin of a placement's node, by its persistent id (no
    /// origin without one: the legacy byte-scan path).
    fn origin(&mut self, pl: Pl, f: impl FnOnce(u32) -> Origin) {
        if let Some(key) = self.key(pl) {
            self.provenance.nodes.push((key, f(pl.pid)));
            self.site_of_key(key, pl);
        }
    }

    /// Records where in the file the placement behind node key `key` sits,
    /// for a save back to find it by list and position.
    fn site_of_key(&mut self, key: u64, pl: Pl) {
        if let Some((list, pos)) = pl.at {
            self.provenance.sites.push((key, list, pos));
        }
    }

    fn synthetic_key(&mut self) -> u64 {
        let k = self.next_key;
        self.next_key += 1;
        k
    }

    /// The tag path a layer stands for: the path a Hew-written file
    /// recorded for it, else its folders' names followed by the layer name
    /// (the layer name alone when it is in no folder).
    fn tag_path(&self, layer: &str) -> Vec<String> {
        // A file Hew wrote with folders keeps the hierarchy in them: a
        // layer SketchUp moved between folders, or out of them, is where
        // it is now, whatever path was recorded. The recorded last
        // segment still names the tag (a layer's own name may carry a
        // suffix that kept it unique).
        let recorded = self.hew.tag_paths.get(layer);
        let in_folders = self.folders.layer_paths.get(layer);
        if self.hew.folders {
            let last = recorded
                .and_then(|p| p.last())
                .map_or_else(|| layer.to_string(), Clone::clone);
            let mut path = in_folders
                .map(|p| p[..p.len() - 1].to_vec())
                .unwrap_or_default();
            path.push(last);
            return path;
        }
        recorded
            .or(in_folders)
            .cloned()
            .unwrap_or_else(|| vec![layer.to_string()])
    }

    /// The tags the file's folders stand for. A folder is a tag when it
    /// hides (a hidden tag hides its subtree), holds no layer, or holds a
    /// layer a Hew-written file has no path for; a folder whose layers all
    /// came from Hew's own paths, or from the folders of a file Hew wrote
    /// with them, is already implied by those layers' paths.
    fn folder_tags(&self) -> Vec<ImportTag> {
        self.folders
            .preorder
            .iter()
            .zip(&self.folders.info)
            .filter(|(_, (hidden, layers))| {
                *hidden
                    || layers.is_empty()
                    || (!self.hew.folders
                        && layers.iter().any(|l| !self.hew.tag_paths.contains_key(l)))
            })
            .map(|(path, (hidden, _))| ImportTag {
                path: path.clone(),
                hidden: *hidden,
            })
            .collect()
    }

    /// The owner of the definition behind a geometry run.
    fn def_owner(&self, run_idx: usize) -> Option<Owner> {
        let di = self.model.geometry[run_idx].def_index?;
        self.model
            .definition_links
            .iter()
            .find(|&&(dr, _)| dr as usize == di)
            .map(|&(_, k)| Owner::Definition(k))
    }

    /// The sketch planes a Hew-written list recorded, `(origin, normal)`.
    fn sketch_planes(&self, owner: Owner) -> Vec<Plane> {
        let Some(Value::Array(items)) = self.dicts.hew_entry(owner, "sketch_planes") else {
            return Vec::new();
        };
        items
            .iter()
            .filter_map(|v| {
                let Value::Array(n) = v else { return None };
                let f: Vec<f64> = n
                    .iter()
                    .map(|x| match x {
                        Value::Double(d) if d.is_finite() => Some(*d),
                        _ => None,
                    })
                    .collect::<Option<_>>()?;
                let [ox, oy, oz, nx, ny, nz] = f.as_slice() else {
                    return None;
                };
                Plane::from_point_normal(Point3::new(*ox, *oy, *oz), Vec3::new(*nx, *ny, *nz)).ok()
            })
            .collect()
    }

    /// A Hew-written list's loose geometry back as the sketches it was
    /// drawn as: each edge goes to the first recorded plane holding both
    /// its ends, welded curves come back as curve chains (an arc's circle
    /// as a circle claim, a polygon's center from its curve's `hew`
    /// dictionary). A sketch whose edges all share one layer takes it as
    /// its tag (the layer a save back wrote for the sketch's first tag). An
    /// edge on no recorded plane is reported and left out.
    ///
    /// Also says whether the sketches hold the whole run, as far as this
    /// reading checks it: every edge on its sketch's plane, every face
    /// with an edge in some sketch, every face one some sketch can form
    /// (it owns every edge of the face's rings; an edge two sketches share
    /// goes to every owner its `sketches` entry names), and no face paint
    /// or texture placement and no edge paint or softening, which a sketch
    /// cannot carry. A face no sketch can form is lost and marks the file
    /// read in part. Not checked: the layer, hidden and shadow flags and
    /// attribute dictionaries of faces and edges, which a save back writes
    /// afresh.
    ///
    /// The sketches are in the list's own frame; `bake` is where the caller
    /// takes them, and only says which edges land too far off to keep
    /// ([`FARTHEST_LINE`]).
    fn run_sketches(
        &mut self,
        run_idx: usize,
        planes: &[Plane],
        def: Option<usize>,
        bake: &Transform,
    ) -> (Vec<ImportSketch>, bool) {
        let run = &self.model.geometry[run_idx];
        let mesh = &run.mesh;
        let at = |i: u32| {
            let v = mesh.vertices[i as usize];
            Point3::new(v[0], v[1], v[2])
        };
        const ON: f64 = 1e-7;
        // How far two chains' circles may differ and still be one curve.
        const JOIN_TOL: f64 = 1e-6;
        // The sketches the list records as still a foreign file's.
        let still_imported: BTreeSet<usize> = if self.hew.written_by_hew && self.hew.imported_marks
        {
            let owner = self.def_owner(run_idx).unwrap_or(Owner::Model);
            match self.dicts.hew_entry(owner, "imported_sketches") {
                Some(Value::Array(items)) => items
                    .iter()
                    .filter_map(|v| match v {
                        Value::Int(i) => usize::try_from(*i).ok(),
                        _ => None,
                    })
                    .collect(),
                _ => BTreeSet::new(),
            }
        } else {
            BTreeSet::new()
        };
        let mut out: Vec<ImportSketch> = planes
            .iter()
            .enumerate()
            .map(|(i, &plane)| ImportSketch {
                plane,
                def,
                group: None,
                segments: Vec::new(),
                curves: Vec::new(),
                filled: Vec::new(),
                tags: Vec::new(),
                imported: still_imported.contains(&i),
            })
            .collect();
        // The layers of each sketch's edges, parallel to `out`.
        let mut layers: Vec<BTreeSet<u16>> = vec![BTreeSet::new(); planes.len()];
        // The sketches with an edge no other sketch owns, and those with
        // any edge at all.
        let mut own_edge: Vec<bool> = vec![false; planes.len()];
        let mut any_edge: Vec<bool> = vec![false; planes.len()];
        // curve index -> (sketch, its segment indices)
        let mut chains: BTreeMap<(usize, u32), Vec<usize>> = BTreeMap::new();
        // Segments of edges on no curve that carry a join number:
        // `(sketch, number, segment)`.
        let mut lone: Vec<(usize, i32, usize)> = Vec::new();
        // Each edge's sketches, by its ends' vertex indices (sorted): an
        // edge two sketches share belongs to both.
        let mut edge_sketch: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
        let mut off = 0usize;
        let mut whole = true;
        let on = |pl: &Plane, p: Point3, q: Point3| {
            pl.signed_distance(p).abs() <= ON && pl.signed_distance(q).abs() <= ON
        };
        // The root list's hidden edges bounding no face are left out, as
        // `free_edge_sketches` leaves them: Hew writes none into a drawing,
        // so one here is the file's own, which a save back keeps.
        let on_face = run.def_index.is_none().then(|| face_edges(mesh));
        let mut hidden: Vec<(usize, usize)> = Vec::new();
        for (ei, e) in mesh.edges.iter().enumerate() {
            if e.hidden
                && on_face
                    .as_ref()
                    .is_some_and(|f| !f.contains(&(e.v0.min(e.v1), e.v0.max(e.v1))))
            {
                hidden.push((run_idx, ei));
                continue;
            }
            let (p, q) = (at(e.v0), at(e.v1));
            // As `free_edge_sketches`: an end that is not a number has no
            // place to be.
            if ![p, q].iter().all(|&v| point_is_finite(bake.apply_point(v))) {
                self.unplaceable_lines += 1;
                whole = false;
                continue;
            }
            if too_far(bake.apply_point(p)) || too_far(bake.apply_point(q)) {
                self.far_lines.insert((run_idx, ei));
                whole = false;
                continue;
            }
            if e.material.is_some_and(|m| m != 0) || e.soft || e.smooth {
                whole = false;
            }
            // The sketch the edge names, when the list recorded one per
            // edge (two sketches can share a plane); else the first plane
            // holding both its ends.
            // `sketches` names every owner of an edge two sketches share
            // (entries that are not integers or are out of range are
            // ignored one by one); without a usable one, `sketch`.
            let in_range = |v: &Value| match v {
                Value::Int(i) => usize::try_from(*i).ok().filter(|&i| i < planes.len()),
                _ => None,
            };
            let mut owners: Vec<usize> = Vec::new();
            if let Some(Value::Array(items)) =
                self.dicts.hew_entry(Owner::Edge(run_idx, ei), "sketches")
            {
                for i in items.iter().filter_map(in_range) {
                    if !owners.contains(&i) {
                        owners.push(i);
                    }
                }
            }
            if owners.is_empty()
                && let Some(i) = self
                    .dicts
                    .hew_entry(Owner::Edge(run_idx, ei), "sketch")
                    .and_then(in_range)
            {
                owners.push(i);
            }
            if owners.is_empty() {
                // Not inferred from the other sketches: the first plane
                // holding both its ends, as for any list that names none.
                let Some(si) = planes.iter().position(|pl| on(pl, p, q)) else {
                    off += 1;
                    continue;
                };
                owners.push(si);
            }
            let shared = owners.len() > 1;
            // The curves a lone edge belongs to, `(sketch, number)`: the
            // one-edge pieces of a curve the writer split (`one_curve`).
            let mut lone_numbers: Vec<(usize, i32)> = Vec::new();
            if e.curve.is_none()
                && self.hew.written_by_hew
                && let Some(Value::Array(items)) =
                    self.dicts.hew_entry(Owner::Edge(run_idx, ei), "one_curve")
            {
                for item in items {
                    if let Value::Array(pair) = item
                        && let [Value::Int(s), Value::Int(n)] = pair.as_slice()
                        && let Ok(s) = usize::try_from(*s)
                    {
                        lone_numbers.push((s, *n));
                    }
                }
            }
            for &si in &owners {
                // An edge naming a sketch whose plane it has left (an end
                // moved in SketchUp) cannot be drawn there.
                if !on(&planes[si], p, q) {
                    whole = false;
                }
                let seg = out[si].segments.len();
                out[si].segments.push([p, q]);
                edge_sketch
                    .entry((e.v0.min(e.v1), e.v0.max(e.v1)))
                    .or_default()
                    .push(si);
                // A shared edge is written with its first owner's layer: it
                // says nothing about the others, so it tags none.
                any_edge[si] = true;
                if !shared {
                    layers[si].insert(e.layer);
                    own_edge[si] = true;
                }
                if let Some(c) = e.curve {
                    chains.entry((si, c)).or_default().push(seg);
                } else if let Some(&(_, n)) = lone_numbers.iter().find(|&&(s, _)| s == si) {
                    lone.push((si, n, seg));
                }
            }
        }
        self.hidden_lines_left.extend(hidden);
        for (sk, layers) in out.iter_mut().zip(&layers) {
            if let (1, Some(&layer)) = (layers.len(), layers.first()) {
                sk.tags = self.layer_tags(layer);
            }
        }
        // A sketch with no edge of its own has no layer to read its tags
        // from: a run Hew built records them (`shared_sketch_tags`).
        // Entries that do not hold up are ignored.
        if self.hew.written_by_hew && self.run_built(run_idx) {
            let owner = self.def_owner(run_idx).unwrap_or(Owner::Model);
            if let Some(Value::Array(items)) = self.dicts.hew_entry(owner, "shared_sketch_tags") {
                let mut declared: Option<BTreeSet<Vec<String>>> = None;
                let mut done: BTreeSet<usize> = BTreeSet::new();
                for item in items {
                    let Value::Array(pair) = item else { continue };
                    let [Value::Int(i), Value::Array(paths)] = pair.as_slice() else {
                        continue;
                    };
                    let Some(si) = usize::try_from(*i).ok().filter(|&i| i < out.len()) else {
                        continue;
                    };
                    if own_edge[si] || !any_edge[si] || done.contains(&si) {
                        continue;
                    }
                    let Some(paths) = paths
                        .iter()
                        .map(extras::path_of)
                        .collect::<Option<Vec<_>>>()
                    else {
                        continue;
                    };
                    let declared = declared.get_or_insert_with(|| {
                        self.folder_tags()
                            .into_iter()
                            .map(|t| t.path)
                            .chain(
                                self.model
                                    .layers
                                    .iter()
                                    .skip(1)
                                    .filter(|l| !l.name.is_empty())
                                    .map(|l| self.tag_path(&l.name)),
                            )
                            .collect()
                    });
                    if paths.iter().all(|p| declared.contains(p)) {
                        out[si].tags = paths;
                        done.insert(si);
                    }
                }
            }
        }
        // Each chain: its sketch, segments, circle claim, join number and
        // plane normal.
        type Found = (
            usize,
            Vec<usize>,
            Option<CurveAnalytic>,
            Option<i32>,
            Option<[f64; 3]>,
        );
        let mut found: Vec<Found> = Vec::new();
        for ((si, c), members) in chains {
            let polygon = match self
                .dicts
                .hew_entry(Owner::Curve(run_idx, c as usize), "polygon")
            {
                Some(Value::Array(v)) => match v.as_slice() {
                    [
                        Value::Double(x),
                        Value::Double(y),
                        Value::Double(z),
                        Value::Double(r),
                    ] => Some(CurveAnalytic {
                        geom: CurveGeom {
                            center: Point3::new(*x, *y, *z),
                            radius: *r,
                        },
                        kind: SketchCurveKind::Polygon,
                    }),
                    _ => None,
                },
                _ => None,
            };
            let analytic = polygon.or_else(|| {
                let a = run.curves.get(c as usize)?.arc.as_ref()?;
                Some(CurveAnalytic {
                    geom: CurveGeom {
                        center: Point3::new(a.center_m[0], a.center_m[1], a.center_m[2]),
                        radius: a.radius_m,
                    },
                    kind: SketchCurveKind::Circle,
                })
            });
            let number = match self
                .dicts
                .hew_entry(Owner::Curve(run_idx, c as usize), "one_curve")
            {
                Some(Value::Int(n)) if self.hew.written_by_hew => Some(*n),
                _ => None,
            };
            let normal = run
                .curves
                .get(c as usize)
                .and_then(|c| c.arc.as_ref())
                .map(|a| a.normal);
            found.push((si, members, analytic, number, normal));
        }
        // Chains of one curve, which a `.skp` curve cannot hold together
        // and the writer welded one by one under one number: joined again
        // when they still lie on one circle (center, radius and plane), or,
        // for chains that are no circle, when they hold the same polygon
        // claim or none. The one-edge pieces carrying the number join the
        // curve too. A number whose chains do not agree is ignored.
        let mut groups: BTreeMap<(usize, i32), Vec<usize>> = BTreeMap::new();
        for (i, f) in found.iter().enumerate() {
            if let Some(n) = f.3 {
                groups.entry((f.0, n)).or_default().push(i);
            }
        }
        let mut joined_into: BTreeMap<usize, usize> = BTreeMap::new();
        let mut lone_into: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        // The lone segments of each (sketch, number), in order.
        let mut lone_by: BTreeMap<(usize, i32), Vec<usize>> = BTreeMap::new();
        for &(si, n, seg) in &lone {
            lone_by.entry((si, n)).or_default().push(seg);
        }
        for (&(si, n), ixs) in &groups {
            let first = &found[ixs[0]];
            let agree = ixs.iter().all(|&i| {
                let f = &found[i];
                match (first.2, f.2, first.4, f.4) {
                    (Some(a), Some(b), Some(na), Some(nb))
                        if a.kind == SketchCurveKind::Circle
                            && b.kind == SketchCurveKind::Circle =>
                    {
                        (a.geom.center - b.geom.center).length() <= JOIN_TOL
                            && (a.geom.radius - b.geom.radius).abs() <= JOIN_TOL
                            && (na[0] * nb[0] + na[1] * nb[1] + na[2] * nb[2]).abs() >= 1.0 - 1e-9
                    }
                    (None, None, _, _) => true,
                    (Some(a), Some(b), _, _)
                        if a.kind == SketchCurveKind::Polygon
                            && b.kind == SketchCurveKind::Polygon =>
                    {
                        (a.geom.center - b.geom.center).length() <= JOIN_TOL
                            && (a.geom.radius - b.geom.radius).abs() <= JOIN_TOL
                    }
                    _ => false,
                }
            });
            if agree {
                for &i in &ixs[1..] {
                    joined_into.insert(i, ixs[0]);
                }
                // A circle's pieces are all arcs: it has no lone edge.
                if first.2.is_none_or(|a| a.kind != SketchCurveKind::Circle) {
                    lone_into.insert(ixs[0], lone_by.remove(&(si, n)).unwrap_or_default());
                }
            }
        }
        // The chains joined into each chain, in order.
        let mut joined_from: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (&from, &to) in &joined_into {
            joined_from.entry(to).or_default().push(from);
        }
        for i in 0..found.len() {
            if joined_into.contains_key(&i) {
                continue;
            }
            let mut members = std::mem::take(&mut found[i].1);
            for from in joined_from.remove(&i).unwrap_or_default() {
                members.extend(std::mem::take(&mut found[from].1));
            }
            members.extend(lone_into.remove(&i).unwrap_or_default());
            out[found[i].0].curves.push((members, found[i].2));
        }
        // A curve that is lone edges alone.
        for ((si, n), members) in lone_by {
            if members.len() > 1 && !groups.contains_key(&(si, n)) {
                out[si].curves.push((members, None));
            }
        }
        // A face on the edges is a region the sketch filled (the writer
        // puts one on every region with a face, and none on a loop alone):
        // its outer ring goes to each sketch holding one of the ring's
        // edges, where the region it bounds keeps its face.
        // Each face must be one some sketch of the run can form: one that
        // owns every edge of its rings. A face none can form (a shared
        // edge whose second owner the file never recorded) is a face the
        // open lost, so the file counts as read in part at any level
        // ([`Converter::faces_lost`]).
        // The outer rings the file's faces have, for the hole check below.
        let face_rings: BTreeSet<Vec<u32>> =
            mesh.faces.iter().map(|f| ring_key(&f.outer)).collect();
        for f in &mesh.faces {
            if f.front_material.is_some_and(|m| m != 0)
                || f.back_material.is_some_and(|m| m != 0)
                || f.texture.is_some()
            {
                whole = false;
            }
            // The sketches owning every edge of a ring.
            let ring_owners = |ring: &[u32]| -> BTreeSet<usize> {
                let n = ring.len();
                let mut owners: Option<BTreeSet<usize>> = None;
                for k in 0..n {
                    let (a, b) = (ring[k], ring[(k + 1) % n]);
                    let here: BTreeSet<usize> = edge_sketch
                        .get(&(a.min(b), a.max(b)))
                        .map(|v| v.iter().copied().collect())
                        .unwrap_or_default();
                    owners = Some(match owners {
                        None => here,
                        Some(o) => o.intersection(&here).copied().collect(),
                    });
                }
                owners.unwrap_or_default()
            };
            let mut owners = ring_owners(&f.outer);
            for hole in &f.holes {
                let own = ring_owners(hole);
                let both: BTreeSet<usize> = owners.intersection(&own).copied().collect();
                if !both.is_empty() {
                    // The region's own hole.
                    owners = both;
                    continue;
                }
                // A hole that is the outer ring of another sketch's region
                // in the same plane counts when the file holds that
                // region's face (SketchUp merged the inner loop into the
                // outer face as a hole). Without the inner face the hole
                // is a real one the two fills would hide.
                let accepted = !owners.is_empty()
                    && !own.is_empty()
                    && face_rings.contains(&ring_key(hole))
                    && owners.iter().any(|&o| {
                        own.iter().any(|&s2| {
                            s2 != o
                                && (0..hole.len()).all(|k| {
                                    let (a, b) = (hole[k], hole[(k + 1) % hole.len()]);
                                    let (p, q) = (at(a), at(b));
                                    on(&planes[o], p, q) && on(&planes[s2], p, q)
                                })
                        })
                    });
                if !accepted {
                    owners.clear();
                    break;
                }
            }
            if owners.is_empty() {
                whole = false;
                self.faces_lost = true;
                continue;
            }
            let Some(ring) = f
                .outer
                .iter()
                .map(|&i| mesh.vertices.get(i as usize).map(|_| at(i)))
                .collect::<Option<Vec<Point3>>>()
            else {
                whole = false;
                continue;
            };
            for si in owners {
                out[si].filled.push(ring.clone());
            }
        }
        if off > 0 {
            self.warnings.push(format!(
                "{off} drawn edge{} lay on no recorded sketch plane and {} left out",
                if off == 1 { "" } else { "s" },
                if off == 1 { "was" } else { "were" },
            ));
        }
        out.retain(|s| !s.segments.is_empty());
        (out, whole && off == 0)
    }

    /// The lines drawn on a solid Hew wrote, from the list holding the
    /// solid's faces: the sketches its definition's `drawing` entry records,
    /// each with the edges that name it (`skp-export`'s `object_drawing_into`
    /// writes both), carried through `bake`. Also the edges read, which are
    /// then no drawing of the list's own. An edge naming a sketch whose
    /// plane it has left (an end moved in SketchUp) is not read: it is a
    /// line of the list like any other.
    fn object_drawing(
        &mut self,
        run_idx: usize,
        bake: &Transform,
    ) -> (Vec<ImportSketch>, BTreeSet<usize>) {
        let none = (Vec::new(), BTreeSet::new());
        if !self.hew.written_by_hew {
            return none;
        }
        let Some(Value::Array(items)) = self
            .def_owner(run_idx)
            .and_then(|o| self.dicts.hew_entry(o, "drawing"))
        else {
            return none;
        };
        let Some(drawn) = items
            .iter()
            .map(extras::drawn_sketch_of)
            .collect::<Option<Vec<_>>>()
        else {
            return none;
        };
        let mesh = &self.model.geometry[run_idx].mesh;
        let on_face = face_edges(mesh);
        let mut out: Vec<ImportSketch> = drawn
            .iter()
            .map(|d| ImportSketch {
                plane: d.plane,
                def: None,
                group: None,
                segments: Vec::new(),
                curves: d.curves.iter().map(|&c| (Vec::new(), c)).collect(),
                filled: d.filled.clone(),
                tags: d.tags.clone(),
                imported: d.imported,
            })
            .collect();
        // The layers of each sketch's edges that are no edge of the solid
        // and no other sketch's.
        let mut layers: Vec<BTreeSet<u16>> = vec![BTreeSet::new(); out.len()];
        let mut taken = BTreeSet::new();
        for (ei, e) in mesh.edges.iter().enumerate() {
            let Some(Value::Array(marks)) =
                self.dicts.hew_entry(Owner::Edge(run_idx, ei), "drawing")
            else {
                continue;
            };
            let solid = on_face.contains(&(e.v0.min(e.v1), e.v0.max(e.v1)));
            // (Hidden in SketchUp since: left out like any hidden line.)
            if e.hidden && !solid {
                continue;
            }
            let at = |i: u32| {
                let v = mesh.vertices[i as usize];
                Point3::new(v[0], v[1], v[2])
            };
            let (p, q) = (at(e.v0), at(e.v1));
            // One that is not a number, or too far off, is counted with the
            // list's own lines.
            if ![p, q].iter().all(|&v| {
                let v = bake.apply_point(v);
                point_is_finite(v) && !too_far(v)
            }) {
                continue;
            }
            let owners: Vec<(usize, i32)> = marks
                .as_chunks::<2>()
                .0
                .iter()
                .filter_map(|m| match m {
                    [Value::Int(si), Value::Int(c)] => {
                        let si = usize::try_from(*si).ok().filter(|&si| si < out.len())?;
                        let plane = &out[si].plane;
                        (on_plane(plane, p) && on_plane(plane, q)).then_some((si, *c))
                    }
                    _ => None,
                })
                .collect();
            for &(si, c) in &owners {
                let seg = out[si].segments.len();
                out[si].segments.push([p, q]);
                if let Some(curve) = usize::try_from(c)
                    .ok()
                    .and_then(|c| out[si].curves.get_mut(c))
                {
                    curve.0.push(seg);
                }
                taken.insert(ei);
            }
            if let [(si, _)] = owners.as_slice()
                && !solid
            {
                layers[*si].insert(e.layer);
            }
        }
        // An edge keeps one layer, the first tag's. Edges since put on
        // another one in SketchUp take the drawing with them.
        for (s, layers) in out.iter_mut().zip(&layers) {
            if let (1, Some(&layer)) = (layers.len(), layers.first()) {
                let now = self.layer_tags(layer);
                if now.first() != s.tags.first() {
                    s.tags = now;
                }
            }
            s.curves.retain(|(members, _)| !members.is_empty());
        }
        out.retain(|s| !s.segments.is_empty());
        if !out.iter_mut().all(|s| bake_sketch(s, bake)) {
            // (A placement with no inverse: read as the list's own lines.)
            return none;
        }
        (out, taken)
    }

    /// Build the claims of run `run_idx` under `bake` ([`RunClaims`]),
    /// unless the run last read was this one under this bake: a loose run
    /// is read piece by piece, each taking its own claims from the one
    /// index.
    fn ensure_claims(&mut self, run_idx: usize, bake: &Transform) {
        if self
            .claims
            .as_ref()
            .is_some_and(|c| c.run_idx == run_idx && c.bake == *bake)
        {
            return;
        }
        let run = &self.model.geometry[run_idx];
        let mesh = &run.mesh;
        let scale = uniform_scale(bake);
        let mut claims: Vec<Claim> = Vec::new();
        let flat = flat_joins(mesh);
        for e in &mesh.edges {
            // A hidden edge between two faces of one plane draws nothing in
            // SketchUp; soft, it draws nothing in Hew either and smooths no
            // shading there, the faces' normals being one.
            let hidden_flat = e.hidden && flat.contains(&(e.v0.min(e.v1), e.v0.max(e.v1)));
            if e.soft || e.smooth || hidden_flat {
                claims.push(Claim::Soft(e.v0, e.v1));
            }
            if let (Some(c), Some(s)) = (e.curve, scale)
                && let Some(a) = run.curves.get(c as usize).and_then(|c| c.arc.as_ref())
            {
                let center =
                    bake.apply_point(Point3::new(a.center_m[0], a.center_m[1], a.center_m[2]));
                claims.push(Claim::Curve(
                    e.v0,
                    e.v1,
                    CurveGeom {
                        center,
                        radius: a.radius_m * s,
                    },
                ));
            }
        }
        let mut surfaces: Vec<SurfaceRef> = Vec::new();
        if self.hew.written_by_hew
            && let Some(s) = scale
        {
            for fi in 0..mesh.faces.len() {
                let Some(SurfaceRef::Cylinder {
                    axis_point,
                    axis,
                    radius,
                }) = self
                    .dicts
                    .hew_entry(Owner::Face(run_idx, fi), "surface")
                    .and_then(extras::surface_of)
                else {
                    continue;
                };
                let Ok(axis) = bake.apply_vector(axis).normalized() else {
                    continue;
                };
                let surf = SurfaceRef::Cylinder {
                    axis_point: bake.apply_point(axis_point),
                    axis,
                    radius: radius * s,
                };
                if !surfaces.contains(&surf) {
                    surfaces.push(surf);
                }
            }
        }
        self.claims = Some(RunClaims {
            run_idx,
            bake: *bake,
            claims,
            surfaces,
        });
    }

    /// Every dictionary of the file, other than Hew's own, as Hew
    /// attributes on what it hangs on: the model, a definition (each of its
    /// material variants), a material, a layer, a placement (by its id).
    fn attributes(&self) -> Vec<(ImportAttrTarget, AttrDict)> {
        let mut out = Vec::new();
        for k in self.dicts.owners().collect::<Vec<_>>() {
            let (target, owner): (Vec<ImportAttrTarget>, Owner) = match extras::mapped(k) {
                Mapped::Model => (vec![ImportAttrTarget::Document], Owner::Model),
                Mapped::Definition(i) => (self.def_targets(i), Owner::Definition(i)),
                Mapped::Material(i) => {
                    let dense = self
                        .model
                        .material_links
                        .iter()
                        .find(|&&(_, idx)| idx == i)
                        .map(|&(slot, _)| self.mats.dense(slot))
                        .filter(|&d| d != kernel::NO_MATERIAL);
                    (
                        dense
                            .map(|d| ImportAttrTarget::Material(d as usize))
                            .into_iter()
                            .collect(),
                        Owner::Material(i),
                    )
                }
                Mapped::Layer(i) => {
                    let path = self
                        .model
                        .layers
                        .get(i)
                        .filter(|l| i > 0 && !l.name.is_empty())
                        .map(|l| self.tag_path(&l.name));
                    (
                        path.map(ImportAttrTarget::Tag).into_iter().collect(),
                        Owner::Layer(i),
                    )
                }
                Mapped::Instance(ri, pi) => {
                    let key = self
                        .model
                        .geometry
                        .get(ri)
                        .and_then(|r| r.placed.get(pi))
                        .and_then(|p| self.sites.key(p.pid, Some((ri, pi))));
                    // (Every copy of it, those given a key of their own too.)
                    let copies = key.and_then(|k| self.drawing_group_aliases.get(&k));
                    (
                        key.iter()
                            .chain(copies.into_iter().flatten())
                            .map(|&k| ImportAttrTarget::Node(k))
                            .collect(),
                        Owner::Instance(ri, pi),
                    )
                }
                Mapped::Guide | Mapped::Other => continue,
            };
            let mut dict = self.dicts.attrs(owner);
            if matches!(owner, Owner::Model) {
                // SketchUp's own model dictionaries (and the ones a writer
                // makes for every file) describe the file, not the user's
                // data; a save back to the file carries them from it.
                dict.retain(|name, _| !extras::sketchup_owned(name));
            }
            if dict.is_empty() {
                continue;
            }
            for t in target {
                out.push((t, dict.clone()));
            }
        }
        // The one attribute of Hew's own dictionary the document holds as
        // an attribute: a definition's mark as a linked set.
        if self.hew.written_by_hew {
            for i in 0..self.model.definitions.len() {
                if self.dicts.linked(Owner::Definition(i)) {
                    let mark = BTreeMap::from([(
                        kernel::LINKED_ATTR_KEY.to_string(),
                        kernel::AttrValue::Bool(true),
                    )]);
                    let dict = AttrDict::from([(kernel::HEW_ATTR_NS.to_string(), mark)]);
                    out.extend(self.def_targets(i).into_iter().map(|t| (t, dict.clone())));
                }
            }
        }
        out
    }

    /// The definitions the document gets for file definition `i`: each of
    /// its material variants.
    fn def_targets(&self, i: usize) -> Vec<ImportAttrTarget> {
        let map = self.model.definitions.get(i).and_then(|d| d.map_index);
        self.model
            .geometry
            .iter()
            .enumerate()
            .filter(|(_, r)| map.is_some() && r.def_index == map)
            .flat_map(|(ri, _)| self.run_variants.get(&ri).cloned().unwrap_or_default())
            .map(ImportAttrTarget::Def)
            .collect()
    }

    /// Tag paths for an entity on `slot`: the layer name as a single-segment
    /// path, for named non-default layers only (a slot linked to layer index 0
    /// is the default layer, whatever its number).
    fn layer_tags(&self, slot: u16) -> Vec<Vec<String>> {
        if slot == 0 {
            return Vec::new();
        }
        // A file links many slots to the one default layer (each component
        // definition carries its own copy of it): the link's layer index,
        // not the slot's number, says an entity is on the default layer.
        if self
            .model
            .layer_links
            .iter()
            .any(|&(s, i)| s == slot && i == 0)
        {
            return Vec::new();
        }
        self.model
            .layer_of(slot)
            .filter(|l| !l.name.is_empty())
            .map(|l| vec![self.tag_path(&l.name)])
            .unwrap_or_default()
    }

    /// Object-level tags for a run's mesh: Hew tags are per-object, `.skp`
    /// layers are per-face — when every face agrees on ONE non-default
    /// layer, carry it; mixed-layer meshes carry none.
    fn mesh_layer_tags(&self, run_idx: usize) -> Vec<Vec<String>> {
        let mesh = &self.model.geometry[run_idx].mesh;
        let slots: BTreeSet<u16> = mesh.faces.iter().map(|f| f.layer).collect();
        match (slots.len(), slots.first()) {
            (1, Some(&slot)) => self.layer_tags(slot),
            _ => Vec::new(),
        }
    }
}

/// The edges (vertex pairs, lower index first) where exactly two of the
/// mesh's faces meet on one plane, facing the same way.
/// How far a drafting line's end may sit off its sketch plane and still
/// be on it: the wander of a file's coordinates (SketchUp keeps inches to
/// about a nanometer; a long edge drifts further), a tenth of a micron,
/// far below anything drawn or shown. The kernel's own plane gate is a
/// nanometer (`tol::PLANE_DIST`), so an end this far off is set onto the
/// plane when the sketch is built (`onto`).
const DRAWING_ON_PLANE: f64 = 1e-7;

/// A plane holding the line `p`–`q`: the first axis plane that does (z,
/// then x, then y), else the vertical plane through the line. `None` for
/// a degenerate line.
/// A ring's vertices as one key whatever its start or direction.
fn ring_key(ring: &[u32]) -> Vec<u32> {
    let n = ring.len();
    let Some(start) = (0..n).min_by_key(|&i| ring[i]) else {
        return Vec::new();
    };
    let fwd: Vec<u32> = (0..n).map(|k| ring[(start + k) % n]).collect();
    let back: Vec<u32> = (0..n).map(|k| ring[(start + n - k) % n]).collect();
    fwd.min(back)
}

fn plane_through(p: Point3, q: Point3) -> Option<Plane> {
    let dir = (q - p).normalized().ok()?;
    for n in [
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    ] {
        // Both ends on the plane, as a distance (an angle test lets a long
        // edge drift off).
        if (q - p).dot(n).abs() <= DRAWING_ON_PLANE {
            return Plane::from_point_normal(p, n).ok();
        }
    }
    let n = dir.cross(Vec3::new(0.0, 0.0, 1.0)).normalized().ok()?;
    Plane::from_point_normal(p, signed_normal(n)).ok()
}

/// An inferred plane's normal with the one sign rule: taking the
/// components in the order z, x, y, the first whose magnitude is above
/// 0.001 is positive (a smaller one counts as zero). The same edges then
/// give the same plane in any order or direction, and the rule agrees
/// with the +z, +x, +y choice `plane_through` makes for axis planes.
fn signed_normal(n: Vec3) -> Vec3 {
    for c in [n.z, n.x, n.y] {
        if c.abs() > 0.001 {
            return if c < 0.0 { -n } else { n };
        }
    }
    n
}

/// Points in one fixed order: by x, then y, then z.
fn cmp_points(a: Point3, b: Point3) -> std::cmp::Ordering {
    a.x.total_cmp(&b.x)
        .then(a.y.total_cmp(&b.y))
        .then(a.z.total_cmp(&b.z))
}

/// The plane through a set of points that are coplanar, the same for the
/// points in any order: taken in [`cmp_points`] order, the plane through
/// the first, the farthest from it and the one farthest from their line;
/// when some point is off that plane by more than [`DRAWING_ON_PLANE`],
/// the least-squares plane instead (the caller checks the points against
/// whichever comes back). `None` when they are collinear (or fewer than
/// three).
fn fit_plane(pts: &[Point3]) -> Option<Plane> {
    let mut pts = pts.to_vec();
    pts.sort_by(|a, b| cmp_points(*a, *b));
    let a = *pts.first()?;
    let far = |p: &Point3| (*p - a).length();
    let b = *pts.iter().max_by(|x, y| far(x).total_cmp(&far(y)))?;
    let ab = (b - a).normalized().ok()?;
    let off = |p: &Point3| {
        let v = *p - a;
        (v - ab * v.dot(ab)).length()
    };
    let c = *pts.iter().max_by(|x, y| off(x).total_cmp(&off(y)))?;
    if off(&c) <= DRAWING_ON_PLANE {
        return None;
    }
    let n = ab.cross(c - a).normalized().ok()?;
    let plane = Plane::from_point_normal(a, signed_normal(n)).ok()?;
    if pts.iter().all(|&p| on_plane(&plane, p)) {
        return Some(plane);
    }
    least_squares_plane(&pts).or(Some(plane))
}

/// The plane through the centroid of `pts` that minimizes the squared
/// distances to them. `None` for collinear points.
fn least_squares_plane(pts: &[Point3]) -> Option<Plane> {
    let k = pts.len() as f64;
    let sum = pts.iter().fold(Vec3::new(0.0, 0.0, 0.0), |s, p| {
        s + Vec3::new(p.x, p.y, p.z)
    });
    let m = sum * (1.0 / k);
    let centroid = Point3::new(m.x, m.y, m.z);
    let (mut xx, mut xy, mut xz, mut yy, mut yz, mut zz) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for p in pts {
        let r = *p - centroid;
        xx += r.x * r.x;
        xy += r.x * r.y;
        xz += r.x * r.z;
        yy += r.y * r.y;
        yz += r.y * r.z;
        zz += r.z * r.z;
    }
    // The normal is the direction of least spread: solve with the axis
    // whose determinant is largest held at one.
    let (dx, dy, dz) = (yy * zz - yz * yz, xx * zz - xz * xz, xx * yy - xy * xy);
    let n = if dx >= dy && dx >= dz {
        Vec3::new(dx, xz * yz - xy * zz, xy * yz - xz * yy)
    } else if dy >= dz {
        Vec3::new(xz * yz - xy * zz, dy, xy * xz - yz * xx)
    } else {
        Vec3::new(xy * yz - xz * yy, xy * xz - yz * xx, dz)
    };
    let n = n.normalized().ok()?;
    Plane::from_point_normal(centroid, signed_normal(n)).ok()
}

/// `p` set onto `plane` along its normal.
fn onto(plane: &Plane, p: Point3) -> Point3 {
    p + plane.normal() * -plane.signed_distance(p)
}

/// The sketches a free-edge pass has made, found by plane instead of by a
/// scan over all of them. A sketch on an axis plane (normal exactly along
/// x, y or z) is kept by layer and cell of its offset along that axis, so
/// a lookup visits only the sketches whose offset is within
/// [`DRAWING_ON_PLANE`] of the points; any other sketch is kept in a short
/// list that is scanned. The answer is the same as a scan in creation
/// order: the first sketch of the layer holding every point.
#[derive(Default)]
struct SketchPlaneIndex {
    axis: [BTreeMap<(u16, i64), Vec<usize>>; 3],
    other: Vec<(usize, Plane, u16)>,
}

impl SketchPlaneIndex {
    const CELL: f64 = 1e-6;

    fn cell(c: f64) -> i64 {
        (c / Self::CELL).floor() as i64
    }

    /// The axis a plane's normal lies exactly along, and the plane's
    /// offset on it.
    fn axis_of(plane: &Plane) -> Option<(usize, f64)> {
        let n = plane.normal();
        let comps = [n.x, n.y, n.z];
        let a = (0..3).find(|&a| comps[a].abs() == 1.0)?;
        if (0..3).any(|b| b != a && comps[b] != 0.0) {
            return None;
        }
        let o = onto(plane, Point3::new(0.0, 0.0, 0.0));
        Some((a, [o.x, o.y, o.z][a]))
    }

    fn insert(&mut self, si: usize, plane: &Plane, layer: u16) {
        match Self::axis_of(plane) {
            Some((a, c)) => self.axis[a]
                .entry((layer, Self::cell(c)))
                .or_default()
                .push(si),
            None => self.other.push((si, *plane, layer)),
        }
    }

    /// The first sketch of `layer` (in creation order) with every point
    /// of `pts` on its plane.
    fn find(&self, planes: &[(Plane, u16)], layer: u16, pts: &[Point3]) -> Option<usize> {
        let mut best = self
            .other
            .iter()
            .find(|(_, pl, l)| *l == layer && pts.iter().all(|&p| on_plane(pl, p)))
            .map(|(si, _, _)| *si);
        for (a, map) in self.axis.iter().enumerate() {
            let coord = |p: &Point3| [p.x, p.y, p.z][a];
            let lo = pts.iter().map(coord).fold(f64::INFINITY, f64::min);
            let hi = pts.iter().map(coord).fold(f64::NEG_INFINITY, f64::max);
            // Offsets within the tolerance of every point.
            let (from, to) = (hi - DRAWING_ON_PLANE, lo + DRAWING_ON_PLANE);
            if from > to {
                continue;
            }
            for (_, sis) in map.range((layer, Self::cell(from))..=(layer, Self::cell(to))) {
                for &si in sis {
                    if best.is_none_or(|b| si < b)
                        && pts.iter().all(|&p| on_plane(&planes[si].0, p))
                    {
                        best = Some(si);
                    }
                }
            }
        }
        best
    }
}

/// Whether `p` lies on `plane` as drafting goes ([`DRAWING_ON_PLANE`]).
fn on_plane(plane: &Plane, p: Point3) -> bool {
    plane.signed_distance(p).abs() <= DRAWING_ON_PLANE
}

/// The farthest from the origin an end of a drawn line may be, meters:
/// 10,000 km, past any map coordinate.
const FARTHEST_LINE: f64 = 1e7;

fn too_far(p: Point3) -> bool {
    (p - Point3::ORIGIN).length() > FARTHEST_LINE
}

/// Carries a sketch read in a list's frame through `t`: its ends and
/// plane point as points, its normal as a normal (the inverse transpose,
/// so a stretched or sheared placement keeps the ends on the plane); a
/// circle claim keeps its radius scaled under a similarity, else it is
/// dropped. `false` when `t` has no inverse, the sketch untouched.
fn bake_sketch(s: &mut ImportSketch, t: &Transform) -> bool {
    let Ok(inv) = frame_inverse(t) else {
        return false;
    };
    // M⁻ᵀ·n over the row-major affine (M⁻¹[j][i] = a[4j + i]).
    let (a, n) = (inv.to_affine(), s.plane.normal());
    let normal = Vec3::new(
        a[0] * n.x + a[4] * n.y + a[8] * n.z,
        a[1] * n.x + a[5] * n.y + a[9] * n.z,
        a[2] * n.x + a[6] * n.y + a[10] * n.z,
    );
    let Ok(plane) = Plane::from_point_normal(t.apply_point(s.plane.point()), normal) else {
        return false;
    };
    s.plane = plane;
    for seg in &mut s.segments {
        seg[0] = t.apply_point(seg[0]);
        seg[1] = t.apply_point(seg[1]);
    }
    for p in s.filled.iter_mut().flatten() {
        *p = t.apply_point(*p);
    }
    let scale = uniform_scale(t);
    for (_, analytic) in &mut s.curves {
        *analytic = analytic.take().and_then(|mut a| {
            a.geom.center = t.apply_point(a.geom.center);
            a.geom.radius *= scale?;
            Some(a)
        });
    }
    true
}

fn flat_joins(mesh: &skpwright::Mesh) -> BTreeSet<(u32, u32)> {
    let mut users: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        for ring in std::iter::once(&f.outer).chain(f.holes.iter()) {
            for (i, &a) in ring.iter().enumerate() {
                let b = ring[(i + 1) % ring.len()];
                users.entry((a.min(b), a.max(b))).or_default().push(fi);
            }
        }
    }
    users
        .into_iter()
        .filter(|(_, fs)| {
            let [f, g] = fs.as_slice() else { return false };
            let (n, m) = (mesh.faces[*f].normal, mesh.faces[*g].normal);
            n[0] * m[0] + n[1] * m[1] + n[2] * m[2] > 1.0 - 1e-9
        })
        .map(|(k, _)| k)
        .collect()
}

/// Where the file's geometry lies in the world, for placing what anchors
/// to it: each placement's world pose by its instance path (the persistent
/// ids of the placing instances from the model down), each geometry run's
/// placements, and each vertex's and edge's run by persistent id.
struct Placements<'a> {
    model: &'a skpwright::Model,
    by_path: BTreeMap<Vec<u32>, (usize, Transform)>,
    of_run: BTreeMap<usize, Vec<Transform>>,
    /// Per placement of a run, in `of_run` order: the layers of every
    /// placement on the way down to it (nearest last), and whether any of
    /// them is hidden. What a record in the run inherits for its
    /// visibility: SketchUp shows an entity only while every container
    /// above it shows.
    chain_of_run: BTreeMap<usize, Vec<(Vec<u16>, bool)>>,
    vertex_runs: BTreeMap<u32, Vec<(usize, usize)>>,
    edge_runs: BTreeMap<u32, Vec<(usize, usize)>>,
    curve_runs: BTreeMap<u32, Vec<(usize, usize)>>,
}

impl<'a> Placements<'a> {
    fn of(cv: &Converter, tree: &[skpwright::Node], model: &'a skpwright::Model) -> Placements<'a> {
        let mut p = Placements {
            model,
            by_path: BTreeMap::new(),
            of_run: BTreeMap::new(),
            chain_of_run: BTreeMap::new(),
            vertex_runs: BTreeMap::new(),
            edge_runs: BTreeMap::new(),
            curve_runs: BTreeMap::new(),
        };
        let top: Vec<u32> = model
            .instances
            .iter()
            .filter(|i| {
                !model
                    .geometry
                    .iter()
                    .any(|r| r.start <= i.offset && i.offset < r.end)
            })
            .map(|i| i.pid)
            .collect();
        fn visit(
            cv: &Converter,
            node: &skpwright::Node,
            pid: u32,
            path: &mut Vec<u32>,
            layers: &mut Vec<u16>,
            hidden: bool,
            p: &mut Placements<'_>,
        ) {
            path.push(pid);
            layers.push(node.layer);
            let hidden = hidden || node.hidden;
            if let Some(ri) = node.run {
                let pose = pose_of(&node.world);
                p.by_path.insert(path.clone(), (ri, pose));
                p.of_run.entry(ri).or_default().push(pose);
                p.chain_of_run
                    .entry(ri)
                    .or_default()
                    .push((layers.clone(), hidden));
            }
            let kids: Vec<(&skpwright::Node, Pl)> = cv.children_with_pids(node).collect();
            for (c, cpl) in kids {
                visit(cv, c, cpl.pid, path, layers, hidden, p);
            }
            layers.pop();
            path.pop();
        }
        let mut path = Vec::new();
        let mut layers = Vec::new();
        for (node, pid) in tree.iter().zip(top) {
            visit(cv, node, pid, &mut path, &mut layers, false, &mut p);
        }
        for (ri, run) in model.geometry.iter().enumerate() {
            if run.def_index.is_none() {
                p.of_run.entry(ri).or_default().push(Transform::IDENTITY);
                p.chain_of_run
                    .entry(ri)
                    .or_default()
                    .push((Vec::new(), false));
            }
            for (vi, &pid) in run.mesh.vertex_pids.iter().enumerate() {
                if pid != 0 {
                    p.vertex_runs.entry(pid).or_default().push((ri, vi));
                }
            }
            for (ei, e) in run.mesh.edges.iter().enumerate() {
                if e.pid != 0 {
                    p.edge_runs.entry(e.pid).or_default().push((ri, ei));
                }
            }
            for (ci, c) in run.curves.iter().enumerate() {
                if c.pid != 0 {
                    p.curve_runs.entry(c.pid).or_default().push((ri, ci));
                }
            }
        }
        p
    }

    /// The one world pose of a run's geometry: the model's own, or a run
    /// placed exactly once.
    fn only_pose(&self, ri: usize) -> Option<Transform> {
        match self.of_run.get(&ri).map(Vec::as_slice) {
            Some([one]) => Some(*one),
            _ => None,
        }
    }

    /// The containers above a run placed exactly once: their layers, and
    /// whether one of them is hidden.
    fn only_chain(&self, ri: usize) -> Option<&(Vec<u16>, bool)> {
        match self.chain_of_run.get(&ri).map(Vec::as_slice) {
            Some([one]) => Some(one),
            _ => None,
        }
    }

    /// Where an entity of `runs` (by persistent id) lies, through `path`
    /// when the anchor names one, else through the one run holding it,
    /// placed once. A file can hold one id in several runs; with no path,
    /// the run that is the record's own list (`own`) is the one, as
    /// SketchUp resolves it, when it holds the id once. When it does not,
    /// the anchor stays unresolved.
    fn locate(
        &self,
        runs: Option<&Vec<(usize, usize)>>,
        path: &[u32],
        own: Option<usize>,
    ) -> Option<(usize, usize, Transform)> {
        let runs = runs?;
        if !path.is_empty() {
            if let Some(&(ri, pose)) = self.by_path.get(path)
                && let Some(&(_, k)) = runs.iter().find(|&&(r, _)| r == ri)
            {
                return Some((ri, k, pose));
            }
            // A path followed only part of the way (a step the file lost):
            // the one placement below it holding the entity, as a writer
            // looks for it; else the one run holding it, as with no path.
            let mut below = self
                .by_path
                .iter()
                .filter(|(k, _)| k.len() > path.len() && k.starts_with(path))
                .filter_map(|(_, &(ri, pose))| {
                    runs.iter()
                        .find(|&&(r, _)| r == ri)
                        .map(|&(_, k)| (ri, k, pose))
                });
            if let (Some(hit), None) = (below.next(), below.next()) {
                return Some(hit);
            }
        }
        match runs.as_slice() {
            [(ri, k)] => Some((*ri, *k, self.only_pose(*ri)?)),
            several => {
                let own = own?;
                let mut here = several.iter().filter(|&&(r, _)| r == own);
                match (here.next(), here.next()) {
                    (Some(&(ri, k)), None) => Some((ri, k, self.only_pose(ri)?)),
                    _ => None,
                }
            }
        }
    }

    /// An anchor's world point: a free point (kind 0 or 1, among the
    /// model's own entities), a vertex (kind 2), an edge's midpoint (kind
    /// 4), a point along an edge at its parameter (kind 5), where the lines
    /// of two edges meet (kind 9), or an arc's center (kind 10).
    fn anchor(&self, a: &skpwright::Anchor, own: Option<usize>) -> Option<Point3> {
        let p3 = |v: [f64; 3]| Point3::new(v[0], v[1], v[2]);
        match (a.kind, a.entity) {
            (0 | 1, None) => Some(p3(a.point_m)),
            (2, Some(e)) => {
                let (ri, vi, pose) = self.locate(self.vertex_runs.get(&e), &a.path, own)?;
                Some(pose.apply_point(p3(self.vertex(ri, vi)?)))
            }
            (4, Some(e)) => {
                let (ri, ei, pose) = self.locate(self.edge_runs.get(&e), &a.path, own)?;
                let (p, q) = self.edge_ends(ri, ei)?;
                Some(pose.apply_point(p + (q - p) * 0.5))
            }
            (5, Some(e)) => {
                let (ri, ei, pose) = self.locate(self.edge_runs.get(&e), &a.path, own)?;
                let (p, q) = self.edge_ends(ri, ei)?;
                let t = a.point_m[0];
                Some(pose.apply_point(p + (q - p) * t))
            }
            (9, Some(e)) => {
                let line = |e: u32, path: &[u32]| -> Option<(Point3, Vec3)> {
                    let (ri, ei, pose) = self.locate(self.edge_runs.get(&e), path, own)?;
                    let (p, q) = self.edge_ends(ri, ei)?;
                    let (p, q) = (pose.apply_point(p), pose.apply_point(q));
                    Some((p, q - p))
                };
                let (p, u) = line(e, &a.path)?;
                let (q, v) = line(a.second?, &a.second_path)?;
                // The closest points of the two lines, met halfway (they
                // cross, so they coincide but for rounding).
                let w = p - q;
                let (uu, uv, vv) = (u.dot(u), u.dot(v), v.dot(v));
                let den = uu * vv - uv * uv;
                if den <= 1e-12 * uu * vv {
                    return None;
                }
                let s = (uv * v.dot(w) - vv * u.dot(w)) / den;
                let t = (uu * v.dot(w) - uv * u.dot(w)) / den;
                let (a, b) = (p + u * s, q + v * t);
                Some(a + (b - a) * 0.5)
            }
            (10, Some(e)) => {
                let (ri, ci, pose) = self.locate(self.curve_runs.get(&e), &a.path, own)?;
                let arc = self.model.geometry.get(ri)?.curves.get(ci)?.arc.as_ref()?;
                Some(pose.apply_point(p3(arc.center_m)))
            }
            _ => None,
        }
    }

    /// The run and world pose of the list a radial dimension's edge is in.
    fn edge_list(&self, def_index: Option<usize>, edge: u32) -> Option<(usize, Transform)> {
        let (ri, _, pose) = self.locate(self.edge_runs.get(&edge), &[], None)?;
        let _ = def_index;
        Some((ri, pose))
    }

    fn vertex(&self, ri: usize, vi: usize) -> Option<[f64; 3]> {
        self.model.geometry.get(ri)?.mesh.vertices.get(vi).copied()
    }

    fn edge_ends(&self, ri: usize, ei: usize) -> Option<(Point3, Point3)> {
        let mesh = &self.model.geometry.get(ri)?.mesh;
        let e = mesh.edges.get(ei)?;
        let p = |v: u32| {
            mesh.vertices
                .get(v as usize)
                .map(|v| Point3::new(v[0], v[1], v[2]))
        };
        Some((p(e.v0)?, p(e.v1)?))
    }
}

/// [`Converter::face_paints`]: front and back paint per face (dense, or
/// `NO_MATERIAL`; `back` empty when no face has one) and corner UVs.
#[derive(Default)]
struct FacePaints {
    front: Vec<u32>,
    back: Vec<u32>,
    uvs: Vec<Vec<[f64; 2]>>,
}

/// A ring's Newell normal (unnormalized): which way it winds.
fn newell(ring: &[Point3]) -> Vec3 {
    let mut n = Vec3::new(0.0, 0.0, 0.0);
    for (i, a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        n = n + Vec3::new(
            (a.y - b.y) * (a.z + b.z),
            (a.z - b.z) * (a.x + b.x),
            (a.x - b.x) * (a.y + b.y),
        );
    }
    n
}

/// What a run says about its edges beyond faces, under one bake: soft and
/// smooth edges, welded arcs, and (in a Hew-written file) the cylinders its
/// faces are facets of. Built once per run ([`Converter::ensure_claims`]).
/// A claim names its edge by the run's two vertices, so each mesh read
/// from the run follows those vertices through its heal
/// ([`RunClaims::follow`]) and takes only the claims on edges it holds
/// ([`RunClaims::narrow`]): a run read as many pieces (its loose geometry
/// by layer, a non-manifold run split apart) hands each piece its own, and
/// never a claim on another piece's edge that lies near one of its own.
struct RunClaims {
    run_idx: usize,
    bake: Transform,
    claims: Vec<Claim>,
    surfaces: Vec<SurfaceRef>,
}

/// One edge claim, by the run's vertex indexes.
enum Claim {
    Soft(u32, u32),
    Curve(u32, u32, CurveGeom),
}

impl Claim {
    fn ends(&self) -> (u32, u32) {
        match self {
            Claim::Soft(a, b) | Claim::Curve(a, b, _) => (*a, *b),
        }
    }
}

/// A heal's claims by the edge they name: the two healed vertices (lower
/// index first) the claim's two source vertices became, to the claims'
/// indexes in [`RunClaims::claims`], in the run's order.
type ClaimEdges = BTreeMap<(usize, usize), Vec<u32>>;

impl RunClaims {
    /// Each claim by the healed edge it names: its two source vertices
    /// followed through the heal by `healed_of` (`None` for a vertex the
    /// heal did not keep). A claim whose two vertices became one, or one
    /// that lost a vertex, names no edge.
    fn follow(&self, healed_of: impl Fn(u32) -> Option<usize>) -> ClaimEdges {
        let mut out = ClaimEdges::new();
        for (ci, c) in self.claims.iter().enumerate() {
            let (a, b) = c.ends();
            let (Some(a), Some(b)) = (healed_of(a), healed_of(b)) else {
                continue;
            };
            if a != b {
                out.entry((a.min(b), a.max(b))).or_default().push(ci as u32);
            }
        }
        out
    }

    /// The claims on the edges of one piece of the heal (`positions`, the
    /// rings of `faces` and `holes`), in the run's order, as the kernel
    /// adopts them, each at the piece's own positions of its two vertices.
    /// `origins` names the healed vertex each of the piece's positions
    /// came from (a split piece's), `None` when the piece is the whole
    /// heal.
    fn narrow(
        &self,
        edges: &ClaimEdges,
        positions: &[Point3],
        faces: &[Vec<usize>],
        holes: &[Vec<Vec<usize>>],
        origins: Option<&[usize]>,
    ) -> MeshExtra {
        let healed = |v: usize| origins.map_or(v, |o| o[v]);
        let mut found: BTreeMap<u32, (usize, usize)> = BTreeMap::new();
        if !edges.is_empty() {
            for ring in faces.iter().chain(holes.iter().flatten()) {
                for k in 0..ring.len() {
                    let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
                    let (ha, hb) = (healed(a), healed(b));
                    for &ci in edges.get(&(ha.min(hb), ha.max(hb))).into_iter().flatten() {
                        found.entry(ci).or_insert((a, b));
                    }
                }
            }
        }
        let mut extra = MeshExtra::default();
        for (ci, (a, b)) in found {
            let ends = [positions[a], positions[b]];
            match &self.claims[ci as usize] {
                Claim::Soft(..) => extra.soft_edges.push(ends),
                Claim::Curve(_, _, g) => extra.edge_curves.push((ends, *g)),
            }
        }
        extra.surfaces = self.surfaces.clone();
        extra
    }
}

/// Some of a loose run's faces, read as a mesh of their own: the face
/// indices, the tags they take, and whether the mesh is hidden.
struct LoosePart<'a> {
    faces: &'a BTreeSet<usize>,
    tags: Vec<Vec<String>>,
    hidden: bool,
}

/// The edges that bound a face of `mesh`, by their ends' vertex indices
/// (sorted).
fn face_edges(mesh: &skpwright::Mesh) -> BTreeSet<(u32, u32)> {
    let mut out = BTreeSet::new();
    for f in &mesh.faces {
        for ring in std::iter::once(&f.outer).chain(f.holes.iter()) {
            for k in 0..ring.len() {
                let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
                out.insert((a.min(b), a.max(b)));
            }
        }
    }
    out
}

/// A loose mesh's faces by (layer, hidden): each connected piece (faces
/// sharing a vertex) goes under its layer — `None` when its faces mix
/// layers — and whether every one of its faces is hidden. `None` when the
/// whole mesh is one visible kind, and is read whole.
#[allow(clippy::type_complexity)]
fn loose_pieces(mesh: &skpwright::Mesh) -> Option<BTreeMap<(Option<u16>, bool), BTreeSet<usize>>> {
    // Union-find over vertices, joined through each face's rings.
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
    // Each piece: its one layer (or none) and whether all of it is hidden.
    let mut pieces: BTreeMap<usize, (Option<u16>, bool, Vec<usize>)> = BTreeMap::new();
    for (i, f) in mesh.faces.iter().enumerate() {
        let Some(&v) = f.outer.first() else { continue };
        let root = find(&mut parent, v as usize);
        let p = pieces
            .entry(root)
            .or_insert((Some(f.layer), true, Vec::new()));
        if p.0 != Some(f.layer) {
            p.0 = None;
        }
        p.1 &= f.hidden;
        p.2.push(i);
    }
    let mut out: BTreeMap<(Option<u16>, bool), BTreeSet<usize>> = BTreeMap::new();
    for (layer, hidden, faces) in pieces.into_values() {
        out.entry((layer, hidden)).or_default().extend(faces);
    }
    let whole = out.len() == 1 && out.keys().next().is_some_and(|&(_, hidden)| !hidden);
    (!whole).then_some(out)
}

/// Whether a placement matrix is the identity: a side nobody positioned.
fn is_identity_placement(k: &[f64; 9]) -> bool {
    const ID: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    k.iter().zip(ID).all(|(a, b)| (a - b).abs() <= 1e-9)
}

/// Whether `uvs` are where Hew draws a texture of tile size `size_in`
/// (inches) on the face `ring` when the face has no frame: by the texture
/// axes a solid just read from a file has, the model's own.
fn at_default_position(ring: &[Point3], uvs: &[[f64; 2]], size_in: (f64, f64)) -> bool {
    let n = newell(ring);
    let len = n.length();
    if uvs.is_empty() || uvs.len() != ring.len() || len == 0.0 {
        return false;
    }
    let own = kernel::TextureAxes::default().projection(n * (1.0 / len));
    let size = [size_in.0 * 0.0254, size_in.1 * 0.0254];
    ring.iter().zip(uvs).all(|(&p, uv)| {
        let want = own.uv(p, size);
        (uv[0] - want[0]).abs() < 1e-6 && (uv[1] - want[1]).abs() < 1e-6
    })
}

/// Healed (or split-piece) parallel arrays -> a `MeshRecipe`, fitting the
/// per-face affine UV frames from the corner UVs (same as dae-import).
/// Beside it, the faces (by index) that had corner UVs no affine frame
/// fits, which take the default placement.
#[allow(clippy::too_many_arguments)]
fn recipe_from_arrays(
    name: String,
    positions: Vec<Point3>,
    faces: Vec<Vec<usize>>,
    face_materials: Vec<u32>,
    corner_uvs: Vec<Vec<[f64; 2]>>,
    face_holes: Vec<Vec<Vec<usize>>>,
    base_material: u32,
    tags: Vec<Vec<String>>,
    extra: MeshExtra,
) -> (MeshRecipe, Vec<usize>, Vec<usize>) {
    let mut unfitted = Vec::new();
    let mut approximated = Vec::new();
    let face_uv_frames: Vec<Option<UvFrame>> = faces
        .iter()
        .zip(corner_uvs.iter())
        .enumerate()
        .map(|(i, (face, uvs))| {
            if uvs.len() == face.len() && uvs.len() >= 3 {
                let corner_pos: Vec<Point3> = face.iter().map(|&vi| positions[vi]).collect();
                match fit_uv_frame_approx(&corner_pos, uvs) {
                    Some((frame, residual)) => {
                        if residual > UV_AFFINE_RESIDUAL_TOL {
                            approximated.push(i);
                        }
                        Some(frame)
                    }
                    None => {
                        unfitted.push(i);
                        None
                    }
                }
            } else {
                None
            }
        })
        .collect();
    let recipe = MeshRecipe {
        name,
        positions,
        faces,
        face_materials,
        face_uv_frames,
        face_holes,
        base_material,
        tags,
        extra,
    };
    (recipe, unfitted, approximated)
}

fn point_is_finite(p: Point3) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.z.is_finite()
}

fn transform_is_finite(t: &Transform) -> bool {
    t.to_affine().iter().all(|v| v.is_finite())
}

/// Whether every value a [`CameraState`] takes from the file as it stands
/// is a number. (The others are filtered where they are read.)
fn camera_is_finite(c: &skpwright::Camera) -> bool {
    c.eye_m
        .iter()
        .chain(&c.target_m)
        .chain(&c.up)
        .chain([&c.fov_deg])
        .all(|v| v.is_finite())
}

/// The uniform scale of a similarity transform (rotation, reflection,
/// uniform scale, translation), or `None` for any other: circle claims map
/// only under a similarity.
fn uniform_scale(t: &Transform) -> Option<f64> {
    let a = t.to_affine();
    let col = |c: usize| Vec3::new(a[c], a[4 + c], a[8 + c]);
    let (x, y, z) = (col(0), col(1), col(2));
    let s = x.length();
    let tol = 1e-9 * s.max(1.0);
    let similar = s > 0.0
        && (y.length() - s).abs() <= tol
        && (z.length() - s).abs() <= tol
        && x.dot(y).abs() <= tol * s
        && y.dot(z).abs() <= tol * s
        && z.dot(x).abs() <= tol * s;
    similar.then_some(s)
}

/// A placement's 13-f64 transform (§4e: the 3×3 by rows, then the
/// translation in inches) as a row-major 4×4 in metres.
fn matrix_of(t: &[f64; 13]) -> [f64; 16] {
    [
        t[0],
        t[1],
        t[2],
        t[9] / skpwright::INCH,
        t[3],
        t[4],
        t[5],
        t[10] / skpwright::INCH,
        t[6],
        t[7],
        t[8],
        t[11] / skpwright::INCH,
        0.0,
        0.0,
        0.0,
        1.0,
    ]
}

/// A composed row-major 4×4 world matrix (metres) -> kernel `Transform`:
/// its first 12 entries are exactly `from_affine`'s row-major 3×4 layout.
fn pose_of(world: &[f64; 16]) -> Transform {
    let rows: [f64; 12] = world[0..12].try_into().expect("4x4 has 12 affine entries");
    Transform::from_affine(&rows)
}

/// The inverse of a pose the reader maps back through: a definition's
/// world placement, a bake, a dimension's frame.
///
/// [`Transform::inverse`] calls a determinant under 1e-12 singular, a floor
/// that also keeps an edit from shrinking a solid past what a file can
/// reopen. A SketchUp file's nested placements compose: two components at
/// scale 0.001 give a world pose of determinant 1e-18 whose contents the
/// file already holds at their own scale. Such a pose is inverted with its
/// overall size factored out: scaled so its longest axis has unit length,
/// inverted there under the same floor, and scaled back. A pose with no
/// volume at that size (an axis flattened to nothing, collinear axes) or
/// with a non-finite entry stays singular.
fn frame_inverse(t: &Transform) -> Result<Transform, kernel::TransformError> {
    let a = t.to_affine();
    if a.iter().any(|v| !v.is_finite()) {
        return Err(kernel::TransformError::Singular);
    }
    if let Ok(inv) = t.inverse() {
        return Ok(inv);
    }
    let longest = (0..3)
        .map(|j| Vec3::new(a[j], a[4 + j], a[8 + j]).length())
        .fold(0.0, f64::max);
    if !(longest.is_normal() && longest < 1.0) {
        return Err(kernel::TransformError::Singular);
    }
    // t = n then (scale by `longest`), with n's longest axis of unit length.
    let n = t.then(&Transform::uniform_scale(1.0 / longest));
    let inv = Transform::uniform_scale(1.0 / longest).then(&n.inverse()?);
    if inv.to_affine().iter().any(|v| !v.is_finite()) {
        return Err(kernel::TransformError::Singular);
    }
    Ok(inv)
}

/// A placement whose [`conditioning`] is at least this (a uniform scale of
/// 1e-3) rebases its nested placements without choosing another one to
/// rebase through: at 1e-3 a world coordinate a kilometre out rounds to
/// under a nanometre locally.
const WELL_CONDITIONED: f64 = 1e-3;

/// How much better than a poorly conditioned placement another must be to
/// rebase through instead: rotations of one scale, which differ in the
/// last bits, never reorder.
const CONDITIONING_MARGIN: f64 = 2.0;

/// How well a pose rebases through its inverse: √3 over the Frobenius
/// norm of its inverse's linear part, which is the scale of a uniform
/// scale and lies between the smallest scale and √3 times it. 0 for a
/// pose [`frame_inverse`] refuses.
fn conditioning(t: &Transform) -> f64 {
    let Ok(inv) = frame_inverse(t) else {
        return 0.0;
    };
    let a = inv.to_affine();
    let norm = [0, 1, 2, 4, 5, 6, 8, 9, 10]
        .iter()
        .map(|&i| a[i] * a[i])
        .sum::<f64>()
        .sqrt();
    if norm.is_normal() {
        3f64.sqrt() / norm
    } else {
        0.0
    }
}

/// Rebase a converted subtree's ABSOLUTE poses into a definition's local
/// frame (`inv` = the definition placement's inverse world pose). Instances
/// compose; groups carry no transform, so they recurse. Meshes are
/// def-local already: a component's own geometry is, and a SketchUp
/// GROUP's own (`group_node`) bakes straight into the frame of the
/// definition it converts under.
fn rebase_to_local(node: &mut ImportNode, inv: &Transform) {
    match node {
        ImportNode::Instance { pose, .. } => *pose = pose.then(inv),
        ImportNode::Group { children, .. } => {
            for c in children {
                rebase_to_local(c, inv);
            }
        }
        ImportNode::Mesh(_) => {}
    }
}

/// The importer key of a placed object: its persistent id, the identity a
/// scene's hidden-entity list names. 0 means the reader could not resolve
/// one (the 2017 legacy byte-scan path), and such a node carries no key.
fn key_of(pid: u32) -> Option<u64> {
    (pid != 0).then_some(u64::from(pid))
}

/// The part of a style Hew shows (`kernel::ViewStyle`): the backdrop
/// and whether the model axes are drawn.
/// The model's coordinate reference system, field for field. The file's
/// unknown trailing records are not carried: a save back keeps them from
/// the file itself.
fn geo_of(c: &skpwright::Crs) -> kernel::GeoReference {
    kernel::GeoReference {
        name: c.name.clone(),
        description: c.description.clone(),
        easting: c.eastings,
        northing: c.northings,
        height: c.height,
        x_axis: c.x_axis,
        scale: c.scale,
        geodetic_datum: c.geodetic_datum.clone(),
        vertical_datum: c.vertical_datum.clone(),
        map_projection: c.map_projection.clone(),
        map_zone: c.map_zone.clone(),
        map_unit: c.map_unit.clone(),
        map_unit_metres: c.map_unit_meters,
        tgl_id: c.tgl_id.clone(),
        calibration_file_name: c.calibration_file_name.clone(),
    }
}

fn view_style_of(r: &skpwright::RenderingOptions) -> kernel::ViewStyle {
    let rgb = |c: [u8; 4]| [c[0], c[1], c[2]];
    kernel::ViewStyle {
        background: rgb(r.background),
        sky: r.sky.then(|| rgb(r.sky_color)),
        ground: r.ground.then(|| rgb(r.ground_color)),
        axes: r.model_axes,
        section: kernel::SectionLook {
            cut_color: Some(rgb(r.section_cut_color)),
            cut_width: Some(r.section_cut_width),
            // (A release that stores no fill has it off, black: what every
            // writer that does store it writes for a style that says none.)
            fill: Some(r.section_fill.unwrap_or(false)),
            fill_color: Some(rgb(r.section_fill_color.unwrap_or([0, 0, 0, 255]))),
            active_color: Some(rgb(r.active_section_color)),
        },
        guides_color: Some(rgb(r.guides_color)),
        guides_hidden: Some(r.guides_hidden),
    }
}

/// The file's camera as Hew's: a parallel view keeps the height
/// SketchUp framed it at, whatever the eye distance; a perspective view
/// takes the height it spans at the target (the file's stored height is
/// stale under perspective — SketchUp writes its default there), unless
/// Hew wrote the file, whose perspective cameras store the height they
/// mean. The stored angle beside a ratio is across the frame, except in a
/// file an earlier Hew wrote, which stored the vertical angle there.
fn camera_state(c: &skpwright::Camera, hew: &HewModel) -> CameraState {
    let m = |v: [f64; 3]| Point3::new(v[0], v[1], v[2]);
    let (eye, target) = (m(c.eye_m), m(c.target_m));
    let h = c.parallel_height_m;
    let aspect_ratio = Some(c.aspect_ratio).filter(|r| r.is_finite() && *r > 0.0);
    let fov_deg = if hew.fov_stored_across() {
        vertical_fov_deg(c.fov_deg, aspect_ratio)
    } else {
        c.fov_deg
    };
    let parallel_height = if (!c.perspective || hew.written_by_hew) && h.is_finite() && h > 0.0 {
        h
    } else {
        CameraState::height_at_target(eye, target, fov_deg)
    };
    CameraState {
        projection: if c.perspective {
            CameraProjection::Perspective
        } else {
            CameraProjection::Parallel
        },
        fov_deg,
        parallel_height,
        eye,
        target,
        up: Vec3::new(c.up[0], c.up[1], c.up[2]),
        // Match Photo's image width (stored in inches) and ratio; zero is
        // what a file stores for unset.
        image_width: Some(c.image_width / skpwright::INCH).filter(|w| w.is_finite() && *w > 0.0),
        aspect_ratio,
    }
}

/// The vertical angle of a file camera's field of view. A camera that
/// stores an aspect ratio (a Match Photo or fixed-ratio scene) keeps its
/// angle across the frame; one with none stores it up the frame, which is
/// what Hew's `fov_deg` is. `2·atan(tan(fov/2) / aspect)` (KB-27). The
/// `skp-export` writer applies the inverse.
fn vertical_fov_deg(fov_deg: f64, aspect_ratio: Option<f64>) -> f64 {
    match aspect_ratio {
        Some(a) if fov_deg > 0.0 && fov_deg < 180.0 => {
            2.0 * trig::atan(trig::tan(fov_deg.to_radians() / 2.0) / a).to_degrees()
        }
        _ => fov_deg,
    }
}

/// The world pose of every geometry run's FIRST placement in the composed
/// tree, by run index (the root run is not placed and is absent).
fn first_placements(tree: &[skpwright::Node]) -> BTreeMap<usize, Transform> {
    let mut first_pose: BTreeMap<usize, Transform> = BTreeMap::new();
    fn visit(nodes: &[skpwright::Node], out: &mut BTreeMap<usize, Transform>) {
        for n in nodes {
            if let Some(ri) = n.run {
                let pose = pose_of(&n.world);
                if transform_is_finite(&pose) {
                    out.entry(ri).or_insert(pose);
                }
            }
            visit(&n.children, out);
        }
    }
    visit(tree, &mut first_pose);
    first_pose
}

/// Every guide SketchUp draws, as a world-frame Hew guide. A guide among
/// the model's own entities is already world; a guide inside a definition
/// is stored in that definition's local frame and appears once per shown
/// placement of the definition, carried through the placement's world pose
/// (a definition that is never placed contributes nothing, as its geometry
/// doesn't either). A guide SketchUp does not draw stays out: one hidden,
/// one on a hidden layer, or one inside a placement that is hidden or on a
/// hidden layer (a camera rig's field-of-view lines, say) has no Hew guide
/// state to hide in, and a save back keeps the file's own. The legacy
/// byte-scan path reports no owner and its guides pass through as world
/// guides.
/// A `.skp` guide line's stretch as Hew holds it: the file's bounds are
/// line parameters in inches along the guide's own direction, ±1e30 for
/// an end that runs on forever (a whole line, or a ray from the Tape
/// Measure); Hew's are meters along the normalized direction, so each
/// finite bound is scaled by how long the direction is once posed.
fn guide_span(bounds: [f64; 2], direction_length: f64) -> kernel::GuideSpan {
    const OPEN: f64 = 1.0e29;
    let end = |b: f64| (b.abs() < OPEN).then_some(b / skpwright::INCH * direction_length);
    kernel::GuideSpan {
        from: end(bounds[0]),
        to: end(bounds[1]),
    }
}

fn world_guides(
    model: &skpwright::Model,
    tree: &[skpwright::Node],
    layer_tags: &dyn Fn(u16) -> Vec<Vec<String>>,
) -> Vec<ImportGuide> {
    // definition map index -> every placement of it not hidden with Edit >
    // Hide (at any level), as its world pose and the layers of the chain
    // of containers down to it, outermost first.
    let mut placements: BTreeMap<usize, Vec<(Transform, Vec<u16>)>> = BTreeMap::new();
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
    fn visit(
        nodes: &[skpwright::Node],
        model: &skpwright::Model,
        guided: &BTreeSet<usize>,
        chain: &mut Vec<u16>,
        out: &mut BTreeMap<usize, Vec<(Transform, Vec<u16>)>>,
    ) {
        for n in nodes {
            if n.hidden {
                continue;
            }
            chain.push(n.layer);
            if let Some(di) = n
                .run
                .and_then(|ri| model.geometry[ri].def_index)
                .filter(|di| guided.contains(di))
            {
                out.entry(di)
                    .or_default()
                    .push((pose_of(&n.world), chain.clone()));
            }
            visit(&n.children, model, guided, chain, out);
            chain.pop();
        }
    }
    visit(tree, model, &guided, &mut Vec::new(), &mut placements);
    // A guide's tags: its own layer first (what SketchUp shows for it, and
    // what a save back writes), then each container's above it, so it
    // shows and hides with the layers the way SketchUp shows it scene by
    // scene (a hidden layer is a hidden tag).
    let tags_through = |own: u16, chain: &[u16]| -> Vec<Vec<String>> {
        let mut tags = layer_tags(own);
        for &slot in chain {
            for t in layer_tags(slot) {
                if !tags.contains(&t) {
                    tags.push(t);
                }
            }
        }
        tags
    };

    let mut out = Vec::new();
    for g in &model.guides {
        if g.hidden {
            continue;
        }
        let origin = Point3::new(g.point_m[0], g.point_m[1], g.point_m[2]);
        let direction = Vec3::new(g.direction[0], g.direction[1], g.direction[2]);
        match g.def_index {
            None => out.push(ImportGuide::Line {
                origin,
                direction,
                span: guide_span(g.bounds, direction.length()),
                dash: kernel::GuideDash(g.stipple),
                tags: tags_through(g.layer, &[]),
            }),
            Some(di) => {
                for (pose, chain) in placements.get(&di).map(Vec::as_slice).unwrap_or(&[]) {
                    let posed = pose.apply_vector(direction);
                    out.push(ImportGuide::Line {
                        origin: pose.apply_point(origin),
                        direction: posed,
                        span: guide_span(g.bounds, posed.length()),
                        dash: kernel::GuideDash(g.stipple),
                        tags: tags_through(g.layer, chain),
                    });
                }
            }
        }
    }
    // Guide points live in their entity list: the model's are world, a
    // definition's appear once per placement, like its guide lines.
    for run in &model.geometry {
        for gp in &run.guide_points {
            if gp.hidden {
                continue;
            }
            let p = Point3::new(gp.point_m[0], gp.point_m[1], gp.point_m[2]);
            match run.def_index {
                None => out.push(ImportGuide::Point {
                    position: p,
                    tags: tags_through(gp.layer, &[]),
                }),
                Some(di) => {
                    for (pose, chain) in placements.get(&di).map(Vec::as_slice).unwrap_or(&[]) {
                        out.push(ImportGuide::Point {
                            position: pose.apply_point(p),
                            tags: tags_through(gp.layer, chain),
                        });
                    }
                }
            }
        }
    }
    out
}

/// The section plane a document opened from `model` (a file as parsed)
/// takes.
pub fn saved_section(model: &skpwright::Model) -> Option<SectionPlaneState> {
    saved_section_plane(model).map(|(_, s)| s)
}

/// The section plane a document opened from `model` takes, with its
/// persistent id in the file.
pub fn saved_section_plane(model: &skpwright::Model) -> Option<(u32, SectionPlaneState)> {
    // A model [`crate::import`] refuses opened no document to have one.
    let shape = Shape::of(model);
    if shape.too_large {
        return None;
    }
    let planes = section_planes_world(model, &first_placements(&shape.scene(model)));
    adopted_section_plane(model, &planes)
}

/// The cut a scene shows: the first of its active planes that has a place.
fn scene_cut(
    scene: &skpwright::Scene,
    planes: &BTreeMap<u32, SectionPlaneState>,
) -> Option<SectionPlaneState> {
    scene
        .active_section_planes
        .iter()
        .find_map(|pid| planes.get(pid).copied())
}

fn saves_section(scene: &skpwright::Scene) -> bool {
    scene
        .saved
        .has(skpwright::SceneProperties::ACTIVE_SECTION_PLANES)
}

/// The scene active at save time is the one whose camera the saved view
/// repeats exactly; its section cut is what SketchUp showed, so the
/// document adopts it (the hidden state already lives in the entities'
/// and layers' own flags) — provided the scene saved the section-planes
/// property at all; a scene that did not leaves the model's own cut in
/// force. With no such scene the model's own state decides: the root
/// entity list's active plane cuts (both containers record which plane
/// that is), and failing that — a file with planes but none active, or
/// the legacy byte-scan path, which resolves no ids — the first plane
/// placed at the root arrives placed but not cutting, ready to switch
/// on. Hew has one section plane, so planes inside definitions (which
/// cut only their own contents) are not adopted.
fn adopted_section(
    model: &skpwright::Model,
    planes: &BTreeMap<u32, SectionPlaneState>,
) -> Option<SectionPlaneState> {
    adopted_section_plane(model, planes).map(|(_, s)| s)
}

/// [`adopted_section`] with the persistent id of the plane it took.
fn adopted_section_plane(
    model: &skpwright::Model,
    planes: &BTreeMap<u32, SectionPlaneState>,
) -> Option<(u32, SectionPlaneState)> {
    let saved_scene = model.camera.as_ref().and_then(|saved| {
        model
            .scenes
            .iter()
            .find(|s| s.camera.as_ref().is_some_and(|c| c == saved))
    });
    match saved_scene {
        Some(s) if saves_section(s) => s
            .active_section_planes
            .iter()
            .find_map(|pid| planes.get(pid).map(|st| (*pid, *st))),
        _ => {
            let root = model.geometry.iter().find(|r| r.def_index.is_none())?;
            root.active_section
                .and_then(|pid| planes.get(&pid).map(|s| (pid, *s)))
                .or_else(|| {
                    root.sections.iter().find_map(|sp| {
                        planes.get(&sp.pid).map(|s| {
                            (
                                sp.pid,
                                SectionPlaneState {
                                    active: false,
                                    ..*s
                                },
                            )
                        })
                    })
                })
        }
    }
}

/// Every section plane in the model, keyed by persistent id, as a world
/// frame Hew section state (metres): the run's local plane carried through
/// the world pose of the run's first placement (identity for the root
/// run). Planes whose placement pose is singular are left out.
///
/// A SketchUp plane's normal points at the side the cut keeps (a file's
/// own scene thumbnails show that side drawn); a Hew cut's normal points
/// at the side it removes, so the normal turns over.
///
/// A definition's planes take the pose `first_pose` gives its run (by index
/// in `model.geometry`); a run it does not name has no place.
pub fn section_planes_world(
    model: &skpwright::Model,
    first_pose: &BTreeMap<usize, Transform>,
) -> BTreeMap<u32, SectionPlaneState> {
    let mut out = BTreeMap::new();
    for (ri, run) in model.geometry.iter().enumerate() {
        let is_root = run.def_index.is_none();
        let pose = if is_root {
            Some(Transform::IDENTITY)
        } else {
            first_pose.get(&ri).copied()
        };
        let Some(pose) = pose else {
            continue;
        };
        for (k, sp) in run.sections.iter().enumerate() {
            let [a, b, c, d] = sp.plane;
            if !sp.plane.iter().all(|v| v.is_finite()) {
                continue;
            }
            let n_local = Vec3::new(a, b, c);
            // A point on the plane: -D · n (inches -> metres), unless Hew
            // recorded the cut's own origin and the plane still holds it.
            let foot = Point3::new(
                -d * a / skpwright::INCH,
                -d * b / skpwright::INCH,
                -d * c / skpwright::INCH,
            );
            let p_local = recorded_section_origin(model, ri, k)
                .filter(|o| {
                    let off = n_local.dot(o.to_vec()) * skpwright::INCH + d;
                    off.abs() < 1e-4 * n_local.length().max(1e-12)
                })
                .unwrap_or(foot);
            // The normal goes through the plane transform (inverse
            // transpose), not the vector one: a non-uniformly scaled
            // placement would otherwise tilt it off the transformed plane.
            // It names the side the cut keeps, so it maps keeping that
            // side: a mirrored placement must not swap the kept half.
            let Ok(local_plane) = Plane::from_point_normal(p_local, n_local) else {
                continue;
            };
            let Ok(world_plane) = pose.apply_plane_keeping_side(&local_plane) else {
                continue;
            };
            let state = SectionPlaneState {
                origin: pose.apply_point(p_local),
                normal: -world_plane.normal(),
                active: true,
            };
            if !point_is_finite(state.origin) || !point_is_finite(Point3::ORIGIN + state.normal) {
                continue;
            }
            out.insert(sp.pid, state);
        }
    }
    out
}

/// The origin Hew's writer recorded on a section plane (the `hew`
/// dictionary's `section_origin`: three doubles, meters, in the plane's
/// own list's frame), when the plane has one.
fn recorded_section_origin(model: &skpwright::Model, ri: usize, k: usize) -> Option<Point3> {
    let owner = skpwright::Owner::SectionPlane(ri, k);
    let v = model
        .dictionaries
        .iter()
        .filter(|a| a.owner == owner)
        .flat_map(|a| &a.dictionaries)
        .filter(|d| d.name == "hew")
        .flat_map(|d| &d.entries)
        .find(|(key, _)| key == "section_origin")
        .map(|(_, v)| v)?;
    let Value::Array(items) = v else { return None };
    let f: Vec<f64> = items
        .iter()
        .map(|x| match x {
            Value::Double(d) if d.is_finite() => Some(*d),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let [x, y, z] = f.as_slice() else { return None };
    Some(Point3::new(*x, *y, *z))
}

/// A linear dimension's world geometry from its record, given in the
/// frame `frame` places it by: the unit direction it measures along, its
/// offset vector, and its plane's normal. `normal` and `x_axis` are the
/// record's own (local) axes and `span` the WORLD vector between its two
/// anchors (variant 0 measures that span within the plane).
///
/// What each variant measures, and where its line sits, as the dimensions
/// SketchUp draws show: 1 along x, offset along n × x; 2 along n × x,
/// offset along -x; 0 the span's direction in the dimension's plane,
/// offset across it (n × that direction). Every one of these is a
/// direction in the LOCAL frame; the dimension line is the image of the
/// local one, so the offset maps as a plain vector (scaled by the frame,
/// on the same side of the measured line under a mirror) rather than being
/// rebuilt as a cross product of mapped axes, which a mirror would turn to
/// the other side. The plane normal maps as a normal, so it stays
/// perpendicular to the dimension's plane under any invertible frame.
fn dimension_geometry(
    frame: &Transform,
    variant: u32,
    normal: Vec3,
    x_axis: Vec3,
    span: Vec3,
    offset_m: f64,
) -> Option<(Vec3, Vec3, Vec3)> {
    let n0 = normal.normalized().ok()?;
    let x0 = x_axis.normalized().ok()?;
    let (along0, off0) = match variant {
        1 => (x0, n0.cross(x0)),
        2 => (n0.cross(x0), x0 * -1.0),
        0 => {
            let v = frame_inverse(frame).ok()?.apply_vector(span);
            let u0 = (v - n0 * v.dot(n0)).normalized().ok()?;
            (u0, n0.cross(u0))
        }
        _ => return None,
    };
    let along = frame.apply_vector(along0).normalized().ok()?;
    let n = frame.apply_normal(n0).normalized().ok()?;
    Some((along, frame.apply_vector(off0) * offset_m, n))
}

/// A dimension record's text as a Hew override: none when empty, and a
/// leading `~` (Hew's mark for a rounded readout) dropped, so a file that
/// carries one never shows it as text the person typed.
fn dimension_override(text: &str) -> Option<String> {
    let t = text.strip_prefix('~').map_or(text, str::trim_start);
    (!t.is_empty()).then(|| t.to_string())
}

#[cfg(test)]
mod tests {
    /// A component at scale 0.001 placed in another at scale 0.001 has a
    /// world pose with determinant 1e-18. It is a rotation times a scale and
    /// inverts exactly, so its nested placements rebase instead of being
    /// dropped as singular.
    #[test]
    fn a_tiny_composed_scale_inverts_for_the_rebase() {
        use super::frame_inverse;
        use kernel::{Point3, Transform, Vec3};
        let rot = Transform::rotation(Vec3::new(1.0, 2.0, 0.5), 1.1).unwrap();
        let cases = [
            Transform::uniform_scale(1e-3).then(&Transform::uniform_scale(1e-3)),
            Transform::translation(Vec3::new(3.0, -1.0, 2.0))
                .then(&rot)
                .then(&Transform::uniform_scale(1e-6)),
            rot.then(&Transform::scale(Vec3::new(-2e-6, 3e-5, 5e-7))),
            Transform::uniform_scale(1e-6).then(&Transform::uniform_scale(1e-3)),
        ];
        for t in cases {
            let inv = frame_inverse(&t).unwrap_or_else(|e| panic!("{t:?}: {e:?}"));
            for p in [Point3::new(0.0, 0.0, 0.0), Point3::new(0.3, -2.0, 5.0)] {
                let back = inv.apply_point(t.apply_point(p));
                assert!((back - p).length() < 1e-9, "{t:?}: {p:?} -> {back:?}");
            }
        }
    }

    /// What the kernel inverts the reader still inverts, and what has no
    /// inverse at any size still has none: an axis flattened to nothing,
    /// two collinear axes, a pose that is not finite.
    #[test]
    fn a_frame_with_no_volume_at_any_size_stays_singular() {
        use super::frame_inverse;
        use kernel::{Transform, Vec3};
        let squash = Transform::scale(Vec3::new(1e6, 1e-9, 1e-8));
        assert_eq!(frame_inverse(&squash), squash.inverse());
        for s in [1e-6, 1.0, 1e6] {
            let flat = Transform::scale(Vec3::new(s, s, 0.0));
            assert!(frame_inverse(&flat).is_err(), "flat {s}");
            #[rustfmt::skip]
            let collinear = Transform::from_affine(&[
                s, 2.0 * s, 0.0, 1.0,
                s, 2.0 * s, 0.0, 2.0,
                0.0, 0.0, s, 3.0,
            ]);
            assert!(frame_inverse(&collinear).is_err(), "collinear {s}");
        }
        // An axis a trillion times shorter than the longest is flattened
        // here as at unit size.
        let thin = Transform::scale(Vec3::new(1e-6, 1e-6, 1e-19));
        assert!(frame_inverse(&thin).is_err());
        for v in [f64::NAN, f64::INFINITY] {
            let t = Transform::scale(Vec3::new(1e-6, v, 1e-6));
            assert!(frame_inverse(&t).is_err(), "{v}");
        }
    }

    /// A claim follows its two vertices through the heal: it is offered
    /// only to the piece that holds the edge between them, at that piece's
    /// own positions, even where the heal moved a vertex 0.9 mm, and the
    /// kernel adopts it there. A piece whose vertices merely lie near the
    /// claim (a square 0.9 mm larger) is offered nothing, and a claim whose
    /// two vertices became one names no edge.
    #[test]
    fn a_claim_follows_its_vertices_to_the_piece_holding_its_edge() {
        use super::{Claim, RunClaims};
        use kernel::{
            CurveGeom, Document, ImportNode, ImportScene, MeshRecipe, NO_MATERIAL, Point3,
            Transform,
        };
        let r = 5e-3;
        let g = CurveGeom {
            center: Point3::new(0.0, 0.0, 0.0),
            radius: r,
        };
        let square = |radius: f64| -> Vec<Point3> {
            [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)]
                .iter()
                .map(|&(x, y)| Point3::new(radius * x, radius * y, 0.0))
                .collect()
        };
        // Run vertices 0..4 are the claimed square, 4..8 the larger one.
        let claims = RunClaims {
            run_idx: 0,
            bake: Transform::IDENTITY,
            claims: (0..4u32).map(|k| Claim::Curve(k, (k + 1) % 4, g)).collect(),
            surfaces: Vec::new(),
        };
        let edges = claims.follow(|v| Some(v as usize));
        let mut own = square(r);
        // The heal moved the first corner 0.9 mm along the circle's tangent.
        own[0] = Point3::new(r, 0.9e-3, 0.0);
        let ring = vec![vec![0, 1, 2, 3]];
        let holes = vec![Vec::new()];
        let a = claims.narrow(&edges, &own, &ring, &holes, Some(&[0, 1, 2, 3]));
        assert_eq!(a.edge_curves.len(), 4);
        for (ends, _) in &a.edge_curves {
            assert!(
                ends.iter().all(|p| own.contains(p)),
                "the piece's own positions"
            );
        }
        let near = square(r + 0.9e-3);
        let b = claims.narrow(&edges, &near, &ring, &holes, Some(&[4, 5, 6, 7]));
        assert!(b.edge_curves.is_empty(), "{:?}", b.edge_curves);
        // Vertices 0 and 1 welded into one: that claim names no edge.
        let welded = claims.follow(|v| Some(if v == 1 { 0 } else { v as usize }));
        assert_eq!(welded.values().flatten().count(), 3);

        let recipe = MeshRecipe {
            name: String::new(),
            positions: own,
            faces: ring,
            face_materials: vec![NO_MATERIAL],
            face_uv_frames: vec![None],
            face_holes: holes,
            base_material: NO_MATERIAL,
            tags: vec![Vec::new()],
            extra: a,
        };
        let mut doc = Document::new();
        doc.ingest(
            ImportScene {
                materials: Vec::new(),
                defs: Vec::new(),
                roots: vec![ImportNode::Mesh(recipe)],
                guides: Vec::new(),
                tags: Vec::new(),
                camera: None,
                scenes: Vec::new(),
                section: None,
                view_style: None,
                extra: Default::default(),
                geo: None,
            },
            Vec::new(),
        )
        .unwrap();
        let id = doc.live_object_ids()[0];
        let o = doc.object(id).unwrap();
        let claimed = o.edges().iter().filter(|(_, e)| e.curve.is_some()).count();
        assert_eq!(claimed, 4, "adopted on the moved vertex too");
    }

    /// An id held by several runs, none of them the record's own list,
    /// stays unresolved; held once by the own list, it resolves there. A
    /// file can hold an id twice, but the writer will not write one, so
    /// the lookup is built in memory.
    #[test]
    fn an_id_in_several_runs_resolves_only_in_the_records_own() {
        use super::{Placements, Transform};
        use std::collections::BTreeMap;
        let path = std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("tests/fixtures/box.skp");
        let m = skpwright::Model::parse(&std::fs::read(path).unwrap()).unwrap();
        let mut p = Placements {
            model: &m,
            by_path: BTreeMap::new(),
            of_run: BTreeMap::new(),
            chain_of_run: BTreeMap::new(),
            vertex_runs: BTreeMap::new(),
            edge_runs: BTreeMap::new(),
            curve_runs: BTreeMap::new(),
        };
        for ri in 0..3 {
            p.of_run.insert(ri, vec![Transform::IDENTITY]);
        }
        let held = vec![(0, 5), (1, 7)];
        let at = |own| p.locate(Some(&held), &[], own).map(|(ri, k, _)| (ri, k));
        assert_eq!(at(Some(1)), Some((1, 7)), "the own list holds it once");
        assert_eq!(at(Some(2)), None, "neither holder is the own list");
        assert_eq!(at(None), None, "no own list");
        let twice = vec![(1, 5), (1, 7)];
        assert_eq!(
            p.locate(Some(&twice), &[], Some(1))
                .map(|(ri, k, _)| (ri, k)),
            None,
            "the own list holds it twice: ambiguous"
        );
    }

    /// Twelve definitions that all place each other (a model the writer
    /// will not write, so built in memory): past the work budget the
    /// repeats are left out as the walk meets them, with one warning, and
    /// the model converts; it is not refused.
    #[test]
    fn definitions_all_placing_each_other_convert_with_one_warning() {
        let path = std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("tests/fixtures/box-component-two-instances.skp");
        let mut m = skpwright::Model::parse(&std::fs::read(path).unwrap()).unwrap();
        let d = m
            .geometry
            .iter()
            .find_map(|r| r.placed.first())
            .unwrap()
            .defref;
        let from = m
            .geometry
            .iter()
            .position(|r| r.def_index == Some(d as usize))
            .unwrap();
        let ids: Vec<u32> = (1000..1012).collect();
        for &id in &ids {
            let mut run = m.geometry[from].clone();
            run.mesh = Default::default();
            run.def_index = Some(id as usize);
            run.placed = ids
                .iter()
                .filter(|&&o| o != id)
                .enumerate()
                .map(|(k, &o)| skpwright::PlacedInstance {
                    pid: 6_000_000 + id * 100 + k as u32,
                    defref: o,
                    transform: [1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0., 1.],
                    ..skpwright::PlacedInstance::default()
                })
                .collect();
            m.geometry.push(run);
            let mut def = m.definitions[0].clone();
            def.name = format!("K{id}");
            def.guid = String::new();
            def.map_index = Some(id as usize);
            m.definitions.push(def);
            m.definition_links.push((id, m.definitions.len() - 1));
        }
        m.geometry[from].placed.push(skpwright::PlacedInstance {
            pid: 5_000_000,
            defref: ids[0],
            transform: [1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0., 1.],
            ..skpwright::PlacedInstance::default()
        });
        let out = convert(Rc::new(m));
        let w: Vec<_> = out
            .warnings
            .iter()
            .filter(|w| w.contains("work budget"))
            .collect();
        assert_eq!(w.len(), 1, "{:?}", out.warnings);
    }

    /// The pre-mirror-fix construction (axes mapped as vectors, then
    /// crossed), kept to pin that an identity frame gives bit-identical
    /// results.
    fn dimension_geometry_old(
        frame: &Transform,
        variant: u32,
        normal: Vec3,
        x_axis: Vec3,
        span: Vec3,
        offset_m: f64,
    ) -> (Vec3, Vec3, Vec3) {
        let n = frame.apply_vector(normal).normalized().unwrap();
        let x = frame.apply_vector(x_axis).normalized().unwrap();
        let (along, off) = match variant {
            1 => (x, n.cross(x)),
            2 => (n.cross(x), x * -1.0),
            _ => {
                let u = (span - n * span.dot(n)).normalized().unwrap();
                (u, n.cross(u))
            }
        };
        (along, off * offset_m, n)
    }

    #[test]
    fn dimension_offset_maps_as_a_vector_under_any_frame() {
        let n0 = Vec3::new(0.0, 0.0, 1.0);
        let x0 = Vec3::new(1.0, 0.0, 0.0);
        let span0 = Vec3::new(2.0, 0.5, 0.0);
        let off_m = 0.25;
        let close = |a: Vec3, b: Vec3| (a - b).length() < 1e-12;

        // Identity: bit-identical to the old construction.
        for variant in [0, 1, 2] {
            let new =
                dimension_geometry(&Transform::IDENTITY, variant, n0, x0, span0, off_m).unwrap();
            let old = dimension_geometry_old(&Transform::IDENTITY, variant, n0, x0, span0, off_m);
            assert_eq!(new, old, "variant {variant}");
        }

        // A mirrored group placement (and a rotated, unmirrored control):
        // the offset is the image of the local offset, L(n x x) * offset.
        let rot = Transform::rotation(Vec3::new(0.2, 1.0, 0.4), 0.9).unwrap();
        let mirror = Transform::scale(Vec3::new(-1.0, 1.0, 1.0))
            .then(&Transform::translation(Vec3::new(3.0, 0.0, 0.0)));
        // A non-orthogonal frame: a shear and a mirror.
        let sheared = Transform::from_affine(&[
            -1.0, 0.4, 0.0, 0.0, //
            0.0, 2.0, 0.3, 0.0, //
            0.0, 0.0, 1.5, 0.0,
        ]);
        for frame in [rot, mirror, sheared] {
            let span = frame.apply_vector(span0);
            for (variant, want) in [
                (1, n0.cross(x0)),
                (2, x0 * -1.0),
                (0, n0.cross(Vec3::new(1.0, 0.25, 0.0).normalized().unwrap())),
            ] {
                let (along, off, n) =
                    dimension_geometry(&frame, variant, n0, x0, span, off_m).unwrap();
                assert!(
                    close(off, frame.apply_vector(want) * off_m),
                    "variant {variant}"
                );
                // The plane normal is perpendicular to the dimension's plane.
                assert!(n.dot(along).abs() < 1e-12 && n.dot(off).abs() < 1e-12);
            }
            if frame.determinant() > 0.0 {
                // The unmirrored rigid control agrees with the old
                // construction (up to rounding).
                for variant in [0, 1, 2] {
                    let (a1, o1, n1) =
                        dimension_geometry(&frame, variant, n0, x0, span, off_m).unwrap();
                    let (a2, o2, n2) = dimension_geometry_old(&frame, variant, n0, x0, span, off_m);
                    assert!(close(o1, o2) && close(n1, n2));
                    assert!(close(a1, a2) || close(a1, a2 * -1.0));
                }
            }
        }
    }

    #[test]
    fn kept_unshown_note_counts_the_lone_kept_kinds() {
        let mut f = skpwright::Features::default();
        assert_eq!(kept_unshown_note(&f), None);
        f.procedure_kinds.push(skpwright::ProcedureKind::default());
        assert_eq!(
            kept_unshown_note(&f).as_deref(),
            Some("Kept but not shown or editable: 1 procedure kind")
        );
        f.scene_environment.push((0, Default::default()));
        assert!(
            kept_unshown_note(&f)
                .unwrap()
                .contains("1 scene environment setting")
        );
    }

    #[test]
    fn dimension_override_drops_a_leading_tilde() {
        assert_eq!(dimension_override(""), None);
        assert_eq!(dimension_override("~"), None);
        assert_eq!(dimension_override("1' 2\""), Some("1' 2\"".to_string()));
        assert_eq!(dimension_override("~3/16\""), Some("3/16\"".to_string()));
        assert_eq!(dimension_override("~ 0.33 m"), Some("0.33 m".to_string()));
        assert_eq!(dimension_override("about ~3"), Some("about ~3".to_string()));
    }

    use super::*;

    fn parallel(eye: [f64; 3], height: f64) -> skpwright::Camera {
        skpwright::Camera {
            eye_m: eye,
            target_m: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            perspective: false,
            fov_deg: 35.0,
            parallel_height_m: height,
            two_point_perspective: false,
            description: String::new(),
            undecoded: [1.0, 1000.0],
            aspect_ratio: 0.0,
            scale_2d: 1.0,
            offset_2d: [0.0, 0.0],
            image_width: 0.0,
        }
    }

    #[test]
    fn a_parallel_view_keeps_sketchups_height() {
        // Eye 155 m up, 20 m of plan in view: both stay as the file has
        // them; the height is the view's, not the eye distance's.
        let s = camera_state(&parallel([0.0, 0.0, 155.0], 20.0), &HewModel::default());
        assert_eq!(s.eye, Point3::new(0.0, 0.0, 155.0));
        assert_eq!(s.parallel_height, 20.0);
        assert_eq!(s.fov_deg, 35.0);
        // A height the file does not give takes the perspective view's.
        let s = camera_state(&parallel([0.0, 0.0, 5.0], 0.0), &HewModel::default());
        assert!(
            (s.parallel_height - CameraState::height_at_target(s.eye, s.target, 35.0)).abs()
                < 1e-12
        );
    }

    /// A face-less circle on a tilted plane: one sketch on the plane
    /// through it, with its circle claim, not a chord per vertical plane.
    #[test]
    fn a_circle_off_the_axis_planes_is_one_sketch_with_its_claim() {
        let n = Vec3::new(0.0, 1.0, 1.0).normalized().unwrap();
        let x = Vec3::new(1.0, 0.0, 0.0);
        let y = n.cross(x);
        let r = 0.5;
        let sides = 8usize;
        let mut mesh = skpwright::Mesh::default();
        for i in 0..sides {
            let t = i as f64 / sides as f64 * std::f64::consts::TAU;
            let p = Point3::ORIGIN + x * (r * trig::cos(t)) + y * (r * trig::sin(t));
            mesh.vertices.push([p.x, p.y, p.z]);
        }
        for i in 0..sides as u32 {
            mesh.edges.push(skpwright::MeshEdge {
                pid: 10 + i,
                v0: i,
                v1: (i + 1) % sides as u32,
                curve: Some(0),
                ..Default::default()
            });
        }
        let run = skpwright::GeometryRun {
            mesh,
            curves: vec![skpwright::Curve {
                pid: 1,
                members: sides as u32,
                arc: Some(skpwright::Arc {
                    center_m: [0.0, 0.0, 0.0],
                    normal: [n.x, n.y, n.z],
                    x_axis_m: [r, 0.0, 0.0],
                    y_axis_m: [y.x * r, y.y * r, y.z * r],
                    radius_m: r,
                    start_rad: 0.0,
                    end_rad: std::f64::consts::TAU,
                }),
            }],
            ..Default::default()
        };
        let mut model = skpwright::Model::default();
        model.geometry.push(run);
        let out = convert(Rc::new(model.clone()));
        let sketches = &out.scene.extra.sketches;
        assert_eq!(sketches.len(), 1, "{sketches:?}");
        let sk = &sketches[0];
        assert_eq!(sk.segments.len(), sides);
        assert!(sk.plane.normal().cross(n).length() < 1e-9, "{:?}", sk.plane);
        let (members, claim) = &sk.curves[0];
        assert_eq!(members.len(), sides);
        let claim = claim.as_ref().expect("the circle claim rides along");
        assert!(claim.geom.center.approx_eq(Point3::ORIGIN, 1e-9));
        assert!((claim.geom.radius - r).abs() < 1e-12);
        // The kernel builds it.
        let mut doc = kernel::Document::new();
        let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
        assert!(
            report.sketches.iter().all(|s| s.is_some()),
            "{:?}",
            report.sketches
        );
    }

    /// Copies of a group definition share the placement ids of the groups
    /// inside it. Each copy's lines belong to that copy's own group, so
    /// they follow its container's tag: one copy on Overview and one on
    /// Exploded View each hold their own threads, never both on the
    /// first.
    #[test]
    fn lines_in_copies_of_a_shared_group_stay_with_their_own_copy() {
        let ident = |x: f64| {
            let inch = x * skpwright::INCH;
            [
                1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, inch, 0.0, 0.0, 1.0,
            ]
        };
        let group_def = |name: &str| skpwright::Definition {
            name: name.into(),
            guid: String::new(),
            kind: skpwright::DefinitionKind::Group,
            description: String::new(),
            source_path: String::new(),
            behavior: Default::default(),
            timestamp: 0,
            map_index: None,
            thumbnail: None,
            thumbnail_camera: None,
            point_m: [0.0; 3],
            flag: false,
        };
        let placed = |pid, defref, layer| skpwright::PlacedInstance {
            pid,
            defref,
            transform: ident(0.0),
            is_group: true,
            layer,
            ..Default::default()
        };
        let mut model = skpwright::Model::default();
        for (i, name) in ["Rod", "Thread", "Turn"].into_iter().enumerate() {
            model.definitions.push(group_def(name));
            model.definition_links.push((10 + i as u32, i));
        }
        for name in ["Layer0", "Overview", "Exploded View"] {
            model.layers.push(skpwright::Layer {
                name: name.into(),
                visible: true,
                rgba: [0, 0, 0, 255],
            });
        }
        model.layer_links = vec![(0, 0), (1, 1), (2, 2)];
        // Rod (a group) > Thread (a group) x2 > Turn (edges only).
        let turn = skpwright::Mesh {
            vertices: vec![[0.0, 0.0, 0.0], [0.0, 0.1, 0.1]],
            edges: vec![skpwright::MeshEdge {
                pid: 5,
                v0: 0,
                v1: 1,
                ..Default::default()
            }],
            ..Default::default()
        };
        let run = |def, mesh, placed| skpwright::GeometryRun {
            def_index: Some(def),
            mesh,
            placed,
            ..Default::default()
        };
        model.geometry = vec![
            run(
                10,
                Default::default(),
                vec![placed(21, 11, 0), placed(22, 11, 0)],
            ),
            run(11, Default::default(), vec![placed(31, 12, 0)]),
            run(12, turn, Vec::new()),
        ];
        // The rod, once on each layer, 5 m apart.
        let top = |pid, layer, x| skpwright::Instance {
            pid,
            definition: Some("Rod".into()),
            defref: 10,
            offset: 1,
            translation_m: [x, 0.0, 0.0],
            transform: ident(x),
            material: None,
            name: None,
            is_group: Some(true),
            hidden: Some(false),
            layer: Some(layer),
            slot: None,
            guid: String::new(),
            casts_shadows: Some(true),
            receives_shadows: Some(true),
            locked: Some(false),
        };
        model.instances = vec![top(1, 1, 0.0), top(2, 2, 5.0)];
        let out = convert(Rc::new(model));
        let mut doc = kernel::Document::new();
        doc.ingest(out.scene, out.textures_missing).unwrap();
        let sketches = doc.sketch_ids();
        assert_eq!(sketches.len(), 4, "two threads in each of two rods");
        let mut per_tag: BTreeMap<String, usize> = BTreeMap::new();
        for s in sketches {
            let g = doc.sketch_owner_group(s).expect("held by its group");
            let mut tags = Vec::new();
            let mut at = Some(g);
            while let Some(p) = at {
                tags.extend(doc.node_tags(kernel::NodeId::Group(p)).iter().cloned());
                at = doc.node_parent(kernel::NodeId::Group(p));
            }
            let x = doc
                .sketch(s)
                .unwrap()
                .vertices()
                .values()
                .map(|v| v.position.x)
                .fold(f64::MAX, f64::min);
            let want = if x < 1.0 { "Overview" } else { "Exploded View" };
            assert_eq!(tags, vec![vec![want.to_string()]], "sketch at x={x}");
            *per_tag.entry(want.into()).or_default() += 1;
        }
        assert_eq!(per_tag.values().copied().collect::<Vec<_>>(), [2, 2]);
    }

    /// A loose run read as several pieces (here a visible box and a hidden
    /// one) hands each piece the soft edges among its own vertices, not the
    /// run's whole list over again: a furnished model's loose geometry is
    /// thousands of pieces, and the whole list on each cost gigabytes.
    #[test]
    fn each_piece_of_a_loose_run_carries_only_its_own_soft_edges() {
        let mut mesh = skpwright::Mesh::default();
        let add_box = |mesh: &mut skpwright::Mesh, x0: f64, soft: usize, hidden: bool| {
            let base = mesh.vertices.len() as u32;
            let corners = [
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 1.0],
                [1.0, 1.0, 1.0],
                [0.0, 1.0, 1.0],
            ];
            for [x, y, z] in corners {
                mesh.vertices.push([x0 + x, y, z]);
            }
            let quads: [[u32; 4]; 6] = [
                [0, 3, 2, 1],
                [4, 5, 6, 7],
                [0, 1, 5, 4],
                [1, 2, 6, 5],
                [2, 3, 7, 6],
                [3, 0, 4, 7],
            ];
            for (k, q) in quads.iter().enumerate() {
                mesh.faces.push(skpwright::MeshFace {
                    pid: base + 100 + k as u32,
                    outer: q.iter().map(|&i| base + i).collect(),
                    hidden,
                    ..Default::default()
                });
            }
            let edges: [[u32; 2]; 12] = [
                [0, 1],
                [1, 2],
                [2, 3],
                [3, 0],
                [4, 5],
                [5, 6],
                [6, 7],
                [7, 4],
                [0, 4],
                [1, 5],
                [2, 6],
                [3, 7],
            ];
            for (k, e) in edges.iter().enumerate() {
                mesh.edges.push(skpwright::MeshEdge {
                    pid: base + 200 + k as u32,
                    v0: base + e[0],
                    v1: base + e[1],
                    soft: k < soft,
                    ..Default::default()
                });
            }
        };
        add_box(&mut mesh, 0.0, 4, false);
        add_box(&mut mesh, 5.0, 2, true);
        let mut model = skpwright::Model::default();
        model.geometry.push(skpwright::GeometryRun {
            mesh,
            ..Default::default()
        });
        let out = convert(Rc::new(model));
        let mut soft: Vec<(bool, usize)> = out
            .scene
            .roots
            .iter()
            .filter_map(|n| match n {
                ImportNode::Mesh(m) => Some((m.extra.hidden, m.extra.soft_edges.len())),
                _ => None,
            })
            .collect();
        soft.sort();
        assert_eq!(soft, vec![(false, 4), (true, 2)], "{:?}", out.warnings);
    }

    /// A coordinate that is not a number comes from a run the reader
    /// misread, never from SketchUp: the edge on it is left out and the
    /// open report says how many were.
    #[test]
    fn an_edge_with_a_coordinate_that_is_not_a_number_is_left_out() {
        let bytes = include_bytes!("../tests/fixtures/lines-group.skp");
        let mut model = skpwright::Model::parse(bytes).unwrap();
        let plain = convert(Rc::new(model.clone()));
        let lines: usize = plain
            .scene
            .extra
            .sketches
            .iter()
            .map(|s| s.segments.len())
            .sum();
        assert!(lines > 0);
        // Spoil one vertex a bare edge uses (the group of lines: edges and
        // no face).
        let ri = model
            .geometry
            .iter()
            .position(|r| !r.mesh.edges.is_empty() && r.mesh.faces.is_empty())
            .expect("the run of lines alone");
        let run = &mut model.geometry[ri];
        let v = run.mesh.edges[0].v0 as usize;
        run.mesh.vertices[v] = [2.7e-316, 2.8e244, f64::NAN];
        let out = convert(Rc::new(model.clone()));
        let left: usize = out
            .scene
            .extra
            .sketches
            .iter()
            .map(|s| s.segments.len())
            .sum();
        assert!(
            left < lines,
            "the spoiled edge is left out: {left} of {lines}"
        );
        assert!(
            out.scene.extra.sketches.iter().all(|s| s
                .segments
                .iter()
                .flatten()
                .all(|p| { p.x.is_finite() && p.y.is_finite() && p.z.is_finite() })),
            "nothing non-finite reaches the kernel"
        );
        assert!(
            out.warnings
                .iter()
                .any(|w| w.contains("coordinates that are not numbers")),
            "{:?}",
            out.warnings
        );
    }

    /// A component of lines alone (a wire-frame box, a light rig) is a
    /// definition of its drawing: it opens with its placement, its sketches
    /// owned by the definition, and the kernel keeps it with a closed loop
    /// of its edges as a loop with no face.
    #[test]
    fn a_component_of_lines_alone_opens_as_a_definition_of_its_drawing() {
        let bytes = include_bytes!("../tests/fixtures/lines-group.skp");
        let mut model = skpwright::Model::parse(bytes).unwrap();
        let plain = convert(Rc::new(model.clone()));
        assert!(
            plain.scene.defs.is_empty(),
            "a group of lines is a group, not a definition"
        );
        for inst in model
            .instances
            .iter_mut()
            .filter(|i| i.is_group == Some(true))
        {
            inst.is_group = Some(false);
        }
        for run in &mut model.geometry {
            for p in run.placed.iter_mut().filter(|p| p.is_group) {
                p.is_group = false;
            }
        }
        let out = convert(Rc::new(model.clone()));
        assert_eq!(out.scene.defs.len(), 1, "{:?}", out.warnings);
        assert!(
            out.scene
                .roots
                .iter()
                .any(|n| matches!(n, ImportNode::Instance { def: 0, .. })),
            "the component is placed"
        );
        let owned: Vec<_> = out
            .scene
            .extra
            .sketches
            .iter()
            .filter(|s| s.def == Some(0))
            .collect();
        assert!(!owned.is_empty(), "its lines are the definition's sketches");
        assert!(
            !out.warnings.iter().any(|w| w.contains("left out")),
            "{:?}",
            out.warnings
        );
        let mut doc = kernel::Document::new();
        let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
        let cid = report.defs[0].expect("the definition survives");
        assert_eq!(doc.instance_ids().len(), 1, "its instance is placed");
        assert!(doc.component_ids().contains(&cid));
        for s in report.sketches.iter().flatten() {
            let sk = doc.sketch(*s).expect("live");
            assert!(
                sk.regions().values().all(|r| r.faceless),
                "a loop of bare edges has no face"
            );
        }
    }

    /// A guide's bounds (inches along its direction, ±1e30 open) open as
    /// its stretch in meters: half an inch is 0.0127 m, a ray keeps its
    /// open end, and a whole line stays whole.
    #[test]
    fn a_guides_bounds_open_as_its_stretch_in_meters() {
        let bytes = include_bytes!("../tests/fixtures/guide.skp");
        let mut model = skpwright::Model::parse(bytes).unwrap();
        let span_of =
            |model: &skpwright::Model| match convert(Rc::new(model.clone())).scene.guides[0] {
                ImportGuide::Line { span, .. } => span,
                ImportGuide::Point { .. } => panic!("a line"),
            };
        assert!(
            span_of(&model).is_infinite(),
            "the fixture's guide is a whole line"
        );
        model.guides[0].bounds = [0.0, 0.5];
        let s = span_of(&model);
        assert_eq!(s.from, Some(0.0));
        assert!((s.to.unwrap() - 0.0127).abs() < 1e-12, "{s:?}");
        model.guides[0].bounds = [-2.0, 1e30];
        let s = span_of(&model);
        assert!((s.from.unwrap() + 0.0508).abs() < 1e-12, "{s:?}");
        assert_eq!(s.to, None);
    }

    /// A guide line opens with the dash pattern its file stores, any mask.
    #[test]
    fn a_guides_stipple_opens_as_its_dash() {
        let bytes = include_bytes!("../tests/fixtures/guide.skp");
        let mut model = skpwright::Model::parse(bytes).unwrap();
        let dash_of =
            |model: &skpwright::Model| match convert(Rc::new(model.clone())).scene.guides[0] {
                ImportGuide::Line { dash, .. } => dash,
                ImportGuide::Point { .. } => panic!("a line"),
            };
        for mask in [0xFFFF, 0x3333, 0x8888, 0xF0F0, 0x1C47, 0x0F0F] {
            model.guides[0].stipple = mask;
            assert_eq!(dash_of(&model), kernel::GuideDash(mask));
        }
    }

    /// A guide shows and hides with its layer the way SketchUp shows it
    /// scene by scene: it opens tagged with the layer, hidden or not. One
    /// hidden with Edit > Hide stays out (a Hew guide has no hidden state).
    #[test]
    fn a_guide_opens_tagged_with_its_layer_and_a_hidden_one_stays_out() {
        let bytes = include_bytes!("../tests/fixtures/guide.skp");
        let mut model = skpwright::Model::parse(bytes).unwrap();
        let tags_of = |g: &ImportGuide| match g {
            ImportGuide::Line { tags, .. } | ImportGuide::Point { tags, .. } => tags.clone(),
        };
        let plain = convert(Rc::new(model.clone()));
        assert_eq!(plain.scene.guides.len(), 1);
        assert!(
            tags_of(&plain.scene.guides[0]).is_empty(),
            "the default layer is no tag"
        );
        // Hidden with Edit > Hide.
        model.guides[0].hidden = true;
        assert_eq!(convert(Rc::new(model.clone())).scene.guides.len(), 0);
        model.guides[0].hidden = false;
        // On a slot linked to layer index 0 (a component definition's copy
        // of the default layer; not slot 0): untagged.
        if model.layers.is_empty() {
            model.layers.push(skpwright::Layer {
                name: "Layer0".to_string(),
                visible: true,
                rgba: [0, 0, 0, 255],
            });
        }
        let slot0 = model.layer_links.iter().map(|(s, _)| *s).max().unwrap_or(0) + 1;
        model.layer_links.push((slot0, 0));
        model.guides[0].layer = slot0;
        let out = convert(Rc::new(model.clone()));
        assert!(
            tags_of(&out.scene.guides[0]).is_empty(),
            "a slot linked to layer index 0 is the default layer"
        );
        // On a hidden layer: in, carrying the layer's tag, which is hidden.
        model.layers.push(skpwright::Layer {
            name: "Rig".to_string(),
            visible: false,
            rgba: [0, 0, 0, 255],
        });
        let slot = model.layer_links.iter().map(|(s, _)| *s).max().unwrap_or(0) + 1;
        model.layer_links.push((slot, model.layers.len() - 1));
        model.guides[0].layer = slot;
        let out = convert(Rc::new(model.clone()));
        assert_eq!(out.scene.guides.len(), 1);
        assert_eq!(tags_of(&out.scene.guides[0]), vec![vec!["Rig".to_string()]]);
        assert!(
            out.scene
                .tags
                .iter()
                .any(|t| t.path == vec!["Rig".to_string()] && t.hidden),
            "the layer is declared as a hidden tag"
        );
        let mut doc = kernel::Document::new();
        doc.ingest(out.scene, out.textures_missing).unwrap();
        let ids = doc.guide_ids();
        assert_eq!(ids.len(), 1);
        assert!(!doc.guide_shown(ids[0]), "hidden through its tag");
        doc.set_tag_hidden(vec!["Rig".to_string()], false);
        assert!(doc.guide_shown(ids[0]));
    }

    /// A dimension or label inside a group shows in SketchUp only while the
    /// group does: it arrives tagged with the group's layer behind its own,
    /// and a hidden group's annotations stay out.
    #[test]
    fn a_groups_annotations_hide_with_the_group() {
        let bytes = include_bytes!("../tests/fixtures/lines-group.skp");
        let mut model = skpwright::Model::parse(bytes).unwrap();
        let labels = |out: &Output| -> Vec<(String, Vec<Vec<String>>)> {
            out.scene
                .extra
                .annotations
                .iter()
                .zip(&out.scene.extra.annotation_tags)
                .map(|(a, t)| {
                    let kind = match a {
                        kernel::Annotation::LeaderText { text, .. } => text.clone(),
                        kernel::Annotation::LinearDimension { .. } => "dim".to_string(),
                        _ => "other".to_string(),
                    };
                    (kind, t.clone())
                })
                .collect()
        };
        let plain = labels(&convert(Rc::new(model.clone())));
        assert_eq!(
            plain,
            vec![("dim".to_string(), vec![]), ("lines".to_string(), vec![])],
            "the fixture's group is on the default layer"
        );
        // The group moves to a hidden layer "Notes".
        model.layers.push(skpwright::Layer {
            name: "Notes".to_string(),
            visible: false,
            rgba: [0, 0, 0, 255],
        });
        let slot = model.layer_links.iter().map(|(s, _)| *s).max().unwrap_or(0) + 1;
        model.layer_links.push((slot, model.layers.len() - 1));
        let group = model
            .instances
            .iter_mut()
            .find(|i| i.is_group == Some(true))
            .expect("the fixture's one group");
        group.layer = Some(slot);
        let tagged = labels(&convert(Rc::new(model.clone())));
        let notes = vec![vec!["Notes".to_string()]];
        assert_eq!(
            tagged,
            vec![
                ("dim".to_string(), notes.clone()),
                ("lines".to_string(), notes)
            ]
        );
        // Hidden group: its annotations are not shown, so they stay out.
        let group = model
            .instances
            .iter_mut()
            .find(|i| i.is_group == Some(true))
            .unwrap();
        group.hidden = Some(true);
        assert!(labels(&convert(Rc::new(model.clone()))).is_empty());
    }

    #[test]
    fn a_perspective_view_is_as_stored() {
        let mut c = parallel([0.0, 0.0, 155.0], 20.0);
        c.perspective = true;
        let s = camera_state(&c, &HewModel::default());
        assert_eq!((s.eye, s.fov_deg), (Point3::new(0.0, 0.0, 155.0), 35.0));
        // The file's parallel height is not a perspective view's: the
        // height is what this view spans at its target.
        assert!(
            (s.parallel_height - CameraState::height_at_target(s.eye, s.target, 35.0)).abs()
                < 1e-12
        );
        // A file Hew wrote stores the height its perspective camera means.
        let hew = HewModel {
            written_by_hew: true,
            ..HewModel::default()
        };
        let s = camera_state(&c, &hew);
        assert_eq!(s.parallel_height, 20.0);
    }

    #[test]
    fn a_styles_section_and_guide_settings_open_in_the_view_style() {
        let mut r = skpwright::RenderingOptions::sketchup_default();
        r.section_cut_color = [10, 20, 30, 255];
        r.section_cut_width = 4;
        r.section_fill = Some(true);
        r.section_fill_color = Some([40, 50, 60, 128]);
        r.active_section_color = [70, 80, 90, 255];
        r.guides_color = [1, 2, 3, 255];
        r.guides_hidden = true;
        let v = view_style_of(&r);
        assert_eq!(v.section.cut_color, Some([10, 20, 30]));
        assert_eq!(v.section.cut_width, Some(4));
        assert_eq!(v.section.fill, Some(true));
        assert_eq!(v.section.fill_color, Some([40, 50, 60]));
        assert_eq!(v.section.active_color, Some([70, 80, 90]));
        assert_eq!(v.guides_color, Some([1, 2, 3]));
        assert_eq!(v.guides_hidden, Some(true));
        // A file that stores no fill has it off, black.
        r.section_fill = None;
        r.section_fill_color = None;
        let v = view_style_of(&r);
        assert_eq!(
            (v.section.fill, v.section.fill_color),
            (Some(false), Some([0, 0, 0]))
        );
    }

    #[test]
    fn a_camera_with_an_aspect_ratio_opens_with_its_vertical_angle() {
        // KB-27: the stored angle is across the frame when a ratio is set.
        let mut c = parallel([0.0, 0.0, 5.0], 0.0);
        c.perspective = true;
        c.fov_deg = 83.97;
        c.aspect_ratio = 2.0;
        let s = camera_state(&c, &HewModel::default());
        let want = 2.0 * trig::atan(trig::tan(83.97f64.to_radians() / 2.0) / 2.0).to_degrees();
        assert!((s.fov_deg - want).abs() < 1e-9, "{}", s.fov_deg);
        assert!((s.fov_deg - 48.4).abs() < 0.1, "{}", s.fov_deg);
        // The framing height follows the vertical angle.
        assert!(
            (s.parallel_height - CameraState::height_at_target(s.eye, s.target, s.fov_deg)).abs()
                < 1e-12
        );
        // No ratio: the angle is already vertical and stays.
        c.aspect_ratio = 0.0;
        assert_eq!(camera_state(&c, &HewModel::default()).fov_deg, 83.97);
    }

    #[test]
    fn a_camera_an_earlier_hew_wrote_with_a_ratio_keeps_its_stored_angle() {
        // An earlier Hew wrote its vertical angle beside a ratio, with no
        // `fov_across` mark: the angle opens as stored. Today's Hew marks
        // its files, and the angle is across the frame again.
        let mut c = parallel([0.0, 0.0, 5.0], 0.0);
        c.perspective = true;
        c.fov_deg = 35.0;
        c.aspect_ratio = 1.5;
        let old = HewModel {
            written_by_hew: true,
            ..HewModel::default()
        };
        assert_eq!(camera_state(&c, &old).fov_deg, 35.0);
        let new = HewModel {
            written_by_hew: true,
            fov_across: true,
            ..HewModel::default()
        };
        let want = 2.0 * trig::atan(trig::tan(35f64.to_radians() / 2.0) / 1.5).to_degrees();
        assert!((camera_state(&c, &new).fov_deg - want).abs() < 1e-9);
        // A file Hew did not write is across the frame, mark or none.
        assert!((camera_state(&c, &HewModel::default()).fov_deg - want).abs() < 1e-9);
    }

    #[test]
    fn a_match_photo_cameras_image_width_and_ratio_open_in_meters() {
        let mut c = parallel([0.0, 0.0, 155.0], 20.0);
        let s = camera_state(&c, &HewModel::default());
        assert_eq!(
            (s.image_width, s.aspect_ratio),
            (None, None),
            "zero is unset"
        );
        // The file stores the width in inches.
        c.image_width = 1000.0;
        c.aspect_ratio = 1.5;
        let s = camera_state(&c, &HewModel::default());
        assert!(
            (s.image_width.unwrap() - 25.4).abs() < 1e-9,
            "{:?}",
            s.image_width
        );
        assert_eq!(s.aspect_ratio, Some(1.5));
        // Garbage is unset, not carried.
        c.image_width = f64::NAN;
        c.aspect_ratio = -1.0;
        let s = camera_state(&c, &HewModel::default());
        assert_eq!((s.image_width, s.aspect_ratio), (None, None));
    }
}
