/**
 * ProtractorTool — SketchUp-style Protractor: measure an angle and
 * drop an **angular construction guide line** through the apex, along the
 * swept direction.
 *
 * Plane model (matches SketchUp): the protractor's measurement PLANE is
 * inferred and can be locked *before* the apex is even placed.
 *
 *   - Idle/hover phase: every pointer move (regardless of stage —
 *     `onPointerMove` always runs) computes a `candidateNormal`:
 *       - If a plane is locked (`lockedNormal`), use it.
 *       - Else if the snap is on a live world-Object face
 *         (`elementKind === 'face'` with `object`/`element` defined, and
 *         `wasmScene.face_normal` resolves), use that face's normal.
 *       - Else default to world up (0,0,1) — ground = the blue plane.
 *     A disk preview (`THREE.LineLoop`, ~48 points, world-space radius 0.4)
 *     is drawn centered at the snap point, lying in the plane ⊥ the
 *     candidate normal, colored by `axisColorForDirection` (X=red/Y=green/
 *     Z=blue) or neutral purple if off-axis. Locked disks render emphasized
 *     (full opacity + a short normal-axis tick); merely-inferred disks render
 *     lighter, so lock state is visually obvious.
 *   - Shift toggles the plane lock (ignoring keydown autorepeat): unlocked →
 *     locks to the current `candidateNormal`; locked → unlocks. Arrow keys
 *     force-lock to a drawing axis: Up/Down → Z, Right → X, Left → Y (a
 *     best-effort mapping of SketchUp's arrow-axis locking — flagged for
 *     confirmation, see report), read from the CURRENT drawing-axes frame
 *     (tool-parity §4, via `axisDir` below) rather than literal world X/Y/Z —
 *     the same conversion MoveTool/RotateTool's arrow-key locks already went
 *     through. The lock PERSISTS across stages and across
 *     a commit (back to idle, still locked) — only Escape or a Shift-toggle
 *     -off clears it.
 *
 * Gesture (3 picks, or 2 picks + typed angle), once the plane is settled:
 *   1. Click 1 — apex. `planeNormal = lockedNormal ?? candidateNormal ?? +Z`.
 *      The disk preview re-centers on the apex and keeps that orientation
 *      for the rest of the gesture.
 *   2. Click 2 — baseline (the 0° reference ray): the apex→click2 vector,
 *      projected onto the measurement plane and normalized. If that
 *      projection is ~zero (click2 sits on the plane normal through apex),
 *      the click is ignored and we stay waiting for a usable baseline.
 *   3. Move — sweep: cursor direction (apex→cursor, projected + normalized)
 *      vs. the baseline gives a signed angle about the plane normal. The
 *      live preview is a long line through the apex along the swept
 *      direction; the readout is in degrees, reported from the *snapped*
 *      direction when axis-snapped (see Axis-coloring below) so it reads an
 *      exact 90.0° rather than e.g. 89.4° while the guide is visually on-axis.
 *   4. Click 3 (or Enter with a typed angle) — commit: `add_guide_line`
 *      through the apex along the final swept (or typed) direction.
 *   5. Esc cancels the current stage AND clears the plane lock (full reset
 *      to idle, unlocked); `cancel()` does the same.
 *
 * Axis-coloring (SketchUp-style inference cue), unchanged from before: as
 * the swept DIRECTION passes within ~2° of a world axis, the preview line is
 * colored to match (X=red/Y=green/Z=blue, via `axisColorForDirection` in
 * `./axisColors`) and the direction is snapped exactly onto that axis — both
 * for the preview AND the guide a click on that snapped sweep commits. A typed
 * angle, and the displayed angle a free click commits, are never snapped.
 * This is independent of (and complements) the plane coloring: the plane disk
 * colors by its NORMAL axis, the swept line colors by its OWN direction axis.
 *
 * Explicitly OUT of scope for this slice (deferrals):
 *   - Instanced-geometry apex/hover faces: `face_normal` resolves a normal
 *     for *any* object record (including definition members), not just live
 *     world Objects — see `Document::object` vs. the stricter
 *     `is_world_object` gate `edge_endpoints` uses. So a hover/apex snapped
 *     onto instanced geometry would silently use the unrotated/unscaled
 *     definition-local normal, which can be wrong for a non-identity
 *     instance pose. The `Snap` type doesn't surface an `instance` handle to
 *     tell the two cases apart from TS, so this slice doesn't attempt to
 *     special-case it (mirrors the TapeMeasureTool deferral for parallel
 *     guides off instanced edges).
 *   - Arc rendering for the swept angle: optional polish, skipped — the
 *     straight preview line + degree readout is sufficient feedback.
 *   - A neutral reference line drawn along the baseline direction: optional
 *     polish, skipped to keep the preview to one line (matches how
 *     TapeMeasureTool keeps a single preview primitive per stage).
 *   - The exact arrow↔axis mapping (Up/Down→Z, Right→X, Left→Y) is a
 *     best-effort guess at SketchUp's convention and may need confirmation.
 *
 * Sketches on any plane (the sketch-planes design §6 bullet 2):
 * `snapConstraint()` hover-adopts a non-ground sketch under the cursor
 * (`pick_sketch` + `planeFromSketch` — the same helpers the draw tools use)
 * BEFORE the apex is placed, so the apex snap lands precisely on that
 * sketch's plane. No idle arrow-key plane lock here (unlike TapeMeasureTool)
 * — Protractor already owns all four arrows for its OWN plane lock (above),
 * a genuine conflict noted in the Phase 4 report.
 */

