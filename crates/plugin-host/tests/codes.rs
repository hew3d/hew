//! What crosses to the page is a code or a name with its arguments; the app
//! words it (GRADUATION-PLAN D37).

#![cfg(hew_preview)]

use plugin_host::{InstallError, review_line};
use serde_json::{Value, json};

fn line(reason: Option<&str>, clash: Option<(&str, &str)>) -> Value {
    serde_json::to_value(review_line(reason, clash)).unwrap()
}

#[test]
fn the_review_line_is_a_code_and_its_arguments() {
    for (reason, code) in [
        (None, "review_permissions"),
        (Some("permissions_changed"), "review_permissions"),
        (Some("startup_added"), "review_startup_added"),
        (Some("consent_text_changed"), "review_consent_text_changed"),
        (Some("authority_changed"), "review_authority_changed"),
        (Some("command_name_taken"), "review_command_name_taken"),
        (Some("id_changed"), "review_id_changed"),
        (Some("manifest_unreadable"), "review_manifest_unreadable"),
        (Some("requirements_unmet"), "review_requirements_unmet"),
    ] {
        assert_eq!(line(reason, None), json!({ "code": code, "args": {} }));
    }
}

#[test]
fn a_clash_carries_both_names_cleaned() {
    assert_eq!(
        line(
            Some("command_name_taken"),
            Some(("com.a.run\u{202E}", "Other\u{7}\nTool"))
        ),
        json!({
            "code": "review_command_name_taken",
            "args": { "command": "com.a.run", "other": "Other Tool" }
        })
    );
}

fn report(e: InstallError) -> Value {
    let v = serde_json::to_value(e.report()).unwrap();
    assert_eq!(v["name"], e.name());
    assert_eq!(v["detail"], e.explanation());
    assert_eq!(v.as_object().unwrap().len(), 3, "{v}");
    v
}

fn args(e: InstallError) -> Value {
    report(e)["args"].clone()
}

#[test]
fn a_refusal_carries_what_its_message_needs() {
    let s = |t: &str| t.to_string();
    assert_eq!(
        args(InstallError::HewVersionUnsupported {
            required: s(">=99"),
            running: s("1.5.0")
        }),
        json!({ "required": ">=99", "running": "1.5.0" })
    );
    assert_eq!(
        args(InstallError::DependencyMissing(vec![
            s("com.a"),
            s("com.b")
        ])),
        json!({ "names": ["com.a", "com.b"] })
    );
    assert_eq!(
        args(InstallError::DependencyCycle(vec![s("com.a"), s("com.b")])),
        json!({ "names": ["com.a", "com.b"] })
    );
    assert_eq!(
        args(InstallError::NotInstalled(s("com.a"))),
        json!({ "id": "com.a" })
    );
    assert_eq!(
        args(InstallError::NoPreviousVersion(s("com.a"))),
        json!({ "id": "com.a" })
    );
    assert_eq!(
        args(InstallError::NoReviewPending(s("com.a"))),
        json!({ "id": "com.a" })
    );
    assert_eq!(
        args(InstallError::FolderIdChanged(s("com.b"))),
        json!({ "id": "com.b" })
    );
    assert_eq!(
        args(InstallError::ReservedId(s("org.hew3d.x"))),
        json!({ "id": "org.hew3d.x" })
    );
    assert_eq!(
        args(InstallError::InstalledUnreadable {
            id: s("com.a"),
            reason: s("bad")
        }),
        json!({ "id": "com.a", "reason": "bad" })
    );
    assert_eq!(
        args(InstallError::CommandNameTaken(s("com.a.run\u{202E}"))),
        json!({ "command": "com.a.run" })
    );
    assert_eq!(
        args(InstallError::FolderMissing(s("/p\u{202E}"))),
        json!({ "path": "/p" })
    );
    assert_eq!(
        args(InstallError::Blocked(s("Known\nfault."))),
        json!({ "reason": "Known fault." })
    );
    assert_eq!(
        args(InstallError::Io(s("denied"))),
        json!({ "why": "denied" })
    );
    assert_eq!(
        args(InstallError::PackagePathInvalid(s("../x"))),
        json!({ "path": "../x" })
    );
    assert_eq!(
        args(InstallError::ManifestFileMissing(s("a.js"))),
        json!({ "path": "a.js" })
    );
    assert_eq!(
        args(InstallError::PackageUnreadable(s("no end of archive"))),
        json!({ "why": "unreadable" })
    );
    assert_eq!(
        args(InstallError::PackageTooLarge),
        json!({
            "files": plugin_host::MAX_PACKAGE_ENTRIES,
            "file_mb": plugin_host::MAX_ENTRY_BYTES >> 20,
            "total_mb": plugin_host::MAX_PACKAGE_BYTES >> 20
        })
    );
    assert_eq!(
        args(InstallError::StorageQuota),
        json!({ "limit_mb": plugin_host::MAX_STORAGE_BYTES >> 20 })
    );
    assert_eq!(args(InstallError::PendingStale), json!({}));
}

#[test]
fn a_manifest_refusal_carries_its_versions() {
    let api = plugin_manifest::ManifestError::UnsupportedApi(99);
    let v = report(InstallError::Manifest(api));
    assert_eq!(v["args"]["api"], 99);
    assert!(v["args"]["supported"].is_number(), "{v}");
    let format = plugin_manifest::ManifestError::UnsupportedManifestVersion(9);
    let v = report(InstallError::Manifest(format));
    assert_eq!(v["args"]["version"], 9);
    assert!(v["args"]["supported"].is_number(), "{v}");
}
