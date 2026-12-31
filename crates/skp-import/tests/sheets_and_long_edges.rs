//! A foreign file's sheet drawn as two faces back to back, and a mesh with
//! more points along its edges than the import joins.

use skpwright::{MeshEdge, MeshFace, Model};

fn fixture(name: &str) -> Model {
    let p = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
    .join("tests/fixtures")
    .join(name);
    Model::read(&p).unwrap()
}

fn import(m: &Model) -> skp_import::SkpScene {
    let bytes = skpwright::Document::from_model_with(
        m,
        skpwright::WriteEnv {
            unix_time: 1_800_000_000,
            seed: 3,
        },
    )
    .and_then(|d| d.write())
    .unwrap();
    skp_import::import(&bytes).unwrap()
}

/// The model with only `mesh`'s faces in it, loose.
fn with_faces(mut m: Model, vertices: Vec<[f64; 3]>, faces: Vec<MeshFace>) -> Model {
    let mut edges: Vec<[u32; 2]> = faces
        .iter()
        .flat_map(|f| {
            (0..f.outer.len()).map(|i| {
                let (a, b) = (f.outer[i], f.outer[(i + 1) % f.outer.len()]);
                [a.min(b), a.max(b)]
            })
        })
        .collect();
    edges.sort_unstable();
    edges.dedup();
    let root = m
        .geometry
        .iter_mut()
        .find(|r| r.def_index.is_none())
        .unwrap();
    root.placed.clear();
    root.mesh = skpwright::Mesh {
        vertices,
        faces,
        edges: edges
            .into_iter()
            .map(|[v0, v1]| MeshEdge {
                v0,
                v1,
                ..MeshEdge::default()
            })
            .collect(),
        ..Default::default()
    };
    m
}

const SQUARE: [[f64; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [1.0, 1.0, 0.0],
    [0.0, 1.0, 0.0],
];

#[test]
fn a_sheet_drawn_twice_keeps_its_paint_on_the_side_it_was_on() {
    let base = fixture("material-one-face.skp");
    let slot = base
        .geometry
        .iter()
        .flat_map(|r| &r.mesh.faces)
        .find_map(|f| f.front_material.filter(|&s| s != 0))
        .expect("one painted face");
    let up = |front, back| MeshFace {
        outer: vec![0, 1, 2, 3],
        front_material: front,
        back_material: back,
        ..MeshFace::default()
    };
    let down = |front, back| MeshFace {
        outer: vec![3, 2, 1, 0],
        normal: [0.0, 0.0, -1.0],
        ..up(front, back)
    };
    let paint = Some(slot);
    // The faces, and whether the paint shows from above.
    let cases = [
        (
            "the second one painted",
            vec![up(None, None), down(paint, None)],
            false,
        ),
        (
            "the first one painted",
            vec![down(paint, None), up(None, None)],
            false,
        ),
        (
            "the second one's back",
            vec![up(None, None), down(None, paint)],
            true,
        ),
        (
            "the first one's back",
            vec![down(None, paint), up(None, None)],
            true,
        ),
    ];
    for (what, faces, above) in cases {
        let m = with_faces(base.clone(), SQUARE.to_vec(), faces);
        let out = import(&m);
        let mut doc = kernel::Document::new();
        doc.ingest(out.scene, out.textures_missing).unwrap();
        let mut seen = Vec::new();
        for o in doc.live_object_ids() {
            let ob = doc.object(o).unwrap();
            for (_, f) in ob.faces().iter() {
                let front = f.material.or(ob.default_material()).is_some();
                let turned = f.plane.normal().z < 0.0;
                let (top, bottom) = if turned {
                    (f.back_material.is_some(), front)
                } else {
                    (front, f.back_material.is_some())
                };
                seen.push((top, bottom));
            }
        }
        assert_eq!(seen, [(above, !above)], "{what}");
    }
}

#[test]
fn a_mesh_joined_only_in_part_says_so() {
    // Triangles on one line from a shared corner, each ending a little
    // farther: every edge on the line has all the shorter ones' ends on it.
    let fan = |n: u32| {
        let mut v = vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        v.extend((1..=n).map(|i| [f64::from(i) * 0.002, 0.0, 0.0]));
        let faces = (0..n)
            .map(|i| MeshFace {
                outer: vec![0, i + 2, 1],
                ..MeshFace::default()
            })
            .collect();
        import(&with_faces(fixture("empty.skp"), v, faces)).warnings
    };
    let said = |w: &[String]| {
        w.iter()
            .filter(|w| w.contains("not joined to every point"))
            .count()
    };
    assert_eq!(said(&fan(40)), 0);
    let w = fan(1000);
    assert_eq!(said(&w), 1, "{w:?}");
}
