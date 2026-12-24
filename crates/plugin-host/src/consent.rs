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
use std::borrow::Cow;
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

/// The warning code for a manifest that declares a window: such a window
/// may be able to send what the plugin reads. It says only that the window
/// is declared; the app and the shell decide by build whether and how to
/// word it.
pub const WINDOW_SEND_CODE: &str = "window_can_send";

/// The sentence a native confirmation words for [`WINDOW_SEND_CODE`].
const WINDOW_SEND_LINE: &str = "This plugin opens a window. A plugin's window may be able to send what the plugin reads to the internet without asking you.";

/// The fixed line for a plugin from the plugin list, in place of
/// [`UNSIGNED_LINE`]; the source reference follows on its own line.
const LISTED_LINE: &str = "From the Hew plugin list. Published at:";

/// Where a native confirmation's words come from: each of Hew's sentences
/// is asked for by code, with the values its places take. The builders
/// ending `_in` take one; the others speak [`English`].
pub trait Words {
    /// The sentence coded `code`, its `{name}` places filled from `args`.
    fn say(&self, code: &str, args: &[(&str, &str)]) -> String;
    /// The line that says `count` more lines were left out of a list.
    fn more(&self, count: usize) -> String;
}

/// Hew's own English.
pub struct English;

impl Words for English {
    fn say(&self, code: &str, args: &[(&str, &str)]) -> String {
        match english_template(code) {
            Some(template) => fill(template, args),
            None => code.to_string(),
        }
    }

    fn more(&self, count: usize) -> String {
        format!("…and {count} more")
    }
}

