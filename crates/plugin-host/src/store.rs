//! The on-disk install store (feature `fs`): the desktop shell's and
//! `hew-cli`'s half. The web build keeps the same layout in OPFS.
//!
//! ```text
//! plugins/
//!   <id>/
//!     hew-plugin.json      the manifest the user consented to
//!     installed.json       the record (`Installed`)
//!     storage.json         the plugin's saved data (`storage_*`)
//!     files/…              the package's files (not for a folder install)
//!     previous/            the version before, with the same layout
//!   .staging/<id>-<token>/ an install being written; ignored by `list`
//! plugin-data/
//!   <id>/                  what a plugin keeps that is not its package
//!                          (`crate::data`): never touched by an install,
//!                          an update or a rollback
//! ```
//!
//! Every path the store touches is built from a validated plugin id and,
//! for package files, a path that passed [`crate::normalize_path`], so
//! nothing it reads or writes is outside `plugins/<id>/` (or, for a folder
//! install, outside that folder). An install is written whole into
//! `.staging/` and renamed into place; a failure part way leaves a staging
//! entry that `list` ignores and the next `stage` of the same id clears.
//!
//! A folder install (`InstallSource::Dir`) is read in place, and only
//! while developer mode is on (the host says which, [`DevMode`]). The
//! folder's canonical path, recorded when the person picked it, is the only
//! root: every read checks it again ([`read_jailed`]). When the folder's
//! manifest changes, [`apply_folder_manifest`] either refreshes the stored
//! copy (same permissions) or marks the record `needs_consent`, after
//! which nothing is read from the folder until the person reviews the
//! change ([`stage_review`], [`commit_review`]).
//!
//! A plugin's saved data belongs to the plugin, not to one version of it:
//! an update and a rollback carry the installed version's `storage.json`
//! to the version that takes its place, and uninstalling removes it with
//! the rest of the folder. Everything else a plugin keeps lives in the
//! sibling `plugin-data/<id>/` ([`crate::data`]), which no version swap
//! looks at and uninstalling removes first. Data left there for an id with
//! no folder in the store is removed when a host opens the store
//! ([`sweep_stranded`]).

use crate::index::command_permission;
use crate::installed::{INSTALLED_SCHEMA, InstallSource, Installed};
use crate::package::{MANIFEST_FILE, MAX_ENTRY_BYTES, Package};
use crate::{ConsentPayload, InstallError};
use plugin_manifest::{Manifest, PermissionName};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The app's identifier, the folder name its data lives under.
const APP_IDENTIFIER: &str = "com.hew3d.Hew";
/// The store's folder name inside the app's data folder.
const STORE_FOLDER: &str = "plugins";
/// Where installs are written before they are renamed into place.
const STAGING: &str = ".staging";
const INSTALLED_FILE: &str = "installed.json";
/// The plugin's saved data, a JSON object of string keys to string values.
const STORAGE_FILE: &str = "storage.json";
const FILES: &str = "files";
const PREVIOUS: &str = "previous";
/// How long a pending install waits for an answer.
pub const PENDING_TTL_MS: u64 = 10 * 60 * 1000;
/// The environment variable that moves the store (tests, and a developer
/// keeping a second store). It exists only in a preview build, with the
/// rest of this crate.
pub const PLUGIN_DIR_ENV: &str = "HEW_PLUGIN_DIR";

/// The record field that marks a folder plugin whose manifest changed in a
/// way the person has not reviewed. Kept in [`Installed::extra`], so it
/// needs no new record format.
pub const NEEDS_CONSENT: &str = "needs_consent";
/// The record field that says why [`NEEDS_CONSENT`] was set, one of
/// [`FOLDER_CHANGE_REASONS`].
pub const NEEDS_CONSENT_REASON: &str = "needs_consent_reason";
/// The record field that holds a block from the plugin list
/// ([`crate::Blocked`]).
const BLOCKED: &str = "blocked";
/// The record field that holds [`Origin::package_sha256`].
const PACKAGE_SHA256: &str = "package_sha256";
/// The record field that holds [`Origin::index_commit`].
const INDEX_COMMIT: &str = "index_commit";
/// Why a folder plugin waits for review: its permissions or optional
/// permissions differ; it newly asks to start with Hew; its manifest no
/// longer reads; it names another plugin; it now needs a Hew version or
/// other plugins that are not here; its name or the reason it gives for
/// starting with Hew changed; what its commands (or its other
/// contributions) may do changed; one of its commands now has the name
/// of another plugin's; or its manifest reads but holds something a new
/// package would be refused for.
pub const FOLDER_CHANGE_REASONS: &[&str] = &[
    "permissions_changed",
    "startup_added",
    "manifest_unreadable",
    "id_changed",
    "requirements_unmet",
    "consent_text_changed",
    "authority_changed",
    "command_name_taken",
    "package_refused",
];

/// Whether the host lets plugin code be read from a folder. Off, every
/// read of a folder install is refused `developer_mode_off`; installs from
/// a package are read either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DevMode {
    Off,
    On,
}

/// Whether a record carries the review marker. Anything there but an
/// explicit `false` counts as marked, so a damaged record stays blocked.
pub fn needs_consent(installed: &Installed) -> bool {
    installed
        .extra
        .get(NEEDS_CONSENT)
        .is_some_and(|v| v != &serde_json::Value::Bool(false))
}

/// The marker's reason, when it is one this build writes.
pub fn needs_consent_reason(installed: &Installed) -> Option<&'static str> {
    let reason = installed.extra.get(NEEDS_CONSENT_REASON)?.as_str()?;
    FOLDER_CHANGE_REASONS.iter().copied().find(|r| *r == reason)
}

fn clear_marker(extra: &mut BTreeMap<String, serde_json::Value>) {
    extra.remove(NEEDS_CONSENT);
    extra.remove(NEEDS_CONSENT_REASON);
}

/// `record` without its block, for comparing what a person consented to: a
/// block applied or lifted while they answer changes nothing they were
/// shown.
fn without_block(mut record: Installed) -> Installed {
    record.extra.remove(BLOCKED);
    record
}

/// `install_blocked` when the record carries a block. Anything under the
/// field counts, so a damaged block still blocks.
fn check_not_blocked(installed: &Installed) -> Result<(), InstallError> {
    match installed.extra.get(BLOCKED) {
        None => Ok(()),
        Some(block) => Err(InstallError::Blocked(
            block
                .get("reason")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_string(),
        )),
    }
}

/// The store's root folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginDir {
    root: PathBuf,
}

impl PluginDir {
    /// `HEW_PLUGIN_DIR` when set to an absolute path, else
    /// `app_data_dir()/plugins`. `None` when neither resolves.
    pub fn resolve() -> Option<PluginDir> {
        if let Some(dir) = std::env::var_os(PLUGIN_DIR_ENV) {
            let dir = PathBuf::from(dir);
            if dir.is_absolute() {
                return Some(PluginDir::at(dir));
            }
        }
        app_data_dir().map(|d| PluginDir::at(d.join(STORE_FOLDER)))
    }

    pub fn at(root: PathBuf) -> PluginDir {
        PluginDir { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `plugins/<id>`, for an id that passed the plugin id grammar.
    fn plugin(&self, id: &str) -> Result<PathBuf, InstallError> {
        checked_id(id)?;
        Ok(self.root.join(id))
    }

    fn staging(&self) -> PathBuf {
        self.root.join(STAGING)
    }

    /// The folder beside the store that holds what plugins keep that is
    /// not their package ([`crate::data`]): `plugin-data` beside a store
    /// folder named `plugins`, else `<name>.plugin-data` beside it, so two
    /// stores in one folder never share one. `None` when the store's root
    /// has no parent or no name that is text.
    pub fn data_root(&self) -> Option<PathBuf> {
        let name = self.root.file_name()?.to_str()?;
        let parent = self.root.parent()?;
        Some(if name == STORE_FOLDER {
            parent.join(crate::data::DATA_FOLDER)
        } else {
            parent.join(format!("{name}.{}", crate::data::DATA_FOLDER))
        })
    }
}

/// Tauri's `app_data_dir()` for `com.hew3d.Hew`, without a Tauri
/// dependency: macOS `~/Library/Application Support/com.hew3d.Hew`;
/// Windows `%APPDATA%\com.hew3d.Hew`; elsewhere `$XDG_DATA_HOME/com.hew3d.Hew`
/// or `~/.local/share/com.hew3d.Hew`.
pub fn app_data_dir() -> Option<PathBuf> {
    let absolute = |v: std::ffi::OsString| Some(PathBuf::from(v)).filter(|p| p.is_absolute());
    let base = if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .and_then(absolute)
            .map(|h| h.join("Library").join("Application Support"))
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").and_then(absolute)
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .and_then(absolute)
            .or_else(|| {
                std::env::var_os("HOME")
                    .and_then(absolute)
                    .map(|h| h.join(".local").join("share"))
            })
    };
    base.map(|b| b.join(APP_IDENTIFIER))
}

/// Where a staged package's bytes came from, beyond its
/// [`InstallSource`]: written into the new record's `extra` as
/// `package_sha256` and `index_commit`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Origin {
    /// SHA-256 of the package, 64 lowercase hex digits, when it came from
    /// a file or the index.
    pub package_sha256: Option<String>,
    /// The pinned commit, for a git source of the index.
    pub index_commit: Option<String>,
}

/// An install waiting for the user's answer. The package's bytes stay
/// here; only the token and the consent payload go to the page.
#[derive(Debug, Clone)]
pub struct Pending {
    pub token: String,
    pub package: Package,
    pub source: InstallSource,
    pub origin: Origin,
    pub consent: ConsentPayload,
    pub previous: Option<Installed>,
    pub created_at_ms: u64,
}

/// One row of [`list`]. Rows are few and short-lived, so the size gap
/// between the two variants costs nothing worth a box.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Listed {
    Installed {
        installed: Installed,
        manifest: Manifest,
        /// The earlier version to offer Roll back to: the one `previous/`
        /// holds, when its precedence is below the installed one.
        previous_version: Option<String>,
        /// The version `previous/` holds, when its precedence is above the
        /// installed one: what "Update to" brings back where the plugin list
        /// offers nothing. At most one of this and `previous_version` is set;
        /// neither for equal precedence or an unreadable `previous/`.
        kept_newer_version: Option<String>,
    },
    /// A folder named like a plugin whose record or manifest cannot be
    /// read: a newer Hew's record, say. Shown so it can be uninstalled;
    /// never rewritten.
    Unreadable { id: String, reason: String },
}

/// What the plugin index, git and URL sources will fetch through. Declared
/// for those sources; nothing implements it yet.
pub trait Fetcher {
    fn fetch_index(&self, url: &str) -> Result<Vec<u8>, String>;
    fn fetch_git(&self, url: &str, reference: &str, into: &Path) -> Result<(), String>;
    fn fetch_url(&self, url: &str) -> Result<Vec<u8>, String>;
}

pub(crate) fn io(e: std::io::Error) -> InstallError {
    InstallError::Io(e.to_string())
}

pub(crate) fn checked_id(id: &str) -> Result<(), InstallError> {
    plugin_manifest::validate_plugin_id(id).map_err(InstallError::Manifest)
}

/// A random token for a pending install: 128 bits from the standard
/// library's per-process random hash keys, as 32 lowercase hex digits.
fn new_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    (0..2u64)
        .map(|i| {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u64(i);
            h.write_u128(nanos);
            format!("{:016x}", h.finish())
        })
        .collect()
}

