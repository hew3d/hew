//! Library file primitives on a real folder.

use library::{LibraryDir, list, merge_source_entry, write};
use serde_json::json;
use std::path::PathBuf;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hew-audit2-library-files-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

// Finding A-06: a folder that cannot be read must not look like a Library
// with nothing saved in it.
#[cfg(unix)]
#[test]
#[ignore = "finding A-06: held, see the audit findings"]
fn an_unreadable_category_folder_does_not_list_as_an_empty_library() {
    use std::os::unix::fs::PermissionsExt;
    let root = scratch("unreadable");
    let dir = LibraryDir::at(root.clone());
    write(
        &dir,
        "Components/chair-abcdef.hew",
        &kernel::Document::new().save(),
    )
    .unwrap();
    let parts = root.join("Components");
    std::fs::set_permissions(&parts, std::fs::Permissions::from_mode(0o000)).unwrap();
    let denied = std::fs::read_dir(&parts).is_err();

    let unreadable = format!("{:?}", list(&dir));
    let nothing_saved = format!("{:?}", list(&LibraryDir::at(root.join("no-such-folder"))));

    std::fs::set_permissions(&parts, std::fs::Permissions::from_mode(0o755)).unwrap();
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        denied,
        "this test cannot run as a user who ignores permissions"
    );
    assert_ne!(
        unreadable, nothing_saved,
        "a permission error lists exactly like an empty Library"
    );
}

// Finding A-19: a write that fails partway (here a file size limit, as a
// full disk would) must not leave its partial temp file behind.
#[cfg(unix)]
#[test]
fn a_failed_write_leaves_no_temp_file_behind() {
    const CHILD: &str = "HEW_AUDIT2_FAILING_WRITE_DIR";
    if let Some(root) = std::env::var_os(CHILD) {
        let dir = LibraryDir::at(PathBuf::from(root));
        let result = write(&dir, "Components/big-abcdef.hew", &vec![7u8; 1 << 20]);
        assert!(result.is_err(), "the size limit did not stop the write");
        return;
    }
    let root = scratch("partial");
    let status = std::process::Command::new("sh")
        .arg("-c")
        // XFSZ ignored, so the write fails with an error instead of
        // killing the process.
        .arg("trap '' XFSZ; ulimit -f 8; exec \"$0\" \"$@\"")
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "a_failed_write_leaves_no_temp_file_behind"])
        .env(CHILD, &root)
        // The limit covers the child's own output too: inherited from a run
        // that logs to a file, its first line would already be over it.
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    let left: Vec<(String, u64)> = std::fs::read_dir(root.join("Components"))
        .unwrap()
        .flatten()
        .map(|e| {
            let len = e.metadata().map(|m| m.len()).unwrap_or(0);
            (e.file_name().to_string_lossy().into_owned(), len)
        })
        .collect();
    let _ = std::fs::remove_dir_all(&root);
    assert!(status.success(), "the child run failed: {status}");
    assert!(
        left.is_empty(),
        "left behind after a failed write: {left:?}"
    );
}

// Finding A-30: a sources file saved with a byte-order mark reads fine in the
// app, so it must stay writable too.
#[test]
fn a_sources_file_with_a_byte_order_mark_can_still_be_written() {
    let mut current = b"\xef\xbb\xbf".to_vec();
    current.extend_from_slice(br#"{"hew":1,"sources":[{"source":"github:a/a"}]}"#);
    let added = json!({ "source": "github:b/b" });
    let merged = merge_source_entry(Some(&current), "github:b/b", Some(&added))
        .unwrap_or_else(|e| panic!("adding a source failed: {e}"));
    let merged = merged.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&merged);
    let value: serde_json::Value = serde_json::from_slice(merged).unwrap();
    assert_eq!(value["sources"].as_array().unwrap().len(), 2);
}
