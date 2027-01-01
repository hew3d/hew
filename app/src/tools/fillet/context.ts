/* oxlint-disable lingui/no-unlocalized-strings -- True Curves strings are not yet wrapped for translation: this file is English-only until they are */
/** The Fillet tool's shared state and primitives, handed to every stage. */

import * as THREE from 'three'
import type { Scene as WasmScene } from '../../wasm/loader'
import type { Snap, BlockedEntry } from '../types'
import { type Ray } from '../../viewport/math'
import { RetypeWindow } from '../retypeWindow'
import { type CurveToken, isCurveInputKey } from '../curveInput'
import { t } from '@lingui/core/macro'
import { getFilletSettings } from '../filletSettings'
import { typedEntryBlocked, type EntryBox, typedReadout } from '../typedEntry'
import { setFilletMeasurementLabelOverride, type FilletProfile } from '../filletSettings'
import { FilletGrips } from '../filletGrips'
import { FilletLabels } from '../filletLabels'
import { PLACEMENT_PROBE, type Frame, type Hover, type PickOptions } from '../filletPick'
import { kernelErrorMessage, parseKernelErrorCode } from '../../kernelErrors'
import type { Pick, Stage, RetypeSpec, FilletHooks, FilletOptions } from './types'
import { INLINE_PROBE_EDGES, MIN_COMMIT_MOVE_PX } from './constants'
import { ChainPlans } from './chains'
import { SyncBlendPreviewer, type BlendPreviewer } from './previewer'
import type { PickStage } from './pick'
import type { SizeStage } from './size'
import type { PreviewStage } from './preview'
import type { CommitStage } from './commit'
import { editSizeLabel, type EditStageOps } from './edit'
import { effectsPreviewText, type BlendEffects } from './effectsText'

export class FilletContext {
  stage: Stage = { kind: 'idle' }

  /** What is under the idle pointer, in the document as it was when it was
   *  resolved (`hoverAt`, see `dropStaleHover`). */
  private hovered: Hover = { kind: 'none' }
  private hoverAt = ''

  get hover(): Hover {
    return this.hovered
  }

  set hover(h: Hover) {
    this.hovered = h
    this.hoverAt = h.kind === 'none' ? '' : this.historyToken()
  }

  /** Whether something is hovered that was resolved in an earlier state of
   *  the document. */
  hoverIsStale(): boolean {
    return this.hovered.kind !== 'none' && this.hoverAt !== this.historyToken()
  }

  /** Lets go of a hover the document has moved on from: its object and edges
   *  may be gone, so nothing may be asked about them. */
  dropStaleHover(): void {
    if (this.hoverIsStale()) this.hover = { kind: 'none' }
  }

  collected: Pick[] = []
  statusLine: string | null = null

  /** A one-line confirmation ("Facets set to 8.") shown until the next
   *  pointer move or key. `noteRay` is the pointer ray it was set under: the
   *  Viewport re-sends that same ray after a key (its snap re-lock), and
   *  that is not a move. */
  note: string | null = null
  noteRay: Ray | null = null

  /** Blends (`object:id`) a click or Delete found a later edit had changed,
   *  so the hover over them says so. Hover never asks the kernel: checking a
   *  blend restores it, which can take seconds on a large object, so it is
   *  checked only when the user acts on it. The notes hold for the document
   *  state they were taken in (`changedBlendsAt`, its history generation and
   *  epoch) and are dropped when history moves, the document is replaced,
   *  or the tool is put away. */
  private changedBlends = new Set<string>()
  private changedBlendsAt: string | null = null

  lastRay: Ray | null = null
  lastSnap: Snap | null = null

  screen: [number, number] | null = null

  /** The size the armed preview was held to by a limit, in world units, or
   *  null when it drew the size asked for. */
  clampedHeadline: number | null = null
  /** What set that limit, as the kernel names it. */
  clampedBy = 'unknown'

  worldPerPixel: ((dist: number) => number) | null = null

  lastToken: CurveToken | null = null

  /** Where the pointer was when a click finished a pick or an edit, so the
   *  double-click that may follow is swallowed instead of reaching the app. */
  finishedAt: [number, number] | null = null

  /** Whether the last committed round had stops or radius points. */
  lastVaried = false
  lastLabel = 'Radius'

  pendingMove: { ray: Ray; snap: Snap | null } | null = null

  maskedObjects = new Set<bigint>()

  unsubSettings: (() => void) | null = null

