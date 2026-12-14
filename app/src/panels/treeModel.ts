import { t } from '@lingui/core/macro'
import { compareNames } from './nameSort'
import {
  buildTreeIndexMap,
  collectLeafIds,
  isDraftKind,
  isSketchScopedKind,
  nodeKey,
  nodeKindToNumber,
  resolveLabelWith,
  stripTagSuffix,
  type EntityKind,
  type NodeKind,
  type NodeRef,
} from './nodeModel'
import { draftKindLabel, draftRef, draftRefAlive, resolveDraft, singleCurveName, type OutlinerDrawing, type PlaneUnitsScene } from '../tools/planeUnits'

export {
  buildTreeIndexMap,
  collectLeafIds,
  isDraftKind,
  isSketchScopedKind,
  nodeKey,
  nodeKindToNumber,
  nodeRefFromJs,
  stripTagSuffix,
} from './nodeModel'
export type { EntityKind, NodeKind, NodeRef } from './nodeModel'

/**
 * Pure model helpers for the document tree + editing context ( navigation).
 *
 * Editing context is app/session state (DESIGN #17), so all of its derived
 * presentation logic lives here as plain functions — UI-free and three.js-free,
 * unit-tested like geoHelpers. The React panel and the renderer consume these.
 */

/** A selected construction guide (kernel `GuideId`). */
export interface GuideRef {
  kind: 'guide'
  id: bigint
}

/** A selected dimension or leader text (kernel `AnnotationId`). */
export interface AnnotationRef {
  kind: 'annotation'
  id: bigint
}

/**
 * One entry of the app's selection. The selection is a single ordered list
 * in pick order (index 0 is the primary) that mixes nodes, guides and
 * annotations in any count; the per-kind views (`selectionNodes`,
 * `selectionGuides`, `selectionAnnotations`) are derived from it, never
 * held beside it, so "click a guide, then Shift-click a box" keeps the guide
 * as the primary.
 */
export type SelItem = NodeRef | GuideRef | AnnotationRef

/** Whether a selection entry is a document node (not a guide or annotation). */
export function isNodeItem(s: SelItem): s is NodeRef {
  return s.kind !== 'guide' && s.kind !== 'annotation'
}

/** Stable string key for a selection entry; a node's is its `nodeKey`. */
export function selKey(s: SelItem): string {
  return isNodeItem(s) ? nodeKey(s) : `${s.kind}:${s.id}`
}

/** The selection's nodes, in pick order. */
export function selectionNodes(sel: readonly SelItem[]): NodeRef[] {
  return sel.filter(isNodeItem)
}

/** The selection's guides, in pick order. */
export function selectionGuides(sel: readonly SelItem[]): bigint[] {
  return sel.flatMap((s) => (s.kind === 'guide' ? [s.id] : []))
}

/** The selection's annotations, in pick order. */
export function selectionAnnotations(sel: readonly SelItem[]): bigint[] {
  return sel.flatMap((s) => (s.kind === 'annotation' ? [s.id] : []))
}

/**
 * Replace the selection's nodes with `nodes`, keeping its guides and
 * annotations selected after them, in their order. A command that only acts
 * on nodes (Group, Make Component, a linked copy…) selects its result this
 * way and leaves the rest of the selection untouched. Returns the ORIGINAL
 * array when nothing changes.
 */
export function withNodes(sel: SelItem[], nodes: NodeRef[]): SelItem[] {
  const rest = sel.filter((s) => !isNodeItem(s))
  if (rest.length === 0 && nodes.length === sel.length && nodes.every((n, i) => n === sel[i])) return sel
  return [...nodes, ...rest]
}

/** Return true when two NodeRefs refer to the same node. */
export function nodeEq(a: NodeRef, b: NodeRef): boolean {
  return a.kind === b.kind && a.id === b.id && a.ctx === b.ctx
}

/**
 * All descendants of `children` (a container's DIRECT children), expanded
 * through nested groups — every level, not just the renderable
 * leaves `collectLeafIds` returns. Used by the Outliner's "hide/show all
 * children" control: it needs every descendant's own `nodeKey` (a nested
 * group can carry its OWN hidden flag, independent of its parent's) both to
 * test "is anything under here hidden" and, on Show All, to clear every one
 * of them — not just the direct children — so a hidden grandchild doesn't
 * stay stranded hidden under a freshly-shown group.
 *
 * Pure — the caller supplies `getGroupMembers` like `collectLeafIds`/
 * `buildTreeIndexMap` do.
 */