/// Whether `name` (an entry of `.staging/`) belongs to plugin `id`:
/// `<id>-<token>` exactly, with an optional `.<suffix>` the store adds for
/// its own scratch folders. `a.b-c-<token>` is not `a.b`'s.
fn staging_of(name: &str, id: &str) -> bool {
    let Some(rest) = name.strip_prefix(id).and_then(|r| r.strip_prefix('-')) else {
        return false;
    };
    let token = rest.split('.').next().unwrap_or(rest);
    token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Removes the staging entries of `id`. With `keep_stranded`, an entry
/// that may hold the only copy of an installed version is kept: one that
/// holds a `previous/` while `plugins/<id>/` is missing (an install or
/// rollback stopped after moving the current version into it), or a
/// `.old` entry while `plugins/<id>/previous/` is missing (the version
/// before, moved aside). [`purge`] removes everything.
fn clear_staging(dir: &PluginDir, id: &str, keep_stranded: bool) -> Result<(), InstallError> {
    let staging = dir.staging();
    let Ok(entries) = std::fs::read_dir(&staging) else {
        return Ok(());
    };
    let home = dir.root().join(id);
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !staging_of(name, id) {
            continue;
        }
        let path = entry.path();
        let stranded = (exists(&path.join(PREVIOUS)) && !exists(&home))
            || (name.ends_with(".old") && !exists(&home.join(PREVIOUS)));
        if keep_stranded && stranded {
            continue;
        }
        remove_any(&path)?;
    }
    Ok(())
}

/// Removes a file, a folder tree, or a link (never following it).
pub(crate) fn remove_any(path: &Path) -> Result<(), InstallError> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(path).map_err(io),
        Ok(_) => std::fs::remove_file(path).map_err(io),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io(e)),
    }
}

/// Writes `bytes` to `path` through a temporary file in the same folder
/// and a rename, so a reader never sees half a record.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), InstallError> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes).map_err(io)?;
    std::fs::rename(&tmp, path).map_err(io)
}

/// Reads a regular file of at most `cap` bytes, measured on the bytes
/// read; a link or anything else is refused.
pub(crate) fn read_capped(path: &Path, cap: usize) -> Result<Vec<u8>, InstallError> {
    let meta = std::fs::symlink_metadata(path).map_err(io)?;
    if !meta.file_type().is_file() {
        return Err(InstallError::PackagePathInvalid(path.display().to_string()));
    }
    let mut data = Vec::new();
    std::fs::File::open(path)
        .map_err(io)?
        .take(cap as u64 + 1)
        .read_to_end(&mut data)
        .map_err(io)?;
    if data.len() > cap {
        return Err(InstallError::PackageTooLarge);
    }
    Ok(data)
}

/// A folder plugin's recorded root, checked again: it must be an absolute
/// path that still exists as a folder (`folder_missing` otherwise), is not
/// itself a symbolic link, and canonicalizes to exactly itself, so no
/// folder on the way to it has become a link either
/// (`package_path_invalid`). A folder renamed while it is being resolved is
/// `folder_missing` too. Answers the root to read under.
pub fn checked_root(recorded: &Path) -> Result<PathBuf, InstallError> {
    checked_root_with(recorded, &|p| std::fs::canonicalize(p))
}

type Canonicalize<'a> = dyn Fn(&Path) -> std::io::Result<PathBuf> + 'a;

/// [`checked_root`], resolving through `canonicalize`.
fn checked_root_with(
    recorded: &Path,
    canonicalize: &Canonicalize<'_>,
) -> Result<PathBuf, InstallError> {
    let shown = || shown_path(recorded);
    if !recorded.is_absolute() {
        return Err(InstallError::PackagePathInvalid(shown()));
    }
    let meta =
        std::fs::symlink_metadata(recorded).map_err(|_| InstallError::FolderMissing(shown()))?;
    if meta.file_type().is_symlink() {
        return Err(InstallError::PackagePathInvalid(shown()));
    }
    if !meta.is_dir() {
        return Err(InstallError::FolderMissing(shown()));
    }
    let canonical = canonicalize(recorded).map_err(|_| InstallError::FolderMissing(shown()))?;
    if canonical != recorded {
        // Windows names a folder from an open handle, so one renamed since
        // it was looked at answers with its new name.
        if std::fs::symlink_metadata(recorded).is_err() {
            return Err(InstallError::FolderMissing(shown()));
        }
        return Err(InstallError::PackagePathInvalid(shown()));
    }
    Ok(canonical)
}

/// `path` as the text of a refusal shows it ([`crate::display_path`]).
fn shown_path(path: &Path) -> String {
    crate::display_path(&path.display().to_string()).into_owned()
}

/// The root of a folder the person just picked: not a link itself, a
/// folder, and then canonical.
fn picked_root(path: &Path) -> Result<PathBuf, InstallError> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|_| InstallError::FolderMissing(shown_path(path)))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(InstallError::PackagePathInvalid(shown_path(path)));
    }
    std::fs::canonicalize(path).map_err(|_| InstallError::FolderMissing(shown_path(path)))
}

/// Whether `rel` is a regular file under the folder `recorded`, by names
/// alone: the root passes [`checked_root`], every segment exists, none is a
/// symbolic link, folders on the way are folders and the last is a regular
/// file. Nothing is opened or read, so it is cheap enough for a list.
pub fn jailed_file_exists(recorded: &Path, rel: &str) -> bool {
    let Ok(root) = checked_root(recorded) else {
        return false;
    };
    let Ok(rel) = crate::normalize_path(rel) else {
        return false;
    };
    let segments: Vec<&str> = rel.split('/').collect();
    let mut at = root;
    for (n, segment) in segments.iter().enumerate() {
        at.push(segment);
        let Ok(meta) = std::fs::symlink_metadata(&at) else {
            return false;
        };
        let kind = meta.file_type();
        let last = n + 1 == segments.len();
        if kind.is_symlink() || (!last && !kind.is_dir()) || (last && !kind.is_file()) {
            return false;
        }
    }
    true
}

/// The one reader of a plugin's files: `rel` under `root`, a canonical
/// folder path ([`checked_root`]). `rel` passes [`crate::normalize_path`];
/// every segment under the root must exist and none may be a symbolic link
/// (folders on the way, a regular file at the end). The file is opened
/// once, and what was opened must be a regular file that canonicalizes to
/// a path inside the root; on Unix it must also be the very file the
/// checks saw and the file the canonical path names now (device and
/// inode), so a segment swapped for a link between the checks and the open
/// is refused rather than followed. Read to at most [`MAX_ENTRY_BYTES`]
/// (`package_too_large`). Anything else is `package_path_invalid`.
pub fn read_jailed(root: &Path, rel: &str) -> Result<Vec<u8>, InstallError> {
    read_jailed_capped(root, rel, MAX_ENTRY_BYTES)
}

/// [`read_jailed`] to at most `cap` bytes (`package_too_large`).
fn read_jailed_capped(root: &Path, rel: &str, cap: usize) -> Result<Vec<u8>, InstallError> {
    let rel = crate::normalize_path(rel)?;
    let invalid = || InstallError::PackagePathInvalid(rel.clone());
    let segments: Vec<&str> = rel.split('/').collect();
    let mut at = root.to_path_buf();
    let mut checked = None;
    for (n, segment) in segments.iter().enumerate() {
        at.push(segment);
        let meta = std::fs::symlink_metadata(&at).map_err(|_| invalid())?;
        let kind = meta.file_type();
        let last = n + 1 == segments.len();
        if kind.is_symlink() || (!last && !kind.is_dir()) || (last && !kind.is_file()) {
            return Err(invalid());
        }
        if last {
            checked = Some(meta);
        }
    }
    let checked = checked.ok_or_else(invalid)?;
    let file = std::fs::File::open(&at).map_err(|_| invalid())?;
    let opened = file.metadata().map_err(|_| invalid())?;
    if !opened.is_file() {
        return Err(invalid());
    }
    let canonical = std::fs::canonicalize(&at).map_err(|_| invalid())?;
    if canonical == root || !canonical.starts_with(root) {
        return Err(invalid());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let named = std::fs::metadata(&canonical).map_err(|_| invalid())?;
        let same =
            |a: &std::fs::Metadata, b: &std::fs::Metadata| a.dev() == b.dev() && a.ino() == b.ino();
        if !same(&opened, &checked) || !same(&opened, &named) {
            return Err(invalid());
        }
    }
    #[cfg(not(unix))]
    let _ = checked;
    let mut data = Vec::new();
    file.take(cap as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| invalid())?;
    if data.len() > cap {
        return Err(InstallError::PackageTooLarge);
    }
    Ok(data)
}

/// Reads an unpacked plugin folder under the same rules as a `.hewplugin`:
/// every file and folder name passes [`crate::normalize_path`], names that
/// collide under case folding are refused, a symbolic link (or any entry
/// that is not a regular file or folder) is `package_path_invalid`, and the
/// entry and size caps are measured on the bytes read. The folder itself
/// may not be a link. Every file is read through [`read_jailed`]. Then
/// [`crate::package_from_files`].
pub fn read_package_dir(path: &Path) -> Result<Package, InstallError> {
    read_folder(&picked_root(path)?)
}

/// [`read_package_dir`] under a canonical root.
fn read_folder(root: &Path) -> Result<Package, InstallError> {
    read_folder_over(root, None)
}

/// [`read_folder`] for a folder already installed, whose stored manifest is
/// `stored` ([`crate::package::package_from_files_over`]).
fn read_folder_over(root: &Path, stored: Option<&Manifest>) -> Result<Package, InstallError> {
    let mut files = BTreeMap::new();
    let mut folded = std::collections::BTreeSet::new();
    let mut entries = 0usize;
    let mut total = 0usize;
    let mut pending = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        // The folder being listed is still the one under the root, not a
        // link something put in its place since it was looked at.
        if std::fs::canonicalize(&dir).ok().as_deref() != Some(dir.as_path()) {
            return Err(InstallError::PackagePathInvalid(prefix));
        }
        let mut children: Vec<_> = std::fs::read_dir(&dir)
            .map_err(io)?
            .collect::<Result<_, _>>()
            .map_err(io)?;
        children.sort_by_key(std::fs::DirEntry::file_name);
        for child in children {
            entries += 1;
            if entries > crate::MAX_PACKAGE_ENTRIES {
                return Err(InstallError::PackageTooLarge);
            }
            let name = child.file_name();
            let Some(name) = name.to_str() else {
                return Err(InstallError::PackagePathInvalid(
                    name.to_string_lossy().into_owned(),
                ));
            };
            let rel = crate::normalize_path(&format!("{prefix}{name}"))?;
            if !folded.insert(rel.to_lowercase()) {
                return Err(InstallError::PackagePathInvalid(rel));
            }
            let kind = std::fs::symlink_metadata(child.path())
                .map_err(io)?
                .file_type();
            if kind.is_dir() {
                pending.push((child.path(), format!("{rel}/")));
            } else if kind.is_file() {
                let data = read_jailed(root, &rel)?;
                total += data.len();
                if total > crate::MAX_PACKAGE_BYTES {
                    return Err(InstallError::PackageTooLarge);
                }
                files.insert(rel, data);
            } else {
                return Err(InstallError::PackagePathInvalid(rel));
            }
        }
    }
    crate::package::package_from_files_over(files, stored)
}

/// One entry of a [`FolderSnapshot`]: its kind (`d` folder, `f` file, `l`
/// link, `o` anything else), size, and modification time.
pub type SnapshotEntry = (char, u64, Option<std::time::SystemTime>);

/// What a folder holds, by relative path, as far as a watcher compares it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderSnapshot(pub BTreeMap<String, SnapshotEntry>);

/// Lists a folder plugin's recorded folder for a watcher: the root is
/// checked as for a read ([`checked_root`]), no link is followed (a link is
/// listed as an entry and not entered), a folder that is no longer the
/// same path canonically stops the walk (`package_path_invalid`), and the
/// walk stops at the package caps: more than
/// [`crate::MAX_PACKAGE_ENTRIES`] entries, a file over
/// [`MAX_ENTRY_BYTES`], or more than [`crate::MAX_PACKAGE_BYTES`] in all is
/// `package_too_large`. An entry whose name is not valid UTF-8 is
/// `package_path_invalid`, as it is for the package reader. Only names and
/// metadata are read, never contents. `keep_going` is asked before each
/// entry; when it answers false the walk stops with `None`, so a caller
/// that was told to stop is not held by a long walk.
pub fn folder_snapshot(recorded: &Path) -> Result<FolderSnapshot, InstallError> {
    folder_snapshot_until(recorded, &|| true).map(|s| s.unwrap_or_default())
}

