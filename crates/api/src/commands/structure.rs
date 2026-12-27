//! Composition + context: hew.group.*, hew.component.*, hew.context.*
//! (docs/agents/HEW_API.md §7, §6.3).
//!
//! Context commands are legal only inside a transaction, context-balanced
//! (§6.3) — `transact.rs` already enforces that statically for every
//! envelope (a bare plain request auto-wraps as a one-command transaction,
//! which then fails the balance check). These handlers just open/close
//! the frame the resolved id names.

use super::entity::{resolve_node, unknown_entity};
use super::{CmdError, Ctx, Handler};
use crate::refusal::Refusal;
use crate::targets;
use kernel::{EntityRef, NodeId, Transform};
use serde_json::Value;

/// This namespace's slice of the handler table.
pub(crate) fn handler(name: &str) -> Option<Handler> {
    Some(match name {
        "hew.group.create" => group_create,
        "hew.group.explode" => group_explode,
        "hew.group.reparent" => group_reparent,
        "hew.component.create" => component_create,
        "hew.component.place" => component_place,
        "hew.component.make_unique" => component_make_unique,
        "hew.component.promote" => component_promote,
        "hew.component.explode" => component_explode,
        "hew.component.rebase" => component_rebase,
        "hew.component.flip_instance" => component_flip_instance,
        "hew.context.enter" => context_enter,
        "hew.context.exit" => context_exit,
        _ => return None,
    })
}

// ----------------------------------------------------------------- group

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MembersParams {
    members: Vec<String>,
}

fn group_create(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let p: MembersParams =
        serde_json::from_value(params.clone()).map_err(|e| CmdError::Params(e.to_string()))?;
    let nodes: Vec<NodeId> = p
        .members
        .iter()
        .map(|id| resolve_node(ctx, id))
        .collect::<Result<_, _>>()?;
    let (group, _) = ctx.doc.group_nodes(&nodes)?;
    let resolver = ctx.resolver();
    let public = resolver
        .public_of(ctx.doc, &EntityRef::Group(group))
        .expect("just created");
    Ok(serde_json::json!({ "group": public }))
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: String,
}

