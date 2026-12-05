//! End-to-end import tests: build a self-contained `.gltf` (JSON + a `data:`
//! base64 buffer) in memory, run it through the full parse → heal → ingest
//! pipeline, and assert the reconstructed solid is editable + watertight.

use gltf_import::GltfScene;
use gltf_import::buffers::base64_decode;
use kernel::Document;

// ── base64 (encode here; the crate only ships a decoder) ─────────────────────

fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(ALPHABET[(n >> 18 & 63) as usize] as char);
        out.push(ALPHABET[(n >> 12 & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6 & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[test]
fn base64_roundtrip() {
    for s in [
        &b""[..],
        &b"f"[..],
        &b"fo"[..],
        &b"foo"[..],
        &b"foob"[..],
        &b"hello, glTF \x00\x01\x02\xff"[..],
    ] {
        let enc = base64_encode(s);
        assert_eq!(base64_decode(&enc).as_deref(), Some(s), "roundtrip {s:?}");
    }
}

// ── A unit cube as a triangle-soup .gltf ─────────────────────────────────────

/// Build a minimal `.gltf` for a unit cube: 8 corners, 12 triangles (mixed
/// winding on purpose — the heal pass must orient it outward), POSITION as
/// FLOAT/VEC3 and indices as UNSIGNED_INT, all in one data-URI buffer.
fn cube_gltf() -> Vec<u8> {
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
    // 6 faces × 2 triangles. Winding is deliberately not all-outward.
    let tris: [[u32; 3]; 12] = [
        [0, 1, 2],
        [0, 2, 3], // z=0
        [4, 5, 6],
        [4, 6, 7], // z=1
        [0, 1, 5],
        [0, 5, 4], // y=0
        [3, 2, 6],
        [3, 6, 7], // y=1
        [0, 3, 7],
        [0, 7, 4], // x=0
        [1, 2, 6],
        [1, 6, 5], // x=1
    ];

    let mut buf = Vec::new();
    for c in &corners {
        for v in c {
            buf.extend_from_slice(&v.to_le_bytes());
        }
    }
    let pos_len = buf.len(); // 96
    for t in &tris {
        for i in t {
            buf.extend_from_slice(&i.to_le_bytes());
        }
    }
    let idx_len = buf.len() - pos_len; // 144
    let total = buf.len();

    let b64 = base64_encode(&buf);
    let json = format!(
        r#"{{
  "asset": {{ "version": "2.0" }},
  "scene": 0,
  "scenes": [{{ "nodes": [0] }}],
  "nodes": [{{ "mesh": 0, "name": "Cube" }}],
  "meshes": [{{ "name": "Cube", "primitives": [
      {{ "attributes": {{ "POSITION": 0 }}, "indices": 1, "mode": 4 }}
  ]}}],
  "accessors": [
    {{ "bufferView": 0, "componentType": 5126, "count": 8, "type": "VEC3", "min": [0,0,0], "max": [1,1,1] }},
    {{ "bufferView": 1, "componentType": 5125, "count": 36, "type": "SCALAR" }}
  ],
  "bufferViews": [
    {{ "buffer": 0, "byteOffset": 0, "byteLength": {pos_len}, "target": 34962 }},
    {{ "buffer": 0, "byteOffset": {pos_len}, "byteLength": {idx_len}, "target": 34963 }}
  ],
  "buffers": [{{ "byteLength": {total}, "uri": "data:application/octet-stream;base64,{b64}" }}]
}}"#
    );
    json.into_bytes()
}

/// A cube at metre scale with every triangle carrying its own (slightly
/// perturbed) copy of each corner — the shape three.js' flat-shaded export
/// produces, where f32 quantisation leaves coincident corners microns apart.
/// `jitter` (metres) is the per-copy offset; with it larger than the kernel's
/// 1 nm weld but smaller than the scale-aware glTF weld, only the fix
/// merges the seams back into a watertight solid.
fn cube_perface_gltf(scale: f32, jitter: f32) -> Vec<u8> {
    let c: [[f32; 3]; 8] = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
        [0.0, 1.0, 1.0],
    ];
    let tris: [[usize; 3]; 12] = [
        [0, 1, 2],
        [0, 2, 3],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [3, 2, 6],
        [3, 6, 7],
        [0, 3, 7],
        [0, 7, 4],
        [1, 2, 6],
        [1, 6, 5],
    ];

    // Flatten to 36 per-corner vertices, each x nudged by a deterministic
    // sub-weld jitter so shared corners are *near* (not exactly) coincident.
    let mut verts: Vec<[f32; 3]> = Vec::new();
    for (ti, t) in tris.iter().enumerate() {
        for (ci, &corner) in t.iter().enumerate() {
            let j = (((ti * 3 + ci) % 5) as f32 - 2.0) * jitter; // [-2j, 2j]
            verts.push([
                c[corner][0] * scale + j,
                c[corner][1] * scale,
                c[corner][2] * scale,
            ]);
        }
    }

    let mut buf = Vec::new();
    for v in &verts {
        for x in v {
            buf.extend_from_slice(&x.to_le_bytes());
        }
    }
    let pos_len = buf.len();
    for i in 0..verts.len() as u32 {
        buf.extend_from_slice(&i.to_le_bytes());
    }
    let idx_len = buf.len() - pos_len;
    let total = buf.len();
    let count = verts.len();
    let hi = scale + 2.0 * jitter;

    let b64 = base64_encode(&buf);
    format!(
        r#"{{
  "asset": {{ "version": "2.0" }},
  "scene": 0,
  "scenes": [{{ "nodes": [0] }}],
  "nodes": [{{ "mesh": 0, "name": "Cube" }}],
  "meshes": [{{ "primitives": [{{ "attributes": {{ "POSITION": 0 }}, "indices": 1, "mode": 4 }}] }}],
  "accessors": [
    {{ "bufferView": 0, "componentType": 5126, "count": {count}, "type": "VEC3", "min": [-1,0,0], "max": [{hi},{scale},{scale}] }},
    {{ "bufferView": 1, "componentType": 5125, "count": {count}, "type": "SCALAR" }}
  ],
  "bufferViews": [
    {{ "buffer": 0, "byteOffset": 0, "byteLength": {pos_len}, "target": 34962 }},
    {{ "buffer": 0, "byteOffset": {pos_len}, "byteLength": {idx_len}, "target": 34963 }}
  ],
  "buffers": [{{ "byteLength": {total}, "uri": "data:application/octet-stream;base64,{b64}" }}]
}}"#
    )
    .into_bytes()
}

