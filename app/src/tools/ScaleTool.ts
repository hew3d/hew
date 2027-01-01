/**
 * ScaleTool — SketchUp-style bounding-box grip gizmo: scale one axis
 * (stretch, via a face-center grip), two axes (an edge-midpoint grip), or all
 * three uniformly (a corner grip), about a chosen anchor.
 *
 * The gizmo is the selection's world-axis-aligned bounding box. Whenever the
 * tool is idle with a non-empty selection, the box and its grips are drawn:
 *   - 6 face-center grips  → single-axis (1D) stretch.
 *   - 8 corner grips       → 3-axis uniform scale.
 *   - 12 edge-midpoint grips → 2-axis scale.
 *
 * Gesture (two-click, matching Move/Rotate):
 *   1. First click  : ONLY if the selection is empty, auto-select whatever is
 *                     under the cursor (see below) and draw its gizmo — this
 *                     click does not grab a grip, since grip positions aren't
 *                     known until the box exists. If a grip IS within pick
 *                     tolerance of the click ray (the ordinary case: the
 *                     gizmo was already showing for a live selection), it is
 *                     grabbed and the drag begins immediately. The anchor is
 *                     captured here: the grip OPPOSITE the one grabbed by
 *                     default, or the box CENTER if Ctrl's durable toggle is
 *                     on (see below).
 *   2. Move         : per driven axis, `s_axis = (cursor − pivot)·axis /
 *                     (grab − pivot)·axis`. Dragging a grip through the
 *                     anchor to the far side yields a NEGATIVE factor and
 *                     mirrors, as SketchUp's does (the kernel bakes the
 *                     reflection). The magnitude is floored at `MIN_SCALE`
 *                     with its sign kept; a factor of exactly zero (the
 *                     cursor ON the anchor) is a skipped frame — the
 *                     previous preview stays and a click there is ignored,
 *                     so a singular transform never reaches the kernel. A
 *                     corner grip's "axis" is the
 *                     pivot→grab diagonal, driving sx=sy=sz by one shared
 *                     ratio (uniform). Updates a THREE.js ghost preview.
 *   3. Second click : commit the scale (one node → the per-kind transform; a
 *                     multi-selection → one transform_selection call, one
 *                     undo step), then redraw the gizmo at the new size so a
 *                     follow-up grip can be grabbed right away.
 *   4. Esc          : cancel — the ghost and the gizmo clear; the gizmo
 *                     returns unchanged on the next pointer move or click.
 *
 * Anchor (Ctrl, durable toggle — like Move's copy toggle, tap not hold): off
 * (default) anchors at the grabbed grip's OPPOSITE grip (grab the top face →
 * the bottom face stays put); on anchors at the box CENTER (both sides move).
 * Toggling mid-drag re-anchors immediately from the last-known cursor point.
 *
 * Typed VCB (while dragging): a bare number (no unit) is a FACTOR on the
 * driven axis/axes (a corner takes one value driving all three); a length
 * with units ("50mm", "2\"") is a TARGET DIMENSION — `factor = target /
 * currentExtentAlongAxis` (a corner uses the box's diagonal as its "axis"
 * extent, matching the diagonal ratio the drag itself uses).
 *
 * If nothing is selected, the first click auto-selects whatever is under the
 * cursor (via the Viewport-injected selection acquirer) and reveals its
 * gizmo in the same gesture; only a click over empty space shows a hint toast
 * and stays idle. With a selection, a click off the grips re-targets: on an
 * object it selects that one instead (its gizmo ready for a grip), on
 * nothing it clears the selection — SketchUp's Scale stays on its selection.
 * The hovered grip lights with the point it scales about, joined by a dashed
 * line (the hot pair, kept through the drag); off the grips the object a
 * click would select lights instead (types.ts `ClickAcquire`).
 *
 * Construction guides selected with the nodes (`setSelectedGuides`) preview
 * and scale with them in the same undo step (`transform_mixed_selection`);
 * the box and its grips come from the nodes alone. Guides with no node
 * beside them are refused: there is nothing to size the grips from.
 *
 * Shapes drawn on a sloped face get the box in the face's own directions
 * (scaleFrame.ts), so no handle can lift them off it. Where one selection
 * holds such a shape beside other things, a handle that would lift it shows
 * blocked before the click.
 *
 * The gizmo box covers what the scale will change: a locked item it would
 * leave behind does not count (`_affected`). It is tight around a rotated
 * component and takes in the lines drawn inside one.
 *
 * The box outline is real world geometry — it stays sized to the actual
 * selection. Grip MARKERS are not: each is held to a small, CONSTANT
 * on-screen size regardless of camera distance or model scale (see
 * `GRIP_SCREEN_PX` / `updateGripScale`), so they read as tidy handles at any
 * zoom on any model, from a few-centimeter part to a house.
 */

import { t } from '@lingui/core/macro'
import * as THREE from 'three'
import type { ClickAcquire, Tool, Snap, EditContext, OnMeasurement, BlockedEntry } from './types'
import { displayedFactor, isFreePick } from './displayedValue'
import { editContextEq } from './types'
import type { Ray } from '../viewport/math'
import { screenConstantWorldHalfFromWorldPerPixel } from '../viewport/math'
import { WORLD_DRAWING_AXES } from './drawingAxes'
import { DashedLink, LINK_COLOR } from './dashedLink'
import type { Scene as WasmScene } from '../wasm/loader'
import { nonUniformScaleAboutPivot, affineToFloat64 } from './transformMath'
import { parseKernelErrorCode, kernelErrorMessage } from '../kernelErrors'
import { resolveDraft } from './planeUnits'
import { clearPreview } from './transformPreview'
import { leaveBehind } from '../lock/lockGate'
import { gateSelection } from '../lock/lockModel'
import {
  commitSelectionTransform,
  buildSelectionPreview,
  transformedEdges,
  dropRidingDrafts,
  planDraftTransforms,
  heldToFace,
  type DraftGroup,
} from './transformSelection'
import { isDraftRef } from './planeUnits'
import { faceFrame, toLocal, toWorld, localRay, frameScaleAffine, type ScaleFrame } from './scaleFrame'
import { LandedSelection } from './landedSelection'
import { lockedLine } from './lockedLine'
import { withGuidePreviews } from './guidePreview'
import { surfaceSketchTransformReports } from './draftCommit'
import { targetStamp } from './targetStamp'
import { editLengthBuffer, isLengthInputKey, parseDistance } from './moveInput'
import { classifyEntry, extendsEntry, isEntryKey, noteTypedAttempt, openEntryClass, typedEntryBlocked, typeInto, type EntryClass, typedLengthReadout, shownEntry } from './typedEntry'
import { RetypeWindow, idleRetypeCapturesKey } from './retypeWindow'
import { parseTypedLength, getLengthUnit } from '../settings/units'
import { effectiveDecimalMark, formatReadoutNumber } from '../settings/decimalMark'
import { splitEntry, type EntryBox } from './entrySplit'
import { rayPlaneIntersect } from '../viewport/geoHelpers'
import { axisColorsForTheme } from '../viewport/axisColors'
import { getResolvedTheme } from '../settings/theme'
import type { NodeRef } from '../panels/treeModel'
import { collectLeafIds, isDraftKind, nodeEq, nodeRefFromJs, pruneDeadSelection } from '../panels/treeModel'
import { MAKING_TOL } from './tolerance'
import { liveSketchLines } from './FlipTool'
import { LockEndOnCue } from '../viewport/lockEndOn'
import { valueListSeparator } from '../units/decimalText'

/** A scale landed on `nodes`, and on `guides` when guides were carried;
 *  both become the selection. */
export type OnScaleCommit = (nodes: NodeRef[], guides: readonly bigint[]) => void
export type OnToast = (message: string, code?: string) => void

type Vec3 = [number, number, number]

/** Floor on a driven axis's factor MAGNITUDE: a factor may be negative (a
 * mirror) but never reaches zero (singular). */
const MIN_SCALE = 0.01

/**
 * Sign-preserving magnitude floor for a raw scale factor. Returns `null` for
 * a factor that is zero (or non-finite) — the kernel would refuse the
 * singular transform, so callers skip the frame / treat entry as incomplete.
 * Otherwise `|f|` is raised to at least `MIN_SCALE` keeping the sign, so a
 * drag through the anchor mirrors (negative) instead of clamping.
 * @internal exported for unit tests
 */
export function floorScaleFactor(raw: number): number | null {
  if (!Number.isFinite(raw) || Math.abs(raw) < 1e-9) return null
  return Math.sign(raw) * Math.max(Math.abs(raw), MIN_SCALE)
}

/** What a typed factor may be raised to when the kernel cannot build a scale
 *  that small, nearest first (`ScaleTool._commit`). */
const TYPED_FLOORS: readonly number[] = [1.1e-4, 1e-3, MIN_SCALE]

/** `f` with its magnitude raised to at least `floor`, sign kept. */
function raiseTo(f: number, floor: number): number {
  return Math.sign(f) * Math.max(Math.abs(f), floor)
}

/** A typed factor against `extent`, applied as typed: `MIN_SCALE` is for
 *  drags. It stops only where the result would be under 0.01 mm, which is
 *  not a size. Null for zero, as `floorScaleFactor`. */
function typedScaleFactor(raw: number, extent: number): number | null {
  if (!Number.isFinite(raw) || Math.abs(raw) < 1e-9) return null
  return raiseTo(raw, extent > 0 ? Math.min(MIN_SCALE, MAKING_TOL / extent) : MIN_SCALE)
}

/** Keys a scale buffer takes: the length grammar plus the comma that
 *  separates one value per driven axis (`2,3`, `24cm,24cm`). Scale-local, so
 *  other tools keep the plain length grammar. */
function isScaleInputKey(key: string): boolean {
  return key === ',' || isLengthInputKey(key)
}

/** Edit a scale buffer by one key. A comma is kept as typed: the grip decides
 *  at the parse whether it separates two values or marks a decimal. Every
 *  other key is the length grammar (`editLengthBuffer`),
 *  applied to the value being typed: after a comma that is the text past the
 *  comma and any spaces following it, so its decimal point and minus sign
 *  work as they do in the first value. */
function editScaleBuffer(buf: string, key: string): string {
  if (key === 'Backspace') return buf.slice(0, -1)
  if (key === ',') return buf + ','
  const head = /^(?:.*, *)?/.exec(buf)?.[0] ?? ''
  return head + editLengthBuffer(buf.slice(head.length), key, getLengthUnit())
}

/** The box a grip's typed entry belongs to: it decides how many values the
 *  entry takes. */
function gripBox(axisIndex: 0 | 1 | 2 | null, axisIndex2: 0 | 1 | 2 | null): EntryBox {
  if (axisIndex === null) return 'scaleCorner'
  return axisIndex2 === null ? 'scaleFace' : 'scaleEdge'
}

/** A typed factor without the "times" mark of "2x" (and the space around it). */
function bareFactor(buf: string): string {
  return buf.trim().replace(/\s*x$/i, '')
}

const isIdentity = (f: readonly number[]): boolean => f.every((v) => Math.abs(v - 1) < 1e-9)

/** A box side shorter than this has no extent to scale (`_perAxisRatio`). */
const ZERO_EXTENT = 1e-9

/** A grip on the gizmo box: its world position, the grip that anchors it by
 * default (the geometric opposite), and which axes it drives. `axisIndex`
 * is `null` for a corner (uniform, all three axes via one shared ratio along
 * the pivot→grab diagonal); otherwise it names the single world axis a face
 * grip drives, OR is read alongside `axisIndex2` for a two-axis edge grip. */
interface Grip {
  pos: Vec3
  opposite: Vec3
  /** `null` = corner (uniform). Otherwise the first (or only) driven axis. */
  axisIndex: 0 | 1 | 2 | null
  /** The second driven axis for a two-axis edge grip; `null` for a face or
   * corner grip. */
  axisIndex2: 0 | 1 | 2 | null
}

/**
 * Target on-screen size of a grip marker — full edge length, in CSS pixels —
 * held CONSTANT regardless of camera distance or model scale (see
 * `updateGripScale`). Grips used to be sized as a fraction of the box
 * diagonal, clamped to 2–15 cm of WORLD space: the 2 cm floor dwarfed small
 * models, and a compact rounded shape's 26 always-on-top grips piled into
 * what playtesting called "an explosion of multi-colored cubes that make no
 * logical sense." A small fixed pixel size reads as a handle, not a block,
 * at any zoom or model size.
 */
const GRIP_SCREEN_PX = 9
/** Floor on a grip's rendered WORLD half-size, in meters — only guards
 * against a literal zero/negative scale at a degenerate (zero-height)
 * viewport; far below anything a user would ever perceive. */
