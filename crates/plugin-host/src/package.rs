//! Reading a plugin package: a `.hewplugin` zip, or (in `store.rs`) an
//! unpacked folder, into a [`Package`] under one set of rules.
//!
//! Every path a package holds goes through [`normalize_path`], which
//! accepts only names that mean the same thing on every platform Hew runs
//! on: no absolute paths, no `.` or `..`, no backslashes, no drive letters
//! or alternate data streams, no Windows device names, no names a Windows
//! file system would silently change. Two entries that differ only in case
//! collide. A symbolic link, or anything else that is not a regular file or
//! a folder, is refused. Sizes are measured on the bytes actually read,
//! never taken from a header.

use crate::InstallError;
use plugin_manifest::{Activation, Manifest, ManifestError};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

/// Most entries (files and folders) one package may hold.
pub const MAX_PACKAGE_ENTRIES: usize = 4096;
/// Largest package, in bytes: the zip itself, and the sum of its files.
pub const MAX_PACKAGE_BYTES: usize = 64 << 20;
/// Largest single file in a package, in bytes.
pub const MAX_ENTRY_BYTES: usize = 32 << 20;
/// Longest path inside a package, in bytes.
pub const MAX_PATH_BYTES: usize = 1024;
/// SHA-256 of a package's bytes as 64 lowercase hex digits, the form a
/// record's `package_sha256` and the plugin list use.
pub fn package_sha256(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Most permissions a package may declare, `permissions` and
/// `optionalPermissions` together, so a consent sheet stays readable.
pub const MAX_PERMISSIONS: usize = 64;
/// The manifest's name, at the package root.
pub const MANIFEST_FILE: &str = "hew-plugin.json";

/// An in-memory package: the parsed manifest and every file by served path.
#[derive(Debug, Clone, PartialEq)]
pub struct Package {
    pub manifest: Manifest,
    pub files: BTreeMap<String, Vec<u8>>,
}

/// Largest catalog file, in bytes, as the runtime reads them (M5 D31).
pub const MAX_CATALOG_BYTES: usize = 2 << 20;
/// Most messages in one catalog.
pub const MAX_CATALOG_MESSAGES: usize = 5_000;
/// Longest catalog key, in characters.
pub const MAX_CATALOG_KEY_CHARS: usize = 128;
/// Longest catalog message, in characters.
pub const MAX_CATALOG_MESSAGE_CHARS: usize = 4_000;

/// One catalog file's messages under the runtime's rules (`readCatalog` in
/// the app, on text decoded as its loader decodes it): a flat object of strings, at most [`MAX_CATALOG_BYTES`] and
/// [`MAX_CATALOG_MESSAGES`], keys of 1 to [`MAX_CATALOG_KEY_CHARS`]
/// characters and messages of at most [`MAX_CATALOG_MESSAGE_CHARS`]. None
/// when it breaks one: the whole catalog is left out, as the runtime does.
fn read_catalog(bytes: &[u8]) -> Option<BTreeMap<String, String>> {
    if bytes.len() > MAX_CATALOG_BYTES {
        return None;
    }
    let messages: BTreeMap<String, String> = serde_json::from_str(&as_the_app_reads(bytes)).ok()?;
    let fits = messages.len() <= MAX_CATALOG_MESSAGES
        && messages.iter().all(|(key, message)| {
            let key_chars = key.chars().count();
            (1..=MAX_CATALOG_KEY_CHARS).contains(&key_chars)
                && message.chars().count() <= MAX_CATALOG_MESSAGE_CHARS
        });
    fits.then_some(messages)
}

/// A catalog's text as the runtime parses it: a byte order mark dropped and
/// bytes that are not UTF-8 replaced, as its decoder does, and an escape of
/// half a surrogate pair, which its JSON parser keeps and a Rust string
/// cannot hold, written as the replacement character. A catalog Hew shows is
/// never one the consent sheet or the plugin list left unread.
fn as_the_app_reads(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    // The code unit of a `\uXXXX` escape at the start of `s`.
    let unit = |s: &str| -> Option<u16> {
        let hex = s.strip_prefix("\\u")?.get(..4)?;
        hex.bytes()
            .all(|b| b.is_ascii_hexdigit())
            .then(|| u16::from_str_radix(hex, 16).ok())?
    };
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let taken = match unit(rest) {
            Some(0xD800..=0xDBFF)
                if matches!(rest.get(6..).and_then(unit), Some(0xDC00..=0xDFFF)) =>
            {
                out.push_str(&rest[..12]);
                12
            }
            Some(0xD800..=0xDFFF) => {
                out.push_str("\\ufffd");
                6
            }
            // Any other escape, whole, so an escaped backslash starts none.
            _ => {
                let end = 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
                out.push_str(&rest[..end]);
                end
            }
        };
        rest = &rest[taken..];
    }
    out.push_str(rest);
    out
}