  /** The profile a drawn corner displaced (Cove, Bullnose, a shape), and
   *  the Round put in its place: the displaced one comes back once the tool
   *  leaves the corner, unless a profile was picked there (any pick, Alt
   *  included, publishes a new profile object, so `forcedRound` is no longer
   *  the current one). */
  displacedProfile: FilletProfile | null = null
  forcedRound: FilletProfile | null = null

  readonly root = new THREE.Group()
  readonly gripsView = new FilletGrips()

  readonly labels = new FilletLabels()
  readonly retype: RetypeWindow<RetypeSpec>

  readonly schedule: (cb: () => void) => void

  readonly now: () => number

  readonly defer: (cb: () => void, ms: number) => () => void

  readonly inlineProbeEdges: number

  /** Objects whose previews are too slow to follow the pointer. */
  readonly slowObjects = new Set<bigint>()

  /** This armed preview skipped a slow object (its hint shows when no
   *  other target has something to say). */
  slowSkipped = false

  /** What the preview now drawn removes or converts, by object: the words
   *  beside the cursor (`effectsHint`). Cleared with the drawing. */
  readonly effects = new Map<bigint, BlendEffects>()

  /** The words beside the cursor for the preview now up, or null. */
  effectsHint(): string | null {
    const all = [...this.effects.values()]
    if (all.length === 0) return null
    return effectsPreviewText({
      removed: all.flatMap((e) => e.removed),
      converted: all.flatMap((e) => e.converted),
      extended: all.flatMap((e) => e.extended),
      ownConverted: all.some((e) => e.ownConverted),
    })
  }

  /** The retype window's (or the collected arming's) typed buffer, idle. */
  retypeTyped = ''
  ctrlHeld = false

  readonly previewGroup: THREE.Group
  readonly wasmScene: WasmScene
  /** Which edges each pick blends at a size. */
  readonly plans: ChainPlans
  readonly hooks: FilletHooks
  /** The only path to the kernel's preview answers. */
  readonly previewer: BlendPreviewer
  /** Bumped whenever a preview round starts or is dropped: an answer that
   *  arrives under an older epoch is stale and is not applied. */
  epoch = 0
  /** Re-runs a pointer press through the tool (a click that finished one
   *  pick may also start the next). Set by the tool. */
  dispatchPointerDown: (snap: Snap | null, ray: Ray) => void = () => {}

  // Stages, wired by the tool.
  pick!: PickStage
  size!: SizeStage
  preview!: PreviewStage
  commit!: CommitStage
  edit!: EditStageOps

  constructor(wasmScene: WasmScene, previewGroup: THREE.Group, hooks: FilletHooks, opts: FilletOptions = {}) {
    this.wasmScene = wasmScene
    this.plans = new ChainPlans(wasmScene, () => this.historyToken())
    this.previewGroup = previewGroup
    this.hooks = hooks
    this.retype = new RetypeWindow(wasmScene, { buffer: isCurveInputKey })
    this.schedule = opts.schedule ?? ((cb) => { requestAnimationFrame(() => cb()) })
    this.now = opts.now ?? (() => performance.now())
    this.defer =
      opts.defer ??
      ((cb, ms) => {
        const id = setTimeout(cb, ms)
        return () => clearTimeout(id)
      })
    this.inlineProbeEdges = opts.inlineProbeEdges ?? INLINE_PROBE_EDGES
    this.previewer = opts.previewer ?? new SyncBlendPreviewer(wasmScene, this.now)
    this.root.name = 'FilletPreview'
    this.previewGroup.add(this.root)
    this.root.add(this.gripsView.group)
    this.root.add(this.labels.group)
  }

  /** Every readout update also publishes the label that goes with it, so the
   *  measurement box names a held grip's value ("Stop", "Position"). */
  measure(text: string, blocked?: BlockedEntry): void {
    setFilletMeasurementLabelOverride(this.heldGripLabel())
    if (blocked === undefined) this.hooks.onMeasurement(text)
    else this.hooks.onMeasurement(text, { blocked })
  }

  /** The kernel's verdict on blending through these placements, asked before
   *  anything is offered as buildable: the blocked entry for a placement it
   *  will not blend through, else null. */
  placementBlock(picks: ReadonlyArray<object>): BlockedEntry | null {
    for (const pick of picks) {
      // A drawn corner has neither: it is never inside a placement.
      const { object, frame } = pick as { object?: bigint; frame?: Frame }
      if (object === undefined || frame === undefined || frame.instance === null) continue
      // A nested object's placement is judged here: the kernel only answers
      // for a member of the instance's own component.
      if (frame.nested === true) {
        if (frame.skewed === true) {
          return { code: 'NonUniformInstance', reason: kernelErrorMessage('NonUniformInstance', '') }
        }
        continue
      }
      try {
        // The placement is checked before the edge: no edge and no
        // propagation asks for the verdict alone, with no limit search.
        for (const c of this.wasmScene.pick_candidates(object, frame.instance, 0n, false, PLACEMENT_PROBE)) c.free()
      } catch (err) {
        if (parseKernelErrorCode(err) === 'NonUniformInstance') {
          return { code: 'NonUniformInstance', reason: kernelErrorMessage('NonUniformInstance', '') }
        }
      }
    }
    return null
  }