export function collectDescendants(
  children: readonly NodeRef[],
  getGroupMembers: (groupId: bigint) => NodeRef[],
): NodeRef[] {
  const out: NodeRef[] = []
  // Explicit stack (groups can nest 100,000 deep); reverse pushes keep the
  // preorder: a node, then everything under it, then its next sibling.
  const stack: NodeRef[] = []
  for (let i = children.length - 1; i >= 0; i--) stack.push(children[i])
  // Each group is listed and expanded once: a group parent cycle in a
  // malformed file would otherwise loop forever.
  const expanded = new Set<bigint>()
  while (stack.length > 0) {
    const n = stack.pop() as NodeRef
    if (n.kind === 'group') {
      if (expanded.has(n.id)) continue
      expanded.add(n.id)
    }
    out.push(n)
    if (n.kind === 'group') {
      const members = getGroupMembers(n.id)
      for (let i = members.length - 1; i >= 0; i--) stack.push(members[i])
    }
  }
  return out
}

/**
 * Outliner text filter (MaterialPalette's filter pattern, applied to the
 * document tree): case-insensitive substring match against each node's
 * display label, walked through every level of group members. Returns `null`
 * for a blank/whitespace-only query — the "no filter active" sentinel the
 * caller uses to skip all of the visibility/dimming logic below.
 *
 * `matches` is every node whose OWN label matched; `ancestors` is every
 * group that isn't itself a match but contains one (directly or nested) —
 * the Outliner force-expands these and renders them dimmed, so a match deep
 * in a collapsed group is reachable without hiding the path to it. A group
 * that matches by name is naturally shown but its NON-matching children are
 * not auto-revealed (only the path TO a match is forced open, not
 * everything under one).
 *
 * Pure — `topNodes`/`getChildren`/`getLabel` mirror the callback shape
 * `buildTreeIndexMap` already uses, so the caller (DocumentTree) can reuse
 * the same closures for both.
 */
export function filterTreeKeys(
  topNodes: readonly NodeRef[],
  getChildren: (node: NodeRef) => NodeRef[],
  getLabel: (node: NodeRef) => string,
  query: string,
): { matches: Set<string>; ancestors: Set<string> } | null {
  const q = query.trim().toLowerCase()
  if (q === '') return null
  const matches = new Set<string>()
  const ancestors = new Set<string>()
  // Post-order walk on an explicit stack (groups can nest 100,000 deep).
  // The frames on the stack are the current node's path. A node that matches
  // or holds a match marks every node on its path as an ancestor; the set is
  // closed upward, so only the frames below the first one already marked are
  // new, added root first exactly as the recursive walk added them.
  interface Frame { node: NodeRef; isMatch: boolean; children: NodeRef[]; next: number; anyBelow: boolean }
  const stack: Frame[] = []
  // Each node's children are walked once: a group parent cycle in a
  // malformed file would otherwise loop forever.
  const entered = new Set<string>()
  const enter = (node: NodeRef) => {
    const isMatch = getLabel(node).toLowerCase().includes(q)
    const key = nodeKey(node)
    const children = entered.has(key) ? [] : getChildren(node)
    entered.add(key)
    stack.push({ node, isMatch, children, next: 0, anyBelow: false })
  }
  for (const top of topNodes) {
    enter(top)
    while (stack.length > 0) {
      const f = stack[stack.length - 1]
      if (f.next < f.children.length) {
        enter(f.children[f.next++])
        continue
      }
      stack.pop()
      if (f.isMatch) matches.add(nodeKey(f.node))
      if (f.isMatch || f.anyBelow) {
        let from = stack.length
        while (from > 0 && !ancestors.has(nodeKey(stack[from - 1].node))) from--
        for (let i = from; i < stack.length; i++) ancestors.add(nodeKey(stack[i].node))
        if (stack.length > 0) stack[stack.length - 1].anyBelow = true
      }
    }
  }
  return { matches, ancestors }
}

/** Kind order for the Outliner's Kind sort: objects, groups, components,
 *  sketches, then the draft kinds. */
export function outlinerKindRank(kind: NodeKind): number {
  switch (kind) {
    case 'object': return 0
    case 'group': return 1
    case 'instance': return 2
    case 'sketch': return 3
    case 'draft-island': return 4
    case 'draft-curve': return 5
    case 'draft-edge': return 6
    case 'draft-region': return 7
  }
}

/**
 * Order the rows of ONE Outliner level. `'document'` keeps the given order;
 * `'name'` sorts by the label each row prints (case-insensitive, numeric, so
 * "Group 2" precedes "Group 10"); `'kind'` groups by kind, then by name.
 * Display order only: each entry keeps the positional `index` its generated
 * label was built from, so "Group 3" stays "Group 3". Stable, and returns a
 * new array.
 */
export function sortOutlinerLevel<T extends { node: NodeRef }>(
  entries: readonly T[],
  mode: 'document' | 'name' | 'kind',
  labelOf: (node: NodeRef) => string,
): T[] {
  if (mode === 'document') return [...entries]
  const keyed = entries.map((entry) => ({ entry, label: labelOf(entry.node) }))
  keyed.sort((a, b) => {
    if (mode === 'kind') {
      const byKind = outlinerKindRank(a.entry.node.kind) - outlinerKindRank(b.entry.node.kind)
      if (byKind !== 0) return byKind
    }
    return compareNames(a.label, b.label)
  })
  return keyed.map((k) => k.entry)
}

