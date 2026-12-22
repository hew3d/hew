//! The plugin list (`plugin-list.json`, INDEX-PLAN I11 and I14): its types
//! and the parser that reads it. Every reader of the list is preview-only
//! code, so the module is compiled only in a preview build.

use crate::consent::{
    MAX_REASON_CHARS, PermissionLine, clean_text, english, hew_range_ok, permission_line,
};
use crate::package::{Package, catalogs_by_tag, english_catalogs, package_sha256};
use plugin_manifest::{
    Activation, CommandContribution, CommandContributionClass, LocalizableString, Manifest,
    PermissionName, validate_plugin_id,
};
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Largest `plugin-list.json` that is read (I11): 4 MiB.
pub const MAX_LIST_BYTES: usize = 4 * 1024 * 1024;
/// Largest package a version may record (I4, I14): 64 MiB.
const MAX_VERSION_BYTES: u64 = 64 * 1024 * 1024;
/// Largest icon (I9): 256 KiB.
const MAX_ICON_BYTES: u64 = 256 * 1024;
/// Longest relative path, in bytes, as for a Library index.
const MAX_REL_PATH_BYTES: usize = 1_024;
/// Longest block reason Hew shows (I12).
const MAX_BLOCK_REASON_CHARS: usize = 500;

// The limits on the text of a listed plugin. The view shows no more than
// these, and `catalog build` copies no more into the list.

/// Longest plugin or author name Hew shows.
pub use crate::consent::MAX_NAME_CHARS;
/// Longest license Hew shows.
pub const MAX_LICENSE_CHARS: usize = MAX_NAME_CHARS;
/// Longest plugin description Hew shows.
pub const MAX_DESCRIPTION_CHARS: usize = 500;
/// Longest link Hew keeps, in bytes.
pub const MAX_LINK_BYTES: usize = 2_048;

/// A parsed `plugin-list.json` (I11). The field names are the file's
/// names, in camelCase, so the struct serializes to the same shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginList {
    pub hew: u64,
    pub built: String,
    pub plugins: Vec<ListedPlugin>,
    #[serde(default)]
    pub blocked: Vec<BlockedEntry>,
}

/// One plugin of the list (I11): a plugin id and the source it is pinned to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedPlugin {
    pub id: String,
    pub source: String,
    pub listed: bool,
    pub name: String,
    pub description: String,
    pub author: ListedAuthor,
    pub homepage: Option<String>,
    pub license: String,
    pub icon: Option<ListedIcon>,
    pub shop: bool,
    pub highest: String,
    pub versions: Vec<ListedVersion>,
}

/// The `author` of a listed plugin (I11): `url` is optional.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedAuthor {
    pub name: String,
    pub url: Option<String>,
}

/// The `icon` of a listed plugin (I11): read at the newest `ok` version's
/// commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedIcon {
    pub path: String,
    pub commit: Option<String>,
    pub sha256: String,
    pub bytes: u64,
}

/// One version of a listed plugin (I11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedVersion {
    pub version: String,
    pub commit: Option<String>,
    pub package: String,
    pub sha256: String,
    pub bytes: u64,
    pub hew_range: Option<String>,
    pub api: u64,
    pub permissions: Vec<String>,
    pub optional_permissions: Vec<String>,
    pub startup: bool,
    pub windows: bool,
    pub requires: Vec<ListedRequirement>,
    pub authority: Authority,
    pub status: Status,
    pub held_for: Option<String>,
    pub seen: String,
}

/// A `requires` entry of a version (I11): a plugin id and a semver
/// requirement, as written in the manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedRequirement {
    pub id: String,
    pub range: String,
}

/// `status` of a version (I11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Held,
    Gone,
}

/// The authority summary of one version (I21).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Authority {
    pub permissions: Vec<String>,
    pub optional_permissions: Vec<String>,
    pub startup: bool,
    pub windows: bool,
    pub name: String,
    /// The name in each locale that has its own text, from the manifest's
    /// locale map or the package's catalogs. Absent from a record written
    /// without it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, String>,
    pub activation_reason: Option<String>,
    pub commands: Vec<AuthorityCommand>,
    pub contributes: Vec<String>,
}

/// One command in an [`Authority`] summary: its id, class and resolved
/// permission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthorityCommand {
    pub id: String,
    pub class: String,
    pub permission: String,
}

/// One `blocked` entry (I11, I14). Absent `version` blocks the whole id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockedEntry {
    pub id: String,
    pub version: Option<String>,
    pub reason: String,
    pub link: Option<String>,
}

