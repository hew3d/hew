//! The plugin half of `catalog check` and `catalog build`
//! (docs/design/plugins/impl/INDEX-PLAN.md I15 to I25). The specs live in
//! `tests/catalog_plugins_check.rs` and `tests/catalog_plugins_build.rs`.
//!
//! `plugin-list.json` is both what Hew reads and the only record the build
//! has of what it listed before: the pins, `highest`, the held versions and
//! which source owns an id. Preview builds only.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use plugin_host::index::{
    BlockedEntry, ListedAuthor, ListedIcon, ListedPlugin, ListedRequirement, ListedVersion,
    MAX_DESCRIPTION_CHARS, MAX_LICENSE_CHARS, MAX_LIST_BYTES, MAX_NAME_CHARS, PluginList, Reason,
    Status, authority_gained, authority_of_package, https, parse_list, shop_of,
};
use plugin_host::semver::Version;
use plugin_host::{InstallError, Package, clean_text, consent::english};
use plugin_manifest::{LocalizableString, ManifestError, validate_plugin_id};
use serde_json::{Value, json};
use sources::{Kind, PluginEntry, SourceIndex, SourceRef};

use super::*;

/// Newest versions the list keeps per plugin (I11); the baseline is kept
/// besides when it is not among them.
const KEEP_VERSIONS: usize = 10;
/// Largest icon (I9).
const ICON_CAP: usize = 256 * 1024;
/// Ids kept for plugins Hew publishes, and the repositories that may use them.
const HEW3D_REPOS: &str = "hew3d/";
const LIST_FILE: &str = "plugin-list.json";
/// Longest line of a check printout or a failure.
const MAX_LINE_CHARS: usize = 400;

/// The checks of I19, in the order they apply, then the item codes that
/// apply to a plugin too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    Duplicate,
    Package,
    Invalid,
    EntryMismatch,
    IdTaken,
    ReservedId,
    VersionChanged,
    VersionOrder,
    Api,
    Network,
    RequiresUnlisted,
    Icon,
    LicenseMissing,
    LicenseFormat,
    PublicHttps,
    Cors,
    RateLimited,
    Unreachable,
}

impl Stage {
    fn code(self) -> &'static str {
        match self {
            Stage::Duplicate => code::PLUGIN_DUPLICATE,
            Stage::Package => code::PLUGIN_PACKAGE,
            Stage::Invalid => code::PLUGIN_INVALID,
            Stage::EntryMismatch => code::PLUGIN_ENTRY_MISMATCH,
            Stage::IdTaken => code::PLUGIN_ID_TAKEN,
            Stage::ReservedId => code::PLUGIN_RESERVED_ID,
            Stage::VersionChanged => code::PLUGIN_VERSION_CHANGED,
            Stage::VersionOrder => code::PLUGIN_VERSION_ORDER,
            Stage::Api => code::PLUGIN_API,
            Stage::Network => code::PLUGIN_NETWORK,
            Stage::RequiresUnlisted => code::PLUGIN_REQUIRES_UNLISTED,
            Stage::Icon => code::PLUGIN_ICON,
            Stage::LicenseMissing => code::LICENSE_MISSING,
            Stage::LicenseFormat => code::LICENSE_FORMAT,
            Stage::PublicHttps => code::PUBLIC_HTTPS,
            Stage::Cors => code::CORS,
            Stage::RateLimited => code::RATE_LIMITED,
            Stage::Unreachable => code::UNREACHABLE,
        }
    }
}

/// A package that was read, with what the list records of it.
struct Fetched {
    package: Package,
    sha256: String,
    bytes: u64,
    path: String,
    hew_range: Option<String>,
    requires: Vec<ListedRequirement>,
}

/// One `plugins` entry as far as it could be checked.
struct Candidate {
    id: String,
    version: String,
    fails: Vec<(Stage, String)>,
    fetched: Option<Fetched>,
    icon: Option<ListedIcon>,
    /// The canonical source, without `@ref`.
    source: String,
    commit: Option<String>,
}

impl Candidate {
    fn new(entry: &PluginEntry, source: &SourceRef, commit: Option<&str>) -> Candidate {
        Candidate {
            id: entry.id.clone(),
            version: entry.version.clone(),
            fails: Vec::new(),
            fetched: None,
            icon: None,
            source: without_ref(source),
            commit: commit.map(str::to_owned),
        }
    }

    fn fail(&mut self, stage: Stage, why: impl Into<String>) {
        self.fails.push((stage, why.into()));
    }

    /// The first failing check, as one line naming the plugin and version.
    fn failure(&self) -> Option<CheckFailure> {
        let (stage, why) = self.fails.iter().min_by_key(|f| f.0)?;
        Some(CheckFailure {
            code: stage.code(),
            message: line(&format!("{} {}: {why}", self.id, self.version)),
        })
    }
}

fn line(text: &str) -> String {
    clean_text(text, MAX_LINE_CHARS)
}