/// The package's catalogs for the consent sheet, in the order `["en",
/// default]` (one when the default is `en`): each a flat object of
/// strings read from `<locales.catalogs>/<tag>.json`. A catalog that is
/// missing, is not valid JSON, is not a flat string object or breaks a
/// limit the runtime keeps ([`read_catalog`]) holds nothing; it never fails
/// the install. Empty without `locales`.
pub fn english_catalogs(package: &Package) -> Vec<BTreeMap<String, String>> {
    let Some(locales) = &package.manifest.locales else {
        return Vec::new();
    };
    let Some(folder) = catalog_folder(&locales.catalogs) else {
        return Vec::new();
    };
    let mut tags = vec!["en"];
    if locales.default != "en" {
        tags.push(locales.default.as_str());
    }
    tags.into_iter()
        .map(|tag| {
            package
                .files
                .get(&format!("{folder}/{tag}.json"))
                .map(Vec::as_slice)
                .and_then(read_catalog)
                .unwrap_or_default()
        })
        .collect()
}

/// Every catalog the runtime could load, by its language tag: the files
/// `<locales.catalogs>/<tag>.json` whose `<tag>` is well formed and that
/// pass [`read_catalog`]. Empty without `locales`.
pub(crate) fn catalogs_by_tag(package: &Package) -> BTreeMap<String, BTreeMap<String, String>> {
    let Some(folder) = package
        .manifest
        .locales
        .as_ref()
        .and_then(|l| catalog_folder(&l.catalogs))
    else {
        return BTreeMap::new();
    };
    let prefix = format!("{folder}/");
    package
        .files
        .iter()
        .filter_map(|(path, bytes)| {
            let tag = path.strip_prefix(&prefix)?.strip_suffix(".json")?;
            is_locale_tag(tag).then_some(())?;
            Some((tag.to_owned(), read_catalog(bytes)?))
        })
        .collect()
}

fn catalog_folder(catalogs: &str) -> Option<String> {
    normalize_path(catalogs.strip_suffix('/').unwrap_or(catalogs)).ok()
}

