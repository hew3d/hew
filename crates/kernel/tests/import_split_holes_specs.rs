//! Spec: a warped face with a hole is split along diagonals no other face
//! uses whenever such a split exists, and is skipped naming the shared
//! edge when none does (never built into a non-manifold shell).

use kernel::{Document, ImportNode, ImportScene, MeshRecipe, Point3};

/// Square annulus: outer square at +-1 (points 0..4, CCW from +z), hole
/// square at +-0.5 (points 4..8, clockwise), outer corner 0 lifted 6 mm
/// so the face is past the planarity gate.
fn annulus_points() -> Vec<Point3> {
    vec![
        Point3::new(-1.0, -1.0, 0.006),
        Point3::new(1.0, -1.0, 0.0),
        Point3::new(1.0, 1.0, 0.0),
        Point3::new(-1.0, 1.0, 0.0),
        Point3::new(-0.5, -0.5, 0.0),
        Point3::new(-0.5, 0.5, 0.0),
        Point3::new(0.5, 0.5, 0.0),
        Point3::new(0.5, -0.5, 0.0),
    ]
}

/// The annulus plus, for each chord `(a, b)` in `held`, two triangles that
/// already use that edge, one in each direction.
fn annulus_with_held(held: &[(usize, usize)]) -> MeshRecipe {
    let mut pos = annulus_points();
    let mut faces: Vec<Vec<usize>> = vec![vec![0, 1, 2, 3]];
    let mut holes: Vec<Vec<Vec<usize>>> = vec![vec![vec![4, 5, 6, 7]]];
    for &(a, b) in held {
        let x = pos.len();
        pos.push(Point3::new(0.0, 0.0, 3.0 + x as f64 * 0.1));
        let y = pos.len();
        pos.push(Point3::new(0.0, 0.0, -3.0 - y as f64 * 0.1));
        faces.push(vec![a, b, x]);
        faces.push(vec![b, a, y]);
        holes.push(Vec::new());
        holes.push(Vec::new());
    }
    let n = faces.len();
    MeshRecipe {
        name: "annulus".to_string(),
        positions: pos,
        faces,
        face_materials: vec![kernel::NO_MATERIAL; n],
        face_uv_frames: vec![None; n],
        face_holes: holes,
        base_material: kernel::NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

struct Outcome {
    skipped: Vec<String>,
    objects: usize,
    faces_split: usize,
    max_faces_per_edge: usize,
    soft: Vec<(Point3, Point3)>,
}

fn ingest(m: MeshRecipe) -> Outcome {
    let scene = ImportScene {
        materials: vec![],
        defs: vec![],
        roots: vec![ImportNode::Mesh(m)],
        guides: Vec::new(),
        tags: Vec::new(),
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    };
    let mut doc = Document::new();
    let (r, _) = doc.ingest(scene, vec![]).unwrap();
    let mut o = Outcome {
        skipped: r
            .skipped
            .iter()
            .map(|s| format!("{}: {}", s.name, s.reason))
            .collect(),
        objects: r.objects_created,
        faces_split: r.faces_split,
        max_faces_per_edge: 0,
        soft: Vec::new(),
    };
    for id in doc.visible_object_ids() {
        let obj = doc.object(id).unwrap();
        for (eid, e) in obj.edges().iter() {
            let n = 1 + usize::from(e.twin_half_edge.is_some());
            o.max_faces_per_edge = o.max_faces_per_edge.max(n);
            if e.soft
                && let Some(ends) = obj.edge_endpoints(eid)
            {
                o.soft.push(ends);
            }
        }
    }
    o
}

fn chord(o: &Outcome) -> Vec<(usize, usize)> {
    let pts = annulus_points();
    let idx = |p: Point3| pts.iter().position(|q| *q == p).expect("chord end");
    o.soft
        .iter()
        .map(|&(a, b)| {
            let (a, b) = (idx(a), idx(b));
            (a.min(b), a.max(b))
        })
        .collect()
}

/// Every triangulation of this annulus uses the chords 0-4, 1-7, 2-6 and
/// 3-5 (each outer corner to the hole corner nearest it); the others
/// (0-7, 0-5, 1-4, 1-6, 2-7, 2-5, 3-6, 3-4) are each avoidable. The
/// general triangulation uses 3-6; with 3-6 held by two other faces the
/// split must choose another.
#[test]
fn held_avoidable_chord_is_avoided() {
    let first = ingest(annulus_with_held(&[]));
    assert!(first.skipped.is_empty(), "{:?}", first.skipped);
    for held in [(3, 6), (0, 7), (1, 6)] {
        let o = ingest(annulus_with_held(&[held]));
        assert!(
            o.skipped.is_empty(),
            "held {held:?}: a split avoiding it exists, but skipped: {:?}",
            o.skipped
        );
        assert_eq!(o.objects, 1);
        assert_eq!(o.faces_split, 1);
        assert!(o.max_faces_per_edge <= 2, "held {held:?}: non-manifold");
        assert!(
            !chord(&o).contains(&held),
            "held {held:?} reused: {:?}",
            chord(&o)
        );
    }
}

/// Two avoidable chords held at once (one on each side).
#[test]
fn two_held_avoidable_chords_are_avoided() {
    let o = ingest(annulus_with_held(&[(3, 6), (1, 4)]));
    assert!(o.skipped.is_empty(), "{:?}", o.skipped);
    assert!(o.max_faces_per_edge <= 2);
    let c = chord(&o);
    assert!(!c.contains(&(3, 6)) && !c.contains(&(1, 4)), "{c:?}");
}

/// A chord every triangulation needs, held by two other faces: no split
/// avoids it, so the mesh is skipped and the reason names the edge.
#[test]
fn held_forced_chord_skips_naming_the_edge() {
    let o = ingest(annulus_with_held(&[(0, 4)]));
    assert_eq!(o.objects, 0);
    assert_eq!(o.skipped.len(), 1);
    assert!(
        o.skipped[0].contains("traversed by more than one face"),
        "{}",
        o.skipped[0]
    );
}