impl BlockedEntry {
    /// This block as an installed plugin's record holds it (I34): the
    /// reason cleaned and cut to what Hew shows (I12), the link only when
    /// it is a plain `https` one.
    pub fn to_record(&self) -> crate::Blocked {
        crate::Blocked {
            reason: clean_text(&self.reason, MAX_BLOCK_REASON_CHARS),
            link: self.link.as_deref().and_then(https),
            version: self.version.clone(),
        }
    }
}

/// Why a whole list was refused (I14). Its refusal name is
/// `plugin_list_invalid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListError {
    Invalid,
}

impl ListError {
    /// The snake_case refusal name (INDEX-PLAN 2.8).
    pub fn name(&self) -> &'static str {
        match self {
            ListError::Invalid => "plugin_list_invalid",
        }
    }
}

/// Parses a `plugin-list.json` under the rules of I14.
///
/// A list that is over 4 MiB, not a JSON object, without a `plugins` array
/// or whose `hew` is not 1 is refused whole, and so is one whose `blocked`
/// is present but not an array: reading it as empty would lift every block,
/// where a refusal leaves the cached list in use. Otherwise a plugin or a
/// version that breaks a rule is left out and the rest are read, and a
/// `blocked` entry with a usable id is never left out. Unknown keys are
/// ignored.
pub fn parse_list(bytes: &[u8]) -> Result<PluginList, ListError> {
    if bytes.len() > MAX_LIST_BYTES {
        return Err(ListError::Invalid);
    }
    let Ok(Value::Object(mut obj)) = serde_json::from_slice(bytes) else {
        return Err(ListError::Invalid);
    };
    if obj.get("hew").and_then(Value::as_u64) != Some(1) {
        return Err(ListError::Invalid);
    }
    let Some(Value::Array(plugins)) = obj.remove("plugins") else {
        return Err(ListError::Invalid);
    };
    let blocked = match obj.remove("blocked") {
        None => Vec::new(),
        Some(Value::Array(a)) => a.iter().filter_map(parse_blocked).collect(),
        Some(_) => return Err(ListError::Invalid),
    };
    let built = obj.get("built").and_then(Value::as_str);
    Ok(PluginList {
        hew: 1,
        built: built.unwrap_or_default().to_owned(),
        plugins: plugins.into_iter().filter_map(parse_plugin).collect(),
        blocked,
    })
}

/// One plugin; `None` when it is left out.
fn parse_plugin(value: Value) -> Option<ListedPlugin> {
    let Value::Object(mut obj) = value else {
        return None;
    };
    let git = !obj.get("source")?.as_str()?.starts_with("web:");
    let Some(Value::Array(versions)) = obj.insert("versions".into(), Value::Array(Vec::new()))
    else {
        return None;
    };
    let icon = match obj.remove("icon") {
        Some(icon) => parse_icon(icon, git)?,
        None => None,
    };
    let mut plugin: ListedPlugin = serde_json::from_value(Value::Object(obj)).ok()?;
    validate_plugin_id(&plugin.id).ok()?;
    plugin.icon = icon;
    plugin.versions = versions
        .into_iter()
        .filter_map(|v| parse_version(v, git))
        .collect();
    Some(plugin)
}

/// The icon of a plugin. The outer `None` leaves the whole plugin out: its
/// `path` is a string that breaks the relative-path rule (I14). Any other
/// defect costs only the icon (`Some(None)`).
fn parse_icon(value: Value, git: bool) -> Option<Option<ListedIcon>> {
    if value
        .get("path")
        .and_then(Value::as_str)
        .is_some_and(|p| !rel_path_ok(p))
    {
        return None;
    }
    // The hash names the cached file (I45) and the commit goes into a URL.
    Some(
        serde_json::from_value::<ListedIcon>(value)
            .ok()
            .filter(|i| {
                is_lower_hex(&i.sha256, &[64])
                    && i.bytes <= MAX_ICON_BYTES
                    && commit_ok(i.commit.as_deref(), git)
            }),
    )
}

/// One version; `None` when it is left out.
fn parse_version(value: Value, git: bool) -> Option<ListedVersion> {
    let v: ListedVersion = serde_json::from_value(value).ok()?;
    let ok = Version::parse(&v.version).is_ok()
        && is_lower_hex(&v.sha256, &[64])
        && v.bytes <= MAX_VERSION_BYTES
        && rel_path_ok(&v.package)
        && commit_ok(v.commit.as_deref(), git);
    ok.then_some(v)
}

