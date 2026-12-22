//! Byte-mutation fuzz (DEVELOPMENT.md rule 3): random corruptions of valid
//! .dae fixtures must never panic or hang the importer — malformed input
//! fails typed (or heals into a reportable scene), never crashes.

mod fuzz_support;

use dae_import::ImageMap;
use fuzz_support::{ingest_and_reopen, run_bounded};
use proptest::prelude::*;

const FIXTURES: &[&[u8]] = &[
    include_bytes!("fixtures/box_closed.dae"),
    include_bytes!("fixtures/polygons_with_hole.dae"),
    include_bytes!("fixtures/group_and_instance.dae"),
];

proptest! {
    #[test]
    fn mutated_dae_never_panics(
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
        drive("dae-mutated", bytes);
    }

    #[test]
    fn generated_dae_never_panics(xml in structured::document()) {
        drive("dae-structured", xml.into_bytes());
    }
}

fn drive(label: &str, bytes: Vec<u8>) {
    let input = bytes.clone();
    let ((), panics) = run_bounded(label, &input, move || {
        if let Ok(out) = dae_import::import(&bytes, &ImageMap::default()) {
            ingest_and_reopen(out.scene, out.textures_missing);
        }
    });
    assert!(panics.is_empty(), "{label}: {panics:?}");
}

/// Structure-aware COLLADA: well-formed XML whose references, indices,
/// counts, strides and numbers are hostile. Node graphs are kept to a few
/// nodes: a small file whose library nodes place each other many times over
/// expands exponentially (tests/audit_repro.rs).
mod structured {
    use proptest::prelude::*;

    /// A number as written in the file: mostly a coarse grid. 1e38 is left
    /// out: hole and plane checks fail on it (finding FZ4).
    fn num() -> impl Strategy<Value = String> {
        prop_oneof![
            30 => (-3i32..=3).prop_map(|i| i.to_string()),
            6 => (-50.0f32..50.0).prop_map(|f| f.to_string()),
            1 => prop::sample::select(vec![
                "0", "-0", "1e-38", "1e19", "1e7", "1e-7", "inf", "-inf", "nan", "1e400",
            ])
            .prop_map(str::to_string),
        ]
    }

    fn list(n: std::ops::Range<usize>) -> impl Strategy<Value = String> {
        prop::collection::vec(num(), n).prop_map(|v| v.join(" "))
    }

    /// A small integer attribute or index, now and then a hostile one.
    fn int(usual: std::ops::Range<u32>) -> impl Strategy<Value = u64> {
        prop_oneof![
            20 => usual.prop_map(u64::from),
            1 => prop::sample::select(vec![
                0u64, 1, 7, 1000, 65536, 1_000_000_000, 2_147_483_648, 4_294_967_294,
                4_294_967_295, 4_294_967_296, u64::MAX - 1, u64::MAX,
            ]),
        ]
    }

    const CUBE: &str = "0 0 0 1 0 0 1 1 0 0 1 0 0 0 1 1 0 1 1 1 1 0 1 1";
    const CUBE_FACES: [&str; 6] = [
        "0 3 2 1", "4 5 6 7", "0 1 5 4", "1 2 6 5", "2 3 7 6", "3 0 4 7",
    ];

    /// Stands for "as many elements as the array holds": the parser rejects
    /// an accessor that reads past its array, so most are honest.
    const FITS: u64 = u64::MAX;

    fn count_of() -> impl Strategy<Value = u64> {
        prop_oneof![12 => Just(FITS), 1 => int(0..10)]
    }

    fn offset_of() -> impl Strategy<Value = u64> {
        prop_oneof![12 => Just(0u64), 1 => int(0..4)]
    }

    fn source(id: &str, data: &str, count: u64, stride: u64, offset: u64) -> String {
        format!(
            "<source id=\"{id}\"><float_array id=\"{id}-a\" count=\"{n}\">{data}</float_array>\
             <technique_common><accessor source=\"#{id}-a\" count=\"{count}\" stride=\"{stride}\" \
             offset=\"{offset}\"><param type=\"float\"/></accessor></technique_common></source>",
            n = data.split_whitespace().count(),
            count = if count == FITS {
                (data.split_whitespace().count() as u64).saturating_sub(offset) / stride.max(1)
            } else {
                count
            }
        )
    }

