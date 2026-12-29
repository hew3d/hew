//! The plugin install store (docs/agents/PLUGINS.md "Installing").
//!
//! A plugin arrives as a `.hewplugin` package (a zip whose entries are all
//! stored, never compressed) or as an unpacked folder. This crate reads
//! either one into a [`Package`], refusing anything that is not a plain
//! tree of files with safe names; builds the [`ConsentPayload`] the consent
//! sheet shows; and, with the `fs` feature, keeps the on-disk store:
//! `plugins/<id>/{hew-plugin.json, installed.json, files/…, previous/}`.
//!
//! Plugins are part of every build (graduated from Preview); the store and
//! `HEW_PLUGIN_DIR` exist wherever the desktop shell or `hew-cli` is built.

/// The version types `hew_version_ok` and `stage` take, so a host needs no
/// direct dependency of its own.
pub use semver;

mod error;
pub use error::{
    ErrorReport, InstallError, MAX_PLUGIN_DATA_BYTES, MAX_STORAGE_BYTES, MAX_STORAGE_KEY_BYTES,
};

pub mod package;
pub use package::{
    EntrySpan, MANIFEST_FILE, MAX_ENTRY_BYTES, MAX_PACKAGE_BYTES, MAX_PACKAGE_ENTRIES,
    MAX_PATH_BYTES, MAX_PERMISSIONS, Package, normalize_path, package_from_files, package_sha256,
    read_package_zip, read_package_zip_for_listing, read_package_zip_spans,
};

pub mod consent;
pub use consent::{
    CLEAN_TEXT_COMBINING, CLEAN_TEXT_REMOVED, ConsentCode, ConsentLine, ConsentPayload, English,
    FOLDER_KEPT_LINE, FOLDER_LINE, MAX_COMBINING_RUN, MAX_NAME_CHARS, MAX_REASON_CHARS,
    MAX_SUMMARY_LINES, MAX_VALUE_LINE_CHARS, PermissionLine, REVIEW_LINE, Replaces, UNSIGNED_LINE,
    UpdateDiff, WINDOW_SEND_CODE, WINDOWS_LINE, Words, clean_text, consent, consent_summary,
    consent_summary_in, display_name, display_path, enable_summary, enable_summary_in,
    english_template, fill, grant_change_summary, grant_change_summary_in, hew_range_ok,
    hew_version_ok, install_confirmation, install_confirmation_in, is_reinstall, permission_line,
    push_window_send_line, reinstall_line, replaces_line, review_confirmation,
    review_confirmation_in, review_line, rollback_summary, rollback_summary_in, turned_off_lines,
    turned_off_lines_in, uninstall_summary, uninstall_summary_in, value_line, window_warnings,
};

pub mod installed;
pub use installed::{
    Blocked, INSTALLED_SCHEMA, InstallSource, Installed, RESERVED_ID_PREFIX, check_requires,
    check_source_id,
};

pub mod index;

#[cfg(feature = "fs")]
pub mod store;

#[cfg(feature = "fs")]
pub mod data;