/**
 * The Outliner's positional index of `node` (its place among its parent's
 * children), or null when the node is not in the tree. A group session hides
 * its group in the kernel, so callers read this BEFORE opening the session
 * and keep the label they build from it.
 */
export function treeIndexOf(
  node: NodeRef,
  topNodes: NodeRef[],
  getGroupMembers: (groupId: bigint) => NodeRef[],
): number | null {
  return buildTreeIndexMap(topNodes, getGroupMembers).get(nodeKey(node)) ?? null
}

/** One breadcrumb segment. `depth` is 0 for the root "Model" crumb. */
export interface Crumb {
  label: string
  /** Index into the path this crumb represents; -1 for the root crumb. */
  depth: number
}

/**
 * Display label for a tree row. `index` is the 0-based position within its
 * kind's list; labels are 1-based ("Object 1", "Sketch 1", "Group 1").
 * Generated app-side from handle order — no kernel naming, not persisted.
 */
export function entityLabel(kind: EntityKind, index: number | null): string {
  // No known position (a node outside the tree): the unnumbered name is
  // honest where a number would be a guess.
  if (index === null) {
    switch (kind) {
      case 'object':
        return t({ context: 'unnamed item', comment: 'Default label for an unnamed object whose position is unknown', message: 'Object' })
      case 'group':
        return t({ context: 'unnamed item', comment: 'Default label for an unnamed group whose position is unknown', message: 'Group' })
      case 'instance':
        return t({ context: 'unnamed item', comment: 'Default label for an unnamed component whose position is unknown', message: 'Component' })
      default:
        return t({ context: 'unnamed item', comment: 'Default label for an unnamed sketch whose position is unknown', message: 'Sketch' })
    }
  }
  const n = index + 1
  switch (kind) {
    case 'object':
      return t({ context: 'unnamed item', comment: 'Default row label for an unnamed object; n is its 1-based position', message: `Object ${n}` })
    case 'group':
      return t({ context: 'unnamed item', comment: 'Default row label for an unnamed group; n is its 1-based position', message: `Group ${n}` })
    case 'instance':
      return t({ context: 'unnamed item', comment: 'Default row label for an unnamed component; n is its 1-based position', message: `Component ${n}` })
    default:
      return t({ context: 'unnamed item', comment: 'Default row label for an unnamed sketch; n is its 1-based position', message: `Sketch ${n}` })
  }
}

/**
 * `resolveLabelWith` (panels/nodeModel.ts, where the rule is documented) with
 * the app's positional names (`entityLabel`) as the fallback.
 */
export function resolveLabel(
  kernelName: string | undefined,
  defName: string | undefined,
  kind: EntityKind,
  index: number | null,
): string {
  return resolveLabelWith(kernelName, defName, kind, index, entityLabel)
}

/** The slice of the wasm `Scene` the shared label resolver reads. */
export interface LabelScene {
  group_name(id: bigint): string | undefined
  object_name(id: bigint): string | undefined
  instance_name(id: bigint): string | undefined
  instance_def(id: bigint): bigint | undefined
  component_name(def: bigint): string | undefined
  sketch_ids?(): ArrayLike<bigint>
  /** Whether an instance places a linked set (copies made by Move, Paste, ...). */
  is_linked?(instance: bigint): boolean
  component_member_objects?(def: bigint): ArrayLike<bigint>
  group_ids?(): ArrayLike<bigint>
  component_has_nested_members?(def: bigint): boolean
  owner_definition?(kind: number, id: bigint): bigint | undefined
}

/** What a linked set's shared shape is: a Group when it holds a group of its
 *  own, otherwise an Object. */
export function linkedSetKind(scene: Pick<LabelScene, 'component_has_nested_members'>, def: bigint): 'object' | 'group' {
  try {
    // A linked set holds either one Object or one member group (nested).
    if (scene.component_has_nested_members?.(def) === true) return 'group'
  } catch {
    // A handle the kernel no longer knows: read it as an Object.
  }
  return 'object'
}

const namedOrNull = (n: string | undefined): string | null => {
  if (n === undefined) return null
  const stripped = stripTagSuffix(n)
  return stripped.length > 0 ? stripped : null
}

/** What every copy of a linked set is called when none has a name of its own:
 *  the set's name, else its single part's name, else null. */