import { formatReadoutNumber } from '../settings/decimalMark'
import { t } from '@lingui/core/macro'
import * as THREE from 'three'
import type { Tool, Snap, OnMeasurement, BlockedEntry } from './types'
import type { Ray } from '../viewport/math'
import { displayedAngleDeg, isFreePick } from './displayedValue'
import {
  screenConstantWorldHalf,
  screenConstantWorldHalfFromWorldPerPixel,
  tanHalfFovRad,
  legacyScreenConstantToPixels,
  LEGACY_REFERENCE_FOV_DEG,
  LEGACY_REFERENCE_VIEWPORT_HEIGHT_PX,
} from '../viewport/math'
import { RetypeWindow } from './retypeWindow'
import type { Scene as WasmScene } from '../wasm/loader'
import { editNumericBuffer } from './moveInput'
import { angleReadout, isEntryKey, isNumericInputKey, noteTypedAttempt, openEntryClass, parseAngle, typedEntryBlocked, typeInto, type EntryClass } from './typedEntry'
import {
  projectOntoPlane,
  signedAngleAboutAxis,
  rotationAxisAffine,
  planeBasis,
  normalize3 as normalize,
} from './transformMath'
import { axisColorForDirection, axisColorsForTheme } from '../viewport/axisColors'
import { getResolvedTheme } from '../settings/theme'
import { planeFromSketch, SketchPickCache } from './drawPlane'
import { getDrawingAxes } from './drawingAxes'
import { watchPoint } from './anchorWatch'

export type OnGuideCreated = () => void
export type OnToast = (message: string, code?: string) => void

/** Neutral (off-axis) preview color — matches TapeMeasure's guide preview. */
const NEUTRAL_PREVIEW_COLOR = 0x9933cc
/** Half-length of the previewed angular guide line (meters). */
const GUIDE_HALF_LENGTH = 50
/** Axis-snap tolerance: ~2° either side, expressed as a cosine threshold. */
const AXIS_SNAP_TOL_DOT = Math.cos((2 * Math.PI) / 180)
/** World up, used as the default measurement-plane normal. */
const WORLD_UP: [number, number, number] = [0, 0, 1]
/**
 * Unit radius the disk ring/tick geometry is built at (local space, around
 * the group's local origin). The group itself is positioned at the disk
 * center and uniformly scaled — see `DISK_SCREEN_PX` — so the *world* radius
 * tracks camera distance instead of being fixed.
 */
const DISK_UNIT_RADIUS = 1.0
/** Sample count for the disk preview circle. */
const DISK_SEGMENTS = 48
/** Length of the locked-plane normal tick, as a fraction of the unit radius. */
const DISK_TICK_LENGTH = DISK_UNIT_RADIUS * 0.5
/**
 * Screen-constant disk radius in pixels, fed to `screenConstantWorldHalf`
 * (`viewport/math.ts`) every frame in `updateDiskScale` — replaces a former
 * `worldRadius = DISK_SCREEN_K * cameraDistance` constant (K = 0.03) that
 * baked `tan(fov/2)/viewportHeight` into a single number and so drifted
 * whenever the fov changed or the viewport was resized.
 * `legacyScreenConstantToPixels` converts that old K, evaluated at the app's
 * reference fov/viewport, into an equivalent pixel size — unchanged from
 * before at that baseline, and now ACTUALLY constant everywhere else too.
 * ~52px, noticeably larger than the 0.008 cursor cross — a comfortable
 * protractor size; tunable.
 */
const DISK_SCREEN_PX = legacyScreenConstantToPixels(0.03, LEGACY_REFERENCE_FOV_DEG, LEGACY_REFERENCE_VIEWPORT_HEIGHT_PX)

type Stage =
  | { kind: 'idle' }
  | {
      kind: 'awaiting-baseline'
      apex: [number, number, number]
      planeNormal: [number, number, number]
      /** Whether what the apex was picked on has moved or gone since. */
      apexMoved: () => boolean
    }
  | {
      kind: 'sweeping'
      apex: [number, number, number]
      planeNormal: [number, number, number]
      baselineDir: [number, number, number]
      /** Last computed signed angle (radians), for VCB sign + readout continuity. */
      lastAngle: number
      /** The last pointer move was a FREE pick off every drawing axis, so a
       *  click commits the DISPLAYED angle (displayedValue.ts). */
      quantize: boolean
      /** Last swept direction (post axis-snap if applicable) — what commit uses. */
      sweptDir: [number, number, number]
      apexMoved: () => boolean
      /** The same for the point that set the baseline. */
      baselineMoved: () => boolean
    }

export class ProtractorTool implements Tool {
  readonly name = 'Protractor'
  /** Click-drag-release works as well as click-click (Tool.dragCommits). */
  readonly dragCommits = true

  /** Live status-bar guidance for the current stage (see Tool.statusHint). */
  statusHint(): string {
    switch (this.stage.kind) {
      case 'awaiting-baseline':
        return t`Click a point to set the baseline direction.`
      case 'sweeping':
        return t`Click to drop an angular guide at the measured angle — or type exact degrees.`
      default:
        return t`Click to place the protractor's apex — on a face to measure in its plane.`
    }
  }

