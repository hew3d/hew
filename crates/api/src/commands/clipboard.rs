//! `hew.clipboard.*` (docs/agents/PLUGINS.md "Clipboard"): a plugin
//! reading or replacing the clipboard's text. Like `hew.files.*`, both are
//! Preview commands that the page's plugin host performs once the frame
//! has come back `host_capability_missing`, which is also what every other
//! caller gets once its params check out.
//!
//! Neither takes params. The text `hew.clipboard.write_text` writes can be
//! too long for a frame, so it travels beside the frame between the SDK
//! wrapper and the host. Its size, activation and the clipboard itself are
//! the host's to judge.

use super::{CmdError, Ctx, Handler};
use crate::host::unsupported;
use serde_json::Value;

/// This namespace's slice of the handler table.
pub(crate) fn handler(name: &str) -> Option<Handler> {
    match name {
        "hew.clipboard.read_text" => Some(read_text),
        "hew.clipboard.write_text" => Some(write_text),
        _ => None,
    }
}

fn read_text(_: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    no_params(params)?;
    Err(CmdError::Refusal(unsupported(
        "read the clipboard for a plugin",
    )))
}

fn write_text(_: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    no_params(params)?;
    Err(CmdError::Refusal(unsupported(
        "write the clipboard for a plugin",
    )))
}

fn no_params(params: &Value) -> Result<(), CmdError> {
    match params.as_object() {
        Some(map) if map.is_empty() => Ok(()),
        None if params.is_null() => Ok(()),
        _ => Err(CmdError::Params("this command takes no parameters".into())),
    }
}