/// One `blocked` entry. With a usable `id`, anything else wrong widens the
/// block to the whole id (I14); without one there is nothing to block.
fn parse_blocked(value: &Value) -> Option<BlockedEntry> {
    let obj: &Map<String, Value> = value.as_object()?;
    let id = obj.get("id")?.as_str()?;
    validate_plugin_id(id).ok()?;
    let mut wrong = false;
    let version = match obj.get("version") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if Version::parse(s).is_ok() => Some(s.clone()),
        Some(_) => {
            wrong = true;
            None
        }
    };
    let reason = match obj.get("reason") {
        Some(Value::String(s)) => s.clone(),
        _ => {
            wrong = true;
            String::new()
        }
    };
    let link = match obj.get("link") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => {
            wrong = true;
            None
        }
    };
    Some(BlockedEntry {
        id: id.to_owned(),
        version: version.filter(|_| !wrong),
        reason,
        link,
    })
}

/// A git source needs a commit; a commit that is given must be hex whatever
/// the source.
fn commit_ok(commit: Option<&str>, git: bool) -> bool {
    match commit {
        Some(c) => is_lower_hex(c, &[40, 64]),
        None => !git,
    }
}

fn is_lower_hex(s: &str, lengths: &[usize]) -> bool {
    lengths.contains(&s.len()) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The relative-path rule of a Library index, which `sources::file_url`
/// applies again when the URL is built. It is repeated here because this
/// crate does not depend on `sources`.
fn rel_path_ok(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= MAX_REL_PATH_BYTES
        && !p
            .chars()
            .any(|c| c.is_control() || matches!(c, '\\' | ':' | '?' | '#'))
        && !p
            .split('/')
            .any(|seg| seg.is_empty() || seg.starts_with('.'))
        // No percent escape of `.`, `/` or `\`.
        && !p.as_bytes().windows(3).any(|w| {
            w[0] == b'%'
                && matches!(
                    w[1..].to_ascii_lowercase().as_slice(),
                    b"2e" | b"2f" | b"5c"
                )
        })
}

// ---- authority (I21) -----------------------------------------------------

/// Why a later version is held (I21), in the order of the table there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    PermissionAdded,
    OptionalAdded,
    StartupAdded,
    WindowsAdded,
    CommandAuthorityChanged,
    CommandAdded,
    ContributionAdded,
    NameChanged,
    ActivationReasonChanged,
    /// Not authority gained over an earlier version, so [`authority_gained`]
    /// never gives it: the catalog build holds every version that declares a
    /// window until a maintainer has accepted it.
    DeclaresWindow,
}

/// The authority summary of a manifest. `catalogs` is the chain
/// [`crate::package::english_catalogs`] gives, so a `$t` name or reason is
/// its text. `class` is written as the manifest writes it (`read_only`,
/// `mutating`), `permission` is the resolved one, and `contributes` holds
/// the manifest's keys of the non-empty kinds other than `commands`,
/// sorted. `names` holds the manifest's locale map; the names a `$t` key
/// has in each catalog need the package ([`authority_of_package`]).
pub fn authority_of(manifest: &Manifest, catalogs: &[BTreeMap<String, String>]) -> Authority {
    // A key no catalog answers stands for itself, so a new key still reads
    // as a new text.
    let text = |s: &LocalizableString| {
        let fallback = match s {
            LocalizableString::Key { key } => key.as_str(),
            _ => "",
        };
        english(s, catalogs, fallback)
    };
    let names = |list: &[PermissionName]| list.iter().map(|p| p.as_str().to_owned()).collect();
    Authority {
        permissions: names(&manifest.permissions),
        optional_permissions: names(&manifest.optional_permissions),
        startup: manifest.activation.contains(&Activation::OnStartup),
        windows: !manifest.contributes.windows.is_empty(),
        name: text(&manifest.name),
        names: match &manifest.name {
            LocalizableString::ByLocale(map) => map.clone(),
            _ => BTreeMap::new(),
        },
        activation_reason: manifest.activation_reason.as_ref().map(text),
        commands: manifest
            .contributes
            .commands
            .iter()
            .map(|c| AuthorityCommand {
                id: c.id.clone(),
                class: class_name(c.class).to_owned(),
                permission: command_permission(c).to_owned(),
            })
            .collect(),
        contributes: contribution_kinds(manifest),
    }
}

/// [`authority_of`] a package, with a `$t` name's text in every catalog
/// that answers it.
pub fn authority_of_package(package: &Package) -> Authority {
    let manifest = &package.manifest;
    let mut authority = authority_of(manifest, &english_catalogs(package));
    if let LocalizableString::Key { key } = &manifest.name {
        authority.names = catalogs_by_tag(package)
            .into_iter()
            .filter_map(|(tag, mut messages)| Some((tag, messages.remove(key)?)))
            .collect();
    }
    authority
}