const MIN_GRIP_WORLD_HALF = 1e-5
/** Placeholder half-size (meters) a newly-drawn grip renders at for the one
 * frame before the Viewport's render loop first calls `updateGripScale`
 * (mirrors ProtractorTool/SliceTool's identical "placeholder, corrected next
 * frame" convention). Also the fallback used for pick tolerance before that
 * first tick — e.g. in unit tests, which never drive a real render loop. */
const FALLBACK_GRIP_HALF_M = 0.02
/** Pick tolerance around a grip, as a multiple of its rendered on-screen
 * half-size — forgiving enough to grab a small handle without pixel-precise
 * aiming. */
const GRIP_PICK_MULTIPLIER = 3
/** The hot pair — the grip under the cursor (or the one being dragged) and
 * the point that stays put, its opposite grip or, with Ctrl's toggle, the
 * box center — as SketchUp shows them: in the selection highlight color,
 * the size of a plain grip, drawn over the grip beneath. */
const GRIP_HOT_COLOR = 0xffaa00
const GRIP_HOT_SCALE = 1
/** The hot pair's outline: the gray of the dashed line joining them
 * (dashedLink.ts). */
const GRIP_HOT_INK = LINK_COLOR
/** Neutral color for the 8 uniform (corner) grips — face/edge grips are
 * colored by the axis (axes) they drive instead. */
const GIZMO_CORNER_COLOR = 0xdddddd
/** Box outline color and opacity (depth-tested off, like the Rotate
 * protractor, so the gizmo stays visible through the selection's own mesh). */
const GIZMO_OUTLINE_COLOR = 0x999999
const GIZMO_OUTLINE_OPACITY = 0.6

/** Average two 0xRRGGBB colors channel-wise — used to give a 2-axis edge
 * grip a color distinct from either of its driven axes' face grips (see
 * `gripColor`), instead of reading identically to its FIRST axis alone
 * (a known deferred nit: an X-Z edge grip used to look exactly like an X
 * face grip). */
function blendAxisColors(a: number, b: number): number {
  const ar = (a >> 16) & 0xff, ag = (a >> 8) & 0xff, ab = a & 0xff
  const br = (b >> 16) & 0xff, bg = (b >> 8) & 0xff, bb = b & 0xff
  return (Math.round((ar + br) / 2) << 16) | (Math.round((ag + bg) / 2) << 8) | Math.round((ab + bb) / 2)
}

/** A grip's marker color: neutral for a corner (uniform), the driven axis's
 * color for a face (single axis), or a BLEND of both driven axes' colors for
 * an edge — distinct from a same-axis face grip instead of just repeating
 * its first axis, so the three grip kinds read apart by color as well as
 * position. */
function gripColor(grip: Grip, axisColors: readonly number[]): number {
  if (grip.axisIndex === null) return GIZMO_CORNER_COLOR
  if (grip.axisIndex2 === null) return axisColors[grip.axisIndex]
  return blendAxisColors(axisColors[grip.axisIndex], axisColors[grip.axisIndex2])
}

/** The 14 (or 26 with edges) grips of an axis-aligned box `[min, max]`. A
 * grip whose driven axes all have no extent (the blue face grips of a flat
 * drawing) could only do nothing, so it is left out. */
function gripsFromBox(min: Vec3, max: Vec3, includeEdgeGrips: boolean): Grip[] {
  const c: Vec3 = [(min[0] + max[0]) / 2, (min[1] + max[1]) / 2, (min[2] + max[2]) / 2]
  const grips: Grip[] = []

  // 6 face-center grips (1D stretch).
  for (const axis of [0, 1, 2] as const) {
    for (const side of [0, 1] as const) {
      const pos: Vec3 = [...c]
      const opposite: Vec3 = [...c]
      pos[axis] = side === 0 ? min[axis] : max[axis]
      opposite[axis] = side === 0 ? max[axis] : min[axis]
      grips.push({ pos, opposite, axisIndex: axis, axisIndex2: null })
    }
  }

  // 8 corner grips (uniform).
  for (const x of [min[0], max[0]]) {
    for (const y of [min[1], max[1]]) {
      for (const z of [min[2], max[2]]) {
        const pos: Vec3 = [x, y, z]
        const opposite: Vec3 = [
          x === min[0] ? max[0] : min[0],
          y === min[1] ? max[1] : min[1],
          z === min[2] ? max[2] : min[2],
        ]
        grips.push({ pos, opposite, axisIndex: null, axisIndex2: null })
      }
    }
  }

  // 12 edge-midpoint grips (2D scale) — optional (DESIGN §1).
  if (includeEdgeGrips) {
    const AXES: readonly (0 | 1 | 2)[] = [0, 1, 2]
    for (const fixed of AXES) {
      const [a, b] = AXES.filter((ax) => ax !== fixed)
      for (const sa of [0, 1] as const) {
        for (const sb of [0, 1] as const) {
          const pos: Vec3 = [...c]
          const opposite: Vec3 = [...c]
          pos[a] = sa === 0 ? min[a] : max[a]
          pos[b] = sb === 0 ? min[b] : max[b]
          opposite[a] = sa === 0 ? max[a] : min[a]
          opposite[b] = sb === 0 ? max[b] : min[b]
          grips.push({ pos, opposite, axisIndex: a, axisIndex2: b })
        }
      }
    }
  }

  const drives = (axis: 0 | 1 | 2 | null): boolean => axis !== null && max[axis] - min[axis] >= ZERO_EXTENT
  return grips.filter((g) =>
    g.axisIndex === null ? drives(0) || drives(1) || drives(2) : drives(g.axisIndex) || drives(g.axisIndex2),
  )
}

/** SHIP the optional 12 edge (2-axis) grips alongside the required 6 face +
 * 8 corner grips. */
const INCLUDE_EDGE_GRIPS = true

type Stage =
  | { kind: 'idle' }
  | {
      kind: 'dragging'
      nodes: NodeRef[]
      /** The guides carried with `nodes` (`setSelectedGuides`). */
      guides: bigint[]
      grab: Vec3
      opposite: Vec3
      center: Vec3
      /** The frame the box stands in (scaleFrame.ts); `grab`, `opposite`,
       * `center`, `lastCursor` and the factors are in it. */
      frame: ScaleFrame | null
      /** The drawn shapes among `nodes`, planned at the grab. */
      drawn: DraftGroup[]
      axisIndex: 0 | 1 | 2 | null
      axisIndex2: 0 | 1 | 2 | null
      /** Box size (max − min) per axis at grab time — the reference extent
       * for typed target-dimension entry; independent of the anchor. */
      boxExtent: Vec3
      previewMesh: THREE.Object3D | null
      /** Last resolved cursor point, so toggling the anchor (Ctrl) mid-drag
       * can re-render immediately without waiting for the next move. */
      lastCursor: Vec3
    }

/**
 * The scale just committed, kept in a `RetypeWindow` (retypeWindow.ts) so a
 * factor or target dimension typed AFTER the commit click redoes it — the
 * same pivot, the same grip axes (`axisIndex`/`axisIndex2`, null = corner),
 * and the same pre-scale box extent the typed dimension divides against, so
 * "type 50mm" after the fact means exactly what it meant mid-drag.
 */
type RetypeSpec = {
  nodes: NodeRef[]
  guides: bigint[]
  /** In world coordinates. */
  pivot: Vec3
  /** The frame the factors run along. */
  frame: ScaleFrame | null
  factors: Vec3
  axisIndex: 0 | 1 | 2 | null
  axisIndex2: 0 | 1 | 2 | null
  boxExtent: Vec3
}

export class ScaleTool implements Tool {
  readonly name = 'Scale'
  /** Click-drag-release works as well as click-click (Tool.dragCommits). */
  readonly dragCommits = true

  /** Hover highlight (types.ts `ClickAcquire`): idle, a click off the grips
   * selects whatever it lands on and shows its gizmo (`onPointerDown`). Over
   * a grip the click grabs it — the hot pair shows that instead. */
  clickAcquire(): ClickAcquire | null {
    if (this.stage.kind !== 'idle' || this.hotGrip !== null || this.acquireSelection === null) return null
    return { guides: false, nodes: true }
  }

  /** Live status-bar guidance for the current stage (see Tool.statusHint). */
  statusHint(): string {
    const blocked = this.blockedReason()
    if (blocked !== null) return blocked
    if (this.stage.kind === 'dragging') {
      return t`Move to scale, click to commit, or type an exact factor/dimension — Ctrl anchors at the center.`
    }
    if (this.retype.isOpen && !this._selectionMoved()) {
      return t`Type an exact factor or dimension to redo the scale you just made — or drag a grip.`
    }
    if (this.selection.length === 0) {
      return this.selectedGuides.length > 0
        ? t`Guides can't be scaled on their own. Select an object or a drawing with them.`
        : t`Click the object you want to scale.`
    }
    return t`Drag a grip to scale — a face stretches one axis, an edge two, a corner all three. Ctrl anchors at the center. Click another object to scale it instead.`
  }

  /** The end-on lock's blocked state while a FACE grip is dragged: the
   *  reason, else null (`viewport/lockEndOn.ts`). */
  blockedReason(): string | null {
    if (this.stage.kind === 'dragging' && this.heldReason !== null) return this.heldReason
    // A typed factor sets the scale, so nothing is blocked while one parses.
    if (this._faceGripDrag() === null || this._parseTypedFactors() !== null) return null
    return this.endOn.reason()
  }

  /** The cursor hint: the blocked reason while it holds (see Tool.hoverHint),
   *  or "Locked" over a handle when everything selected is. */
  hoverHint(): string | null {
    const blocked = this.blockedReason()
    if (blocked !== null) return blocked
    if (this.stage.kind !== 'idle' || this.hotGrip === null) return null
    return lockedLine(this.wasmScene, this.selection, false)
  }

  /** Why the drag's scale would be refused (a drawing on a face asked to
   *  leave it), and the blocked X at the grabbed grip. */
  private heldReason: string | null = null
  private readonly heldCue = new LockEndOnCue()
  /** The frame of the box as last measured (scaleFrame.ts). */
  private frame: ScaleFrame | null = null
  /** What the latest commit left selected: a typed value stops once the
   *  selection is something else. */
  private readonly landedSel = new LandedSelection()
  private _selectionMoved(): boolean {
    return this.landedSel.changed(this.selection, this.selectedGuides)
  }

  /** The refusal the drag's scale by `factors` would raise. */
  private _heldAt(factors: Vec3): Error | null {
    if (this.stage.kind !== 'dragging' || this.stage.drawn.length === 0) return null
    const { drawn, frame } = this.stage
    return heldToFace(drawn, this._affine(frame, factors, toWorld(frame, this._pivot())))
  }

  /** Show or clear the blocked state for `factors`; true while blocked. */
  private _judgeHeld(factors: Vec3 | null): boolean {
    if (this.stage.kind !== 'dragging') return false
    const err = factors === null ? null : this._heldAt(factors)
    this.heldReason = err === null ? null : kernelErrorMessage('NotInPlane', err.message)
    if (err === null) this.heldCue.hide(this.preview)
    else this.heldCue.show(this.preview, toWorld(this.stage.frame, this.stage.grab))
    return err !== null
  }

  /** The readout, red with its reason while blocked. */
  private _report(readout: string): void {
    if (this.heldReason === null) this.onMeasurementCb(readout)
    else this.onMeasurementCb(readout, { blocked: { code: 'NotInPlane', reason: this.heldReason } })
  }

  private _affine(frame: ScaleFrame | null, f: Vec3, pivot: Vec3): Float64Array {
    return affineToFloat64(
      frame === null ? nonUniformScaleAboutPivot(f[0], f[1], f[2], pivot) : frameScaleAffine(frame, f, pivot),
    )
  }

  private stage: Stage = { kind: 'idle' }
  /** A face grip seen end-on: its axis lock gives the pointer no say in the
   *  factor (`viewport/lockEndOn.ts`). */
  private readonly endOn = new LockEndOnCue()
  /** The drag's latest pointer snap, so a key that changes the typed buffer
   *  can judge the end-on state again without waiting for a move. */
  private _dragSnap: Snap | null = null
  private preview: THREE.Group
  private wasmScene: WasmScene
  private onCommit: OnScaleCommit
  private onToast: OnToast
  private onMeasurementCb: OnMeasurement
  private selection: NodeRef[] = []
  private objectsGroup: THREE.Group | null = null
  private instanceGroupGetter: ((id: bigint) => THREE.Group | null) | null = null
  /** VCB buffer — raw string being typed by the user (bare factor OR a
   * length-with-units target dimension; see `_isBareFactor`). */
  private typed: string = ''

