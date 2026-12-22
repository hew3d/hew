//! The plugin path across the wasm boundary: reading the plugin list,
//! reading a `.hewplugin`,
//! validating a manifest, building the consent payload, checking the Hew
//! version range, and checking an install against what is already
//! installed (the web build's store lives in the page, in OPFS; these are
//! the pure checks it runs, shared with the desktop through
//! `plugin-host`); building a running plugin's grant from its stored
//! record; and reporting a plugin's state to the bus.
//!
//! Compiled only in a preview build (`lib.rs` declares this module under
//! `cfg(hew_preview)`); each export is listed in the "plugins" entry's
//! `loader.kernelExports`, and a production kernel has none of them.
//!
//! An export throws a plain object `{name, args, detail}`
//! ([`PluginThrow`]): the refusal name the page sees, the values its message
//! needs, and today's English. In Rust the same error reads
//! `"CODE: explanation"`: `MANIFEST_<NAME>` for a manifest refusal (`NAME`
//! is the manifest error's refusal name, uppercased), `INSTALL_<NAME>` for
//! any other install refusal, and `PLUGIN_BAD_INPUT` when an argument is not
//! the JSON or version text it should be.

use crate::{ApiError, Scene};
use plugin_host::index::{self, InstalledState};
use plugin_host::{InstallError, InstallSource, Installed, semver};
use wasm_bindgen::prelude::*;

/// What a plugin export throws. JavaScript receives `{name, args, detail}`.
#[derive(Debug)]
pub struct PluginThrow {
    code: String,
    args: serde_json::Value,
    detail: String,
}

impl PluginThrow {
    /// The name the page sees: the code without its `INSTALL_` or
    /// `MANIFEST_` prefix, in lower case.
    fn name(&self) -> String {
        let code = self.code.as_str();
        if code.chars().any(|c| c.is_ascii_lowercase()) {
            return code.to_string();
        }
        code.strip_prefix("INSTALL_")
            .or_else(|| code.strip_prefix("MANIFEST_"))
            .unwrap_or(code)
            .to_ascii_lowercase()
    }
}

impl std::fmt::Display for PluginThrow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}

impl std::error::Error for PluginThrow {}

/// A `"CODE: explanation"` error, which needs no arguments.
impl From<ApiError> for PluginThrow {
    fn from(e: ApiError) -> PluginThrow {
        let text = e.to_string();
        let (code, detail) = text.split_once(": ").unwrap_or(("unknown", &text));
        PluginThrow {
            code: code.to_string(),
            args: serde_json::json!({}),
            detail: detail.to_string(),
        }
    }
}

impl From<PluginThrow> for JsValue {
    fn from(e: PluginThrow) -> JsValue {
        let object = serde_json::json!({ "name": e.name(), "args": e.args, "detail": e.detail });
        js_sys::JSON::parse(&object.to_string()).unwrap_or_else(|_| JsValue::from_str(&e.detail))
    }
}

fn install_error(e: &InstallError) -> PluginThrow {
    let prefix = match e {
        InstallError::Manifest(_) => "MANIFEST",
        _ => "INSTALL",
    };
    let report = e.report();
    PluginThrow {
        code: format!("{prefix}_{}", report.name.to_uppercase()),
        args: report.args,
        detail: report.detail,
    }
}

fn bad_input(what: &str, why: impl std::fmt::Display) -> PluginThrow {
    ApiError::new("PLUGIN_BAD_INPUT", &format!("{what}: {why}")).into()
}

/// A manifest from JSON, through the same validating parser a package's
/// `hew-plugin.json` goes through, so a manifest the page hands back in is
/// checked again rather than trusted.
fn manifest(text: &str) -> Result<plugin_manifest::Manifest, PluginThrow> {
    plugin_manifest::parse(text).map_err(|e| install_error(&InstallError::Manifest(e)))
}

fn to_json(value: &impl serde::Serialize) -> String {
    serde_json::to_string(value).expect("plugin install values serialize")
}

/// Reads a `.hewplugin` (`plugin_host::read_package_zip_spans`): every
/// entry stored, every path safe, the manifest valid and every file it
/// names present. Answers `{ "manifest": <normalized manifest>, "files":
/// [{ "path", "offset", "size" }, …] }`, sorted by path. The bytes stay
/// with the caller: `offset` counts from the start of the bytes passed in
/// and `bytes.slice(offset, offset + size)` is exactly the file Hew
/// checked, so the caller stores those slices and never reads the zip a
/// second time.
#[wasm_bindgen]
pub fn plugin_package_from_zip(bytes: &[u8]) -> Result<String, PluginThrow> {
    let (package, spans) =
        plugin_host::read_package_zip_spans(bytes).map_err(|e| install_error(&e))?;
    let files: Vec<serde_json::Value> = spans
        .iter()
        .map(|(path, span)| {
            serde_json::json!({ "path": path, "offset": span.offset, "size": span.size })
        })
        .collect();
    Ok(to_json(&serde_json::json!({
        "manifest": package.manifest,
        "files": files,
    })))
}

/// The consent payload (`plugin_host::consent`) as JSON. `manifest_json`
/// and `previous_manifest_json` are manifests (normalized or as written);
/// `source_json` an install source (`{ "kind": "file", "name" }`, ...);
/// `previous_installed_json` the installed record of the same id, when
/// this is an update. A file or folder source claiming a reserved id is
/// refused `INSTALL_RESERVED_ID` here, before anything is shown.
/// `catalogs_json` (optional) is the package's `en` and default catalogs, so
/// a `{ "$t": key }` name shows its English text.
#[wasm_bindgen]
pub fn plugin_consent(
    manifest_json: &str,
    source_json: &str,
    previous_installed_json: Option<String>,
    previous_manifest_json: Option<String>,
    signer: Option<String>,
    catalogs_json: Option<String>,
) -> Result<String, PluginThrow> {
    let manifest = manifest(manifest_json)?;
    let source: InstallSource =
        serde_json::from_str(source_json).map_err(|e| bad_input("source", e))?;
    plugin_host::check_source_id(&manifest, &source).map_err(|e| install_error(&e))?;
    let previous = previous_installed_json
        .map(|text| Installed::from_json(&manifest.id, text.as_bytes()))
        .transpose()
        .map_err(|e| install_error(&e))?;
    let previous_manifest = previous_manifest_json
        .map(|text| self::manifest(&text))
        .transpose()?;
    let catalogs = consent_catalogs(catalogs_json.as_deref());
    let payload = plugin_host::consent::consent_in(
        &manifest,
        &source,
        previous.as_ref(),
        previous_manifest.as_ref(),
        signer.as_deref(),
        &catalogs,
    );
    Ok(to_json(&payload))
}

/// The catalogs `plugin_consent` was given: a JSON array of flat objects of
/// text, `en` first and then the manifest's default. An entry that is not
/// one is left out, and so is everything when the whole is not an array:
/// a catalog never fails a consent.
fn consent_catalogs(text: Option<&str>) -> Vec<std::collections::BTreeMap<String, String>> {
    let Some(Ok(serde_json::Value::Array(entries))) =
        text.map(serde_json::from_str::<serde_json::Value>)
    else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter_map(|entry| serde_json::from_value(entry).ok())
        .collect()
}

/// Validates a `hew-plugin.json` (`plugin_manifest::parse`) and answers it
/// normalized: every default filled in, as `serde_json` writes the
/// `Manifest`. A refusal is `MANIFEST_<NAME>` with the manifest's own
/// explanation.
#[wasm_bindgen]
pub fn plugin_manifest_parse(text: &str) -> Result<String, PluginThrow> {
    Ok(to_json(&manifest(text)?))
}

/// Whether the manifest's `hew` range admits `running`
/// (`plugin_host::hew_version_ok`).
#[wasm_bindgen]
pub fn plugin_hew_version_ok(manifest_json: &str, running: &str) -> Result<bool, PluginThrow> {
    let manifest = manifest(manifest_json)?;
    let running = semver::Version::parse(running).map_err(|e| bad_input("running", e))?;
    Ok(plugin_host::hew_version_ok(&manifest, &running))
}