#[test]
fn f32_scale_cube_welds_to_a_watertight_solid() {
    // 30 m cube, per-corner copies ~5 µm apart — far above the 1 nm native weld,
    // so without the scale-aware glTF weld this imports as a leaky triangle soup.
    let bytes = cube_perface_gltf(30.0, 2.5e-6);
    let GltfScene { scene, missing, .. } = gltf_import::import(&bytes).expect("import scaled cube");

    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, missing).expect("ingest");
    assert_eq!(report.objects_created, 1, "one object");
    assert_eq!(report.watertight, 1, "f32-scale cube must weld watertight");
    assert_eq!(report.leaky, 0, "no leaky shell");
}

/// Two triangles forming a quad, in two primitives that reference *different*
/// glTF materials which nonetheless share the same color + texture image. The
/// importer must deduplicate them to a single kernel material (so the image is
/// stored once, not per-material — the fix for the OOM on large SketchUp→glTF
/// models where hundreds of materials shared a handful of images).
fn shared_texture_gltf() -> Vec<u8> {
    // Quad in the XY plane.
    let pos: [[f32; 3]; 4] = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    let idx_a: [u32; 3] = [0, 1, 2];
    let idx_b: [u32; 3] = [0, 2, 3];
    let image: [u8; 16] = *b"\x89PNG\r\n\x1a\n_faketex"; // bytes are opaque to the kernel

    let mut buf = Vec::new();
    for p in &pos {
        for v in p {
            buf.extend_from_slice(&v.to_le_bytes());
        }
    }
    let off_a = buf.len();
    for i in &idx_a {
        buf.extend_from_slice(&i.to_le_bytes());
    }
    let off_b = buf.len();
    for i in &idx_b {
        buf.extend_from_slice(&i.to_le_bytes());
    }
    let off_img = buf.len();
    buf.extend_from_slice(&image);
    let total = buf.len();
    let b64 = base64_encode(&buf);

    let tex_mat = r#"{ "pbrMetallicRoughness": { "baseColorFactor": [1,1,1,1], "baseColorTexture": { "index": 0 } } }"#;
    format!(
        r#"{{
  "asset": {{ "version": "2.0" }},
  "scene": 0,
  "scenes": [{{ "nodes": [0] }}],
  "nodes": [{{ "mesh": 0 }}],
  "meshes": [{{ "primitives": [
    {{ "attributes": {{ "POSITION": 0 }}, "indices": 1, "material": 0, "mode": 4 }},
    {{ "attributes": {{ "POSITION": 0 }}, "indices": 2, "material": 1, "mode": 4 }}
  ] }}],
  "materials": [{tex_mat}, {tex_mat}, {tex_mat}],
  "textures": [{{ "source": 0 }}],
  "images": [{{ "bufferView": 3, "mimeType": "image/png" }}],
  "accessors": [
    {{ "bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [0,0,0], "max": [1,1,0] }},
    {{ "bufferView": 1, "componentType": 5125, "count": 3, "type": "SCALAR" }},
    {{ "bufferView": 2, "componentType": 5125, "count": 3, "type": "SCALAR" }}
  ],
  "bufferViews": [
    {{ "buffer": 0, "byteOffset": 0, "byteLength": {off_a} }},
    {{ "buffer": 0, "byteOffset": {off_a}, "byteLength": 12 }},
    {{ "buffer": 0, "byteOffset": {off_b}, "byteLength": 12 }},
    {{ "buffer": 0, "byteOffset": {off_img}, "byteLength": 16 }}
  ],
  "buffers": [{{ "byteLength": {total}, "uri": "data:application/octet-stream;base64,{b64}" }}]
}}"#
    )
    .into_bytes()
}

#[test]
fn materials_sharing_a_texture_are_deduplicated() {
    let bytes = shared_texture_gltf();
    let GltfScene { scene, .. } = gltf_import::import(&bytes).expect("import");

    // Three glTF materials, one shared image → a single kernel material.
    assert_eq!(
        scene.materials.len(),
        1,
        "shared color+image deduped to one material"
    );
    assert!(
        scene.materials[0].has_texture(),
        "the deduped material keeps its texture"
    );

    // Both triangles (different glTF materials, remapped to the same one) merge
    // into the single quad face.
    let kernel::ImportNode::Mesh(recipe) = &scene.roots[0] else {
        panic!("expected a Mesh root");
    };
    assert_eq!(
        recipe.faces.len(),
        1,
        "coplanar same-material triangles merge to one face"
    );
    assert_eq!(
        recipe.face_materials,
        vec![0],
        "face references the deduped material 0"
    );
}

