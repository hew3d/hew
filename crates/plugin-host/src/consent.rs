//! The consent payload: what the consent sheet, and the desktop's native
//! confirmation, show before a plugin is installed or its grant changes.
//!
//! Hew's own lines (the permission copy, the warnings, the unsigned line)
//! are kept apart from text the plugin wrote (its name and
//! `activationReason`), and every plugin-written string passes through
//! [`clean_text`] before it reaches the payload, so a manifest cannot make
//! its text look like Hew's.

use crate::installed::{InstallSource, Installed};
use plugin_manifest::{Activation, LocalizableString, Manifest, PermissionName};
use std::collections::BTreeMap;

/// The longest plugin name the payload carries, in characters.
pub const MAX_NAME_CHARS: usize = 64;
/// The longest `activationReason` the payload carries, in characters.
pub const MAX_REASON_CHARS: usize = 200;
/// The longest file name or folder path the payload carries.
const MAX_SOURCE_CHARS: usize = 512;

/// The fixed line for a package no one has signed: every package, until
/// signing exists.
pub const UNSIGNED_LINE: &str = "Unsigned. Hew cannot tell who made this.";

/// The fixed line for a plugin whose manifest declares a window.
pub const WINDOWS_LINE: &str = "Shows its own windows and panels";

/// The fixed line for a plugin from the plugin list, in place of
/// [`UNSIGNED_LINE`]; the source reference follows on its own line.
const LISTED_LINE: &str = "From the Hew plugin list. Published at:";

/// Appends [`LISTED_LINE`] and `reference`.
fn push_listed_line(out: &mut String, reference: &str) {
    out.push_str(&format!(
        "{LISTED_LINE}\n{}\n",
        value_line(reference, MAX_VALUE_LINE_CHARS)
    ));
}

/// Appends [`WINDOWS_LINE`] when `manifest` declares a window.
fn push_windows_line(out: &mut String, shows_windows: bool) {
    if shows_windows {
        out.push_str(&format!("\n{WINDOWS_LINE}\n"));
    }
}

fn shows_windows(manifest: &Manifest) -> bool {
    !manifest.contributes.windows.is_empty()
}

/// One permission, with Hew's English copy for it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PermissionLine {
    /// The permission as the manifest names it (`model.read`,
    /// `network:api.example.com`). The app localizes by it.
    pub name: String,
    /// Hew's English copy, the fallback when the app has none.
    pub text: String,
}

/// The installed plugin an install would replace.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Replaces {
    pub name: String,
    pub version: String,
}

/// What changed since the grant the user accepted for the installed
/// version.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct UpdateDiff {
    /// Permissions not in the installed grant.
    pub added: Vec<PermissionLine>,
    /// Optional permissions the installed version did not declare.
    pub new_optional: Vec<PermissionLine>,
    /// Permissions the installed version declared (or, without its
    /// manifest, held) that this one no longer asks for.
    pub removed: Vec<PermissionLine>,
    /// Optional permissions the installed version declared that this one
    /// no longer declares.
    pub removed_optional: Vec<PermissionLine>,
    /// `on_startup` is declared now and was not before.
    pub startup_newly: bool,
    pub from_version: String,
}

/// Everything the consent sheet shows.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ConsentPayload {
    pub id: String,
    /// The plugin's display name, cleaned ([`display_name`]).
    pub name: String,
    pub version: String,
    pub permissions: Vec<PermissionLine>,
    pub optional: Vec<PermissionLine>,
    /// Hew's warnings about combinations of permissions.
    pub warnings: Vec<String>,
    /// Whether the plugin asks to start with Hew (`on_startup`).
    pub on_startup: bool,
    /// Whether the manifest declares a window; the sheet then shows
    /// [`WINDOWS_LINE`]. Derived by Hew: showing them needs no permission.
    pub shows_windows: bool,
    /// The plugin's own words about why (`activationReason`), cleaned.
    /// Plugin text: the sheet shows it under "The plugin says", apart from
    /// Hew's lines.
    pub activation_reason: Option<String>,
    pub signer: Option<String>,
    /// True when `signer` is none and the package is not from the plugin
    /// list; the sheet then shows [`UNSIGNED_LINE`].
    pub unsigned: bool,
    /// Where the package came from; file names and paths cleaned like
    /// plugin text.
    pub source: InstallSource,
    /// For an index install, the source reference the package is published
    /// at, cleaned; `None` for every other source.
    pub listed: Option<String>,
    /// Present when this install replaces an installed plugin with the
    /// same id; the sheet shows [`replaces_line`].
    pub replaces: Option<Replaces>,
    /// Present on an update: what changed since the accepted grant.
    pub update: Option<UpdateDiff>,
    /// True when this is the review of a folder plugin whose manifest
    /// changed: the sheet asks to allow the changes ([`REVIEW_LINE`],
    /// [`review_confirmation`]) instead of to install. Set only by the
    /// host that staged the review, never from anything the page sends.
    pub review: bool,
    /// For a review: the one sentence that says why, in Hew's words
    /// ([`review_line`]). The sheet and [`consent_summary`] both show it,
    /// so the two never differ. `None` outside a review.
    pub review_line: Option<String>,
}