const READ_ONLY: &str = "read_only";

fn class_name(class: CommandContributionClass) -> &'static str {
    match class {
        CommandContributionClass::ReadOnly => READ_ONLY,
        CommandContributionClass::Mutating => "mutating",
    }
}

/// The permission a command of this class needs when it declares none.
fn default_permission(class: &str) -> &'static str {
    if class == READ_ONLY {
        "model.read"
    } else {
        "model.write"
    }
}

/// The permission a caller needs to run a declared command, as the
/// registry decides it: the declaration's own, or its class's default.
pub(crate) fn command_permission(c: &CommandContribution) -> &str {
    match &c.permission {
        Some(p) => p.as_str(),
        None => default_permission(class_name(c.class)),
    }
}

/// The manifest's keys under `contributes` that hold something, `commands`
/// apart. Read from the serialized form, so a kind added to the manifest
/// later is counted without a change here.
fn contribution_kinds(manifest: &Manifest) -> Vec<String> {
    let Ok(Value::Object(kinds)) = serde_json::to_value(&manifest.contributes) else {
        return Vec::new();
    };
    let mut out: Vec<String> = kinds
        .into_iter()
        .filter(|(key, value)| {
            key != "commands"
                && match value {
                    Value::Null => false,
                    Value::Bool(on) => *on,
                    Value::Array(a) => !a.is_empty(),
                    Value::Object(o) => !o.is_empty(),
                    Value::Number(_) | Value::String(_) => true,
                }
        })
        .map(|(key, _)| key)
        .collect();
    out.sort();
    out
}

/// The authority `new` gains over `baseline`, each reason once, in the
/// order of [`Reason`]. A removal alone is never a reason.
pub fn authority_gained(new: &Authority, baseline: &Authority) -> Vec<Reason> {
    let old_command = |id: &str| baseline.commands.iter().find(|c| c.id == id);
    let rows = [
        (
            Reason::PermissionAdded,
            new.permissions
                .iter()
                .any(|p| !baseline.permissions.contains(p)),
        ),
        (
            Reason::OptionalAdded,
            new.optional_permissions.iter().any(|p| {
                !baseline.permissions.contains(p) && !baseline.optional_permissions.contains(p)
            }),
        ),
        (Reason::StartupAdded, new.startup && !baseline.startup),
        (Reason::WindowsAdded, new.windows && !baseline.windows),
        (
            Reason::CommandAuthorityChanged,
            new.commands.iter().any(|c| {
                old_command(&c.id)
                    .is_some_and(|o| o.class != c.class || o.permission != c.permission)
            }),
        ),
        (
            Reason::CommandAdded,
            new.commands.iter().any(|c| {
                old_command(&c.id).is_none()
                    && (c.class != READ_ONLY || c.permission != default_permission(&c.class))
            }),
        ),
        (
            Reason::ContributionAdded,
            new.contributes
                .iter()
                .any(|k| !baseline.contributes.contains(k)),
        ),
        (
            Reason::NameChanged,
            new.name != baseline.name
                || new.names.iter().any(|(locale, name)| {
                    baseline.names.get(locale).is_some_and(|old| old != name)
                }),
        ),
        (
            Reason::ActivationReasonChanged,
            new.activation_reason.is_some() && new.activation_reason != baseline.activation_reason,
        ),
    ];
    rows.into_iter()
        .filter_map(|(reason, gained)| gained.then_some(reason))
        .collect()
}

/// Whether a plugin has something to offer in Shop Mode (I13).
pub fn shop_of(manifest: &Manifest) -> bool {
    let c = &manifest.contributes;
    !c.sheets.is_empty()
        || !c.print_pages.is_empty()
        || ["shop.document", "shop.settings"]
            .iter()
            .any(|root| c.menus.get(*root).is_some_and(|items| !items.is_empty()))
}

// ---- installed state and offers (I28, I30) -------------------------------

/// Where an installed plugin came from, as far as an offer cares.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    #[default]
    File,
    /// A developer folder.
    Dir,
    Index,
}

/// One installed plugin, as the offer and the view read it. It is also the
/// element of the web's `installedJson`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledState {
    pub id: String,
    /// Absent only for an unreadable folder.
    #[serde(default)]
    pub version: Option<Version>,
    #[serde(default)]
    pub source: SourceKind,
    /// The record carries `blocked`.
    #[serde(default)]
    pub blocked: bool,
    #[serde(default)]
    pub unreadable: bool,
    /// The version a roll back would bring, when there is one.
    #[serde(default)]
    pub previous_version: Option<Version>,
}