/// `hew.group.explode`: one `id`, or `ids` exploded in order as one undo
/// entry. Every id must name a group before anything is exploded; a group
/// an earlier item of the list already exploded is not a group any more and
/// is skipped, though a group inside one exploded earlier stays a group.
fn group_explode(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let (ids, rest) = targets::each(params)?;
    targets::no_params(&rest)?;
    let group_of = |ctx: &Ctx, id: &str| match ctx.resolver().resolve(id) {
        Some(EntityRef::Group(group)) => Some(group),
        _ => None,
    };
    for id in &ids {
        if group_of(ctx, id).is_none() {
            return Err(unknown_entity(id));
        }
    }
    // A group an earlier item of the list has already exploded no longer
    // resolves, and is skipped.
    for id in &ids {
        if let Some(group) = group_of(ctx, id) {
            ctx.doc.ungroup(group)?;
        }
    }
    Ok(serde_json::json!({}))
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ReparentParams {
    ids: Vec<String>,
    /// The target group, or `null`/omitted for the top level.
    #[serde(default)]
    parent: Option<String>,
}

/// Moves live world nodes into `parent` (a live group) or out to the top
/// level (`parent: null`), as ONE undo entry — [`kernel::Document::
/// reparent_nodes`], the same op the Outliner's drag-and-drop calls
/// through the wasm boundary. Geometry is untouched: a group is a
/// pose-less container, so this is pure tree bookkeeping. A node already
/// under `parent` is silently skipped.
///
/// # Errors
/// - `empty_ids` — `ids` is empty. The kernel itself has no empty-list
///   guard here (an empty move is a harmless no-op to it), but a silent
///   no-op success would diverge from every sibling entry point for this
///   op: the wasm boundary's `node_ids` refuses an empty list typed
///   (`BadNodeList`), and `hew.group.create` refuses typed
///   (`empty_group`) for the same reason. Named distinctly from the
///   kernel's own `empty_selection` (`DocumentError::EmptySelection`,
///   used by the transform commands) — that one means "everything
///   picked is hidden or gone," a different condition from "nothing was
///   picked at all."
fn group_reparent(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let spelled = targets::spelled(params, "ids")?;
    let params = &*spelled;
    let p: ReparentParams =
        serde_json::from_value(params.clone()).map_err(|e| CmdError::Params(e.to_string()))?;
    if p.ids.is_empty() {
        return Err(CmdError::Refusal(Refusal::api(
            "empty_ids",
            "Select at least one object, group, or component instance to move.",
        )));
    }
    let nodes: Vec<NodeId> = p
        .ids
        .iter()
        .map(|id| resolve_node(ctx, id))
        .collect::<Result<_, _>>()?;
    let parent = match &p.parent {
        Some(id) => match ctx.resolver().resolve(id) {
            Some(EntityRef::Group(g)) => Some(g),
            _ => return Err(unknown_entity(id)),
        },
        None => None,
    };
    ctx.doc.reparent_nodes(&nodes, parent)?;
    Ok(serde_json::json!({}))
}

// ------------------------------------------------------------- component

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ComponentCreateParams {
    members: Vec<String>,
    /// Whether an instance stands in for the members (default true).
    #[serde(default)]
    place: Option<bool>,
}

fn component_create(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let p: ComponentCreateParams =
        serde_json::from_value(params.clone()).map_err(|e| CmdError::Params(e.to_string()))?;
    let nodes: Vec<NodeId> = p
        .members
        .iter()
        .map(|id| resolve_node(ctx, id))
        .collect::<Result<_, _>>()?;
    let (component, instance, _) = ctx.doc.make_component(&nodes)?;
    let resolver = ctx.resolver();
    let component_public = resolver
        .public_of(ctx.doc, &EntityRef::Component(component))
        .expect("just created");
    if p.place == Some(false) {
        // Create, then delete the stand-in: both inside this command's
        // bracket, so it is one undo step and the definition stays.
        ctx.doc.delete_node(NodeId::Instance(instance))?;
        return Ok(serde_json::json!({ "component": component_public }));
    }
    let instance_public = resolver
        .public_of(ctx.doc, &EntityRef::Instance(instance))
        .expect("just created");
    Ok(serde_json::json!({ "component": component_public, "instance": instance_public }))
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaceParams {
    component: String,
    #[serde(default)]
    pose: Option<Value>,
}

fn parse_pose(pose: &Option<Value>) -> Result<Transform, CmdError> {
    let Some(pose) = pose else {
        return Ok(Transform::IDENTITY);
    };
    if let Some(arr) = pose.as_array() {
        if arr.len() != 12 {
            return Err(CmdError::Params(
                "pose array must hold 12 row-major affine numbers".into(),
            ));
        }
        let mut rows = [0.0_f64; 12];
        for (i, v) in arr.iter().enumerate() {
            rows[i] = v
                .as_f64()
                .filter(|x| x.is_finite())
                .ok_or_else(|| CmdError::Params("pose components must be finite numbers".into()))?;
        }
        return Ok(Transform::from_affine(&rows));
    }
    if let Some(obj) = pose.as_object()
        && let Some(t) = obj.get("translation")
    {
        if let Some(key) = obj.keys().find(|k| *k != "translation") {
            return Err(CmdError::Params(format!(
                "a pose object takes only \"translation\", not \"{key}\"; use a 12-number affine array to rotate or scale"
            )));
        }
        let p = crate::locate::parse_xyz(t)?;
        return Ok(Transform::translation(p.to_vec()));
    }
    Err(CmdError::Params(
        "pose must be a 12-number affine array or {\"translation\": [x,y,z]}".into(),
    ))
}

fn component_place(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let p: PlaceParams =
        serde_json::from_value(params.clone()).map_err(|e| CmdError::Params(e.to_string()))?;
    let Some(EntityRef::Component(component)) = ctx.resolver().resolve(&p.component) else {
        return Err(unknown_entity(&p.component));
    };
    let pose = parse_pose(&p.pose)?;
    let (instance, _) = ctx.doc.place_instance(component, pose)?;
    let resolver = ctx.resolver();
    let public = resolver
        .public_of(ctx.doc, &EntityRef::Instance(instance))
        .expect("just created");
    Ok(serde_json::json!({ "instance": public }))
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct InstanceParams {
    instance: String,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MakeUniqueParams {
    #[serde(default)]
    instance: Option<String>,
    #[serde(default)]
    path: Option<Vec<String>>,
    #[serde(default)]
    cascade: Option<bool>,
    #[serde(default)]
    deep: Option<bool>,
}

/// `hew.component.make_unique { instance? | path?, cascade? = true,
/// deep? = false }` (docs/agents/HEW_API.md §7): forks the definition of
/// the placement at the end of the path (`instance` is a path of one) so
/// only that placement changes from now on. Answers the forked
/// definition, the placement at the end of the path after the call (the
/// leaf itself for one element, its divergent twin for a deeper path), and
/// `remap`, every id the call minted keyed by the id it copies, over every
/// kind. One undo entry.
fn component_make_unique(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let spelled = targets::spelled(params, "instance")?;
    let params = &*spelled;
    let p: MakeUniqueParams =
        serde_json::from_value(params.clone()).map_err(|e| CmdError::Params(e.to_string()))?;
    let ids: Vec<String> = match (p.instance, p.path) {
        (Some(i), None) => vec![i],
        (None, Some(path)) if !path.is_empty() => path,
        (None, Some(_)) => {
            return Err(CmdError::Params("path names at least one instance".into()));
        }
        _ => {
            return Err(CmdError::Params(
                "give exactly one of \"instance\" or \"path\"".into(),
            ));
        }
    };
    let single = ids.len() == 1;
    let mut path = Vec::with_capacity(ids.len());
    for id in &ids {
        match ctx.resolver().resolve(id) {
            Some(EntityRef::Instance(i)) => path.push(i),
            _ if single => return Err(unknown_entity(id)),
            _ => return Err(crate::locate::unknown_occurrence()),
        }
    }
    if !single {
        // Every link must lead on: the path names a real placement.
        let (leaf, above) = path.split_last().expect("non-empty");
        if ctx
            .doc
            .occurrence_at(above, NodeId::Instance(*leaf))
            .is_none()
        {
            return Err(crate::locate::unknown_occurrence());
        }
    }
    let (component, instance, remap, _) =
        ctx.doc
            .make_unique_by_path(&path, p.cascade.unwrap_or(true), p.deep.unwrap_or(false))?;
    let resolver = ctx.resolver();
    let public = |e: EntityRef| -> Result<String, CmdError> {
        resolver
            .public_of(ctx.doc, &e)
            .ok_or_else(|| CmdError::Internal("a made-unique entity has no public id".into()))
    };
    let mut map = serde_json::Map::new();
    for (a, b) in &remap.objects {
        map.insert(
            public(EntityRef::Object(*a))?,
            public(EntityRef::Object(*b))?.into(),
        );
    }
    for (a, b) in &remap.groups {
        map.insert(
            public(EntityRef::Group(*a))?,
            public(EntityRef::Group(*b))?.into(),
        );
    }
    for (a, b) in &remap.instances {
        map.insert(
            public(EntityRef::Instance(*a))?,
            public(EntityRef::Instance(*b))?.into(),
        );
    }
    for (a, b) in &remap.components {
        map.insert(
            public(EntityRef::Component(*a))?,
            public(EntityRef::Component(*b))?.into(),
        );
    }
    Ok(serde_json::json!({
        "component": public(EntityRef::Component(component))?,
        "instance": public(EntityRef::Instance(instance))?,
        "remap": map,
    }))
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PromoteParams {
    component: String,
    name: String,
}

/// The longest definition name, in bytes (`hew.component.import_definition`
/// keeps the same bound).
const MAX_COMPONENT_NAME_BYTES: usize = 128;

/// `hew.component.promote { component, name }`: a linked set becomes a
/// named component ("Make component"): the `hew` / `linked` attribute is
/// removed and the definition takes `name`. A definition that is not a
/// linked set refuses `not_linked`. One undo entry.
fn component_promote(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let p: PromoteParams =
        serde_json::from_value(params.clone()).map_err(|e| CmdError::Params(e.to_string()))?;
    let Some(EntityRef::Component(component)) = ctx.resolver().resolve(&p.component) else {
        return Err(unknown_entity(&p.component));
    };
    if ctx.doc.def_member_nodes(component).is_none() {
        return Err(unknown_entity(&p.component));
    }
    let name = p.name.trim();
    if name.is_empty()
        || name.len() > MAX_COMPONENT_NAME_BYTES
        || name.chars().any(char::is_control)
    {
        return Err(CmdError::Params(format!(
            "name must be non-empty, at most {MAX_COMPONENT_NAME_BYTES} bytes, with no control characters"
        )));
    }
    if !ctx.doc.is_linked_set(component) {
        return Err(CmdError::Refusal(Refusal::api(
            "not_linked",
            "That definition is not a set of linked copies; it is already a component.",
        )));
    }
    ctx.doc.promote_linked(component)?;
    ctx.doc
        .set_component_name(component, Some(name.to_string()))?;
    Ok(serde_json::json!({ "component": p.component }))
}

fn component_explode(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let spelled = targets::spelled(params, "instance")?;
    let params = &*spelled;
    let p: InstanceParams =
        serde_json::from_value(params.clone()).map_err(|e| CmdError::Params(e.to_string()))?;
    let Some(EntityRef::Instance(instance)) = ctx.resolver().resolve(&p.instance) else {
        return Err(unknown_entity(&p.instance));
    };
    let (objects, _) = ctx.doc.explode_instance(instance)?;
    let resolver = ctx.resolver();
    let public: Vec<String> = objects
        .iter()
        .map(|&o| {
            resolver
                .public_of(ctx.doc, &EntityRef::Object(o))
                .expect("just created")
        })
        .collect();
    Ok(serde_json::json!({ "objects": public }))
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RebaseParams {
    id: String,
    origin: [f64; 3],
    x: [f64; 3],
    y: [f64; 3],
}

/// `hew.component.rebase` (docs/agents/PLUGINS.md "Setting axes"):
/// `Document::rebase_definition`, with an instance id meaning its
/// definition. `instances_updated` counts every live instance placing the
/// definition, world or nested in another definition.
fn component_rebase(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let p: RebaseParams =
        serde_json::from_value(params.clone()).map_err(|e| CmdError::Params(e.to_string()))?;
    let component = match ctx.resolver().resolve(&p.id) {
        Some(EntityRef::Component(c)) => c,
        Some(EntityRef::Instance(i)) => ctx
            .doc
            .instance_def(i)
            .ok_or_else(|| unknown_entity(&p.id))?,
        _ => return Err(unknown_entity(&p.id)),
    };
    let v = |c: [f64; 3]| kernel::Vec3::new(c[0], c[1], c[2]);
    let origin = kernel::Point3::new(p.origin[0], p.origin[1], p.origin[2]);
    ctx.doc
        .rebase_definition(component, origin, v(p.x), v(p.y))?;
    let instances_updated = ctx.doc.instances_of(component).len();
    let resolver = ctx.resolver();
    let public = resolver
        .public_of(ctx.doc, &EntityRef::Component(component))
        .ok_or_else(|| CmdError::Internal("a rebased definition has no public id".into()))?;
    Ok(serde_json::json!({ "component": public, "instances_updated": instances_updated }))
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FlipParams {
    instance: String,
    axis: FlipAxis,
}

#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum FlipAxis {
    X,
    Y,
    Z,
}

/// `hew.component.flip_instance`: `Document::flip_instance` on one world
/// instance. A definition-owned (nested) instance refuses `unknown_entity`,
/// as every world-only instance command does.
fn component_flip_instance(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let spelled = targets::spelled(params, "instance")?;
    let params = &*spelled;
    let p: FlipParams =
        serde_json::from_value(params.clone()).map_err(|e| CmdError::Params(e.to_string()))?;
    let Some(EntityRef::Instance(instance)) = ctx.resolver().resolve(&p.instance) else {
        return Err(unknown_entity(&p.instance));
    };
    if !ctx.doc.instance_is_world(instance) {
        return Err(unknown_entity(&p.instance));
    }
    let axis = match p.axis {
        FlipAxis::X => kernel::Axis::X,
        FlipAxis::Y => kernel::Axis::Y,
        FlipAxis::Z => kernel::Axis::Z,
    };
    ctx.doc.flip_instance(instance, axis)?;
    let pose = ctx
        .doc
        .instance_pose(instance)
        .ok_or_else(|| CmdError::Internal("a flipped instance has no pose".into()))?;
    Ok(serde_json::json!({
        "instance": p.instance,
        "pose": pose.to_affine(),
        "mirrored": pose.determinant() < 0.0,
    }))
}

// --------------------------------------------------------------- context

fn context_enter(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    let p: IdParams =
        serde_json::from_value(params.clone()).map_err(|e| CmdError::Params(e.to_string()))?;
    match ctx.resolver().resolve(&p.id) {
        Some(EntityRef::Group(g)) => {
            ctx.doc.open_group_session(g)?;
        }
        Some(EntityRef::Instance(i)) => {
            ctx.doc.open_explode_session(i)?;
        }
        _ => return Err(unknown_entity(&p.id)),
    }
    Ok(serde_json::json!({}))
}

fn context_exit(ctx: &mut Ctx, params: &Value) -> Result<Value, CmdError> {
    #[derive(Debug, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct ExitParams {}
    let _: ExitParams =
        serde_json::from_value(params.clone()).map_err(|e| CmdError::Params(e.to_string()))?;
    ctx.doc.close_innermost_session()?;
    Ok(serde_json::json!({}))
}