  private stage: Stage = { kind: 'idle' }
  /** The angle (radians) the readout showed last in a sweep. */
  private sweepReadout = 0
  /** Whether Shift is holding the sweep where it is. */
  private held = false
  private shiftDown = false

  typedEntry(): string {
    return this.typed
  }

  typedEntryClass(): EntryClass | null {
    return openEntryClass(this.typed, 'angle')
  }

  /** Report the typed angle, red when it cannot be read (ruling 6). */
  showTypedEntry(): void {
    const blocked = typedEntryBlocked(this.typed, 'angle')
    if (blocked !== undefined) this.onMeasurementCb(angleReadout(this.typed), { blocked })
    else this.onMeasurementCb(angleReadout(this.typed))
  }

  shiftLockEngaged(): boolean {
    return this.stage.kind === 'sweeping' && this.held
  }

  /** Shift holds the angle the sweep shows until released. While idle it
   *  toggles the plane lock instead (`onKey`). */
  setShiftHeld(held: boolean): void {
    const pressed = held && !this.shiftDown
    this.shiftDown = held
    if (!held) this.held = false
    else if (pressed && this.stage.kind === 'sweeping') this.held = true
  }
  private preview: THREE.Group
  private wasmScene: WasmScene
  private onGuideCreated: OnGuideCreated
  private onToast: OnToast
  private onMeasurementCb: OnMeasurement

  /** VCB buffer — raw string being typed by the user. */
  private typed: string = ''

  /** The angle just committed, kept so a typed angle can place a corrected
   *  guide right after the click until the next click, Escape or tool switch
   *  (a digit never falls through to the tool shortcuts). Retyping REPLACES the
   *  guide (`_window` takes back the tool's own last commit with its undo,
   *  then re-commits, so the pair nets one undo step). */
  private _recall: {
    apex: [number, number, number]
    planeNormal: [number, number, number]
    baselineDir: [number, number, number]
    sign: 1 | -1
  } | null = null

  /** The guide's own history entry (retypeWindow.ts); the spec is the
   *  committed guide's apex and direction. */
  private _window: RetypeWindow<{ apex: [number, number, number]; dir: [number, number, number] }>
  /** The text of the ended window's buffer, as last shown. Non-empty only in
   *  the ended state (lost-actions D39). */
  private _endedText = ''

  /** THREE.js LineSegments for the preview guide line. */
  private previewLine: THREE.LineSegments | null = null
  /** THREE.js Group for the disk preview (circle + optional lock tick). */
  private previewDisk: THREE.Group | null = null

  /** Plane normal inferred from the current hover (face under cursor, or world up). Null only before the first move. */
  private candidateNormal: [number, number, number] | null = null
  /** Locked plane normal, if the user has locked one (Shift toggle or arrow key). Persists across stages/commits. */
  private lockedNormal: [number, number, number] | null = null
  /**
   * The normal of the non-ground sketch plane most recently hover-adopted by
   * `snapConstraint()` (Blocker-1 fix, the sketch-planes design §6 bullet
   * 2): `snapConstraint()` runs BEFORE `onPointerMove` on every pointer move
   * (the Viewport resolves the snap constraint, then feeds the resulting
   * snap to the tool), so this cache lets `_resolvePlaneNormal` — called from
   * that same `onPointerMove` — use the SAME plane the apex's point snapped
   * onto, instead of falling back to WORLD_UP because a sketch hover has no
   * `elementKind === 'face'`. Refreshed every idle `snapConstraint()` call
   * (set to the resolved plane's normal, or cleared to null when nothing
   * qualifies); also cleared on any hover/gesture reset.
   */
  private _hoveredSketchNormal: [number, number, number] | null = null

  constructor(
    wasmScene: WasmScene,
    previewGroup: THREE.Group,
    onGuideCreated: OnGuideCreated,
    onToast: OnToast,
    onMeasurement: OnMeasurement = () => { /* no-op */ },
  ) {
    this.wasmScene = wasmScene
    this._window = new RetypeWindow(wasmScene)
    this.preview = previewGroup
    this.onGuideCreated = onGuideCreated
    this.onToast = onToast
    this.onMeasurementCb = onMeasurement
  }

  // ── Optional Tool interface extensions ─────────────────────────────────

  capturingInput(): boolean {
    return this.stage.kind !== 'idle'
  }

  /** Per-key refinement (see Tool.capturesKey): a live gesture owns the
   *  keyboard as ever; right after a commit only the angle-entry keys
   *  (digits and '.', then once a buffer is open also '-', Backspace and Enter) are owned, until the next click. */
  capturesKey(key: string): boolean {
    if (this.stage.kind !== 'idle') return true
    this._checkRetype()
    if (this._window.status() === 'ended') return this._window.endedCaptures(key)
    if (this._recall === null) return false
    // Empty buffer: a digit, '.' or '-' (a negative angle) opens it, so only
    // Backspace and Enter fall through to their global meanings (delete, etc.).
    // Once the retype window is open a bare '-' is captured too.
    if (this.typed === '') return /^[0-9.,-]$/.test(key)
    return key === 'Enter' || isNumericInputKey(key)
  }

