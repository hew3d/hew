//! Copy, cut and paste of **drawing** (v1.5 decisions D3, KB-46).
//!
//! A clipboard item is a saved [`Document`], and a document already holds
//! world sketches, so the copied drawing travels as the item's world
//! sketches: one per source plane for ordinary drawing, one per detached
//! source sketch ([`Document::extract_clipboard_item_with_drawing`]). No
//! file-format change.
//!
//! A carried sketch keeps its source's tags: drawing is merged only with
//! drawing on the same plane carrying the same tags, and a paste puts the
//! tags on the sketches it creates. Pasted lines that run into drawing
//! already there join its sketch and take that sketch's tags.
//!
//! A paste of drawing is a **draw at the destination**
//! ([`DrawingInsert::Draw`]): each carried sketch is posed and drawn through
//! the drafting engine on the posed plane, with the participants a draw
//! there would have ([`Document::draft_participants`]), so a shape pasted
//! onto a solid's face imprints it, a shape pasted over other drawing
//! arranges with it, and a shape pasted in space is a free sketch. A
//! detached shape stays detached: it lands as one new detached sketch and
//! arranges with nothing. The test of the rule is that a paste gives what
//! Move with the copy modifier gives for the same selection and
//! displacement.

use super::draft::{along, planes_coincide};
use super::*;
use crate::sketch::{SketchEdgeId, SketchIslandId};

/// The label of the one undo step a paste of drawing records (the app
/// shows its localized twin through the `paste` history kind).
pub(crate) const PASTE_LABEL: &str = "Paste";

/// What a clipboard copy takes from the drawing
/// ([`Document::extract_clipboard_item_with_drawing`]).
#[derive(Debug, Clone, PartialEq)]
pub enum DrawnSource {
    /// A whole free sketch of the world frame, its detached flag kept.
    Sketch(SketchId),
    /// Some islands of a free sketch of the world frame (a ring's hole is
    /// its own island: name it to keep the ring a ring).
    Islands(SketchId, Vec<SketchIslandId>),
    /// The drawing edges a plane's listing names by key
    /// ([`Document::plane_units`] over `plane`, `frame`, `objects`): free
    /// drawing and drawing on solids alike, read through a read-only lift.
    /// Only the world frame (`frame == None`) copies; drawing inside a
    /// component definition is refused as a copy inside a component is.
    PlaneKeys {
        /// The plane the keys were listed on.
        plane: Plane,
        /// The frame they were listed in.
        frame: Option<ComponentId>,
        /// The objects that took part in the listing.
        objects: Vec<ObjectId>,
        /// The listing keys of the edges to copy.
        keys: Vec<u64>,
    },
}

/// What [`Document::insert_document`] does with the item's world sketches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DrawingInsert {
    /// Not carried, counted in [`InsertReport::world_sketches_skipped`]:
    /// a Library insert.
    #[default]
    Skip,
    /// Drawn at the destination: a clipboard paste (module docs).
    Draw,
}

/// One carried sketch a paste drew ([`InsertReport::drawn`]).
#[derive(Debug, Clone, PartialEq)]
pub struct DrawnInsert {
    /// The posed plane it was drawn on.
    pub plane: Plane,
    /// The new detached sketch, for a detached shape; `None` for ordinary
    /// drawing, which arranged with the plane's.
    pub detached: Option<SketchId>,
    /// Every pasted segment, posed (world coordinates): where the pasted
    /// shapes are found again afterwards, by geometry.
    pub anchors: Vec<(Point3, Point3)>,
}

