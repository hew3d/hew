// GENERATED from crates/api registry — do not edit; regenerate with:
//   REGENERATE_API_ARTIFACTS=1 cargo test -p api --test generate_artifacts
//
// A typed client over a caller-supplied transport for the Hew API
// (docs/agents/HEW_API.md — the normative reference; §9 is this file's
// contract). Every `Params`/`Result` pair and every method below is
// derived mechanically from the command registry in `crates/api`,
// which is their single source of truth — this file has no
// hand-maintained copy of a command's shape.

/** One JSON-RPC 2.0 request frame (docs/agents/HEW_API.md §4.1). `params` is
 * always a single object, never positional. */
export interface JsonRpcRequest {
  jsonrpc: '2.0'
  id: number | string
  method: string
  params?: unknown
  /** The one document this request addresses (§4.2): an id, path, label, or title. */
  document?: string
}

/** One JSON-RPC 2.0 response frame: exactly one of `result` / `error`
 * is present (§4.1). */
export interface JsonRpcResponse {
  jsonrpc: '2.0'
  id: number | string | null
  result?: unknown
  error?: JsonRpcErrorObject
}

/** A JSON-RPC 2.0 error object (§4.4). */
export interface JsonRpcErrorObject {
  code: number
  message: string
  data?: unknown
}

/** The transport this client dispatches every envelope through — an
 * in-process call, the desktop app's local socket, or `hew-cli`'s
 * stdio MCP adapter all satisfy this one shape (docs/agents/HEW_API.md
 * §11). The client owns request framing (`id` assignment) and
 * result/error unwrapping; the transport owns only the wire. */
export interface HewTransport {
  dispatch(request: JsonRpcRequest): Promise<JsonRpcResponse>
}

/** The protocol's error-code inventory (§4.4). Additive only (§9). */
export const HewErrorCode = {
  PARSE_ERROR: -32700,
  METHOD_NOT_FOUND: -32601,
  INVALID_PARAMS: -32602,
  REFUSED: -32000,
  NOT_PERMITTED: -32001,
  NO_DOCUMENT: -32002,
  INTERNAL_FAULT: -32003,
  NOT_READY: -32004,
} as const

export type HewErrorCode = (typeof HewErrorCode)[keyof typeof HewErrorCode]

/** The canonical `error.data` shape of a refusal (`code ===
 * HewErrorCode.REFUSED`) — §4.4: always all five fields, whether the
 * envelope was a transaction or a plain request. */
export interface HewRefusal {
  refusal: string
  failed_index: number
  failed_method: string
  detail: unknown
  explanation: string
}

/** Thrown by every generated method when the dispatcher answers an
 * error frame. `refusal` is populated (typed as {@link HewRefusal})
 * exactly when `code === HewErrorCode.REFUSED`; other codes are
 * protocol errors or internal faults (§4.4) and carry `data` as-is,
 * if any. */
export class HewApiError extends Error {
  readonly code: number
  readonly data: unknown
  readonly refusal: HewRefusal | undefined

  constructor(error: JsonRpcErrorObject) {
    super(error.message)
    this.name = 'HewApiError'
    this.code = error.code
    this.data = error.data
    this.refusal = error.code === HewErrorCode.REFUSED ? (error.data as HewRefusal) : undefined
  }
}

/** A command whose registry schema is still the scaffold placeholder
 * (an untightened `{"type": "object"}` — docs/agents/HEW_API.md §14's
 * burn-down posture) falls back to this rather than a fabricated
 * shape. */
export type UnspecifiedShape = Record<string, unknown>

/**
 * `hew.array.path` (v1) — Copy nodes along a sketch curve or face loop, with an optional scale ramp.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: amount_out_of_range, path_too_short_for_count, array_count_too_large, empty_path, unknown_path_edge, path_branches, path_disconnected, path_segment_too_short, empty_selection, duplicate_member, unknown_object, unknown_group, unknown_instance, unknown_face, unknown_entity, locator_missed, ambiguous_locator, reflection, unimplemented, singular, locked_node, newer_node
 * Preview: Array along Path (`path-array`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface ArrayPathParams {
  /** turn copies to follow the path tangent (default true) */
  align?: boolean
  /** total instances including the original */
  count: number
  /** The same as `nodes`; give one of the two, not both. */
  id?: string
  /** The same as `nodes`; give one of the two, not both. */
  ids?: string[]
  /** ids of the objects, groups or instances to copy */
  nodes?: string[]
  path: { curve: string } | { face: UnspecifiedShape } | { edges: unknown[] }
  /** uniform scale at the first and last copy, linear between; default 1 to 1 */
  scale?: { from: number; to: number }
}

export interface ArrayPathResult {
  node_ids: string[]
}

/**
 * `hew.attr.delete` (v1) — Delete one attribute key or a whole namespace.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, unknown_face, unknown_edge, not_a_solid_edge, locator_missed, ambiguous_locator, face_token_unknown, face_token_stale, unknown_occurrence, not_an_object, explode_session_scope, invalid_attr_name, reserved_attr_namespace, attr_namespace_not_granted, unknown_attr, unknown_object, unknown_group, unknown_instance, unknown_sketch, unknown_guide, unknown_material, unknown_component, unknown_tag, locked_node, newer_node
 */
export interface AttrDeleteParams {
  key?: string
  ns: string
  target: string | { face: UnspecifiedShape } | { edge: UnspecifiedShape }
}

export interface AttrDeleteResult {}

/**
 * `hew.attr.get` (v1) — Read a target's attribute dictionaries.
 * Tier: Required · Class: read-only · Served: kernel
 * Refusals: unknown_entity, unknown_face, unknown_edge, not_a_solid_edge, locator_missed, ambiguous_locator, face_token_unknown, face_token_stale, unknown_occurrence, not_an_object, explode_session_scope, unknown_object, unknown_group, unknown_instance, unknown_sketch, unknown_guide, unknown_material, unknown_component, unknown_tag
 */
export interface AttrGetParams {
  ns?: string
  target: string | { face: UnspecifiedShape } | { edge: UnspecifiedShape }
}

export type AttrGetResult = UnspecifiedShape

/**
 * `hew.attr.set` (v1) — Write one attribute key.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, unknown_face, unknown_edge, not_a_solid_edge, locator_missed, ambiguous_locator, face_token_unknown, face_token_stale, unknown_occurrence, not_an_object, explode_session_scope, invalid_attr_name, reserved_attr_namespace, attr_namespace_not_granted, non_finite_attr_value, attr_value_too_deep, unrepresentable_attr_value, unknown_object, unknown_group, unknown_instance, unknown_sketch, unknown_guide, unknown_material, unknown_component, unknown_tag, locked_node, newer_node
 */
export interface AttrSetParams {
  key: string
  ns: string
  target: string | { face: UnspecifiedShape } | { edge: UnspecifiedShape }
  /** any JSON, stored as sent; replaced only when the whole value is a $ref to an earlier command of the transaction */
  value: UnspecifiedShape
}

export interface AttrSetResult {}

/**
 * `hew.clipboard.read_text` (v1) — Read the clipboard's text, at most 1 MiB. Only right after the person acted in this plugin's menu item, button or window. Any caller but a running plugin is refused host_capability_missing.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, no_user_activation, clipboard_too_large, clipboard_unavailable, dry_run_host_command
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface ClipboardReadTextParams {}

export interface ClipboardReadTextResult {
  text: string
}

/**
 * `hew.clipboard.write_text` (v1) — Replace the clipboard's text, at most 1 MiB. The text travels beside the call, never in its params, so use the SDK's hew.clipboard.writeText(text). Any caller but a running plugin is refused host_capability_missing.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, clipboard_too_large, clipboard_unavailable, files_quota_exceeded, dry_run_host_command
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface ClipboardWriteTextParams {}

export interface ClipboardWriteTextResult {}

/**
 * `hew.component.create` (v1) — Fold a selection into a definition plus one instance, or into the definition alone with place false.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, empty_component, duplicate_member, nested_component_unsupported, unknown_object, unknown_group, unknown_instance, locked_node, newer_node
 */
export interface ComponentCreateParams {
  members: string[]
  place?: boolean
}

export interface ComponentCreateResult {
  component: string
  instance?: string
}

/**
 * `hew.component.explode` (v1) — Bake an instance into world geometry.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, unknown_instance, cannot_explode_reflected, face_not_flat, singular, locked_node, newer_node
 */
export interface ComponentExplodeParams {
  /** The same as `instance`; give one of the two, not both. */
  id?: string
  instance?: string
}

export interface ComponentExplodeResult {
  objects: string[]
}

/**
 * `hew.component.flip_instance` (v1) — Mirror one world instance across one of its definition's local axes.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, face_not_flat, locked_node, newer_node
 */
export interface ComponentFlipInstanceParams {
  /** the definition-local axis to mirror across (the plane normal to it, through the local origin) */
  axis: "x" | "y" | "z"
  /** The same as `instance`; give one of the two, not both. */
  id?: string
  /** a world instance ("ins_…") */
  instance?: string
}

export interface ComponentFlipInstanceResult {
  instance: string
  /** whether the new pose's determinant is negative */
  mirrored: boolean
  /** the new pose, row-major 3×4 */
  pose: number[]
}

/**
 * `hew.component.import_definition` (v1) — Turn a file (hew, skp, glb, gltf, stl, dae), given as bytes or by path, into one unplaced component definition, reusing the definition an earlier import of the same bytes made. Place it with hew.component.place.
 * Tier: Standard · Class: model-mutating · Served: host
 * Refusals: host_capability_missing, units_required, load_failed, unsupported_format, unsupported_for_definition, import_too_large, empty_group, explode_session_scope, component_expansion_exceeded
 */
export interface ComponentImportDefinitionParams {
  /** the file's bytes; give exactly one of bytes_base64 and path. One request's definition imports take at most 64 MiB of files and images together */
  bytes_base64?: string
  /** the file's format; a picture format is refused */
  format: "hew" | "skp" | "glb" | "gltf" | "stl" | "dae"
  /** COLLADA texture images by the uri the file uses: {bytes_base64, format: png|jpeg}; only with bytes_base64 */
  images?: UnspecifiedShape
  /** the definition's name when this import creates it (a later import of the same bytes keeps the first name); at most 128 bytes, no control characters; default "Imported" */
  name?: string
  /** the file to read, in place of bytes_base64; the pictures beside a .dae are read with it, and it counts toward the same 64 MiB */
  path?: string
  /** meters-per-source-unit hint; STL requires it, other formats ignore it */
  units?: "m" | "mm" | "cm" | "in"
}

export interface ComponentImportDefinitionResult {
  /** the definition's cmp_ id, ready for hew.component.place */
  definition: string
  report: { members: number; objects: number }
  /** true when an earlier import of the same bytes already made it; nothing changed */
  reused: boolean
}

/**
 * `hew.component.make_unique` (v1) — Give one placement its own private definition (through an occurrence path at any depth), with the old-to-new id map.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, unknown_occurrence, unknown_instance, unknown_component, explode_session_scope, locked_node, newer_node
 */
export interface ComponentMakeUniqueParams {
  /** true: every instance on the path is made unique in turn, so only the placement at the end diverges; false: only the last definition is forked, in place inside its owner, so every placement of the owners changes */
  cascade?: boolean
  /** also give every nested definition of the fork a private copy */
  deep?: boolean
  /** The same as `instance`; give one of the two, not both. */
  id?: string
  /** a world placement: the same as path [instance] */
  instance?: string
  /** instance ids, outermost first; the last is the placement to fork */
  path?: string[]
}

export interface ComponentMakeUniqueResult {
  /** the forked definition */
  component: string
  /** the placement at the end of the path after the call: the leaf itself for a one-element path, its divergent twin (a value in remap) for a deeper one */
  instance: string
  /** every id the call minted, keyed by the id it copies, over every kind (objects, groups, instances, definitions); only new ids are values */
  remap: UnspecifiedShape
}

/**
 * `hew.component.place` (v1) — Place an instance of a definition at a pose.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, unknown_component, singular, face_not_flat
 */
export interface ComponentPlaceParams {
  component: string
  /** {"translation": [x, y, z]} and no other key, or 12 row-major affine numbers to rotate or scale too; default the identity */
  pose?: UnspecifiedShape
}

export interface ComponentPlaceResult {
  instance: string
}

/**
 * `hew.component.promote` (v1) — Make a set of linked copies a named component: removes its linked mark and names its definition.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, not_linked, locked_node, newer_node
 */
export interface ComponentPromoteParams {
  /** the linked set's definition (cmp_) */
  component: string
  /** the component's name: not blank, at most 128 bytes, no control characters */
  name: string
}

export interface ComponentPromoteResult {
  component: string
}

/**
 * `hew.component.rebase` (v1) — Re-express a definition in a new frame; every placement is compensated, so nothing moves on screen.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, invalid_frame, rebase_during_session, face_not_flat, singular, locked_node, newer_node
 */
export interface ComponentRebaseParams {
  /** a definition ("cmp_…"), or an instance ("ins_…") meaning its definition */
  id: string
  /** the new origin, in the definition's current local coordinates */
  origin: [number, number, number]
  /** the new x axis, unit length, in the definition's current local coordinates */
  x: [number, number, number]
  /** the new y axis, unit length and perpendicular to x; z is x × y */
  y: [number, number, number]
}

export interface ComponentRebaseResult {
  component: string
  /** how many instances place the definition, world or nested in another definition; each pose was compensated */
  instances_updated: number
}

/**
 * `hew.compute.boolean` (v1) — Union, subtract, or intersect two solids without touching the document; answers the result's measure, mesh, topology, or shell count.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: unknown_entity, unknown_occurrence, not_an_object, mirrored_pose, compute_busy, compute_too_large, mesh_too_large, face_not_flat, operand_not_solid, degenerate_contact, operand_face_not_flat, arrangement_failed, result_too_thin, nothing_removed, singular_transform
 */
export interface ComputeBooleanParams {
  /** SolidSpec: {id|path, pose?} (exactly one object), {prism: {plane, loops, distance}} (first loop outer, the rest holes), or {box: {min, max, pose?}} */
  a: { id: string; pose?: number[] } | { path: string[]; pose?: number[] } | { prism: { distance: number; loops: [number, number, number][][]; plane: { normal: [number, number, number]; origin: [number, number, number] } } } | { box: { max: [number, number, number]; min: [number, number, number]; pose?: number[] } }
  /** SolidSpec: {id|path, pose?} (exactly one object), {prism: {plane, loops, distance}} (first loop outer, the rest holes), or {box: {min, max, pose?}} */
  b: { id: string; pose?: number[] } | { path: string[]; pose?: number[] } | { prism: { distance: number; loops: [number, number, number][][]; plane: { normal: [number, number, number]; origin: [number, number, number] } } } | { box: { max: [number, number, number]; min: [number, number, number]; pose?: number[] } }
  op: "union" | "subtract" | "intersect"
  /** the result blocks to answer; defaults to ["measure"] */
  want?: ("mesh" | "topology" | "measure" | "shells")[]
}

export interface ComputeBooleanResult {
  measure?: { area: number; bbox: unknown | null; volume: number | null }
  mesh?: { face_indices_base64: string; indices_base64: string; normals_base64: string; parts: ({ face_index_base: number; id: string | null; index_base: number; index_count: number })[]; positions_base64: string; triangle_count: number; vertex_count: number }
  /** connected pieces in the result */
  shells?: number
  /** false when nothing is left (no other block then) */
  solid: boolean
  /** present only when the boolean's cut left faces narrower than feature_min (0.1 µm): it merged them into their neighbors, moving no point farther than twice feature_min, or kept them when merging could not give a valid solid. Several booleans in one command sum */
  tidied?: { faces_split: number; feature_min: number; max_move: number; points_moved: number; sites: [number, number, number][]; sites_total: number; slivers_kept: number; slivers_merged: number }
  topology?: { edges: UnspecifiedShape[]; faces: UnspecifiedShape[]; object: string | null; vertices: [number, number, number][] }
}

/**
 * `hew.compute.measure` (v1) — Volume, surface area, bounding box, and centroid of a solid.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: unknown_entity, unknown_occurrence, not_an_object, mirrored_pose, compute_busy, compute_too_large, face_not_flat
 */
export interface ComputeMeasureParams {
  /** SolidSpec: {id|path, pose?} (exactly one object), {prism: {plane, loops, distance}} (first loop outer, the rest holes), or {box: {min, max, pose?}} */
  solid: { id: string; pose?: number[] } | { path: string[]; pose?: number[] } | { prism: { distance: number; loops: [number, number, number][][]; plane: { normal: [number, number, number]; origin: [number, number, number] } } } | { box: { max: [number, number, number]; min: [number, number, number]; pose?: number[] } }
}

export interface ComputeMeasureResult {
  /** square meters, holes subtracted */
  area: number
  bbox: unknown | null
  /** the volume centroid; null for an object that is not watertight */
  centroid: unknown | null
  /** cubic meters; null for an object that is not watertight */
  volume: number | null
}

/**
 * `hew.compute.offset` (v1) — Offset closed 2D loops outward or inward by a distance.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: offset_too_small, offset_collapsed, compute_busy
 */
export interface ComputeOffsetParams {
  /** positive grows the material, negative shrinks it */
  distance: number
  /** miter (the default); round is reserved and not available yet */
  join?: "miter" | "round"
  /** closed 2D loops, the first the outer boundary, the rest holes, in either winding */
  loops: [number, number][][]
}

export interface ComputeOffsetResult {
  loops: ({ edges: ({ a: [number, number]; b: [number, number]; kind: UnspecifiedShape } | { ccw: boolean; center: [number, number]; end: [number, number]; kind: UnspecifiedShape; radius: number; start: [number, number] } | { center: [number, number]; kind: UnspecifiedShape; radius: number })[]; outer: boolean })[]
}

/**
 * `hew.compute.outline` (v1) — A part's outline in a frame's xy plane: its largest face, or its silhouette, with arcs and circles kept analytic.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: unknown_entity, unknown_occurrence, invalid_frame, no_part_frame, compute_busy, compute_too_large, too_many_occurrences
 */
export interface ComputeOutlineParams {
  /** "part" (the default: hew.query.part_frame's frame) or {origin, x, y, z}, orthonormal and right-handed */
  frame?: "part" | { origin: [number, number, number]; x: [number, number, number]; y: [number, number, number]; z: [number, number, number] }
  /** a world node's public id */
  id?: string
  path?: string[]
  /** largest_face: the loops of the part's largest face; projection: the silhouette seen along the frame's z */
  which: "largest_face" | "projection"
}

export interface ComputeOutlineResult {
  loops: ({ edges: ({ a: [number, number]; b: [number, number]; kind: UnspecifiedShape } | { ccw: boolean; center: [number, number]; end: [number, number]; kind: UnspecifiedShape; radius: number; start: [number, number] } | { center: [number, number]; kind: UnspecifiedShape; radius: number })[]; outer: boolean })[]
}

/**
 * `hew.compute.project` (v1) — A single part's flat drawing on a plane, its faces grouped by depth into layers (not available yet).
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: unimplemented
 */
export interface ComputeProjectParams {
  /** world coordinates */
  plane: { normal: [number, number, number]; origin: [number, number, number] }
  /** SolidSpec: {id|path, pose?} (exactly one object), {prism: {plane, loops, distance}} (first loop outer, the rest holes), or {box: {min, max, pose?}} */
  solid: { id: string; pose?: number[] } | { path: string[]; pose?: number[] } | { prism: { distance: number; loops: [number, number, number][][]; plane: { normal: [number, number, number]; origin: [number, number, number] } } } | { box: { max: [number, number, number]; min: [number, number, number]; pose?: number[] } }
  want?: ("outline" | "layers")[]
}

export interface ComputeProjectResult {
  layers?: { depth: number; loops: { edges: { a?: [number, number]; b?: [number, number]; kind?: string }[]; outer: boolean }[] }[]
  outline?: { edges: { a?: [number, number]; b?: [number, number]; kind?: string }[]; outer: boolean }[]
}

/**
 * `hew.compute.shells` (v1) — Split a solid into its connected pieces without touching the document.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: unknown_entity, unknown_occurrence, not_an_object, mirrored_pose, compute_busy, compute_too_large, mesh_too_large, face_not_flat
 */
export interface ComputeShellsParams {
  /** SolidSpec: {id|path, pose?} (exactly one object), {prism: {plane, loops, distance}} (first loop outer, the rest holes), or {box: {min, max, pose?}} */
  solid: { id: string; pose?: number[] } | { path: string[]; pose?: number[] } | { prism: { distance: number; loops: [number, number, number][][]; plane: { normal: [number, number, number]; origin: [number, number, number] } } } | { box: { max: [number, number, number]; min: [number, number, number]; pose?: number[] } }
  /** answer each piece's mesh too; defaults to false */
  want_mesh?: boolean
}

export interface ComputeShellsResult {
  count: number
  shells: ({ measure: { area: number; bbox: unknown | null; volume: number | null }; mesh?: { face_indices_base64: string; indices_base64: string; normals_base64: string; parts: ({ face_index_base: number; id: string | null; index_base: number; index_count: number })[]; positions_base64: string; triangle_count: number; vertex_count: number } })[]
}

/**
 * `hew.compute.slice` (v1) — Cut a solid by a plane without touching the document; answers both pieces.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: unknown_entity, unknown_occurrence, not_an_object, mirrored_pose, compute_busy, compute_too_large, mesh_too_large, face_not_flat, not_solid, plane_misses_solid, degenerate
 */
export interface ComputeSliceParams {
  /** world coordinates */
  plane: { normal: [number, number, number]; origin: [number, number, number] }
  /** SolidSpec: {id|path, pose?} (exactly one object), {prism: {plane, loops, distance}} (first loop outer, the rest holes), or {box: {min, max, pose?}} */
  solid: { id: string; pose?: number[] } | { path: string[]; pose?: number[] } | { prism: { distance: number; loops: [number, number, number][][]; plane: { normal: [number, number, number]; origin: [number, number, number] } } } | { box: { max: [number, number, number]; min: [number, number, number]; pose?: number[] } }
  /** the result blocks to answer; defaults to ["measure"] */
  want?: ("mesh" | "topology" | "measure" | "shells")[]
}

export interface ComputeSliceResult {
  negative: { measure?: { area: number; bbox: unknown | null; volume: number | null }; mesh?: { face_indices_base64: string; indices_base64: string; normals_base64: string; parts: ({ face_index_base: number; id: string | null; index_base: number; index_count: number })[]; positions_base64: string; triangle_count: number; vertex_count: number }; shells?: number; topology?: { edges: UnspecifiedShape[]; faces: UnspecifiedShape[]; object: string | null; vertices: [number, number, number][] } }
  positive: { measure?: { area: number; bbox: unknown | null; volume: number | null }; mesh?: { face_indices_base64: string; indices_base64: string; normals_base64: string; parts: ({ face_index_base: number; id: string | null; index_base: number; index_count: number })[]; positions_base64: string; triangle_count: number; vertex_count: number }; shells?: number; topology?: { edges: UnspecifiedShape[]; faces: UnspecifiedShape[]; object: string | null; vertices: [number, number, number][] } }
  /** present only when the boolean's cut left faces narrower than feature_min (0.1 µm): it merged them into their neighbors, moving no point farther than twice feature_min, or kept them when merging could not give a valid solid. Several booleans in one command sum */
  tidied?: { faces_split: number; feature_min: number; max_move: number; points_moved: number; sites: [number, number, number][]; sites_total: number; slivers_kept: number; slivers_merged: number }
}

/**
 * `hew.compute.stretch` (v1) — Preview a section stretch of parts along one axis of a frame (not available yet).
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: unimplemented
 */
export interface ComputeStretchParams {
  axis: 0 | 1 | 2
  cutters?: number[] | { positions: number[] }
  dimension?: number
  distance?: number
  frame?: "active" | "context" | "entity" | { origin: [number, number, number]; x: [number, number, number]; y: [number, number, number]; z: [number, number, number] }
  mode?: "end" | "centered" | { interior: number }
  paths: (string | { path: string[] })[]
}

export interface ComputeStretchResult {
  applied?: number
  cutters?: number[]
  max_compression?: number
}

/**
 * `hew.context.enter` (v1) — Open a group/component editing frame (transaction-balanced only).
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, explode_session_open, explode_session_nested_group, explode_session_pose_unsupported, explode_session_grouped_instance, unknown_group, unknown_instance, face_not_flat, locked_node, newer_node
 */
export interface ContextEnterParams {
  id: string
}

export interface ContextEnterResult {}

/**
 * `hew.context.exit` (v1) — Close the innermost frame this envelope opened.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: explode_session_not_open, face_not_flat
 */
export interface ContextExitParams {}

export interface ContextExitResult {}

/**
 * `hew.doc.attach` (v1) — Bind this connection to one open document, named by `document` (id, path, label, or title; see hew.meta.documents). With no `document`, the connection's current document.
 * Tier: Required · Class: solitary · Served: kernel
 * Refusals: unknown_document, ambiguous_document, document_not_granted
 */
