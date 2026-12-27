/**
 * Linked paste — a paste into the same document that makes a placement of
 * the copied thing's set instead of an independent copy.
 *
 * Copy records where the bytes came from (`LinkSource`). A paste links only
 * while the document and window still match and every copied node is still a
 * live node; after a delete (Cut) or a different document it is the ordinary
 * independent paste. A loose Object or Group is wrapped as a set first; an
 * Instance simply gets another placement of its own shape.
 */

import { t } from '@lingui/core/macro'
import type { Scene as WasmScene } from '../wasm/loader'
import type { LinkNode, LinkSource } from './modelClipboard'
import type { LibraryInsertResult } from '../tools/LibraryPlaceTool'
import { inHistoryBracket } from '../tools/transformSelection'
import { composeAffine } from '../tools/transformMath'
import { invertAffine3x4 } from '../viewport/geoHelpers'

type PasteScene = Pick<
  WasmScene,
  | 'ensure_document_id'
  | 'extract_clipboard'
  | 'extract_item_placement'
  | 'node_is_live'
  | 'wrap_linked'
  | 'instance_def'
  | 'instance_pose'
  | 'place_instance'
  | 'instance_appearance_material'
  | 'set_instance_material'
  | 'instance_name'
  | 'set_node_name'
  | 'copy_node_data'
  | 'can_wrap_linked'
  | 'object_bounds'
  | 'group_members'
  | 'instance_expanded_members'
  | 'node_locked'
  | 'node_parent'
  | 'reparent_nodes'
  | 'history_bracket_open'
  | 'history_bracket_commit'
  | 'history_bracket_abort'
>

const KIND_NUMBER = { object: 0, group: 1, instance: 2 } as const
const IDENTITY = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]
/** `instance_appearance_material`'s answer when the copy needs no material. */
const NO_MATERIAL = 0xffff_ffff_ffff_ffffn

/**
 * The copied nodes a paste can link to right now, or null when it cannot:
 * the same document (and load of it), the same window, and every node still
 * live. After a linked paste wrapped the loose source the placement stands
 * for it, but undoing that paste unwraps it again, so both spellings are
 * tried.
 */
export function resolveLinkSource(
  scene: PasteScene,
  source: LinkSource | null,
  nonce: string,
  generation: number,
): LinkSource['nodes'] | null {
  if (source === null || source.nodes.length === 0) return null
  if (source.nonce !== nonce || source.generation !== generation) return null
  if (scene.ensure_document_id() !== source.documentId) return null
  const live = (nodes: LinkSource['nodes']): boolean =>
    nodes.length > 0 && nodes.every((n) => scene.node_is_live(KIND_NUMBER[n.kind], n.id))
  if (live(source.nodes)) return source.nodes
  if (source.repointed !== undefined && live(source.repointed)) return source.repointed
  return null
}

/** Whether the kernel would link these nodes right now. An instance takes
 *  another placement; an Object or Group has to be wrapped first, which a
 *  lock on what holds it, or an open group it is outside of, rules out. */
export function canLinkNow(scene: PasteScene, nodes: LinkSource['nodes']): boolean {
  return nodes.every((n) => n.kind === 'instance' || scene.can_wrap_linked(KIND_NUMBER[n.kind], n.id))
}

/** The bottom center of an Object's or Group's solids, in the world; `null`
 *  when it holds none. */
function bottomCenter(scene: PasteScene, node: LinkNode): [number, number, number] | null {
  const lo = [Infinity, Infinity, Infinity]
  const hi = [-Infinity, -Infinity, -Infinity]
  const add = (b: ArrayLike<number>) => {
    for (let i = 0; i < 3; i++) {
      lo[i] = Math.min(lo[i], b[i])
      hi[i] = Math.max(hi[i], b[i + 3])
    }
  }
  const walk = (kind: string, id: bigint) => {
    if (kind === 'object') add(scene.object_bounds(id))
    else if (kind === 'group') for (const m of scene.group_members(id)) walk(m.kind, m.id)
    else {
      const pose = scene.instance_pose(id)
      if (pose === undefined) return
      for (const o of scene.instance_expanded_members(id)) add(scene.object_bounds(o, pose))
    }
  }
  walk(node.kind, node.id)
  return Number.isFinite(lo[0]) ? [(lo[0] + hi[0]) / 2, (lo[1] + hi[1]) / 2, lo[2]] : null
}

