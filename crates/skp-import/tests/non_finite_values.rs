//! A `.skp` that carries a number that is not finite (infinity or not a
//! number) where a coordinate, a pose, a camera or a texture size belongs.
//!
//! Such a file is damaged or hostile. Whatever the import makes of it, the
//! loss is said out loud (a warning or a skipped entry, or a typed
//! refusal), and the document it opens to saves as a `.hew` that loads.
//!
//! Each case writes a fixture back out as a 2017 stream with a sentinel
//! value in the field under test, then swaps the sentinel's bytes for the
//! non-finite value, since the writer itself is not asked to store one.

use kernel::Document;
use skp_import::skpwright;

const SENTINEL: f64 = 1234.567891011;

fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"),
    )
    .join("tests/fixtures")
    .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("fixture {} unreadable: {e}", path.display()))
}

fn model(name: &str) -> skpwright::Model {
    skpwright::Model::parse(&fixture(name)).expect(name)
}

/// `model` as a 2017 stream with every stored copy of [`SENTINEL`] replaced
/// by `bad`.
fn written_with(label: &str, model: &skpwright::Model, bad: f64) -> Vec<u8> {
    let env = skpwright::WriteEnv {
        unix_time: 1_800_000_000,
        seed: 7,
    };
    let (mut bytes, _) = model
        .to_release_with(skpwright::Release::R2017, env)
        .expect("write");
    // Control: the file with the sentinel in place opens and round-trips.
    let out = skp_import::import(&bytes).expect("control import");
    let mut d = Document::new();
    d.ingest(out.scene, out.textures_missing)
        .expect("control ingest");
    Document::load(&d.save()).unwrap_or_else(|e| panic!("[{label}] control does not reload: {e}"));

    let pat = SENTINEL.to_le_bytes();
    let (mut hits, mut i) = (0, 0);
    while i + 8 <= bytes.len() {
        if bytes[i..i + 8] == pat {
            bytes[i..i + 8].copy_from_slice(&bad.to_le_bytes());
            hits += 1;
            i += 8;
        } else {
            i += 1;
        }
    }
    assert!(hits > 0, "[{label}] the sentinel is not stored in the file");
    bytes
}

/// Opening `bytes` either refuses, or reports something, or keeps every
/// value it read; in every case the document it opens to saves as a
/// `.hew` that loads.
fn opens_to_a_document_that_reloads(label: &str, bytes: &[u8]) {
    let Ok(out) = skp_import::import(bytes) else {
        return; // a typed refusal is a correct answer
    };
    let mut d = Document::new();
    let Ok(_) = d.ingest(out.scene, out.textures_missing) else {
        return; // so is a typed refusal at ingest
    };
    if let Err(e) = Document::load(&d.save()) {
        panic!("[{label}] the opened document saves as a .hew that does not load: {e}");
    }
}

fn instance_pose(label: &str, bad: f64) {
    let mut m = model("box-component-two-instances.skp");
    let mut n = 0;
    for i in m.instances.iter_mut() {
        i.transform[9] = SENTINEL;
        n += 1;
    }
    for r in m.geometry.iter_mut() {
        for p in r.placed.iter_mut() {
            p.transform[9] = SENTINEL;
            n += 1;
        }
    }
    assert!(n > 0, "the fixture places a component");
    opens_to_a_document_that_reloads(label, &written_with(label, &m, bad));
}

#[test]
fn an_infinite_instance_translation_opens_to_a_document_that_reloads() {
    instance_pose("pose inf", f64::INFINITY);
}

#[test]
fn a_nan_instance_translation_opens_to_a_document_that_reloads() {
    instance_pose("pose nan", f64::NAN);
}

#[test]
fn a_nan_camera_field_of_view_opens_to_a_document_that_reloads() {
    let mut m = model("box-component-two-instances.skp");
    m.camera.as_mut().expect("the fixture has a camera").fov_deg = SENTINEL;
    opens_to_a_document_that_reloads("fov nan", &written_with("fov nan", &m, f64::NAN));
}

#[test]
fn a_nan_camera_eye_opens_to_a_document_that_reloads() {
    let mut m = model("box-component-two-instances.skp");
    // The file stores inches: this meter value is stored as the sentinel.
    m.camera.as_mut().expect("the fixture has a camera").eye_m[0] = SENTINEL / skpwright::INCH;
    opens_to_a_document_that_reloads("eye nan", &written_with("eye nan", &m, f64::NAN));
}