export function sharedLinkedLabel(scene: LabelScene, def: bigint | undefined): string | null {
  if (def === undefined) return null
  const shared = namedOrNull(scene.component_name(def))
  if (shared !== null) return shared
  if (scene.component_member_objects !== undefined) {
    const members = Array.from(scene.component_member_objects(def))
    if (members.length === 1) return namedOrNull(scene.object_name(members[0]))
  }
  return null
}

/**
 * The label of an instance row. A placement of a linked set reads as the
 * thing it is, never as a component: the placement's own name, else the
 * set's name, else its single part's name, else what a plain Object (or
 * Group) with no name is called: no "Copies" wording. Any other
 * instance keeps `resolveLabel`'s component wording.
 */
export function placementLabel(scene: LabelScene, instance: bigint, index: number | null): string {
  const def = scene.instance_def(instance)
  const defName = def !== undefined ? scene.component_name(def) : undefined
  if (scene.is_linked === undefined || !scene.is_linked(instance)) {
    return resolveLabel(scene.instance_name(instance), defName, 'instance', index)
  }
  const own = namedOrNull(scene.instance_name(instance))
  if (own !== null) return own
  const shared = sharedLinkedLabel(scene, def)
  if (shared !== null) return shared
  return entityLabel(def === undefined ? 'object' : linkedSetKind(scene, def), index)
}

/**
 * The one label resolver every surface prints: Outliner rows and breadcrumb,
 * the Selection path strip, the hover tip line, and Object Info
 * (docs/design/selection-path.md "Shared code"). `treeIndex` is the
 * positional-fallback map from `buildTreeIndexMap`; `frameLabelByKey` carries
 * the labels captured for open session frames, whose nodes the kernel hides
 * for the session's duration so a scene query answers nothing for them.
 */
export function makeLabelFor(
  scene: LabelScene,
  treeIndex: ReadonlyMap<string, number>,
  frameLabelByKey: ReadonlyMap<string, string> = new Map(),
  drawing?: () => OutlinerDrawing,
): (node: NodeRef) => string {
  // The Outliner numbers free sketch rows by their position among
  // `drawing.free`, and numbers drawn units per owning object
  // (`drawing.labels`). Both come from one lazily read OutlinerDrawing so a
  // model without drawn selections never pays for the kernel read.
  let sketchRowOf: Map<bigint, number> | undefined
  const sketchRows = (): Map<bigint, number> => {
    if (sketchRowOf !== undefined) return sketchRowOf
    const m = new Map<bigint, number>()
    drawing?.().free.forEach((u, i) => {
      for (const e of u.unit.edges) {
        if (e.store.kind === 'free' && !m.has(e.store.sketch)) m.set(e.store.sketch, i)
      }
    })
    return (sketchRowOf = m)
  }
  return (node) => {
    const frameLabel = frameLabelByKey.get(nodeKey(node))
    if (frameLabel !== undefined) return frameLabel
    if (isDraftKind(node.kind)) {
      const d = drawing?.()
      if (d !== undefined) {
        const own = d.labels.get(nodeKey(node))
        if (own !== undefined) return own
        if (node.kind !== 'draft-island' && node.ctx !== undefined) {
          const unit = resolveDraft(scene as unknown as PlaneUnitsScene, node)?.unit
          if (unit !== null && unit !== undefined) {
            const viaUnit = d.labels.get(nodeKey(draftRef('draft-island', node.ctx, unit.key)))
            if (viaUnit !== undefined) return viaUnit
          }
        }
        // Free drawing has no listed unit: a single drawn curve still names
        // itself, as Object Info names it.
        if (node.kind === 'draft-curve' || node.kind === 'draft-island') {
          const r = resolveDraft(scene as unknown as PlaneUnitsScene, node)
          const word = r === null ? null : singleCurveName(r.pu, r.edges)
          if (word !== null) return word
        }
      }
      return draftKindLabel(node.kind)
    }
    if (node.kind === 'sketch') {
      let at = sketchRows().get(node.id)
      if (at === undefined) {
        const ids = scene.sketch_ids !== undefined ? Array.from(scene.sketch_ids()) : []
        at = ids.findIndex((id) => id === node.id)
      }
      return entityLabel('sketch', at >= 0 ? at : null)
    }
    const idx = treeIndex.get(nodeKey(node)) ?? 0
    if (node.kind === 'group') {
      return resolveLabel(scene.group_name(node.id), undefined, 'group', idx)
    } else if (node.kind === 'instance') {
      return placementLabel(scene, node.id, idx)
    }
    return resolveLabel(scene.object_name(node.id), undefined, 'object', idx)
  }
}

/**
 * Breadcrumb trail for the current editing context path.
 * - Top level (empty path): `[{ label: 'Model', depth: -1 }]`
 * - Inside a group: `[Model, Group N, …]`
 * - Clicking a crumb at depth `d` means "truncate path to depth d+1"
 *   (the root crumb at depth -1 means "exit to top").
 *
 * `labelFor` maps a NodeRef to its display label; provided by the caller
 * so this remains pure and testable without touching the scene.
 */
