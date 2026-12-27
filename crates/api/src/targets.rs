//! Target parameter names (api-review batch 2, D8).
//!
//! A command whose targets go by one parameter also takes the other
//! spellings in [`aliases`]: `object` and `instance` take `id`; the list
//! parameters `targets`, `nodes` and `objects` take `ids` and `id`; `ids`
//! takes `id` for one. Six commands whose target is `id` also take `ids`
//! and act on each in order ([`each`]). A handler reads its request through
//! [`spelled`] or [`each`] first, so its own params struct, and its
//! `deny_unknown_fields`, stay as they are. [`respell_schemas`] gives the
//! registry the same names.

use crate::commands::CmdError;
use crate::registry::CommandDecl;
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::BTreeMap;

/// Commands whose targets go by one parameter, with the name the handler
/// reads. The six bulk commands are in [`BULK`].
pub(crate) const SPELLED: &[(&str, &str)] = &[
    ("hew.query.faces", "object"),
    ("hew.material.replace", "object"),
    ("hew.solid.cap", "object"),
    ("hew.solid.delete_faces", "object"),
    ("hew.solid.imprints", "object"),
    ("hew.solid.mark_surface", "object"),
    ("hew.solid.mend", "object"),
    ("hew.solid.slice", "object"),
    ("hew.solid.thicken", "object"),
    ("hew.solid.deform", "object"),
    ("hew.solid.project", "object"),
    ("hew.solid.remove_degenerate_faces", "object"),
    ("hew.solid.shell", "object"),
    ("hew.solid.soften", "object"),
    ("hew.solid.bake", "object"),
    ("hew.object.smooth", "object"),
    ("hew.component.explode", "instance"),
    ("hew.component.flip_instance", "instance"),
    ("hew.component.make_unique", "instance"),
    ("hew.entity.lock", "targets"),
    ("hew.entity.unlock", "targets"),
    ("hew.doc.health", "objects"),
    ("hew.array.path", "nodes"),
    ("hew.entity.move", "ids"),
    ("hew.entity.rotate", "ids"),
    ("hew.entity.flip", "ids"),
    ("hew.entity.scale", "ids"),
    ("hew.group.reparent", "ids"),
    ("hew.selection.set", "ids"),
    ("hew.view.hide", "ids"),
    ("hew.view.show", "ids"),
    ("hew.view.isolate", "ids"),
    ("hew.view.zoom_to", "ids"),
];

/// The six commands whose target is `id` and that also take `ids`, acting
/// on each in order, all or nothing.
pub(crate) const BULK: [&str; 6] = [
    "hew.entity.delete",
    "hew.entity.rename",
    "hew.tag.assign",
    "hew.material.paint",
    "hew.material.set_default",
    "hew.group.explode",
];

/// The other spellings a parameter name takes.
fn aliases(canonical: &str) -> &'static [&'static str] {
    match canonical {
        "object" | "instance" | "ids" => &["id"],
        "targets" | "nodes" | "objects" => &["ids", "id"],
        "id" => &["ids"],
        _ => &[],
    }
}

/// Whether a parameter name takes a list.
fn is_list(name: &str) -> bool {
    matches!(name, "targets" | "nodes" | "objects" | "ids")
}

/// The request's params with its target spelled as the name `canonical`.
/// `id` given for a list name is one item of that list. Two spellings are
/// invalid params; none is left to the handler, which reports the missing
/// field.
pub(crate) fn spelled<'a>(params: &'a Value, canonical: &str) -> Result<Cow<'a, Value>, CmdError> {
    let Some(map) = params.as_object() else {
        return Ok(Cow::Borrowed(params));
    };
    let present: Vec<&str> = std::iter::once(canonical)
        .chain(aliases(canonical).iter().copied())
        .filter(|name| map.contains_key(*name))
        .collect();
    match present.as_slice() {
        [] => Ok(Cow::Borrowed(params)),
        [only] if *only == canonical => Ok(Cow::Borrowed(params)),
        [alias] => {
            let mut out: Map<String, Value> = map.clone();
            let value = out.remove(*alias).unwrap_or(Value::Null);
            let value = if *alias == "id" && is_list(canonical) {
                Value::Array(vec![value])
            } else {
                value
            };
            out.insert(canonical.to_string(), value);
            Ok(Cow::Owned(Value::Object(out)))
        }
        _ => Err(CmdError::Params(format!(
            "give one target parameter, not {}",
            present.join(" and ")
        ))),
    }
}

