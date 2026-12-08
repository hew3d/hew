//! `hew.ui.*` (docs/agents/PLUGINS.md "Windows"): toasts, a plugin's own
//! windows, a form, and opening a web page. All are Preview commands
//! (`preview-features.json`) that the page's plugin host performs for a
//! running plugin's own connection, before the frame reaches a dispatcher
//! or after the dispatcher has checked its params. A request that is
//! answered here came to a host with no plugin windows to show, so each
//! refuses `host_capability_missing` once its params check out: the answer
//! every unsupported host effect gives. None takes a document or changes
//! one.
//!
//! What only the host can decide is not checked here: whether the plugin
//! declares the window, whether a window or a sheet is open, the Shop
//! refusal, and `hew.ui.open_url`'s scheme, length and activation, which
//! the host checks in that order.

use super::{CmdError, Ctx, Handler};
use crate::host::unsupported;
use serde_json::{Map, Value};

/// The longest toast text, in characters.
pub(crate) const MAX_TOAST_CHARS: usize = 200;
/// The longest window params, in characters of their JSON text.
pub(crate) const MAX_WINDOW_PARAMS_CHARS: usize = 65_536;
/// The longest title of a window or a form, and the longest field label,
/// option or placeholder, in characters.
pub(crate) const MAX_LABEL_CHARS: usize = 64;
/// The longest button label of a form, in characters.
pub(crate) const MAX_BUTTON_CHARS: usize = 32;
/// The longest text a form field starts with, in characters.
pub(crate) const MAX_FIELD_TEXT_CHARS: usize = 1024;
/// The most fields of one form.
pub(crate) const MAX_FIELDS: usize = 16;
/// The most options of one `select` field.
pub(crate) const MAX_OPTIONS: usize = 64;
/// The largest side a window can be asked for, in CSS pixels.
pub(crate) const MAX_WINDOW_SIDE: u64 = plugin_manifest::WINDOW_MAX_SIDE as u64;
/// The largest coordinate, either way, a window can be asked to move to.
pub(crate) const MAX_WINDOW_COORD: f64 = 100_000.0;

/// This namespace's slice of the handler table.
pub(crate) fn handler(name: &str) -> Option<Handler> {
    match name {
        "hew.ui.toast" => Some(toast),
        "hew.ui.open" => Some(open),
        "hew.ui.close" => Some(close),
        "hew.ui.window.set" => Some(window_set),
        "hew.ui.window.focus" => Some(window_focus),
        "hew.ui.ask" => Some(ask),
        "hew.ui.open_url" => Some(open_url),
        "hew.i18n.set_locale" => Some(set_locale),
        "hew.ui.sheet.refresh" => Some(sheet_refresh),
        _ => None,
    }
}

/// `hew.i18n.set_locale`: the shape only. Whether the tag is well formed
/// is the host's to judge (`invalid_params`).
fn set_locale(_: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let object = object(params, &["locale"])?;
    if !matches!(object.get("locale"), Some(Value::String(_) | Value::Null)) {
        return Err(bad("`locale` must be a language tag or null"));
    }
    Err(CmdError::Refusal(unsupported("set a plugin's language")))
}

/// `hew.ui.sheet.refresh`: the shape only. Whether the plugin's manifest
/// declares the sheet is the host's to judge (`unknown_sheet`).
fn sheet_refresh(_: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let object = object(params, &["sheet"])?;
    if !object
        .get("sheet")
        .and_then(Value::as_str)
        .is_some_and(plugin_manifest::contribution_id_ok)
    {
        return Err(bad(
            "`sheet` must be 1 to 64 lowercase letters, digits and hyphens, not starting with a hyphen",
        ));
    }
    Err(CmdError::Refusal(unsupported("show a plugin's list again")))
}

fn toast(_: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let object = object(params, &["text", "kind"])?;
    required_text(object, "text", MAX_TOAST_CHARS)?;
    if let Some(kind) = object.get("kind")
        && !matches!(kind.as_str(), Some("info" | "warning" | "error"))
    {
        return Err(bad("`kind` must be info, warning or error"));
    }
    Err(CmdError::Refusal(unsupported("show a plugin's message")))
}

