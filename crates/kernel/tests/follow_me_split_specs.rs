//! A Follow Me merge sweep that severs a solid commits EACH piece as its
//! own Object, as push-through and the node booleans already do
//! ([`Object::split_solids`]): a cavity stays with its host piece, every
//! piece is committed in ONE undo step, the host piece's id is returned
//! (no signature change) and carries the consumed solid's identity.
//!
//! Every merge arm is covered: `follow_me_merged(_with)`,
//! `follow_me_face(_with)` and their `_in_instance` twins.
//!
//! Two scenes sever. The region arms use a square tube (4 x 4 outside,
//! 2 x 2 hole, 3 high) cut by a 1-high profile straddling the wall, swept
//! around the top face: the wall ring between z = 1 and z = 2 disappears
//! (volume 36 - 12 = 24, two rings of 12). The face arms use an 8 x 6 x
//! 0.5 slab with a 0.4 x 0.4 through hole whose wall face is the profile:
//! swept around the top face it carves a ring groove through the full
//! thickness, leaving an outer rim (6.5) and a core (13.02), total 19.52.

use kernel::*;

const AXIS_TOL: f64 = 1e-6;

fn p(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}
fn plane3(a: Point3, b: Point3, c: Point3) -> Plane {
    Plane::from_polygon(&[a, b, c]).unwrap()
}
fn poly(doc: &mut Document, s: SketchId, pts: &[Point3]) {
    let sk = doc.sketch_mut(s).unwrap();
    for k in 0..pts.len() {
        sk.add_segment(pts[k], pts[(k + 1) % pts.len()]).unwrap();
    }
}
fn boxx(doc: &mut Document, x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64) -> ObjectId {
    let s = doc.add_sketch(plane3(p(0., 0., z0), p(1., 0., z0), p(0., 1., z0)));
    poly(
        doc,
        s,
        &[p(x0, y0, z0), p(x1, y0, z0), p(x1, y1, z0), p(x0, y1, z0)],
    );
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.extrude_region(s, r, z1 - z0).unwrap().0
}
fn face_along(doc: &Document, o: ObjectId, dir: Vec3, smallest: bool) -> FaceId {
    let obj = doc.object(o).unwrap();
    let best = obj
        .faces()
        .values()
        .map(|f| f.plane.normal().dot(dir))
        .fold(f64::MIN, f64::max);
    obj.faces()
        .iter()
        .filter(|(_, f)| (f.plane.normal().dot(dir) - best).abs() < 1e-6)
        .map(|(id, f)| {
            let pts: Vec<Point3> = obj.loop_positions(f.outer_loop).collect();
            let (mut lo, mut hi) = (pts[0], pts[0]);
            for q in &pts {
                lo = p(lo.x.min(q.x), lo.y.min(q.y), lo.z.min(q.z));
                hi = p(hi.x.max(q.x), hi.y.max(q.y), hi.z.max(q.z));
            }
            (id, (hi.x - lo.x).max(hi.y - lo.y).max(hi.z - lo.z))
        })
        .max_by(|(_, a), (_, b)| {
            let (a, b) = if smallest { (*b, *a) } else { (*a, *b) };
            a.partial_cmp(&b).unwrap()
        })
        .unwrap()
        .0
}

// ---------------------------------------------------------------------
// Scenes.
// ---------------------------------------------------------------------

const NS: &str = "com.example.shop";

#[derive(Clone, Copy, Debug)]
enum Arm {
    Merged,
    MergedWith,
    Face,
    FaceWith,
    MergedInstance,
    MergedInstanceWith,
    FaceInstance,
    FaceInstanceWith,
}

const ARMS: [Arm; 8] = [
    Arm::Merged,
    Arm::MergedWith,
    Arm::Face,
    Arm::FaceWith,
    Arm::MergedInstance,
    Arm::MergedInstanceWith,
    Arm::FaceInstance,
    Arm::FaceInstanceWith,
];