/// Characters [`clean_text`] removes, as inclusive code point ranges:
/// format and invisible characters, bidirectional controls, fillers that
/// render as blank, and tag characters.
pub const CLEAN_TEXT_REMOVED: &[(u32, u32)] = &[
    (0x00AD, 0x00AD),
    (0x034F, 0x034F),
    (0x0600, 0x0605),
    (0x061C, 0x061C),
    (0x06DD, 0x06DD),
    (0x070F, 0x070F),
    (0x08E2, 0x08E2),
    (0x115F, 0x1160),
    (0x17B4, 0x17B5),
    (0x180B, 0x180F),
    (0x200B, 0x200F),
    (0x202A, 0x202E),
    (0x2060, 0x206F),
    (0x2800, 0x2800),
    (0x3164, 0x3164),
    (0xFE00, 0xFE0F),
    (0xFEFF, 0xFEFF),
    (0xFFA0, 0xFFA0),
    (0xFFF0, 0xFFFB),
    (0x1D173, 0x1D17A),
    (0xE0000, 0xE0FFF),
];

/// Combining marks, as inclusive ranges; [`clean_text`] keeps at most
/// [`MAX_COMBINING_RUN`] in a row.
pub const CLEAN_TEXT_COMBINING: &[(u32, u32)] = &[
    (0x0300, 0x036F),
    (0x1AB0, 0x1AFF),
    (0x1DC0, 0x1DFF),
    (0x20D0, 0x20FF),
    (0xFE20, 0xFE2F),
];

/// Most combining marks [`clean_text`] keeps in a row.
pub const MAX_COMBINING_RUN: usize = 2;

fn in_ranges(c: char, ranges: &[(u32, u32)]) -> bool {
    let c = c as u32;
    ranges.iter().any(|&(lo, hi)| (lo..=hi).contains(&c))
}

/// Cleans text a plugin wrote before Hew shows it, so it cannot pass for
/// Hew's own text or hide part of itself. The rules, in order, per
/// character (a TypeScript mirror follows them exactly; the cases in
/// `tests/fixtures/clean_text.json` are shared):
///
/// 1. A character for which Rust's `char::is_whitespace` is true (the
///    Unicode White_Space property: space, tab, the line breaks, U+0085,
///    U+00A0, U+1680, U+2000 to U+200A, U+2028, U+2029, U+202F, U+205F,
///    U+3000) starts or continues a run of whitespace. A run becomes one
///    U+0020 space, and only between two kept characters: leading and
///    trailing runs vanish.
/// 2. Any other character for which `char::is_control` is true (general
///    category Cc) is removed.
/// 3. A character in [`CLEAN_TEXT_REMOVED`] is removed.
/// 4. A character in [`CLEAN_TEXT_COMBINING`] is kept only while fewer
///    than [`MAX_COMBINING_RUN`] combining marks directly precede it among
///    the kept characters; the rest of the run is dropped. Whitespace ends
///    a run; a removed character does not.
/// 5. Everything else is kept.
///
/// Then, if more than `max_chars` characters (Unicode scalar values)
/// remain, the first `max_chars - 1` are kept, trailing U+0020 spaces are
/// trimmed, and `…` (U+2026) is appended. A `max_chars` of 0 gives "".
pub fn clean_text(text: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max_chars.saturating_mul(4)));
    let mut space = false;
    let mut combining = 0usize;
    for c in text.chars() {
        if c.is_whitespace() {
            space = true;
            combining = 0;
            continue;
        }
        if c.is_control() || in_ranges(c, CLEAN_TEXT_REMOVED) {
            continue;
        }
        let is_mark = in_ranges(c, CLEAN_TEXT_COMBINING);
        if is_mark && combining >= MAX_COMBINING_RUN {
            continue;
        }
        if space && !out.is_empty() {
            out.push(' ');
        }
        space = false;
        combining = if is_mark { combining + 1 } else { 0 };
        out.push(c);
    }
    if max_chars == 0 {
        return String::new();
    }
    if out.chars().count() > max_chars {
        let mut cut: String = out.chars().take(max_chars - 1).collect();
        while cut.ends_with(' ') {
            cut.pop();
        }
        cut.push('…');
        out = cut;
    }
    out
}