/// [`folder_snapshot`], asking `keep_going` before each entry.
pub fn folder_snapshot_until(
    recorded: &Path,
    keep_going: &dyn Fn() -> bool,
) -> Result<Option<FolderSnapshot>, InstallError> {
    folder_snapshot_with(recorded, keep_going, &|p| std::fs::canonicalize(p))
}

/// [`folder_snapshot_until`], resolving through `canonicalize`.
fn folder_snapshot_with(
    recorded: &Path,
    keep_going: &dyn Fn() -> bool,
    canonicalize: &Canonicalize<'_>,
) -> Result<Option<FolderSnapshot>, InstallError> {
    let root = checked_root_with(recorded, canonicalize)?;
    let mut out = BTreeMap::new();
    let mut total = 0u64;
    let mut pending = vec![(root.clone(), String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        // The root can go away after it was checked, while the walk is in
        // it or below it: that is a folder that is gone, like a root that
        // cannot be listed, not a path that points elsewhere.
        let root_gone = || dir == root || std::fs::symlink_metadata(&root).is_err();
        match canonicalize(&dir) {
            Ok(now) if now == dir => {}
            Err(_) if root_gone() => {
                return Err(InstallError::FolderMissing(shown_path(recorded)));
            }
            // The root renamed during the walk, answering with its new
            // name (see [`checked_root`]).
            Ok(_) if std::fs::symlink_metadata(&root).is_err() => {
                return Err(InstallError::FolderMissing(shown_path(recorded)));
            }
            _ => return Err(InstallError::PackagePathInvalid(prefix)),
        }
        let listing = std::fs::read_dir(&dir).map_err(|_| {
            if root_gone() {
                InstallError::FolderMissing(shown_path(recorded))
            } else {
                InstallError::PackagePathInvalid(prefix.clone())
            }
        })?;
        for child in listing {
            if !keep_going() {
                return Ok(None);
            }
            let Ok(child) = child else { continue };
            if out.len() >= crate::MAX_PACKAGE_ENTRIES {
                return Err(InstallError::PackageTooLarge);
            }
            // A name that is not text is refused, as the package reader
            // refuses it: two such names must not read as one key.
            let name = child.file_name();
            let Some(name) = name.to_str() else {
                return Err(InstallError::PackagePathInvalid(format!(
                    "{prefix}{}",
                    name.to_string_lossy()
                )));
            };
            let rel = format!("{prefix}{name}");
            // Gone between the listing and now: the next walk sees it.
            let Ok(meta) = std::fs::symlink_metadata(child.path()) else {
                continue;
            };
            let kind = meta.file_type();
            let tag = if kind.is_symlink() {
                'l'
            } else if kind.is_dir() {
                'd'
            } else if kind.is_file() {
                'f'
            } else {
                'o'
            };
            if tag == 'f' {
                if meta.len() > MAX_ENTRY_BYTES as u64 {
                    return Err(InstallError::PackageTooLarge);
                }
                total = total.saturating_add(meta.len());
                if total > crate::MAX_PACKAGE_BYTES as u64 {
                    return Err(InstallError::PackageTooLarge);
                }
            }
            if tag == 'd' {
                pending.push((child.path(), format!("{rel}/")));
            }
            let size = if tag == 'd' { 0 } else { meta.len() };
            out.insert(rel, (tag, size, meta.modified().ok()));
        }
    }
    Ok(Some(FolderSnapshot(out)))
}

/// Every installed plugin as `(record, manifest)`, sorted by id; plugins
/// that cannot be read are left out (see [`list`] for all of them).
fn readable(dir: &PluginDir) -> Vec<(Installed, Manifest)> {
    list(dir)
        .into_iter()
        .filter_map(|l| match l {
            Listed::Installed {
                installed,
                manifest,
                ..
            } => Some((installed, manifest)),
            Listed::Unreadable { .. } => None,
        })
        .collect()
}

/// What an install over `id` would replace: the installed record, with its
/// stored manifest; `None` when nothing is installed. The manifest is
/// `None` when the record reads but this Hew refuses the stored manifest
/// ([`plugin_manifest::parse`]), as after a rule became stricter: such a
/// plugin is listed unreadable, and installing over it keeps its record's
/// settings and its saved data. Anything else unreadable (a record a newer
/// Hew wrote, say) is `installed_unreadable`, and is never replaced.
fn replaceable(
    dir: &PluginDir,
    id: &str,
) -> Result<Option<(Installed, Option<Manifest>)>, InstallError> {
    match installed(dir, id) {
        Ok((record, manifest)) => Ok(Some((record, Some(manifest)))),
        Err(InstallError::NotInstalled(_)) => Ok(None),
        Err(e @ InstallError::InstalledUnreadable { .. }) => {
            let folder = dir.plugin(id)?;
            match (read_record(&folder, id), read_manifest_text(&folder, id)) {
                (Ok(record), Ok(text)) if plugin_manifest::parse(&text).is_err() => {
                    Ok(Some((record, None)))
                }
                _ => Err(e),
            }
        }
        Err(e) => Err(e),
    }
}

/// Checks `package` for installing from `source` and holds it for the
/// user's answer: a file or folder install may not claim a reserved id;
/// `manifest.hew` must admit `running`; `requires` must be installed and
/// acyclic; no command may have another installed plugin's command name
/// (`command_name_taken`, the rule a folder's refresh follows too); an
/// installed plugin of the same id must have a readable record (one a
/// newer Hew wrote is never replaced), though its stored manifest may be
/// one this Hew refuses. Clears any staging entry an
/// interrupted install of the same id left. The consent payload compares
/// against the installed version, if any.
pub fn stage(
    dir: &PluginDir,
    package: Package,
    source: InstallSource,
    origin: Origin,
    running: &semver::Version,
    now_ms: u64,
) -> Result<Pending, InstallError> {
    let manifest = &package.manifest;
    checked_id(&manifest.id)?;
    crate::check_source_id(manifest, &source)?;
    if !crate::hew_version_ok(manifest, running) {
        return Err(InstallError::HewVersionUnsupported {
            required: manifest
                .hew
                .as_ref()
                .map_or_else(String::new, ToString::to_string),
            running: running.to_string(),
        });
    }
    crate::check_requires(manifest, &readable(dir))?;
    check_command_names(dir, manifest)?;
    let previous = replaceable(dir, &manifest.id)?;
    clear_staging(dir, &manifest.id, true)?;
    // A review of a developer folder's unchanged manifest may still hold a
    // `network:` permission, which is never shown.
    let mut shown = manifest.clone();
    shown.permissions.retain(|p| !crate::consent::is_network(p));
    shown
        .optional_permissions
        .retain(|p| !crate::consent::is_network(p));
    let consent = crate::consent::consent_in(
        &shown,
        &source,
        previous.as_ref().map(|(i, _)| i),
        previous.as_ref().and_then(|(_, m)| m.as_ref()),
        None,
        &crate::package::english_catalogs(&package),
    );
    Ok(Pending {
        token: new_token(),
        package,
        source,
        origin,
        consent,
        previous: previous.map(|(i, _)| i),
        created_at_ms: now_ms,
    })
}

/// `names` without what is never granted. A review of a folder whose
/// manifest is the stored one may still read a `network:` permission.
fn grantable(names: &[PermissionName]) -> Vec<PermissionName> {
    names
        .iter()
        .filter(|p| !crate::consent::is_network(p))
        .cloned()
        .collect()
}

/// The record a fresh install, or an update over `previous`, writes. A
/// fresh install is enabled, with the manifest's permissions as its grant,
/// no optional grants, and startup not yet allowed. An update keeps the
/// installed `enabled`, `data_version` (its data has not been migrated
/// yet) and the optional grants the new manifest still declares; it keeps
/// `startup_allowed` unless the update newly asks to start with Hew. The
/// block and the origin of the replaced version are never carried over; the
/// origin written is this install's.
fn record_for(pending: &Pending, now_ms: u64) -> Installed {
    let manifest = &pending.package.manifest;
    let startup_newly = pending
        .consent
        .update
        .as_ref()
        .is_some_and(|u| u.startup_newly);
    let previous = pending.previous.as_ref();
    Installed {
        schema: INSTALLED_SCHEMA,
        id: manifest.id.clone(),
        version: manifest.version.clone(),
        source: pending.source.clone(),
        installed_at_ms: now_ms,
        grant: grantable(&manifest.permissions),
        optional_granted: previous
            .map(|p| {
                p.optional_granted
                    .iter()
                    .filter(|o| manifest.optional_permissions.contains(o))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default(),
        enabled: previous.is_none_or(|p| p.enabled),
        startup_allowed: previous.is_some_and(|p| p.startup_allowed) && !startup_newly,
        data_version: previous.map_or(manifest.data.version, |p| p.data_version),
        signer: None,
        // A fresh consent to the whole manifest answers any review that
        // was waiting.
        extra: {
            let mut extra = previous.map(|p| p.extra.clone()).unwrap_or_default();
            clear_marker(&mut extra);
            for key in [BLOCKED, PACKAGE_SHA256, INDEX_COMMIT] {
                extra.remove(key);
            }
            let origin = &pending.origin;
            for (key, value) in [
                (PACKAGE_SHA256, &origin.package_sha256),
                (INDEX_COMMIT, &origin.index_commit),
            ] {
                if let Some(value) = value {
                    extra.insert(key.to_string(), value.clone().into());
                }
            }
            extra
        },
    }
}

/// `accept: false` drops the pending install and writes nothing.
/// `accept: true` refuses `pending_expired` after [`PENDING_TTL_MS`],
/// refuses `pending_stale` when the installed record of the id is not the
/// one `stage` saw (`pending.previous`, none included; a block is not
/// compared), checks `requires`
/// again against what is installed now
/// (`dependency_missing`, `dependency_cycle`), then writes `plugins/.staging/<id>-<token>/{hew-plugin.json, installed.json,
/// files/…}`, moves an existing `plugins/<id>/` to the new install's
/// `previous/` (dropping any older `previous/`), and renames the staging
/// folder into place. A folder (`Dir`) install stores no `files/`: it is
/// read from the folder.
pub fn commit(
    dir: &PluginDir,
    pending: Pending,
    accept: bool,
    now_ms: u64,
) -> Result<Option<Installed>, InstallError> {
    commit_with(dir, pending, accept, now_ms, &mut |from, to| {
        std::fs::rename(from, to)
    })
}

/// Whether what an install of `pending` would replace is still what it was
/// staged against. A block that arrived since does not count.
fn install_unchanged(dir: &PluginDir, pending: &Pending) -> Result<bool, InstallError> {
    let now = replaceable(dir, &pending.package.manifest.id)?.map(|(record, _)| record);
    Ok(now.map(without_block) == pending.previous.clone().map(without_block))
}

/// [`install_unchanged`] for a folder review, whose record must also still
/// be the marked one of the same folder.
fn review_unchanged(current: &Installed, pending: &Pending) -> bool {
    Some(without_block(current.clone())) == pending.previous.clone().map(without_block)
        && current.source == pending.source
        && needs_consent(current)
}

/// Whether the installed record is still the one `pending` was staged
/// against, so that committing it would not be refused `pending_stale`. A
/// record that cannot be read is not.
pub fn pending_is_current(dir: &PluginDir, pending: &Pending) -> bool {
    if pending.consent.review {
        installed(dir, &pending.package.manifest.id)
            .is_ok_and(|(current, _)| review_unchanged(&current, pending))
    } else {
        install_unchanged(dir, pending).unwrap_or(false)
    }
}

/// How the store moves folders: `std::fs::rename`, or a stand-in that
/// fails on purpose in the tests below.
type Rename<'a> = &'a mut dyn FnMut(&Path, &Path) -> std::io::Result<()>;

fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

fn commit_with(
    dir: &PluginDir,
    pending: Pending,
    accept: bool,
    now_ms: u64,
    rename: Rename<'_>,
) -> Result<Option<Installed>, InstallError> {
    if !accept {
        return Ok(None);
    }
    if now_ms.saturating_sub(pending.created_at_ms) > PENDING_TTL_MS {
        return Err(InstallError::PendingExpired);
    }
    let id = pending.package.manifest.id.clone();
    let current = dir.plugin(&id)?;
    if !staging_of(&format!("{id}-{}", pending.token), &id) {
        return Err(InstallError::PendingUnknown);
    }
    // The consent compared against what was installed at `stage`; if that
    // changed (installed, removed, updated, rewritten), what the user
    // agreed to is no longer what this would do.
    if !install_unchanged(dir, &pending)? {
        return Err(InstallError::PendingStale);
    }
    // What else is installed may have changed too: a dependency
    // uninstalled, or one that now requires this plugin.
    crate::check_requires(&pending.package.manifest, &readable(dir))?;
    check_command_names(dir, &pending.package.manifest)?;
    let staging = dir.staging();
    std::fs::create_dir_all(&staging).map_err(io)?;
    let fresh = staging.join(format!("{id}-{}", pending.token));
    let aside = staging.join(format!("{id}-{}.old", pending.token));
    remove_any(&fresh)?;
    remove_any(&aside)?;
    std::fs::create_dir(&fresh).map_err(io)?;

    let record = record_for(&pending, now_ms);
    let written = write_install(&fresh, &pending, &record)
        .and_then(|()| carry_storage(&current, &fresh))
        .and_then(|()| commit_moves(&current, &fresh, &aside, rename));
    match written {
        Ok(discard) => {
            if discard {
                let _ = remove_any(&aside);
            }
            Ok(Some(record))
        }
        Err(e) => {
            // The moves were undone, so staging holds only the new copy;
            // unless an undo failed too, and the entry holds an installed
            // version, which stays for `clear_staging` to keep.
            if !exists(&fresh.join(PREVIOUS)) {
                let _ = remove_any(&fresh);
            }
            Err(e)
        }
    }
}

/// Writes the new install into its staging folder.
fn write_install(fresh: &Path, pending: &Pending, record: &Installed) -> Result<(), InstallError> {
    let manifest_bytes = pending
        .package
        .files
        .get(MANIFEST_FILE)
        .ok_or(InstallError::ManifestMissing)?;
    std::fs::write(fresh.join(MANIFEST_FILE), manifest_bytes).map_err(io)?;
    std::fs::write(fresh.join(INSTALLED_FILE), record.to_json()).map_err(io)?;
    if !matches!(pending.source, InstallSource::Dir { .. }) {
        let files = fresh.join(FILES);
        for (rel, bytes) in &pending.package.files {
            let rel = crate::normalize_path(rel)?;
            let target = rel.split('/').fold(files.clone(), |p, s| p.join(s));
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(io)?;
            }
            std::fs::write(&target, bytes).map_err(io)?;
        }
    }
    Ok(())
}

/// Moves a written install into place: the installed version's own
/// `previous/` aside to `aside`, the installed version into the new one's
/// `previous/`, the new one to `current`. A failed move undoes the ones
/// before it, best effort and in reverse order, so no version is left only
/// in staging. Answers whether `aside` holds an old `previous/` to remove.
fn commit_moves(
    current: &Path,
    fresh: &Path,
    aside: &Path,
    rename: Rename<'_>,
) -> Result<bool, InstallError> {
    let had_current = exists(current);
    let mut moved_previous = false;
    if had_current {
        if exists(&current.join(PREVIOUS)) {
            rename(&current.join(PREVIOUS), aside).map_err(io)?;
            moved_previous = true;
        }
        if let Err(e) = rename(current, &fresh.join(PREVIOUS)) {
            if moved_previous {
                let _ = rename(aside, &current.join(PREVIOUS));
            }
            return Err(io(e));
        }
    }
    if let Err(e) = rename(fresh, current) {
        if had_current {
            let _ = rename(&fresh.join(PREVIOUS), current);
            if moved_previous {
                let _ = rename(aside, &current.join(PREVIOUS));
            }
        }
        return Err(io(e));
    }
    Ok(moved_previous)
}

/// Reads the record of the installed plugin in `folder`.
fn read_record(folder: &Path, id: &str) -> Result<Installed, InstallError> {
    let record = match read_capped(&folder.join(INSTALLED_FILE), MAX_ENTRY_BYTES) {
        Ok(bytes) => bytes,
        Err(InstallError::Io(_)) if std::fs::symlink_metadata(folder).is_err() => {
            return Err(InstallError::NotInstalled(id.to_string()));
        }
        Err(e) => {
            return Err(InstallError::InstalledUnreadable {
                id: id.to_string(),
                reason: e.explanation(),
            });
        }
    };
    Installed::from_json(id, &record)
}

/// Reads the stored manifest's text from `folder`.
fn read_manifest_text(folder: &Path, id: &str) -> Result<String, InstallError> {
    let unreadable = |reason: String| InstallError::InstalledUnreadable {
        id: id.to_string(),
        reason,
    };
    let text = read_capped(&folder.join(MANIFEST_FILE), MAX_ENTRY_BYTES)
        .map_err(|e| unreadable(e.explanation()))?;
    String::from_utf8(text).map_err(|_| unreadable("the manifest is not text".into()))
}

/// Reads one installed plugin's record and manifest from `folder`. A
/// manifest holding lines a new package is refused for
/// ([`crate::package::check_acted_on`], a `network:` permission) reads all
/// the same, without those permissions.
fn read_installed(folder: &Path, id: &str) -> Result<(Installed, Manifest), InstallError> {
    let (installed, mut manifest) = read_installed_as_written(folder, id)?;
    manifest
        .permissions
        .retain(|p| !crate::consent::is_network(p));
    manifest
        .optional_permissions
        .retain(|p| !crate::consent::is_network(p));
    Ok((installed, manifest))
}

/// [`read_installed`] with the manifest whole, for comparing with a
/// developer folder's.
fn read_installed_as_written(
    folder: &Path,
    id: &str,
) -> Result<(Installed, Manifest), InstallError> {
    let installed = read_record(folder, id)?;
    let unreadable = |reason: String| InstallError::InstalledUnreadable {
        id: id.to_string(),
        reason,
    };
    let text = read_manifest_text(folder, id)?;
    let manifest = plugin_manifest::parse(&text).map_err(|e| unreadable(e.explanation()))?;
    if manifest.id != id {
        return Err(unreadable(format!(
            "its manifest names \"{}\"",
            manifest.id
        )));
    }
    Ok((installed, manifest))
}

/// Every plugin folder in the store, sorted by id. Entries whose name is
/// not a plugin id (`.staging/`, anything else) are ignored; a plugin
/// whose record or manifest cannot be read is listed as
/// [`Listed::Unreadable`].
pub fn list(dir: &PluginDir) -> Vec<Listed> {
    let Ok(entries) = std::fs::read_dir(dir.root()) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|n| plugin_manifest::validate_plugin_id(n).is_ok())
        .collect();
    ids.sort();
    ids.into_iter()
        .map(|id| {
            let folder = dir.root().join(&id);
            match read_installed(&folder, &id) {
                Ok((installed, manifest)) => {
                    let (mut previous_version, mut kept_newer_version) = (None, None);
                    if let Ok((kept, _)) = read_installed(&folder.join(PREVIOUS), &id) {
                        match kept.version.cmp_precedence(&installed.version) {
                            std::cmp::Ordering::Less => {
                                previous_version = Some(kept.version.to_string())
                            }
                            std::cmp::Ordering::Greater => {
                                kept_newer_version = Some(kept.version.to_string())
                            }
                            std::cmp::Ordering::Equal => {}
                        }
                    }
                    Listed::Installed {
                        previous_version,
                        kept_newer_version,
                        installed,
                        manifest,
                    }
                }
                Err(e) => Listed::Unreadable {
                    reason: match e {
                        InstallError::InstalledUnreadable { reason, .. } => reason,
                        other => other.explanation(),
                    },
                    id,
                },
            }
        })
        .collect()
}

/// One installed plugin's record and manifest: `not_installed` when there
/// is no such folder, `installed_unreadable` when it cannot be read.
pub fn installed(dir: &PluginDir, id: &str) -> Result<(Installed, Manifest), InstallError> {
    let folder = dir.plugin(id)?;
    if std::fs::symlink_metadata(&folder).is_err() {
        return Err(InstallError::NotInstalled(id.to_string()));
    }
    read_installed(&folder, id)
}

/// [`installed`] with the stored manifest whole.
fn installed_as_written(dir: &PluginDir, id: &str) -> Result<(Installed, Manifest), InstallError> {
    installed(dir, id)?;
    read_installed_as_written(&dir.plugin(id)?, id)
}

/// The record and manifest held in `previous/`: what [`rollback`] would
/// bring back. `not_installed` when the plugin is not installed,
/// `no_previous_version` when it has no `previous/`, and
/// `installed_unreadable` when that record cannot be read (a newer
/// schema, say).
pub fn previous(dir: &PluginDir, id: &str) -> Result<(Installed, Manifest), InstallError> {
    let folder = dir.plugin(id)?;
    if std::fs::symlink_metadata(&folder).is_err() {
        return Err(InstallError::NotInstalled(id.to_string()));
    }
    read_installed(&folder.join(PREVIOUS), id).map_err(|e| match e {
        InstallError::NotInstalled(_) => InstallError::NoPreviousVersion(id.to_string()),
        other => other,
    })
}

/// Where an installed plugin's files are read from: its store copy
/// (`plugins/<id>/files`), or the folder recorded at install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSource {
    root: PathBuf,
    folder: bool,
}