impl Document {
    /// The clipboard copy of a selection of nodes AND drawing:
    /// [`Document::extract_clipboard_item`] of `roots`, with `drawing`
    /// carried as the item's world sketches (module docs) in item
    /// coordinates. The item re-origins to the bottom center of the nodes
    /// and the drawing together (axes at identity), so
    /// [`Document::extract_placement_with_drawing`] and the cursor anchor
    /// agree for drawing-only and mixed copies. Read-only.
    ///
    /// `roots` may be empty when `drawing` is not.
    ///
    /// # Errors
    /// As [`Document::extract_item`], and:
    /// - [`DocumentError::EmptyComponent`] — both are empty, or the drawing
    ///   resolves to no edge and `roots` is empty.
    /// - [`DocumentError::ExplodeSessionScope`] — a component session is
    ///   open, or a source is drawing inside a component definition.
    /// - [`DocumentError::UnknownSketch`] — a stale, deleted sketch.
    /// - [`DocumentError::Sketch`] — a stale island or key
    ///   ([`SketchError::UnknownIsland`], [`SketchError::UnknownEdge`]).
    pub fn extract_clipboard_item_with_drawing(
        &self,
        roots: &[NodeId],
        drawing: &[DrawnSource],
        origin: &str,
    ) -> Result<Document, DocumentError> {
        let mut item = self.extract_item_origin(roots, drawing, false, Some(origin))?;
        self.tag_carried(drawing, &mut item)?;
        Ok(item)
    }

    /// Puts each source's tags on the sketch of `item` that carries it, and
    /// registers them in the item with this document's hidden flags.
    fn tag_carried(
        &self,
        drawing: &[DrawnSource],
        item: &mut Document,
    ) -> Result<(), DocumentError> {
        if self.sketch_tags.is_empty() {
            return Ok(());
        }
        // The item's world sketches are the drawing's, inserted in order.
        let carried = item.carried_drawing();
        let tagged = self.tagged_drawing(drawing)?;
        debug_assert_eq!(carried.len(), tagged.len(), "carried drawing out of step");
        for (id, (_, tags)) in carried.into_iter().zip(tagged) {
            if tags.is_empty() {
                continue;
            }
            for path in &tags {
                let hidden = self.tag_meta.get(path).copied().unwrap_or(false);
                item.register_tag(path.clone(), hidden);
            }
            item.sketch_tags.insert(id, tags);
        }
        Ok(())
    }

    /// [`Document::extract_placement`] for a copy of nodes and drawing
    /// ([`Document::extract_clipboard_item_with_drawing`]): the item→world
    /// transform that lands a paste exactly over what was copied.
    pub fn extract_placement_with_drawing(
        &self,
        nodes: &[NodeId],
        drawing: &[DrawnSource],
    ) -> Option<Transform> {
        self.extract_placement_drawing(nodes, drawing)
    }

    /// The world sketches of an item that a paste of drawing carries
    /// ([`DrawingInsert::Draw`]): the live free sketches of its world
    /// frame, in id order. A placement ghost draws these too.
    pub fn carried_drawing(&self) -> Vec<SketchId> {
        self.sketches
            .keys()
            .filter(|s| self.is_free_world_sketch(*s))
            .collect()
    }

    /// Whether `s` is a live free sketch of the world frame: not deleted,
    /// and held by no object, group, or definition.
    pub(crate) fn is_free_world_sketch(&self, s: SketchId) -> bool {
        self.sketches.contains_key(s)
            && !self.sketch_tombstoned(&s)
            && !self.object_sketches.contains_key(&s)
            && !self.group_sketches.contains_key(&s)
            && !self.def_sketches.contains_key(&s)
    }

    /// A copy's source sketch: live and of the world frame.
    fn clipboard_source_sketch(&self, s: SketchId) -> Result<&Sketch, DocumentError> {
        if !self.sketches.contains_key(s) || self.sketch_tombstoned(&s) {
            return Err(DocumentError::UnknownSketch);
        }
        if self.def_sketches.contains_key(&s) {
            return Err(DocumentError::ExplodeSessionScope);
        }
        Ok(&self.sketches[s])
    }

    /// The drawing `drawing` names, as world-space sketches: ordinary
    /// drawing merged into one sketch per plane and tag set (in first-seen
    /// order), then one sketch per detached source. Sources naming no edge
    /// contribute nothing. Read-only.
    pub(crate) fn clipboard_drawing(
        &self,
        drawing: &[DrawnSource],
    ) -> Result<Vec<Sketch>, DocumentError> {
        Ok(self
            .tagged_drawing(drawing)?
            .into_iter()
            .map(|(sk, _)| sk)
            .collect())
    }

