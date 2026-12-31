//! A fully metallic material (Hew's Mirror and Polished metal presets)
//! through a `.skp`. The format's metallic factor is 1 on every plain
//! material too, so the factor alone does not say "metal": SketchUp says it
//! by turning the material's metalness on, and so does Hew.

use kernel::{Document, Material, Pbr, Rgba8};
use skp_export::{SkpSource, Target, WriteEnv, save};
use skpwright::{Model, PbrMaterial, Release};

fn env() -> WriteEnv {
    WriteEnv {
        unix_time: 1_800_000_000,
        seed: 5,
    }
}

fn doc_with(metallic: f32, roughness: f32) -> Document {
    let mut doc = Document::new();
    let mut m = Material::solid("Metal", Rgba8::rgb(220, 120, 40));
    m.pbr = Some(Pbr {
        metallic,
        roughness,
        ..Pbr::PLAIN
    });
    doc.add_material(m);
    doc
}

fn open(bytes: &[u8]) -> (Document, SkpSource) {
    let out = skp_import::import(bytes).unwrap();
    let provenance = out.provenance.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    doc.forget_history().unwrap();
    let src = SkpSource::after_open(bytes.to_vec(), &doc, &provenance, &report);
    (doc, src)
}

fn factors(doc: &Document) -> (f32, f32) {
    let id = doc
        .material_ids()
        .into_iter()
        .find(|&id| doc.material(id).unwrap().name == "Metal")
        .unwrap();
    let p = doc.material(id).unwrap().pbr.clone().unwrap_or(Pbr::PLAIN);
    (p.metallic, p.roughness)
}

fn records(bytes: &[u8]) -> Vec<PbrMaterial> {
    let m = Model::parse(bytes).unwrap();
    m.features
        .material_pbr
        .into_iter()
        .map(|(_, p)| p)
        .collect()
}

/// The presets, and the format's own default pair.
const LOOKS: [(f32, f32); 3] = [(1.0, 0.0), (1.0, 0.25), (1.0, 1.0)];

#[test]
fn a_full_metal_survives_or_is_named_in_every_release() {
    let mut targets = vec![Target::ByContent];
    targets.extend(Release::ALL.into_iter().map(Target::Release));
    targets.extend(Release::ARCHIVE.into_iter().map(Target::Release));
    for (metallic, roughness) in LOOKS {
        let doc = doc_with(metallic, roughness);
        for t in targets.iter().copied() {
            let out = save(&doc, t, env(), None).unwrap().export;
            let notes: Vec<&String> = out
                .writer_notes
                .iter()
                .filter(|n| n.contains("physically based materials"))
                .collect();
            // SketchUp 2025 is the first whose files hold the properties.
            let holds = match t {
                Target::Release(r) => r >= Release::R2025,
                _ => true,
            };
            if holds {
                assert_eq!(factors(&open(&out.bytes).0), (metallic, roughness), "{t:?}");
                assert!(notes.is_empty(), "{t:?}: {notes:?}");
            } else {
                let Target::Release(r) = t else {
                    unreachable!()
                };
                let n = skp_import::public_number(r);
                // Files up to SketchUp 2020 and from 2021 on are written by
                // two writers, each with its own words for it.
                let want = if Release::ALL.contains(&r) {
                    format!(
                        "physically based materials are not stored by SketchUp {n}; \
                         1 written without them"
                    )
                } else {
                    format!("SketchUp {n} does not hold physically based materials; 1 left out")
                };
                assert_eq!(notes, [&want], "{t:?}: {:?}", out.writer_notes);
            }
        }
    }
}

#[test]
fn a_full_metal_is_written_as_sketchup_writes_one() {
    // `m-en-metalness.skp`: SketchUp's own file of a material with its
    // metalness turned on and nothing else changed.
    let sketchups = std::fs::read(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("../skp-import/tests/fixtures/2027/m-en-metalness.skp"),
    )
    .unwrap();
    let theirs = records(&sketchups)
        .into_iter()
        .find(|r| r.enable_metalness)
        .unwrap();
    let ours = records(
        &save(&doc_with(1.0, 1.0), Target::ByContent, env(), None)
            .unwrap()
            .export
            .bytes,
    );
    assert_eq!(
        ours,
        [PbrMaterial {
            // How the material came to be, not how it looks.
            promo_state: 0,
            trans_unused: None,
            ..theirs
        }]
    );
}

#[test]
fn making_a_files_material_a_full_metal_survives_the_save_back() {
    // `m-rough.skp`: a plain material with only its roughness set, so its
    // metallic factor is already 1 and says nothing.
    let bytes = std::fs::read(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("../skp-import/tests/fixtures/2027/m-rough.skp"),
    )
    .unwrap();
    let (mut doc, src) = open(&bytes);
    let id = doc
        .material_ids()
        .into_iter()
        .find(|&id| doc.material(id).unwrap().pbr.is_some())
        .unwrap();
    doc.set_material_pbr(id, 1.0, 0.25).unwrap();
    let out = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    let r = &records(&out.export.bytes)
        .into_iter()
        .find(|r| r.roughness_factor == 0.25)
        .unwrap();
    assert_eq!((r.workflow, r.enable_metalness), (1, true));
    let (mut doc, src) = open(&out.export.bytes);
    let of = |d: &Document| {
        let p = d
            .material_ids()
            .into_iter()
            .find_map(|id| d.material(id).unwrap().pbr.clone())
            .unwrap_or(Pbr::PLAIN);
        (p.metallic, p.roughness)
    };
    assert_eq!(of(&doc), (1.0, 0.25));

    // And back to no metal at all.
    let id = doc
        .material_ids()
        .into_iter()
        .find(|&id| doc.material(id).unwrap().pbr.is_some())
        .unwrap();
    doc.set_material_pbr(id, 0.0, 0.25).unwrap();
    let out = save(&doc, Target::ByContent, env(), Some(&src)).unwrap();
    assert_eq!(of(&open(&out.export.bytes).0), (0.0, 0.25));
}