export function breadcrumb(
  path: NodeRef[],
  labelFor: (node: NodeRef) => string,
): Crumb[] {
  const root: Crumb = { label: t({ context: 'root', comment: 'Breadcrumb for the top level of the document', message: 'Model' }), depth: -1 }
  if (path.length === 0) {
    return [root]
  }
  return [
    root,
    ...path.map((node, i) => ({ label: labelFor(node), depth: i })),
  ]
}

/**
 * Whether an entity should be dimmed in the tree. A tree row is dimmed when
 * the active context path is non-empty AND the row's node is not equal to —
 * or not an ancestor of — the deepest context node.
 *
 * Since the tree is rendered hierarchically (each parent shows its children),
 * we simplify: a row at a given depth is dimmed when it is NOT the context
 * node at that depth.
 *
 * `path` is the active context path (empty = top level; nothing is dimmed).
 * `node` is the row's NodeRef.
 * `depth` is the nesting depth in the tree (0 = top-level sibling).
 */
export function isTreeRowDimmed(
  path: NodeRef[],
  node: NodeRef,
  depth: number,
): boolean {
  if (path.length === 0) return false
  // There is an active context. A row at depth d is dimmed unless it is
  // exactly the context node at depth d (or it lives inside the path).
  const ctxAtDepth = path[depth]
  if (ctxAtDepth === undefined) {
    // Row is deeper than the context path — always inside context, not dimmed.
    return false
  }
  return !nodeEq(ctxAtDepth, node)
}

/**
 * Collapse a structural selection into the kernel's parallel kind/id arrays
 * (`group_nodes`, `make_component`, …) — or refuse with `null` if ANY node
 * has no kernel NodeId (the sketch-scoped kinds).
 *
 * This is the id-space boundary: sketch handles live in a different slotmap
 * than node ids, and slotmaps reuse bit patterns, so forwarding a sketch id
 * as kind 0 can silently address an UNRELATED live object. Callers that feed
 * node-id-keyed wasm calls must collapse through here rather than mapping
 * kinds ad hoc, and must treat `null` as a typed refusal — never a fallback.
 */
export function structuralSelection(
  nodes: readonly NodeRef[],
): { kinds: Uint8Array; ids: BigUint64Array } | null {
  const kinds: number[] = []
  const ids: bigint[] = []
  for (const n of nodes) {
    const kind = nodeKindToNumber(n.kind)
    if (kind < 0) return null
    kinds.push(kind)
    ids.push(n.id)
  }
  return { kinds: new Uint8Array(kinds), ids: new BigUint64Array(ids) }
}

/**
 * Whether a selection can be folded into a component.
 * Rules: one or more distinct objects, groups, or instances — a selected
 * instance becomes a nested member of the new definition — and no
 * sketch-scoped nodes (they have no kernel NodeId; see
 * `structuralSelection`). A single object is the common case; multiple must
 * be siblings (share a parent), like canGroup but without its ≥2 requirement.
 */
export function canMakeComponent(
  selected: NodeRef[],
  parentOf: (n: NodeRef) => bigint | undefined,
): boolean {
  // Objects, groups, and instances: a selected instance becomes a NESTED
  // member of the new definition (the kernel keeps groups whole and folds
  // instances in). A sketch-kind node must never reach the kernel's
  // node-id space.
  if (selected.some((n) => n.kind !== 'object' && n.kind !== 'group' && n.kind !== 'instance'))
    return false

  // Deduplicate by kind+id.
  const seen = new Set<string>()
  const distinct: NodeRef[] = []
  for (const n of selected) {
    const key = `${n.kind}:${n.id}`
    if (!seen.has(key)) {
      seen.add(key)
      distinct.push(n)
    }
  }
  if (distinct.length < 1) return false

  // A single node is always fine; multiple must share one parent (siblings).
  const firstParent = parentOf(distinct[0])
  return distinct.every((n) => {
    const p = parentOf(n)
    if (firstParent === undefined) return p === undefined
    return p === firstParent
  })
}

/**
 * Whether the selection contains exactly one instance (for Place Instance).
 */
export function canPlaceInstance(selected: NodeRef[]): boolean {
  return selected.length === 1 && selected[0].kind === 'instance'
}

/**
 * Whether the selection is exactly one instance (for Explode).
 * Mirrors canPlaceInstance — same rule, separate name for clarity.
 */
export function canExplodeInstance(selected: NodeRef[]): boolean {
  return selected.length >= 1 && selected.every((n) => n.kind === 'instance')
}

/**
 * Whether the selection is exactly one instance (for Make Unique).
 * Mirrors canPlaceInstance — same rule, separate name for clarity.
 */