    /// [`Document::clipboard_drawing`], each sketch with the tags of its
    /// source.
    fn tagged_drawing(&self, drawing: &[DrawnSource]) -> Result<Vec<TaggedSketch>, DocumentError> {
        let mut plain: Vec<TaggedSketch> = Vec::new();
        let mut detached: Vec<TaggedSketch> = Vec::new();
        for src in drawing {
            let parts = match src {
                DrawnSource::Sketch(s) => {
                    let sk = self.clipboard_source_sketch(*s)?;
                    let edges: Vec<SketchEdgeId> = sk.edges().keys().collect();
                    let mut out = sk.blank_like();
                    sk.replay_edges_into(&edges, &Transform::IDENTITY, &mut out)
                        .map_err(DocumentError::Sketch)?;
                    vec![(out, self.sketch_tags(*s).to_vec())]
                }
                DrawnSource::Islands(s, islands) => {
                    let sk = self.clipboard_source_sketch(*s)?;
                    let out = sk
                        .rebuild_islands_transformed(islands, &Transform::IDENTITY, sk.plane())
                        .map_err(DocumentError::Sketch)?;
                    vec![(out, self.sketch_tags(*s).to_vec())]
                }
                DrawnSource::PlaneKeys {
                    plane,
                    frame,
                    objects,
                    keys,
                } => {
                    if frame.is_some() {
                        return Err(DocumentError::ExplodeSessionScope);
                    }
                    let sk = self.plane_drawing_by_keys(*plane, *frame, objects, keys)?;
                    self.split_by_tags(sk)?
                }
            };
            for (sk, tags) in parts {
                if sk.edges().is_empty() {
                    continue;
                }
                if sk.detached() {
                    detached.push((sk, tags));
                    continue;
                }
                match plain
                    .iter_mut()
                    .find(|(q, t)| planes_coincide(&q.plane(), &sk.plane()) && same_tags(t, &tags))
                {
                    Some((into, _)) => {
                        let edges: Vec<SketchEdgeId> = sk.edges().keys().collect();
                        sk.replay_edges_into(&edges, &Transform::IDENTITY, into)
                            .map_err(DocumentError::Sketch)?;
                    }
                    None => plain.push((sk, tags)),
                }
            }
        }
        plain.extend(detached);
        Ok(plain)
    }

    /// A plane listing's drawing `sk`, divided by the tags of the sketches
    /// its lines are stored in: one sketch per tag set, or `sk` itself when
    /// they all agree. A connected shape stays whole and takes the tags most
    /// of its lines carry, as drawing that touches is kept in one sketch.
    fn split_by_tags(&self, sk: Sketch) -> Result<Vec<TaggedSketch>, DocumentError> {
        let tagged: Vec<(Segment, &[Vec<String>])> = self
            .sketches
            .iter()
            .filter(|&(s, q)| {
                !self.sketch_tombstoned(&s)
                    && !self.def_sketches.contains_key(&s)
                    && !self.sketch_tags_hidden(s)
                    && !q.detached()
                    && planes_coincide(&q.plane(), &sk.plane())
            })
            .flat_map(|(s, q)| {
                let tags = self.sketch_tags(s);
                segments(q).map(move |(_, seg)| (seg, tags))
            })
            .collect();
        if tagged.iter().all(|(_, t)| t.is_empty()) {
            return Ok(vec![(sk, Vec::new())]);
        }
        let of: BTreeMap<SketchEdgeId, &[Vec<String>]> = segments(&sk)
            .map(|(e, (a, b))| {
                let held = tagged.iter().find(|((c, d), _)| along(a, b, *c, *d));
                (e, held.map_or(&[][..], |&(_, t)| t))
            })
            .collect();
        let mut groups: Vec<(&[Vec<String>], Vec<SketchEdgeId>)> = Vec::new();
        for island in sk.islands().values() {
            let count =
                |t: &[Vec<String>]| island.edges.iter().filter(|&e| same_tags(of[e], t)).count();
            let mut tags: &[Vec<String>] = &[];
            let mut most = 0;
            for e in &island.edges {
                let n = count(of[e]);
                if n > most {
                    (tags, most) = (of[e], n);
                }
            }
            match groups.iter_mut().find(|(t, _)| same_tags(t, tags)) {
                Some((_, edges)) => edges.extend(island.edges.iter().copied()),
                None => groups.push((tags, island.edges.clone())),
            }
        }
        if let [(tags, _)] = groups[..] {
            return Ok(vec![(sk, tags.to_vec())]);
        }
        groups
            .into_iter()
            .map(|(tags, edges)| {
                let mut out = sk.blank_like();
                sk.replay_edges_into(&edges, &Transform::IDENTITY, &mut out)
                    .map_err(DocumentError::Sketch)?;
                Ok((out, tags.to_vec()))
            })
            .collect()
    }