export interface DocAttachParams {
  /** a document id (doc_N), or its exact path, label, or title when unambiguous */
  document?: string
}

export interface DocAttachResult {
  document?: { attached?: boolean; dirty: boolean; document_id: string | null; front?: boolean; id: string; label?: string; path: string | null; title: string }
}

/**
 * `hew.doc.close` (v1) — Close an open document window (the attached one, or the named `document`). Refuses unsaved changes unless `discard` is set.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, unknown_document, ambiguous_document, unsaved_changes, last_document, dry_run_host_command, document_busy
 */
export interface DocCloseParams {
  /** close even with unsaved changes (they are lost); default false */
  discard?: boolean
  document?: string
}

export interface DocCloseResult {
  closed?: { attached?: boolean; dirty: boolean; document_id: string | null; front?: boolean; id: string; label?: string; path: string | null; title: string }
}

/**
 * `hew.doc.export` (v1) — Export the attached document — STL, 3MF, glTF/GLB, USDZ (solids only), or a SketchUp .skp ("skp", SketchUp 2026's format, or SketchUp 2027's when the model holds something only 2027 saves; "skp2027" down to "skp2013", "skp8" down to "skp3" for that version's own file) — bytes base64, or a path on hosts with filesystem access.
 * Tier: Required · Class: solitary · Served: host
 * Refusals: export_failed, host_capability_missing, nothing_to_export, save_failed, unknown_entity, unknown_occurrence, too_many_occurrences
 * Preview parameters: cages, from Smooth (`smooth`). A production build refuses them `preview_only`.
 */
export interface DocExportParams {
  /** Mesh formats: export smoothed objects' cages instead of their Smooth surfaces. */
  cages?: boolean
  /** Deprecated: name the version instead. With format "skp", true writes "skp2026" (see hew.doc.save). A SketchUp 2021 to 2027 format takes it with no effect. Refused for any other format. */
  compat?: boolean
  /** "gltf" is an alias for "glb" — every host that implements one implements both. "skp" is SketchUp 2026's format, or SketchUp 2027's when the model holds something only 2027 saves; "skp2027" down to "skp2013" and "skp8" down to "skp3" are that version's own file; exporting never changes the document's own file */
  format: "stl" | "3mf" | "glb" | "gltf" | "usdz" | "skp" | "skp2027" | "skp2026" | "skp2025" | "skp2024" | "skp2023" | "skp2022" | "skp2021" | "skp2020" | "skp2019" | "skp2018" | "skp2017" | "skp2016" | "skp2015" | "skp2014" | "skp2013" | "skp8" | "skp7" | "skp6" | "skp5" | "skp4" | "skp3"
  path?: string
  segments_per_turn?: number
  /** draw only these: node ids, occurrence locators {path}, or a definition's cmp_ id (its leaves at the identity pose) */
  selection?: (string | { path: string[] })[]
  /** SketchUp formats only: the display units the file opens in (hew.view.units's formats). Absent: the host's display units (the app's preference live; meters headless). */
  units?: "m" | "cm" | "mm" | "arch" | "frac_in" | "dec_in"
}

export interface DocExportResult {
  bytes_base64?: string
  format: string
  /** present when a mesh format left open objects out, since these files hold closed solids only */
  omitted_objects?: { id: string; name?: string; placements: number }[]
  /** present for a .skp: what the file could not hold exactly */
  simplified?: string[]
  /** present for a .skp: what the chosen SketchUp version left out, one entry per kind, naming versions as "SketchUp 2014" */
  writer_notes?: string[]
}

/**
 * `hew.doc.focus` (v1) — Raise a document's window to the front. Every other command leaves the user's focus alone; this is the explicit opt-in.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, unknown_document, ambiguous_document, dry_run_host_command
 */
export interface DocFocusParams {
  document?: string
}

export interface DocFocusResult {
  document?: { attached?: boolean; dirty: boolean; document_id: string | null; front?: boolean; id: string; label?: string; path: string | null; title: string }
}

/**
 * `hew.doc.health` (v1) — Model health: every open object (world or component member) with its verdict, open rims and seam family, and counts by kind.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: unknown_entity
 */
export interface DocHealthParams {
  /** The same as `objects`; give one of the two, not both. */
  id?: string
  /** The same as `objects`; give one of the two, not both. */
  ids?: string[]
  /** obj_ ids to diagnose; omitted = every live object, component members included */
  objects?: string[]
}

export interface DocHealthResult {
  /** objects, solids, flat_sheets, bent_sheets, cappable, holes, mixed, non_manifold, seam_families */
  counts: UnspecifiedShape
  /** objects an importer split from one shape, joined by shared rims */
  families: { members?: string[]; shared_rims?: number }[]
  /** one per open (non-solid) object; a component member is one row however often it is placed */
  rows: ({ accepted: boolean; branching_vertices?: number; definition?: string | null; definition_name?: string | null; degenerate_faces?: number; faces?: number; family?: number | null; instances?: string[]; islands?: number; name?: string | null; object: string; placements: number; rims: ({ cappable?: boolean; closed?: boolean; edges?: number; extent?: number; perimeter?: number; planar?: boolean; role?: "outer" | "hole"; shared?: boolean; sheet_edge?: boolean })[]; verdict: { holes?: number; kind: "flat_sheet" | "bent_sheet" | "cappable" | "holes" | "mixed" | "non_manifold"; planar?: number; warped?: number } })[]
}

/**
 * `hew.doc.import` (v1) — Merge a foreign-format file (STL, glTF/GLB, COLLADA, SketchUp) into the attached document through the shared healing pipeline, or place a PNG/JPEG picture (a component holding one face painted with it, at origin/u/v, width meters wide). Additive: existing geometry is untouched.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, units_required, load_failed, unsupported_format
 */
export interface DocImportParams {
  /** the file's bytes, for a host with no filesystem (the desktop app); `path` then only names the file. hew-cli supplies this for you */
  bytes_base64?: string
  /** COLLADA texture images by the uri the file uses: {bytes_base64, format: png|jpeg} */
  images?: UnspecifiedShape
  /** a picture's (.png/.jpg/.jpeg) lower-left corner, meters; default [0,0,0] */
  origin?: [number, number, number]
  path: string
  /** a picture's width direction; default [1,0,0] */
  u?: [number, number, number]
  units?: "m" | "mm" | "cm" | "in"
  /** toward a picture's top (not parallel to u); default [0,1,0] */
  v?: [number, number, number]
  /** a picture's width in meters (its height follows from its proportions); default 1 */
  width?: number
}

export interface DocImportResult {
  report: UnspecifiedShape
}

/**
 * `hew.doc.new` (v1) — Create a fresh document. The desktop app opens it in a new window — behind the user's current one unless `focus` says otherwise — and attaches the connection to it; headless hosts replace the working document.
 * Tier: Required · Class: solitary · Served: host
 * Refusals: host_capability_missing, window_not_ready, dry_run_host_command, document_busy
 */
export interface DocNewParams {
  /** where the new window goes; background (the default) never takes the user's focus */
  focus?: "background" | "front"
  /** a name to find the document by later, resolvable by hew.doc.attach and listed by hew.meta.documents */
  label?: string
}

export interface DocNewResult {
  document?: { attached?: boolean; dirty: boolean; document_id: string | null; front?: boolean; id: string; label?: string; path: string | null; title: string }
}

/**
 * `hew.doc.open` (v1) — Open a .hew or SketchUp .skp document. The desktop app opens it in a new window (or attaches to the window that already has that file open), behind the user's current window unless `focus` says otherwise; headless hosts replace the working document.
 * Tier: Required · Class: solitary · Served: host
 * Refusals: host_capability_missing, load_failed, open_input_limit, window_not_ready, dry_run_host_command, document_busy
 */
export interface DocOpenParams {
  /** where the new window goes; background (the default) never takes the user's focus */
  focus?: "background" | "front"
  /** a name to find the document by later, resolvable by hew.doc.attach and listed by hew.meta.documents */
  label?: string
  /** a .hew file, or a SketchUp .skp file when the extension is .skp; a later hew.doc.save with no format writes the same SketchUp version back */
  path: string
}

export interface DocOpenResult {
  /** the file was already open in a window; the connection was attached to it instead of opening a second copy */
  already_open?: boolean
  document?: { attached?: boolean; dirty: boolean; document_id: string | null; front?: boolean; id: string; label?: string; path: string | null; title: string }
  /** what the load changed to open the file; always present, both counts 0 for a clean file and for a file saved after such a load */
  load_notes: { groups_untangled: number; items_in_two_groups: number }
  /** present only when the file holds data from a newer Hew than this build understands (see hew.query.scene); an ordinary file's reply has no such key */
  newer_data?: UnspecifiedShape
}

/**
 * `hew.doc.purge_unused` (v1) — Delete every unused material and component definition, as one undo entry.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: none.
 */
export interface DocPurgeUnusedParams {}

export interface DocPurgeUnusedResult {
  definitions: number
  materials: number
}

/**
 * `hew.doc.revert` (v1) — Revert to Saved: re-read the document's saved file in place, discarding every change since the last save. The undo and redo history is cleared and the document reads clean. Refuses `nothing_to_revert` when the document has no saved file or has no changes since the last save. There is no confirmation step: the caller is deliberate.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, load_failed, nothing_to_revert, unknown_document, ambiguous_document, dry_run_host_command, document_busy
 */
export interface DocRevertParams {
  document?: string
}

export interface DocRevertResult {}

/**
 * `hew.doc.save` (v1) — Save the attached document (Save / Save As) as .hew or SketchUp .skp: the file is written, the unsaved mark cleared, and the document bound to it. `copy` writes a copy without any of that. With no `path` it re-saves in place; a document with no file yet, in a host that cannot ask where, hands the bytes back instead.
 * Tier: Required · Class: solitary · Served: host
 * Refusals: file_open_elsewhere, format_mismatch, host_capability_missing, path_required, save_failed, dry_run_host_command, document_busy
 */
export interface DocSaveParams {
  /** Deprecated: name the version instead. Where the format is "skp", true writes "skp2026" (SketchUp 2026's own file, leaving out what only SketchUp 2027 holds, each kind itemised in `writer_notes`) and the document is bound to it. A SketchUp 2021 to 2027 format takes it with no effect. Refused for "hew" and for SketchUp 2020 and older. */
  compat?: boolean
  /** write a copy to `path` — the document is not rebound to it and keeps its unsaved mark; requires `path` */
  copy?: boolean
  /** "skp" is SketchUp 2026's format, or SketchUp 2027's when the model holds something only 2027 saves; "skp2027" down to "skp2013" and "skp8" down to "skp3" are that version's own file (SketchUp opens a file of its own version or later). Absent: a .skp path writes the working file's own SketchUp version back (a document that did not come from a .skp takes "skp"), any other path writes .hew, and no path uses the working file's own format. A format that contradicts the path's extension is refused (format_mismatch). */
  format?: "hew" | "skp" | "skp2027" | "skp2026" | "skp2025" | "skp2024" | "skp2023" | "skp2022" | "skp2021" | "skp2020" | "skp2019" | "skp2018" | "skp2017" | "skp2016" | "skp2015" | "skp2014" | "skp2013" | "skp8" | "skp7" | "skp6" | "skp5" | "skp4" | "skp3"
  path?: string
  /** hand the document's bytes back and write nothing: no file, no binding, no saved mark; takes no `path` */
  return_bytes?: boolean
  /** The display units a SketchUp file opens in (hew.view.units's formats), a save back over a .skp included. Absent: a save back keeps the file's own units and a new file takes the host's display units (the app's preference live; meters headless). A .hew ignores it. */
  units?: "m" | "cm" | "mm" | "arch" | "frac_in" | "dec_in"
}

export interface DocSaveResult {
  bytes_base64?: string
  /** the format the document was saved in */
  format?: "hew" | "skp" | "skp2027" | "skp2026" | "skp2025" | "skp2024" | "skp2023" | "skp2022" | "skp2021" | "skp2020" | "skp2019" | "skp2018" | "skp2017" | "skp2016" | "skp2015" | "skp2014" | "skp2013" | "skp8" | "skp7" | "skp6" | "skp5" | "skp4" | "skp3"
  /** present for a .skp: what the file could not hold exactly */
  simplified?: string[]
  /** present for a .skp: what the chosen SketchUp version left out, one entry per kind, naming versions as "SketchUp 2014" */
  writer_notes?: string[]
}

/**
 * `hew.doc.transact` (v1) — Execute commands in order, atomically, as one labeled undo entry.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: ref_resolution_failed, generation_moved, dry_run_host_command, compute_busy
 */
export interface DocTransactParams {
  /** merge into the top undo entry when it was committed under the same key by a connection with this connection's identity (docs/agents/HEW_API.md §6.5) */
  coalesce?: string
  commands: { as?: string; method: string; params?: UnspecifiedShape }[]
  /** rehearse: run the envelope on a copy of the document and answer what a commit would, changing nothing (docs/agents/HEW_API.md §6.6); needs only read permissions; no coalesce */
  dry_run?: boolean
  /** refuse with generation_moved, before any command runs, unless the document's history generation is this value (docs/agents/HEW_API.md §6.5) */
  expect_generation?: number
  label?: string
}

export interface DocTransactResult {
  /** true on a rehearsal's answer */
  dry_run?: boolean
  label: string
  results: unknown[]
}

/**
 * `hew.entity.delete` (v1) — Delete an entity.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, unknown_object, unknown_group, unknown_instance, unknown_sketch, unknown_guide, unknown_edge, unknown_material, unknown_component, definition_nested_in_definition, explode_session_scope, locked_node, newer_node
 */
export interface EntityDeleteParams {
  /** any public id; a sketch edge id ("edg_…") erases just that one edge — the eraser's own kernel path (Sketch::remove_edge) — as one undo entry, rather than the whole sketch */
  id?: string
  /** A list of ids, each acted on in order, all or nothing; give `id` or `ids`, not both. */
  ids?: string[]
}

export interface EntityDeleteResult {}

/**
 * `hew.entity.flip` (v1) — Mirror a selection across a plane (Flip Along an axis through its center, the origin, or a point; or a given plane), in place or as one mirrored copy that links by default.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, sketch_copy_unsupported, empty_selection, duplicate_member, unknown_object, unknown_group, unknown_instance, unknown_sketch, unknown_occurrence, unknown_component, explode_session_scope, component_expansion_exceeded, too_many_occurrences, singular, degenerate_axis, degenerate_texture_frame, face_not_flat, locked_node, newer_node
 */
export interface EntityFlipParams {
  /** where an axis plane passes: center (the default, the selection's world bounding-box center), origin, or a point */
  about?: "center" | "origin" | [number, number, number]
  /** the mirror plane's world normal (SketchUp's Flip Along); exactly one of axis and plane */
  axis?: "x" | "y" | "z"
  /** one mirrored copy instead of flipping in place; a linked copy is another placement at a mirrored pose */
  copy?: { linked?: boolean }
  /** The same as `ids`; give one of the two, not both. */
  id?: string | { path: string[] }
  /** world node and sketch ids, or occurrence locators {path: [instance, …, member]} that all reach members of one definition by the same path (the gesture is world space; every placement of the definition follows). One call is one scope: a mix refuses -32602 */
  ids?: (string | { path: string[] })[]
  /** the mirror plane in world coordinates; takes no about */
  plane?: { normal: [number, number, number]; point: UnspecifiedShape }
}

export interface EntityFlipResult {
  /** with copy: the mirrored copies (placements for a linked copy) */
  ids?: string[]
  /** present whenever copy was given: each object or group the copy wrapped as a linked set (it keeps its id, now inside definition, placed by instance in its old spot); empty for linked: false or when every root already was a placement */
  linked?: { definition: string; instance: string; source: string }[]
}

/**
 * `hew.entity.lock` (v1) — Lock objects, groups, and component copies so nothing about them changes until they are unlocked; locking one copy of a component or linked set locks every copy.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, not_a_node, unknown_object, unknown_group, unknown_instance, unknown_component, explode_session_scope
 */
export interface EntityLockParams {
  /** The same as `targets`; give one of the two, not both. */
  id?: string
  /** The same as `targets`; give one of the two, not both. */
  ids?: string[]
  /** objects ("obj_…"), groups ("grp_…"), and component instances ("ins_…"); an instance stands for its definition, so every copy of it changes together */
  targets?: string[]
}

export interface EntityLockResult {
  /** how many objects, groups, and shapes changed state; 0 when all were already as asked (and no undo entry was made) */
  changed: number
}

/**
 * `hew.entity.move` (v1) — Translate (with copy/array forms) by vector or from→to points; ids may be paths to members of one definition, moved in world terms with every placement following.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, mixed_selection_unsupported, sketch_copy_unsupported, array_count_too_large, empty_selection, duplicate_member, unknown_object, unknown_group, unknown_instance, unknown_sketch, unknown_occurrence, unknown_component, explode_session_scope, component_expansion_exceeded, face_not_flat, singular, locked_node, newer_node
 */
export interface EntityMoveParams {
  copy?: { count?: number; grid?: { count: number; step: [number, number, number] }[]; linked?: boolean }
  from?: UnspecifiedShape
  /** The same as `ids`; give one of the two, not both. */
  id?: string | { path: string[] }
  /** world node and sketch ids, or occurrence locators {path: [instance, …, member]} that all reach members of one definition by the same path (the gesture is world space; every placement of the definition follows). One call is one scope: a mix refuses -32602 */
  ids?: (string | { path: string[] })[]
  to?: UnspecifiedShape
  translation?: [number, number, number]
}

export interface EntityMoveResult {
  /** the copies, placement-major, each placement's block in ids order; a linked copy's are placements (ins_) */
  ids?: string[]
  /** present whenever copy was given: each object or group the copy wrapped as a linked set (it keeps its id, now inside definition, placed by instance in its old spot); empty for linked: false or when every root already was a placement */
  linked?: { definition: string; instance: string; source: string }[]
}

/**
 * `hew.entity.rename` (v1) — Rename an entity.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, rename_unsupported, unknown_object, unknown_group, unknown_instance, unknown_component, unknown_material, locked_node, newer_node
 */
export interface EntityRenameParams {
  id?: string
  /** A list of ids, each acted on in order, all or nothing; give `id` or `ids`, not both. */
  ids?: string[]
  name?: string | null
}

export interface EntityRenameResult {}

/**
 * `hew.entity.rotate` (v1) — Rotate about a pivot and axis by an angle; ids may be paths to members of one definition, turned in world terms with every placement following.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, mixed_selection_unsupported, sketch_copy_unsupported, array_count_too_large, empty_selection, duplicate_member, unknown_object, unknown_group, unknown_instance, unknown_sketch, unknown_occurrence, unknown_component, explode_session_scope, component_expansion_exceeded, face_not_flat, singular, locked_node, newer_node
 */
export interface EntityRotateParams {
  /** radians, right-handed about axis */
  angle: number
  axis: [number, number, number]
  copy?: { count?: number; linked?: boolean }
  /** The same as `ids`; give one of the two, not both. */
  id?: string | { path: string[] }
  /** world node and sketch ids, or occurrence locators {path: [instance, …, member]} that all reach members of one definition by the same path (the gesture is world space; every placement of the definition follows). One call is one scope: a mix refuses -32602 */
  ids?: (string | { path: string[] })[]
  pivot: UnspecifiedShape
}

export interface EntityRotateResult {
  ids?: string[]
  /** present whenever copy was given: each object or group the copy wrapped as a linked set (it keeps its id, now inside definition, placed by instance in its old spot); empty for linked: false or when every root already was a placement */
  linked?: { definition: string; instance: string; source: string }[]
}

/**
 * `hew.entity.scale` (v1) — Scale about an anchor with per-axis factors; a negative factor mirrors. ids may be paths to members of one definition, scaled in world terms with every placement following.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, mixed_selection_unsupported, empty_selection, unknown_object, unknown_group, unknown_instance, unknown_sketch, unknown_occurrence, unknown_component, explode_session_scope, face_not_flat, singular, locked_node, newer_node
 */
export interface EntityScaleParams {
  anchor: UnspecifiedShape
  factors: [number, number, number]
  /** The same as `ids`; give one of the two, not both. */
  id?: string | { path: string[] }
  /** world node and sketch ids, or occurrence locators {path: [instance, …, member]} that all reach members of one definition by the same path (the gesture is world space; every placement of the definition follows). One call is one scope: a mix refuses -32602 */
  ids?: (string | { path: string[] })[]
}

export interface EntityScaleResult {}

/**
 * `hew.entity.set_frame` (v1) — Set or clear the part frame override (hew.part / frame) of an object or group.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, not_a_part, invalid_frame, locked_node, newer_node
 */
export interface EntitySetFrameParams {
  /** true removes the override; give it alone */
  clear?: boolean
  /** an object ("obj_…") or group ("grp_…") */
  id: string
  origin?: [number, number, number]
  x?: [number, number, number]
  y?: [number, number, number]
}

export interface EntitySetFrameResult {
  id: string
  /** where hew.query.part_frame now takes the frame from */
  source: "attribute" | "face"
}

/**
 * `hew.entity.unlock` (v1) — Unlock objects, groups, and component copies (every copy of a shared shape with them), or everything with all: true.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, not_a_node, unknown_object, unknown_group, unknown_instance, unknown_component
 */
export interface EntityUnlockParams {
  /** true unlocks every locked object, group, and shape in the document; give it alone */
  all?: boolean
  /** The same as `targets`; give one of the two, not both. */
  id?: string
  /** The same as `targets`; give one of the two, not both. */
  ids?: string[]
  /** objects ("obj_…"), groups ("grp_…"), and component instances ("ins_…"); an instance stands for its definition, so every copy of it changes together */
  targets?: string[]
}

export interface EntityUnlockResult {
  /** how many objects, groups, and shapes changed state; 0 when all were already as asked (and no undo entry was made) */
  changed: number
}

/**
 * `hew.event.subscribe` (v1) — Receive the named events on this connection as notification frames. Names the grant may not receive come back in `denied`.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: none.
 */
export interface EventSubscribeParams {
  events: ("document_changed" | "selection_changed" | "context_changed" | "document_will_save" | "document_saved" | "document_opened" | "document_closed" | "units_changed" | "scenes_changed" | "tool_changed" | "plugin_state" | "slot_changed" | "settings_changed" | "ui_cancel" | "window_closed" | "surface_closed")[]
}

export interface EventSubscribeResult {
  denied: string[]
  subscribed: string[]
}

/**
 * `hew.event.unsubscribe` (v1) — Stop receiving the named events on this connection.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: none.
 */
export interface EventUnsubscribeParams {
  events: ("document_changed" | "selection_changed" | "context_changed" | "document_will_save" | "document_saved" | "document_opened" | "document_closed" | "units_changed" | "scenes_changed" | "tool_changed" | "plugin_state" | "slot_changed" | "settings_changed" | "ui_cancel" | "window_closed" | "surface_closed")[]
}

export interface EventUnsubscribeResult {
  denied: string[]
  subscribed: string[]
}

/**
 * `hew.files.open` (v1) — Ask the person to choose files for this plugin to read, in the named formats from its manifest. At most 16 files, 64 MiB each and 128 MiB together, within the 256 MiB of file and clipboard data one plugin may have in flight. The plugin never sees a path: each file comes back as its name, the first named format that lists its extension, and its bytes. The bytes travel beside the reply, so use the SDK's hew.files.open, which gives each file its bytes. Only right after the person acted in this plugin's menu item, button or window; one save or open dialog at a time per plugin. Any caller but a running plugin is refused host_capability_missing.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, no_user_activation, request_pending, files_format_unknown, files_extension_refused, files_too_many, files_too_large, files_quota_exceeded, files_read_failed, dry_run_host_command
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface FilesOpenParams {
  /** at least one format id from the manifest's contributes.importFormats */
  formats: string[]
  /** whether the person may choose more than one file */
  multiple?: boolean
}

export type FilesOpenResult = { cancelled: true } | { cancelled: false; files: { buffer: number; format_id: string; name: string }[] }

/**
 * `hew.files.save_target` (v1) — Ask the person where to save a file this plugin makes, in one of the named formats from its manifest. The plugin never sees a path: the answer is a token for hew.files.write and the chosen format, or cancelled. A token works once, expires after 5 minutes, and does not survive the plugin stopping or the document being replaced or saved under a new identity. Only right after the person acted in this plugin's menu item, button or window; one save or open dialog at a time per plugin. Executable file names are refused. Any caller but a running plugin is refused host_capability_missing.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, no_user_activation, request_pending, files_format_unknown, files_extension_refused, save_failed, dry_run_host_command
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface FilesSaveTargetParams {
  /** at least one format id from the manifest's contributes.exportFormats */
  formats: string[]
  /** the file name the dialog starts with; Hew removes anything that is not a plain file name */
  suggested_name: string
}

export type FilesSaveTargetResult = { cancelled: true } | { cancelled: false; format_id: string; token: string }

