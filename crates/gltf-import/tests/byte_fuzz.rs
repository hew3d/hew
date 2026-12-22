//! Byte-mutation fuzz (DEVELOPMENT.md rule 3): random corruptions of valid
//! .glb fixtures must never panic or hang the importer — malformed input
//! fails typed (or heals into a reportable scene), never crashes.

mod fuzz_support;

use fuzz_support::{ingest_and_reopen, run_bounded};
use proptest::prelude::*;

const FIXTURES: &[&[u8]] = &[
    include_bytes!("fixtures/box.glb"),
    include_bytes!("fixtures/countertop.glb"),
    include_bytes!("fixtures/instances.glb"),
];

proptest! {
    #[test]
    fn mutated_glb_never_panics(
        seed in 0usize..3,
        mutations in proptest::collection::vec((any::<usize>(), any::<u8>()), 1..48),
        truncate in proptest::option::of(any::<usize>()),
    ) {
        let mut bytes = FIXTURES[seed].to_vec();
        for &(pos, val) in &mutations {
            let i = pos % bytes.len();
            bytes[i] = val;
        }
        if let Some(t) = truncate {
            bytes.truncate(t % (bytes.len() + 1));
        }
        // Typed errors and healed-with-warnings scenes are both fine;
        // panics and hangs are the failure mode under test.
        drive("gltf-mutated", bytes);
    }

    #[test]
    fn generated_gltf_never_panics(json in structured::document()) {
        drive("gltf-structured", json.into_bytes());
    }
}

/// Panics the importer catches itself count too (they abort the wasm build).
fn drive(label: &str, bytes: Vec<u8>) {
    let input = bytes.clone();
    let ((), panics) = run_bounded(label, &input, move || {
        if let Ok(out) = gltf_import::import(&bytes) {
            ingest_and_reopen(out.scene, out.missing);
        }
    });
    assert!(panics.is_empty(), "{label}: {panics:?}");
}

/// Structure-aware glTF: valid JSON with a `data:` buffer whose node graph,
/// accessors (sparse, strided and odd offsets included), views, primitive
/// modes, nested and non-manifold shells and numbers are hostile.
mod structured {
    use proptest::prelude::*;

