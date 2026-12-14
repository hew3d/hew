//! A glTF whose node hierarchy nests very deeply must import: no stack
//! overflow, no depth limit, no refusal. Depth is bounded by memory only.

use gltf_import::GltfScene;
use kernel::Document;

/// A single chain of `depth` nodes, each the only child of the one above.
/// Three nodes (the top, the middle and the deepest) carry their own cube
/// mesh, so the right object count is three at every depth.
fn chain_gltf(depth: usize) -> Vec<u8> {
    use std::fmt::Write;
    // One cube's bytes (8 corners, 12 triangles), base64 by hand-free route:
    // the buffer is a data URI built from the same layout the sibling tests use.
    let corners: [[f32; 3]; 8] = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
        [0.0, 1.0, 1.0],
    ];
    let tris: [[u32; 3]; 12] = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [3, 6, 2],
        [3, 7, 6],
        [0, 7, 3],
        [0, 4, 7],
        [1, 2, 6],
        [1, 6, 5],
    ];
    let mut buf = Vec::new();
    for c in &corners {
        for v in c {
            buf.extend_from_slice(&v.to_le_bytes());
        }
    }
    let pos_len = buf.len();
    for t in &tris {
        for i in t {
            buf.extend_from_slice(&i.to_le_bytes());
        }
    }
    let idx_len = buf.len() - pos_len;
    let total = buf.len();
    let b64 = b64(&buf);

    let marks = [0, depth / 2, depth - 1];
    let mut nodes = String::new();
    for i in 0..depth {
        if i > 0 {
            nodes.push(',');
        }
        let mesh = marks.iter().position(|&m| m == i);
        // Each node steps one unit along x from its parent.
        let _ = write!(nodes, "{{\"translation\":[1,0,0],");
        if let Some(m) = mesh {
            let _ = write!(nodes, "\"mesh\":{m},");
        }
        if i + 1 < depth {
            let _ = write!(nodes, "\"children\":[{}],", i + 1);
        }
        let _ = write!(nodes, "\"name\":\"n{i}\"}}");
    }
    let prim = r#"{"primitives":[{"attributes":{"POSITION":0},"indices":1,"mode":4}]}"#;
    format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],
"nodes":[{nodes}],
"meshes":[{prim},{prim},{prim}],
"accessors":[
{{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3","min":[0,0,0],"max":[1,1,1]}},
{{"bufferView":1,"componentType":5125,"count":36,"type":"SCALAR"}}],
"bufferViews":[
{{"buffer":0,"byteOffset":0,"byteLength":{pos_len},"target":34962}},
{{"buffer":0,"byteOffset":{pos_len},"byteLength":{idx_len},"target":34963}}],
"buffers":[{{"byteLength":{total},"uri":"data:application/octet-stream;base64,{b64}"}}]}}"#
    )
    .into_bytes()
}

fn b64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(A[(n >> 18 & 63) as usize] as char);
        out.push(A[(n >> 12 & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            A[(n >> 6 & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            A[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn import_chain(depth: usize) {
    let bytes = chain_gltf(depth);
    let GltfScene { scene, missing, .. } = gltf_import::import(&bytes).expect("import");
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, missing).expect("ingest");
    assert_eq!(report.objects_created, 3, "depth {depth}: object count");
    // Parent-to-child composition at depth: the cubes sit on nodes 0, depth/2
    // and depth-1, so their x offsets are in the ratio (depth/2) : (depth-1).
    let mut xs: Vec<f64> = doc
        .visible_object_ids()
        .into_iter()
        .map(|id| {
            doc.object(id)
                .expect("object")
                .vertices()
                .values()
                .map(|v| v.position.x)
                .fold(f64::INFINITY, f64::min)
        })
        .collect();
    xs.sort_by(f64::total_cmp);
    let (top, mid, deep) = (xs[0], xs[1], xs[2]);
    assert!(
        mid > top,
        "depth {depth}: middle cube is beside the top one"
    );
    let unit = (mid - top) / (depth / 2) as f64;
    let want = unit * (depth - 1) as f64;
    assert!(
        ((deep - top) - want).abs() <= want.abs() * 1e-9 + 1e-6,
        "depth {depth}: deepest cube at {} not {want}",
        deep - top
    );
}

#[test]
fn nests_200_levels() {
    import_chain(200);
}

#[test]
fn nests_5000_levels() {
    import_chain(5_000);
}

#[test]
fn nests_100000_levels() {
    import_chain(100_000);
}