/**
 * `hew.files.view_pdf` (v1) — Hand a PDF this plugin made to the person: on the desktop Hew saves it to a private temporary file and opens it in the person's own PDF viewer; on the web Hew shows a save panel with the PDF format and the name filled in, and opens no tab. The bytes travel beside the call, never in its params, so use the SDK's hew.files.viewPdf({ bytes, name }). At most 64 MiB, and at most 256 MiB of one plugin's file and clipboard data in flight; bytes that do not start with %PDF- are refused. The name is cleaned and given the .pdf extension. Only right after the person acted in this plugin's menu item, button or window. The click counts for a few seconds, not the 5 minutes a hew.files.save_target token lasts. One save or PDF panel at a time per plugin. Any caller but a running plugin is refused host_capability_missing.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, no_user_activation, request_pending, files_too_large, files_quota_exceeded, not_a_pdf, save_failed, dry_run_host_command
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface FilesViewPdfParams {
  /** the file name for the PDF; Hew removes anything that is not a plain file name and adds .pdf */
  name: string
}

export type FilesViewPdfResult = {} | { cancelled: true }

/**
 * `hew.files.write` (v1) — Write a file where the person chose with hew.files.save_target. The bytes travel beside the call, never in its params, so use the SDK's hew.files.write(token, data). At most 64 MiB a file, and at most 256 MiB of one plugin's file and clipboard data in flight. On the desktop a failed write leaves an existing file as it was. Any caller but a running plugin is refused host_capability_missing.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, files_token_invalid, files_extension_refused, files_too_large, files_quota_exceeded, save_failed, dry_run_host_command
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface FilesWriteParams {
  /** from hew.files.save_target */
  token: string
}

export interface FilesWriteResult {
  saved: true
}

/**
 * `hew.geo.get` (v1) — The document's geo-reference (coordinate reference system), or null when it has none.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: none.
 */
export interface GeoGetParams {}

export interface GeoGetResult {
  /** the coordinate reference system, or null when the document has none; positions are in the system's own map unit */
  geo: unknown | null
}

/**
 * `hew.geo.set` (v1) — Set the document's geo-reference to the given record, or clear it with null. One undo step.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: invalid_geo_reference
 */
export interface GeoSetParams {
  /** the coordinate reference system, or null when the document has none; positions are in the system's own map unit */
  geo: unknown | null
}

export interface GeoSetResult {}

/**
 * `hew.group.create` (v1) — Group sibling nodes non-destructively.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, empty_group, duplicate_member, mixed_parents, unknown_object, unknown_group, unknown_instance, locked_node, newer_node
 */
export interface GroupCreateParams {
  members: string[]
}

export interface GroupCreateResult {
  group: string
}

/**
 * `hew.group.explode` (v1) — Dissolve a group, re-homing its members.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, unknown_group, locked_node, newer_node
 */
export interface GroupExplodeParams {
  id?: string
  /** A list of ids, each acted on in order, all or nothing; give `id` or `ids`, not both. */
  ids?: string[]
}

export interface GroupExplodeResult {}

/**
 * `hew.group.reparent` (v1) — Move live nodes into a group, or out to the top level, without touching their geometry.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, empty_ids, group_cycle, explode_session_scope, unknown_object, unknown_group, unknown_instance, locked_node, newer_node
 */
export interface GroupReparentParams {
  /** The same as `ids`; give one of the two, not both. */
  id?: string
  ids?: string[]
  parent?: string | null
}

export interface GroupReparentResult {}

/**
 * `hew.guide.angular` (v1) — Add an angular construction guide.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: degenerate_guide, unknown_entity, locator_missed, ambiguous_locator, no_such_point
 */
export interface GuideAngularParams {
  /** radians, right-handed about plane_normal */
  angle: number
  base_dir: [number, number, number]
  origin: UnspecifiedShape
  plane_normal: [number, number, number]
}

export interface GuideAngularResult {
  guide: string
}

/**
 * `hew.guide.clear` (v1) — Delete all guides.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: none.
 */
export interface GuideClearParams {}

export interface GuideClearResult {}

/**
 * `hew.guide.line` (v1) — Add an infinite construction guide line.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: degenerate_guide, unknown_entity, locator_missed, ambiguous_locator, no_such_point
 */
export interface GuideLineParams {
  direction: UnspecifiedShape
  origin: UnspecifiedShape
}

export interface GuideLineResult {
  guide: string
}

/**
 * `hew.guide.point` (v1) — Add a construction guide point.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: degenerate_guide, unknown_entity, locator_missed, ambiguous_locator, no_such_point
 */
export interface GuidePointParams {
  position: UnspecifiedShape
}

export interface GuidePointResult {
  guide: string
}

/**
 * `hew.history.redo` (v1) — Redo the most recently undone entry.
 * Tier: Required · Class: solitary · Served: kernel
 * Refusals: nothing_to_redo, inverse_failed, inverse_diverged
 */
export interface HistoryRedoParams {}

export interface HistoryRedoResult {}

/**
 * `hew.history.status` (v1) — History depth, the top entry's label and origin, the saved depth, and every undo/redo entry's label and origin.
 * Tier: Required · Class: solitary · Served: kernel
 * Refusals: none.
 */
export interface HistoryStatusParams {}

export interface HistoryStatusResult {
  entries: { redo: { bookkeeping: boolean; label: string; origin: UnspecifiedShape }[]; undo: { bookkeeping: boolean; label: string; origin: UnspecifiedShape }[] }
  epoch: number
  generation: number
  redo_depth: number
  saved_depth: UnspecifiedShape
  top: UnspecifiedShape
  undo_depth: number
}

/**
 * `hew.history.undo` (v1) — Undo the top history entry (optionally guarded by expected_label).
 * Tier: Required · Class: solitary · Served: kernel
 * Refusals: expected_label_mismatch, nothing_to_undo, inverse_failed, inverse_diverged
 */
export interface HistoryUndoParams {
  expected_label?: string
}

export interface HistoryUndoResult {}

/**
 * `hew.i18n.set_locale` (v1) — Choose this plugin's own language, a well-formed language tag of at most 35 characters, or null to follow Hew's language again. Stored in the plugin's own storage and kept across restarts. Needs no permission. Works in Shop Mode. Any other caller is refused host_capability_missing.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, dry_run_host_command
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface I18nSetLocaleParams {
  /** a language tag such as de or pt-BR, or null */
  locale: string | null
}

export interface I18nSetLocaleResult {}

/**
 * `hew.library.describe` (v1) — One library item's full metadata, manifest summary, and document attributes.
 * Tier: Standard · Class: read-only · Served: host
 * Refusals: host_capability_missing, unknown_library_item
 * Preview values of category: profile, from Fillet and Chamfer (`fillet`). A production build neither accepts nor reports them.
 */
export interface LibraryDescribeParams {
  /** the item's id or relative path */
  item: string
}

export interface LibraryDescribeResult {
  /** the item's full document attribute dictionaries, namespace -> key -> value */
  attrs: UnspecifiedShape
  category: "component" | "material" | "model" | "profile"
  collection?: string
  /** present only when the file failed to parse */
  error?: string
  id?: string
  keywords: string[]
  mtime_ms: number
  name: string
  path: string
  /** the remote note of an item fetched from a source (source, name, path, sha256, commit?, license?, fetchedAt, edited); absent when the item has none */
  remote?: UnspecifiedShape
  saved_at?: string
  size: number
  /** manifest counts (objects, materials, components, ...); absent when error is present */
  summary?: UnspecifiedShape
}

/**
 * `hew.library.insert` (v1) — Insert a library item into the attached document, wired for idempotent re-insert exactly like the UI's own placement; a material item goes into the palette instead, recording no undo entry (§6.4).
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: host_capability_missing, unknown_library_item, load_failed, component_expansion_exceeded, singular, degenerate_axis, explode_session_scope, profile_not_insertable, face_not_flat
 */
export interface LibraryInsertParams {
  /** a translation applied to the item's world roots; identity when omitted */
  at?: [number, number, number] | UnspecifiedShape
  /** the item's raw .hew bytes — exactly one of item/bytes_base64 */
  bytes_base64?: string
  /** sha256 hex of bytes_base64, for idempotent re-insert matching; ignored (and provenance is skipped) without it */
  content_hash?: string
  /** the item's id or relative path — exactly one of item/bytes_base64 */
  item?: string
  name?: string
}

export interface LibraryInsertResult {
  annotations_skipped: number
  definitions_added: number
  definitions_reused: number
  guides_added: number
  /** a material item only: its palette materials, added or reused, in item order */
  materials?: string[]
  materials_added: number
  materials_reused: number
  objects_added: number
  roots: string[]
  world_sketches_skipped: number
}

/**
 * `hew.library.list` (v1) — List items in the Hew Library, optionally filtered by category, collection, or a text query.
 * Tier: Standard · Class: read-only · Served: host
 * Refusals: host_capability_missing
 * Preview values of category: profile, from Fillet and Chamfer (`fillet`). A production build neither accepts nor reports them.
 */
export interface LibraryListParams {
  category?: "component" | "material" | "model" | "profile"
  /** matches this collection path and its subtree */
  collection?: string
  /** case-insensitive substring match against name and keywords */
  query?: string
}

export interface LibraryListResult {
  folder: string
  items: ({ category: "component" | "material" | "model" | "profile"; collection?: string; error?: string; id?: string; keywords: string[]; mtime_ms: number; name: string; path: string; remote?: UnspecifiedShape; saved_at?: string; size: number; summary?: UnspecifiedShape })[]
}

/**
 * `hew.library.remove` (v1) — Delete a library item.
 * Tier: Standard · Class: read-only · Served: host
 * Refusals: host_capability_missing, unknown_library_item
 */
export interface LibraryRemoveParams {
  /** the item's id or relative path */
  item: string
}

export interface LibraryRemoveResult {
  removed: string
}

/**
 * `hew.library.save` (v1) — Save a selection, one material, or the whole document to the library. Records no undo entry (§6.4).
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: host_capability_missing, unknown_entity, empty_component, duplicate_member, unknown_object, unknown_group, unknown_instance, explode_session_scope, face_not_flat, save_failed, unknown_library_item, invalid_profile, locator_missed, ambiguous_locator
 * Preview parameters: profile_chain, from Fillet and Chamfer (`fillet`). A production build refuses them `preview_only`.
 * Preview values of category: profile, from Fillet and Chamfer (`fillet`). A production build neither accepts nor reports them.
 */
export interface LibrarySaveParams {
  /** defaults to component (a selection), material (a material), or model (the whole document) */
  category?: "component" | "material" | "model" | "profile"
  collection?: string
  keywords?: string[]
  /** one palette material to save alone as a material item, as the palette's Save to Library does — not with selection */
  material?: string
  name: string
  /** an open drawn chain saved as a profile item (category profile, implied): {sketch, edges: [<sketch edge id or locator>, …]}, edges in order from the profile's start on the bearing face to its end — not with selection or material */
  profile_chain?: { edges: UnspecifiedShape[]; sketch: string }
  /** the id or path of an existing item to overwrite in place, keeping its id */
  replace?: string
  /** for a host with no Library of its own (hew-cli --live fills it in): replace's item as hew.library.describe lists it; the item is written over as described and nothing is read from the host's Library */
  replace_entry?: { category: string; collection?: string; id?: string; keywords?: string[]; path: string; remote?: UnspecifiedShape }
  /** also return the saved item's bytes base64 */
  return_bytes?: boolean
  /** node ids to save as a component item; omitted saves the whole document as a model item */
  selection?: string[]
  /** display-only "saved from" bookkeeping; defaults to the host's current document path when known (e.g. hew-cli --file), else omitted */
  source_doc?: string
}

export interface LibrarySaveResult {
  /** present only when return_bytes was true */
  bytes_base64?: string
  id: string
  path: string
}

/**
 * `hew.library.status` (v1) — Every definition linked to a Library item, and where it stands against the item: in step, newer in the Library, changed here, changed on both sides, different, or the item missing.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: host_capability_missing
 */
export interface LibraryStatusParams {
  /** for a host with no Library of its own (hew-cli --live fills it in): the Library items to read in place of the host's own */
  items?: { bytes_base64: string; content_hash: string; id: string }[]
}

export interface LibraryStatusResult {
  links: ({ base?: string; copies: number; definition: string; item: string; locked: boolean; mine: string; name?: string; state: "in_step" | "library_newer" | "edited_here" | "both_changed" | "different" | "item_missing"; theirs?: string })[]
}

/**
 * `hew.library.update` (v1) — Replace linked definitions' contents with their Library items' (Update from Library): named ones, or every one the Library has newer, as one undo entry; placements keep their poses, refused parts are skipped and named.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: host_capability_missing, unknown_entity, unknown_library_item, load_failed, locked_node, newer_node, explode_session_scope, component_cycle, component_depth_exceeded, component_expansion_exceeded, unknown_component
 */
export interface LibraryUpdateParams {
  /** true updates every linked definition whose state is library_newer (a part also changed here is updated only when named) — exactly one of definitions/all */
  all?: boolean
  /** linked definition ids to update, whatever their state — exactly one of definitions/all */
  definitions?: string[]
  /** for a host with no Library of its own (hew-cli --live fills it in): the Library items to read in place of the host's own */
  items?: { bytes_base64: string; content_hash: string; id: string }[]
}

export interface LibraryUpdateResult {
  /** nested definitions from the same item replaced in the same step */
  also_updated: string[]
  /** definitions the items carried that the model did not hold, copied in */
  definitions_added: number
  /** definitions from the same item as a nested part of an updated one, left exactly as they were because they were changed here or a lock holds them; the updated part got a fresh copy of the item's definition instead */
  kept: string[]
  materials_added: number
  skipped: { definition: string; detail: UnspecifiedShape; explanation: string; name?: string; refusal: string }[]
  unchanged: string[]
  /** requested definitions whose contents were replaced */
  updated: string[]
}

/**
 * `hew.library.update_meta` (v1) — Edit a library item's name, keywords, or collection in place.
 * Tier: Standard · Class: read-only · Served: host
 * Refusals: host_capability_missing, unknown_library_item, save_failed
 * Preview values of category: profile, from Fillet and Chamfer (`fillet`). A production build neither accepts nor reports them.
 */
export interface LibraryUpdateMetaParams {
  collection?: string
  /** the item's id or relative path */
  item: string
  keywords?: string[]
  name?: string
}

export interface LibraryUpdateMetaResult {
  category: "component" | "material" | "model" | "profile"
  collection?: string
  id?: string
  keywords: string[]
  name: string
  /** the remote note of an item fetched from a source (source, name, path, sha256, commit?, license?, fetchedAt, edited); absent when the item has none */
  remote?: UnspecifiedShape
  saved_at?: string
}

/**
 * `hew.material.create` (v1) — Add a color or texture material to the palette. Registry-state: records no undo entry (§6.4).
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: load_failed, host_capability_missing
 */
export interface MaterialCreateParams {
  /** required without a texture; with one it tints the image (default white: the image as-is) */
  color?: number[]
  name: string
  /** an image texture: a PNG or JPEG, inline or a file path (hew-cli reads it), and the meters one tile covers */
  texture?: { bytes_base64?: string; path?: string; world_size: [number, number] }
}

export interface MaterialCreateResult {
  material: string
}

/**
 * `hew.material.paint` (v1) — Paint a face (by default its whole logical face: a fillet, a cylinder wall; `logical: false` paints one facet) or an entity.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, unknown_object, unknown_instance, unknown_component, unknown_face, unknown_material, locator_missed, ambiguous_locator, face_token_unknown, face_token_stale, unknown_occurrence, not_an_object, explode_session_scope, locked_node, newer_node
 */
export interface MaterialPaintParams {
  /** a face locator {object | path, at} | {object | path, ray} | {"$face"}; through a path the definition's face is painted, so every copy shows it */
  face?: UnspecifiedShape
  /** an object (its base material), an instance (the placement's own material), or a definition (every object it owns) */
  id?: string
  /** A list of ids, each acted on in order, all or nothing; give `id` or `ids`, not both. */
  ids?: string[]
  logical?: boolean
  /** required: a material id, or null to remove the paint */
  material: string | null
  /** for an instance id: the placement (default) or its definition; a definition id takes only "definition" */
  scope?: "instance" | "definition"
}

export interface MaterialPaintResult {}

/**
 * `hew.material.position_texture` (v1) — Position a face's texture by three tile-corner pins, or reset it to the default projection.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, unknown_object, unknown_face, locator_missed, ambiguous_locator, face_token_unknown, face_token_stale, degenerate_pins, locked_node, newer_node
 */
export interface MaterialPositionTextureParams {
  /** a face locator (§5.2) */
  face: UnspecifiedShape
  /** three corners of one texture tile, in the face's object frame (as a locator's `at`), projected onto the face: origin, one tile along the width (u), one tile along the height (v) — exactly one of pins/reset */
  pins?: { origin: [number, number, number]; u: [number, number, number]; v: [number, number, number] }
  /** true: back to the default projection at the material's tile size — exactly one of pins/reset */
  reset?: boolean
}

export interface MaterialPositionTextureResult {}

/**
 * `hew.material.replace` (v1) — Replace one material with another everywhere it is painted, or within one object.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, unknown_object, locked_node, newer_node
 */
export interface MaterialReplaceParams {
  /** the material to replace; null: unpainted object bases */
  from: string | null
  /** The same as `object`; give one of the two, not both. */
  id?: string
  /** only within this object; omitted: the whole document, instance materials included */
  object?: string
  /** the material it becomes; null: unpaint */
  to: string | null
}

export interface MaterialReplaceResult {}

/**
 * `hew.material.set_default` (v1) — Set an object's default material.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, unknown_object, unknown_material, locked_node, newer_node
 */
export interface MaterialSetDefaultParams {
  id?: string
  /** A list of ids, each acted on in order, all or nothing; give `id` or `ids`, not both. */
  ids?: string[]
  /** required: a material id, or null to remove the paint */
  material: string | null
}

export interface MaterialSetDefaultResult {}

/**
 * `hew.material.set_opacity` (v1) — Set a material's opacity.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, unknown_material
 */
export interface MaterialSetOpacityParams {
  alpha: number
  material: string
}

export interface MaterialSetOpacityResult {}

/**
 * `hew.material.set_pbr` (v1) — Set a material's metallic and roughness factors (0 to 1); its maps and strengths are kept.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, unknown_material
 */
export interface MaterialSetPbrParams {
  material: string
  /** 0 dielectric to 1 metal */
  metallic: number
  /** 0 mirror to 1 fully diffuse */
  roughness: number
}

export interface MaterialSetPbrResult {}

/**
 * `hew.meta.capabilities` (v1) — The registry as data: every granted command's schemas, summary, and refusal inventory.
 * Tier: Required · Class: read-only · Served: kernel
 * Refusals: none.
 */
export interface MetaCapabilitiesParams {}

export interface MetaCapabilitiesResult {
  commands: ({ class: "model_mutating" | "read_only" | "solitary"; implemented: boolean; name: string; params: UnspecifiedShape; refusals: string[]; result: UnspecifiedShape; summary: string; version: number })[]
}

/**
 * `hew.meta.documents` (v1) — The host's open documents: id, title, path, dirty, and — in the desktop app — label, front, and attached.
 * Tier: Required · Class: read-only · Served: host
 * Refusals: dry_run_host_command
 */
export interface MetaDocumentsParams {}

export interface MetaDocumentsResult {
  documents: ({ attached?: boolean; dirty: boolean; document_id: string | null; front?: boolean; id: string; label?: string; path: string | null; title: string })[]
}

/**
 * `hew.meta.hello` (v1) — Open the connection: negotiate protocol and encoding, learn the granted profile and open documents.
 * Tier: Required · Class: read-only · Served: kernel
 * Refusals: none.
 */
export interface MetaHelloParams {
  client?: { name?: string; version?: string }
  encodings?: string[]
  protocol: number
  token?: string
}

export interface MetaHelloResult {
  app: { name: string; version: string }
  documents: ({ attached?: boolean; dirty: boolean; document_id: string | null; front?: boolean; id: string; label?: string; path: string | null; title: string })[]
  encoding: string
  grant?: UnspecifiedShape
  profile: "core" | "app" | "plugin"
  protocol: number
}

/**
 * `hew.object.crease` (v1) — Set or clear the crease on edges, which keeps them sharp under Smooth.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: crease_on_soft_edge, crease_on_boundary, edges_span_objects, shape_degenerate, unknown_object, unknown_component, unknown_entity, locator_missed, ambiguous_locator, locked_node, newer_node
 * Preview: Smooth (`smooth`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface ObjectCreaseParams {
  crease?: boolean
  edges: UnspecifiedShape[]
  /** tangent: also follow each edge's tangent continuations */
  propagate?: "none" | "tangent"
}

export interface ObjectCreaseResult {
  /** how many kernel edges changed */
  edges: number
}

/**
 * `hew.object.smooth` (v1) — Set an object's Smooth level (0 = Off, 1–3): its faces become the cage of a subdivision surface.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: amount_out_of_range, smooth_too_dense, unknown_object, unknown_component, unknown_entity, locked_node, newer_node
 * Preview: Smooth (`smooth`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface ObjectSmoothParams {
  /** The same as `object`; give one of the two, not both. */
  id?: string
  /** 0 = Off */
  level: number
  /** an object id */
  object?: string
}

export type ObjectSmoothResult = UnspecifiedShape

/**
 * `hew.permissions.request` (v1) — Ask the person using Hew to grant this plugin some of the optional permissions its manifest declares (optionalPermissions). Only a plugin can ask, from its own connection, and only right after the person used one of that plugin's actions or acted in one of its windows; Hew shows what the plugin would be able to do and the person decides. Names the plugin already holds are granted without asking. The grant applies at once to the running plugin, which receives a grant message and keeps running. After a no, the same plugin is refused for a minute. Not available in Shop Mode. Any other caller is refused host_capability_missing.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, permission_not_requestable, no_user_activation, request_pending, request_declined, not_available_in_shop
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface PermissionsRequestParams {
  /** names from the manifest's optionalPermissions */
  permissions: string[]
  /** shown to the person; plain text */
  reason?: string
}

export interface PermissionsRequestResult {
  /** the names asked for that the plugin now holds */
  granted: string[]
}

/**
 * `hew.plugin.activity` (v1) — What a plugin did in the app, newest first, at most 500 entries: each state a window reported for it (enabled, activating, activated, crashed, blocked, idle, unloaded), when, in which window, and why. Reads only; the log is kept by the app and goes with the plugin when it is uninstalled.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, plugins_disabled, no_plugin_dir, invalid_params, not_installed, installed_unreadable, storage_unreadable, dry_run_host_command, io
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface PluginActivityParams {
  /** an installed plugin's id */
  id: string
}

export interface PluginActivityResult {
  entries: ({ at: number; reason: string | null; state: "enabled" | "activating" | "activated" | "crashed" | "blocked" | "idle" | "unloaded"; window: string })[]
}

/**
 * `hew.plugin.console` (v1) — What a plugin logged to the app's console, newest first: each line's time, level (log, info, warn, error) and text, at most `limit` lines (default 200, at most 500). Reads only; the lines are kept by the app and go with the plugin when it is uninstalled.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, plugins_disabled, no_plugin_dir, invalid_params, not_installed, installed_unreadable, storage_unreadable, dry_run_host_command, io
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface PluginConsoleParams {
  /** an installed plugin's id */
  id: string
  /** how many lines to read, newest first */
  limit?: number
}

export interface PluginConsoleResult {
  lines: ({ at: number; level: "log" | "info" | "warn" | "error"; text: string })[]
}

/**
 * `hew.plugin.dev` (v1) — Ask the app to show the person a request to load a plugin from a folder. Nothing is loaded, staged or read: the person picks the folder in the app's own folder picker, which opens at `path`, and reads what the plugin asks for before anything runs. The answer only says the request is waiting. Refused while developer mode is off, while another request waits, and for a while after the person dismisses one.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, plugins_disabled, no_plugin_dir, plugins_off, developer_mode_off, confirmation_open, request_waiting, request_dismissed, dry_run_host_command, io
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface PluginDevParams {
  /** the plugin's folder; shown to the person and used as a starting point for the picker, never read */
  path: string
}

export interface PluginDevResult {
  status: "awaiting_user"
}

/**
 * `hew.plugin.list` (v1) — List the plugins installed in the app: id, display name, version, where each came from (file, dir, index, git or url), whether it is turned on, and its state. A folder plugin is needs_developer_mode while developer mode is off, needs_review while the person has not yet read a change to what it asks for, checking until its folder has been compared since it started being watched (nothing of it is read before), plugins_off for the same while no window runs a plugin host (nothing will compare it), unreadable when its record cannot be read, and blocked when the plugin list has blocked it. The list says whether a request to load a folder (hew.plugin.dev) is still waiting for the person, including while they are reading what the plugin asks for, and carries no folder path and does not say whether a plugin is running. Reads only.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, plugins_disabled, no_plugin_dir, dry_run_host_command
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface PluginListParams {}

export interface PluginListResult {
  developer_mode: boolean
  plugins: ({ enabled: boolean; id: string; name: string; source: "file" | "dir" | "index" | "git" | "url" | null; state: "installed" | "needs_developer_mode" | "needs_review" | "checking" | "plugins_off" | "unreadable" | "blocked"; version: string | null })[]
  /** true while a request to load a plugin is waiting for the person, including while they are reading what the plugin asks for; no path, no id */
  request_waiting: boolean
}

