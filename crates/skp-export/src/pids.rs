//! Persistent ids, where a file's own numbering cannot simply be kept: a
//! release that stores none ([`rebind_to_written`]) and ids at the top of
//! their range ([`lower_high_pids`]).

use std::collections::{BTreeMap, BTreeSet};

use kernel::Document;
use skp_import::AnnotationOrigin;
use skpwright::Model;

use crate::{Origin, SkpSource, Target};

/// The highest id a save starts from. What a save adds is numbered from the
/// highest id the file holds, here and again in the writer, so that id
/// leaves room for more entities than a model can hold.
pub(crate) const CEILING: u32 = u32::MAX - (1 << 28);

/// Every persistent id in `m`, an entity's own or a reference to one.
fn each_pid(m: &mut Model, f: &mut impl FnMut(&mut u32)) {
    fn anchor(a: &mut skpwright::Anchor, f: &mut impl FnMut(&mut u32)) {
        a.entity.iter_mut().for_each(&mut *f);
        a.path.iter_mut().for_each(&mut *f);
        a.second.iter_mut().for_each(&mut *f);
        a.second_path.iter_mut().for_each(&mut *f);
    }
    for r in &mut m.geometry {
        r.mesh.vertex_pids.iter_mut().for_each(&mut *f);
        r.mesh.edges.iter_mut().for_each(|x| f(&mut x.pid));
        r.mesh.faces.iter_mut().for_each(|x| f(&mut x.pid));
        r.placed.iter_mut().for_each(|x| f(&mut x.pid));
        r.sections.iter_mut().for_each(|x| f(&mut x.pid));
        r.curves.iter_mut().for_each(|x| f(&mut x.pid));
        r.guide_points.iter_mut().for_each(|x| f(&mut x.pid));
        r.polylines.iter_mut().for_each(|x| f(&mut x.pid));
        r.images.iter_mut().for_each(|x| f(&mut x.pid));
        r.active_section.iter_mut().for_each(&mut *f);
        r.relationships.iter_mut().flatten().for_each(&mut *f);
    }
    for t in &mut m.texts {
        f(&mut t.pid);
        anchor(&mut t.anchor, f);
    }
    for d in &mut m.dimensions {
        f(&mut d.pid);
        anchor(&mut d.start, f);
        anchor(&mut d.end, f);
    }
    for d in &mut m.radial_dimensions {
        f(&mut d.pid);
        d.edge.iter_mut().for_each(&mut *f);
    }
    m.guides.iter_mut().for_each(|x| f(&mut x.pid));
    m.instances.iter_mut().for_each(|x| f(&mut x.pid));
    for s in &mut m.scenes {
        s.hidden_entities.iter_mut().for_each(&mut *f);
        s.active_section_planes.iter_mut().for_each(&mut *f);
    }
    m.features.snaps.iter_mut().for_each(|x| f(&mut x.pid));
    for p in &mut m.features.procedures {
        p.results.iter_mut().for_each(|x| f(&mut x.pid));
    }
}

/// `o` with its placement's id replaced by what `f` gives for it; `None`
/// when `f` has none. (An origin that names no placement is unchanged.)
fn origin_with(o: Origin, f: impl Fn(u32) -> Option<u32>) -> Option<Origin> {
    Some(match o {
        Origin::GroupGeometry { pid } => Origin::GroupGeometry { pid: f(pid)? },
        Origin::GroupOwnGeometry { pid } => Origin::GroupOwnGeometry { pid: f(pid)? },
        Origin::Group { pid } => Origin::Group { pid: f(pid)? },
        Origin::Instance { pid } => Origin::Instance { pid: f(pid)? },
        Origin::Image { pid } => Origin::Image { pid: f(pid)? },
        Origin::Loose | Origin::DefinitionGeometry { .. } => o,
    })
}

