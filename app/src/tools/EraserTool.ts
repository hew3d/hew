/**
 * EraserTool — erase what a Select click would take. With the Smooth
 * preview, also crease the edges of solids.
 *
 * A click erases what a Select click at that point would select, as Select
 * and Delete would: a drawn line or curve (the whole curve if it is one), a
 * whole shape clicked inside its fill, a construction guide, a dimension or
 * leader text, or the Object, group, or component instance under the
 * cursor, through a face as well as an edge (in a component or group being
 * edited, the member). Hovering highlights exactly that.
 *
 * Drag across several things to erase them all as one undo step. The first
 * press drops any earlier selection without erasing it; what the stroke
 * takes joins the selection as it is taken, so the selection highlight
 * shows what the release will erase. A stroke takes the lines, guides, and
 * annotations it crosses, never a whole shape, and a solid only where it
 * crosses one of the solid's sharp edges or its outline, so a stroke across
 * the lines drawn on a face erases them without taking the solid. A sharp
 * edge counts when one of the face under the cursor is within the snap
 * radius, even where the snap itself took a corner or a curve's quadrant
 * (along a curved rim it nearly always does); the lines drawn on a face
 * bend nowhere, so they never count. An outline is crossed when two
 * consecutive samples lie over different solids, or one over a solid and
 * one off it, which is how a sphere or a softened box is taken. The press
 * itself crosses nothing: a stroke that starts and stays on a solid leaves
 * it. Between two pointer events the stroke is sampled every few pixels, so
 * a fast drag still catches a thin guide. Escape during a drag drops what
 * it has touched so far and deselects it, while the drag carries on from
 * there; a tool change, or an undo or redo during a drag, abandons it:
 * nothing is erased and what it selected is deselected.
 *
 * The crease half is a Preview behavior (`eraser-crease`, part of the Smooth
 * feature). While it is on: Ctrl-click (Cmd on a Mac) creases an edge, which
 * keeps it sharp when the object is smoothed; Ctrl-click a creased edge to
 * let it soften again; Ctrl-drag creases every edge it crosses; Ctrl-click
 * on a soft seam says seams can't be creased. While it is off the modifier
 * is ignored and the tool behaves as if it were never held, and none of the
 * crease words (`eraserCreaseCopy.ts`) are reachable.
 *
 * The kernel owns every rule; erasing goes through the same delete as the
 * Delete key (`runDelete`), creases through `set_crease`.
 */