/**
 * `hew.plugin.reload` (v1) — Ask every window running plugins to reload a plugin loaded from a developer folder, as when its files change: its running copy stops and starts again from the folder. Only while developer mode is on, never for a plugin installed from a package, one waiting for the person to review a change, or one that stopped (that one starts again only when the person turns it off and on). At most once every two seconds per plugin. The answer only says the reload was asked for.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, plugins_disabled, no_plugin_dir, invalid_params, plugins_off, developer_mode_off, not_installed, installed_unreadable, not_a_developer_folder, plugin_blocked, plugin_stopped, plugin_turned_off, reload_too_soon, dry_run_host_command, storage_unreadable, io
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface PluginReloadParams {
  /** an installed plugin's id */
  id: string
}

export interface PluginReloadResult {
  status: "reloading"
}

/**
 * `hew.print.pdf` (v1) — Print the document to a PDF the way Save PDF in File ▸ Print… does: standard (one page, the view as-is) or scaled (parallel projection at an exact drawing scale, tiled across as many pages as the drawing needs (up to 1000; beyond that print_too_many_pages) with overlap bands, crop/trim marks, a scale bar, and a title block). Line art is vector (hidden lines removed); shaded is a software-rasterized bitmap per page. Bytes base64 inline, or written to path. Text the bundled fonts do not cover (Japanese, Hebrew, Chinese, Korean or Thai, and some symbols) is drawn as empty boxes and named under warnings. Dimensions and leader texts are not printed; warnings names them too.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, nothing_to_render, print_too_many_pages, save_failed, unknown_scene
 */
export interface PrintPdfParams {
  /** as hew.view.snapshot; scaled prints use its direction with parallel projection */
  camera?: UnspecifiedShape
  /** line art: dashed hidden lines */
  include_hidden?: boolean
  /** defaults to 12.7 (½ in) */
  margin_mm?: number
  /** crop/trim marks and neighbour labels; defaults to true */
  marks?: boolean
  /** defaults to scaled */
  mode?: "scaled" | "standard"
  /** defaults to auto (fewer tiles; standard follows the view's aspect) */
  orientation?: "auto" | "portrait" | "landscape"
  /** tile overlap band, defaults to 10; 0 for none */
  overlap_mm?: number
  /** "letter" | "legal" | "tabloid" | "a5" | "a4" | "a3" (default a4) or {w_mm, h_mm} */
  paper?: string | { h_mm: number; w_mm: number }
  /** write the PDF here instead of returning it inline */
  path?: string
  /** scaled: paper/model, defaults to 0.1 (1:10) */
  scale?: number
  /** defaults to true */
  scale_bar?: boolean
  /** title-block scale text; defaults to the ratio ("1:10") */
  scale_label?: string
  scene?: string
  /** defaults to line_art (vector) */
  style?: "line_art" | "shaded"
  /** title-block document name; defaults to the document's */
  title?: string
  /** defaults to true */
  title_block?: boolean
  /** scale-bar family, defaults to metric */
  units?: "metric" | "imperial"
  view?: "iso" | "front" | "back" | "left" | "right" | "top" | "bottom"
}

export interface PrintPdfResult {
  cols: number
  pages: number
  path?: string
  /** present only when path was not given */
  pdf_base64?: string
  rows: number
  /** present only when the PDF does not say everything right. pdf_text_not_drawn: the strings have a character the bundled fonts do not cover (Japanese, Hebrew, Chinese, Korean or Thai text, and some symbols), so the PDF shows empty boxes for them. pdf_annotations_not_drawn: the strings name the dimensions and leader texts left off the pages. pdf_dpi_reduced: the sheet is too large to draw shaded pages at 300 dpi, and the string is the dpi used. pdf_textures_not_drawn: the strings name the materials whose texture image cannot be read, so the shaded pages show their plain color. pdf_line_art_bitmap: the model is too complex for vector line work, so line art prints as shaded bitmap pages instead, and the strings say whether drawn lines are left out of the bitmap. */
  warnings?: ({ code: "pdf_text_not_drawn" | "pdf_annotations_not_drawn" | "pdf_dpi_reduced" | "pdf_textures_not_drawn" | "pdf_line_art_bitmap"; strings: unknown })[]
}

/**
 * `hew.query.changes_since` (v1) — What changed since a history generation: the union of the change sets since then, or `full` when the history no longer reaches back that far.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: none.
 */
export interface QueryChangesSinceParams {
  generation: number
}

export interface QueryChangesSinceResult {
  changes: { added: string[]; attrs: ({ id: string; ns: string; scope: "entity" | "face" | "edge" })[]; copied_from: [string, string][]; document: boolean; full: boolean; linked: { definition: string; instance: string; source: string }[]; modified: string[]; removed: string[] }
  epoch: number
  from: number
  generation: number
}

/**
 * `hew.query.context` (v1) — The open editing-context frame stack, with the app's fallback entries and whether a gesture is armed.
 * Tier: Required · Class: read-only · Served: kernel
 * Refusals: none.
 */
export interface QueryContextParams {}

export interface QueryContextResult {
  /** a tool gesture is armed in the user's window; false headless */
  armed: boolean
  direct_members?: UnspecifiedShape
  epoch: number
  /** the app's in-context entries inside the innermost open frame, outermost first; empty headless */
  fallback: ({ id: string; kind: "object" | "instance" })[]
  generation: number
  stack: unknown[]
}

/**
 * `hew.query.entity` (v1) — One entity's details.
 * Tier: Required · Class: read-only · Served: kernel
 * Refusals: unknown_entity
 */
export interface QueryEntityParams {
  /** any public id, including a sketch's own edge id ("edg_…", HEW_API.md §5.2) — a sketch's `hew.query.scene`/`hew.query.entity` listing hands these out, and this command answers them directly with `{kind:"edge", sketch, from, to, length, curve}` */
  id: string
}

export interface QueryEntityResult {
  epoch: number
  /** objects, groups, and instances: whether a lock keeps it from changing — its own, a locked group above it, or a locked shape it is part of — or data from a newer Hew does (see newer). Edits to a frozen entity refuse locked_node, or newer_node when newer data freezes it */
  frozen?: boolean
  generation: number
  id: string
  kind: string
  /** objects, groups, instances, and components: locked itself (an instance by its component's lock, shared by every copy) */
  locked?: boolean
  /** present only when the node's row holds data from a newer Hew than this build understands, which a save keeps while the node is untouched. A node frozen only by this has frozen true and locked false */
  newer?: { approx: boolean; readonly: boolean; since: string | null }
}

/**
 * `hew.query.faces` (v1) — A solid's faces: planes, areas, centroids, boundary loops.
 * Tier: Required · Class: read-only · Served: kernel
 * Refusals: unknown_entity, unknown_occurrence
 */
export interface QueryFacesParams {
  /** The same as `object`; give one of the two, not both. */
  id?: string
  /** an object id; give this or path */
  object?: string
  /** an occurrence path ending at an object ([...instances, object]); each face then also reports material_effective through it */
  path?: string[]
}

export interface QueryFacesResult {
  epoch: number
  /** per face: object, plane, area, centroid, outer, holes, material, surface, texture_pins, attrs (the face's attribute dictionary, namespace -> key -> value, {} for none), and material_effective when asked through a path */
  faces: ({ blend?: { id: number; kind: "fillet" | "chamfer" | "profile"; role: "strip" | "corner" | "runout" }; surface?: unknown | null })[]
  generation: number
  object: string
}

/**
 * `hew.query.measure` (v1) — Distances between points, edges, and faces; or the volume, area, and bounding box of a part, group, or instance.
 * Tier: Required · Class: read-only · Served: kernel
 * Refusals: unknown_entity, unknown_occurrence, locator_missed, ambiguous_locator, no_such_point, too_many_occurrences
 */
export type QueryMeasureParams = { from: UnspecifiedShape; to: UnspecifiedShape } | { exclude?: string[]; id: string; scope?: "own" | "all"; solids_only?: boolean } | { exclude?: string[]; path: string[]; scope?: "own" | "all"; solids_only?: boolean }

export type QueryMeasureResult = { delta: unknown[]; distance: number; epoch: number; generation: number } | { area: number; bbox: { max: unknown[]; min: unknown[] }; epoch: number; extents: unknown[]; generation: number; leaf_count: number; open_leaves: number; volume: number | null }

/**
 * `hew.query.mesh` (v1) — One placement's triangle mesh: positions, normals, indices, and per-triangle face indices, base64.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: unknown_entity, unknown_occurrence, mesh_too_large, too_many_occurrences
 */
export interface QueryMeshParams {
  /** a world node's public id */
  id?: string
  /** an occurrence path, instances first and the node last */
  path?: string[]
  /** defaults to world; local is the node's own frame (an instance's definition coordinates) */
  space?: "world" | "local"
}

export interface QueryMeshResult {
  epoch: number
  /** u32 little-endian per triangle: the face's index in hew.query.topology's faces, plus its part's face_index_base */
  face_indices_base64: string
  generation: number
  /** u32 little-endian, three per triangle, counter-clockwise from outside */
  indices_base64: string
  /** f32 little-endian xyz per vertex, unit length */
  normals_base64: string
  parts: { face_index_base: number; id: string; index_base: number; index_count: number }[]
  /** f32 little-endian xyz per vertex */
  positions_base64: string
  triangle_count: number
  vertex_count: number
}

/**
 * `hew.query.occurrences` (v1) — Every placement in the model with its path and world pose: objects, groups, and instances, nested definitions expanded through each instance.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: unknown_entity, unknown_occurrence, too_many_occurrences
 */
export interface QueryOccurrencesParams {
  /** defaults to false: hidden placements are skipped and hidden instances are not descended */
  include_hidden?: boolean
  /** which rows to return (never what is traversed); defaults to all three */
  kinds?: ("object" | "group" | "instance")[]
  /** where to start: node ids (world nodes) or occurrence locators {path}; absent is the whole world. Rows come in root order, each root's subtree depth-first, a placement listed once even when two roots reach it */
  roots?: (string | { path: string[] })[]
}

export interface QueryOccurrencesResult {
  epoch: number
  generation: number
  occurrences: ({ definition: string | null; definition_name: string | null; depth: number; family?: number | null; family_closed?: boolean | null; frozen: boolean; hidden: boolean; id: string; kind: "object" | "group" | "instance"; linked?: boolean; locked: boolean; material: string | null; material_effective: string | null; members: { groups: string[]; instances: string[]; objects: string[] }; mirrored: boolean; name: string | null; newer?: { approx: boolean; readonly: boolean; since: string | null }; parent: string | null; path: string[]; solid?: boolean; tags: string[][]; user_hidden: boolean; world_pose: number[] })[]
}

/**
 * `hew.query.part_frame` (v1) — A part measured along its own axes: origin, axes, and extents of one placement.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: unknown_entity, unknown_occurrence, no_part_frame, too_many_occurrences
 */
export interface QueryPartFrameParams {
  /** Object ids, each one of the target's own members, left out of the frame and the measures (needs scope "own"); an id that is not an own member is -32602 */
  exclude?: string[]
  /** a world node's public id */
  id?: string
  /** an occurrence path, instances first and the node last */
  path?: string[]
  /** all (the default) takes every leaf under the target; own takes a container's direct objects and its groups' objects, never a nested instance's members. On an object both are the same */
  scope?: "own" | "all"
  /** true leaves out Objects that are not closed solids (stray faces, imported surfaces; the ones hew.query.occurrences reports as solid: false) from the frame and the measures. Works with any scope and composes with exclude; when nothing is left it answers as exclude does when it leaves nothing */
  solids_only?: boolean
}

export interface QueryPartFrameResult {
  epoch: number
  /** along x, y, z: [length, width, thickness] for a face frame; the definition's own axis order for an instance */
  extents: [number, number, number]
  generation: number
  mirrored: boolean
  origin: [number, number, number]
  source: "attribute" | "definition" | "face"
  x: [number, number, number]
  y: [number, number, number]
  z: [number, number, number]
}

/**
 * `hew.query.raycast` (v1) — First hit along a ray, or every crossing, through any depth of nesting — the programmatic form of clicking.
 * Tier: Required · Class: read-only · Served: kernel
 * Refusals: locator_missed, ambiguous_locator, unknown_entity, unknown_occurrence, too_many_occurrences
 */
export interface QueryRaycastParams {
  /** list every face crossing along the ray, nearest first (front and back faces both), instead of only the nearest; an empty list is a success */
  all?: boolean
  dir: [number, number, number]
  /** world node ids or occurrence locators {path}; each entry and everything under it is ignored by the ray */
  exclude?: (string | { path: string[] })[]
  /** let the ray hit parts that are effectively hidden (user-hidden or on a hidden tag); each hit reports hidden. Default false: hidden parts fall through, as rendering does */
  include_hidden?: boolean
  /** meters along the ray; farther crossings are dropped */
  max_distance?: number
  origin: [number, number, number]
}

export type QueryRaycastResult = { distance: number; epoch: number; face: UnspecifiedShape; generation: number; hidden: boolean; kind: "object" | "instance"; leaf: string; normal: unknown[]; object: string; path: string[]; point: unknown[] } | { epoch: number; generation: number; hits: ({ distance: number; face: UnspecifiedShape; hidden: boolean; kind: "object" | "instance"; leaf: string; normal: unknown[]; object: string; path: string[]; point: unknown[] })[]; raycast_hits_capped?: boolean }

/**
 * `hew.query.resolve` (v1) — Resolve any locator (point, face, edge) to its concrete value without mutating.
 * Tier: Required · Class: read-only · Served: kernel
 * Refusals: unknown_entity, locator_missed, ambiguous_locator, no_such_point, face_token_unknown, face_token_stale, unknown_occurrence
 */
export interface QueryResolveParams {
  /** HEW_API.md §5.2's edge locator: a solid edge by {object,at}, a sketch edge's own public id ("edg_…") as a bare string, or a sketch edge by {sketch,at} / {sketch,from,to} */
  edge?: UnspecifiedShape
  face?: UnspecifiedShape
  /** an occurrence locator {path: [instance, …, leaf]}; answers {occurrence: OccurrenceJson without members, solid, family, or linked} */
  occurrence?: UnspecifiedShape
  point?: UnspecifiedShape
}

export interface QueryResolveResult {
  epoch: number
  generation: number
}

/**
 * `hew.query.scene` (v1) — The document tree with per-entity summaries.
 * Tier: Required · Class: read-only · Served: kernel
 * Refusals: none.
 */
export interface QuerySceneParams {}

export interface QuerySceneResult {
  components: unknown[]
  document: UnspecifiedShape
  epoch: number
  generation: number
  guides: unknown[]
  materials: unknown[]
  /** what the document holds from a newer Hew than this build understands, kept as it is when the file is saved */
  newer_data?: { features: ({ approx: boolean; name: string | null; owners: number; rule: "keep" | "tied" | "readonly"; since: string | null })[]; leftovers: ({ feature: string; label_key: string; owner_sid: string | null })[]; readonly_owners: number; touched: number }
  /** each sketch's id, plane, regions, curves and edges; a detached sketch (a shape drawn with `detached`, in no plane's arrangement) also carries "detached": true */
  sketches: unknown[]
  tags: unknown[]
  tree: unknown[]
}

/**
 * `hew.query.signature` (v1) — Whether two objects are the same part or mirrored twins: one object's shape and mirror hashes, and its part frame.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: unknown_entity, unknown_occurrence, not_an_object, no_part_frame, too_many_occurrences
 */
export interface QuerySignatureParams {
  /** a world node's public id */
  id?: string
  /** an occurrence path, instances first and the node last */
  path?: string[]
}

export interface QuerySignatureResult {
  epoch: number
  /** the part's face frame (l ≥ w ≥ t, right-handed), as hew.query.part_frame reports it without a hew.part / frame override; origin is the part's minimum corner in that frame and extents its size along x, y, z, so the frame's center is origin + extents / 2 along the axes */
  frame: { extents: [number, number, number]; origin: [number, number, number]; x: [number, number, number]; y: [number, number, number]; z: [number, number, number] }
  generation: number
  /** the shape hash of the object's mirror image: a.shape == b.mirror means a and b are mirrored twins */
  mirror: string
  /** SHA-256, lowercase hex */
  shape: string
  /** shape == mirror: the part is its own mirror image */
  symmetric: boolean
}

/**
 * `hew.query.topology` (v1) — One object's vertices, faces, and edges with their adjacency, planes, and analytic curves.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: unknown_entity, unknown_occurrence, not_an_object
 */
export interface QueryTopologyParams {
  /** a world node's public id */
  id?: string
  /** an occurrence path, instances first and the node last */
  path?: string[]
  /** defaults to world; local is the node's own frame (an instance's definition coordinates) */
  space?: "world" | "local"
}

export interface QueryTopologyResult {
  edges: UnspecifiedShape[]
  epoch: number
  faces: UnspecifiedShape[]
  generation: number
  object: string
  vertices: [number, number, number][]
}

/**
 * `hew.scenes.add` (v1) — Add a Scene capturing the document's current view state. Records no undo entry (§6.4).
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: duplicate_scene_name, empty_scene_name, unknown_scene
 */
export interface ScenesAddParams {
  /** insert after this Scene's id; appended at the end when omitted */
  after?: string
  /** an explicit camera to capture — no named-view shorthand, a Scene captures a concrete eye/target, not a fitted view; when omitted and the camera property is captured, falls back to the document's own saved working camera */
  camera?: { eye: [number, number, number]; fov_deg?: number; parallel_height?: number; projection?: "perspective" | "parallel"; target: [number, number, number]; up?: [number, number, number] }
  description?: string
  /** opaque editor display toggles: stored and returned, never interpreted by the kernel */
  display?: { axes: boolean; grid: boolean; guides: boolean }
  /** must be non-empty and unused; auto-named "Scene N" when omitted */
  name?: string
  /** which of the five capturable properties to (re-)capture; each defaults to true */
  properties?: { camera?: boolean; display?: boolean; hidden_nodes?: boolean; hidden_tags?: boolean; section?: boolean }
}

export interface ScenesAddResult {
  id: string
  name: string
  sid: number
}

/**
 * `hew.scenes.apply` (v1) — Apply a Scene: write its captured camera/hidden-set/section state into the document. Records no undo entry (§6.4).
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_scene
 */
export interface ScenesApplyParams {
  id: string
}

export interface ScenesApplyResult {
  camera?: { eye: [number, number, number]; fov_deg: number; parallel_height: number; projection: "perspective" | "parallel"; target: [number, number, number]; up: [number, number, number] }
  hidden_instance_ids?: string[]
  hidden_object_ids?: string[]
  /** null means captured-but-no-plane-placed */
  section?: null | { active: boolean; normal: [number, number, number]; origin: [number, number, number] }
}

/**
 * `hew.scenes.describe` (v1) — Set a Scene's free-text description. Records no undo entry (§6.4).
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_scene
 */
export interface ScenesDescribeParams {
  description: string
  id: string
}

export interface ScenesDescribeResult {}

/**
 * `hew.scenes.list` (v1) — Every Scene, in tab order.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: none.
 */
export interface ScenesListParams {}

export interface ScenesListResult {
  scenes: ({ camera?: { eye: [number, number, number]; fov_deg: number; parallel_height: number; projection: "perspective" | "parallel"; target: [number, number, number]; up: [number, number, number] }; delay_s?: number | null; description: string; display?: { axes: boolean; grid: boolean; guides: boolean }; id: string; name: string; props: { camera: boolean; display: boolean; hidden_nodes: boolean; hidden_tags: boolean; section: boolean }; section?: null | { active: boolean; normal: [number, number, number]; origin: [number, number, number] }; sid: number; transition_s?: number | null; view_style?: { axes: boolean; background: [number, number, number]; ground: [number, number, number] | null; sky: [number, number, number] | null } })[]
}

/**
 * `hew.scenes.remove` (v1) — Delete a Scene. Records no undo entry (§6.4).
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_scene
 */
export interface ScenesRemoveParams {
  id: string
}

export interface ScenesRemoveResult {}

/**
 * `hew.scenes.rename` (v1) — Rename a Scene. Records no undo entry (§6.4).
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_scene, duplicate_scene_name, empty_scene_name
 */
export interface ScenesRenameParams {
  id: string
  name: string
}

export interface ScenesRenameResult {}

/**
 * `hew.scenes.reorder` (v1) — Move a Scene to a new position in tab order. Records no undo entry (§6.4).
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_scene
 */
export interface ScenesReorderParams {
  id: string
  /** tab-order position; clamped to the end for an out-of-range index, never refused */
  index: number
}

export interface ScenesReorderResult {}

/**
 * `hew.scenes.update` (v1) — Re-capture a Scene's properties from the document's current state, and/or set its own transition and delay times. Records no undo entry (§6.4).
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_scene
 */
export interface ScenesUpdateParams {
  /** an explicit camera to capture — no named-view shorthand, a Scene captures a concrete eye/target, not a fitted view; when omitted and the camera property is captured, falls back to the document's own saved working camera */
  camera?: { eye: [number, number, number]; fov_deg?: number; parallel_height?: number; projection?: "perspective" | "parallel"; target: [number, number, number]; up?: [number, number, number] }
  /** the Scene's own delay in seconds; null returns it to the document's own */
  delay_s?: number | null
  /** opaque editor display toggles: stored and returned, never interpreted by the kernel */
  display?: { axes: boolean; grid: boolean; guides: boolean }
  id: string
  /** which of the five capturable properties to (re-)capture; each defaults to true */
  properties?: { camera?: boolean; display?: boolean; hidden_nodes?: boolean; hidden_tags?: boolean; section?: boolean }
  /** the Scene's own transition time in seconds; null returns it to the document's own */
  transition_s?: number | null
}

export interface ScenesUpdateResult {}

/**
 * `hew.selection.clear` (v1) — Clear the app's selection.
 * Tier: Standard · Class: read-only · Served: host
 * Refusals: host_capability_missing
 */
export interface SelectionClearParams {}

export interface SelectionClearResult {
  epoch: number
  generation: number
  /** public ids in pick order; index 0 is the primary */
  ids: string[]
  primary: string | null
}

/**
 * `hew.selection.get` (v1) — The app's selection: public ids in pick order, the primary first. A drafting selection reads as empty.
 * Tier: Standard · Class: read-only · Served: host
 * Refusals: host_capability_missing
 */
export interface SelectionGetParams {}

export interface SelectionGetResult {
  epoch: number
  generation: number
  /** public ids in pick order; index 0 is the primary */
  ids: string[]
  primary: string | null
}

/**
 * `hew.selection.set` (v1) — Change the app's selection: replace it (the default), or add, subtract, or toggle the named entities. Objects, groups, instances, sketches, guides, and annotations mix in any count. Hidden entities refuse.
 * Tier: Standard · Class: read-only · Served: host
 * Refusals: unknown_entity, selection_target_not_visible, host_capability_missing
 */
export interface SelectionSetParams {
  /** The same as `ids`; give one of the two, not both. */
  id?: string
  /** objects, groups, instances, sketches, guides, and annotations, in pick order */
  ids?: string[]
  /** defaults to replace */
  mode?: "replace" | "add" | "subtract" | "toggle"
}

export interface SelectionSetResult {
  epoch: number
  generation: number
  /** public ids in pick order; index 0 is the primary */
  ids: string[]
  primary: string | null
}

/**
 * `hew.sketch.copy` (v1) — Copy drawing units on a plane by an offset.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_unit, draft_boundary_edge_touched, unknown_sketch, unknown_entity, locator_missed, ambiguous_locator, point_off_plane, degenerate_segment, locked_node, newer_node
 */
export interface SketchCopyParams {
  offset: [number, number, number]
  /** HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>} */
  plane: UnspecifiedShape
  /** unit keys from hew.sketch.units: isl_<hex16> (an island: all its edges), edg_<hex16> (one edge), crv_<hex16> (every facet of one circle), rgn_<hex16> (a region's ring edges that are drawing edges) */
  units: string[]
}

export interface SketchCopyResult {
  /** present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed */
  faces_closed?: string[]
  /** present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags) */
  solid?: { grew: boolean; object_id: string }
  /** the plane units the call touched: every drawing edge lying along what was drawn, then every region whose boundary carries it */
  units: ({ detached?: boolean; key: string; kind: "edge" | "region"; object_id?: string; sketch_id?: string; store: "topology" | "owned" | "free" })[]
}

/**
 * `hew.sketch.delete` (v1) — Delete drawing units from a plane.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_unit, draft_boundary_edge_touched, unknown_sketch, unknown_entity, locator_missed, ambiguous_locator, point_off_plane, degenerate_segment, locked_node, newer_node
 */