/// Gives each id of `model` above [`CEILING`] one just past the highest id
/// below it, everywhere the model and `source`, recorded against it, name
/// it: a file may number an entity at the very top of the range, which
/// leaves no id for what the save adds. Two entities have the same id
/// after exactly when they had before.
pub(crate) fn lower_high_pids(model: &mut Model, source: &mut SkpSource) {
    let (mut low, mut high) = (0, false);
    each_pid(model, &mut |p| {
        if *p > CEILING {
            high = true;
        } else {
            low = low.max(*p);
        }
    });
    if !high {
        return;
    }
    let mut lowered: BTreeMap<u32, u32> = BTreeMap::new();
    let mut next = low;
    each_pid(model, &mut |p| {
        if *p > CEILING {
            *p = *lowered.entry(*p).or_insert_with(|| {
                next += 1;
                next
            });
        }
    });
    let now = |p: u32| lowered.get(&p).copied().unwrap_or(p);
    for ns in source.nodes.values_mut() {
        if let Some(o) = origin_with(ns.origin, |p| Some(now(p))) {
            ns.origin = o;
        }
        for p in &mut ns.path {
            *p = now(*p);
        }
    }
    if let Some(unread) = source.unread.as_mut() {
        *unread = unread.iter().map(|&p| now(p)).collect();
    }
    for a in source.annotations.values_mut() {
        match &mut a.origin {
            AnnotationOrigin::Text { pid, .. }
            | AnnotationOrigin::Dimension { pid, .. }
            | AnnotationOrigin::RadialDimension { pid, .. } => *pid = now(*pid),
        }
    }
}

/// Puts the ids `source` records, those of `model`, in the numbering of
/// `written`: the file `model` was written as, read back.
///
/// A release that stores no persistent ids gives each entity its place in
/// the file as its id when read, so the next save, which reads the file,
/// would find another entity, or none, under an id the model had.
///
/// `false` when some record's entity is not found in the file: those records
/// are gone from `source`, which no longer tells what the document holds.
fn rebind_to_written(source: &mut SkpSource, model: &Model, written: &Model) -> bool {
    let w = Written::of(model, written);
    let records = |s: &SkpSource| {
        let unread = s.unread.as_ref().map_or(0, BTreeSet::len);
        s.nodes.len() + unread + s.annotations.len()
    };
    let before = records(source);
    source.nodes.retain(|_, ns| {
        let ids = match ns.origin {
            Origin::Image { .. } => &w.images,
            _ => &w.placed,
        };
        match origin_with(ns.origin, |p| ids.get(&p).copied()) {
            Some(o) => {
                ns.origin = o;
                true
            }
            None => false,
        }
    });
    if let Some(unread) = source.unread.as_mut() {
        *unread = unread
            .iter()
            .filter_map(|p| w.placed.get(p).copied())
            .collect();
    }
    source.annotations.retain(|_, a| {
        let (ids, index, pid) = match &mut a.origin {
            AnnotationOrigin::Text { index, pid } => (&w.texts, index, pid),
            AnnotationOrigin::Dimension { index, pid } => (&w.dimensions, index, pid),
            AnnotationOrigin::RadialDimension { index, pid } => (&w.radials, index, pid),
        };
        match ids.get(pid) {
            Some(&(i, p)) => {
                (*index, *pid) = (i, p);
                true
            }
            None => false,
        }
    });
    records(source) == before
}

/// `source`, recorded for `model`, in the numbering of `bytes`, the file it
/// was written as for a release that stores no persistent ids, with the
/// paths of `doc`'s nodes in it.
///
/// When the file does not read back whole, or some record finds no entity in
/// it, the next save cannot build on it: content the document never read
/// would be dropped as the document's own, or an annotation written beside
/// the file's. That save builds on `earlier` again, the source this one was
/// built on, which still tells what the document holds of it: its records
/// and paths stay those of its own file, and it names `target` as what the
/// document was saved as. Without one the document wrote the file alone and
/// holds all of it, so a record less only means that node is written again.
pub(crate) fn rebound(
    mut source: SkpSource,
    doc: &Document,
    target: Target,
    model: &Model,
    bytes: &[u8],
    earlier: Option<&SkpSource>,
) -> SkpSource {
    let whole = match Model::parse(bytes) {
        Ok(w) if !skp_import::read_in_part(&w) => rebind_to_written(&mut source, model, &w),
        _ => false,
    };
    match earlier {
        Some(earlier) if !whole => SkpSource {
            saved_as: Some(target),
            ..earlier.clone()
        },
        _ => {
            crate::source::record_paths(doc, &mut source.nodes);
            source
        }
    }
}