#[test]
fn an_infinite_texture_size_opens_to_a_document_that_reloads() {
    let mut m = model("house.skp");
    let textured = m
        .materials
        .iter_mut()
        .find_map(|mat| match mat {
            skpwright::Material::Textured {
                applied_size_in,
                image_bytes: Some(b),
                ..
            } if !b.is_empty() => Some(applied_size_in),
            _ => None,
        })
        .expect("the fixture has a textured material with its image");
    *textured = Some((SENTINEL, SENTINEL));
    opens_to_a_document_that_reloads(
        "texture inf",
        &written_with("texture inf", &m, f64::INFINITY),
    );
}

/// `box.skp` with the x of one cube corner replaced by `bad`.
fn box_with_bad_corner(bad: f64) -> Vec<u8> {
    let mut bytes = fixture("box.skp");
    let m = skpwright::Model::parse(&bytes).unwrap();
    let cube = m
        .geometry
        .iter()
        .find(|g| g.mesh.vertices.len() == 8 && g.mesh.faces.len() == 6)
        .expect("box.skp holds one cube run");
    let v = cube.mesh.vertices[6];
    let hits: Vec<usize> = bytes
        .windows(24)
        .enumerate()
        .filter(|(_, w)| {
            (0..3).all(|k| {
                let x = f64::from_le_bytes(w[8 * k..8 * k + 8].try_into().unwrap());
                (x - v[k] * skpwright::INCH).abs() < 1e-9
            })
        })
        .map(|(i, _)| i)
        .collect();
    assert_eq!(hits.len(), 1, "the corner is stored once, in inches");
    bytes[hits[0]..hits[0] + 8].copy_from_slice(&bad.to_le_bytes());
    bytes
}

/// Faces lost to a corner that is not a number are reported: the import
/// refuses, warns, or ingest skips the mesh. Without that the cube opens
/// as a leaky shell of the faces the healer kept, with nothing said.
fn bad_corner_is_reported(bad: f64) {
    let Ok(out) = skp_import::import(&box_with_bad_corner(bad)) else {
        return;
    };
    let warnings = out.warnings.clone();
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    assert!(
        !warnings.is_empty() || !report.skipped.is_empty(),
        "a {bad} corner lost faces with nothing reported: warnings {warnings:?}, \
         {} objects ({} watertight, {} leaky)",
        report.objects_created,
        report.watertight,
        report.leaky,
    );
}

#[test]
fn a_nan_vertex_coordinate_is_reported() {
    bad_corner_is_reported(f64::NAN);
}

#[test]
fn an_infinite_vertex_coordinate_is_reported() {
    bad_corner_is_reported(f64::INFINITY);
}

#[test]
fn a_drawn_sketch_line_with_an_end_that_is_not_a_number_is_counted() {
    use skpwright::{Attributes, Dictionary, MeshEdge, Owner, Value};

    let mut run = skpwright::GeometryRun::default();
    run.mesh.vertices.extend([
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [0.0, 5.0, 0.0],
        // The file stores inches: this meter value is stored as the sentinel.
        [SENTINEL / skpwright::INCH, 5.0, 0.0],
    ]);
    for v0 in [0, 2] {
        run.mesh.edges.push(MeshEdge {
            v0,
            v1: v0 + 1,
            ..Default::default()
        });
    }
    // A list Hew wrote: its loose lines are the sketches they were drawn as.
    let plane = [0.0, 0.0, 0.0, 0.0, 0.0, 1.0].map(Value::Double).to_vec();
    let m = skpwright::Model {
        geometry: vec![run],
        dictionaries: vec![Attributes {
            owner: Owner::Model,
            dictionaries: vec![Dictionary {
                name: "hew".into(),
                entries: vec![
                    ("version".into(), Value::Int(1)),
                    ("loose".into(), Value::Text("sketches".into())),
                    (
                        "sketch_planes".into(),
                        Value::Array(vec![Value::Array(plane)]),
                    ),
                ],
                flag: 0,
                ..Default::default()
            }],
        }],
        ..Default::default()
    };
    let bytes = written_with("sketch nan", &m, f64::NAN);
    let out = skp_import::import(&bytes).expect("imports");
    let kept: usize = out
        .scene
        .extra
        .sketches
        .iter()
        .map(|s| s.segments.len())
        .sum();
    assert_eq!(kept, 1);
    assert!(
        out.warnings
            .iter()
            .any(|w| w == "1 line with coordinates that are not numbers was left out"),
        "{:?}",
        out.warnings
    );
}