export interface SketchDeleteParams {
  /** HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>} */
  plane: UnspecifiedShape
  /** unit keys from hew.sketch.units: isl_<hex16> (an island: all its edges), edg_<hex16> (one edge), crv_<hex16> (every facet of one circle), rgn_<hex16> (a region's ring edges that are drawing edges) */
  units: string[]
}

export interface SketchDeleteResult {
  /** the plane units the call touched: every drawing edge lying along what was drawn, then every region whose boundary carries it */
  units: ({ detached?: boolean; key: string; kind: "edge" | "region"; object_id?: string; sketch_id?: string; store: "topology" | "owned" | "free" })[]
}

/**
 * `hew.sketch.draw_arc` (v1) — Draw an arc on a plane spec. On a face of a locked Object the shape is drawn detached, as if `detached: true`.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: point_off_plane, degenerate_curve, degenerate_segment, unknown_sketch, endpoint_near_miss, segments_above_cap, unknown_entity, locator_missed, ambiguous_locator, curve_claim_off_loop, unknown_object, unknown_component, unknown_face, point_not_on_face, would_corrupt, unexpected_region_count, locked_node, newer_node
 */
export interface SketchDrawArcParams {
  center: [number, number, number] | UnspecifiedShape
  /** how the arc's ends are closed: "open" (default, a bare arc), "pie" (closed wedge — two radii to the center), or "segment" (closed circular segment — the chord). "pie"/"segment" commit a closed profile (a region in plane/sketch mode, a SplitFaceInner loop in face mode) like draw_rect/draw_circle, and need at least 2 segments (see "segments"). Must be "open" when the sweep is a full turn (already closed). */
  close?: "open" | "pie" | "segment"
  /** keep the shape detached: it joins no face or drawing on its plane, and extruding it always makes a new Object; default false. Refused (invalid params) with a {sketch} plane spec, whose own flag decides */
  detached?: boolean
  /** radians */
  end_angle: number
  /** refuse unexpected_region_count, drawing nothing, unless the result would list exactly one region. Invalid for a draw on a face, which lists none; a detached draw is counted. */
  expect?: "one_region"
  /** HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>} */
  plane: UnspecifiedShape
  radius: number
  /** facet count; defaults proportionally to the sweep, capped at MAX_CIRCLE_SEGMENTS = 1024. A single chord (1) is fine for close: "open", but close: "pie"/"segment" needs at least 2 — a single chord can't form a non-degenerate closed loop — and the proportional default is floored at 2 for those modes too. */
  segments?: number
  /** radians */
  start_angle: number
}

export type SketchDrawArcResult = { curve_id?: string; faces_closed?: string[]; region_id?: string; region_ids: string[]; sketch: string; solid?: { grew: boolean; object_id: string } } | { faces_closed?: string[]; object_id: string; solid?: { grew: boolean; object_id: string }; units: ({ detached?: boolean; key: string; kind: "edge" | "region"; object_id?: string; sketch_id?: string; store: "topology" | "owned" | "free" })[] }

/**
 * `hew.sketch.draw_circle` (v1) — Draw a circle on a plane spec. On a face of a locked Object the shape is drawn detached, as if `detached: true`.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: point_off_plane, degenerate_curve, degenerate_segment, unknown_sketch, segments_below_floor, segments_above_cap, unknown_entity, locator_missed, ambiguous_locator, curve_claim_off_loop, unknown_object, unknown_component, unknown_face, point_not_on_face, would_corrupt, unexpected_region_count, locked_node, newer_node
 */
export interface SketchDrawCircleParams {
  center: [number, number, number] | UnspecifiedShape
  /** keep the shape detached: it joins no face or drawing on its plane, and extruding it always makes a new Object; default false. Refused (invalid params) with a {sketch} plane spec, whose own flag decides */
  detached?: boolean
  /** refuse unexpected_region_count, drawing nothing, unless the result would list exactly one region. Invalid for a draw on a face, which lists none; a detached draw is counted. */
  expect?: "one_region"
  /** HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>} */
  plane: UnspecifiedShape
  radius: number
  /** facet count; defaults to 48, must fall in [MIN_CIRCLE_SEGMENTS, MAX_CIRCLE_SEGMENTS] = [24, 1024] */
  segments?: number
}

export type SketchDrawCircleResult = { curve_id?: string; faces_closed?: string[]; region_id?: string; region_ids: string[]; sketch: string; solid?: { grew: boolean; object_id: string } } | { faces_closed?: string[]; object_id: string; solid?: { grew: boolean; object_id: string }; units: ({ detached?: boolean; key: string; kind: "edge" | "region"; object_id?: string; sketch_id?: string; store: "topology" | "owned" | "free" })[] }

/**
 * `hew.sketch.draw_line` (v1) — Draw a line (chain) on a plane spec. On a face of a locked Object the shape is drawn detached, as if `detached: true`.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: point_off_plane, degenerate_segment, unknown_sketch, endpoint_near_miss, unknown_entity, locator_missed, ambiguous_locator, unknown_object, unknown_component, unknown_face, point_not_on_face, would_corrupt, unexpected_region_count, locked_node, newer_node
 */
export interface SketchDrawLineParams {
  /** keep the shape detached: it joins no face or drawing on its plane, and extruding it always makes a new Object; default false. Refused (invalid params) with a {sketch} plane spec, whose own flag decides */
  detached?: boolean
  /** refuse unexpected_region_count, drawing nothing, unless the result would list exactly one region. Invalid for a draw on a face, which lists none; a detached draw is counted. */
  expect?: "one_region"
  /** HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>} */
  plane: UnspecifiedShape
  points: ([number, number, number] | UnspecifiedShape)[]
}

export type SketchDrawLineResult = { curve_id?: string; faces_closed?: string[]; region_id?: string; region_ids: string[]; sketch: string; solid?: { grew: boolean; object_id: string } } | { faces_closed?: string[]; object_id: string; solid?: { grew: boolean; object_id: string }; units: ({ detached?: boolean; key: string; kind: "edge" | "region"; object_id?: string; sketch_id?: string; store: "topology" | "owned" | "free" })[] }

/**
 * `hew.sketch.draw_polygon` (v1) — Draw a regular N-gon on a plane spec. On a face of a locked Object the shape is drawn detached, as if `detached: true`.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: point_off_plane, degenerate_curve, degenerate_segment, unknown_sketch, unknown_entity, locator_missed, ambiguous_locator, sides_above_cap, unknown_object, unknown_component, unknown_face, point_not_on_face, would_corrupt, unexpected_region_count, locked_node, newer_node
 */
export interface SketchDrawPolygonParams {
  center: [number, number, number] | UnspecifiedShape
  /** keep the shape detached: it joins no face or drawing on its plane, and extruding it always makes a new Object; default false. Refused (invalid params) with a {sketch} plane spec, whose own flag decides */
  detached?: boolean
  /** refuse unexpected_region_count, drawing nothing, unless the result would list exactly one region. Invalid for a draw on a face, which lists none; a detached draw is counted. */
  expect?: "one_region"
  /** HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>} */
  plane: UnspecifiedShape
  radius: number
  sides: number
}

export type SketchDrawPolygonResult = { curve_id?: string; faces_closed?: string[]; region_id?: string; region_ids: string[]; sketch: string; solid?: { grew: boolean; object_id: string } } | { faces_closed?: string[]; object_id: string; solid?: { grew: boolean; object_id: string }; units: ({ detached?: boolean; key: string; kind: "edge" | "region"; object_id?: string; sketch_id?: string; store: "topology" | "owned" | "free" })[] }

/**
 * `hew.sketch.draw_rect` (v1) — Draw an axis-aligned rectangle on a plane spec. On a face of a locked Object the shape is drawn detached, as if `detached: true`.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: point_off_plane, degenerate_segment, unknown_sketch, unknown_entity, locator_missed, ambiguous_locator, unknown_object, unknown_component, unknown_face, point_not_on_face, would_corrupt, unexpected_region_count, locked_node, newer_node
 */
export interface SketchDrawRectParams {
  corner_a: [number, number, number] | UnspecifiedShape
  corner_b: [number, number, number] | UnspecifiedShape
  /** keep the shape detached: it joins no face or drawing on its plane, and extruding it always makes a new Object; default false. Refused (invalid params) with a {sketch} plane spec, whose own flag decides */
  detached?: boolean
  /** refuse unexpected_region_count, drawing nothing, unless the result would list exactly one region. Invalid for a draw on a face, which lists none; a detached draw is counted. */
  expect?: "one_region"
  /** HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>} */
  plane: UnspecifiedShape
}

export type SketchDrawRectResult = { curve_id?: string; faces_closed?: string[]; region_id?: string; region_ids: string[]; sketch: string; solid?: { grew: boolean; object_id: string } } | { faces_closed?: string[]; object_id: string; solid?: { grew: boolean; object_id: string }; units: ({ detached?: boolean; key: string; kind: "edge" | "region"; object_id?: string; sketch_id?: string; store: "topology" | "owned" | "free" })[] }

/**
 * `hew.sketch.move` (v1) — Move drawing units (islands, edges, circles, regions) on a plane by an offset.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_unit, draft_boundary_edge_touched, unknown_sketch, unknown_entity, locator_missed, ambiguous_locator, point_off_plane, degenerate_segment, locked_node, newer_node
 */
export interface SketchMoveParams {
  /** translation [x, y, z] in meters; must stay in the plane */
  offset: [number, number, number]
  /** HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>} */
  plane: UnspecifiedShape
  /** unit keys from hew.sketch.units: isl_<hex16> (an island: all its edges), edg_<hex16> (one edge), crv_<hex16> (every facet of one circle), rgn_<hex16> (a region's ring edges that are drawing edges) */
  units: string[]
}

export interface SketchMoveResult {
  /** present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed */
  faces_closed?: string[]
  /** present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags) */
  solid?: { grew: boolean; object_id: string }
  /** the plane units the call touched: every drawing edge lying along what was drawn, then every region whose boundary carries it */
  units: ({ detached?: boolean; key: string; kind: "edge" | "region"; object_id?: string; sketch_id?: string; store: "topology" | "owned" | "free" })[]
}

/**
 * `hew.sketch.offset` (v1) — Offset a region boundary within its sketch, or a face or plane region by its unit key.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: unknown_region, malformed_region, offset_too_small, offset_collapsed, unknown_sketch, unknown_entity, unknown_unit, draft_boundary_edge_touched, locked_node, newer_node
 */
export interface SketchOffsetParams {
  /** positive grows the material, negative shrinks it */
  distance: number
  /** HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>} */
  plane?: UnspecifiedShape
  /** a sketch region id; with `plane`, a region unit key rgn_<hex16> from hew.sketch.units (a face or plane region) */
  region: string
}

export type SketchOffsetResult = { curve_ids: string[]; region_id?: string; region_ids: string[]; sketch: string } | { faces_closed?: string[]; solid?: { grew: boolean; object_id: string }; units: ({ detached?: boolean; key: string; kind: "edge" | "region"; object_id?: string; sketch_id?: string; store: "topology" | "owned" | "free" })[] }

/**
 * `hew.sketch.rotate` (v1) — Rotate drawing units on a plane about the plane normal through a point.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_unit, draft_boundary_edge_touched, unknown_sketch, unknown_entity, locator_missed, ambiguous_locator, point_off_plane, degenerate_segment, locked_node, newer_node
 */
export interface SketchRotateParams {
  /** radians, counter-clockwise seen from the plane normal side */
  angle: number
  axis_point: [number, number, number] | UnspecifiedShape
  /** HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>} */
  plane: UnspecifiedShape
  /** unit keys from hew.sketch.units: isl_<hex16> (an island: all its edges), edg_<hex16> (one edge), crv_<hex16> (every facet of one circle), rgn_<hex16> (a region's ring edges that are drawing edges) */
  units: string[]
}

export interface SketchRotateResult {
  /** present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed */
  faces_closed?: string[]
  /** present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags) */
  solid?: { grew: boolean; object_id: string }
  /** the plane units the call touched: every drawing edge lying along what was drawn, then every region whose boundary carries it */
  units: ({ detached?: boolean; key: string; kind: "edge" | "region"; object_id?: string; sketch_id?: string; store: "topology" | "owned" | "free" })[]
}

/**
 * `hew.sketch.scale` (v1) — Scale drawing units on a plane about a center, uniformly or per axis.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_unit, draft_boundary_edge_touched, unknown_sketch, unknown_entity, locator_missed, ambiguous_locator, point_off_plane, degenerate_segment, locked_node, newer_node
 */
export interface SketchScaleParams {
  center: [number, number, number] | UnspecifiedShape
  /** uniform scale; give this or `factors` */
  factor?: number
  /** per-axis [sx, sy, sz] in world axes; must keep the drawing in its plane */
  factors?: [number, number, number]
  /** HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>} */
  plane: UnspecifiedShape
  /** unit keys from hew.sketch.units: isl_<hex16> (an island: all its edges), edg_<hex16> (one edge), crv_<hex16> (every facet of one circle), rgn_<hex16> (a region's ring edges that are drawing edges) */
  units: string[]
}

export interface SketchScaleResult {
  /** present when the edit closed a face on another plane (a loop on one plane is a face, whichever sketches hold its lines): the sketches that now hold such a face; a face a solid consumed in the same step is not listed */
  faces_closed?: string[]
  /** present when the edit's faces enclosed a space and became a solid in the same undo step: the first such solid; `grew` when the shape closed against an existing solid and that solid grew (its new id is `object_id`, carrying the old one's name and tags) */
  solid?: { grew: boolean; object_id: string }
  /** the plane units the call touched: every drawing edge lying along what was drawn, then every region whose boundary carries it */
  units: ({ detached?: boolean; key: string; kind: "edge" | "region"; object_id?: string; sketch_id?: string; store: "topology" | "owned" | "free" })[]
}

/**
 * `hew.sketch.units` (v1) — List a plane's drawing as units: islands of edges (with where each is stored) and regions.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: unknown_sketch, unknown_entity, locator_missed, ambiguous_locator
 */
export interface SketchUnitsParams {
  /** HEW_API.md §7 plane spec: {ground:true} | {origin,normal[,x_axis]} | {face:<locator>} | {sketch:<id>}. A plane or face spec lists the plane's arrangement, which no detached sketch joins; {sketch:<id>} on a detached sketch lists exactly that sketch */
  plane: UnspecifiedShape
}

export interface SketchUnitsResult {
  regions: { extrudable: boolean; face?: UnspecifiedShape; holes: [number, number, number][][]; key: string; object_id?: string; outer: [number, number, number][] }[]
  units: ({ edges: ({ a: [number, number, number]; b: [number, number, number]; curve?: { center?: [number, number, number]; key?: string; radius?: number }; detached?: boolean; key: string; object_id?: string; sketch_id?: string; store: "topology" | "owned" | "free" })[]; key: string })[]
}

/**
 * `hew.solid.bake` (v1) — Replace a smoothed object's cage with its Smooth surface and clear the level.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: amount_out_of_range, smooth_too_dense, shape_degenerate, unknown_object, unknown_component, unknown_entity, locked_node, newer_node
 * Preview: Smooth (`smooth`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface SolidBakeParams {
  /** The same as `object`; give one of the two, not both. */
  id?: string
  /** an object id */
  object?: string
}

export interface SolidBakeResult {
  object_id: string
}

/**
 * `hew.solid.cap` (v1) — Close an open object's flat openings with faces; an object closed all round becomes a solid.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: object_is_solid, unknown_component, unknown_entity, explode_session_scope, invalid, unknown_rim, rim_not_planar, rim_self_intersecting, cap_would_be_coplanar, non_manifold_rim, caps_overlap, locked_node, newer_node
 */
export interface SolidCapParams {
  /** The same as `object`; give one of the two, not both. */
  id?: string
  /** obj_ id (a world object or a component member) */
  object?: string
  /** indices into the object's hew.doc.health rims; omitted = every cappable rim (when none is, all of them, so the refusal says why) */
  rims?: number[]
}

export interface SolidCapResult {
  /** the object is now a solid */
  closed: boolean
  /** faces added (face tokens cap.1, cap.2, ... in a transaction) */
  faces: number
  object_id: string
  /** an island the caps closed was inside out, so that island's faces were turned over (a cavity inside another island is left as is) */
  reversed: boolean
}

/**
 * `hew.solid.chamfer` (v1) — Chamfer the edges of a solid, or chamfer a 2D corner, as the Fillet tool's Chamfer mode does.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: radius_too_large, profile_too_wide, edge_is_smooth, blend_needs_solid, unsupported_vertex, blend_faces_flush, blend_degenerate, unsupported_edge, obstructed, segments_out_of_range, non_uniform_instance, stop_out_of_range, corner_not_blendable, corner_is_straight, corner_radius_too_large, corner_leaves_face, edges_span_objects, unknown_object, unknown_face, unknown_entity, locator_missed, ambiguous_locator, angle_does_not_fit, locked_node, newer_node
 * Preview: Fillet and Chamfer (`fillet`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface SolidChamferParams {
  /** radians measured from the primary face; with `distance` */
  angle?: number
  /** a 2D corner instead of solid edges: {sketch: <sketch id>, at: [x,y,z]} for a drawn corner, or {face: <face locator>, at: [x,y,z]} for a corner of a shape drawn on a face */
  corner?: { at: [number, number, number]; face?: UnspecifiedShape; sketch?: string }
  /** three-way corners; default "mitered" */
  corners?: "mitered" | "flat"
  /** meters on both faces, or on the primary face when `angle` is given */
  distance?: number
  /** [a, b] meters: a on the primary face, b on the other */
  distances?: [number, number]
  /** solid edges to blend, all on one object */
  edges?: UnspecifiedShape[]
  /** face locator of the face that takes `distances[0]` (or `distance` with `angle`) */
  primary?: UnspecifiedShape
  /** default "tangent": each located edge extends along the smooth chain a click on it would take; where that chain runs round the end of an earlier fillet and does not fit the size, it stops before that end */
  propagate?: "tangent" | "none"
  /** meters left sharp at the start and end of the chain */
  stops?: { end?: number; start?: number }
}

export interface SolidChamferResult {
  blend_ids?: number[]
  /** ids of blends the command left as plain geometry, a resized blend that its own resize left plain included */
  converted_blends?: number[]
  /** ids of blends the command grew past an exact pick onto an edge they did not have before (empty when none) */
  extended_blends?: number[]
  /** new blend faces */
  faces?: number
  object_id?: string
  /** ids of other blends the command removed */
  removed_blends?: number[]
  /** a corner of a world sketch: the sketch */
  sketch_id?: string
}

/**
 * `hew.solid.deform` (v1) — Twist, bend or taper a solid along its bounding box, or bend it along a path, as the Deform tool does.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: self_intersecting, shape_needs_solid, amount_out_of_range, shape_degenerate, unknown_object, unknown_entity, unknown_face, locator_missed, ambiguous_locator, follow_me_in_component_unsupported, unimplemented, locked_node, newer_node
 * Preview: Deform (`deform`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface SolidDeformParams {
  /** twist or bend, radians: |twist| ≤ 4π, |bend| ≤ 2π */
  angle?: number
  /** bend_to_path: the straight line mapped onto the path */
  base?: { from: UnspecifiedShape; to: UnspecifiedShape }
  /** the moving end of the object's world bounding box (twist, bend, taper); the opposite face stays fixed */
  end?: UnspecifiedShape
  /** The same as `object`; give one of the two, not both. */
  id?: string
  mode: "twist" | "bend" | "taper" | "bend_to_path"
  /** a world object id */
  object?: string
  /** bend_to_path: {"curve": <sketch curve id>} or {"face": <face locator>} (its boundary loop) */
  path?: UnspecifiedShape
  /** taper: the moving end's scale */
  ratio?: number
  /** bands along the axis (twist/bend default one per 15°, at least 4; taper 1); the object is also cut through every vertex so no face spans one; for bend_to_path, bands per path segment (default 4) */
  stations?: number
  /** bend only: the cross axis it bends toward; default the one closest to -z, or +x for a vertical axis */
  toward?: UnspecifiedShape
}

export interface SolidDeformResult {
  object_id: string
}

/**
 * `hew.solid.delete_faces` (v1) — Remove faces from an open object; islands cut loose become objects of their own. Solids refuse.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: object_is_solid, unknown_component, unknown_entity, explode_session_scope, invalid, unknown_face, last_definition_member, locator_missed, ambiguous_locator, face_token_unknown, face_token_stale, locked_node, newer_node
 */
export interface SolidDeleteFacesParams {
  /** faces of that object; omitted = every face, which deletes the object (a component member too, unless it is its component's last object: last_definition_member) */
  faces?: UnspecifiedShape[]
  /** The same as `object`; give one of the two, not both. */
  id?: string
  object?: string
}

export interface SolidDeleteFacesResult {
  /** every face went, so the object was deleted */
  deleted: boolean
  object_id: string
  /** islands cut loose, now objects of their own */
  object_ids: string[]
}

/**
 * `hew.solid.delete_imprint` (v1) — Kept for compatibility: delete a drawn shape (sub-face or chord island) back into its face; hew.sketch.delete is the general form.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: not_in_plane, not_an_imprint, draft_boundary_edge_touched, unknown_object, unknown_entity, locator_missed, ambiguous_locator, face_token_unknown, face_token_stale, locked_node, newer_node
 */
export interface SolidDeleteImprintParams {
  /** HEW_API.md §5.2 face locator ({object,at} | {object,ray} | {"$face":"label#key"}) naming a sub-face; {object,at} also picks a CHORD when the point lies on one of its lines (a chord is tried first, then the sub-face containing the point) */
  imprint: UnspecifiedShape
}

export interface SolidDeleteImprintResult {
  object_id: string
}

/**
 * `hew.solid.extrude` (v1) — Extrude a region into a new Object, consuming the profile, or an outline given inline into a new Object.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: distance_too_small, degenerate_geometry, unknown_region, region_has_no_face, unknown_sketch, unknown_entity, unknown_unit, region_not_pushable, region_touches_hole, unknown_material, locked_node, newer_node
 */
export interface SolidExtrudeParams {
  distance: number
  /** painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints */
  material?: string | null
  /** set on every node the result names, as hew.entity.rename would, in the same undo step */
  name?: string
  /** in place of `region` (exactly one of the two): {plane: {origin, normal}, loops: [[[x,y,z], ...], ...]} in world coordinates, the first loop the outer boundary, later loops holes, straight segments only. `distance` runs along the plane normal. The result is always one new Object: nothing is push/pulled or merged. `plane` does not go beside it */
  outline?: UnspecifiedShape
  /** HEW_API.md §7 plane spec naming the drafting context a unit-key `region` belongs to. A region over no face extrudes as a new Object; a region that is a face of a solid push/pulls that face (result as hew.solid.push_pull); a region over a face that cannot hold it refuses region_not_pushable */
  plane?: UnspecifiedShape
  /** a sketch region id; with `plane`, a region unit key rgn_<hex16> from hew.sketch.units */
  region?: string
  /** tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step */
  tags?: string[][]
}

export interface SolidExtrudeResult {
  object_id?: string
  /** a through-cut's resulting pieces (unit-key form over a face, as hew.solid.push_pull) */
  object_ids?: string[]
}

/**
 * `hew.solid.fillet` (v1) — Round, cove, bullnose or profile the edges of a solid, or round a 2D corner, as the Fillet tool does.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: radius_too_large, profile_too_wide, edge_is_smooth, blend_needs_solid, unsupported_vertex, blend_faces_flush, blend_degenerate, unsupported_edge, obstructed, segments_out_of_range, non_uniform_instance, stop_out_of_range, corner_not_blendable, corner_is_straight, corner_radius_too_large, corner_leaves_face, edges_span_objects, unknown_object, unknown_face, unknown_entity, locator_missed, ambiguous_locator, profile_needs_convex_edge, bullnose_needs_parallel_sides, invalid_profile, unknown_profile, load_failed, host_capability_missing, locked_node, newer_node
 * Preview: Fillet and Chamfer (`fillet`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface SolidFilletParams {
  /** a 2D corner instead of solid edges: {sketch: <sketch id>, at: [x,y,z]} for a drawn corner, or {face: <face locator>, at: [x,y,z]} for a corner of a shape drawn on a face */
  corner?: { at: [number, number, number]; face?: UnspecifiedShape; sketch?: string }
  /** three-way corners; default "rolled" */
  corners?: "rolled" | "mitered"
  /** solid edges to blend, all on one object */
  edges?: UnspecifiedShape[]
  /** round only: a radius at an arc length along the chain (variable radius) */
  handles?: { at: number; radius: number }[]
  /** "round" (default), "cove", "bullnose", a built-in id such as "builtin:ogee", or a Library profile's id */
  profile?: string
  /** default "tangent": each located edge extends along the smooth chain a click on it would take; where that chain runs round the end of an earlier fillet and does not fit the size, it stops before that end */
  propagate?: "tangent" | "none"
  /** meters; required except for a bullnose or a profile */
  radius?: number
  /** facets across the arc: 2 to 96 for an edge round, cove or bullnose, 1 to 96 for a profile, up to 1024 for a 2D corner; default the drawing tools' count for the edge's turn at this radius */
  segments?: number
  /** meters left sharp at the start and end of the chain */
  stops?: { end?: number; start?: number }
  /** profiles only, meters on the bearing face (replaces radius) */
  width?: number
}

