//! Executable specs for `FollowMePath::InstanceFaceLoop { occurrence }`
//! (followme S-F7): the n-th placement of a definition member within the
//! picked instance in the FULL `expanded_def_placements` list, hidden
//! placements counted, so an occurrence is stable when a leg is hidden.
//!
//! These are written against the intended signature
//! `InstanceFaceLoop { instance, object, face, occurrence: Option<u32> }`.

use kernel::{
    ComponentId, Document, DocumentError, FaceId, InstanceId, NodeId, ObjectId, Plane, Point3,
    Transform, Vec3, WatertightState,
};

/// Leg footprints are 4 x 2 x 1; the four legs sit at these offsets inside
/// the table definition. The table itself is placed at `OUTER`.
const LEG_OFFSETS: [(f64, f64); 4] = [(0.0, 0.0), (10.0, 0.0), (0.0, 10.0), (10.0, 10.0)];
const OUTER: (f64, f64) = (100.0, 50.0);

fn ground() -> Plane {
    Plane::from_polygon(&[
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ])
    .expect("ground plane")
}

fn plane_x(x: f64) -> Plane {
    Plane::from_polygon(&[
        Point3::new(x, 0.0, 0.0),
        Point3::new(x, 1.0, 0.0),
        Point3::new(x, 0.0, 1.0),
    ])
    .expect("vertical plane")
}

fn leg_box(doc: &mut Document) -> ObjectId {
    let gs = doc.add_sketch(ground());
    {
        let sk = doc.sketch_mut(gs).expect("sketch live");
        let c = [
            (Point3::new(0.0, 0.0, 0.0), Point3::new(4.0, 0.0, 0.0)),
            (Point3::new(4.0, 0.0, 0.0), Point3::new(4.0, 2.0, 0.0)),
            (Point3::new(4.0, 2.0, 0.0), Point3::new(0.0, 2.0, 0.0)),
            (Point3::new(0.0, 2.0, 0.0), Point3::new(0.0, 0.0, 0.0)),
        ];
        for (a, b) in c {
            sk.add_segment(a, b).expect("segment");
        }
    }
    let regions = doc.extrudable_regions(gs).expect("regions");
    doc.extrude_region(gs, regions[0], 1.0).expect("extrude").0
}

/// A table: `legs` copies of one leg component at `LEG_OFFSETS`, wrapped in
/// a table component placed at `OUTER`.
struct Table {
    doc: Document,
    table: ComponentId,
    table_inst: InstanceId,
    leg_insts: Vec<InstanceId>,
    leaf: ObjectId,
    top: FaceId,
}

fn table(legs: usize) -> Table {
    let mut doc = Document::new();
    let cube = leg_box(&mut doc);
    let (leg, first, _) = doc
        .make_component(&[NodeId::Object(cube)])
        .expect("leg component");
    let mut insts = vec![first];
    doc.transform_instance(
        first,
        &Transform::translation(Vec3::new(LEG_OFFSETS[0].0, LEG_OFFSETS[0].1, 0.0)),
    )
    .expect("move first leg");
    for (x, y) in &LEG_OFFSETS[1..legs] {
        let (i, _) = doc
            .place_instance(leg, Transform::translation(Vec3::new(*x, *y, 0.0)))
            .expect("place leg");
        insts.push(i);
    }
    let nodes: Vec<NodeId> = insts.iter().map(|i| NodeId::Instance(*i)).collect();
    let (table, table_inst, _) = doc.make_component(&nodes).expect("table component");
    doc.transform_instance(
        table_inst,
        &Transform::translation(Vec3::new(OUTER.0, OUTER.1, 0.0)),
    )
    .expect("place table");
    let leaf = doc.def_members(leg).expect("leg members")[0];
    let top = doc
        .object(leaf)
        .expect("leaf live")
        .faces()
        .iter()
        .find(|(_, f)| f.plane.normal().z > 0.9)
        .map(|(id, _)| id)
        .expect("top face");
    Table {
        doc,
        table,
        table_inst,
        leg_insts: insts,
        leaf,
        top,
    }
}

impl Table {
    fn path(&self, occurrence: Option<u32>) -> kernel::FollowMePath {
        kernel::FollowMePath::InstanceFaceLoop {
            instance: self.table_inst,
            object: self.leaf,
            face: self.top,
            occurrence,
        }
    }

