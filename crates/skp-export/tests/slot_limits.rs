// Test-only: suppress the workspace clippy.toml ban for this integration-test
// crate (no transcendentals are used to build a kept document).
#![allow(clippy::disallowed_methods)]

//! A `.skp` refers to materials and layers by 16-bit slots. A save writes
//! only what the file uses and merges identical materials, so a palette or
//! tag list past the readable ceiling (65,521 slots) still saves. For a true remainder (more than
//! 65,521 distinct used) it writes the first 65,521, leaves the rest
//! unpainted (materials) or on Layer0 (tags), and says so in a save note
//! naming the count. It never refuses, and never gives a face or entity the
//! wrong material or layer by wrapping a slot.
//!
//! The 65,536-used specs are `#[ignore]` (minutes each). Run them with
//! `cargo test -p skp-export --test slot_limits -- --ignored`.

use kernel::{
    Document, ImportNode, ImportScene, ImportTag, Material, MeshRecipe, NO_MATERIAL, NodeId,
    Point3, Rgba8,
};
use skp_export::{Target, WriteEnv, export};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 11,
    }
}

fn open(bytes: &[u8]) -> Document {
    let out = skp_import::import(bytes).unwrap();
    let mut doc = Document::new();
    doc.ingest(out.scene, out.textures_missing).unwrap();
    doc
}