/** Where `node` stands now, in `LinkNode.at`'s terms. */
function whereNow(scene: PasteScene, node: LinkNode): number[] | undefined {
  if (node.kind === 'instance') {
    const pose = scene.instance_pose(node.id)
    return pose === undefined ? undefined : Array.from(pose)
  }
  const c = bottomCenter(scene, node)
  return c === null ? undefined : [1, 0, 0, c[0], 0, 1, 0, c[1], 0, 0, 1, c[2]]
}

/** `nodes` with where each one stands, for Copy to record. */
export function recordLinkNodes(scene: PasteScene, nodes: LinkSource['nodes']): LinkSource['nodes'] {
  return nodes.map((n) => ({ ...n, at: whereNow(scene, n) }))
}

/** The move that takes `node` as it stands back to where it stood at Copy;
 *  `null` when that is not known. */
function moveBack(scene: PasteScene, node: LinkNode): Affine12 | null {
  const now = node.at === undefined ? undefined : whereNow(scene, node)
  const undo = now === undefined ? null : invertAffine3x4(now)
  return node.at === undefined || undo === null ? null : asAffine(composeAffine(asAffine(undo), asAffine(node.at)))
}

const near = (a: ArrayLike<number>, b: ArrayLike<number>): boolean =>
  Array.from(a).every((v, i) => Math.abs(v - b[i]) < 1e-9)

/** What the ghost of a linked paste shows, in the item coordinates the click
 *  places (`orientation` is the item's frame at Copy). One part when nothing
 *  has moved since Copy; otherwise one per node, each put back where it was
 *  copied from. `null` when the nodes cannot be read. */
export function linkedGhostParts(
  scene: PasteScene,
  nodes: LinkSource['nodes'],
  copyAffine: readonly number[] | null,
  nonce: string,
): { bytes: Uint8Array; move: number[] | null }[] | null {
  const whole = linkedPastePreview(scene, nodes, nonce)
  if (whole === null) return null
  const still = nodes.every((n) => {
    const now = n.at === undefined ? undefined : whereNow(scene, n)
    return n.at === undefined || (now !== undefined && near(now, n.at))
  })
  const back = copyAffine === null ? null : invertAffine3x4(Array.from(copyAffine))
  if (back === null || (still && near(whole.placement, copyAffine!))) return [{ bytes: whole.bytes, move: null }]
  const parts: { bytes: Uint8Array; move: number[] }[] = []
  for (const node of nodes) {
    const one = linkedPastePreview(scene, [node], nonce)
    const moved = moveBack(scene, node)
    if (one === null || moved === null) return null
    parts.push({ bytes: one.bytes, move: Array.from(composeAffine(composeAffine(asAffine(one.placement), moved), asAffine(back))) })
  }
  return parts
}

/** The line said after a paste that was to be linked and could not be. */
export const originalGoneNotice = (): string => t`Pasted as an independent copy: the original is gone.`
export const cannotLinkNotice = (): string =>
  t`Pasted as an independent copy: the original can't be linked right now.`

/** Whether a paste may link (see `resolveLinkSource`). */
export function canPasteLinked(
  scene: PasteScene,
  source: LinkSource | null,
  nonce: string,
  generation: number,
): boolean {
  return resolveLinkSource(scene, source, nonce, generation) !== null
}

/** Whether Paste linked has something to do: the originals are live (see
 *  `resolveLinkSource`) and can be linked (see `canLinkNow`). */
export function canPasteLinkedNow(
  scene: PasteScene,
  source: LinkSource | null,
  nonce: string,
  generation: number,
): boolean {
  const nodes = resolveLinkSource(scene, source, nonce, generation)
  return nodes !== null && canLinkNow(scene, nodes)
}

type Affine12 = [number, number, number, number, number, number, number, number, number, number, number, number]

function asAffine(a: ArrayLike<number>): Affine12 {
  return Array.from(a) as Affine12
}