/// `template` with each `{name}` that `args` holds replaced, in one pass: a
/// value that itself contains braces stays as it is.
pub fn fill(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        rest = &rest[open..];
        let found = args.iter().find_map(|(name, value)| {
            rest[1..]
                .strip_prefix(name)
                .and_then(|after| after.strip_prefix('}'))
                .map(|after| (after, value))
        });
        match found {
            Some((after, value)) => {
                out.push_str(value);
                rest = after;
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The English sentence for `code`, for those the builders here use.
pub fn english_template(code: &str) -> Option<&'static str> {
    Some(match code {
        "title.install" => "Install this plugin?",
        "title.install_again" => "Install this plugin again?",
        "title.update" => "Update this plugin?",
        "title.review" => "Allow this plugin's changes?",
        "accept.install" => "Install",
        "accept.update" => "Update",
        "accept.allow" => "Allow",
        "unsigned" => UNSIGNED_LINE,
        "shows_windows" => WINDOWS_LINE,
        "warning.window_can_send" => WINDOW_SEND_LINE,
        "listed_at" => LISTED_LINE,
        "folder_can_change" => FOLDER_LINE,
        "folder_kept" => FOLDER_KEPT_LINE,
        "replaces" => "Replaces:\n{name} v{version}\nHew cannot check it is the same author.",
        "reinstall" => "Replaces the installed copy of v{version}.",
        "review_permissions" => REVIEW_LINE,
        "review_startup_added" => "This plugin now starts with Hew.",
        "review_consent_text_changed" => "This plugin's name or description changed.",
        "review_authority_changed" => "A command in this plugin now needs different permission.",
        "review_command_name_taken" => {
            "A command in this plugin has the same name as one in another plugin."
        }
        "review_command_name_taken_clash" => {
            "A command in this plugin has the same name as one in another plugin.\nCommand:\n{command}\nOther plugin:\n{other}"
        }
        "review_id_changed" => "This plugin's folder now names a different plugin.",
        "review_manifest_unreadable" => "This plugin's hew-plugin.json can't be read.",
        "review_requirements_unmet" => {
            "This plugin now needs a Hew version or other plugins that aren't here."
        }
        "permission.model.read" => {
            "Read the model: every object, component, material, tag, and attribute"
        }
        "permission.model.write" => "Change the model: draw, move, delete, and edit geometry",
        "permission.attributes.write" => "Store its own data on parts, materials, and the document",
        "permission.attributes.write.namespace" => "Store data under the \"{namespace}\" namespace",
        "permission.view" => "Change the selection, hide and show parts, and move the camera",
        "permission.documents.save" => "Save, export, and import files",
        "permission.documents.discard" => "Close or revert documents",
        "permission.documents.other" => "Act on every open document, not only the current one",
        "permission.files" => "Ask you to pick files, and save files you choose",
        "permission.clipboard" => "Read and write the clipboard",
        "permission.library" => "Add to and change your Library",
        "summary.id" => "ID: {id}",
        "summary.from_file" => "From file:\n{file}",
        "summary.dev_folder" => "Developer folder:\n{folder}",
        "summary.was_named" => "It was named:\n{name}",
        "summary.new_since" => "New since v{version}:",
        "summary.no_longer" => "No longer asks for:",
        "summary.starts" => "Starts with Hew.",
        "summary.now_starts" => "Now starts with Hew.",
        "summary.it_can" => "It can:",
        "summary.keeps" => "It keeps:",
        "summary.later" => "May ask for later:",
        "summary.plugin_says" => "The plugin says:\n{reason}",
        "summary.goes_back" => "Goes back from v{from} to v{to}.",
        "summary.goes_forward" => "Updates from v{from} to v{to}.",
        "summary.will_be_able" => "It will be able to:",
        "summary.also_able" => "It will also be able to:",
        "summary.removes" => "Removes the plugin, its earlier version, and everything it saved.",
        "summary.turned_off" => "These plugins need it and will be turned off:",
        _ => return None,
    })
}

/// The sentence and values for the permission the manifest names `name`;
/// `None` for a name Hew has no words for.
fn permission_code(name: &str) -> Option<(String, Vec<(&'static str, &str)>)> {
    if let Some(namespace) = name.strip_prefix("attributes.write:") {
        return Some((
            "permission.attributes.write.namespace".to_string(),
            vec![("namespace", namespace)],
        ));
    }
    let code = format!("permission.{name}");
    english_template(&code).map(|_| (code, Vec::new()))
}

/// Appends [`LISTED_LINE`] and `reference`.
fn push_listed_line(words: &dyn Words, out: &mut String, reference: &str) {
    out.push_str(&format!(
        "{}\n{}\n",
        words.say("listed_at", &[]),
        value_line(reference, MAX_VALUE_LINE_CHARS)
    ));
}

/// Appends [`WINDOWS_LINE`] when `manifest` declares a window.
fn push_windows_line(words: &dyn Words, out: &mut String, shows_windows: bool) {
    if shows_windows {
        out.push_str(&format!("\n{}\n", words.say("shows_windows", &[])));
    }
}

fn shows_windows(manifest: &Manifest) -> bool {
    !manifest.contributes.windows.is_empty()
}

/// The warning codes `manifest` gets: [`WINDOW_SEND_CODE`] when it declares
/// a window, whatever its permissions.
pub fn window_warnings(manifest: &Manifest) -> Vec<String> {
    if shows_windows(manifest) {
        vec![WINDOW_SEND_CODE.to_string()]
    } else {
        Vec::new()
    }
}

/// Appends the window warning, after a blank line.
pub fn push_window_send_line(words: &dyn Words, out: &mut String) {
    out.push_str(&format!(
        "\n{}\n",
        words.say("warning.window_can_send", &[])
    ));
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
    /// The installed version had no window and this one declares one.
    pub windows_newly: bool,
    pub from_version: String,
}

/// The lines consent shows in Hew's own words, by code. The app words each
/// from the code and its arguments; the permission lines are coded by the
/// permission's manifest name ([`PermissionLine::name`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsentCode {
    Unsigned,
    ShowsWindows,
    ListedAt,
    FolderCanChange,
    FolderKept,
    Replaces,
    Reinstall,
    ReviewPermissions,
    ReviewStartupAdded,
    ReviewConsentTextChanged,
    ReviewAuthorityChanged,
    ReviewCommandNameTaken,
    ReviewIdChanged,
    ReviewManifestUnreadable,
    ReviewRequirementsUnmet,
}

impl ConsentCode {
    pub fn name(self) -> &'static str {
        match self {
            ConsentCode::Unsigned => "unsigned",
            ConsentCode::ShowsWindows => "shows_windows",
            ConsentCode::ListedAt => "listed_at",
            ConsentCode::FolderCanChange => "folder_can_change",
            ConsentCode::FolderKept => "folder_kept",
            ConsentCode::Replaces => "replaces",
            ConsentCode::Reinstall => "reinstall",
            ConsentCode::ReviewPermissions => "review_permissions",
            ConsentCode::ReviewStartupAdded => "review_startup_added",
            ConsentCode::ReviewConsentTextChanged => "review_consent_text_changed",
            ConsentCode::ReviewAuthorityChanged => "review_authority_changed",
            ConsentCode::ReviewCommandNameTaken => "review_command_name_taken",
            ConsentCode::ReviewIdChanged => "review_id_changed",
            ConsentCode::ReviewManifestUnreadable => "review_manifest_unreadable",
            ConsentCode::ReviewRequirementsUnmet => "review_requirements_unmet",
        }
    }
}

impl serde::Serialize for ConsentCode {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

/// One of Hew's lines: a code and the values its message needs.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ConsentLine {
    pub code: ConsentCode,
    pub args: BTreeMap<&'static str, String>,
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
    /// Hew's warnings: [`WINDOW_SEND_CODE`] for a manifest that declares a
    /// window. No combination of permissions warns at present.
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
    /// For a review: why ([`review_line`]). The sheet and
    /// [`consent_summary`] both word it, from the same code. `None` outside
    /// a review.
    pub review_line: Option<ConsentLine>,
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

/// A canonical path as a person reads it. Windows answers
/// canonicalization in its verbatim form, `\\?\C:\...` or
/// `\\?\UNC\server\share\...`: those two lose the prefix. Every other
/// text, other verbatim forms (a volume GUID, say) included, is unchanged.
/// For display only: a record keeps the canonical form (the store's root
/// check compares it).
pub fn display_path(path: &str) -> Cow<'_, str> {
    let Some(rest) = path.strip_prefix(r"\\?\") else {
        return Cow::Borrowed(path);
    };
    if let Some(share) = rest.strip_prefix(r"UNC\") {
        return Cow::Owned(format!(r"\\{share}"));
    }
    match rest.as_bytes() {
        [drive, b':'] | [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic() => {
            Cow::Borrowed(rest)
        }
        _ => Cow::Borrowed(path),
    }
}

/// The plugin's id as the second line of a native confirmation, after the
/// name: Hew's own line, so a name the plugin chose cannot pass for an id.
fn id_line(words: &dyn Words, id: &str) -> String {
    let id = value_line(id, MAX_VALUE_LINE_CHARS);
    format!("{}\n", words.say("summary.id", &[("id", &id)]))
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
    let name = p.as_str().to_string();
    // A manifest obtained through `plugin_manifest::parse` holds only names
    // with words; anything else is shown as itself.
    let text = permission_words(&English, &name, &clean_text(&name, MAX_REASON_CHARS));
    PermissionLine { name, text }
}

/// `words`' line for the permission `name`, else `fallback`.
fn permission_words(words: &dyn Words, name: &str, fallback: &str) -> String {
    match permission_code(name) {
        Some((code, args)) => words.say(&code, &args),
        None => fallback.to_string(),
    }
}

/// Whether `p` is a `network:` permission. Hew has no such permission:
/// one an earlier build stored is never shown, offered or granted.
pub(crate) fn is_network(p: &PermissionName) -> bool {
    p.split().0 == "network"
}

/// Most permission lines a summary lists before "…and N more".
pub const MAX_SUMMARY_LINES: usize = 12;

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
    replaces_words(&English, replaces)
}

fn replaces_words(words: &dyn Words, replaces: &Replaces) -> String {
    let name = value_line(&replaces.name, MAX_NAME_CHARS);
    words.say(
        "replaces",
        &[("name", &name), ("version", &replaces.version)],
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
    English.say("reinstall", &[("version", version)])
}

/// The title and accept label of the confirmation before an install: a
/// fresh install, an update, or a reinstall of the installed version
/// ([`is_reinstall`]). Hew's own words; nothing from the package.
pub fn install_confirmation(payload: &ConsentPayload) -> (&'static str, &'static str) {
    let (title, accept) = install_codes(payload);
    (own_english(title), own_english(accept))
}

/// [`install_confirmation`] in `words`.
pub fn install_confirmation_in(words: &dyn Words, payload: &ConsentPayload) -> (String, String) {
    let (title, accept) = install_codes(payload);
    (words.say(title, &[]), words.say(accept, &[]))
}

fn install_codes(payload: &ConsentPayload) -> (&'static str, &'static str) {
    if is_reinstall(payload) {
        ("title.install_again", "accept.install")
    } else if payload.replaces.is_some() {
        ("title.update", "accept.update")
    } else {
        ("title.install", "accept.install")
    }
}

/// The English of a code this module names.
fn own_english(code: &'static str) -> &'static str {
    english_template(code).unwrap_or(code)
}

fn cleaned_source(source: &InstallSource) -> InstallSource {
    match source {
        InstallSource::File { name } => InstallSource::File {
            name: clean_text(name, MAX_SOURCE_CHARS),
        },
        // A path keeps both ends: the folder's own name is at the end.
        InstallSource::Dir { path } => InstallSource::Dir {
            path: value_line(&display_path(path), MAX_SOURCE_CHARS),
        },
        other => other.clone(),
    }
}

/// The consent payload for installing `manifest` from `source`.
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
            windows_newly: shows_windows(manifest)
                && previous_manifest.is_none_or(|m| !shows_windows(m)),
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
        warnings: window_warnings(manifest),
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

/// Why a folder plugin waits for review, from the reason its record carries
/// (`needs_consent_reason`; `None` for a record that carries none, which
/// reads as the permissions line). `clash` is, for `command_name_taken`,
/// the command's namespaced name and the display name of the plugin that
/// already has it, carried as the `command` and `other` arguments.
pub fn review_line(reason: Option<&str>, clash: Option<(&str, &str)>) -> ConsentLine {
    let mut args = BTreeMap::new();
    let code = match reason {
        Some("startup_added") => ConsentCode::ReviewStartupAdded,
        Some("consent_text_changed") => ConsentCode::ReviewConsentTextChanged,
        Some("authority_changed") => ConsentCode::ReviewAuthorityChanged,
        Some("command_name_taken") => {
            if let Some((command, other)) = clash {
                args.insert("command", value_line(command, MAX_NAME_CHARS * 2));
                args.insert("other", value_line(other, MAX_NAME_CHARS));
            }
            ConsentCode::ReviewCommandNameTaken
        }
        Some("id_changed") => ConsentCode::ReviewIdChanged,
        Some("manifest_unreadable") => ConsentCode::ReviewManifestUnreadable,
        Some("requirements_unmet") => ConsentCode::ReviewRequirementsUnmet,
        _ => ConsentCode::ReviewPermissions,
    };
    ConsentLine { code, args }
}

/// The native dialog's words for a review line. A clash's values each
/// follow the sentence on a line of their own after a fixed label line,
/// never inside the sentence or in quotes, so plugin text cannot pass for
/// Hew's.
fn review_words(words: &dyn Words, line: Option<&ConsentLine>) -> String {
    let code = line.map_or(ConsentCode::ReviewPermissions, |l| l.code);
    if code == ConsentCode::ReviewCommandNameTaken
        && let Some((command, other)) =
            line.and_then(|l| l.args.get("command").zip(l.args.get("other")))
    {
        return words.say(
            "review_command_name_taken_clash",
            &[("command", command), ("other", other)],
        );
    }
    words.say(code.name(), &[])
}

/// The title and accept label of the confirmation before a review's
/// changes are allowed. Hew's own words; nothing from the folder.
pub fn review_confirmation() -> (&'static str, &'static str) {
    (own_english("title.review"), own_english("accept.allow"))
}

/// [`review_confirmation`] in `words`.
pub fn review_confirmation_in(words: &dyn Words) -> (String, String) {
    (
        words.say("title.review", &[]),
        words.say("accept.allow", &[]),
    )
}

/// Appends `heading` and one bullet per line, at most
/// [`MAX_SUMMARY_LINES`] then "…and N more"; nothing for no lines.
fn push_list(words: &dyn Words, out: &mut String, heading: &str, lines: &[&str]) {
    if lines.is_empty() {
        return;
    }
    out.push_str(&format!("\n{heading}\n"));
    for line in lines.iter().take(MAX_SUMMARY_LINES) {
        out.push_str(&format!("• {line}\n"));
    }
    if lines.len() > MAX_SUMMARY_LINES {
        out.push_str(&words.more(lines.len() - MAX_SUMMARY_LINES));
        out.push('\n');
    }
}

fn texts(words: &dyn Words, lines: &[PermissionLine]) -> Vec<String> {
    lines
        .iter()
        .map(|l| permission_words(words, &l.name, &l.text))
        .collect()
}

/// [`push_list`] under the heading coded `heading`.
fn push_lines(words: &dyn Words, out: &mut String, heading: &str, lines: &[String]) {
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    push_list(words, out, &words.say(heading, &[]), &lines);
}

/// The payload as plain text, for a confirmation a host builds itself (the
/// desktop's native dialog) from the payload it holds rather than from
/// anything the page sends. It carries what the consent sheet shows, in
/// this order: name and version; the plugin's id ([`id_line`]); the source
/// line; for a folder,
/// [`FOLDER_LINE`]; [`UNSIGNED_LINE`], or for a plugin from the plugin list
/// the line that says so and where it is published; the replacement line
/// ([`reinstall_line`] for the installed version again, [`REVIEW_LINE`]
/// for a review); on an update, "New since vX:" with the
/// added and newly optional permissions, then "No longer asks for:" with
/// the removed ones; "Starts with Hew." (or "Now starts with Hew." when the
/// update adds it); [`WINDOWS_LINE`] for a manifest with a window; "It can:" with the permissions; "May ask for later:"
/// with the optional ones; and last the plugin's own words under "The
/// plugin says:". Each list shows at most [`MAX_SUMMARY_LINES`] lines.
pub fn consent_summary(payload: &ConsentPayload) -> String {
    consent_summary_in(&English, payload)
}

/// [`consent_summary`] in `words`.
pub fn consent_summary_in(words: &dyn Words, payload: &ConsentPayload) -> String {
    let mut out = format!("{} {}\n", payload.name, payload.version);
    out.push_str(&id_line(words, &payload.id));
    let line = |out: &mut String, text: String| {
        out.push_str(&text);
        out.push('\n');
    };
    match &payload.source {
        InstallSource::File { name } => {
            let file = value_line(name, MAX_VALUE_LINE_CHARS);
            line(&mut out, words.say("summary.from_file", &[("file", &file)]));
        }
        InstallSource::Dir { path } => {
            let folder = value_line(path, MAX_VALUE_LINE_CHARS);
            line(
                &mut out,
                words.say("summary.dev_folder", &[("folder", &folder)]),
            );
            line(&mut out, words.say("folder_can_change", &[]));
        }
        _ => {}
    }
    if let Some(reference) = &payload.listed {
        push_listed_line(words, &mut out, reference);
    }
    if payload.unsigned {
        line(&mut out, words.say("unsigned", &[]));
    }
    if payload.review {
        line(&mut out, review_words(words, payload.review_line.as_ref()));
        // A review of a new name says what it was called, so a rename to
        // look like another plugin is plain.
        if let Some(r) = payload.replaces.as_ref().filter(|r| r.name != payload.name) {
            let name = value_line(&r.name, MAX_NAME_CHARS);
            line(&mut out, words.say("summary.was_named", &[("name", &name)]));
        }
    } else if let Some(r) = &payload.replaces {
        if is_reinstall(payload) {
            line(
                &mut out,
                words.say("reinstall", &[("version", &payload.version)]),
            );
        } else {
            line(&mut out, replaces_words(words, r));
        }
    }
    if let Some(update) = &payload.update {
        let mut new = texts(words, &update.added);
        new.extend(texts(words, &update.new_optional));
        let heading = words.say("summary.new_since", &[("version", &update.from_version)]);
        let new: Vec<&str> = new.iter().map(String::as_str).collect();
        push_list(words, &mut out, &heading, &new);
        let mut gone = texts(words, &update.removed);
        gone.extend(texts(words, &update.removed_optional));
        push_lines(words, &mut out, "summary.no_longer", &gone);
    }
    if payload.on_startup {
        let newly = payload.update.as_ref().is_some_and(|u| u.startup_newly);
        let code = if newly {
            "summary.now_starts"
        } else {
            "summary.starts"
        };
        out.push_str(&format!("\n{}\n", words.say(code, &[])));
    }
    push_windows_line(words, &mut out, payload.shows_windows);
    // A review lists what changed above, so the full list would say the
    // new permissions twice: it lists only what the plugin keeps.
    let changes = payload.update.as_ref().filter(|_| payload.review);
    let unchanged = |lines: &[PermissionLine], new: &[PermissionLine]| -> Vec<PermissionLine> {
        lines
            .iter()
            .filter(|l| !new.iter().any(|n| n.name == l.name))
            .cloned()
            .collect()
    };
    match changes {
        Some(update) => {
            let keeps = texts(words, &unchanged(&payload.permissions, &update.added));
            push_lines(words, &mut out, "summary.keeps", &keeps);
            let later = texts(words, &unchanged(&payload.optional, &update.new_optional));
            push_lines(words, &mut out, "summary.later", &later);
        }
        None => {
            let can = texts(words, &payload.permissions);
            push_lines(words, &mut out, "summary.it_can", &can);
            let later = texts(words, &payload.optional);
            push_lines(words, &mut out, "summary.later", &later);
        }
    }
    // A folder review warns only when the change brings the first window.
    let warned = payload.warnings.iter().any(|w| w == WINDOW_SEND_CODE)
        && (!payload.review || payload.update.as_ref().is_some_and(|u| u.windows_newly));
    if warned {
        push_window_send_line(words, &mut out);
    }
    if let Some(reason) = &payload.activation_reason {
        let says = words.say("summary.plugin_says", &[("reason", reason)]);
        out.push_str(&format!("\n{says}\n"));
    }
    out
}

/// What a swap to the kept version brings, as plain text for a confirmation
/// the host builds itself: name, id, "Goes back from vCURRENT to vKEPT.",
/// [`WINDOWS_LINE`] when it declares a window, then "It will be able to:"
/// with one line of Hew's copy per permission the kept record holds (its
/// grant, then its optional grants), at most [`MAX_SUMMARY_LINES`]. The name
/// is the kept manifest's, cleaned. A kept version of higher precedence says
/// "Updates from" instead, followed for a folder install by
/// [`FOLDER_KEPT_LINE`] when a package comes back, or for a package by the
/// folder and [`FOLDER_LINE`] when a folder record comes back.
pub fn rollback_summary(
    current: &Installed,
    previous: &Installed,
    previous_manifest: &Manifest,
) -> String {
    rollback_summary_in(&English, current, previous, previous_manifest)
}

/// [`rollback_summary`] in `words`.
pub fn rollback_summary_in(
    words: &dyn Words,
    current: &Installed,
    previous: &Installed,
    previous_manifest: &Manifest,
) -> String {
    let forward = previous.version.cmp_precedence(&current.version).is_gt();
    let direction = words.say(
        if forward {
            "summary.goes_forward"
        } else {
            "summary.goes_back"
        },
        &[
            ("from", &current.version.to_string()),
            ("to", &previous.version.to_string()),
        ],
    );
    let mut out = format!(
        "{}\n{}{direction}\n",
        value_line(&display_name(previous_manifest), MAX_NAME_CHARS),
        id_line(words, &current.id),
    );
    if forward {
        match (&current.source, &previous.source) {
            (InstallSource::Dir { .. }, InstallSource::Dir { .. }) => {}
            (InstallSource::Dir { .. }, _) => {
                out.push_str(&format!("{}\n", words.say("folder_kept", &[])));
            }
            (_, InstallSource::Dir { path }) => {
                let folder = value_line(path, MAX_VALUE_LINE_CHARS);
                out.push_str(&format!(
                    "{}\n{}\n",
                    words.say("summary.dev_folder", &[("folder", &folder)]),
                    words.say("folder_can_change", &[]),
                ));
            }
            _ => {}
        }
    }
    push_windows_line(words, &mut out, shows_windows(previous_manifest));
    let lines: Vec<String> = previous
        .grant
        .iter()
        .chain(&previous.optional_granted)
        .map(|p| {
            let line = permission_line(p);
            clean_text(
                &permission_words(words, &line.name, &line.text),
                MAX_REASON_CHARS,
            )
        })
        .collect();
    push_lines(words, &mut out, "summary.will_be_able", &lines);
    out
}

/// A grant being widened, as plain text for the host's own confirmation:
/// `id` (the plugin's id, on the second line), `name_version` (the host
/// passes the plugin's cleaned name and version), then "It will also be
/// able to:" with a line per permission in `added`
/// (at most [`MAX_SUMMARY_LINES`]). `resulting`, the whole grant after the
/// change, is what a warning would be drawn from; there is none at present.
pub fn grant_change_summary(
    id: &str,
    name_version: &str,
    added: &[PermissionName],
    resulting: &[PermissionName],
) -> String {
    grant_change_summary_in(&English, id, name_version, added, resulting)
}

/// [`grant_change_summary`] in `words`.
pub fn grant_change_summary_in(
    words: &dyn Words,
    id: &str,
    name_version: &str,
    added: &[PermissionName],
    _resulting: &[PermissionName],
) -> String {
    let mut out = format!("{}\n", clean_text(name_version, MAX_REASON_CHARS));
    out.push_str(&id_line(words, id));
    let added: Vec<PermissionLine> = added.iter().map(permission_line).collect();
    let lines = texts(words, &added);
    push_lines(words, &mut out, "summary.also_able", &lines);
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
    uninstall_summary_in(&English, installed, manifest)
}

/// [`uninstall_summary`] in `words`.
pub fn uninstall_summary_in(
    words: &dyn Words,
    installed: &Installed,
    manifest: &Manifest,
) -> String {
    let mut out = format!(
        "{}\n{}{}\n",
        name_version(installed, manifest),
        id_line(words, &installed.id),
        words.say("summary.removes", &[]),
    );
    if matches!(installed.source, InstallSource::Dir { .. }) {
        out.push_str(&words.say("folder_kept", &[]));
        out.push('\n');
    }
    out
}

/// The part of the uninstall confirmation that names the plugins it turns
/// off, by their cleaned names; empty for none.
pub fn turned_off_lines(names: &[String]) -> String {
    turned_off_lines_in(&English, names)
}

/// [`turned_off_lines`] in `words`.
pub fn turned_off_lines_in(words: &dyn Words, names: &[String]) -> String {
    let mut out = String::new();
    push_lines(words, &mut out, "summary.turned_off", names);
    out
}

/// What turning a plugin on allows, as plain text for the host's own
/// confirmation: the cleaned name and version; for a plugin from the plugin
/// list the line that says so, else [`UNSIGNED_LINE`] when no signer is
/// recorded; "Starts with Hew."
/// when its manifest asks to; [`WINDOWS_LINE`] when it declares a window;
/// then "It can:" with a line per permission
/// the record holds (its grant, then its optional grants), at most
/// [`MAX_SUMMARY_LINES`].
pub fn enable_summary(installed: &Installed, manifest: &Manifest) -> String {
    enable_summary_in(&English, installed, manifest)
}

/// [`enable_summary`] in `words`.
pub fn enable_summary_in(words: &dyn Words, installed: &Installed, manifest: &Manifest) -> String {
    let mut out = format!(
        "{}\n{}",
        name_version(installed, manifest),
        id_line(words, &installed.id)
    );
    match &installed.source {
        InstallSource::Index { url, .. } => push_listed_line(words, &mut out, url),
        _ if installed.signer.is_none() => {
            out.push_str(&words.say("unsigned", &[]));
            out.push('\n');
        }
        _ => {}
    }
    let held: Vec<PermissionLine> = installed
        .grant
        .iter()
        .chain(&installed.optional_granted)
        .map(permission_line)
        .collect();
    if manifest.activation.contains(&Activation::OnStartup) {
        out.push_str(&format!("\n{}\n", words.say("summary.starts", &[])));
    }
    push_windows_line(words, &mut out, shows_windows(manifest));
    let lines = texts(words, &held);
    push_lines(words, &mut out, "summary.it_can", &lines);
    out
}
