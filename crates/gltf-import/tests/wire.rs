//! What the glTF import asks of the heal pass, and how it tells a picture's
//! type.

use gltf_import::{GltfScene, import};
use kernel::{ImageFormat, ImportNode, MeshRecipe, Point3};

fn b64(bytes: &[u8]) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    bytes
        .chunks(3)
        .flat_map(|c| {
            let n = (0..3).fold(0u32, |n, i| n << 8 | u32::from(*c.get(i).unwrap_or(&0)));
            (0..4).map(move |i| {
                if i <= c.len() {
                    char::from(ABC[(n >> (18 - 6 * i) & 63) as usize])
                } else {
                    '='
                }
            })
        })
        .collect()
}

/// A file of one mesh: unindexed triangles, `uvs` one per corner if given,
/// `extra` more top-level members, each followed by a comma.
fn file(corners: &[[f32; 3]], uvs: Option<&[[f32; 2]]>, extra: &str, material: &str) -> String {
    file_with(corners, uvs, &[], extra, material)
}

/// [`file`], with `tail` as one more buffer view after the geometry.
fn file_with(
    corners: &[[f32; 3]],
    uvs: Option<&[[f32; 2]]>,
    tail: &[u8],
    extra: &str,
    material: &str,
) -> String {
    let mut bin: Vec<u8> = corners
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let split = bin.len();
    let (mut views, mut accessors, mut attributes) = (
        format!("{{\"buffer\":0,\"byteLength\":{split}}}"),
        format!(
            "{{\"bufferView\":0,\"componentType\":5126,\"count\":{},\"type\":\"VEC3\",\
             \"min\":[-100,-100,-100],\"max\":[100,100,100]}}",
            corners.len()
        ),
        "\"POSITION\":0".to_string(),
    );
    if let Some(uvs) = uvs {
        bin.extend(uvs.iter().flatten().flat_map(|v| v.to_le_bytes()));
        views += &format!(
            ",{{\"buffer\":0,\"byteOffset\":{split},\"byteLength\":{}}}",
            bin.len() - split
        );
        accessors += &format!(
            ",{{\"bufferView\":1,\"componentType\":5126,\"count\":{},\"type\":\"VEC2\"}}",
            uvs.len()
        );
        attributes += ",\"TEXCOORD_0\":1";
    }
    if !tail.is_empty() {
        views += &format!(
            ",{{\"buffer\":0,\"byteOffset\":{},\"byteLength\":{}}}",
            bin.len(),
            tail.len()
        );
        bin.extend(tail);
    }
    format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},{extra}\
         \"buffers\":[{{\"byteLength\":{},\"uri\":\"data:application/octet-stream;base64,{}\"}}],\
         \"bufferViews\":[{views}],\"accessors\":[{accessors}],\"materials\":[{material}],\
         \"meshes\":[{{\"primitives\":[{{\"attributes\":{{{attributes}}},\"material\":0}}]}}],\
         \"nodes\":[{{\"mesh\":0}}],\"scenes\":[{{\"nodes\":[0]}}],\"scene\":0}}",
        bin.len(),
        b64(&bin)
    )
}

fn read(json: String) -> GltfScene {
    import(json.as_bytes()).unwrap_or_else(|e| panic!("{e}"))
}

fn recipes(out: &GltfScene) -> Vec<&MeshRecipe> {
    let mut found = Vec::new();
    let mut stack: Vec<&ImportNode> = out.scene.roots.iter().collect();
    while let Some(node) = stack.pop() {
        match node {
            ImportNode::Mesh(m) => found.push(m),
            ImportNode::Group { children, .. } => stack.extend(children),
            ImportNode::Instance { .. } => {}
        }
    }
    found
}

const QUAD: [[f32; 3]; 6] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [1.0, 1.0, 0.0],
    [0.0, 0.0, 0.0],
    [1.0, 1.0, 0.0],
    [0.0, 1.0, 0.0],
];

/// No one placement fits both triangles.
const UNRELATED: [[f32; 2]; 6] = [
    [0.0, 0.0],
    [1.0, 0.0],
    [1.0, 1.0],
    [0.3, 0.9],
    [0.1, 0.2],
    [0.8, 0.4],
];

#[test]
fn unrelated_coordinates_do_not_keep_an_untextured_flat_side_apart() {
    let out = read(file(&QUAD, Some(&UNRELATED), "", "{}"));
    let meshes = recipes(&out);
    assert_eq!(meshes[0].faces.len(), 1);
    assert_eq!(meshes[0].face_uv_frames, [None]);
}

#[test]
fn a_textured_side_keeps_two_placements_apart() {
    let out = read(file(
        &QUAD,
        Some(&UNRELATED),
        "\"images\":[{\"uri\":\"data:image/png;base64,iVBORw0KGgo=\"}],\
         \"textures\":[{\"source\":0}],",
        "{\"pbrMetallicRoughness\":{\"baseColorTexture\":{\"index\":0}}}",
    ));
    let meshes = recipes(&out);
    assert_eq!(meshes[0].faces.len(), 2);
    assert!(meshes[0].face_uv_frames.iter().all(Option::is_some));
}

#[test]
fn a_mesh_joined_only_in_part_says_so() {
    // 1000 triangles on one line from a corner, each ending a little farther.
    let corners: Vec<[f32; 3]> = (1..=1000)
        .flat_map(|i| {
            [
                [0.0, 0.0, 0.0],
                [i as f32 * 20e-6, 0.0, 0.0],
                [0.0, 1.0, 0.0],
            ]
        })
        .collect();
    let out = read(file(&corners, None, "", "{}"));
    let said: Vec<&String> = out
        .warnings
        .iter()
        .filter(|w| w.contains("not joined to every point"))
        .collect();
    assert_eq!(said.len(), 1, "{:?}", out.warnings);
    assert!(
        said[0].starts_with("'mesh_0' had ")
            && said[0].ends_with(
                " faces that were not joined to every point along their edges because \
                 there are too many of them, so the shape may have gaps there"
            ),
        "{}",
        said[0]
    );
}

