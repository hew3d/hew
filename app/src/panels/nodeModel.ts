/**
 * The pure core of the document tree: node references, their keys, the walk
 * down a group, the Outliner's positional indices and the label rule. No
 * i18n, no wasm: `panels/treeModel.ts` re-exports it for the app and adds
 * the translated parts, and the embeddable viewer imports this directly.
 */

/**
 * Delimiter injected by hew_export_tags.rb, as it survives SketchUp's name
 * sanitization: the original `@@HEWTAG@@` arrives as a run of underscores around
 * the `HEWTAG` token (e.g. `___HEWTAG__`), so match `_+HEWTAG_+`. See
 * `tagModel.ts` for the full rationale.
 */
const HEWTAG_DELIM_RE = /_+HEWTAG_+/

/**
 * Strip the `__HEWTAG__<tag path>` suffix from a raw kernel name, returning only
 * the human-readable display portion. If the delimiter is absent the name is
 * returned unchanged.
 */
export function stripTagSuffix(name: string): string {
  const m = HEWTAG_DELIM_RE.exec(name)
  return m === null ? name : name.slice(0, m.index)
}

/**
 * Kind of a document node. `'sketch'` is a whole free-standing sketch (a row
 * of the Outliner) with no kernel `NodeId`/FFI `node_id` ('s NodeId
 * enumerates only Object/Group/Instance), so it deliberately stays out of
 * `nodeKindToNumber`'s mapping.
 *
 * The four `draft-*` kinds are the DRAWING on a plane (unified-drafting
 * design §8): every line, curve, and shape drawn on a plane — whether it
 * lives in a solid's face topology, an object-owned sketch, or a free
 * sketch — is addressed by the plane's context string and a kernel unit
 * key, never by a store handle. `'draft-island'` is one connected shape (the
 * user-facing unit), `'draft-curve'` a drawn circle's facets, `'draft-edge'`
 * one line, `'draft-region'` one filled region. None has a kernel NodeId;
 * see `app/src/tools/planeUnits.ts`.
 */
export type NodeKind =
  | 'object'
  | 'group'
  | 'instance'
  | 'sketch'
  | 'draft-island'
  | 'draft-curve'
  | 'draft-edge'
  | 'draft-region'

/** A reference to a document node: kind + opaque handle. The draft kinds
 * additionally carry the canonical plane context string and the unit's key
 * (16 lowercase hex digits); `id` is that key as a bigint. */
export interface NodeRef {
  kind: NodeKind
  id: bigint
  /** Canonical plane context (`{"plane":[…]}` + optional `"instance"`) —
   *  set iff `kind` is a draft kind. */
  ctx?: string
  /** The kernel unit/edge/curve/region key, hex — set iff a draft kind. */
  key?: string
}

/** Whether `kind` is one of the draft (drawing-on-a-plane) kinds. */
export function isDraftKind(kind: NodeKind): kind is 'draft-island' | 'draft-curve' | 'draft-edge' | 'draft-region' {
  return kind === 'draft-island' || kind === 'draft-curve' || kind === 'draft-edge' || kind === 'draft-region'
}

/** Whether `kind` has no kernel NodeId: a whole sketch or any draft kind. */
export function isSketchScopedKind(kind: NodeKind): kind is 'sketch' | 'draft-island' | 'draft-curve' | 'draft-edge' | 'draft-region' {
  return kind === 'sketch' || isDraftKind(kind)
}

/** Stable string key for a NodeRef, usable in a Set or Map. */
export function nodeKey(n: NodeRef): string {
  if (n.ctx !== undefined) return `${n.kind}:${n.ctx}:${n.key ?? n.id}`
  return `${n.kind}:${n.id}`
}

/** Convert a NodeJs FFI value (has .kind and .id) to a plain NodeRef. */
export function nodeRefFromJs(n: { kind: string; id: bigint }): NodeRef {
  return { kind: n.kind as NodeKind, id: n.id }
}

/**
 * Expand a node to the leaf object/instance ids that actually own
 * renderable geometry. Objects and instances are already leaves; groups have
 * no geometry of their own (DESIGN: groups are pure organization) and are
 * expanded via `getGroupMembers`, which may itself return nested groups —
 * the walk continues until only objects/instances remain. Sketches contribute no
 * leaves (they have their own selection/highlight path).
 *
 * Pure — the caller supplies `getGroupMembers` (typically backed by the wasm
 * `scene.group_members()` FFI call) so this stays free of wasm/three deps.
 * Shared by the hidden-tag union path (App.tsx) and the selection-highlight
 * path (Viewport.tsx) so both agree on what a group "contains".
 */
export function collectLeafIds(
  node: NodeRef,
  getGroupMembers: (groupId: bigint) => NodeRef[],
): { objectIds: bigint[]; instanceIds: bigint[] } {
  const objectIds: bigint[] = []
  const instanceIds: bigint[] = []
  // Explicit stack, not recursion: an imported document can nest groups
  // 100,000 deep. Members are pushed in reverse so they pop in member order,
  // giving the same depth-first order the recursive walk produced.
  // Each group is expanded once: a tree never needs more, and a group
  // parent cycle in a malformed file would otherwise loop forever.
  const expanded = new Set<bigint>()
  const stack: NodeRef[] = [node]
  while (stack.length > 0) {
    const n = stack.pop() as NodeRef
    if (n.kind === 'object') {
      objectIds.push(n.id)
    } else if (n.kind === 'instance') {
      instanceIds.push(n.id)
    } else if (!isSketchScopedKind(n.kind)) {
      if (expanded.has(n.id)) continue
      expanded.add(n.id)
      // Group: its members may themselves be nested groups.
      const members = getGroupMembers(n.id)
      for (let i = members.length - 1; i >= 0; i--) stack.push(members[i])
    }
  }
  return { objectIds, instanceIds }
}