/// The kind of an [`Offer`] (I28).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OfferKind {
    Install,
    Update,
    Replace,
    Current,
    NeedsHew,
    NeedsPlugin,
    Blocked,
    Unlisted,
    Unreadable,
    /// The id is on the list and installed from a developer folder: a row
    /// that says so and has no button.
    Folder,
}

/// A requirement an offer waits on: the plugin's list name (its id when the
/// list has none), and the range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NeededPlugin {
    pub id: String,
    pub name: String,
    pub range: String,
}

/// What Hew offers for one plugin (I28).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub kind: OfferKind,
    /// The version to install; set only for `Install`, `Update`, `Replace`
    /// and `NeedsPlugin`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// `NeedsHew`: the range as listed, absent when only `api` is wrong.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs_hew: Option<String>,
    /// `NeedsPlugin`: the unmet requirements only.
    pub needs_plugins: Vec<NeededPlugin>,
    /// `Current`: the highest listed version this Hew cannot run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub newer: Option<String>,
    /// `Blocked` and `Replace`: the block's reason and link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

/// The offer for plugin `id`, or `None` for no row (I28). Its reason,
/// link and plugin names are already cleaned for showing (I12).
pub fn offer(
    list: &PluginList,
    id: &str,
    running: &Version,
    installed: &[InstalledState],
) -> Option<Offer> {
    decide(list, id, running, installed).map(|d| d.offer)
}

/// The block that names `id` at `version`: a block of the whole id first,
/// else one of that version. `None` as the version asks about the whole id
/// only (I29).
pub fn blocks_for<'a>(
    list: &'a PluginList,
    id: &str,
    version: Option<&Version>,
) -> Option<&'a BlockedEntry> {
    let of_id = || list.blocked.iter().filter(move |b| b.id == id);
    of_id().find(|b| b.version.is_none()).or_else(|| {
        let version = version?;
        of_id().find(|b| {
            b.version
                .as_deref()
                .and_then(|v| Version::parse(v).ok())
                .is_some_and(|v| v == *version)
        })
    })
}

/// An offer with the list records it is about.
struct Decision<'a> {
    offer: Offer,
    plugin: Option<&'a ListedPlugin>,
    /// The version the offer is about: the one it would install, or for
    /// `NeedsHew` the highest candidate.
    record: Option<&'a ListedVersion>,
}

impl Offer {
    fn of(kind: OfferKind) -> Offer {
        Offer {
            kind,
            version: None,
            needs_hew: None,
            needs_plugins: Vec::new(),
            newer: None,
            reason: None,
            link: None,
        }
    }

    /// Carries `block`'s reason and link.
    fn because(mut self, block: &BlockedEntry) -> Offer {
        self.reason = Some(clean_text(&block.reason, MAX_BLOCK_REASON_CHARS));
        self.link = block.link.as_deref().and_then(https);
        self
    }
}

