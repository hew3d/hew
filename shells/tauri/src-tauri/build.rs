fn main() {
    // The Preview wall's build-time flag (docs/dev/DEVELOPMENT.md "Preview
    // features"): `HEW_PREVIEW=1` builds a preview shell (`cfg(hew_preview)`),
    // which keeps every Preview feature's native menu item; any other value
    // is a production build, which prunes them (src/preview_menu.rs). The
    // same variable reaches `crates/api` through the webview's WASM and the
    // hew-cli sidecar, which are built in the same environment.
    println!("cargo::rustc-check-cfg=cfg(hew_preview)");
    println!("cargo::rustc-check-cfg=cfg(hew_updater)");
    println!("cargo::rerun-if-env-changed=HEW_PREVIEW");
    let preview = std::env::var_os("HEW_PREVIEW").is_some_and(|v| v == "1");
    // The git-derived version of a non-release build (docs/design/
    // dev-version.md D10).
    build_version::emit(preview);
    if preview {
        println!("cargo::rustc-cfg=hew_preview");
    }
    // The base64 SHA-256 of the plugin realm's boot script, which the content
    // security policy must allow (shells/csp). The shell compares it with the
    // policy it was configured with. Every build carries it.
    let hash = std::path::Path::new("../../../app/src/plugins/boot/boot-1.hash");
    println!("cargo::rerun-if-changed={}", hash.display());
    let text = std::fs::read_to_string(hash)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", hash.display()));
    println!("cargo::rustc-env=HEW_PLUGIN_BOOT_HASH={}", text.trim());
    // The B2 probe build of the plugin bridge test
    // (plugins/examples/hostile/surface-bridge/README.md) leaves the
    // all-frames guard out, so the barriers under it can be measured alone.
    // Only a debug, test-mode probe build (HEW_PROBE=1) may: every other
    // build, and every release build, always carries it.
    println!("cargo::rustc-check-cfg=cfg(hew_no_frame_guard)");
    println!("cargo::rerun-if-env-changed=HEW_PROBE_NO_FRAME_GUARD");
    println!("cargo::rerun-if-env-changed=HEW_PROBE");
    println!("cargo::rerun-if-env-changed=VITE_HEW_TEST");
    if std::env::var_os("HEW_PROBE_NO_FRAME_GUARD").is_some_and(|v| v == "1") {
        let debug = std::env::var("PROFILE").is_ok_and(|p| p == "debug");
        let test = std::env::var_os("VITE_HEW_TEST").is_some_and(|v| v == "1");
        let probe = std::env::var_os("HEW_PROBE").is_some_and(|v| v == "1");
        if !(probe && debug && test) {
            panic!(
                "HEW_PROBE_NO_FRAME_GUARD=1 is for the B2 probe build only \
                 (`pnpm --dir shells/tauri e2e:build:probe-unguarded`): it needs \
                 HEW_PROBE=1, VITE_HEW_TEST=1 and a debug build"
            );
        }
        println!("cargo::rustc-cfg=hew_no_frame_guard");
        println!("cargo::warning=the plugin frame guard is left out of this build (HEW_PROBE_NO_FRAME_GUARD=1, the B2 probe build)");
    }
    // The in-app updater runs in a production build with the `updater`
    // feature, and never in a preview build: the one update feed is the
    // production `latest.json`, and a preview install must not replace
    // itself with a production release (nor the reverse). Preview testers
    // install each preview build themselves.
    if std::env::var_os("CARGO_FEATURE_UPDATER").is_some() && !preview {
        println!("cargo::rustc-cfg=hew_updater");
    }
    tauri_build::build()
}
