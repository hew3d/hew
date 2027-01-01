/**
 * What a freshly loaded document hides: the hidden-node and hidden-tag sets
 * its registries carry, and the walk from those sets to the leaf
 * object/instance ids a renderer hides. Pure, so the editor, Shop Mode
 * (both through `io/documentLoad.ts`, which re-exports these) and the
 * embeddable viewer compute the same union.
 */

import { collectLeafIds, nodeKey, nodeKindToNumber, nodeRefFromJs, type NodeRef } from '../panels/nodeModel'
import { isPathUnder, tagPathKey } from '../panels/tagModel'
import { knownTagPaths, nodeTagPaths } from '../panels/tagPaths'

/** The slice of a kernel `Scene` these read. */
export interface HiddenScene {
  tag_meta_paths(): string[]
  tag_meta_segments?(): string[]
  tag_meta_hidden(): Uint8Array
  user_hidden_kinds(): Uint8Array
  user_hidden_ids(): BigUint64Array
  object_ids(): BigUint64Array
  group_ids(): BigUint64Array
  instance_ids(): BigUint64Array
  group_members(group: bigint): { readonly kind: string; readonly id: bigint }[]
  node_tags(kind: number, id: bigint): string[]
  node_tag_segments?(kind: number, id: bigint): string[]
}

/**
 * Build the set of tag-path keys marked hidden-by-default in the document's
 * tag metadata registry (`scene.tag_meta_paths()`/`tag_meta_hidden()`) —
 * this covers tags no node carries (e.g. an imported `.skp` layer list,
 * empty layers included), so a hidden empty layer still comes up hidden.
 * Pure function of `scene`; a freshly loaded document's registries are the
 * only state it reads.
 */
export function seedHiddenTagPathsFromRegistry(scene: HiddenScene): Set<string> {
  const paths = knownTagPaths(scene)
  const hidden = scene.tag_meta_hidden()
  const seeded = new Set<string>()
  for (let i = 0; i < paths.length; i++) {
    if (hidden[i] !== 1) continue
    if (paths[i].length > 0) seeded.add(tagPathKey(paths[i]))
  }
  return seeded
}

/**
 * Build the set of hidden-node keys (`nodeKey` strings) from the document's
 * persisted USER-hidden registry (`scene.user_hidden_kinds()`/
 * `user_hidden_ids()`, manifest v6) — this is how imported `.skp` hidden
 * groups/components/instances (and a re-opened `.hew` with nodes previously
 * eye-toggled) arrive, since the hidden-node set itself is session-only
 * view state that gets reset on every load.
 */
export function seedHiddenKeysFromRegistry(scene: HiddenScene): Set<string> {
  const kinds = scene.user_hidden_kinds()
  const ids = scene.user_hidden_ids()
  const kindNames: NodeRef['kind'][] = ['object', 'group', 'instance']
  const seeded = new Set<string>()
  for (let i = 0; i < kinds.length; i++) {
    const kind = kindNames[kinds[i]]
    if (kind === undefined) continue
    seeded.add(nodeKey({ kind, id: ids[i] }))
  }
  return seeded
}

/**
 * Resolve the full renderer-hidden leaf sets (deduplicated object/instance
 * ids) implied by a hidden-node-key set plus a hidden-tag-path set — the
 * union walk `App.tsx`'s `pushUnionHidden` runs on every hide-toggle, and
 * (this refactor's reason for existing here) the SAME walk a shell's
 * boot-time seed needs to reproduce the editor's exact initial hidden set
 * from `seedHiddenKeysFromRegistry`/`seedHiddenTagPathsFromRegistry`'s
 * output, without duplicating the walk per shell.
 *
 * Pure function of `scene` plus the two hidden-key sets: no renderer/kernel
 * side effects. `hiddenKeys` entries are `nodeKey` strings for the
 * manually-hidden nodes (always `object`/`group`/`instance` — the only
 * kinds a hide toggle ever targets, so the plain `kind:id` split below never
 * meets a sketch-scoped `kind:sketch:id` key); `hiddenTagPaths` entries are
 * `tagPathKey`-encoded path arrays. A hidden GROUP's/tag's coverage expands
 * through `collectLeafIds`/`isPathUnder` exactly as the live editor's own
 * eye toggles do. The caller decides what to do with the result — App.tsx
 * additionally pushes it into the kernel's inference-hide state via
 * `scene.set_hidden` (so snap/pick skip hidden geometry), a real kernel call
 * Shop Mode's view-state-only posture never makes; Shop Mode instead feeds
 * the result straight to `ViewportApi.setHidden`.
 */