export function canMakeUnique(selected: NodeRef[]): boolean {
  return selected.length === 1 && selected[0].kind === 'instance'
}

/**
 * Whether two or more selected nodes can be grouped: they must all
 * share the same parent (all top-level, or all direct children of one group).
 * Requires at least 2 distinct nodes.
 *
 * `parentOf` should return the containing group id, or undefined if top-level.
 */
export function canGroup(
  selected: NodeRef[],
  parentOf: (n: NodeRef) => bigint | undefined,
): boolean {
  if (selected.length < 2) return false

  // Only nodes with a kernel NodeId can be grouped — a sketch-scoped ref in
  // the selection disqualifies it outright (see `structuralSelection`).
  if (selected.some((n) => nodeKindToNumber(n.kind) < 0)) return false

  // Deduplicate by kind+id
  const seen = new Set<string>()
  const distinct: NodeRef[] = []
  for (const n of selected) {
    const key = `${n.kind}:${n.id}`
    if (!seen.has(key)) {
      seen.add(key)
      distinct.push(n)
    }
  }
  if (distinct.length < 2) return false

  // All must share the same parent
  const firstParent = parentOf(distinct[0])
  return distinct.every((n) => {
    const p = parentOf(n)
    // Both undefined (top-level), or both same group id
    if (firstParent === undefined) return p === undefined
    return p === firstParent
  })
}

/**
 * Whether the boolean commands (Union / Subtract / Intersect) apply: exactly
 * two distinct **top-level** operands, each a plain object, a group, or a
 * component instance.
 *
 * Top-level-ness mirrors the kernel's `GroupedOperand` refusal (a replacing
 * op consumes its operands and emits top-level results), so the gate never
 * lights up for a nested node picked in the Outliner only to be refused on
 * commit. An instance operand is deliberately allowed to light up the
 * command (playtest finding 4: the engrave/emboss use case needs a boolean
 * against 3D text, which is always a component) — the kernel refuses an
 * instance operand outright (`BooleanOperandHasInstance`), but the app
 * transparently makes it unique, explodes it, and retries
 * (`Viewport.tsx`'s `runBoolean`/`explodeInstanceOperand`) rather than
 * leaving the command disabled for a selection the flow can actually
 * handle. Deeper eligibility — solidity, an instance nested INSIDE a
 * group operand's subtree (which the auto-explode does not reach) — stays
 * with the kernel, which refuses typed.
 *
 * `isOperand` reports whether the node is a live object/group/instance in
 * the scene (the caller checks against the scene's id lists); `parentOf`
 * returns the containing group id, or undefined if top-level (as for
 * `canGroup`).
 */
export function canBoolean(
  selected: NodeRef[],
  parentOf: (n: NodeRef) => bigint | undefined,
  isOperand: (n: NodeRef) => boolean,
): boolean {
  if (selected.length < 2) return false
  if (new Set(selected.map(nodeKey)).size !== selected.length) return false
  return selected.every(
    (n) =>
      (n.kind === 'object' || n.kind === 'group' || n.kind === 'instance') &&
      isOperand(n) &&
      parentOf(n) === undefined,
  )
}

/**
 * Whether the boolean commands apply while editing INSIDE a component
 * instance's own definition (component-edit-parity.md phase A2): two or
 * more distinct 'object' nodes, all live MEMBERS of the entered definition —
 * `boolean_in_component_many` requires every operand from the SAME component. A
 * definition is flat (no nesting), so there is no "top-level" concept to
 * check here the way `canBoolean` checks it for the world.
 *
 * `isMember` reports whether the node is a live member of the entered
 * definition (the caller checks against `component_member_objects`).
 */
export function canBooleanInComponent(
  selected: NodeRef[],
  isMember: (n: NodeRef) => boolean,
): boolean {
  if (selected.length < 2) return false
  if (new Set(selected.map(nodeKey)).size !== selected.length) return false
  return selected.every((n) => n.kind === 'object' && isMember(n))
}

/**
 * Where an Outliner drag from `dragged` may drop onto `target`, or `null`
 * if the drop is refused — a pure gate the row's pointer handlers consult
 * before highlighting a drop target and before firing `reparent_nodes`.
 * Mirrors `Document::reparent_nodes`'s own refusals (`GroupCycle`,
 * `ExplodeSessionScope`) so the UI never highlights a target the kernel
 * would immediately refuse.
 *
 * `dragged` is every row being moved — the single dragged row, or the
 * whole current selection when the dragged row is part of it. `target` is
 * the row the pointer is over: a group row to move into, or `'root'` for
 * the Model row (move to the top level).
 *
 * Refused (`null`) when:
 * - `dragged` is empty, or any dragged node lacks a kernel NodeId (a
 *   sketch-scoped ref never reaches `reparent_nodes`; see
 *   `structuralSelection`).
 * - `view.sessionOpen` — a group/component edit session is open; the
 *   kernel refuses `ExplodeSessionScope` regardless of target.
 * - `target` is neither a group row nor `'root'` (an instance row, a
 *   sketch row, an object row — none can contain other nodes).
 * - `target` names a group that IS one of the dragged nodes, or lies
 *   inside one of the dragged groups' own subtree (dropping a group onto
 *   itself, or onto one of its own descendants) — the kernel's
 *   `GroupCycle`.
 *
 * Returns the resolved parent to pass to `reparent_nodes`: the target
 * group's id, or `undefined` for the top level. A target every dragged
 * node already sits directly under is still a valid (if no-op) drop —
 * `reparent_nodes` itself silently skips already-there nodes.
 */
