/**
 * Which node a pick selects, and which placements an editing context keeps
 * lit. Pure: shared by `Viewport.tsx` (which re-exports these) and the
 * embeddable viewer.
 */

import { collectLeafIds, nodeKey, nodeRefFromJs, type NodeRef } from '../panels/nodeModel'

/** The slice of a kernel `Scene` these read. */
export interface PickResolveScene {
  node_parent(kind: number, id: bigint): bigint | undefined
  group_members(group: bigint): { readonly kind: string; readonly id: bigint }[]
}

/**
 * Walk the ancestor chain of a picked node up to (and including) any groups,
 * and return the array [pickedNode, ...parentGroupIds from innermost to
 * outermost]. The chain is rooted at the picked node itself: when the pick
 * carries an instance id (the ray hit instanced geometry), the chain starts
 * at that instance (kind 2) and walks group parents from there; otherwise it
 * starts at the leaf object as before. Rooting at the instance (rather than
 * the definition-member object, which has no doc-tree parent of its own) is
 * what lets a nested instance resolve up to its outermost wrapper group.
 */
export function buildAncestorChain(wasmScene: PickResolveScene, objectId: bigint, instanceId?: bigint): NodeRef[] {
  if (instanceId !== undefined) {
    const chain: NodeRef[] = [{ kind: 'instance', id: instanceId }]
    let parentId = wasmScene.node_parent(2, instanceId)
    while (parentId !== undefined) {
      chain.push({ kind: 'group', id: parentId })
      parentId = wasmScene.node_parent(1, parentId)
    }
    return chain
  }
  const chain: NodeRef[] = [{ kind: 'object', id: objectId }]
  let parentId = wasmScene.node_parent(0, objectId)
  while (parentId !== undefined) {
    chain.push({ kind: 'group', id: parentId })
    parentId = wasmScene.node_parent(1, parentId)
  }
  return chain
}

/**
 * Resolve a pick to the selectable NodeRef given the active context path.
 *
 * Both the top-level and inside-a-group cases root the ancestor chain at the
 * picked node itself (the instance, if the ray hit instanced geometry;
 * otherwise the leaf object) via `buildAncestorChain`, so a nested instance
 * resolves the same way a nested plain object does.
 *
 * - Top level (ctx empty): selectable = outermost ancestor in the chain — a
 *   top-level instance/object resolves to itself; a nested one resolves to
 *   its outermost wrapper group.
 * - Inside instance I (deepest ctx node is instance I):
 *   - pick must be inside I → return the picked definition-member object
 *   - pick is not inside I → null (out of scope)
 * - Inside group G: selectable = direct child of G in the ancestor chain
 *   (may be a group, an instance, or a plain object).
 * - Inside world object O: out-of-scope picks return null.
 *
 * `sessionScope`, when non-null, is the nodeKey set (`treeModel.nodeKey`) of
 * every node currently "inside" the open, innermost session frame
 * (docs/design/group-session.md) — a session keeps `activeContext` empty
 * while it alone is open (component-edit-parity's "explode session" phase —
 * it edits at the top level, not through a pushed context; an object
 * context CAN sit on top of a session now, in which case the resolver's own
 * `activeContext`-nonzero branches take over and this scope check never
 * runs), so scoping is layered on top of the ordinary top-level resolution
 * here rather than threaded through a new `EditContext` kind. A component
 * session's scope is always plain objects (grouping/component/instance
 * creation are kernel-refused while a component frame is open); a group
 * session's scope can be any node kind (its direct members surface to the
 * top level verbatim — objects, nested groups, or instances), so the check
 * is a plain nodeKey membership test rather than the object-id-only,
 * kind-narrowed check this used before groups existed. `undefined`/omitted
 * preserves the pre-session behavior exactly, so every existing caller (and
 * test) that doesn't pass it is unaffected.
 */
export function resolvePickToSelectable(
  wasmScene: PickResolveScene,
  pickedObjectId: bigint,
  activeContext: NodeRef[],
  pickedInstanceId?: bigint,
  sessionScope?: Set<string> | null,
): NodeRef | null {
  const resolved = resolvePickToSelectableUnscoped(
    wasmScene, pickedObjectId, activeContext, pickedInstanceId,
  )
  if (sessionScope == null) return resolved
  if (resolved === null || !sessionScope.has(nodeKey(resolved))) return null
  return resolved
}