impl FileSource {
    /// Whether this is a folder install's folder.
    pub fn is_folder(&self) -> bool {
        self.folder
    }

    /// The recorded root (not yet checked again).
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// One file, through [`read_jailed`]. A folder's root is checked again
    /// first ([`checked_root`]); the store's own copy may sit under a
    /// linked folder (a moved data folder), so it is canonicalized, and only
    /// `files/` itself may not be a link.
    pub fn read(&self, rel: &str) -> Result<Vec<u8>, InstallError> {
        self.read_capped(rel, MAX_ENTRY_BYTES)
    }

    /// [`FileSource::read`] to at most `cap` bytes, itself at most
    /// [`MAX_ENTRY_BYTES`]; a larger file is `package_too_large`.
    pub fn read_capped(&self, rel: &str, cap: usize) -> Result<Vec<u8>, InstallError> {
        let root = if self.folder {
            checked_root(&self.root)?
        } else {
            let invalid = || InstallError::PackagePathInvalid(rel.to_string());
            let meta = std::fs::symlink_metadata(&self.root).map_err(|_| invalid())?;
            if !meta.is_dir() {
                return Err(invalid());
            }
            std::fs::canonicalize(&self.root).map_err(|_| invalid())?
        };
        read_jailed_capped(&root, rel, cap.min(MAX_ENTRY_BYTES))
    }
}

/// The `hew-plugin.json` of the folder recorded at `recorded`, read under
/// the same rules as every read of a folder plugin ([`checked_root`], then
/// [`read_jailed`]). For the shell's comparison of a folder's manifest
/// with the stored one, which may need to read it before the record that
/// names the folder is in place (a rollback, say).
pub fn folder_manifest(recorded: &Path) -> Result<Vec<u8>, InstallError> {
    read_jailed(&checked_root(recorded)?, MANIFEST_FILE)
}

/// Where plugin `id`'s files are read from, decided from its record alone
/// (no folder is touched): a folder install is refused
/// `developer_mode_off` while developer mode is off, and
/// `dev_consent_pending` while its record is marked [`NEEDS_CONSENT`].
pub fn file_source(dir: &PluginDir, id: &str, dev: DevMode) -> Result<FileSource, InstallError> {
    let (installed, _) = installed(dir, id)?;
    match &installed.source {
        InstallSource::Dir { path } => {
            if dev == DevMode::Off {
                return Err(InstallError::DeveloperModeOff);
            }
            if needs_consent(&installed) {
                return Err(InstallError::DevConsentPending(id.to_string()));
            }
            Ok(FileSource {
                root: PathBuf::from(path),
                folder: true,
            })
        }
        _ => Ok(FileSource {
            root: dir.plugin(id)?.join(FILES),
            folder: false,
        }),
    }
}