  /** The text of the ended window's buffer, as last shown (the buffer itself
   *  lives in `retype`). Non-empty only in the `ended` state (D39). */
  private _endedText: string = ''

  /** The scale just committed, redoable at a typed factor/dimension until
   *  the next pointer action, Escape, tool switch, or other document
   *  mutation (see `RetypeSpec` and retypeWindow.ts). */
  private readonly retype: RetypeWindow<RetypeSpec>
  /** Ctrl's durable anchor-at-center toggle (tap, not hold — matches Move's
   * copy toggle). Off = anchor at the grabbed grip's opposite. */
  private anchorAtCenter: boolean = false

  /** The idle-stage gizmo: box outline + grip markers, redrawn whenever the
   * selection or its geometry changes. Null when nothing is selected. */
  private gizmoGroup: THREE.Group | null = null
  private gizmoGrips: Grip[] | null = null
  /** The rendered grip meshes from the last `_drawGizmo`, parallel to
   * `gizmoGrips` — `updateGripScale` rescales these in place every frame so
   * each one holds a constant on-screen size (see that method's doc). Null
   * when the gizmo isn't showing. */
  private gizmoGripMeshes: THREE.Mesh[] | null = null
  /** The `worldPerPixel` callback from the most recent `updateGripScale` tick
   * — cached so `_pickGrip` (which only has a ray, not the camera/rig) can
   * reproduce the SAME on-screen size for pick tolerance, in either
   * projection (docs/design/camera.md §1). Null before the first tick (unit
   * tests never drive a real render loop, the app only for the first frame
   * after activation) — `_pickToleranceAt` falls back to a fixed reasonable
   * tolerance then. */
  private _pickWorldPerPixel: ((dist: number) => number) | null = null
  /** The idle grip under the cursor (`_updateHotGrip`), null when none. */
  private hotGrip: Grip | null = null
  /** The pointer's latest ray (a move or a press), null once it left the
   * canvas: a gizmo redrawn under a parked cursor (the app's selection echo
   * after a click or a commit) lights the grip beneath it again at once. */
  private lastRay: Ray | null = null
  /** The hot pair's markers (`_refreshHotMarkers`): [grip, anchor], in their
   * own group in the preview — apart from the gizmo, which hides while a
   * drag runs, so the pair stays up through the drag. Null when not shown. */
  private hotGroup: THREE.Group | null = null
  private hotMeshes: [THREE.Mesh, THREE.Mesh] | null = null
  private hotLine: DashedLink | null = null

  /** Auto-select fallback, injected by the Viewport (see MoveTool's). */
  private acquireSelection: ((ray: Ray) => NodeRef[] | null) | null = null
  /** Empties the app selection — a click off the grips on nothing. */
  private releaseSelection: (() => void) | null = null
  setSelectionAcquirer(
    acquire: ((ray: Ray) => NodeRef[] | null) | null,
    release: (() => void) | null = null,
  ): void {
    this.acquireSelection = acquire
    this.releaseSelection = release
  }

  /** The current editing context (component-edit-parity.md phase A1). When
   *  it's an INSTANCE, selected members commit through `transform_def_member`
   *  instead of the world `transform_selection` (phase A2) — see
   *  `commitSelectionTransform`'s doc. */
  private _editContext: EditContext = { kind: 'top' }
  setEditContext(ctx: EditContext): void {
    if (editContextEq(ctx, this._editContext)) return
    this._editContext = ctx
    this.cancel()
  }
  private get _activeInstance(): bigint | null {
    return this._editContext.kind === 'instance' ? this._editContext.id : null
  }
  /** Keep the cached targets in step with the app selection (Tool.
   * setSelection; see MoveTool) — the next gesture starts from live
   * handles after an undo/redo prune, and the gizmo redraws for the new
   * selection while idle. */
  /** The selected construction guides, pushed by the Viewport like
   *  `setSelection`: carried with the nodes through the scale. Guides alone
   *  have no box to size the grips from, so they are refused. */
  private selectedGuides: bigint[] = []
  setSelectedGuides(guides: readonly bigint[]): void {
    this.selectedGuides = [...guides]
    this.landedSel.push()
  }

  setSelection(nodes: NodeRef[]): void {
    this.selection = nodes
    this.landedSel.push()
    // Deleted from under the drag: there is nothing left to scale.
    if (this._dragLostNode(nodes)) this.cancel()
    if (this.stage.kind === 'idle') {
      if (nodes.length > 0) {
        this._showGizmo(nodes)
      } else {
        this._hideGizmo()
        this.hotGrip = null
        this._hideHotMarkers()
      }
    }
  }

  /** Dragging, and a dragged node is neither selected nor in the document. */
  private _dragLostNode(selected: readonly NodeRef[]): boolean {
    if (this.stage.kind !== 'dragging') return false
    const gone = this.stage.nodes.filter((n) => !selected.some((s) => nodeEq(s, n)))
    if (gone.length === 0) return false
    const instance = this._activeInstance
    // Members of an open component are not in the document's own lists.
    const members = instance !== null ? Array.from(this.wasmScene.instance_expanded_members(instance)) : []
    const judged = instance !== null ? gone.filter((n) => n.kind === 'object') : gone
    return pruneDeadSelection(this.wasmScene, judged, members).length < judged.length
  }

  /** Undo or Redo: the geometry a drag was measured on may have moved or
   *  gone, so the drag ends; the box and grips follow the new geometry. A
   *  retype window the host ended keeps its red buffer. */
  onHistoryChanged(): void {
    if (this.stage.kind !== 'idle') this.cancel()
    if (this.selection.length > 0) this._showGizmo(this.selection)
  }

  /** Another document: every handle and measured box is stale. */
  onDocumentReset(): void {
    this.selection = []
    this.selectedGuides = []
    this.cancel()
    this.gizmoGrips = null
    this._gizmoCenter = null
    this._gizmoMin = null
    this._gizmoMax = null
  }

  constructor(
    wasmScene: WasmScene,
    previewGroup: THREE.Group,
    objectsGroup: THREE.Group | null,
    selection: NodeRef[],
    onCommit: OnScaleCommit,
    onToast: OnToast,
    instanceGroupGetter: ((id: bigint) => THREE.Group | null) | null = null,
    onMeasurement: OnMeasurement = () => { /* no-op */ },
  ) {
    this.wasmScene = wasmScene
    this.preview = previewGroup
    this.objectsGroup = objectsGroup
    this.selection = selection
    this.onCommit = onCommit
    this.onToast = onToast
    this.instanceGroupGetter = instanceGroupGetter
    this.onMeasurementCb = onMeasurement
    this.retype = new RetypeWindow(wasmScene, { buffer: isScaleInputKey }, true)

  }

  /**
   * Draw the idle gizmo when this tool becomes active. Called by
   * `ToolController.setTool` AFTER the outgoing tool's `cancel()` runs — which
   * is essential: the outgoing tool's cancel clears the SHARED preview group
   * (`clearPreview`), so a gizmo drawn in the constructor (before setTool) is
   * wiped by that cancel. Drawing here, as the last step of the switch, is the
   * only point at which the preview group is stable. Feature-detected in
   * `ToolController` via `'activate' in tool`, so no other tool is affected.
   */
  activate(): void {
    if (this.selection.length > 0) this._showGizmo(this.selection)
  }

  onPointerMove(snap: Snap | null, ray: Ray): void {
    this.lastRay = ray
    if (this.stage.kind === 'idle') {
      // Bring the gizmo back on the next pointer move if a prior cancel()
      // cleared it (Esc aborting a drag empties the shared preview group — see
      // cancel()). No-op once it's already showing. A tool SWITCH also runs
      // cancel(), but then this tool no longer receives moves, so the gizmo
      // stays gone as intended.
      if (this.gizmoGroup === null && this.selection.length > 0) {
        this._showGizmo(this.selection)
      }
      this._updateHotGrip(ray)
      return
    }
    this._dragSnap = snap
    this._judgeEndOn(snap, ray)
    const cursor = this._resolveCursor(snap, ray)
    if (cursor === null) return // nothing under the cursor — hold the last one
    this.stage.lastCursor = cursor
    this._renderDrag()
  }

  /** The grab point of a FACE-grip drag (the one gesture with an axis
   *  lock), else null. */
  private _faceGripDrag(): Vec3 | null {
    if (this.stage.kind !== 'dragging') return null
    const { axisIndex, axisIndex2, frame, grab } = this.stage
    return axisIndex !== null && axisIndex2 === null ? toWorld(frame, grab) : null
  }

  /** Judge the end-on blocked state for this pointer event and show or hide
   *  its X at the grab point. True while blocked. */
  private _judgeEndOn(snap: Snap | null, ray: Ray): boolean {
    const grab = this._faceGripDrag()
    const typed = this._parseTypedFactors() !== null
    const blocked = this.endOn.judge(grab !== null && !typed, snap, grab ?? [0, 0, 0], ray)
    if (blocked && grab !== null) this.endOn.show(this.preview, grab)
    else this.endOn.hide(this.preview)
    return blocked
  }

  /** The view moved under a parked cursor: the grip under it is another one
   * now (or none). */
  onViewChanged(ray: Ray | undefined): void {
    this.lastRay = ray ?? null
    if (this.stage.kind !== 'idle') return
    if (ray === undefined) {
      this.hotGrip = null
      this._hideHotMarkers()
    } else {
      this._updateHotGrip(ray)
    }
  }

  /** The pointer left the canvas (or something came up over it): a gizmo
   * redrawn now has no cursor over it to light a grip under. */
  onPointerLeave(): void {
    this.lastRay = null
    // Nothing is hovered any more: the idle hot pair goes (a drag's pair is
    // the drag's own).
    if (this.stage.kind !== 'idle') return
    this.hotGrip = null
    this._hideHotMarkers()
  }