/**
 * Place linked copies of the copied nodes. `pasteAffine` is the affine the
 * independent paste would have passed to `insert_item` (item to world), and
 * `copyAffine` the placement at copy time, so every copy moves by
 * `pasteAffine · copyAffine⁻¹` from where its source stood at Copy
 * (`LinkNode.at`): a paste is what was copied, even when the source was moved
 * or turned since. Without that record the copy moves from where the source
 * sits now. One undo step. Returns the new placements and the
 * sources that were wrapped, so the caller can keep the clipboard pointing at
 * live nodes. Each copy looks like its source placement: it takes the
 * source's own material unless the set's shared solid has a base, which
 * already shows on the copy.
 */
export function pasteLinked(
  scene: PasteScene,
  nodes: LinkSource['nodes'],
  copyAffine: readonly number[] | null,
  pasteAffine: ArrayLike<number>,
): { result: LibraryInsertResult; sources: LinkSource['nodes'] } {
  const recorded = copyAffine !== null && nodes.every((n) => n.at !== undefined)
  const live = recorded
    ? undefined
    : scene.extract_item_placement(
        Uint8Array.from(nodes.map((n) => KIND_NUMBER[n.kind])),
        BigUint64Array.from(nodes.map((n) => n.id)),
      )
  const back = invertAffine3x4(live !== undefined ? Array.from(live) : [...(copyAffine ?? IDENTITY)])
  if (back === null) throw new Error('Singular: the copied position cannot be inverted')
  const delta = composeAffine(asAffine(back), asAffine(pasteAffine))
  return inHistoryBracket(scene as WasmScene, t`Paste`, () => {
    const ids: bigint[] = []
    const sources: LinkSource['nodes'] = []
    // The copy takes the source placement's own material, as a plain paste
    // does: a wrap moved a painted Object's color onto its placement. A
    // source whose own material is covered by the shared solid's base
    // lends none: the copy shows that base already, and painting it would
    // move the base off the set and show the hidden material instead.
    const place = (from: bigint, def: bigint, pose: ArrayLike<number>): bigint => {
      const id = scene.place_instance(def, Float64Array.from(pose))
      const material = scene.instance_appearance_material(from)
      if (material !== NO_MATERIAL) scene.set_instance_material(id, material)
      return id
    }
    // Read before anything is wrapped.
    const moves = nodes.map((n) => (recorded ? moveBack(scene, n) : null))
    for (const [i, node] of nodes.entries()) {
      const moved = moves[i]
      if (node.kind === 'instance') {
        const def = scene.instance_def(node.id)
        const pose = scene.instance_pose(node.id)
        if (def === undefined || pose === undefined) throw new Error('UnknownInstance: the copied component is gone')
        const from = moved === null ? asAffine(pose) : asAffine(node.at!)
        ids.push(place(node.id, def, composeAffine(from, delta)))
        sources.push(node)
      } else {
        const wrapped = scene.wrap_linked(KIND_NUMBER[node.kind], node.id)
        const def = scene.instance_def(wrapped)
        if (def === undefined) throw new Error('UnknownInstance: the set was not created')
        ids.push(place(wrapped, def, moved === null ? delta : composeAffine(moved, delta)))
        // The set's placement sits at identity, so where it stood at Copy is
        // the move back itself.
        sources.push(moved === null ? { kind: 'instance', id: wrapped } : { kind: 'instance', id: wrapped, at: moved })
      }
    }
    return {
      result: {
        rootKinds: ids.map(() => 2),
        rootIds: ids,
        definitionsReused: 0,
        worldSketchesSkipped: 0,
        annotationsSkipped: 0,
        // A linked paste places nodes only; a copy that carries drawing
        // never links (App.tsx's doCopy), so there is none to draw.
        drawn: [],
      },
      sources,
    }
  })
}

/**
 * `pasteLinked`, with each copy also taking its source placement's own name,
 * tags and plugin data, as Move with the copy modifier does. All one undo step.
 *
 * A placement of a locked component cannot be renamed or tagged, not even a
 * new one, so its copy goes without.
 */
export function pasteLinkedCopies(
  scene: PasteScene,
  nodes: LinkSource['nodes'],
  copyAffine: readonly number[] | null,
  pasteAffine: ArrayLike<number>,
): { result: LibraryInsertResult; sources: LinkSource['nodes'] } {
  return inHistoryBracket(scene as WasmScene, t`Paste`, () => {
    const pasted = pasteLinked(scene, nodes, copyAffine, pasteAffine)
    pasted.sources.forEach((source, i) => {
      const copy = pasted.result.rootIds[i]
      if (scene.node_locked(KIND_NUMBER.instance, copy)) return
      copyNameAndData(scene, source.id, copy)
    })
    return pasted
  })
}

