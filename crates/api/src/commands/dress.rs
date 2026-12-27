//! `name`, `material` and `tags` on the commands that make or reshape a
//! solid. [`dressed`] takes the three fields out of the params, runs the
//! command, and applies them to every node it made or reshaped, as
//! `hew.entity.rename`, `hew.material.paint` and `hew.tag.assign` would if
//! called next. The command's own transaction bracket makes it one undo
//! step, and any refusal leaves the document as it was.

use super::entity::resolve_node;
use super::{CmdError, Ctx, Handler, style};
use kernel::{DocumentError, EntityRef, MaterialId, NodeId};
use serde_json::Value;

/// The result members that name the nodes a command made or reshaped.
const RESULT_NODES: [&str; 5] = ["object_id", "object_ids", "result", "positive", "negative"];

/// The fields as given. A field left out is `None` and changes nothing.
struct Dressing {
    name: Option<String>,
    /// `Some(None)` is an explicit `null`: unpainted, as `material.paint`.
    material: Option<Option<MaterialId>>,
    tags: Vec<Vec<String>>,
}

impl Dressing {
    fn is_empty(&self) -> bool {
        self.name.is_none() && self.material.is_none() && self.tags.is_empty()
    }
}

/// A command that reports the nodes to dress itself, for a result that does
/// not name them all.
pub(super) type MakesNodes = fn(&mut Ctx, &Value) -> Result<(Value, Vec<NodeId>), CmdError>;

/// Runs `run` with `name`, `material` and `tags` removed from `params`, then
/// applies them to the result's nodes. The fields are checked first, so a
/// bad one stops the command before it does anything.
pub(super) fn dressed(ctx: &mut Ctx, params: &Value, run: Handler) -> Result<Value, CmdError> {
    around(ctx, params, |ctx, params| Ok((run(ctx, params)?, None)))
}

/// [`dressed`] for a command that says which nodes it made.
pub(super) fn dressed_made(
    ctx: &mut Ctx,
    params: &Value,
    run: MakesNodes,
) -> Result<Value, CmdError> {
    around(ctx, params, |ctx, params| {
        run(ctx, params).map(|(result, nodes)| (result, Some(nodes)))
    })
}

fn around(
    ctx: &mut Ctx,
    params: &Value,
    run: impl FnOnce(&mut Ctx, &Value) -> Result<(Value, Option<Vec<NodeId>>), CmdError>,
) -> Result<Value, CmdError> {
    let mut rest = params.clone();
    let Some(map) = rest.as_object_mut() else {
        return Ok(run(ctx, params)?.0);
    };
    let dressing = parse(
        ctx,
        map.remove("name"),
        map.remove("material"),
        map.remove("tags"),
    )?;
    let (result, nodes) = run(ctx, &rest)?;
    if !dressing.is_empty() {
        let nodes = match nodes {
            Some(nodes) => nodes,
            None => named_nodes(ctx, &result)?,
        };
        apply(ctx, &nodes, &dressing)?;
    }
    Ok(result)
}

fn parse(
    ctx: &Ctx,
    name: Option<Value>,
    material: Option<Value>,
    tags: Option<Value>,
) -> Result<Dressing, CmdError> {
    let name = match name {
        None => None,
        Some(Value::String(s)) => Some(s),
        Some(_) => return Err(CmdError::Params("name must be a string".into())),
    };
    let material = match material {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(id)) => match ctx.resolver().resolve(&id) {
            Some(EntityRef::Material(m)) => Some(Some(m)),
            _ => return Err(DocumentError::UnknownMaterial.into()),
        },
        Some(_) => {
            return Err(CmdError::Params(
                "material must be a material id or null".into(),
            ));
        }
    };
    let tags: Vec<Vec<String>> = match tags {
        None => Vec::new(),
        Some(v) => serde_json::from_value(v)
            .map_err(|_| CmdError::Params("tags must be a list of tag paths".into()))?,
    };
    for path in &tags {
        style::validate_tag_path(path)?;
    }
    Ok(Dressing {
        name,
        material,
        tags,
    })
}

/// The nodes `result` names.
fn named_nodes(ctx: &Ctx, result: &Value) -> Result<Vec<NodeId>, CmdError> {
    RESULT_NODES
        .iter()
        .filter_map(|&key| result.get(key))
        .flat_map(|v| match v {
            Value::Array(list) => list.iter().filter_map(Value::as_str).collect(),
            other => other.as_str().into_iter().collect::<Vec<_>>(),
        })
        .map(|id| resolve_node(ctx, id))
        .collect()
}

fn apply(ctx: &mut Ctx, nodes: &[NodeId], dressing: &Dressing) -> Result<(), CmdError> {
    // Naming no node would drop the fields without a word.
    if nodes.is_empty() {
        return Err(CmdError::Internal(
            "no node to take name, material or tags".into(),
        ));
    }
    for &node in nodes {
        if let Some(name) = &dressing.name {
            ctx.doc.set_node_name(node, Some(name.clone()))?;
        }
        if let Some(material) = dressing.material {
            paint(ctx, node, material)?;
        }
        for path in &dressing.tags {
            style::assign_tag(ctx, node, path.clone())?;
        }
    }
    Ok(())
}

/// Paints `node`. A group (a boolean that left several pieces) takes no
/// paint of its own, so each of its members is painted.
fn paint(ctx: &mut Ctx, node: NodeId, material: Option<MaterialId>) -> Result<(), CmdError> {
    match node {
        NodeId::Object(object) => {
            ctx.doc.set_object_material(object, material)?;
        }
        NodeId::Instance(instance) => {
            ctx.doc.set_instance_material(instance, material)?;
        }
        NodeId::Group(group) => {
            let members = ctx
                .doc
                .group_members(group)
                .ok_or(DocumentError::UnknownGroup)?
                .to_vec();
            for member in members {
                paint(ctx, member, material)?;
            }
        }
    }
    Ok(())
}