  onPointerDown(snap: Snap | null, ray: Ray): void {
    // Any pointer action ends the retype window — the next scale begins.
    this.disarmRetype()
    this.lastRay = ray

    if (this.stage.kind === 'idle') {
      let nodes = this.selection
      // An idle click needs no snap: it picks along the ray, and a click on
      // empty space often has none.
      // Until the render loop has handed over the screen-constant pick size
      // (`updateGripScale`), the fixed fallback tolerance could call a near
      // miss "off the grips" and clear the selection, so a click then only
      // looks for a grip.
      if (nodes.length > 0 && this._pickWorldPerPixel !== null && this._offGrips(ray)) {
        // A click off the grips re-targets (better than SketchUp, whose Scale
        // stays on the selection): on an object it selects THAT one and moves
        // the gizmo to it, ready for a grip; on nothing it clears the
        // selection. Selecting something already selected is a plain-click
        // replace, as the Select tool's.
        const acquired = this.acquireSelection?.(ray) ?? null
        if (acquired !== null && acquired.length > 0) {
          this.selection = acquired
          this.selectedGuides = []
          this._showGizmo(acquired)
          this._updateHotGrip(ray)
        } else {
          this.selection = []
          this._hideGizmo()
          this.releaseSelection?.()
        }
        return
      }
      if (nodes.length === 0 && this.acquireSelection !== null) {
        // Empty selection: auto-select whatever the click landed on and
        // reveal its gizmo. This click only selects — it never grabs a grip,
        // not even one of the new box that happens to lie under it (a click
        // on a face lands on or near its center grip): the grips weren't
        // there to aim at when the click was made.
        const acquired = this.acquireSelection(ray)
        if (acquired !== null && acquired.length > 0) {
          this.selection = acquired
          this.selectedGuides = []
          this._showGizmo(acquired)
          this._updateHotGrip(ray)
          return
        }
      }
      if (nodes.length === 0) {
        // Guides alone have no box to scale them by.
        this.onToast(this.selectedGuides.length > 0 ? t`Nothing to scale` : t`Click an object to scale it`)
        return
      }

      this._showGizmo(nodes)
      if (this.gizmoGrips === null || this._gizmoCenter === null) return // no geometry to scale

      const grip = this._pickGrip(localRay(this.frame, ray), this.gizmoGrips)
      if (grip === null) {
        // Revealed the gizmo; wait for a click ON a grip — which may already
        // be under the cursor.
        this._updateHotGrip(ray)
        return
      }

      const boxExtent = this._boxExtent()
      if (boxExtent === null) return

      // Locked things are left behind (OW-1): the scale runs on the rest.
      const go = leaveBehind(this.wasmScene, nodes, this.onToast, { descendants: true })
      if (go === null) return
      nodes = go
      const guides = this.selectedGuides

      const previewMesh = this._buildPreview(nodes, guides)
      if (previewMesh !== null) this.preview.add(previewMesh)
      const center = this._gizmoCenter
      const moving = dropRidingDrafts(this.wasmScene, nodes)
      const drawn = moving.some(isDraftRef) ? planDraftTransforms(this.wasmScene, moving) : []
      this._hideGizmo()

      const inside = this._activeInstance
      const stamp = (): string => targetStamp(this.wasmScene, nodes, guides, inside)
      const was = stamp()
      this._targetsMoved = () => stamp() !== was

      this.stage = {
        kind: 'dragging',
        nodes,
        guides,
        grab: grip.pos,
        opposite: grip.opposite,
        center,
        frame: this.frame,
        drawn,
        axisIndex: grip.axisIndex,
        axisIndex2: grip.axisIndex2,
        boxExtent,
        previewMesh,
        lastCursor: grip.pos,
      }
      this.typed = ''
      this._dragSnap = null
      this._reportFactors([1, 1, 1])
      this._refreshHotMarkers()
    } else if (this.stage.kind === 'dragging' && (snap !== null || this._faceGripDrag() === null)) {
      // The click commits the typed value: text that does not read commits
      // nothing and stays in the box.
      if (this.typed !== '') {
        noteTypedAttempt()
        if (typedEntryBlocked(this.typed, gripBox(this.stage.axisIndex, this.stage.axisIndex2)) !== undefined) {
          this._reportTyped()
          return
        }
      }
      this._dragSnap = snap
      // A face grip seen end-on: the pointer cannot set the factor, so the
      // click does nothing and the drag stays open. A hovered reference sets
      // one (it is never blocked), and a typed factor in the buffer is
      // committed by the click as by Enter (`_judgeEndOn` is never blocked
      // while one parses; `viewport/lockEndOn.ts`).
      if (this._judgeEndOn(snap, ray)) return
      // Resolve against THIS click's position, not a stale `lastCursor` from
      // the last move (there may have been none — a click straight after
      // grabbing, with no intervening pointer move, must still land where
      // the user actually clicked). Route through the same axis/plane
      // constraint the drag uses; a parallel-ray null keeps the last cursor.
      const cursor = this._resolveCursor(snap, ray)
      if (cursor !== null) this.stage.lastCursor = cursor
      else if (snap === null) return // nothing under the cursor to scale to
      const { nodes, guides, axisIndex, axisIndex2, boxExtent, frame } = this.stage
      let factors = this._currentFactors()
      // The cursor sits exactly on the anchor (factor 0): a singular scale
      // must not commit. Ignore the click and keep dragging.
      if (factors === null) return
      // A free pick commits the DISPLAYED per-axis factors (×f.toFixed(2)),
      // exactly as if typed. A typed buffer still wins, and a hard snap or a
      // factor that would display as 0 keeps the raw value.
      if (isFreePick(snap) && this._parseTypedFactors() === null) {
        factors = factors.map((f) => {
          const d = displayedFactor(f)
          return d !== 0 ? d : f
        }) as Vec3
      }
      // Blocked before the click: the drag stays open.
      if (this._judgeHeld(factors)) {
        if (this.typed !== '') noteTypedAttempt()
        this._renderDrag()
        return
      }
      const pivot = toWorld(frame, this._pivot())

      this.stage = { kind: 'idle' }
      this.typed = ''
      this._clearCues()
      clearPreview(this.preview)
      this.onMeasurementCb('')
      this._commitAndArm({ nodes, guides, pivot, frame, factors, axisIndex, axisIndex2, boxExtent })
      // The cursor rests where the dragged grip landed — a grip of the new box.
      this._updateHotGrip(ray)
    }
  }

  /** Armed for Escape's purposes while dragging or while a post-commit
   *  value is being typed (see `toolHasArmedGesture` in tools/types.ts). */
  hasArmedGesture(): boolean {
    return this.capturingInput() || this.typed !== '' || this._endedText !== ''
  }

  /** Per-key capture (see Tool.capturesKey): a drag keeps the whole
   *  keyboard as before; the IDLE retype window takes only what a typed
   *  factor or dimension needs (`idleRetypeCapturesKey`), plus a space typed
   *  right after a list's comma. */
  capturesKey(key: string): boolean {
    if (this.capturingInput()) return true
    this._checkRetype()
    if (this.retype.status() === 'ended') return this.retype.endedCaptures(key)
    if (!this.retype.isOpen) return false
    // A space right after a list's comma is part of the list being typed.
    if (key === ' ' && this.typed.endsWith(',')) return true
    return idleRetypeCapturesKey(key, this.typed, isScaleInputKey)
  }

  /** Quietly close the retype window and clear its entry (a pointer press, a
   *  tool switch). The host uses `endRetype` for Undo, Redo and deletes. */
  disarmRetype(): void {
    this.retype.reset()
    if (this.stage.kind === 'idle' && (this.typed !== '' || this._endedText !== '')) {
      this.typed = ''
      this._endedText = ''
      this.onMeasurementCb('')
    }
  }

  /** The host disarms (Undo, Redo, delete): the window ends, and typed keys
   *  after it show blocked (D38). */
  endRetype(): void {
    if (this.stage.kind !== 'idle') return
    this.retype.end()
    if (this.typed !== '') {
      this.typed = ''
      this.onMeasurementCb('')
    }
  }

  /** Whether what the drag works on has changed since the grab. */
  private _targetsMoved: () => boolean = () => false

  /** The document changed: a window another write made stale ends now, with
   *  no key needed, and its measurement clears (D37 b). */
  onDocumentChanged(): void {
    // A write from outside moved what the drag holds: its pivot and box are
    // stale, so it ends.
    if (this.stage.kind === 'dragging' && this._targetsMoved()) this.cancel()
    if (this.stage.kind !== 'idle') return
    // A lock or unlock changes what the box covers, with no new selection.
    if (this.gizmoGroup !== null && this.selection.length > 0) this._showGizmo(this.selection)
    if (!this.retype.check()) return
    this.typed = ''
    this._endedText = ''
    this.onMeasurementCb('')
  }

  /** Key-time staleness (D37 a). A value half typed in the open window moves
   *  into the ended buffer, so the keys already typed are not lost. */
  private _checkRetype(): void {
    if (this.stage.kind !== 'idle') return
    if (!this.retype.check()) {
      if (!this.retype.isOpen || !this._selectionMoved()) return
      this.retype.end()
    }
    const carried = this.typed
    this.typed = ''
    let shown: string | null = null
    for (const ch of carried) shown = this.retype.endedKey(ch)
    this._showEnded(shown)
  }

  /** Show the ended buffer, in the error color; null hides the box. */
  private _showEnded(text: string | null): void {
    this._endedText = text ?? ''
    if (text === null) {
      this.onMeasurementCb('')
      return
    }
    const blocked: BlockedEntry = { code: 'RetypeEnded', reason: t`Scale already finished. Click to start again.` }
    this.onMeasurementCb(this._typedReadoutOf(text), { blocked })
  }

  capturingInput(): boolean {
    return this.stage.kind === 'dragging'
  }

  /**
   * Constrain the drag cursor to the SCALE DIRECTION of the grabbed grip, so a
   * grip that stretches an out-of-ground-plane axis (the +Z "make it taller"
   * grip especially) resolves ALONG that axis instead of collapsing to the
   * ground-plane fallback. The Viewport feeds this into `snapService.resolve`
   * exactly like MoveTool's axis lock (feature-detected via
   * `'snapConstraint' in tool`):
   *
   * - **Face grip → axis LINE.** `lockAxis` = the driven world axis, `anchor`
   *   = the grabbed grip. The inference engine synthesises a point on that
   *   line even in empty space (`closest_point_on_line_to_ray`), so dragging
   *   up genuinely grows the height. Inference still snaps along the line.
   * - **Edge grip → 2-axis PLANE.** `constraintPlane` (normal = the fixed
   *   third axis) FILTERS inference candidates onto the plane. The kernel does
   *   NOT synthesise an empty-space plane point (it only filters), so
   *   `_resolveCursor` projects the ray onto the same plane when nothing
   *   snaps — keeping both driven axes live off the ground plane.
   * - **Corner grip → none.** Uniform-via-diagonal has no single axis/plane;
   *   it resolves against the ground/view plane as before, and the diagonal
   *   ratio projects the cursor onto the pivot→grab direction anyway.
   *
   * Null while idle so the grip-grab click uses ordinary snapping.
   */
  snapConstraint(): {
    anchor?: [number, number, number]
    lockAxis?: 0 | 1 | 2
    lockDirection?: [number, number, number]
    constraintPlane?: { point: [number, number, number]; normal: [number, number, number] }
  } | null {
    if (this.stage.kind !== 'dragging') return null
    const { axisIndex, axisIndex2, frame } = this.stage
    const grab = toWorld(frame, this.stage.grab)
    if (axisIndex !== null && axisIndex2 === null) {
      // Face: lock to the driven axis line.
      return frame === null ? { anchor: grab, lockAxis: axisIndex } : { anchor: grab, lockDirection: frame[axisIndex] }
    }
    // On a face every other grip stays in the face's plane.
    if (frame !== null) return { constraintPlane: { point: grab, normal: frame[2] } }
    if (axisIndex === null || axisIndex2 === null) return null // corner: uniform, no single axis/plane
    const normal: [number, number, number] = [0, 0, 0]
    normal[this._fixedAxis(axisIndex, axisIndex2)] = 1
    return { constraintPlane: { point: grab, normal } } // edge: the 2-axis plane
  }

  onKey(ev: KeyboardEvent): void {
    if (ev.key === 'Escape') {
      this.cancel()
      return
    }

    // NB: the Ctrl center-anchor toggle is NOT handled here — a bare Control
    // keydown reports `ctrlKey: true`, so the Viewport's generic key path
    // (gated on `!isMod`) never routes it to a tool's onKey. It arrives via
    // `toggleCenterAnchor()`, driven by a dedicated Ctrl listener in the
    // Viewport (the same reason Shift has its own listener).
    // ── Ended window: typed keys show blocked (D39) ──
    this._checkRetype()
    if (this.stage.kind === 'idle' && this.retype.status() === 'ended' && this.retype.endedCaptures(ev.key)) {
      this._showEnded(this.retype.endedKey(ev.key))
      return
    }
    // Idle retype window (see `RetypeSpec`).
    if (this.stage.kind === 'idle' && this.retype.isOpen && (this.capturesKey(ev.key) || extendsEntry(this.typed, ev.key))) {
      if (ev.key === 'Enter') {
        const buf = this.typed
        const spec = this.retype.spec
        // A refused entry stays in the box, for Backspace to correct.
        if (spec !== null && this._refuseEntry(buf, spec.axisIndex, spec.axisIndex2, spec.boxExtent)) return
        this.typed = ''
        this.onMeasurementCb('')
        this._retypeFrom(buf)
        return
      }
      this.typed = typeInto(this.typed, ev.key, editScaleBuffer)
      if (this.typed === '') this.onMeasurementCb('')
      else this._reportTyped()
      return
    }

    if (this.stage.kind !== 'dragging') return

    if (ev.key === 'Enter') {
      this._commitFromTyped()
      return
    }

    if (isEntryKey(this.typed, ev.key, isScaleInputKey)) {
      this.typed = typeInto(this.typed, ev.key, editScaleBuffer)
      this._judgeHeld(this._currentFactors())
      this._reportTyped()
      // The buffer decides whether the pointer is the only way left: judge
      // the end-on state again at once from the last pointer event (a factor
      // that parses lifts it; Backspace to an empty buffer brings it back).
      if (this.lastRay !== null) this._judgeEndOn(this._dragSnap, this.lastRay)
    }
  }

  /**
   * Flip the durable "anchor at box center" mode (SketchUp's Ctrl). A TAP
   * toggle, not hold: set it before grabbing a grip, or flip it mid-drag to
   * re-anchor live (the drag ghost re-renders immediately). Called by the
   * Viewport's dedicated Ctrl listener on a clean Control tap — see the onKey
   * note above for why this can't ride the generic key path. Autorepeat / the
   * combo-vs-tap distinction are the Viewport listener's concern.
   */
  toggleCenterAnchor(): void {
    this.anchorAtCenter = !this.anchorAtCenter
    if (this.stage.kind === 'dragging') this._renderDrag()
    else this._refreshHotMarkers()
  }

