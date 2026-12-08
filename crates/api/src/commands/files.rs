//! `hew.files.*` (docs/agents/PLUGINS.md "Files"): a plugin asking the
//! person where to save a file, which files to open, or to see a PDF it
//! made. All four are
//! Preview commands (`preview-features.json`) that the page's plugin host
//! performs for a running plugin's own connection: it sends the frame here
//! first and acts only when the answer is `host_capability_missing`. So
//! that refusal is also what every other caller (the live socket, the CLI,
//! MCP, a connected app) gets once its params check out. None takes a
//! document or changes one.
//!
//! A file's bytes are never in a frame: they travel beside it between the
//! SDK wrapper and the host. A path is never in one either.
//!
//! What only the host can judge is not checked here: whether the manifest
//! declares a format (an empty list names none), what a suggested name is
//! cleaned to, whether a token is real, activation, sizes, and what the
//! person chose.

use super::{CmdError, Ctx, Handler};
use crate::host::unsupported;
use serde_json::{Map, Value};

/// The most formats one `hew.files.save_target` names.
pub(crate) const MAX_SAVE_FORMATS: usize = 8;
/// The most files one `hew.files.open` answers.
pub(crate) const MAX_OPEN_FILES: usize = 16;

/// This namespace's slice of the handler table.
pub(crate) fn handler(name: &str) -> Option<Handler> {
    match name {
        "hew.files.save_target" => Some(save_target),
        "hew.files.write" => Some(write),
        "hew.files.open" => Some(open),
        "hew.files.view_pdf" => Some(view_pdf),
        _ => None,
    }
}

fn save_target(_: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let object = object(params, &["suggested_name", "formats"])?;
    nonempty_text(object, "suggested_name")?;
    format_ids(object, MAX_SAVE_FORMATS)?;
    Err(CmdError::Refusal(unsupported("save a file for a plugin")))
}

fn write(_: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    nonempty_text(object(params, &["token"])?, "token")?;
    Err(CmdError::Refusal(unsupported("write a plugin's file")))
}

fn open(_: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let object = object(params, &["formats", "multiple"])?;
    format_ids(object, plugin_manifest::MAX_FORMATS)?;
    if object.get("multiple").is_some_and(|v| !v.is_boolean()) {
        return Err(CmdError::Params("`multiple` must be true or false".into()));
    }
    Err(CmdError::Refusal(unsupported("open a file for a plugin")))
}

fn view_pdf(_: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    nonempty_text(object(params, &["name"])?, "name")?;
    Err(CmdError::Refusal(unsupported(
        "hand a PDF to the person for a plugin",
    )))
}

/// `params` as an object holding no key outside `allowed`.
fn object<'a>(params: &'a Value, allowed: &[&str]) -> Result<&'a Map<String, Value>, CmdError> {
    let Some(object) = params.as_object() else {
        return Err(CmdError::Params("the params must be an object".into()));
    };
    match object.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(extra) => Err(CmdError::Params(format!("unknown field `{extra}`"))),
        None => Ok(object),
    }
}

fn nonempty_text(object: &Map<String, Value>, key: &str) -> Result<(), CmdError> {
    if object
        .get(key)
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty())
    {
        Ok(())
    } else {
        Err(CmdError::Params(format!("`{key}` must be text")))
    }
}

/// The `formats` param: at most `max` ids as a manifest's
/// `contributes.exportFormats` and `importFormats` write them.
fn format_ids(object: &Map<String, Value>, max: usize) -> Result<(), CmdError> {
    let ok = object
        .get("formats")
        .and_then(Value::as_array)
        .is_some_and(|list| {
            list.len() <= max
                && list
                    .iter()
                    .all(|v| v.as_str().is_some_and(plugin_manifest::contribution_id_ok))
        });
    if ok {
        Ok(())
    } else {
        Err(CmdError::Params(format!(
            "`formats` must be a list of at most {max} format ids from the manifest"
        )))
    }
}