fn open(_: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let object = object(params, &["window", "params"])?;
    window_id(object)?;
    if let Some(value) = object.get("params")
        && value.to_string().chars().count() > MAX_WINDOW_PARAMS_CHARS
    {
        return Err(bad("`params` must be at most 65536 characters of JSON"));
    }
    Err(CmdError::Refusal(unsupported("open a plugin's window")))
}

fn close(_: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    window_id(object(params, &["window"])?)?;
    Err(CmdError::Refusal(unsupported("close a plugin's window")))
}

fn window_set(_: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let object = object(params, &["window", "size", "position", "title"])?;
    window_id(object)?;
    if let Some(size) = object.get("size")
        && size.as_str() != Some("default")
        && !pair(size, |v| {
            v.as_u64()
                .is_some_and(|n| (1..=MAX_WINDOW_SIDE).contains(&n))
        })
    {
        return Err(bad(
            "`size` must be \"default\" or [width, height], whole numbers from 1 to 4096",
        ));
    }
    if let Some(position) = object.get("position")
        && position.as_str() != Some("center")
        && !pair(position, |v| {
            v.as_f64().is_some_and(|n| n.abs() <= MAX_WINDOW_COORD)
        })
    {
        return Err(bad("`position` must be \"center\" or [x, y]"));
    }
    if object.contains_key("title") {
        required_text(object, "title", MAX_LABEL_CHARS)?;
    }
    Err(CmdError::Refusal(unsupported("change a plugin's window")))
}

fn window_focus(_: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    window_id(object(params, &["window"])?)?;
    Err(CmdError::Refusal(unsupported(
        "bring a plugin's window forward",
    )))
}

fn ask(_: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let object = object(params, &["title", "fields", "buttons"])?;
    required_text(object, "title", MAX_LABEL_CHARS)?;
    let Some(fields) = object
        .get("fields")
        .and_then(Value::as_array)
        .filter(|f| f.len() <= MAX_FIELDS)
    else {
        return Err(bad("`fields` must be a list of at most 16 fields"));
    };
    let mut ids = std::collections::BTreeSet::new();
    for field in fields {
        let id = check_field(field)?;
        if !ids.insert(id) {
            return Err(bad("two fields share an `id`"));
        }
    }
    if let Some(buttons) = object.get("buttons")
        && !pair(buttons, |v| {
            v.as_str().is_some_and(|s| length_in(s, MAX_BUTTON_CHARS))
        })
    {
        return Err(bad(
            "`buttons` must be [accept, cancel], each 1 to 32 characters",
        ));
    }
    Err(CmdError::Refusal(unsupported("ask the person a question")))
}