    /// Registers the tags of the carried sketches this document does not
    /// have yet, with the item's hidden flags, as part of the paste.
    fn register_carried_tags(&mut self, item: &Document, carried: &[SketchId]) {
        let mut added: Vec<(Vec<String>, bool)> = Vec::new();
        for path in carried.iter().flat_map(|&s| item.sketch_tags(s)) {
            if !self.tag_meta.contains_key(path) {
                let hidden = item.tag_meta.get(path).copied().unwrap_or(false);
                self.register_tag(path.clone(), hidden);
                added.push((path.clone(), hidden));
            }
        }
        if added.is_empty() {
            return;
        }
        self.undo.push(DocAction::Imported {
            roots: Vec::new(),
            objects: Vec::new(),
            components: Vec::new(),
            instances: Vec::new(),
            groups: Vec::new(),
            guides: Vec::new(),
            tags: added,
            sketches: Vec::new(),
            annotations: Vec::new(),
            attrs: Vec::new(),
            geo: None,
        });
        self.commit_new_action();
    }

    /// Puts `tags` on what one carried sketch drew as ordinary drawing
    /// (`anchors`), where `before` is every sketch's lines ahead of that
    /// draw. A sketch the draw created takes them. A sketch that was there
    /// with other tags gives up the pasted shapes that stand clear of its
    /// own, which move to a new sketch with `tags`.
    fn tag_drawn(
        &mut self,
        before: &BTreeMap<SketchId, Vec<Segment>>,
        anchors: &[Segment],
        tags: &[Vec<String>],
    ) -> DocChange {
        let mut change = DocChange::default();
        let pasted = |(a, b): Segment| {
            anchors.iter().any(|&(c, d)| along(a, b, c, d))
                && !before.values().flatten().any(|&(c, d)| along(a, b, c, d))
        };
        let holders: Vec<SketchId> = self
            .sketches
            .iter()
            .filter(|&(s, q)| {
                !self.sketch_tombstoned(&s)
                    && !self.def_sketches.contains_key(&s)
                    && !q.detached()
                    && segments(q).any(|(_, seg)| pasted(seg))
            })
            .map(|(s, _)| s)
            .collect();
        for s in holders {
            if !before.contains_key(&s) {
                self.apply_sketch_tags(s, tags.to_vec());
                continue;
            }
            if same_tags(self.sketch_tags(s), tags) {
                continue;
            }
            let islands = islands_clear_of_the_rest(&self.sketches[s], &pasted);
            if islands.is_empty() {
                continue;
            }
            // A replay that refuses leaves the lines where they were drawn.
            let Ok(moved) = self.detach_transformed_islands(s, &islands, &Transform::IDENTITY)
            else {
                continue;
            };
            if let Some(&new) = moved.sketches_touched.get(1) {
                self.apply_sketch_tags(new, tags.to_vec());
                // Drawing on a solid stays the solid's.
                if let Some(&o) = self.object_sketches.get(&s) {
                    self.object_sketches.insert(new, o);
                }
            }
            merge_change(&mut change, moved);
        }
        change
    }