impl Arm {
    fn in_instance(self) -> bool {
        matches!(
            self,
            Arm::MergedInstance
                | Arm::MergedInstanceWith
                | Arm::FaceInstance
                | Arm::FaceInstanceWith
        )
    }
    fn is_face(self) -> bool {
        matches!(
            self,
            Arm::Face | Arm::FaceWith | Arm::FaceInstance | Arm::FaceInstanceWith
        )
    }
    fn with_opts(self) -> bool {
        matches!(
            self,
            Arm::MergedWith | Arm::FaceWith | Arm::MergedInstanceWith | Arm::FaceInstanceWith
        )
    }
    /// Total volume of everything the sever leaves behind.
    fn expected_volume(self) -> f64 {
        if self.is_face() { 19.52 } else { 24.0 }
    }
}

/// A square tube: outer 4 x 4, hole 2 x 2, height 3.
fn tube(doc: &mut Document) -> ObjectId {
    let outer = boxx(doc, 0., 0., 0., 4., 4., 3.);
    let hole = boxx(doc, 1., 1., 0., 3., 3., 3.);
    doc.boolean(BooleanOp::Subtract, outer, hole).unwrap().0
}

/// A thin slab with a small through hole near one edge.
fn holed_slab(doc: &mut Document) -> ObjectId {
    let slab = boxx(doc, 0., 0., 0., 8., 6., 0.5);
    let hole = boxx(doc, 1.5, 0.5, -1., 1.9, 0.9, 1.5);
    doc.boolean(BooleanOp::Subtract, slab, hole).unwrap().0
}

fn dress(doc: &mut Document, o: ObjectId) {
    doc.set_node_name(NodeId::Object(o), Some("Tabletop".into()))
        .unwrap();
    doc.add_node_tag(NodeId::Object(o), vec!["Furniture".into()])
        .unwrap();
    doc.attr_set(
        AttrTarget::Entity(EntityRef::Object(o)),
        NS,
        "sku",
        AttrValue::Int(42),
    )
    .unwrap();
    doc.set_smooth_level(o, 1).unwrap();
}

#[derive(Debug, PartialEq)]
struct Identity {
    name: Option<String>,
    tags: Vec<Vec<String>>,
    sku: Option<AttrValue>,
    smooth: u8,
}

fn identity(doc: &Document, o: ObjectId) -> Identity {
    let sku = doc
        .attr_get(&AttrTarget::Entity(EntityRef::Object(o)))
        .unwrap()
        .and_then(|d| d.get(NS))
        .and_then(|ns| ns.get("sku"))
        .cloned();
    Identity {
        name: doc.object_name(o).map(str::to_string),
        tags: doc.node_tags(NodeId::Object(o)).to_vec(),
        sku,
        smooth: doc.smooth_level(o),
    }
}

/// What an arm leaves behind.
struct Scene {
    doc: Document,
    /// The consumed base solid.
    base: ObjectId,
    /// The id the merge returned.
    result: ObjectId,
    change: DocChange,
    comp: Option<ComponentId>,
    /// The base's identity before the merge.
    before: Identity,
    /// `undo_depth` before the merge.
    depth_before: usize,
}

impl Scene {
    /// Every live solid Object the document shows: the world's visible
    /// Objects, or the definition's live members.
    fn pieces(&self) -> Vec<ObjectId> {
        pieces_of(&self.doc, self.comp)
    }
}

fn pieces_of(doc: &Document, comp: Option<ComponentId>) -> Vec<ObjectId> {
    match comp {
        Some(c) => doc.live_def_members(c),
        None => doc.visible_object_ids(),
    }
}