/// The most characters of a path, or other value from outside Hew, a
/// native confirmation shows on its line.
pub const MAX_VALUE_LINE_CHARS: usize = 160;

/// `text` as a value line for a plain-text confirmation: cleaned
/// ([`clean_text`]: no control, direction-changing or line-breaking
/// characters, so it stays one line), and when longer than `max_chars`
/// cut in the middle with `…`, so both ends stay readable. A caller puts
/// it on a line of its own after a fixed label line, never inside one of
/// Hew's sentences or quotes.
pub fn value_line(text: &str, max_chars: usize) -> String {
    let clean = clean_text(text, usize::MAX);
    let chars: Vec<char> = clean.chars().collect();
    if chars.len() <= max_chars || max_chars == 0 {
        return if max_chars == 0 { String::new() } else { clean };
    }
    let keep = max_chars - 1;
    let head = keep.div_ceil(2);
    let tail = keep - head;
    let mut out: String = chars[..head]
        .iter()
        .collect::<String>()
        .trim_end()
        .to_string();
    out.push('…');
    out.push_str(
        chars[chars.len() - tail..]
            .iter()
            .collect::<String>()
            .trim_start(),
    );
    out
}

/// The plugin's id as the second line of a native confirmation, after the
/// name: Hew's own line, so a name the plugin chose cannot pass for an id.
fn id_line(id: &str) -> String {
    format!("ID: {}\n", value_line(id, MAX_VALUE_LINE_CHARS))
}

/// The English form of a localizable manifest string: the plain text, the
/// `en` text (else the first locale's), or, for a catalog key, the first
/// message the package's catalogs hold for it. `catalogs` is the chain
/// `["en", default]` in order; a key no catalog answers gives `fallback`.
pub fn english(
    text: &LocalizableString,
    catalogs: &[BTreeMap<String, String>],
    fallback: &str,
) -> String {
    match text {
        LocalizableString::Plain(s) => s.clone(),
        LocalizableString::ByLocale(map) => map
            .get("en")
            .or_else(|| map.values().next())
            .cloned()
            .unwrap_or_else(|| fallback.to_string()),
        LocalizableString::Key { key } => catalogs
            .iter()
            .find_map(|c| c.get(key))
            .cloned()
            .unwrap_or_else(|| fallback.to_string()),
    }
}

/// The name the consent sheet shows: the manifest's English name, cleaned
/// and capped at [`MAX_NAME_CHARS`]; the plugin id when the name is a
/// catalog key no catalog answers, or cleans to nothing.
pub fn display_name(manifest: &Manifest) -> String {
    display_name_in(manifest, &[])
}

/// [`display_name`] with the package's `["en", default]` catalogs.
pub fn display_name_in(manifest: &Manifest, catalogs: &[BTreeMap<String, String>]) -> String {
    let name = clean_text(&english(&manifest.name, catalogs, ""), MAX_NAME_CHARS);
    if name.is_empty() {
        manifest.id.clone()
    } else {
        name
    }
}

/// Hew's English copy for one permission.
pub fn permission_line(p: &PermissionName) -> PermissionLine {
    let text = match p.split() {
        ("model.read", None) => {
            "Read the model: every object, component, material, tag, and attribute".to_string()
        }
        ("model.write", None) => {
            "Change the model: draw, move, delete, and edit geometry".to_string()
        }
        ("attributes.write", None) => {
            "Store its own data on parts, materials, and the document".to_string()
        }
        ("attributes.write", Some(ns)) => format!("Store data under the \"{ns}\" namespace"),
        ("view", None) => {
            "Change the selection, hide and show parts, and move the camera".to_string()
        }
        ("documents.save", None) => "Save, export, and import files".to_string(),
        ("documents.discard", None) => "Close or revert documents".to_string(),
        ("documents.other", None) => {
            "Act on every open document, not only the current one".to_string()
        }
        ("files", None) => "Ask you to pick files, and save files you choose".to_string(),
        ("clipboard", None) => "Read and write the clipboard".to_string(),
        ("library", None) => "Add to and change your Library".to_string(),
        ("network", Some(host)) => format!("Connect to {host} (checked by Hew)"),
        // A manifest obtained through `plugin_manifest::parse` holds only
        // the names above; anything else is shown as itself.
        (other, _) => clean_text(other, MAX_REASON_CHARS),
    };
    PermissionLine {
        name: p.as_str().to_string(),
        text,
    }
}