export interface SolidFilletResult {
  blend_ids?: number[]
  /** ids of blends the command left as plain geometry, a resized blend that its own resize left plain included */
  converted_blends?: number[]
  /** ids of blends the command grew past an exact pick onto an edge they did not have before (empty when none) */
  extended_blends?: number[]
  /** new blend faces */
  faces?: number
  object_id?: string
  /** ids of other blends the command removed */
  removed_blends?: number[]
  /** a corner of a world sketch: the sketch */
  sketch_id?: string
}

/**
 * `hew.solid.follow_me` (v1) — Sweep a profile along an edge-chain path, as the tool does.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: empty_path, unknown_path_edge, path_branches, path_disconnected, path_segment_too_short, profile_not_perpendicular, follow_me_in_component_unsupported, path_detached_from_profile, path_reverses, path_too_tight, profile_too_wide_for_corner, profile_crosses_axis, partial_sweep_on_pole, sweep_self_intersects, sweep_degenerate, twist_needs_open_path, unknown_region, unknown_object, unknown_face, unknown_entity, locator_missed, ambiguous_locator, unimplemented, unknown_material, locked_node, newer_node
 * Preview parameters: twist, end_scale, stations, from Follow Me twist and scale (`follow-me-twist`). A production build refuses them `preview_only`.
 */
export interface SolidFollowMeParams {
  /** scale of the end profile relative to the start (1 = none); open paths only */
  end_scale?: number
  /** painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints */
  material?: string | null
  /** set on every node the result names, as hew.entity.rename would, in the same undo step */
  name?: string
  path: { edges: unknown[] } | { face: UnspecifiedShape } | { curve: string }
  profile: string | { face: UnspecifiedShape }
  /** stations per path segment; default one per 15° of twist */
  stations?: number
  /** tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step */
  tags?: string[][]
  /** total twist over the swept length, radians (right-hand rule about the path); open paths only */
  twist?: number
}

export interface SolidFollowMeResult {
  object_id: string
}

/**
 * `hew.solid.from_faces` (v1) — Make a solid from drawn faces that enclose a space (Make Solid on sketches), first filling the faces the named sketches' lines can close; a shape closed against a solid grows it.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: faces_not_closed, loop_not_planar, faces_not_solid, unknown_entity, unknown_material, locked_node, newer_node
 */
export interface SolidFromFacesParams {
  /** painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints */
  material?: string | null
  /** set on every node the result names, as hew.entity.rename would, in the same undo step */
  name?: string
  /** skt_ ids of free sketches; their lines first fill every face they can close (as a draw would), then every face (faced region) they hold, and every face so filled, seeds the search, which gathers every face connected to one through shared edges (two faces with the same loop on one plane are one face: the ordinary one, else the earlier drawn) */
  sketches: string[]
  /** tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step */
  tags?: string[][]
}

export interface SolidFromFacesResult {
  /** the shape closed against an existing solid, which grew into object_id (carrying its name and tags) */
  grew: boolean
  /** the first solid made */
  object_id: string
}

/**
 * `hew.solid.imprints` (v1) — Kept for compatibility: list an object's drawn shapes (sub-faces and chords) per drawing plane; hew.sketch.units is the general form.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: unknown_object, unknown_entity
 */
export interface SolidImprintsParams {
  /** The same as `object`; give one of the two, not both. */
  id?: string
  object?: string
}

export interface SolidImprintsResult {
  /** drawn circles and arcs (whole or cut by other drawing into several runs) on the object's drawing planes: each {closed, curve: {center, radius}, runs: [{at, path}]}, a run that is a chord above carrying that chord's at locator — the whole drawn curve, a circle when closed, else an arc */
  curve_units: { closed: boolean; curve: UnspecifiedShape; runs: UnspecifiedShape[] }[]
  imprints: ({ at: [number, number, number]; curve?: UnspecifiedShape; curves?: unknown[]; holes?: unknown[][]; kind: "sub_face" | "chord"; loop?: unknown[][]; nested?: number; normal?: number[]; path?: unknown[][]; region?: string; unit?: string })[]
}

/**
 * `hew.solid.intersect` (v1) — Boolean intersection of two or more solids: the material in all of them.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: boolean_needs_two, boolean_operand_has_instance, boolean_operand_not_solid, boolean_operand_empty, grouped_operand, degenerate_contact, non_planar_input, degenerate_input, operand_face_not_flat, arrangement_failed, result_too_thin, unknown_object, unknown_group, unknown_instance, unknown_entity, unknown_occurrence, unknown_component, explode_session_scope, face_not_flat, would_unlink, unknown_material, locked_node, newer_node
 */
export interface SolidIntersectParams {
  /** a world node id (obj_/grp_/ins_), or {path: [instance, …, object]}: a definition member through one placement, edited in the definition so every placement follows */
  a?: string | { path: string[] }
  /** a world node id; with a by path, a world object (subtract only, consumed) or {path} to a member of the same definition by the same path */
  b?: string | { path: string[] }
  /** painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints */
  material?: string | null
  /** set on every node the result names, as hew.entity.rename would, in the same undo step */
  name?: string
  /** every node in order, two or more world node ids, instead of a and b: a union of all of them, the first minus the union of the rest, or the intersection of all, as one undo step. Two operands are the a and b call; a path operand, a transient cutter and unlink take a and b */
  operands?: string[]
  /** tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step */
  tags?: string[][]
  /** true: a placement operand (an instance, a member by path, or a group holding one) is unlinked and exploded into plain solids, then joined; its other copies keep the shared solid. Without it such an operand refuses would_unlink. Ignored when no operand is a placement, and in a call with three or more operands, where a placement refuses boolean_operand_has_instance */
  unlink?: boolean
}

export interface SolidIntersectResult {
  /** present with pieces: why the result is several, in words for this operation */
  note?: string
  /** present when the result is a group of pieces: how many */
  pieces?: number
  /** the result node: one object, or a group when the result is several pieces (a Union of operands that only touch, an Intersect of several overlaps) */
  result: string
  /** present only when the boolean's cut left faces narrower than feature_min (0.1 µm): it merged them into their neighbors, moving no point farther than twice feature_min, or kept them when merging could not give a valid solid. Several booleans in one command sum */
  tidied?: { faces_split: number; feature_min: number; max_move: number; points_moved: number; sites: [number, number, number][]; sites_total: number; slivers_kept: number; slivers_merged: number }
  /** present when unlink: true split placements off: the placements exploded */
  unlinked?: string[]
}

/**
 * `hew.solid.loft` (v1) — Skin a new solid through closed shapes in order, optionally to an apex and along rails, as the Loft tool does.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: open_profile, loft_profile_has_hole, loft_needs_two_profiles, loft_too_many_rails, rail_misses_profile, self_intersecting, amount_out_of_range, shape_degenerate, unknown_region, unknown_sketch, unknown_object, unknown_face, unknown_entity, locator_missed, ambiguous_locator, follow_me_in_component_unsupported, unimplemented, unknown_material, locked_node, newer_node
 * Preview: Loft (`loft`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface SolidLoftParams {
  /** [x, y, z] or a derived-point locator: the point the loft ends in */
  apex?: UnspecifiedShape
  /** use up the region profiles: their edges leave the sketch in the same undo step, and an emptied sketch goes away. An edge shared with a region that is not a profile stays, and so does an edge of a rail. Faces and outlines are not affected. Default false */
  consume?: boolean
  /** painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints */
  material?: string | null
  /** set on every node the result names, as hew.entity.rename would, in the same undo step */
  name?: string
  /** closed shapes without holes, in loft order */
  profiles: (string | { face: UnspecifiedShape } | { outline: UnspecifiedShape })[]
  /** up to two paths touching every profile at a vertex or a start marker */
  rails?: UnspecifiedShape[]
  /** per profile: move its correspondence start by this many start candidates: corners where every profile has the same number of corners, else vertices */
  start_offsets?: number[]
  /** stations between consecutive profiles (1 = ruled); default 1 for two shapes without rails, else 8 */
  stations?: number
  /** tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step */
  tags?: string[][]
}

export interface SolidLoftResult {
  /** only with `consume`: indexes into `profiles` of the regions left in place because their sketch is locked; empty when none was */
  kept?: number[]
  object_id: string
}

/**
 * `hew.solid.mark_surface` (v1) — Mark an open object as a surface on purpose (or clear the mark); hew.doc.health keeps listing it, flagged accepted.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: object_is_solid, unknown_entity, locked_node, newer_node
 */
export interface SolidMarkSurfaceParams {
  /** false clears the mark */
  accepted?: boolean
  /** The same as `object`; give one of the two, not both. */
  id?: string
  object?: string
}

export interface SolidMarkSurfaceResult {
  accepted: boolean
  object_id: string
}

/**
 * `hew.solid.mend` (v1) — Mend an open object: merge nearby points, remove zero-width folds, separate pinched parts and fill small gaps, as one undo step.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_component, unknown_entity, explode_session_scope, invalid, unknown_rim, nothing_to_mend, weld_distance_out_of_range, weld_folds_faces, weld_collapses_object, fill_crosses_faces, fill_rim_too_small, cap_would_be_coplanar, still_open, fold_removal_pinches, weld_flips_faces, mend_opens_object, weld_flattens_object, non_manifold_rim, rim_not_planar, locked_node, newer_node
 */
export interface SolidMendParams {
  /** "holes" (default) fills every gap that is a hole; an array of hew.doc.health rim indices fills those; false or null fills none */
  fill?: "holes" | number[] | false | null
  /** remove zero-width folds at open edges (default true) */
  folds?: boolean
  /** The same as `object`; give one of the two, not both. */
  id?: string
  /** obj_ id (a world object or a component member) */
  object?: string
  /** refuse still_open instead of committing a result that is not watertight (default false) */
  require_solid?: boolean
  /** separate pinched parts; islands become objects of their own (default true) */
  split?: boolean
  /** merge points closer than this many meters; omitted or true = the object's default distance, false or null = no merge */
  weld?: number | boolean | null
}

export interface SolidMendResult {
  /** the object is now a solid */
  closed: boolean
  /** faces the merge collapsed, dropped */
  collapsed_faces?: number
  fill_triangles?: number
  filled_rims: number
  /** zero-width folds removed */
  folds_removed?: number
  object_id: string
  /** obj_ ids of the parts cut loose */
  pieces: string[]
  pieces_closed?: number
  reversed?: boolean
  /** zero-width doublings-back cut out of faces while stitching seams */
  seam_folds?: number
  skipped_rims: ({ object?: number; reason?: string; rim?: number | null })[]
  /** edges the Mend left between faces on one plane, made soft so it adds no drawing */
  soft_seams?: number
  split_edges?: number
  split_vertices?: number
  /** of filled_rims, seams closed by stitching */
  stitched_rims?: number
  /** farthest a merged point moved (m) */
  weld_max_move?: number
  /** points merged away */
  welded_vertices: number
}

/**
 * `hew.solid.move_imprint` (v1) — Kept for compatibility: slide a drawn shape (sub-face or chord island) in its plane; hew.sketch.move is the general form.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: not_in_plane, not_an_imprint, draft_boundary_edge_touched, unknown_object, unknown_entity, locator_missed, ambiguous_locator, face_token_unknown, face_token_stale, locked_node, newer_node
 */
export interface SolidMoveImprintParams {
  /** HEW_API.md §5.2 face locator ({object,at} | {object,ray} | {"$face":"label#key"}) naming a sub-face; {object,at} also picks a CHORD when the point lies on one of its lines (a chord is tried first, then the sub-face containing the point) */
  imprint: UnspecifiedShape
  offset: [number, number, number]
}

export interface SolidMoveImprintResult {
  object_id: string
}

/**
 * `hew.solid.project` (v1) — Drape a sketch's shape onto an object's faces, then engrave or emboss it.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: project_misses, project_needs_closed_shape, would_sever, self_intersecting, unsupported_shell_corner, wall_too_thick, shape_needs_solid, amount_out_of_range, shape_degenerate, degenerate_contact, non_planar_input, degenerate_input, unknown_object, unknown_sketch, unknown_component, unknown_entity, locked_node, newer_node
 * Preview: Project (`project`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface SolidProjectParams {
  /** meters; > 0 engraves, < 0 embosses; absent imprints only */
  depth?: number
  /** The same as `object`; give one of the two, not both. */
  id?: string
  /** straight (default) cuts along the projection and can go through a wall; follow offsets along the surface */
  mode?: "straight" | "follow"
  /** the target object id */
  object?: string
  /** region ids of that sketch; default every region */
  regions?: string[]
  /** the sketch whose shape is projected along its normal, toward the object */
  sketch: string
}

export interface SolidProjectResult {
  /** how many faces the imprinted region has */
  faces: number
  object_id: string
}

/**
 * `hew.solid.push_pull` (v1) — Push/pull a face of a solid with the tool's full semantics; a face of a fillet or chamfer resizes or removes that blend, and a face next to one carries the blend along.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: object_not_solid, distance_too_small, would_vanish, non_manifold_result, not_a_sub_face, radius_vanishes, wall_neighbor_non_planar, blend_modified, dependent_blend, radius_too_large, profile_too_wide, unsupported_edge, unsupported_vertex, blend_faces_flush, obstructed, blend_degenerate, unknown_face, unknown_object, unknown_component, grouped_operand, unknown_entity, locator_missed, ambiguous_locator, face_token_unknown, face_token_stale, unknown_occurrence, explode_session_scope, not_an_object, unknown_material, locked_node, newer_node
 */
export interface SolidPushPullParams {
  /** meters in the object's own units (the definition's for a member reached through a path, with no instance scale applied); positive moves the face outward. On a face of a fillet or chamfer along an outside edge, outward shrinks the blend and inward grows it; along an inside corner it is the other way round */
  distance: number
  /** HEW_API.md §5.2 face locator: {object | path, at} | {object | path, ray} | {"$face":"label#key"}; path (or object as {path: [...]}) is an occurrence path [instance, …, object] that reaches a definition member through a placement, every placement following (at and ray stay in the leaf's frame, the definition's coordinates, not world coordinates) */
  face: UnspecifiedShape
  /** painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints */
  material?: string | null
  /** set on every node the result names, as hew.entity.rename would, in the same undo step */
  name?: string
  /** tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step */
  tags?: string[][]
}

export interface SolidPushPullResult {
  /** ids of blends the push left as plain geometry (empty when none) */
  converted_blends?: number[]
  /** the pushed/pulled object, still standing (in-place or sub-face case) */
  object_id?: string
  /** a through-cut's resulting pieces, replacing the source object */
  object_ids?: string[]
  /** ids of blends the push removed (empty when none) */
  removed_blends?: number[]
  /** present only when the boolean's cut left faces narrower than feature_min (0.1 µm): it merged them into their neighbors, moving no point farther than twice feature_min, or kept them when merging could not give a valid solid. Several booleans in one command sum */
  tidied?: { faces_split: number; feature_min: number; max_move: number; points_moved: number; sites: [number, number, number][]; sites_total: number; slivers_kept: number; slivers_merged: number }
}

/**
 * `hew.solid.rejoin` (v1) — Rejoin one seam family of split pieces as a single solid (Model Health's Rejoin as one solid); one undo entry.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_family, not_cappable, rejoin_not_possible, rim_not_planar, rim_self_intersecting, cap_would_be_coplanar, non_manifold_rim, caps_overlap, invalid, degenerate_contact, operand_face_not_flat, arrangement_failed, result_too_thin, boolean_operand_not_solid, boolean_operand_empty, unknown_object, unknown_component, explode_session_scope, locked_node, newer_node
 */
export interface SolidRejoinParams {
  as: "one_solid"
  /** index into the families of hew.doc.health over the whole model (the family a hew.query.occurrences row reports), resolved when the call runs; an index read from a hew.doc.health call with an objects scope may name a different family */
  family: number
}

export interface SolidRejoinResult {
  /** obj_ id of the joined solid; it keeps the largest piece's name, tags, and attributes */
  object: string
  /** present only when the boolean's cut left faces narrower than feature_min (0.1 µm): it merged them into their neighbors, moving no point farther than twice feature_min, or kept them when merging could not give a valid solid. Several booleans in one command sum */
  tidied?: { faces_split: number; feature_min: number; max_move: number; points_moved: number; sites: [number, number, number][]; sites_total: number; slivers_kept: number; slivers_merged: number }
}

/**
 * `hew.solid.remove_blend` (v1) — Remove a fillet or chamfer, restoring the sharp edges, by naming any face of it.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: blend_modified, dependent_blend, unknown_blend, unknown_object, unknown_face, unknown_entity, locator_missed, ambiguous_locator, locked_node, newer_node
 */
export interface SolidRemoveBlendParams {
  /** HEW_API.md §5.2 face locator of any face of the blend */
  face: UnspecifiedShape
}

export interface SolidRemoveBlendResult {
  /** ids of blends the removal left as plain geometry */
  converted_blends?: number[]
  /** ids of blends the removal grew past an exact pick onto an edge they did not have before */
  extended_blends?: number[]
  object_id: string
  /** ids of other blends the removal took with it */
  removed_blends?: number[]
}

/**
 * `hew.solid.remove_degenerate_faces` (v1) — Remove an object's zero-width and sub-tolerance faces, keeping it closed.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: object_is_solid, unknown_component, unknown_entity, explode_session_scope, invalid, nothing_to_remove, locked_node, newer_node
 * Preview: Remove degenerate faces (`remove-degenerate-faces`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface SolidRemoveDegenerateFacesParams {
  /** The same as `object`; give one of the two, not both. */
  id?: string
  /** obj_ id (a world object or a component member) */
  object?: string
}

export interface SolidRemoveDegenerateFacesResult {
  /** faces removed */
  removed: number
}

/**
 * `hew.solid.resize_blend` (v1) — Resize a fillet or chamfer (or switch it between round and chamfer) by naming any face of it.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: blend_modified, dependent_blend, unknown_blend, radius_too_large, blend_degenerate, profile_too_wide, segments_out_of_range, unsupported_edge, unsupported_vertex, blend_faces_flush, obstructed, invalid_profile, unknown_profile, unknown_object, unknown_face, unknown_entity, locator_missed, ambiguous_locator, locked_node, newer_node
 */
export interface SolidResizeBlendParams {
  /** a chamfer's size, the same on both faces; not with distances, radius, profile, width or segments */
  distance?: number
  /** a chamfer's two sizes; not with distance, radius, profile, width or segments */
  distances?: [number, number]
  /** HEW_API.md §5.2 face locator of any face of the blend */
  face: UnspecifiedShape
  /** the shape to resize to: "round" (default), "cove", "bullnose", a built-in id such as "builtin:ogee", or a Library profile's id; not with distance or distances */
  profile?: string
  /** a fillet's size; not with distance or distances */
  radius?: number
  /** facets across the arc: 2 to 96 for a round, cove or bullnose, 1 to 96 for a profile; not with distance or distances */
  segments?: number
  /** a profile's width; not with distance or distances */
  width?: number
}

export interface SolidResizeBlendResult {
  blend_ids?: number[]
  /** ids of blends the command left as plain geometry, a resized blend that its own resize left plain included */
  converted_blends?: number[]
  /** ids of blends the command grew past an exact pick onto an edge they did not have before (empty when none) */
  extended_blends?: number[]
  /** new blend faces */
  faces?: number
  object_id?: string
  /** ids of other blends the command removed */
  removed_blends?: number[]
  /** a corner of a world sketch: the sketch */
  sketch_id?: string
}

/**
 * `hew.solid.revolve` (v1) — Turn a profile about an axis in its plane into a solid, as the Revolve tool does.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: axis_not_in_profile_plane, amount_out_of_range, profile_crosses_axis, partial_sweep_on_pole, sweep_self_intersects, sweep_degenerate, follow_me_in_component_unsupported, unknown_region, unknown_object, unknown_face, unknown_entity, locator_missed, ambiguous_locator, unknown_material, locked_node, newer_node
 * Preview: Revolve (`revolve`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface SolidRevolveParams {
  /** radians, 0 < |angle| ≤ 2π, right-hand rule about from→to; default 2π (a closed solid) */
  angle?: number
  /** a line lying in the profile's plane */
  axis: { from: UnspecifiedShape; to: UnspecifiedShape } | { edge: UnspecifiedShape }
  /** painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints */
  material?: string | null
  /** set on every node the result names, as hew.entity.rename would, in the same undo step */
  name?: string
  profile: string | { face: UnspecifiedShape }
  /** facets per full turn; default the drawing tools' count at the profile's largest distance from the axis */
  segments?: number
  /** tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step */
  tags?: string[][]
}

export interface SolidRevolveResult {
  object_id: string
}

/**
 * `hew.solid.rotate_imprint` (v1) — Kept for compatibility: turn a drawn shape about its plane's normal through a pivot; hew.sketch.rotate is the general form.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: not_in_plane, not_an_imprint, draft_boundary_edge_touched, unknown_object, unknown_entity, locator_missed, ambiguous_locator, face_token_unknown, face_token_stale, no_such_point, locked_node, newer_node
 */
export interface SolidRotateImprintParams {
  about: [number, number, number] | UnspecifiedShape
  /** radians */
  angle: number
  /** HEW_API.md §5.2 face locator ({object,at} | {object,ray} | {"$face":"label#key"}) naming a sub-face; {object,at} also picks a CHORD when the point lies on one of its lines (a chord is tried first, then the sub-face containing the point) */
  imprint: UnspecifiedShape
}

export interface SolidRotateImprintResult {
  object_id: string
}

/**
 * `hew.solid.scale_imprint` (v1) — Kept for compatibility: uniformly scale a drawn shape about an anchor in its plane (a negative factor turns it 180 degrees about the anchor and scales it by |factor|); hew.sketch.scale is the general form, and a mirror about a world axis of an axis-aligned drawing plane is hew.sketch.scale with a negative per-axis factor.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: not_in_plane, not_an_imprint, draft_boundary_edge_touched, unknown_object, unknown_entity, locator_missed, ambiguous_locator, face_token_unknown, face_token_stale, no_such_point, locked_node, newer_node
 */
export interface SolidScaleImprintParams {
  about: [number, number, number] | UnspecifiedShape
  /** uniform scale factor, finite and nonzero; a negative factor turns the shape 180 degrees about `about` and scales it by |factor| (a mirror about a world axis of an axis-aligned drawing plane is hew.sketch.scale with a negative per-axis factor) */
  factor: number
  /** HEW_API.md §5.2 face locator ({object,at} | {object,ray} | {"$face":"label#key"}) naming a sub-face; {object,at} also picks a CHORD when the point lies on one of its lines (a chord is tried first, then the sub-face containing the point) */
  imprint: UnspecifiedShape
}

export interface SolidScaleImprintResult {
  object_id: string
}

/**
 * `hew.solid.shell` (v1) — Hollow a solid to a wall of one thickness, leaving chosen faces open.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: wall_too_thick, self_intersecting, unsupported_shell_corner, shape_needs_solid, amount_out_of_range, shape_degenerate, unknown_object, unknown_component, unknown_entity, locator_missed, ambiguous_locator, locked_node, newer_node
 * Preview: Shell (`shell`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface SolidShellParams {
  /** The same as `object`; give one of the two, not both. */
  id?: string
  /** an object id */
  object?: string
  open?: UnspecifiedShape[]
  /** wall thickness in meters; negative grows the wall outward */
  thickness: number
}

export interface SolidShellResult {
  object_id: string
}

/**
 * `hew.solid.slice` (v1) — Slice a solid by a plane into two solids; the object may be a path to a definition member, sliced in the definition.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: not_solid, plane_misses_solid, degenerate, unknown_object, unknown_entity, unknown_occurrence, unknown_instance, unknown_component, grouped_operand, explode_session_scope, unknown_material, locked_node, newer_node
 */
export interface SolidSliceParams {
  /** The same as `object`; give one of the two, not both. */
  id?: string | { path: string[] }
  /** painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints */
  material?: string | null
  /** set on every node the result names, as hew.entity.rename would, in the same undo step */
  name?: string
  /** a world object id, or {path: [instance, …, object]}: a definition member through one placement; the pieces stay in the definition and every placement follows */
  object?: string | { path: string[] }
  /** world coordinates, also through a path */
  plane: { normal: [number, number, number] | UnspecifiedShape; origin: [number, number, number] | UnspecifiedShape }
  /** tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step */
  tags?: string[][]
}

export interface SolidSliceResult {
  negative: string
  positive: string
  /** present only when the boolean's cut left faces narrower than feature_min (0.1 µm): it merged them into their neighbors, moving no point farther than twice feature_min, or kept them when merging could not give a valid solid. Several booleans in one command sum */
  tidied?: { faces_split: number; feature_min: number; max_move: number; points_moved: number; sites: [number, number, number][]; sites_total: number; slivers_kept: number; slivers_merged: number }
}

