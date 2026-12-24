//! How `hew-cli` writes a document over an existing file.

use api::{DocFormat, Host};
use hew_cli::host::CliHost;
use kernel::Document;

// SKP-4: a save must replace the file (temp + rename), never truncate and
// rewrite it in place: a write that fails part way would lose the only copy.
// The file's inode observes this without injecting a fault. A file with a
// second hard link is the exception: a replacement would leave that name
// with the old bytes, so it is written in place and both names show the
// new document (Windows reports no other names, so it is replaced there).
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
        let save = |path: &std::path::Path| {
            CliHost::new()
                .save_document(
                    &Document::new(),
                    Some(path.to_str().unwrap()),
                    Some(format),
                    None,
                    false,
                )
                .expect("saves");
        };

        // One name: replaced.
        std::fs::write(&target, b"the previous file").expect("seed file writes");
        #[cfg(unix)]
        let inode = {
            use std::os::unix::fs::MetadataExt;
            std::fs::metadata(&target).unwrap().ino()
        };
        save(&target);
        assert_ne!(
            std::fs::read(&target).unwrap(),
            b"the previous file",
            "{name} was saved"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_ne!(
                std::fs::metadata(&target).unwrap().ino(),
                inode,
                "{name}: the save truncated and rewrote the old file in place"
            );
        }

        // Two names: both show the new document.
        std::fs::write(&target, b"the previous file").expect("seed file writes");
        std::fs::hard_link(&target, &kept).expect("hard link");
        save(&target);
        let saved = std::fs::read(&target).unwrap();
        assert_ne!(saved, b"the previous file", "{name} was saved");
        #[cfg(unix)]
        assert_eq!(
            std::fs::read(&kept).unwrap(),
            saved,
            "{name}: the save split the file from its other name"
        );
        #[cfg(not(unix))]
        assert_eq!(
            std::fs::read(&kept).unwrap(),
            b"the previous file",
            "{name}: the save truncated and rewrote the old file in place"
        );
    }
    std::fs::remove_dir_all(&dir).ok();
}