#[test]
fn cube_imports_as_one_watertight_object_with_six_faces() {
    let bytes = cube_gltf();
    let GltfScene { scene, missing, .. } = gltf_import::import(&bytes).expect("import cube");
    assert!(missing.is_empty(), "no missing resources");

    // One root, a single Mesh (single-use mesh → baked world Object).
    assert_eq!(scene.roots.len(), 1, "one root node");
    let kernel::ImportNode::Mesh(recipe) = &scene.roots[0] else {
        panic!("expected a Mesh root, got a group/instance");
    };
    // Heal's coplanar-triangle merge must reassemble the 12 triangles back into
    // the cube's 6 editable quad faces.
    assert_eq!(recipe.faces.len(), 6, "12 triangles merged into 6 faces");

    // Ingest: the reconstructed solid must be watertight.
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, missing).expect("ingest");
    assert_eq!(report.objects_created, 1, "one object");
    assert_eq!(report.watertight, 1, "watertight");
    assert_eq!(report.leaky, 0, "not leaky");
    assert!(report.skipped.is_empty(), "nothing skipped");
}

// ── A non-manifold fin as a triangle-soup .gltf ──────────────────────────────

/// Build a minimal `.gltf` for a "fin": three triangles sharing the edge
/// v0-v1 (every one traversing the directed edge 0→1), each in its own plane
/// so no pair can coplanar-merge. The kernel would reject the mesh whole
/// (`NonManifoldEdge`); the importer must split it instead.
fn fin_gltf() -> Vec<u8> {
    let verts: [[f32; 3]; 5] = [
        [0.0, 0.0, 0.0],  // v0 ─ shared edge
        [0.0, 1.0, 0.0],  // v1 ─ shared edge
        [1.0, 0.0, 0.0],  // tip A (plane z=0)
        [0.0, 0.0, 1.0],  // tip B (plane x=0)
        [-1.0, 0.0, 1.0], // tip C (a third, diagonal plane)
    ];
    let tris: [[u32; 3]; 3] = [[0, 1, 2], [0, 1, 3], [0, 1, 4]];

    let mut buf = Vec::new();
    for v in &verts {
        for x in v {
            buf.extend_from_slice(&x.to_le_bytes());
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

    let b64 = base64_encode(&buf);
    format!(
        r#"{{
  "asset": {{ "version": "2.0" }},
  "scene": 0,
  "scenes": [{{ "nodes": [0] }}],
  "nodes": [{{ "mesh": 0, "name": "Fin" }}],
  "meshes": [{{ "name": "Fin", "primitives": [
      {{ "attributes": {{ "POSITION": 0 }}, "indices": 1, "mode": 4 }}
  ]}}],
  "accessors": [
    {{ "bufferView": 0, "componentType": 5126, "count": 5, "type": "VEC3", "min": [-1,0,0], "max": [1,1,1] }},
    {{ "bufferView": 1, "componentType": 5125, "count": 9, "type": "SCALAR" }}
  ],
  "bufferViews": [
    {{ "buffer": 0, "byteOffset": 0, "byteLength": {pos_len}, "target": 34962 }},
    {{ "buffer": 0, "byteOffset": {pos_len}, "byteLength": {idx_len}, "target": 34963 }}
  ],
  "buffers": [{{ "byteLength": {total}, "uri": "data:application/octet-stream;base64,{b64}" }}]
}}"#
    )
    .into_bytes()
}

/// Two DISTINCT fin meshes that share the name "Fin" (glTF does not require
/// mesh names to be unique), each referenced by its own node. Both are
/// non-manifold with the same piece count, so their warning messages are
/// byte-identical.
fn two_fins_same_name_gltf() -> Vec<u8> {
    // Fin A at the origin, fin B shifted +5 in x — same topology, distinct
    // meshes (indices 0 and 1) with colliding names.
    let verts_a: [[f32; 3]; 5] = [
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        [-1.0, 0.0, 1.0],
    ];
    let verts_b: Vec<[f32; 3]> = verts_a.iter().map(|v| [v[0] + 5.0, v[1], v[2]]).collect();
    let tris: [[u32; 3]; 3] = [[0, 1, 2], [0, 1, 3], [0, 1, 4]];

    let mut buf = Vec::new();
    for v in verts_a.iter().chain(verts_b.iter()) {
        for x in v {
            buf.extend_from_slice(&x.to_le_bytes());
        }
    }
    let pos_len = buf.len(); // two 5-vertex position blocks
    for t in &tris {
        for i in t {
            buf.extend_from_slice(&i.to_le_bytes());
        }
    }
    let idx_len = buf.len() - pos_len; // one shared 9-index block layout, reused per view
    let total = buf.len();
    let pos_b_off = pos_len / 2;

    let b64 = base64_encode(&buf);
    format!(
        r#"{{
  "asset": {{ "version": "2.0" }},
  "scene": 0,
  "scenes": [{{ "nodes": [0, 1] }}],
  "nodes": [{{ "mesh": 0 }}, {{ "mesh": 1 }}],
  "meshes": [
    {{ "name": "Fin", "primitives": [{{ "attributes": {{ "POSITION": 0 }}, "indices": 1, "mode": 4 }}] }},
    {{ "name": "Fin", "primitives": [{{ "attributes": {{ "POSITION": 2 }}, "indices": 3, "mode": 4 }}] }}
  ],
  "accessors": [
    {{ "bufferView": 0, "componentType": 5126, "count": 5, "type": "VEC3", "min": [-1,0,0], "max": [1,1,1] }},
    {{ "bufferView": 2, "componentType": 5125, "count": 9, "type": "SCALAR" }},
    {{ "bufferView": 1, "componentType": 5126, "count": 5, "type": "VEC3", "min": [4,0,0], "max": [6,1,1] }},
    {{ "bufferView": 2, "componentType": 5125, "count": 9, "type": "SCALAR" }}
  ],
  "bufferViews": [
    {{ "buffer": 0, "byteOffset": 0, "byteLength": {pos_b_off}, "target": 34962 }},
    {{ "buffer": 0, "byteOffset": {pos_b_off}, "byteLength": {pos_b_off}, "target": 34962 }},
    {{ "buffer": 0, "byteOffset": {pos_len}, "byteLength": {idx_len}, "target": 34963 }}
  ],
  "buffers": [{{ "byteLength": {total}, "uri": "data:application/octet-stream;base64,{b64}" }}]
}}"#
    )
    .into_bytes()
}