/**
 * `hew.solid.soften` (v1) — Soften the edges of an object that bend less than an angle, so faceted walls read as smooth.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: amount_out_of_range, shape_degenerate, unknown_object, unknown_component, unknown_entity, locked_node, newer_node
 * Preview: Soften Edges (`soften`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface SolidSoftenParams {
  /** The same as `object`; give one of the two, not both. */
  id?: string
  /** radians: edges bending less than this are softened (coplanar and creased edges are left alone) */
  max_angle: number
  /** an object id */
  object?: string
}

export interface SolidSoftenResult {
  softened: number
}

/**
 * `hew.solid.subtract` (v1) — Boolean subtraction: the first solid minus every other one; a may be a path to a definition member, cut through that placement so every placement shows the cut, by a world object or a transient prism or box.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: boolean_needs_two, boolean_operand_has_instance, boolean_operand_not_solid, boolean_operand_empty, grouped_operand, degenerate_contact, non_planar_input, degenerate_input, operand_face_not_flat, arrangement_failed, result_too_thin, unknown_object, unknown_group, unknown_instance, unknown_entity, unknown_occurrence, unknown_component, explode_session_scope, face_not_flat, nothing_removed, mirrored_pose, compute_too_large, unknown_material, locked_node, newer_node
 */
export interface SolidSubtractParams {
  /** a world node id (obj_/grp_/ins_), or {path: [instance, …, object]}: a definition member through one placement, edited in the definition so every placement follows */
  a?: string | { path: string[] }
  /** a world node id; with a by path, a world object (consumed), {path} to a member of the same definition by the same path, or a transient cutter {prism} | {box} in world coordinates (no object is created) */
  b?: string | { path: string[] } | { prism: UnspecifiedShape } | { box: UnspecifiedShape }
  /** painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints */
  material?: string | null
  /** set on every node the result names, as hew.entity.rename would, in the same undo step */
  name?: string
  /** every node in order, two or more world node ids, instead of a and b: a union of all of them, the first minus the union of the rest, or the intersection of all, as one undo step. Two operands are the a and b call; a path operand, a transient cutter and unlink take a and b */
  operands?: string[]
  /** tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step */
  tags?: string[][]
}

export interface SolidSubtractResult {
  /** present with pieces: why the result is several, in words for this operation */
  note?: string
  /** present when the result is a group of pieces: how many */
  pieces?: number
  /** the result node: one object, or a group when the result is several pieces (a Union of operands that only touch, a Subtract that severs, an Intersect of several overlaps) */
  result: string
  /** present only when the boolean's cut left faces narrower than feature_min (0.1 µm): it merged them into their neighbors, moving no point farther than twice feature_min, or kept them when merging could not give a valid solid. Several booleans in one command sum */
  tidied?: { faces_split: number; feature_min: number; max_move: number; points_moved: number; sites: [number, number, number][]; sites_total: number; slivers_kept: number; slivers_merged: number }
}

/**
 * `hew.solid.thicken` (v1) — Pull a flat surface into a solid of the given thickness.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: object_is_solid, unknown_component, unknown_entity, explode_session_scope, invalid, not_a_flat_sheet, thickness_too_small, locked_node, newer_node
 */
export interface SolidThickenParams {
  /** split the thickness evenly on both sides of the surface */
  centered?: boolean
  /** meters along each face's front normal (negative: behind it) */
  distance: number
  /** The same as `object`; give one of the two, not both. */
  id?: string
  object?: string
}

export interface SolidThickenResult {
  /** the surface, now a solid */
  object_id: string
  /** further separate pieces of the surface, each now a solid of its own */
  object_ids: string[]
}

/**
 * `hew.solid.union` (v1) — Boolean union of two or more solids: the material in any of them.
 * Tier: Required · Class: model-mutating · Served: kernel
 * Refusals: boolean_needs_two, boolean_operand_has_instance, boolean_operand_not_solid, boolean_operand_empty, grouped_operand, degenerate_contact, non_planar_input, degenerate_input, operand_face_not_flat, arrangement_failed, result_too_thin, unknown_object, unknown_group, unknown_instance, unknown_entity, unknown_occurrence, unknown_component, explode_session_scope, face_not_flat, would_unlink, unknown_material, locked_node, newer_node
 */
export interface SolidUnionParams {
  /** a world node id (obj_/grp_/ins_), or {path: [instance, …, object]}: a definition member through one placement, edited in the definition so every placement follows */
  a?: string | { path: string[] }
  /** a world node id; with a by path, a world object (subtract only, consumed) or {path} to a member of the same definition by the same path */
  b?: string | { path: string[] }
  /** painted on every node the result names, as hew.material.paint would (each Object of a group result), in the same undo step; null unpaints */
  material?: string | null
  /** set on every node the result names, as hew.entity.rename would, in the same undo step */
  name?: string
  /** every node in order, two or more world node ids, instead of a and b: a union of all of them, the first minus the union of the rest, or the intersection of all, as one undo step. Two operands are the a and b call; a path operand, a transient cutter and unlink take a and b */
  operands?: string[]
  /** tag paths put on every node the result names, each as hew.tag.assign would, in the same undo step */
  tags?: string[][]
  /** true: a placement operand (an instance, a member by path, or a group holding one) is unlinked and exploded into plain solids, then joined; its other copies keep the shared solid. Without it such an operand refuses would_unlink. Ignored when no operand is a placement, and in a call with three or more operands, where a placement refuses boolean_operand_has_instance */
  unlink?: boolean
}

export interface SolidUnionResult {
  /** present with pieces: why the result is several, in words for this operation */
  note?: string
  /** present when the result is a group of pieces: how many */
  pieces?: number
  /** the result node: one object, or a group when the result is several pieces (a Union of operands that only touch, an Intersect of several overlaps) */
  result: string
  /** present only when the boolean's cut left faces narrower than feature_min (0.1 µm): it merged them into their neighbors, moving no point farther than twice feature_min, or kept them when merging could not give a valid solid. Several booleans in one command sum */
  tidied?: { faces_split: number; feature_min: number; max_move: number; points_moved: number; sites: [number, number, number][]; sites_total: number; slivers_kept: number; slivers_merged: number }
  /** present when unlink: true split placements off: the placements exploded */
  unlinked?: string[]
}

/**
 * `hew.tag.assign` (v1) — Assign a tag to nodes. A new tag is registered, which records no undo entry (§6.4).
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_entity, unknown_object, unknown_group, unknown_instance, locked_node, newer_node
 */
export interface TagAssignParams {
  id?: string
  /** A list of ids, each acted on in order, all or nothing; give `id` or `ids`, not both. */
  ids?: string[]
  path: string[]
  remove?: boolean
}

export interface TagAssignResult {}

/**
 * `hew.tag.create` (v1) — Register a tag path. Registry-state: records no undo entry (§6.4).
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: none.
 */
export interface TagCreateParams {
  hidden?: boolean
  path: string[]
}

export interface TagCreateResult {
  tag: string
}

/**
 * `hew.tag.delete` (v1) — Delete a tag path, unassigning it everywhere.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_tag, locked_node, newer_node
 */
export interface TagDeleteParams {
  path: string[]
}

export interface TagDeleteResult {}

/**
 * `hew.tag.rename` (v1) — Rename a tag path (and every tag nested under it), keeping its identity.
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: unknown_tag, duplicate_tag, invalid_tag_path, locked_node, newer_node
 */
export interface TagRenameParams {
  new_path: string[]
  path: string[]
}

export interface TagRenameResult {}

/**
 * `hew.tag.set_visible` (v1) — Toggle a tag's visibility. Registry-state: records no undo entry (§6.4).
 * Tier: Standard · Class: model-mutating · Served: kernel
 * Refusals: none.
 */
export interface TagSetVisibleParams {
  path: string[]
  visible: boolean
}

export interface TagSetVisibleResult {}

/**
 * `hew.ui.ask` (v1) — Ask the person to fill in a short form, shown by Hew under the plugin's name. The answer is the values by field id, or cancelled. Needs no permission and no open window. One form at a time per plugin. Any other caller is refused host_capability_missing.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, request_pending, dry_run_host_command
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface UiAskParams {
  /** [accept, cancel] labels */
  buttons?: [string, string]
  fields: ({ default?: boolean | string | number; id: string; kind: "check" | "text" | "number" | "length" | "select"; label: string; max?: number; min?: number; options?: string[]; placeholder?: string; step?: number })[]
  title: string
}

export type UiAskResult = { values: UnspecifiedShape } | { cancelled: true }

/**
 * `hew.ui.close` (v1) — Close one of this plugin's windows. Needs no permission. Not available in Shop Mode. Any other caller is refused host_capability_missing.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, not_available_in_shop, unknown_window, dry_run_host_command
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface UiCloseParams {
  /** a window id from the manifest's contributes.windows */
  window: string
}

export interface UiCloseResult {
  /** false when the window was not open */
  closed: boolean
}

/**
 * `hew.ui.open` (v1) — Open one of this plugin's windows. A window that is already open is brought to the front and given the new params. Needs no permission. Not available in Shop Mode. Any other caller is refused host_capability_missing.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, not_available_in_shop, unknown_window, dry_run_host_command
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface UiOpenParams {
  /** any JSON value, given to the window's page; at most 65536 characters as JSON text */
  params?: UnspecifiedShape
  /** a window id from the manifest's contributes.windows */
  window: string
}

export interface UiOpenResult {}

/**
 * `hew.ui.open_url` (v1) — Ask the person to open a web page in their browser. Hew shows the whole address and the person confirms each time, so no permission is needed. Only right after the person used one of this plugin's actions or acted in one of its windows, only http and https addresses, at most 2048 characters. Not available in Shop Mode. Any other caller is refused host_capability_missing.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, not_available_in_shop, url_scheme_refused, url_too_long, no_user_activation, request_pending, dry_run_host_command
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface UiOpenUrlParams {
  /** an http or https address of at most 2048 characters */
  url: string
}

export interface UiOpenUrlResult {
  /** false when the person canceled */
  opened: boolean
}

/**
 * `hew.ui.sheet.refresh` (v1) — Ask Hew to read one of this plugin's Shop Mode lists (contributes.sheets) again. The list's rows command is asked after a short pause, and only when that list is open; several calls close together make one ask. Answers {} for a sheet the manifest declares, whether or not it is open, and in the editor, which draws no sheets. Needs no permission. Works in Shop Mode. Any other caller is refused host_capability_missing.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, unknown_sheet, dry_run_host_command
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface UiSheetRefreshParams {
  /** a sheet id from the manifest's contributes.sheets */
  sheet: string
}

export interface UiSheetRefreshResult {}

/**
 * `hew.ui.toast` (v1) — Show a short message from this plugin, under the plugin's name. Needs no permission. A plugin may show at most 5 in 10 seconds; repeats are combined. Any other caller is refused host_capability_missing.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, dry_run_host_command
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface UiToastParams {
  /** info when left out */
  kind?: "info" | "warning" | "error"
  text: string
}

export interface UiToastResult {}

/**
 * `hew.ui.window.focus` (v1) — Bring one of this plugin's open windows to the front. Needs no permission. Not available in Shop Mode. Any other caller is refused host_capability_missing.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, not_available_in_shop, unknown_window, window_not_open, dry_run_host_command
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface UiWindowFocusParams {
  /** a window id from the manifest's contributes.windows */
  window: string
}

export interface UiWindowFocusResult {}

/**
 * `hew.ui.window.set` (v1) — Resize, move or retitle one of this plugin's open windows. Hew keeps the window inside its own window and no smaller than its minimum, and the title bar always shows the plugin's name. Needs no permission. Not available in Shop Mode. Any other caller is refused host_capability_missing.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, not_available_in_shop, unknown_window, window_not_open, dry_run_host_command
 * Preview: Plugins (`plugins`). A production build leaves this command out and refuses it `preview_only`.
 */
export interface UiWindowSetParams {
  /** [x, y] in CSS pixels from the viewport's corner, or "center" */
  position?: "center" | [number, number]
  /** [width, height] in CSS pixels, or "default" for the manifest's default size */
  size?: "default" | [number, number]
  title?: string
  /** a window id from the manifest's contributes.windows */
  window: string
}

export interface UiWindowSetResult {}

/**
 * `hew.view.camera` (v1) — Set the live desktop viewport's camera. A host effect on the view, not a document edit (mutates_document = false: never recorded, never resyncs the document). Headless clients pass a camera per hew.view.snapshot call instead.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing
 */
export interface ViewCameraParams {
  /** mutually exclusive with view; identical vocabulary to hew.view.snapshot's camera */
  camera?: { eye: [number, number, number]; fov_deg?: number; parallel_height?: number; projection?: "perspective" | "parallel"; target: [number, number, number]; up?: [number, number, number] }
  /** a named standard view; mutually exclusive with camera */
  view?: "iso" | "front" | "back" | "left" | "right" | "top" | "bottom"
}

export interface ViewCameraResult {}

/**
 * `hew.view.clear_isolation` (v1) — End the live viewport's isolation; a no-op when nothing is isolated.
 * Tier: Standard · Class: read-only · Served: host
 * Refusals: host_capability_missing
 */
export interface ViewClearIsolationParams {}

export interface ViewClearIsolationResult {}

/**
 * `hew.view.enter` (v1) — Converge the user's window onto a node, opening group and component sessions level by level and falling back to the in-context entry for an instance a session cannot take (unevenly scaled, or placed in a group elsewhere; a mirrored instance opens a session like any other), then select it. Give exactly one of id (an object, group, or instance in the world) or path (instances outermost first, ending at the leaf). The call answers after the window has acted on it: an empty result when it entered (the outcome arrives as context_changed, and hew.query.context reports the stack and fallback afterward), or a refusal naming why when the window declined, with the window put back where it was. Acts on the user's window, so it is solitary: it runs alone or as the only command of a transaction. Distinct from hew.context.enter, which scopes a plugin's own edits.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: unknown_entity, unknown_occurrence, gesture_in_progress, nested_component_in_context, locked_node, newer_node, enter_refused, host_capability_missing
 */
export interface ViewEnterParams {
  /** a world object, group, or instance */
  id?: string
  /** an occurrence path: instances outermost first, the last element the node to enter */
  path?: string[]
}

export interface ViewEnterResult {}

/**
 * `hew.view.exit` (v1) — Pop the user's innermost editing context, a fallback entry or a session frame. The outcome arrives as context_changed.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: gesture_in_progress, nothing_to_exit, host_capability_missing
 */
export interface ViewExitParams {}

export interface ViewExitResult {}

/**
 * `hew.view.exit_all` (v1) — Close every editing context in the user's window, back to the top level. The outcome arrives as context_changed.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: gesture_in_progress, host_capability_missing
 */
export interface ViewExitAllParams {}

export interface ViewExitAllResult {}

/**
 * `hew.view.hidden` (v1) — What is hidden: the hidden objects, groups, and instances, the hidden tags, and the live viewport's isolation (null when nothing is isolated or the host has no viewport).
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: none.
 */
export interface ViewHiddenParams {}

export interface ViewHiddenResult {
  hidden: string[]
  isolated: (string | { instance: string; object: string })[] | null
  tags_hidden: string[]
}

/**
 * `hew.view.hide` (v1) — Hide objects, groups, and component instances. View state: saved with the document, never undoable. Tags hide through hew.tag.set_visible.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: unknown_entity, not_a_node
 */
export interface ViewHideParams {
  /** The same as `ids`; give one of the two, not both. */
  id?: string
  ids?: string[]
}

export interface ViewHideResult {
  /** every hidden object, group, and instance */
  hidden: string[]
}

/**
 * `hew.view.isolate` (v1) — Show only the named objects, groups, instances, or definition members (each with an instance that places it) in the live viewport, and frame them. View-only: nothing in the document changes.
 * Tier: Standard · Class: read-only · Served: host
 * Refusals: unknown_entity, host_capability_missing
 */
export interface ViewIsolateParams {
  /** The same as `ids`; give one of the two, not both. */
  id?: string | { instance: string; object: string }
  ids?: (string | { instance: string; object: string })[]
}

export interface ViewIsolateResult {
  isolated: (string | { instance: string; object: string })[]
}

/**
 * `hew.view.line_drawing` (v1) — Hidden-line drawing of the visible document, or of a selection, from a camera (crates/hlr), served identically in the app and in hew-cli: hard edges, curved-wall silhouettes, section-cut outlines, optionally dashed hidden lines — as a true-size SVG at a drawing scale (inline or written to path), or as raw segments in view-plane meters.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, nothing_to_render, too_complex, save_failed, unknown_scene, unknown_entity, unknown_occurrence, too_many_occurrences
 */
export interface ViewLineDrawingParams {
  /** identical vocabulary to hew.view.snapshot's camera; mutually exclusive with view and scene */
  camera?: UnspecifiedShape
  /** defaults to svg */
  format?: "svg" | "segments"
  /** defaults to false; when true, hidden pieces are returned too (kind "hidden", dashed in SVG) */
  include_hidden?: boolean
  /** defaults to false; when true, non-silhouette curved-wall facet seams are returned (kind "soft") */
  include_soft?: boolean
  /** svg only: write the file here instead of returning it inline (hosts with filesystem access) */
  path?: string
  /** svg only: paper/model drawing scale, defaults to 1 (full size); the SVG's width/height are millimeters at that scale */
  scale?: number
  /** a Scene's id: its camera and hidden sets, as hew.view.snapshot */
  scene?: string
  /** all (the default) takes every leaf under the target; own takes a container's direct objects and its groups' objects, never a nested instance's members. On an object both are the same */
  scope?: "own" | "all"
  /** draw only these: node ids, occurrence locators {path}, or a definition's cmp_ id (its leaves at the identity pose) */
  selection?: (string | { path: string[] })[]
  /** a named standard view (parallel projection); mutually exclusive with camera and scene */
  view?: "iso" | "front" | "back" | "left" | "right" | "top" | "bottom"
}

export interface ViewLineDrawingResult {
  /** [min_x, min_y, max_x, max_y] in view-plane meters; null when empty */
  bounds?: [number, number, number, number]
  count: number
  /** public id of the entity each segment belongs to */
  ids?: string[]
  kinds?: ("hard" | "silhouette" | "soft" | "section" | "hidden")[]
  /** format svg with path */
  path?: string
  /** format segments: [ax, ay, bx, by] in view-plane meters, y up, origin at the camera target */
  segments?: [number, number, number, number][]
  /** format svg without path */
  svg?: string
}

/**
 * `hew.view.show` (v1) — Show hidden objects, groups, and component instances again.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: unknown_entity, not_a_node
 */
export interface ViewShowParams {
  /** The same as `ids`; give one of the two, not both. */
  id?: string
  ids?: string[]
}

export interface ViewShowResult {
  /** every hidden object, group, and instance */
  hidden: string[]
}

/**
 * `hew.view.show_all` (v1) — Show every hidden object, group, and component instance. Hidden tags stay hidden.
 * Tier: Standard · Class: read-only · Served: kernel
 * Refusals: none.
 */
export interface ViewShowAllParams {}

export interface ViewShowAllResult {
  hidden: string[]
}

/**
 * `hew.view.snapshot` (v1) — Render the attached document to PNG, rendered by the host's software rasterizer, identically in the app and in hew-cli, optionally of a selection on a transparent background — bytes base64 by default, or a path on hosts with filesystem access.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing, nothing_to_render, save_failed, unknown_entity, unknown_occurrence, unknown_scene, too_many_occurrences, no_part_frame
 */
export interface ViewSnapshotParams {
  /** "transparent", #rrggbb, or #rrggbbaa; the fill of pixels no surface touches (defaults to the rasterizer's light gray). The id, depth, and normals passes are unaffected. */
  background?: string
  /** mutually exclusive with view */
  camera?: { eye: [number, number, number]; fov_deg?: number; parallel_height?: number; projection?: "perspective" | "parallel"; target: [number, number, number]; up?: [number, number, number] }
  /** bits per pixel of the depth PNG (default 8); only with include_depth */
  depth_bits?: 8 | 16
  /** defaults to 512; out-of-range values are clamped, not refused */
  height?: number
  /** defaults to false; when true, also returns a depth pass as a grayscale PNG — NEAR is WHITE, background 0 — with depth_near/depth_far (meters from the eye along the view axis) so absolute depth is recoverable: depth = depth_far - (v - 1) / (max - 1) * (depth_far - depth_near), max = 255 or 65535. The conditioning input depth-aware image models expect */
  include_depth?: boolean
  /** defaults to false; when true, also returns a per-pixel id-buffer and its palette */
  include_ids?: boolean
  /** defaults to false; when true, also returns a camera-space normals pass as an RGB PNG: (n * 0.5 + 0.5) * 255 per axis, x right, y up, z toward the viewer, background (128, 128, 255) */
  include_normals?: boolean
  /** part renders the one selection root in its part frame: the named view (iso when none) means the frame's axes, front looking along the frame's +y, top along -z, right along -x. Needs a selection of exactly one entity and no camera */
  orient?: "world" | "part"
  /** when given, the PNG is written here instead of returned inline, honored by hosts with filesystem access and refused typed elsewhere (mirrors hew.doc.export) */
  path?: string
  /** a Scene's id: renders through its resolved camera and hidden sets (Document::resolve_scene) instead of the document's own — falls back to the usual cameraless resolution when the Scene captures no camera. Mutually exclusive with camera and view. The Scene's section plane, if any, is NOT rendered headlessly at 1.0. */
  scene?: string
  /** all (the default) takes every leaf under the target; own takes a container's direct objects and its groups' objects, never a nested instance's members. On an object both are the same */
  scope?: "own" | "all"
  /** render only these: node ids, occurrence locators {path}, or a definition's cmp_ id (its members at the identity pose, one picture however many times it is placed). With no camera or view the camera is a fitted isometric over the selection, never the document's saved camera; view fits that standard view to the selection. Mutually exclusive with scene. */
  selection?: (string | { path: string[] })[]
  /** defaults to false; when true, a surface whose material has alpha below 255 is blended over what lies behind it, edges included. The id, depth, and normals passes still report the nearest surface, see-through or not. Texture alpha is not sampled */
  transparency?: boolean
  /** a named standard view fitted to the scene bounding box; mutually exclusive with camera and scene */
  view?: "iso" | "front" | "back" | "left" | "right" | "top" | "bottom"
  /** defaults to 512; out-of-range values are clamped, not refused */
  width?: number
}

export interface ViewSnapshotResult {
  /** with a depth pass: 8 or 16 */
  depth_bits?: number
  /** with a depth pass: the farthest drawn surface */
  depth_far?: number
  /** with a depth pass: meters from the eye, along the view axis, of the nearest drawn surface */
  depth_near?: number
  /** present only when include_depth and path were both given: "<path>.depth.png" */
  depth_path?: string
  /** present only when include_depth was true and path was not given */
  depth_png_base64?: string
  height: number
  /** present only when include_ids was true and path was not given: u16 little-endian per pixel, index into id_palette (0 = background) */
  id_buffer_base64?: string
  /** present only when include_ids and path were both given: "<path>.ids.bin", the same u16 little-endian per-pixel encoding written to disk */
  id_buffer_path?: string
  /** public ids; id_palette[i] is what the id-buffer (inline or on disk) reports as index i+1 */
  id_palette?: string[]
  /** present only when include_normals and path were both given: "<path>.normals.png" */
  normals_path?: string
  /** present only when include_normals was true and path was not given */
  normals_png_base64?: string
  /** present only when path was given: echoes it back */
  path?: string
  /** present only when path was not given */
  png_base64?: string
  /** present only when a drawn material's texture image cannot be read: the names of those materials, whose faces are drawn in the material's plain color */
  undecodable_textures?: string[]
  width: number
}

/**
 * `hew.view.units` (v1) — Set the app's displayed length-unit format (app/src/settings/units.ts's LengthFormat) — an app-level display PREFERENCE, never document state or file-format data.
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing
 */
export interface ViewUnitsParams {
  /** metric: m, cm, mm; imperial: arch (feet+inches, e.g. 5' 3-1/8"), frac_in (fractional inches), dec_in (decimal inches) */
  format: "m" | "cm" | "mm" | "arch" | "frac_in" | "dec_in"
}

export interface ViewUnitsResult {}

/**
 * `hew.view.zoom_extents` (v1) — Frame all visible geometry in the live viewport (View > Zoom Extents). A view effect, not a document edit (mutates_document = false).
 * Tier: Standard · Class: solitary · Served: host
 * Refusals: host_capability_missing
 */
export interface ViewZoomExtentsParams {}

export interface ViewZoomExtentsResult {}

/**
 * `hew.view.zoom_to` (v1) — Frame the named entities in the live viewport. padding widens the box on every side by that fraction of its largest extent (default 0.1). Answers the box before padding.
 * Tier: Standard · Class: read-only · Served: host
 * Refusals: unknown_entity, nothing_to_frame, host_capability_missing
 */
