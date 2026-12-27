//! `--live` handling for `hew.library.*` (docs/agents/HEW_API.md §12, §13;
//! docs/design/v1.1-cycle.md's Lane B).
//!
//! `crates/wasm-api`'s `LiveHost` (the desktop app's in-process host when
//! it serves a `--live` connection) has no filesystem — the library folder
//! lives on whichever machine `hew-cli` itself runs on, which is where the
//! `HEW_LIBRARY_DIR`/`library.json` resolution actually happens. So every
//! `hew.library.*` envelope is pre-resolved HERE, on the client side that
//! does have a filesystem, before anything reaches the remote app:
//!
//! - `list`/`describe`/`remove`/`update_meta` never touch the live
//!   document at all — [`dispatch_local`] answers them ENTIRELY on this
//!   side, through the exact handlers headless dispatch uses, resolved the
//!   way it resolves them (`api::commands::resolve`; same code, same
//!   [`CliHost`]), never touching the socket.
//! - `insert {item}` DOES need the remote (only it can mutate the live
//!   document) — [`resolve_insert_item`] rewrites `item` to
//!   `bytes_base64`/`content_hash` first, so the remote's `insert` command
//!   never has to ask ITS host (which has none) to read anything.
//! - `save` also needs the remote (only it can `extract_item` from the
//!   live document) — [`force_return_bytes`] forces `return_bytes: true`
//!   on the way out; [`finish_save`] takes the returned bytes, writes them
//!   to THIS side's library folder, and rewrites the result to carry the
//!   real local `path`.
//! - `save {replace}` also needs the old item: [`with_replace_entries`]
//!   sends it as `hew.library.describe` lists it, and [`finish_save`]
//!   writes over its file.
//! - `status`/`update` need the document and the items both:
//!   [`with_items`] sends the items the document's definitions name.
//!
//! Every entry point here handles both the bare command shape and the
//! one-command `hew.doc.transact` wrapping it (§6.4's canonical MCP
//! invocation for anything that is not read-only) — mirrors
//! `crate::run::take_client_write_path`'s same two-shape handling for
//! `hew.doc.save`/`export`, for the identical reason: an MCP client has no
//! other shape to send a mutating command in.

use crate::host::CliHost;
use api::commands::{self, CmdError, Ctx, FaceTokens};
use api::envelope::codes;
use api::{Host, Refusal, RequestId, Response};
use serde_json::Value;

/// `hew.library.*` commands answered ENTIRELY on this side in `--live`
/// mode — they never touch the document, so there is nothing the remote
/// app could add.
const LOCAL_ONLY: &[&str] = &[
    "hew.library.list",
    "hew.library.describe",
    "hew.library.remove",
    "hew.library.update_meta",
];

/// The bare method name, or — for a one-command `hew.doc.transact`
/// envelope — the single command's method: the same "is this envelope
/// actually just X" test `take_client_write_path` uses.
pub(crate) fn single_command_method(method: &str, params: &Value) -> Option<String> {
    if method != "hew.doc.transact" {
        return Some(method.to_string());
    }
    let commands = params.get("commands")?.as_array()?;
    let [only] = commands.as_slice() else {
        return None;
    };
    only.get("method")?.as_str().map(str::to_string)
}

/// Whichever `hew.library.*` method `method`/`params` names, bare or
/// transact-wrapped — `None` for anything else.
pub(crate) fn library_method(method: &str, params: &Value) -> Option<String> {
    single_command_method(method, params).filter(|m| m.starts_with("hew.library."))
}

/// Every command in `method`/`params` naming `wanted`, as its index and
/// params: the bare command (index 0), or each such command of a
/// `hew.doc.transact` envelope, however many it holds.
fn commands_named<'a>(
    method: &str,
    params: &'a Value,
    wanted: &str,
) -> Vec<(usize, Option<&'a Value>)> {
    if method == wanted {
        return vec![(0, Some(params))];
    }
    if method != "hew.doc.transact" {
        return Vec::new();
    }
    params
        .get("commands")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .filter(|(_, c)| c.get("method").and_then(Value::as_str) == Some(wanted))
        .map(|(i, c)| (i, c.get("params")))
        .collect()
}