    /// World origin of the n-th placement of the leaf in the full
    /// `expanded_def_placements` list (hide state ignored).
    fn origin(&self, n: usize) -> (f64, f64) {
        let t = self
            .doc
            .expanded_def_placements(self.table)
            .into_iter()
            .filter(|(o, _)| *o == self.leaf)
            .map(|(_, t)| t)
            .nth(n)
            .expect("n-th placement");
        let p = t.apply_point(Point3::ORIGIN);
        (p.x + OUTER.0, p.y + OUTER.1)
    }

    /// A profile standing on the y = `y` rim of the face whose footprint
    /// starts at (`ox`, `y`), at x = `ox` + 2.
    fn sweep(
        &mut self,
        ox: f64,
        oy: f64,
        occurrence: Option<u32>,
    ) -> Result<ObjectId, DocumentError> {
        let x = ox + 2.0;
        let ps = self.doc.add_sketch(plane_x(x));
        {
            let sk = self.doc.sketch_mut(ps).expect("profile sketch");
            let c = [
                (Point3::new(x, oy - 0.3, 1.0), Point3::new(x, oy, 1.0)),
                (Point3::new(x, oy, 1.0), Point3::new(x, oy, 1.3)),
                (Point3::new(x, oy, 1.3), Point3::new(x, oy - 0.3, 1.3)),
                (Point3::new(x, oy - 0.3, 1.3), Point3::new(x, oy - 0.3, 1.0)),
            ];
            for (a, b) in c {
                sk.add_segment(a, b).expect("profile segment");
            }
        }
        let region = self.doc.extrudable_regions(ps).expect("regions")[0];
        let path = self.path(occurrence);
        self.doc.follow_me(ps, region, &path).map(|(id, _)| id)
    }

    fn bbox(&self, id: ObjectId) -> ([f64; 2], [f64; 2]) {
        let o = self.doc.object(id).expect("swept live");
        let mut lo = [f64::MAX; 2];
        let mut hi = [f64::MIN; 2];
        for v in o.vertices().values() {
            lo[0] = lo[0].min(v.position.x);
            hi[0] = hi[0].max(v.position.x);
            lo[1] = lo[1].min(v.position.y);
            hi[1] = hi[1].max(v.position.y);
        }
        (lo, hi)
    }

    /// Asserts the sweep `id` hugs the leg footprint at (`ox`, `oy`).
    fn assert_around(&self, id: ObjectId, ox: f64, oy: f64) {
        let o = self.doc.object(id).expect("swept live");
        assert_eq!(o.watertight(), WatertightState::Watertight);
        let (lo, hi) = self.bbox(id);
        assert!(
            lo[0] > ox - 0.5 && hi[0] < ox + 4.5 && lo[1] > oy - 0.5 && hi[1] < oy + 2.5,
            "sweep bbox {lo:?}..{hi:?} must hug the leg at ({ox},{oy})"
        );
    }

    fn hide_legs(&mut self, which: &[usize]) {
        self.doc
            .open_explode_session(self.table_inst)
            .expect("enter table");
        for &k in which {
            self.doc
                .set_node_user_hidden(NodeId::Instance(self.leg_insts[k]), true);
        }
        self.doc.close_explode_session().expect("leave table");
    }
}

#[test]
fn each_picked_occurrence_of_a_four_legged_table_sweeps_at_its_own_leg() {
    let mut t = table(4);
    // The four shown placements are four distinct places.
    let origins: Vec<(f64, f64)> = (0..4).map(|n| t.origin(n)).collect();
    for a in 0..4 {
        for b in a + 1..4 {
            assert_ne!(origins[a], origins[b], "placements {a} and {b} coincide");
        }
    }
    for n in 0..4u32 {
        let (ox, oy) = origins[n as usize];
        let id = t
            .sweep(ox, oy, Some(n))
            .unwrap_or_else(|e| panic!("occurrence {n} must sweep at its leg: {e:?}"));
        t.assert_around(id, ox, oy);
    }
}

#[test]
fn an_ambiguous_leaf_without_an_occurrence_still_refuses_typed() {
    let mut t = table(4);
    let (ox, oy) = t.origin(0);
    assert!(matches!(
        t.doc.follow_me_path_points(&t.path(None)),
        Err(DocumentError::UnknownObject)
    ));
    let res = t.sweep(ox, oy, None);
    assert!(
        matches!(res, Err(DocumentError::UnknownObject)),
        "None keeps the typed refusal for a leaf placed at four poses, got {res:?}"
    );
}

#[test]
fn an_occurrence_past_the_last_shown_placement_refuses_typed() {
    let t = table(4);
    for n in [4u32, 5, u32::MAX] {
        assert!(
            matches!(
                t.doc.follow_me_path_points(&t.path(Some(n))),
                Err(DocumentError::UnknownObject)
            ),
            "occurrence {n} is stale"
        );
    }
}