export function unionHiddenLeafIds(
  scene: HiddenScene,
  hiddenKeys: ReadonlySet<string>,
  hiddenTagPaths: ReadonlySet<string>,
): { objectIds: bigint[]; instanceIds: bigint[] } {
  const getGroupMembers = (groupId: bigint): NodeRef[] =>
    scene.group_members(groupId).map((m) => nodeRefFromJs(m as { kind: string; id: bigint }))

  const hiddenObjectIds: bigint[] = []
  const hiddenInstanceIds: bigint[] = []

  // --- (a) manual per-node hides ---
  for (const k of hiddenKeys) {
    const colonIdx = k.indexOf(':')
    const kind = k.slice(0, colonIdx) as NodeRef['kind']
    const id = BigInt(k.slice(colonIdx + 1))
    const { objectIds, instanceIds } = collectLeafIds({ kind, id }, getGroupMembers)
    // A loop, not push(...ids): spreading 100,000+ ids overflows the stack.
    for (const o of objectIds) hiddenObjectIds.push(o)
    for (const i of instanceIds) hiddenInstanceIds.push(i)
  }

  // --- (b) tag-path hides ---
  if (hiddenTagPaths.size > 0) {
    // Build the current tag list from the scene using first-class tag data.
    const allNodes = [
      ...Array.from(scene.object_ids()).map((id) => ({ kind: 'object' as const, id })),
      ...Array.from(scene.group_ids()).map((id) => ({ kind: 'group' as const, id })),
      ...Array.from(scene.instance_ids()).map((id) => ({ kind: 'instance' as const, id })),
    ]
    const tagged: { node: NodeRef; path: string[] }[] = []
    for (const raw of allNodes) {
      const node: NodeRef = raw as NodeRef
      const kindNum = nodeKindToNumber(node.kind)
      if (kindNum < 0) continue
      for (const path of nodeTagPaths(scene, kindNum, node.id)) tagged.push({ node, path })
    }

    // For each hidden tag path, collect all nodes whose tag path is at or
    // under it — one pass over all tagged nodes.
    const hiddenAnchorPaths: string[][] = []
    for (const key of hiddenTagPaths) {
      try {
        const parsed = JSON.parse(key)
        if (Array.isArray(parsed)) hiddenAnchorPaths.push(parsed as string[])
      } catch { /* invalid key — skip */ }
    }

    // A node is covered if its tag path is at or under any hidden anchor path.
    for (const { node, path } of tagged) {
      const covered = hiddenAnchorPaths.some((anchor) => isPathUnder(path, anchor))
      if (!covered) continue
      const { objectIds, instanceIds } = collectLeafIds(node, getGroupMembers)
      // A loop, not push(...ids): spreading 100,000+ ids overflows the stack.
      for (const o of objectIds) hiddenObjectIds.push(o)
      for (const i of instanceIds) hiddenInstanceIds.push(i)
    }
  }

  // Deduplicate (a leaf may be covered by multiple hidden paths/tags).
  return {
    objectIds: [...new Set(hiddenObjectIds)],
    instanceIds: [...new Set(hiddenInstanceIds)],
  }
}

/** `node` and the groups above it, nearest first. */
export function nodeAndGroupsAbove(
  scene: { node_parent(kind: number, id: bigint): bigint | undefined },
  node: NodeRef,
): NodeRef[] {
  const chain: NodeRef[] = [node]
  if (nodeKindToNumber(node.kind) < 0) return chain
  // A group met twice is a parent cycle from a malformed file: stop there.
  const climbed = new Set<bigint>()
  let parent = scene.node_parent(nodeKindToNumber(node.kind), node.id)
  while (parent !== undefined && !climbed.has(parent)) {
    climbed.add(parent)
    chain.push({ kind: 'group', id: parent })
    parent = scene.node_parent(1, parent)
  }
  return chain
}

