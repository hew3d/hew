/**
 * EditVertexTool — drag a single vertex of the drawing on a plane to a new
 * position. Incident edges stretch to follow. The plane is the drafting
 * context (docs/design/unified-drafting.md): the drawing is the same whether
 * it lives on the ground, in a free sketch, or on a solid's face, so the
 * vertex is picked from the plane's `plane_units_json` listing and moved by
 * ONE draft on that context (`draft_move_vertex`). A drag clear of other
 * geometry moves the point in place; a drag that lands on a point, or makes
 * an edge touch, cross, or run along another, re-arranges the drawing like
 * drawing those lines there. The refusals left are structural (an edge
 * collapsing onto its other end, a destination off the plane, a pinch) and a
 * drag that would move a SOLID'S OWN edge (`DraftBoundaryEdgeTouched`, raised
 * when the draft ends — the document stays untouched); all surface as a
 * toast. A solid's own corners are not drawing vertices and never pick.
 * Drawing on a face of a placed component is picked up through the instance,
 * and the move shows in every copy.
 *
 * Gesture (two-click, mirrors MoveTool's idle/base machine):
 *   1. idle  onPointerDown : ray-pick a drawing vertex — a free sketch's
 *      (`pick_sketch_vertex`), else one of the drawing on the face under the
 *      cursor. A hit seeds the gesture (`{ ctx, base }`) and builds a ghost
 *      preview; a miss is a no-op (idle has no destination to act on).
 *   2. base  onPointerMove : the ghost follows the resolved snap; reports the
 *      live base→cursor distance as the measurement readout.
 *   3. base  onPointerDown : if the destination ~= base (no move), just reset
 *      to idle (a click-without-drag is a cancel, not a zero-length move).
 *      Otherwise commit one draft on the vertex's context, which ARRANGES
 *      like a draw (a drag onto other lines splits and merges with them; the
 *      regions re-form). A thrown kernel error is toasted and the drawing
 *      stays as it was — the gesture always resets to idle afterward either
 *      way.
 *   4. Escape cancels the gesture (ghost cleared, back to idle).
 *
 * Ghost preview (vertexDrag.ts): only ONE vertex moves, so the whole-drawing translate clone
 * would be wrong here. Instead this rebuilds just the INCIDENT edges: the
 * listing's edges with an endpoint ~= `base` (within `VERTEX_EPSILON`) give
 * their OTHER endpoint, and a line is drawn from each to the current cursor
 * position. A vertex with no incident edges draws only a crosshair.
 */