/// Run `arm` on its severing scene.
fn run_arm(arm: Arm) -> Scene {
    let mut doc = Document::new();
    let world_base = if arm.is_face() {
        holed_slab(&mut doc)
    } else {
        tube(&mut doc)
    };
    let (base, comp, inst) = if arm.in_instance() {
        let (comp, inst, _) = doc.make_component(&[NodeId::Object(world_base)]).unwrap();
        let member = doc.def_members(comp).unwrap()[0];
        (member, Some(comp), Some(inst))
    } else {
        (world_base, None, None)
    };
    dress(&mut doc, base);
    let before = identity(&doc, base);
    let top = face_along(&doc, base, Vec3::new(0., 0., 1.), false);
    let path = FollowMePath::FaceLoop {
        object: base,
        face: top,
    };
    let depth_before = doc.undo_depth();
    let opts = SweepOptions::default();

    let result = if arm.is_face() {
        let cap = face_along(&doc, base, Vec3::new(1., 0., 0.), true);
        match (inst, arm.with_opts()) {
            (None, false) => doc.follow_me_face(base, cap, &path, None),
            (None, true) => doc.follow_me_face_with(base, cap, &path, None, opts),
            (Some(i), false) => doc.follow_me_face_in_instance(i, base, cap, &path, None),
            (Some(i), true) => doc.follow_me_face_in_instance_with(i, base, cap, &path, None, opts),
        }
    } else {
        let plane = plane3(p(2., 0., 0.), p(2., 1., 0.), p(2., 0., 1.));
        let s = match inst {
            Some(i) => doc.begin_sketch_on_plane_in_instance(i, plane).unwrap().0,
            None => doc.add_sketch(plane),
        };
        poly(
            &mut doc,
            s,
            &[
                p(2., -0.2, 1.),
                p(2., 1.4, 1.),
                p(2., 1.4, 2.),
                p(2., -0.2, 2.),
            ],
        );
        let r = doc.extrudable_regions(s).unwrap()[0];
        match (inst, arm.with_opts()) {
            (None, false) => doc.follow_me_merged(s, r, &path, None),
            (None, true) => doc.follow_me_merged_with(s, r, &path, None, opts),
            (Some(i), false) => doc.follow_me_merged_in_instance(i, s, r, &path, None),
            (Some(i), true) => doc.follow_me_merged_in_instance_with(i, s, r, &path, None, opts),
        }
    }
    .unwrap_or_else(|e| panic!("{arm:?}: the merge must succeed: {e:?}"));
    let (result, change) = result;
    Scene {
        doc,
        base,
        result,
        change,
        comp,
        before,
        depth_before,
    }
}

fn total_volume(doc: &Document, ids: &[ObjectId]) -> f64 {
    ids.iter()
        .flat_map(|&o| doc.object(o).unwrap().split_solids())
        .map(|q| q.signed_volume())
        .sum()
}

/// The severed result: two Objects, each one solid, valid and watertight,
/// the host among them, and the right volume overall.
fn assert_severed(doc: &Document, comp: Option<ComponentId>, result: ObjectId, arm: Arm) {
    let pieces = pieces_of(doc, comp);
    assert_eq!(
        pieces.len(),
        2,
        "{arm:?}: each severed piece is its own Object"
    );
    assert!(
        pieces.contains(&result),
        "{arm:?}: the returned id is one of the pieces"
    );
    for &o in &pieces {
        let obj = doc.object(o).unwrap();
        assert_eq!(
            obj.split_solids().len(),
            1,
            "{arm:?}: an Object holds one shell"
        );
        assert_eq!(
            obj.split_connected_components().len(),
            1,
            "{arm:?}: one component"
        );
        obj.validate()
            .unwrap_or_else(|e| panic!("{arm:?}: invalid piece: {e:?}"));
        assert_eq!(obj.watertight(), WatertightState::Watertight, "{arm:?}");
        assert!(obj.signed_volume() > 0.0, "{arm:?}: a positive solid");
    }
    let total = total_volume(doc, &pieces);
    assert!(
        (total - arm.expected_volume()).abs() < AXIS_TOL,
        "{arm:?}: total volume {total}, expected {}",
        arm.expected_volume()
    );
}

/// One `#[test]` per arm for a check `fn(Arm)`, so a failing arm is named.
macro_rules! per_arm_tests {
    ($check:ident) => {
        mod $check {
            use super::*;
            #[test]
            fn merged() {
                super::$check(Arm::Merged)
            }
            #[test]
            fn merged_with() {
                super::$check(Arm::MergedWith)
            }
            #[test]
            fn face() {
                super::$check(Arm::Face)
            }
            #[test]
            fn face_with() {
                super::$check(Arm::FaceWith)
            }
            #[test]
            fn merged_in_instance() {
                super::$check(Arm::MergedInstance)
            }
            #[test]
            fn merged_in_instance_with() {
                super::$check(Arm::MergedInstanceWith)
            }
            #[test]
            fn face_in_instance() {
                super::$check(Arm::FaceInstance)
            }
            #[test]
            fn face_in_instance_with() {
                super::$check(Arm::FaceInstanceWith)
            }
        }
    };
}