/// The hosts of every `network:` permission, required first, in manifest
/// order.
fn network_hosts<'a>(all: impl Iterator<Item = &'a PermissionName>) -> Vec<&'a str> {
    let mut hosts = Vec::new();
    for p in all {
        if let ("network", Some(host)) = p.split()
            && !hosts.contains(&host)
        {
            hosts.push(host);
        }
    }
    hosts
}

/// Most hosts a warning names before "and N more".
pub const MAX_WARNING_HOSTS: usize = 5;
/// Most permission lines a summary lists before "…and N more".
pub const MAX_SUMMARY_LINES: usize = 12;

/// Hew's warnings about a set of permissions: when `model.read` and any
/// `network:` permission are both in it, "Can send what it reads from
/// your model to <hosts>."; when `files` and any `network:`, "Can send
/// files you choose to <hosts>.". Hosts are listed in order, the first
/// [`MAX_WARNING_HOSTS`] by name and the rest as ", and N more".
pub fn permission_warnings(permissions: &[PermissionName]) -> Vec<String> {
    let hosts = network_hosts(permissions.iter());
    if hosts.is_empty() {
        return Vec::new();
    }
    let mut named = hosts
        .iter()
        .take(MAX_WARNING_HOSTS)
        .copied()
        .collect::<Vec<_>>()
        .join(", ");
    if hosts.len() > MAX_WARNING_HOSTS {
        named.push_str(&format!(", and {} more", hosts.len() - MAX_WARNING_HOSTS));
    }
    let has = |name: &str| permissions.iter().any(|p| p.as_str() == name);
    let mut warnings = Vec::new();
    if has("model.read") {
        warnings.push(format!(
            "Can send what it reads from your model to {named}."
        ));
    }
    if has("files") {
        warnings.push(format!("Can send files you choose to {named}."));
    }
    warnings
}

/// Whether `range` admits `running`, with the one pre-release rule every
/// host follows. A preview build of X.Y.Z counts as X.Y.Z: the range is
/// checked against the running version with its pre-release and build
/// metadata stripped (`1.5.0-pre.2.dev.3.gab12ef34` satisfies `>=1.5.0`). Under
/// strict semver no pre-release satisfies `>=1.5.0`, so no plugin could ever
/// target the build that first carries an API. A range that names a
/// pre-release of the running X.Y.Z itself (`>=1.5.0-pre.3`) is honored as
/// written, so an earlier preview of the same release does not pass it.
pub fn hew_range_ok(range: &semver::VersionReq, running: &semver::Version) -> bool {
    if range.matches(running) {
        return true;
    }
    if running.pre.is_empty() && running.build.is_empty() {
        return false;
    }
    // A comparator that names a pre-release of this very X.Y.Z asked for a
    // particular preview: strict matching above already answered it.
    let names_this_preview = range.comparators.iter().any(|c| {
        !c.pre.is_empty()
            && c.major == running.major
            && c.minor == Some(running.minor)
            && c.patch == Some(running.patch)
    });
    if names_this_preview {
        return false;
    }
    let mut release = running.clone();
    release.pre = semver::Prerelease::EMPTY;
    release.build = semver::BuildMetadata::EMPTY;
    range.matches(&release)
}

/// Whether `manifest.hew` admits `running` ([`hew_range_ok`]). No range
/// admits every version.
pub fn hew_version_ok(manifest: &Manifest, running: &semver::Version) -> bool {
    manifest
        .hew
        .as_ref()
        .is_none_or(|range| hew_range_ok(range, running))
}

/// The fixed line for a replacement: Hew cannot tell whether the new
/// package comes from whoever made the installed one.
pub fn replaces_line(replaces: &Replaces) -> String {
    format!(
        "Replaces:\n{} v{}\nHew cannot check it is the same author.",
        value_line(&replaces.name, MAX_NAME_CHARS),
        replaces.version
    )
}

/// Whether the install replaces the same version that is installed: a
/// reinstall, not an update.
pub fn is_reinstall(payload: &ConsentPayload) -> bool {
    payload
        .replaces
        .as_ref()
        .is_some_and(|r| r.version == payload.version)
}