/** Whether a plain face picked on `object` belongs to a closed group that is
 *  selectable in this context: somewhere geometry can be read from (a Follow
 *  Me path) without entering the group. */
export function closedGroupFace(
  wasmScene: PickResolveScene,
  object: bigint,
  activeContext: NodeRef[],
  sessionScope?: Set<string> | null,
): boolean {
  return resolvePickToSelectable(wasmScene, object, activeContext, undefined, sessionScope)?.kind === 'group'
}

function resolvePickToSelectableUnscoped(
  wasmScene: PickResolveScene,
  pickedObjectId: bigint,
  activeContext: NodeRef[],
  pickedInstanceId?: bigint,
): NodeRef | null {
  if (activeContext.length === 0) {
    // Top level: root the chain at the picked node itself (the instance, if
    // the pick hit instanced geometry; otherwise the leaf object), walk group
    // parents up, and return the outermost ancestor. A top-level instance has
    // no group parent, so its chain is length 1 and it resolves to itself; a
    // nested instance resolves to its outermost wrapper group.
    const chain = buildAncestorChain(wasmScene, pickedObjectId, pickedInstanceId)
    return chain[chain.length - 1]
  }

  const deepest = activeContext[activeContext.length - 1]

  if (deepest.kind === 'instance') {
    // Inside a component's editing context: only that instance's members are in scope.
    if (pickedInstanceId === deepest.id) {
      // The pick is inside the entered instance — the selectable is the definition member.
      return { kind: 'object', id: pickedObjectId }
    }
    return null
  }

  if (deepest.kind === 'object') {
    // Inside an object's edit context: picking other objects is out of scope
    return null
  }

  // Inside group G: find the direct child of G in the instance-rooted ancestor
  // chain (same rooting as the top-level case) — the direct child may be a
  // group, an instance, or a plain object.
  const chain = buildAncestorChain(wasmScene, pickedObjectId, pickedInstanceId)
  for (let i = 0; i < chain.length - 1; i++) {
    if (chain[i + 1].kind === 'group' && chain[i + 1].id === deepest.id) {
      return chain[i]
    }
  }
  // G is not an ancestor of this object → click outside context
  return null
}

/**
 * The instance ids that must stay individually lit (materialized + full
 * opacity) for the current `activeContext` breadcrumb — passed to
 * `SceneRenderer.setActiveContext` as `litInstances`.
 *
 * Derived from the WHOLE chain, not just the deepest node (delta-review
 * Finding 2 / Finding 3 on component-edit-parity.md's original Finding 2
 * fix):
 * - Every 'instance' node ANYWHERE in the chain stays lit. The original fix
 *   only checked the deepest node, so double-clicking a definition member
 *   while already inside an instance context — `[..., instance, object]`,
 *   deepest is 'object' — lost the enclosing instance's highlight and the
 *   edited member dimmed right along with everything else.
 * - When the deepest node is a 'group', the group's own member INSTANCES
 *   light up too (recursively, through nested groups) — previously only
 *   leaf OBJECTS were lit for a group context (`activeLitSet`), so a
 *   component instance placed directly in the entered group rendered
 *   dimmed as if it were outside the context. Their def-sketch groups
 *   follow for free: `_applySketchIsolation` keys off this same set.
 *
 * Returns `null` (not an empty Set) when no instance qualifies, matching
 * the "no restriction" convention `SceneRenderer.setActiveContext` expects.
 */
export function computeLitInstances(wasmScene: PickResolveScene, activeContext: NodeRef[]): Set<bigint> | null {
  if (activeContext.length === 0) return null
  const lit = new Set<bigint>()
  for (const node of activeContext) {
    if (node.kind === 'instance') lit.add(node.id)
  }
  const deepest = activeContext[activeContext.length - 1]
  if (deepest.kind === 'group') {
    const { instanceIds } = collectLeafIds(deepest, (groupId) =>
      wasmScene.group_members(groupId).map(nodeRefFromJs),
    )
    for (const id of instanceIds) lit.add(id)
  }
  return lit.size > 0 ? lit : null
}
