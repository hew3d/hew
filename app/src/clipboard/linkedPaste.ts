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
import type { LinkSource } from './modelClipboard'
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
  | 'node_tags'
  | 'add_node_tag'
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

/** Whether a paste may link (see `resolveLinkSource`). */
export function canPasteLinked(
  scene: PasteScene,
  source: LinkSource | null,
  nonce: string,
  generation: number,
): boolean {
  return resolveLinkSource(scene, source, nonce, generation) !== null
}

type Affine12 = [number, number, number, number, number, number, number, number, number, number, number, number]

function asAffine(a: ArrayLike<number>): Affine12 {
  return Array.from(a) as Affine12
}

/**
 * Place linked copies of the copied nodes. `pasteAffine` is the affine the
 * independent paste would have passed to `insert_item` (item to world). Every
 * copy moves by `pasteAffine · live⁻¹`, where `live` is where the SOURCE sits
 * now (the same placement `extract_item` would use today), so the copy lands
 * where the ghost showed even when the source was moved after Copy.
 * `copyAffine` (the placement at copy time) is only the fallback when the
 * live one cannot be read. One undo step. Returns the new placements and the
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
  const live = scene.extract_item_placement(
    Uint8Array.from(nodes.map((n) => KIND_NUMBER[n.kind])),
    BigUint64Array.from(nodes.map((n) => n.id)),
  )
  const back = invertAffine3x4(live !== undefined ? Array.from(live) : (copyAffine ?? IDENTITY))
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
    for (const node of nodes) {
      if (node.kind === 'instance') {
        const def = scene.instance_def(node.id)
        const pose = scene.instance_pose(node.id)
        if (def === undefined || pose === undefined) throw new Error('UnknownInstance: the copied component is gone')
        ids.push(place(node.id, def, composeAffine(asAffine(pose), delta)))
        sources.push(node)
      } else {
        const wrapped = scene.wrap_linked(KIND_NUMBER[node.kind], node.id)
        const def = scene.instance_def(wrapped)
        if (def === undefined) throw new Error('UnknownInstance: the set was not created')
        ids.push(place(wrapped, def, delta))
        sources.push({ kind: 'instance', id: wrapped })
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
 * `pasteLinked`, with each copy also taking its source placement's own name
 * and tags, as Move with the copy modifier does. All one undo step.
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
      copyNameAndTags(scene, source.id, copy)
    })
    return pasted
  })
}

function copyNameAndTags(scene: PasteScene, from: bigint, to: bigint): void {
  const name = scene.instance_name(from)
  if (name !== undefined) scene.set_node_name(KIND_NUMBER.instance, to, name)
  for (const tag of scene.node_tags(KIND_NUMBER.instance, from)) {
    scene.add_node_tag(KIND_NUMBER.instance, to, tag.split('/'))
  }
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
    copyNameAndTags(scene, from, copy)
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