export function dropTargetFor(
  dragged: readonly NodeRef[],
  target: NodeRef | 'root',
  view: {
    getGroupMembers: (groupId: bigint) => NodeRef[]
    sessionOpen: boolean
    /** Whether a node is frozen (locked, or inside something locked): a
     *  frozen row cannot be dragged, and nothing drops into a frozen group
     *  (the kernel refuses both). Omitted: nothing is frozen. */
    isFrozen?: (node: NodeRef) => boolean
  },
): { group: bigint | undefined } | null {
  if (dragged.length === 0) return null
  if (view.sessionOpen) return null
  if (dragged.some((n) => nodeKindToNumber(n.kind) < 0)) return null
  if (view.isFrozen !== undefined && dragged.some(view.isFrozen)) return null

  if (target === 'root') return { group: undefined }
  if (target.kind !== 'group') return null
  if (view.isFrozen?.(target) === true) return null

  // A group cannot end up inside itself or inside one of its own
  // descendants — mirrors the kernel's subtree walk (GroupCycle).
  // Explicit stack: groups can nest 100,000 deep.
  const subtreeContains = (root: NodeRef, needle: bigint): boolean => {
    const stack: NodeRef[] = [root]
    // Each group once: a group parent cycle in a malformed file would
    // otherwise loop forever.
    const expanded = new Set<bigint>()
    while (stack.length > 0) {
      const n = stack.pop() as NodeRef
      if (n.kind !== 'group') continue
      if (n.id === needle) return true
      if (expanded.has(n.id)) continue
      expanded.add(n.id)
      const members = view.getGroupMembers(n.id)
      for (let i = members.length - 1; i >= 0; i--) stack.push(members[i])
    }
    return false
  }
  if (dragged.some((n) => subtreeContains(n, target.id))) return null

  return { group: target.id }
}

/**
 * Whether the selection can be ungrouped: exactly one selected node that is
 * a group.
 */
export function canUngroup(selected: NodeRef[]): boolean {
  return selected.length >= 1 && selected.every((n) => n.kind === 'group')
}

/**
 * How a pick combines with the current selection — SketchUp's Select-tool
 * modifier matrix (`selectModeFor` in viewport/selectModifiers.ts maps the
 * pointer event's modifiers onto it):
 *
 * - `'replace'` — a plain click / marquee: the pick becomes the selection.
 * - `'toggle'`  — Shift: each picked node flips (in ↔ out).
 * - `'add'`     — Ctrl/⌘/Option: picked nodes join; nothing ever leaves.
 * - `'subtract'`— Shift+Ctrl/⌘/Option: picked nodes leave; nothing joins.
 */
export type SelectMode = 'replace' | 'toggle' | 'add' | 'subtract'

/**
 * Next selection after a click. Selection is an **ordered** list (index 0 is
 * the primary pick); order matters for booleans (Subtract = first − second).
 *
 * - `node === null` (empty click) → clear under `'replace'`; every other
 *   mode leaves the selection alone (a Shift-click on air is not a
 *   "deselect everything" — SketchUp keeps the selection too).
 * - `'toggle'` → append if absent, remove if present, preserving the order
 *   of the survivors.
 * - `'add'` → append if absent, else unchanged.
 * - `'subtract'` → remove if present, else unchanged.
 * - `'replace'` → `[node]`.
 */
export function nextSelection<T extends SelItem>(
  current: T[],
  node: T | null,
  mode: SelectMode,
): T[] {
  if (node === null) {
    return mode === 'replace' ? [] : current
  }
  if (mode === 'replace') {
    return [node]
  }
  const key = selKey(node)
  const exists = current.some((n) => selKey(n) === key)
  if (mode === 'add') return exists ? current : [...current, node]
  if (mode === 'subtract') return exists ? current.filter((n) => selKey(n) !== key) : current
  return exists ? current.filter((n) => selKey(n) !== key) : [...current, node]
}