/// Two distinct non-manifold meshes with the same name must each get their
/// own split warning: the report is mandated per mesh (rule 4), and a name +
/// piece-count collision on a DIFFERENT mesh must never suppress it.
#[test]
fn distinct_meshes_with_colliding_names_each_get_their_own_warning() {
    let bytes = two_fins_same_name_gltf();
    let GltfScene {
        scene,
        missing,
        warnings,
    } = gltf_import::import(&bytes).expect("import two fins");
    let fin_msg = "'Fin' came in as 3 separate pieces because some of its edges \
                   are shared by more than two faces; the shape itself is unchanged"
        .to_string();
    assert_eq!(
        warnings,
        vec![fin_msg.clone(), fin_msg],
        "each distinct mesh reports its own split, even with colliding names"
    );

    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, missing).expect("ingest");
    assert_eq!(report.objects_created, 6, "three open shells per fin");
    assert_eq!(report.leaky, 6, "every piece is an honest open shell");
    assert!(report.skipped.is_empty(), "nothing skipped");
}

/// Three triangles sharing one edge: previously the whole mesh was rejected
/// into `skipped`; now it imports as three open shells, split at the
/// non-manifold edge, with the split reported loudly and nothing skipped.
#[test]
fn non_manifold_fin_splits_into_open_shells_with_warning() {
    let bytes = fin_gltf();
    let GltfScene {
        scene,
        missing,
        warnings,
    } = gltf_import::import(&bytes).expect("import fin");
    assert!(missing.is_empty(), "no missing resources");
    assert_eq!(
        warnings,
        vec![
            "'Fin' came in as 3 separate pieces because some of its edges \
             are shared by more than two faces; the shape itself is unchanged"
                .to_string()
        ],
        "the split is reported loudly, exactly once"
    );

    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, missing).expect("ingest");
    assert_eq!(report.objects_created, 3, "one object per fin triangle");
    assert_eq!(report.leaky, 3, "every piece is an honest open shell");
    assert_eq!(report.watertight, 0);
    assert!(
        report.skipped.is_empty(),
        "nothing skipped, got: {:?}",
        report
            .skipped
            .iter()
            .map(|s| (&s.name, &s.reason))
            .collect::<Vec<_>>()
    );
}

// ── Malformed index buffers must not panic the import ────────────────────────

/// A cube whose index buffer contains one out-of-range vertex index (999 with
/// only 8 positions). The glTF crate's JSON validation checks accessor/buffer
/// *references*, never buffer *values*, so this reaches the importer — which
/// must skip the garbage triangle instead of panicking in the heal pass.
fn bad_index_cube_gltf() -> Vec<u8> {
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
    let mut tris: [[u32; 3]; 12] = [
        [0, 1, 2],
        [0, 2, 3],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [3, 2, 6],
        [3, 6, 7],
        [0, 3, 7],
        [0, 7, 4],
        [1, 2, 6],
        [1, 6, 5],
    ];
    tris[11][2] = 999; // out-of-range vertex index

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

    let b64 = base64_encode(&buf);
    format!(
        r#"{{
  "asset": {{ "version": "2.0" }},
  "scene": 0,
  "scenes": [{{ "nodes": [0] }}],
  "nodes": [{{ "mesh": 0, "name": "BadCube" }}],
  "meshes": [{{ "name": "BadCube", "primitives": [
      {{ "attributes": {{ "POSITION": 0 }}, "indices": 1, "mode": 4 }}
  ]}}],
  "accessors": [
    {{ "bufferView": 0, "componentType": 5126, "count": 8, "type": "VEC3", "min": [0,0,0], "max": [1,1,1] }},
    {{ "bufferView": 1, "componentType": 5125, "count": 36, "type": "SCALAR" }}
  ],
  "bufferViews": [
    {{ "buffer": 0, "byteOffset": 0, "byteLength": {pos_len}, "target": 34962 }},
    {{ "buffer": 0, "byteOffset": {pos_len}, "byteLength": {idx_len}, "target": 34963 }}
  ],
  "buffers": [{{ "byteLength": {total}, "uri": "data:application/octet-stream;base64,{b64}" }}]
}}"#
    )
    .into_bytes()
}

/// An out-of-range index-buffer value must not panic the import: the garbage
/// triangle is skipped and the rest of the mesh still imports (as an honest
/// open shell, one triangle short of closing).
#[test]
fn out_of_range_index_buffer_does_not_panic() {
    let bytes = bad_index_cube_gltf();
    let GltfScene {
        scene,
        missing,
        warnings,
    } = gltf_import::import(&bytes).expect("import must not panic on a bad index buffer");

    // The skipped garbage triangle is reported loudly (rule 4), once per
    // affected mesh.
    assert_eq!(
        warnings,
        vec![
            "'BadCube' index buffer references vertices past the end of its \
             vertex array; 1 triangle skipped"
                .to_string()
        ],
        "the skipped out-of-range triangle is reported loudly"
    );

    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, missing).expect("ingest");
    assert_eq!(report.objects_created, 1, "the rest of the cube imports");
    assert_eq!(report.leaky, 1, "one triangle short of closing → leaky");
}

// ── Weld tolerance must follow the node transform ────────────────────────────