/// A language tag the runtime reads: two to eight letters, then subtags of
/// one to eight letters or digits, 35 characters in all.
fn is_locale_tag(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let primary = parts.next().unwrap_or_default();
    tag.len() <= 35
        && (2..=8).contains(&primary.len())
        && primary.bytes().all(|b| b.is_ascii_alphabetic())
        && parts.all(|p| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// Names Windows reserves for devices, in any case and with any
/// extension: `CON`, `con.txt` and `Com1.js` all open a device there.
const DEVICE_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "CLOCK$", "COM0", "COM1", "COM2", "COM3",
    "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "COM¹", "COM²", "COM³", "LPT0", "LPT1", "LPT2",
    "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9", "LPT¹", "LPT²", "LPT³",
];

/// Characters no package path may hold: separators other than `/`, the
/// drive and alternate-data-stream colon, and the rest of what Windows
/// refuses in a name.
const FORBIDDEN: &[char] = &['\\', ':', '<', '>', '"', '|', '?', '*'];

/// Characters that change how text around them reads without showing
/// themselves: bidirectional controls and zero-width characters. Refused
/// in paths and removed from consent text ([`crate::clean_text`]).
pub(crate) fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{17B4}'
            | '\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF0}'..='\u{FFFB}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

/// One path segment: non-empty, not `.` or `..`, no trailing dot or space
/// (Windows drops them, so `a.` and `a` would be one file), no control,
/// invisible or forbidden character, and not a device name.
fn segment_ok(segment: &str) -> bool {
    if segment.is_empty() || segment.ends_with('.') || segment.ends_with(' ') {
        return false;
    }
    if segment
        .chars()
        .any(|c| c.is_control() || is_invisible(c) || FORBIDDEN.contains(&c))
    {
        return false;
    }
    let stem = segment.split('.').next().unwrap_or(segment).trim_end();
    let upper = stem.to_uppercase();
    !DEVICE_NAMES.contains(&upper.as_str())
}

/// Checks a package path and returns it as stored: ASCII only, `/` separators, no
/// leading `/`, no `.` or `..` segments, no empty segments, no backslash,
/// no `:` anywhere, no Windows device name, no segment ending in a dot or
/// a space, no control or invisible character, at most
/// [`MAX_PATH_BYTES`]. Anything else is `PackagePathInvalid`. ASCII only
/// because file systems disagree about other names: macOS treats the
/// composed and decomposed forms of `é` as one file, so two entries that
/// differ only in Unicode normalization would land on one file there. A
/// path is
/// never rewritten into a different one: a name that is not already in
/// this form is refused, so what the user consented to is what is stored.
pub fn normalize_path(raw: &str) -> Result<String, InstallError> {
    let invalid = || InstallError::PackagePathInvalid(raw.to_string());
    if raw.is_empty() || raw.len() > MAX_PATH_BYTES || raw.starts_with('/') || !raw.is_ascii() {
        return Err(invalid());
    }
    if !raw.split('/').all(segment_ok) {
        return Err(invalid());
    }
    Ok(raw.to_string())
}

/// The key two paths collide under: lowercase, so `A.js` and `a.js` are
/// one file on a case-insensitive file system and are refused together.
fn fold(path: &str) -> String {
    path.to_lowercase()
}

/// Tracks the paths seen so far, refusing a repeat under case folding and
/// a path that is both a file and a folder (`a` and `a/b`).
#[derive(Default)]
struct PathSet {
    files: BTreeSet<String>,
    dirs: BTreeSet<String>,
}

impl PathSet {
    fn add(&mut self, path: &str, is_dir: bool) -> Result<(), InstallError> {
        let invalid = || InstallError::PackagePathInvalid(path.to_string());
        let key = fold(path);
        if self.files.contains(&key) {
            return Err(invalid());
        }
        if is_dir {
            // Only folders the archive lists as entries are recorded; two
            // such entries that fold to one name collide.
            if !self.dirs.insert(key) {
                return Err(invalid());
            }
            return Ok(());
        }
        if self.dirs.contains(&key) {
            return Err(invalid());
        }
        self.files.insert(key);
        Ok(())
    }

    /// After every entry is in: no entry's parent is itself a file.
    fn check_parents(&self) -> Result<(), InstallError> {
        for path in self.files.iter().chain(&self.dirs) {
            let mut at = 0;
            while let Some(slash) = path[at..].find('/') {
                let parent = &path[..at + slash];
                if self.files.contains(parent) {
                    return Err(InstallError::PackagePathInvalid(parent.to_string()));
                }
                at += slash + 1;
            }
        }
        Ok(())
    }
}

/// The file-type bits of a unix mode.
const S_IFMT: u32 = 0o170000;
const S_IFREG: u32 = 0o100000;
const S_IFDIR: u32 = 0o040000;

/// Where one file's bytes sit in a `.hewplugin`: `offset` is the first
/// data byte counted from the start of the archive, `size` the number of
/// bytes. Entries are stored, so `bytes[offset..offset + size]` is the
/// file, exactly as [`read_package_zip`] read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct EntrySpan {
    pub offset: u64,
    pub size: u64,
}

/// Reads a `.hewplugin`: a zip whose entries are all STORED (method 0).
/// A compressed or encrypted entry is `package_not_store_only`. Paths go
/// through [`normalize_path`]; two entries equal after case folding, an
/// entry name repeated in the archive, and a symbolic link (or any entry
/// whose unix mode is not a regular file or a folder) are
/// `package_path_invalid`. Entry and total sizes are measured on the bytes
/// read (`package_too_large`). Then [`package_from_files`].
pub fn read_package_zip(bytes: &[u8]) -> Result<Package, InstallError> {
    read_package_zip_spans(bytes).map(|(package, _)| package)
}