/// A 20 x 20 x 5 mm block whose top is a 0.2 mm arch cut into fine strips.
fn shallow_arch() -> Vec<[f32; 3]> {
    const MM: f64 = 1e-3;
    let n = 100;
    let top = |i: usize| {
        let t = i as f64 / f64::from(n);
        (t * 20.0, 5.0 + 0.8 * t * (1.0 - t))
    };
    let mut corners = Vec::new();
    let mut quad = |a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]| {
        for p in [a, b, c, a, c, d] {
            corners.push(p.map(|v| (v * MM) as f32));
        }
    };
    for i in 0..n as usize {
        let ((x0, z0), (x1, z1)) = (top(i), top(i + 1));
        quad([x0, 0.0, z0], [x1, 0.0, z1], [x1, 20.0, z1], [x0, 20.0, z0]);
        quad(
            [x0, 0.0, 0.0],
            [x0, 20.0, 0.0],
            [x1, 20.0, 0.0],
            [x1, 0.0, 0.0],
        );
        quad([x0, 0.0, 0.0], [x1, 0.0, 0.0], [x1, 0.0, z1], [x0, 0.0, z0]);
        quad(
            [x1, 20.0, 0.0],
            [x0, 20.0, 0.0],
            [x0, 20.0, z0],
            [x1, 20.0, z1],
        );
    }
    quad(
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 5.0],
        [0.0, 20.0, 5.0],
        [0.0, 20.0, 0.0],
    );
    quad(
        [20.0, 0.0, 0.0],
        [20.0, 20.0, 0.0],
        [20.0, 20.0, 5.0],
        [20.0, 0.0, 5.0],
    );
    corners
}

/// How far the farthest corner lies off the plane of its face.
fn worst_bend(meshes: &[&MeshRecipe]) -> f64 {
    let mut worst = 0.0_f64;
    for r in meshes {
        for face in &r.faces {
            let pts: Vec<Point3> = face.iter().map(|&i| r.positions[i]).collect();
            // Newell normal and centroid of the face.
            let mut n = [0.0; 3];
            let mut c = [0.0; 3];
            for (k, a) in pts.iter().enumerate() {
                let b = pts[(k + 1) % pts.len()];
                n[0] += (a.y - b.y) * (a.z + b.z);
                n[1] += (a.z - b.z) * (a.x + b.x);
                n[2] += (a.x - b.x) * (a.y + b.y);
                c[0] += a.x / pts.len() as f64;
                c[1] += a.y / pts.len() as f64;
                c[2] += a.z / pts.len() as f64;
            }
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            for a in &pts {
                let d = (a.x - c[0]) * n[0] + (a.y - c[1]) * n[1] + (a.z - c[2]) * n[2];
                worst = worst.max((d / len).abs());
            }
        }
    }
    worst
}

#[test]
fn a_finely_cut_shallow_curve_is_not_flattened_into_one_face() {
    let out = read(file(&shallow_arch(), None, "", "{}"));
    let worst = worst_bend(&recipes(&out));
    assert!(
        worst <= 1e-5,
        "a face bends {:.3} mm out of its plane",
        worst * 1e3
    );
}

const PNG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
const JPEG: [u8; 4] = [0xff, 0xd8, 0xff, 0xd9];

/// The type the picture in `image` (the body of an image) comes in as.
fn format_of(image: &str) -> Option<ImageFormat> {
    let out = read(file(
        &QUAD,
        None,
        &format!("\"images\":[{image}],\"textures\":[{{\"source\":0}}],"),
        "{\"pbrMetallicRoughness\":{\"baseColorTexture\":{\"index\":0}}}",
    ));
    out.scene.materials[0].texture.as_ref().map(|t| t.format)
}

#[test]
fn a_picture_is_read_as_what_its_bytes_are() {
    for (declared, bytes, want) in [
        ("image/png", &JPEG[..], ImageFormat::Jpeg),
        ("image/jpeg", &PNG[..], ImageFormat::Png),
        ("image/webp", &PNG[..], ImageFormat::Png),
        ("application/octet-stream", &JPEG[..], ImageFormat::Jpeg),
        ("", &PNG[..], ImageFormat::Png),
    ] {
        let data = b64(bytes);
        assert_eq!(
            format_of(&format!("{{\"uri\":\"data:{declared};base64,{data}\"}}")),
            Some(want),
            "declared '{declared}' in the URI"
        );
        assert_eq!(
            format_of(&format!(
                "{{\"uri\":\"data:;base64,{data}\",\"mimeType\":\"{declared}\"}}"
            )),
            Some(want),
            "declared '{declared}' on the image"
        );
    }
}

#[test]
fn a_picture_in_a_buffer_view_is_read_as_what_its_bytes_are() {
    // The picture follows the positions in the one buffer, as view 1.
    let json = file_with(
        &QUAD,
        None,
        &JPEG,
        "\"images\":[{\"bufferView\":1,\"mimeType\":\"image/png\"}],\
         \"textures\":[{\"source\":0}],",
        "{\"pbrMetallicRoughness\":{\"baseColorTexture\":{\"index\":0}}}",
    );
    let out = read(json);
    assert_eq!(
        out.scene.materials[0].texture.as_ref().map(|t| t.format),
        Some(ImageFormat::Jpeg)
    );
}