#[test]
fn a_unique_leaf_resolves_for_none_and_occurrence_zero_only() {
    let mut t = table(1);
    let (ox, oy) = t.origin(0);
    let a = t.sweep(ox, oy, None).expect("unique leaf, None");
    t.assert_around(a, ox, oy);
    let b = t.sweep(ox, oy, Some(0)).expect("unique leaf, Some(0)");
    t.assert_around(b, ox, oy);
    assert!(matches!(
        t.doc.follow_me_path_points(&t.path(Some(1))),
        Err(DocumentError::UnknownObject)
    ));
}

#[test]
fn a_hidden_single_placement_still_resolves_like_main() {
    // Main resolved regardless of hide state: with exactly one placement,
    // None and Some(0) both resolve although it is hidden, so a retype of a
    // committed face-path sweep survives the user hiding the leaf.
    let mut t = table(1);
    let (ox, oy) = t.origin(0);
    t.hide_legs(&[0]);
    assert!(
        !t.doc
            .expanded_def_placements_shown(t.table)
            .iter()
            .any(|s| *s),
        "the only placement is hidden"
    );
    let a = t.sweep(ox, oy, None).expect("hidden unique leaf, None");
    t.assert_around(a, ox, oy);
    let b = t
        .sweep(ox, oy, Some(0))
        .expect("hidden unique leaf, Some(0)");
    t.assert_around(b, ox, oy);
}

#[test]
fn hiding_an_earlier_leg_does_not_change_which_leg_an_occurrence_sweeps() {
    let mut t = table(4);
    let origins: Vec<(f64, f64)> = (0..4).map(|n| t.origin(n)).collect();
    let first = t
        .sweep(origins[2].0, origins[2].1, Some(2))
        .expect("commit");
    t.assert_around(first, origins[2].0, origins[2].1);
    // Hide legs 0 and 1 (earlier in the list): Some(2) still means leg 2,
    // and a hidden leg's own occurrence still resolves to that leg.
    t.hide_legs(&[0, 1]);
    let again = t
        .sweep(origins[2].0, origins[2].1, Some(2))
        .expect("retype after hiding earlier legs");
    t.assert_around(again, origins[2].0, origins[2].1);
    let hidden = t
        .sweep(origins[0].0, origins[0].1, Some(0))
        .expect("a hidden leg's occurrence resolves regardless of hide state");
    t.assert_around(hidden, origins[0].0, origins[0].1);
}

#[test]
fn every_occurrence_resolves_when_every_leg_is_hidden() {
    let mut t = table(4);
    let origins: Vec<(f64, f64)> = (0..4).map(|n| t.origin(n)).collect();
    t.hide_legs(&[0, 1, 2, 3]);
    for n in 0..4u32 {
        let (ox, oy) = origins[n as usize];
        let id = t.sweep(ox, oy, Some(n)).expect("hidden leg occurrence");
        t.assert_around(id, ox, oy);
    }
    // None stays ambiguous (four poses, none shown) and refuses.
    assert!(matches!(
        t.doc.follow_me_path_points(&t.path(None)),
        Err(DocumentError::UnknownObject)
    ));
}

#[test]
fn none_resolves_the_one_shown_leg_among_hidden_twins() {
    let mut t = table(4);
    let (ox, oy) = t.origin(0);
    t.hide_legs(&[1, 2, 3]);
    let id = t.sweep(ox, oy, None).expect("the one shown leg resolves");
    t.assert_around(id, ox, oy);
}

#[test]
fn a_recorded_path_with_its_occurrence_replays_to_the_same_sweep() {
    // The recorded call stores (instance, object, face, occurrence); a
    // replay into an identically built document, and after undo and redo,
    // resolves the same loop.
    let mut a = table(4);
    let mut b = table(4);
    let (ox, oy) = a.origin(2);
    let ida = a.sweep(ox, oy, Some(2)).expect("original sweep");
    let idb = b.sweep(ox, oy, Some(2)).expect("replayed sweep");
    assert_eq!(a.bbox(ida), b.bbox(idb), "replay sweeps the same place");
    a.assert_around(ida, ox, oy);

    let before = a.doc.follow_me_path_points(&a.path(Some(2))).expect("path");
    a.doc.undo().expect("undo");
    a.doc.redo().expect("redo");
    let after = a.doc.follow_me_path_points(&a.path(Some(2))).expect("path");
    assert_eq!(before, after, "the occurrence resolves the same loop");
}