/// A per-face-vertex unit cube (36 vertices, deterministic sub-µm x jitter)
/// under a node `scale` — the shape a model authored in local units and
/// scaled to meters takes. The weld tolerance must include the node's linear
/// scale: computed from raw local positions alone it is 100× too tight and
/// every seam stays split.
fn scaled_perface_cube_gltf(
    node_scale: f32,
    jitter: f32,
    translation_x: f32,
    local_offset_x: f32,
    unused_vertex_x: Option<f32>,
    second_cube_offset_x: Option<f32>,
) -> Vec<u8> {
    let c: [[f32; 3]; 8] = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
        [0.0, 1.0, 1.0],
    ];
    let tris: [[usize; 3]; 12] = [
        [0, 1, 2],
        [0, 2, 3],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [3, 2, 6],
        [3, 6, 7],
        [0, 3, 7],
        [0, 7, 4],
        [1, 2, 6],
        [1, 6, 5],
    ];

    let mut verts: Vec<[f32; 3]> = Vec::new();
    for offset_x in [Some(local_offset_x), second_cube_offset_x]
        .into_iter()
        .flatten()
    {
        for (ti, t) in tris.iter().enumerate() {
            for (ci, &corner) in t.iter().enumerate() {
                let j = (((ti * 3 + ci) % 5) as f32 - 2.0) * jitter; // [-2j, 2j]
                verts.push([c[corner][0] + offset_x + j, c[corner][1], c[corner][2]]);
            }
        }
    }
    let index_count = verts.len();
    if let Some(x) = unused_vertex_x {
        verts.push([x, 0.0, 0.0]);
    }

    let mut buf = Vec::new();
    for v in &verts {
        for x in v {
            buf.extend_from_slice(&x.to_le_bytes());
        }
    }
    let pos_len = buf.len();
    for i in 0..index_count as u32 {
        buf.extend_from_slice(&i.to_le_bytes());
    }
    let idx_len = buf.len() - pos_len;
    let total = buf.len();
    let count = verts.len();
    let hi = (local_offset_x + 1.0 + 2.0 * jitter)
        .max(second_cube_offset_x.map_or(0.0, |x| x + 1.0 + 2.0 * jitter))
        .max(unused_vertex_x.unwrap_or(0.0));
    let lo = local_offset_x - 2.0 * jitter;

    let b64 = base64_encode(&buf);
    format!(
        r#"{{
  "asset": {{ "version": "2.0" }},
  "scene": 0,
  "scenes": [{{ "nodes": [0] }}],
  "nodes": [{{ "mesh": 0, "name": "ScaledCube", "scale": [{node_scale}, {node_scale}, {node_scale}], "translation": [{translation_x}, 0, 0] }}],
  "meshes": [{{ "primitives": [{{ "attributes": {{ "POSITION": 0 }}, "indices": 1, "mode": 4 }}] }}],
  "accessors": [
    {{ "bufferView": 0, "componentType": 5126, "count": {count}, "type": "VEC3", "min": [{lo},0,0], "max": [{hi},1,1] }},
    {{ "bufferView": 1, "componentType": 5125, "count": {index_count}, "type": "SCALAR" }}
  ],
  "bufferViews": [
    {{ "buffer": 0, "byteOffset": 0, "byteLength": {pos_len}, "target": 34962 }},
    {{ "buffer": 0, "byteOffset": {pos_len}, "byteLength": {idx_len}, "target": 34963 }}
  ],
  "buffers": [{{ "byteLength": {total}, "uri": "data:application/octet-stream;base64,{b64}" }}]
}}"#
    )
    .into_bytes()
}

#[test]
fn scaled_node_cube_welds_to_a_watertight_solid() {
    // Local unit cube under node scale=100 with ~0.24 µm local seams
    // (~24 µm world). A weld tolerance computed from the LOCAL positions
    // (max_abs≈1 → 1 µm) misses every world-scale seam; applying the node's
    // linear scale (max_abs≈100 → 100 µm) welds them all.
    let bytes = scaled_perface_cube_gltf(100.0, 2.4e-7, 0.0, 0.0, None, None);
    let GltfScene { scene, missing, .. } = gltf_import::import(&bytes).expect("import scaled cube");

    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, missing).expect("ingest");
    assert_eq!(report.objects_created, 1, "one object");
    assert_eq!(
        report.watertight, 1,
        "scaled-node cube must weld watertight (tolerance follows the bake)"
    );
    assert_eq!(report.leaky, 0, "no leaky shell");
}

#[test]
fn node_translation_does_not_change_welding_or_erase_unit_cube() {
    for translation_x in [0.0, 1_000_000.0, 10_000_000.0] {
        let bytes = scaled_perface_cube_gltf(1.0, 2.4e-7, translation_x, 0.0, None, None);
        let GltfScene {
            scene,
            missing,
            warnings,
        } = gltf_import::import(&bytes).expect("import translated cube");
        assert!(
            warnings.is_empty(),
            "translation={translation_x}: {warnings:?}"
        );

        let mut doc = Document::new();
        let (report, _) = doc.ingest(scene, missing).expect("ingest translated cube");
        assert_eq!(report.objects_created, 1, "translation={translation_x}");
        assert_eq!(report.watertight, 1, "translation={translation_x}");
        assert_eq!(report.leaky, 0, "translation={translation_x}");
        assert!(report.skipped.is_empty(), "translation={translation_x}");
    }
}

#[test]
fn distant_mesh_local_coordinates_do_not_erase_unit_cube() {
    let bytes = scaled_perface_cube_gltf(1.0, 0.0, 0.0, 10_000_000.0, None, None);
    let GltfScene {
        scene,
        missing,
        warnings,
    } = gltf_import::import(&bytes).expect("import local-offset cube");
    assert!(warnings.is_empty(), "{warnings:?}");

    let mut doc = Document::new();
    let (report, _) = doc
        .ingest(scene, missing)
        .expect("ingest local-offset cube");
    assert_eq!(report.objects_created, 1);
    assert_eq!(report.watertight, 1);
    assert_eq!(report.leaky, 0);
    assert!(report.skipped.is_empty());
}