/// [`read_package_zip`] for the plugin list's build, which reports a
/// `network:` permission under its own code and so reads a package that
/// holds one. The caller must refuse it. Every other check is made.
pub fn read_package_zip_for_listing(bytes: &[u8]) -> Result<Package, InstallError> {
    let (files, _) = read_zip_files(bytes)?;
    package_from_files_with(files, None, Network::LeftToCaller)
}

/// [`read_package_zip`], with where each file's bytes sit in `bytes`, so a
/// host that keeps the archive (the web build, in the page) can store
/// exactly the bytes that were checked rather than reading the zip a
/// second time with another reader. Every span is checked against the
/// bytes read: the slice at the span is the file, byte for byte. No entry
/// (its local header and data) overlaps another, and none reaches into the
/// central directory; an archive where they do is `package_unreadable`.
pub fn read_package_zip_spans(
    bytes: &[u8],
) -> Result<(Package, BTreeMap<String, EntrySpan>), InstallError> {
    let (files, spans) = read_zip_files(bytes)?;
    Ok((package_from_files(files)?, spans))
}

/// A zip's files by package path.
type Files = BTreeMap<String, Vec<u8>>;

/// The archive half of [`read_package_zip_spans`].
fn read_zip_files(bytes: &[u8]) -> Result<(Files, BTreeMap<String, EntrySpan>), InstallError> {
    let unreadable = |why: &str| InstallError::PackageUnreadable(why.to_string());
    if bytes.len() > MAX_PACKAGE_BYTES {
        return Err(InstallError::PackageTooLarge);
    }
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|e| InstallError::PackageUnreadable(e.to_string()))?;
    if archive.len() > MAX_PACKAGE_ENTRIES {
        return Err(InstallError::PackageTooLarge);
    }
    // The central directory and each entry's local header must agree (a
    // name or size that differs between the two is how one archive shows
    // different contents to different readers), no two entries may share
    // a name, and no two may overlap.
    if let Err(e) = archive.validate_header_consistency() {
        let text = e.to_string();
        if text.contains("duplicate file names") {
            return Err(InstallError::PackagePathInvalid(
                "two entries with one name".to_string(),
            ));
        }
        return Err(InstallError::PackageUnreadable(text));
    }

    let mut seen = PathSet::default();
    let mut files = BTreeMap::new();
    let mut spans = BTreeMap::new();
    // Every entry's extent in the archive, local header through data.
    let mut extents: Vec<(u64, u64)> = Vec::new();
    let mut directory_start = u64::MAX;
    let mut total = 0usize;
    for index in 0..archive.len() {
        let (path, is_dir) = {
            let entry = archive
                .by_index_raw(index)
                .map_err(|e| InstallError::PackageUnreadable(e.to_string()))?;
            let raw = entry.name_raw();
            let name = std::str::from_utf8(raw).map_err(|_| {
                InstallError::PackagePathInvalid(String::from_utf8_lossy(raw).into_owned())
            })?;
            if entry.encrypted() || entry.compression() != zip::CompressionMethod::Stored {
                return Err(InstallError::PackageNotStoreOnly);
            }
            let kind = entry.unix_mode().map(|m| m & S_IFMT);
            let named_dir = name.ends_with('/');
            match kind {
                None | Some(0) => {}
                Some(S_IFREG) if !named_dir => {}
                Some(S_IFDIR) if named_dir => {}
                _ => return Err(InstallError::PackagePathInvalid(name.to_string())),
            }
            let path = if named_dir {
                normalize_path(&name[..name.len() - 1])?
            } else {
                normalize_path(name)?
            };
            (path, named_dir)
        };
        seen.add(&path, is_dir)?;
        let mut entry = archive
            .by_index(index)
            .map_err(|e| InstallError::PackageUnreadable(e.to_string()))?;
        let mut data = Vec::new();
        (&mut entry)
            .take(MAX_ENTRY_BYTES as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|e| InstallError::PackageUnreadable(e.to_string()))?;
        if data.len() > MAX_ENTRY_BYTES {
            return Err(InstallError::PackageTooLarge);
        }
        let offset = entry
            .data_start()
            .ok_or_else(|| unreadable("an entry's data has no position"))?;
        let size = data.len() as u64;
        let end = offset
            .checked_add(size)
            .ok_or_else(|| unreadable("an entry runs past the end"))?;
        let slice = usize::try_from(offset)
            .ok()
            .zip(usize::try_from(end).ok())
            .and_then(|(from, to)| bytes.get(from..to));
        if entry.compressed_size() != size || slice != Some(&data[..]) {
            return Err(unreadable("an entry's bytes are not where its header says"));
        }
        extents.push((entry.header_start(), end));
        directory_start = directory_start.min(entry.central_header_start());
        drop(entry);
        if is_dir {
            if size != 0 {
                return Err(unreadable("a folder entry holds data"));
            }
            continue;
        }
        total += data.len();
        if total > MAX_PACKAGE_BYTES {
            return Err(InstallError::PackageTooLarge);
        }
        spans.insert(path.clone(), EntrySpan { offset, size });
        files.insert(path, data);
    }
    extents.sort_unstable();
    if extents.windows(2).any(|w| w[0].1 > w[1].0)
        || extents
            .last()
            .is_some_and(|&(_, end)| end > directory_start)
    {
        return Err(unreadable("entries overlap each other or the directory"));
    }
    seen.check_parents()?;
    Ok((files, spans))
}

