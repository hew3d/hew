//! A blend on a swept chain answers the same however its object is
//! stored, apart from the two open defects marked ignored below: a refusal
//! that names another vertex by numbering, and a resize on a Follow sweep
//! that refuses by numbering. The solid is a union that was then
//! deformed (`golden/blend_numbering/`), whose upright edge runs in four
//! stretches that turn slightly from one to the next, so a blend on it
//! rolls as one swept chain. Each copy here has its edges and faces
//! numbered anew and its storage directions flipped
//! ([`kernel::Document::renumber_object_for_test`]), or each vertex listing
//! another of its half-edges
//! ([`kernel::Document::repoint_vertices_for_test`]).

use kernel::{
    BlendProfile, BlendSpec, CornerStyle, Document, DocumentError, EdgeId, EntityRef, FollowMePath,
    ObjectId, Plane, Point3, Vec3,
};

const SEEDS: std::ops::RangeInclusive<u64> = 1..=8;

/// The corners of the four stretches of the upright, from the top.
const UPRIGHT: [(f64, f64, f64); 5] = [
    (0.04077088099735848, -0.03768821473048645, 0.5),
    (0.030302596733236542, -0.028568206917952477, 0.375),
    (0.02001538975917283, -0.01924442599989573, 0.25),
    (0.009913225989281738, -0.009720466471346612, 0.125),
    (0.0, 0.0, 0.0),
];

fn corner(i: usize) -> Point3 {
    let (x, y, z) = UPRIGHT[i];
    Point3::new(x, y, z)
}

fn stretch(doc: &Document, o: ObjectId, i: usize) -> Option<EdgeId> {
    let obj = doc.object(o)?;
    let (a, b) = (corner(i), corner(i + 1));
    obj.edges().keys().find(|&e| {
        obj.edge_endpoints(e).is_some_and(|(p, q)| {
            (p.approx_eq(a, 1e-9) && q.approx_eq(b, 1e-9))
                || (p.approx_eq(b, 1e-9) && q.approx_eq(a, 1e-9))
        })
    })
}

fn fixture() -> (Document, ObjectId) {
    let bytes = include_bytes!("golden/blend_numbering/deformed_union.hew");
    let doc = Document::load(bytes).expect("the fixture loads");
    let o = doc
        .visible_object_ids()
        .into_iter()
        .find(|&o| (0..4).all(|i| stretch(&doc, o, i).is_some()))
        .expect("the object with the upright");
    (doc, o)
}

/// The upright, with the face on its one wall named side A.
fn upright_spec(doc: &Document, o: ObjectId) -> BlendSpec {
    let edges: Vec<EdgeId> = (0..4).map(|i| stretch(doc, o, i).unwrap()).collect();
    let obj = doc.object(o).unwrap();
    let side_a = Vec3::new(0.0684095, -0.9945804, -0.0782937);
    let (primary, _) = obj
        .faces()
        .iter()
        .find(|(_, f)| {
            (f.plane.normal() - side_a).length() < 1e-5
                && obj
                    .loop_positions(f.outer_loop)
                    .any(|p| p.approx_eq(corner(0), 1e-9))
        })
        .expect("side A");
    BlendSpec {
        pick: None,
        edges,
        profile: BlendProfile::Chamfer {
            setback_a: 0.0018865301194349927,
            setback_b: 0.0005659590358304977,
        },
        primary: Some(primary),
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    }
}

/// The upright chamfered 1.8865 mm on the face named side A and 0.566 mm
/// on the other.
fn uneven_chamfer(doc: &mut Document, o: ObjectId) -> Result<(), DocumentError> {
    let spec = upright_spec(doc, o);
    doc.blend_edges(o, &spec).map(|_| ())
}

/// A round too tight for the chamfered upright is refused at a corner. The
/// corner named is whichever the planner reaches first in id order.
#[test]
#[ignore = "open defect: a blend refusal names a different vertex by numbering"]
fn a_refusal_names_the_same_vertex_however_the_object_is_numbered() {
    let (mut doc, o) = fixture();
    uneven_chamfer(&mut doc, o).unwrap();
    let id = doc.blend_features(o).unwrap()[0].id;
    let round = BlendProfile::Round {
        radius: 0.0014148975895762446,
        segments: 6,
    };
    let refusal = |seed: Option<u64>| {
        let mut d = doc.clone();
        if let Some(seed) = seed {
            d.renumber_object_for_test(o, seed);
        }
        match d.resize_blend(o, id, &round) {
            Err(e) => e,
            Ok(_) => panic!("seed {seed:?}: the round built"),
        }
    };
    let first = refusal(None);
    let differing: Vec<String> = SEEDS
        .filter_map(|seed| {
            let e = refusal(Some(seed));
            (e != first).then(|| format!("seed {seed}: {e:?}"))
        })
        .collect();
    assert!(
        differing.is_empty(),
        "original: {first:?}\n{}",
        differing.join("\n")
    );
}