  cancel(): void {
    this.retype.close()
    this._endedText = ''
    // Reset to idle and clear EVERYTHING in the shared preview group — the
    // drag ghost AND the idle gizmo (both live there). Crucially does NOT
    // redraw the gizmo: cancel() is also the hook ToolController.setTool()
    // calls on the OUTGOING tool when switching away, so redrawing here would
    // strand the box + grip cubes in the viewport permanently. While the tool
    // stays active (Esc aborting a drag), the gizmo returns on the next
    // pointer move (see onPointerMove) or click.
    this.stage = { kind: 'idle' }
    this.typed = ''
    this._clearCues()
    clearPreview(this.preview)
    // clearPreview disposed + detached the gizmo; drop BOTH stale refs (a
    // stale mesh list would keep updateGripScale rescaling disposed meshes
    // every frame after an idle Esc, until the next pointer move redraws).
    this.gizmoGroup = null
    this.gizmoGripMeshes = null
    this.hotGrip = null
    this.hotGroup = null
    this.hotMeshes = null
    this.hotLine = null
    this.onMeasurementCb('')
  }

  private _clearCues(): void {
    this.heldReason = null
    this.endOn.clear(this.preview)
    this.heldCue.clear(this.preview)
  }

  // ── Private: gizmo geometry & picking ───────────────────────────────────

  /** Cached box center from the last `_showGizmo` — used as the drag pivot
   * when the anchor toggle is on. */
  private _gizmoCenter: Vec3 | null = null
  /** Cached box min/max from the last `_showGizmo` — the source of
   * `boxExtent` at grab time. */
  private _gizmoMin: Vec3 | null = null
  private _gizmoMax: Vec3 | null = null

  private _boxExtent(): Vec3 | null {
    if (this._gizmoMin === null || this._gizmoMax === null) return null
    return [
      this._gizmoMax[0] - this._gizmoMin[0],
      this._gizmoMax[1] - this._gizmoMin[1],
      this._gizmoMax[2] - this._gizmoMin[2],
    ]
  }

  /**
   * World-space bounding box of the whole selection: solids and components
   * from their rendered meshes (`_expandByInstance`), and free sketches from
   * their world-space line endpoints. Null when nothing in the selection has geometry.
   */
  private _selectionBox(nodes: NodeRef[], frame: ScaleFrame | null): THREE.Box3 | null {
    const box = new THREE.Box3()
    const pt = new THREE.Vector3()
    const activeInstance = this._activeInstance
    const activeInstanceGroup =
      activeInstance !== null && this.instanceGroupGetter !== null
        ? this.instanceGroupGetter(activeInstance)
        : null
    const activePose = activeInstance !== null && typeof this.wasmScene.instance_pose === 'function'
      ? this.wasmScene.instance_pose(activeInstance)
      : undefined
    const activePoseMatrix = activePose !== undefined
      ? new THREE.Matrix4().set(
          activePose[0], activePose[1], activePose[2], activePose[3],
          activePose[4], activePose[5], activePose[6], activePose[7],
          activePose[8], activePose[9], activePose[10], activePose[11],
          0, 0, 0, 1,
        )
      : null
    for (const node of nodes) {
      if (isDraftKind(node.kind)) {
        // Drawing: its own line work (world coordinates, instanced or not)
        // bounds the gizmo, exactly the edges the scale will take.
        const r = resolveDraft(this.wasmScene, node)
        // A stale ref (the commit just re-keyed it, React's prune follows
        // asynchronously) contributes nothing to this synchronous rebuild.
        if (r === null || r.unit === null) continue
        for (const e of transformedEdges(r, node)) {
          for (const p of [e.a, e.b]) {
            pt.set(...toLocal(frame, p))
            box.expandByPoint(pt)
          }
        }
        continue
      }
      if (node.kind === 'sketch') {
        const lines = liveSketchLines(this.wasmScene, node.id)
        for (let i = 0; i + 2 < lines.length; i += 3) {
          pt.set(lines[i], lines[i + 1], lines[i + 2])
          if (activePoseMatrix !== null) pt.applyMatrix4(activePoseMatrix)
          box.expandByPoint(pt)
        }
      } else if (node.kind === 'instance' || node.kind === 'group') {
        // A group's leaves are its world objects AND its instances
        // (`node_leaf_objects` stops at instances), so walk the JS tree to
        // gather both — otherwise the scale box excludes grouped instances.
        const { objectIds, instanceIds } = collectLeafIds(node, (groupId) =>
          this.wasmScene.group_members(groupId).map(nodeRefFromJs),
        )
        for (const id of objectIds) {
          const objGroup = this.objectsGroup?.getObjectByName(`Object_${id}`)
          if (objGroup !== undefined) box.expandByObject(objGroup)
        }
        for (const id of instanceIds) this._expandByInstance(box, id)
      } else {
        if (activeInstance !== null && activeInstanceGroup !== null) {
          // SceneRenderer names a materialized placement's meshes
          // `InstanceFace_${instanceId}_${memberId}_${placementIndex}` /
          // `InstanceEdge_${instanceId}_${memberId}_${placementIndex}` — the
          // index suffix disambiguates a nested definition placing the same
          // member more than once, so match by PREFIX rather than
          // `getObjectByName`'s exact match. K1/K2 in-context member editing
          // (the only way `activeInstance` is set here) is refused on a
          // nested definition, so `node.id` has exactly one placement in
          // practice — prefix matching keeps this correct regardless.
          const facePrefix = `InstanceFace_${activeInstance}_${node.id}_`
          const edgePrefix = `InstanceEdge_${activeInstance}_${node.id}_`
          for (const child of activeInstanceGroup.children) {
            if (child.name.startsWith(facePrefix) || child.name.startsWith(edgePrefix)) {
              box.expandByObject(child)
            }
          }
        } else {
          const objGroup = this.objectsGroup?.getObjectByName(`Object_${node.id}`)
          if (objGroup !== undefined) box.expandByObject(objGroup)
        }
      }
    }
    if (box.isEmpty()) return null
    return box
  }

  /** Grow `box` by a component as it stands: every vertex of its meshes
   *  through its placement (a turned mesh's local box would be loose), and
   *  the lines drawn inside it, which its group does not hold. */
  private _expandByInstance(box: THREE.Box3, id: bigint): void {
    const group = this.instanceGroupGetter !== null ? this.instanceGroupGetter(id) : null
    if (group !== null) box.expandByObject(group, true)
    // Optional for older test doubles, as in `objectBounds.ts`.
    const lines = (this.wasmScene as Partial<Pick<WasmScene, 'instance_sketch_bounds'>>).instance_sketch_bounds?.(id)
    if (lines !== undefined && lines.length === 6) {
      box.expandByPoint(new THREE.Vector3(lines[0], lines[1], lines[2]))
      box.expandByPoint(new THREE.Vector3(lines[3], lines[4], lines[5]))
    }
  }

  /** The part of `nodes` a scale will change: what `leaveBehind` lets
   *  through at the grab, asked quietly. All of them when everything is
   *  locked, so there is still a gizmo to click. */
  private _affected(nodes: NodeRef[]): NodeRef[] {
    const outcome = gateSelection(this.wasmScene, nodes, { descendants: true })
    return outcome.kind === 'refused' ? nodes : outcome.go
  }

  /** (Re)compute the box + grips for `nodes` and redraw the idle gizmo. */
  private _showGizmo(nodes: NodeRef[]): void {
    this._hideGizmo()
    // The old box's grips are gone; the new box's grip under the cursor, if
    // any, lights below. A drag's pair is the drag's own (its grip and
    // pivot), so it stays.
    this.hotGrip = null
    if (this.stage.kind === 'idle') this._hideHotMarkers()
    const affected = this._affected(nodes)
    this.frame = faceFrame(this.wasmScene, affected)
    const box = this._selectionBox(affected, this.frame)
    if (box !== null && this.frame !== null) {
      // A face frame holds drawing only: flat, to the last bit of rounding.
      box.max.z = box.min.z
    }
    if (box === null) {
      this._gizmoCenter = null
      this._gizmoMin = null
      this._gizmoMax = null
      this.gizmoGrips = null
      return
    }
    const min: Vec3 = [box.min.x, box.min.y, box.min.z]
    const max: Vec3 = [box.max.x, box.max.y, box.max.z]
    this._gizmoMin = min
    this._gizmoMax = max
    this._gizmoCenter = [(min[0] + max[0]) / 2, (min[1] + max[1]) / 2, (min[2] + max[2]) / 2]
    this.gizmoGrips = gripsFromBox(min, max, INCLUDE_EDGE_GRIPS)
    this._drawGizmo(min, max, this.gizmoGrips)
    if (this.stage.kind === 'idle' && this.lastRay !== null) this._updateHotGrip(this.lastRay)
  }

  private _drawGizmo(min: Vec3, max: Vec3, grips: Grip[]): void {
    const group = new THREE.Group()
    group.name = 'ScaleGizmo'

    const box3 = new THREE.Box3(
      new THREE.Vector3(min[0], min[1], min[2]),
      new THREE.Vector3(max[0], max[1], max[2]),
    )
    const outline = new THREE.Box3Helper(box3, GIZMO_OUTLINE_COLOR)
    const outlineMat = outline.material as THREE.LineBasicMaterial
    outlineMat.depthTest = false
    outlineMat.transparent = true
    outlineMat.opacity = GIZMO_OUTLINE_OPACITY
    const turn = this._turn(this.frame)
    if (turn === null) group.add(outline)
    else {
      // A box helper stays square to its parent, so the parent is turned.
      const turned = new THREE.Group()
      turned.quaternion.copy(turn)
      turned.add(outline)
      group.add(turned)
    }

    // Grips are drawn as a UNIT cube (local half-extent 1); `updateGripScale`
    // sets each mesh's `.scale` per frame so its WORLD half-size keeps its
    // on-screen size constant (see that method's doc). Start at a small
    // placeholder — corrected on the very next render tick, same convention
    // as ProtractorTool/SliceTool's disk placeholder.
    const geo = new THREE.BoxGeometry(2, 2, 2)
    const axisColors = axisColorsForTheme(getResolvedTheme())
    const meshes: THREE.Mesh[] = []
    for (const grip of grips) {
      // The axis colors name world axes; a face frame has none of them.
      const color = this.frame === null ? gripColor(grip, axisColors) : GIZMO_CORNER_COLOR
      // Always-on-top, like the outline: a grip that's grabbable needs to
      // stay visible and clickable even when it sits behind or on the
      // selection's own surface. Depth-testing was reconsidered now that
      // grips are tiny (constant few px) rather than up to 15 cm blocks, but
      // always-on-top is also the conventional behavior for a manipulator
      // handle (SketchUp/Blender/Fusion all keep transform handles visible
      // through geometry) — and enabling depth test risks real z-fighting
      // flicker where a face grip sits exactly on a flat face it shares a
      // depth value with. Small + always-visible beats large + on-top.
      const mat = new THREE.MeshBasicMaterial({ color, depthTest: false })
      const mesh = new THREE.Mesh(geo, mat)
      mesh.position.set(...toWorld(this.frame, grip.pos))
      if (turn !== null) mesh.quaternion.copy(turn)
      mesh.scale.setScalar(FALLBACK_GRIP_HALF_M)
      group.add(mesh)
      meshes.push(mesh)
    }

    this.preview.add(group)
    this.gizmoGroup = group
    this.gizmoGripMeshes = meshes
  }

  /** The rotation that stands a marker in `frame`, or null for the world's. */
  private _turn(frame: ScaleFrame | null): THREE.Quaternion | null {
    if (frame === null) return null
    const [u, v, n] = frame.map((a) => new THREE.Vector3(...a))
    return new THREE.Quaternion().setFromRotationMatrix(new THREE.Matrix4().makeBasis(u, v, n))
  }

  private _hideGizmo(): void {
    if (this.gizmoGroup === null) return
    this.gizmoGroup.traverse((child) => {
      if (child instanceof THREE.Mesh || child instanceof THREE.LineSegments) {
        child.geometry.dispose()
        const m = child.material
        if (Array.isArray(m)) m.forEach((mm) => mm.dispose())
        else if (m instanceof THREE.Material) m.dispose()
      }
    })
    this.preview.remove(this.gizmoGroup)
    this.gizmoGroup = null
    this.gizmoGripMeshes = null
  }