/**
 * Next selection after a MULTI-node pick (a marquee, Select All, Invert
 * Selection). The same four modes as `nextSelection`, applied per node:
 *
 * - `'replace'` → `nodes` (an empty marquee clears, like clicking air).
 * - `'toggle'` → every picked node flips: the ones already selected leave,
 *   the rest join (SketchUp's Shift-marquee).
 * - `'add'` → the ones not yet selected join, in pick order, no duplicates.
 * - `'subtract'` → the picked ones leave.
 *
 * Survivors keep their order (index 0 stays the primary pick). Returns the
 * ORIGINAL array when nothing changes, so a state setter can hand it back
 * without a render churn.
 */
export function mergeSelection<T extends SelItem>(
  current: T[],
  nodes: T[],
  mode: SelectMode,
): T[] {
  if (mode === 'replace') return nodes
  const picked = new Set(nodes.map(selKey))
  const have = new Set(current.map(selKey))
  if (mode === 'add') {
    const fresh = nodes.filter((n) => !have.has(selKey(n)))
    return fresh.length === 0 ? current : [...current, ...fresh]
  }
  if (mode === 'subtract') {
    const kept = current.filter((n) => !picked.has(selKey(n)))
    return kept.length === current.length ? current : kept
  }
  const kept = current.filter((n) => !picked.has(selKey(n)))
  const fresh = nodes.filter((n) => !have.has(selKey(n)))
  if (fresh.length === 0 && kept.length === current.length) return current
  return [...kept, ...fresh]
}

/** The slice of the wasm `Scene` that `pruneDeadSelection` reads. A draft
 * ref is alive while its plane's listing still holds its key
 * (`plane_units_json`); a scene without the listing treats every draft ref
 * as dead. */
export interface SelectionLivenessView {
  object_ids(): ArrayLike<bigint>
  group_ids(): ArrayLike<bigint>
  instance_ids(): ArrayLike<bigint>
  sketch_ids(): ArrayLike<bigint>
  /** The shown guides (a guide on a hidden tag is not listed). */
  guide_ids?(): ArrayLike<bigint>
  /** The shown annotations. */
  shown_annotation_ids?(): ArrayLike<bigint>
  plane_units_json?(ctx: string): string
  pick_plane_unit?(ctx: string, ray: Float64Array, tolerance: number): string
  history_generation?(): bigint
}

/**
 * Drop selection entries whose nodes the document no longer holds — the
 * reconcile that keeps the APP selection honest after any mutation that can
 * kill nodes (undo/redo above all, but also deletes, booleans consuming
 * their operands, extrusions consuming sketches…). Object Info and the
 * contextual dock render from this selection, so a stale entry shows a
 * phantom "N selected" and arms tools with dead handles.
 *
 * A guide or an annotation is kept while it is shown: one deleted, undone,
 * or put on a hidden tag leaves the selection, since it can no longer be
 * selected and a stale handle would refuse the whole of a mixed Delete.
 *
 * Handles are generational (DEVELOPMENT.md): a dead handle can never alias
 * a live node, so membership tests against the live id lists are exact.
 * Returns the ORIGINAL array when every entry is alive, so a state setter
 * can hand the result straight back without a render churn.
 */
export function pruneDeadSelection<T extends SelItem>(
  scene: SelectionLivenessView,
  selected: T[],
  scopedObjects: readonly bigint[] = [],
  scopedSketches: readonly bigint[] = [],
): T[] {
  if (selected.length === 0) return selected

  // Lazily built: most selections are structural nodes only.
  let objects: Set<bigint> | null = null
  let groups: Set<bigint> | null = null
  let instances: Set<bigint> | null = null
  let sketches: Set<bigint> | null = null
  let guides: Set<bigint> | null = null
  let annotations: Set<bigint> | null = null
  const sketchSet = (): Set<bigint> =>
    (sketches ??= new Set([...Array.from(scene.sketch_ids()), ...scopedSketches]))

  const alive = (n: SelItem): boolean => {
    switch (n.kind) {
      case 'guide':
        return (guides ??= new Set(Array.from(scene.guide_ids?.() ?? []))).has(n.id)
      case 'annotation':
        return (annotations ??= new Set(Array.from(scene.shown_annotation_ids?.() ?? []))).has(n.id)
      case 'object':
        return (objects ??= new Set([...Array.from(scene.object_ids()), ...scopedObjects])).has(n.id)
      case 'group':
        return (groups ??= new Set(Array.from(scene.group_ids()))).has(n.id)
      case 'instance':
        return (instances ??= new Set(Array.from(scene.instance_ids()))).has(n.id)
      case 'sketch':
        return sketchSet().has(n.id)
      case 'draft-island':
      case 'draft-curve':
      case 'draft-edge':
      case 'draft-region':
        if (scene.plane_units_json === undefined) return false
        return draftRefAlive(scene as PlaneUnitsScene, n)
    }
  }

  const kept = selected.filter(alive)
  return kept.length === selected.length ? selected : kept
}