  /** Escape belongs to the tool while a gesture is live or a retype buffer is open. */
  hasArmedGesture(): boolean {
    return this.capturingInput() || this.typed !== '' || this._endedText !== ''
  }

  /** Drop the post-commit retype window (and any half-typed angle). Called
   *  by the Viewport on undo, redo and delete, so a retype never places a
   *  guide against a document state that no longer matches. Leaves a live
   *  gesture alone. */
  forgetRecall(): void {
    if (this.stage.kind !== 'idle') return
    // The host calls this before `endRetype`: an open guide window ends here
    // (typed keys after it show blocked) instead of being closed quietly.
    this.endRetype()
    if (this._recall === null && this.typed === '' && this._endedText === '') return
    // A second disarm with text in the ended buffer clears the buffer too, so
    // the hidden box and the buffer agree (review D15).
    if (this._endedText !== '') this._window.close()
    this._recall = null
    this.typed = ''
    this._endedText = ''
    this.onMeasurementCb('')
  }

  /** Same hook under the name the Viewport's post-commit sweep also calls. */
  disarmRetype(): void {
    this.forgetRecall()
  }

  /** The host disarms (Undo, Redo, delete): the window ends, and typed keys
   *  after it show blocked (D38). */
  endRetype(): void {
    if (this.stage.kind !== 'idle' || !this._window.isOpen) return
    this._window.end()
    this._recall = null
    this.typed = ''
    this._endedText = ''
    this.onMeasurementCb('')
  }

  /** The document changed. A write from outside ends a gesture as Undo does:
   *  only when what it holds moved or went. A window another write made stale
   *  ends now, with no key needed, and its measurement clears (D37 b). */
  onDocumentChanged(): void {
    if (this.stage.kind !== 'idle') {
      this.onHistoryChanged()
      return
    }
    if (!this._window.check()) return
    this._recall = null
    this.typed = ''
    this._endedText = ''
    this.onMeasurementCb('')
  }

  /** Key-time staleness (D37 a): a value half typed in the open window moves
   *  into the ended buffer, so the keys already typed are not lost. */
  private _checkRetype(): void {
    if (this.stage.kind !== 'idle' || !this._window.check()) return
    this._recall = null
    const carried = this.typed
    this.typed = ''
    this._carryIntoEnded(carried)
  }

  private _carryIntoEnded(typed: string): void {
    let shown: string | null = null
    for (const ch of typed) shown = this._window.endedKey(ch)
    this._showEnded(shown)
  }

  /** Show the ended buffer in the error color; null hides the box. */
  private _showEnded(text: string | null): void {
    this._endedText = text ?? ''
    if (text === null) {
      this.onMeasurementCb('')
      return
    }
    const blocked: BlockedEntry = { code: 'RetypeEnded', reason: t`Protractor already finished. Click to start again.` }
    this.onMeasurementCb(angleReadout(text), { blocked })
  }

  /** Undo or redo mid-gesture: when what the apex or the baseline point was
   *  picked on changed or went, the gesture ends rather than work from
   *  nothing. The plane lock stays. */
  onHistoryChanged(): void {
    if (this.stage.kind === 'idle') return
    if (this.stage.apexMoved() || (this.stage.kind === 'sweeping' && this.stage.baselineMoved())) this._resetToIdle()
  }

  /** A new or loaded document replaced the Scene: rewind completely. */
  onDocumentReset(): void {
    this.cancel()
  }

  /**
   * Keep the disk preview a constant screen size regardless of camera
   * distance, fov, or viewport resize — called from the Viewport render loop
   * every frame, passing the camera's position and a `worldPerPixel` callback
   * derived from the active `CameraRig` (see `ScaleTool.updateGripScale`'s
   * doc comment for the shared derivation). Projection-agnostic
   * (docs/design/camera.md §1) — no longer guarded to `PerspectiveCamera`
   * only. No-op when no disk is currently shown.
   */
  updateDiskScale(camera: THREE.Camera, worldPerPixel: (dist: number) => number): void {
    if (this.previewDisk === null) return
    const dist = camera.position.distanceTo(this.previewDisk.position)
    const scale = screenConstantWorldHalfFromWorldPerPixel(DISK_SCREEN_PX, worldPerPixel(dist))
    this.previewDisk.scale.setScalar(scale)
  }

  /** Per-pointer-event `pick_sketch` memo — see `SketchPickCache` in drawPlane.ts. */
  private readonly _sketchPickCache = new SketchPickCache()

  /**
   * Hover-adopt a non-ground sketch's plane BEFORE the apex is placed
   * (design §6 bullet 2), so the apex snap lands precisely on it and the
   * Phase 1 'plane' fallback resolves there too. Once the apex is placed,
   * Protractor's own math already keeps the baseline/sweep analytically ON
   * `this.stage.planeNormal` via `projectOntoPlane` regardless of the raw
   * snap, so no further constraint is needed (or added) past this first
   * pick — unlike the draw tools, which commit the raw snapped point
   * verbatim and so need the constraint for the whole gesture.
   */
  snapConstraint(ray: Ray): { constraintPlane?: { point: [number, number, number]; normal: [number, number, number] } } | null {
    if (this.stage.kind !== 'idle') return null
    const handle = this._sketchPickCache.pickFor(this.wasmScene, ray)
    if (handle !== null) {
      const plane = planeFromSketch(this.wasmScene, handle)
      if (plane !== null && !plane.ground) {
        // Cache the adopted plane's normal (Blocker 1) so `_resolvePlaneNormal`
        // — invoked from the `onPointerMove` that follows this same pointer
        // event — uses the SAME plane the apex point is about to snap onto.
        this._hoveredSketchNormal = plane.normal
        return { constraintPlane: { point: plane.origin, normal: plane.normal } }
      }
    }
    this._hoveredSketchNormal = null
    return null
  }