    /// The drawing half of a paste ([`DrawingInsert::Draw`]): each of
    /// `item`'s carried sketches posed by `pose` and drawn at the
    /// destination (module docs), in item order. The caller holds the
    /// history bracket. Returns what was drawn and the change. A carried
    /// sketch whose ordinary draft records nothing (landing exactly over
    /// what is there) is drawn again as a detached twin.
    ///
    /// A carried ordinary sketch landing over existing drawing by less
    /// than [`tol::MAKING`] is drawn exactly over it ([`paste_nudge`],
    /// v1.5 decisions D10a), so a paste a few microns off its original
    /// twins as one exactly over it does. A detached source is never
    /// nudged.
    pub(crate) fn draw_carried(
        &mut self,
        item: &Document,
        carried: &[SketchId],
        pose: &Transform,
        hidden: &BTreeSet<ObjectId>,
    ) -> Result<(Vec<DrawnInsert>, DocChange), DocumentError> {
        let mut drawn = Vec::with_capacity(carried.len());
        let mut change = DocChange::default();
        // Untagged drawing lands as any drawing does; only a paste carrying
        // tags keeps its shapes apart by them.
        let tagged = carried.iter().any(|&s| !item.sketch_tags(s).is_empty());
        if tagged {
            self.register_carried_tags(item, carried);
        }
        for &sid in carried {
            let src = &item.sketches[sid];
            let tags = item.sketch_tags(sid);
            let before: BTreeMap<SketchId, Vec<Segment>> = if tagged {
                self.sketches
                    .iter()
                    .filter(|&(s, _)| !self.sketch_tombstoned(&s))
                    .map(|(s, q)| (s, segments(q).map(|(_, seg)| seg).collect()))
                    .collect()
            } else {
                BTreeMap::new()
            };
            let edges: Vec<SketchEdgeId> = src.edges().keys().collect();
            let depth = self.undo.actions.len();
            let mut pose = *pose;
            let mut plane = pose
                .apply_plane_keeping_side(&src.plane())
                .map_err(DocumentError::Transform)?;
            // The exact vertices a nudged sketch lands on (D10a); empty: no
            // nudge, the replay writes the posed coordinates.
            let mut onto = Liftable::default();
            let (report, ch) = if src.detached() {
                let replay = |w: &mut Sketch| src.replay_edges_into(&edges, &pose, w);
                self.draft_detached_new(plane, None, PASTE_LABEL, replay)?
            } else {
                let objects: Vec<ObjectId> = self
                    .draft_participants(plane, None)
                    .into_iter()
                    .filter(|o| !hidden.contains(o))
                    .collect();
                // `draft`, opened by hand so the nudge reads the lift the
                // draft arranges with.
                self.begin_draft(plane, None, &objects, PASTE_LABEL)?;
                let lifted = Liftable::new(
                    self.draft_sketch()
                        .expect("just opened")
                        .vertices()
                        .values()
                        .map(|v| v.position),
                );
                if let Some(d) = paste_nudge(src, &pose, &lifted) {
                    pose = pose.then(&Transform::translation(d));
                    plane = match pose.apply_plane_keeping_side(&src.plane()) {
                        Ok(p) => p,
                        Err(e) => {
                            self.cancel_draft();
                            return Err(DocumentError::Transform(e));
                        }
                    };
                    onto = lifted;
                }
                let snap = |q: Point3| onto.snap(q);
                let edited = src.replay_edges_into_snapped(
                    &edges,
                    &pose,
                    &snap,
                    self.draft_sketch_mut().expect("just opened"),
                );
                if let Err(e) = edited {
                    self.cancel_draft();
                    return Err(DocumentError::Sketch(e));
                }
                let lowered = self.end_draft();
                if lowered.is_err() {
                    self.cancel_draft();
                }
                lowered?
            };
            // A carried sketch that drew nothing new (landing exactly over
            // what is there) makes a detached twin instead: the same replay,
            // inside this paste's history bracket.
            let mut twin = None;
            if !src.detached() && !edges.is_empty() && self.undo.actions.len() == depth {
                // A failed twin cancels its own draft (`run_open_draft`), so
                // nothing half-recorded stays in the bracket: the paste
                // goes on as it did before twins (D3).
                let snap = |q: Point3| onto.snap(q);
                let replay =
                    |w: &mut Sketch| src.replay_edges_into_snapped(&edges, &pose, &snap, w);
                if let Ok((twin_report, twin_ch)) =
                    self.draft_detached_new(plane, None, PASTE_LABEL, replay)
                {
                    twin = twin_report.sketches.first().copied();
                    merge_change(&mut change, twin_ch);
                }
            }
            let anchors: Vec<Segment> = src
                .edges()
                .values()
                .map(|e| {
                    (
                        onto.snap(pose.apply_point(src.vertices()[e.from].position)),
                        onto.snap(pose.apply_point(src.vertices()[e.to].position)),
                    )
                })
                .collect();
            let detached = if src.detached() {
                report.sketches.first().copied()
            } else {
                twin
            };
            merge_change(&mut change, ch);
            match detached {
                Some(new) if !tags.is_empty() => self.apply_sketch_tags(new, tags.to_vec()),
                Some(_) => {}
                None if tagged => {
                    merge_change(&mut change, self.tag_drawn(&before, &anchors, tags));
                }
                None => {}
            }
            drawn.push(DrawnInsert {
                plane,
                detached,
                anchors,
            });
        }
        Ok((drawn, change))
    }
}

