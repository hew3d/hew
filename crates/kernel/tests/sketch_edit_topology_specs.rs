//! Executable specs for sketch edits that reshape regions without drawing a
//! fresh loop: dragging a vertex (`Sketch::move_vertex_arranging`,
//! `Document::move_sketch_vertex`, `Document::draft_drag_vertex`), splitting
//! a circle facet where a line ends on the curve, and splitting existing
//! edges at crossings (`Sketch::add_segment`).
//!
//! The contract under test is the sketch module's sticky rules:
//! - an edit leaves the regions the same edges DRAWN there would give
//!   (rule 5: a loop inside another region is a hole of it, and nothing
//!   overlaps); a drag lands as the same lines drawn there;
//! - a loop with no face keeps having none unless an edge of it is drawn
//!   over (rule 6); a line ending on a faceless loop splits its edge and
//!   leaves it faceless, whether the edge is straight or a circle facet;
//! - no duplicate edge survives an insertion (rule 4).

use kernel::{CurveGeom, Document, Plane, Point3, Sketch, SketchVertexId, Vec3};

fn p(x: f64, y: f64) -> Point3 {
    Point3::new(x, y, 0.0)
}

fn ground() -> Plane {
    Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap()
}

fn ring(s: &mut Sketch, pts: &[(f64, f64)]) {
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        s.add_segment(p(a.0, a.1), p(b.0, b.1)).unwrap();
    }
}

fn vid(s: &Sketch, x: f64, y: f64) -> SketchVertexId {
    s.vertices()
        .iter()
        .find(|(_, q)| q.position.approx_eq(p(x, y), 1e-9))
        .unwrap()
        .0
}

/// Every region as (outer area in square micrometres, hole count), sorted.
fn sig(s: &Sketch) -> Vec<(i64, usize)> {
    let mut v: Vec<_> = s
        .regions()
        .iter()
        .map(|(id, r)| {
            (
                (s.region_area(id).unwrap() * 1e6).round() as i64,
                r.holes.len(),
            )
        })
        .collect();
    v.sort();
    v
}

/// How many regions hold `q` in their interior (outer ring minus holes).
fn holding(s: &Sketch, q: Point3) -> usize {
    s.regions()
        .keys()
        .filter(|&r| s.region_contains_point(r, q).unwrap())
        .count()
}

fn all_regions_faceless(d: &Document) -> Vec<bool> {
    d.sketch_ids()
        .into_iter()
        .flat_map(|id| {
            d.sketch(id)
                .unwrap()
                .regions()
                .values()
                .map(|r| r.faceless)
                .collect::<Vec<_>>()
        })
        .collect()
}

// ------------------------------------------- dragging past a separate hole

const OUTER: [(f64, f64); 4] = [(0., 0.), (4., 0.), (4., 4.), (0., 4.)];
const DRAGGED: [(f64, f64); 4] = [(0., 0.), (4., 0.), (2.5, 2.5), (0., 4.)];
const INNER: [(f64, f64); 4] = [(3.2, 3.2), (3.4, 3.2), (3.4, 3.4), (3.2, 3.4)];

fn square_with_hole() -> Sketch {
    let mut s = Sketch::on_plane(ground());
    ring(&mut s, &OUTER);
    ring(&mut s, &INNER);
    s
}

/// Dragging a corner inward past a separate loop that was a hole of the
/// region, touching nothing, leaves the two loops the drawing of the
/// dragged outline and the small square gives: two regions, no holes.
#[test]
fn dragging_a_corner_past_a_hole_lands_as_the_lines_drawn_there() {
    let mut drawn = Sketch::on_plane(ground());
    ring(&mut drawn, &DRAGGED);
    ring(&mut drawn, &INNER);

    let mut s = square_with_hole();
    assert_eq!(
        s.regions().values().map(|r| r.holes.len()).sum::<usize>(),
        1
    );
    let v = vid(&s, 4., 4.);
    let r = s.move_vertex_arranging(v, p(2.5, 2.5));
    assert!(r.is_ok(), "the drag was refused: {r:?}");
    assert_eq!(sig(&s), sig(&drawn));
    for r in s.regions().keys() {
        s.profile(r).unwrap();
    }
}