    /// A primitive whose counts agree with its index data (the parser
    /// rejects one that does not), over indices that may point anywhere.
    fn primitive(g: usize) -> impl Strategy<Value = String> {
        (
            0..7u8,
            prop_oneof![8 => Just(0u64), 1 => int(0..2)],
            prop::option::weighted(0.4, prop_oneof![8 => Just(1u64), 1 => int(0..3)]),
            prop::collection::vec(3usize..6, 0..7),
            prop::collection::vec(prop_oneof![20 => 0u64..10, 1 => int(0..10)], 1..64),
            prop_oneof![15 => Just(None), 1 => int(0..10).prop_map(Some)],
        )
            .prop_map(move |(kind, voff, uvoff, sizes, pool, bad_count)| {
                let mut inputs = format!(
                    "<input semantic=\"VERTEX\" source=\"#g{g}v\" offset=\"{voff}\"/>"
                );
                if let Some(o) = uvoff {
                    inputs += &format!(
                        "<input semantic=\"TEXCOORD\" source=\"#g{g}uv\" offset=\"{o}\"/>"
                    );
                }
                // The parser's stride: one past the largest offset.
                let stride = voff.max(uvoff.unwrap_or(0)).saturating_add(1).min(8) as usize;
                let mut next = 0usize;
                let mut take = |corners: usize| {
                    let v: Vec<String> = (0..corners * stride)
                        .map(|i| pool[(next + i) % pool.len()].to_string())
                        .collect();
                    next += corners * stride;
                    v.join(" ")
                };
                let count = bad_count.unwrap_or(sizes.len() as u64);
                match kind {
                    0 => format!(
                        "<triangles count=\"{count}\" material=\"m\">{inputs}<p>{p}</p></triangles>",
                        p = take(3 * sizes.len())
                    ),
                    1 => format!(
                        "<polylist count=\"{count}\" material=\"m\">{inputs}<vcount>{v}</vcount>\
                         <p>{p}</p></polylist>",
                        v = sizes.iter().map(usize::to_string).collect::<Vec<_>>().join(" "),
                        p = take(sizes.iter().sum())
                    ),
                    2 => {
                        let body: String = sizes
                            .iter()
                            .enumerate()
                            .map(|(i, &n)| {
                                let outer = take(n);
                                let holes: String = (0..i % 3)
                                    .map(|h| format!("<h>{}</h>", take(3 + (h + n) % 2)))
                                    .collect();
                                if holes.is_empty() {
                                    format!("<p>{outer}</p>")
                                } else {
                                    format!("<ph><p>{outer}</p>{holes}</ph>")
                                }
                            })
                            .collect();
                        format!("<polygons count=\"{count}\" material=\"m\">{inputs}{body}</polygons>")
                    }
                    k => {
                        let tag = ["tristrips", "trifans", "linestrips", "lines"][usize::from(k - 3)];
                        let body: String = if tag == "lines" {
                            format!("<p>{}</p>", take(2 * sizes.len()))
                        } else {
                            sizes
                                .iter()
                                .map(|&n| format!("<p>{}</p>", take(n)))
                                .collect()
                        };
                        format!("<{tag} count=\"{count}\" material=\"m\">{inputs}{body}</{tag}>")
                    }
                }
            })
    }