/// A fresh uneven chamfer with side A named, no blend record anywhere. The
/// swept planner puts setback A on the side its chain was built with, so
/// the setbacks keep their faces whichever way the edges are stored, also
/// where the named face does not border the chain's first edge.
#[test]
fn a_swept_uneven_chamfer_builds_the_same_solid_however_the_object_is_numbered() {
    let (doc, o) = fixture();
    assert!(doc.blend_features(o).unwrap().is_empty());
    let built = |seed: Option<u64>| {
        let mut d = doc.clone();
        if let Some(seed) = seed {
            d.renumber_object_for_test(o, seed);
        }
        uneven_chamfer(&mut d, o).unwrap_or_else(|e| panic!("seed {seed:?}: {e:?}"));
        d.object(o).unwrap().clone()
    };
    let first = built(None);
    let differing: Vec<u64> = SEEDS
        .filter(|&seed| {
            !kernel::same_geometry_for_test(&first, &built(Some(seed)), kernel::tol::BLEND_VERIFY)
        })
        .collect();
    assert!(
        differing.is_empty(),
        "seeds {differing:?} build another solid"
    );
}

/// A fresh even chamfer on the upright, no blend record anywhere. Where the
/// ball's section at a joint of two stretches can only start in a facet
/// round that joint, the swept planner takes the first facet that traces in
/// the order the vertex lists them, and those lie on either wall. Joints
/// that start on different walls end in a refused corner; joints that all
/// start on one wall build. A blend removed from a renumbered copy puts the
/// vertices back listing other half-edges, so a resize, or a fresh blend
/// after the removal, refuses the same way.
#[test]
fn a_swept_chamfer_builds_whichever_half_edge_each_vertex_lists() {
    let (doc, o) = fixture();
    assert!(doc.blend_features(o).unwrap().is_empty());
    let chamfer = |seed: Option<u64>| {
        let mut d = doc.clone();
        if let Some(seed) = seed {
            d.repoint_vertices_for_test(o, seed);
            d.object(o).unwrap().validate().expect("the same solid");
        }
        let mut spec = upright_spec(&d, o);
        spec.profile = BlendProfile::Chamfer {
            setback_a: 0.001,
            setback_b: 0.001,
        };
        d.blend_edges(o, &spec)
            .map(|_| d.object(o).unwrap().clone())
    };
    let first = chamfer(None).expect("the original builds");
    let differing: Vec<String> = SEEDS
        .filter_map(|seed| match chamfer(Some(seed)) {
            Err(e) => Some(format!("seed {seed}: {e:?}")),
            Ok(other) => {
                (!kernel::same_geometry_for_test(&first, &other, kernel::tol::BLEND_VERIFY))
                    .then(|| format!("seed {seed}: another solid"))
            }
        })
        .collect();
    assert!(differing.is_empty(), "{}", differing.join("\n"));
}