/// The canonical reference without its `@ref`.
fn without_ref(source: &SourceRef) -> String {
    source
        .git_ref
        .as_deref()
        .and_then(|r| source.canonical.strip_suffix(r)?.strip_suffix('@'))
        .unwrap_or(&source.canonical)
        .to_owned()
}

/// The one source a reference names.
fn one_source(reference: &str) -> Option<SourceRef> {
    sources::parse_source_ref(reference)
        .ok()?
        .into_iter()
        .next()
}

fn same_source(a: &str, b: &str) -> bool {
    a == b
        || matches!(
            (one_source(a), one_source(b)),
            (Some(a), Some(b)) if sources::same_source_ignoring_ref(&a, &b)
        )
}

/// A fetch that failed: the stage and why. `own` is the stage of an answer
/// that is about the file itself.
fn fetch_failure(err: &FetchError, what: &str, own: Stage) -> (Stage, String) {
    match err {
        FetchError::NotHttps | FetchError::NotPublicHost => (
            Stage::PublicHttps,
            format!("{what} is not served over https from a public address"),
        ),
        FetchError::RateLimited => (
            Stage::RateLimited,
            format!("the host rate-limited the request for {what}"),
        ),
        FetchError::HttpStatus(s) => (own, format!("{what} answered HTTP {s}")),
        FetchError::TooLarge => (own, format!("{what} is larger than its limit")),
        other => (
            Stage::Unreachable,
            format!("{what} could not be read ({other:?})"),
        ),
    }
}

/// GETs a file of a plugin, recording a missing cross-origin header.
fn get(
    c: &mut Candidate,
    fetcher: &dyn Fetcher,
    source: &SourceRef,
    rel: &str,
    cap: usize,
    own: Stage,
) -> Option<Vec<u8>> {
    let Ok(url) = sources::file_url(source, rel, c.commit.as_deref()) else {
        c.fail(own, format!("{rel} is not a usable path"));
        return None;
    };
    let mut reader = Reader {
        fetcher,
        found: Findings::default(),
        cors_misses: Vec::new(),
    };
    match reader.get(&url, cap, rel) {
        Ok(r) => {
            if !reader.cors_misses.is_empty() {
                c.fail(
                    Stage::Cors,
                    format!("no Access-Control-Allow-Origin of * or {WEB_ORIGIN} on {rel}"),
                );
            }
            Some(r.body)
        }
        Err(e) => {
            let (stage, why) = fetch_failure(&e, rel, own);
            c.fail(stage, why);
            None
        }
    }
}

/// The package as an install would read it, except that a `network:`
/// permission is left for [`examine`] to report as `plugin_network`.
fn read_package(bytes: &[u8]) -> Result<Package, (Stage, String)> {
    match std::panic::catch_unwind(|| plugin_host::read_package_zip_for_listing(bytes)) {
        Ok(Ok(package)) => Ok(package),
        Ok(Err(e)) => {
            let stage = match &e {
                InstallError::Manifest(ManifestError::UnsupportedApi(_)) => Stage::Api,
                _ => Stage::Invalid,
            };
            Err((stage, e.explanation()))
        }
        Err(_) => Err((Stage::Invalid, "the package could not be read".to_string())),
    }
}

/// Every check of I19 that needs only the source: not the record, and not
/// the list (`plugin_requires_unlisted`).
fn examine(
    entry: &PluginEntry,
    source: &SourceRef,
    commit: Option<&str>,
    license_url: Option<&str>,
    fetcher: &dyn Fetcher,
) -> Candidate {
    let mut c = Candidate::new(entry, source, commit);
    if entry.bytes > plugin_host::MAX_PACKAGE_BYTES as u64 {
        c.fail(Stage::Package, "the package is larger than 64 MB");
        return c;
    }
    let cap = entry.bytes as usize;
    let Some(body) = get(&mut c, fetcher, source, &entry.package, cap, Stage::Package) else {
        return c;
    };
    let sha256 = library::sha256_hex(&body);
    if body.len() as u64 != entry.bytes || sha256 != entry.sha256 {
        c.fail(
            Stage::Package,
            format!("{} does not match its listed hash and size", entry.package),
        );
        return c;
    }
    let package = match read_package(&body) {
        Ok(p) => p,
        Err((stage, why)) => {
            c.fail(stage, why);
            return c;
        }
    };
    let manifest = &package.manifest;
    if manifest.id != entry.id
        || !Version::parse(&entry.version).is_ok_and(|v| v == manifest.version)
    {
        c.fail(
            Stage::EntryMismatch,
            format!(
                "the package is {} {}, not what the entry names",
                manifest.id, manifest.version
            ),
        );
    }
    if manifest.id.starts_with(plugin_host::RESERVED_ID_PREFIX)
        && !(source.kind == Kind::Github && source.repo.starts_with(HEW3D_REPOS))
    {
        c.fail(
            Stage::ReservedId,
            "org.hew3d. ids are kept for plugins Hew publishes",
        );
    }
    if let Some(p) = manifest
        .permissions
        .iter()
        .chain(&manifest.optional_permissions)
        .find(|p| p.split().0 == "network")
    {
        c.fail(
            Stage::Network,
            format!("a listed plugin may not ask for {}", p.as_str()),
        );
    }
    if let Some(path) = &entry.icon
        && let Some(png) = get(&mut c, fetcher, source, path, ICON_CAP, Stage::Icon)
    {
        if png.starts_with(PNG_MAGIC) {
            c.icon = Some(ListedIcon {
                path: path.clone(),
                commit: c.commit.clone(),
                sha256: library::sha256_hex(&png),
                bytes: png.len() as u64,
            });
        } else {
            c.fail(Stage::Icon, format!("{path} is not a PNG image"));
        }
    }
    match manifest.license.as_deref() {
        Some(l) if !l.trim().is_empty() => {
            if let Some(why) = license_problem(l, license_url) {
                c.fail(Stage::LicenseFormat, format!("the license {why}"));
            }
        }
        _ => c.fail(Stage::LicenseMissing, "the manifest states no license"),
    }
    let raw: Value = package
        .files
        .get(plugin_host::MANIFEST_FILE)
        .and_then(|b| serde_json::from_slice(b).ok())
        .unwrap_or(Value::Null);
    let requires = manifest
        .requires
        .iter()
        .enumerate()
        .map(|(n, r)| ListedRequirement {
            id: r.id.clone(),
            range: raw["requires"][n]["range"]
                .as_str()
                .map_or_else(|| r.range.to_string(), str::to_owned),
        })
        .collect();
    c.fetched = Some(Fetched {
        sha256,
        bytes: body.len() as u64,
        path: entry.package.clone(),
        hew_range: raw["hew"].as_str().map(str::to_owned),
        requires,
        package,
    });
    c
}