/// Refuses a `network:` permission (`unknown_permission`): Hew has none.
pub(crate) fn check_no_network(manifest: &Manifest) -> Result<(), InstallError> {
    match manifest
        .permissions
        .iter()
        .chain(&manifest.optional_permissions)
        .find(|p| crate::consent::is_network(p))
    {
        Some(p) => Err(InstallError::Manifest(ManifestError::UnknownPermission(
            p.as_str().to_string(),
        ))),
        None => Ok(()),
    }
}

/// Refuses a key or activation event nothing reads
/// (`manifest_unknown_field`). A key counts as written only when it asks
/// for something: `null`, `false` and an empty array or object pass. The
/// parser accepts all of these, and `network:` permissions, so that a copy
/// an earlier build installed stays readable; only a package being taken
/// in is checked.
pub(crate) fn check_acted_on(manifest: &Manifest) -> Result<(), InstallError> {
    let asks = |value: &Option<serde_json::Value>| match value {
        None | Some(serde_json::Value::Null | serde_json::Value::Bool(false)) => false,
        Some(serde_json::Value::Array(a)) => !a.is_empty(),
        Some(serde_json::Value::Object(o)) => !o.is_empty(),
        Some(_) => true,
    };
    let c = &manifest.contributes;
    let unread = [
        ("dialogSlots", asks(&c.dialog_slots)),
        ("settings", asks(&c.settings)),
        ("tools", asks(&c.tools)),
        ("hud", asks(&c.hud)),
        ("panels", asks(&c.panels)),
        ("viewportSurfaces", asks(&c.viewport_surfaces)),
        ("presave", c.presave),
        ("migrate", manifest.data.migrate.is_some()),
        (
            "on_document_has_namespace",
            manifest
                .activation
                .contains(&Activation::OnDocumentHasNamespace),
        ),
    ];
    match unread.iter().find(|(_, written)| *written) {
        // Worded as the parser words a key it does not know, which is what
        // names it `manifest_unknown_field`.
        Some((key, _)) => Err(InstallError::Manifest(ManifestError::Json(format!(
            "unknown field `{key}`, which this version of Hew does not use"
        )))),
        None => Ok(()),
    }
}

/// Every file the package's manifest names must be in it. `rel` is
/// checked as a package path first; a name that is not one cannot be in
/// the package.
fn has_file(files: &BTreeMap<String, Vec<u8>>, rel: &str) -> bool {
    normalize_path(rel).is_ok_and(|p| files.contains_key(&p))
}

/// Builds a [`Package`] from files already read and named by package path
/// (each one passed [`normalize_path`]): `hew-plugin.json` must be at the
/// root (`manifest_missing`), be UTF-8, and parse
/// ([`plugin_manifest::parse`]); `main`, `icon`, `agent.notes`, every
/// action icon and every window's `html` must name files in the package
/// and `locales.catalogs` a folder holding at least one
/// (`manifest_file_missing`); at most [`MAX_PERMISSIONS`] permissions
/// are declared (`too_many_permissions`); `agent.notes` is at most
/// [`plugin_manifest::MAX_AGENT_NOTES_BYTES`] and an action icon at most
/// [`plugin_manifest::MAX_ICON_BYTES`] (`package_too_large`). The entry
/// count and total size are checked again here so the folder reader
/// shares them. A manifest holding a line Hew never acts on is refused
/// too ([`check_acted_on`]).
pub fn package_from_files(files: BTreeMap<String, Vec<u8>>) -> Result<Package, InstallError> {
    package_from_files_over(files, None)
}

