//! Folder resolution under a controlled environment. Its own test binary,
//! and one lock, because the environment is process-global.
#![cfg(all(unix, not(target_os = "macos")))]

use library::{LibraryDir, config_path};
use std::path::PathBuf;
use std::sync::Mutex;

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn scratch_home(tag: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!(
        "hew-audit2-library-env-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&home).unwrap();
    // SAFETY: every test in this binary holds ENV_LOCK while it reads or
    // writes the environment.
    unsafe {
        std::env::set_var("HOME", &home);
        std::env::set_var("XDG_CONFIG_HOME", home.join(".config"));
        std::env::remove_var("HEW_LIBRARY_DIR");
    }
    home
}

// Finding A-02: a library.json that cannot be read must not be handled as if
// no folder had ever been chosen, or saves move to the default folder with
// nothing said.
#[test]
#[ignore = "finding A-02: held, see the audit findings"]
fn a_damaged_library_config_is_not_mistaken_for_no_config() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = scratch_home("config");
    let never_configured = format!("{:?}", LibraryDir::resolve(None));

    let config = config_path().unwrap();
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    // A write of `{"dir": "/mnt/parts"}` cut off partway.
    std::fs::write(&config, br#"{"dir": "/mnt/pa"#).unwrap();
    let damaged = format!("{:?}", LibraryDir::resolve(None));

    let _ = std::fs::remove_dir_all(&home);
    assert_ne!(
        damaged, never_configured,
        "a damaged library.json resolves exactly like a fresh install"
    );
}

// Finding A-34: an empty HEW_LIBRARY_DIR must not turn the Library into a
// path relative to the working directory.
#[test]
fn an_empty_library_dir_variable_does_not_make_the_library_relative() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = scratch_home("empty-var");
    // SAFETY: ENV_LOCK is held.
    unsafe { std::env::set_var("HEW_LIBRARY_DIR", "") };
    let dir = LibraryDir::resolve(None);
    // SAFETY: ENV_LOCK is held.
    unsafe { std::env::remove_var("HEW_LIBRARY_DIR") };

    let _ = std::fs::remove_dir_all(&home);
    assert!(
        dir.root().is_absolute(),
        "the library root is {:?}, so saves land in the working directory",
        dir.root()
    );
}