/// A package file by served path, jailed: `rel` is checked exactly as
/// package paths are, then read through [`file_source`] and
/// [`FileSource::read`]: from `files/<rel>` under the plugin's folder, or
/// `<folder>/<rel>` for a folder install. No part of the path may be a
/// symbolic link, the file must be a regular file inside that root, and it
/// is read to at most [`MAX_ENTRY_BYTES`]. A bad path is
/// `package_path_invalid`; a folder install's folder that is gone is
/// `folder_missing`.
pub fn read_file(
    dir: &PluginDir,
    id: &str,
    rel: &str,
    dev: DevMode,
) -> Result<Vec<u8>, InstallError> {
    crate::normalize_path(rel)?;
    file_source(dir, id, dev)?.read(rel)
}

/// What [`apply_folder_manifest`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderOutcome {
    /// Nothing in the store changed: the manifest is the stored one (only
    /// code or other files changed), or the record was already marked for
    /// the reason the folder still gives.
    Unchanged,
    /// The manifest changed only in fields that need no review; the stored
    /// copy (and the record's version) now follow it. The grant is kept.
    Refreshed,
    /// The record is now marked [`NEEDS_CONSENT`], for this reason (one of
    /// [`FOLDER_CHANGE_REASONS`]). Nothing else in the store changed.
    Marked(&'static str),
    /// The record was marked, and the folder's manifest no longer differs
    /// from the stored one in anything that needs review (the person fixed
    /// the typo, or undid the change): the marker is gone, and the stored
    /// copy follows the folder in the fields that need no review.
    Cleared,
}

fn sorted(names: &[PermissionName]) -> std::collections::BTreeSet<&str> {
    names.iter().map(PermissionName::as_str).collect()
}

/// Whether what the folder's commands may do changed: a command kept under
/// the same id now has another class or needs another permission, or an
/// added command carries a permission other than its class's default.
fn command_authority_changed(new: &Manifest, stored: &Manifest) -> bool {
    let before: BTreeMap<&str, &plugin_manifest::CommandContribution> = stored
        .contributes
        .commands
        .iter()
        .map(|c| (c.id.as_str(), c))
        .collect();
    new.contributes
        .commands
        .iter()
        .any(|c| match before.get(c.id.as_str()) {
            Some(old) => old.class != c.class || command_permission(old) != command_permission(c),
            None => {
                let mut default = c.clone();
                default.permission = None;
                command_permission(&default) != command_permission(c)
            }
        })
}

/// Whether anything a plugin contributes besides its commands changed:
/// `presave` and the contribution kinds no stage acts on yet. What they
/// will be allowed to do is not settled, so any change needs review.
fn other_contributions_changed(new: &Manifest, stored: &Manifest) -> bool {
    let strip = |m: &Manifest| {
        let mut c = m.contributes.clone();
        c.commands.clear();
        c
    };
    strip(new) != strip(stored)
}

/// The first namespaced command name (`<plugin-id>.<command-id>`) of
/// `manifest` that another installed plugin already declares. Command ids
/// may hold dots, so `com.acme` with `tool.run` and `com.acme.tool` with
/// `run` are one name, and the registry would refuse whichever registers
/// second. Checked against every installed plugin, enabled or not, so
/// turning one on later cannot collide either.
pub fn command_name_taken(manifest: &Manifest, others: &[(Installed, Manifest)]) -> Option<String> {
    let taken: std::collections::BTreeSet<String> = others
        .iter()
        .filter(|(i, _)| i.id != manifest.id)
        .flat_map(|(i, m)| {
            m.contributes
                .commands
                .iter()
                .map(move |c| format!("{}.{}", i.id, c.id))
        })
        .collect();
    manifest
        .contributes
        .commands
        .iter()
        .map(|c| format!("{}.{}", manifest.id, c.id))
        .find(|name| taken.contains(name))
}

/// Refuses `command_name_taken` when [`command_name_taken`] finds one
/// among what is installed now.
fn check_command_names(dir: &PluginDir, manifest: &Manifest) -> Result<(), InstallError> {
    match command_name_taken(manifest, &readable(dir)) {
        Some(name) => Err(InstallError::CommandNameTaken(name)),
        None => Ok(()),
    }
}

/// Why the folder's manifest (`found`; `None` when it cannot be read or
/// parsed) needs the person's review against the stored one, or `None`
/// when every difference only refreshes the stored copy. A field is
/// reviewed when it carries authority or the consent sheet showed it.
///
/// | Field | A change |
/// |---|---|
/// | (the file cannot be read or parsed) | review: `manifest_unreadable` |
/// | `id` | review: `id_changed` |
/// | `permissions`, `optionalPermissions` (as sets) | review: `permissions_changed` |
/// | `activation` newly holding `on_startup` | review: `startup_added` |
/// | `name` (on the consent sheet) | review: `consent_text_changed` |
/// | `activationReason` (on the consent sheet) | review: `consent_text_changed` |
/// | a kept command's `class` or `permission` | review: `authority_changed` |
/// | an added command whose `permission` is not its class's default | review: `authority_changed` |
/// | `contributes.presave` and every other `contributes` kind | review: `authority_changed` |
/// | `hew`, `requires` | review when the new ones are not met here (`requirements_unmet`); otherwise refresh |
/// | a command whose namespaced name another installed plugin declares | review: `command_name_taken` |
/// | anything else a new package would be refused for | review: `package_refused` |
/// | `contributes.commands` added (class default permission) or removed | refresh |
/// | a command's `summary`, `label`, `timeout_ms`, `concurrency`, `params`, `result`, `refusals` | refresh |
/// | `activation` otherwise (`on_startup` dropped, other events) | refresh |
/// | `version`, `main`, `icon`, `locales`, `description`, `author`, `license`, `homepage`, `source`, `api`, `data`, `agent`, `manifest` | refresh |
fn review_reason(
    dir: &PluginDir,
    id: &str,
    found: Option<&Manifest>,
    stored: &Manifest,
    running: &semver::Version,
) -> Option<&'static str> {
    use plugin_manifest::Activation::OnStartup;
    let Some(m) = found else {
        return Some("manifest_unreadable");
    };
    if m.id != id {
        return Some("id_changed");
    }
    if sorted(&m.permissions) != sorted(&stored.permissions)
        || sorted(&m.optional_permissions) != sorted(&stored.optional_permissions)
    {
        return Some("permissions_changed");
    }
    if m.activation.contains(&OnStartup) && !stored.activation.contains(&OnStartup) {
        return Some("startup_added");
    }
    if m.name != stored.name || m.activation_reason != stored.activation_reason {
        return Some("consent_text_changed");
    }
    if command_authority_changed(m, stored) || other_contributions_changed(m, stored) {
        return Some("authority_changed");
    }
    if (m.hew != stored.hew || m.requires != stored.requires)
        && (!crate::hew_version_ok(m, running) || crate::check_requires(m, &readable(dir)).is_err())
    {
        return Some("requirements_unmet");
    }
    if check_command_names(dir, m).is_err() {
        return Some("command_name_taken");
    }
    // A change nothing else reviews is still not taken in when a new package
    // would be refused for it; the row says why (`review_block`). The
    // installed copy's own manifest never is.
    if m != stored
        && crate::package::check_no_network(m)
            .and_then(|()| crate::package::check_acted_on(m))
            .is_err()
    {
        return Some("package_refused");
    }
    None
}

/// Settles a folder plugin's folder against the store, given what reading
/// its `hew-plugin.json` through the jail gave (`found`). The caller holds
/// whatever lock keeps other writers out. The shell runs it whenever the
/// folder changes and whenever the plugin starts being watched, so an edit
/// made while it was not watched is compared too.
///
/// A folder that is gone altogether is returned as `folder_missing` and
/// changes nothing. Otherwise the manifest is compared with the stored one
/// (`review_reason`, whose table lists every field):
///
/// - Something needs review: the record is marked [`NEEDS_CONSENT`] with
///   the reason. A record already marked for that reason is left as it
///   is; one marked for another reason takes the new one. The stored
///   manifest and the grant stay as they are.
/// - Nothing needs review: if the record was marked, the marker is cleared
///   (a mark describes a difference, and there is none now). If the
///   manifest differs from the stored copy at all, the stored copy is
///   replaced with its bytes and the record's `version` follows it. The
///   grant, the optional grants, `installed_at_ms` and everything else in
///   the record are kept. The manifest is written before the record, so
///   an interruption leaves any marker in place.
pub fn apply_folder_manifest(
    dir: &PluginDir,
    id: &str,
    found: Result<Vec<u8>, InstallError>,
    running: &semver::Version,
) -> Result<FolderOutcome, InstallError> {
    let (mut record, stored) = installed_as_written(dir, id)?;
    if !matches!(record.source, InstallSource::Dir { .. }) {
        return Ok(FolderOutcome::Unchanged);
    }
    let was_marked = needs_consent(&record);
    let bytes = match found {
        Ok(bytes) => Some(bytes),
        Err(e @ InstallError::FolderMissing(_)) => return Err(e),
        Err(_) => None,
    };
    let parsed = bytes.as_deref().and_then(|b| {
        std::str::from_utf8(b)
            .ok()
            .and_then(|t| plugin_manifest::parse(t).ok())
    });
    if let Some(reason) = review_reason(dir, id, parsed.as_ref(), &stored, running) {
        if was_marked && needs_consent_reason(&record) == Some(reason) {
            return Ok(FolderOutcome::Unchanged);
        }
        record
            .extra
            .insert(NEEDS_CONSENT.to_string(), serde_json::Value::Bool(true));
        record.extra.insert(
            NEEDS_CONSENT_REASON.to_string(),
            serde_json::Value::String(reason.to_string()),
        );
        write_record(dir, &record)?;
        return Ok(FolderOutcome::Marked(reason));
    }
    // No reason means the manifest was read and parsed.
    let (Some(manifest), Some(bytes)) = (parsed, bytes) else {
        return Ok(FolderOutcome::Unchanged);
    };
    let refresh = manifest != stored;
    if refresh {
        write_atomic(&dir.plugin(id)?.join(MANIFEST_FILE), &bytes)?;
    }
    if was_marked {
        clear_marker(&mut record.extra);
    }
    if was_marked || record.version != manifest.version {
        record.version = manifest.version.clone();
        write_record(dir, &record)?;
    }
    Ok(if was_marked {
        FolderOutcome::Cleared
    } else if refresh {
        FolderOutcome::Refreshed
    } else {
        FolderOutcome::Unchanged
    })
}

/// The recorded folder of folder plugin `id`, for the shell's own
/// comparison of its manifest ([`apply_folder_manifest`]) and nothing
/// else. Unlike [`file_source`] it answers for a marked record too, since
/// that comparison is what clears a mark. Refused `developer_mode_off`
/// while developer mode is off; `None` for a plugin that is not a folder
/// install. No folder is touched.
pub fn folder_of(
    dir: &PluginDir,
    id: &str,
    dev: DevMode,
) -> Result<Option<FileSource>, InstallError> {
    let (installed, _) = installed(dir, id)?;
    let InstallSource::Dir { path } = &installed.source else {
        return Ok(None);
    };
    if dev == DevMode::Off {
        return Err(InstallError::DeveloperModeOff);
    }
    Ok(Some(FileSource {
        root: PathBuf::from(path),
        folder: true,
    }))
}

/// Reads what the review of a folder plugin marked [`NEEDS_CONSENT`] will
/// show: its recorded folder read again under the package rules (no new
/// pick; the root checked as for any read). Changes nothing, so a host
/// calls it without holding its store lock, then [`stage_review`] under
/// it. Refused `developer_mode_off` while developer mode is off,
/// `no_review_pending` for a plugin that is not a marked folder install,
/// and `folder_id_changed` when the folder now names another plugin.
pub fn read_review(
    dir: &PluginDir,
    id: &str,
    dev: DevMode,
) -> Result<(Package, InstallSource), InstallError> {
    if dev == DevMode::Off {
        return Err(InstallError::DeveloperModeOff);
    }
    let (record, stored) = installed_as_written(dir, id)?;
    let InstallSource::Dir { path } = &record.source else {
        return Err(InstallError::NoReviewPending(id.to_string()));
    };
    if !needs_consent(&record) {
        return Err(InstallError::NoReviewPending(id.to_string()));
    }
    let root = checked_root(Path::new(path))?;
    let package = read_folder_over(&root, Some(&stored))?;
    if package.manifest.id != id {
        return Err(InstallError::FolderIdChanged(crate::clean_text(
            &package.manifest.id,
            crate::MAX_NAME_CHARS,
        )));
    }
    Ok((package, record.source))
}