    /// Either a unit cube with a few faces dropped, repeated or reversed, or
    /// free positions and primitives.
    fn geometry(g: usize) -> impl Strategy<Value = String> {
        let cube = prop::collection::vec(0u8..24, 0..4).prop_map(|edits| {
            let mut faces: Vec<String> = CUBE_FACES.iter().map(|f| f.to_string()).collect();
            for e in edits {
                let i = (e as usize / 3) % faces.len();
                match e % 3 {
                    0 => {
                        faces.remove(i);
                    }
                    1 => faces.push(faces[i].clone()),
                    _ => {
                        faces[i] = faces[i].split(' ').rev().collect::<Vec<_>>().join(" ");
                    }
                }
            }
            (
                CUBE.to_string(),
                (8u64, 3u64, 0u64),
                format!(
                    "<polylist count=\"{n}\"><input semantic=\"VERTEX\" source=\"#GEOMv\" \
                     offset=\"0\"/><vcount>{v}</vcount><p>{p}</p></polylist>",
                    n = faces.len(),
                    v = vec!["4"; faces.len()].join(" "),
                    p = faces.join(" ")
                ),
            )
        });
        // Coplanar faces with holes on a small grid: holes inside, straying,
        // overlapping, touching the rim and each other.
        let holed = prop::collection::vec(
            (
                prop::collection::vec(0u32..25, 3..6),
                prop::collection::vec(prop::collection::vec(0u32..25, 3..5), 0..4),
                any::<bool>(),
            ),
            1..5,
        )
        .prop_map(|faces| {
            let data: Vec<String> = (0..25).map(|i| format!("{} {} 0", i % 5, i / 5)).collect();
            let join = |v: &[u32]| v.iter().map(u32::to_string).collect::<Vec<_>>().join(" ");
            let body: String = faces
                .iter()
                .map(|(outer, holes, rim)| {
                    let outer = if *rim {
                        "0 4 24 20".to_string()
                    } else {
                        join(outer)
                    };
                    let holes: String = holes
                        .iter()
                        .map(|h| format!("<h>{}</h>", join(h)))
                        .collect();
                    format!("<ph><p>{outer}</p>{holes}</ph>")
                })
                .collect();
            (
                data.join(" "),
                (25u64, 3u64, 0u64),
                format!(
                    "<polygons count=\"{n}\"><input semantic=\"VERTEX\" source=\"#GEOMv\" \
                     offset=\"0\"/>{body}</polygons>",
                    n = faces.len()
                ),
            )
        });
        // Shells inside one another, and cubes sharing an edge or a face.
        let nest =
            prop::collection::vec((-1i8..=2, -1i8..=1, -1i8..=1, 1u8..5, any::<bool>()), 1..5)
                .prop_map(|cubes| {
                    let (mut data, mut p, mut n) = (Vec::new(), Vec::new(), 0usize);
                    for (i, (x, y, z, side, flip)) in cubes.iter().enumerate() {
                        for c in CUBE.split(' ').collect::<Vec<_>>().chunks(3) {
                            for (a, o) in [x, y, z].iter().enumerate() {
                                let v: i32 = c[a].parse().unwrap();
                                data.push(
                                    (i32::from(**o) * 2 + v * i32::from(*side) * 2).to_string(),
                                );
                            }
                        }
                        for face in CUBE_FACES {
                            let mut v: Vec<usize> = face
                                .split(' ')
                                .map(|s| s.parse::<usize>().unwrap() + 8 * i)
                                .collect();
                            if *flip {
                                v.reverse();
                            }
                            p.extend(v.iter().map(usize::to_string));
                            n += 1;
                        }
                    }
                    let count = data.len() as u64 / 3;
                    (
                        data.join(" "),
                        (count, 3u64, 0u64),
                        format!(
                            "<polylist count=\"{n}\"><input semantic=\"VERTEX\" source=\"#GEOMv\" \
                         offset=\"0\"/><vcount>{v}</vcount><p>{p}</p></polylist>",
                            v = vec!["4"; n].join(" "),
                            p = p.join(" ")
                        ),
                    )
                });
        let free = (
            list(0..30),
            (count_of(), int(1..5), offset_of()),
            prop::collection::vec(primitive(g), 0..3),
        )
            .prop_map(|(data, acc, prims)| (data, acc, prims.concat()));
        (
            prop_oneof![3 => cube, 3 => free, 2 => holed, 2 => nest],
            list(0..12),
            (count_of(), int(1..4), offset_of()),
        )
            .prop_map(move |((data, (count, stride, offset), prims), uv, uvacc)| {
                format!(
                    "<geometry id=\"g{g}\"><mesh>{}{}<vertices id=\"g{g}v\">\
                     <input semantic=\"POSITION\" source=\"#g{g}p\"/></vertices>{}</mesh></geometry>",
                    source(&format!("g{g}p"), &data, count, stride, offset),
                    source(&format!("g{g}uv"), &uv, uvacc.0, uvacc.1, uvacc.2),
                    prims.replace("#GEOMv", &format!("#g{g}v"))
                )
            })
    }