/// Whether a manifest may be installed from `source` next to what is
/// installed, with the same checks the desktop's `stage` makes, in this
/// order: a file or folder source may not claim a reserved id
/// (`INSTALL_RESERVED_ID`); the manifest's `hew` range must admit
/// `running` (`INSTALL_HEW_VERSION_UNSUPPORTED`); every `requires` entry
/// must be installed in a matching version (`INSTALL_DEPENDENCY_MISSING`)
/// and the `requires` graph must stay acyclic
/// (`INSTALL_DEPENDENCY_CYCLE`). `installed_json` is an array of
/// `{ "installed": <installed.json>, "manifest": <hew-plugin.json> }`, one
/// per installed plugin; each is checked again as it is read.
#[wasm_bindgen]
pub fn plugin_install_check(
    manifest_json: &str,
    source_json: &str,
    running: &str,
    installed_json: &str,
) -> Result<(), PluginThrow> {
    let manifest = manifest(manifest_json)?;
    let source: InstallSource =
        serde_json::from_str(source_json).map_err(|e| bad_input("source", e))?;
    let running = semver::Version::parse(running).map_err(|e| bad_input("running", e))?;
    let rows: Vec<serde_json::Value> =
        serde_json::from_str(installed_json).map_err(|e| bad_input("installed", e))?;
    let mut installed = Vec::with_capacity(rows.len());
    for row in rows {
        let record = row
            .get("installed")
            .ok_or_else(|| bad_input("installed", "a row has no \"installed\""))?;
        let id = record
            .get("id")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| bad_input("installed", "a record has no id"))?;
        let record = Installed::from_json(id, record.to_string().as_bytes())
            .map_err(|e| install_error(&e))?;
        let row_manifest = row
            .get("manifest")
            .ok_or_else(|| bad_input("installed", "a row has no \"manifest\""))?;
        installed.push((record, self::manifest(&row_manifest.to_string())?));
    }
    plugin_host::check_source_id(&manifest, &source).map_err(|e| install_error(&e))?;
    if !plugin_host::hew_version_ok(&manifest, &running) {
        return Err(install_error(&InstallError::HewVersionUnsupported {
            required: manifest
                .hew
                .as_ref()
                .map_or_else(String::new, ToString::to_string),
            running: running.to_string(),
        }));
    }
    plugin_host::check_requires(&manifest, &installed).map_err(|e| install_error(&e))
}

/// The installed plugins as the list exports take them (`InstalledState`,
/// a JSON array). A version that is not a version is left out of its row,
/// so one damaged record cannot fail the whole list.
fn installed_states(text: &str) -> Result<Vec<InstalledState>, PluginThrow> {
    let mut rows: Vec<serde_json::Value> =
        serde_json::from_str(text).map_err(|e| bad_input("installed", e))?;
    for row in &mut rows {
        for key in ["version", "previousVersion"] {
            let damaged = row
                .get(key)
                .and_then(serde_json::Value::as_str)
                .is_some_and(|v| semver::Version::parse(v).is_err());
            if damaged && let Some(object) = row.as_object_mut() {
                object.remove(key);
            }
        }
    }
    serde_json::from_value(serde_json::Value::Array(rows)).map_err(|e| bad_input("installed", e))
}

fn plugin_list(text: &str) -> Result<index::PluginList, PluginThrow> {
    index::parse_list(text.as_bytes())
        .map_err(|e| ApiError::new(e.name(), "Hew could not read the plugin list.").into())
}

/// What the plugin list offers (`plugin_host::index::build_view`) as JSON:
/// `fetchedAt` omitted and `stale` false, which the page fills in.
/// `list_json` is the cached `plugin-list.json`, absent when there is none;
/// one that does not parse is `plugin_list_invalid`.
#[wasm_bindgen]
pub fn plugin_list_view(
    list_json: Option<String>,
    installed_json: &str,
    running: &str,
) -> Result<String, PluginThrow> {
    let list = list_json.as_deref().map(plugin_list).transpose()?;
    let installed = installed_states(installed_json)?;
    let running = semver::Version::parse(running).map_err(|e| bad_input("running", e))?;
    Ok(to_json(&index::build_view(
        list.as_ref(),
        &installed,
        &running,
    )))
}

/// The version a stage request for `id` takes
/// (`plugin_host::index::stage_target`): `{ "id", "version", "source",
/// "commit"?, "package", "sha256", "bytes" }`, for the page to fetch and
/// check. Refused `install_blocked` or `install_not_on_list`.
#[wasm_bindgen]
pub fn plugin_list_stage(
    list_json: &str,
    installed_json: &str,
    running: &str,
    id: &str,
    version: &str,
) -> Result<String, PluginThrow> {
    let list = plugin_list(list_json)?;
    let installed = installed_states(installed_json)?;
    let running = semver::Version::parse(running).map_err(|e| bad_input("running", e))?;
    let (plugin, record) =
        index::stage_target(&list, id, version, &running, &installed).map_err(|e| {
            let text = match &e {
                index::StageError::Blocked(reason) => {
                    format!("The Hew plugin list blocked this plugin: {reason}")
                }
                index::StageError::NotOnList => "This version is no longer available.".to_string(),
            };
            PluginThrow::from(ApiError::new(e.name(), &text))
        })?;
    let mut target = serde_json::json!({
        "id": plugin.id,
        "version": record.version,
        "source": plugin.source,
        "package": record.package,
        "sha256": record.sha256,
        "bytes": record.bytes,
    });
    if let Some(commit) = &record.commit {
        target["commit"] = serde_json::Value::from(commit.as_str());
    }
    Ok(to_json(&target))
}

/// The most permission names [`plugin_grant_json`] takes: a record's
/// grant and its optional grants, each capped by the manifest's limit.
const MAX_GRANT_NAMES: usize = 2 * plugin_host::MAX_PERMISSIONS;
/// The longest document id [`plugin_grant_json`] binds a grant to.
const MAX_DOCUMENT_ID_BYTES: usize = 64;

/// A running plugin's grant, as the JSON [`Scene::api_plugin_connection_open`]
/// takes: `api::Grant::plugin` for plugin `id`, bound to `document` (the
/// window's document id, `doc_<n>`), holding the permissions `names_json`
/// names (a JSON array of strings: the stored record's `grant` and
/// `optional_granted`), at the ceiling those permissions derive. The
/// ceiling rule is `api`'s and nowhere else.
///
/// Nothing is dropped quietly: an id outside the plugin id grammar, or any
/// name that is not a permission a plugin may hold (`all` included), is
/// refused `MANIFEST_<NAME>`; a document id that is not 1 to 64 ASCII
/// letters, digits, `_` or `-`, names that are not an array of strings, or
/// more than 128 of them, are `PLUGIN_BAD_INPUT`. Repeated names count
/// once.
///
/// `viewer` (Shop Mode, a viewer of the model) keeps only what a viewer may
/// do: the permissions are cut to `model.read` and `view` after every name
/// was checked, whatever the record holds, and the ceiling is derived from
/// what is left. The cut is made here and nowhere else.
#[wasm_bindgen]
pub fn plugin_grant_json(
    id: &str,
    document: &str,
    names_json: &str,
    viewer: bool,
) -> Result<String, PluginThrow> {
    plugin_manifest::validate_plugin_id(id)
        .map_err(|e| install_error(&InstallError::Manifest(e)))?;
    let document_ok = !document.is_empty()
        && document.len() <= MAX_DOCUMENT_ID_BYTES
        && document
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if !document_ok {
        return Err(bad_input("document", "not a document id"));
    }
    let raw: Vec<String> = serde_json::from_str(names_json).map_err(|e| bad_input("names", e))?;
    if raw.len() > MAX_GRANT_NAMES {
        return Err(bad_input("names", format!("more than {MAX_GRANT_NAMES}")));
    }
    let mut names: Vec<plugin_manifest::PermissionName> = Vec::with_capacity(raw.len());
    for name in &raw {
        let parsed = plugin_manifest::PermissionName::parse(name)
            .map_err(|e| install_error(&InstallError::Manifest(e)))?;
        if !names.contains(&parsed) {
            names.push(parsed);
        }
    }
    let permissions = api::Grant::permissions_from_names(&names);
    // Every name that passed the plugin grammar must arrive as a
    // permission; one that `api` would drop is refused by name instead.
    if let Some(dropped) = names
        .iter()
        .find(|n| !permissions.iter().any(|p| p.to_wire() == n.as_str()))
    {
        return Err(install_error(&InstallError::Manifest(
            plugin_manifest::ManifestError::UnknownPermission(dropped.as_str().to_string()),
        )));
    }
    let permissions = if viewer {
        viewer_permissions(permissions)
    } else {
        permissions
    };
    let grant = api::Grant::plugin(id, Some(document), permissions);
    Ok(to_json(&grant))
}