  /**
   * Keep every grip marker a small, CONSTANT on-screen size regardless of
   * camera distance or model scale — called once per frame by the Viewport
   * render loop, BEFORE `renderer.render()` (feature-detected via
   * `'updateGripScale' in tool`, the same mechanism RotateTool/
   * ProtractorTool/SliceTool use for their own screen-constant widgets —
   * see `RotateTool.updateDiskScale`). Deliberately NOT a per-mesh
   * `THREE.Object3D.onBeforeRender` hook: that fires too late in three's
   * pipeline (`matrixWorld` is already finalized for the frame from the
   * scene's `updateMatrixWorld()` pass that runs at the START of
   * `renderer.render()`, before per-object callbacks), so a scale set there
   * wouldn't take visual effect until the NEXT frame. Calling this before
   * `renderer.render()` — like `updateDiskScale` already does — means the
   * scene's own `updateMatrixWorld()` picks up the fresh scale with no lag.
   *
   * Each grip's local geometry is a unit cube (half-extent 1); its world
   * half-extent is set to `GRIP_SCREEN_PX` pixels' worth of world space AT
   * ITS OWN DISTANCE from the camera via `screenConstantWorldHalfFromWorldPerPixel`
   * (`viewport/math.ts`), fed a `worldPerPixel` callback derived from the
   * active `CameraRig` — projection-agnostic (docs/design/camera.md §1):
   * `dist` is the Euclidean camera→grip distance, not view-space depth, so a
   * grip off the view axis by angle θ renders ≈1/cosθ oversized under
   * perspective (~8% worst case at 45° fov; exactly on-axis under parallel,
   * where apparent size doesn't depend on distance at all) — a deliberate
   * approximation, exact on-axis, and self-consistent with
   * `_pickToleranceAt` (render and pick share it, so grips feel exactly as
   * big as they look). Every grip ends up (near) the same apparent size on
   * screen no matter how far it is from the camera or how big the
   * selection's box is. No-op when the gizmo isn't showing. A former
   * `instanceof PerspectiveCamera` guard here silently hid every grip under
   * parallel projection — exactly the bug design closes.
   * RotateTool/ProtractorTool/SliceTool/SectionPlaneTool's single-disk
   * widgets share this same helper.
   */
  updateGripScale(camera: THREE.Camera, worldPerPixel: (dist: number) => number): void {
    // Kept even with no gizmo up, so the first click on a gizmo revealed
    // later already picks at the size it renders.
    this._pickWorldPerPixel = worldPerPixel
    this.endOn.updateScale(camera, worldPerPixel)
    this.heldCue.updateScale(camera, worldPerPixel)
    if (this.gizmoGripMeshes === null && this.hotMeshes === null) return
    const fit = (mesh: THREE.Mesh, factor: number): void => {
      const dist = camera.position.distanceTo(mesh.position)
      const half = screenConstantWorldHalfFromWorldPerPixel(GRIP_SCREEN_PX, worldPerPixel(dist), MIN_GRIP_WORLD_HALF)
      mesh.scale.setScalar(half * factor)
    }
    for (const mesh of this.gizmoGripMeshes ?? []) fit(mesh, 1)
    for (const mesh of this.hotMeshes ?? []) fit(mesh, GRIP_HOT_SCALE)
    this.hotLine?.fitDash(camera, worldPerPixel)
  }

  /** Idle with a selection: does a click at `ray` miss every grip? Draws
   * the gizmo first if a cancel cleared it, so its grips can be tested. */
  private _offGrips(ray: Ray): boolean {
    if (this.gizmoGroup === null) this._showGizmo(this.selection)
    return this.gizmoGrips === null || this._pickGrip(localRay(this.frame, ray), this.gizmoGrips) === null
  }

  /** Idle: pick the grip under `ray` (the click's own `_pickGrip`, so what
   * lights is what a click grabs) and redraw the hot pair. */
  private _updateHotGrip(ray: Ray): void {
    this.hotGrip = this.stage.kind === 'idle' && this.gizmoGroup !== null && this.gizmoGrips !== null
      ? this._pickGrip(localRay(this.frame, ray), this.gizmoGrips)
      : null
    this._refreshHotMarkers()
  }

  /** Place the hot pair: idle, the hovered grip and the point it scales
   * about (its opposite, or the box center with Ctrl's toggle); dragging,
   * the grabbed grip where the scale carries it and the drag's pivot.
   * Hidden when neither applies. */
  private _refreshHotMarkers(): void {
    let grip: Vec3 | null = null
    let anchor: Vec3 | null = null
    if (this.stage.kind === 'dragging') {
      anchor = this._pivot()
      const f = this._currentFactors()
      // A zero factor skips the frame, as the drag preview does: the pair
      // stays where it last was.
      if (f === null) return
      const g = this.stage.grab
      grip = [
        anchor[0] + (g[0] - anchor[0]) * f[0],
        anchor[1] + (g[1] - anchor[1]) * f[1],
        anchor[2] + (g[2] - anchor[2]) * f[2],
      ]
    } else if (this.hotGrip !== null && this._gizmoCenter !== null) {
      grip = this.hotGrip.pos
      anchor = this.anchorAtCenter ? this._gizmoCenter : this.hotGrip.opposite
    }
    if (grip === null || anchor === null) {
      this._hideHotMarkers()
      return
    }
    const frame = this.stage.kind === 'dragging' ? this.stage.frame : this.frame
    const from = toWorld(frame, grip)
    const to = toWorld(frame, anchor)
    const turn = this._turn(frame)
    const [gripMesh, anchorMesh] = this._ensureHotMarkers()
    gripMesh.position.set(...from)
    anchorMesh.position.set(...to)
    for (const mesh of [gripMesh, anchorMesh]) mesh.quaternion.copy(turn ?? new THREE.Quaternion())
    this.hotLine?.set(from, to)
  }

  /** The hot pair's meshes, (re)built when missing — `clearPreview` (cancel,
   * commit) disposes and detaches everything in the preview group. */
  private _ensureHotMarkers(): [THREE.Mesh, THREE.Mesh] {
    if (this.hotMeshes !== null && this.hotGroup !== null && this.hotGroup.parent === this.preview) {
      return this.hotMeshes
    }
    const group = new THREE.Group()
    group.name = 'ScaleHotGrips'
    // A unit cube scaled per frame by `updateGripScale`, as the grips are.
    const geo = new THREE.BoxGeometry(2, 2, 2)
    const outlineGeo = new THREE.EdgesGeometry(geo)
    const make = (): THREE.Mesh => {
      const mesh = new THREE.Mesh(geo, new THREE.MeshBasicMaterial({ color: GRIP_HOT_COLOR, depthTest: false }))
      mesh.scale.setScalar(FALLBACK_GRIP_HALF_M * GRIP_HOT_SCALE)
      // Always on top: over the dashed line's ends and the plain grip it
      // sits on, its outline in the dashed line's gray over it (a child, so it
      // scales along).
      mesh.renderOrder = 2
      const outline = new THREE.LineSegments(
        outlineGeo,
        new THREE.LineBasicMaterial({ color: GRIP_HOT_INK, depthTest: false }),
      )
      outline.renderOrder = 3
      mesh.add(outline)
      group.add(mesh)
      return mesh
    }
    const meshes: [THREE.Mesh, THREE.Mesh] = [make(), make()]
    // The dashed line from grip to anchor, under the markers; endpoints and
    // dash set by `_refreshHotMarkers` and `updateGripScale`.
    // Colored against the WORLD axes, not the drawing axes: the grips sit on
    // the world-aligned box, so a world axis is what a grip pair drives.
    const line = new DashedLink(() => WORLD_DRAWING_AXES)
    line.line.renderOrder = 1
    group.add(line.line)
    this.preview.add(group)
    this.hotGroup = group
    this.hotMeshes = meshes
    this.hotLine = line
    return meshes
  }

  private _hideHotMarkers(): void {
    const group = this.hotGroup
    this.hotGroup = null
    this.hotMeshes = null
    this.hotLine = null
    if (group === null || group.parent !== this.preview) return // already cleared with the preview
    group.traverse((child) => {
      // The markers (and their outlines) share geometry; disposing it twice
      // is harmless.
      if (child instanceof THREE.Mesh || child instanceof THREE.LineSegments) {
        child.geometry.dispose()
        ;(child.material as THREE.Material).dispose()
      }
    })
    this.preview.remove(group)
  }

  /** The pick tolerance (world units) at `pos`, matching what `pos` actually
   * renders at on screen right now — reproduces `updateGripScale`'s formula
   * using the `worldPerPixel` callback it cached last tick, and `ray.origin`
   * as a stand-in for the camera position (the ray originates at the near
   * clip plane, ~1 cm from the eye — negligible next to any real grip
   * distance). Falls back to a fixed placeholder tolerance before the first
   * tick ever runs — in unit tests (jsdom never drives a real render loop),
   * and in the app only for a click within the first frame after the tool
   * is activated (`updateGripScale` caches the callback from that frame on,
   * gizmo or not). A click off the grips does not re-target or clear the
   * selection on the fallback (`onPointerDown`). */
  private _pickToleranceAt(ray: Ray, pos: Vec3): number {
    if (this._pickWorldPerPixel === null) {
      return FALLBACK_GRIP_HALF_M * GRIP_PICK_MULTIPLIER
    }
    const dx = pos[0] - ray.origin[0], dy = pos[1] - ray.origin[1], dz = pos[2] - ray.origin[2]
    const dist = Math.sqrt(dx * dx + dy * dy + dz * dz)
    const half = screenConstantWorldHalfFromWorldPerPixel(
      GRIP_SCREEN_PX,
      this._pickWorldPerPixel(dist),
      MIN_GRIP_WORLD_HALF,
    )
    return half * GRIP_PICK_MULTIPLIER
  }

  /** Nearest grip to `ray` in units of each grip's OWN pick tolerance, or
   * null when even the best is outside its tolerance. The normalization
   * matters: tolerance scales with a grip's distance from the camera (it
   * tracks the rendered on-screen size), so raw world distance is the wrong
   * nearest-metric across grips at very different depths — a near-camera grip
   * could win the raw contest yet fail its own tight tolerance while a
   * farther grip sat comfortably inside its larger one, swallowing the click.
   * Distance measured in tolerances is (up to the shared multiplier) distance
   * in screen pixels, which is the contest the user is actually playing. */
  private _pickGrip(ray: Ray, grips: Grip[]): Grip | null {
    let best: Grip | null = null
    let bestRatioSq = Infinity
    for (const grip of grips) {
      const d2 = this._distSqToRay(ray, grip.pos)
      const tol = this._pickToleranceAt(ray, grip.pos)
      const ratioSq = d2 / (tol * tol)
      if (ratioSq < bestRatioSq) {
        bestRatioSq = ratioSq
        best = grip
      }
    }
    if (best === null || bestRatioSq > 1) return null
    // Grips that share the winner's pixel tie on screen. A face grip beats an
    // edge grip there: in a view along an axis the edges in front of and
    // behind a face's center sit under its pixel, and their second axis
    // points at the camera. Then the one nearest the eye, the one a person
    // sees (the +Z grip over the -Z one in a Top view), rather than list order.
    const winner = best
    const tied = [winner, ...grips.filter((grip) => {
      if (grip === winner) return false
      const tol = this._pickToleranceAt(ray, grip.pos)
      return this._distSqToRay(ray, grip.pos) / (tol * tol) <= 1 && this._sharesPixel(ray, grip.pos, winner.pos)
    })]
    const isEdge = (g: Grip): boolean => g.axisIndex2 !== null
    const hasFace = tied.some((g) => g.axisIndex !== null && !isEdge(g))
    let pick: Grip | null = null
    for (const grip of tied) {
      if (hasFace && isEdge(grip)) continue
      if (pick === null || this._depthAlongRay(ray, grip.pos) < this._depthAlongRay(ray, pick.pos)) pick = grip
    }
    return pick
  }

  /** How far along the ray `point` lies (its depth from the ray origin). */
  private _depthAlongRay(ray: Ray, point: Vec3): number {
    const [dx, dy, dz] = ray.direction
    const dLen = Math.sqrt(dx * dx + dy * dy + dz * dz)
    if (dLen < 1e-18) return 0
    return ((point[0] - ray.origin[0]) * dx + (point[1] - ray.origin[1]) * dy + (point[2] - ray.origin[2]) * dz) / dLen
  }

  /** Whether `a` and `b` fall within one screen pixel of each other: their
   *  separation across the ray, in pixels at `b`'s depth. */
  private _sharesPixel(ray: Ray, a: Vec3, b: Vec3): boolean {
    const [dx, dy, dz] = ray.direction
    const dLenSq = dx * dx + dy * dy + dz * dz
    if (dLenSq < 1e-18) return false
    const sx = a[0] - b[0], sy = a[1] - b[1], sz = a[2] - b[2]
    const along = (sx * dx + sy * dy + sz * dz) / dLenSq
    const px = sx - along * dx, py = sy - along * dy, pz = sz - along * dz
    // One pixel's world size at `b` (the pick tolerance is half a grip
    // times the multiplier, so it divides back down when no scale has come).
    const pixel = this._pickWorldPerPixel !== null
      ? this._pickWorldPerPixel(Math.hypot(b[0] - ray.origin[0], b[1] - ray.origin[1], b[2] - ray.origin[2]))
      : this._pickToleranceAt(ray, b) / (GRIP_SCREEN_PX * 0.5 * GRIP_PICK_MULTIPLIER)
    return Math.sqrt(px * px + py * py + pz * pz) <= pixel
  }