// ---------------------------------------------------------------------
// The severing sweep, every arm.
// ---------------------------------------------------------------------

/// Passes today: the geometry is right, only the Object split is missing.
#[test]
fn severing_sweep_conserves_the_total_volume_on_every_arm() {
    for arm in ARMS {
        let s = run_arm(arm);
        let all = s.pieces();
        let total = total_volume(&s.doc, &all);
        assert!(
            (total - arm.expected_volume()).abs() < AXIS_TOL,
            "{arm:?}: total volume {total}, expected {}",
            arm.expected_volume()
        );
        assert!(
            s.doc.object(s.base).is_none(),
            "{arm:?}: the base is consumed"
        );
    }
}

fn severing_sweep_commits_each_piece_as_its_own_object(arm: Arm) {
    {
        let s = run_arm(arm);
        assert_severed(&s.doc, s.comp, s.result, arm);
    }
}

per_arm_tests!(severing_sweep_commits_each_piece_as_its_own_object);

fn severing_sweep_is_one_undo_step(arm: Arm) {
    {
        let mut s = run_arm(arm);
        assert_severed(&s.doc, s.comp, s.result, arm);
        assert_eq!(
            s.doc.undo_depth(),
            s.depth_before + 1,
            "{arm:?}: all pieces land in one undo step"
        );
        s.doc.undo().unwrap();
        assert_eq!(s.doc.undo_depth(), s.depth_before, "{arm:?}");
        let pieces = pieces_of(&s.doc, s.comp);
        assert_eq!(
            pieces,
            vec![s.base],
            "{arm:?}: one undo restores the single original"
        );
        let o = s.doc.object(s.base).unwrap();
        assert_eq!(o.watertight(), WatertightState::Watertight, "{arm:?}");
        assert_eq!(
            identity(&s.doc, s.base),
            s.before,
            "{arm:?}: identity restored"
        );
    }
}

per_arm_tests!(severing_sweep_is_one_undo_step);

fn severing_sweep_redo_splits_again(arm: Arm) {
    {
        let mut s = run_arm(arm);
        s.doc.undo().unwrap();
        s.doc.redo().unwrap();
        assert_eq!(s.doc.undo_depth(), s.depth_before + 1, "{arm:?}");
        assert_severed(&s.doc, s.comp, s.result, arm);
    }
}

per_arm_tests!(severing_sweep_redo_splits_again);

fn severing_sweep_gives_the_identity_to_the_returned_host_piece(arm: Arm) {
    {
        let mut s = run_arm(arm);
        assert_severed(&s.doc, s.comp, s.result, arm);
        assert_eq!(
            identity(&s.doc, s.result),
            s.before,
            "{arm:?}: name, tags, attributes and Smooth go to the host piece"
        );
        s.doc.undo().unwrap();
        s.doc.redo().unwrap();
        assert_eq!(
            identity(&s.doc, s.result),
            s.before,
            "{arm:?}: and again after undo and redo"
        );
    }
}

per_arm_tests!(severing_sweep_gives_the_identity_to_the_returned_host_piece);

fn severing_sweep_reports_every_piece_as_touched(arm: Arm) {
    // The other pieces reach the app through `DocChange.objects_touched`.
    {
        let s = run_arm(arm);
        assert_severed(&s.doc, s.comp, s.result, arm);
        for o in s.pieces() {
            assert!(
                s.change.objects_touched.contains(&o),
                "{arm:?}: piece {o:?} is in objects_touched"
            );
        }
        assert!(
            s.change.objects_touched.contains(&s.base),
            "{arm:?}: the consumed base is in objects_touched"
        );
    }
}

per_arm_tests!(severing_sweep_reports_every_piece_as_touched);

fn severed_pieces_survive_save_and_reload(arm: Arm) {
    {
        let s = run_arm(arm);
        let reloaded = Document::load(&s.doc.save()).expect("the document reloads");
        let pieces = pieces_of(&reloaded, s.comp);
        assert_eq!(pieces.len(), 2, "{arm:?}: both pieces reload as Objects");
        for &o in &pieces {
            let obj = reloaded.object(o).unwrap();
            assert_eq!(obj.split_solids().len(), 1, "{arm:?}");
            assert_eq!(obj.watertight(), WatertightState::Watertight, "{arm:?}");
            obj.validate().unwrap();
        }
        let total = total_volume(&reloaded, &pieces);
        assert!(
            (total - arm.expected_volume()).abs() < AXIS_TOL,
            "{arm:?}: {total}"
        );
    }
}