/// Stages a review read by [`read_review`]: the record must still be the
/// marked folder install it was read from (`no_review_pending` otherwise),
/// then [`stage`] builds the consent against the installed record and
/// stored manifest, so it lists what was added and what was removed, and
/// the payload's `review` is set. The marker stays until
/// [`commit_review`].
pub fn stage_review(
    dir: &PluginDir,
    package: Package,
    source: InstallSource,
    running: &semver::Version,
    now_ms: u64,
) -> Result<Pending, InstallError> {
    let id = package.manifest.id.clone();
    let (record, _) = installed(dir, &id)?;
    if record.source != source || !needs_consent(&record) {
        return Err(InstallError::NoReviewPending(id));
    }
    let mut pending = stage(dir, package, source, Origin::default(), running, now_ms)?;
    pending.consent.review = true;
    // A taken command name is refused at `stage` above, so a staged review
    // never has one to name.
    pending.consent.review_line = Some(crate::review_line(needs_consent_reason(&record), None));
    Ok(pending)
}

/// Accepts a staged review ([`stage_review`]) in place: the stored
/// manifest becomes the folder's, the grant becomes its `permissions`, the
/// optional grants keep those it still declares, `startup_allowed` is
/// dropped if it newly asks to start with Hew, the version follows the
/// manifest, and the marker is cleared. `installed_at_ms`, `enabled`,
/// `data_version`, saved data and `previous/` are untouched; nothing is
/// rotated. Refused `pending_unknown` for a pending that is not a review,
/// `pending_expired` after [`PENDING_TTL_MS`], `pending_stale` when the
/// record is no longer the marked one the review was staged against, and
/// `dependency_missing`/`dependency_cycle` as an install would be. The
/// manifest is written before the record, so an interruption leaves the
/// marker in place.
pub fn commit_review(
    dir: &PluginDir,
    pending: Pending,
    now_ms: u64,
) -> Result<Installed, InstallError> {
    if !pending.consent.review {
        return Err(InstallError::PendingUnknown);
    }
    if now_ms.saturating_sub(pending.created_at_ms) > PENDING_TTL_MS {
        return Err(InstallError::PendingExpired);
    }
    let manifest = &pending.package.manifest;
    let (current, _) = installed(dir, &manifest.id)?;
    if !review_unchanged(&current, &pending) {
        return Err(InstallError::PendingStale);
    }
    crate::check_requires(manifest, &readable(dir))?;
    check_command_names(dir, manifest)?;
    let startup_newly = pending
        .consent
        .update
        .as_ref()
        .is_some_and(|u| u.startup_newly);
    let mut record = current;
    record.version = manifest.version.clone();
    record.grant = grantable(&manifest.permissions);
    record
        .optional_granted
        .retain(|o| manifest.optional_permissions.contains(o));
    record.startup_allowed = record.startup_allowed && !startup_newly;
    clear_marker(&mut record.extra);
    let bytes = pending
        .package
        .files
        .get(MANIFEST_FILE)
        .ok_or(InstallError::ManifestMissing)?;
    write_atomic(&dir.plugin(&manifest.id)?.join(MANIFEST_FILE), bytes)?;
    write_record(dir, &record)?;
    Ok(record)
}

fn write_record(dir: &PluginDir, installed: &Installed) -> Result<(), InstallError> {
    write_atomic(
        &dir.plugin(&installed.id)?.join(INSTALLED_FILE),
        &installed.to_json(),
    )
}

/// Enabled plugins whose `requires` names `id`, sorted by id.
pub fn dependents_of(dir: &PluginDir, id: &str) -> Vec<String> {
    readable(dir)
        .into_iter()
        .filter(|(i, m)| i.enabled && m.requires.iter().any(|r| r.id == id))
        .map(|(i, _)| i.id)
        .collect()
}

/// Enabled plugins that require `id`, directly or through others (an
/// intermediate that is off still links them), sorted by id.
pub fn enabled_dependents(dir: &PluginDir, id: &str) -> Vec<String> {
    let rows = readable(dir);
    let mut reached = std::collections::BTreeSet::from([id.to_string()]);
    let mut queue = vec![id.to_string()];
    while let Some(required) = queue.pop() {
        for (i, m) in &rows {
            if m.requires.iter().any(|r| r.id == required) && reached.insert(i.id.clone()) {
                queue.push(i.id.clone());
            }
        }
    }
    rows.iter()
        .filter(|(i, _)| i.enabled && i.id != id && reached.contains(&i.id))
        .map(|(i, _)| i.id.clone())
        .collect()
}

/// Turns off each of [`enabled_dependents`] of `id` and answers their ids.
fn turn_off_dependents(dir: &PluginDir, id: &str) -> Result<Vec<String>, InstallError> {
    let off = enabled_dependents(dir, id);
    for dependent in &off {
        let (mut record, _) = installed(dir, dependent)?;
        record.enabled = false;
        write_record(dir, &record)?;
    }
    Ok(off)
}

/// Whether `manifest`'s plugin can be turned on: each plugin it requires is
/// installed, on, and at a version its range admits (`dependency_missing`).
pub fn check_can_enable(dir: &PluginDir, manifest: &Manifest) -> Result<(), InstallError> {
    if manifest.requires.is_empty() {
        return Ok(());
    }
    let on: Vec<_> = readable(dir)
        .into_iter()
        .filter(|(i, _)| i.enabled)
        .collect();
    crate::check_requires(manifest, &on)
}

/// Why a turned-off plugin's switch cannot turn it on, for its row. It
/// serializes as the row's `enable_block` field.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum EnableBlock {
    /// Ids of required plugins: `names` not installed or off,
    /// `wrong_version` on at a version the range refuses.
    NeedsPlugin {
        names: Vec<String>,
        wrong_version: Vec<String>,
    },
}

/// What [`set_enabled`] would refuse of turning `id` on for want of a
/// required plugin, answered before it is asked. `None` for a plugin that is
/// on (it can always be turned off), one that lacks nothing, and one that
/// cannot be read.
pub fn enable_block(dir: &PluginDir, id: &str) -> Option<EnableBlock> {
    let (record, manifest) = installed(dir, id).ok()?;
    if record.enabled || manifest.requires.is_empty() {
        return None;
    }
    let on: Vec<_> = readable(dir)
        .into_iter()
        .filter(|(i, _)| i.enabled)
        .collect();
    let (mut names, mut wrong_version) = (Vec::new(), Vec::new());
    for required in &manifest.requires {
        if crate::installed::requirement_met(required, &on) {
            continue;
        }
        if on.iter().any(|(i, _)| i.id == required.id) {
            wrong_version.push(required.id.clone());
        } else {
            names.push(required.id.clone());
        }
    }
    (!names.is_empty() || !wrong_version.is_empty()).then_some(EnableBlock::NeedsPlugin {
        names,
        wrong_version,
    })
}

/// Turns a plugin on or off. Turning one on allows it to start with Hew
/// from then on (`startup_allowed`). Turning one off also turns off every
/// enabled plugin that requires it, directly or through others; those ids
/// are returned beside the record, in the order they were turned off. A
/// blocked plugin cannot be turned on (`install_blocked`), nor one whose
/// requirement is missing or off ([`check_can_enable`]).
pub fn set_enabled(
    dir: &PluginDir,
    id: &str,
    enabled: bool,
) -> Result<(Installed, Vec<String>), InstallError> {
    let (mut installed, manifest) = installed(dir, id)?;
    if enabled {
        check_not_blocked(&installed)?;
        if !installed.enabled {
            check_can_enable(dir, &manifest)?;
        }
    }
    installed.enabled = enabled;
    if enabled {
        installed.startup_allowed = true;
    }
    write_record(dir, &installed)?;
    let also = if enabled {
        Vec::new()
    } else {
        turn_off_dependents(dir, id)?
    };
    Ok((installed, also))
}

/// Replaces the plugin's grant. Every permission must be one its manifest
/// declares, `grant` from `permissions` and `optional_granted` from
/// `optionalPermissions`; anything else is `unknown_permission`, so a grant
/// can never hold what the user was not shown. A blocked plugin's grant is
/// not changed at all (`install_blocked`).
pub fn set_grant(
    dir: &PluginDir,
    id: &str,
    grant: Vec<PermissionName>,
    optional_granted: Vec<PermissionName>,
) -> Result<Installed, InstallError> {
    let (mut installed, manifest) = installed(dir, id)?;
    check_not_blocked(&installed)?;
    let undeclared = grant
        .iter()
        .find(|p| !manifest.permissions.contains(p))
        .or_else(|| {
            optional_granted
                .iter()
                .find(|p| !manifest.optional_permissions.contains(p))
        });
    if let Some(p) = undeclared {
        return Err(InstallError::Manifest(
            plugin_manifest::ManifestError::UnknownPermission(p.as_str().to_string()),
        ));
    }
    installed.grant = grant;
    installed.optional_granted = optional_granted;
    write_record(dir, &installed)?;
    Ok(installed)
}

/// Writes (`Some`) or clears (`None`) the `blocked` field of an installed
/// plugin's record. Answers whether the record changed. Only the record is
/// read, so a plugin whose stored manifest this Hew refuses is blocked too.
pub fn set_blocked(
    dir: &PluginDir,
    id: &str,
    blocked: Option<crate::Blocked>,
) -> Result<bool, InstallError> {
    let mut record = read_record(&dir.plugin(id)?, id)?;
    let value = blocked.map(|b| serde_json::to_value(b).expect("a block serializes"));
    if record.extra.get(BLOCKED) == value.as_ref() {
        return Ok(false);
    }
    match value {
        Some(value) => record.extra.insert(BLOCKED.to_string(), value),
        None => record.extra.remove(BLOCKED),
    };
    write_record(dir, &record)?;
    Ok(true)
}

/// Removes everything the store holds for `id`: `plugin-data/<id>/`
/// first ([`crate::data::remove`]), then `plugins/<id>/` (`previous/`
/// included) and any staging entry. The one removal path uninstall takes;
/// stores added later join it here. The data goes before the record, so a
/// removal cut short leaves the plugin installed (and removable again),
/// never data kept for a plugin that is gone.
pub fn purge(dir: &PluginDir, id: &str) -> Result<(), InstallError> {
    let folder = dir.plugin(id)?;
    crate::data::remove(dir, id)?;
    remove_any(&folder)?;
    clear_staging(dir, id, false)
}

/// Uninstalls `id`, first turning off the enabled plugins that require it,
/// directly or through others; `not_installed` when there is nothing to
/// remove. A plugin whose record cannot be read can still be uninstalled.
pub fn uninstall(dir: &PluginDir, id: &str) -> Result<(), InstallError> {
    let folder = dir.plugin(id)?;
    if std::fs::symlink_metadata(&folder).is_err() {
        return Err(InstallError::NotInstalled(id.to_string()));
    }
    turn_off_dependents(dir, id)?;
    purge(dir, id)
}