  /** Squared perpendicular distance from `point` to the ray (clamped to the
   * ray's forward half — a grip "behind" the camera never wins). */
  private _distSqToRay(ray: Ray, point: Vec3): number {
    const [ox, oy, oz] = ray.origin
    const [dx, dy, dz] = ray.direction
    const dLenSq = dx * dx + dy * dy + dz * dz
    const wx = point[0] - ox, wy = point[1] - oy, wz = point[2] - oz
    let t = dLenSq < 1e-18 ? 0 : (wx * dx + wy * dy + wz * dz) / dLenSq
    if (t < 0) t = 0
    const cx = ox + t * dx, cy = oy + t * dy, cz = oz + t * dz
    const ex = point[0] - cx, ey = point[1] - cy, ez = point[2] - cz
    return ex * ex + ey * ey + ez * ez
  }

  // ── Private: drag math ───────────────────────────────────────────────────

  /** The world axis (0/1/2) an edge grip does NOT drive — the third of the
   * three, so its constraint plane's normal. */
  private _fixedAxis(a: 0 | 1 | 2, b: 0 | 1 | 2): 0 | 1 | 2 {
    return (3 - a - b) as 0 | 1 | 2
  }

  /**
   * The drag cursor, constrained to the grabbed grip's scale direction. The
   * Viewport's `snapConstraint` already resolves a FACE grip's snap onto its
   * axis line and filters an EDGE grip's snap onto its plane, so a real
   * (non-ground) snap is used as-is. For an edge grip in EMPTY SPACE the
   * inference falls back to a ground-plane snap (`kind === 'ground'`), which
   * is off the grip's plane — there we project the ray onto the plane
   * ourselves (the kernel's constraint plane only filters candidates, it never
   * synthesises an empty-space point). A corner grip (no constraint) takes the
   * snap. Where neither gives a point (an edge grip's plane seen edge-on, a
   * corner grip with no ground under the cursor, as in a Front view), the
   * cursor is read on the plane through the grip that faces the view. Null
   * only for a face grip without a snap: the caller holds the last cursor.
   */
  private _resolveCursor(snap: Snap | null, ray: Ray): Vec3 | null {
    if (this.stage.kind !== 'dragging') return null
    const { axisIndex, axisIndex2, frame } = this.stage
    const grab = toWorld(frame, this.stage.grab)
    const local = (p: Vec3 | null): Vec3 | null => (p === null ? null : toLocal(frame, p))
    const snapped: Vec3 | null = snap !== null ? [snap.x, snap.y, snap.z] : null
    const facing = (): Vec3 | null => rayPlaneIntersect(ray.origin, ray.direction, grab, ray.direction)
    // Face grip: the Viewport's snap is already locked to the axis.
    if (axisIndex !== null && axisIndex2 === null) return local(snapped)
    // The plane the grip drags in: an edge grip's two axes, or the face
    // itself. A corner grip in the world takes the snap.
    let normal: Vec3
    if (frame !== null) normal = frame[2]
    else if (axisIndex !== null && axisIndex2 !== null) {
      normal = [0, 0, 0]
      normal[this._fixedAxis(axisIndex, axisIndex2)] = 1
    } else return local(snapped ?? facing())
    // A genuine inference snap is constraint-plane-filtered onto the plane
    // already — use it. A ground fallback (or nothing) means empty space:
    // project the ray onto the plane instead.
    if (snap !== null && snap.kind !== 'ground') return local(snapped)
    return local(rayPlaneIntersect(ray.origin, ray.direction, grab, normal) ?? facing())
  }

  private _pivot(): Vec3 {
    if (this.stage.kind !== 'dragging') return [0, 0, 0]
    return this.anchorAtCenter ? this.stage.center : this.stage.opposite
  }

  /**
   * The per-axis drag ratio `(cursor − pivot)·e / (grab − pivot)·e` for a
   * single world axis `axis` — exactly DESIGN's `s_axis` formula. Because a
   * face and edge grip's driven axes are world-aligned and independent, each
   * driven axis reads only its own component: a face grip drives one axis, an
   * edge grip drives its two INDEPENDENTLY (SketchUp's edge grips scale their
   * two axes independently; Shift-to-lock-proportional is out of scope, as is
   * comma-separated per-axis VCB). Dragging through the
   * anchor goes negative (a mirror); see `floorScaleFactor`. `null` = the
   * cursor is exactly on the anchor (skip).
   */
  private _perAxisRatio(pivot: Vec3, grab: Vec3, cursor: Vec3, axis: 0 | 1 | 2): number | null {
    const denom = grab[axis] - pivot[axis]
    if (Math.abs(denom) < ZERO_EXTENT) return 1 // zero-extent box on this axis — no-op
    return floorScaleFactor((cursor[axis] - pivot[axis]) / denom)
  }

  /**
   * The uniform ratio a CORNER grip resolves to: one shared scalar along the
   * pivot→grab 3D diagonal, applied to all three axes, which is what keeps a
   * corner drag proportional (SketchUp's corner default). Negative past the
   * anchor (a point mirror); `null` = exactly on the anchor (skip).
   */
  private _diagonalRatio(pivot: Vec3, grab: Vec3, cursor: Vec3): number | null {
    const dx = grab[0] - pivot[0], dy = grab[1] - pivot[1], dz = grab[2] - pivot[2]
    const len = Math.sqrt(dx * dx + dy * dy + dz * dz)
    if (len < 1e-9) return 1 // degenerate (zero-extent) box — no-op
    const numer = (cursor[0] - pivot[0]) * dx + (cursor[1] - pivot[1]) * dy + (cursor[2] - pivot[2]) * dz
    return floorScaleFactor(numer / (len * len))
  }

  /** [sx,sy,sz] for driving `axisIndex`/`axisIndex2` (or all three, for a
   * corner) by ONE shared scalar `s` — the typed-entry path (a single typed
   * value drives every axis a grip owns proportionally; a corner uses it
   * uniformly). The DRAG path builds its factors per-axis instead (see
   * `_currentFactors`), so an edge grip's two axes move independently on drag
   * but proportionally on a single typed value. */
  private _factorsForScalar(axisIndex: 0 | 1 | 2 | null, axisIndex2: 0 | 1 | 2 | null, s: number): Vec3 {
    if (axisIndex === null) return [s, s, s]
    const f: Vec3 = [1, 1, 1]
    f[axisIndex] = s
    if (axisIndex2 !== null) f[axisIndex2] = s
    return f
  }

  /** Live [sx,sy,sz] for the current drag: the typed buffer wins once it
   * parses to a valid factor/dimension; otherwise the last resolved cursor
   * position drives the ratio. Face/edge grips scale each driven axis
   * INDEPENDENTLY (per-axis ratio); a corner grip scales all three by one
   * uniform diagonal ratio. `null` when a driven axis sits exactly on the
   * anchor (factor 0): the frame is skipped and the click ignored. */
  private _currentFactors(): Vec3 | null {
    if (this.stage.kind !== 'dragging') return [1, 1, 1]
    const typedFactors = this._parseTypedFactors()
    if (typedFactors !== null) return typedFactors

    const { grab, axisIndex, axisIndex2, lastCursor } = this.stage
    const pivot = this._pivot()

    if (axisIndex === null) {
      // Corner: one uniform ratio along the pivot→grab diagonal.
      const s = this._diagonalRatio(pivot, grab, lastCursor)
      return s === null ? null : [s, s, s]
    }
    // Face (one axis) or edge (two axes), each driven axis independent.
    const f: Vec3 = [1, 1, 1]
    const a = this._perAxisRatio(pivot, grab, lastCursor, axisIndex)
    if (a === null) return null
    f[axisIndex] = a
    if (axisIndex2 !== null) {
      const b = this._perAxisRatio(pivot, grab, lastCursor, axisIndex2)
      if (b === null) return null
      f[axisIndex2] = b
    }
    return f
  }

  /** A typed buffer with no length-grammar characters at all (only digits,
   * `.`, a leading `-`) is a bare FACTOR; anything else (unit letters, `'`,
   * `"`, `/`, a space) is a length — a TARGET DIMENSION. */
  private _isBareFactor(buf: string): boolean {
    return /^[-0-9.,]*$/.test(bareFactor(buf))
  }

  /** Parse `this.typed` into [sx,sy,sz], or null while it's empty/incomplete
   * (the caller falls back to the live drag ratio, or — on Enter — treats
   * null as "nothing to commit"). */
  private _parseTypedFactors(): Vec3 | null {
    if (this.stage.kind !== 'dragging' || this.typed === '') return null
    const { axisIndex, axisIndex2, boxExtent } = this.stage
    return this._factorsFor(this.typed, axisIndex, axisIndex2, boxExtent)
  }

  /** One typed value as a scalar against `extent`: a bare number is a factor,
   *  a length is a target dimension along that extent. Null when it is not a
   *  usable nonzero factor. */
  private _scalarFor(value: string, extent: number): number | null {
    if (this._isBareFactor(value)) {
      const n = parseDistance(bareFactor(value))
      return n === null ? null : typedScaleFactor(n, extent)
    }
    const meters = parseTypedLength(value, getLengthUnit())
    if (meters === null || extent < 1e-9) return null
    return typedScaleFactor(meters / extent, extent)
  }

  /** The driven axes a comma list fills, lower axis first (red before green
   *  before blue, the order the readout shows). A corner drives all three, in
   *  the order of its box's own axes. */
  private _listAxes(axisIndex: 0 | 1 | 2 | null, axisIndex2: 0 | 1 | 2 | null): (0 | 1 | 2)[] {
    if (axisIndex === null) return [0, 1, 2]
    if (axisIndex2 === null) return [axisIndex]
    return [Math.min(axisIndex, axisIndex2), Math.max(axisIndex, axisIndex2)] as (0 | 1 | 2)[]
  }

  /** Whether the comma in `buf` separates a list on this grip, or is one the
   *  grip cannot take ("24cm,24cm" on a face). Otherwise it marks a decimal,
   *  or there is none. */
  private _isList(buf: string, axisIndex: 0 | 1 | 2 | null, axisIndex2: 0 | 1 | 2 | null): boolean {
    if (!buf.includes(',')) return false
    const parts = splitEntry(buf, gripBox(axisIndex, axisIndex2), effectiveDecimalMark(), getLengthUnit())
    if (parts === null || parts.length > 1) return true
    return parseDistance(bareFactor(parts[0])) === null && parseTypedLength(parts[0], getLengthUnit()) === null
  }

  /** A comma list, one value per driven axis: each part follows the single
   *  value rules against its own axis extent. Null when the count does not
   *  match the axes or any part is unusable. */
  private _factorsForList(buf: string, axisIndex: 0 | 1 | 2 | null, axisIndex2: 0 | 1 | 2 | null, boxExtent: Vec3): Vec3 | null {
    const axes = this._listAxes(axisIndex, axisIndex2)
    const parts = splitEntry(buf, gripBox(axisIndex, axisIndex2), effectiveDecimalMark(), getLengthUnit())
    if (parts === null || parts.length !== axes.length) return null
    const f: Vec3 = [1, 1, 1]
    for (let i = 0; i < axes.length; i++) {
      const s = this._scalarFor(parts[i].trim(), boxExtent[axes[i]])
      if (s === null) return null
      f[axes[i]] = s
    }
    return f
  }

  /** Why a comma list on this grip commits nothing though it reads (a zero
   *  factor), as the toast text, or null when the buffer has no comma or is a
   *  usable list. Shown on Enter. */
  private _listRefusal(buf: string, axisIndex: 0 | 1 | 2 | null, axisIndex2: 0 | 1 | 2 | null, boxExtent: Vec3): string | null {
    if (!this._isList(buf, axisIndex, axisIndex2)) return null
    if (this._factorsForList(buf, axisIndex, axisIndex2, boxExtent) === null) {
      return t`Could not read one of those values. Type a factor such as 2, or a length such as 24cm.`
    }
    return null
  }