type TagScene = Pick<HiddenScene, 'node_tags'> & Parameters<typeof nodeAndGroupsAbove>[0]

/** The hidden tag that hides `node` (its own, or a group's above it), as its
 *  path; `null` when no tag does. */
export function hidingTag(scene: TagScene, node: NodeRef, hiddenTagPaths: ReadonlySet<string>): string[] | null {
  if (hiddenTagPaths.size === 0 || nodeKindToNumber(node.kind) < 0) return null
  const anchors = [...hiddenTagPaths].map((key) => JSON.parse(key) as string[])
  for (const n of nodeAndGroupsAbove(scene, node)) {
    for (const raw of scene.node_tags(nodeKindToNumber(n.kind), n.id)) {
      const path = raw.split('/').map((s) => s.trim()).filter((s) => s.length > 0)
      const anchor = anchors.find((a) => path.length > 0 && isPathUnder(path, a))
      if (anchor !== undefined) return anchor
    }
  }
  return null
}

/** Whether `node` is hidden: by its own eye, a group above it, or a tag. */
export function isNodeHidden(
  scene: TagScene,
  node: NodeRef,
  hiddenKeys: ReadonlySet<string>,
  hiddenTagPaths: ReadonlySet<string>,
): boolean {
  if (nodeKindToNumber(node.kind) < 0) return false
  if (hiddenKeys.size > 0 && nodeAndGroupsAbove(scene, node).some((n) => hiddenKeys.has(nodeKey(n)))) return true
  return hidingTag(scene, node, hiddenTagPaths) !== null
}

type FlagScene = { node_user_hidden(kind: number, id: bigint): boolean }

/** The objects, groups and instances among `nodes` whose own hidden flag is
 *  clear (what Edit ▸ Hide takes) or, with `hidden`, set. */
export function nodesWithHiddenFlag(scene: FlagScene, nodes: readonly NodeRef[], hidden: boolean): NodeRef[] {
  return nodes.filter((n) => {
    const kind = nodeKindToNumber(n.kind)
    return kind >= 0 && scene.node_user_hidden(kind, n.id) === hidden
  })
}

type LiveScene = Pick<HiddenScene, 'object_ids' | 'group_ids'> & {
  /** The definition holding a live member node; undefined for any other. */
  owner_definition(kind: number, id: bigint): bigint | undefined
  instance_def(instance: bigint): bigint | undefined
}

/** The nodes among `nodes` that still exist. A deleted node keeps its hidden
 *  flag, and a definition's members are not in `object_ids` or `group_ids`. */
export function liveNodes(scene: LiveScene, nodes: readonly NodeRef[]): NodeRef[] {
  if (nodes.length === 0) return []
  const objects = new Set(scene.object_ids())
  const groups = new Set(scene.group_ids())
  const member = (n: NodeRef) => scene.owner_definition(nodeKindToNumber(n.kind), n.id) !== undefined
  return nodes.filter((n) =>
    n.kind === 'object' ? objects.has(n.id) || member(n)
    : n.kind === 'group' ? groups.has(n.id) || member(n)
    : n.kind === 'instance' && scene.instance_def(n.id) !== undefined)
}

/** Every live node carrying its own hidden flag (Edit ▸ Unhide All). */
export function liveUserHiddenNodes(scene: LiveScene & Pick<HiddenScene, 'user_hidden_kinds' | 'user_hidden_ids'>): NodeRef[] {
  const kinds = scene.user_hidden_kinds()
  const ids = scene.user_hidden_ids()
  const kindNames: NodeRef['kind'][] = ['object', 'group', 'instance']
  return liveNodes(scene, Array.from(ids, (id, i) => ({ kind: kindNames[kinds[i]], id }) as NodeRef))
}
