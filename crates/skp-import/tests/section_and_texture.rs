//! A section plane with a non-finite number is left out with a warning;
//! a finite plane beside it is kept. (The texture placement specs live in
//! `skp-export/tests/texture_placement_fit.rs`: they need the writer.)

use kernel::Document;
use skp_import::skpwright;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
        )
        .join("tests/fixtures")
        .join(name),
    )
    .unwrap()
}

/// The fixture with the `d` of every stored section plane set to `bad`.
fn patched(name: &str, bad: f64) -> Vec<u8> {
    let mut bytes = fixture(name);
    let m = skpwright::Model::parse(&bytes).unwrap();
    let planes: Vec<[f64; 4]> = m
        .geometry
        .iter()
        .flat_map(|r| r.sections.iter().map(|s| s.plane))
        .collect();
    assert!(!planes.is_empty(), "fixture has a section plane");
    let mut hits = 0;
    for p in planes {
        let pat: Vec<u8> = p.iter().flat_map(|v| v.to_le_bytes()).collect();
        let at: Vec<usize> = bytes
            .windows(32)
            .enumerate()
            .filter(|(_, w)| *w == &pat[..])
            .map(|(i, _)| i)
            .collect();
        for i in at {
            bytes[i + 24..i + 32].copy_from_slice(&bad.to_le_bytes());
            hits += 1;
        }
    }
    assert!(hits > 0, "plane stored verbatim");
    bytes
}

fn mentions_section(warnings: &[String]) -> bool {
    warnings
        .iter()
        .any(|w| w.to_lowercase().contains("section"))
}

/// Opens `bytes`, ingests, and checks the saved `.hew` loads again.
/// Returns the open's warnings, the import's plane, and the document.
fn open_and_reload(bytes: &[u8]) -> (Vec<String>, Option<kernel::SectionPlaneState>, Document) {
    let out = skp_import::import(bytes).expect("a bad plane must not refuse the open");
    let (warnings, section) = (out.warnings.clone(), out.scene.section);
    let mut d = Document::new();
    d.ingest(out.scene, out.textures_missing).unwrap();
    if let Err(e) = Document::load(&d.save()) {
        panic!("saved .hew does not load: {e}");
    }
    (warnings, section, d)
}

#[test]
fn a_non_finite_root_section_plane_is_left_out_with_a_warning() {
    for bad in [f64::NAN, f64::INFINITY] {
        for name in ["section-plane.skp", "section-plane-deactivated.skp"] {
            let (warnings, section, d) = open_and_reload(&patched(name, bad));
            assert!(section.is_none(), "{name} d={bad}: {section:?}");
            assert!(d.section_plane().is_none(), "{name} d={bad}");
            assert!(
                mentions_section(&warnings),
                "{name} d={bad}: no warning about the plane: {warnings:?}"
            );
        }
    }
}

/// A scene whose first active plane is NaN and second is finite: the
/// NaN one is left out with a warning, the finite one is the scene's cut.
#[test]
fn a_non_finite_scene_cut_is_left_out_and_a_finite_plane_beside_it_is_kept() {
    const SENTINEL: f64 = 1234.567891011;
    let mut m = skpwright::Model::parse(&fixture("two-scenes.skp")).unwrap();
    let root = m
        .geometry
        .iter()
        .position(|r| r.def_index.is_none())
        .unwrap();
    m.geometry[root].sections.push(skpwright::SectionPlane {
        pid: 900_100,
        plane: [1.0, 0.0, 0.0, SENTINEL],
        ..Default::default()
    });
    m.geometry[root].sections.push(skpwright::SectionPlane {
        pid: 900_101,
        plane: [1.0, 0.0, 0.0, -10.0],
        ..Default::default()
    });
    assert!(!m.scenes.is_empty());
    for s in m.scenes.iter_mut() {
        s.active_section_planes = vec![900_100, 900_101];
        s.saved = skpwright::SceneProperties(
            s.saved.0 | skpwright::SceneProperties::ACTIVE_SECTION_PLANES,
        );
    }
    let env = skpwright::WriteEnv {
        unix_time: 1_800_000_000,
        seed: 7,
    };
    let (mut bytes, _) = m.to_release_with(skpwright::Release::R2017, env).unwrap();
    let pat = SENTINEL.to_le_bytes();
    let at: Vec<usize> = bytes
        .windows(8)
        .enumerate()
        .filter(|(_, w)| *w == &pat[..])
        .map(|(i, _)| i)
        .collect();
    assert!(!at.is_empty());
    for i in at {
        bytes[i..i + 8].copy_from_slice(&f64::NAN.to_le_bytes());
    }
    let (warnings, _, d) = open_and_reload(&bytes);
    assert!(
        mentions_section(&warnings),
        "no warning about the plane: {warnings:?}"
    );
    for s in d.scenes() {
        let cut = s
            .section
            .flatten()
            .expect("the finite plane beside the NaN one is kept");
        // SketchUp's kept-side normal (+x) turns over; the plane is at x = 10 in.
        assert!(
            (cut.origin.x - 10.0 / skpwright::INCH).abs() < 1e-9,
            "{cut:?}"
        );
        assert!(cut.normal.x < 0.0, "{cut:?}");
    }
}
