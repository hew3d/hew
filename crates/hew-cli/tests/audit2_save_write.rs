//! How `hew-cli` writes a document over an existing file.

use api::{DocFormat, Host};
use hew_cli::host::CliHost;
use kernel::Document;

// SKP-4: a save must replace the file (temp + rename), never truncate and
// rewrite it in place: a write that fails part way would lose the only copy.
// A second hard link to the old file observes this without injecting a fault.
#[test]
fn saving_over_a_file_never_rewrites_the_old_bytes_in_place() {
    let dir = std::env::temp_dir().join(format!(
        "hew-cli-test-atomic-save-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("scratch dir creates");
    for (name, format) in [("m.hew", DocFormat::Hew), ("m.skp", DocFormat::Skp)] {
        let target = dir.join(name);
        let kept = dir.join(format!("{name}.kept"));
        std::fs::write(&target, b"the previous file").expect("seed file writes");
        std::fs::hard_link(&target, &kept).expect("hard link");

        let mut host = CliHost::new();
        host.save_document(
            &Document::new(),
            Some(target.to_str().unwrap()),
            Some(format),
            None,
            false,
        )
        .expect("saves");

        assert_ne!(
            std::fs::read(&target).unwrap(),
            b"the previous file",
            "{name} was saved"
        );
        assert_eq!(
            std::fs::read(&kept).unwrap(),
            b"the previous file",
            "{name}: the save truncated and rewrote the old file in place"
        );
    }
    std::fs::remove_dir_all(&dir).ok();
}