    fn base64(data: &[u8]) -> String {
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for c in data.chunks(3) {
            let n = (0..3).fold(0u32, |n, i| (n << 8) | u32::from(*c.get(i).unwrap_or(&0)));
            for i in 0..4 {
                if i <= c.len() {
                    out.push(T[(n >> (18 - 6 * i)) as usize & 63] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    fn coord() -> impl Strategy<Value = f32> {
        prop_oneof![
            20 => (-2i32..=2).prop_map(|i| i as f32),
            4 => -50.0f32..50.0,
            1 => prop::sample::select(vec![
                -0.0f32, 1e-38, 1e-7, 1e7, 1e19, 1e38, -1e38, f32::MAX,
                f32::INFINITY, f32::NEG_INFINITY, f32::NAN,
            ]),
        ]
    }

    fn num() -> impl Strategy<Value = &'static str> {
        prop_oneof![
            20 => prop::sample::select(vec!["0", "1", "-1", "0.5", "2"]),
            1 => prop::sample::select(vec![
                "1e38", "-1e38", "1e-38", "1e39", "1e19", "1e7", "1e-7",
            ]),
        ]
    }

    fn nums(n: usize) -> impl Strategy<Value = String> {
        prop::collection::vec(num(), n).prop_map(|v| format!("[{}]", v.join(",")))
    }

    /// Usually the right value, now and then a hostile one.
    fn or_weird(usual: u64) -> impl Strategy<Value = u64> {
        prop_oneof![
            30 => Just(usual),
            1 => prop::sample::select(vec![
                0u64, 1, 2, 3, 4, 7, 13, 1000, 65537, 4_294_967_295, u64::from(u32::MAX) + 1,
            ]),
        ]
    }

    const CUBE_POS: [[f32; 3]; 8] = [
        [0., 0., 0.],
        [1., 0., 0.],
        [1., 1., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [1., 0., 1.],
        [1., 1., 1.],
        [0., 1., 1.],
    ];
    const CUBE_IDX: [u16; 36] = [
        0, 3, 2, 0, 2, 1, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7, 6,
        3, 0, 4, 3, 4, 7,
    ];

    fn geometry() -> impl Strategy<Value = (Vec<[f32; 3]>, Vec<u16>)> {
        let cube = (
            prop::collection::vec((0usize..36, 0u16..10), 0..4),
            prop_oneof![8 => Just(1.0f32), 1 => coord()],
        )
            .prop_map(|(edits, scale)| {
                let mut idx = CUBE_IDX.to_vec();
                for (i, v) in edits {
                    idx[i] = v;
                }
                let pos = CUBE_POS.iter().map(|p| p.map(|c| c * scale)).collect();
                (pos, idx)
            });
        let free = (
            prop::collection::vec(prop::array::uniform3(coord()), 1..12),
            prop::collection::vec(prop_oneof![10 => 0u16..12, 1 => any::<u16>()], 0..36),
        );
        // Shells inside one another, and copies that share an edge or a face.
        let nest = (
            prop::collection::vec((0u8..9, any::<bool>()), 1..5),
            prop::collection::vec(prop::array::uniform3(-1i8..=1), 0..4),
        )
            .prop_map(|(shells, shifts)| {
                let (mut pos, mut idx) = (Vec::new(), Vec::new());
                let mut add = |lo: [f32; 3], side: f32, flip: bool| {
                    let base = pos.len() as u16;
                    pos.extend(
                        CUBE_POS
                            .iter()
                            .map(|p| [0, 1, 2].map(|a| lo[a] + p[a] * side)),
                    );
                    for t in CUBE_IDX.chunks(3) {
                        let t = if flip {
                            [t[0], t[2], t[1]]
                        } else {
                            [t[0], t[1], t[2]]
                        };
                        idx.extend(t.map(|i| i + base));
                    }
                };
                for (inset, flip) in shells {
                    let d = f32::from(inset);
                    add([d, d, d], 20.0 - 2.0 * d, flip);
                }
                for s in shifts {
                    add(s.map(|v| 20.0 + 5.0 * f32::from(v)), 5.0, false);
                }
                (pos, idx)
            });
        prop_oneof![3 => cube, 3 => free, 2 => nest]
    }

    fn node(n: usize) -> impl Strategy<Value = String> {
        let kids = prop::collection::vec(0..n, 0..4);
        let xf = prop_oneof![
            4 => Just(String::new()),
            2 => (nums(3), nums(4), nums(3)).prop_map(|(t, r, s)| format!(
                ",\"translation\":{t},\"rotation\":{r},\"scale\":{s}"
            )),
            1 => nums(16).prop_map(|m| format!(",\"matrix\":{m}")),
        ];
        (kids, prop::option::weighted(0.8, 0u8..2), xf).prop_map(|(kids, mesh, xf)| {
            let kids = if kids.is_empty() {
                String::new()
            } else {
                format!(",\"children\":{kids:?}")
            };
            let mesh = mesh.map(|m| format!(",\"mesh\":{m}")).unwrap_or_default();
            format!("{{\"name\":\"n\"{kids}{mesh}{xf}}}")
        })
    }

    #[derive(Debug, Clone)]
    struct Weird {
        pos_count: u64,
        idx_count: u64,
        pos_off: u64,
        idx_off: u64,
        stride: Option<u64>,
        len: u64,
        idx_type: u32,
        mode: u32,
        material: bool,
        uv: bool,
        indexed: bool,
        /// Bytes before the positions, so offsets are not multiples of four.
        pad: usize,
        sparse_pos: Option<Sparse>,
        sparse_idx: Option<Sparse>,
    }

    /// (accessor keeps its view, count, index type, indices offset, values offset)
    type Sparse = (bool, u64, u32, u64, u64);

    fn sparse() -> impl Strategy<Value = Option<Sparse>> {
        prop::option::weighted(
            0.2,
            (
                prop::bool::weighted(0.8),
                prop_oneof![8 => 0u64..5, 1 => or_weird(3)],
                prop::sample::select(vec![5121u32, 5123, 5125, 5126]),
                prop_oneof![4 => Just(0u64), 1 => 0u64..16, 1 => or_weird(2)],
                prop_oneof![4 => Just(0u64), 1 => 0u64..16, 1 => or_weird(12)],
            ),
        )
    }

    fn weird(np: u64, ni: u64) -> impl Strategy<Value = Weird> {
        (
            (or_weird(np), or_weird(ni), or_weird(0), or_weird(0), or_weird(100)),
            prop::option::weighted(0.15, prop::sample::select(vec![4u64, 12, 16, 20, 24, 252, 8, 13])),
            prop_oneof![10 => Just(5123u32), 1 => Just(5121u32), 1 => Just(5125u32), 1 => Just(5126u32)],
            prop_oneof![6 => Just(4u32), 2 => 5u32..7, 1 => 0u32..7],
            any::<[bool; 3]>(),
            (prop_oneof![5 => Just(0usize), 1 => 1usize..8], sparse(), sparse()),
        )
            .prop_map(
                |(
                    (pos_count, idx_count, pos_off, idx_off, len),
                    stride,
                    idx_type,
                    mode,
                    b,
                    (pad, sparse_pos, sparse_idx),
                )| Weird {
                    pad,
                    sparse_pos,
                    sparse_idx,
                    pos_count,
                    idx_count,
                    pos_off,
                    idx_off,
                    stride,
                    len,
                    idx_type,
                    mode,
                    material: b[0],
                    uv: b[1],
                    indexed: b[2],
                },
            )
    }

    pub fn document() -> impl Strategy<Value = String> {
        (geometry(), prop_oneof![4 => 1usize..6, 1 => 6usize..40])
            .prop_flat_map(|((pos, idx), n)| {
                let w = weird(pos.len() as u64, idx.len() as u64);
                (
                    Just((pos, idx)),
                    w,
                    prop::collection::vec(node(n), n),
                    prop::collection::vec(0..n, 1..4),
                    nums(4),
                    prop::sample::select(vec![
                        "data:image/png;base64,iVBORw0KGgo=",
                        "data:image/png;base64,!!!",
                        "data:,",
                        "data:image/jpeg;base64,",
                        "missing.png",
                        "data:é;base64,AAA",
                    ]),
                )
            })
            .prop_map(|((pos, idx), w, nodes, roots, color, uri)| {
                let mut buf: Vec<u8> = vec![0; w.pad];
                match w.stride {
                    // An honest interleaved layout: the rest of each element
                    // is padding.
                    Some(s) if s >= 12 => {
                        for p in &pos {
                            let start = buf.len();
                            buf.extend(p.iter().flat_map(|c| c.to_le_bytes()));
                            buf.resize(start + s as usize, 0xab);
                        }
                    }
                    _ => buf.extend(pos.iter().flatten().flat_map(|c| c.to_le_bytes())),
                }
                let pos_len = buf.len() - w.pad;
                buf.extend(idx.iter().flat_map(|i| i.to_le_bytes()));
                let idx_len = buf.len() - pos_len - w.pad;
                let idx_start = w.pad + pos_len;
                // Sparse indices (0, 1, 2, ...) and the values for them.
                let sparse_at = buf.len();
                buf.extend((0..64u16).flat_map(|i| (i % 8).to_le_bytes()));
                buf.extend(pos.iter().flatten().flat_map(|c| c.to_le_bytes()));
                let sparse_json = |s: &Option<Sparse>| match s {
                    Some((_, count, ty, io, vo)) => format!(
                        ",\"sparse\":{{\"count\":{count},\"indices\":{{\"bufferView\":2,\
                         \"byteOffset\":{io},\"componentType\":{ty}}},\
                         \"values\":{{\"bufferView\":3,\"byteOffset\":{vo}}}}}"
                    ),
                    None => String::new(),
                };
                let view = |s: &Option<Sparse>, v: u32| match s {
                    Some((false, ..)) => String::new(),
                    _ => format!("\"bufferView\":{v},"),
                };
                let stride = w
                    .stride
                    .map(|s| format!(",\"byteStride\":{s}"))
                    .unwrap_or_default();
                // `len` is 100 when the buffer views are honest.
                let scaled = |l: usize| if w.len == 100 { l as u64 } else { w.len };
                let mut attrs = "\"POSITION\":0".to_string();
                if w.uv {
                    attrs += ",\"TEXCOORD_0\":2";
                }
                let mut prim = format!("{{\"attributes\":{{{attrs}}},\"mode\":{}", w.mode);
                if w.indexed {
                    prim += ",\"indices\":1";
                }
                if w.material {
                    prim += ",\"material\":0";
                }
                prim += "}";
                format!(
                    "{{\"asset\":{{\"version\":\"2.0\"}},\
                     \"buffers\":[{{\"byteLength\":{total},\"uri\":\"data:application/octet-stream;base64,{data}\"}}],\
                     \"bufferViews\":[{{\"buffer\":0,\"byteOffset\":{pad},\"byteLength\":{pl}{stride}}},\
                     {{\"buffer\":0,\"byteOffset\":{idx_start},\"byteLength\":{il}}},\
                     {{\"buffer\":0,\"byteOffset\":{sparse_at},\"byteLength\":128}},\
                     {{\"buffer\":0,\"byteOffset\":{values_at},\"byteLength\":{vl}}}],\
                     \"accessors\":[\
                     {{{pv}\"byteOffset\":{po},\"componentType\":5126,\"count\":{pc},\"type\":\"VEC3\",\"min\":[0,0,0],\"max\":[1,1,1]{ps}}},\
                     {{{iv}\"byteOffset\":{io},\"componentType\":{it},\"count\":{ic},\"type\":\"SCALAR\"{is}}},\
                     {{\"bufferView\":0,\"componentType\":5126,\"count\":{pc},\"type\":\"VEC2\"}}],\
                     \"images\":[{{\"uri\":\"{uri}\"}}],\"textures\":[{{\"source\":0}}],\
                     \"materials\":[{{\"pbrMetallicRoughness\":{{\"baseColorFactor\":{color},\"baseColorTexture\":{{\"index\":0}}}}}}],\
                     \"meshes\":[{{\"primitives\":[{prim}]}},{{\"primitives\":[{prim},{prim}]}}],\
                     \"nodes\":[{nodes}],\"scenes\":[{{\"nodes\":{roots:?}}}],\"scene\":0}}",
                    total = buf.len(),
                    data = base64(&buf),
                    pad = w.pad,
                    values_at = sparse_at + 128,
                    vl = buf.len() - sparse_at - 128,
                    pv = view(&w.sparse_pos, 0),
                    iv = view(&w.sparse_idx, 1),
                    ps = sparse_json(&w.sparse_pos),
                    is = sparse_json(&w.sparse_idx),
                    pl = scaled(pos_len),
                    il = scaled(idx_len),
                    po = w.pos_off,
                    pc = w.pos_count,
                    io = w.idx_off,
                    it = w.idx_type,
                    ic = w.idx_count,
                    nodes = nodes.join(","),
                )
            })
    }

    /// The generator is only worth running if the parser accepts its output.
    #[test]
    fn most_generated_documents_parse() {
        use proptest::strategy::ValueTree;
        let mut runner = proptest::test_runner::TestRunner::deterministic();
        let (mut ok, mut roots, mut last) = (0, 0, String::new());
        for _ in 0..300 {
            let json = document().new_tree(&mut runner).unwrap().current();
            match gltf_import::import(json.as_bytes()) {
                Ok(out) => {
                    ok += 1;
                    roots += usize::from(!out.scene.roots.is_empty());
                }
                Err(e) => last = e.to_string(),
            }
        }
        println!("parsed {ok}/300, with geometry {roots}; last error: {last}");
        assert!(
            ok > 100 && roots > 30,
            "parsed {ok}, with geometry {roots}: {last}"
        );
    }
}