import { t } from '@lingui/core/macro'
import * as THREE from 'three'
import type { Tool, Snap, EditContext, OnMeasurement } from './types'
import { editContextEq } from './types'
import type { Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import { parseKernelErrorCode, kernelErrorMessage } from '../kernelErrors'
import { formatLength } from '../settings/units'
import { displayedLength, isFreePick } from './displayedValue'
import {
  VERTEX_EPSILON,
  buildVertexGhost,
  commitVertexMove,
  disposeVertexGhost,
  grabVertex,
  pickDrawingVertex,
  sameVertex,
  vertexLock,
  type VertexGrab,
} from './vertexDrag'
import type { LockHint } from '../lock/lockModel'

export type OnVertexMoveCommit = () => void
export type OnToast = (message: string, code?: string) => void

type Stage =
  | { kind: 'idle' }
  | ({ kind: 'base' } & VertexGrab)

export class EditVertexTool implements Tool {
  readonly name = 'Edit Vertex'

  /** Live status-bar guidance for the current stage (see Tool.statusHint). */
  statusHint(): string {
    return this.stage.kind === 'idle'
      ? t`Click a sketch point to pick it up.`
      : t`Click where the point should go — its lines follow.`
  }

  private stage: Stage = { kind: 'idle' }
  /** The ray of the last idle hover and the lock hint of the point under it. */
  private _hoverRay: Ray | null = null
  private _hoverLock: LockHint | null = null
  private _editContext: EditContext = { kind: 'top' }
  private preview: THREE.Group
  private wasmScene: WasmScene
  private onCommit: OnVertexMoveCommit
  private onToast: OnToast
  private onMeasurementCb: OnMeasurement

  /** THREE.js LineSegments ghost for the incident-edge preview. */
  private ghost: THREE.LineSegments | null = null

  constructor(
    wasmScene: WasmScene,
    previewGroup: THREE.Group,
    onCommit: OnVertexMoveCommit,
    onToast: OnToast,
    onMeasurement: OnMeasurement = () => { /* no-op */ },
  ) {
    this.wasmScene = wasmScene
    this.preview = previewGroup
    this.onCommit = onCommit
    this.onToast = onToast
    this.onMeasurementCb = onMeasurement
  }

  // ── Tool interface ──────────────────────────────────────────────────────

  /** While dragging, constrain destination snapping to the picked vertex's
   *  own sketch plane — otherwise a rotated sketch's vertex would resolve to
   *  ground and the kernel would refuse the drag as off-plane
   *  (PointOffPlane; see Viewport's `'snapConstraint' in activeTool` duck
   *  type, the OffsetTool/LineTool precedent). Idle has no plane to offer. */
  snapConstraint(): { constraintPlane: { point: [number, number, number]; normal: [number, number, number] } } | null {
    if (this.stage.kind !== 'base') return null
    return { constraintPlane: this.stage.plane }
  }

  /** A locked point cannot be picked up; the line beside the cursor says so. */
  hoverHint(): string | null {
    return this.stage.kind === 'idle' ? (this._hoverLock?.message ?? null) : null
  }

  onPointerLeave(): void {
    this._hoverRay = null
    this._hoverLock = null
  }

  /** A lock or unlock changes what the resting cursor is over. */
  onDocumentChanged(): void {
    if (this.stage.kind === 'idle' && this._hoverRay !== null) this._hover(this._hoverRay)
  }

  private _hover(ray: Ray): void {
    this._hoverRay = ray
    const hit = pickDrawingVertex(this.wasmScene, ray, this._editContext, true)
    this._hoverLock = hit === null ? null : vertexLock(this.wasmScene, hit)
  }

  onPointerMove(snap: Snap | null, ray: Ray): void {
    if (this.stage.kind === 'idle') {
      this._hover(ray)
      return
    }
    if (snap === null) return
    const cursor: [number, number, number] = [snap.x, snap.y, snap.z]
    this._updateGhost(cursor)
    this._reportMeasurement(this.stage.base, cursor)
  }

  onPointerDown(snap: Snap | null, ray: Ray): void {
    if (this.stage.kind === 'idle') {
      const hit = pickDrawingVertex(this.wasmScene, ray, this._editContext, true)
      if (hit === null) return // miss — stay idle
      const locked = vertexLock(this.wasmScene, hit)
      if (locked !== null) {
        this.onToast(locked.message, locked.code)
        return
      }
      const grab = grabVertex(this.wasmScene, hit)
      if (grab === null) return
      this.stage = { kind: 'base', ...grab }
      this._updateGhost(grab.base)
      return
    }

    if (this.stage.kind === 'base') {
      if (snap === null) return
      let dest: [number, number, number] = [snap.x, snap.y, snap.z]
      const grab = this.stage
      const { base } = grab

      // A free pick lands at the DISPLAYED drag distance along the drag
      // direction (there is no typed path here; this is what typing that
      // distance along the drag would mean). A hard snap keeps its point.
      if (isFreePick(snap, base)) {
        const dx = dest[0] - base[0], dy = dest[1] - base[1], dz = dest[2] - base[2]
        const len = Math.sqrt(dx * dx + dy * dy + dz * dz)
        const shown = displayedLength(len)
        if (len >= VERTEX_EPSILON && shown > 0) {
          dest = [base[0] + (dx / len) * shown, base[1] + (dy / len) * shown, base[2] + (dz / len) * shown]
        }
      }

      if (sameVertex(base, dest)) {
        // No movement — treat as a cancel, not a zero-length commit.
        this._resetToIdle()
        return
      }

      try {
        commitVertexMove(this.wasmScene, grab, dest)
      } catch (err) {
        // The kernel refused the move (DegenerateSegment, or a solid's own
        // edge — DraftBoundaryEdgeTouched at draft end) and the draft was
        // cancelled, leaving the document untouched — toast and reset, do
        // NOT fire onCommit (nothing changed; a refresh would falsely dirty
        // the doc).
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        this.onToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        this._resetToIdle()
        return
      }
      this._resetToIdle()
      this.onCommit()
    }
  }

  onKey(ev: KeyboardEvent): void {
    if (ev.key === 'Escape') {
      this.cancel()
    }
  }

  cancel(): void {
    this._resetToIdle()
  }

  /** A picked-up point is a gesture: Escape drops it before it leaves an
   *  editing context. */
  hasArmedGesture(): boolean {
    return this.stage.kind === 'base'
  }

  setEditContext(ctx: EditContext): void {
    if (editContextEq(ctx, this._editContext)) return
    this._editContext = ctx
    this.cancel()
  }

  /** Undo and redo may move or remove the picked point. */
  onHistoryChanged(): void {
    this.cancel()
  }

  onDocumentReset(): void {
    this.cancel()
  }

  // ── Private helpers ─────────────────────────────────────────────────────

  private _resetToIdle(): void {
    this.stage = { kind: 'idle' }
    this._clearGhost()
    this.onMeasurementCb('')
  }

  private _reportMeasurement(base: [number, number, number], cursor: [number, number, number]): void {
    const dx = cursor[0] - base[0]
    const dy = cursor[1] - base[1]
    const dz = cursor[2] - base[2]
    const dist = Math.sqrt(dx * dx + dy * dy + dz * dz)
    this.onMeasurementCb(formatLength(dist))
  }

  /** Rebuild the incident-edge ghost at `cursor` (vertexDrag.ts). */
  private _updateGhost(cursor: [number, number, number]): void {
    this._clearGhost()
    if (this.stage.kind !== 'base') return
    const line = buildVertexGhost(this.stage, cursor)
    this.preview.add(line)
    this.ghost = line
  }

  private _clearGhost(): void {
    if (this.ghost === null) return
    disposeVertexGhost(this.ghost)
    this.ghost = null
  }
}