/// What a viewer's grant keeps of `permissions`: reading the model and the
/// view, nothing that writes, saves, reaches files, the clipboard, the
/// Library or the network.
fn viewer_permissions(
    permissions: std::collections::BTreeSet<api::Permission>,
) -> std::collections::BTreeSet<api::Permission> {
    permissions
        .into_iter()
        .filter(|p| matches!(p, api::Permission::ModelRead | api::Permission::View))
        .collect()
}

/// What a grant change would ask the person, for the web's sheet (the
/// desktop asks in its own confirmation, with the same lines): plugin
/// `manifest_json`'s stored record `installed_json` changed to `grant_json`
/// (permission names from the manifest's `permissions`) and
/// `optional_json` (from its `optionalPermissions`). Answers `{ "added":
/// [{ "name", "text" }, ...], "warnings": [text, ...] }`: a line for each
/// permission the change adds (none when it only takes away, which asks
/// nothing); `warnings` is empty at present. A name the
/// manifest does not declare where it is given is refused
/// `MANIFEST_UNKNOWN_PERMISSION`, as the desktop refuses it; names that
/// are not lists of permission names are `PLUGIN_BAD_INPUT` or the
/// manifest refusal of the name.
#[wasm_bindgen]
pub fn plugin_grant_lines(
    manifest_json: &str,
    installed_json: &str,
    grant_json: &str,
    optional_json: &str,
) -> Result<String, PluginThrow> {
    let manifest = manifest(manifest_json)?;
    let current = Installed::from_json(&manifest.id, installed_json.as_bytes())
        .map_err(|e| install_error(&e))?;
    let names =
        |what: &str, text: &str| -> Result<Vec<plugin_manifest::PermissionName>, PluginThrow> {
            let raw: Vec<String> = serde_json::from_str(text).map_err(|e| bad_input(what, e))?;
            if raw.len() > MAX_GRANT_NAMES {
                return Err(bad_input(what, format!("more than {MAX_GRANT_NAMES}")));
            }
            raw.iter()
                .map(|n| {
                    plugin_manifest::PermissionName::parse(n)
                        .map_err(|e| install_error(&InstallError::Manifest(e)))
                })
                .collect()
        };
    let grant = names("grant", grant_json)?;
    let optional = names("optional", optional_json)?;
    let undeclared = grant
        .iter()
        .find(|p| !manifest.permissions.contains(p))
        .or_else(|| {
            optional
                .iter()
                .find(|p| !manifest.optional_permissions.contains(p))
        });
    if let Some(p) = undeclared {
        return Err(install_error(&InstallError::Manifest(
            plugin_manifest::ManifestError::UnknownPermission(p.as_str().to_string()),
        )));
    }
    let mut added: Vec<plugin_manifest::PermissionName> = Vec::new();
    for p in grant.iter().filter(|p| !current.grant.contains(p)).chain(
        optional
            .iter()
            .filter(|p| !current.optional_granted.contains(p)),
    ) {
        if !added.contains(p) {
            added.push(p.clone());
        }
    }
    let lines: Vec<plugin_host::PermissionLine> =
        added.iter().map(plugin_host::permission_line).collect();
    Ok(to_json(&serde_json::json!({
        "added": lines,
        "warnings": plugin_host::window_warnings(&manifest),
    })))
}

/// The states a plugin reports through `plugin_state`.
const PLUGIN_STATES: &[&str] = &["loaded", "unloaded", "crashed", "grant_changed"];
/// The longest `detail` a `plugin_state` event carries, in characters.
const MAX_STATE_DETAIL_CHARS: usize = 200;

#[wasm_bindgen]
impl Scene {
    /// Replaces the grant of a running plugin's connection in place
    /// (`api::Connection::set_grant`): a person granted the plugin more
    /// while it runs, and its calls and events follow the new grant from
    /// the next frame on, without a reconnect. `grant_json` is what
    /// [`plugin_grant_json`] answers: a plugin's grant at the ceiling its
    /// permissions derive, never one holding `all`. Refuses `GRANT` for
    /// malformed JSON, any other grant shape, an unknown connection, a
    /// connection not opened for a plugin, or a grant for another plugin or
    /// another document; nothing changes on a refusal. Runs while a plugin
    /// command holds the document (it touches only the connection), so a
    /// grant given during a command applies to that command's later calls.
    pub fn api_connection_set_grant(
        &mut self,
        conn_id: u32,
        grant_json: &str,
    ) -> Result<(), ApiError> {
        let grant: api::Grant = serde_json::from_str(grant_json)
            .map_err(|e| ApiError::new("GRANT", &format!("malformed grant: {e}")))?;
        let Some(plugin) = grant.plugin.clone() else {
            return Err(ApiError::new("GRANT", "the grant is not a plugin's"));
        };
        let rebuilt = api::Grant::plugin(
            &plugin,
            grant.document.as_deref(),
            grant.permissions.clone(),
        );
        if grant.holds(&api::Permission::All) || rebuilt != grant {
            return Err(ApiError::new(
                "GRANT",
                "the grant is not one plugin_grant_json builds",
            ));
        }
        let Some(conn) = self.api_connections.get_mut(&conn_id) else {
            return Err(ApiError::new("GRANT", "unknown API connection"));
        };
        conn.set_grant(grant)
            .map_err(|e| ApiError::new("GRANT", e.name()))
    }

    /// Opens a read scope on a connection (`api::Connection::begin_read_scope`):
    /// until the matching [`Scene::api_connection_end_read_scope`], every
    /// call on it that would change the document model is refused
    /// `read_only_forward` (saving, export, selection and view commands are
    /// not document-model changes and pass). A plugin host holds one on the
    /// plugin's own connection while a read-only command of the plugin is
    /// open and no mutating one is. Scopes nest; closing the connection
    /// takes them with it. Refuses `READ_SCOPE` for an unknown connection.
    /// Runs while a compound holds the document (it touches only the
    /// connection).
    pub fn api_connection_begin_read_scope(&mut self, conn_id: u32) -> Result<(), ApiError> {
        let Some(conn) = self.api_connections.get_mut(&conn_id) else {
            return Err(ApiError::new("READ_SCOPE", "unknown API connection"));
        };
        conn.begin_read_scope();
        Ok(())
    }

    /// Closes one read scope [`Scene::api_connection_begin_read_scope`]
    /// opened on a connection; an extra close does nothing. Refuses
    /// `READ_SCOPE` for an unknown connection. Runs while a compound holds
    /// the document.
    pub fn api_connection_end_read_scope(&mut self, conn_id: u32) -> Result<(), ApiError> {
        let Some(conn) = self.api_connections.get_mut(&conn_id) else {
            return Err(ApiError::new("READ_SCOPE", "unknown API connection"));
        };
        conn.end_read_scope();
        Ok(())
    }

    /// The host reports a plugin's state; the next [`Scene::drain_events`]
    /// sends `plugin_state` `{plugin, state, detail?}` to every connection
    /// subscribed to it. `id` must follow the plugin id grammar
    /// (`MANIFEST_<NAME>` otherwise) and `state` be one of `loaded`,
    /// `unloaded`, `crashed` or `grant_changed` (`PLUGIN_BAD_INPUT`
    /// otherwise). `detail` may come from the plugin (a crash message), so
    /// it is cleaned like any plugin text and cut to 200 characters; one
    /// that cleans to nothing is left out. Nothing is queued on a refusal.
    pub fn note_plugin_state(
        &mut self,
        id: &str,
        state: &str,
        detail: Option<String>,
    ) -> Result<(), PluginThrow> {
        plugin_manifest::validate_plugin_id(id)
            .map_err(|e| install_error(&InstallError::Manifest(e)))?;
        if !PLUGIN_STATES.contains(&state) {
            return Err(bad_input("state", "not a plugin state"));
        }
        let mut params = serde_json::json!({ "plugin": id, "state": state });
        // Cut before cleaning, so a huge message costs no more than a long
        // one; cleaning only ever shortens it further.
        if let Some(detail) = detail
            .map(|d| {
                d.chars()
                    .take(16 * MAX_STATE_DETAIL_CHARS)
                    .collect::<String>()
            })
            .map(|d| plugin_host::clean_text(&d, MAX_STATE_DETAIL_CHARS))
            .filter(|d| !d.is_empty())
        {
            params["detail"] = serde_json::Value::String(detail);
        }
        self.pending_host_events
            .push(("plugin_state".to_string(), params));
        Ok(())
    }