import * as THREE from 'three'
import type { ClickAcquire, Tool, Snap, StrokeSample, StrokeSolid, EditContext } from './types'
import type { Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import { isNodeItem, selKey, type NodeRef, type SelItem } from '../panels/treeModel'
import { parseKernelErrorCode, kernelErrorMessage } from '../kernelErrors'
import { t } from '@lingui/core/macro'
import { behaviorEnabled } from '../preview'
import { creaseCopy, type CreaseCopy } from './eraserCreaseCopy'
import { LineSlot } from './previewLines'
import { cueColors, pathHoverColors } from './FollowMeTool'
import { geometryOf, type PlaneUnitsScene } from './planeUnits'
import { takeTouched, type TouchedIds } from './offsetShared'
import { inHistoryBracket } from './transformSelection'
import { deleteBlocked, gateSelection, isLockableKind, lockHintFor, lockedMessage } from '../lock/lockModel'
import { leaveBehind } from '../lock/lockGate'

export type OnToast = (message: string, code?: string) => void

/** Whether the crease modifier does anything: the Smooth preview's `eraser-crease` behavior. */
export const creaseAvailable = (): boolean => creaseCopy !== null && behaviorEnabled('eraser-crease')

/** The crease words; only called where the gate is on, which a production build never is. */
function words(): CreaseCopy {
  if (creaseCopy === null) throw new Error('unreachable')
  return creaseCopy
}

/** Whether a stroke erases `item` on its own when it passes over it: a
 *  drawn region or shape, or a whole sketch, only goes by a click; the
 *  stroke takes the lines it crosses instead. */
function strokeKind(item: SelItem): boolean {
  switch (item.kind) {
    case 'draft-region':
    case 'draft-island':
    case 'sketch':
      return false
    default:
      return true
  }
}

/** Whether `item` is a solid: an Object, group, or component instance. */
function isSolid(item: SelItem): boolean {
  return item.kind === 'object' || item.kind === 'group' || item.kind === 'instance'
}

/** Whether a stroke sample erases what a Select click there takes: never
 *  a drawn shape on its own, and a solid only through one of its sharp
 *  edges, so a stroke across the lines drawn on a face leaves the solid. A
 *  click erases whatever a Select click takes. */
export function strokeErases(item: SelItem, viaEdge: boolean): boolean {
  return strokeKind(item) && (!isSolid(item) || viaEdge)
}

/** The solid whose outline a stroke crossed between two consecutive
 *  samples over solids `a` and `b` (either null off every solid), or null
 *  when both are over the same one (two parts of one group or instance are
 *  one selectable solid). The outline is the nearer one's: the
 *  farther solid is the one seen past it. */
export function outlineCrossed(a: StrokeSolid | null, b: StrokeSolid | null): StrokeSolid | null {
  if (a === null) return b
  if (b === null) return a
  if (a.key === b.key || (a.item !== null && b.item !== null && selKey(a.item) === selKey(b.item))) return null
  return a.depth <= b.depth ? a : b
}

/** What the viewport lends the tool. */
export interface EraserHost {
  /** What a Select click at canvas pixel (`xPx`, `yPx`) would take, or null. */
  clickAt(xPx: number, yPx: number): SelItem | null
  /** One sample of a stroke at canvas pixel (`xPx`, `yPx`). */
  sampleAt(xPx: number, yPx: number): StrokeSample
  /** The snap a pointer at canvas pixel (`xPx`, `yPx`) would get: the crease
   *  half's samples between two pointer events. */
  snapAt?(xPx: number, yPx: number): { snap: Snap | null; ray: Ray } | null
  /** The selectable thing under the snap, as the Select tool would pick it
   *  (the crease half's fall-through for drawn lines). */
  resolveRef(snap: Snap | null, ray: Ray): NodeRef | null
  /** Add `item` to the selection, leaving the rest of it as it is. */
  select(item: SelItem): void
  /** Drop the whole selection: nodes, guides, and annotations. */
  clearSelection(): void
  /** Erase exactly as the Delete key does, in one undo step that the delete
   *  names ("Delete guide", "Delete 3 items"); it refreshes itself. */
  runDelete(nodes: NodeRef[], guides: bigint[], annotations: bigint[]): void
  /** Crease changes were committed; refresh these objects. */
  onCreaseCommit(touched: TouchedIds): void
}

/** The kernel's `edge_smoothness` codes. */
const HARD = 0
const TANGENT = 1
const SEAM = 2

/** Screen pixels the pointer may move between press and release and still be a click. */
export const CLICK_SLOP_PX = 4

/** Stroke sampling step between two pointer events, in CSS pixels: under
 *  the guide and annotation pick radius, so a crossed one is not skipped
 *  unless the move is long enough to reach `MAX_SAMPLES_PER_EVENT`. */
export const SAMPLE_STEP_PX = 4

/** The most samples one pointer event runs, each a full Select pick: a
 *  flick longer than this many steps between two events is sampled more
 *  coarsely instead of stalling the event. */
export const MAX_SAMPLES_PER_EVENT = 64

export type EraserTarget =
  | { kind: 'erase'; key: string; item: SelItem }
  | { kind: 'drawn'; key: string; ref: NodeRef }
  | { kind: 'solid'; key: string; object: bigint; edges: bigint[]; instance?: bigint }
  | { kind: 'seam'; key: string; object: bigint; edges: bigint[]; instance?: bigint }
  | { kind: 'component'; key: string }

export class EraserTool implements Tool {
  readonly name = 'Eraser'

  private crease = false
  /** The placement being edited, whose members' edges are creased directly. */
  private editingInstance: bigint | null = null
  private target: EraserTarget | null = null
  private pressed = false
  private pressPx: [number, number] | null = null
  private pressMode: 'erase' | 'crease' = 'erase'
  private dragging = false
  /** A Ctrl-drag that crossed a soft seam has said once that seams can't
   *  be creased; the rest of the drag creases what it can. */
  private seamToasted = false
  private currentPx: [number, number] | null = null
  /** The last pixel an erase drag was sampled at, and the solid under it. */
  private samplePx: [number, number] | null = null
  private sampleSolid: StrokeSolid | null = null
  private readonly collected = new Map<string, EraserTarget>()
  private readonly hoverLine: LineSlot
  private readonly collectLine: LineSlot
  private hoverKey: string | null = null

  constructor(
    private readonly wasmScene: WasmScene,
    private readonly preview: THREE.Group,
    private readonly host: EraserHost,
    private readonly onToast: OnToast,
    /** Whether the crease modifier is live; tests pass their own. */
    private readonly creaseEnabled: () => boolean = creaseAvailable,
  ) {
    this.hoverLine = new LineSlot(preview, 995)
    this.collectLine = new LineSlot(preview, 996)
  }

  setEditContext(ctx: EditContext): void {
    this.editingInstance = ctx.kind === 'instance' ? ctx.id : null
  }

  /** The crease modifier (Ctrl, or Cmd on a Mac), read live from each
   *  pointer event and from its own key going down or up. */
  setCreaseModifier(on: boolean): void {
    const crease = on && this.creaseEnabled()
    if (crease === this.crease) return
    this.crease = crease
    if (this.pressed) return
    // What the other half was over means nothing now: erasing picks again
    // at once, creasing at the next pointer move.
    this._clearHover()
    this.target = null
    this._repick()
  }

  /** Pick again what a click would erase at the last pointer pixel, as a
   *  move there would: after an erase took what was under the cursor, or
   *  after the view moved under a still one. Only while erasing with no
   *  button down. */
  private _repick(): void {
    if (this.pressed || !this.erasing || this.currentPx === null) return
    this.target = this.clickTargetAt(this.currentPx[0], this.currentPx[1])
  }

  /** The camera moved under a still cursor (a wheel zoom, a Scene tween). */
  onViewChanged(): void {
    this._repick()
  }

  /** Erasing answers each pixel the way the pointer would be picked, so a
   *  press decides from its own mode, and hover from the modifier now. */
  private get erasing(): boolean {
    return this.pressed ? this.pressMode === 'erase' : !this.crease
  }

  /** While erasing (not creasing, no button down) the viewport highlights
   *  what a click would take, through the same pick the click runs. */
  clickAcquire(): ClickAcquire | null {
    if (!this.erasing) return null
    // A click takes whatever a Select click takes, so all of it lights up.
    return { guides: false, nodes: false, select: true }
  }

  // ----------------------------------------------------------------- status

  statusHint(): string {
    const t_ = this.target
    const creasing = this.creaseEnabled()
    const withCrease = (base: string): string => (creasing ? words().idle(base) : base)
    if (t_ === null) {
      return withCrease(t`Click an item to erase it. Drag across several to erase them all.`)
    }
    switch (t_.kind) {
      case 'erase':
        return withCrease(t`Click to erase this item.`)
      // The crease half's targets only exist while it is on and pressing or
      // held, so their words are always reachable here.
      case 'drawn':
        return words().drawnWithModifier()
      case 'solid': {
        const creased = t_.edges.length > 0 && this.wasmScene.edge_is_creased(t_.object, t_.edges[0])
        return creased ? words().creaseOff : words().creaseOn
      }
      case 'seam':
        return words().seamWithModifier
      case 'component':
        return words().componentEdge
    }
  }

  /** The Eraser places no point, so it shows no inference: the hover
   *  highlight (or the crease half's own line) is its only cue, and it is
   *  exactly what a click acts on. */
  hidesSnapCue(): boolean {
    return true
  }

  capturingInput(): boolean {
    return this.pressed
  }

  hasArmedGesture(): boolean {
    return this.pressed
  }

  // ---------------------------------------------------------------- targets

  /** What the pointer is over for a crease: an edge of a solid, or a drawn
   *  line the modifier does not work on. */
  private creaseTargetAt(snap: Snap | null, ray: Ray): EraserTarget | null {
    // A twin line lying on a solid's edge wins the snap, but a crease means
    // the solid's edge beneath it (`yieldedObject`).
    const own = snap !== null && snap.object !== undefined && snap.elementKind === 'edge' ? snap : null
    const yielded = snap !== null && snap.yieldedObject !== undefined ? snap : null
    const edgeObject = own?.object ?? yielded?.yieldedObject
    const edgeElement = own !== null ? own.element : yielded?.yieldedElement
    const edgeInstance = own !== null ? own.instance : yielded?.yieldedInstance
    if (edgeObject !== undefined && edgeElement !== undefined) {
      if (edgeInstance !== undefined && edgeInstance !== this.editingInstance) {
        return { kind: 'component', key: `i:${edgeInstance}` }
      }
      const instance = edgeInstance
      const object = edgeObject
      const edge = edgeElement
      const smooth = this.wasmScene.edge_smoothness(object, edge)
      if (smooth === SEAM) return { kind: 'seam', key: `m:${object}:${edge}`, object, edges: [edge], instance }
      if (smooth === TANGENT) {
        return { kind: 'solid', key: `s:${object}:${edge}`, object, edges: [edge], instance }
      }
      if (smooth === HARD) {
        // The whole logical edge, walked along a tangent chain: the base
        // ring of a faceted round is one edge to crease, not one facet.
        const chain = this.wasmScene.logical_edge(object, edge, true)
        let group: bigint[]
        try {
          group = Array.from(chain.edges())
        } finally {
          chain.free()
        }
        if (group.length > 0) {
          const key = `s:${object}:${group.map(String).sort().join('.')}`
          return { kind: 'solid', key, object, edges: group, instance }
        }
        // A hard edge that bends nowhere is a drawn line on a face: fall through.
      }
    }
    const ref = this.host.resolveRef(snap, ray)
    if (ref === null) return null
    if (ref.kind === 'draft-edge' || ref.kind === 'draft-curve') {
      return { kind: 'drawn', key: `d:${ref.kind}:${ref.ctx ?? ''}:${ref.key ?? ref.id}`, ref }
    }
    return null
  }

  /** What a click at canvas pixel (`x`, `y`) would erase: whatever a
   *  Select click there takes. */
  private clickTargetAt(x: number, y: number): EraserTarget | null {
    let item: SelItem | null
    try {
      item = this.host.clickAt(x, y)
    } catch {
      item = null
    }
    return item === null ? null : { kind: 'erase', key: selKey(item), item }
  }

  /** Sample the stroke at canvas pixel (`x`, `y`): collect what it erases
   *  there (`strokeErases`), and the solid whose outline it crossed since
   *  the last sample. The `first` sample (the press) crosses nothing: the
   *  stroke starts over whatever solid is there. Returns what the sample
   *  itself erases. */
  private _sampleAt(x: number, y: number, first = false): EraserTarget | null {
    let sample: StrokeSample
    try {
      sample = this.host.sampleAt(x, y)
    } catch {
      sample = { pick: null, solid: null }
    }
    const pick = sample.pick
    const here: EraserTarget | null =
      pick !== null && strokeErases(pick.item, pick.viaEdge) ? { kind: 'erase', key: selKey(pick.item), item: pick.item } : null
    this.collect(here)
    const crossed = first ? null : (outlineCrossed(this.sampleSolid, sample.solid)?.item ?? null)
    if (crossed !== null) this.collect({ kind: 'erase', key: selKey(crossed), item: crossed })
    this.sampleSolid = sample.solid
    return here
  }

  /** Whether the current press collects `t` as it drags: an erase takes
   *  lines, guides, annotations, and solids crossed along an edge; a crease
   *  takes solid edges. */
  private collects(t: EraserTarget | null): boolean {
    if (t === null) return false
    return t.kind === (this.pressMode === 'crease' ? 'solid' : 'erase')
  }

  /** Add `t` to the drag's list, once. An erase also selects it, unless the
   *  release will leave it behind: it stays listed, so the release says so. */
  private collect(t: EraserTarget | null): void {
    if (t === null || !this.collects(t) || this.collected.has(t.key)) return
    this.collected.set(t.key, t)
    if (t.kind !== 'erase') this._drawCollected()
    else if (!isNodeItem(t.item) || !deleteBlocked(this.wasmScene, t.item, { descendants: true })) this.host.select(t.item)
  }

  /** The line work of a crease target, as flat segment endpoints. */
  private segmentsOf(t: EraserTarget): number[] {
    if (t.kind === 'drawn') return Array.from(geometryOf(this.wasmScene as unknown as PlaneUnitsScene, t.ref))
    if (t.kind === 'solid' || t.kind === 'seam') {
      const out: number[] = []
      for (const e of t.edges) {
        const p = t.instance === undefined
          ? this.wasmScene.edge_endpoints(t.object, e)
          : this.wasmScene.edge_endpoints_in_instance(t.instance, t.object, e)
        if (p !== undefined && p.length >= 6) out.push(p[0], p[1], p[2], p[3], p[4], p[5])
      }
      return out
    }
    return []
  }

  /** The line beside the cursor while a locked thing is hovered (OW-1): a
   *  locked Object, a drawing on one, or one of its edges, cannot be erased
   *  or creased. */
  hoverHint(): string | null {
    const t_ = this.target
    if (t_ === null || this.pressed) return null
    // An erase of a whole item answers by the rule the click runs, so a
    // group holding something locked says so and a deletable item does not.
    if (t_.kind === 'erase' && isNodeItem(t_.item) && isLockableKind(t_.item.kind)) {
      const outcome = gateSelection(this.wasmScene, [t_.item], { descendants: true, deleting: true })
      return outcome.kind === 'refused' ? lockedMessage(outcome.block) : null
    }
    const node: NodeRef | null =
      t_.kind === 'erase'
        ? (isNodeItem(t_.item) ? t_.item : null)
        : t_.kind === 'drawn' ? t_.ref : t_.kind === 'solid' || t_.kind === 'seam' ? { kind: 'object', id: t_.object } : null
    return lockHintFor(this.wasmScene, node)?.message ?? null
  }

  // ---------------------------------------------------------------- pointer

  onPointerMove(snap: Snap | null, ray: Ray): void {
    // Erasing is picked from canvas pixels (onPointerScreenMove).
    if (this.erasing) {
      this._clearHover()
      return
    }
    let t: EraserTarget | null
    try {
      t = this.creaseTargetAt(snap, ray)
    } catch {
      t = null
    }
    this.target = t
    if (this.pressed && this.dragging) this.collect(t)
    this._noteSeamInDrag(t)
    this._showHover(t)
  }

  /** A soft seam under a Ctrl-drag: skipped, and said once per drag. */
  private _noteSeamInDrag(t: EraserTarget | null): void {
    if (!this.pressed || !this.dragging || this.pressMode !== 'crease') return
    if (t === null || t.kind !== 'seam' || this.seamToasted) return
    this.seamToasted = true
    this.onToast(words().seamToast, words().seamCode)
  }

  onPointerScreenMove(x: number, y: number): void {
    this.currentPx = [x, y]
    if (this.pressed && !this.dragging && this.pressPx !== null) {
      if (Math.hypot(x - this.pressPx[0], y - this.pressPx[1]) > CLICK_SLOP_PX) {
        this.dragging = true
        // The press itself counts as the first thing swept over.
        if (this.pressMode === 'erase') {
          this.samplePx = this.pressPx
          this.target = this._sampleAt(this.pressPx[0], this.pressPx[1], true)
        } else {
          this.samplePx = this.pressPx
          this.collect(this.target)
          this._noteSeamInDrag(this.target)
        }
      }
    }
    if (!this.erasing) {
      if (this.pressed && this.dragging) this._creaseSampleTo(x, y)
      return
    }
    if (this.pressed && this.dragging) {
      this._sampleTo(x, y)
      return
    }
    if (!this.pressed) this.target = this.clickTargetAt(x, y)
  }

  /** `_sampleTo` for a crease drag: take every edge between the last sampled
   *  pixel and (`x`, `y`), so a fast move skips none. */
  private _creaseSampleTo(x: number, y: number): void {
    const [fx, fy] = this.samplePx ?? [x, y]
    const steps = Math.min(MAX_SAMPLES_PER_EVENT, Math.max(1, Math.ceil(Math.hypot(x - fx, y - fy) / SAMPLE_STEP_PX)))
    for (let i = 1; i <= steps; i++) {
      const f = i / steps
      const at = this.host.snapAt?.(fx + (x - fx) * f, fy + (y - fy) * f)
      if (at === undefined || at === null) continue
      let t: EraserTarget | null
      try {
        t = this.creaseTargetAt(at.snap, at.ray)
      } catch {
        t = null
      }
      this.collect(t)
      this._noteSeamInDrag(t)
    }
    this.samplePx = [x, y]
  }

  /** Sample the stroke from the last sampled pixel up to (`x`, `y`). */
  private _sampleTo(x: number, y: number): void {
    const [fx, fy] = this.samplePx ?? [x, y]
    const steps = Math.min(MAX_SAMPLES_PER_EVENT, Math.max(1, Math.ceil(Math.hypot(x - fx, y - fy) / SAMPLE_STEP_PX)))
    let last: EraserTarget | null = null
    for (let i = 1; i <= steps; i++) {
      const f = i / steps
      last = this._sampleAt(fx + (x - fx) * f, fy + (y - fy) * f)
    }
    this.samplePx = [x, y]
    this.target = last
  }

  onPointerRawDown(x: number, y: number): void {
    this.pressPx = [x, y]
    if (this.pressed && this.pressMode === 'erase') this.target = this.clickTargetAt(x, y)
  }

  onPointerDown(snap: Snap | null, ray: Ray): void {
    this.pressed = true
    this.dragging = false
    this.seamToasted = false
    this.pressMode = this.crease ? 'crease' : 'erase'
    this.collected.clear()
    this.collectLine.clear()
    this.samplePx = null
    this.sampleSolid = null
    if (this.pressMode === 'crease') {
      try {
        this.target = this.creaseTargetAt(snap, ray)
      } catch {
        this.target = null
      }
    } else {
      // The stroke selects what it touches; whatever was selected before
      // is dropped, not erased.
      this.host.clearSelection()
      this._clearHover()
      const at = this.pressPx ?? this.currentPx
      this.target = at === null ? null : this.clickTargetAt(at[0], at[1])
    }
    if (this.pressPx === null) this.pressPx = this.currentPx
  }

  onPointerUp(_snap: Snap | null, _ray: Ray): void {
    if (!this.pressed) return
    const mode = this.pressMode
    const dragged = this.dragging
    const target = this.target
    const collected = [...this.collected.values()]
    this._endPress()
    if (dragged) {
      if (collected.length > 0) this._apply(mode, collected)
      else if (mode === 'erase') this.host.clearSelection()
    } else if (target !== null) {
      if (mode === 'erase') {
        // A fill or a solid's face only explains itself in the status bar.
        if (target.kind === 'erase') this._apply('erase', [target])
      } else if (target.kind === 'solid' || target.kind === 'seam') {
        // Crease mode: solid edges toggle; a seam asks the kernel and shows its refusal.
        this._apply('crease', [target])
      }
    }
    // What the cursor was over may be gone now.
    if (mode === 'erase') this._repick()
    this._settleModifier(mode)
  }

  /** The modifier went down or up during a press of mode `mode`, which
   *  `setCreaseModifier` left for the press to finish: what the cursor was
   *  over means nothing to the half that is live now, so pick again, as
   *  that call does when no button is down. */
  private _settleModifier(mode: 'erase' | 'crease'): void {
    if (this.crease === (mode === 'crease')) return
    this._clearHover()
    this.target = null
    this._repick()
  }

  private _endPress(): void {
    this.pressed = false
    this.dragging = false
    this.pressPx = null
    this.samplePx = null
    this.sampleSolid = null
    this.collected.clear()
    this.collectLine.clear()
  }

  /** Give up the press in progress: nothing is erased or creased, and what
   *  an erase drag selected is deselected. */
  private _abandonPress(): void {
    if (!this.pressed) return
    const mode = this.pressMode
    const selected = mode === 'erase' && this.collected.size > 0
    this._endPress()
    if (selected) this.host.clearSelection()
    this._settleModifier(mode)
  }

  // ------------------------------------------------------------------ apply

  private _inBracket(label: string, count: number, run: () => void): void {
    if (count <= 1) {
      run()
      return
    }
    inHistoryBracket(this.wasmScene, label, run)
  }

  private _apply(mode: 'erase' | 'crease', targets: EraserTarget[]): void {
    this._clearHover()
    if (mode === 'erase') {
      const items = targets.flatMap((t) => (t.kind === 'erase' ? [t.item] : []))
      this.host.clearSelection()
      if (items.length === 0) return
      let nodes = items.filter(isNodeItem)
      const guides = items.flatMap((i) => (i.kind === 'guide' ? [i.id] : []))
      const annotations = items.flatMap((i) => (i.kind === 'annotation' ? [i.id] : []))
      // Locked things are left behind, with one toast saying so, as Delete
      // does; guides and annotations carry no lock and always go.
      if (nodes.length > 0) nodes = leaveBehind(this.wasmScene, nodes, this.onToast, { descendants: true, deleting: true }) ?? []
      if (nodes.length + guides.length + annotations.length === 0) return
      // The delete names its own Undo step, as the Delete key's does.
      try {
        this.host.runDelete(nodes, guides, annotations)
      } catch (err) {
        this._toast(err)
      }
      return
    }
    let edges = targets.flatMap((t) => (t.kind === 'solid' || t.kind === 'seam' ? [t] : []))
    if (edges.length === 0) return
    // Creasing an edge of a locked Object is an edit of it: left behind.
    // One node per Object, however many of its edges the drag took.
    const owners = [...new Set(edges.map((e) => e.object))]
    const goObjects = leaveBehind(this.wasmScene, owners.map((id) => ({ kind: 'object' as const, id })), this.onToast)
    if (goObjects === null) return
    edges = edges.filter((e) => goObjects.some((n) => n.id === e.object))
    if (edges.length === 0) return
    const touched: TouchedIds = { objectIds: [], componentIds: [], instanceIds: [] }
    const done: typeof edges = []
    try {
      this._inBracket(words().historyLabel, edges.length, () => {
        for (const t of edges) {
          // Each logical edge toggles from its own first edge's flag.
          const creased = t.edges.length > 0 && this.wasmScene.edge_is_creased(t.object, t.edges[0])
          let change
          try {
            change = this.wasmScene.set_crease(t.object, BigUint64Array.from(t.edges), !creased)
          } catch (err) {
            // Some soft joints are only known to the kernel: in a drag, one
            // is passed over like a seam and the other edges are creased.
            if (edges.length === 1 || parseKernelErrorCode(err) !== words().seamCode) throw err
            continue
          }
          done.push(t)
          const got = takeTouched(change)
          touched.objectIds.push(...got.objectIds)
          touched.componentIds.push(...got.componentIds)
          touched.instanceIds.push(...got.instanceIds)
        }
      })
    } catch (err) {
      this._toast(err)
      return
    }
    if (done.length < edges.length && !this.seamToasted) {
      this.seamToasted = true
      this.onToast(words().seamToast, words().seamCode)
    }
    if (done.length === 0) return
    this.host.onCreaseCommit(touched)
    // A crease changes nothing visible until the object is smoothed: say
    // what happened (playtest run 3, F-44).
    // Each logical edge toggled from its own flag, so a drag can crease
    // some and uncrease others: count both after the commit.
    let creasedN = 0
    let uncreasedN = 0
    for (const t of done) {
      const on = t.edges.length > 0 && this.wasmScene.edge_is_creased(t.object, t.edges[0])
      if (on) creasedN++
      else uncreasedN++
    }
    this.onToast(words().toast(creasedN, uncreasedN))
  }

  private _toast(err: unknown): void {
    const code = parseKernelErrorCode(err)
    const raw = err instanceof Error ? err.message : String(err)
    this.onToast(kernelErrorMessage(code ?? 'Unknown', raw), code ?? undefined)
  }

  // ------------------------------------------------------------- highlights

  /** The crease half's own hover line (erasing uses the viewport's). */
  private _showHover(t: EraserTarget | null): void {
    if (t === null || t.kind === 'component' || t.kind === 'erase') {
      this._clearHover()
      return
    }
    if (t.key === this.hoverKey) return
    this.hoverKey = t.key
    const color = t.kind === 'seam' ? cueColors().blocked : pathHoverColors().hover
    this.hoverLine.set(this.segmentsOf(t), color, t.key)
  }

  private _clearHover(): void {
    this.hoverLine.clear()
    this.hoverKey = null
  }

  private _drawCollected(): void {
    const segs: number[] = []
    for (const t of this.collected.values()) segs.push(...this.segmentsOf(t))
    this.collectLine.set(segs, pathHoverColors().path)
  }

  // ----------------------------------------------------------------- keys

  onKey(ev: KeyboardEvent): void {
    if (ev.key === 'Escape') {
      if (this.pressed) this._restartStroke()
      else this.cancel()
    }
  }

  /** Escape during a press: drop what the stroke has touched so far (and
   *  deselect it), but keep the press going, so the drag carries on from
   *  where the pointer is now without letting go. A click in progress
   *  erases nothing on release. */
  private _restartStroke(): void {
    const selected = this.pressMode === 'erase' && this.collected.size > 0
    this.collected.clear()
    this.collectLine.clear()
    this.seamToasted = false
    this.target = null
    this.samplePx = this.currentPx
    // A press that had not moved yet is a drag from here on: its release
    // must not erase what the press was over.
    this.dragging = true
    if (selected) this.host.clearSelection()
  }

  /** An undo or redo during a drag can take away what it touched: erasing
   *  the rest would not be what was drawn across, so the press is
   *  abandoned. What the cursor was over may be gone too, so its highlight
   *  is dropped and, while erasing, picked again. */
  onHistoryChanged(): void {
    this._abandonPress()
    this._clearHover()
    this.target = null
    this._repick()
  }

  /** Another document loaded: a press and everything it pointed at belong to
   *  the old one. */
  onDocumentReset(): void {
    this.cancel()
  }

  /** The system took the pointer: no release is coming for this press. */
  onPointerCancel(): void {
    this._abandonPress()
  }

  cancel(): void {
    this._abandonPress()
    this._clearHover()
    this.target = null
  }
}