/// The ids more than one entry of the index names (I17).
fn duplicates(entries: &[PluginEntry]) -> BTreeSet<&str> {
    let mut seen = BTreeSet::new();
    entries
        .iter()
        .map(|e| e.id.as_str())
        .filter(|id| !seen.insert(*id))
        .collect()
}

// ---- check (I20) ---------------------------------------------------------

/// What `catalog check` found for a source's plugins.
#[derive(Default)]
pub(super) struct Checked {
    pub failures: Vec<CheckFailure>,
    /// The lines the maintainer reads: each readable plugin's authority.
    pub printout: String,
}

pub(super) fn check(
    source: &SourceRef,
    commit: Option<&str>,
    index: &SourceIndex,
    fetcher: &dyn Fetcher,
) -> Checked {
    let dup = duplicates(&index.plugins);
    let mut out = Checked::default();
    for entry in &index.plugins {
        let c = if dup.contains(entry.id.as_str()) {
            let mut c = Candidate::new(entry, source, commit);
            c.fail(Stage::Duplicate, "more than one entry has this id");
            c
        } else {
            examine(entry, source, commit, index.license_url.as_deref(), fetcher)
        };
        if let Some(f) = &c.fetched {
            describe(&mut out.printout, f);
        }
        out.failures.extend(c.failure());
    }
    out
}

fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

/// A printout line, or one item of a list in it. It is cleaned and never cut:
/// the maintainer lists a plugin on what these lines say, so nothing a
/// manifest declares may fall off the end of one.
fn whole(text: &str) -> String {
    clean_text(text, usize::MAX)
}

/// A labelled list of a printout, one item to a line. The `- ` keeps an
/// item, which is manifest text, from starting a line.
fn listed(out: &mut String, label: &str, items: impl IntoIterator<Item = String>) {
    let mut items = items.into_iter().peekable();
    let empty = items.peek().is_none();
    out.push_str(&format!("  {label}:{}\n", if empty { " none" } else { "" }));
    for item in items {
        out.push_str(&format!("    - {}\n", whole(&item)));
    }
}

/// One plugin's permissions, flags and authority summary. Manifest text is
/// untrusted, so each line is cleaned.
fn describe(out: &mut String, f: &Fetched) {
    let manifest = &f.package.manifest;
    let a = authority_of_package(&f.package);
    let field = |out: &mut String, label: &str, value: &str| {
        out.push_str(&format!("  {}\n", whole(&format!("{label}: {value}"))));
    };
    out.push_str(&whole(&format!(
        "plugin {} {}",
        manifest.id, manifest.version
    )));
    out.push('\n');
    field(out, "name", &a.name);
    listed(out, "permissions", a.permissions);
    listed(out, "optional permissions", a.optional_permissions);
    field(out, "startup", yes_no(a.startup));
    field(out, "windows", yes_no(a.windows));
    field(
        out,
        "activationReason",
        a.activation_reason.as_deref().unwrap_or("none"),
    );
    listed(
        out,
        "commands",
        a.commands
            .iter()
            .map(|c| format!("{} ({}, needs {})", c.id, c.class, c.permission)),
    );
    listed(out, "contributes", a.contributes);
    listed(
        out,
        "requires",
        f.requires.iter().map(|r| format!("{} {}", r.id, r.range)),
    );
}