/// Runs a params transform over every command [`commands_named`] finds.
fn map_commands_named(
    method: &str,
    mut params: Value,
    wanted: &str,
    mut f: impl FnMut(usize, Value) -> Result<Value, Box<Response>>,
) -> Result<Value, Box<Response>> {
    if method == wanted {
        return f(0, params);
    }
    if method != "hew.doc.transact" {
        return Ok(params);
    }
    let commands = params.get_mut("commands").and_then(Value::as_array_mut);
    for (i, command) in commands.into_iter().flatten().enumerate() {
        if command.get("method").and_then(Value::as_str) == Some(wanted)
            && let Some(inner) = command.get_mut("params")
        {
            *inner = f(i, inner.take())?;
        }
    }
    Ok(params)
}

/// True for a method/envelope this module answers entirely on this side
/// (never touching the remote).
pub(crate) fn is_local_only(method: &str, params: &Value) -> bool {
    library_method(method, params).is_some_and(|m| LOCAL_ONLY.contains(&m.as_str()))
}

/// Runs a local-only `hew.library.*` command (bare OR transact-wrapped —
/// see [`is_local_only`]) through the exact handler headless dispatch
/// uses, and shapes the result exactly as the embedded dispatcher would:
/// a bare command's own result, or a one-command transact's
/// `{results: [...], label}` wrapper.
pub(crate) fn dispatch_local(method: &str, params: &Value) -> Response {
    let inner_method =
        library_method(method, params).expect("caller already checked is_local_only");
    if method == "hew.doc.transact"
        && params
            .get("dry_run")
            .is_some_and(|d| d != &Value::Bool(false))
    {
        return rehearse_local(params);
    }
    let inner_params = if method == "hew.doc.transact" {
        params
            .pointer("/commands/0/params")
            .cloned()
            .unwrap_or_else(|| Value::Object(Default::default()))
    } else {
        params.clone()
    };
    let id = Some(RequestId::Text("live-library".to_string()));
    // The dispatcher's own choke point (the Preview wall included), not a
    // handler looked up around it.
    let handler = match commands::resolve(&inner_method, &inner_params) {
        Ok(handler) => handler,
        Err(refusal) => {
            return Response::err_with(
                id,
                codes::REFUSED,
                "refused",
                refusal.into_data(0, &inner_method),
            );
        }
    };
    let mut doc = kernel::Document::new();
    let mut host = CliHost::new();
    let mut face_tokens = FaceTokens::new();
    // hew-cli is a first-party client: the embedded dispatcher's grant.
    let grant = api::Grant::core();
    let mut imported_bytes = 0;
    let mut ctx = Ctx {
        doc: &mut doc,
        host: &mut host,
        face_tokens: &mut face_tokens,
        current_label: None,
        grant: &grant,
        imported_bytes: &mut imported_bytes,
    };
    match handler(&mut ctx, &inner_params) {
        Ok(result) => {
            let result = if method == "hew.doc.transact" {
                serde_json::json!({ "results": [result], "label": inner_method })
            } else {
                result
            };
            Response::ok(id, result)
        }
        Err(CmdError::Params(msg)) => Response::err(id, codes::INVALID_PARAMS, &msg),
        Err(CmdError::Refusal(refusal)) => Response::err_with(
            id,
            codes::REFUSED,
            "refused",
            refusal.with_document(ctx.doc).into_data(0, &inner_method),
        ),
        Err(CmdError::Internal(msg)) => Response::err(id, codes::INTERNAL_FAULT, &msg),
    }
}

