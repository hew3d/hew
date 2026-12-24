/**
 * Linked-copy notices: a rename, a paint or a shape edit that lands on more
 * copies than the one touched says so once it has happened, with one button
 * that takes it back. The edit itself is never changed or held up.
 *
 * Only a person's own edits are heard: rename and paint are reported by their
 * UI paths, and the shape watcher reads each history entry's origin.
 *
 * A notice is stamped with the history generation and the document it was
 * made in; its button acts, and it stays up, only while both are unchanged.
 */

import { useCallback, useEffect, useMemo, useRef, type RefObject } from 'react'
import { plural, t } from '@lingui/core/macro'
import type { Scene as WasmScene } from './wasm/loader'
import type { NodeRef } from './panels/treeModel'
import type { ToastAction } from './toastActions'
import { parseHistoryEntries } from './panels/changesModel'
import { renameLinkedCopy } from './linkedCopies'
import { onlyThisOne } from './linkedCopyCopy'
import { inHistoryBracket } from './tools/transformSelection'
import {
  scaledSiblings, shapeSignature, watchedShape, type LinkedPaint,
} from './linkedNoticeReach'
import { subscribeRetypeSteps } from './tools/retypeWindow'
import {
  getLinkedCopyNotices, linkedCopyNoticeAvailable, subscribeLinkedCopyNotices, takeLinkedCopyNotice,
} from './settings/linkedCopyNotices'

/** The history position a notice (or a baseline) belongs to. */
export interface NoticeStamp {
  generation: string
  docGen: number
}

export interface LinkedNoticeHost {
  sceneRef: RefObject<WasmScene | null>
  docGenerationRef: RefObject<number>
  activeContext: readonly NodeRef[]
  /** Show a notice, replacing any other linked-copy notice. */
  show(message: string, action: ToastAction, stamp: NoticeStamp): void
  /** Close every linked-copy notice whose stamp `keep` refuses. */
  close(keep: (stamp: NoticeStamp) => boolean): void
  /** Run one scene write the way a panel does; false when refused (and toasted). */
  write(op: (scene: WasmScene) => void): boolean
  undo(): void
  redo(): void
  /** A plugin command holds the document. */
  held(): boolean
}

export interface LinkedCopyNoticeHooks {
  documentChanged(): void
  /** The change is not a new edit of the person's: an undo or redo, or a
   *  write made through the API. */
  historyStepped(): void
  sessionChanged(): void
  painted(paint: LinkedPaint): void
  /** Push/Pull through a copy's face with nothing entered: the one shared
   *  shape edit that has no baseline to compare with. */
  sharedShapeEdited(instance: bigint): void
  /** The Outliner's rename of a linked copy. */
  rename(instance: bigint, name: string): void
}

/** History entries that leave every solid's geometry as it was. */
const KEEPS_SHAPE: ReadonlySet<string> = new Set([
  'rename', 'clear-name', 'rename-component', 'rename-material', 'rename-tag',
  'tag', 'untag', 'change-tags', 'delete-tags', 'lock', 'unlock',
  'paint-face', 'paint-object', 'paint-instance', 'replace-material', 'position-texture',
  'material-opacity', 'material-surface', 'material-look', 'delete-material',
])

/** The same edits made through the API, where the entry is labeled with the
 *  method instead of having a kind of its own. */
const KEEPS_SHAPE_METHODS: ReadonlySet<string> = new Set([
  'hew.entity.rename', 'hew.entity.lock', 'hew.entity.unlock',
  'hew.tag.create', 'hew.tag.assign', 'hew.tag.delete', 'hew.tag.rename',
  'hew.material.create', 'hew.material.paint', 'hew.material.set_default', 'hew.material.set_opacity',
  'hew.material.set_pbr', 'hew.material.position_texture', 'hew.material.replace',
])

/** The undo stack's newest entry. */
function newestEntry(scene: WasmScene) {
  const { undo } = parseHistoryEntries(scene.history_entries_json())
  return undo[undo.length - 1]
}

function keepsShape(scene: WasmScene): boolean {
  const entry = newestEntry(scene)
  const id = entry?.kind?.id ?? ''
  if (id !== 'labeled') return KEEPS_SHAPE.has(id)
  return entry.origin !== 'user' && KEEPS_SHAPE_METHODS.has(entry.label)
}