/// The entities of a model in the file it was written as: the id each had
/// in the model to the one it is read back with (an annotation's with its
/// place in its list).
#[derive(Default)]
struct Written {
    placed: BTreeMap<u32, u32>,
    images: BTreeMap<u32, u32>,
    texts: BTreeMap<u32, (usize, u32)>,
    dimensions: BTreeMap<u32, (usize, u32)>,
    radials: BTreeMap<u32, (usize, u32)>,
}

impl Written {
    /// Both models are walked from the root together. A list is written in
    /// its own order, so its placements pair by position, and what a pair
    /// places pairs with it.
    fn of(model: &Model, written: &Model) -> Self {
        let (a, b) = (Lists::of(model), Lists::of(written));
        let mut out = Self::default();
        let mut defs: BTreeMap<usize, usize> = BTreeMap::new();
        let mut taken: BTreeSet<usize> = BTreeSet::new();
        if let (Some(&ra), Some(&rb)) = (a.run_of.get(&None), b.run_of.get(&None)) {
            out.walk(&a, &b, ra, rb, &mut defs, &mut taken);
        }
        // Definitions nothing places (a library component): by a name only
        // one of those left has.
        let left = |l: &Lists, done: &dyn Fn(usize) -> bool| {
            let mut by_name: BTreeMap<String, Option<usize>> = BTreeMap::new();
            for (i, d) in l.model.definitions.iter().enumerate() {
                if !done(i) {
                    by_name
                        .entry(d.name.clone())
                        .and_modify(|at| *at = None)
                        .or_insert(Some(i));
                }
            }
            by_name
        };
        let in_model = left(&a, &|i| defs.contains_key(&i));
        let in_written = left(&b, &|i| taken.contains(&i));
        for (name, da) in in_model {
            let (Some(da), Some(Some(db))) = (da, in_written.get(&name).copied()) else {
                continue;
            };
            if defs.contains_key(&da) || !taken.insert(db) {
                continue;
            }
            defs.insert(da, db);
            if let (Some(ra), Some(rb)) = (a.run_of_def(da), b.run_of_def(db)) {
                out.walk(&a, &b, ra, rb, &mut defs, &mut taken);
            }
        }
        // The list of `written` that stands for the one holding an
        // annotation of `model`.
        let owner_in_written = |map: Option<usize>| -> Option<Option<usize>> {
            let Some(map) = map else { return Some(None) };
            let da = *a.def_of_map.get(&map)?;
            Some(Some(*defs.get(&da)?))
        };
        let owner = |map: Option<usize>| -> Option<Option<usize>> {
            let Some(map) = map else { return Some(None) };
            Some(Some(*b.def_of_map.get(&map)?))
        };
        out.texts = pair_annotations(
            model
                .texts
                .iter()
                .map(|t| (owner_in_written(t.def_index), t.pid, t.content.clone())),
            written
                .texts
                .iter()
                .map(|t| (owner(t.def_index), t.pid, t.content.clone())),
        );
        let dimension = |d: &skpwright::Dimension| format!("{:.4} {}", d.offset_m, d.text_override);
        out.dimensions = pair_annotations(
            model
                .dimensions
                .iter()
                .map(|d| (owner_in_written(d.def_index), d.pid, dimension(d))),
            written
                .dimensions
                .iter()
                .map(|d| (owner(d.def_index), d.pid, dimension(d))),
        );
        let radial = |d: &skpwright::RadialDimension| format!("{} {}", d.diameter, d.text_override);
        out.radials = pair_annotations(
            model
                .radial_dimensions
                .iter()
                .map(|d| (owner_in_written(d.def_index), d.pid, radial(d))),
            written
                .radial_dimensions
                .iter()
                .map(|d| (owner(d.def_index), d.pid, radial(d))),
        );
        out
    }