  /** The extent a typed target dimension divides against: a face grip's
   * single driven axis, a corner's full box diagonal, or — for an edge grip,
   * whose single typed value scales BOTH axes proportionally (a comma list
   * takes a value per axis instead, see `_factorsForList`) — the two axes' 2D diagonal, so "type 50mm"
   * on an edge grip means "make this face's diagonal 50mm". A face or corner
   * value targets the same |grab − pivot| distance its live drag already
   * measures, so typed and dragged entry agree for those. */
  private _referenceExtent(axisIndex: 0 | 1 | 2 | null, axisIndex2: 0 | 1 | 2 | null, boxExtent: Vec3): number {
    if (axisIndex === null) {
      return Math.sqrt(boxExtent[0] ** 2 + boxExtent[1] ** 2 + boxExtent[2] ** 2)
    }
    if (axisIndex2 === null) return boxExtent[axisIndex]
    return Math.sqrt(boxExtent[axisIndex] ** 2 + boxExtent[axisIndex2] ** 2)
  }

  // ── Private: preview, commit, VCB readout ──────────────────────────────

  private _renderDrag(): void {
    if (this.stage.kind !== 'dragging') return
    const factors = this._currentFactors()
    // Exactly on the anchor: keep the previous preview and readout.
    if (factors === null) return
    const { previewMesh, frame } = this.stage
    if (previewMesh !== null) {
      this._applyPreviewScale(previewMesh, frame, toWorld(frame, this._pivot()), factors)
    }
    this._judgeHeld(factors)
    if (this.typed === '') this._reportFactors(factors)
    else this._reportTyped()
    this._refreshHotMarkers()
  }

  /** The ghost of `nodes`, with a guide ghost for each carried guide. */
  private _buildPreview(nodes: NodeRef[], guides: readonly bigint[]): THREE.Object3D | null {
    const mesh = buildSelectionPreview(
      this.wasmScene,
      this.objectsGroup,
      this.instanceGroupGetter,
      nodes,
      this._activeInstance,
    )
    return withGuidePreviews(this.wasmScene, mesh, guides)
  }

  private _applyPreviewScale(mesh: THREE.Object3D, frame: ScaleFrame | null, pivot: Vec3, factors: Vec3): void {
    // Reset accumulated transform, then apply the new one
    mesh.position.set(0, 0, 0)
    mesh.rotation.set(0, 0, 0)
    mesh.scale.set(1, 1, 1)
    mesh.updateMatrix()

    const affine = this._affine(frame, factors, pivot)
    const m4 = new THREE.Matrix4()
    m4.set(
      affine[0], affine[1], affine[2], affine[3],
      affine[4], affine[5], affine[6], affine[7],
      affine[8], affine[9], affine[10], affine[11],
      0, 0, 0, 1,
    )
    mesh.applyMatrix4(m4)
  }

  private _reportFactors(factors: Vec3): void {
    if (this.stage.kind !== 'dragging') return
    const { axisIndex, axisIndex2 } = this.stage
    if (axisIndex === null) {
      this._report(`×${formatReadoutNumber(factors[0], { fractionDigits: 2 })}`)
      return
    }
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- axis letters are universal symbols, not copy
    const world = ['X', 'Y', 'Z']
    // A face's own directions have no axis letter.
    const label = this.stage.frame === null ? world.map((l) => `${l} `) : ['', '', '']
    if (axisIndex2 === null) {
      this._report(`${label[axisIndex]}×${formatReadoutNumber(factors[axisIndex], { fractionDigits: 2 })}`)
      return
    }
    // Edge grip: two independently-driven axes, so show both factors.
    this._report(
      `${label[axisIndex]}×${formatReadoutNumber(factors[axisIndex], { fractionDigits: 2 })}  ${label[axisIndex2]}×${formatReadoutNumber(factors[axisIndex2], { fractionDigits: 2 })}`,
    )
  }

  /** Text that does not read is red for that before any other reason. */
  private _reportTyped(): void {
    const text = this._typedReadoutOf(this.typed)
    const blocked = typedEntryBlocked(this.typed, this._typedBox())
    if (blocked !== undefined) this.onMeasurementCb(text, { blocked })
    else this._report(text)
  }

  /** The box of the grip in hand, or of the scale open to a retype. */
  private _typedBox(): EntryBox {
    const grip = this.stage.kind === 'dragging' ? this.stage : this.retype.spec
    return grip === null ? 'scaleFace' : gripBox(grip.axisIndex, grip.axisIndex2)
  }

  typedEntryClass(): EntryClass | null {
    return openEntryClass(this.typed, this._typedBox())
  }

  showTypedEntry(): void {
    this._reportTyped()
  }

  /** The readout of a typed buffer, as the open window shows it. */
  private _typedReadoutOf(buf: string): string {
    const grip = this.stage.kind === 'dragging' ? this.stage : this.retype.spec
    // With no grip to say otherwise (the ended window), read as on a face grip.
    const axisIndex = grip === null ? 0 : grip.axisIndex
    if (this._isList(buf, axisIndex, grip === null ? null : grip.axisIndex2)) {
      // A comma list: each part reads as its own value (a bare factor or a length).
      return buf
        .split(',')
        .map((p) => p.trim())
        .map((p) => (p === '' ? '' : this._isBareFactor(p) ? `×${shownEntry(bareFactor(p))}` : typedLengthReadout(p, getLengthUnit())))
        .join(`${valueListSeparator(effectiveDecimalMark())} `)
    }
    return this._isBareFactor(buf) ? `×${shownEntry(bareFactor(buf))}` : typedLengthReadout(buf, getLengthUnit())
  }

  /** Commit the scale from the typed VCB buffer, then reset to idle. A typed
   * buffer that doesn't yet parse to a nonzero factor/dimension (0 included) is a no-op
   * (Enter is ignored, matching Move/Rotate's incomplete-entry behavior). */
  private _commitFromTyped(): void {
    if (this.stage.kind !== 'dragging') return
    const factors = this._parseTypedFactors()
    if (factors === null) {
      const { axisIndex, axisIndex2, boxExtent } = this.stage
      this._refuseEntry(this.typed, axisIndex, axisIndex2, boxExtent)
      return
    }
    const { nodes, guides, axisIndex, axisIndex2, boxExtent, frame } = this.stage
    // Blocked, as its readout already says: Enter does nothing.
    if (this._heldAt(factors) !== null) return
    const pivot = toWorld(frame, this._pivot())

    this.stage = { kind: 'idle' }
    this.typed = ''
    this._clearCues()
    clearPreview(this.preview)
    this.onMeasurementCb('')
    this._commitAndArm({ nodes, guides, pivot, frame, factors, axisIndex, axisIndex2, boxExtent })
  }

  /** Say why `buf` commits nothing on this grip, and return true. Text
   *  holding a number that does not read turns red; a list that reads but
   *  gives no scale is toasted. */
  private _refuseEntry(buf: string, axisIndex: 0 | 1 | 2 | null, axisIndex2: 0 | 1 | 2 | null, boxExtent: Vec3): boolean {
    if (classifyEntry(buf, gripBox(axisIndex, axisIndex2), effectiveDecimalMark(), getLengthUnit()) !== 'readable') {
      if (!/\d/.test(buf)) return false
      noteTypedAttempt()
      this._reportTyped()
      return true
    }
    const refusal = this._listRefusal(buf, axisIndex, axisIndex2, boxExtent)
    if (refusal !== null) this.onToast(refusal)
    return refusal !== null
  }

  /** Commit, then open the retype window on the result. A scale that recorded
   *  nothing (an identity, or one that maps the drawing onto itself) opens
   *  nothing: a retype would undo the step before it. */
  private _commitAndArm(spec: RetypeSpec): void {
    // The commit refreshes the document: that is not another write (D36).
    this.retype.ownWrite(() => {
      const before = this.retype.mark()
      if (this._commit(spec.nodes, spec.guides, spec.pivot, spec.factors, spec.frame)) this.retype.armRecorded(spec, before)
    })
  }

  /**
   * Redo the scale just committed from a typed buffer — a bare number is a
   * factor, a length is the target dimension along the committed grip's
   * axes (`_parseTypedFactors`' rules, evaluated against the PRE-scale box
   * extent the commit measured) — through the shared window.
   */
  private _retypeFrom(buf: string): void {
    const spec = this.retype.spec
    if (spec === null || buf === '') return
    const factors = this._factorsFor(buf, spec.axisIndex, spec.axisIndex2, spec.boxExtent)
    if (factors === null) return
    // A factor of 1 (or the original dimension) asks for NO scale: retract
    // the commit outright rather than re-committing an identity — `_commit`
    // treats identity as "nothing to record", which the window's rollback
    // would otherwise misread as a refusal and redo the old scale. The
    // window stays open on the original size, holding no history step.
    if (isIdentity(factors)) {
      if (isIdentity(spec.factors)) return
      const outcome = this.retype.retract()
      if (outcome === 'stale') this._showEndedFrom(buf)
      if (outcome === 'ok') {
        this.selection = spec.nodes
        this.onCommit(spec.nodes, spec.guides)
        if (spec.nodes.length > 0) this._showGizmo(spec.nodes)
        this.retype.armHeld({ ...spec, factors: [1, 1, 1] })
        this.landedSel.landed(spec.nodes, spec.guides)
      }
      return
    }
    const redo = (hot: RetypeSpec, f: Vec3): boolean => this._commit(hot.nodes, hot.guides, hot.pivot, f, hot.frame)
    const outcome = this.retype.apply(
      (hot) => redo(hot, factors),
      // The original size needs no scale to be restored.
      (hot) => isIdentity(hot.factors) || redo(hot, hot.factors),
      (hot) => ({ ...hot, factors }),
    )
    if (outcome === 'stale') this._showEndedFrom(buf)
  }

  /** Found too late: the window is over and the typed text goes back into
   *  the red buffer (D41). Nothing is applied or toasted. */
  private _showEndedFrom(buf: string): void {
    let shown: string | null = null
    for (const ch of buf) shown = this.retype.endedKey(ch)
    this._showEnded(shown)
  }

  /** `_parseTypedFactors` over explicit grip axes and box extent instead of
   *  the live stage. */
  private _factorsFor(buf: string, axisIndex: 0 | 1 | 2 | null, axisIndex2: 0 | 1 | 2 | null, boxExtent: Vec3): Vec3 | null {
    if (this._isList(buf, axisIndex, axisIndex2)) return this._factorsForList(buf, axisIndex, axisIndex2, boxExtent)
    const s = this._scalarFor(buf, this._referenceExtent(axisIndex, axisIndex2, boxExtent))
    return s === null ? null : this._factorsForScalar(axisIndex, axisIndex2, s)
  }

  /** Scale through the kernel. A typed scale too small for it to build
   *  (`Singular`) lands on the smallest one that works instead of being
   *  refused; a drag never gets under `MIN_SCALE`, so it has no other try. */
  private _transform(nodes: NodeRef[], guides: bigint[], pivot: Vec3, factors: Vec3, frame: ScaleFrame | null): NodeRef[] {
    const run = (f: Vec3): NodeRef[] =>
      commitSelectionTransform(
        this.wasmScene,
        nodes,
        this._affine(frame, f, pivot),
        this._activeInstance,
        t({ context: 'tool', message: 'Scale' }),
        guides,
      )
    let tried = factors
    let floors = TYPED_FLOORS
    for (;;) {
      try {
        return run(tried)
      } catch (err) {
        const smallest = Math.min(...tried.map((f) => Math.abs(f)))
        floors = floors.filter((floor) => floor > smallest)
        if (floors.length === 0 || parseKernelErrorCode(err) !== 'Singular') throw err
        tried = tried.map((f) => raiseTo(f, floors[0])) as Vec3
      }
    }
  }

  /** True when a non-identity scale reached the kernel (false = identity, or
   *  refused and toasted). */
  private _commit(nodes: NodeRef[], guides: bigint[], pivot: Vec3, factors: Vec3, frame: ScaleFrame | null): boolean {
    const unchanged = isIdentity(factors)
    // A drawn shape's commit hands back the selection re-found by geometry;
    // everything else is the same node it was.
    let committed: NodeRef[] = nodes
    if (!unchanged) {
      try {
        committed = this._transform(nodes, guides, pivot, factors, frame)
      } catch (err) {
        const code = parseKernelErrorCode(err)
        const rawMsg = err instanceof Error ? err.message : String(err)
        this.onToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
        if (nodes.length > 0) this._showGizmo(nodes)
        return false
      }
    }
    this.selection = committed
    this.onCommit(committed, guides)
    // An identity scale committed nothing: no held report is its own.
    if (!unchanged) surfaceSketchTransformReports((m) => this.onToast(m))
    // Redraw the gizmo at the (possibly new) size so a follow-up grip can be
    // grabbed right away — handles stay stable through a transform (kernel
    // strong guarantee; a drawn shape is re-found above), so `committed`
    // is still valid.
    if (committed.length > 0) this._showGizmo(committed)
    this.landedSel.landed(committed, guides)
    return !unchanged
  }

}