  // ── Tool interface ──────────────────────────────────────────────────────

  onPointerMove(snap: Snap | null, _ray: Ray): void {
    if (snap === null) return

    if (this.stage.kind === 'sweeping') {
      if (this.held) {
        this._reportAngleOrTyped(this.sweepReadout)
        return
      }
      const cursor: [number, number, number] = [snap.x, snap.y, snap.z]
      const rel: [number, number, number] = [
        cursor[0] - this.stage.apex[0],
        cursor[1] - this.stage.apex[1],
        cursor[2] - this.stage.apex[2],
      ]
      const proj = projectOntoPlane(rel[0], rel[1], rel[2], ...this.stage.planeNormal)
      const cursorDir = normalize(proj)
      if (cursorDir === null) return // degenerate (cursor on the plane normal through apex) — keep last

      const angle = signedAngleAboutAxis(
        ...this.stage.planeNormal,
        ...this.stage.baselineDir,
        ...cursorDir,
      )

      const match = axisColorForDirection(
        cursorDir, AXIS_SNAP_TOL_DOT, axisColorsForTheme(getResolvedTheme()), getDrawingAxes(this.wasmScene),
      )
      const sweptDir = match !== null ? match.snapped : cursorDir
      const previewColor = match !== null ? match.color : NEUTRAL_PREVIEW_COLOR

      // Report the angle of the SNAPPED direction when axis-snapped, so the
      // readout reads an exact axis angle (e.g. 90.0°) rather than the
      // un-snapped cursor angle (e.g. 89.4°) while the line is visibly on-axis.
      const reportedAngle = match !== null
        ? signedAngleAboutAxis(
            ...this.stage.planeNormal,
            ...this.stage.baselineDir,
            ...sweptDir,
          )
        : angle

      this.stage.lastAngle = angle
      this.stage.quantize = match === null && isFreePick(snap, this.stage.apex)
      this.stage.sweptDir = sweptDir
      this._updatePreviewLine(this.stage.apex, sweptDir, previewColor)
      this.sweepReadout = reportedAngle
      this._reportAngleOrTyped(reportedAngle)
      return
    }

    // Idle / awaiting-baseline: live plane-inference preview (the disk).
    const candidate = this.lockedNormal ?? this._resolvePlaneNormal(snap)
    this.candidateNormal = candidate

    if (this.stage.kind === 'idle') {
      const center: [number, number, number] = [snap.x, snap.y, snap.z]
      const normal = this.lockedNormal ?? candidate
      this._updatePreviewDisk(center, normal, this.lockedNormal !== null)
    }
  }

  onPointerDown(snap: Snap | null, _ray: Ray): void {
    if (snap === null) return

    if (this.stage.kind === 'idle') {
      this._recall = null
      this._window.close()
      this._endedText = ''
      this.typed = ''
      this.onMeasurementCb('')
      const apex: [number, number, number] = [snap.x, snap.y, snap.z]
      const planeNormal = this.lockedNormal ?? this.candidateNormal ?? WORLD_UP
      this.stage = { kind: 'awaiting-baseline', apex, planeNormal, apexMoved: watchPoint(this.wasmScene, snap) }
      this._updatePreviewDisk(apex, planeNormal, this.lockedNormal !== null)
      return
    }

    if (this.stage.kind === 'awaiting-baseline') {
      const click2: [number, number, number] = [snap.x, snap.y, snap.z]
      const rel: [number, number, number] = [
        click2[0] - this.stage.apex[0],
        click2[1] - this.stage.apex[1],
        click2[2] - this.stage.apex[2],
      ]
      const proj = projectOntoPlane(rel[0], rel[1], rel[2], ...this.stage.planeNormal)
      const baselineDir = normalize(proj)
      if (baselineDir === null) return // ~zero projection — ignore, stay in this stage

      this.stage = {
        kind: 'sweeping',
        apex: this.stage.apex,
        planeNormal: this.stage.planeNormal,
        baselineDir,
        lastAngle: 0,
        quantize: false,
        sweptDir: baselineDir,
        apexMoved: this.stage.apexMoved,
        baselineMoved: watchPoint(this.wasmScene, snap),
      }
      this.sweepReadout = 0
      return
    }

    if (this.stage.kind === 'sweeping') {
      // A free, un-axis-snapped sweep commits the DISPLAYED angle through the
      // typed path (side from the sweep, magnitude from the readout). An
      // axis-snapped or hard-snapped sweep keeps its exact direction.
      if (this.stage.quantize) {
        const shown = displayedAngleDeg(Math.abs((this.stage.lastAngle * 180) / Math.PI))
        this._commitFromTyped(shown)
        return
      }
      const { apex, planeNormal, baselineDir, lastAngle, sweptDir } = this.stage
      this._commitGuide(apex, sweptDir)
      this._recall = { apex, planeNormal, baselineDir, sign: lastAngle < 0 ? -1 : 1 }
    }
  }