per_arm_tests!(severed_pieces_survive_save_and_reload);

// ---------------------------------------------------------------------
// Cavities stay with their host.
// ---------------------------------------------------------------------

/// A 8 x 8 x 3 block with a sealed 2 x 2 x 1 cavity in its middle.
fn hollow_block(doc: &mut Document) -> ObjectId {
    let outer = boxx(doc, 0., 0., 0., 8., 8., 3.);
    let void = boxx(doc, 3., 3., 1., 5., 5., 2.);
    let o = doc.boolean(BooleanOp::Subtract, outer, void).unwrap().0;
    let obj = doc.object(o).unwrap();
    assert_eq!(obj.split_solids().len(), 1, "one solid with a cavity");
    assert_eq!(
        obj.split_connected_components().len(),
        2,
        "outer shell + cavity shell"
    );
    o
}

/// A groove through the full height at inset 0.3 to 0.6 from the rim.
fn groove(doc: &mut Document, base: ObjectId, y0: f64, y1: f64) -> ObjectId {
    let top = face_along(doc, base, Vec3::new(0., 0., 1.), false);
    let s = doc.add_sketch(plane3(p(2., 0., 0.), p(2., 1., 0.), p(2., 0., 1.)));
    poly(
        doc,
        s,
        &[
            p(2., y0, -0.5),
            p(2., y1, -0.5),
            p(2., y1, 3.5),
            p(2., y0, 3.5),
        ],
    );
    let r = doc.extrudable_regions(s).unwrap()[0];
    doc.follow_me_merged(
        s,
        r,
        &FollowMePath::FaceLoop {
            object: base,
            face: top,
        },
        None,
    )
    .unwrap()
    .0
}

/// A cavity that stays inside one piece: the sweep that severs the rim
/// ring from the core keeps the cavity with the core.
#[test]
fn a_cavity_stays_with_its_host_piece() {
    let mut doc = Document::new();
    let base = hollow_block(&mut doc);
    let result = groove(&mut doc, base, 0.3, 0.6);
    let pieces = doc.visible_object_ids();
    // Holds today: the geometry is right, only the Object split is missing.
    let total = total_volume(&doc, &pieces);
    assert!((total - 162.44).abs() < 1e-5, "total volume {total}");
    assert_eq!(pieces.len(), 2, "the rim ring and the core are two Objects");
    assert!(pieces.contains(&result));
    let mut cavity_hosts = 0;
    for &o in &pieces {
        let obj = doc.object(o).unwrap();
        assert_eq!(
            obj.split_solids().len(),
            1,
            "one solid per Object, cavity included"
        );
        obj.validate().unwrap();
        assert_eq!(obj.watertight(), WatertightState::Watertight);
        if obj.split_connected_components().len() == 2 {
            cavity_hosts += 1;
            assert!(
                (obj.signed_volume() - 134.72).abs() < 1e-5,
                "the core is 134.72"
            );
        } else {
            assert!(
                (obj.signed_volume() - 27.72).abs() < 1e-5,
                "the rim ring is 27.72"
            );
        }
    }
    assert_eq!(cavity_hosts, 1, "the cavity belongs to exactly one piece");
}

/// A sweep that does not sever a hollow solid leaves ONE Object.
#[test]
fn a_hollow_solid_that_is_not_severed_stays_one_object() {
    let mut doc = Document::new();
    let base = hollow_block(&mut doc);
    // A shallow groove (z 2.5 to 3.2), nowhere near the cavity.
    let top = face_along(&doc, base, Vec3::new(0., 0., 1.), false);
    let s = doc.add_sketch(plane3(p(2., 0., 0.), p(2., 1., 0.), p(2., 0., 1.)));
    poly(
        &mut doc,
        s,
        &[
            p(2., -0.2, 2.5),
            p(2., 0.4, 2.5),
            p(2., 0.4, 3.2),
            p(2., -0.2, 3.2),
        ],
    );
    let r = doc.extrudable_regions(s).unwrap()[0];
    let depth = doc.undo_depth();
    let (m, _) = doc
        .follow_me_merged(
            s,
            r,
            &FollowMePath::FaceLoop {
                object: base,
                face: top,
            },
            None,
        )
        .unwrap();
    assert_eq!(doc.visible_object_ids(), vec![m], "still one Object");
    let obj = doc.object(m).unwrap();
    assert_eq!(obj.split_solids().len(), 1);
    assert_eq!(
        obj.split_connected_components().len(),
        2,
        "the cavity stays inside it"
    );
    obj.validate().unwrap();
    assert_eq!(obj.watertight(), WatertightState::Watertight);
    assert_eq!(doc.undo_depth(), depth + 1);
    doc.undo().unwrap();
    assert_eq!(doc.visible_object_ids(), vec![base]);
}