export interface ViewZoomToParams {
  /** The same as `ids`; give one of the two, not both. */
  id?: string
  ids?: string[]
  /** defaults to 0.1 */
  padding?: number
}

export interface ViewZoomToResult {
  max: [number, number, number]
  min: [number, number, number]
}

/** A typed client over a caller-supplied {@link HewTransport}. One
 * method per registry command, grouped by namespace
 * (`client.sketch.drawRect(…)`), generated from the registry above. */
export class HewApiClient {
  private nextId = 1

  constructor(private readonly transport: HewTransport) {}

  private async call<TResult>(method: string, params: unknown): Promise<TResult> {
    const request: JsonRpcRequest = {
      jsonrpc: '2.0',
      id: this.nextId++,
      method,
      params,
    }
    const response = await this.transport.dispatch(request)
    if (response.error) {
      throw new HewApiError(response.error)
    }
    return response.result as TResult
  }

  // A plain request to a model-mutating command is wrapped by the
  // dispatcher into a one-command transaction (HEW_API.md section 6) and
  // answered with {results: [<own result>], label} -- unwrap it so
  // every method resolves with its own declared result type.
  private async mutate<TResult>(method: string, params: unknown): Promise<TResult> {
    const envelope = await this.call<{ results: [TResult]; label: string }>(method, params)
    return envelope.results[0]
  }

  readonly array = {
    path: (params: ArrayPathParams): Promise<ArrayPathResult> => this.mutate('hew.array.path', params),
  }

  readonly attr = {
    delete: (params: AttrDeleteParams): Promise<AttrDeleteResult> => this.mutate('hew.attr.delete', params),
    get: (params: AttrGetParams): Promise<AttrGetResult> => this.call('hew.attr.get', params),
    set: (params: AttrSetParams): Promise<AttrSetResult> => this.mutate('hew.attr.set', params),
  }

  readonly clipboard = {
    readText: (params: ClipboardReadTextParams): Promise<ClipboardReadTextResult> => this.call('hew.clipboard.read_text', params),
    writeText: (params: ClipboardWriteTextParams): Promise<ClipboardWriteTextResult> => this.call('hew.clipboard.write_text', params),
  }

  readonly component = {
    create: (params: ComponentCreateParams): Promise<ComponentCreateResult> => this.mutate('hew.component.create', params),
    explode: (params: ComponentExplodeParams): Promise<ComponentExplodeResult> => this.mutate('hew.component.explode', params),
    flipInstance: (params: ComponentFlipInstanceParams): Promise<ComponentFlipInstanceResult> => this.mutate('hew.component.flip_instance', params),
    importDefinition: (params: ComponentImportDefinitionParams): Promise<ComponentImportDefinitionResult> => this.call('hew.component.import_definition', params),
    makeUnique: (params: ComponentMakeUniqueParams): Promise<ComponentMakeUniqueResult> => this.mutate('hew.component.make_unique', params),
    place: (params: ComponentPlaceParams): Promise<ComponentPlaceResult> => this.mutate('hew.component.place', params),
    promote: (params: ComponentPromoteParams): Promise<ComponentPromoteResult> => this.mutate('hew.component.promote', params),
    rebase: (params: ComponentRebaseParams): Promise<ComponentRebaseResult> => this.mutate('hew.component.rebase', params),
  }

  readonly compute = {
    boolean: (params: ComputeBooleanParams): Promise<ComputeBooleanResult> => this.call('hew.compute.boolean', params),
    measure: (params: ComputeMeasureParams): Promise<ComputeMeasureResult> => this.call('hew.compute.measure', params),
    offset: (params: ComputeOffsetParams): Promise<ComputeOffsetResult> => this.call('hew.compute.offset', params),
    outline: (params: ComputeOutlineParams): Promise<ComputeOutlineResult> => this.call('hew.compute.outline', params),
    project: (params: ComputeProjectParams): Promise<ComputeProjectResult> => this.call('hew.compute.project', params),
    shells: (params: ComputeShellsParams): Promise<ComputeShellsResult> => this.call('hew.compute.shells', params),
    slice: (params: ComputeSliceParams): Promise<ComputeSliceResult> => this.call('hew.compute.slice', params),
    stretch: (params: ComputeStretchParams): Promise<ComputeStretchResult> => this.call('hew.compute.stretch', params),
  }

  readonly context = {
    enter: (params: ContextEnterParams): Promise<ContextEnterResult> => this.mutate('hew.context.enter', params),
    exit: (params: ContextExitParams): Promise<ContextExitResult> => this.mutate('hew.context.exit', params),
  }

  readonly doc = {
    attach: (params: DocAttachParams): Promise<DocAttachResult> => this.call('hew.doc.attach', params),
    close: (params: DocCloseParams): Promise<DocCloseResult> => this.call('hew.doc.close', params),
    export: (params: DocExportParams): Promise<DocExportResult> => this.call('hew.doc.export', params),
    focus: (params: DocFocusParams): Promise<DocFocusResult> => this.call('hew.doc.focus', params),
    health: (params: DocHealthParams): Promise<DocHealthResult> => this.call('hew.doc.health', params),
    import: (params: DocImportParams): Promise<DocImportResult> => this.call('hew.doc.import', params),
    new: (params: DocNewParams): Promise<DocNewResult> => this.call('hew.doc.new', params),
    open: (params: DocOpenParams): Promise<DocOpenResult> => this.call('hew.doc.open', params),
    purgeUnused: (params: DocPurgeUnusedParams): Promise<DocPurgeUnusedResult> => this.mutate('hew.doc.purge_unused', params),
    revert: (params: DocRevertParams): Promise<DocRevertResult> => this.call('hew.doc.revert', params),
    save: (params: DocSaveParams): Promise<DocSaveResult> => this.call('hew.doc.save', params),
    transact: (params: DocTransactParams): Promise<DocTransactResult> => this.call('hew.doc.transact', params),
  }

  readonly entity = {
    delete: (params: EntityDeleteParams): Promise<EntityDeleteResult> => this.mutate('hew.entity.delete', params),
    flip: (params: EntityFlipParams): Promise<EntityFlipResult> => this.mutate('hew.entity.flip', params),
    lock: (params: EntityLockParams): Promise<EntityLockResult> => this.mutate('hew.entity.lock', params),
    move: (params: EntityMoveParams): Promise<EntityMoveResult> => this.mutate('hew.entity.move', params),
    rename: (params: EntityRenameParams): Promise<EntityRenameResult> => this.mutate('hew.entity.rename', params),
    rotate: (params: EntityRotateParams): Promise<EntityRotateResult> => this.mutate('hew.entity.rotate', params),
    scale: (params: EntityScaleParams): Promise<EntityScaleResult> => this.mutate('hew.entity.scale', params),
    setFrame: (params: EntitySetFrameParams): Promise<EntitySetFrameResult> => this.mutate('hew.entity.set_frame', params),
    unlock: (params: EntityUnlockParams): Promise<EntityUnlockResult> => this.mutate('hew.entity.unlock', params),
  }

  readonly event = {
    subscribe: (params: EventSubscribeParams): Promise<EventSubscribeResult> => this.call('hew.event.subscribe', params),
    unsubscribe: (params: EventUnsubscribeParams): Promise<EventUnsubscribeResult> => this.call('hew.event.unsubscribe', params),
  }

  readonly files = {
    open: (params: FilesOpenParams): Promise<FilesOpenResult> => this.call('hew.files.open', params),
    saveTarget: (params: FilesSaveTargetParams): Promise<FilesSaveTargetResult> => this.call('hew.files.save_target', params),
    viewPdf: (params: FilesViewPdfParams): Promise<FilesViewPdfResult> => this.call('hew.files.view_pdf', params),
    write: (params: FilesWriteParams): Promise<FilesWriteResult> => this.call('hew.files.write', params),
  }

  readonly geo = {
    get: (params: GeoGetParams): Promise<GeoGetResult> => this.call('hew.geo.get', params),
    set: (params: GeoSetParams): Promise<GeoSetResult> => this.mutate('hew.geo.set', params),
  }

  readonly group = {
    create: (params: GroupCreateParams): Promise<GroupCreateResult> => this.mutate('hew.group.create', params),
    explode: (params: GroupExplodeParams): Promise<GroupExplodeResult> => this.mutate('hew.group.explode', params),
    reparent: (params: GroupReparentParams): Promise<GroupReparentResult> => this.mutate('hew.group.reparent', params),
  }

  readonly guide = {
    angular: (params: GuideAngularParams): Promise<GuideAngularResult> => this.mutate('hew.guide.angular', params),
    clear: (params: GuideClearParams): Promise<GuideClearResult> => this.mutate('hew.guide.clear', params),
    line: (params: GuideLineParams): Promise<GuideLineResult> => this.mutate('hew.guide.line', params),
    point: (params: GuidePointParams): Promise<GuidePointResult> => this.mutate('hew.guide.point', params),
  }

  readonly history = {
    redo: (params: HistoryRedoParams): Promise<HistoryRedoResult> => this.call('hew.history.redo', params),
    status: (params: HistoryStatusParams): Promise<HistoryStatusResult> => this.call('hew.history.status', params),
    undo: (params: HistoryUndoParams): Promise<HistoryUndoResult> => this.call('hew.history.undo', params),
  }

  readonly i18n = {
    setLocale: (params: I18nSetLocaleParams): Promise<I18nSetLocaleResult> => this.call('hew.i18n.set_locale', params),
  }

  readonly library = {
    describe: (params: LibraryDescribeParams): Promise<LibraryDescribeResult> => this.call('hew.library.describe', params),
    insert: (params: LibraryInsertParams): Promise<LibraryInsertResult> => this.mutate('hew.library.insert', params),
    list: (params: LibraryListParams): Promise<LibraryListResult> => this.call('hew.library.list', params),
    remove: (params: LibraryRemoveParams): Promise<LibraryRemoveResult> => this.call('hew.library.remove', params),
    save: (params: LibrarySaveParams): Promise<LibrarySaveResult> => this.call('hew.library.save', params),
    status: (params: LibraryStatusParams): Promise<LibraryStatusResult> => this.call('hew.library.status', params),
    update: (params: LibraryUpdateParams): Promise<LibraryUpdateResult> => this.mutate('hew.library.update', params),
    updateMeta: (params: LibraryUpdateMetaParams): Promise<LibraryUpdateMetaResult> => this.call('hew.library.update_meta', params),
  }

  readonly material = {
    create: (params: MaterialCreateParams): Promise<MaterialCreateResult> => this.mutate('hew.material.create', params),
    paint: (params: MaterialPaintParams): Promise<MaterialPaintResult> => this.mutate('hew.material.paint', params),
    positionTexture: (params: MaterialPositionTextureParams): Promise<MaterialPositionTextureResult> => this.mutate('hew.material.position_texture', params),
    replace: (params: MaterialReplaceParams): Promise<MaterialReplaceResult> => this.mutate('hew.material.replace', params),
    setDefault: (params: MaterialSetDefaultParams): Promise<MaterialSetDefaultResult> => this.mutate('hew.material.set_default', params),
    setOpacity: (params: MaterialSetOpacityParams): Promise<MaterialSetOpacityResult> => this.mutate('hew.material.set_opacity', params),
    setPbr: (params: MaterialSetPbrParams): Promise<MaterialSetPbrResult> => this.mutate('hew.material.set_pbr', params),
  }

  readonly meta = {
    capabilities: (params: MetaCapabilitiesParams): Promise<MetaCapabilitiesResult> => this.call('hew.meta.capabilities', params),
    documents: (params: MetaDocumentsParams): Promise<MetaDocumentsResult> => this.call('hew.meta.documents', params),
    hello: (params: MetaHelloParams): Promise<MetaHelloResult> => this.call('hew.meta.hello', params),
  }

  readonly object = {
    crease: (params: ObjectCreaseParams): Promise<ObjectCreaseResult> => this.mutate('hew.object.crease', params),
    smooth: (params: ObjectSmoothParams): Promise<ObjectSmoothResult> => this.mutate('hew.object.smooth', params),
  }

  readonly permissions = {
    request: (params: PermissionsRequestParams): Promise<PermissionsRequestResult> => this.call('hew.permissions.request', params),
  }

  readonly plugin = {
    activity: (params: PluginActivityParams): Promise<PluginActivityResult> => this.call('hew.plugin.activity', params),
    console: (params: PluginConsoleParams): Promise<PluginConsoleResult> => this.call('hew.plugin.console', params),
    dev: (params: PluginDevParams): Promise<PluginDevResult> => this.call('hew.plugin.dev', params),
    list: (params: PluginListParams): Promise<PluginListResult> => this.call('hew.plugin.list', params),
    reload: (params: PluginReloadParams): Promise<PluginReloadResult> => this.call('hew.plugin.reload', params),
  }

  readonly print = {
    pdf: (params: PrintPdfParams): Promise<PrintPdfResult> => this.call('hew.print.pdf', params),
  }

  readonly query = {
    changesSince: (params: QueryChangesSinceParams): Promise<QueryChangesSinceResult> => this.call('hew.query.changes_since', params),
    context: (params: QueryContextParams): Promise<QueryContextResult> => this.call('hew.query.context', params),
    entity: (params: QueryEntityParams): Promise<QueryEntityResult> => this.call('hew.query.entity', params),
    faces: (params: QueryFacesParams): Promise<QueryFacesResult> => this.call('hew.query.faces', params),
    measure: (params: QueryMeasureParams): Promise<QueryMeasureResult> => this.call('hew.query.measure', params),
    mesh: (params: QueryMeshParams): Promise<QueryMeshResult> => this.call('hew.query.mesh', params),
    occurrences: (params: QueryOccurrencesParams): Promise<QueryOccurrencesResult> => this.call('hew.query.occurrences', params),
    partFrame: (params: QueryPartFrameParams): Promise<QueryPartFrameResult> => this.call('hew.query.part_frame', params),
    raycast: (params: QueryRaycastParams): Promise<QueryRaycastResult> => this.call('hew.query.raycast', params),
    resolve: (params: QueryResolveParams): Promise<QueryResolveResult> => this.call('hew.query.resolve', params),
    scene: (params: QuerySceneParams): Promise<QuerySceneResult> => this.call('hew.query.scene', params),
    signature: (params: QuerySignatureParams): Promise<QuerySignatureResult> => this.call('hew.query.signature', params),
    topology: (params: QueryTopologyParams): Promise<QueryTopologyResult> => this.call('hew.query.topology', params),
  }

  readonly scenes = {
    add: (params: ScenesAddParams): Promise<ScenesAddResult> => this.mutate('hew.scenes.add', params),
    apply: (params: ScenesApplyParams): Promise<ScenesApplyResult> => this.mutate('hew.scenes.apply', params),
    describe: (params: ScenesDescribeParams): Promise<ScenesDescribeResult> => this.mutate('hew.scenes.describe', params),
    list: (params: ScenesListParams): Promise<ScenesListResult> => this.call('hew.scenes.list', params),
    remove: (params: ScenesRemoveParams): Promise<ScenesRemoveResult> => this.mutate('hew.scenes.remove', params),
    rename: (params: ScenesRenameParams): Promise<ScenesRenameResult> => this.mutate('hew.scenes.rename', params),
    reorder: (params: ScenesReorderParams): Promise<ScenesReorderResult> => this.mutate('hew.scenes.reorder', params),
    update: (params: ScenesUpdateParams): Promise<ScenesUpdateResult> => this.mutate('hew.scenes.update', params),
  }

  readonly selection = {
    clear: (params: SelectionClearParams): Promise<SelectionClearResult> => this.call('hew.selection.clear', params),
    get: (params: SelectionGetParams): Promise<SelectionGetResult> => this.call('hew.selection.get', params),
    set: (params: SelectionSetParams): Promise<SelectionSetResult> => this.call('hew.selection.set', params),
  }

  readonly sketch = {
    copy: (params: SketchCopyParams): Promise<SketchCopyResult> => this.mutate('hew.sketch.copy', params),
    delete: (params: SketchDeleteParams): Promise<SketchDeleteResult> => this.mutate('hew.sketch.delete', params),
    drawArc: (params: SketchDrawArcParams): Promise<SketchDrawArcResult> => this.mutate('hew.sketch.draw_arc', params),
    drawCircle: (params: SketchDrawCircleParams): Promise<SketchDrawCircleResult> => this.mutate('hew.sketch.draw_circle', params),
    drawLine: (params: SketchDrawLineParams): Promise<SketchDrawLineResult> => this.mutate('hew.sketch.draw_line', params),
    drawPolygon: (params: SketchDrawPolygonParams): Promise<SketchDrawPolygonResult> => this.mutate('hew.sketch.draw_polygon', params),
    drawRect: (params: SketchDrawRectParams): Promise<SketchDrawRectResult> => this.mutate('hew.sketch.draw_rect', params),
    move: (params: SketchMoveParams): Promise<SketchMoveResult> => this.mutate('hew.sketch.move', params),
    offset: (params: SketchOffsetParams): Promise<SketchOffsetResult> => this.mutate('hew.sketch.offset', params),
    rotate: (params: SketchRotateParams): Promise<SketchRotateResult> => this.mutate('hew.sketch.rotate', params),
    scale: (params: SketchScaleParams): Promise<SketchScaleResult> => this.mutate('hew.sketch.scale', params),
    units: (params: SketchUnitsParams): Promise<SketchUnitsResult> => this.call('hew.sketch.units', params),
  }

  readonly solid = {
    bake: (params: SolidBakeParams): Promise<SolidBakeResult> => this.mutate('hew.solid.bake', params),
    cap: (params: SolidCapParams): Promise<SolidCapResult> => this.mutate('hew.solid.cap', params),
    chamfer: (params: SolidChamferParams): Promise<SolidChamferResult> => this.mutate('hew.solid.chamfer', params),
    deform: (params: SolidDeformParams): Promise<SolidDeformResult> => this.mutate('hew.solid.deform', params),
    deleteFaces: (params: SolidDeleteFacesParams): Promise<SolidDeleteFacesResult> => this.mutate('hew.solid.delete_faces', params),
    deleteImprint: (params: SolidDeleteImprintParams): Promise<SolidDeleteImprintResult> => this.mutate('hew.solid.delete_imprint', params),
    extrude: (params: SolidExtrudeParams): Promise<SolidExtrudeResult> => this.mutate('hew.solid.extrude', params),
    fillet: (params: SolidFilletParams): Promise<SolidFilletResult> => this.mutate('hew.solid.fillet', params),
    followMe: (params: SolidFollowMeParams): Promise<SolidFollowMeResult> => this.mutate('hew.solid.follow_me', params),
    fromFaces: (params: SolidFromFacesParams): Promise<SolidFromFacesResult> => this.mutate('hew.solid.from_faces', params),
    imprints: (params: SolidImprintsParams): Promise<SolidImprintsResult> => this.call('hew.solid.imprints', params),
    intersect: (params: SolidIntersectParams): Promise<SolidIntersectResult> => this.mutate('hew.solid.intersect', params),
    loft: (params: SolidLoftParams): Promise<SolidLoftResult> => this.mutate('hew.solid.loft', params),
    markSurface: (params: SolidMarkSurfaceParams): Promise<SolidMarkSurfaceResult> => this.mutate('hew.solid.mark_surface', params),
    mend: (params: SolidMendParams): Promise<SolidMendResult> => this.mutate('hew.solid.mend', params),
    moveImprint: (params: SolidMoveImprintParams): Promise<SolidMoveImprintResult> => this.mutate('hew.solid.move_imprint', params),
    project: (params: SolidProjectParams): Promise<SolidProjectResult> => this.mutate('hew.solid.project', params),
    pushPull: (params: SolidPushPullParams): Promise<SolidPushPullResult> => this.mutate('hew.solid.push_pull', params),
    rejoin: (params: SolidRejoinParams): Promise<SolidRejoinResult> => this.mutate('hew.solid.rejoin', params),
    removeBlend: (params: SolidRemoveBlendParams): Promise<SolidRemoveBlendResult> => this.mutate('hew.solid.remove_blend', params),
    removeDegenerateFaces: (params: SolidRemoveDegenerateFacesParams): Promise<SolidRemoveDegenerateFacesResult> => this.mutate('hew.solid.remove_degenerate_faces', params),
    resizeBlend: (params: SolidResizeBlendParams): Promise<SolidResizeBlendResult> => this.mutate('hew.solid.resize_blend', params),
    revolve: (params: SolidRevolveParams): Promise<SolidRevolveResult> => this.mutate('hew.solid.revolve', params),
    rotateImprint: (params: SolidRotateImprintParams): Promise<SolidRotateImprintResult> => this.mutate('hew.solid.rotate_imprint', params),
    scaleImprint: (params: SolidScaleImprintParams): Promise<SolidScaleImprintResult> => this.mutate('hew.solid.scale_imprint', params),
    shell: (params: SolidShellParams): Promise<SolidShellResult> => this.mutate('hew.solid.shell', params),
    slice: (params: SolidSliceParams): Promise<SolidSliceResult> => this.mutate('hew.solid.slice', params),
    soften: (params: SolidSoftenParams): Promise<SolidSoftenResult> => this.mutate('hew.solid.soften', params),
    subtract: (params: SolidSubtractParams): Promise<SolidSubtractResult> => this.mutate('hew.solid.subtract', params),
    thicken: (params: SolidThickenParams): Promise<SolidThickenResult> => this.mutate('hew.solid.thicken', params),
    union: (params: SolidUnionParams): Promise<SolidUnionResult> => this.mutate('hew.solid.union', params),
  }

  readonly tag = {
    assign: (params: TagAssignParams): Promise<TagAssignResult> => this.mutate('hew.tag.assign', params),
    create: (params: TagCreateParams): Promise<TagCreateResult> => this.mutate('hew.tag.create', params),
    delete: (params: TagDeleteParams): Promise<TagDeleteResult> => this.mutate('hew.tag.delete', params),
    rename: (params: TagRenameParams): Promise<TagRenameResult> => this.mutate('hew.tag.rename', params),
    setVisible: (params: TagSetVisibleParams): Promise<TagSetVisibleResult> => this.mutate('hew.tag.set_visible', params),
  }

  readonly ui = {
    ask: (params: UiAskParams): Promise<UiAskResult> => this.call('hew.ui.ask', params),
    close: (params: UiCloseParams): Promise<UiCloseResult> => this.call('hew.ui.close', params),
    open: (params: UiOpenParams): Promise<UiOpenResult> => this.call('hew.ui.open', params),
    openUrl: (params: UiOpenUrlParams): Promise<UiOpenUrlResult> => this.call('hew.ui.open_url', params),
    sheet: {
      refresh: (params: UiSheetRefreshParams): Promise<UiSheetRefreshResult> => this.call('hew.ui.sheet.refresh', params),
    },
    toast: (params: UiToastParams): Promise<UiToastResult> => this.call('hew.ui.toast', params),
    window: {
      focus: (params: UiWindowFocusParams): Promise<UiWindowFocusResult> => this.call('hew.ui.window.focus', params),
      set: (params: UiWindowSetParams): Promise<UiWindowSetResult> => this.call('hew.ui.window.set', params),
    },
  }

  readonly view = {
    camera: (params: ViewCameraParams): Promise<ViewCameraResult> => this.call('hew.view.camera', params),
    clearIsolation: (params: ViewClearIsolationParams): Promise<ViewClearIsolationResult> => this.call('hew.view.clear_isolation', params),
    enter: (params: ViewEnterParams): Promise<ViewEnterResult> => this.call('hew.view.enter', params),
    exit: (params: ViewExitParams): Promise<ViewExitResult> => this.call('hew.view.exit', params),
    exitAll: (params: ViewExitAllParams): Promise<ViewExitAllResult> => this.call('hew.view.exit_all', params),
    hidden: (params: ViewHiddenParams): Promise<ViewHiddenResult> => this.call('hew.view.hidden', params),
    hide: (params: ViewHideParams): Promise<ViewHideResult> => this.call('hew.view.hide', params),
    isolate: (params: ViewIsolateParams): Promise<ViewIsolateResult> => this.call('hew.view.isolate', params),
    lineDrawing: (params: ViewLineDrawingParams): Promise<ViewLineDrawingResult> => this.call('hew.view.line_drawing', params),
    show: (params: ViewShowParams): Promise<ViewShowResult> => this.call('hew.view.show', params),
    showAll: (params: ViewShowAllParams): Promise<ViewShowAllResult> => this.call('hew.view.show_all', params),
    snapshot: (params: ViewSnapshotParams): Promise<ViewSnapshotResult> => this.call('hew.view.snapshot', params),
    units: (params: ViewUnitsParams): Promise<ViewUnitsResult> => this.call('hew.view.units', params),
    zoomExtents: (params: ViewZoomExtentsParams): Promise<ViewZoomExtentsResult> => this.call('hew.view.zoom_extents', params),
    zoomTo: (params: ViewZoomToParams): Promise<ViewZoomToResult> => this.call('hew.view.zoom_to', params),
  }
}