  onKey(ev: KeyboardEvent): void {
    if (ev.key === 'Escape') {
      this.cancel()
      return
    }

    // Shift toggles the plane lock — meaningful only in the idle/hover phase
    // for now (no-op while sweeping). Guard ev.repeat so keydown autorepeat
    // doesn't toggle the lock on and off repeatedly.
    if (ev.key === 'Shift') {
      if (!ev.repeat && this.stage.kind === 'idle') {
        if (this.lockedNormal === null) {
          if (this.candidateNormal !== null) this.lockedNormal = this.candidateNormal
        } else {
          this.lockedNormal = null
        }
        this._refreshIdleDiskFromLastKnown()
      }
      return
    }

    if (
      this.stage.kind === 'idle'
      && (ev.key === 'ArrowUp' || ev.key === 'ArrowDown' || ev.key === 'ArrowRight' || ev.key === 'ArrowLeft')
    ) {
      ev.preventDefault()
      if (ev.key === 'ArrowUp' || ev.key === 'ArrowDown') {
        this.lockedNormal = this.axisDir(2)
      } else if (ev.key === 'ArrowRight') {
        this.lockedNormal = this.axisDir(0)
      } else {
        this.lockedNormal = this.axisDir(1)
      }
      this._refreshIdleDiskFromLastKnown()
      return
    }

    // Ended window: typed keys show blocked, Enter does nothing (D39).
    if (this.stage.kind === 'idle') {
      this._checkRetype()
      if (this._window.status() === 'ended' && this._window.endedCaptures(ev.key)) {
        this._showEnded(this._window.endedKey(ev.key))
        return
      }
    }

    if (this.stage.kind === 'idle' && this._recall !== null && this.capturesKey(ev.key)) {
      this._retypeKey(ev)
      return
    }

    if (this.stage.kind !== 'sweeping') return

    if (ev.key === 'Enter') {
      const n = parseAngle(this.typed)
      if (n === null && this.typed !== '') {
        noteTypedAttempt()
        this.showTypedEntry()
      }
      if (n !== null) {
        this._commitFromTyped(n)
      }
      return
    }

    if (isEntryKey(this.typed, ev.key, isNumericInputKey)) {
      this.typed = typeInto(this.typed, ev.key, editNumericBuffer)
      this.showTypedEntry()
    }
  }

  /** The angle-entry keys after a commit: build the buffer, Enter places a
   *  corrected guide. An unparseable value is ignored, as mid-gesture. */
  private _retypeKey(ev: KeyboardEvent): void {
    if (ev.key === 'Enter') {
      const n = parseAngle(this.typed)
      if (n === null && this.typed !== '') {
        noteTypedAttempt()
        this.showTypedEntry()
      }
      const r = this._recall
      if (n !== null && r !== null) {
        this._retypeAngle(r, n)
      }
      return
    }
    if (isEntryKey(this.typed, ev.key, isNumericInputKey)) {
      this.typed = typeInto(this.typed, ev.key, editNumericBuffer)
      this.showTypedEntry()
    }
  }

  cancel(): void {
    this._recall = null
      this._window.close()
    this.lockedNormal = null
    this._resetToIdle()
  }

  // ── Private helpers ─────────────────────────────────────────────────────

  /**
   * Unit direction of drawing axis `axis` (0=red/X, 1=green/Y, 2=blue/Z) in
   * the CURRENT frame (tool-parity design §4 — movable drawing axes). Reads
   * the kernel's live frame every call (cheap — a handful of float reads
   * through `getDrawingAxes`) rather than caching it, mirroring
   * `MoveTool`/`RotateTool`'s identical `axisDir` helper. Replaces the old
   * world-constant `[0,0,1]`/`[1,0,0]`/`[0,1,0]` literals the arrow-key lock
   * used to assign directly.
   */
  private axisDir(axis: 0 | 1 | 2): [number, number, number] {
    const f = getDrawingAxes(this.wasmScene)
    return axis === 0 ? f.x : axis === 1 ? f.y : f.z
  }

  /**
   * Resolve the candidate measurement-plane normal for a hover/apex snap, in
   * priority order (Blocker 1 fix — `lockedNormal` is handled by callers,
   * above this):
   *   1. The world-Object face normal under the snap, if resolvable.
   *   2. The hovered non-ground sketch plane most recently adopted by
   *      `snapConstraint()` (`_hoveredSketchNormal`) — so a hovered SKETCH
   *      (which has no `elementKind === 'face'`) still resolves to the plane
   *      its point actually snapped onto, instead of falling through to
   *      world up.
   *   3. World up.
   */
  private _resolvePlaneNormal(snap: Snap): [number, number, number] {
    if (snap.elementKind === 'face' && snap.object !== undefined && snap.element !== undefined) {
      try {
        const n = this.wasmScene.face_normal(snap.object, snap.element)
        const normal = normalize([n[0], n[1], n[2]])
        if (normal !== null) return normal
      } catch {
        // Not a live world-Object face (e.g. instanced geometry) — fall through.
      }
    }
    if (this._hoveredSketchNormal !== null) return this._hoveredSketchNormal
    return WORLD_UP
  }