/// The steps of I28, in order.
fn decide<'a>(
    list: &'a PluginList,
    id: &str,
    running: &Version,
    installed: &[InstalledState],
) -> Option<Decision<'a>> {
    let have = installed.iter().find(|i| i.id == id);
    let plugin = list.plugins.iter().find(|p| p.id == id);
    let found = |offer, record| {
        Some(Decision {
            offer,
            plugin,
            record,
        })
    };
    // 1. A developer folder. It gets no offer; a listed plugin still has a
    // row, so the list does not look empty, and says where the copy is from.
    if have.is_some_and(|i| i.source == SourceKind::Dir) {
        return plugin.and_then(|_| found(Offer::of(OfferKind::Folder), None));
    }
    // 2. An unreadable folder. One with no version cannot be compared.
    let version = match have {
        Some(i) => match (&i.version, i.unreadable) {
            (Some(v), false) => Some(v),
            _ => return found(Offer::of(OfferKind::Unreadable), None),
        },
        None => None,
    };
    // 3. The whole id is blocked.
    if let Some(block) = blocks_for(list, id, None) {
        return found(Offer::of(OfferKind::Blocked).because(block), None);
    }
    // 4. The candidates, and the best of them.
    let candidates: Vec<(Version, &'a ListedVersion)> = plugin
        .filter(|p| p.listed)
        .into_iter()
        .flat_map(|p| &p.versions)
        .filter(|x| x.status == Status::Ok)
        .filter_map(|x| Some((Version::parse(&x.version).ok()?, x)))
        .filter(|(v, _)| blocks_for(list, id, Some(v)).is_none())
        .collect();
    let best = candidates
        .iter()
        .filter(|(_, x)| runs(x, running))
        .max_by(|a, b| a.0.cmp(&b.0));
    // `kind` for `x`, or `NeedsPlugin` while a requirement is unmet.
    let take = |kind, x: &'a ListedVersion| {
        let needs_plugins = unmet(list, x, installed);
        let kind = if needs_plugins.is_empty() {
            kind
        } else {
            OfferKind::NeedsPlugin
        };
        let offer = Offer {
            version: Some(x.version.clone()),
            needs_plugins,
            ..Offer::of(kind)
        };
        found(offer, Some(x))
    };

    if let Some(version) = version {
        // 5. The installed version is blocked.
        if let Some(block) = blocks_for(list, id, Some(version)) {
            return match best {
                Some((_, x)) if unmet(list, x, installed).is_empty() => {
                    let offer = Offer {
                        version: Some(x.version.clone()),
                        ..Offer::of(OfferKind::Replace)
                    };
                    found(offer.because(block), Some(x))
                }
                _ => found(Offer::of(OfferKind::Blocked).because(block), None),
            };
        }
        // 6. Not on the list.
        if !plugin.is_some_and(|p| p.listed) {
            return found(Offer::of(OfferKind::Unlisted), None);
        }
        // 7. An update.
        if let Some((v, x)) = best
            && v > version
        {
            return take(OfferKind::Update, x);
        }
        // 8. Current. A higher candidate left here cannot run.
        let newer = candidates
            .iter()
            .filter(|(v, x)| v > version && !runs(x, running))
            .max_by(|a, b| a.0.cmp(&b.0))
            .map(|(_, x)| x.version.clone());
        let offer = Offer {
            newer,
            ..Offer::of(OfferKind::Current)
        };
        return found(offer, None);
    }

    // 9. Install.
    if let Some((_, x)) = best {
        return take(OfferKind::Install, x);
    }
    // 10. No candidate runs here.
    if let Some((_, x)) = candidates.iter().max_by(|a, b| a.0.cmp(&b.0)) {
        let needs_hew = x
            .hew_range
            .as_deref()
            .filter(|r| !range_ok(r, running))
            .map(|r| clean_text(r, MAX_REASON_CHARS));
        let offer = Offer {
            needs_hew,
            ..Offer::of(OfferKind::NeedsHew)
        };
        return found(offer, Some(x));
    }
    // 11. Only blocked versions.
    if let Some(block) = list
        .blocked
        .iter()
        .find(|b| b.id == id && b.version.is_some())
    {
        return found(Offer::of(OfferKind::Blocked).because(block), None);
    }
    // 12. No row.
    None
}

/// Whether `range` admits `running`. A range that does not parse admits
/// nothing.
fn range_ok(range: &str, running: &Version) -> bool {
    VersionReq::parse(range).is_ok_and(|r| hew_range_ok(&r, running))
}

fn runs(x: &ListedVersion, running: &Version) -> bool {
    x.api == 1 && x.hew_range.as_deref().is_none_or(|r| range_ok(r, running))
}

/// The requirements of `x` that no installed, unblocked plugin meets.
fn unmet(list: &PluginList, x: &ListedVersion, installed: &[InstalledState]) -> Vec<NeededPlugin> {
    x.requires
        .iter()
        .filter(|r| {
            let range = VersionReq::parse(&r.range).ok();
            !installed.iter().any(|i| {
                i.id == r.id
                    && !i.blocked
                    && !i.unreadable
                    && range
                        .as_ref()
                        .zip(i.version.as_ref())
                        .is_some_and(|(range, v)| range.matches(v))
            })
        })
        .map(|r| {
            let name = list
                .plugins
                .iter()
                .find(|p| p.id == r.id)
                .map_or_else(String::new, |p| clean_text(&p.name, MAX_NAME_CHARS));
            NeededPlugin {
                id: r.id.clone(),
                name: if name.is_empty() {
                    clean_text(&r.id, MAX_NAME_CHARS)
                } else {
                    name
                },
                range: clean_text(&r.range, MAX_REASON_CHARS),
            }
        })
        .collect()
}

// ---- staging (I4, I31) ---------------------------------------------------

/// Why a stage request was refused (I31).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageError {
    /// `install_blocked`, with the block's reason, cleaned (I12).
    Blocked(String),
    /// `install_not_on_list`.
    NotOnList,
}

impl StageError {
    /// The snake_case refusal name.
    pub fn name(&self) -> &'static str {
        match self {
            StageError::Blocked(_) => "install_blocked",
            StageError::NotOnList => "install_not_on_list",
        }
    }
}