// ---- build ---------------------------------------------------------------

/// The files a build reads before it makes any request.
pub(super) struct Inputs {
    record: Vec<ListedPlugin>,
    /// `accepted.json`: id, version, SHA-256.
    accepted: BTreeSet<(String, String, String)>,
    /// `blocked.json`.
    blocked: Vec<BlockedEntry>,
}

/// An optional list file of the checkout: absent is empty.
fn read_optional_array(checkout: &Path, file: &str) -> Result<Vec<Value>, BuildError> {
    if matches!(checkout.join(file).try_exists(), Ok(false)) {
        return Ok(Vec::new());
    }
    match read_json(checkout, file)? {
        Value::Array(a) => Ok(a),
        _ => Err(bad_list(file, "not a JSON array")),
    }
}

fn read_accepted(checkout: &Path) -> Result<BTreeSet<(String, String, String)>, BuildError> {
    const FILE: &str = "accepted.json";
    read_optional_array(checkout, FILE)?
        .iter()
        .map(|e| {
            only_keys(e, &["id", "version", "sha256"], FILE)?;
            let s = |k: &str| e.get(k).and_then(Value::as_str).map(str::to_owned);
            match (s("id"), s("version"), s("sha256")) {
                (Some(id), Some(version), Some(sha256)) => Ok((id, version, sha256)),
                _ => Err(bad_list(FILE, "an entry needs id, version and sha256")),
            }
        })
        .collect()
}

/// An entry of `file` that is not an object, or has a key outside `keys`,
/// fails the build: a misspelled `version` would block every version.
fn only_keys(entry: &Value, keys: &[&str], file: &str) -> Result<(), BuildError> {
    let Some(object) = entry.as_object() else {
        return Err(bad_list(file, "an entry is not an object"));
    };
    match object.keys().find(|k| !keys.contains(&k.as_str())) {
        Some(k) => Err(bad_list(file, format!("an entry has an unknown key {k:?}"))),
        None => Ok(()),
    }
}

/// `blocked.json`. A defect fails the build, so a block is never written
/// wider or narrower than it was meant.
fn read_blocked(checkout: &Path) -> Result<Vec<BlockedEntry>, BuildError> {
    const FILE: &str = "blocked.json";
    read_optional_array(checkout, FILE)?
        .into_iter()
        .map(|e| {
            only_keys(&e, &["id", "version", "reason", "link"], FILE)?;
            let entry: BlockedEntry = serde_json::from_value(e)
                .map_err(|e| bad_list(FILE, format!("an entry is not a block ({e})")))?;
            let version_ok = entry
                .version
                .as_deref()
                .is_none_or(|v| Version::parse(v).is_ok());
            let link_ok = entry.link.as_deref().is_none_or(|l| {
                Url::parse(l).is_ok_and(|u| u.scheme() == "https" && u.host_str().is_some())
            });
            if validate_plugin_id(&entry.id).is_err() || !version_ok || !link_ok {
                return Err(bad_list(
                    FILE,
                    format!("the block of {:?} has a bad id, version or link", entry.id),
                ));
            }
            Ok(entry)
        })
        .collect()
}

/// The validator of `accepted.json` and `blocked.json` that the build runs,
/// alone, for `catalog check --catalog`.
pub(super) fn check_lists(checkout: &Path) -> Result<(), BuildError> {
    // A missing folder would read as two absent files, and pass.
    if !checkout.is_dir() {
        return Err(BuildError::Io(format!(
            "{}: not a folder",
            checkout.display()
        )));
    }
    read_accepted(checkout)?;
    read_blocked(checkout)?;
    Ok(())
}

/// A previous list, only when every plugin and version in it was read: one
/// the parser drops would lose its pin and its id's owner.
fn read_record(bytes: &[u8]) -> Option<Vec<ListedPlugin>> {
    let list = parse_list(bytes).ok()?;
    let raw: Value = serde_json::from_slice(bytes).ok()?;
    let raw = raw.get("plugins")?.as_array()?;
    let whole = raw.len() == list.plugins.len()
        && raw.iter().zip(&list.plugins).all(|(r, p)| {
            r.get("versions")
                .and_then(Value::as_array)
                .is_some_and(|v| v.len() == p.versions.len())
        });
    whole.then_some(list.plugins)
}