  /**
   * Commit the angular guide: a line through `apex` along `dir`.
   */
  private _commitGuide(apex: [number, number, number], dir: [number, number, number]): boolean {
    // The commit refreshes the document: that is not another write (D36).
    return this._window.ownWrite(() => {
      const genBefore = this.wasmScene.history_generation()
      const ok = this._addGuide(apex, dir)
      this._resetToIdle()
      if (ok) this._window.armFrom({ apex, dir }, genBefore)
      return ok
    })
  }

  /** Lay one guide line down; false (after a toast) when the kernel refused. */
  private _addGuide(apex: [number, number, number], dir: [number, number, number]): boolean {
    try {
      this.wasmScene.add_guide_line(apex[0], apex[1], apex[2], dir[0], dir[1], dir[2])
      this.onGuideCreated()
      return true
    } catch (err) {
      const raw = err instanceof Error ? err.message : String(err)
      this.onToast(t`Couldn't create guide line: ${raw}`)
      return false
    }
  }

  /**
   * Commit an exact typed angle (Enter in the VCB): rotate the baseline
   * direction about the plane normal by the typed degrees, signed in the
   * direction of the last live swept angle (default positive/CCW if none
   * was ever swept — i.e. the cursor never left the baseline). The angle is
   * taken exactly: the axis snap belongs to the sweep, never to a number
   * ("89" is not 90).
   */
  private _commitFromTyped(typedDeg: number): void {
    if (this.stage.kind !== 'sweeping') return
    const { apex, planeNormal, baselineDir, lastAngle } = this.stage

    const sign = lastAngle < 0 ? -1 : 1
    this._placeAngle(apex, planeNormal, baselineDir, sign, typedDeg)
    this._recall = { apex, planeNormal, baselineDir, sign }
  }

  private _placeAngle(
    apex: [number, number, number],
    planeNormal: [number, number, number],
    baselineDir: [number, number, number],
    sign: 1 | -1,
    typedDeg: number,
  ): void {
    this._commitGuide(apex, this._angleDir(planeNormal, baselineDir, sign, typedDeg))
  }

  /** Replace the guide just committed with one at `typedDeg`: the window
   *  takes back the tool's own last history entry, then re-commits. */
  private _retypeAngle(
    r: { apex: [number, number, number]; planeNormal: [number, number, number]; baselineDir: [number, number, number]; sign: 1 | -1 },
    typedDeg: number,
  ): void {
    const dir = this._angleDir(r.planeNormal, r.baselineDir, r.sign, typedDeg)
    const typedText = this.typed
    this.typed = ''
    const outcome = this._window.apply(
      (hot) => this._addGuide(hot.apex, dir),
      (hot) => this._addGuide(hot.apex, hot.dir),
      (hot) => ({ ...hot, dir }),
    )
    if (outcome === 'stale') {
      // Found too late: the window is over and the text goes back (D41).
      this._recall = null
      this._carryIntoEnded(typedText)
    } else if (outcome === 'failed') {
      // The typed angle was refused (the old guide is back); don't show it.
      this.onMeasurementCb('')
    } else if (outcome === 'closed') {
      this._commitGuide(r.apex, dir)
    }
  }

  private _angleDir(
    planeNormal: [number, number, number],
    baselineDir: [number, number, number],
    sign: 1 | -1,
    typedDeg: number,
  ): [number, number, number] {
    const thetaRad = ((typedDeg * sign) * Math.PI) / 180

    const affine = rotationAxisAffine(planeNormal[0], planeNormal[1], planeNormal[2], thetaRad)
    const [m00, m01, m02, , m10, m11, m12, , m20, m21, m22] = affine
    const [bx, by, bz] = baselineDir
    const rotated: [number, number, number] = [
      m00 * bx + m01 * by + m02 * bz,
      m10 * bx + m11 * by + m12 * bz,
      m20 * bx + m21 * by + m22 * bz,
    ]
    return normalize(rotated) ?? baselineDir
  }

  /**
   * Reset to idle, but DO NOT clear `lockedNormal` — the lock persists
   * across a commit/cancel-of-stage, SketchUp-style. Only `cancel()` (Esc /
   * explicit tool reset) and the Shift-toggle-off clear it.
   */
  private _resetToIdle(): void {
    this.stage = { kind: 'idle' }
    this.held = false
    this.shiftDown = false
    this.typed = ''
    this._endedText = ''
    this._clearPreviewLine()
    this._clearPreviewDisk()
    this.candidateNormal = null
    this._hoveredSketchNormal = null
    this.onMeasurementCb('')
  }

  private _reportAngleOrTyped(angleRad: number): void {
    if (this.typed !== '') {
      this.showTypedEntry()
      return
    }
    const deg = (angleRad * 180) / Math.PI
    this.onMeasurementCb(`${formatReadoutNumber(deg, { fractionDigits: 1 })}°`)
  }

  /**
   * Re-draw the idle disk preview after a lock-state change (Shift/arrow)
   * that didn't come with a fresh pointer move. Uses the last-known
   * candidate normal (or the just-set lock) and the disk's last center —
   * cheapest correct option is to just re-center on the current disk
   * position if we have one; if no disk has been drawn yet (no move event
   * has landed), there's nothing to redraw until the next move.
   */
  private _refreshIdleDiskFromLastKnown(): void {
    if (this.stage.kind !== 'idle' || this.previewDisk === null) return
    const center = this.previewDisk.position.toArray() as [number, number, number]
    const normal = this.lockedNormal ?? this.candidateNormal ?? WORLD_UP
    this._updatePreviewDisk(center, normal, this.lockedNormal !== null)
  }