/// A carried sketch with the tag paths of its source.
type TaggedSketch = (Sketch, Vec<Vec<String>>);

/// A line segment by its ends.
type Segment = (Point3, Point3);

/// Each edge of `sk` with its ends.
fn segments(sk: &Sketch) -> impl Iterator<Item = (SketchEdgeId, Segment)> + '_ {
    sk.edges().iter().map(|(id, e)| {
        let at = |v| sk.vertices()[v].position;
        (id, (at(e.from), at(e.to)))
    })
}

/// Whether two tag lists name the same tags, in any order.
fn same_tags(a: &[Vec<String>], b: &[Vec<String>]) -> bool {
    a.iter().all(|t| b.contains(t)) && b.iter().all(|t| a.contains(t))
}

/// The islands of `sk` made only of lines `pasted` accepts that can leave it:
/// loose lines, and closed shapes whose extent is clear of every other
/// closed shape of the sketch (so no ring loses its hole).
fn islands_clear_of_the_rest(
    sk: &Sketch,
    pasted: &impl Fn(Segment) -> bool,
) -> Vec<SketchIslandId> {
    let ringed: BTreeSet<(_, _)> = sk
        .regions()
        .values()
        .flat_map(|r| std::iter::once(&r.outer).chain(r.holes.iter()))
        .flat_map(|ring| {
            (0..ring.len()).flat_map(|i| {
                let (u, v) = (ring[i], ring[(i + 1) % ring.len()]);
                [(u, v), (v, u)]
            })
        })
        .collect();
    let at = |v| sk.vertices()[v].position;
    let segs: BTreeMap<SketchEdgeId, Segment> = segments(sk).collect();
    let closed = |e: &SketchEdgeId| {
        let ed = sk.edges()[*e];
        ringed.contains(&(ed.from, ed.to))
    };
    let (moving, staying): (Vec<_>, Vec<_>) = sk
        .islands()
        .iter()
        .partition(|(_, isl)| isl.edges.iter().all(|e| pasted(segs[e])));
    let others: Vec<Point3> = staying
        .iter()
        .flat_map(|(_, isl)| isl.edges.iter())
        .filter(|&e| closed(e))
        .flat_map(|&e| [at(sk.edges()[e].from), at(sk.edges()[e].to)])
        .collect();
    moving
        .into_iter()
        .filter(|(_, isl)| {
            let own = isl.edges.iter().flat_map(|e| [segs[e].0, segs[e].1]);
            !isl.edges.iter().any(closed) || !extents_overlap(own, others.iter().copied())
        })
        .map(|(id, _)| id)
        .collect()
}