/// The app's Move vertex path (a draft drag) accepts the same drag, and
/// the result commits, saves and reloads.
#[test]
fn draft_drag_of_a_corner_past_a_hole_is_accepted() {
    let mut d = Document::new();
    d.begin_draft(ground(), None, &[], "draw").unwrap();
    {
        let s = d.draft_sketch_mut().unwrap();
        ring(s, &OUTER);
        ring(s, &INNER);
    }
    d.end_draft().unwrap();
    d.begin_draft(ground(), None, &[], "drag").unwrap();
    let r = d.draft_drag_vertex(p(4., 4.), p(2.5, 2.5));
    assert!(matches!(r, Some(Ok(_))), "the drag was refused: {r:?}");
    d.end_draft().unwrap();
    let holes: Vec<usize> = d
        .sketch_ids()
        .into_iter()
        .flat_map(|id| {
            d.sketch(id)
                .unwrap()
                .regions()
                .values()
                .map(|r| r.holes.len())
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(holes, vec![0, 0]);
    Document::load(&d.save()).unwrap();
}

// ----------------------------------------- dragging around a separate loop

/// A triangle and a separate small square; dragging two of the triangle's
/// corners far out, touching nothing, sweeps the triangle around the
/// square. The square becomes a hole of the triangle, as drawing the big
/// triangle around it does: no two regions overlap.
#[test]
fn dragging_a_loop_around_a_separate_loop_makes_it_a_hole() {
    let tri = [(0., 0.), (1., 0.), (0., 1.)];
    let sq = [(2., 2.), (2.5, 2.), (2.5, 2.5), (2., 2.5)];
    let mut drawn = Sketch::on_plane(ground());
    ring(&mut drawn, &[(0., 0.), (10., 0.), (0., 10.)]);
    ring(&mut drawn, &sq);
    assert_eq!(holding(&drawn, p(2.25, 2.25)), 1);

    let mut d = Document::new();
    let sid = d.add_sketch(ground());
    {
        let s = d.sketch_mut(sid).unwrap();
        ring(s, &tri);
        ring(s, &sq);
    }
    let before = d.sketch(sid).unwrap().clone();
    for (from, to) in [((1., 0.), (10., 0.)), ((0., 1.), (0., 10.))] {
        let v = vid(d.sketch(sid).unwrap(), from.0, from.1);
        d.move_sketch_vertex(sid, v, p(to.0, to.1)).unwrap();
    }
    let s = d.sketch(sid).unwrap();
    assert_eq!(
        holding(s, p(2.25, 2.25)),
        1,
        "regions overlap: the enlarged triangle has no hole"
    );
    assert_eq!(sig(s), sig(&drawn));

    // Survives save and load.
    let back = Document::load(&d.save()).unwrap();
    let s2 = back.sketch(sid).unwrap();
    assert_eq!(sig(s2), sig(&drawn));

    // Two undos return the two separate loops exactly.
    d.undo().unwrap();
    d.undo().unwrap();
    assert_eq!(sig(d.sketch(sid).unwrap()), sig(&before));
}

/// The same sweep on a bare sketch, through `move_vertex_arranging`.
#[test]
fn sketch_drag_around_a_separate_loop_makes_it_a_hole() {
    let mut s = Sketch::on_plane(ground());
    ring(&mut s, &[(0., 0.), (1., 0.), (0., 1.)]);
    ring(&mut s, &[(2., 2.), (2.5, 2.), (2.5, 2.5), (2., 2.5)]);
    for (from, to) in [((1., 0.), (10., 0.)), ((0., 1.), (0., 10.))] {
        let v = vid(&s, from.0, from.1);
        s.move_vertex_arranging(v, p(to.0, to.1)).unwrap();
    }
    let mut drawn = Sketch::on_plane(ground());
    ring(&mut drawn, &[(0., 0.), (10., 0.), (0., 10.)]);
    ring(&mut drawn, &[(2., 2.), (2.5, 2.), (2.5, 2.5), (2., 2.5)]);
    assert_eq!(holding(&s, p(2.25, 2.25)), 1, "regions overlap");
    assert_eq!(sig(&s), sig(&drawn));
}

// --------------------------------------------- a line ending on a faceless loop

/// A faceless 10-facet circle; a line drawn in a later draft that ends on
/// the exact circle inside a facet splits that facet there. Nothing was
/// drawn over the loop's edges, so it stays faceless, exactly as when the
/// line ends on the facet's chord, or on a straight edge of a faceless
/// square.
#[test]
fn a_line_ending_on_a_faceless_circle_mid_facet_keeps_it_faceless() {
    let step = std::f64::consts::TAU / 10.0;
    let c = |i: usize| {
        p(
            kernel::trig::cos(step * i as f64),
            kernel::trig::sin(step * i as f64),
        )
    };
    let faceless_circle = || {
        let mut d = Document::new();
        d.begin_draft(ground(), None, &[], "draw").unwrap();
        {
            let s = d.draft_sketch_mut().unwrap();
            s.begin_curve_with(CurveGeom {
                center: p(0., 0.),
                radius: 1.0,
            })
            .unwrap();
            for i in 0..10 {
                s.add_segment(c(i), c(i + 1)).unwrap();
            }
            s.end_curve();
            s.make_regions_faceless();
        }
        d.end_draft().unwrap();
        assert_eq!(all_regions_faceless(&d), vec![true]);
        d
    };

    // Control: ending on the facet's chord midpoint keeps the loop faceless.
    let mut d = faceless_circle();
    let chord_mid = c(2) + (c(3) - c(2)) * 0.5;
    d.begin_draft(ground(), None, &[], "line").unwrap();
    d.draft_sketch_mut()
        .unwrap()
        .add_segment(chord_mid + Vec3::new(0.0, 1.0, 0.0), chord_mid)
        .unwrap();
    d.end_draft().unwrap();
    assert_eq!(all_regions_faceless(&d), vec![true]);

    // Control: a faceless square with a line ending on one of its edges.
    let mut d = Document::new();
    d.begin_draft(ground(), None, &[], "draw").unwrap();
    {
        let s = d.draft_sketch_mut().unwrap();
        ring(s, &[(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)]);
        s.make_regions_faceless();
    }
    d.end_draft().unwrap();
    d.begin_draft(ground(), None, &[], "line").unwrap();
    d.draft_sketch_mut()
        .unwrap()
        .add_segment(p(0., 2.), p(0., 1.))
        .unwrap();
    d.end_draft().unwrap();
    assert_eq!(all_regions_faceless(&d), vec![true]);

    // The defect: ending on the exact circle at (0, 1), inside the facet
    // from 72 to 108 degrees, splits the facet and the loop gains a face.
    let mut d = faceless_circle();
    d.begin_draft(ground(), None, &[], "line").unwrap();
    d.draft_sketch_mut()
        .unwrap()
        .add_segment(p(0., 2.), p(0., 1.))
        .unwrap();
    d.end_draft().unwrap();
    assert_eq!(
        all_regions_faceless(&d),
        vec![true],
        "the faceless circle gained a face"
    );
}

// ------------------------------------------------ no duplicate edges survive

/// Two lines crossing at a tiny angle, then a third segment crossing both
/// within the merge distance of each other near their crossing: both split
/// points weld to one vertex, and each line's fragment between the crossing
/// and that vertex must not survive twice (rule 4).
#[test]
fn splitting_two_near_coincident_lines_near_their_crossing_leaves_no_duplicate_edge() {
    for off in [2e-9, 1e-8, 1e-7] {
        let mut s = Sketch::on_plane(ground());
        s.add_segment(p(0., 0.), p(2., 0.)).unwrap();
        s.add_segment(p(0., off), p(2., -off)).unwrap();
        let x = 1.0 + 0.27e-9 / off;
        s.add_segment(p(x, -1.0), p(x, 1.0)).unwrap();
        let mut pairs: Vec<_> = s
            .edges()
            .values()
            .map(|e| (e.from.min(e.to), e.from.max(e.to)))
            .collect();
        let n = pairs.len();
        pairs.sort();
        pairs.dedup();
        assert_eq!(pairs.len(), n, "offset {off:e}: a duplicate edge survived");
    }
}