  /**
   * Rebuild the preview line: a long line through `origin` along `dir`,
   * colored `color`. Removes the previous preview (if any) first.
   */
  private _updatePreviewLine(
    origin: [number, number, number],
    dir: [number, number, number],
    color: number,
  ): void {
    this._clearPreviewLine()

    const nx = dir[0] * GUIDE_HALF_LENGTH
    const ny = dir[1] * GUIDE_HALF_LENGTH
    const nz = dir[2] * GUIDE_HALF_LENGTH
    const pts = new Float32Array([
      origin[0] - nx, origin[1] - ny, origin[2] - nz,
      origin[0] + nx, origin[1] + ny, origin[2] + nz,
    ])

    const geo = new THREE.BufferGeometry()
    geo.setAttribute('position', new THREE.BufferAttribute(pts, 3))
    const mat = new THREE.LineBasicMaterial({ color, depthTest: false })
    const line = new THREE.LineSegments(geo, mat)
    this.preview.add(line)
    this.previewLine = line
  }

  private _clearPreviewLine(): void {
    if (this.previewLine === null) return
    this.previewLine.geometry.dispose()
    if (this.previewLine.material instanceof THREE.Material) {
      this.previewLine.material.dispose()
    }
    this.preview.remove(this.previewLine)
    this.previewLine = null
  }

  /**
   * Rebuild the disk preview: a circle (LineLoop) centered at `center`,
   * lying in the plane ⊥ `normal`, colored by `normal`'s axis (or neutral
   * purple off-axis). When `locked` is true, render at full opacity and add
   * a short tick along the normal so the lock is visually obvious; when
   * merely inferred, render at reduced opacity with no tick.
   */
  private _updatePreviewDisk(
    center: [number, number, number],
    normal: [number, number, number],
    locked: boolean,
  ): void {
    this._clearPreviewDisk()

    const unitNormal = normalize(normal) ?? WORLD_UP
    const { u, v } = planeBasis(unitNormal)

    const match = axisColorForDirection(
      unitNormal, AXIS_SNAP_TOL_DOT, axisColorsForTheme(getResolvedTheme()), getDrawingAxes(this.wasmScene),
    )
    const color = match !== null ? match.color : NEUTRAL_PREVIEW_COLOR

    const ringPts = new Float32Array(DISK_SEGMENTS * 3)
    for (let i = 0; i < DISK_SEGMENTS; i++) {
      const theta = (i / DISK_SEGMENTS) * Math.PI * 2
      const c = Math.cos(theta), s = Math.sin(theta)
      ringPts[i * 3 + 0] = DISK_UNIT_RADIUS * (c * u[0] + s * v[0])
      ringPts[i * 3 + 1] = DISK_UNIT_RADIUS * (c * u[1] + s * v[1])
      ringPts[i * 3 + 2] = DISK_UNIT_RADIUS * (c * u[2] + s * v[2])
    }
    const ringGeo = new THREE.BufferGeometry()
    ringGeo.setAttribute('position', new THREE.BufferAttribute(ringPts, 3))
    const ringMat = new THREE.LineBasicMaterial({
      color,
      depthTest: false,
      transparent: !locked,
      opacity: locked ? 1 : 0.45,
    })
    const ring = new THREE.LineLoop(ringGeo, ringMat)

    const group = new THREE.Group()
    group.position.set(center[0], center[1], center[2])
    // Placeholder scale — updateDiskScale() will correct it next render frame
    // (mirrors CueLayer's marker fallback: avoids a one-frame flash at the
    // unit radius before the render loop refines it to the screen-constant
    // size). ~4 m fallback distance, at the reference fov/viewport.
    group.scale.setScalar(
      screenConstantWorldHalf(DISK_SCREEN_PX, 4, tanHalfFovRad(LEGACY_REFERENCE_FOV_DEG), LEGACY_REFERENCE_VIEWPORT_HEIGHT_PX),
    )
    group.add(ring)

    if (locked) {
      const tickPts = new Float32Array([
        0, 0, 0,
        unitNormal[0] * DISK_TICK_LENGTH,
        unitNormal[1] * DISK_TICK_LENGTH,
        unitNormal[2] * DISK_TICK_LENGTH,
      ])
      const tickGeo = new THREE.BufferGeometry()
      tickGeo.setAttribute('position', new THREE.BufferAttribute(tickPts, 3))
      const tickMat = new THREE.LineBasicMaterial({ color, depthTest: false })
      const tick = new THREE.LineSegments(tickGeo, tickMat)
      group.add(tick)
    }

    this.preview.add(group)
    this.previewDisk = group
  }

  private _clearPreviewDisk(): void {
    if (this.previewDisk === null) return
    for (const child of this.previewDisk.children) {
      if (child instanceof THREE.LineLoop || child instanceof THREE.LineSegments) {
        child.geometry.dispose()
        if (child.material instanceof THREE.Material) {
          child.material.dispose()
        }
      }
    }
    this.preview.remove(this.previewDisk)
    this.previewDisk = null
  }
}
