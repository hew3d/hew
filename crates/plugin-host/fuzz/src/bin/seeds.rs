//! Writes the fuzzer's seed packages into the folder named by the first
//! argument: every example plugin under `plugins/examples/` as a stored
//! zip, every refused-manifest fixture as a package around it, and the
//! built packages of the index fixture.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The script's `-max_len`.
const MAX_SEED_BYTES: usize = 65536;

fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.expect("a folder entry").path())
        .collect();
    found.sort();
    found
}

/// Every file under `dir`, by its `/`-separated path from `root`.
fn files(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
    for path in entries(dir) {
        if path.is_dir() {
            files(root, &path, out);
        } else {
            let name = path.strip_prefix(root).expect("under the root");
            let name = name.to_string_lossy().replace('\\', "/");
            out.insert(name, std::fs::read(&path).expect("a file"));
        }
    }
}

fn stored_zip(files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in files {
        w.start_file(name, options).expect("an entry");
        w.write_all(data).expect("entry bytes");
    }
    w.finish().expect("the zip finishes").into_inner()
}

fn examples(dir: &Path, out: &Path, count: &mut usize) {
    if dir.join("hew-plugin.json").is_file() {
        let mut package = BTreeMap::new();
        files(dir, dir, &mut package);
        *count += 1;
        let mut zipped = stored_zip(&package);
        if zipped.len() > MAX_SEED_BYTES {
            // The fuzzer would cut it, leaving no package. What the manifest
            // names only has to be there, so shorten the large files.
            for data in package.values_mut() {
                data.truncate(4096);
            }
            zipped = stored_zip(&package);
        }
        assert!(
            zipped.len() <= MAX_SEED_BYTES,
            "{} is too large",
            dir.display()
        );
        std::fs::write(out.join(format!("seed-example-{count}")), zipped).expect("a seed");
        return;
    }
    for path in entries(dir).into_iter().filter(|p| p.is_dir()) {
        examples(&path, out, count);
    }
}

fn main() {
    let out = PathBuf::from(std::env::args().nth(1).expect("the seed folder"));
    std::fs::create_dir_all(&out).expect("the seed folder");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");

    let mut count = 0;
    examples(&repo.join("plugins/examples"), &out, &mut count);
    assert!(count > 0, "no example plugins");

    let refused = repo.join("crates/plugin-host/tests/fixtures/refused");
    let mut fixtures = 0;
    for path in entries(&refused) {
        if path.extension().is_some_and(|x| x == "json") {
            let package = BTreeMap::from([
                (
                    "hew-plugin.json".to_string(),
                    std::fs::read(&path).expect("a fixture"),
                ),
                ("dist/background.js".to_string(), b"// empty".to_vec()),
            ]);
            fixtures += 1;
            std::fs::write(
                out.join(format!("seed-refused-{fixtures}")),
                stored_zip(&package),
            )
            .expect("a seed");
        }
    }
    assert!(fixtures > 0, "no refused fixtures");

    let mut built = 0;
    for path in entries(&repo.join("corpus/plugins/index-fixture/packages")) {
        if path.extension().is_some_and(|x| x == "hewplugin") {
            built += 1;
            std::fs::copy(&path, out.join(format!("seed-index-{built}"))).expect("a seed");
        }
    }

    println!("seeds: {count} examples, {fixtures} refused fixtures, {built} index packages");
}