#[test]
fn distant_unused_position_does_not_erase_cube() {
    let bytes = scaled_perface_cube_gltf(1.0, 2.4e-7, 0.0, 0.0, Some(10_000_000.0), None);
    let GltfScene {
        scene,
        missing,
        warnings,
    } = gltf_import::import(&bytes).expect("import cube with unused distant position");
    assert!(warnings.is_empty(), "{warnings:?}");

    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, missing).expect("ingest cube");
    assert_eq!(report.objects_created, 1);
    assert_eq!(report.watertight, 1);
    assert_eq!(report.leaky, 0);
    assert!(report.skipped.is_empty());
}

#[test]
fn distant_unused_position_does_not_weld_across_valid_gap() {
    for unused_vertex_x in [None, Some(10_000_000.0)] {
        let bytes = scaled_perface_cube_gltf(1.0, 0.0, 0.0, 0.0, unused_vertex_x, Some(1.1));
        let GltfScene {
            scene,
            missing,
            warnings,
        } = gltf_import::import(&bytes).expect("import separated cubes");
        assert!(
            warnings.is_empty(),
            "outlier={unused_vertex_x:?}: {warnings:?}"
        );

        let mut doc = Document::new();
        let (report, _) = doc.ingest(scene, missing).expect("ingest separated cubes");
        assert_eq!(report.objects_created, 1, "outlier={unused_vertex_x:?}");
        assert_eq!(report.watertight, 1, "outlier={unused_vertex_x:?}");
        assert_eq!(report.leaky, 0, "outlier={unused_vertex_x:?}");
        assert!(report.skipped.is_empty(), "outlier={unused_vertex_x:?}");
    }
}

/// A `.gltf` whose node graph contains a cycle (node 0 → child 1 → child 0).
/// The glTF spec forbids this, but the `gltf` crate's validation does not
/// check for it, so a hostile file can pass validation and — without a cycle
/// guard — drive the importer's node recursion into a stack overflow
/// (audit sec-web-untrusted). Same cube buffers as `cube_gltf`, different
/// node graph.
fn cyclic_node_gltf() -> Vec<u8> {
    let base = String::from_utf8(cube_gltf()).unwrap();
    // Swap the single-node scene for a two-node cycle rooted at 0.
    base.replace(
        r#""scenes": [{ "nodes": [0] }],
  "nodes": [{ "mesh": 0, "name": "Cube" }],"#,
        r#""scenes": [{ "nodes": [0] }],
  "nodes": [
    { "mesh": 0, "name": "A", "children": [1] },
    { "mesh": 0, "name": "B", "children": [0] }
  ],"#,
    )
    .into_bytes()
}

#[test]
fn cyclic_node_graph_terminates_instead_of_overflowing() {
    let bytes = cyclic_node_gltf();
    // The only requirement is that this RETURNS at all (no stack overflow /
    // infinite recursion). A cycle-broken import still yields the cube once.
    let result = gltf_import::import(&bytes);
    assert!(
        result.is_ok(),
        "cyclic-node import should terminate with a scene"
    );
}

/// `cube_gltf`'s cube under three nested nodes, each scaled by `s`: each
/// scale is a finite f32, but they compose to `s³`.
fn nested_scale_cube_gltf(s: f32) -> Vec<u8> {
    let base = String::from_utf8(cube_gltf()).unwrap();
    let nodes = format!(
        r#""nodes": [
    {{ "name": "Outer", "scale": [{s:e}, {s:e}, {s:e}], "children": [1] }},
    {{ "name": "Middle", "scale": [{s:e}, {s:e}, {s:e}], "children": [2] }},
    {{ "mesh": 0, "name": "Cube", "scale": [{s:e}, {s:e}, {s:e}] }}
  ],"#
    );
    let out = base.replace(r#""nodes": [{ "mesh": 0, "name": "Cube" }],"#, &nodes);
    assert_ne!(out, base, "the node list was replaced");
    out.into_bytes()
}

/// Nested node scales that bake a cube out to 1e78 m or more on a side
/// leave each face too large for a plane (its Newell vector overflows its
/// length): the import skips the mesh with a reason instead of building a
/// solid no file reopens, and the document still saves and reopens. The
/// same file at 1e15 m (1e5 per node) imports as one watertight solid.
#[test]
fn a_cube_too_large_for_its_face_planes_is_skipped_with_a_reason() {
    // 1e78 m, and 1e90 m, where the heal's scale-relative sliver gate
    // overflows too and must keep the faces for the kernel to refuse.
    for s in [1e26, 1e30] {
        let GltfScene { scene, missing, .. } =
            gltf_import::import(&nested_scale_cube_gltf(s)).expect("parse");
        let mut doc = Document::new();
        let (report, _) = doc.ingest(scene, missing).expect("ingest");
        assert_eq!(report.objects_created, 0, "{s:e}: nothing built");
        assert_eq!(report.skipped.len(), 1, "{s:e}: the cube is skipped");
        assert!(
            !report.skipped[0].reason.is_empty(),
            "{s:e}: the skip carries a reason"
        );
        Document::load(&doc.save()).expect("the document reopens");
    }

    let GltfScene { scene, missing, .. } =
        gltf_import::import(&nested_scale_cube_gltf(1e5)).expect("parse");
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, missing).expect("ingest");
    assert_eq!(report.objects_created, 1);
    assert_eq!(report.watertight, 1);
    assert!(report.skipped.is_empty());
    Document::load(&doc.save()).expect("the document reopens");
}

// ── Weld tolerance against awkward mesh contents ─────────────────────────────