/// Removes the `plugin-data/<id>/` of every id with no folder in the store:
/// what a plugin that is not installed left behind. A host runs it when it
/// opens the store, holding its store lock. Answers the ids removed, sorted,
/// and gives `log` one line for each.
///
/// Nothing is removed unless everything was read first: the store's own
/// folder (one that is not there is not an empty store, so it removes
/// nothing), every plugin folder in it down to its record, `.staging/` and
/// `plugin-data/`. A read that fails is the error answered. Nothing is
/// removed either while a swap cut short has left an installed version only
/// in `.staging/` ([`swap_unfinished`]).
///
/// Any entry of the store named like a plugin keeps that id's data, whatever
/// is in it: a record this build cannot understand, or none at all. In
/// `plugin-data/` only a real folder named by a plugin id is removed; a
/// link or a file is left, and no link is followed. A folder that cannot be
/// removed does not stop the others; the first such error is answered.
pub fn sweep_stranded(
    dir: &PluginDir,
    log: &mut dyn FnMut(&str),
) -> Result<Vec<String>, InstallError> {
    let Some(entries) = entries_of(dir.root())? else {
        return Ok(Vec::new());
    };
    let mut installed = std::collections::BTreeSet::new();
    for entry in entries {
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        if checked_id(&id).is_err() {
            continue;
        }
        if entry.file_type().map_err(io)?.is_dir() {
            read_for_sweep(&entry.path().join(INSTALLED_FILE))?;
        }
        installed.insert(id);
    }
    if swap_unfinished(dir)? {
        return Ok(Vec::new());
    }
    let Some(data) = dir.data_root() else {
        return Ok(Vec::new());
    };
    // `plugin-data` itself has to be a real folder: through a link, what is
    // under it is someone else's.
    if !metadata_of(&data)?.is_some_and(|m| m.is_dir()) {
        return Ok(Vec::new());
    }
    let mut stranded = Vec::new();
    for entry in entries_of(&data)?.unwrap_or_default() {
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        if checked_id(&id).is_ok()
            && !installed.contains(&id)
            && entry.file_type().map_err(io)?.is_dir()
        {
            stranded.push(id);
        }
    }
    stranded.sort();
    let mut removed = Vec::new();
    let mut failed = None;
    for id in stranded {
        // Looked at again, in case another process installed it since the
        // listing.
        let outcome = match metadata_of(&dir.root().join(&id)) {
            Ok(None) => std::fs::remove_dir_all(data.join(&id)).map_err(io),
            Ok(Some(_)) => continue,
            Err(e) => Err(e),
        };
        match outcome {
            Ok(()) => {
                log(&format!(
                    "removed the saved data of \"{id}\", which is not installed"
                ));
                removed.push(id);
            }
            Err(e) => {
                failed.get_or_insert(e);
            }
        }
    }
    match failed {
        Some(e) => Err(e),
        None => Ok(removed),
    }
}

/// Whether an entry of `.staging/` holds an installed version, or part of
/// one, while its `plugins/<id>/` is missing: an update or a rollback cut
/// short between its moves. Such an entry holds a `previous/`, or is a
/// `.old` entry with anything in it. An install that was written and never
/// moved anything is neither.
fn swap_unfinished(dir: &PluginDir) -> Result<bool, InstallError> {
    let staging = dir.staging();
    for entry in entries_of(&staging)?.unwrap_or_default() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some((id, _)) = name.rsplit_once('-') else {
            continue;
        };
        if checked_id(id).is_err() || !staging_of(&name, id) {
            continue;
        }
        if !entry.file_type().map_err(io)?.is_dir() || metadata_of(&dir.root().join(id))?.is_some()
        {
            continue;
        }
        let inside = entries_of(&entry.path())?.unwrap_or_default();
        if inside.iter().any(|e| e.file_name() == PREVIOUS)
            || (name.ends_with(".old") && !inside.is_empty())
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Every entry of the folder at `path`, or `None` when nothing is there. An
/// entry that cannot be read fails the whole listing.
fn entries_of(path: &Path) -> Result<Option<Vec<std::fs::DirEntry>>, InstallError> {
    match std::fs::read_dir(path) {
        Ok(listing) => listing.collect::<Result<_, _>>().map(Some).map_err(io),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io(e)),
    }
}

/// What is at `path`, looked at without following a link; `None` when
/// nothing is there.
fn metadata_of(path: &Path) -> Result<Option<std::fs::Metadata>, InstallError> {
    match std::fs::symlink_metadata(path) {
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io(e)),
    }
}

/// Reads the start of a record only to learn whether it can be read: one
/// that cannot is a store the sweep does not trust. What it says does not
/// matter, and neither does there being none, or a link in its place.
fn read_for_sweep(record: &Path) -> Result<(), InstallError> {
    if !metadata_of(record)?.is_some_and(|m| m.is_file()) {
        return Ok(());
    }
    let mut data = Vec::new();
    std::fs::File::open(record)
        .map_err(io)?
        .take(MAX_ENTRY_BYTES as u64)
        .read_to_end(&mut data)
        .map_err(io)?;
    Ok(())
}

/// Whether the version in `previous/` may come back, by the rules an
/// install follows: its `hew` range must admit `running`
/// (`hew_version_unsupported`), what it `requires` must be installed and
/// acyclic (`dependency_missing`, `dependency_cycle`), and none of its
/// commands may have another installed plugin's command name
/// (`command_name_taken`).
/// [`rollback`] checks it before anything moves; a host can ask first, to
/// refuse before it asks the person.
pub fn check_rollback(
    dir: &PluginDir,
    id: &str,
    running: &semver::Version,
) -> Result<(), InstallError> {
    let (_, manifest) = self::previous(dir, id)?;
    if !crate::hew_version_ok(&manifest, running) {
        return Err(InstallError::HewVersionUnsupported {
            required: manifest
                .hew
                .as_ref()
                .map_or_else(String::new, ToString::to_string),
            running: running.to_string(),
        });
    }
    crate::check_requires(&manifest, &readable(dir))?;
    check_command_names(dir, &manifest)
}

/// Why Roll back would fail, for the installed plugin's row. It serializes
/// as the row's `rollback_block` field.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum RollbackBlock {
    NeedsHew,
    /// Ids of the required plugins that are missing or at a wrong version.
    NeedsPlugin {
        names: Vec<String>,
    },
    CommandNameTaken {
        name: String,
    },
    DependencyCycle,
    /// The plugin list blocks the earlier version. The store holds no list,
    /// so the host answers this one.
    Blocked,
}

/// What [`check_rollback`] would refuse, answered before Roll back is
/// pressed. `None` when it would not refuse, and when there is no earlier
/// version that can be read, since there is then no Roll back to explain.
pub fn rollback_block(
    dir: &PluginDir,
    id: &str,
    running: &semver::Version,
) -> Option<RollbackBlock> {
    match check_rollback(dir, id, running).err()? {
        InstallError::HewVersionUnsupported { .. } => Some(RollbackBlock::NeedsHew),
        InstallError::DependencyMissing(_) => {
            let (_, manifest) = previous(dir, id).ok()?;
            let rows = readable(dir);
            Some(RollbackBlock::NeedsPlugin {
                names: manifest
                    .requires
                    .iter()
                    .filter(|r| !crate::installed::requirement_met(r, &rows))
                    .map(|r| r.id.clone())
                    .collect(),
            })
        }
        InstallError::DependencyCycle(_) => Some(RollbackBlock::DependencyCycle),
        InstallError::CommandNameTaken(name) => Some(RollbackBlock::CommandNameTaken { name }),
        _ => None,
    }
}

/// Why a folder plugin's waiting change cannot be accepted, for its row. It
/// serializes as the row's `review_block` field.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum ReviewBlock {
    /// The folder's manifest names another plugin.
    IdChanged,
    NeedsHew,
    /// Ids of the required plugins that are missing or at a wrong version.
    NeedsPlugin {
        names: Vec<String>,
    },
    CommandNameTaken {
        name: String,
    },
    /// Reading or staging the review would refuse the folder's manifest
    /// itself: the refusal's name and its English, which names what in it.
    Refused {
        refusal: &'static str,
        detail: String,
    },
}

impl ReviewBlock {
    fn refused(e: &InstallError) -> Self {
        ReviewBlock::Refused {
            refusal: e.name(),
            detail: e.report().detail,
        }
    }
}

/// What accepting a review of `id` would refuse, judged from the folder's
/// `hew-plugin.json` (`found`) against the store as it is now, whatever
/// reason the record was marked with. `None` when it would not refuse, and
/// for a file that is not text.
pub fn review_block(
    dir: &PluginDir,
    id: &str,
    found: &[u8],
    running: &semver::Version,
) -> Option<ReviewBlock> {
    let manifest = match plugin_manifest::parse(std::str::from_utf8(found).ok()?) {
        Ok(manifest) => manifest,
        Err(e) => return Some(ReviewBlock::refused(&InstallError::Manifest(e))),
    };
    if manifest.id != id {
        return Some(ReviewBlock::IdChanged);
    }
    // As the review's read checks it: the installed copy's own manifest is
    // never refused.
    if installed_as_written(dir, id).map_or(true, |(_, stored)| stored != manifest)
        && let Err(e) = crate::package::check_no_network(&manifest)
            .and_then(|()| crate::package::check_acted_on(&manifest))
    {
        return Some(ReviewBlock::refused(&e));
    }
    if !crate::hew_version_ok(&manifest, running) {
        return Some(ReviewBlock::NeedsHew);
    }
    let rows = readable(dir);
    match crate::check_requires(&manifest, &rows) {
        Err(InstallError::DependencyMissing(_)) => {
            return Some(ReviewBlock::NeedsPlugin {
                names: manifest
                    .requires
                    .iter()
                    .filter(|r| !crate::installed::requirement_met(r, &rows))
                    .map(|r| r.id.clone())
                    .collect(),
            });
        }
        Err(e) => return Some(ReviewBlock::refused(&e)),
        Ok(()) => {}
    }
    command_name_taken(&manifest, &rows).map(|name| ReviewBlock::CommandNameTaken { name })
}

/// Swaps `previous/` into place; the current version becomes its
/// `previous/`, so a second rollback goes forward again. The record coming
/// back carries no block, whatever it held when it was replaced. Refused,
/// with nothing moved, as [`check_rollback`] refuses.
pub fn rollback(
    dir: &PluginDir,
    id: &str,
    running: &semver::Version,
) -> Result<Installed, InstallError> {
    rollback_with(dir, id, running, &mut |from, to| std::fs::rename(from, to))
}

fn rollback_with(
    dir: &PluginDir,
    id: &str,
    running: &semver::Version,
    rename: Rename<'_>,
) -> Result<Installed, InstallError> {
    let current = dir.plugin(id)?;
    let (now, _) = installed(dir, id)?;
    check_rollback(dir, id, running)?;
    let previous = current.join(PREVIOUS);
    // The saved data stays the plugin's: the version coming back gets the
    // current copy, not the one it had when it was replaced.
    carry_storage(&current, &previous)?;
    let mut returning = read_record(&previous, id)?;
    let mut changed = returning.extra.remove(BLOCKED).is_some();
    // Going up is an update, which leaves the plugin on or off as it is;
    // going back restores what the earlier record says.
    if returning.version.cmp_precedence(&now.version).is_gt() && returning.enabled != now.enabled {
        returning.enabled = now.enabled;
        changed = true;
    }
    if changed {
        write_atomic(&previous.join(INSTALLED_FILE), &returning.to_json())?;
    }
    let staging = dir.staging();
    std::fs::create_dir_all(&staging).map_err(io)?;
    // Named `.old` while it holds the version before, so an interrupted
    // swap is kept by `clear_staging`.
    let swap = staging.join(format!("{id}-{}.old", new_token()));
    rename(&previous, &swap).map_err(io)?;
    if let Err(e) = rename(&current, &swap.join(PREVIOUS)) {
        let _ = rename(&swap, &previous);
        return Err(io(e));
    }
    if let Err(e) = rename(&swap, &current) {
        let _ = rename(&swap.join(PREVIOUS), &current);
        let _ = rename(&swap, &previous);
        return Err(io(e));
    }
    installed(dir, id).map(|(i, _)| i)
}

/// Makes `to`'s `storage.json` a copy of `from`'s, through a temporary
/// file and a rename, or removes it when `from` has none. Only a regular
/// file is copied; anything else in its place counts as none.
fn carry_storage(from: &Path, to: &Path) -> Result<(), InstallError> {
    let source = from.join(STORAGE_FILE);
    let target = to.join(STORAGE_FILE);
    let is_file = std::fs::symlink_metadata(&source).is_ok_and(|m| m.file_type().is_file());
    if !is_file {
        return remove_any(&target);
    }
    let tmp = target.with_extension("json.tmp");
    std::fs::copy(&source, &tmp).map_err(io)?;
    std::fs::rename(&tmp, &target).map_err(io)
}

/// A plugin's saved data, by key.
type Storage = BTreeMap<String, String>;

pub(crate) fn checked_key(key: &str) -> Result<(), InstallError> {
    if key.is_empty() || key.len() > crate::MAX_STORAGE_KEY_BYTES {
        return Err(InstallError::StorageKeyInvalid);
    }
    Ok(())
}