/// The fixed line for a reinstall of the installed version, in place of
/// [`replaces_line`].
pub fn reinstall_line(version: &str) -> String {
    format!("Replaces the installed copy of v{version}.")
}

/// The title and accept label of the confirmation before an install: a
/// fresh install, an update, or a reinstall of the installed version
/// ([`is_reinstall`]). Hew's own words; nothing from the package.
pub fn install_confirmation(payload: &ConsentPayload) -> (&'static str, &'static str) {
    if is_reinstall(payload) {
        ("Install this plugin again?", "Install")
    } else if payload.replaces.is_some() {
        ("Update this plugin?", "Update")
    } else {
        ("Install this plugin?", "Install")
    }
}

fn cleaned_source(source: &InstallSource) -> InstallSource {
    match source {
        InstallSource::File { name } => InstallSource::File {
            name: clean_text(name, MAX_SOURCE_CHARS),
        },
        // A path keeps both ends: the folder's own name is at the end.
        InstallSource::Dir { path } => InstallSource::Dir {
            path: value_line(path, MAX_SOURCE_CHARS),
        },
        other => other.clone(),
    }
}

/// The consent payload for installing `manifest` from `source`.
///
/// Warnings are [`permission_warnings`] of `permissions` and
/// `optionalPermissions` together.
///
/// `previous` is the installed record of the same id and
/// `previous_manifest` its stored `hew-plugin.json`. With `previous`,
/// `replaces` and `update` are set: `added` is every permission not in the
/// accepted grant, `new_optional` every optional permission the previous
/// manifest did not declare (all of them when it is not given), and
/// `startup_newly` is `on_startup` declared now and not before.
pub fn consent(
    manifest: &Manifest,
    source: &InstallSource,
    previous: Option<&Installed>,
    previous_manifest: Option<&Manifest>,
    signer: Option<&str>,
) -> ConsentPayload {
    consent_in(manifest, source, previous, previous_manifest, signer, &[])
}

/// [`consent`] with the package's `["en", default]` catalogs, so a
/// `{ "$t": key }` name or activation reason shows its English text
/// ([`crate::package::english_catalogs`]).
pub fn consent_in(
    manifest: &Manifest,
    source: &InstallSource,
    previous: Option<&Installed>,
    previous_manifest: Option<&Manifest>,
    signer: Option<&str>,
    catalogs: &[BTreeMap<String, String>],
) -> ConsentPayload {
    let permissions: Vec<PermissionLine> =
        manifest.permissions.iter().map(permission_line).collect();
    let optional: Vec<PermissionLine> = manifest
        .optional_permissions
        .iter()
        .map(permission_line)
        .collect();
    let declared: Vec<PermissionName> = manifest
        .permissions
        .iter()
        .chain(&manifest.optional_permissions)
        .cloned()
        .collect();
    let warnings = permission_warnings(&declared);
    let on_startup = manifest.activation.contains(&Activation::OnStartup);
    let activation_reason = manifest
        .activation_reason
        .as_ref()
        .map(|r| clean_text(&english(r, catalogs, ""), MAX_REASON_CHARS))
        .filter(|r| !r.is_empty());

    let replaces = previous.map(|p| Replaces {
        name: previous_manifest
            .map(display_name)
            .unwrap_or_else(|| p.id.clone()),
        version: p.version.to_string(),
    });
    let update = previous.map(|p| {
        let was_startup =
            previous_manifest.is_some_and(|m| m.activation.contains(&Activation::OnStartup));
        let removed = match previous_manifest {
            Some(m) => m
                .permissions
                .iter()
                .filter(|n| !manifest.permissions.contains(n))
                .map(permission_line)
                .collect(),
            None => p
                .grant
                .iter()
                .filter(|n| !manifest.permissions.contains(n))
                .map(permission_line)
                .collect(),
        };
        let removed_optional = previous_manifest
            .map(|m| {
                m.optional_permissions
                    .iter()
                    .filter(|n| !manifest.optional_permissions.contains(n))
                    .map(permission_line)
                    .collect()
            })
            .unwrap_or_default();
        UpdateDiff {
            added: manifest
                .permissions
                .iter()
                .filter(|n| !p.grant.contains(n))
                .map(permission_line)
                .collect(),
            new_optional: manifest
                .optional_permissions
                .iter()
                .filter(|n| previous_manifest.is_none_or(|m| !m.optional_permissions.contains(n)))
                .map(permission_line)
                .collect(),
            removed,
            removed_optional,
            startup_newly: on_startup && !was_startup,
            from_version: p.version.to_string(),
        }
    });

    let signer = signer
        .map(|s| clean_text(s, MAX_NAME_CHARS))
        .filter(|s| !s.is_empty());
    let listed = match source {
        InstallSource::Index { url, .. } => Some(clean_text(url, MAX_SOURCE_CHARS)),
        _ => None,
    };
    ConsentPayload {
        id: manifest.id.clone(),
        name: display_name_in(manifest, catalogs),
        version: manifest.version.to_string(),
        permissions,
        optional,
        warnings,
        on_startup,
        shows_windows: shows_windows(manifest),
        activation_reason,
        unsigned: signer.is_none() && listed.is_none(),
        signer,
        source: cleaned_source(source),
        listed,
        replaces,
        update,
        review: false,
        review_line: None,
    }
}