/// The version a stage request for `id` takes: the offer's, when the offer
/// is `Install`, `Update` or `Replace`. The version the request names is
/// what the row showed and never narrows the choice.
pub fn stage_target<'a>(
    list: &'a PluginList,
    id: &str,
    _requested: &str,
    running: &Version,
    installed: &[InstalledState],
) -> Result<(&'a ListedPlugin, &'a ListedVersion), StageError> {
    let decision = decide(list, id, running, installed);
    if let Some(d) = &decision {
        match d.offer.kind {
            OfferKind::Install | OfferKind::Update | OfferKind::Replace => {
                if let (Some(plugin), Some(record)) = (d.plugin, d.record) {
                    return Ok((plugin, record));
                }
            }
            OfferKind::Blocked => {
                return Err(StageError::Blocked(
                    d.offer.reason.clone().unwrap_or_default(),
                ));
            }
            _ => {}
        }
    }
    // No offer, or one that installs nothing, for an id blocked as a whole.
    Err(match blocks_for(list, id, None) {
        Some(b) => StageError::Blocked(clean_text(&b.reason, MAX_BLOCK_REASON_CHARS)),
        None => StageError::NotOnList,
    })
}

/// Why a downloaded package was refused (I4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyError {
    /// `install_hash_mismatch`.
    HashMismatch,
    /// `install_entry_mismatch`.
    EntryMismatch,
}

impl VerifyError {
    /// The snake_case refusal name.
    pub fn name(&self) -> &'static str {
        match self {
            VerifyError::HashMismatch => "install_hash_mismatch",
            VerifyError::EntryMismatch => "install_entry_mismatch",
        }
    }
}

/// The downloaded bytes have the record's size and SHA-256.
pub fn verify_package(bytes: &[u8], record: &ListedVersion) -> Result<(), VerifyError> {
    if bytes.len() as u64 == record.bytes && package_sha256(bytes) == record.sha256 {
        Ok(())
    } else {
        Err(VerifyError::HashMismatch)
    }
}

/// The package's own manifest names the record's id and version.
pub fn verify_entry(
    package: &Package,
    id: &str,
    record: &ListedVersion,
) -> Result<(), VerifyError> {
    let manifest = &package.manifest;
    if manifest.id == id && Version::parse(&record.version).is_ok_and(|v| v == manifest.version) {
        Ok(())
    } else {
        Err(VerifyError::EntryMismatch)
    }
}

// ---- the view (I40) ------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewState {
    Ready,
    /// No cached list.
    None,
    /// The list is off (I44).
    Off,
}

/// What both tiers hand the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexView {
    /// Milliseconds; the host fills it in from its cache.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fetched_at: Option<u64>,
    /// The last fetch failed; the host fills it in.
    pub stale: bool,
    pub state: ViewState,
    pub plugins: Vec<ViewPlugin>,
    pub installed: Vec<ViewInstalled>,
    /// Installed plugins whose offer is `Update` or `Replace`.
    pub updates: usize,
}

/// One plugin of the list that has a row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewPlugin {
    pub id: String,
    pub name: String,
    pub description: String,
    pub author: ViewAuthor,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    pub license: String,
    pub shop: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_sha256: Option<String>,
    /// The version the row describes: the offer's, for `NeedsHew` the
    /// highest candidate, else `highest`.
    pub version: String,
    /// Ids that version requires.
    pub requires: Vec<String>,
    pub offer: Offer,
    pub permissions: Vec<PermissionLine>,
    pub optional: Vec<PermissionLine>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewAuthor {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// One installed plugin that is not a developer folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewInstalled {
    pub id: String,
    pub offer: Offer,
    /// A block names the version a roll back would bring.
    pub previous_blocked: bool,
}

impl IndexView {
    /// The view when the list is off (I44).
    pub fn off() -> IndexView {
        IndexView::empty(ViewState::Off)
    }

    fn empty(state: ViewState) -> IndexView {
        IndexView {
            fetched_at: None,
            stale: false,
            state,
            plugins: Vec::new(),
            installed: Vec::new(),
            updates: 0,
        }
    }
}

/// The view of `list`, `None` when nothing is cached. The caller fills in
/// `fetched_at` and `stale`.
pub fn build_view(
    list: Option<&PluginList>,
    installed: &[InstalledState],
    running: &Version,
) -> IndexView {
    let Some(list) = list else {
        return IndexView::empty(ViewState::None);
    };
    let mut view = IndexView::empty(ViewState::Ready);
    let mut seen = BTreeSet::new();
    for plugin in &list.plugins {
        // `decide` reads the first entry of an id, so a repeat has no row.
        if !seen.insert(plugin.id.as_str()) {
            continue;
        }
        if let Some(d) = decide(list, &plugin.id, running, installed) {
            view.plugins.push(view_plugin(plugin, d));
        }
    }
    for have in installed {
        if have.source == SourceKind::Dir {
            continue;
        }
        let Some(offer) = offer(list, &have.id, running, installed) else {
            continue;
        };
        if matches!(offer.kind, OfferKind::Update | OfferKind::Replace) {
            view.updates += 1;
        }
        view.installed.push(ViewInstalled {
            id: have.id.clone(),
            offer,
            previous_blocked: have
                .previous_version
                .as_ref()
                .is_some_and(|v| blocks_for(list, &have.id, Some(v)).is_some()),
        });
    }
    view
}