fn unit_box(mat: u32) -> MeshRecipe {
    let p = Point3::new;
    MeshRecipe {
        name: "A".to_string(),
        positions: vec![
            p(0., 0., 0.),
            p(1., 0., 0.),
            p(1., 1., 0.),
            p(0., 1., 0.),
            p(0., 0., 1.),
            p(1., 0., 1.),
            p(1., 1., 1.),
            p(0., 1., 1.),
        ],
        faces: vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ],
        face_materials: vec![mat; 6],
        face_uv_frames: vec![None; 6],
        face_holes: vec![Vec::new(); 6],
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

fn scene(materials: Vec<Material>, tags: Vec<ImportTag>, mesh: MeshRecipe) -> ImportScene {
    ImportScene {
        materials,
        defs: Vec::new(),
        roots: vec![ImportNode::Mesh(mesh)],
        guides: Vec::new(),
        tags,
        camera: None,
        scenes: Vec::new(),
        section: None,
        view_style: None,
        extra: Default::default(),
        geo: None,
    }
}

const TARGETS: [Target; 2] = [
    Target::Release(skpwright::Release::R2017),
    Target::ByContent,
];

fn color(i: u32) -> Rgba8 {
    Rgba8::rgba((i >> 16) as u8, (i >> 8) as u8, i as u8, 255)
}

fn face_color(back: &Document) -> Vec<Option<Rgba8>> {
    let id = back.live_object_ids()[0];
    let o = back.object(id).unwrap();
    o.faces()
        .iter()
        .map(|(_, f)| {
            f.material
                .or(o.default_material())
                .and_then(|m| back.material(m))
                .map(|m| m.color)
        })
        .collect()
}

/// 70,000 distinct materials, six used (one per face): the save writes the
/// six and the file reopens with each face its color.
#[test]
fn a_palette_past_the_slot_limit_saves_when_few_are_used() {
    let mats: Vec<Material> = (0..70_000u32)
        .map(|i| Material::solid(format!("m{i}"), color(i + 1)))
        .collect();
    let mut mesh = unit_box(NO_MATERIAL);
    mesh.face_materials = vec![69_999, 5, 40_000, 65_535, 65_536, 12];
    let mut d = Document::new();
    d.ingest(scene(mats, Vec::new(), mesh), Vec::new()).unwrap();
    for target in TARGETS {
        let out = export(&d, target, env())
            .unwrap_or_else(|e| panic!("{target:?}: a palette of 70,000 must save: {e}"));
        assert!(
            out.simplified.iter().all(|n| !n.contains("65,535")),
            "{target:?}: nothing is left out, so no slot note: {:?}",
            out.simplified
        );
        let back = open(&out.bytes);
        let mut got: Vec<u32> = face_color(&back)
            .into_iter()
            .map(|c| {
                let c = c.expect("every face keeps a material");
                (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b)
            })
            .collect();
        got.sort();
        let mut want: Vec<u32> = [69_999u32, 5, 40_000, 65_535, 65_536, 12]
            .iter()
            .map(|i| i + 1)
            .collect();
        want.sort();
        assert_eq!(got, want, "{target:?}: the used materials survive");
        assert!(
            back.material_ids().len() <= 7,
            "{target:?}: only used materials are written, got {}",
            back.material_ids().len()
        );
    }
}

/// 70,000 materials with the same color and no texture (different names):
/// they merge, the save works, and the painted face keeps the color.
#[test]
fn identical_materials_merge_so_a_big_palette_saves() {
    let same = Rgba8::rgba(10, 120, 30, 255);
    let mats: Vec<Material> = (0..70_000)
        .map(|i| Material::solid(format!("m{i}"), same))
        .collect();
    let mut d = Document::new();
    d.ingest(scene(mats, Vec::new(), unit_box(69_999)), Vec::new())
        .unwrap();
    for target in TARGETS {
        let out = export(&d, target, env())
            .unwrap_or_else(|e| panic!("{target:?}: 70,000 duplicates must save: {e}"));
        let back = open(&out.bytes);
        assert!(face_color(&back).iter().all(|c| *c == Some(same)));
        assert!(
            back.material_ids().len() <= 2,
            "{target:?}: duplicates merge, got {}",
            back.material_ids().len()
        );
    }
}

/// 70,000 tags, one carried by the box (the last, hidden): the save writes
/// the tag the object carries and the object reopens on it.
#[test]
fn a_tag_list_past_the_slot_limit_saves_when_few_are_used() {
    let mut mesh = unit_box(NO_MATERIAL);
    mesh.tags = vec![vec!["t069999".to_string()]];
    let tags = (0..70_000)
        .map(|i| ImportTag {
            path: vec![format!("t{i:06}")],
            hidden: i == 69_999,
        })
        .collect();
    let mut d = Document::new();
    d.ingest(scene(Vec::new(), tags, mesh), Vec::new()).unwrap();
    for target in TARGETS {
        let out = export(&d, target, env())
            .unwrap_or_else(|e| panic!("{target:?}: 70,000 tags must save: {e}"));
        let back = open(&out.bytes);
        let id = back.live_object_ids()[0];
        assert_eq!(
            back.node_tags(NodeId::Object(id)),
            vec![vec!["t069999".to_string()]],
            "{target:?}: the object keeps its tag"
        );
    }
}

/// A strip of `n` quads, quad `i` painted with material `i`.
fn strip(n: usize) -> MeshRecipe {
    let p = Point3::new;
    let mut positions = Vec::new();
    let mut faces = Vec::new();
    for i in 0..=n {
        positions.push(p(i as f64, 0., 0.));
        positions.push(p(i as f64, 1., 0.));
    }
    for i in 0..n {
        let k = 2 * i;
        faces.push(vec![k, k + 2, k + 3, k + 1]);
    }
    MeshRecipe {
        name: "S".to_string(),
        positions,
        face_materials: (0..n as u32).collect(),
        face_uv_frames: vec![None; n],
        face_holes: vec![Vec::new(); n],
        faces,
        base_material: NO_MATERIAL,
        tags: Vec::new(),
        extra: Default::default(),
    }
}

/// True remainder, materials: 65,536 distinct materials all used (by a strip
/// of 65,536 faces). Slow (minutes); run with `-- --ignored`. The save
/// works, the first 65,535 are kept, the last face is unpainted, and a note
/// names the count.
#[test]
#[ignore = "slow: 65,536 used materials; run with `cargo test -p skp-export --test slot_limits -- --ignored`"]
fn used_materials_past_the_slot_limit_are_left_unpainted_with_a_note() {
    // The readable ceiling (see `skp_export::SLOT_LIMIT`): 65,521 slots.
    let fit = skp_export::SLOT_LIMIT;
    let mats: Vec<Material> = (0..65_536u32)
        .map(|i| Material::solid(format!("m{i}"), color(i + 1)))
        .collect();
    let mut d = Document::new();
    d.ingest(scene(mats, Vec::new(), strip(65_536)), Vec::new())
        .unwrap();
    let out = export(&d, Target::Release(skpwright::Release::R2017), env())
        .unwrap_or_else(|e| panic!("must save, not refuse: {e}"));
    assert!(
        out.simplified.iter().any(|n| n.contains("material")
            && n.contains(&digits(fit))
            && n.contains(&digits(65_536 - fit))),
        "a save note names the remainder: {:?}",
        out.simplified
    );
    let back = open(&out.bytes);
    let colors = face_color(&back);
    assert_eq!(colors.len(), 65_536);
    assert_eq!(colors.iter().filter(|c| c.is_none()).count(), 65_536 - fit);
    assert_eq!(colors.iter().filter(|c| c.is_some()).count(), fit);
}

/// True remainder, tags: 65,536 objects each on its own tag. Slow; run with
/// `-- --ignored`. The save works; the object on the 65,536th tag reopens on
/// Layer0 (no tag); a note names the count.
#[test]
#[ignore = "slow: 65,536 used tags; run with `cargo test -p skp-export --test slot_limits -- --ignored`"]
fn used_tags_past_the_slot_limit_fall_back_to_layer0_with_a_note() {
    // Layer0 takes one of the readable 65,521 slots.
    let fit = skp_export::SLOT_LIMIT - 1;
    let tags: Vec<ImportTag> = (0..65_536)
        .map(|i| ImportTag {
            path: vec![format!("t{i:06}")],
            hidden: false,
        })
        .collect();
    let roots = (0..65_536)
        .map(|i| {
            let mut m = unit_box(NO_MATERIAL);
            m.name = format!("o{i}");
            m.tags = vec![vec![format!("t{i:06}")]];
            ImportNode::Mesh(m)
        })
        .collect();
    let mut sc = scene(Vec::new(), tags, unit_box(NO_MATERIAL));
    sc.roots = roots;
    let mut d = Document::new();
    d.ingest(sc, Vec::new()).unwrap();
    let out = export(&d, Target::Release(skpwright::Release::R2017), env())
        .unwrap_or_else(|e| panic!("must save, not refuse: {e}"));
    assert!(
        out.simplified.iter().any(|n| n.contains("tag")
            && n.contains(&digits(fit))
            && n.contains(&digits(65_536 - fit))),
        "a save note names the remainder: {:?}",
        out.simplified
    );
    let back = open(&out.bytes);
    let untagged = back
        .live_object_ids()
        .into_iter()
        .filter(|id| back.node_tags(NodeId::Object(*id)).is_empty())
        .count();
    assert_eq!(
        untagged,
        65_536 - fit,
        "only the objects past the limit are on Layer0"
    );
}

/// `n` grouped by commas, as the save note writes it.
fn digits(n: usize) -> String {
    let d = n.to_string();
    let mut out = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
