//! Failing tests for audit findings; each is ignored until its finding is
//! fixed. Run with `--ignored`.

use api::Host;
use hew_cli::host::CliHost;
use kernel::Document;

/// The app places a picture of any file size; the headless host, which has
/// no socket to send it over, does too.
#[test]
#[ignore = "audit2-import I8"]
fn a_picture_over_128_mib_is_placed_headless() {
    let dir = std::env::temp_dir().join(format!("hew-audit-big-picture-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch dir creates");
    let path = dir.join("big.png");
    let png = softrender::png::encode(&[200; 200 * 100 * 4], 200, 100);
    std::fs::write(&path, &png).expect("writes");
    // Sparse: the tail takes no disk space.
    std::fs::File::options()
        .write(true)
        .open(&path)
        .expect("opens")
        .set_len(129 * 1024 * 1024)
        .expect("grows");
    let mut doc = Document::new();
    let result = CliHost::new().import_document(
        &mut doc,
        path.to_str().expect("utf-8 path"),
        &api::ImportOptions::default(),
    );
    let _ = std::fs::remove_dir_all(&dir);
    if let Err(e) = result {
        panic!("refused: {}", e.explanation);
    }
}
