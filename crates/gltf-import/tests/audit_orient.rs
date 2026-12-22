//! Failing tests for winding findings; each is ignored until its finding is
//! fixed. Run with `--ignored`.

use gltf_import::{GltfScene, import};
use kernel::{ImportNode, MeshRecipe, Point3};

/// A GLB with one node over one non-indexed triangle mesh.
fn glb(node: &str, tris: &[[[f32; 3]; 3]]) -> Vec<u8> {
    let mut bin = Vec::new();
    let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
    for v in tris.iter().flatten() {
        for k in 0..3 {
            min[k] = min[k].min(v[k]);
            max[k] = max[k].max(v[k]);
            bin.extend(v[k].to_le_bytes());
        }
    }
    let mut json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[0]}}],\
         \"nodes\":[{{\"mesh\":0{node}}}],\
         \"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":0}}}}]}}],\
         \"accessors\":[{{\"bufferView\":0,\"componentType\":5126,\"count\":{n},\"type\":\"VEC3\",\
         \"min\":{min:?},\"max\":{max:?}}}],\
         \"bufferViews\":[{{\"buffer\":0,\"byteLength\":{len}}}],\
         \"buffers\":[{{\"byteLength\":{len}}}]}}",
        n = tris.len() * 3,
        len = bin.len()
    )
    .into_bytes();
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    let total = 12 + 8 + json.len() + 8 + bin.len();
    let mut out = b"glTF".to_vec();
    out.extend(2u32.to_le_bytes());
    out.extend((total as u32).to_le_bytes());
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(json);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}

fn walk<'a>(nodes: &'a [ImportNode], out: &mut Vec<&'a MeshRecipe>) {
    for n in nodes {
        match n {
            ImportNode::Mesh(r) => out.push(r),
            ImportNode::Group { children, .. } => walk(children, out),
            ImportNode::Instance { .. } => panic!("expected only meshes"),
        }
    }
}

fn load(bytes: &[u8]) -> GltfScene {
    import(bytes).unwrap_or_else(|e| panic!("import failed: {e}"))
}

fn recipes(scene: &GltfScene) -> Vec<&MeshRecipe> {
    let mut out = Vec::new();
    walk(&scene.scene.roots, &mut out);
    out
}

fn six_volume(r: &MeshRecipe) -> f64 {
    let mut six = 0.0;
    for f in &r.faces {
        for i in 1..f.len() - 1 {
            let [a, b, c]: [Point3; 3] = [f[0], f[i], f[i + 1]].map(|k| r.positions[k]);
            six += a.to_vec().dot(b.to_vec().cross(c.to_vec()));
        }
    }
    six
}

#[test]
fn a_finned_box_with_one_reversed_triangle_arrives_outward() {
    let v: [[f32; 3]; 8] = [
        [0., 0., 0.],
        [1., 0., 0.],
        [1., 1., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [1., 0., 1.],
        [1., 1., 1.],
        [0., 1., 1.],
    ];
    let mut tris: Vec<[[f32; 3]; 3]> = [
        [0, 3, 2, 1],
        [4, 5, 6, 7],
        [0, 1, 5, 4],
        [1, 2, 6, 5],
        [2, 3, 7, 6],
        [3, 0, 4, 7],
    ]
    .iter()
    .flat_map(|q| [[v[q[0]], v[q[1]], v[q[2]]], [v[q[0]], v[q[2]], v[q[3]]]])
    .collect();
    tris[0].swap(1, 2);
    tris.push([v[0], v[1], [0.5, -0.5, -0.3]]);
    let scene = load(&glb("", &tris));
    let box_piece = recipes(&scene)
        .into_iter()
        .max_by_key(|r| r.faces.len())
        .expect("the box piece");
    let six = six_volume(box_piece);
    assert!(
        six > 0.0,
        "the box arrived inside-out: volume {}",
        six / 6.0
    );
}

#[test]
fn a_mirrored_node_keeps_the_front_of_its_face() {
    // Under an x mirror glTF reverses the winding, so the front stays at +z.
    let tri = [[[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]];
    // Positions are baked into world space; the importer turns glTF's Y-up
    // to Z-up, so +z in the file is -y here.
    let plain = load(&glb("", &tri));
    let mirrored = load(&glb(",\"scale\":[-1,1,1]", &tri));
    let normal = |r: &MeshRecipe| {
        let [a, b, c]: [Point3; 3] = [0, 1, 2].map(|i| r.positions[r.faces[0][i]]);
        (b - a).cross(c - a)
    };
    let (n0, n1) = (normal(recipes(&plain)[0]), normal(recipes(&mirrored)[0]));
    assert!(
        n0.dot(n1) > 0.0,
        "mirroring across x turned the face over: {n0:?} became {n1:?}"
    );
}