/// One field of a form, and its `id`. Which keys a field may have, and
/// the type of its `default`, depend on its `kind`.
fn check_field(field: &Value) -> Result<&str, CmdError> {
    let Some(object) = field.as_object() else {
        return Err(bad("each field must be an object"));
    };
    let kind = object.get("kind").and_then(Value::as_str).unwrap_or("");
    let extra: &[&str] = match kind {
        "check" => &[],
        "text" => &["placeholder"],
        "number" | "length" => &["placeholder", "min", "max", "step"],
        "select" => &["options"],
        _ => {
            return Err(bad(
                "a field's `kind` must be check, text, number, length or select",
            ));
        }
    };
    if let Some(key) = object.keys().find(|k| {
        !["id", "kind", "label", "default"].contains(&k.as_str()) && !extra.contains(&k.as_str())
    }) {
        return Err(CmdError::Params(format!("a {kind} field has no `{key}`")));
    }
    let Some(id) = object
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| plugin_manifest::contribution_id_ok(id))
    else {
        return Err(bad(
            "a field's `id` must be 1 to 64 lowercase letters, digits and hyphens, not starting with a hyphen",
        ));
    };
    required_text(object, "label", MAX_LABEL_CHARS)?;
    if let Some(placeholder) = object.get("placeholder")
        && !placeholder
            .as_str()
            .is_some_and(|s| s.chars().count() <= MAX_LABEL_CHARS)
    {
        return Err(bad("`placeholder` must be text of at most 64 characters"));
    }
    let mut options: Vec<&str> = Vec::new();
    if kind == "select" {
        let list = object
            .get("options")
            .and_then(Value::as_array)
            .filter(|o| (1..=MAX_OPTIONS).contains(&o.len()));
        for option in list.map(Vec::as_slice).unwrap_or_default() {
            match option.as_str() {
                Some(s) if length_in(s, MAX_LABEL_CHARS) && !options.contains(&s) => {
                    options.push(s)
                }
                _ => {
                    options.clear();
                    break;
                }
            }
        }
        if options.is_empty() {
            return Err(bad(
                "a select field's `options` must be 1 to 64 different texts of 1 to 64 characters",
            ));
        }
    }
    for key in ["min", "max", "step"] {
        if object.get(key).is_some_and(|v| !v.is_number()) {
            return Err(CmdError::Params(format!("`{key}` must be a number")));
        }
    }
    let number = |key: &str| object.get(key).and_then(Value::as_f64);
    if let (Some(min), Some(max)) = (number("min"), number("max"))
        && min > max
    {
        return Err(bad("`min` must not be above `max`"));
    }
    if number("step").is_some_and(|step| step <= 0.0) {
        return Err(bad("`step` must be above zero"));
    }
    if let Some(default) = object.get("default") {
        let fits = match kind {
            "check" => default.is_boolean(),
            "text" => default
                .as_str()
                .is_some_and(|s| s.chars().count() <= MAX_FIELD_TEXT_CHARS),
            "number" | "length" => default.is_number(),
            _ => default.as_str().is_some_and(|s| options.contains(&s)),
        };
        if !fits {
            return Err(CmdError::Params(format!(
                "`default` does not fit a {kind} field"
            )));
        }
    }
    Ok(id)
}

/// Only the shape of `url` is checked here. Its scheme, its length and the
/// person's activation are the host's to check, in that order, so a length
/// check here would answer out of turn.
fn open_url(_: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let object = object(params, &["url"])?;
    if !object
        .get("url")
        .and_then(Value::as_str)
        .is_some_and(|url| !url.is_empty())
    {
        return Err(bad("`url` must be text"));
    }
    Err(CmdError::Refusal(unsupported(
        "open a web page for a plugin",
    )))
}

fn bad(why: &str) -> CmdError {
    CmdError::Params(why.to_string())
}

/// `params` as an object holding no key outside `allowed`.
fn object<'a>(params: &'a Value, allowed: &[&str]) -> Result<&'a Map<String, Value>, CmdError> {
    let Some(object) = params.as_object() else {
        return Err(bad("the params must be an object"));
    };
    match object.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(extra) => Err(CmdError::Params(format!("unknown field `{extra}`"))),
        None => Ok(object),
    }
}

fn length_in(text: &str, max: usize) -> bool {
    (1..=max).contains(&text.chars().count())
}

fn required_text(object: &Map<String, Value>, key: &str, max: usize) -> Result<(), CmdError> {
    if object
        .get(key)
        .and_then(Value::as_str)
        .is_some_and(|s| length_in(s, max))
    {
        Ok(())
    } else {
        Err(CmdError::Params(format!(
            "`{key}` must be text of 1 to {max} characters"
        )))
    }
}

/// The `window` param: an id as a manifest's `contributes.windows` writes
/// one.
fn window_id(object: &Map<String, Value>) -> Result<(), CmdError> {
    if object
        .get("window")
        .and_then(Value::as_str)
        .is_some_and(plugin_manifest::contribution_id_ok)
    {
        Ok(())
    } else {
        Err(bad("`window` must be a window id from the manifest"))
    }
}

/// Whether `value` is a list of exactly two items that both pass `ok`.
fn pair(value: &Value, ok: impl Fn(&Value) -> bool) -> bool {
    value
        .as_array()
        .is_some_and(|a| a.len() == 2 && a.iter().all(ok))
}