/// Whether the axis-aligned extents of two point sets overlap or touch.
fn extents_overlap(a: impl Iterator<Item = Point3>, b: impl Iterator<Item = Point3>) -> bool {
    let extent = |points: &mut dyn Iterator<Item = Point3>| {
        points.fold(None, |e: Option<([f64; 3], [f64; 3])>, p| {
            let q = [p.x, p.y, p.z];
            let (mut lo, mut hi) = e.unwrap_or((q, q));
            for i in 0..3 {
                lo[i] = lo[i].min(q[i]);
                hi[i] = hi[i].max(q[i]);
            }
            Some((lo, hi))
        })
    };
    let (mut a, mut b) = (a, b);
    match (extent(&mut a), extent(&mut b)) {
        (Some((al, ah)), Some((bl, bh))) => {
            (0..3).all(|i| al[i] <= bh[i] + tol::POINT_MERGE && bl[i] <= ah[i] + tol::POINT_MERGE)
        }
        _ => false,
    }
}

/// The vertices a draft on a plane lifts, sorted by `x` for a windowed
/// nearest search (the paste nudge, D10a). Empty snaps nothing.
#[derive(Default)]
struct Liftable(Vec<Point3>);

impl Liftable {
    fn new(points: impl Iterator<Item = Point3>) -> Liftable {
        let mut pts: Vec<Point3> = points.collect();
        pts.sort_by(|a, b| a.x.total_cmp(&b.x));
        Liftable(pts)
    }

    /// The vertex nearest `q` within `r`, the first such on a tie.
    fn nearest_within(&self, q: Point3, r: f64) -> Option<Point3> {
        let lo = self.0.partition_point(|p| p.x < q.x - r);
        let mut best: Option<(f64, Point3)> = None;
        for &p in self.0[lo..].iter().take_while(|p| p.x <= q.x + r) {
            let d2 = (p - q).length_squared();
            if d2 <= r * r && best.is_none_or(|(b, _)| d2 < b) {
                best = Some((d2, p));
            }
        }
        best.map(|(_, p)| p)
    }

    /// `q` moved onto the vertex within [`tol::POINT_MERGE`] of it, if
    /// any: the last sub-nanometer of a nudged replay, so it writes the
    /// lifted vertex's exact coordinates.
    fn snap(&self, q: Point3) -> Point3 {
        self.nearest_within(q, tol::POINT_MERGE).unwrap_or(q)
    }
}

/// The paste nudge (v1.5 decisions D10a): the translation that moves
/// ordinary carried sketch `src`, posed by `pose`, exactly onto drawing
/// already on its plane (`lifted`, what the draft there lifts), when it
/// landed less than [`tol::MAKING`] off it. The difference between the
/// first carried vertex and its nearest lifted vertex, if that is within
/// `MAKING` and every carried vertex moved by it lies within
/// [`tol::POINT_MERGE`] of a lifted vertex; `None` otherwise (nothing
/// there, farther off, or a sketch partly new), and then the paste lands
/// where the pose put it. A rigid translation, so a curve keeps its
/// analytic record.
fn paste_nudge(src: &Sketch, pose: &Transform, lifted: &Liftable) -> Option<Vec3> {
    let first = pose.apply_point(src.vertices().values().next()?.position);
    let d = lifted.nearest_within(first, tol::MAKING)? - first;
    let shifted = pose.then(&Transform::translation(d));
    src.vertices()
        .values()
        .all(|v| {
            lifted
                .nearest_within(shifted.apply_point(v.position), tol::POINT_MERGE)
                .is_some()
        })
        .then_some(d)
}

/// Folds `from` into `into`, each id once.
pub(crate) fn merge_change(into: &mut DocChange, from: DocChange) {
    merge_unique(&mut into.objects_touched, from.objects_touched);
    merge_unique(&mut into.sketches_touched, from.sketches_touched);
    merge_unique(&mut into.groups_touched, from.groups_touched);
    merge_unique(&mut into.instances_touched, from.instances_touched);
    merge_unique(&mut into.components_touched, from.components_touched);
    merge_unique(&mut into.guides_touched, from.guides_touched);
}