/// Reads the previous `plugin-list.json` (I25), `accepted.json` and
/// `blocked.json`.
pub(super) fn load(
    checkout: &Path,
    previous: Option<&Path>,
    first: bool,
) -> Result<Inputs, BuildError> {
    let bytes = match previous.map(|d| std::fs::read(d.join(LIST_FILE))) {
        None => None,
        Some(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => None,
        Some(Err(e)) => return Err(BuildError::Io(format!("{LIST_FILE}: {e}"))),
        Some(Ok(b)) => Some(b),
    };
    let record = match bytes.as_deref().map(read_record) {
        Some(Some(plugins)) => plugins,
        _ if first => Vec::new(),
        Some(None) => return Err(bad_list(LIST_FILE, "the previous list does not parse")),
        None => {
            return Err(bad_list(
                LIST_FILE,
                "there is no previous list; the first build needs --first-plugin-list",
            ));
        }
    };
    Ok(Inputs {
        record,
        accepted: read_accepted(checkout)?,
        blocked: read_blocked(checkout)?,
    })
}

/// What a build writes for the plugins.
pub(super) struct Output {
    pub list: Vec<u8>,
    /// `held.json`, when any version is held.
    pub held: Option<Vec<u8>>,
    pub failures: Vec<CheckFailure>,
}

fn semver_of(version: &ListedVersion) -> Option<Version> {
    Version::parse(&version.version).ok()
}

/// The highest version `of` admits.
fn newest(plugin: &ListedPlugin, of: impl Fn(Status) -> bool) -> Option<&ListedVersion> {
    plugin
        .versions
        .iter()
        .filter(|v| of(v.status))
        .max_by_key(|v| semver_of(v))
}

/// The plugin's own fields, from the manifest of its newest `ok` version.
/// The text is cleaned and cut to what the view shows, and a link the view
/// would drop is left out.
fn set_metadata(plugin: &mut ListedPlugin, package: &Package) {
    let manifest = &package.manifest;
    let catalogs = plugin_host::package::english_catalogs(package);
    plugin.name = clean_text(&authority_of_package(package).name, MAX_NAME_CHARS);
    let description = manifest
        .description
        .as_ref()
        .map_or_else(String::new, |d: &LocalizableString| {
            english(d, &catalogs, "")
        });
    plugin.description = clean_text(&description, MAX_DESCRIPTION_CHARS);
    let author = manifest.author.as_ref();
    plugin.author = ListedAuthor {
        name: author.map_or_else(String::new, |a| clean_text(&a.name, MAX_NAME_CHARS)),
        url: author.and_then(|a| a.url.as_deref()).and_then(https),
    };
    plugin.homepage = manifest.homepage.as_deref().and_then(https);
    let license = manifest.license.as_deref().unwrap_or_default();
    plugin.license = clean_text(license, MAX_LICENSE_CHARS);
    plugin.shop = shop_of(manifest);
}

/// What a pinned file answered (I18): the bytes when they still match, the
/// new status, or nothing when the answer says neither.
fn pinned(
    source: &SourceRef,
    v: &ListedVersion,
    fetcher: &dyn Fetcher,
) -> Option<(Status, Option<Vec<u8>>)> {
    let url = sources::file_url(source, &v.package, v.commit.as_deref()).ok()?;
    match fetcher.get(url.as_str(), v.bytes as usize, WEB_ORIGIN, None) {
        Ok(r) if r.body.len() as u64 == v.bytes && library::sha256_hex(&r.body) == v.sha256 => {
            Some((Status::Ok, Some(r.body)))
        }
        Ok(_) | Err(FetchError::TooLarge | FetchError::HttpStatus(404 | 410)) => {
            Some((Status::Gone, None))
        }
        Err(_) => None,
    }
}

/// Fetches the newest `ok` version and every `gone` one from their pins.
fn check_pins(
    plugin: &mut ListedPlugin,
    source: &SourceRef,
    released: &BTreeSet<String>,
    index: Option<&SourceIndex>,
    fetcher: &dyn Fetcher,
) {
    let newest_ok = newest(plugin, |s| s == Status::Ok).map(|v| v.version.clone());
    let mut returned = Vec::new();
    for v in &mut plugin.versions {
        let is_newest = Some(&v.version) == newest_ok.as_ref();
        if !is_newest && v.status != Status::Gone {
            continue;
        }
        if let Some((status, body)) = pinned(source, v, fetcher) {
            v.status = status;
            if let Some(body) = body {
                returned.push((v.version.clone(), body));
            }
        }
    }
    let Some(current) = newest(plugin, |s| s == Status::Ok).cloned() else {
        return;
    };
    let Some(package) = returned
        .iter()
        .find(|(v, _)| *v == current.version)
        .and_then(|(_, body)| read_package(body).ok())
    else {
        return;
    };
    set_metadata(plugin, &package);
    // A version released from held brings its own icon, which only the
    // source's entry for it names.
    if released.contains(&current.version)
        && let Some(entry) = index.and_then(|i| {
            i.plugins
                .iter()
                .find(|e| e.id == plugin.id && e.version == current.version)
        })
    {
        let mut c = Candidate::new(entry, source, current.commit.as_deref());
        plugin.icon = entry.icon.as_ref().and_then(|path| {
            let png = get(&mut c, fetcher, source, path, ICON_CAP, Stage::Icon)?;
            png.starts_with(PNG_MAGIC).then(|| ListedIcon {
                path: path.clone(),
                commit: current.commit.clone(),
                sha256: library::sha256_hex(&png),
                bytes: png.len() as u64,
            })
        });
    }
}

/// A source of `plugins.json`, as this run read it.
struct Listed<'a> {
    source: SourceRef,
    read: Option<&'a Inspection>,
    /// Every request for this source goes through its budget.
    budget: &'a Budget<'a>,
}