/**
 * Convert a NodeKind to the numeric kind tag used in WASM API calls.
 *   0 = object, 1 = group, 2 = instance
 *
 * `'sketch'` has no kernel `NodeId` variant (see the `NodeKind` doc comment):
 * sketch operations route through their own dedicated wasm methods
 * (`delete_sketch`/`pick_sketch`/`pick_sketch_region`/`transform_sketch`/…),
 * never a `node_id`-keyed call. Whole-sketch selection is now wired throughout
 * the UI (DocumentTree/ObjectInfoPanel/MaterialPalette/TagsPanel); every one of
 * those callers checks `kind === 'sketch'` and takes its own sketch-specific
 * path *before* reaching this function. This used to throw for `'sketch'` —
 * back when no caller was wired for a sketch selection, that was the loud
 * signal of a real gap. Now that they all guard, throwing would just be a
 * crash waiting for the one caller that forgets to; return the -1 sentinel
 * instead so a stray path degrades to "matches nothing" rather than throwing
 * mid-render. `-1` is not a valid `node_id` kind — never forward it to a
 * `node_id`-keyed wasm call.
 */
export function nodeKindToNumber(kind: NodeKind): number {
  if (kind === 'object') return 0
  if (kind === 'group') return 1
  if (kind === 'instance') return 2
  return -1
}

/**
 * Positional index of every node as the Outliner displays it: position within
 * its parent container (top-level order at depth 0, member order inside each
 * group), keyed by `nodeKey`. This is the index `resolveLabel`'s positional
 * fallback needs anywhere a label must match the Outliner — Object Info and
 * the command palette previously numbered from the flat per-kind id lists, so
 * an unnamed object nested in a group could be "Object 1" in the Outliner but
 * "Object 3" elsewhere.
 *
 * Pure — the caller supplies the top-level list and `getGroupMembers`
 * (typically `scene.top_level_nodes()` / `scene.group_members()` mapped
 * through `nodeRefFromJs`), mirroring `collectLeafIds`.
 */
export function buildTreeIndexMap(
  topNodes: NodeRef[],
  getGroupMembers: (groupId: bigint) => NodeRef[],
): Map<string, number> {
  const indices = new Map<string, number>()
  // Explicit stack (groups can nest 100,000 deep), preorder like the
  // recursive walk it replaces: each entry is a node and its position.
  const stack: [NodeRef, number][] = []
  const pushLevel = (nodes: NodeRef[]) => {
    for (let i = nodes.length - 1; i >= 0; i--) stack.push([nodes[i], i])
  }
  pushLevel(topNodes)
  // Each group is expanded once (a group parent cycle in a malformed file
  // would otherwise loop forever; a tree never meets a group twice).
  const expanded = new Set<bigint>()
  while (stack.length > 0) {
    const [node, i] = stack.pop() as [NodeRef, number]
    if (node.kind === 'group') {
      if (expanded.has(node.id)) continue
      expanded.add(node.id)
    }
    indices.set(nodeKey(node), i)
    if (node.kind === 'group') pushLevel(getGroupMembers(node.id))
  }
  return indices
}

/** Kind of a top-level document entity shown in the tree. */
export type EntityKind = 'object' | 'sketch' | 'group' | 'instance'

/**
 * Resolve the display label for a tree row, preferring kernel-supplied names
 * over the positional fallback.
 *
 * Pure — no scene access. The caller resolves kernel names and passes them in.
 *
 * - `kernelName`: direct name on the node (object_name / group_name /
 *   instance_name), if any.
 * - `defName`: for instances only, the component_name of the instance's
 *   definition. An instance with no own name displays the definition name —
 *   every unrenamed instance of one component reads identically, which is
 *   what makes them obviously instances of each other. An instance that HAS
 *   its own name displays "Instance Name (Definition Name)", keeping the
 *   definition relationship visible; the parenthetical is dropped when the
 *   two names coincide ("Box (Box)" says nothing).
 * - `kind` / `index`: passed to `fallback` as a last resort. The caller
 *   supplies the positional names ("Object 1"), in its own language.
 */
export function resolveLabelWith(
  kernelName: string | undefined,
  defName: string | undefined,
  kind: EntityKind,
  index: number | null,
  fallback: (kind: EntityKind, index: number | null) => string,
): string {
  // A name that is purely a tag suffix (unnamed group/object that the Ruby
  // tagged) strips to empty → fall through to the positional label, not a blank.
  const strippedDef = defName !== undefined ? stripTagSuffix(defName) : ''
  if (kernelName !== undefined) {
    const stripped = stripTagSuffix(kernelName)
    if (stripped.length > 0) {
      if (kind === 'instance' && strippedDef.length > 0 && strippedDef !== stripped) {
        return `${stripped} (${strippedDef})`
      }
      return stripped
    }
  }
  if (kind === 'instance' && strippedDef.length > 0) {
    return strippedDef
  }
  return fallback(kind, index)
}