type Triangle = [[f32; 3]; 3];

/// The 12 triangles of an axis-aligned cube, three vertices of their own each.
fn cube_soup(origin: [f32; 3], size: f32) -> Vec<Triangle> {
    box_soup(origin, [size; 3])
}

/// [`cube_soup`] for a box with sides of different lengths.
fn box_soup(origin: [f32; 3], size: [f32; 3]) -> Vec<Triangle> {
    let tris: [[usize; 3]; 12] = [
        [0, 1, 2],
        [0, 2, 3],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [3, 2, 6],
        [3, 6, 7],
        [0, 3, 7],
        [0, 7, 4],
        [1, 2, 6],
        [1, 6, 5],
    ];
    tris.map(|t| {
        t.map(|corner| {
            let unit = [
                matches!(corner, 1 | 2 | 5 | 6),
                matches!(corner, 2 | 3 | 6 | 7),
                corner >= 4,
            ];
            [0, 1, 2].map(|i| origin[i] + if unit[i] { size[i] } else { 0.0 })
        })
    })
    .to_vec()
}

/// Move every other triangle's x coordinates up by `ulps` float32 steps, so
/// copies of a shared corner can disagree by that much. The step grows with the
/// coordinate: at x = 0 it is subnormal, far below any weld tolerance, so a
/// shape starting there has measurable gaps only on its other X side.
fn split_seams(tris: &mut [Triangle], ulps: u32) {
    for tri in tris.iter_mut().step_by(2) {
        for v in tri {
            for _ in 0..ulps {
                v[0] = v[0].next_up();
            }
        }
    }
}

/// One mesh, one primitive, indexing `tris` in order; `unused` positions are
/// appended to the vertex array without any index naming them.
fn soup_gltf(tris: &[Triangle], unused: &[[f32; 3]]) -> Vec<u8> {
    let verts: Vec<[f32; 3]> = tris.iter().flatten().chain(unused).copied().collect();
    let index_count = tris.len() * 3;
    let mut buf = Vec::new();
    for x in verts.iter().flatten() {
        buf.extend_from_slice(&x.to_le_bytes());
    }
    let pos_len = buf.len();
    for i in 0..index_count as u32 {
        buf.extend_from_slice(&i.to_le_bytes());
    }
    let idx_len = buf.len() - pos_len;
    let total = buf.len();
    let count = verts.len();
    let bound = |axis: usize, pick: fn(f32, f32) -> f32| {
        verts
            .iter()
            .map(|v| v[axis])
            .reduce(pick)
            .expect("vertices")
    };
    let (lx, ly, lz) = (bound(0, f32::min), bound(1, f32::min), bound(2, f32::min));
    let (hx, hy, hz) = (bound(0, f32::max), bound(1, f32::max), bound(2, f32::max));

    let b64 = base64_encode(&buf);
    format!(
        r#"{{
  "asset": {{ "version": "2.0" }},
  "scene": 0,
  "scenes": [{{ "nodes": [0] }}],
  "nodes": [{{ "mesh": 0, "name": "Soup" }}],
  "meshes": [{{ "primitives": [{{ "attributes": {{ "POSITION": 0 }}, "indices": 1, "mode": 4 }}] }}],
  "accessors": [
    {{ "bufferView": 0, "componentType": 5126, "count": {count}, "type": "VEC3", "min": [{lx},{ly},{lz}], "max": [{hx},{hy},{hz}] }},
    {{ "bufferView": 1, "componentType": 5125, "count": {index_count}, "type": "SCALAR" }}
  ],
  "bufferViews": [
    {{ "buffer": 0, "byteOffset": 0, "byteLength": {pos_len}, "target": 34962 }},
    {{ "buffer": 0, "byteOffset": {pos_len}, "byteLength": {idx_len}, "target": 34963 }}
  ],
  "buffers": [{{ "byteLength": {total}, "uri": "data:application/octet-stream;base64,{b64}" }}]
}}"#
    )
    .into_bytes()
}

/// Import `bytes` and require one watertight object of `faces` faces.
fn assert_one_solid(bytes: &[u8], faces: usize) {
    let GltfScene {
        scene,
        missing,
        warnings,
    } = gltf_import::import(bytes).expect("import");
    assert!(warnings.is_empty(), "{warnings:?}");
    let [kernel::ImportNode::Mesh(recipe)] = scene.roots.as_slice() else {
        panic!("expected one mesh root, got {}", scene.roots.len());
    };
    assert_eq!(recipe.faces.len(), faces, "faces");

    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, missing).expect("ingest");
    assert_eq!(report.objects_created, 1, "one object");
    assert_eq!(report.watertight, 1, "watertight");
    assert_eq!(report.leaky, 0, "no leaky shell");
    assert!(report.skipped.is_empty());
}

/// A 1 mm part in the same mesh as a 30 m cube must not tighten the weld
/// below the cube's float32 seams.
#[test]
fn small_part_in_a_large_mesh_does_not_open_the_large_seams() {
    let mut tris = cube_soup([0.0, 0.0, 0.0], 30.0);
    split_seams(&mut tris, 2);
    tris.extend(cube_soup([40.0, 0.0, 0.0], 0.001));
    assert_one_solid(&soup_gltf(&tris, &[]), 12);
}

/// Float32 steps at 100 m are 7.6 µm, wider than a 1 m span alone suggests.
#[test]
fn unit_cube_100m_from_its_mesh_origin_welds_float32_seams() {
    let mut tris = cube_soup([100.0, 0.0, 0.0], 1.0);
    split_seams(&mut tris, 1);
    assert_one_solid(&soup_gltf(&tris, &[]), 6);
}