/// The `plugins.json` sources that are not removed, one per source.
fn listed_sources<'a>(
    references: &[String],
    removed: &[Value],
    reads: &'a BTreeMap<String, Inspection>,
    budgets: &'a BTreeMap<String, Budget<'a>>,
) -> Vec<Listed<'a>> {
    let mut references: Vec<&String> = references.iter().collect();
    references.sort();
    let mut out: Vec<Listed> = Vec::new();
    for reference in references {
        let Some(source) = one_source(reference) else {
            continue;
        };
        let is_removed = removed
            .iter()
            .filter_map(|e| e["source"].as_str())
            .any(|r| same_source(r, reference));
        if is_removed
            || out
                .iter()
                .any(|l| sources::same_source_ignoring_ref(&l.source, &source))
        {
            continue;
        }
        let Some(budget) = budgets.get(reference) else {
            continue;
        };
        out.push(Listed {
            source,
            read: reads.get(reference),
            budget,
        });
    }
    out
}

/// The checks of I19 for every new entry of every listed source.
fn candidates(listed: &[Listed], record: &[ListedPlugin]) -> Vec<Candidate> {
    // Ids new in this run, claimed by the first source that passes.
    let mut claims: BTreeMap<String, String> = BTreeMap::new();
    let mut out = Vec::new();
    for l in listed {
        let Some(read) = l.read else { continue };
        let Some(index) = &read.index else { continue };
        let stored = without_ref(&l.source);
        let commit = read.commit.as_deref();
        let dup = duplicates(&index.plugins);
        for entry in &index.plugins {
            // The rest wait for a later build, without a line each.
            if l.budget.stopped().is_some() {
                break;
            }
            if dup.contains(entry.id.as_str()) {
                let mut c = Candidate::new(entry, &l.source, commit);
                c.fail(Stage::Duplicate, "more than one entry has this id");
                out.push(c);
                continue;
            }
            let have = record.iter().find(|p| p.id == entry.id);
            let own = have.is_some_and(|p| same_source(&p.source, &stored));
            let version = Version::parse(&entry.version).ok();
            let recorded = have.filter(|_| own).and_then(|p| {
                p.versions
                    .iter()
                    .find(|v| version.is_some() && semver_of(v) == version)
            });
            // A recorded version with the same hash is left alone.
            if recorded.is_some_and(|v| v.sha256 == entry.sha256) {
                continue;
            }
            // A git source's version is pinned to a commit, so there is
            // nothing to record without one (a rate-limited lookup).
            if l.source.kind != Kind::Web && commit.is_none() {
                let mut c = Candidate::new(entry, &l.source, None);
                c.fail(Stage::RateLimited, "the commit lookup was rate-limited");
                out.push(c);
                continue;
            }
            let commit = commit.filter(|_| l.source.kind != Kind::Web);
            let license_url = index.license_url.as_deref();
            let mut c = examine(entry, &l.source, commit, license_url, l.budget);
            let owner = match have {
                Some(p) => Some(&p.source),
                None => claims.get(&entry.id),
            };
            if owner.is_some_and(|o| !same_source(o, &stored)) {
                c.fail(Stage::IdTaken, "another source owns this id");
            } else if recorded.is_some() {
                c.fail(
                    Stage::VersionChanged,
                    "a recorded version's bytes never change",
                );
            } else if let (Some(p), Some(v)) = (have, &version)
                && Version::parse(&p.highest)
                    .is_ok_and(|h| v.cmp_precedence(&h) != std::cmp::Ordering::Greater)
            {
                c.fail(
                    Stage::VersionOrder,
                    format!("the version is not higher than {}", p.highest),
                );
            }
            if c.fails.is_empty() {
                claims.insert(c.id.clone(), c.source.clone());
            }
            out.push(c);
        }
    }
    out
}

/// `plugin_requires_unlisted`: a required id is listed already with a
/// version to install, or this run records one that is not held. Sources may
/// require each other in any order, so this runs after all of them, until
/// nothing else falls out.
fn check_requirements(
    candidates: &mut [Candidate],
    listed: &BTreeSet<String>,
    installable: &[bool],
) {
    let mut passing: BTreeSet<usize> = (0..candidates.len())
        .filter(|&i| candidates[i].fails.is_empty())
        .collect();
    loop {
        let known: BTreeSet<&str> = listed
            .iter()
            .map(String::as_str)
            .chain(
                passing
                    .iter()
                    .filter(|&&i| installable[i])
                    .map(|&i| candidates[i].id.as_str()),
            )
            .collect();
        let fallen: Vec<usize> = passing
            .iter()
            .copied()
            .filter(|&i| missing(&candidates[i], &known).is_some())
            .collect();
        if fallen.is_empty() {
            break;
        }
        for i in fallen {
            passing.remove(&i);
        }
    }
    let known: BTreeSet<String> = listed
        .iter()
        .cloned()
        .chain(
            passing
                .iter()
                .filter(|&&i| installable[i])
                .map(|&i| candidates[i].id.clone()),
        )
        .collect();
    let known: BTreeSet<&str> = known.iter().map(String::as_str).collect();
    for c in candidates {
        if let Some(id) = missing(c, &known) {
            c.fail(
                Stage::RequiresUnlisted,
                format!("it requires {id}, which is not a listed plugin with a version to install"),
            );
        }
    }
}