/// The fixed line for a folder install, whose files are read in place.
pub const FOLDER_LINE: &str = "The files in this folder can change after you install.";

/// The fixed line an uninstall of a folder plugin adds: only Hew's copy
/// goes.
pub const FOLDER_KEPT_LINE: &str = "Your folder and its files are left as they are.";

/// The fixed line for the review of a folder plugin whose manifest
/// changed, in place of the replacement line.
pub const REVIEW_LINE: &str = "This plugin's folder now asks for different permissions.";

/// The sentence that says why a folder plugin waits for review, from the
/// reason its record carries (`needs_consent_reason`; `None` for a record
/// that carries none, which reads as the permissions line). `clash` is, for
/// `command_name_taken`, the command's namespaced name and the display
/// name of the plugin that already has it; each follows the sentence on a
/// line of its own after a fixed label line ([`value_line`]), never inside
/// the sentence or in quotes, so plugin text cannot pass for Hew's.
pub fn review_line(reason: Option<&str>, clash: Option<(&str, &str)>) -> String {
    match reason {
        Some("startup_added") => "This plugin now starts with Hew.".to_string(),
        Some("consent_text_changed") => "This plugin's name or description changed.".to_string(),
        Some("authority_changed") => {
            "A command in this plugin now needs different permission.".to_string()
        }
        Some("command_name_taken") => match clash {
            Some((command, other)) => format!(
                "A command in this plugin has the same name as one in another plugin.\nCommand:\n{}\nOther plugin:\n{}",
                value_line(command, MAX_NAME_CHARS * 2),
                value_line(other, MAX_NAME_CHARS)
            ),
            None => {
                "A command in this plugin has the same name as one in another plugin.".to_string()
            }
        },
        Some("id_changed") => "This plugin's folder now names a different plugin.".to_string(),
        Some("manifest_unreadable") => "This plugin's hew-plugin.json can't be read.".to_string(),
        Some("requirements_unmet") => {
            "This plugin now needs a Hew version or other plugins that aren't here.".to_string()
        }
        _ => REVIEW_LINE.to_string(),
    }
}

/// The title and accept label of the confirmation before a review's
/// changes are allowed. Hew's own words; nothing from the folder.
pub fn review_confirmation() -> (&'static str, &'static str) {
    ("Allow this plugin's changes?", "Allow")
}

/// Appends `heading` and one bullet per line, at most
/// [`MAX_SUMMARY_LINES`] then "…and N more"; nothing for no lines.
fn push_list(out: &mut String, heading: &str, lines: &[&str]) {
    if lines.is_empty() {
        return;
    }
    out.push_str(&format!("\n{heading}\n"));
    for line in lines.iter().take(MAX_SUMMARY_LINES) {
        out.push_str(&format!("• {line}\n"));
    }
    if lines.len() > MAX_SUMMARY_LINES {
        out.push_str(&format!("…and {} more\n", lines.len() - MAX_SUMMARY_LINES));
    }
}

fn push_warnings(out: &mut String, warnings: &[String]) {
    if warnings.is_empty() {
        return;
    }
    out.push('\n');
    for w in warnings {
        out.push_str(&format!("⚠ {w}\n"));
    }
}

fn texts(lines: &[PermissionLine]) -> Vec<&str> {
    lines.iter().map(|l| l.text.as_str()).collect()
}