/// A 1 x 1 x 0.5 box, its top face swept along a path of two stretches (down
/// 2.44, then 0.62 along the face's first edge), then one of its edges
/// given one uneven chamfer (below).
fn follow_sweep_with_chamfer() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let plane = Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
        .expect("unit normal");
    let s = doc.add_sketch(plane);
    doc.begin_sketch_gesture(s).unwrap();
    {
        let sk = doc.sketch_mut(s).unwrap();
        let p = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ];
        for k in 0..4 {
            sk.add_segment(p[k], p[(k + 1) % 4]).unwrap();
        }
    }
    doc.end_sketch_gesture(s).unwrap();
    let region = doc.sketch(s).unwrap().regions().keys().next().unwrap();
    let (profile_obj, _) = doc.extrude_region(s, region, 0.5).unwrap();
    // The first face of the box, swept against its normal.
    let obj = doc.object(profile_obj).unwrap();
    let face = obj.faces().keys().next().unwrap();
    let f = obj.faces().get(face).unwrap();
    let ring: Vec<Point3> = obj.loop_positions(f.outer_loop).collect();
    let normal = f.plane.normal();
    let sum = ring.iter().fold(Vec3::new(0.0, 0.0, 0.0), |a, p| {
        a + Vec3::new(p.x, p.y, p.z)
    });
    let c = sum / ring.len() as f64;
    let start = Point3::new(c.x, c.y, c.z);
    let along = (ring[1] - ring[0]).normalized().unwrap();
    let bend = start + (-normal) * 2.4396800029374597;
    let pts = [start, bend, bend + along * 0.6209420393924286];
    let path_plane = Plane::from_point_normal(start, normal.cross(along).normalized().unwrap())
        .expect("unit normal");
    let sid = doc.add_sketch(path_plane);
    doc.begin_sketch_gesture(sid).unwrap();
    {
        let sk = doc.sketch_mut(sid).unwrap();
        for w in pts.windows(2) {
            sk.add_segment(w[0], w[1]).unwrap();
        }
    }
    doc.end_sketch_gesture(sid).unwrap();
    let edges: Vec<kernel::SketchEdgeId> = doc.sketch(sid).unwrap().edges().keys().collect();
    let path = FollowMePath::SketchEdges { sketch: sid, edges };
    let (swept, _) = doc.follow_me_face(profile_obj, face, &path, None).unwrap();

    // The 1633844455921684647-th sharp edge, an uneven chamfer 0.015 x 0.0045.
    let obj = doc.object(swept).unwrap();
    let sharp = obj.sharp_edges();
    let edge = sharp[1633844455921684647 % sharp.len()];
    let (a, b) = obj.edge_endpoints(edge).unwrap();
    let shortest = obj
        .edges()
        .keys()
        .filter_map(|e| obj.edge_endpoints(e))
        .filter(|(p, q)| {
            [*p, *q]
                .iter()
                .any(|x| x.approx_eq(a, 1e-12) || x.approx_eq(b, 1e-12))
        })
        .map(|(p, q)| (q - p).length())
        .fold(f64::INFINITY, f64::min);
    let size = 0.05 * 0.3 * shortest;
    let spec = BlendSpec {
        pick: None,
        edges: vec![edge],
        profile: BlendProfile::Chamfer {
            setback_a: size,
            setback_b: size * 0.3,
        },
        primary: None,
        corners: CornerStyle::Default,
        stops: None,
        handles: Vec::new(),
    };
    doc.blend_edges(swept, &spec).expect("the chamfer builds");
    (doc, swept)
}

/// A chamfer on a Follow sweep, resized (here to a round; a smaller chamfer
/// answers alike): the original object refuses `UnsupportedVertex` where
/// renumbered copies of it and the reopened document build. It is separate
/// from the start-wall defect, which the vertex-listing spec above covers:
/// it does not depend on which half-edge a vertex lists, and the original and
/// its renumbered copies, which keep every vertex's listing, differ. It
/// begins on main: the same sweep refuses the same way on the original there
/// and on the single-edge branch, and builds once reopened. Nothing in the
/// blend work on top of main started it.
#[test]
#[ignore = "open defect: resizing a blend on a Follow sweep refuses by numbering"]
fn a_blend_on_a_follow_sweep_resizes_however_the_object_is_numbered() {
    let (doc, o) = follow_sweep_with_chamfer();
    let id = doc.blend_features(o).unwrap()[0].id;
    let round = BlendProfile::Round {
        radius: 0.01125,
        segments: 6,
    };
    let resize = |mut d: Document, o: ObjectId| d.resize_blend(o, id, &round).map(|_| ());
    let first = resize(doc.clone(), o);
    let mut differing: Vec<String> = SEEDS
        .filter_map(|seed| {
            let mut d = doc.clone();
            d.renumber_object_for_test(o, seed);
            let r = resize(d, o);
            (r.is_ok() != first.is_ok()).then(|| format!("renumbered {seed}: {r:?}"))
        })
        .collect();
    let reopened = Document::load(&doc.save()).expect("reopens");
    let sid = doc.sid_of(&EntityRef::Object(o)).expect("a stable id");
    let again = reopened
        .sids()
        .find_map(|(e, s)| match e {
            EntityRef::Object(x) if s == sid => Some(*x),
            _ => None,
        })
        .expect("the object is there");
    let r = resize(reopened, again);
    if r.is_ok() != first.is_ok() {
        differing.push(format!("reopened: {r:?}"));
    }
    assert!(
        differing.is_empty(),
        "original: {first:?}\n{}",
        differing.join("\n")
    );
}