    /// The host reports what happened to one of plugin `plugin`'s windows;
    /// the next [`Scene::drain_events`] sends it to that plugin's own
    /// subscribed connections and to first-party ones, never to another
    /// plugin. `event` is `window_closed` `{window, reason}`, with `reason`
    /// one of `user` (the close button), `plugin` (`hew.ui.close`) or
    /// `host`, or `surface_closed` `{window}` (Hew closed a page that
    /// navigated away), which takes no reason. The host reports only while
    /// the plugin is running. `plugin` must follow the plugin id grammar
    /// (`MANIFEST_<NAME>` otherwise); an event, window id or reason outside
    /// these is `PLUGIN_BAD_INPUT`. Nothing is queued on a refusal.
    pub fn note_ui_event(
        &mut self,
        plugin: &str,
        event: &str,
        window: &str,
        reason: Option<String>,
    ) -> Result<(), PluginThrow> {
        plugin_manifest::validate_plugin_id(plugin)
            .map_err(|e| install_error(&InstallError::Manifest(e)))?;
        if !plugin_manifest::contribution_id_ok(window) {
            return Err(bad_input("window", "not a window id"));
        }
        let (name, params) = match (event, reason.as_deref()) {
            ("window_closed", Some(reason @ ("user" | "plugin" | "host"))) => (
                "window_closed",
                serde_json::json!({ "window": window, "reason": reason }),
            ),
            ("window_closed", _) => return Err(bad_input("reason", "not a close reason")),
            ("surface_closed", None) => ("surface_closed", serde_json::json!({ "window": window })),
            ("surface_closed", Some(_)) => {
                return Err(bad_input("reason", "surface_closed takes none"));
            }
            _ => return Err(bad_input("event", "not a window event")),
        };
        self.pending_ui_events
            .push((plugin.to_string(), name, params));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::io::Write;

    const MANIFEST: &str = r#"{"manifest":1,"id":"com.example.web","name":"Web","version":"1.2.0","api":1,"main":"main.js","hew":">=1.0","permissions":["model.read","network:api.example.com"]}"#;

    fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, data) in entries {
            w.start_file(*name, options).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    /// [`MANIFEST`] as a package may hold it: no `network:` permission.
    fn package_manifest() -> String {
        MANIFEST.replace("network:api.example.com", "view")
    }

    fn code(e: impl std::fmt::Display) -> String {
        e.to_string().split(':').next().unwrap().to_string()
    }

    #[test]
    fn a_package_answers_its_manifest_and_file_list() {
        let manifest = package_manifest();
        let bytes = zip(&[
            ("hew-plugin.json", manifest.as_bytes()),
            ("main.js", b"// main"),
            ("assets/icon.svg", b"<svg/>"),
        ]);
        let v: Value = serde_json::from_str(&plugin_package_from_zip(&bytes).unwrap()).unwrap();
        assert_eq!(v["manifest"]["id"], "com.example.web");
        let files = v["files"].as_array().unwrap();
        let paths: Vec<&str> = files.iter().map(|f| f["path"].as_str().unwrap()).collect();
        assert_eq!(paths, ["assets/icon.svg", "hew-plugin.json", "main.js"]);
        // Each span is the file's bytes in the archive given.
        for (f, expected) in files.iter().zip([
            b"<svg/>".as_slice(),
            manifest.as_bytes(),
            b"// main".as_slice(),
        ]) {
            let offset = f["offset"].as_u64().unwrap() as usize;
            let size = f["size"].as_u64().unwrap() as usize;
            assert_eq!(&bytes[offset..offset + size], expected, "{f}");
        }
        // The normalized manifest parses back to the same manifest.
        let again = plugin_manifest_parse(&v["manifest"].to_string()).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&again).unwrap(),
            v["manifest"]
        );
    }

    #[test]
    fn package_refusals_carry_their_names() {
        let manifest = package_manifest();
        assert_eq!(
            code(plugin_package_from_zip(&zip(&[("main.js", b"x")])).unwrap_err()),
            "INSTALL_MANIFEST_MISSING"
        );
        assert_eq!(
            code(
                plugin_package_from_zip(&zip(&[("hew-plugin.json", manifest.as_bytes())]))
                    .unwrap_err()
            ),
            "INSTALL_MANIFEST_FILE_MISSING"
        );
        assert_eq!(
            code(plugin_package_from_zip(&zip(&[("hew-plugin.json", b"{}")])).unwrap_err()),
            "MANIFEST_MANIFEST_MALFORMED"
        );
        assert_eq!(
            code(plugin_package_from_zip(b"nope").unwrap_err()),
            "INSTALL_PACKAGE_UNREADABLE"
        );
        let bad = zip(&[
            ("hew-plugin.json", manifest.as_bytes()),
            ("main.js", b"x"),
            ("CON.js", b"x"),
        ]);
        assert_eq!(
            code(plugin_package_from_zip(&bad).unwrap_err()),
            "INSTALL_PACKAGE_PATH_INVALID"
        );
    }

    #[test]
    fn manifest_parse_normalizes_or_refuses_by_name() {
        let v: Value = serde_json::from_str(&plugin_manifest_parse(MANIFEST).unwrap()).unwrap();
        assert_eq!(v["data"]["version"], 1, "defaults are filled in");
        assert!(v["activation"].is_array());
        let e = plugin_manifest_parse(r#"{"manifest":1}"#).unwrap_err();
        assert_eq!(code(e), "MANIFEST_MANIFEST_MALFORMED");
        let unknown = MANIFEST.replace("model.read", "everything");
        let e = plugin_manifest_parse(&unknown).unwrap_err();
        assert_eq!(code(e), "MANIFEST_UNKNOWN_PERMISSION");
        assert!(e_text(plugin_manifest_parse(&unknown)).contains("everything"));
    }

    fn e_text(r: Result<String, PluginThrow>) -> String {
        r.unwrap_err().to_string()
    }

    #[test]
    fn consent_answers_the_payload() {
        let source = r#"{"kind":"file","name":"web.hewplugin"}"#;
        let v: Value = serde_json::from_str(
            &plugin_consent(MANIFEST, source, None, None, None, None).unwrap(),
        )
        .unwrap();
        assert_eq!(v["name"], "Web");
        assert_eq!(v["unsigned"], true);
        assert_eq!(v["warnings"], json!([]));
        assert_eq!(
            v["source"],
            json!({ "kind": "file", "name": "web.hewplugin" })
        );
        assert_eq!(v["update"], Value::Null);

        let previous = json!({
            "schema": 1, "id": "com.example.web", "version": "1.0.0",
            "source": { "kind": "file", "name": "web.hewplugin" }, "installed_at_ms": 1,
            "grant": ["model.read"], "enabled": true, "data_version": 1
        })
        .to_string();
        let v: Value = serde_json::from_str(
            &plugin_consent(
                MANIFEST,
                source,
                Some(previous),
                Some(MANIFEST.replace("1.2.0", "1.0.0")),
                None,
                None,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(v["update"]["from_version"], "1.0.0");
        assert_eq!(v["update"]["added"][0]["name"], "network:api.example.com");
        assert_eq!(v["replaces"], json!({ "name": "Web", "version": "1.0.0" }));
    }

    /// Both exports say only that the manifest declares a window; the page
    /// words it.
    #[test]
    fn a_declared_window_is_reported_as_window_can_send() {
        let windowed = MANIFEST.replacen(
            '{',
            r#"{"contributes":{"windows":[{"id":"main","title":"Main","html":"window.html"}]},"#,
            1,
        );
        let source = r#"{"kind":"file","name":"web.hewplugin"}"#;
        let v: Value = serde_json::from_str(
            &plugin_consent(&windowed, source, None, None, None, None).unwrap(),
        )
        .unwrap();
        assert_eq!(v["warnings"], json!(["window_can_send"]));

        let installed = json!({
            "schema": 1, "id": "com.example.web", "version": "1.2.0",
            "source": { "kind": "file", "name": "web.hewplugin" }, "installed_at_ms": 1,
            "grant": [], "enabled": true, "data_version": 1
        })
        .to_string();
        let v: Value = serde_json::from_str(
            &plugin_grant_lines(&windowed, &installed, &names(&["model.read"]), &names(&[]))
                .map_err(code)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(v["warnings"], json!(["window_can_send"]));
    }

    #[test]
    fn consent_refuses_bad_input_and_reserved_ids() {
        let source = r#"{"kind":"file","name":"x"}"#;
        assert_eq!(
            code(plugin_consent(MANIFEST, "{}", None, None, None, None).unwrap_err()),
            "PLUGIN_BAD_INPUT"
        );
        let reserved = MANIFEST.replace("com.example.web", "org.hew3d.web");
        assert_eq!(
            code(plugin_consent(&reserved, source, None, None, None, None).unwrap_err()),
            "INSTALL_RESERVED_ID"
        );
        let newer = json!({ "schema": 2, "id": "com.example.web" }).to_string();
        assert_eq!(
            code(plugin_consent(MANIFEST, source, Some(newer), None, None, None).unwrap_err()),
            "INSTALL_INSTALLED_UNREADABLE"
        );
        assert_eq!(
            code(plugin_consent("{", source, None, None, None, None).unwrap_err()),
            "MANIFEST_MANIFEST_MALFORMED"
        );
    }

    // M5 Q1: `plugin_consent`'s optional sixth argument is the package's
    // catalogs as JSON, an array of flat objects, `en` first and then the
    // manifest's default; a `{ "$t": key }` name resolves from them.
    const KEYED: &str = r#"{"manifest":1,"id":"com.example.web","name":{"$t":"name"},"version":"1.2.0","api":1,"main":"main.js","hew":">=1.0","permissions":["model.read"],"locales":{"default":"de","catalogs":"locales"}}"#;
    const FILE_SOURCE: &str = r#"{"kind":"file","name":"web.hewplugin"}"#;

    fn consent_name(catalogs: Option<&str>) -> String {
        let v: Value = serde_json::from_str(
            &plugin_consent(
                KEYED,
                FILE_SOURCE,
                None,
                None,
                None,
                catalogs.map(str::to_string),
            )
            .unwrap(),
        )
        .unwrap();
        v["name"].as_str().unwrap().to_string()
    }

    #[test]
    fn consent_resolves_a_keyed_name_from_the_catalogs() {
        assert_eq!(
            consent_name(Some(r#"[{"name":"Hello"},{"name":"Hallo"}]"#)),
            "Hello"
        );
        // `en` lacks the key: the default's catalog answers.
        assert_eq!(consent_name(Some(r#"[{},{"name":"Hallo"}]"#)), "Hallo");
    }

    #[test]
    fn consent_without_catalogs_is_unchanged() {
        // No argument: the id stands for a keyed name, as before.
        assert_eq!(consent_name(None), "com.example.web");
        assert_eq!(consent_name(Some("[]")), "com.example.web");
    }

    #[test]
    fn consent_ignores_malformed_catalogs_and_never_fails_on_them() {
        for bad in [
            "not json",
            r#"{"name":"Hello"}"#,
            r#"[1,2]"#,
            r#"[{"name":5}]"#,
            r#"["x"]"#,
            "null",
        ] {
            assert_eq!(consent_name(Some(bad)), "com.example.web", "{bad}");
        }
        // One bad entry leaves out only itself.
        assert_eq!(
            consent_name(Some(r#"[{"name":5},{"name":"Hallo"}]"#)),
            "Hallo",
            "a catalog that is not flat strings holds nothing; the next still answers"
        );
    }

    fn row(id: &str, version: &str, requires: &[&str]) -> Value {
        let manifest = json!({
            "manifest": 1, "id": id, "name": "Dep", "version": version, "api": 1,
            "main": "main.js",
            "requires": requires.iter().map(|r| json!({ "id": r, "range": "*" })).collect::<Vec<_>>()
        });
        json!({
            "installed": {
                "schema": 1, "id": id, "version": version,
                "source": { "kind": "file", "name": "x" }, "installed_at_ms": 1,
                "grant": [], "enabled": true, "data_version": 1
            },
            "manifest": manifest
        })
    }

    #[test]
    fn install_check_runs_each_check_in_order() {
        let file = r#"{"kind":"file","name":"x.hewplugin"}"#;
        assert_eq!(
            plugin_install_check(MANIFEST, file, "1.4.0", "[]").map_err(code),
            Ok(())
        );
        // Reserved id first, even when the version would also fail.
        let reserved = MANIFEST
            .replace("com.example.web", "org.hew3d.web")
            .replace(">=1.0", ">=9.0");
        assert_eq!(
            code(plugin_install_check(&reserved, file, "1.4.0", "[]").unwrap_err()),
            "INSTALL_RESERVED_ID"
        );
        // Then the version, even when a dependency is also missing.
        let later = MANIFEST.replace(
            r#""hew":">=1.0""#,
            r#""hew":">=9.0","requires":[{"id":"com.example.base","range":"*"}]"#,
        );
        assert_eq!(
            code(plugin_install_check(&later, file, "1.4.0", "[]").unwrap_err()),
            "INSTALL_HEW_VERSION_UNSUPPORTED"
        );
        // Then requires: missing, then a cycle through what is installed.
        let needs = MANIFEST.replace(
            r#""hew":">=1.0""#,
            r#""hew":">=1.0","requires":[{"id":"com.example.base","range":"^1"}]"#,
        );
        assert_eq!(
            code(plugin_install_check(&needs, file, "1.4.0", "[]").unwrap_err()),
            "INSTALL_DEPENDENCY_MISSING"
        );
        let old_base = json!([row("com.example.base", "0.5.0", &[])]).to_string();
        assert_eq!(
            code(plugin_install_check(&needs, file, "1.4.0", &old_base).unwrap_err()),
            "INSTALL_DEPENDENCY_MISSING"
        );
        let base = json!([row("com.example.base", "1.0.0", &[])]).to_string();
        assert_eq!(
            plugin_install_check(&needs, file, "1.4.0", &base).map_err(code),
            Ok(())
        );
        let looped = json!([row("com.example.base", "1.0.0", &["com.example.web"])]).to_string();
        let e = plugin_install_check(&needs, file, "1.4.0", &looped).unwrap_err();
        assert!(
            e.to_string()
                .contains("com.example.web → com.example.base → com.example.web"),
            "{e}"
        );
        assert_eq!(code(e), "INSTALL_DEPENDENCY_CYCLE");
    }

    #[test]
    fn install_check_refuses_bad_input() {
        let file = r#"{"kind":"file","name":"x"}"#;
        for (source, running, installed) in [
            ("{}", "1.4.0", "[]"),
            (file, "one", "[]"),
            (file, "1.4.0", "{}"),
            (file, "1.4.0", r#"[{"manifest":{}}]"#),
        ] {
            assert_eq!(
                code(plugin_install_check(MANIFEST, source, running, installed).unwrap_err()),
                "PLUGIN_BAD_INPUT",
                "{source} {running} {installed}"
            );
        }
        let newer =
            json!([{ "installed": { "schema": 2, "id": "com.example.base" }, "manifest": {} }])
                .to_string();
        assert_eq!(
            code(plugin_install_check(MANIFEST, file, "1.4.0", &newer).unwrap_err()),
            "INSTALL_INSTALLED_UNREADABLE"
        );
    }

    #[test]
    fn hew_version_checks_the_range() {
        assert!(plugin_hew_version_ok(MANIFEST, "1.4.0").unwrap());
        let later = MANIFEST.replace(">=1.0", ">=9.0");
        assert!(!plugin_hew_version_ok(&later, "1.4.0").unwrap());
        assert_eq!(
            code(plugin_hew_version_ok(MANIFEST, "one").unwrap_err()),
            "PLUGIN_BAD_INPUT"
        );
    }

    fn names(list: &[&str]) -> String {
        serde_json::to_string(list).unwrap()
    }

    #[test]
    fn a_grant_from_names_opens_a_connection_holding_exactly_it() {
        let list = [
            "model.read",
            "view",
            "network:api.example.com",
            "attributes.write:com.example.web",
            "model.read",
        ];
        let json = plugin_grant_json("com.example.web", "doc_3", &names(&list), false).unwrap();
        let parsed: Vec<plugin_manifest::PermissionName> = list
            .iter()
            .map(|n| plugin_manifest::PermissionName::parse(n).unwrap())
            .collect();
        let expected = api::Grant::plugin(
            "com.example.web",
            Some("doc_3"),
            api::Grant::permissions_from_names(&parsed),
        );
        assert_eq!(serde_json::from_str::<api::Grant>(&json).unwrap(), expected);
        assert_eq!(expected.permissions.len(), 4, "a repeat counts once");
        assert_eq!(
            expected.ceiling,
            api::Ceiling::App,
            "view is a live permission"
        );

        let mut scene = Scene::new();
        let conn = scene.api_plugin_connection_open(&json).unwrap();
        assert_eq!(scene.api_connections[&conn].grant(), &expected);

        // Without a live permission the ceiling is Core, decided by `api`.
        let json =
            plugin_grant_json("com.example.web", "doc_1", &names(&["model.read"]), false).unwrap();
        let grant: api::Grant = serde_json::from_str(&json).unwrap();
        assert_eq!(grant.ceiling, api::Ceiling::Core);
        assert_eq!(grant.plugin.as_deref(), Some("com.example.web"));
        assert_eq!(grant.document.as_deref(), Some("doc_1"));
        let conn = scene.api_plugin_connection_open(&json).unwrap();
        assert_eq!(scene.api_connections[&conn].grant(), &grant);

        // No names: a grant that holds nothing, still a plugin's.
        let json = plugin_grant_json("com.example.web", "doc_1", "[]", false).unwrap();
        let grant: api::Grant = serde_json::from_str(&json).unwrap();
        assert!(grant.permissions.is_empty());
        scene.api_plugin_connection_open(&json).unwrap();
    }

    #[test]
    fn a_grant_refuses_what_a_plugin_may_not_hold_by_name() {
        let ok = names(&["model.read"]);
        for (list, expected) in [
            (vec!["model.read", "all"], "MANIFEST_UNKNOWN_PERMISSION"),
            (vec!["always"], "MANIFEST_UNKNOWN_PERMISSION"),
            (vec!["first_party"], "MANIFEST_UNKNOWN_PERMISSION"),
            (
                vec!["network:*.example.com"],
                "MANIFEST_PERMISSION_TOO_BROAD",
            ),
            (
                vec!["attributes.write:hew.core"],
                "MANIFEST_UNKNOWN_PERMISSION",
            ),
            (vec!["Model.Read"], "MANIFEST_UNKNOWN_PERMISSION"),
            (vec![""], "MANIFEST_UNKNOWN_PERMISSION"),
        ] {
            let e =
                plugin_grant_json("com.example.web", "doc_1", &names(&list), false).unwrap_err();
            assert_eq!(code(e), expected, "{list:?}");
        }
        let e = plugin_grant_json("com.example.web", "doc_1", &names(&["all"]), false).unwrap_err();
        assert!(e.to_string().contains("\"all\""), "{e}");
        for (id, expected) in [
            ("../x", "MANIFEST_INVALID_PLUGIN_ID"),
            ("A.b", "MANIFEST_INVALID_PLUGIN_ID"),
            ("", "MANIFEST_INVALID_PLUGIN_ID"),
            ("hew.core", "MANIFEST_RESERVED_PLUGIN_ID"),
        ] {
            assert_eq!(
                code(plugin_grant_json(id, "doc_1", &ok, false).unwrap_err()),
                expected,
                "{id:?}"
            );
        }
        let long = "d".repeat(MAX_DOCUMENT_ID_BYTES + 1);
        for document in ["", "doc 1", "doc_1\n", "doc/1", long.as_str()] {
            assert_eq!(
                code(plugin_grant_json("com.example.web", document, &ok, false).unwrap_err()),
                "PLUGIN_BAD_INPUT",
                "{document:?}"
            );
        }
        let many: Vec<String> = (0..=MAX_GRANT_NAMES)
            .map(|i| format!("network:h{i}.example.com"))
            .collect();
        let many = serde_json::to_string(&many).unwrap();
        for bad in ["{}", "[1]", "\"model.read\"", "", many.as_str()] {
            assert_eq!(
                code(plugin_grant_json("com.example.web", "doc_1", bad, false).unwrap_err()),
                "PLUGIN_BAD_INPUT",
                "{bad}"
            );
        }
    }

    /// The viewer cut leaves `model.read` and `view` at most, whatever the
    /// names, and still refuses a name no plugin may hold.
    #[test]
    fn a_viewer_grant_keeps_nothing_that_writes() {
        let every = [
            "model.read",
            "model.write",
            "attributes.write",
            "attributes.write:com.other.app",
            "view",
            "documents.save",
            "documents.discard",
            "documents.other",
            "files",
            "clipboard",
            "library",
            "network:api.example.com",
        ];
        assert_eq!(every.len(), plugin_manifest::PERMISSION_NAMES.len() + 2);
        let grant = |list: &[&str]| -> api::Grant {
            serde_json::from_str(
                &plugin_grant_json("com.example.web", "doc_1", &names(list), true).unwrap(),
            )
            .unwrap()
        };
        let all = grant(&every);
        let kept: Vec<String> = all.permissions.iter().map(|p| p.to_wire()).collect();
        assert_eq!(kept, ["model.read", "view"]);
        assert_eq!(all.ceiling, api::Ceiling::App, "view is a live permission");
        assert_eq!(all.plugin.as_deref(), Some("com.example.web"));
        assert_eq!(all.document.as_deref(), Some("doc_1"));
        // Every subset: nothing outside the two survives, and each of the
        // two survives exactly when it was named.
        for (i, name) in every.iter().enumerate() {
            let rest: Vec<&str> = every
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, n)| *n)
                .collect();
            for list in [vec![*name], rest] {
                let g = grant(&list);
                for p in &g.permissions {
                    assert!(
                        matches!(p, api::Permission::ModelRead | api::Permission::View),
                        "{list:?} kept {p:?}"
                    );
                }
                assert_eq!(
                    g.permissions.contains(&api::Permission::ModelRead),
                    list.contains(&"model.read")
                );
                assert_eq!(
                    g.permissions.contains(&api::Permission::View),
                    list.contains(&"view")
                );
            }
        }
        let write_only = grant(&["model.write", "documents.save"]);
        assert!(write_only.permissions.is_empty());
        assert_eq!(write_only.ceiling, api::Ceiling::Core);
        // The names are checked before the cut.
        for list in [vec!["all"], vec!["network:*.example.com"], vec!["nope"]] {
            assert!(plugin_grant_json("com.example.web", "doc_1", &names(&list), true).is_err());
        }
        // A viewer connection is refused a write the kernel would otherwise allow.
        let mut scene = Scene::new();
        let json = plugin_grant_json("com.example.web", "doc_1", &names(&every), true).unwrap();
        let conn = scene.api_plugin_connection_open(&json).unwrap();
        hello_attach(&mut scene, conn);
        let r = reply(&mut scene, conn, write_frame(5));
        assert_eq!(r["error"]["code"], -32001, "{r}");
    }

    fn hello_attach(scene: &mut Scene, conn: u32) {
        for frame in [
            json!({"jsonrpc":"2.0","id":0,"method":"hew.meta.hello","params":{"protocol":1}}),
            json!({"jsonrpc":"2.0","id":1,"method":"hew.doc.attach","params":{}}),
        ] {
            let r = reply(scene, conn, frame);
            assert!(r.get("error").is_none(), "{r}");
        }
    }

    /// A write that records an undo entry: a rectangle on the ground.
    fn write_frame(id: u32) -> Value {
        let x = f64::from(id) * 3.0;
        json!({"jsonrpc":"2.0","id":id,"method":"hew.sketch.draw_rect","params":{"plane":{"ground":true},"corner_a":[x,0.0,0.0],"corner_b":[x + 1.0,1.0,0.0]}})
    }

    /// The reply inside a tagged `api_dispatch_in_forward` answer.
    fn in_forward(scene: &mut Scene, conn: u32, token: u64, frame: Value) -> Value {
        let tagged = scene
            .api_dispatch_in_forward(conn, token, &frame.to_string())
            .unwrap();
        let v: Value = serde_json::from_str(&tagged).unwrap();
        serde_json::from_str(v["reply"].as_str().expect("a reply")).unwrap()
    }

    /// A write the plugin's grant refused inside its own open command runs
    /// after the grant is widened, on the same connection, while the
    /// compound still holds the document; the change lands in that one
    /// undo entry.
    #[test]
    fn a_widened_grant_admits_a_call_refused_before_inside_an_open_compound() {
        let mut scene = Scene::new();
        scene
            .register_plugin_commands(
                "com.example.web",
                r#"[{"id":"cut","class":"mutating","summary":"Cuts.","label":"Cut"}]"#,
            )
            .unwrap();
        let caller = scene.api_connection_open();
        hello_attach(&mut scene, caller);
        let read =
            plugin_grant_json("com.example.web", "doc_1", &names(&["model.read"]), false).unwrap();
        let plugin = scene.api_plugin_connection_open(&read).unwrap();
        hello_attach(&mut scene, plugin);
        let subscribed = reply(
            &mut scene,
            plugin,
            json!({"jsonrpc":"2.0","id":2,"method":"hew.event.subscribe","params":{"events":["document_changed","selection_changed"]}}),
        );
        assert_eq!(subscribed["result"]["denied"], json!(["selection_changed"]));

        let tagged = scene
            .api_dispatch(
                caller,
                r#"{"jsonrpc":"2.0","id":9,"method":"com.example.web.cut","params":{}}"#,
            )
            .unwrap();
        let token = serde_json::from_str::<Value>(&tagged).unwrap()["pending"]["token"]
            .as_u64()
            .unwrap();
        let before = scene.doc.undo_depth();
        let kt = scene.compound_begin(caller, token).unwrap();
        assert!(scene.busy());

        let refused = in_forward(&mut scene, plugin, token, write_frame(10));
        assert_eq!(refused["error"]["code"], -32001, "{refused}");

        let wide = plugin_grant_json(
            "com.example.web",
            "doc_1",
            &names(&["model.read", "model.write", "view"]),
            false,
        )
        .unwrap();
        scene.api_connection_set_grant(plugin, &wide).unwrap();
        assert!(scene.busy(), "still inside the command");

        let ok = in_forward(&mut scene, plugin, token, write_frame(11));
        assert!(ok.get("error").is_none(), "{ok}");
        let again = in_forward(
            &mut scene,
            plugin,
            token,
            json!({"jsonrpc":"2.0","id":12,"method":"hew.event.subscribe","params":{"events":["selection_changed"]}}),
        );
        assert_eq!(again["result"]["denied"], json!([]), "{again}");
        assert!(
            scene.api_connections[&plugin].wants("document_changed"),
            "a subscription the grant still receives stays"
        );

        let ended: Value = serde_json::from_str(&scene.compound_end(kt).unwrap()).unwrap();
        assert_eq!(ended["committed"], true);
        assert_eq!(scene.doc.undo_depth(), before + 1, "one entry");
        let done = scene
            .api_complete_forward(caller, token, r#"{"ok":{}}"#)
            .unwrap();
        assert!(!done.contains("\"error\""), "{done}");
    }

    /// Only a plugin's own connection takes a grant, only for that plugin
    /// and document, and only one `plugin_grant_json` would build.
    #[test]
    fn set_grant_refuses_other_connections_plugins_documents_and_shapes() {
        let mut scene = Scene::new();
        let read =
            plugin_grant_json("com.example.web", "doc_1", &names(&["model.read"]), false).unwrap();
        let wide = plugin_grant_json(
            "com.example.web",
            "doc_1",
            &names(&["model.read", "model.write"]),
            false,
        )
        .unwrap();
        let plugin = scene.api_plugin_connection_open(&read).unwrap();
        let first_party = scene.api_connection_open();
        let app = scene
            .api_plugin_connection_open(
                &json!({"ceiling":"core","permissions":["model.read"],"plugin":null,"app":"pair_1","document":null}).to_string(),
            )
            .unwrap();
        let other_plugin = plugin_grant_json(
            "com.example.other",
            "doc_1",
            &names(&["model.write"]),
            false,
        )
        .unwrap();
        let other_doc =
            plugin_grant_json("com.example.web", "doc_2", &names(&["model.write"]), false).unwrap();
        let mut forged: Value = serde_json::from_str(&wide).unwrap();
        forged["ceiling"] = json!("app");
        let mut all: Value = serde_json::from_str(&wide).unwrap();
        all["permissions"] = json!(["model.read", "all"]);
        let first_party_grant =
            json!({"ceiling":"app","permissions":["all"],"plugin":null,"app":null,"document":null});
        for (conn, grant) in [
            (first_party, wide.clone()),
            (app, wide.clone()),
            (999, wide.clone()),
            (plugin, other_plugin),
            (plugin, other_doc),
            (plugin, forged.to_string()),
            (plugin, all.to_string()),
            (plugin, first_party_grant.to_string()),
            (plugin, "{".to_string()),
        ] {
            let e = scene.api_connection_set_grant(conn, &grant).unwrap_err();
            assert_eq!(code(e), "GRANT", "{conn} {grant}");
        }
        assert_eq!(
            serde_json::to_value(scene.api_connections[&plugin].grant()).unwrap(),
            serde_json::from_str::<Value>(&read).unwrap(),
            "unchanged"
        );
        assert!(scene.api_connections[&first_party].grant() == &api::Grant::app());
        scene.api_connection_set_grant(plugin, &wide).unwrap();
        assert_eq!(
            serde_json::to_value(scene.api_connections[&plugin].grant()).unwrap(),
            serde_json::from_str::<Value>(&wide).unwrap()
        );
    }

    /// The web sheet's lines: one per permission a change adds, with the
    /// warnings of the grant that results; nothing to show for a change
    /// that only takes away; a name the manifest does not declare where it
    /// is given is refused.
    #[test]
    fn grant_lines_name_what_a_change_adds() {
        let manifest = MANIFEST.replace(
            r#""permissions":["model.read","network:api.example.com"]"#,
            r#""permissions":["model.read"],"optionalPermissions":["view","network:api.example.com"]"#,
        );
        let installed = json!({
            "schema": 1, "id": "com.example.web", "version": "1.2.0",
            "source": { "kind": "file", "name": "web.hewplugin" }, "installed_at_ms": 1,
            "grant": ["model.read"], "optional_granted": ["view"], "enabled": true, "data_version": 1
        })
        .to_string();
        let lines = |grant: &[&str], optional: &[&str]| -> Result<Value, String> {
            plugin_grant_lines(&manifest, &installed, &names(grant), &names(optional))
                .map(|t| serde_json::from_str(&t).unwrap())
                .map_err(code)
        };
        let v = lines(&["model.read"], &["view", "network:api.example.com"]).unwrap();
        assert_eq!(v["added"].as_array().unwrap().len(), 1);
        assert_eq!(v["added"][0]["name"], "network:api.example.com");
        assert_eq!(
            v["added"][0]["text"],
            plugin_host::permission_line(
                &plugin_manifest::PermissionName::parse("network:api.example.com").unwrap()
            )
            .text
        );
        assert_eq!(v["warnings"], json!([]));
        // Taking one back adds nothing.
        let v = lines(&["model.read"], &[]).unwrap();
        assert_eq!(v["added"], json!([]));
        // Undeclared where given: refused by name.
        assert_eq!(
            lines(&["model.read", "view"], &[]).unwrap_err(),
            "MANIFEST_UNKNOWN_PERMISSION"
        );
        assert_eq!(
            lines(&["model.read"], &["files"]).unwrap_err(),
            "MANIFEST_UNKNOWN_PERMISSION"
        );
        assert_eq!(
            plugin_grant_lines(&manifest, &installed, "{}", "[]")
                .map_err(code)
                .unwrap_err(),
            "PLUGIN_BAD_INPUT"
        );
    }

    fn reply(scene: &mut Scene, conn: u32, frame: Value) -> Value {
        let text = scene.api_dispatch_reply(conn, &frame.to_string()).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    /// The `plugin_state` frames each connection was sent by one drain.
    fn plugin_states(scene: &mut Scene) -> Vec<(u32, Value)> {
        let out: Value = serde_json::from_str(&scene.drain_events()).unwrap();
        let mut got = Vec::new();
        for batch in out.as_array().unwrap() {
            let Some(conn) = batch["conn"].as_u64() else {
                continue;
            };
            for frame in batch["frames"].as_array().unwrap() {
                let frame: Value = serde_json::from_str(frame.as_str().unwrap()).unwrap();
                if frame["method"] == "hew.event.plugin_state" {
                    got.push((conn as u32, frame["params"].clone()));
                }
            }
        }
        got
    }

    #[test]
    fn a_plugin_state_reaches_every_subscriber_once() {
        let mut scene = Scene::new();
        let first = scene.api_connection_open();
        let grant = plugin_grant_json("com.example.other", "doc_1", "[]", false).unwrap();
        let plugin = scene.api_plugin_connection_open(&grant).unwrap();
        let quiet = scene.api_connection_open();
        for conn in [first, plugin] {
            let r = reply(
                &mut scene,
                conn,
                json!({"jsonrpc":"2.0","id":1,"method":"hew.meta.hello","params":{"protocol":1}}),
            );
            assert!(r.get("result").is_some(), "{r}");
            let r = reply(
                &mut scene,
                conn,
                json!({"jsonrpc":"2.0","id":2,"method":"hew.event.subscribe","params":{"events":["plugin_state"]}}),
            );
            assert_eq!(r["result"]["subscribed"], json!(["plugin_state"]), "{r}");
        }
        scene.drain_events();

        scene
            .note_plugin_state("com.example.web", "crashed", Some("boom".into()))
            .unwrap();
        let got = plugin_states(&mut scene);
        let expected = json!({ "plugin": "com.example.web", "state": "crashed", "detail": "boom" });
        assert_eq!(got, vec![(first, expected.clone()), (plugin, expected)]);
        assert!(got.iter().all(|(c, _)| *c != quiet));
        assert!(plugin_states(&mut scene).is_empty(), "sent once");

        // No detail, or one that cleans to nothing, is left out.
        scene
            .note_plugin_state("com.example.web", "loaded", None)
            .unwrap();
        scene
            .note_plugin_state(
                "com.example.web",
                "unloaded",
                Some("\u{202e}\u{200b}".into()),
            )
            .unwrap();
        let got = plugin_states(&mut scene);
        assert_eq!(got.len(), 4);
        assert_eq!(
            got[0].1,
            json!({ "plugin": "com.example.web", "state": "loaded" })
        );
        // Each connection's frames in the order they were noted.
        assert_eq!(
            got[1].1,
            json!({ "plugin": "com.example.web", "state": "unloaded" })
        );
        assert_eq!(got[2].1, got[0].1);

        // A plugin's message is cleaned and cut.
        let hostile = format!("\u{202e}evil\n{}", "x".repeat(10_000));
        scene
            .note_plugin_state("com.example.web", "grant_changed", Some(hostile))
            .unwrap();
        let got = plugin_states(&mut scene);
        let detail = got[0].1["detail"].as_str().unwrap();
        assert!(detail.starts_with("evil"), "{detail:?}");
        assert!(!detail.contains('\u{202e}'));
        assert!(detail.chars().count() <= MAX_STATE_DETAIL_CHARS);
        assert!(detail.ends_with('…'));
    }

    #[test]
    fn a_plugin_state_refuses_a_bad_id_or_state_and_queues_nothing() {
        let mut scene = Scene::new();
        let conn = scene.api_connection_open();
        reply(
            &mut scene,
            conn,
            json!({"jsonrpc":"2.0","id":1,"method":"hew.meta.hello","params":{"protocol":1}}),
        );
        reply(
            &mut scene,
            conn,
            json!({"jsonrpc":"2.0","id":2,"method":"hew.event.subscribe","params":{"events":["plugin_state"]}}),
        );
        scene.drain_events();
        for (id, state, expected) in [
            ("../x", "loaded", "MANIFEST_INVALID_PLUGIN_ID"),
            ("hew.x", "loaded", "MANIFEST_RESERVED_PLUGIN_ID"),
            ("com.example.web", "", "PLUGIN_BAD_INPUT"),
            ("com.example.web", "Loaded", "PLUGIN_BAD_INPUT"),
            ("com.example.web", "deleted_everything", "PLUGIN_BAD_INPUT"),
        ] {
            let e = scene.note_plugin_state(id, state, None).unwrap_err();
            assert_eq!(code(e), expected, "{id} {state}");
        }
        assert!(plugin_states(&mut scene).is_empty());
        for state in PLUGIN_STATES {
            scene
                .note_plugin_state("com.example.web", state, None)
                .unwrap();
        }
        assert_eq!(plugin_states(&mut scene).len(), PLUGIN_STATES.len());
    }

    /// `(conn, method, params)` for every window event one drain sent, the
    /// broadcast batch included (as connection 0).
    fn window_events(scene: &mut Scene) -> Vec<(u64, String, Value)> {
        let out: Value = serde_json::from_str(&scene.drain_events()).unwrap();
        let mut got = Vec::new();
        for batch in out.as_array().unwrap() {
            for frame in batch["frames"].as_array().unwrap() {
                let frame: Value = serde_json::from_str(frame.as_str().unwrap()).unwrap();
                let method = frame["method"].as_str().unwrap().to_string();
                if method.ends_with("_closed") && !method.contains("document") {
                    got.push((
                        batch["conn"].as_u64().unwrap_or(0),
                        method,
                        frame["params"].clone(),
                    ));
                }
            }
        }
        got
    }

    fn subscribe_window_events(scene: &mut Scene, conn: u32) {
        hello_attach(scene, conn);
        let r = reply(
            scene,
            conn,
            json!({"jsonrpc":"2.0","id":3,"method":"hew.event.subscribe",
                   "params":{"events":["window_closed","surface_closed"]}}),
        );
        assert_eq!(
            r["result"]["subscribed"],
            json!(["surface_closed", "window_closed"]),
            "{r}"
        );
    }

    /// A window's events reach the plugin that owns it and first-party
    /// connections, never another plugin or a connected app, though every
    /// grant may subscribe to the names.
    #[test]
    fn a_window_event_reaches_only_its_owner_and_first_party() {
        let mut scene = Scene::new();
        let first = scene.api_connection_open();
        let open = |scene: &mut Scene, id: &str| {
            let grant = plugin_grant_json(id, "doc_1", "[]", false).unwrap();
            scene.api_plugin_connection_open(&grant).unwrap()
        };
        let owner = open(&mut scene, "com.example.web");
        let other = open(&mut scene, "com.example.other");
        let app_grant = serde_json::to_string(&api::Grant::connected_app(
            "pair-1",
            std::collections::BTreeSet::from([api::Permission::ModelRead]),
        ))
        .unwrap();
        let app = scene.api_plugin_connection_open(&app_grant).unwrap();
        for conn in [first, owner, other, app] {
            subscribe_window_events(&mut scene, conn);
        }
        scene.drain_events();

        scene
            .note_ui_event("com.example.web", "surface_closed", "main", None)
            .unwrap();
        scene
            .note_ui_event(
                "com.example.web",
                "window_closed",
                "main",
                Some("host".into()),
            )
            .unwrap();
        let surface = (
            "hew.event.surface_closed".to_string(),
            json!({ "window": "main" }),
        );
        let window = (
            "hew.event.window_closed".to_string(),
            json!({ "window": "main", "reason": "host" }),
        );
        let expected: Vec<(u64, String, Value)> = [first, owner]
            .into_iter()
            .flat_map(|conn| {
                [surface.clone(), window.clone()]
                    .map(|(method, params)| (u64::from(conn), method, params))
            })
            .collect();
        assert_eq!(window_events(&mut scene), expected);
        assert!(window_events(&mut scene).is_empty(), "sent once");

        // The other plugin's own window reaches it and not the first owner.
        scene
            .note_ui_event(
                "com.example.other",
                "window_closed",
                "w",
                Some("user".into()),
            )
            .unwrap();
        let reached: Vec<u64> = window_events(&mut scene).iter().map(|e| e.0).collect();
        assert_eq!(reached, vec![u64::from(first), u64::from(other)]);

        // With no connection of the owner's, no plugin hears of it.
        scene.api_connection_close(owner);
        scene
            .note_ui_event(
                "com.example.web",
                "window_closed",
                "main",
                Some("plugin".into()),
            )
            .unwrap();
        let reached: Vec<u64> = window_events(&mut scene).iter().map(|e| e.0).collect();
        assert_eq!(reached, vec![u64::from(first)]);
    }

    #[test]
    fn a_window_event_refuses_bad_input_and_queues_nothing() {
        let mut scene = Scene::new();
        let conn = scene.api_connection_open();
        subscribe_window_events(&mut scene, conn);
        scene.drain_events();
        for (id, event, window, reason, expected) in [
            (
                "../x",
                "surface_closed",
                "main",
                None,
                "MANIFEST_INVALID_PLUGIN_ID",
            ),
            (
                "com.example.web",
                "ui_cancel",
                "main",
                None,
                "PLUGIN_BAD_INPUT",
            ),
            (
                "com.example.web",
                "plugin_state",
                "main",
                None,
                "PLUGIN_BAD_INPUT",
            ),
            (
                "com.example.web",
                "window_closed",
                "main",
                None,
                "PLUGIN_BAD_INPUT",
            ),
            (
                "com.example.web",
                "window_closed",
                "main",
                Some("crash"),
                "PLUGIN_BAD_INPUT",
            ),
            (
                "com.example.web",
                "surface_closed",
                "main",
                Some("host"),
                "PLUGIN_BAD_INPUT",
            ),
            (
                "com.example.web",
                "surface_closed",
                "",
                None,
                "PLUGIN_BAD_INPUT",
            ),
            (
                "com.example.web",
                "surface_closed",
                "Main",
                None,
                "PLUGIN_BAD_INPUT",
            ),
        ] {
            let e = scene
                .note_ui_event(id, event, window, reason.map(str::to_string))
                .unwrap_err();
            assert_eq!(code(e), expected, "{id} {event} {window} {reason:?}");
        }
        assert!(window_events(&mut scene).is_empty());
    }
}