  /** The box a fillet's own typed size is read by: a chamfer's pair, else one length. */
  typedBox(): EntryBox {
    return getFilletSettings().profile.kind === 'chamfer' ? 'chamfer' : 'filletRound'
  }

  /** A typed buffer's readout, red when it cannot be read. */
  measureTyped(buf: string, box: EntryBox): void {
    if (buf === '') this.measure('')
    else this.measure(typedReadout(buf), typedEntryBlocked(buf, box))
  }

  /** Shows `blocked` in the status bar and, in red, on the measurement box. */
  showBlocked(text: string, blocked: BlockedEntry): void {
    this.statusLine = blocked.reason
    this.measure(text, blocked)
  }

  /** Show the ended buffer in the error color; null hides the box (D39). */
  showEndedText(text: string | null): void {
    this.retypeTyped = text ?? ''
    if (text === null) {
      this.measure('')
      return
    }
    this.measure(typedReadout(text), { code: 'RetypeEnded', reason: t`Fillet already finished. Click to start again.` })
  }

  /** Put keys typed into the open window into the ended buffer, so a value
   *  half typed when the window ended is not lost (D37, D41). */
  carryIntoEnded(typed: string): void {
    let shown: string | null = null
    for (const ch of typed) shown = this.retype.endedKey(ch)
    this.showEndedText(shown)
  }

  heldGripLabel(): string | null {
    const s = this.stage
    // An edited blend names its size by its own kind, whatever profile the
    // next pick would use.
    if (s.kind === 'edit') return editSizeLabel(s)
    if (s.kind !== 'armed' || s.active.kind === 'radius') return null
    switch (s.active.kind) {
      case 'stop':
        return 'Stop'
      case 'handlePos':
        return 'Position'
      case 'endRadius':
      case 'handleRadius':
        return 'Radius'
    }
  }

  /** The document state the notes on changed blends belong to: any commit,
   *  undo, redo or replaced document gives another. Empty when the scene
   *  cannot say (the notes then last until `dropBlendNotes`). */
  historyToken(): string {
    try {
      return `${this.wasmScene.history_generation()}:${this.wasmScene.document_epoch()}`
    } catch {
      return ''
    }
  }

  /** Whether an action on blend `blendId` of `object` already found it
   *  changed, in the document as it is now. Asks the kernel nothing. */
  blendKnownChanged(object: bigint, blendId: number): boolean {
    if (this.changedBlends.size === 0) return false
    if (this.changedBlendsAt !== this.historyToken()) {
      this.dropBlendNotes()
      return false
    }
    return this.changedBlends.has(`${object}:${blendId}`)
  }

  /** Records what an action found of blend `blendId`: changed (not
   *  intact) or not. */
  noteBlendIntact(object: bigint, blendId: number, intact: boolean): void {
    const key = `${object}:${blendId}`
    if (intact) {
      this.changedBlends.delete(key)
      return
    }
    const at = this.historyToken()
    if (at !== this.changedBlendsAt) {
      this.changedBlends.clear()
      this.changedBlendsAt = at
    }
    this.changedBlends.add(key)
  }

  dropBlendNotes(): void {
    this.changedBlends.clear()
    this.changedBlendsAt = null
  }

  pickOptions(): PickOptions {
    return { noPropagate: this.ctrlHeld, worldPerPixel: this.worldPerPixel }
  }

  /** `dispatchPointerDown` for the click that finished a pick or an edit:
   *  what the finish said stays in the status bar. */
  dispatchKeepingNote(snap: Snap | null, ray: Ray): void {
    const { note, noteRay } = this
    this.dispatchPointerDown(snap, ray)
    this.note = note
    this.noteRay = noteRay
  }

  movedEnough(armedAt: [number, number] | null, minPx = MIN_COMMIT_MOVE_PX): boolean {
    if (armedAt === null || this.screen === null) return false
    return Math.hypot(this.screen[0] - armedAt[0], this.screen[1] - armedAt[1]) >= minPx
  }
}