/// The row of `plugin` under the decision made for it.
fn view_plugin(plugin: &ListedPlugin, decision: Decision<'_>) -> ViewPlugin {
    let Decision { offer, record, .. } = decision;
    let version = record.map_or(plugin.highest.as_str(), |x| x.version.as_str());
    // `highest` may name a version the list no longer holds.
    let record = record.or_else(|| plugin.versions.iter().find(|x| x.version == version));
    let lines = |names: &[String]| {
        names
            .iter()
            .filter(|n| !n.starts_with("network:"))
            .map(|n| listed_line(n))
            .collect()
    };
    let (permissions, optional, warnings, requires) = match record {
        Some(x) => (
            lines(&x.permissions),
            lines(&x.optional_permissions),
            if x.windows {
                vec![crate::consent::WINDOW_SEND_CODE.to_string()]
            } else {
                Vec::new()
            },
            x.requires.iter().map(|r| r.id.clone()).collect(),
        ),
        None => Default::default(),
    };
    let name = clean_text(&plugin.name, MAX_NAME_CHARS);
    ViewPlugin {
        id: plugin.id.clone(),
        name: if name.is_empty() {
            plugin.id.clone()
        } else {
            name
        },
        description: clean_text(&plugin.description, MAX_DESCRIPTION_CHARS),
        author: ViewAuthor {
            name: clean_text(&plugin.author.name, MAX_NAME_CHARS),
            url: plugin.author.url.as_deref().and_then(https),
        },
        homepage: plugin.homepage.as_deref().and_then(https),
        license: clean_text(&plugin.license, MAX_LICENSE_CHARS),
        shop: plugin.shop,
        icon_sha256: plugin.icon.as_ref().map(|i| i.sha256.clone()),
        version: clean_text(version, MAX_NAME_CHARS),
        requires,
        offer,
        permissions,
        optional,
        warnings,
    }
}

/// Hew's line for a permission the list names. The list is not a parsed
/// manifest, so a name this Hew does not know is cleaned and shown as
/// itself.
fn listed_line(name: &str) -> PermissionLine {
    match PermissionName::parse(name) {
        Ok(p) => permission_line(&p),
        Err(_) => {
            let text = clean_text(name, MAX_REASON_CHARS);
            PermissionLine {
                name: text.clone(),
                text,
            }
        }
    }
}

/// `link` when it is an https address Hew can show as it is written: no
/// space, control or invisible character (I12).
pub fn https(link: &str) -> Option<String> {
    let plain =
        link.len() <= MAX_LINK_BYTES && !link.contains(' ') && clean_text(link, usize::MAX) == link;
    (plain && link.starts_with("https://")).then(|| link.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn a_bad_icon_hash_size_or_commit_costs_only_the_icon() {
        let commit = &SHA[..40];
        let good = json!({ "path": "i.png", "commit": commit, "sha256": SHA, "bytes": 1 });
        assert!(matches!(parse_icon(good.clone(), true), Some(Some(_))));
        for (key, bad) in [
            ("sha256", json!("../../x")),
            ("bytes", json!(MAX_ICON_BYTES + 1)),
            ("commit", json!("main")),
            ("commit", Value::Null),
        ] {
            let mut icon = good.clone();
            icon[key] = bad;
            assert_eq!(parse_icon(icon, true), Some(None), "{key}");
        }
    }

    #[test]
    fn a_blocked_that_is_not_an_array_refuses_the_list() {
        let list = br#"{ "hew": 1, "plugins": [], "blocked": {} }"#;
        assert_eq!(parse_list(list), Err(ListError::Invalid));
    }

    #[test]
    fn a_null_blocked_refuses_the_list_and_an_absent_one_is_empty() {
        let null = br#"{ "hew": 1, "plugins": [], "blocked": null }"#;
        assert_eq!(parse_list(null), Err(ListError::Invalid));
        let absent = br#"{ "hew": 1, "plugins": [] }"#;
        assert!(parse_list(absent).unwrap().blocked.is_empty());
    }
}