const renamedMessage = (copies: number): string =>
  plural(copies, { one: 'Renamed all # copy.', other: 'Renamed all # copies.' })

const paintedMessage = (copies: number): string =>
  plural(copies, { one: 'Painted all # copy.', other: 'Painted all # copies.' })

const shapedMessage = (others: number, scaled: number): string =>
  t`This also changed ${plural(others, { one: '# copy', other: '# copies' })}, ${plural(scaled, { one: '# of them a different size', other: '# of them a different size' })}.`

export function useLinkedCopyNotices(host: LinkedNoticeHost): LinkedCopyNoticeHooks {
  const hostRef = useRef(host)
  hostRef.current = host

  /** The watched shape as last seen. */
  const baseline = useRef<{ key: string; signature: string } | null>(null)
  /** The last shape notice, to know a retype (the same edit, recommitted).
   *  `before` is null for a notice made with nothing entered; `copy` is the
   *  one edited. */
  const last = useRef<{ key: string; depth: number; before: string | null; copy: bigint } | null>(null)
  const seenGeneration = useRef('')
  const seenDepth = useRef(0)
  const direct = useRef<bigint | null>(null)
  const stepped = useRef(false)
  const queued = useRef(false)

  const stamp = useCallback((): NoticeStamp | null => {
    const scene = hostRef.current.sceneRef.current
    if (scene === null) return null
    return { generation: String(scene.history_generation?.()), docGen: hostRef.current.docGenerationRef.current ?? 0 }
  }, [])

  const isCurrent = useCallback((made: NoticeStamp): boolean => {
    const now = stamp()
    return now !== null && now.generation === made.generation && now.docGen === made.docGen
  }, [stamp])

  const closeStale = useCallback(() => {
    hostRef.current.close(isCurrent)
  }, [isCurrent])

  const show = useCallback((message: string, label: string, run: () => void) => {
    const made = stamp()
    if (made === null) return
    hostRef.current.show(message, {
      label,
      run: () => {
        if (!hostRef.current.held() && isCurrent(made)) run()
      },
    }, made)
  }, [stamp, isCurrent])

  /** Undo the edit and make `op` its replacement: one undo step in all. */
  const redoAs = useCallback((op: (scene: WasmScene) => void) => {
    hostRef.current.undo()
    if (!hostRef.current.write(op)) hostRef.current.redo()
  }, [])

  const showShape = useCallback((others: number, scaled: number) => {
    show(shapedMessage(others, scaled), t`Undo`, () => hostRef.current.undo())
  }, [show])

  const checkShape = useCallback(() => {
    queued.current = false
    const scene = hostRef.current.sceneRef.current
    const wasStepped = stepped.current
    const reported = direct.current
    stepped.current = false
    direct.current = null
    if (scene === null) return
    const made = stamp()!
    const moved = made.generation !== seenGeneration.current
    seenGeneration.current = made.generation
    const depth = scene.undo_depth()
    const oneMore = depth === seenDepth.current + 1
    seenDepth.current = depth
    if (wasStepped) last.current = null

    // The session, else the copy entered in place.
    const inner = [...hostRef.current.activeContext].reverse().find((n) => n.kind === 'instance')
    const sessionDef = scene.explode_session_component?.()
    const notices = getLinkedCopyNotices()
    const wanted = notices.on && (linkedCopyNoticeAvailable('shape') || last.current !== null)

    if (reported !== null && sessionDef === undefined && inner === undefined) {
      baseline.current = null
      const def = scene.instance_def(reported)
      if (def === undefined || !notices.on || !moved) return
      const siblings = scaledSiblings(scene, def, reported)
      const key = `${made.docGen}:${def}:${reported}`
      const retype = last.current?.key === key && last.current.depth === depth
      if (siblings === null || !(retype || takeLinkedCopyNotice('shape'))) {
        last.current = null
        return
      }
      last.current = { key, depth, before: null, copy: reported }
      showShape(siblings.others, siblings.scaled)
      return
    }

    const shape = wanted ? watchedShape(scene, inner?.id ?? null) : null
    if (shape === null) {
      baseline.current = null
      if (moved) last.current = null
      return
    }
    // The copy edited is part of the key: its siblings hold the same shape
    // at their own poses, so one copy's picture says nothing about another's.
    const copy = sessionDef !== undefined ? scene.explode_session_instance()! : inner!.id
    const key = `${made.docGen}:${shape.def}:${copy}`
    const before = baseline.current?.key === key ? baseline.current.signature : null
    // Reading the meshes is what costs: not when the picture still holds.
    if (before !== null && (!moved || (oneMore && keepsShape(scene)))) {
      if (moved) last.current = null
      return
    }
    const signature = shapeSignature(scene, shape)
    baseline.current = { key, signature }
    if (!moved || wasStepped) return
    // A retype undoes and recommits: the same depth, compared with what the
    // edit started from, and not counted again.
    const retype = last.current?.key === key && last.current.depth === depth
    const from = retype ? last.current!.before : before
    if (from === null || from === signature) {
      last.current = null
      return
    }
    const newest = newestEntry(scene)
    if (newest?.origin !== 'user' || !(retype || takeLinkedCopyNotice('shape'))) {
      last.current = null
      return
    }
    last.current = { key, depth, before: from, copy }
    showShape(shape.others, shape.scaled)
  }, [stamp, showShape])

  // Deferred: undo and redo say they were one only after the change landed.
  const scheduleShapeCheck = useCallback(() => {
    if (queued.current) return
    queued.current = true
    queueMicrotask(checkShape)
  }, [checkShape])

  // Entering or leaving a copy takes a new baseline; so does the switch.
  useEffect(() => { scheduleShapeCheck() }, [host.activeContext, scheduleShapeCheck])
  useEffect(() => subscribeLinkedCopyNotices((value) => {
    if (!value.on) hostRef.current.close(() => false)
    scheduleShapeCheck()
  }), [scheduleShapeCheck])

  const documentChanged = useCallback(() => {
    closeStale()
    scheduleShapeCheck()
  }, [closeStale, scheduleShapeCheck])
  const historyStepped = useCallback(() => {
    stepped.current = true
    documentChanged()
  }, [documentChanged])

  // A retype steps the history without a commit or an Undo of its own.
  useEffect(() => subscribeRetypeSteps((step) => {
    if (step === 'retracted') {
      historyStepped()
      return
    }
    // The first commit is back: a notice made with nothing entered has no
    // baseline to be found again by, so its copy is reported again.
    if (last.current?.before === null) direct.current = last.current.copy
    documentChanged()
  }), [documentChanged, historyStepped])

  return useMemo<LinkedCopyNoticeHooks>(() => ({
    documentChanged,
    historyStepped,
    sessionChanged() {
      closeStale()
      scheduleShapeCheck()
    },
    painted(paint) {
      if (!takeLinkedCopyNotice('paint')) return
      const alone = paint.alone
      if (alone === null) {
        show(paintedMessage(paint.copies), t`Undo`, () => hostRef.current.undo())
      } else {
        show(paintedMessage(paint.copies), onlyThisOne(), () => redoAs((scene) => {
          scene.set_instance_material(alone.instance, alone.material)
        }))
      }
    },
    sharedShapeEdited(instance) {
      direct.current = instance
    },
    rename(instance, name) {
      const scene = hostRef.current.sceneRef.current
      if (scene === null) return
      const generation = scene.history_generation()
      const def = scene.instance_def(instance)
      let reached: 'copy' | 'all' = 'copy'
      if (!hostRef.current.write((s) => { reached = renameLinkedCopy(s, instance, name) })) return
      // `reached` is assigned inside the write, out of the checker's sight.
      if ((reached as 'copy' | 'all') !== 'all' || def === undefined || scene.history_generation() === generation) return
      const copies = Array.from(scene.instances_of(def)).filter((i) => !scene.instance_name(i)).length
      if (copies < 2 || !takeLinkedCopyNotice('rename')) return
      const next = name.trim()
      if (next === '') {
        // One copy has no name of its own to clear.
        show(renamedMessage(copies), t`Undo`, () => hostRef.current.undo())
      } else {
        show(renamedMessage(copies), onlyThisOne(), () => redoAs((s) => {
          inHistoryBracket(s, t`Rename`, () => s.set_node_name(2, instance, next))
        }))
      }
    },
  }), [documentChanged, historyStepped, closeStale, scheduleShapeCheck, show, redoAs])
}