/// A triangle with a 50 nm edge collapses in the weld; it must not set the
/// tolerance for the cube beside it.
#[test]
fn sliver_triangle_does_not_open_the_cube_seams() {
    let mut tris = cube_soup([1.0, 0.0, 0.0], 1.0);
    split_seams(&mut tris, 2);
    tris.push([[0.0, 0.0, 0.0], [5e-8, 0.0, 0.0], [0.0, 0.5, 0.0]]);
    assert_one_solid(&soup_gltf(&tris, &[]), 6);
}

/// A position no index names changes nothing about the imported geometry.
#[test]
fn unused_distant_position_leaves_the_geometry_unchanged() {
    let mut tris = cube_soup([0.0, 0.0, 0.0], 1.0);
    split_seams(&mut tris, 2);
    // A second cube 2 mm away, which an inflated tolerance would weld on.
    tris.extend(cube_soup([1.002, 0.0, 0.0], 1.0));
    let far = [1e7, -1e7, 1e7];
    assert_one_solid(&soup_gltf(&tris, &[]), 12);
    assert_one_solid(&soup_gltf(&tris, &[far]), 12);
}

/// A site mesh authored 10 km from its origin and translated back keeps a 5 mm
/// plate: the weld follows the coordinates it ends up at, not the large ones
/// it was authored at.
#[test]
fn thin_plate_survives_translation_back_from_large_mesh_coordinates() {
    let mut tris = box_soup([10_000.0, 0.0, 0.0], [1.0, 0.005, 1.0]);
    // A second part 100 m along, so the mesh is wide.
    tris.extend(cube_soup([10_099.0, 0.0, 0.0], 1.0));
    let plain = String::from_utf8(soup_gltf(&tris, &[])).expect("utf-8");
    let recentred = plain.replace(
        r#""name": "Soup" }]"#,
        r#""name": "Soup", "translation": [-10050, 0, 0] }]"#,
    );
    assert_ne!(recentred, plain, "the node was translated");
    assert_one_solid(recentred.as_bytes(), 12);
}

// ── A mesh that heals to nothing must say so ─────────────────────────────────

/// Import `bytes` and require that it creates no object AND says why: a mesh
/// whose every face is dropped must not vanish without a word (the import
/// report would read only "No objects were created."). The report names what
/// the object would have been named: here its one node, "Soup".
fn assert_vanished_mesh_is_reported(bytes: &[u8]) {
    let GltfScene {
        scene,
        missing,
        warnings,
    } = gltf_import::import(bytes).expect("import");
    let mut doc = Document::new();
    let (report, _) = doc.ingest(scene, missing).expect("ingest");
    assert_eq!(report.objects_created, 0, "nothing in this mesh can build");
    assert_eq!(
        warnings,
        ["'Soup' was left out because none of its faces could be built"]
    );
    assert!(report.skipped.is_empty());
}

/// Every triangle is a zero-area sliver (three collinear corners).
#[test]
fn mesh_of_only_collinear_slivers_is_reported() {
    let tris: Vec<Triangle> = vec![
        [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
        [[0.0, 1.0, 0.0], [1.0, 1.0, 0.0], [2.0, 1.0, 0.0]],
        [[0.0, 0.0, 1.0], [0.0, 1.0, 1.0], [0.0, 2.0, 1.0]],
    ];
    assert_vanished_mesh_is_reported(&soup_gltf(&tris, &[]));
}

/// Every triangle has a NaN corner (the bounds `soup_gltf` writes skip it).
#[test]
fn mesh_of_only_non_finite_triangles_is_reported() {
    let nan = f32::NAN;
    let tris: Vec<Triangle> = vec![
        [[nan, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        [[1.0, 0.0, 0.0], [1.0, nan, 0.0], [0.0, 1.0, 1.0]],
        [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 1.0, nan]],
    ];
    assert_vanished_mesh_is_reported(&soup_gltf(&tris, &[]));
}

/// Node scales that compose past what a float can hold leave no vertex
/// anywhere, so the mesh under them is lost whole.
#[test]
fn mesh_under_node_scales_composing_to_infinity_is_reported() {
    // Nine nested nodes of scale 1e38: 1e342 overflows an f64.
    let mut nodes: Vec<String> = (1..9)
        .map(|child| format!(r#"{{ "scale": [1e38, 1e38, 1e38], "children": [{child}] }}"#))
        .collect();
    nodes.push(r#"{ "scale": [1e38, 1e38, 1e38], "mesh": 0, "name": "Soup" }"#.to_string());
    let plain = String::from_utf8(soup_gltf(&cube_soup([0.0, 0.0, 0.0], 1.0), &[])).expect("utf8");
    let one_node = r#""nodes": [{ "mesh": 0, "name": "Soup" }]"#;
    assert!(plain.contains(one_node));
    let nested = plain.replace(one_node, &format!(r#""nodes": [{}]"#, nodes.join(",")));
    assert_vanished_mesh_is_reported(nested.as_bytes());
}

/// A shared mesh is healed once for its definition and again under each
/// node when that leaves nothing; it is still reported once.
#[test]
fn shared_mesh_that_heals_to_nothing_is_reported_once() {
    let tris: Vec<Triangle> = vec![[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]]];
    let plain = String::from_utf8(soup_gltf(&tris, &[])).expect("utf8");
    let one = plain
        .replace(
            r#""scenes": [{ "nodes": [0] }]"#,
            r#""scenes": [{ "nodes": [0, 1] }]"#,
        )
        .replace(
            r#""nodes": [{ "mesh": 0, "name": "Soup" }]"#,
            r#""nodes": [{ "mesh": 0, "name": "A" }, { "mesh": 0, "name": "B" }]"#,
        );
    let out = gltf_import::import(one.as_bytes()).expect("import");
    assert_eq!(
        out.warnings,
        ["'mesh_0' was left out because none of its faces could be built"]
    );
}