/// A local-only envelope that carries `dry_run`: answered by the embedded
/// dispatcher itself, so it says what headless says and changes nothing.
/// `expect_generation` names the app's document, which this side does not
/// hold, so it is not checked against the empty one here.
fn rehearse_local(params: &Value) -> Response {
    let mut params = params.clone();
    if let Some(envelope) = params.as_object_mut() {
        envelope.remove("expect_generation");
    }
    let registry = api::Registry::protocol_1();
    let mut conn = api::Connection::new(api::Grant::core(), "hew-cli:live-library");
    let mut doc = kernel::Document::new();
    let mut host = CliHost::new();
    let mut run = |method: &str, params: Value| {
        let request = api::Request {
            jsonrpc: "2.0".to_string(),
            id: Some(RequestId::Text("live-library".to_string())),
            method: method.to_string(),
            params: Some(params),
            document: None,
        };
        conn.dispatch(&registry, &mut doc, &mut host, request)
    };
    run("hew.meta.hello", serde_json::json!({ "protocol": 1 }));
    run("hew.doc.new", serde_json::json!({}));
    match run("hew.doc.transact", params) {
        api::DispatchOutcome::Reply(r) | api::DispatchOutcome::DryRun(r) => r,
        api::DispatchOutcome::Dropped | api::DispatchOutcome::Forward(_) => Response::err(
            Some(RequestId::Text("live-library".to_string())),
            codes::INTERNAL_FAULT,
            "the dry run was not answered",
        ),
    }
}

fn refusal_response(refusal: Refusal, index: usize, method: &str) -> Response {
    Response::err_with(
        Some(RequestId::Text("live-library".to_string())),
        codes::REFUSED,
        "refused",
        refusal.into_data(index, method),
    )
}

fn unknown_item_response(item: &str, index: usize, method: &str) -> Response {
    refusal_response(
        Refusal::api(
            "unknown_library_item",
            &format!("'{item}' does not name an item in the library (by id or path)."),
        )
        .with_detail(serde_json::json!({ "item": item })),
        index,
        method,
    )
}

/// Pre-resolves `hew.library.insert`'s `item` into `bytes_base64` +
/// `content_hash` (bare, or every such command of a transaction),
/// so the remote never has to read anything through its own
/// (filesystem-less) host. Params that already carry `bytes_base64`, or a
/// method that isn't `hew.library.insert`, pass through unchanged.
pub(crate) fn resolve_insert_item(method: &str, params: Value) -> Result<Value, Box<Response>> {
    map_commands_named(method, params, "hew.library.insert", |index, inner| {
        let Some(obj) = inner.as_object() else {
            return Ok(inner);
        };
        if obj.contains_key("bytes_base64") {
            return Ok(inner);
        }
        let Some(item) = obj.get("item").and_then(|v| v.as_str()).map(str::to_string) else {
            // Neither item nor bytes_base64: let the remote answer the
            // "exactly one of" params refusal — no local work to do.
            return Ok(inner);
        };
        let host = CliHost::new();
        let listing = host
            .library_list()
            .map_err(|r| Box::new(refusal_response(r, index, "hew.library.insert")))?;
        let Some(entry) = listing
            .items
            .iter()
            .find(|e| e.path == item || e.id.as_deref() == Some(item.as_str()))
        else {
            return Err(Box::new(unknown_item_response(
                &item,
                index,
                "hew.library.insert",
            )));
        };
        let read = host
            .library_read(&entry.path)
            .map_err(|r| Box::new(refusal_response(r, index, "hew.library.insert")))?;
        let mut inner = inner;
        let obj = inner.as_object_mut().expect("checked above");
        obj.remove("item");
        obj.insert(
            "bytes_base64".to_string(),
            Value::String(encode_base64(&read.bytes)),
        );
        obj.insert("content_hash".to_string(), Value::String(read.content_hash));
        Ok(inner)
    })
}

/// `hew.library.describe` of `item`, answered on this side.
fn describe(item: &str) -> Response {
    dispatch_local("hew.library.describe", &serde_json::json!({ "item": item }))
}

