/**
 * Where a viewer is and what it has selected: the rules for a click, a
 * double-click and leaving a level, the sets an entered group or component
 * keeps lit and pickable, and what a freshly loaded file hides
 * (docs/design/model-viewer.md D21, D23, D24).
 *
 * Pure: every function takes the kernel scene and returns a value. The host
 * applies the result, to the renderer and with `set_pick_scope` or
 * `clear_pick_scope`.
 */

import { seedHiddenKeysFromRegistry, seedHiddenTagPathsFromRegistry, unionHiddenLeafIds } from '../io/hiddenNodes'
import { collectLeafIds, nodeRefFromJs, type NodeRef } from '../panels/nodeModel'
import { resolvePickToSelectable } from '../viewport/pickResolve'
import type { ViewerSessionScene } from './kernel'

/** A face hit: the leaf object, and the world instance when the hit is on
 *  placed geometry. A pick that hit nothing is `null`. */
export interface ViewerPick {
  object: bigint
  instance?: bigint
}

export type ViewerSelection =
  /** A top-level node, or one inside an entered group. */
  | { kind: 'node'; node: NodeRef }
  /** A leaf member of the entered component instance. */
  | { kind: 'member'; instance: bigint; object: bigint }

export interface ViewerContextState {
  /** The entered containers, outermost first; empty at the top level. */
  context: NodeRef[]
  selection: ViewerSelection | null
}

export function initialContextState(): ViewerContextState {
  return { context: [], selection: null }
}

/** What a pick selects where the viewer is, or null for nothing: no hit, or
 *  a hit outside the entered container. */
function selectionFor(scene: ViewerSessionScene, context: NodeRef[], pick: ViewerPick): ViewerSelection | null {
  // The kernel's pick scope only prefers hits inside it, so whether a hit
  // belongs to the container is decided here.
  const node = resolvePickToSelectable(scene, pick.object, context, pick.instance)
  if (node === null) return null
  const container = context[context.length - 1]
  if (container?.kind === 'instance') return { kind: 'member', instance: container.id, object: pick.object }
  return { kind: 'node', node }
}

/** A single click or tap (D23). */
export function clickPick(
  scene: ViewerSessionScene,
  state: ViewerContextState,
  pick: ViewerPick | null,
): ViewerContextState {
  return {
    context: state.context,
    selection: pick === null ? null : selectionFor(scene, state.context, pick),
  }
}

/** Out of the innermost container, with nothing selected. The state itself at
 *  the top level. */
export function leaveLevel(_scene: ViewerSessionScene, state: ViewerContextState): ViewerContextState {
  if (state.context.length === 0) return state
  return { context: state.context.slice(0, -1), selection: null }
}

/**
 * A double-click or double-tap (D24): enters the group or world component
 * instance that owns the hit, and leaves a level on empty space. Nothing
 * inside an entered instance can be entered. When it does nothing, it
 * returns the state it was given.
 */
export function doubleClickPick(
  scene: ViewerSessionScene,
  state: ViewerContextState,
  pick: ViewerPick | null,
): ViewerContextState {
  if (pick === null) return leaveLevel(scene, state)
  if (state.context[state.context.length - 1]?.kind === 'instance') return state
  const found = selectionFor(scene, state.context, pick)
  if (found?.kind !== 'node') return state
  const { node } = found
  if (node.kind !== 'group' && node.kind !== 'instance') return state
  return { context: [...state.context, node], selection: null }
}

/** The objects and instances of the innermost entered container, which stay
 *  lit and are preferred by picks; null at the top level. */
export function contextScope(
  scene: ViewerSessionScene,
  context: NodeRef[],
): { objects: bigint[]; instances: bigint[] } | null {
  const container = context[context.length - 1]
  if (container === undefined) return null
  if (container.kind === 'instance') {
    const definition = scene.instance_def(container.id)
    return {
      objects: definition === undefined ? [] : Array.from(scene.component_member_objects(definition)),
      instances: [container.id],
    }
  }
  const { instanceIds } = collectLeafIds(container, (group) => scene.group_members(group).map(nodeRefFromJs))
  return { objects: Array.from(scene.node_leaf_objects(1, container.id)), instances: instanceIds }
}

/** The leaves a freshly loaded file hides: user-hidden nodes and the nodes
 *  under hidden tags (D21). */
export function computeHidden(scene: ViewerSessionScene): { objectIds: bigint[]; instanceIds: bigint[] } {
  return unionHiddenLeafIds(scene, seedHiddenKeysFromRegistry(scene), seedHiddenTagPathsFromRegistry(scene))
}