/// The first requirement of `c` that `known` lacks.
fn missing(c: &Candidate, known: &BTreeSet<&str>) -> Option<String> {
    c.fetched
        .as_ref()?
        .requires
        .iter()
        .find(|r| !known.contains(r.id.as_str()))
        .map(|r| r.id.clone())
}

/// Why a candidate would be recorded `held`: it gains authority over the
/// newest `ok` or `gone` version (I21) or declares a window, and
/// `accepted.json` does not name it. `None` when it is recorded `ok`, or was
/// never fetched.
fn held_for(record: &[ListedPlugin], c: &Candidate, inputs: &Accepted) -> Option<String> {
    let f = c.fetched.as_ref()?;
    let version = f.package.manifest.version.to_string();
    let authority = authority_of_package(&f.package);
    let mut gained = record
        .iter()
        .find(|p| p.id == c.id)
        .and_then(|p| newest(p, |s| s != Status::Held))
        .map(|b| authority_gained(&authority, &b.authority))
        .unwrap_or_default();
    // A window's script can send what the plugin reads in some engines, so a
    // maintainer reads every version that declares one, first or not.
    if authority.windows {
        gained.push(Reason::DeclaresWindow);
    }
    let accepted = inputs.contains(&(c.id.clone(), version, f.sha256.clone()));
    (!gained.is_empty() && !accepted).then(|| {
        gained
            .iter()
            .filter_map(|r| serde_json::to_value(r).ok()?.as_str().map(str::to_owned))
            .collect::<Vec<_>>()
            .join(", ")
    })
}

/// Adds a version that passed every check to the record, `held` when
/// [`held_for`] names a reason.
fn add_version(record: &mut Vec<ListedPlugin>, c: Candidate, inputs: &Accepted, built: &str) {
    let held_for = held_for(record, &c, inputs);
    let Some(f) = c.fetched else { return };
    let manifest = &f.package.manifest;
    let version = manifest.version.to_string();
    let authority = authority_of_package(&f.package);
    let at = match record.iter().position(|p| p.id == c.id) {
        Some(at) => at,
        None => {
            record.push(ListedPlugin {
                id: c.id.clone(),
                source: c.source,
                listed: true,
                name: String::new(),
                description: String::new(),
                author: ListedAuthor {
                    name: String::new(),
                    url: None,
                },
                homepage: None,
                license: String::new(),
                icon: None,
                shop: false,
                highest: version.clone(),
                versions: Vec::new(),
            });
            record.len() - 1
        }
    };
    let plugin = &mut record[at];
    let status = if held_for.is_some() {
        Status::Held
    } else {
        Status::Ok
    };
    if status == Status::Ok {
        set_metadata(plugin, &f.package);
        plugin.icon = c.icon;
    }
    plugin.versions.push(ListedVersion {
        version,
        commit: c.commit,
        package: f.path,
        sha256: f.sha256,
        bytes: f.bytes,
        hew_range: f.hew_range,
        api: u64::from(manifest.api),
        permissions: authority.permissions.clone(),
        optional_permissions: authority.optional_permissions.clone(),
        startup: authority.startup,
        windows: authority.windows,
        requires: f.requires,
        authority,
        status,
        held_for,
        seen: built.to_owned(),
    });
}

type Accepted = BTreeSet<(String, String, String)>;

/// Raises `highest`, drops held versions a newer `ok` one passed, and keeps
/// the newest ten and the baseline.
fn settle(plugin: &mut ListedPlugin) {
    if let Some(top) = newest(plugin, |s| s != Status::Held).and_then(semver_of)
        && !Version::parse(&plugin.highest).is_ok_and(|h| h > top)
    {
        plugin.highest = top.to_string();
    }
    let newest_ok = newest(plugin, |s| s == Status::Ok).and_then(semver_of);
    plugin
        .versions
        .retain(|v| v.status != Status::Held || semver_of(v) > newest_ok);
    plugin
        .versions
        .sort_by_key(|v| std::cmp::Reverse(semver_of(v)));
    if plugin.versions.len() > KEEP_VERSIONS {
        let older = plugin.versions.split_off(KEEP_VERSIONS);
        // The baseline held versions are compared with stays, however many
        // held ones are above it, as one more than the ten: without it the
        // next version would be a first one, and released.
        if plugin.versions.iter().all(|v| v.status == Status::Held)
            && let Some(baseline) = older.into_iter().find(|v| v.status != Status::Held)
        {
            plugin.versions.push(baseline);
        }
    }
}

