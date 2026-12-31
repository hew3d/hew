//! Corpus check: a real file whose faces pass the import planarity gate
//! must open whole (split into flat pieces), not be skipped. The file is
//! read from an `skp-corpus` checkout beside the repository's parent
//! directory, or from `HEW_ELASTIC_CONNECTOR` when set. With the variable
//! unset the test skips when the corpus file is absent; with it set, a
//! missing file fails the test.

use std::path::PathBuf;

use kernel::Document;

const IN_CORPUS: &str =
    "ia-thingiverse/thingiverse-4284732/Doodle-Bot_4284732.zip/files/Elastic_Connector.skp";

#[test]
fn elastic_connector_opens_as_one_watertight_object() {
    let named = std::env::var_os("HEW_ELASTIC_CONNECTOR").map(PathBuf::from);
    let path = named.clone().unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("run the tests through cargo"))
            .join("../../../../skp-corpus")
            .join(IN_CORPUS)
    });
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if named.is_some() => {
            panic!(
                "HEW_ELASTIC_CONNECTOR is set but {} cannot be read: {e}",
                path.display()
            )
        }
        Err(_) => {
            eprintln!("skipped elastic_connector: {} not present", path.display());
            return;
        }
    };
    let out = skp_import::import(&bytes).expect("import");
    let mut doc = Document::new();
    let (report, _) = doc.ingest(out.scene, out.textures_missing).unwrap();
    let skipped: Vec<String> = report
        .skipped
        .iter()
        .map(|s| format!("{}: {}", s.name, s.reason))
        .collect();
    assert!(skipped.is_empty(), "skipped: {skipped:?}");
    assert_eq!(report.objects_created, 1);
    assert_eq!(report.watertight, 1);
    assert!(
        report.faces_split > 0,
        "faces_split = {}",
        report.faces_split
    );
}