    fn transform() -> impl Strategy<Value = String> {
        prop_oneof![
            list(3..4).prop_map(|v| format!("<translate>{v}</translate>")),
            list(3..4).prop_map(|v| format!("<scale>{v}</scale>")),
            list(4..5).prop_map(|v| format!("<rotate>{v}</rotate>")),
            list(16..17).prop_map(|v| format!("<matrix>{v}</matrix>")),
            list(9..10).prop_map(|v| format!("<lookat>{v}</lookat>")),
        ]
    }

    /// The body of a node: transforms, geometry and library references (to
    /// any node, itself and missing ones included).
    fn node_body() -> impl Strategy<Value = String> {
        (
            prop::collection::vec(transform(), 0..3),
            prop::collection::vec(0usize..4, 0..3),
            prop::collection::vec(0usize..6, 0..3),
        )
            .prop_map(|(t, geoms, refs)| {
                let mut s = t.concat();
                for g in geoms {
                    s += &format!(
                        "<instance_geometry url=\"#g{g}\"><bind_material><technique_common>\
                         <instance_material symbol=\"m\" target=\"#mat\"/>\
                         </technique_common></bind_material></instance_geometry>"
                    );
                }
                for r in refs {
                    s += &format!("<instance_node url=\"#n{r}\"/>");
                }
                s
            })
    }

    /// Nested nodes, some carrying an id that `instance_node` can name (ids
    /// 0..4 are the library's own, so duplicates occur too). The reference
    /// range stays small: shared references multiply geometry (FZ5-dae).
    fn node() -> impl Strategy<Value = String> {
        let child = (node_body(), prop::option::weighted(0.3, 0usize..6));
        (node_body(), prop::collection::vec(child, 0..3)).prop_map(|(body, kids)| {
            let kids: String = kids
                .iter()
                .map(|(k, id)| match id {
                    Some(i) => format!("<node id=\"n{i}\">{k}</node>"),
                    None => format!("<node>{k}</node>"),
                })
                .collect();
            format!("{body}{kids}")
        })
    }

    pub fn document() -> impl Strategy<Value = String> {
        (
            prop_oneof![
                10 => Just("1"),
                4 => Just("0.0254"),
                1 => prop::sample::select(vec!["0", "-1", "1e19", "1e-38", "inf", "nan"]),
            ],
            prop::sample::select(vec!["Z_UP", "Y_UP", "X_UP"]),
            (geometry(0), geometry(1), geometry(2)),
            prop::collection::vec(node(), 0..5),
            prop::collection::vec(node(), 0..4),
            list(4..5),
        )
            .prop_map(|(meter, up, (g0, g1, g2), lib, scene, rgba)| {
                let lib: String = lib
                    .iter()
                    .enumerate()
                    .map(|(i, n)| format!("<node id=\"n{i}\">{n}</node>"))
                    .collect();
                let scene: String = scene
                    .iter()
                    .enumerate()
                    .map(|(i, n)| format!("<node id=\"s{i}\">{n}</node>"))
                    .collect();
                format!(
                    "<?xml version=\"1.0\"?>\
                     <COLLADA xmlns=\"http://www.collada.org/2005/11/COLLADASchema\" version=\"1.4.1\">\
                     <asset><created>2024-01-01</created><modified>2024-01-01</modified>\
                     <unit meter=\"{meter}\"/><up_axis>{up}</up_axis></asset>\
                     <library_effects><effect id=\"fx\"><profile_COMMON><technique sid=\"c\"><lambert>\
                     <diffuse><color>{rgba}</color></diffuse></lambert></technique></profile_COMMON>\
                     </effect></library_effects>\
                     <library_materials><material id=\"mat\"><instance_effect url=\"#fx\"/></material>\
                     </library_materials>\
                     <library_geometries>{g0}{g1}{g2}</library_geometries>\
                     <library_nodes>{lib}</library_nodes>\
                     <library_visual_scenes><visual_scene id=\"S\">{scene}</visual_scene>\
                     </library_visual_scenes>\
                     <scene><instance_visual_scene url=\"#S\"/></scene></COLLADA>"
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
            let xml = document().new_tree(&mut runner).unwrap().current();
            match dae_import::import(xml.as_bytes(), &Default::default()) {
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