/// Whether the reader refuses a `network:` permission or its caller does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Network {
    Refused,
    LeftToCaller,
}

/// [`package_from_files`] for reading again what is already installed: a
/// manifest equal to `stored`, the installed copy's, is never refused by
/// [`check_acted_on`].
pub(crate) fn package_from_files_over(
    files: BTreeMap<String, Vec<u8>>,
    stored: Option<&Manifest>,
) -> Result<Package, InstallError> {
    package_from_files_with(files, stored, Network::Refused)
}

fn package_from_files_with(
    files: Files,
    stored: Option<&Manifest>,
    network: Network,
) -> Result<Package, InstallError> {
    if files.len() > MAX_PACKAGE_ENTRIES
        || files.values().map(Vec::len).sum::<usize>() > MAX_PACKAGE_BYTES
        || files.values().any(|f| f.len() > MAX_ENTRY_BYTES)
    {
        return Err(InstallError::PackageTooLarge);
    }
    let text = files
        .get(MANIFEST_FILE)
        .ok_or(InstallError::ManifestMissing)?;
    let text = std::str::from_utf8(text).map_err(|_| {
        InstallError::Manifest(plugin_manifest::ManifestError::Json(
            "the file is not UTF-8 text".to_string(),
        ))
    })?;
    let manifest = plugin_manifest::parse(text)?;
    if stored != Some(&manifest) {
        if network == Network::Refused {
            check_no_network(&manifest)?;
        }
        check_acted_on(&manifest)?;
    }
    let declared = manifest.permissions.len() + manifest.optional_permissions.len();
    if declared > MAX_PERMISSIONS {
        return Err(InstallError::TooManyPermissions(declared));
    }

    let mut named: Vec<&str> = vec![manifest.main.as_str()];
    named.extend(manifest.icon.as_deref());
    named.extend(manifest.agent.as_ref().map(|a| a.notes.as_str()));
    let action_icons: Vec<&str> = manifest
        .contributes
        .actions
        .iter()
        .filter_map(|a| a.icon.as_ref())
        .flat_map(|i| i.paths())
        .collect();
    named.extend(&action_icons);
    named.extend(manifest.contributes.windows.iter().map(|w| w.html.as_str()));
    for rel in named {
        if !has_file(&files, rel) {
            return Err(InstallError::ManifestFileMissing(rel.to_string()));
        }
    }
    if let Some(notes) = manifest.agent.as_ref().map(|a| a.notes.as_str())
        && files
            .get(notes)
            .is_some_and(|f| f.len() > plugin_manifest::MAX_AGENT_NOTES_BYTES)
    {
        return Err(InstallError::PackageTooLarge);
    }
    if action_icons.iter().any(|rel| {
        files
            .get(*rel)
            .is_some_and(|f| f.len() > plugin_manifest::MAX_ICON_BYTES)
    }) {
        return Err(InstallError::PackageTooLarge);
    }
    if let Some(locales) = &manifest.locales {
        let folder = locales
            .catalogs
            .strip_suffix('/')
            .unwrap_or(&locales.catalogs);
        let ok = normalize_path(folder).is_ok_and(|folder| {
            let prefix = format!("{folder}/");
            files.keys().any(|k| k.starts_with(&prefix))
        });
        if !ok {
            return Err(InstallError::ManifestFileMissing(locales.catalogs.clone()));
        }
    }
    Ok(Package { manifest, files })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_package_hash_is_sha_256_in_lowercase_hex() {
        assert_eq!(
            package_sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn invisible_characters_include_the_bidi_controls() {
        for c in ['\u{202E}', '\u{2066}', '\u{200B}', '\u{FEFF}', '\u{061C}'] {
            assert!(is_invisible(c), "{:04X}", c as u32);
        }
        for c in ['a', ' ', 'é', '日'] {
            assert!(!is_invisible(c));
        }
    }

    #[test]
    fn a_file_inside_a_file_is_refused() {
        let mut set = PathSet::default();
        set.add("a", false).unwrap();
        set.add("a/b", false).unwrap();
        assert!(set.check_parents().is_err());
    }
}