    /// Pairs the placements of list `ra` of `a` with those of list `rb` of
    /// `b`, and of every list they place. A list that does not pair whole
    /// pairs nothing.
    fn walk(
        &mut self,
        a: &Lists,
        b: &Lists,
        ra: usize,
        rb: usize,
        defs: &mut BTreeMap<usize, usize>,
        taken: &mut BTreeSet<usize>,
    ) {
        let mut todo = vec![(ra, rb)];
        while let Some((ra, rb)) = todo.pop() {
            let (la, lb) = (a.list(ra), b.list(rb));
            if la.len() != lb.len() {
                continue;
            }
            let mut fresh: BTreeMap<usize, usize> = BTreeMap::new();
            let mut fresh_taken: BTreeSet<usize> = BTreeSet::new();
            let whole = la.iter().zip(&lb).all(|(x, y)| {
                x.kind == y.kind
                    && match defs.get(&x.def).or_else(|| fresh.get(&x.def)) {
                        Some(&d) => d == y.def,
                        None => {
                            fresh.insert(x.def, y.def);
                            !taken.contains(&y.def) && fresh_taken.insert(y.def)
                        }
                    }
            });
            if !whole {
                continue;
            }
            for (x, y) in la.iter().zip(&lb) {
                let ids = match x.kind {
                    Kind::Image => &mut self.images,
                    _ => &mut self.placed,
                };
                ids.insert(x.pid, y.pid);
            }
            for (da, db) in fresh {
                defs.insert(da, db);
                taken.insert(db);
                if let (Some(ra), Some(rb)) = (a.run_of_def(da), b.run_of_def(db)) {
                    todo.push((ra, rb));
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Group,
    Component,
    Image,
}

/// One placement of a list: its id and the definition (by position) it
/// places.
struct Placed {
    kind: Kind,
    pid: u32,
    def: usize,
}

/// A model's lists by the definitions they belong to.
struct Lists<'m> {
    model: &'m Model,
    /// Definition map index (`None`: the root) -> its list.
    run_of: BTreeMap<Option<usize>, usize>,
    /// Definition map index -> its position.
    def_of_map: BTreeMap<usize, usize>,
    /// The definition a placement's reference names.
    def_of_ref: BTreeMap<u32, usize>,
}

impl<'m> Lists<'m> {
    fn of(model: &'m Model) -> Self {
        let mut run_of = BTreeMap::new();
        for (ri, r) in model.geometry.iter().enumerate() {
            run_of.entry(r.def_index).or_insert(ri);
        }
        Self {
            model,
            run_of,
            def_of_map: model
                .definitions
                .iter()
                .enumerate()
                .filter_map(|(i, d)| Some((d.map_index?, i)))
                .collect(),
            def_of_ref: model.definition_links.iter().copied().collect(),
        }
    }

    fn run_of_def(&self, def: usize) -> Option<usize> {
        let map = self.model.definitions.get(def)?.map_index?;
        self.run_of.get(&Some(map)).copied()
    }

    /// The placements and placed images of list `ri` a file holds: one
    /// whose definition the model does not have is not written.
    fn list(&self, ri: usize) -> Vec<Placed> {
        let r = &self.model.geometry[ri];
        let placed = r.placed.iter().map(|p| {
            let kind = if p.is_group {
                Kind::Group
            } else {
                Kind::Component
            };
            (kind, p.pid, p.defref)
        });
        let images = r.images.iter().map(|im| (Kind::Image, im.pid, im.defref));
        placed
            .chain(images)
            .filter_map(|(kind, pid, defref)| {
                let def = *self.def_of_ref.get(&defref)?;
                Some(Placed { kind, pid, def })
            })
            .collect()
    }
}

/// Pairs the annotations of a model with those read back, list by list:
/// each is (the definition of the written file it is in, its id, what it
/// says). A list is written in order, so one read back with as many, each
/// saying the same, pairs by position. In any other list which is which is
/// not known (two may say the same), and none of it pairs.
fn pair_annotations(
    model: impl Iterator<Item = (Option<Option<usize>>, u32, String)>,
    written: impl Iterator<Item = (Option<Option<usize>>, u32, String)>,
) -> BTreeMap<u32, (usize, u32)> {
    let mut lists: BTreeMap<Option<usize>, Vec<(u32, String)>> = BTreeMap::new();
    for (owner, pid, says) in model {
        if let Some(owner) = owner {
            lists.entry(owner).or_default().push((pid, says));
        }
    }
    let mut read: BTreeMap<Option<usize>, Vec<(usize, u32, String)>> = BTreeMap::new();
    for (i, (owner, pid, says)) in written.enumerate() {
        if let Some(owner) = owner {
            read.entry(owner).or_default().push((i, pid, says));
        }
    }
    let mut out = BTreeMap::new();
    for (owner, ours) in lists {
        let theirs = read.remove(&owner).unwrap_or_default();
        let whole = ours.len() == theirs.len() && ours.iter().zip(&theirs).all(|(o, t)| o.1 == t.2);
        if whole {
            out.extend(
                ours.iter()
                    .zip(&theirs)
                    .map(|((pid, _), (index, now, _))| (*pid, (*index, *now))),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Author;

    fn source() -> SkpSource {
        SkpSource {
            bytes: Vec::new(),
            nodes: BTreeMap::new(),
            defs: BTreeMap::new(),
            loose: 0,
            annotations: BTreeMap::new(),
            unread: None,
            layers: BTreeMap::new(),
            scenes: BTreeMap::new(),
            loose_sketches: BTreeMap::new(),
            root_drawing: false,
            materials: BTreeMap::new(),
            sketch_tags: None,
            saved_as: None,
        }
    }

    fn model(map: usize) -> Model {
        let mut m = Model::default();
        m.geometry.push(skpwright::GeometryRun::default());
        for map in [1, map] {
            m.definitions.push(skpwright::Definition {
                name: format!("D{map}"),
                map_index: Some(map),
                ..Default::default()
            });
            m.definition_links
                .push((map as u32, m.definitions.len() - 1));
        }
        m
    }

    #[test]
    fn a_new_definition_takes_a_free_number_when_the_file_uses_the_highest() {
        let doc = kernel::Document::new();
        for (top, want) in [(7, [8, 9]), (u32::MAX as usize, [2, 3])] {
            let mut a = Author::on_source(&doc, model(top), source());
            for want in want {
                let map = a.definition("New".into(), skpwright::DefinitionKind::Group);
                assert_eq!(map, want);
            }
            let links = &a.model.definition_links;
            assert!(
                links.windows(2).all(|w| w[0].0 < w[1].0),
                "in order, as the writer searches them: {links:?}"
            );
            for &(map, di) in links {
                assert_eq!(a.model.definitions[di].map_index, Some(map as usize));
            }
        }
    }

    /// Two lists of texts, "a" twice and "b", under ids from `first`.
    fn said(first: u32, says: &[&str]) -> Vec<(Option<Option<usize>>, u32, String)> {
        (first..)
            .zip(says)
            .map(|(pid, s)| (Some(None), pid, s.to_string()))
            .collect()
    }

    #[test]
    fn annotations_pair_only_in_a_list_read_back_whole() {
        let pair = |ours: &[&str], theirs: &[&str]| {
            pair_annotations(said(10, ours).into_iter(), said(1, theirs).into_iter())
        };
        let whole = pair(&["a", "a", "b"], &["a", "a", "b"]);
        assert_eq!(whole, [(10, (0, 1)), (11, (1, 2)), (12, (2, 3))].into());
        // One of the twins left out: either may be the one that is there.
        assert!(pair(&["a", "a", "b"], &["a", "b"]).is_empty());
        // As many, in another order.
        assert!(pair(&["a", "b"], &["b", "a"]).is_empty());
    }

    /// A save over `earlier` that wrote a placement never read in (pid 5)
    /// beside one of the document's.
    fn saved_over() -> (Model, SkpSource, SkpSource) {
        let mut m = model(2);
        m.geometry[0].placed = [(5, 1), (6, 2)]
            .map(|(pid, defref)| skpwright::PlacedInstance {
                pid,
                defref,
                ..Default::default()
            })
            .to_vec();
        let mut saved = source();
        saved.unread = Some([5].into());
        let mut earlier = source();
        earlier.bytes = vec![7];
        earlier.unread = Some([50].into());
        (m, saved, earlier)
    }

    #[test]
    fn a_file_missing_a_placement_leaves_the_earlier_source() {
        let (m, saved, _) = saved_over();
        let mut whole = m.clone();
        for (at, p) in whole.geometry[0].placed.iter_mut().enumerate() {
            p.pid = 100 + at as u32;
        }
        let mut s = saved.clone();
        assert!(rebind_to_written(&mut s, &m, &whole));
        assert_eq!(s.unread, Some([100].into()));
        let mut short = whole;
        short.geometry[0].placed.pop();
        assert!(!rebind_to_written(&mut saved.clone(), &m, &short));
    }

    #[test]
    fn a_file_that_does_not_read_back_leaves_the_earlier_source() {
        let (m, saved, earlier) = saved_over();
        let (doc, r8) = (Document::new(), Target::Release(skpwright::Release::R8));
        let next = rebound(saved.clone(), &doc, r8, &m, b"not a file", Some(&earlier));
        assert_eq!((&next.bytes, &next.unread), (&vec![7], &Some([50].into())));
        // A recovery saves over the document's file, so in its version.
        assert_eq!(next.target(), r8);
        let recovered = SkpSource::from_blob(&next.to_blob()).unwrap();
        assert_eq!(recovered.target(), r8);
        // A file written from the document alone has no earlier one.
        let next = rebound(saved, &doc, r8, &m, b"not a file", None);
        assert!(next.bytes.is_empty());
        assert_eq!(next.saved_as, None);
    }

    /// The paths of the earlier source are where its file has each node,
    /// not where the document, regrouped since, has it.
    #[test]
    fn an_earlier_source_keeps_the_paths_of_its_own_file() {
        let (m, mut saved, mut earlier) = saved_over();
        let mut doc = Document::new();
        let plane = kernel::Plane::from_point_normal(
            kernel::Point3::ORIGIN,
            kernel::Vec3::new(0.0, 0.0, 1.0),
        );
        let s = doc.add_sketch(plane.unwrap());
        let at = |i: usize| {
            let (x, y) = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)][i % 4];
            kernel::Point3::new(x, y, 0.0)
        };
        for i in 0..4 {
            doc.sketch_mut(s)
                .unwrap()
                .add_segment(at(i), at(i + 1))
                .unwrap();
        }
        let r = doc.extrudable_regions(s).unwrap()[0];
        let solid = doc.extrude_region(s, r, 1.0).unwrap().0;
        let sid = doc.sid_of(&kernel::EntityRef::Object(solid)).unwrap();
        // Read from a group (7) it is no longer in.
        let node = crate::source::NodeSource {
            origin: Origin::GroupGeometry { pid: 9 },
            geometry: 1,
            node: 1,
            path: vec![7, 9],
            at: Some((1, 0)),
        };
        earlier.nodes.insert(sid, node.clone());
        saved.nodes.insert(sid, node.clone());
        let r8 = Target::Release(skpwright::Release::R8);
        let next = rebound(saved, &doc, r8, &m, b"not a file", Some(&earlier));
        assert_eq!(next.nodes, [(sid, node)].into());
    }

    #[test]
    fn lowering_keeps_every_reference_and_leaves_ordinary_ids_alone() {
        let mut m = model(2);
        m.geometry[0].placed = [5, u32::MAX]
            .map(|pid| skpwright::PlacedInstance {
                pid,
                ..Default::default()
            })
            .to_vec();
        m.texts.push(skpwright::Text {
            pid: CEILING + 1,
            anchor: skpwright::Anchor {
                path: vec![u32::MAX],
                entity: Some(5),
                ..Default::default()
            },
            ..Default::default()
        });
        let mut s = source();
        s.unread = Some([5, u32::MAX].into());
        lower_high_pids(&mut m, &mut s);
        let pids: Vec<u32> = m.geometry[0].placed.iter().map(|p| p.pid).collect();
        assert_eq!(pids, [5, 6]);
        assert_eq!((m.texts[0].pid, m.texts[0].anchor.entity), (7, Some(5)));
        assert_eq!(m.texts[0].anchor.path, [6]);
        assert_eq!(s.unread, Some([5, 6].into()));
    }
}