/// The payload as plain text, for a confirmation a host builds itself (the
/// desktop's native dialog) from the payload it holds rather than from
/// anything the page sends. It carries what the consent sheet shows, in
/// this order: name and version; the plugin's id ([`id_line`]); the source
/// line; for a folder,
/// [`FOLDER_LINE`]; [`UNSIGNED_LINE`], or for a plugin from the plugin list
/// the line that says so and where it is published; the replacement line
/// ([`reinstall_line`] for the installed version again, [`REVIEW_LINE`]
/// for a review); the warnings; on an update, "New since vX:" with the
/// added and newly optional permissions, then "No longer asks for:" with
/// the removed ones; "Starts with Hew." (or "Now starts with Hew." when the
/// update adds it); [`WINDOWS_LINE`] for a manifest with a window; "It can:" with the permissions; "May ask for later:"
/// with the optional ones; and last the plugin's own words under "The
/// plugin says:". Each list shows at most [`MAX_SUMMARY_LINES`] lines.
pub fn consent_summary(payload: &ConsentPayload) -> String {
    let mut out = format!("{} {}\n", payload.name, payload.version);
    out.push_str(&id_line(&payload.id));
    match &payload.source {
        InstallSource::File { name } => out.push_str(&format!(
            "From file:\n{}\n",
            value_line(name, MAX_VALUE_LINE_CHARS)
        )),
        InstallSource::Dir { path } => {
            out.push_str(&format!(
                "Developer folder:\n{}\n",
                value_line(path, MAX_VALUE_LINE_CHARS)
            ));
            out.push_str(FOLDER_LINE);
            out.push('\n');
        }
        _ => {}
    }
    if let Some(reference) = &payload.listed {
        push_listed_line(&mut out, reference);
    }
    if payload.unsigned {
        out.push_str(UNSIGNED_LINE);
        out.push('\n');
    }
    if payload.review {
        out.push_str(payload.review_line.as_deref().unwrap_or(REVIEW_LINE));
        out.push('\n');
        // A review of a new name says what it was called, so a rename to
        // look like another plugin is plain.
        if let Some(r) = payload.replaces.as_ref().filter(|r| r.name != payload.name) {
            out.push_str(&format!(
                "It was named:\n{}\n",
                value_line(&r.name, MAX_NAME_CHARS)
            ));
        }
    } else if let Some(r) = &payload.replaces {
        if is_reinstall(payload) {
            out.push_str(&reinstall_line(&payload.version));
        } else {
            out.push_str(&replaces_line(r));
        }
        out.push('\n');
    }
    push_warnings(&mut out, &payload.warnings);
    if let Some(update) = &payload.update {
        let mut new: Vec<&str> = texts(&update.added);
        new.extend(texts(&update.new_optional));
        push_list(
            &mut out,
            &format!("New since v{}:", update.from_version),
            &new,
        );
        let mut gone: Vec<&str> = texts(&update.removed);
        gone.extend(texts(&update.removed_optional));
        push_list(&mut out, "No longer asks for:", &gone);
    }
    if payload.on_startup {
        let newly = payload.update.as_ref().is_some_and(|u| u.startup_newly);
        out.push_str(if newly {
            "\nNow starts with Hew.\n"
        } else {
            "\nStarts with Hew.\n"
        });
    }
    push_windows_line(&mut out, payload.shows_windows);
    // A review lists what changed above, so the full list would say the
    // new permissions twice: it lists only what the plugin keeps.
    let changes = payload.update.as_ref().filter(|_| payload.review);
    let unchanged = |lines: &[PermissionLine], new: &[PermissionLine]| -> Vec<String> {
        lines
            .iter()
            .filter(|l| !new.iter().any(|n| n.name == l.name))
            .map(|l| l.text.clone())
            .collect()
    };
    match changes {
        Some(update) => {
            let keeps = unchanged(&payload.permissions, &update.added);
            let keeps: Vec<&str> = keeps.iter().map(String::as_str).collect();
            push_list(&mut out, "It keeps:", &keeps);
            let later = unchanged(&payload.optional, &update.new_optional);
            let later: Vec<&str> = later.iter().map(String::as_str).collect();
            push_list(&mut out, "May ask for later:", &later);
        }
        None => {
            push_list(&mut out, "It can:", &texts(&payload.permissions));
            push_list(&mut out, "May ask for later:", &texts(&payload.optional));
        }
    }
    if let Some(reason) = &payload.activation_reason {
        out.push_str(&format!("\nThe plugin says:\n{reason}\n"));
    }
    out
}

