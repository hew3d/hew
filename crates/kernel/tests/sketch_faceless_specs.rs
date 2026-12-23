//! Executable specs for which regions carry no face (`faceless`) through
//! drags and splits: a loop with no face that is only reshaped or moved
//! keeps having none; a drag never refuses because a loop has no face.

use kernel::{
    CurveGeom, Document, ImportScene, ImportSketch, Plane, Point3, Sketch, SketchId,
    SketchVertexId, Vec3,
};

fn p(x: f64, y: f64) -> Point3 {
    Point3::new(x, y, 0.0)
}

fn ground() -> Plane {
    Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap()
}

fn state(d: &Document) -> Vec<(f64, bool)> {
    let mut v = Vec::new();
    for id in d.sketch_ids() {
        let s = d.sketch(id).unwrap();
        for (rid, r) in s.regions() {
            v.push((s.region_area(rid).unwrap(), r.faceless));
        }
    }
    v
}

/// A faceless 6x6 square holding a faceless 12-facet circle, split by two
/// lines; then one line from `from` ending at the exact circle at 75 deg.
fn concave_case(from_outside: bool) -> Vec<(f64, bool)> {
    let mut d = Document::new();
    d.begin_draft(ground(), None, &[], "draw").unwrap();
    {
        let s = d.draft_sketch_mut().unwrap();
        let sq = [(-3., -3.), (3., -3.), (3., 3.), (-3., 3.)];
        for i in 0..4 {
            let (a, b) = (sq[i], sq[(i + 1) % 4]);
            s.add_segment(p(a.0, a.1), p(b.0, b.1)).unwrap();
        }
        let step = std::f64::consts::TAU / 12.0;
        let c = |i: usize| {
            p(
                kernel::trig::cos(step * i as f64),
                kernel::trig::sin(step * i as f64),
            )
        };
        s.begin_curve_with(CurveGeom {
            center: p(0., 0.),
            radius: 1.0,
        })
        .unwrap();
        for i in 0..12 {
            s.add_segment(c(i), c(i + 1)).unwrap();
        }
        s.end_curve();
        s.add_segment(p(1., 0.), p(3., 0.)).unwrap();
        s.add_segment(p(-1., 0.), p(-3., 0.)).unwrap();
        s.make_regions_faceless();
    }
    d.end_draft().unwrap();
    assert!(state(&d).iter().all(|r| r.1));
    let a = 75f64.to_radians();
    let q = p(kernel::trig::cos(a), kernel::trig::sin(a));
    let start = if from_outside {
        p(q.x, 2.0)
    } else {
        p(0.5 * kernel::trig::cos(a), 0.5 * kernel::trig::sin(a))
    };
    d.begin_draft(ground(), None, &[], "line").unwrap();
    d.draft_sketch_mut().unwrap().add_segment(start, q).unwrap();
    d.end_draft().unwrap();
    state(&d)
}

#[test]
fn a_line_ending_on_the_arc_from_the_concave_side_keeps_it_faceless() {
    let after = concave_case(true);
    assert!(after.iter().all(|r| r.1), "{after:?}");
}

#[test]
fn a_line_ending_on_the_arc_from_the_disk_keeps_the_ring_faceless() {
    let after = concave_case(false);
    assert!(after.iter().all(|r| r.1), "{after:?}");
}

/// A foreign import of one triangle of bare edges (every loop faceless).
fn imported() -> (Document, SketchId) {
    let mut scene = ImportScene {
        materials: Vec::new(),
        defs: Vec::new(),
        roots: Vec::new(),
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    scene.extra.sketches.push(ImportSketch {
        plane: ground(),
        def: None,
        group: None,
        tags: Vec::new(),
        segments: vec![
            [p(0., 0.), p(1., 0.)],
            [p(1., 0.), p(0., 1.)],
            [p(0., 1.), p(0., 0.)],
        ],
        curves: Vec::new(),
        filled: Vec::new(),
        imported: false,
    });
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, Vec::new()).unwrap();
    let id = report.sketches[0].expect("built");
    assert!(
        doc.sketch(id)
            .unwrap()
            .regions()
            .values()
            .all(|r| r.faceless)
    );
    (doc, id)
}

fn vertex(doc: &Document, id: SketchId, at: Point3) -> SketchVertexId {
    doc.sketch(id)
        .unwrap()
        .vertices()
        .iter()
        .find(|(_, v)| v.position.approx_eq(at, 1e-9))
        .unwrap()
        .0
}

#[test]
fn a_document_drag_in_a_sketch_with_a_faceless_loop_proceeds() {
    let (mut doc, id) = imported();
    let v = vertex(&doc, id, p(1., 0.));
    doc.move_sketch_vertex(id, v, p(2., 0.))
        .expect("a drag clear of other geometry moves the corner");
    assert!(
        doc.sketch(id)
            .unwrap()
            .regions()
            .values()
            .all(|r| r.faceless)
    );
}

#[test]
fn a_draft_drag_in_a_sketch_with_a_faceless_loop_proceeds() {
    let (mut doc, _) = imported();
    doc.begin_draft(ground(), None, &[], "drag").unwrap();
    let r = doc.draft_drag_vertex(p(1., 0.), p(2., 0.));
    assert!(matches!(r, Some(Ok(_))), "{r:?}");
}

#[test]
fn dragging_a_faceless_square_corner_onto_a_line_keeps_it_faceless() {
    let mut s = Sketch::on_plane(ground());
    for (a, b) in [
        (p(0., 0.), p(1., 0.)),
        (p(1., 0.), p(1., 1.)),
        (p(1., 1.), p(0., 1.)),
        (p(0., 1.), p(0., 0.)),
        (p(2., -1.), p(2., 3.)),
    ] {
        s.add_segment(a, b).unwrap();
    }
    s.make_regions_faceless();
    assert!(s.regions().values().all(|r| r.faceless));
    let v = s
        .vertices()
        .iter()
        .find(|(_, v)| v.position.approx_eq(p(1., 1.), 1e-9))
        .unwrap()
        .0;
    let moved = s.move_vertex_arranging(v, p(2., 1.)).unwrap();
    assert!(moved.rearranged);
    assert!(
        s.regions().values().all(|r| r.faceless),
        "{:?}",
        s.regions().values().map(|r| r.faceless).collect::<Vec<_>>()
    );
}

/// Two new edges closing a notch on a faceless square's edge, while the
/// old edge survives, leave the square's remainder with a face (rule 6).
#[test]
fn a_notch_cut_into_a_faceless_loop_leaves_the_remainder_faced() {
    let mut s = Sketch::on_plane(ground());
    for (a, b) in [
        (p(0., 0.), p(2., 0.)),
        (p(2., 0.), p(2., 2.)),
        (p(2., 2.), p(0., 2.)),
        (p(0., 2.), p(0., 0.)),
    ] {
        s.add_segment(a, b).unwrap();
    }
    s.make_regions_faceless();
    s.add_segments_for_test(&[(p(0., 0.), p(1., 1.)), (p(1., 1.), p(2., 0.))])
        .unwrap();
    let big = s
        .regions()
        .iter()
        .map(|(id, r)| (s.region_area(id).unwrap(), r.faceless))
        .fold((0.0, true), |m, x| if x.0 > m.0 { x } else { m });
    assert!(!big.1, "the remainder of the square has no face");
}