/// Adds `replace_entry` to every `hew.library.save` with `replace`: the item
/// as the Library on this side lists it. An item it does not hold is refused
/// here, as headless refuses it. An entry the caller gave is dropped: only
/// this Library's listing says what is written over.
pub(crate) fn with_replace_entries(method: &str, params: Value) -> Result<Value, Box<Response>> {
    map_commands_named(method, params, "hew.library.save", |index, mut inner| {
        if let Some(object) = inner.as_object_mut() {
            object.remove("replace_entry");
        }
        let Some(item) = inner.get("replace").and_then(Value::as_str) else {
            return Ok(inner);
        };
        let mut response = describe(item);
        if let Some(error) = &mut response.error {
            if let Some(data) = error.data.as_mut().and_then(Value::as_object_mut) {
                data.insert("failed_index".to_string(), index.into());
                data.insert("failed_method".to_string(), "hew.library.save".into());
            }
            return Err(Box::new(response));
        }
        let row = response.result.unwrap_or(Value::Null);
        let entry: serde_json::Map<String, Value> =
            ["path", "category", "id", "keywords", "collection", "remote"]
                .iter()
                .filter_map(|&k| Some((k.to_string(), row.get(k)?.clone())))
                .collect();
        inner["replace_entry"] = Value::Object(entry);
        Ok(inner)
    })
}

const READS_ITEMS: [&str; 2] = ["hew.library.status", "hew.library.update"];

/// Whether `method`/`params` holds a `status` or `update` that has not been
/// given its items.
pub(crate) fn wants_items(method: &str, params: &Value) -> bool {
    READS_ITEMS.iter().any(|wanted| {
        commands_named(method, params, wanted)
            .iter()
            .any(|(_, p)| p.is_none_or(|p| p.get("items").is_none()))
    })
}

/// Gives every `status`/`update` of the envelope the Library items the
/// document's definitions name (`links`, a `hew.library.status` result),
/// and those the envelope itself inserts.
pub(crate) fn with_items(
    method: &str,
    mut params: Value,
    links: &Value,
) -> Result<Value, Box<Response>> {
    let mut wanted: Vec<String> = links
        .get("links")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| row.get("item")?.as_str().map(str::to_string))
        .collect();
    for (_, p) in commands_named(method, &params, "hew.library.insert") {
        let inserted = p
            .and_then(|p| p.get("bytes_base64")?.as_str())
            .and_then(crate::run::decode_base64)
            .and_then(|bytes| kernel::read_item_summary(&bytes).ok())
            .and_then(|summary| {
                library::parse_item_meta(
                    summary.doc_attrs.get("hew.library").unwrap_or(&Value::Null),
                )
                .id
            });
        wanted.extend(inserted);
    }
    wanted.sort();
    wanted.dedup();
    let items =
        read_items(&wanted).map_err(|r| Box::new(refusal_response(r, 0, "hew.library.status")))?;

    let give = |method: &str, inner: &mut Value| {
        if READS_ITEMS.contains(&method) {
            if inner.is_null() {
                *inner = Value::Object(Default::default());
            }
            if let Some(object) = inner.as_object_mut() {
                object
                    .entry("items")
                    .or_insert_with(|| Value::Array(items.clone()));
            }
        }
    };
    if method != "hew.doc.transact" {
        give(method, &mut params);
        return Ok(params);
    }
    let commands = params.get_mut("commands").and_then(Value::as_array_mut);
    for command in commands.into_iter().flatten() {
        let Some(name) = command.get("method").and_then(Value::as_str) else {
            continue;
        };
        let name = name.to_string();
        if READS_ITEMS.contains(&name.as_str())
            && let Some(object) = command.as_object_mut()
        {
            give(&name, object.entry("params").or_insert(Value::Null));
        }
    }
    Ok(params)
}

/// The items among `ids` that the Library on this side holds and can read,
/// as `status`/`update` take them. Of two files holding one id, the one
/// named as a save would name it, else the first by path, as headless picks.
fn read_items(ids: &[String]) -> Result<Vec<Value>, Refusal> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let host = CliHost::new();
    let listing = host.library_list()?;
    let mut items = Vec::new();
    for id in ids {
        let chosen = listing
            .items
            .iter()
            .filter(|e| e.id.as_deref() == Some(id.as_str()))
            .min_by_key(|e| {
                let own = host.library_file_name(&e.category, &e.name, id);
                (own.as_deref() != Some(e.path.as_str()), e.path.as_str())
            });
        let Some(Ok(read)) = chosen.map(|e| host.library_read(&e.path)) else {
            continue;
        };
        items.push(serde_json::json!({
            "id": id,
            "bytes_base64": encode_base64(&read.bytes),
            "content_hash": read.content_hash,
        }));
    }
    Ok(items)
}