function copyNameAndData(scene: PasteScene, from: bigint, to: bigint): void {
  const name = scene.instance_name(from)
  if (name !== undefined) scene.set_node_name(KIND_NUMBER.instance, to, name)
  // Tags and plugin data, each tag path in its own segments.
  scene.copy_node_data(KIND_NUMBER.instance, from, KIND_NUMBER.instance, to)
}

/**
 * Object ▸ Place Copy: another placement of `from`'s component, `offset`
 * meters along X and Y from it, turned the same way and with its material,
 * name, tags and group. One undo step. `null` when `from` is gone.
 *
 * A locked component's placement cannot be painted, renamed, tagged or
 * moved, so its copy is placed bare at the top level; a locked group takes
 * no new member, so the copy stays outside it.
 */
export function placeCopyBeside(scene: PasteScene, from: bigint, offset: number): bigint | null {
  const def = scene.instance_def(from)
  const pose = scene.instance_pose(from)
  if (def === undefined || pose === undefined) return null
  pose[3] += offset
  pose[7] += offset
  return inHistoryBracket(scene as WasmScene, t`Place Copy`, () => {
    const copy = scene.place_instance(def, pose)
    if (scene.node_locked(KIND_NUMBER.instance, copy)) return copy
    const material = scene.instance_appearance_material(from)
    if (material !== NO_MATERIAL) scene.set_instance_material(copy, material)
    copyNameAndData(scene, from, copy)
    const group = scene.node_parent(KIND_NUMBER.instance, from)
    if (group !== undefined && !scene.node_locked(KIND_NUMBER.group, group)) {
      try {
        scene.reparent_nodes(Uint8Array.of(KIND_NUMBER.instance), BigUint64Array.of(copy), group)
      } catch {
        // A lock higher up refuses the move before changing anything; the
        // copy is placed all the same.
      }
    }
    return copy
  })
}

/**
 * What a linked paste of `nodes` would place right now, for the ghost: a
 * fresh copy of the live nodes, and where that copy sits in the document.
 * The copy-time bytes would show the shape as it was at Copy. `null` when
 * the nodes cannot be read (inside an open component).
 */
export function linkedPastePreview(
  scene: PasteScene,
  nodes: LinkSource['nodes'],
  nonce: string,
): { bytes: Uint8Array; placement: number[] } | null {
  const kinds = Uint8Array.from(nodes.map((n) => KIND_NUMBER[n.kind]))
  const ids = BigUint64Array.from(nodes.map((n) => n.id))
  try {
    const placement = scene.extract_item_placement(kinds, ids)
    if (placement === undefined) return null
    return { bytes: scene.extract_clipboard(kinds, ids, '[]', nonce), placement: Array.from(placement) }
  } catch {
    return null
  }
}

export type PasteMode = 'default' | 'independent' | 'linked'

/** What a paste should do, decided before anything is placed. */
export type PastePlan =
  /** Place linked copies of these live nodes. */
  | { kind: 'linked'; nodes: LinkSource['nodes'] }
  /** Asked for a link and none is possible: say so, paste nothing. */
  | { kind: 'refuse' }
  /** An ordinary paste. `origin` is what `insert_item` links component
   *  definitions back with: the window's token when links are wanted, none
   *  when the paste must stand on its own. */
  | { kind: 'plain'; origin: string | undefined }

/**
 * The origin an independent paste passes to the kernel. No copy carries it,
 * so nothing links; the insert still counts as a clipboard paste, which is
 * what draws the copied drawing (an insert without an origin is a Library
 * insert and skips it).
 */
export function independentPasteOrigin(nonce: string): string {
  return `${nonce}:independent`
}

export function planPaste(
  mode: PasteMode,
  preferLinked: boolean,
  resolved: LinkSource['nodes'] | null,
  nonce: string,
): PastePlan {
  const wantLinked = mode === 'linked' || (mode === 'default' && preferLinked)
  if (wantLinked && resolved !== null) return { kind: 'linked', nodes: resolved }
  if (mode === 'linked') return { kind: 'refuse' }
  return { kind: 'plain', origin: wantLinked ? nonce : undefined }
}