/// The target ids of a bulk command, in order with duplicates collapsed,
/// and the params without them. `id` names one; `ids` names a non-empty
/// list. Both spellings are invalid params.
pub(crate) fn each(params: &Value) -> Result<(Vec<String>, Value), CmdError> {
    let Some(map) = params.as_object() else {
        return Err(CmdError::Params("params must be an object".into()));
    };
    let mut rest = map.clone();
    let one = rest.remove("id");
    let many = rest.remove("ids");
    let text = |v: &Value| {
        v.as_str()
            .map(str::to_string)
            .ok_or_else(|| CmdError::Params("a target id must be a string".into()))
    };
    let ids = match (one, many) {
        (Some(_), Some(_)) => {
            return Err(CmdError::Params(
                "give one target parameter, not id and ids".into(),
            ));
        }
        (None, None) => return Err(CmdError::Params("missing 'id' or 'ids'".into())),
        (Some(id), None) => vec![text(&id)?],
        (None, Some(list)) => {
            let list = list
                .as_array()
                .ok_or_else(|| CmdError::Params("'ids' must be an array".into()))?;
            if list.is_empty() {
                return Err(CmdError::Params("'ids' must name at least one id".into()));
            }
            let mut out: Vec<String> = Vec::with_capacity(list.len());
            for v in list {
                let id = text(v)?;
                if !out.contains(&id) {
                    out.push(id);
                }
            }
            out
        }
    };
    Ok((ids, Value::Object(rest)))
}

/// What is left of a bulk command's params after its ids: nothing, so a
/// stray field is refused as the params struct would refuse it.
pub(crate) fn no_params(rest: &Value) -> Result<(), CmdError> {
    match rest.as_object().and_then(|m| m.keys().next()) {
        Some(field) => Err(CmdError::Params(format!("unknown field `{field}`"))),
        None => Ok(()),
    }
}

/// Gives the registry's schemas the spellings: each alias is a property
/// beside its name, copied from that name's schema, and no name it
/// replaces is left in `required`.
pub(crate) fn respell_schemas(commands: &mut BTreeMap<String, CommandDecl>) {
    let spelled = SPELLED.iter().copied();
    let bulk = BULK.iter().map(|m| (*m, "id"));
    for (method, canonical) in spelled.chain(bulk) {
        let decl = commands
            .get_mut(method)
            .unwrap_or_else(|| panic!("{method} is declared"));
        let schema = &mut decl.params_schema;
        let own = schema
            .pointer(&format!("/properties/{canonical}"))
            .cloned()
            .unwrap_or_else(|| panic!("{method} has no {canonical} property"));
        let props = schema
            .get_mut("properties")
            .and_then(Value::as_object_mut)
            .expect("properties");
        for alias in aliases(canonical) {
            let mut copy = if *alias == "id" && is_list(canonical) {
                own.get("items")
                    .cloned()
                    .unwrap_or_else(|| panic!("{method}: {canonical} has no item schema"))
            } else if *alias == "ids" && canonical == "id" {
                serde_json::json!({ "type": "array", "items": own, "minItems": 1 })
            } else {
                own.clone()
            };
            let text = if canonical == "id" {
                "A list of ids, each acted on in order, all or nothing; give `id` or `ids`, not both."
                    .to_string()
            } else {
                format!("The same as `{canonical}`; give one of the two, not both.")
            };
            copy["description"] = Value::String(text);
            props.insert((*alias).to_string(), copy);
        }
        if let Some(required) = schema.get_mut("required").and_then(Value::as_array_mut) {
            required.retain(|r| r.as_str() != Some(canonical));
            if required.is_empty() {
                schema
                    .as_object_mut()
                    .expect("an object schema")
                    .remove("required");
            }
        }
    }
}