/// Drops `null` fields, which the list leaves out (I11).
fn without_nulls(v: &mut Value) {
    match v {
        Value::Object(m) => {
            m.retain(|_, v| !v.is_null());
            m.values_mut().for_each(without_nulls);
        }
        Value::Array(a) => a.iter_mut().for_each(without_nulls),
        _ => {}
    }
}

/// `blocked.json`, then a block of every plugin of a source removed as
/// critical (I24).
fn blocks(
    record: &[ListedPlugin],
    removed: &[Value],
    blocked: Vec<BlockedEntry>,
) -> Vec<BlockedEntry> {
    let mut out = blocked;
    for entry in removed
        .iter()
        .filter(|e| e["severity"].as_str() == Some("critical"))
    {
        let Some(source) = entry["source"].as_str() else {
            continue;
        };
        out.extend(
            record
                .iter()
                .filter(|p| same_source(&p.source, source))
                .map(|p| BlockedEntry {
                    id: p.id.clone(),
                    version: None,
                    reason: entry["reason"].as_str().unwrap_or_default().to_owned(),
                    link: entry["link"].as_str().map(str::to_owned),
                }),
        );
    }
    out
}

/// The new list and `held.json`. `references` are those of `plugins.json`
/// and `reads` what this run read of each.
pub(super) fn build(
    inputs: Inputs,
    references: &[String],
    removed: &[Value],
    reads: &BTreeMap<String, Inspection>,
    budgets: &BTreeMap<String, Budget>,
    built: &str,
) -> Result<Output, BuildError> {
    let Inputs {
        mut record,
        accepted,
        blocked,
    } = inputs;
    let listed = listed_sources(references, removed, reads, budgets);

    for plugin in &mut record {
        let source = listed
            .iter()
            .find(|l| same_source(&without_ref(&l.source), &plugin.source));
        plugin.listed = source.is_some();
        // Release what accepted.json names (I22).
        let mut released = BTreeSet::new();
        for v in &mut plugin.versions {
            let key = (plugin.id.clone(), v.version.clone(), v.sha256.clone());
            if v.status == Status::Held && accepted.contains(&key) {
                v.status = Status::Ok;
                v.held_for = None;
                released.insert(v.version.clone());
            }
        }
        // A source that is no longer listed is not requested.
        if let Some(l) = source
            && let Some(stored) = one_source(&plugin.source)
        {
            let index = l.read.and_then(|r| r.index.as_ref());
            check_pins(plugin, &stored, &released, index, l.budget);
        }
    }

    let mut new = candidates(&listed, &record);
    // A plugin with no installable version (held or gone) has nothing to
    // install, so a plugin that requires it is refused as unlisted.
    let listed_ids: BTreeSet<String> = record
        .iter()
        .filter(|p| p.listed && p.versions.iter().any(|v| v.status == Status::Ok))
        .map(|p| p.id.clone())
        .collect();
    let installable: Vec<bool> = new
        .iter()
        .map(|c| held_for(&record, c, &accepted).is_none())
        .collect();
    check_requirements(&mut new, &listed_ids, &installable);
    let mut failures = Vec::new();
    for c in new {
        match c.failure() {
            Some(f) => failures.push(f),
            None => add_version(&mut record, c, &accepted, built),
        }
    }

    record.iter_mut().for_each(settle);
    record.sort_by(|a, b| a.id.cmp(&b.id));
    let held: Vec<Value> = record
        .iter()
        .flat_map(|p| p.versions.iter().map(move |v| (p, v)))
        .filter(|(_, v)| v.status == Status::Held)
        .map(|(p, v)| {
            let reasons: Vec<&str> = v
                .held_for
                .as_deref()
                .unwrap_or_default()
                .split(", ")
                .collect();
            json!({ "id": p.id, "version": v.version, "sha256": v.sha256, "heldFor": reasons })
        })
        .collect();

    let blocked = blocks(&record, removed, blocked);
    let list = PluginList {
        hew: 1,
        built: built.to_owned(),
        plugins: record,
        blocked,
    };
    let mut value = serde_json::to_value(&list)
        .map_err(|e| BuildError::Io(format!("cannot write {LIST_FILE}: {e}")))?;
    without_nulls(&mut value);
    let bytes = to_file_bytes(&value);
    // A list over the cap is one Hew refuses, and the next build too.
    if bytes.len() > MAX_LIST_BYTES {
        let largest = value["plugins"]
            .as_array()
            .into_iter()
            .flatten()
            .max_by_key(|p| to_file_bytes(p).len())
            .and_then(|p| p["id"].as_str());
        let named = largest.map_or_else(String::new, |id| {
            format!("; the largest plugin entry is {id}")
        });
        return Err(BuildError::Io(format!(
            "{LIST_FILE} would be over 4 MB{named}"
        )));
    }
    Ok(Output {
        list: bytes,
        held: (!held.is_empty()).then(|| to_file_bytes(&Value::Array(held))),
        failures,
    })
}