/// Forces `return_bytes: true` on every `hew.library.save` of an envelope
/// (bare or transact-wrapped): the remote's `hew.library.save` handler already
/// hands bytes back on request (`crates/api/src/commands/library.rs`),
/// which is exactly the shape [`finish_save`] needs — no NEW behavior on
/// the remote, just always asking for what it already offers. A method
/// that isn't `hew.library.save` passes through unchanged.
pub(crate) fn force_return_bytes(method: &str, params: Value) -> Value {
    map_commands_named(method, params, "hew.library.save", |_, inner| {
        let mut inner = inner;
        if let Some(obj) = inner.as_object_mut() {
            obj.insert("return_bytes".to_string(), Value::Bool(true));
        }
        Ok(inner)
    })
    .unwrap_or_else(|_| unreachable!("force_return_bytes's closure never errors"))
}

/// Whether `method`/`params` holds a `hew.library.save` that names no
/// `source_doc` — the one case where a live client can fill in what the
/// remote host cannot know (the file the attached document came from).
pub(crate) fn lacks_source_doc(method: &str, params: &Value) -> bool {
    commands_named(method, params, "hew.library.save")
        .iter()
        .any(|(_, p)| p.is_none_or(|p| p.get("source_doc").is_none()))
}

/// Sets `source_doc` on every `hew.library.save` (bare or in a
/// transaction) that names none, leaving everything else untouched.
pub(crate) fn with_source_doc(method: &str, params: Value, source_doc: &str) -> Value {
    map_commands_named(method, params, "hew.library.save", |_, mut inner| {
        if let Some(obj) = inner.as_object_mut() {
            obj.entry("source_doc")
                .or_insert_with(|| Value::String(source_doc.to_string()));
        }
        Ok(inner)
    })
    .unwrap_or_else(|_| unreachable!("with_source_doc's closure never errors"))
}