/// The same non-severing hollow case through the face arm keeps one Object.
#[test]
fn a_hollow_solid_with_a_face_sweep_that_does_not_sever_stays_one_object() {
    let mut doc = Document::new();
    // The bossed-slab shape the owner specs use, with a cavity added.
    let outer = boxx(&mut doc, 0., 0., 0., 8., 6., 3.);
    let void = boxx(&mut doc, 3., 2., 1., 5., 4., 2.);
    let slab = doc.boolean(BooleanOp::Subtract, outer, void).unwrap().0;
    let boss = boxx(&mut doc, 1.5, 0.5, 3.0, 1.9, 0.9, 3.3);
    let base = doc.boolean(BooleanOp::Union, slab, boss).unwrap().0;
    let cap = face_along(&doc, base, Vec3::new(0., 0., 1.), true);
    let top = face_along(&doc, base, Vec3::new(0., 0., 1.), false);
    let (m, _) = doc
        .follow_me_face(
            base,
            cap,
            &FollowMePath::FaceLoop {
                object: base,
                face: top,
            },
            None,
        )
        .unwrap();
    assert_eq!(doc.visible_object_ids(), vec![m], "still one Object");
    let obj = doc.object(m).unwrap();
    assert_eq!(obj.split_solids().len(), 1);
    assert_eq!(
        obj.split_connected_components().len(),
        2,
        "the cavity stays inside it"
    );
}

// ---------------------------------------------------------------------
// AUDFIX-SPEC: audit survivor AUD-8.
// ---------------------------------------------------------------------

/// The returned id is the host piece, and the host is the largest piece by
/// volume (the face arms leave a 13.02 core and a 6.5 rim; the tube arms
/// leave two equal rings, so there the host is at least as large as the
/// other piece).
fn the_host_piece_is_the_largest_and_the_returned_id(arm: Arm) {
    let s = run_arm(arm);
    let pieces = s.pieces();
    assert_eq!(pieces.len(), 2, "{arm:?}");
    let vol = |o: ObjectId| s.doc.object(o).unwrap().signed_volume();
    let other = *pieces.iter().find(|&&o| o != s.result).unwrap();
    assert!(
        vol(s.result) >= vol(other) - AXIS_TOL,
        "{arm:?}: the returned piece {} is smaller than the other {}",
        vol(s.result),
        vol(other)
    );
    if arm.is_face() {
        assert!(
            (vol(s.result) - 13.02).abs() < AXIS_TOL && (vol(other) - 6.5).abs() < AXIS_TOL,
            "{arm:?}: host {} other {}",
            vol(s.result),
            vol(other)
        );
    }
}

per_arm_tests!(the_host_piece_is_the_largest_and_the_returned_id);

/// Every severed piece keeps the consumed solid's name, tags and Smooth;
/// the attributes stay with the host only.
fn the_other_piece_keeps_name_tags_and_smooth_but_not_attributes(arm: Arm) {
    let s = run_arm(arm);
    let other = *s.pieces().iter().find(|&&o| o != s.result).unwrap();
    let id = identity(&s.doc, other);
    assert_eq!(id.name, s.before.name, "{arm:?}: name");
    assert_eq!(id.tags, s.before.tags, "{arm:?}: tags");
    assert_eq!(id.smooth, s.before.smooth, "{arm:?}: Smooth");
    assert_eq!(id.sku, None, "{arm:?}: attributes go to the host only");
}

per_arm_tests!(the_other_piece_keeps_name_tags_and_smooth_but_not_attributes);