/// What a rollback brings back, as plain text for a confirmation the host
/// builds itself: "NAME vCURRENT goes back to vPREVIOUS.", the warnings of
/// the previous manifest ([`permission_warnings`] of its permissions and
/// optional permissions, as [`consent`] computes them), [`WINDOWS_LINE`]
/// when it declares a window, then "It will be
/// able to:" with one line of Hew's copy per permission the previous
/// record holds (its grant, then its optional grants), at most
/// [`MAX_SUMMARY_LINES`]. The name is the previous manifest's, cleaned.
pub fn rollback_summary(
    current: &Installed,
    previous: &Installed,
    previous_manifest: &Manifest,
) -> String {
    let mut out = format!(
        "{}\n{}Goes back from v{} to v{}.\n",
        value_line(&display_name(previous_manifest), MAX_NAME_CHARS),
        id_line(&current.id),
        current.version,
        previous.version
    );
    let declared: Vec<PermissionName> = previous_manifest
        .permissions
        .iter()
        .chain(&previous_manifest.optional_permissions)
        .cloned()
        .collect();
    push_warnings(&mut out, &permission_warnings(&declared));
    push_windows_line(&mut out, shows_windows(previous_manifest));
    let lines: Vec<String> = previous
        .grant
        .iter()
        .chain(&previous.optional_granted)
        .map(|p| clean_text(&permission_line(p).text, MAX_REASON_CHARS))
        .collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    push_list(&mut out, "It will be able to:", &lines);
    out
}

/// A grant being widened, as plain text for the host's own confirmation:
/// `id` (the plugin's id, on the second line), `name_version` (the host
/// passes the plugin's cleaned name and version), then "It will also be
/// able to:" with a line per permission in `added`
/// (at most [`MAX_SUMMARY_LINES`]), then the warnings the `resulting`
/// grant triggers ([`permission_warnings`]).
pub fn grant_change_summary(
    id: &str,
    name_version: &str,
    added: &[PermissionName],
    resulting: &[PermissionName],
) -> String {
    let mut out = format!("{}\n", clean_text(name_version, MAX_REASON_CHARS));
    out.push_str(&id_line(id));
    let lines: Vec<String> = added.iter().map(|p| permission_line(p).text).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    push_list(&mut out, "It will also be able to:", &lines);
    push_warnings(&mut out, &permission_warnings(resulting));
    out
}

/// The installed plugin as one line: its cleaned name and version.
fn name_version(installed: &Installed, manifest: &Manifest) -> String {
    format!("{} {}", display_name(manifest), installed.version)
}

/// What uninstalling removes, as plain text for the host's own
/// confirmation: the plugin's cleaned name and version, then Hew's line
/// about what goes with it, and for a plugin read from a folder that the
/// folder itself is not touched.
pub fn uninstall_summary(installed: &Installed, manifest: &Manifest) -> String {
    let mut out = format!(
        "{}\n{}Removes the plugin, its earlier version, and everything it saved.\n",
        name_version(installed, manifest),
        id_line(&installed.id)
    );
    if matches!(installed.source, InstallSource::Dir { .. }) {
        out.push_str(FOLDER_KEPT_LINE);
        out.push('\n');
    }
    out
}

/// What turning a plugin on allows, as plain text for the host's own
/// confirmation: the cleaned name and version; for a plugin from the plugin
/// list the line that says so, else [`UNSIGNED_LINE`] when no signer is
/// recorded; the warnings of what it holds; "Starts with Hew."
/// when its manifest asks to; [`WINDOWS_LINE`] when it declares a window;
/// then "It can:" with a line per permission
/// the record holds (its grant, then its optional grants), at most
/// [`MAX_SUMMARY_LINES`].
pub fn enable_summary(installed: &Installed, manifest: &Manifest) -> String {
    let mut out = format!(
        "{}\n{}",
        name_version(installed, manifest),
        id_line(&installed.id)
    );
    match &installed.source {
        InstallSource::Index { url, .. } => push_listed_line(&mut out, url),
        _ if installed.signer.is_none() => {
            out.push_str(UNSIGNED_LINE);
            out.push('\n');
        }
        _ => {}
    }
    let held: Vec<PermissionName> = installed
        .grant
        .iter()
        .chain(&installed.optional_granted)
        .cloned()
        .collect();
    push_warnings(&mut out, &permission_warnings(&held));
    if manifest.activation.contains(&Activation::OnStartup) {
        out.push_str("\nStarts with Hew.\n");
    }
    push_windows_line(&mut out, shows_windows(manifest));
    let lines: Vec<String> = held.iter().map(|p| permission_line(p).text).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    push_list(&mut out, "It can:", &lines);
    out
}