/// After a successful remote reply to an envelope holding `hew.library.save`
/// (bytes forced via [`force_return_bytes`]), writes each item to THIS
/// side's library folder and returns the rewritten result — the user's
/// library lives wherever `hew-cli` itself resolves it, not necessarily the
/// same machine/profile the remote app's own (irrelevant, since it has no
/// filesystem) library folder would have named. A lone save (bare or
/// one-command) answers `{path, id}`; a longer transaction, or a dry run,
/// keeps the whole result with each save's entry rewritten. A dry run
/// writes nothing. `bytes_base64` is kept only when the caller asked for
/// it. `response` is the WHOLE JSON-RPC response value; `None` (no `save`,
/// or an error reply) means "nothing to do here, forward as-is".
pub(crate) fn finish_save(
    method: &str,
    original_params: &Value,
    response: &Value,
) -> Option<Result<Value, String>> {
    let saves = commands_named(method, original_params, "hew.library.save");
    if saves.is_empty() || response.get("error").is_some() {
        return None;
    }
    let dry_run =
        method == "hew.doc.transact" && original_params.get("dry_run") == Some(&Value::Bool(true));
    let lone = single_command_method(method, original_params).is_some() && !dry_run;
    let mut whole = response.get("result").cloned().unwrap_or(Value::Null);
    // Every reply is checked for its bytes before anything is written.
    let mut items = Vec::new();
    for (index, params) in saves {
        let keep_bytes = params
            .and_then(|p| p.get("return_bytes"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let at = if method == "hew.doc.transact" {
            format!("/results/{index}")
        } else {
            String::new()
        };
        let Some(b64) = whole
            .pointer(&at)
            .and_then(|e| e.get("bytes_base64")?.as_str())
        else {
            return Some(Err("the remote returned no item bytes to write".to_string()));
        };
        // A replace writes over the file of the item it replaces.
        let over = params
            .and_then(|p| p.get("replace")?.as_str())
            .and_then(|item| {
                describe(item)
                    .result?
                    .get("path")?
                    .as_str()
                    .map(str::to_string)
            });
        items.push((at, keep_bytes, b64.to_string(), over));
    }
    let mut written: Vec<String> = Vec::new();
    for (at, keep_bytes, b64, over) in items {
        let (path, id) = match write_saved_item(&b64, !dry_run, over) {
            Ok(saved) => saved,
            Err(e) if written.is_empty() => return Some(Err(e)),
            Err(e) => {
                return Some(Err(format!(
                    "{e} (already written: {})",
                    written.join(", ")
                )));
            }
        };
        if !dry_run {
            written.push(path.clone());
        }
        if lone {
            let mut result = serde_json::json!({ "path": path, "id": id });
            if keep_bytes {
                result["bytes_base64"] = Value::String(b64);
            }
            return Some(Ok(result));
        }
        if let Some(obj) = whole.pointer_mut(&at).and_then(Value::as_object_mut) {
            obj.insert("path".to_string(), Value::String(path));
            obj.insert("id".to_string(), Value::String(id));
            if !keep_bytes {
                obj.remove("bytes_base64");
            }
        }
    }
    Some(Ok(whole))
}

/// Writes one returned item (unless `write` is false), over the file `over`
/// when it replaces one, and answers the library path and id it has. A file
/// replaced that this build cannot read is kept beside the item first.
fn write_saved_item(
    b64: &str,
    write: bool,
    over: Option<String>,
) -> Result<(String, String), String> {
    let bytes = crate::run::decode_base64(b64)
        .ok_or_else(|| "the saved item's bytes were malformed".to_string())?;
    let summary = kernel::read_item_summary(&bytes).map_err(|e| format!("{e:?}"))?;
    let raw_meta = summary
        .doc_attrs
        .get("hew.library")
        .cloned()
        .unwrap_or(Value::Null);
    let meta = library::parse_item_meta(&raw_meta);
    let category = meta.category.unwrap_or(library::Category::Model);
    let name = meta.name.unwrap_or_else(|| "item".to_string());
    let id = meta
        .id
        .ok_or_else(|| "the saved item carries no hew.library id".to_string())?;
    let replaces = over.is_some();
    let path = over.unwrap_or_else(|| library::item_file_name(&name, &id, category));
    if write {
        let dir = library::LibraryDir::resolve(None);
        if replaces
            && !library::read(&dir, &path).is_ok_and(|old| kernel::Document::load(&old).is_ok())
        {
            library::back_up(&dir, &path).map_err(|e| format!("{path}: {e}"))?;
        }
        library::write(&dir, &path, &bytes).map_err(|e| format!("{path}: {e}"))?;
    }
    Ok((path, id))
}

/// RFC 4648 §4 standard-alphabet base64, WITH padding — the encoder half
/// of `crate::run::decode_base64`; both are small hand-rolled copies of
/// what `crates/api/src/commands/doc.rs` already carries (that copy is
/// `pub(super)`, private to `crates/api`), matching this crate's existing
/// no-new-dependency posture for base64.
fn encode_base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied();
        let b2 = chunk.get(2).copied();
        let n =
            (u32::from(b0) << 16) | (u32::from(b1.unwrap_or(0)) << 8) | u32::from(b2.unwrap_or(0));
        out.push(ALPHABET[((n >> 18) & 0x3F) as usize] as char);
        out.push(ALPHABET[((n >> 12) & 0x3F) as usize] as char);
        out.push(if b1.is_some() {
            ALPHABET[((n >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if b2.is_some() {
            ALPHABET[(n & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn library_method_recognizes_bare_and_transact_wrapped_forms() {
        assert_eq!(
            library_method("hew.library.list", &json!({})).as_deref(),
            Some("hew.library.list")
        );
        assert_eq!(
            library_method(
                "hew.doc.transact",
                &json!({"commands":[{"method":"hew.library.save","params":{}}]})
            )
            .as_deref(),
            Some("hew.library.save")
        );
        assert_eq!(library_method("hew.solid.extrude", &json!({})), None);
        assert_eq!(
            library_method(
                "hew.doc.transact",
                &json!({"commands":[{"method":"hew.solid.extrude","params":{}}]})
            ),
            None
        );
        // Multi-command transactions are never treated as a single
        // library command, bare-name matching or not.
        assert_eq!(
            library_method(
                "hew.doc.transact",
                &json!({"commands":[
                    {"method":"hew.library.save","params":{}},
                    {"method":"hew.query.scene","params":{}}
                ]})
            ),
            None
        );
    }

    /// The commands this side answers without the app go through the
    /// dispatcher's choke point, so a preview parameter or command among
    /// them would refuse here as it does there; today none is one.
    #[test]
    fn local_only_commands_resolve_through_the_preview_wall() {
        for m in LOCAL_ONLY {
            assert!(api::preview::feature_of_command(m).is_none(), "{m}");
            assert!(api::preview::gated_params(m).is_empty(), "{m}");
            assert!(commands::resolve(m, &json!({})).is_ok(), "{m}");
        }
    }

    #[test]
    fn is_local_only_covers_exactly_the_four_read_side_commands() {
        for m in [
            "hew.library.list",
            "hew.library.describe",
            "hew.library.remove",
            "hew.library.update_meta",
        ] {
            assert!(is_local_only(m, &json!({})), "{m}");
        }
        for m in [
            "hew.library.insert",
            "hew.library.save",
            "hew.solid.extrude",
        ] {
            assert!(!is_local_only(m, &json!({})), "{m}");
        }
    }

    #[test]
    fn source_doc_is_added_only_to_a_library_save_that_lacks_one() {
        assert!(lacks_source_doc("hew.library.save", &json!({"name": "X"})));
        assert!(!lacks_source_doc(
            "hew.library.save",
            &json!({"name": "X", "source_doc": "/m/a.hew"})
        ));
        assert!(!lacks_source_doc("hew.library.list", &json!({})));
        let wrapped = json!({"commands":[{"method":"hew.library.save","params":{"name":"X"}}]});
        assert!(lacks_source_doc("hew.doc.transact", &wrapped));
        let out = with_source_doc("hew.doc.transact", wrapped, "/m/a.hew");
        assert_eq!(out["commands"][0]["params"]["source_doc"], "/m/a.hew");
        let bare = with_source_doc("hew.library.save", json!({"name": "X"}), "/m/a.hew");
        assert_eq!(bare["source_doc"], "/m/a.hew");
    }

    #[test]
    fn force_return_bytes_sets_the_flag_bare_and_wrapped() {
        let out = force_return_bytes("hew.library.save", json!({"name": "X"}));
        assert_eq!(out["return_bytes"], json!(true));

        let out = force_return_bytes(
            "hew.doc.transact",
            json!({"commands":[{"method":"hew.library.save","params":{"name":"X"}}]}),
        );
        assert_eq!(out["commands"][0]["params"]["return_bytes"], json!(true));

        // Untouched for anything else.
        let untouched = json!({"commands":[{"method":"hew.solid.extrude","params":{}}]});
        assert_eq!(
            force_return_bytes("hew.doc.transact", untouched.clone()),
            untouched
        );
    }

    #[test]
    fn resolve_insert_item_passes_through_bytes_base64_and_non_insert_methods() {
        let already = json!({"bytes_base64": "Zm9v"});
        assert_eq!(
            resolve_insert_item("hew.library.insert", already.clone()).unwrap(),
            already
        );
        let other = json!({"path": "/tmp/x"});
        assert_eq!(
            resolve_insert_item("hew.doc.save", other.clone()).unwrap(),
            other
        );
    }

    #[test]
    fn base64_round_trips() {
        for bytes in [&b""[..], b"f", b"fo", b"foo", b"foob", b"fooba", b"foobar"] {
            let encoded = encode_base64(bytes);
            assert_eq!(crate::run::decode_base64(&encoded).as_deref(), Some(bytes));
        }
    }
}
