//! Executable specs for bulk segment insertion (`Sketch::add_segments`,
//! used by boolean arrangement, import and draft): it builds what adding
//! the segments one by one builds.

use kernel::{Plane, Point3, Sketch, Vec3};

fn p(x: f64, y: f64) -> Point3 {
    Point3::new(x, y, 0.0)
}

fn ground() -> Plane {
    Plane::from_point_normal(Point3::ORIGIN, Vec3::new(0.0, 0.0, 1.0)).unwrap()
}

fn faceless_flags(s: &Sketch) -> Vec<bool> {
    s.regions().values().map(|r| r.faceless).collect()
}

/// Four near-coincident segments whose splits make step 6 reuse an edge
/// that the same insertion splits again.
#[test]
fn bulk_insert_of_near_coincident_segments_does_not_panic() {
    let plane = Plane::from_polygon(&[p(0., 0.), p(1., 0.), p(0., 1.)]).unwrap();
    let segs = vec![
        (p(-6e-10, 0.5), p(0.4999999982, 0.0)),
        (p(-1.8e-9, 0.5), p(0.2499999982, 0.2500000012)),
        (p(0.2499999994, 6e-10), p(-1.2e-9, 0.5000000018)),
        (p(0.5000000018, 0.2499999988), p(-6e-10, 0.4999999988)),
    ];
    let mut s = Sketch::on_plane(plane);
    s.add_segments_for_test(&segs)
        .expect("bulk insertion of the four segments succeeds");
}

/// Two ends exactly the merge tolerance apart merge in the bulk path as
/// they do one by one.
#[test]
fn bulk_merges_like_one_by_one_at_exact_tolerance() {
    let segs = vec![(p(5e-10, 0.0), p(3.0, 0.0)), (p(-5e-10, 0.0), p(0.0, 1.0))];
    let mut seq = Sketch::on_plane(ground());
    for &(a, b) in &segs {
        seq.add_segment(a, b).unwrap();
    }
    let mut blk = Sketch::on_plane(ground());
    blk.add_segments_for_test(&segs).unwrap();
    assert_eq!(seq.vertices().len(), 3);
    assert_eq!(blk.vertices().len(), seq.vertices().len());
}

/// A loop drawn over a faceless ring faces it, in the bulk path as one by one.
#[test]
fn bulk_retrace_restores_face_of_faceless_ring() {
    let sq = vec![
        (p(0., 0.), p(2., 0.)),
        (p(2., 0.), p(2., 2.)),
        (p(2., 2.), p(0., 2.)),
        (p(0., 2.), p(0., 0.)),
    ];
    let mut seq = Sketch::on_plane(ground());
    for &(a, b) in &sq {
        seq.add_segment(a, b).unwrap();
    }
    seq.make_regions_faceless();
    for &(a, b) in &sq {
        let _ = seq.add_segment(a, b);
    }
    let mut blk = Sketch::on_plane(ground());
    blk.add_segments_for_test(&sq).unwrap();
    blk.make_regions_faceless();
    let _ = blk.add_segments_for_test(&sq);
    assert_eq!(faceless_flags(&seq), vec![false]);
    assert_eq!(faceless_flags(&blk), vec![false]);
}

/// Every fragment a `SegmentAdded` report names is an edge of the sketch.
#[test]
fn one_by_one_report_names_only_live_edges() {
    let plane = Plane::from_polygon(&[p(0., 0.), p(1., 0.), p(0., 1.)]).unwrap();
    let segs = [
        (p(-6e-10, 0.5), p(0.4999999982, 0.0)),
        (p(-1.8e-9, 0.5), p(0.2499999982, 0.2500000012)),
        (p(0.2499999994, 6e-10), p(-1.2e-9, 0.5000000018)),
        (p(0.5000000018, 0.2499999988), p(-6e-10, 0.4999999988)),
    ];
    let mut s = Sketch::on_plane(plane);
    for (i, &(a, b)) in segs.iter().enumerate() {
        let r = s.add_segment(a, b).unwrap();
        let stale: Vec<_> = r
            .split_edges
            .iter()
            .flat_map(|(_, f)| f.iter().copied())
            .chain(r.new_edges.iter().copied())
            .filter(|e| !s.edges().contains_key(*e))
            .collect();
        assert!(stale.is_empty(), "segment {i} reports dead edges {stale:?}");
    }
}

/// A later segment of the batch that splits a retraced edge leaves the
/// loop faced, as drawing the segments one by one does.
#[test]
fn bulk_retrace_then_a_split_of_the_retraced_edge_faces_the_loop() {
    let sq = [
        (p(0., 0.), p(2., 0.)),
        (p(2., 0.), p(2., 2.)),
        (p(2., 2.), p(0., 2.)),
        (p(0., 2.), p(0., 0.)),
    ];
    let more = [(p(0., 0.), p(2., 0.)), (p(1., 0.), p(1., -1.))];
    let mut seq = Sketch::on_plane(ground());
    for &(a, b) in &sq {
        seq.add_segment(a, b).unwrap();
    }
    seq.make_regions_faceless();
    for &(a, b) in &more {
        seq.add_segment(a, b).unwrap();
    }
    let mut blk = Sketch::on_plane(ground());
    blk.add_segments_for_test(&sq).unwrap();
    blk.make_regions_faceless();
    blk.add_segments_for_test(&more).unwrap();
    let (mut a, mut b) = (faceless_flags(&seq), faceless_flags(&blk));
    a.sort();
    b.sort();
    assert_eq!(a, b);
    assert!(b.iter().all(|f| !f), "{b:?}");
}

/// The near-coincident crossing of
/// `splitting_two_near_coincident_lines_near_their_crossing_leaves_no_duplicate_edge`
/// through the bulk path, which replays stored drawing: both split points
/// weld to one vertex, and no fragment survives twice (rule 4).
#[test]
fn bulk_splitting_two_near_coincident_lines_near_their_crossing_leaves_no_duplicate_edge() {
    for off in [2e-9, 1e-8, 1e-7] {
        let x = 1.0 + 0.27e-9 / off;
        let segs = vec![
            (p(0., 0.), p(2., 0.)),
            (p(0., off), p(2., -off)),
            (p(x, -1.0), p(x, 1.0)),
        ];
        let mut s = Sketch::on_plane(ground());
        s.add_segments_for_test(&segs).unwrap();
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