/// `plugins/<id>/storage.json` of an installed plugin: `not_installed`
/// unless `plugins/<id>/` is a folder holding a record, so no call ever
/// creates a plugin's folder.
fn storage_path(dir: &PluginDir, id: &str) -> Result<PathBuf, InstallError> {
    require_record(dir, id)?;
    Ok(dir.plugin(id)?.join(STORAGE_FILE))
}

/// Refuses `not_installed` unless `plugins/<id>/` is a folder (not a link)
/// holding a record that is a regular file. Nothing is read or created.
/// The id passes the plugin id grammar first.
pub fn require_record(dir: &PluginDir, id: &str) -> Result<(), InstallError> {
    let folder = dir.plugin(id)?;
    let installed = std::fs::symlink_metadata(&folder).is_ok_and(|m| m.is_dir())
        && std::fs::symlink_metadata(folder.join(INSTALLED_FILE))
            .is_ok_and(|m| m.file_type().is_file());
    if !installed {
        return Err(InstallError::NotInstalled(id.to_string()));
    }
    Ok(())
}

/// Reads a `storage.json`: empty when there is none; `storage_unreadable`
/// when it is not a regular file, is over the cap, or is not an object of
/// strings.
pub(crate) fn read_storage(path: &Path) -> Result<Storage, InstallError> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Storage::new()),
        Err(e) => return Err(io(e)),
        Ok(m) if !m.file_type().is_file() => return Err(InstallError::StorageUnreadable),
        Ok(_) => {}
    }
    let bytes = read_capped(path, crate::MAX_STORAGE_BYTES).map_err(|e| match e {
        InstallError::Io(_) => e,
        _ => InstallError::StorageUnreadable,
    })?;
    serde_json::from_slice(&bytes).map_err(|_| InstallError::StorageUnreadable)
}

/// The value saved under `key`, if any.
pub fn storage_get(dir: &PluginDir, id: &str, key: &str) -> Result<Option<String>, InstallError> {
    checked_key(key)?;
    let mut storage = read_storage(&storage_path(dir, id)?)?;
    Ok(storage.remove(key))
}

/// Every saved key, sorted.
pub fn storage_list(dir: &PluginDir, id: &str) -> Result<Vec<String>, InstallError> {
    Ok(read_storage(&storage_path(dir, id)?)?.into_keys().collect())
}

/// Saves `value` under `key`, writing the whole file through a temporary
/// file and a rename. Refused `storage_quota`, with nothing written, when
/// the file would pass [`crate::MAX_STORAGE_BYTES`].
pub fn storage_set(dir: &PluginDir, id: &str, key: &str, value: &str) -> Result<(), InstallError> {
    checked_key(key)?;
    // Too large on its own: refused before the file is read.
    if key.len().saturating_add(value.len()) > crate::MAX_STORAGE_BYTES {
        return Err(InstallError::StorageQuota);
    }
    let path = storage_path(dir, id)?;
    let mut storage = read_storage(&path)?;
    storage.insert(key.to_string(), value.to_string());
    let bytes = serde_json::to_vec(&storage).map_err(|e| InstallError::Io(e.to_string()))?;
    if bytes.len() > crate::MAX_STORAGE_BYTES {
        return Err(InstallError::StorageQuota);
    }
    write_atomic(&path, &bytes)
}

/// Removes `key`; answers whether it was there. The file goes when its
/// last key does.
pub fn storage_delete(dir: &PluginDir, id: &str, key: &str) -> Result<bool, InstallError> {
    checked_key(key)?;
    let path = storage_path(dir, id)?;
    let mut storage = read_storage(&path)?;
    if storage.remove(key).is_none() {
        return Ok(false);
    }
    if storage.is_empty() {
        remove_any(&path)?;
    } else {
        let bytes = serde_json::to_vec(&storage).map_err(|e| InstallError::Io(e.to_string()))?;
        write_atomic(&path, &bytes)?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "com.example.undo";

    fn running() -> semver::Version {
        semver::Version::new(1, 4, 0)
    }

    /// A scratch store removed when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Scratch {
            let dir = std::env::temp_dir()
                .join(format!("hew-plugin-host-unit-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }

        fn store(&self) -> PluginDir {
            PluginDir::at(self.0.join("plugins"))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Windows names a folder from an open handle, so a folder renamed
    /// while it is being resolved answers with its new name. That is a
    /// folder that is gone, not a path that points elsewhere. `after` is
    /// how many resolutions answer before the rename: 0 lands it in the
    /// root's check, 1 in the walk.
    #[test]
    fn a_folder_renamed_while_it_is_resolved_is_missing() {
        for after in [0, 1] {
            let scratch = Scratch::new(&format!("renamed-{after}"));
            let base = std::fs::canonicalize(&scratch.0).unwrap();
            let folder = base.join("src");
            let moved = base.join("moved");
            std::fs::create_dir(&folder).unwrap();
            let calls = std::cell::Cell::new(0);
            let renaming = |p: &Path| {
                let n = calls.replace(calls.get() + 1);
                if n == after {
                    std::fs::rename(&folder, &moved).unwrap();
                    return Ok(moved.clone());
                }
                std::fs::canonicalize(p)
            };
            let got = folder_snapshot_with(&folder, &|| true, &renaming);
            assert!(
                matches!(got, Err(InstallError::FolderMissing(_))),
                "after {after}: {got:?}"
            );
        }
    }

    fn package(version: &str) -> Package {
        let manifest = serde_json::json!({
            "manifest": 1, "id": ID, "name": "Undo", "version": version, "api": 1,
            "main": "main.js"
        });
        crate::package_from_files(BTreeMap::from([
            (
                "hew-plugin.json".to_string(),
                manifest.to_string().into_bytes(),
            ),
            ("main.js".to_string(), format!("// {version}").into_bytes()),
        ]))
        .unwrap()
    }

    fn stage_version(dir: &PluginDir, version: &str) -> Pending {
        stage(
            dir,
            package(version),
            InstallSource::File { name: "u".into() },
            Origin::default(),
            &semver::Version::new(1, 4, 0),
            0,
        )
        .unwrap()
    }

    fn install(dir: &PluginDir, version: &str) {
        commit(dir, stage_version(dir, version), true, 1).unwrap();
    }

    /// A rename that fails at call `fail_at` (counting from 1), and at
    /// every later call too when `and_after`.
    fn failing(fail_at: usize, and_after: bool) -> impl FnMut(&Path, &Path) -> std::io::Result<()> {
        let mut calls = 0;
        move |from, to| {
            calls += 1;
            if calls == fail_at || (and_after && calls > fail_at) {
                return Err(std::io::Error::other("refused on purpose"));
            }
            std::fs::rename(from, to)
        }
    }

    fn version(dir: &PluginDir) -> String {
        installed(dir, ID).unwrap().0.version.to_string()
    }

    fn previous_version(dir: &PluginDir) -> Option<String> {
        previous(dir, ID).ok().map(|(i, _)| i.version.to_string())
    }

    fn staging_names(dir: &PluginDir) -> Vec<String> {
        std::fs::read_dir(dir.staging())
            .map(|e| {
                e.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn a_failed_move_in_commit_is_undone_at_every_step() {
        // Installed 2.0.0 with 1.0.0 as previous: the update to 3.0.0 makes
        // three moves; fail each in turn.
        for step in 1..=3 {
            let scratch = Scratch::new(&format!("commit-{step}"));
            let dir = scratch.store();
            install(&dir, "1.0.0");
            install(&dir, "2.0.0");
            let pending = stage_version(&dir, "3.0.0");
            let result = commit_with(&dir, pending, true, 2, &mut failing(step, false));
            assert_eq!(result.unwrap_err().name(), "io", "step {step}");
            assert_eq!(version(&dir), "2.0.0", "step {step}");
            assert_eq!(
                previous_version(&dir).as_deref(),
                Some("1.0.0"),
                "step {step}"
            );
            assert!(
                staging_names(&dir).is_empty(),
                "step {step}: {:?}",
                staging_names(&dir)
            );
            assert_eq!(list(&dir).len(), 1);
        }
        // Installed with no previous: two moves.
        for step in 1..=2 {
            let scratch = Scratch::new(&format!("commit-np-{step}"));
            let dir = scratch.store();
            install(&dir, "1.0.0");
            let pending = stage_version(&dir, "2.0.0");
            assert!(commit_with(&dir, pending, true, 2, &mut failing(step, false)).is_err());
            assert_eq!(version(&dir), "1.0.0", "step {step}");
            assert_eq!(previous_version(&dir), None);
            assert!(staging_names(&dir).is_empty(), "step {step}");
        }
        // A fresh install: one move.
        let scratch = Scratch::new("commit-fresh");
        let dir = scratch.store();
        let pending = stage_version(&dir, "1.0.0");
        assert!(commit_with(&dir, pending, true, 2, &mut failing(1, false)).is_err());
        assert!(list(&dir).is_empty());
        assert!(staging_names(&dir).is_empty());
    }

    #[test]
    fn a_failed_move_in_rollback_is_undone_at_every_step() {
        for step in 1..=3 {
            let scratch = Scratch::new(&format!("rollback-{step}"));
            let dir = scratch.store();
            install(&dir, "1.0.0");
            install(&dir, "2.0.0");
            assert!(rollback_with(&dir, ID, &running(), &mut failing(step, false)).is_err());
            assert_eq!(version(&dir), "2.0.0", "step {step}");
            assert_eq!(
                previous_version(&dir).as_deref(),
                Some("1.0.0"),
                "step {step}"
            );
            assert!(staging_names(&dir).is_empty(), "step {step}");
            assert_eq!(
                rollback(&dir, ID, &running()).unwrap().version.to_string(),
                "1.0.0"
            );
        }
    }

    #[test]
    fn a_copy_stranded_in_staging_is_never_cleared() {
        // The last move of an update fails and so does every undo: the
        // installed 2.0.0 sits only in staging, inside the new copy's
        // `previous/`, and 1.0.0 only in the `.old` entry.
        let scratch = Scratch::new("stranded");
        let dir = scratch.store();
        install(&dir, "1.0.0");
        install(&dir, "2.0.0");
        let pending = stage_version(&dir, "3.0.0");
        assert!(commit_with(&dir, pending, true, 2, &mut failing(3, true)).is_err());
        assert!(!dir.root().join(ID).exists());
        let mut before = staging_names(&dir);
        before.sort();
        assert_eq!(before.len(), 2, "{before:?}");
        // The next stage of the id clears staging, but keeps both.
        let _ = stage_version(&dir, "3.0.0");
        let mut after = staging_names(&dir);
        after.sort();
        assert_eq!(after, before);
        // Uninstall removes everything.
        purge(&dir, ID).unwrap();
        assert!(staging_names(&dir).is_empty());

        // A rollback whose swap and undo fail after the first move: the
        // version before sits in a `.old` entry while its home is missing.
        let scratch = Scratch::new("stranded-rollback");
        let dir = scratch.store();
        install(&dir, "1.0.0");
        install(&dir, "2.0.0");
        assert!(rollback_with(&dir, ID, &running(), &mut failing(2, true)).is_err());
        assert_eq!(version(&dir), "2.0.0");
        assert_eq!(previous_version(&dir), None);
        let kept = staging_names(&dir);
        assert_eq!(kept.len(), 1);
        assert!(kept[0].ends_with(".old"));
        let _ = stage_version(&dir, "3.0.0");
        assert_eq!(staging_names(&dir), kept, "the version before is kept");
    }

    #[test]
    fn staging_entries_belong_to_exactly_one_id() {
        let token = "0123456789abcdef0123456789abcdef";
        assert!(staging_of(&format!("a.b-{token}"), "a.b"));
        assert!(staging_of(&format!("a.b-{token}.old"), "a.b"));
        assert!(!staging_of(&format!("a.b-c-{token}"), "a.b"));
        assert!(!staging_of(&format!("a.bc-{token}"), "a.b"));
        assert!(!staging_of("a.b-short", "a.b"));
    }

    #[test]
    fn tokens_are_32_hex_digits_and_differ() {
        let (a, b) = (new_token(), new_token());
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }
}
