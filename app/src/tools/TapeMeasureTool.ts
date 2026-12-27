/**
 * TapeMeasureTool — SketchUp-style Tape Measure, scoped to what the
 * current kernel/UI support: live distance readout, parallel construction
 * guide lines (from an existing edge), and standalone guide points.
 *
 * Gesture:
 *   1. First click:
 *      - On an edge (snap.elementKind === 'edge' for a live world Object,
 *        or 'sketch-edge' for a committed sketch line) → PARALLEL-GUIDE
 *        mode. Remembers the edge's two endpoints (via
 *        `wasmScene.edge_endpoints` / `sketch_edge_endpoints`) and the
 *        picked point on it.
 *      - On the line where two Objects' faces meet ('on-intersection-line'
 *        snaps, which carry the line's two ends in `Snap.meetingLine`) →
 *        the same PARALLEL-GUIDE mode: no edge is stored, but the ends give
 *        the direction. Its midpoint and ends are point snaps and measure.
 *      - On a world axis or an existing guide line ('on-axis'/'on-guide'
 *        snaps, which carry the analytic line's direction) → the same
 *        PARALLEL-GUIDE mode, sourced from the infinite analytic line.
 *      - On an edge crossing ('intersection' snap — the point where two
 *        edges pass through each other, or where an edge passes through a
 *        face: `piercesFace`) → MEASURE mode from the crossing, though the
 *        snap carries the first edge's provenance: the crossing is a
 *        point, and which edge it would offset is a coin toss.
 *      - Anywhere else → MEASURE mode. Remembers the picked point as P0.
 *   2. Pointer move previews:
 *      - Parallel mode, no resolved offset plane (`_resolveOffsetPlane`
 *        returns null — the common case): a dashed guide line through
 *        (edgePoint + offset) along the edge direction, where `offset` is
 *        the component of (cursor − edgePoint) perpendicular to the edge
 *        direction (so dragging the cursor off the edge "pulls" the guide
 *        sideways, as in SketchUp).
 *      - Parallel mode WITH a resolved offset plane (WP-4 — a mid-gesture
 *        arrow-key axis lock, a frozen sketch/idle-lock plane, or the face
 *        anchored at the gesture's first click, LIVE-tracked — engaged only
 *        while the cursor ray is still over that same face, released the
 *        instant it isn't): the guide instead offsets along that plane's
 *        in-plane direction `u`, via `signedOffsetAlong` — see
 *        `_resolveOffsetPlane`'s doc for the full precedence, and `onKey`
 *        for the arrow-key lock itself.
 *      - Measure mode: a dashed segment from P0 to the cursor, with a live
 *        `formatLength` readout via the measurement callback.
 *   3. Second click commits:
 *      - Parallel mode → `add_guide_line(origin, direction)`.
 *      - Measure mode, cursor on real geometry → just finalizes the readout
 *        (SketchUp does the same: measuring between two existing points
 *        doesn't drop a guide).
 *      - Measure mode, cursor in empty space → `add_guide_point(p1)` PLUS
 *        (tape-measure-rework WP-7 item 3) `add_guide_line(p0, direction)`
 *        when `p1 − p0` is non-degenerate — SketchUp drops both the guide
 *        POINT at the second click and the infinite guide LINE through the
 *        two measured points.
 *      - Either commit above is skipped entirely — but the readout still
 *        completes — while Ctrl/Cmd is held (tape-measure-rework WP-7
 *        item 1, `createGuides`/`setGuideCreationSuppressed`): SketchUp's
 *        measure-WITHOUT-a-guide mode.
 *   4. VCB numeric entry (typed digits while a stage is active) commits an
 *      exact typed distance along the current direction, mirroring MoveTool.
 *   5. Esc cancels the current stage; `cancel()` clears all preview state.
 *   6. Shift held mid-gesture (tape-measure-rework WP-7 item 2,
 *      `setShiftHeld`/`_tryShiftLatch`) latches an axis lock — `offsetLock`
 *      in `parallel`, `lockAxis` in `measure` — to whichever drawing axis
 *      the gesture is currently closest to; releasing Shift releases that
 *      lock again (an explicit arrow-set lock is left alone by both). Mirrors
 *      `MoveTool.setShiftHeld`, with an added "latch pending" retry for a
 *      genuinely degenerate direction at the moment Shift is pressed.
 *
 * Sketches on any plane (the sketch-planes design §6 bullet 2): if the
 * FIRST pick of a gesture hovers a committed sketch whose plane is
 * non-ground (`pick_sketch` + `planeFromSketch` — the same helpers the draw
 * tools use), OR an idle arrow-key plane lock is active, the gesture freezes
 * that plane (`_gesturePlane`) and `snapConstraint()` returns it for the
 * REST of the gesture — so a guide/measurement started on a tilted sketch
 * stays in that sketch's plane instead of resolving to the ground fallback
 * and refusing (rule 4). The idle lock uses the same `nextIdlePlaneLock`
 * (arrow keys) as the draw tools — TapeMeasure doesn't otherwise use arrow
 * keys, so it drops in with no conflict (unlike Protractor, which already
 * owns all four arrows for its own plane lock — see ProtractorTool.ts).
 * In PARALLEL-guide mode specifically (tape-measure-rework WP-4), a frozen
 * `_gesturePlane` that DISAGREES with the picked edge (from `_tryResolveEdge`)
 * is no longer simply dropped: `_resolveOffsetPlane` DERIVES the nearest
 * edge-containing plane from it instead (`offsetPlaneNormal` — `_gesturePlane`'s
 * normal projected into the plane perpendicular to the edge direction), only
 * falling back to the legacy unconstrained offset when that derivation itself
 * degenerates (the frozen normal runs exactly along the edge). The same
 * resolver also honors a mid-gesture arrow-key axis lock (`offsetLock`) and,
 * absent either, the face anchored at the gesture's first click — but ONLY
 * for as long as the LIVE cursor ray keeps landing on that SAME face (same
 * object/face/instance handles); the moment it doesn't, this case releases
 * back to the free 2-D offset (case 4) rather than re-adopting whatever
 * different face happens to be under the cursor, or staying frozen to the
 * first face regardless of where the cursor wanders (the fixed-first-click-
 * ray bug this replaces) — see `_resolveOffsetPlane`'s doc for the full
 * precedence.
 *
 * MEASURE mode gets its own inference machinery (tape-measure-rework WP-5):
 * `snapConstraint()` reports `anchor: p0` once a measure gesture has started
 * (unless `lockAxis` is held — see below), turning on the kernel's soft
 * 5°-cone `SnapKind::OnAxis` inference (`SOFT_AXIS_APERTURE_DEG` in
 * crates/inference/src/lib.rs) — a from-point measurement gets a
 * strong-but-overridable pull toward the three principal drawing axes,
 * ranking below a deliberate on-guide snap but above plain on-edge/on-face.
 * A mid-gesture arrow key additionally hard-locks the distance to a drawing
 * axis (`lockAxis`) — but, unlike MoveTool's own `SnapLock::Axis` contract,
 * this stays entirely TS-side (`_measurePoint`, a later fix on this branch):
 * while `lockAxis` is held, `snapConstraint()` returns `null` outright — no
 * `anchor`, no `lockAxis`, nothing at all — so the kernel runs a fully
 * free/unconstrained snap, magnetized to real geometry exactly as if no
 * lock were active, and `_measurePoint` itself projects that free result
 * onto the locked axis line through `p0` (mirrors PARALLEL mode's
 * `offsetLock`/`signedOffsetAlong` pattern). This replaces sending
 * `lockAxis` to the kernel's own `SnapLock::Axis`, which unconditionally
 * force-projects its winning candidate's POSITION onto the locked axis line
 * before returning it: correct for an edge that happens to run ALONG the
 * locked axis, but for one that runs ACROSS it the projection erases all
 * cursor motion, so the reported point never visibly moves off one fixed
 * spot regardless of where the real edge actually is. Every arrow is viable
 * here, unlike PARALLEL mode's `offsetLock`, since a bare point has no
 * source edge to run along. And when a `_gesturePlane` is frozen AND
 * `lockAxis` is NOT held, `snapConstraint()` ALSO passes
 * `offPlanePoints: true` — a plane lock stops being a hard FILTER and
 * becomes a PROJECTION: a snap that lands off the frozen plane (an
 * endpoint/midpoint/center that doesn't happen to lie exactly in it) is kept
 * reachable and projected onto the plane (`projectPointOntoPlane`) rather
 * than silently dropped, with `snapProjected()` reporting the projection so
 * the inference chip can say so (mirrors LineTool's plane-mode
 * `_planeCursor` disclosure, though for a different reason — LineTool
 * discards a Z the shape has to be planar without; here the plane is the
 * FROZEN gesture constraint, not something the target inherently can't
 * leave). An active `lockAxis` still suppresses the plane constraint
 * entirely for as long as it's held — the same precedence PARALLEL mode's
 * `offsetLock` already has over its own frozen-plane case — but now simply
 * because `snapConstraint()` returns `null` while it's held, leaving nothing
 * to combine a plane constraint with in the first place. With no frozen
 * plane, an off-plane point still becomes the literal destination unchanged
 * — today's angled-measurement behavior. The rescale-arm guard
 * (`_commitFromTyped`'s `p0OnGeometry && onGeometry` check) always reads
 * off the RAW snap's `snapOnGeometry`, never the projected point's — a
 * projection changes WHERE the point lands, not whether the thing it was
 * snapped to was real geometry.
 *
 * Explicitly OUT of scope for this slice (see docs/agents/ROADMAP.md):
 *   - Protractor (angle guides) —, a separate tool.
 *
 * Parallel guides from an edge on INSTANCED geometry (a component-instance
 * member's edge) work the same as a plain world Object's: `_tryResolveEdge`
 * sources the endpoints via `edge_endpoints_in_instance`/`sketch_edge_
 * endpoints_in_instance` (composing the instance's pose in), falling back to
 * the plain world-space call when the snap carries no instance and the tool
 * isn't inside an instance edit context either. A grouped object needs no
 * such handling — it's still `is_world()` in the kernel, so the plain
 * `edge_endpoints` path already covers it.
 *
 * The corner measurement widget persists (tape-measure-rework part 1,
 * Tape Measure ONLY — the other tools sharing the same widget still clear it
 * on every commit/abort): `_resetToIdle` no longer blanks the readout
 * unconditionally. A genuine commit (a parallel guide, a measurement, a
 * confirmed/declined rescale) FREEZES it at the last value instead — via the
 * `frozen` flag on `OnMeasurement`, which the Viewport forwards only for this
 * tool — so the number stays legible after the click, exactly where a user
 * would look to double-check what they just measured; an abort that
 * committed nothing (`cancel()`, a degenerate typed-offset bail in
 * `_commitFromTyped`) clears it instead, since there's nothing genuine left
 * to show. `_lastReadout`/`_pushReadout` funnel every readout through one
 * place so the freeze/clear split has a single point of truth.
 *
 * Typing a length is no longer confined to the WINDOW between the first and
 * second click (part 2): `_recall` remembers the last eligible two-click
 * measurement (both ends on real geometry, non-degenerate) after the gesture
 * has already returned to idle, and `onKey`'s idle branch accepts a fresh
 * typed buffer against it — Enter re-arms the same "resize the model?"
 * confirmation `_commitFromTyped`'s mid-gesture arm produces, just from cold
 * idle instead of a live gesture (`_armRescaleFromRecall`). `capturesKey`/
 * `hasArmedGesture` exist so the Viewport's key routing and Escape-vs-
 * context-pop precedence (component-edit-parity.md phase A2) both see this
 * idle recall as "armed" too, the same as a live gesture.
 *
 * Scoped-rescale arm gating (adversarial-review finding 6, group-session.md):
 * inference/snapping stays deliberately UNSCOPED while a session is open
 * (ARCHITECTURE.md 2.4 — a read-only query), so a measurement's two points
 * can freely land on geometry OUTSIDE the open session even though a
 * scoped `rescale_session` call only ever touches what's INSIDE it. Arming
 * on such a measurement would silently translate the session's contents by
 * whatever the anchor happens to be, while the measured distance itself
 * never changes size — a wrong-anchor rescale, not the resize the dialog
 * describes. `setSessionScope` (pushed by the Viewport on every session
 * refresh, and once at tool construction) carries the innermost frame's
 * object/instance/sketch id sets; `_attributionOf` reads each snap's own
 * `object`/`instance`/`sketch` id (the same fields SnapJs already reports),
 * and both `_commitFromTyped`'s live arm and `_armRescaleFromRecall`'s idle
 * arm check BOTH endpoints against the scope before ever calling
 * `onRescaleArmed` — an out-of-scope endpoint declines the arm outright
 * (toast + the ordinary non-rescale fallback each path already has for an
 * otherwise-ineligible commit), never reaching the dialog. `_recall` itself
 * carries each endpoint's attribution too, and `setSessionScope`/
 * `forgetRecall` cooperate (via the Viewport) to drop it across any session
 * open/close/stack-change boundary — a stale recall from before/outside the
 * boundary must not arm against an anchor that belonged to a different
 * session (or no session at all).
 */

import { t } from '@lingui/core/macro'
import * as THREE from 'three'
import type { Tool, Snap, EditContext, SnapConstraint, OnMeasurement, BlockedEntry } from './types'
import type { Ray } from '../viewport/math'
import { RetypeWindow } from './retypeWindow'
import type { Scene as WasmScene } from '../wasm/loader'
import { editLengthBuffer, isLengthInputKey, pointAlong, nextIdlePlaneLock, arrowToAxis, axisLockColorName, axisLockColorNameCapitalized } from './moveInput'
import { extendsEntry, isEntryKey, refusalFor, typeInto } from './typedEntry'
import { displayedLength, isFreePick } from './displayedValue'
import { formatLength, parseLengthToMeters, getLengthUnit, typedLengthReadout } from '../settings/units'
import { planeFromSketch, axisDrawPlane, isPointOnDrawPlane, SketchPickCache, GROUND_PLANE_EPS, type DrawPlane } from './drawPlane'
import { ShiftHold, offAxis } from './shiftHold'
import { getDrawingAxes } from './drawingAxes'
import type { V3 } from '../viewport/geoHelpers'
import { crossV3, normalizeV3, dotV3, subV3 } from '../viewport/geoHelpers'
import { worldFaceNormal } from './faceDraw'
import { snapEdgeEndpoints } from './snapEdge'
import { memberSketchInstance } from './memberSketch'
import { inHistoryBracket } from './transformSelection'
import { nodeStamp, type DefStamps } from './targetStamp'
import {
  AXIS_ALONG_EDGE_SIN,
  AXIS_ALONG_EDGE_COS,
  offsetDirForAxis,
  offsetPlaneNormal,
  viableOffsetAxes,
  signedOffsetAlong,
  projectPointOntoPlane,
  stationOnAxisFromRay,
} from './tapeOffset'
import { axisColorForDirection, axisColorsForTheme } from '../viewport/axisColors'
import { getResolvedTheme } from '../settings/theme'
import { pickPolicyGeneration } from './pickPolicy'
import { MAKING_TOL } from './tolerance'
import { GUIDE_COLOR } from '../viewport/guideColors'
import { LockEndOnCue } from '../viewport/lockEndOn'

/** Whether a snap landed on real picked geometry, as opposed to a broad
 * empty-space fallback: 'ground' (ray∩ground) or 'plane' (ray∩constraint
 * plane — sketches on any plane, Phase 1). Guides anchored to geometry
 * survive re-inference; free-space landings do not count. */
function snapOnGeometry(snap: Snap, lockAnchor?: readonly [number, number, number]): boolean {
  if (snap.kind === 'ground' || snap.kind === 'plane') return false
  // Under a held lock the kernel's own lock-line point (an `on-axis` snap
  // through the anchor with no source) is empty space along the lock, not
  // geometry: a click there drops a guide as a ground point did.
  if (lockAnchor !== undefined && isLockLinePoint(snap, lockAnchor)) return false
  return true
}

/** The kernel's lock-line answer: `on-axis`, from no geometry, on a line
 *  through `anchor` (`isFreePick`'s anchored test). */
function isLockLinePoint(snap: Snap, anchor: readonly [number, number, number]): boolean {
  if (snap.kind !== 'on-axis') return false
  if (snap.object !== undefined || snap.instance !== undefined || snap.sketch !== undefined || snap.element !== undefined) return false
  return isFreePick(snap, anchor)
}

/** The open session's live object/instance/sketch id scope (finding 6,
 *  group-session.md) — pushed by the Viewport via `setSessionScope` on
 *  every session refresh (open, close, undo/redo resync, mid-session
 *  fold-in) and once at tool construction; `null` means no session is open,
 *  so the scoped-rescale arm gate below imposes no restriction at all. */
export interface SessionScopeIds {
  objectIds: ReadonlySet<bigint>
  instanceIds: ReadonlySet<bigint>
  sketchIds: ReadonlySet<bigint>
}

/** What real geometry a snap landed on, for the scoped-rescale arm gate —
 *  `null` for a snap that isn't `snapOnGeometry` (ground/plane fallback), or
 *  one that reports none of `sketch`/`instance`/`object` (shouldn't happen
 *  for an on-geometry snap in practice, but treated as unattributable —
 *  never assumed in-scope — if it ever does). */
type GeometryAttribution =
  | { kind: 'sketch'; sketch: bigint }
  | { kind: 'instance'; instance: bigint }
  | { kind: 'object'; object: bigint }
  | null

/** Read a snap's own geometry attribution (`sketch`/`instance`/`object` —
 *  the same fields `SnapJs` already reports for any real pick), gated on
 *  `snapOnGeometry`. A sketch-edge/region/curve snap attributes to its
 *  sketch; an object snap that also carries an `instance` (geometry reached
 *  through a placed component) attributes to that PLACEMENT, since that is
 *  what a session's `instanceIds` scope tracks — the defining object lives
 *  in the instance's definition, not the world.
 *
 *  An edge crossing (`isCrossingSnap`) is unattributable: the snap carries
 *  only the FIRST crossed edge's provenance (the second edge's never crosses
 *  the wasm boundary), while the point also lies on the other edge, which
 *  may be outside an open session. So a crossing never anchors a scoped
 *  rescale, at either end; with no session open, null still passes. */
function attributionOf(snap: Snap): GeometryAttribution {
  if (!snapOnGeometry(snap)) return null
  if (isCrossingSnap(snap)) return null
  // The line where two owners' faces meet, and its midpoint, lie on both
  // faces and carry only the first's provenance: unattributable, exactly
  // as a crossing.
  if (snap.meetingLine !== undefined) return null
  if (snap.sketch !== undefined) return { kind: 'sketch', sketch: snap.sketch }
  if (snap.instance !== undefined) return { kind: 'instance', instance: snap.instance }
  if (snap.object !== undefined) return { kind: 'object', object: snap.object }
  return null
}

export type OnGuideCreated = () => void
export type OnToast = (message: string, code?: string) => void
export type { OnMeasurement }

/** Info describing an armed "resize the model?" confirmation (design
 *  tool-parity §3), passed to `OnRescaleArmed` so the Viewport/App can render
 *  the confirmation modal. `factor` is the value `rescale_document`/
 *  `rescale_session` will be called with on confirm — `typedDistance /
 *  currentDistance`. */
export interface RescaleConfirmInfo {
  /** The real, currently-measured distance between the two picked points. */
  currentDistance: number
  /** The length the user just typed. */
  typedDistance: number
  /** `typedDistance / currentDistance`. */
  factor: number
  /** The measurement's FIRST point, in world space (`p0` of the measured
   *  segment for a live arm; the recalled measurement's first point for a
   *  recall arm) — `rescale_session`'s anchor (group-session.md's "Tape
   *  Measure scoped rescale": scoped resizes are anchored at the first
   *  measured point, not the world origin). Unused by the whole-model path,
   *  which still anchors at the origin via `rescale_document`. */
  anchor: [number, number, number]
  /** Why this resize has no result to give, as a kernel error code
   *  (`Scene.rescale_blocked`), or absent when it can go ahead. The dialog
   *  says so in red and does not offer Resize. */
  blocked?: string
}

export type OnRescaleArmed = (info: RescaleConfirmInfo) => void
/** Fired when a rescale is actually applied (confirmRescale succeeded) — the
 *  Viewport must do a FULL scene refresh, unlike a guide-point commit
 *  (`OnGuideCreated`), since a rescale touches every object/sketch/guide.
 *  Carries the applied `factor` so the Viewport can also re-scale the
 *  CAMERA about the same world-origin pivot by the same factor (design
 *  tool-parity §3's "the view jumps around" fix) — a view-side adjustment
 *  the kernel has no part in and that has no undo of its own. `scoped` is
 *  true when this was an in-context `rescale_session` (group-session.md):
 *  the world outside the open session didn't change size, so the Viewport
 *  must NOT apply that camera/grid companion scaling in that case. */
export type OnRescaleApplied = (factor: number, scoped: boolean) => void

/**
 * Fired at the two moments a gesture FIXES a world point (shop-mode
 * playtest finding 3) — never on a live pointer-move preview, only on an
 * actual click/tap: `[p0]` the instant a new gesture starts (idle →
 * `parallel`/`measure`, the tapped/clicked anchor — the edge point for a
 * parallel guide, the picked point for a measure), then `[p0, p1]` the
 * instant it commits (the tool then resets to idle internally, but this
 * callback's own last value is left standing for the caller to keep
 * showing — see `_notifyGesturePoints`'s doc). Optional and additive: the
 * editor never subscribes, so this changes nothing there. Shop Mode's own
 * touch flow has no continuous hover to drive a cursor-following rubber
 * band the way a mouse does, so it renders persistent world-anchored
 * markers at these two points instead (reprojected via
 * `ViewportApi.worldToScreen` on camera moves, like the gesture-hint dot).
 */
export type OnGesturePoint = (points: readonly [number, number, number][]) => void

/** Toast shown when a session is open and the scoped-rescale arm gate
 *  (finding 6, group-session.md) declines because one of the two measured
 *  endpoints lies outside it — points the user at what actually resizes. */
function sessionScopeRescaleDeclineMessage(): string {
  return t`That measurement reaches outside the open group or component — measure its own geometry to resize it.`
}

/** Toast for a typed offset with no side to put the guide on yet — the cursor
 *  is still on the edge, so the distance has no direction. */
function noOffsetSideMessage(): string {
  return t`Move the cursor to the side the guide should go, then type the distance.`
}

/** Idle hint while the cursor is on an edge crossing (`isCrossingSnap`):
 *  two edges crossing, or an edge passing through a face (`piercesFace`),
 *  named as the person sees it. */
const crossingHint = (piercesFace: boolean): string =>
  piercesFace
    ? t`Click to measure from where the edge meets the face.`
    : t`Click to measure from the crossing.`

/** Whether `snap` is an edge-crossing snap (`SnapKind::Intersection` —
 *  "intersection" across the wasm boundary): a first click there measures
 *  from the point rather than starting a parallel guide (module doc). */
function isCrossingSnap(snap: Snap | null): boolean {
  return snap !== null && snap.kind === 'intersection'
}

/** Half-length of the previewed parallel-guide line (meters). */
const GUIDE_HALF_LENGTH = 50

/** Half-length of the measure-stage locked-axis leader line (meters) —
 *  matches `CueLayer`'s own `GUIDE_HALF_LENGTH` (5) so the visual doesn't
 *  change size from what the kernel's axis-lock direction cue used to draw:
 *  since measure mode's `lockAxis` no longer reaches the kernel (the
 *  locked-axis-projection fix), `Snap.direction` no longer carries the
 *  locked axis, so `CueLayer` no longer draws this line on its own — this
 *  tool now draws it itself, in `_updatePreviewLine`. */
const AXIS_LEADER_HALF_LENGTH = 5

/** The arrow key that locks/releases each offset axis (0/1/2), for the
 *  `offsetLock` status hint — the reverse of `arrowToAxis`'s key→axis
 *  mapping (ArrowRight→0, ArrowLeft→1, ArrowUp→2). */
function offsetLockKeyName(axis: 0 | 1 | 2): string {
  switch (axis) {
    case 0:
      return t({ context: 'arrow key', message: 'Right' })
    case 1:
      return t({ context: 'arrow key', message: 'Left' })
    case 2:
      return t({ context: 'arrow key', message: 'Up' })
  }
}

/** Adjacency tolerance (world meters) for `_resolveFaceAnchor`'s gate on a
 *  face pick actually passing through/near the source edge point, not
 *  merely being parallel to it: `|dot(faceNormal, hit − edgePoint)|` must
 *  fall within this to engage case 3. Deliberately generous relative to the
 *  expected f64 round-trip precision through wasm (a real click's hit point
 *  and the edge point it's being compared against are both computed from
 *  independent kernel calls, not the same one) — this is a coarse "is this
 *  face anywhere near the edge" gate, not a tight coplanarity check. */
const FACE_ADJACENCY_EPS = 1e-6

/** The face the parallel gesture's FIRST click landed on, when it is an
 *  eligible offset-plane source for the source edge. Everything derivable at
 *  click time is precomputed here, so the per-move test is a pure handle
 *  comparison. */
interface OffsetFaceAnchor {
  object: bigint
  face: bigint
  /** `null` for a world object (mirrors `worldFaceNormal`'s param). */
  instance: bigint | null
  /** World unit normal ALREADY projected exactly perpendicular to `edgeDir`
   *  via `offsetPlaneNormal` — case 3 needs no further derivation. */
  planeNormal: V3
  /** `normalize(planeNormal × edgeDir)` — the in-plane offset direction. */
  u: V3
}

/** A raw `pick_face` result, read off once and disposed — everything
 *  `_resolveFaceAnchor`/`_facePickMatchesAnchor` need, with `instance`
 *  already normalized from `undefined` to `null` (mirrors `worldFaceNormal`'s
 *  param) and `depth` (a world-meter ray-parameter distance) carried through
 *  for the adjacency gate. */
type RawFacePick = { object: bigint; face: bigint; instance: bigint | null; depth: number }

type Stage =
  | { kind: 'idle' }
  | {
      kind: 'parallel'
      /** A point on the source edge, in world space (the pick that started this gesture). */
      edgePoint: [number, number, number]
      /** Unit direction of the source edge. */
      edgeDir: [number, number, number]
      /** Last computed guide origin (edgePoint + offset — perpendicular free
       *  offset, or along a resolved `offsetPlane`'s `u`, per `offsetPlane`). */
      origin: [number, number, number]
      /** The resolved offset plane for this gesture (WP-4), re-resolved by
       *  `_resolveOffsetPlane` on every pointer move and lock change — null
       *  means today's free 2-D `perpComponent` offset (no plane/axis
       *  constraint applies). See `_resolveOffsetPlane`'s doc for precedence. */
      offsetPlane: { origin: V3; normal: V3; u: V3 } | null
      /** The face the gesture's FIRST click landed on, resolved ONCE at
       *  `onPointerDown` — `null` when the first click hit no eligible face.
       *  `_resolveOffsetPlane`'s case 3 engages this only while the LIVE
       *  cursor ray keeps landing on this SAME face (`_facePickMatchesAnchor`)
       *  — it never re-adopts a different face mid-gesture. */
      faceAnchor: OffsetFaceAnchor | null
      /** The most recent `onPointerMove`'s ray, seeded with the first-click
       *  ray at `onPointerDown` — `onKey`/`_tryShiftLatch`/`setShiftHeld` call
       *  `_updateParallelOrigin` with no ray of their own and need the
       *  last-known one to re-test the face anchor. */
      lastRay: Ray
      /** Last cursor point seen by `onPointerMove` (or `edgePoint` before the
       *  first move) — lets a mid-gesture arrow-key lock change (`onKey`)
       *  recompute `origin` immediately without waiting for a fresh pointer
       *  move. */
      lastCursor: [number, number, number]
      /** Whether what the source line was picked on has changed since. */
      sourceMoved: () => boolean
    }
  | {
      kind: 'measure'
      /** First picked point, in world space. */
      p0: [number, number, number]
      /** Whether `p0` itself rests on real geometry (vs. empty space) — the
       *  rescale-confirm arm requires BOTH ends to be real, known points
       *  (design tool-parity §3): resizing to preserve an arbitrary
       *  empty-space-anchored distance has no meaningful "this distance". */
      p0OnGeometry: boolean
      /** `_anchorStamp` of what `p0` was picked on, to tell whether an undo
       *  or redo touched it. */
      p0Stamp?: string | null
      /** The same for a hovered `p1`, which a typed length takes its
       *  direction and its resize factor from. */
      p1Stamp?: string | null
      /** What `p0` landed on (finding 6, group-session.md) — the scoped-
       *  rescale arm gate's other endpoint, alongside `p1Attribution`. */
      p0Attribution: GeometryAttribution
      /** Last cursor point (snapped), in world space. */
      p1: [number, number, number]
      /** Whether the cursor is currently resting on real geometry (vs. empty space). */
      onGeometry: boolean
      /** What the cursor is currently resting on (finding 6) — kept in sync
       *  with `p1`/`onGeometry` by every write site. */
      p1Attribution: GeometryAttribution
    }
  | {
      kind: 'pendingRescale'
      /** The measurement's first point — `cancelRescale`'s fallback commit
       *  needs it to drop the guide point exactly as an ordinary typed
       *  measure commit would have. */
      p0: [number, number, number]
      /** The typed-exact endpoint `cancelRescale` drops a guide point at
       *  (mirrors the pre-existing typed-measure-commit target). */
      endpoint: [number, number, number]
      /** `rescale_document`'s argument on confirm. */
      factor: number
      /** Whether what the two ends were picked on changed since arming. */
      anchorsMoved: () => boolean
      /** Snapshot of `createGuides` at the moment this stage was ARMED (the
       *  Ctrl/Cmd "measure only" flag, WP-7 item 1) — `cancelRescale`'s
       *  fallback guide drop must honor what was true when the typed
       *  distance was entered and the confirmation dialog first appeared,
       *  not whatever `createGuides` has drifted to live: Ctrl/Cmd is
       *  dispatched from window-level listeners that keep running while the
       *  dialog is open and aren't gated on this stage. The retroactive
       *  (`fromRecall`) arm has no fallback commit to snapshot for, so this
       *  field's value is unused on that path — don't read it there. */
      createGuidesAtArm: boolean
      /** True when this arm came from a RECALLED measurement (typed while
       *  idle, after the gesture already committed) rather than a live
       *  gesture. Governs `cancelRescale()`: a live arm falls back to the
       *  guide-point commit the typed distance would have produced; a
       *  recalled arm has no pending gesture to fall back to and creates
       *  nothing on cancel. */
      fromRecall: boolean
    }

/** v − (v·d)d for unit d: the component of v perpendicular to d. */
function perpComponent(
  v: [number, number, number],
  d: [number, number, number],
): [number, number, number] {
  const dot = v[0] * d[0] + v[1] * d[1] + v[2] * d[2]
  return [v[0] - dot * d[0], v[1] - dot * d[1], v[2] - dot * d[2]]
}

export class TapeMeasureTool implements Tool {
  readonly name = 'Tape Measure'
  /** Click-drag-release works as well as click-click (Tool.dragCommits). */
  readonly dragCommits = true

  /** The current editing context (component-edit-parity.md phase A1) —
   *  consulted by `_tryResolveEdge`: a `sketch-edge` snap with no `instance`
   *  of its own (e.g. from `pick_sketch`, which doesn't report one) still
   *  needs a placing instance to resolve a definition-owned sketch edge's
   *  world-space endpoints, so an `'instance'` context supplies its `id` as
   *  the fallback. */
  private _editContext: EditContext = { kind: 'top' }
  setEditContext(ctx: EditContext): void {
    this._editContext = ctx
  }

  /**
   * Ctrl/Cmd held/released (WP-7 item 1 — SketchUp's measure-only mode):
   * sets `createGuides = !held`. Only meaningful mid-gesture (`parallel`/
   * `measure` stages — see `_commitParallelGuide`/`_commitMeasure`), but
   * safe to call at any time: a call while idle (e.g. Ctrl already held
   * before the first click) simply arrives early and is harmless. The
   * retype of a just-placed guide (`_retypeGuide`) does not read it: a typed
   * value is an explicit action, so it replaces the guide even with Ctrl held.
   */
  setGuideCreationSuppressed(held: boolean): void {
    this.createGuides = !held
  }

  typedEntry(): string {
    return this.typed
  }

  shiftLockEngaged(): boolean {
    return (this.stage.kind === 'parallel' || this.stage.kind === 'measure') && this._shiftAxisLock
  }

  /**
   * Shift held/released (WP-7 item 2 — mirrors `MoveTool.setShiftHeld`'s
   * toggle/release convention, with an added LATCH-PENDING retry this file's
   * gestures need that Move's don't: a Shift press can land on a genuinely
   * degenerate direction — the cursor still sitting on the source edge in
   * `parallel`, or `p1 === p0` in `measure` — right at the moment of the
   * press, with no dominant direction yet to latch onto).
   *
   * Applies ONLY to the `parallel`/`measure` stages; `idle`/`pendingRescale`
   * are fully inert — no latch, no pending, no state written at all — so
   * Shift held before the first click can never pre-lock the gesture that's
   * about to start.
   *
   * On press: an already-set lock (arrow or a prior Shift latch) is left
   * alone. Otherwise, try to latch immediately (`_tryShiftLatch`); if that
   * fails (degenerate direction right now), remember to keep trying
   * (`_shiftLatchPending`) — `onPointerMove` retries every subsequent move.
   *
   * On release: `_shiftLatchPending` always clears (Shift is no longer
   * held, so there's nothing left to retry). If the CURRENT lock has Shift
   * provenance (`_shiftAxisLock`), it's released too, and the stage
   * refreshes to show the unlocked state immediately. An ARROW-set lock
   * (`_shiftAxisLock` false) survives Shift release untouched — only an
   * explicit arrow or ArrowDown releases that one (see `onKey`).
   */
  setShiftHeld(held: boolean): void {
    if (this.stage.kind !== 'parallel' && this.stage.kind !== 'measure') return

    if (held) {
      const cur = this.stage.kind === 'parallel' ? this.offsetLock ?? this.offsetHold : this._measureLock()
      if (cur !== null) return
      if (!this._tryShiftLatch()) {
        this._shiftLatchPending = true
      }
      return
    }

    this._shiftLatchPending = false
    if (this._shiftAxisLock) {
      if (this.stage.kind === 'parallel') {
        this.offsetLock = null
        this.offsetHold = null
      } else {
        this.lockAxis = null
        this.lockDir = null
      }
      this._shiftAxisLock = false
      this._offsetAxisRejectedHint = null
      this.endOn.clear(this.preview)
      if (this.stage.kind === 'parallel') {
        this._updateParallelOrigin(this.stage.lastCursor)
      }
    }
  }

  /** The end-on lock's blocked state while measuring under a lock: the
   *  reason, else null (`viewport/lockEndOn.ts`). */
  blockedReason(): string | null {
    return this.stage.kind === 'measure' && this._measureLock() !== null ? this.endOn.reason() : null
  }

  /** The cursor hint: the blocked reason while it holds (see Tool.hoverHint). */
  hoverHint(): string | null {
    return this.blockedReason()
  }

  /** Live pixel scale (Tool.updateDiskScale): sizes the blocked X and tells
   *  the state the projection. */
  updateDiskScale(camera: THREE.Camera, worldPerPixel: (dist: number) => number): void {
    this.endOn.updateScale(camera, worldPerPixel)
  }

  /** Judge the end-on blocked state for this pointer event and show or hide
   *  its X at the first point. True while blocked. */
  private _judgeEndOn(snap: Snap | null, ray: Ray): boolean {
    if (this.stage.kind !== 'measure' || this._measureLock() === null) {
      this.endOn.clear(this.preview)
      return false
    }
    const blocked = this.endOn.judge(true, snap, this.stage.p0, ray)
    if (blocked) this.endOn.show(this.preview, this.stage.p0)
    else this.endOn.hide(this.preview)
    return blocked
  }


  /** Live status-bar guidance for the current stage (see Tool.statusHint). */
  statusHint(): string {
    const blocked = this.blockedReason()
    if (blocked !== null) return blocked
    // WP-7 item 1: appended to every `parallel`/`measure` hint below while
    // guide creation is suppressed — including the axis-rejection hint,
    // which stays highest precedence (unchanged from before this WP; see
    // the `parallel` case).
    const suppressSuffix =
      (this.stage.kind === 'parallel' || this.stage.kind === 'measure') &&
      (!this.createGuides || this._measureOnly)
        ? ` ${t`Measuring only; no guide will be created.`}`
        : ''

    switch (this.stage.kind) {
      case 'parallel': {
        if (this._offsetAxisRejectedHint !== null) return this._offsetAxisRejectedHint + suppressSuffix
        if (this.offsetLock !== null) {
          if (this._shiftAxisLock) {
            const axis = axisLockColorName(this.offsetLock)
            return t`Offset locked to ${axis} while Shift is held — release Shift, or press an arrow to keep it.` + suppressSuffix
          }
          const axis = axisLockColorName(this.offsetLock)
          const key = offsetLockKeyName(this.offsetLock)
          return t`Offset locked to ${axis} — ${key} again or Down to release.` + suppressSuffix
        }
        return t`Click to place the parallel guide — or type an exact offset.` + suppressSuffix
      }
      case 'measure': {
        if (this.lockAxis !== null) {
          if (this._shiftAxisLock) {
            const axis = axisLockColorName(this.lockAxis)
            return t`Measurement locked to ${axis} while Shift is held — release Shift, or press an arrow to keep it.` + suppressSuffix
          }
          const axis = axisLockColorName(this.lockAxis)
          const key = offsetLockKeyName(this.lockAxis)
          return t`Measurement locked to ${axis} — ${key} again or Down to release.` + suppressSuffix
        }
        return t`Click the second point to read the distance — or type an exact distance to drop a guide there.` + suppressSuffix
      }
      case 'pendingRescale':
        if (this.stage.fromRecall) {
          return t`Resize the model to the typed distance? Confirm in the dialog, or Esc to leave the model alone.`
        }
        return t`Resize the model to the typed distance? Confirm in the dialog, or Esc to just drop a guide instead.`
      default:
        // Idle precedence (tape-measure-rework part 2, first match wins): an
        // OPEN typed buffer beats everything else, since Enter/Esc act on it
        // right now; an idle plane lock is the next most specific state;
        // an eligible-but-untyped recall is next; plain idle is the fallback.
        if (this.typed !== '') {
          return t`Press Enter to resize the model to the typed distance — Esc to keep the measurement as it is.`
        }
        if (this.idlePlaneLock !== null) {
          const axis = axisLockColorName(this.idlePlaneLock)
          return t`Locked to the ${axis} plane — click to start; same arrow or Esc unlocks.`
        }
        if (this._recall !== null) {
          return t`Type a distance and press Enter to resize the model to it — or click a point to measure from.`
        }
        if (this._hoverCrossing !== null) return crossingHint(this._hoverCrossing.piercesFace)
        return t`Click a point to measure from — or click an edge to drop a parallel guide.`
    }
  }

  /** The edge crossing the last idle hover sat on (`isCrossingSnap`), for
   *  the idle hint — which of its two shapes (edge × edge, or an edge
   *  through a face) decides the wording. Set by every `onPointerMove`;
   *  null off a crossing and mid-gesture. */
  private _hoverCrossing: { piercesFace: boolean } | null = null

  private stage: Stage = { kind: 'idle' }
  /** A lock seen end-on: the pointer cannot set the distance
   *  (`viewport/lockEndOn.ts`). */
  private readonly endOn = new LockEndOnCue()
  private preview: THREE.Group
  private wasmScene: WasmScene
  private onGuideCreated: OnGuideCreated
  private onToast: OnToast
  private onMeasurementCb: OnMeasurement
  private onRescaleArmed: OnRescaleArmed
  private onRescaleApplied: OnRescaleApplied

  /** VCB buffer — raw string being typed by the user. */
  private typed: string = ''

  /** THREE.js LineSegments for the preview guide/segment. */
  private previewLine: THREE.LineSegments | null = null

  /** THREE.js LineSegments for the `parallel`-stage offset connector (WP-6):
   *  from `edgePoint` to `origin`, drawing the resolved offset itself.
   *  Always null outside `parallel` mode, and while `parallel` but the
   *  offset is degenerate (cursor still on the edge). See
   *  `_updatePreviewLine`/`_clearPreviewLine`. */
  private previewConnector: THREE.LineSegments | null = null

  /** THREE.js LineSegments for the `measure`-stage locked-axis leader line
   *  (the locked-axis-projection fix, section E): since `lockAxis` no longer
   *  reaches the kernel, `CueLayer`'s own dashed direction cue (driven by
   *  the kernel-returned `Snap.direction`) no longer reflects the locked
   *  axis — this tool draws its own leader line through `p0` spanning
   *  `±AXIS_LEADER_HALF_LENGTH` along the locked axis instead. Always null
   *  outside `measure` mode, and while `measure` but `lockAxis` is null. See
   *  `_updatePreviewLine`/`_clearPreviewLine`. */
  private previewAxisGuide: THREE.LineSegments | null = null

  /** Per-pointer-event `pick_sketch` memo — see `SketchPickCache` in drawPlane.ts. */
  private readonly _sketchPickCache = new SketchPickCache()

  /** The plane the CURRENT gesture is frozen to (sketches on any plane,
   *  design §6 bullet 2) — resolved once at the first click, from either the
   *  idle arrow-key lock or a hovered non-ground sketch; null for an
   *  unconstrained (ground/free-space) gesture. Cleared back to null by
   *  `_resetToIdle()`. */
  private _gesturePlane: DrawPlane | null = null

  /** Idle plane lock (mirrors the draw tools' — design §5.2/§6 bullet 2):
   *  while FULLY idle, an arrow key locks the future plane's NORMAL to a
   *  world axis; the same arrow again, or Escape/ArrowDown, clears it.
   *  Consumed by the first click, which freezes `_gesturePlane` through the
   *  clicked point. Survives a completed gesture (cleared only by
   *  `cancel()`). */
  private idlePlaneLock: 0 | 1 | 2 | null = null

  /** Mid-gesture offset-axis lock (WP-4, mirrors `MoveTool.lockAxis`'s
   *  toggle/release convention): while the `parallel` stage is active, an
   *  arrow key locks the offset direction to that drawing axis (via
   *  `_resolveOffsetPlane`'s case 1); the same arrow again, or ArrowDown,
   *  releases it. Unlike `idlePlaneLock`, this is scoped to a single
   *  gesture — reset to null by `_resetToIdle()`, never survives past it. */
  private offsetLock: 0 | 1 | 2 | null = null

  /** Status-hint override (WP-4): set when an arrow key is pressed mid-
   *  `parallel`-gesture for an axis that runs along the source edge (a
   *  no-op on `offsetLock` itself) so the rejection reason is visible
   *  instead of the keypress being silently swallowed. Cleared whenever
   *  `offsetLock` changes or the gesture resets. */
  private _offsetAxisRejectedHint: string | null = null

  /** Mid-gesture axis lock (WP-5), `measure` stage only — mirrors
   *  `MoveTool.lockAxis`'s toggle/release convention exactly (see
   *  `onKey`): an arrow key hard-locks the measured distance to that
   *  drawing axis; the same arrow again, or ArrowDown, releases it. Unlike
   *  `offsetLock` above, a from-point measurement has no source edge to run
   *  along, so all three axes are always viable — every arrow press is
   *  accepted, never rejected. Scoped to a single gesture, like
   *  `offsetLock` — reset to null by `_resetToIdle()`, never survives past
   *  it. */
  private lockAxis: 0 | 1 | 2 | null = null
  /** The offset plane Shift is holding when the offset shown runs along no
   *  axis, or null. */
  private offsetHold: { origin: V3; normal: V3; u: V3 } | null = null

  /** A direction held by Shift that is no drawing axis (`shiftHold.ts`),
   *  `measure` stage only. Never set with `lockAxis`. */
  private lockDir: V3 | null = null
  /** The direction the measurement shows, for a Shift press. */
  private readonly shiftHold = new ShiftHold()

  /** The direction the measurement is locked to, or null. */
  private _measureLock(): V3 | null {
    if (this.lockAxis === null) return this.lockDir
    const frame = getDrawingAxes(this.wasmScene)
    return [frame.x, frame.y, frame.z][this.lockAxis]
  }

  /** See `Tool.snapProjected`. Set by `_measureTarget` in the `measure`
   *  stage (WP-5, a snap's position replaced by a plane projection), and by
   *  `_updateParallelOrigin` in the `parallel` stage (the tape-measure-
   *  rework offset-plane-projection fix — the offset kept is the cursor's
   *  component along the resolved plane's `u`, so the guide's origin does
   *  not pass through the literal cursor/snap position whenever it sits off
   *  the resolved plane). False outside both stages. */
  private _snapProjected = false

  /** Ctrl/Cmd-held "measure only" mode (SketchUp parity, WP-7 item 1): when
   *  false, the `parallel`/`measure` commit paths (`_commitParallelGuide`/
   *  `_commitMeasure`) skip their `add_guide_line`/`add_guide_point` kernel
   *  calls entirely — the measurement/readout still completes normally.
   *  Written by `setGuideCreationSuppressed` (dispatched from the Viewport's
   *  live Ctrl/Cmd held-state, mirroring `setShiftHeld` below); reset to
   *  `true` by `_resetToIdle()`. */
  private createGuides = true

  /**
   * Permanent measure-only mode (shop-mode playtest finding 2, CRITICAL) —
   * unlike `createGuides` (the transient Ctrl/Cmd suppression above, reset
   * to `true` by every `_resetToIdle()`), this is set ONCE at construction
   * and never changes: Shop Mode is read-only end to end (module doc), and
   * the editor never passes it, so this field is always `false` there.
   * Gates the same two `add_guide_line`/`add_guide_point` kernel call sites
   * `createGuides` gates (`_commitParallelGuide`/`_commitMeasure`) with an
   * additional `&& !this._measureOnly` — the readout/preview above each of
   * those calls is UNCHANGED either way, so measuring still works and still
   * shows a distance; only the kernel commit itself is skipped. Gating the
   * commit rather than, say, forcing `createGuides` permanently `false`
   * keeps this independent of the Ctrl/Cmd toggle's own bookkeeping
   * (`createGuidesAtArm`, the `_resetToIdle` reset) — no risk of one
   * mechanism's reset silently re-enabling the other's suppression. */
  private readonly _measureOnly: boolean

  /** See `OnGesturePoint`'s doc — optional, defaults to a no-op so every
   *  editor call site (which never passes it) is unaffected. */
  private readonly onGesturePoint: OnGesturePoint

  /** Fired whenever an armed "resize the model?" request ends, however it
   *  ends, so the host's dialog never outlives it. */
  private readonly onRescaleDismissed: () => void

  /** Funnels every `OnGesturePoint` firing through one place, mirroring
   *  `_pushReadout`'s own single-point-of-truth pattern. `points` is a
   *  fresh array each call (the caller may hold onto it — e.g. React state
   *  — without this class ever mutating it later). */
  private _notifyGesturePoints(points: readonly [number, number, number][]): void {
    this.onGesturePoint(points)
  }

  /** True when the ACTIVE stage's lock (`offsetLock` in `parallel`,
   *  `lockAxis` in `measure`) was set by a Shift latch (`_tryShiftLatch`)
   *  rather than an explicit arrow key (WP-7 item 2) — governs both
   *  `setShiftHeld`'s release behavior (an arrow-set lock survives Shift
   *  release; a Shift-set one doesn't) and `statusHint()`'s wording. Cleared
   *  by `_resetToIdle()` and by an explicit arrow key, which always
   *  supersedes Shift provenance even when it lands on the same axis. */
  private _shiftAxisLock = false

  /** True while Shift is held but no lock could be latched yet — a
   *  degenerate direction at press time (parallel: cursor still on the
   *  edge; measure: `p1 === p0`). Retried on every subsequent
   *  `onPointerMove` (WP-7 item 2) until `_tryShiftLatch` succeeds or Shift
   *  is released. Cleared by `_resetToIdle()`. */
  private _shiftLatchPending = false

  /** The last text pushed to the measurement widget, kept so a FREEZE
   *  (`_resetToIdle('freeze')`, the default) can re-push it verbatim instead
   *  of recomputing it, and so an idle Escape that clears the retroactive-
   *  rescale typed buffer (part 2) can restore exactly this text. Never
   *  itself the source of truth for what's ON SCREEN — `_pushReadout` is. */
  private _lastReadout = ''

  /** Funnels every readout through one place (tape-measure-rework part 1),
   *  so the freeze/clear split has a single point of truth: records what was
   *  just shown, then forwards both the text and whether it should survive
   *  `_resetToIdle`'s next clearing pass. */
  private _pushReadout(text: string, frozen: boolean): void {
    this._lastReadout = text
    this.onMeasurementCb(text, { frozen })
  }

  /** A completed two-click measurement that is still a valid rescale
   *  reference: both ends landed on real geometry and the distance is
   *  non-degenerate. Non-null IS the eligibility fact — an ineligible
   *  measurement is simply never recorded. Survives `_resetToIdle`; cleared
   *  by `cancel()`, by the first click of any new gesture, by
   *  `confirmRescale()`, by `forgetRecall()`, and by `onDocumentReset()` —
   *  and, via the Viewport's `forgetRecall()` call, by any session open/
   *  close/stack-change boundary (finding 6): a recalled arm's anchor can
   *  otherwise belong to a session that's no longer (or not yet) open.
   *  `p0Attribution`/`p1Attribution` are the scoped-rescale arm gate's
   *  record of what each endpoint landed on. */
  private _recall: {
    p0: [number, number, number]
    p0Attribution: GeometryAttribution
    p1: [number, number, number]
    p1Attribution: GeometryAttribution
    dist: number
    /** `history_generation` when measured: any later write may have moved
     *  what the two points were on. */
    generation: bigint | undefined
  } | null = null

  /** The parallel guide this tool just placed, kept so a typed distance can
   *  place a corrected one right after the click (a digit never falls through
   *  to the tool shortcuts). `edgePoint`/`edgeDir` are the tapped edge, `dir`
   *  the unit offset direction. Retyping REPLACES the guide (`_guideWindow` takes
   *  back the tool's own last commit with its undo, then re-commits, so the
   *  pair nets one undo step). Cleared by the next click, Escape
   *  (`cancel`), a document reset and `forgetRecall`. */
  private _guideRecall: {
    edgePoint: [number, number, number]
    edgeDir: [number, number, number]
    dir: [number, number, number]
  } | null = null

  /** The guide's own history entry (retypeWindow.ts): proves a later
   *  `scene_undo()` retracts exactly the guide this tool just placed. The
   *  spec is the committed guide's origin and direction. */
  private _guideWindow: RetypeWindow<{ origin: [number, number, number]; dir: [number, number, number] }>
  /** The text of the ended guide window's buffer, as last shown. Non-empty
   *  only in the ended state (lost-actions D39). */
  private _endedText = ''

  /** The last COMPLETED two-click measurement's endpoints, kept so Shop
   *  Mode's touch flow can re-place either one (`getMovableEndpoints`/
   *  `beginMoveEndpoint`, shop-mode playtest finding: "move a tape point").
   *  Distinct from `_recall`, which exists only for the typed-rescale path
   *  and is gated on rescale ELIGIBILITY — this is simply the two points
   *  currently drawn as persistent markers, always recorded on commit
   *  regardless of eligibility. Set by `onPointerDown`'s measure commit,
   *  cleared the instant any new gesture starts (`onPointerDown` idle,
   *  `beginMoveEndpoint`) or the measurement is abandoned (`cancel`). */
  private _lastCommitted: {
    p0: [number, number, number]
    p0OnGeometry: boolean
    p0Attribution: GeometryAttribution
    p1: [number, number, number]
    p1OnGeometry: boolean
    p1Attribution: GeometryAttribution
  } | null = null

  /** The open session's live object/instance/sketch scope (finding 6,
   *  group-session.md), or `null` while no session is open — see
   *  `SessionScopeIds`'s doc. Pushed by the Viewport via `setSessionScope`;
   *  read only by `_isAttributionInScope`. */
  private _sessionScope: SessionScopeIds | null = null

  /** Pushed by the Viewport on every session refresh (open, close, undo/
   *  redo resync, mid-session fold-in) and once at tool construction —
   *  `null` means no session is open. */
  setSessionScope(scope: SessionScopeIds | null): void {
    this._sessionScope = scope
  }

  /** Whether `attr` lies inside the currently open session's scope — always
   *  `true` when no session is open (`_sessionScope === null`), so this
   *  imposes no restriction on the pre-existing whole-model rescale. An
   *  unattributable on-geometry snap (`attr === null`, shouldn't normally
   *  happen — see `attributionOf`'s doc) is conservatively treated as
   *  OUT of scope: the gate exists to prevent a wrong-anchor rescale, and a
   *  false decline is always the safe direction, never a false accept. */
  private _isAttributionInScope(attr: GeometryAttribution): boolean {
    const scope = this._sessionScope
    if (scope === null) return true
    if (attr === null) return false
    if (attr.kind === 'sketch') return scope.sketchIds.has(attr.sketch)
    if (attr.kind === 'instance') return scope.instanceIds.has(attr.instance)
    return scope.objectIds.has(attr.object)
  }

  /** `attributionOf`, plus the one case a snap cannot answer: a corner of a
   *  drawing names no sketch, so look for it among the open session's. */
  private _attribution(snap: Snap): GeometryAttribution {
    const attr = attributionOf(snap)
    const scope = this._sessionScope
    if (attr !== null || scope === null || snap.kind !== 'endpoint' || snap.meetingLine !== undefined) return attr
    for (const sketch of scope.sketchIds) {
      let lines: Float32Array
      try {
        lines = this.wasmScene.sketch_lines(sketch)
      } catch {
        continue
      }
      for (let i = 0; i + 2 < lines.length; i += 3) {
        if (Math.hypot(lines[i] - snap.x, lines[i + 1] - snap.y, lines[i + 2] - snap.z) <= MAKING_TOL) {
          return { kind: 'sketch', sketch }
        }
      }
    }
    return null
  }

  constructor(
    wasmScene: WasmScene,
    previewGroup: THREE.Group,
    onGuideCreated: OnGuideCreated,
    onToast: OnToast,
    onMeasurement: OnMeasurement = () => { /* no-op */ },
    onRescaleArmed: OnRescaleArmed = () => { /* no-op */ },
    onRescaleApplied: OnRescaleApplied = () => { /* no-op */ },
    /** See `_measureOnly`'s doc — defaults `false` (every editor call site;
     *  the Viewport only ever passes `true` under its own `readOnly` prop). */
    measureOnly = false,
    onGesturePoint: OnGesturePoint = () => { /* no-op */ },
    onRescaleDismissed: () => void = () => { /* no-op */ },
  ) {
    this.wasmScene = wasmScene
    this._guideWindow = new RetypeWindow(wasmScene, { buffer: isLengthInputKey })
    this.preview = previewGroup
    this.onGuideCreated = onGuideCreated
    this.onToast = onToast
    this.onMeasurementCb = onMeasurement
    this.onRescaleArmed = onRescaleArmed
    this.onRescaleApplied = onRescaleApplied
    this._measureOnly = measureOnly
    this.onGesturePoint = onGesturePoint
    this.onRescaleDismissed = onRescaleDismissed
  }

  // ── Optional Tool interface extensions ─────────────────────────────────

  capturingInput(): boolean {
    return this.stage.kind !== 'idle'
  }

  /** Which keys the IDLE stage owns for the retroactive-rescale buffer
   *  (tape-measure-rework part 2). Mirrors Viewport.tsx's own typed-FOV-entry
   *  rule: only a digit or `.` can OPEN the buffer; once open, the full
   *  length-input grammar (unit-suffix letters, quote/slash/space,
   *  Backspace) plus Enter. No recall (`_recall === null`) means idle owns no
   *  keys at all — nothing to type a length against. */
  private _idleCapturesKey(key: string): boolean {
    if (this._recall === null && this._guideRecall === null) return false
    if (this.typed !== '') return key === 'Enter' || isLengthInputKey(key)
    return /^[0-9.,]$/.test(key)
  }

  /** See `Tool.capturesKey`. Every non-idle stage captures the whole
   *  keyboard, unchanged from before this file had a per-key refinement at
   *  all; only the `idle` stage's retroactive-rescale buffer (part 2) is
   *  selective about which keys it owns. */
  capturesKey(key: string): boolean {
    if (this.stage.kind !== 'idle') return true
    this._checkRetype()
    if (this._guideWindow.status() === 'ended') return this._guideWindow.endedCaptures(key)
    return this._idleCapturesKey(key)
  }

  /** See `Tool.hasArmedGesture`. A live gesture (`capturingInput()`) is
   *  armed, same as ever — but so is an idle typed buffer, an idle rescale recall
   *  with nothing yet typed (a bare digit is still one keystroke away from
   *  reopening the rescale prompt), and a persisted idle plane lock: Escape
   *  must dismiss any of these BEFORE it's allowed to pop a component/group
   *  edit context (tape-measure-rework part 2 / component-edit-parity.md
   *  phase A2's precedence). */
  hasArmedGesture(): boolean {
    return this.capturingInput() || this.typed !== '' || this._recall !== null || this.idlePlaneLock !== null || this._endedText !== ''
  }

  /** See `Tool.snapProjected` — two meanings, one per stage that can produce
   *  a projected result:
   *  - `measure`: true when the last snap landed off a frozen `_gesturePlane`
   *    and was projected onto it (`_measureTarget`, WP-5). False whenever no
   *    plane is frozen or the snap already sat on the frozen plane.
   *  - `parallel`: true when the last cursor point sits off the resolved
   *    offset plane (any of `_resolveOffsetPlane`'s cases 1-3) — the offset
   *    kept is the cursor's component along the plane's in-plane direction
   *    `u`, not its literal position, so the guide's origin does not pass
   *    through the point the cursor is actually over (`_updateParallelOrigin`).
   *    False when no plane is resolved (free 2-D offset — case 4), or the
   *    cursor sits exactly on the resolved plane already.
   *  False outside both stages. */
  snapProjected(): boolean {
    return this._snapProjected
  }

  /**
   * Constrain snapping to the gesture's frozen plane (design §6 bullet 2):
   * - `parallel` mid-gesture (WP-4): `_resolveOffsetPlane`, resolved LIVE from
   *   `ray` (not a cached stage field — the whole point of the face-anchor
   *   fix is that case 3 tracks the CURRENT cursor ray, not a frozen one), if
   *   it found one — `constraintPlane` through `edgePoint` (always on the
   *   resolved plane by construction) PLUS `anchor: edgePoint` so the
   *   inference engine's anchor-dependent candidates resolve against it, PLUS
   *   `offPlanePoints: true` in every one of the three plane-yielding cases —
   *   an off-plane candidate (endpoint/midpoint/center/etc.) stays reachable
   *   instead of being filtered out; `_updateParallelOrigin` is what actually
   *   consumes it, keeping only the candidate's projection along the
   *   resolved `u` (see `snapProjected`'s doc) rather than re-homing onto a
   *   new plane through it or presenting the raw point as the literal
   *   target. Deliberately NEVER a `lockAxis` field here even when
   *   `offsetLock` is set: the kernel's axis-lock (`SnapLock::Axis`) is
   *   unconstrained by any plane and would fight `constraintPlane` — the
   *   offset direction is enforced purely by `constraintPlane` plus the
   *   TS-side `signedOffsetAlong` projection in `_updateParallelOrigin`.
   *   `offPlanePoints` does not change this reasoning: the kept offset
   *   direction (`u`) is, by construction, never a direction the kernel-side
   *   axis-lock or the TS-side projection above discards or restricts, so
   *   there is no analogous collapse risk here the way there is in `measure`
   *   stage below — this was verified analytically during design review and
   *   deliberately is NOT something to "test" by adding a `lockAxis` field to
   *   this branch. No resolved plane → unconstrained (today's free 2-D
   *   offset).
   * - `measure` mid-gesture (WP-5, revised by the locked-axis-projection
   *   fix): while `lockAxis` is null, ALWAYS `anchor: p0` — the point the
   *   gesture started from — so the inference engine's soft 5°-cone
   *   `SnapKind::OnAxis` candidates (a from-point measurement's pull toward
   *   the drawing axes) become available; when `_gesturePlane` is ALSO
   *   frozen, `constraintPlane` PLUS `offPlanePoints: true` too — the plane
   *   no longer FILTERS candidates, it PROJECTS them (`_measureTarget` does
   *   the actual projecting, once the snap comes back); no frozen plane →
   *   the `constraintPlane`/`offPlanePoints` pair is simply omitted (today's
   *   unconstrained/angled behavior). While `lockAxis` IS held, this returns
   *   `null` outright — no `anchor`, no `lockAxis`, no `constraintPlane`, no
   *   `offPlanePoints` at all. Both `anchor` and `lockAxis` have to be
   *   dropped TOGETHER, not just `lockAxis`: `anchor` independently gates
   *   the kernel's own soft-axis-preference candidates (a ~5° cone around
   *   each drawing axis, unrelated to which axis is explicitly locked here),
   *   which would otherwise both COMPETE with a real-geometry snap near the
   *   locked direction and — worse — return a numerically WRONG position for
   *   it (verified empirically: aiming dead-on at a real edge 2.0m away
   *   returned an axis-soft-cone candidate at 1.9795m instead). The
   *   kernel's own `SnapLock::Axis` (what `lockAxis` used to feed) then
   *   compounds this by unconditionally force-projecting whichever candidate
   *   wins onto the locked axis line before returning it — so the fix
   *   doesn't just drop `lockAxis`, it has `_measurePoint` project a
   *   genuinely free/unconstrained kernel result onto the locked axis
   *   itself, in TS. That projection must be applied AFTER an unbiased
   *   snap, not layered on top of the kernel's own axis-biased one, or the
   *   same competition/corruption problem recurs one level up — which is
   *   also why a held `lockAxis` suppresses `constraintPlane`/
   *   `offPlanePoints` too: there is nothing left in this method's return
   *   value to combine a plane constraint with in the first place.
   * - `pendingRescale` mid-gesture: `_gesturePlane`, if the first click
   *   resolved one (else unconstrained) — no `anchor`/`lockAxis`: the
   *   gesture is already over, only the confirmation dialog is live.
   * - Idle: the idle lock is FREE (no constraint — the locked plane is
   *   derived FROM the first click, same rationale as the draw tools);
   *   absent a lock, a top-level hover over a non-ground sketch previews
   *   its plane so the first click lands precisely on it.
   */
  snapConstraint(ray: Ray): SnapConstraint | null {
    if (this.stage.kind === 'parallel') {
      const { edgePoint, edgeDir, faceAnchor } = this.stage
      const resolved = this._resolveOffsetPlane(edgeDir, edgePoint, faceAnchor, ray)
      if (resolved !== null) {
        return {
          anchor: edgePoint,
          constraintPlane: { point: edgePoint, normal: resolved.normal },
          offPlanePoints: true,
        }
      }
      return null
    }

    if (this.stage.kind === 'measure') {
      if (this.lockAxis !== null) {
        // The lock reaches the kernel as every other tool's does: the
        // anchor and the locked axis. The kernel then answers a point on the
        // lock line (a reference's station, or the point nearest the ray),
        // or the anchor itself when the pointer cannot choose along the lock
        // (seen end-on), which is the blocked state
        // (`viewport/lockEndOn.ts`).
        return { anchor: this.stage.p0, lockAxis: this.lockAxis }
      }
      if (this.lockDir !== null) return { anchor: this.stage.p0, lockDirection: this.lockDir }
      const constraint: SnapConstraint = { anchor: this.stage.p0 }
      if (this._gesturePlane !== null) {
        constraint.constraintPlane = { point: this._gesturePlane.origin, normal: this._gesturePlane.normal }
        constraint.offPlanePoints = true
      }
      return constraint
    }

    if (this.stage.kind !== 'idle') {
      // `pendingRescale`: no active gesture left to anchor/lock against.
      if (this._gesturePlane !== null) {
        return { constraintPlane: { point: this._gesturePlane.origin, normal: this._gesturePlane.normal } }
      }
      return null
    }

    if (this.idlePlaneLock !== null) return null

    const handle = this._sketchPickCache.pickFor(this.wasmScene, ray)
    if (handle !== null) {
      const plane = this._sketchPlane(handle)
      if (plane !== null && !plane.ground) {
        return { constraintPlane: { point: plane.origin, normal: plane.normal } }
      }
    }
    return null
  }

  // ── Tool interface ──────────────────────────────────────────────────────

  /** Whether the cursor that placed the parallel guide's current offset was
   *  a FREE pick (displayedValue.ts) — false until the first move, so a
   *  click straight after the edge tap keeps its exact (zero) offset. */
  private _parallelCursorFree = false

  onPointerMove(snap: Snap | null, ray: Ray): void {
    this._hoverCrossing = this.stage.kind === 'idle' && isCrossingSnap(snap)
      ? { piercesFace: snap?.piercesFace === true }
      : null
    // Judged before the no-snap return: in a side view the ground is
    // edge-on and empty space answers no snap at all.
    if (this._judgeEndOn(snap, ray)) {
      if (this.stage.kind === 'measure') {
        // No length from the pointer: no line, no number (a typed entry
        // still shows), and no stale second point for a typed distance to
        // take its direction from (it runs along the lock).
        this.stage.p1 = this.stage.p0
        this.stage.onGeometry = false
        this.stage.p1Attribution = null
        this.stage.p1Stamp = null
        this._clearPreviewLine()
        if (this.typed !== '') this._pushReadout(this._typedReadout(), false)
        else this._pushReadout('', false)
      }
      return
    }
    if (snap === null) return

    if (this.stage.kind === 'parallel') {
      this.stage.lastRay = ray
      // `_updateParallelOrigin` now owns `_snapProjected` for this stage (the
      // offset-plane-projection fix) — no unconditional reset here.
      this._parallelCursorFree = isFreePick(snap)
      this._updateParallelOrigin([snap.x, snap.y, snap.z])
      // WP-7 item 2: retry a Shift latch that was degenerate at press time
      // (cursor still on the edge) now that the cursor has moved.
      if (this._shiftLatchPending) this._tryShiftLatch()
      return
    }

    if (this.stage.kind === 'measure') {
      this.stage.p1 = this._measurePoint(snap, ray)
      this.shiftHold.observe(this.stage.p0, this.stage.p1, snap)
      this.stage.onGeometry = snapOnGeometry(snap, this._measureLock() !== null ? this.stage.p0 : undefined)
      this.stage.p1Attribution = this._attribution(snap)
      // Only an owner is watched: a hovered axis, origin, guide or crossing
      // names none, and an unrelated write must not end the measurement.
      this.stage.p1Stamp = this.stage.onGeometry && this.stage.p1Attribution !== null
        ? this._hoverStamp(this.stage.p1Attribution)
        : null
      this._updatePreviewLine()
      this._reportDistanceOrTyped(this.stage.p0, this.stage.p1)
      // WP-7 item 2: same retry as the parallel branch above (degenerate
      // p1 === p0 at press time).
      if (this._shiftLatchPending) this._tryShiftLatch()
    }
  }

  onPointerDown(snap: Snap | null, ray: Ray): void {
    if (snap === null) {
      // A press with no snap still closes the guide-recall window like the
      // other tools' presses do (review D17).
      if (this.stage.kind === 'idle') {
        this._clearGuideRecall()
        this._clearEnded()
        // The idle typed buffer goes with the window, as on a press with a
        // snap; its readout is cleared with it.
        if (this.typed !== '') {
          this.typed = ''
          this._pushReadout('', false)
        }
      }
      return
    }

    if (this.stage.kind === 'idle') {
      // Starting any new gesture invalidates whatever was previously
      // recalled (tape-measure-rework part 2) — the old measurement's world
      // points are about to be superseded as "the last thing measured".
      this._recall = null
      this._clearGuideRecall()
      this._clearEnded()
      this.typed = ''
      this._lastCommitted = null
      this.shiftHold.reset()

      // Freeze the gesture's plane (design §6 bullet 2), BEFORE branching
      // into parallel/measure mode, so it constrains snapping for either.
      this._gesturePlane = this._resolveGesturePlane(ray, [snap.x, snap.y, snap.z])

      // Shop-mode playtest (parts-only Tape): measure-only mode never creates
      // a guide, so PARALLEL-guide mode — an edge tap starting a sideways
      // offset drag instead of a measurement — is pure confusion in a
      // read-only inspector. Force straight point-to-point measure there: an
      // edge/axis/guide tap measures FROM the picked point like any other.
      // The editor (`_measureOnly` false) keeps SketchUp's full parallel mode,
      // except at an edge crossing: that snap names a POINT (it carries the
      // first edge's provenance only incidentally), so it measures from the
      // crossing instead of offsetting whichever edge ranked first.
      const edge = this._measureOnly || isCrossingSnap(snap) ? null : this._tryResolveEdge(snap)
      if (edge !== null) {
        const { edgePoint, edgeDir } = edge
        // WP-4: a frozen `_gesturePlane` that disagrees with the picked edge
        // is no longer dropped here — `_resolveOffsetPlane` (called by
        // `_updateParallelOrigin` below) derives the nearest edge-containing
        // plane from it instead, falling back to unconstrained only if that
        // derivation itself degenerates. `offsetLock` always starts clear at
        // the top of a new gesture.
        this.offsetLock = null
        this.offsetHold = null
        this._offsetAxisRejectedHint = null
        this._parallelCursorFree = false
        this.stage = {
          kind: 'parallel',
          edgePoint,
          edgeDir,
          origin: edgePoint,
          offsetPlane: null,
          faceAnchor: this._resolveFaceAnchor(ray, edgePoint, edgeDir),
          lastRay: ray,
          lastCursor: edgePoint,
          sourceMoved: this._watchSource(snap),
        }
        this._updateParallelOrigin(edgePoint)
        this._notifyGesturePoints([edgePoint])
        return
      }

      // `p0` is the very point `_gesturePlane` (if any) was resolved
      // through, so it's on that plane by construction — no projection
      // needed here, unlike a later measure-stage snap.
      const p0: [number, number, number] = [snap.x, snap.y, snap.z]
      const p0OnGeometry = snapOnGeometry(snap)
      const p0Attribution = this._attribution(snap)
      this.lockAxis = null
      this.lockDir = null
      this._snapProjected = false
      this.stage = {
        kind: 'measure', p0, p0OnGeometry, p0Attribution,
        // Only an owner is watched, as for the second point.
        p0Stamp: p0OnGeometry && p0Attribution !== null ? this._anchorStamp(p0Attribution) : null,
        p1: p0, onGeometry: p0OnGeometry, p1Attribution: p0Attribution,
      }
      this._updatePreviewLine()
      this._notifyGesturePoints([p0])
      return
    }

    if (this.stage.kind === 'parallel') {
      // A guide placed by a free cursor lands at the DISPLAYED offset, as if
      // typed (side from the cursor, magnitude from the readout). A guide
      // placed from a hard snap keeps its exact origin.
      if (this._parallelCursorFree) {
        const rel = subV3(this.stage.origin, this.stage.edgePoint)
        const relLen = Math.sqrt(rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2])
        const shown = displayedLength(relLen)
        if (relLen >= 1e-9 && shown > 0) {
          this._commitFromTyped(shown)
          return
        }
      }
      this._commitParallelGuide(this.stage.origin, this.stage.edgeDir)
      return
    }

    if (this.stage.kind === 'measure') {
      // A lock seen end-on: the click does nothing and the measurement stays
      // open; a typed distance or a hovered reference still sets the length.
      if (this._judgeEndOn(snap, ray)) return
      // A click on the first point itself under a held lock (the kernel
      // answers the anchor when the ray is over it) is a zero-length
      // measurement: ignored, with no guide, no history entry and no toast.
      if (this._measureLock() !== null && isLockLinePoint(snap, this.stage.p0)) {
        const { p0: from } = this.stage
        if (snap.x === from[0] && snap.y === from[1] && snap.z === from[2]) return
      }
      // The raw snap's on-geometry-ness (`snapOnGeometry(snap)`), NEVER the
      // projected point's — see the module doc's WP-5 paragraph and the
      // rescale-arm guard in `_commitFromTyped`. `_measurePoint` here is
      // purely about WHERE the endpoint lands, not what it commits as — and
      // it's the SAME method `onPointerMove`'s preview just called, so a
      // click always commits to exactly the point the preview was showing.
      const { p0, p0OnGeometry, p0Attribution } = this.stage
      let p1 = this._measurePoint(snap, ray)
      const p1OnGeometry = snapOnGeometry(snap, this._measureLock() !== null ? p0 : undefined)
      // A free-space endpoint (where a guide is dropped) lands at the
      // DISPLAYED distance along p0 -> p1, exactly as a typed distance does
      // (`_commitFromTyped`). A point on real geometry is a measurement of
      // that geometry and stays exact.
      if (!p1OnGeometry && isFreePick(snap, p0)) {
        const rel = subV3(p1, p0)
        const relLen = Math.sqrt(rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2])
        const shown = displayedLength(relLen)
        if (relLen >= 1e-9 && shown > 1e-6) {
          p1 = pointAlong(p0, [rel[0] / relLen, rel[1] / relLen, rel[2] / relLen], shown)
        }
      }
      const p1Attribution = this._attribution(snap)
      // A real second click (not a typed distance — `_commitFromTyped` never
      // calls this) — remember it for the retroactive-rescale recall
      // (tape-measure-rework part 2) before committing.
      this._rememberMeasurement(p0, p0OnGeometry, p0Attribution, p1, p1OnGeometry, p1Attribution)
      this._commitMeasure(p0, p1, p1OnGeometry)
      // Shop-mode playtest ("move a tape point"): keep the committed endpoints
      // (with each end's on-geometry/attribution) so a HELD grab on either
      // marker can re-place it from the other — captured AFTER `_commitMeasure`
      // has reset the stage, since these locals outlive it.
      this._lastCommitted = { p0, p0OnGeometry, p0Attribution, p1, p1OnGeometry, p1Attribution }
    }
  }

  /** Say why an entry holding a number could not be committed. */
  private _refuse(entry: string): void {
    const refusal = refusalFor(entry)
    if (refusal !== null) this.onToast(refusal)
  }

  onKey(ev: KeyboardEvent): void {
    if (ev.key === 'Escape') {
      // A pending rescale confirmation: Escape is the dialog's "Cancel" —
      // reverts to the normal guide behavior (design tool-parity §3), never
      // a bare abort that would silently drop the typed distance entirely.
      if (this.stage.kind === 'pendingRescale') {
        this.cancelRescale()
        return
      }
      // Idle with an OPEN retroactive-rescale typed buffer (tape-measure-
      // rework part 2): Escape dismisses the buffer FIRST, restoring the
      // frozen original reading, and leaves the recall itself intact so a
      // fresh digit can re-arm it — an extra Escape press only pops a
      // component/group edit context (via `hasArmedGesture`, below) once
      // this buffer (and any persisted reading/idle-plane-lock) is gone.
      // `this._recall` is guaranteed non-null here: only `_idleCapturesKey`
      // — which itself requires `_recall !== null` — can have opened the
      // buffer.
      if (this.stage.kind === 'idle' && this.typed !== '') {
        this.typed = ''
        this._pushReadout(this._recall !== null ? formatLength(this._recall.dist) : this._lastReadout, true)
        return
      }
      // Idle with an active plane lock: Escape clears the lock FIRST — only
      // a second Escape (already idle, unlocked) is a no-op cancel (mirrors
      // the draw tools' idle plane lock — design §6 bullet 2).
      if (this.stage.kind === 'idle' && this.idlePlaneLock !== null) {
        this.idlePlaneLock = null
        return
      }
      // Aborting an in-progress gesture keeps the plane lock: the lock is an
      // idle aiming choice, cleared only by an idle Escape or toggle
      // (parity with the draw tools).
      const lock = this.idlePlaneLock
      this.cancel()
      this.idlePlaneLock = lock
      return
    }

    // While a rescale confirmation is pending, only Escape (above) and the
    // dialog's own buttons (`confirmRescale`/`cancelRescale`) resolve it —
    // no stray keystroke should start building a new VCB buffer underneath it.
    if (this.stage.kind === 'pendingRescale') return

    if (this.stage.kind === 'idle') {
      // The guide's retype window ended: typed keys show blocked, Enter does
      // nothing (D39).
      this._checkRetype()
      if (this._guideWindow.status() === 'ended' && this._guideWindow.endedCaptures(ev.key)) {
        this._showEnded(this._guideWindow.endedKey(ev.key))
        return
      }

      // An OPEN retroactive-rescale typed buffer (tape-measure-rework part 2)
      // owns the keyboard FIRST — before the arrow-key plane-lock check
      // below ever runs. Without this ordering, an arrow key pressed mid-
      // entry (e.g. the buffer shows "5", Enter not pressed yet) would
      // silently set `idlePlaneLock` and do nothing to the open buffer — no
      // feedback, no relationship to what the user was doing (unlike
      // `MoveTool.onKey`'s idle branch, which `return`s unconditionally
      // before reaching its own arrow-key logic whenever a competing idle
      // feature is active). Checking here first makes an arrow key a
      // harmless no-op while a buffer is open instead: `_idleCapturesKey`
      // doesn't own arrow keys once `typed !== ''` (only Enter/digit/unit-
      // suffix/Backspace are), so the guard below just returns.
      if (this.typed !== '') {
        if (!this._idleCapturesKey(ev.key) && !extendsEntry(this.typed, ev.key)) return
        if (ev.key === 'Enter') {
          const meters = parseLengthToMeters(this.typed)
          if (this._guideRecall !== null) {
            // An unparseable value is refused with its reason (`_refuse`), as it is mid-gesture.
            if (meters !== null) this._retypeGuide(meters, this.typed)
            else this._refuse(this.typed)
          } else if (meters !== null) this._armRescaleFromRecall(meters)
          else this._refuse(this.typed)
          return
        }
        this.typed = typeInto(this.typed, ev.key, (b, k) => editLengthBuffer(b, k, getLengthUnit()))
        if (this.typed === '') {
          // Buffer fully backspaced away — restore the frozen original reading.
          this._pushReadout(this._recall !== null ? formatLength(this._recall.dist) : this._lastReadout, true)
        } else {
          this._pushReadout(this._typedReadout(), false)
        }
        return
      }

      // Idle plane lock via arrow keys (design §6 bullet 2) — consumed by
      // neither hover nor preview, only by the next first click. Only
      // reached with NO typed buffer open (see above): an arrow key can
      // legitimately lock/release the plane here, since there's no
      // in-progress typed entry for it to interfere with.
      if (ev.key === 'ArrowRight' || ev.key === 'ArrowLeft' || ev.key === 'ArrowUp' || ev.key === 'ArrowDown') {
        this.idlePlaneLock = nextIdlePlaneLock(this.idlePlaneLock, ev.key)
        return
      }
      // Retroactive-rescale recall (tape-measure-rework part 2): only a key
      // `_idleCapturesKey` actually owns gets to touch the typed buffer —
      // everything else (tool-switch shortcuts, etc.) falls through
      // untouched. `typed === ''` here (the branch above already returned
      // otherwise), so this only ever OPENS a fresh buffer with a digit/`.`.
      if (!this._idleCapturesKey(ev.key)) return
      this.typed = typeInto(this.typed, ev.key, (b, k) => editLengthBuffer(b, k, getLengthUnit()))
      this._pushReadout(this._typedReadout(), false)
      return
    }

    // Mid-gesture offset-axis lock, `parallel` stage only (WP-4) — mirrors
    // MoveTool's mid-gesture `lockAxis` toggle/release.
    if (
      this.stage.kind === 'parallel' &&
      (ev.key === 'ArrowRight' || ev.key === 'ArrowLeft' || ev.key === 'ArrowUp' || ev.key === 'ArrowDown')
    ) {
      const requested = arrowToAxis(ev.key)
      if (requested === null) {
        // ArrowDown → clear, same as MoveTool.
        this.offsetLock = null
        this.offsetHold = null
        this._offsetAxisRejectedHint = null
        // WP-7 item 2: an explicit arrow always supersedes/clears Shift
        // provenance — this is a real lock change, not the rejection no-op
        // just below, which must leave a live Shift lock untouched.
        this._shiftAxisLock = false
        this._shiftLatchPending = false
        this._updateParallelOrigin(this.stage.lastCursor)
        return
      }

      const frame = getDrawingAxes(this.wasmScene)
      const viable = viableOffsetAxes(this.stage.edgeDir, frame)
      if (!viable[requested]) {
        // Runs along the edge — no-op the lock, but surface why the
        // keypress didn't do anything rather than swallowing it silently.
        // A pure hint-only no-op (WP-7 item 2): deliberately does NOT touch
        // `offsetLock`/`_shiftAxisLock`/`_shiftLatchPending` — a live Shift
        // lock survives a rejected arrow untouched.
        const others = ([0, 1, 2] as const).filter((i) => i !== requested && viable[i])
        const rejectedCap = axisLockColorNameCapitalized(requested)
        const [first, second] = others.map((i) => axisLockColorName(i))
        this._offsetAxisRejectedHint =
          second !== undefined
            ? t`${rejectedCap} runs along this edge — lock ${first} or ${second} instead.`
            : t`${rejectedCap} runs along this edge — lock ${first} instead.`
        return
      }

      this.offsetLock = this.offsetLock === requested ? null : requested
      this.offsetHold = null
      this._offsetAxisRejectedHint = null
      // WP-7 item 2: see the ArrowDown branch's comment above.
      this._shiftAxisLock = false
      this._shiftLatchPending = false
      this._updateParallelOrigin(this.stage.lastCursor)
      return
    }

    // Mid-gesture distance-axis lock, `measure` stage only (WP-5) — mirrors
    // MoveTool's mid-gesture `lockAxis` toggle/release exactly. Unlike the
    // `parallel`-stage handling above, there is no source edge to run
    // along, so every arrow is viable: no rejection case here.
    if (
      this.stage.kind === 'measure' &&
      (ev.key === 'ArrowRight' || ev.key === 'ArrowLeft' || ev.key === 'ArrowUp' || ev.key === 'ArrowDown')
    ) {
      const requested = arrowToAxis(ev.key)
      this.lockAxis = requested === null || requested === this.lockAxis ? null : requested
      this.lockDir = null
      // The next pointer event judges the new lock.
      this.endOn.clear(this.preview)
      // WP-7 item 2: an explicit arrow always supersedes/clears Shift
      // provenance, same as the `parallel`-stage branch above.
      this._shiftAxisLock = false
      this._shiftLatchPending = false
      return
    }

    if (ev.key === 'Enter') {
      const meters = parseLengthToMeters(this.typed)
      if (meters !== null) this._commitFromTyped(meters)
      else if (this.typed !== '') this._refuse(this.typed)
      return
    }

    if (isEntryKey(this.typed, ev.key, isLengthInputKey)) {
      this.typed = typeInto(this.typed, ev.key, (b, k) => editLengthBuffer(b, k, getLengthUnit()))
      this._pushReadout(this._typedReadout(), false)
    }
  }

  /** The typed-buffer readout, suffixed for metric formats (imperial tokens
   * like `'`/`"` are already visible in the buffer itself). */
  private _typedReadout(): string {
    return typedLengthReadout(this.typed)
  }

  cancel(): void {
    this.idlePlaneLock = null
    this._recall = null
    this._clearGuideRecall()
    this._clearEnded()
    this._lastCommitted = null
    this._resetToIdle('clear')
    // Shop-mode adversarial review finding 3: `cancel()` (an explicit Esc,
    // or `onDocumentReset()` below on a doc swap) previously left the last
    // `OnGesturePoint` firing's markers on screen — nothing committed, so
    // nothing should still be pointing at fixed world coordinates that may
    // no longer mean anything (a swapped document reuses dense ids for
    // unrelated geometry). `_commitParallelGuide`/`_commitMeasure` do NOT
    // get this treatment: they notify their own final `[p0, p1]` BEFORE
    // calling `_resetToIdle('freeze')`, and those markers are meant to
    // persist alongside the frozen readout until the tool switches away
    // (tape-measure-rework part 1) — only a genuine abort clears them.
    this._notifyGesturePoints([])
  }

  /** Shop-mode playtest ("move a tape point"): the two endpoints of the last
   *  COMPLETED measurement — the persistent markers currently on screen —
   *  or `null` when idle with nothing committed (or mid-gesture). The
   *  Viewport projects these to screen to decide whether a HELD press landed
   *  on one, then calls `beginMoveEndpoint` to grab it. Order matches the
   *  markers: index 0 is `p0`, index 1 is `p1`. */
  getMovableEndpoints(): { points: readonly (readonly [number, number, number])[] } | null {
    // In-progress: the single placed point (p0) can be grabbed to RELOCATE it
    // before the second point is placed — a hold on the just-placed point
    // must move it, not drop the second point (shop-mode playtest).
    if (this.stage.kind === 'measure') return { points: [this.stage.p0] }
    // Completed: either endpoint of the last measurement can be re-placed.
    if (this.stage.kind === 'idle' && this._lastCommitted !== null) {
      return { points: [this._lastCommitted.p0, this._lastCommitted.p1] }
    }
    return null
  }

  /** Shop-mode playtest ("move a tape point"): re-place endpoint `grabbed`
   *  (0 = `p0`, 1 = `p1`) of the last committed measurement. Seeds a fresh
   *  measure gesture anchored at the OTHER (fixed) endpoint — carrying that
   *  end's own on-geometry/attribution forward untouched — so the loupe's
   *  subsequent drag positions the grabbed endpoint and the release commits a
   *  new measurement between the fixed point and wherever the grab landed.
   *  Mirrors `onPointerDown`'s idle→measure branch, minus the pick (the
   *  anchor is a stored point, not a fresh snap); no plane is frozen, since
   *  Shop Mode's parts-only measure never needs one. No-op unless there is a
   *  committed measurement to move. */
  beginMoveEndpoint(grabbed: 0 | 1): void {
    // In-progress single point (only index 0 exists): there is no other
    // endpoint to re-measure from, so relocate it by clearing back to idle —
    // the loupe's release then re-places p0 fresh at the new spot, instead of
    // treating the grab as the SECOND click of a measurement (shop-mode
    // playtest: a hold on the just-placed point dropped a second point).
    if (this.stage.kind === 'measure') {
      this.cancel()
      return
    }
    const lc = this._lastCommitted
    if (this.stage.kind !== 'idle' || lc === null) return
    const fixed = grabbed === 0
      ? { p: lc.p1, onGeometry: lc.p1OnGeometry, attribution: lc.p1Attribution }
      : { p: lc.p0, onGeometry: lc.p0OnGeometry, attribution: lc.p0Attribution }
    this._recall = null
    this._lastCommitted = null
    this._gesturePlane = null
    this.lockAxis = null
    this.lockDir = null
    this._snapProjected = false
    this.stage = {
      kind: 'measure',
      p0: fixed.p, p0OnGeometry: fixed.onGeometry, p0Attribution: fixed.attribution,
      p1: fixed.p, onGeometry: fixed.onGeometry, p1Attribution: fixed.attribution,
    }
    this._updatePreviewLine()
    this._notifyGesturePoints([fixed.p])
  }

  /** The document changed under an idle recall (undo/redo/explicit delete):
   *  the saved world points may no longer describe anything real, so both
   *  the recall and its frozen reading go. Mirrors `MoveTool.disarmArray`'s
   *  contract for the same three commands.
   *
   *  Guarded against an ALREADY-ARMED rescale confirmation
   *  (`this.stage.kind === 'pendingRescale'`): that dialog is a user
   *  decision in progress, not idle state — it does NOT intercept
   *  Undo/Redo/Delete itself (only Escape does, via `onKey`), so a stray one
   *  of those while it's open must not silently corrupt it. Without this
   *  guard, clicking the dialog's Confirm afterward would apply the
   *  precomputed `factor` with zero re-validation — exactly what this method
   *  exists to prevent — and Cancel's `fromRecall` branch would find
   *  `_recall` already `null` and skip restoring the frozen reading,
   *  permanently blanking the widget instead. An Undo/Redo/Delete that
   *  happens while the confirmation is open leaves it completely untouched;
   *  the user still has to explicitly Confirm or Cancel/Escape it.
   *  `_recall`/the frozen readout are only ever affected by document
   *  mutations that happen while genuinely idle with nothing armed — the
   *  only state this method's contract makes sense for. */
  forgetRecall(): void {
    if (this.stage.kind === 'pendingRescale') return
    // The host calls this before `endRetype`: an open guide window ends here
    // (typed keys after it show blocked) instead of being closed quietly.
    this.endRetype()
    if (this._recall === null && this._guideRecall === null && this._lastReadout === '' && this.typed === '' && this._endedText === '') return
    this._recall = null
    // A second disarm with text in the ended buffer clears the buffer too, so
    // the hidden box and the buffer agree (review D15).
    const hadEndedText = this._endedText !== ''
    this._clearGuideRecall(this._guideWindow.status() === 'ended' && !hadEndedText)
    this._endedText = ''
    this.typed = ''
    this._pushReadout('', false)
  }

  /** The host disarms (Undo, Redo, delete): the guide window ends, and typed
   *  keys after it show blocked (D38). */
  endRetype(): void {
    if (this.stage.kind !== 'idle' || !this._guideWindow.isOpen) return
    this._guideWindow.end()
    this._guideRecall = null
    this.typed = ''
    this._pushReadout('', false)
  }

  /** The document changed: a guide window another write made stale ends now,
   *  with no key needed, and its measurement clears (D37 b). */
  onDocumentChanged(): void {
    if (this._committing) return
    // A write from outside: an armed rescale's factor no longer holds once
    // what was measured changed, and a gesture ends as it does on Undo.
    if (this.stage.kind === 'pendingRescale') {
      if (this.stage.anchorsMoved()) this.dismissRescale()
      return
    }
    if (this.stage.kind !== 'idle') {
      this.onHistoryChanged()
      return
    }
    if (this._recall !== null && this._recall.generation !== this._generation()) {
      this._recall = null
      this.typed = ''
      this._pushReadout('', false)
    }
    if (!this._guideWindow.check()) return
    this._guideRecall = null
    this.typed = ''
    this._endedText = ''
    this._pushReadout('', false)
  }

  /** Key-time staleness (D37 a): a value half typed in the open window moves
   *  into the ended buffer, so the keys already typed are not lost. */
  private _checkRetype(): void {
    if (this.stage.kind !== 'idle' || !this._guideWindow.check()) return
    this._guideRecall = null
    const carried = this.typed
    this.typed = ''
    this._carryIntoEnded(carried)
  }

  private _carryIntoEnded(typed: string): void {
    let shown: string | null = null
    for (const ch of typed) shown = this._guideWindow.endedKey(ch)
    this._showEnded(shown)
  }

  /** Show the ended buffer in the error color; null hides the box. */
  private _showEnded(text: string | null): void {
    this._endedText = text ?? ''
    if (text === null) {
      this._pushReadout('', false)
      return
    }
    const blocked: BlockedEntry = { code: 'RetypeEnded', reason: t`Tape Measure already finished. Click to start again.` }
    this._lastReadout = ''
    this.onMeasurementCb(typedLengthReadout(text), { blocked })
  }

  /** Leave the ended state quietly (a press, Escape, a tool switch). */
  private _clearEnded(): void {
    if (this._endedText === '') return
    this._endedText = ''
    this._pushReadout('', false)
  }

  /** True during this tool's own writes, whose refresh is no outside write. */
  private _committing = false

  /** Stamps read for hovered points, good until the document's next change. */
  private _hoverStamps: { at: string; defs: DefStamps; owners: Map<string, string | null> } | null = null

  /** `_anchorStamp` for a pointer move: read once per owner and document
   *  state. */
  private _hoverStamp(attr: NonNullable<GeometryAttribution>): string | null {
    const generation = this._generation()
    if (generation === undefined) return this._anchorStamp(attr)
    const epoch = typeof this.wasmScene.document_epoch === 'function' ? this.wasmScene.document_epoch() : 0
    const at = `${generation}/${epoch}`
    if (this._hoverStamps?.at !== at) this._hoverStamps = { at, defs: new Map(), owners: new Map() }
    const { defs, owners } = this._hoverStamps
    const key = `${attr.kind}:${attr.kind === 'object' ? attr.object : attr.kind === 'instance' ? attr.instance : attr.sketch}`
    let stamp = owners.get(key)
    if (stamp === undefined) {
      stamp = this._anchorStamp(attr, defs)
      owners.set(key, stamp)
    }
    return stamp
  }

  /** Watches what the two ends of a measurement were picked on. */
  private _watchAnchors(a: GeometryAttribution, b: GeometryAttribution): () => boolean {
    const read = (): string => {
      const defs: DefStamps = new Map()
      return `${this._anchorStamp(a, defs)}/${this._anchorStamp(b, defs)}`
    }
    const was = read()
    return () => read() !== was
  }

  private _generation(): bigint | undefined {
    return typeof this.wasmScene.history_generation === 'function' ? this.wasmScene.history_generation() : undefined
  }

  /** The state of whatever an on-geometry point was picked on: its owner when
   *  the snap names one, else the whole model. `null` when it cannot be read. */
  private _anchorStamp(attr: GeometryAttribution, defs: DefStamps = new Map()): string | null {
    const scene = this.wasmScene
    const object = (id: bigint): string => (scene.node_is_live(0, id) ? nodeStamp(scene, { kind: 'object', id }, defs) : 'gone')
    const instance = (id: bigint): string => (scene.node_is_live(2, id) ? nodeStamp(scene, { kind: 'instance', id }, defs) : 'gone')
    const sketch = (id: bigint): string => {
      try {
        return String(scene.sketch_lines(id))
      } catch {
        return 'gone'
      }
    }
    try {
      if (attr?.kind === 'object') return object(attr.object)
      if (attr?.kind === 'instance') return instance(attr.instance)
      if (attr?.kind === 'sketch') return sketch(attr.sketch)
      return [
        ...Array.from(scene.object_ids(), object),
        ...Array.from(scene.instance_ids(), instance),
        ...Array.from(scene.sketch_ids(), sketch),
      ].join(';')
    } catch {
      return null
    }
  }

  /** Watches what the line a parallel guide is offset from was picked on. A
   *  drawing axis never moves. */
  private _watchSource(snap: Snap): () => boolean {
    if (snap.kind === 'on-axis') return () => false
    const attr = attributionOf(snap)
    if (snap.kind === 'on-guide') {
      // The snap names no guide, so any guide moved or gone counts; one added
      // does not.
      const read = (): string[] | null => {
        try {
          return Array.from(this.wasmScene.guide_ids(), (id) => `${id}:${String(this.wasmScene.guide_geometry(id))}`)
        } catch {
          return null
        }
      }
      const was = read()
      return () => {
        if (was === null) return false
        const now = new Set(read() ?? [])
        return was.some((guide) => !now.has(guide))
      }
    }
    const was = this._anchorStamp(attr)
    return () => was !== null && this._anchorStamp(attr) !== was
  }

  /** Undo or redo mid-gesture: when what a point or the source line was
   *  picked on changed or went, the gesture ends rather than work from
   *  nothing. */
  onHistoryChanged(): void {
    if (this.stage.kind === 'parallel') {
      if (!this.stage.sourceMoved()) return
      this._resetToIdle('clear')
      this._notifyGesturePoints([])
      return
    }
    if (this.stage.kind !== 'measure') return
    const { p0Stamp, p0Attribution, p1Stamp, p1Attribution } = this.stage
    const defs: DefStamps = new Map()
    const moved = (attr: GeometryAttribution, was: string | null | undefined): boolean =>
      was != null && this._anchorStamp(attr, defs) !== was
    if (!moved(p0Attribution, p0Stamp) && !moved(p1Attribution, p1Stamp)) return
    this._resetToIdle('clear')
    this._notifyGesturePoints([])
  }

  /** A new/loaded document replaced the Scene — rewind completely, parity
   *  with the draw tools' own `onDocumentReset`. */
  onDocumentReset(): void {
    this.cancel()
  }

  /**
   * Resolve the plane the gesture starting at `clickedPoint` should freeze
   * to (design §6 bullet 2): an active idle lock (through the clicked
   * point) beats sketch-hover adoption, mirroring the draw tools'
   * `_resolveClickTarget`. Returns null for ground/free-space (no
   * constraint — today's behavior).
   */
  private _resolveGesturePlane(ray: Ray, clickedPoint: [number, number, number]): DrawPlane | null {
    if (this.idlePlaneLock !== null) {
      const plane = axisDrawPlane(this.idlePlaneLock, clickedPoint, getDrawingAxes(this.wasmScene))
      return plane.ground ? null : plane
    }
    const handle = this._sketchPickCache.pickFor(this.wasmScene, ray)
    if (handle !== null) {
      const plane = this._sketchPlane(handle)
      if (plane !== null && !plane.ground) return plane
    }
    return null
  }

  /** A hovered sketch's plane where it is shown (posed, for a drawing of the
   *  open component). */
  private _sketchPlane(handle: bigint): DrawPlane | null {
    return planeFromSketch(this.wasmScene, handle, memberSketchInstance(this.wasmScene, this._editContext, handle))
  }

  /**
   * Resolve the offset PLANE (and along-plane direction `u`) the `parallel`
   * stage's offset should be measured in, for the source edge's unit
   * direction `d` through `edgePoint` (WP-4). Tries each source in order,
   * stopping at the first that produces a result; `null` means none apply —
   * the caller keeps today's free 2-D `perpComponent` offset unchanged.
   *
   * 1. Mid-gesture axis lock (`offsetLock`): the current drawing frame's
   *    axis at that index, projected off `d` via `offsetDirForAxis`. A
   *    `null` there (the axis runs along the edge — shouldn't normally
   *    happen, since `onKey` already rejects a non-viable axis before
   *    setting the lock, but defended here anyway) falls through to 2.
   * 2. Frozen idle plane lock (`_gesturePlane`): its normal projected off
   *    `d` via `offsetPlaneNormal` — the nearest edge-containing plane. When
   *    `_gesturePlane`'s normal is ALREADY perpendicular to `d` (the edge
   *    already lay in that plane), `offsetPlaneNormal` returns it UNCHANGED
   *    by construction, so this reduces to exactly the old plane-freeze
   *    behavior in that case. This REPLACES the old `_edgeLiesInPlane`-based
   *    "drop the constraint on disagreement" branch: disagreement now
   *    derives a plane instead, only falling through to 3 if that
   *    derivation itself degenerates (the frozen normal runs exactly along
   *    the edge — no nearby coplanar plane exists to derive).
   * 3. The face anchored at the gesture's FIRST click (`faceAnchor`,
   *    resolved once by `_resolveFaceAnchor` at `onPointerDown`): engages
   *    ONLY while the LIVE `ray` still picks that SAME face — same
   *    object/face/instance handles (`_facePickMatchesAnchor`). The instant
   *    the cursor moves off that face, this case releases to case 4 (the
   *    free 2-D offset) instead of staying frozen to the first face
   *    regardless of where the cursor wanders (the old fixed-first-click-ray
   *    bug), and it does NOT re-adopt a different face found under a later
   *    ray — only the one face anchored at the first click ever engages for
   *    the whole gesture, never a substitute.
   *
   * `origin` in the returned plane is always `edgePoint` itself — valid by
   * construction, since every case's `normal` is perpendicular to `d` and
   * `edgePoint` sits on the source edge.
   */
  private _resolveOffsetPlane(
    d: V3,
    edgePoint: V3,
    faceAnchor: OffsetFaceAnchor | null,
    ray: Ray,
  ): { origin: V3; normal: V3; u: V3 } | null {
    if (this.offsetHold !== null) return this.offsetHold
    if (this.offsetLock !== null) {
      const frame = getDrawingAxes(this.wasmScene)
      const a = [frame.x, frame.y, frame.z][this.offsetLock]
      const u = offsetDirForAxis(d, a)
      if (u !== null) {
        const normal = normalizeV3(crossV3(d, u))
        if (normal !== null) {
          return { origin: edgePoint, normal, u }
        }
      }
      // Degenerate (shouldn't normally happen) — fall through to case 2.
    }

    if (this._gesturePlane !== null) {
      const normal = offsetPlaneNormal(d, this._gesturePlane.normal)
      if (normal !== null) {
        const u = normalizeV3(crossV3(normal, d))
        if (u !== null) {
          return { origin: edgePoint, normal, u }
        }
      }
    }

    if (faceAnchor !== null && this._facePickMatchesAnchor(ray, faceAnchor)) {
      return { origin: edgePoint, normal: faceAnchor.planeNormal, u: faceAnchor.u }
    }
    return null
  }

  /** Per-ray memo for `pick_face`, keyed on ray IDENTITY (`===`) — the
   *  Viewport builds a fresh `Ray` object per pointer event (see
   *  `SketchPickCache.pickFor` in drawPlane.ts for the same pattern), so
   *  reference identity is a valid per-event cache key. Keeps the same ray
   *  from being picked twice in a frame where both `onPointerMove` (via
   *  `_resolveFaceAnchor`'s callers) and `snapConstraint` consult case 3.
   *  Also keyed on `pickPolicyGeneration()`: an editing-scope push or a
   *  render-mode change re-picks for the same Ray. */
  private _facePickCache: { ray: Ray; gen: number; pick: RawFacePick | null } | null = null

  private _pickFaceFor(ray: Ray): RawFacePick | null {
    if (this._facePickCache !== null && this._facePickCache.ray === ray && this._facePickCache.gen === pickPolicyGeneration()) {
      return this._facePickCache.pick
    }
    const pick = this.wasmScene.pick_face(
      ray.origin[0], ray.origin[1], ray.origin[2],
      ray.direction[0], ray.direction[1], ray.direction[2],
    )
    let raw: RawFacePick | null = null
    if (pick !== undefined) {
      try {
        raw = {
          object: pick.object(),
          face: pick.face(),
          instance: pick.instance() ?? null,
          depth: pick.depth(),
        }
      } finally {
        pick.free()
      }
    }
    this._facePickCache = { ray, gen: pickPolicyGeneration(), pick: raw }
    return raw
  }

  /**
   * Resolve the face anchor for a `parallel` gesture's FIRST click (called
   * ONCE, from `onPointerDown`'s parallel branch only). `null` on any
   * failure — no eligible face to derive an offset plane from.
   *
   * 1. `pick_face` under `ray` — no hit → null.
   * 2. The hit face's world normal (`worldFaceNormal`) — unresolvable (a
   *    stale/degenerate instance pose) → null.
   * 3. Parallelism gate (existing check, unchanged): the normal must lie
   *    within `AXIS_ALONG_EDGE_SIN` of perpendicular to `edgeDir` — a face
   *    that runs along the edge can't usefully define an offset plane.
   * 4. Adjacency gate (NEW — closes a real gap the design review found): the
   *    hit point itself (`rayOrigin + pick.depth * rayDirection` — `depth`
   *    is a world-meter ray-parameter distance, and the ray's direction is
   *    already unit length, so this is an exact world-space point, verified
   *    against `crates/wasm-api/src/lib.rs`'s `FacePickJs::depth` and
   *    `Viewport.tsx`'s ray construction) must lie ON the face's plane
   *    through `edgePoint`, not just have a plane PARALLEL to the edge — a
   *    face that happens to be parallel but sits far from the edge (e.g. the
   *    far side of a different box) is rejected here, `FACE_ADJACENCY_EPS`
   *    tolerance.
   * 5/6. `offsetPlaneNormal`/cross-product `u` derivation, same as cases
   *    1/2 above — `null` on degeneracy.
   */
  private _resolveFaceAnchor(ray: Ray, edgePoint: V3, edgeDir: V3): OffsetFaceAnchor | null {
    const pick = this._pickFaceFor(ray)
    if (pick === null) return null

    const normal = worldFaceNormal(this.wasmScene, pick.object, pick.face, pick.instance)
    if (normal === null) return null

    if (Math.abs(dotV3(normal, edgeDir)) > AXIS_ALONG_EDGE_SIN) return null

    const hit: V3 = [
      ray.origin[0] + pick.depth * ray.direction[0],
      ray.origin[1] + pick.depth * ray.direction[1],
      ray.origin[2] + pick.depth * ray.direction[2],
    ]
    if (Math.abs(dotV3(normal, subV3(hit, edgePoint))) > FACE_ADJACENCY_EPS) return null

    const planeNormal = offsetPlaneNormal(edgeDir, normal)
    if (planeNormal === null) return null
    const u = normalizeV3(crossV3(planeNormal, edgeDir))
    if (u === null) return null

    return { object: pick.object, face: pick.face, instance: pick.instance, planeNormal, u }
  }

  /** Whether the LIVE `ray` still picks the SAME face `anchor` was resolved
   *  from — all three handles, including `instance` (the same object/face
   *  pair can recur under different instances of the same component
   *  definition, and those are NOT the same anchor). */
  private _facePickMatchesAnchor(ray: Ray, anchor: OffsetFaceAnchor): boolean {
    const pick = this._pickFaceFor(ray)
    return (
      pick !== null &&
      pick.object === anchor.object &&
      pick.face === anchor.face &&
      pick.instance === anchor.instance
    )
  }

  /**
   * Recompute the `parallel` stage's `offsetPlane` and `origin` for cursor
   * position `cursor`, then refresh the preview line and measurement
   * readout — shared by `onPointerMove` (a fresh cursor position) and
   * `onKey`'s mid-gesture axis-lock toggle (the last-seen cursor position,
   * so a lock change is visible immediately without waiting for the next
   * pointer move).
   *
   * When `_resolveOffsetPlane` resolves a plane, `origin` is
   * `edgePoint + signedOffsetAlong(cursor, edgePoint, u) * u` — the cursor
   * projected onto the resolved offset LINE (not just the plane), so the
   * guide always lands exactly along `u`. Otherwise, falls through to
   * today's free 2-D `perpComponent` offset, completely unchanged.
   */
  private _updateParallelOrigin(cursor: [number, number, number]): void {
    if (this.stage.kind !== 'parallel') return
    this.stage.lastCursor = cursor

    const resolved = this._resolveOffsetPlane(
      this.stage.edgeDir,
      this.stage.edgePoint,
      this.stage.faceAnchor,
      this.stage.lastRay,
    )
    this.stage.offsetPlane = resolved
    // Offset-plane-projection fix: the cursor's position off the resolved
    // plane is discarded — only its component along `u` is kept (below) —
    // so disclose that via `snapProjected()` whenever it's actually off the
    // plane, the same disclosure obligation `measure` stage already honors.
    this._snapProjected =
      resolved !== null &&
      Math.abs(dotV3(subV3(cursor, this.stage.edgePoint), resolved.normal)) > GROUND_PLANE_EPS

    let origin: [number, number, number]
    let offsetDist: number
    if (resolved !== null) {
      const t = signedOffsetAlong(cursor, this.stage.edgePoint, resolved.u)
      origin = [
        this.stage.edgePoint[0] + resolved.u[0] * t,
        this.stage.edgePoint[1] + resolved.u[1] * t,
        this.stage.edgePoint[2] + resolved.u[2] * t,
      ]
      offsetDist = Math.abs(t)
    } else {
      const rel = subV3(cursor, this.stage.edgePoint)
      const offset = perpComponent(rel, this.stage.edgeDir)
      origin = [
        this.stage.edgePoint[0] + offset[0],
        this.stage.edgePoint[1] + offset[1],
        this.stage.edgePoint[2] + offset[2],
      ]
      offsetDist = Math.sqrt(offset[0] * offset[0] + offset[1] * offset[1] + offset[2] * offset[2])
    }

    this.stage.origin = origin
    this._updatePreviewLine()
    // No numeric readout for parallel mode — SketchUp shows the offset
    // distance from the original edge; report that here.
    this._reportOffsetOrTyped(offsetDist)
  }

  /**
   * Try to latch a Shift-provenance axis lock for the CURRENT stage (WP-7
   * item 2). Returns `true` iff it set a lock; never called when the
   * stage's own lock field is already non-null (`setShiftHeld`/
   * `onPointerMove` both guard that).
   *
   * `parallel`: picks the VIABLE drawing axis whose offset direction
   * (`offsetDirForAxis`) is closest to the CURRENT effective offset
   * direction `uEff` — the resolved `offsetPlane.u` if one exists (so a
   * Shift latch at zero offset still works from a frozen-plane/face-derived
   * plane, not just an existing axis lock), else the free 2-D
   * `perpComponent` of `cursor − edgePoint` off the edge — so it locks
   * whichever axis the guide is ALREADY closest to running along, not an
   * arbitrary default. False if `uEff` itself is degenerate (cursor still
   * on the edge) — the caller sets `_shiftLatchPending` in that case.
   *
   * `measure`: picks the drawing axis most nearly aligned with `p1 − p0`
   * (no viability gate — every axis is viable for a from-point measurement,
   * same as the arrow-key path). False if `p1 === p0` (no direction yet).
   */
  private _tryShiftLatch(): boolean {
    if (this.stage.kind === 'parallel') {
      const { edgeDir, edgePoint, offsetPlane, lastCursor } = this.stage
      const uEff = offsetPlane !== null
        ? offsetPlane.u
        : normalizeV3(perpComponent(subV3(lastCursor, edgePoint), edgeDir))
      if (uEff === null) return false

      const frame = getDrawingAxes(this.wasmScene)
      // On a snap, an offset that runs along no axis is held as it is.
      const slant = this._parallelCursorFree ? null : offAxis(uEff, frame)
      const normal = slant === null ? null : normalizeV3(crossV3(edgeDir, slant))
      if (slant !== null && normal !== null) {
        this.offsetHold = { origin: edgePoint, normal, u: slant }
        this._shiftAxisLock = true
        this._shiftLatchPending = false
        this._offsetAxisRejectedHint = null
        this._updateParallelOrigin(this.stage.lastCursor)
        return true
      }
      const viable = viableOffsetAxes(edgeDir, frame)
      const axes: readonly V3[] = [frame.x, frame.y, frame.z]
      let best: 0 | 1 | 2 | null = null
      let bestAbsDot = -1
      for (const i of [0, 1, 2] as const) {
        if (!viable[i]) continue
        const u_i = offsetDirForAxis(edgeDir, axes[i])
        if (u_i === null) continue // shouldn't happen — `viable[i]` already guards this
        const d = Math.abs(dotV3(uEff, u_i))
        if (d > bestAbsDot) {
          bestAbsDot = d
          best = i
        }
      }
      // At least two axes are always viable (an edge can run along at most
      // one drawing axis), so `best` is non-null once `uEff` is defined.
      if (best === null) return false

      this.offsetLock = best
      this._shiftAxisLock = true
      this._shiftLatchPending = false
      this._offsetAxisRejectedHint = null
      this._updateParallelOrigin(this.stage.lastCursor)
      return true
    }

    if (this.stage.kind === 'measure') {
      const rel = subV3(this.stage.p1, this.stage.p0)
      const frame = getDrawingAxes(this.wasmScene)
      const slant = offAxis(this.shiftHold.shownFrom(this.stage.p0)?.dir ?? null, frame)
      if (slant !== null) {
        this.lockDir = slant
        this._shiftAxisLock = true
        this._shiftLatchPending = false
        return true
      }
      const axes: readonly V3[] = [frame.x, frame.y, frame.z]
      let best: 0 | 1 | 2 = 0
      let bestAbsDot = -1
      for (const i of [0, 1, 2] as const) {
        const d = Math.abs(dotV3(rel, axes[i]))
        if (d > bestAbsDot) {
          bestAbsDot = d
          best = i
        }
      }
      if (bestAbsDot < 1e-9) return false

      this.lockAxis = best
      this._shiftAxisLock = true
      this._shiftLatchPending = false
      return true
    }

    return false
  }

  // ── Private helpers ─────────────────────────────────────────────────────

  /**
   * Resolve a snap to a reference line (a point on it + its unit direction),
   * or null if the snap carries no line to be parallel to.
   *
   * Three sources qualify:
   * - a live world-Object edge (`elementKind === 'edge'`),
   * - a committed sketch edge (`elementKind === 'sketch-edge'`),
   * - a world axis or existing guide line (`kind === 'on-axis'` /
   *   `'on-guide'`): these carry no element handle at all — the kernel
   *   resolves them ANALYTICALLY (an infinite line, camera-independent) and
   *   hands back the on-line point plus the line's direction on the snap
   *   itself, which is everything parallel mode needs. Note the rendered
   *   axis geometry is irrelevant here: its per-frame clipped extent is a
   *   draw concern, never what the snap resolves against.
   *
   * An `endpoint` snap is a vertex, not a line, so it intentionally falls
   * through to measure mode (a simplification — SketchUp lets you start a
   * parallel guide from a vertex-snapped point on an edge too, but
   * distinguishing "vertex that happens to sit on an edge" needs more
   * inference-engine plumbing than this slice adds).
   *
   * Edge endpoints, component-instance members included, come from
   * `snapEdgeEndpoints` (snapEdge.ts), with this tool's edit context.
   */
  private _tryResolveEdge(
    snap: Snap,
  ): { edgePoint: [number, number, number]; edgeDir: [number, number, number] } | null {
    if ((snap.kind === 'on-axis' || snap.kind === 'on-guide') && snap.direction !== undefined) {
      const [dx, dy, dz] = snap.direction
      const len = Math.sqrt(dx * dx + dy * dy + dz * dz)
      if (len < 1e-9) return null // degenerate direction — fall back
      return {
        edgePoint: [snap.x, snap.y, snap.z],
        edgeDir: [dx / len, dy / len, dz / len],
      }
    }

    // The line where two owners' faces meet is a virtual edge: no stored
    // edge names it, but its two ends (carried by the snap) give the
    // direction, and a guide is only a line in space. Only the line itself
    // qualifies; its midpoint and ends are point snaps and measure.
    if (snap.kind === 'on-intersection-line' && snap.meetingLine !== undefined) {
      const [[ax, ay, az], [bx, by, bz]] = snap.meetingLine
      const dx = bx - ax, dy = by - ay, dz = bz - az
      const len = Math.sqrt(dx * dx + dy * dy + dz * dz)
      if (len < 1e-9) return null // degenerate line — fall back
      return {
        edgePoint: [snap.x, snap.y, snap.z],
        edgeDir: [dx / len, dy / len, dz / len],
      }
    }

    // A committed sketch line works as a guide reference too — the most
    // common case: a parallel guide off a just-drawn rectangle's edge.
    const endpoints = snapEdgeEndpoints(this.wasmScene, snap, this._editContext)
    if (endpoints === null) return null // stale/consumed — fall back

    const [[ax, ay, az], [bx, by, bz]] = endpoints
    const dx = bx - ax, dy = by - ay, dz = bz - az
    const len = Math.sqrt(dx * dx + dy * dy + dz * dz)
    if (len < 1e-9) return null // degenerate edge

    return {
      edgePoint: [snap.x, snap.y, snap.z],
      edgeDir: [dx / len, dy / len, dz / len],
    }
  }

  /**
   * Record (or drop) `_recall` for a real two-click measure commit
   * (tape-measure-rework part 2) — called only from `onPointerDown`'s
   * measure-stage second-click branch, never from `_commitFromTyped`'s typed
   * path (a typed endpoint is never "on geometry" by definition, so it would
   * never be eligible anyway). Eligible only when BOTH ends rest on real
   * geometry and the distance is non-degenerate — mirrors the same
   * `p0OnGeometry && onGeometry` gate `_commitFromTyped`'s live rescale-arm
   * already uses.
   */
  private _rememberMeasurement(
    p0: [number, number, number], p0OnGeometry: boolean, p0Attribution: GeometryAttribution,
    p1: [number, number, number], p1OnGeometry: boolean, p1Attribution: GeometryAttribution,
  ): void {
    const dx = p1[0] - p0[0], dy = p1[1] - p0[1], dz = p1[2] - p0[2]
    const dist = Math.sqrt(dx * dx + dy * dy + dz * dz)
    this._recall = (p0OnGeometry && p1OnGeometry && dist > 1e-6)
      ? { p0, p0Attribution, p1, p1Attribution, dist, generation: this._generation() }
      : null
  }

  /** Place a corrected parallel guide at `dist` from the tapped edge, along
   *  the remembered offset direction (see `_guideRecall`). */
  private _retypeGuide(dist: number, typed: string): void {
    const r = this._guideRecall
    if (r === null) return
    const origin = pointAlong(r.edgePoint, r.dir, dist)
    // The retype does not pass through `_resetToIdle` (the commit did), so
    // the entry buffer is spent here.
    this.typed = ''
    const outcome = this._guideWindow.apply(
      (hot) => this._addGuide(origin, hot.dir),
      (hot) => this._addGuide(hot.origin, hot.dir),
      (hot) => ({ ...hot, origin }),
    )
    if (outcome === 'stale') {
      // The window ended under the typed value: keep it, shown blocked.
      this._guideRecall = null
      this._carryIntoEnded(typed)
      return
    }
    if (outcome === 'failed') {
      // The typed value was refused (the old guide is back); don't show it.
      this._pushReadout('', true)
      return
    }
    if (outcome === 'closed') {
      // Nothing of ours to take back (the first commit never landed).
      const genBefore = this.wasmScene.history_generation()
      this._guideWindow.ownWrite(() => {
        if (this._addGuide(origin, r.edgeDir)) this._guideWindow.armFrom({ origin, dir: r.edgeDir }, genBefore)
      })
    }
    this._pushReadout(formatLength(dist), true)
  }

  private _clearGuideRecall(keepEnded = false): void {
    this._guideRecall = null
    if (!keepEnded) this._guideWindow.close()
  }

  /** Lay one guide line down; false (after a toast) when the kernel refused. */
  private _addGuide(origin: [number, number, number], dir: [number, number, number]): boolean {
    this._committing = true
    try {
      this.wasmScene.add_guide_line(origin[0], origin[1], origin[2], dir[0], dir[1], dir[2])
      this.onGuideCreated()
      return true
    } catch (err) {
      const raw = err instanceof Error ? err.message : String(err)
      this.onToast(t`Couldn't create guide line: ${raw}`)
      return false
    } finally {
      this._committing = false
    }
  }

  private _commitParallelGuide(origin: [number, number, number], dir: [number, number, number]): void {
    const edgePoint = this.stage.kind === 'parallel' ? this.stage.edgePoint : null
    this._commitParallelGuideAt(edgePoint, null, origin, dir)
  }

  private _commitParallelGuideAt(
    edgePoint: [number, number, number] | null,
    offsetDir: [number, number, number] | null,
    origin: [number, number, number],
    dir: [number, number, number],
  ): void {
    // Shop-mode playtest finding 3: the two fixed points of this gesture —
    // the tapped edge point, then the committed offset origin — regardless
    // of whether a guide actually gets created below (`_measureOnly`
    // suppresses the commit, never the UI). Read BEFORE `_resetToIdle()`
    // (this function's own last line) clears `this.stage`.
    if (this.stage.kind === 'parallel') this._notifyGesturePoints([this.stage.edgePoint, origin])
    // WP-7 item 1: Ctrl/Cmd's measure-only mode skips the guide entirely —
    // there is nothing else this commit does besides create it, so a
    // suppressed commit is just a return to idle. `_measureOnly` (shop-mode
    // playtest finding 2) is the SAME gate, permanently on.
    let placed = false
    const genBefore = this.wasmScene.history_generation()
    if (this.createGuides && !this._measureOnly) placed = this._guideWindow.ownWrite(() => this._addGuide(origin, dir))
    const guided = this.createGuides && !this._measureOnly
    this._resetToIdle()
    if (guided && edgePoint !== null) {
      let off = offsetDir
      if (off === null) {
        const rel = subV3(origin, edgePoint)
        const len = Math.sqrt(rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2])
        off = len >= MAKING_TOL ? [rel[0] / len, rel[1] / len, rel[2] / len] : null
      }
      this._guideRecall = off === null ? null : { edgePoint, edgeDir: dir, dir: off }
      if (placed) this._guideWindow.armFrom({ origin, dir }, genBefore)
    }
  }

  /**
   * Commit a measure-mode gesture. If the endpoint rests on real geometry,
   * SketchUp only finalizes the readout (no guide is created, since both ends
   * are already well-defined points). In empty space, drop BOTH a guide
   * POINT at `p1` and — mirroring SketchUp, WP-7 item 3 — an infinite guide
   * LINE through `p0` along `p1 − p0`, when that direction is non-degenerate
   * (the two points coincide — shouldn't normally happen, but defended
   * anyway; the point still drops on its own in that case, unchanged from
   * before this WP). Both calls are skipped together when Ctrl/Cmd's
   * measure-only mode (`createGuides`, WP-7 item 1) is active — the
   * measurement/readout above still completes either way.
   */
  private _commitMeasure(
    p0: [number, number, number],
    p1: [number, number, number],
    onGeometry: boolean,
  ): void {
    // Shop-mode playtest finding 3: the two fixed points of this gesture,
    // regardless of whether a guide actually gets created below.
    this._notifyGesturePoints([p0, p1])
    const dx = p1[0] - p0[0], dy = p1[1] - p0[1], dz = p1[2] - p0[2]
    const dist = Math.sqrt(dx * dx + dy * dy + dz * dz)
    this._pushReadout(formatLength(dist), false)

    if (!onGeometry && this.createGuides && !this._measureOnly) {
      try {
        // Line and point are one gesture, so one Undo removes both.
        const both = dist > 1e-9 && typeof this.wasmScene.history_bracket_open === 'function'
        inHistoryBracket(this.wasmScene, t`Guide`, () => {
          if (dist > 1e-9) {
            this.wasmScene.add_guide_line(p0[0], p0[1], p0[2], dx / dist, dy / dist, dz / dist)
          }
          this.wasmScene.add_guide_point(p1[0], p1[1], p1[2])
        }, both)
        this.onGuideCreated()
      } catch (err) {
        const raw = err instanceof Error ? err.message : String(err)
        this.onToast(t`Couldn't create guide: ${raw}`)
      }
    }
    this._resetToIdle()
  }

  /** Commit an exact typed distance (Enter in the VCB), per stage. */
  private _commitFromTyped(dist: number): void {
    if (this.stage.kind === 'parallel') {
      const { edgePoint, edgeDir, origin, offsetPlane } = this.stage
      let dir: [number, number, number]
      if (offsetPlane !== null) {
        // A resolved offset plane/axis: commit along its OWN `u`, signed by
        // which side of `edgePoint` the current preview sits on — not the
        // raw normalized (origin − edgePoint) vector, which can drift off
        // the resolved plane by floating-point error even though `origin`
        // was itself computed as a scalar multiple of `u`.
        const rel = subV3(origin, edgePoint)
        const relLen = Math.sqrt(rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2])
        if (relLen < 1e-9) {
          // No offset direction yet (e.g. an axis lock set before the first
          // pointer move, so `origin` still equals `edgePoint`) — nothing to
          // commit. Without this guard, `dot(rel, u) < 0` defaults to `+1`
          // for a zero `rel`, committing to an arbitrary side rather than
          // canceling like the free-offset branch below already does for
          // the same degenerate input. Nothing committed — freeze would
          // show a misleading stale typed echo, so clear instead.
          this._resetToIdle('clear')
          this.onToast(noOffsetSideMessage())
          return
        }
        const sign = dotV3(rel, offsetPlane.u) < 0 ? -1 : 1
        dir = [offsetPlane.u[0] * sign, offsetPlane.u[1] * sign, offsetPlane.u[2] * sign]
      } else {
        // Signed offset direction: from edgePoint toward the current origin
        // (i.e. whichever side of the edge the cursor is currently on).
        const rel: [number, number, number] = [
          origin[0] - edgePoint[0],
          origin[1] - edgePoint[1],
          origin[2] - edgePoint[2],
        ]
        const relLen = Math.sqrt(rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2])
        if (relLen < 1e-9) {
          // No offset direction yet (cursor sitting on the edge) — nothing
          // committed, so clear rather than freeze.
          this._resetToIdle('clear')
          this.onToast(noOffsetSideMessage())
          return
        }
        dir = [rel[0] / relLen, rel[1] / relLen, rel[2] / relLen]
      }
      const newOrigin = pointAlong(edgePoint, dir, dist)
      this._commitParallelGuide(newOrigin, edgeDir)
      return
    }

    if (this.stage.kind === 'measure') {
      const { p0, p0OnGeometry, p0Attribution, p1, onGeometry, p1Attribution } = this.stage
      const rel: [number, number, number] = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]]
      const relLen = Math.sqrt(rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2])
      let dir: [number, number, number]
      if (relLen < 1e-9) {
        // Degenerate — the cursor is still essentially at p0. Under a held
        // axis lock, default to the locked axis's own POSITIVE direction
        // (mirrors MoveTool's `_commitFromTyped`: its signed-direction
        // computation degenerates to the same +axis default when `dest`
        // hasn't moved from `base` either) rather than hardcoded world X,
        // which would silently commit along the wrong axis whenever a Y or Z
        // lock is held. With no lock, the existing [1,0,0] default is
        // unchanged.
        dir = this._measureLock() ?? getDrawingAxes(this.wasmScene).x
      } else {
        dir = [rel[0] / relLen, rel[1] / relLen, rel[2] / relLen]
      }
      const endpoint = pointAlong(p0, dir, dist)

      // Resize-the-model arm (design tool-parity §3, SketchUp's flow):
      // typing a length between two REAL, already-measured points — both
      // ends resting on real geometry, so "this distance" names something
      // concrete — arms a confirmation instead of the ordinary guide-point
      // commit below. An empty-space endpoint (either end) or a degenerate
      // current/typed length has no meaningful "this distance", and falls
      // through to that ordinary commit unchanged.
      if (p0OnGeometry && onGeometry && relLen > 1e-6 && dist > 1e-6) {
        // Scoped-rescale arm gate (finding 6, group-session.md): a session
        // is open AND one of the two measured endpoints lies outside its
        // scope — arming here would let a scoped `rescale_session` translate
        // the session's contents by whatever this out-of-scope anchor
        // happens to be, while the measured distance itself never changes
        // size. Decline the arm outright, exactly like `cancelRescale`'s
        // live-arm fallback would (the ordinary guide-point commit), rather
        // than ever reaching the confirmation dialog.
        if (!this._isAttributionInScope(p0Attribution) || !this._isAttributionInScope(p1Attribution)) {
          this.onToast(sessionScopeRescaleDeclineMessage())
          this._commitMeasure(p0, endpoint, false)
          return
        }
        this.stage = {
          kind: 'pendingRescale',
          p0,
          endpoint,
          factor: dist / relLen,
          createGuidesAtArm: this.createGuides,
          fromRecall: false,
          anchorsMoved: this._watchAnchors(p0Attribution, p1Attribution),
        }
        this.typed = ''
        this._clearPreviewLine()
        // Freeze the widget at the TARGET/typed distance the confirmation
        // dialog is now asking about (tape-measure-rework part 1.5), rather
        // than blanking it.
        this._pushReadout(formatLength(dist), true)
        this._armRescaleDialog({ currentDistance: relLen, typedDistance: dist, factor: dist / relLen, anchor: p0 })
        return
      }

      // Typed-exact endpoints are, by definition, not resting on picked
      // geometry — always drop a guide point so the typed distance is preserved.
      this._commitMeasure(p0, endpoint, false)
    }
  }

  /**
   * Arm the "resize the model?" confirmation from an idle-stage RECALL
   * (tape-measure-rework part 2) — SketchUp's paradigm: click both points
   * normally, see the final distance sit in the corner widget, THEN type a
   * new length and press Enter, with no need for mouse and keyboard "in
   * play" at the same time. Mirrors `_commitFromTyped`'s live arm exactly,
   * just computed from `_recall`'s saved world points instead of the live
   * `measure` stage's fields.
   */
  private _armRescaleFromRecall(dist: number): void {
    const r = this._recall
    if (r === null) return
    if (dist <= 1e-6) {
      this.onToast(t`Type a length greater than zero to resize the model.`)
      return
    }
    // Scoped-rescale arm gate (finding 6, group-session.md) — see
    // `_commitFromTyped`'s identical gate for the rationale. A recalled arm
    // has no pending gesture to fall back to, so decline mirrors
    // `cancelRescale`'s OWN `fromRecall` branch: drop back to idle with the
    // frozen original reading restored, and leave `_recall` itself intact
    // (typing again would just decline the same way, harmlessly — a fresh
    // eligible measurement is what actually clears it).
    if (!this._isAttributionInScope(r.p0Attribution) || !this._isAttributionInScope(r.p1Attribution)) {
      this.onToast(sessionScopeRescaleDeclineMessage())
      this.typed = ''
      this._pushReadout(formatLength(r.dist), true)
      return
    }
    const dir: [number, number, number] = [
      (r.p1[0] - r.p0[0]) / r.dist, (r.p1[1] - r.p0[1]) / r.dist, (r.p1[2] - r.p0[2]) / r.dist,
    ]
    const factor = dist / r.dist
    this.stage = {
      kind: 'pendingRescale',
      p0: r.p0,
      endpoint: pointAlong(r.p0, dir, dist),
      factor,
      createGuidesAtArm: this.createGuides,
      fromRecall: true,
      anchorsMoved: this._watchAnchors(r.p0Attribution, r.p1Attribution),
    }
    this.typed = ''
    this._clearPreviewLine()
    this._pushReadout(formatLength(dist), true)
    this._armRescaleDialog({ currentDistance: r.dist, typedDistance: dist, factor, anchor: r.p0 })
  }

  /** Ask for the confirmation, with the kernel's verdict on this factor. */
  private _armRescaleDialog(info: RescaleConfirmInfo): void {
    const blocked = this.wasmScene.rescale_blocked?.(info.factor)
    this.onRescaleArmed(blocked === undefined ? info : { ...info, blocked })
  }

  /**
   * Apply the armed rescale (the confirmation modal's "Confirm"). No-op if
   * nothing is armed (stray/late call — e.g. Escape and the dialog's own
   * button both resolving the same arm). Errors (a refused factor) toast;
   * either way the tool returns to idle.
   *
   * `scoped`/`scopeLabel` are decided by the caller (App's `handleRescaleArmed`,
   * at ARM time, from the same `sessionStack` the confirmation dialog itself
   * read) and threaded straight through here rather than re-derived from a
   * fresh `wasmScene.session_stack()` query — group-session.md's "Tape
   * Measure scoped rescale": the dialog's copy and this commit must never
   * disagree about whether a session frame is open. `scoped` false (the
   * default) is the pre-existing whole-model path, unchanged.
   */
  confirmRescale(scoped = false, scopeLabel: string | null = null): void {
    if (this.stage.kind !== 'pendingRescale') return
    const { factor, p0 } = this.stage
    this._committing = true
    try {
      if (scoped) {
        // In-context resize (docs/design/group-session.md): anchored at the
        // measurement's first point, not the world origin — each session
        // scope (and, for a component frame, each sibling instance) scales
        // about its own image of that anchor. The world outside the open
        // session is untouched, so `onRescaleApplied`'s `scoped` flag tells
        // the Viewport to skip the camera/grid companion scaling below.
        this.wasmScene.rescale_session(factor, p0[0], p0[1], p0[2])
      } else {
        this.wasmScene.rescale_document(factor)
      }
      this.onRescaleApplied(factor, scoped)
    } catch (err) {
      const raw = err instanceof Error ? err.message : String(err)
      if (!scoped) {
        this.onToast(t`Couldn't resize the model: ${raw}`)
      } else if (scopeLabel != null) {
        this.onToast(t`Couldn't resize ${scopeLabel}: ${raw}`)
      } else {
        this.onToast(t`Couldn't resize the selection: ${raw}`)
      }
    } finally {
      this._committing = false
    }
    // The document/session just rescaled — the saved world points (if any
    // recall was still around) are now stale. Don't rescale them, just drop
    // them (tape-measure-rework part 2).
    this._recall = null
    this._resetToIdle()
  }

  /**
   * Decline the armed rescale (the confirmation modal's "Cancel", or Esc):
   * falls through to the NORMAL guide-point commit the typed distance would
   * have produced without the arm (design tool-parity §3 — "cancel reverts
   * to the normal guide behavior"). No-op if nothing is armed.
   *
   * The fallback commit uses `createGuidesAtArm` — the `createGuides`
   * snapshot taken when this stage was ARMED — rather than the live
   * `createGuides`, which may have drifted while the confirmation dialog was
   * open (Ctrl/Cmd toggles it from window-level listeners that don't gate on
   * this dialog). `_commitMeasure` resets `createGuides` back to `true` via
   * `_resetToIdle()` regardless of the snapshot's value, so overwriting it
   * here only governs this one fallback call.
   */
  cancelRescale(): void {
    if (this.stage.kind !== 'pendingRescale') return
    if (this.stage.fromRecall) {
      // A recalled arm has no pending gesture to fall back to — there is no
      // guide-point commit to make, since nothing was ever "in flight"; just
      // drop back to idle and restore the frozen original reading. The
      // recall itself survives (unchanged by this whole detour), so typing
      // the same or a different length again immediately re-arms it.
      const dist = this._recall?.dist ?? null
      this._resetToIdle('clear')
      if (dist !== null) this._pushReadout(formatLength(dist), true)
      return
    }
    const { p0, endpoint, createGuidesAtArm } = this.stage
    this.createGuides = createGuidesAtArm
    this._commitMeasure(p0, endpoint, false)
  }

  /** Drop an armed rescale without committing anything: an Undo or Redo
   *  changes the model under the measurement, so the factor no longer holds,
   *  and the guide `cancelRescale` would drop is a new step that loses Redo. */
  dismissRescale(): void {
    if (this.stage.kind !== 'pendingRescale') return
    this._recall = null
    this._resetToIdle('clear')
    this._notifyGesturePoints([])
  }

  /**
   * Return to `idle`, clearing every gesture-scoped field. `readout`
   * (tape-measure-rework part 1) governs what happens to the measurement
   * widget: `'freeze'` (the default — every call site where something
   * genuinely committed: a guide, a measurement, an applied/declined
   * rescale) re-pushes `_lastReadout` with `frozen: true`, keeping the last
   * reading on screen; `'clear'` (an abort that committed nothing — `cancel()`,
   * a degenerate typed-offset bail in `_commitFromTyped`) blanks it instead,
   * since there's nothing genuine left to show.
   */
  private _resetToIdle(readout: 'freeze' | 'clear' = 'freeze'): void {
    const wasArmed = this.stage.kind === 'pendingRescale'
    this.endOn.clear(this.preview)
    this.stage = { kind: 'idle' }
    this.typed = ''
    // The frozen gesture plane is stale either way (committed or aborted) —
    // the NEXT gesture re-resolves it at its own first click. The idle lock
    // itself is NOT cleared here — it survives a completed gesture, same as
    // the draw tools; only `cancel()` (idle Escape / explicit reset) clears it.
    this._gesturePlane = null
    // The mid-gesture offset-axis lock is scoped to ONE gesture (unlike
    // `idlePlaneLock`) — always cleared here, whether the gesture committed
    // or was aborted.
    this.offsetLock = null
    this.offsetHold = null
    this._offsetAxisRejectedHint = null
    // Same scoping as `offsetLock`, for the `measure` stage's own lock (WP-5).
    this.lockAxis = null
    this.lockDir = null
    // Scoped to ONE gesture too (WP-7 item 2) — a Shift latch/pending state
    // never survives past the gesture it applied to.
    this._shiftAxisLock = false
    this._shiftLatchPending = false
    // Ctrl/Cmd's measure-only suppression (WP-7 item 1) is also scoped to
    // ONE gesture — the next one starts creating guides again by default.
    this.createGuides = true
    this._snapProjected = false
    this._clearPreviewLine()
    this._pushReadout(readout === 'freeze' ? this._lastReadout : '', readout === 'freeze')
    if (wasArmed) this.onRescaleDismissed()
  }

  /**
   * Resolve the `measure`-stage TARGET point for a fresh snap (WP-5): with
   * no `_gesturePlane` frozen, the raw snap point unchanged — today's
   * angled-measurement behavior (an off-plane point legitimately becomes
   * the literal destination). With a `_gesturePlane` frozen, `snapConstraint`
   * ALSO passes `offPlanePoints: true` so precise off-plane point
   * candidates (endpoints, midpoints, centers…) stay reachable instead of
   * being filtered out by the plane constraint — but the measurement still
   * has to land ON the frozen plane, so an off-plane result is projected
   * onto it here. Updates `_snapProjected` (see `snapProjected`) to whether
   * this call's projection actually moved the point.
   *
   * While `lockAxis` is held, this always returns the raw snap point
   * unprojected: `snapConstraint()` no longer asks the kernel for
   * `constraintPlane`/`offPlanePoints` at all while a lock is held (see its
   * doc/comment), so there is no frozen-plane projection to apply here — the
   * raw snap IS the free result `_measurePoint` (below) itself then projects
   * onto the locked axis. `_measurePoint` is the entry point BOTH
   * `onPointerMove`/`onPointerDown` actually call; this method stays private
   * to it (and to itself, for the frozen-plane case with no lock held).
   */
  private _measureTarget(snap: Snap): [number, number, number] {
    const raw: [number, number, number] = [snap.x, snap.y, snap.z]
    // While `lockAxis` is held, `snapConstraint()` no longer asks the kernel
    // for `constraintPlane`/`offPlanePoints` at all (see its doc/comment) —
    // the raw snap point IS exactly what the free/unconstrained snap
    // produced, so projecting it onto `_gesturePlane` here would reproduce
    // the same plane-vs-lock conflict that precedence change exists to
    // avoid (`_measurePoint` projects it onto the locked axis instead).
    if (this._measureLock() !== null || this._gesturePlane === null || isPointOnDrawPlane(raw, this._gesturePlane)) {
      this._snapProjected = false
      return raw
    }
    this._snapProjected = true
    return projectPointOntoPlane(raw, this._gesturePlane.origin, this._gesturePlane.normal)
  }

  /**
   * Resolve the `measure`-stage TARGET point for a fresh snap, accounting
   * for a mid-gesture axis lock (the locked-axis-projection fix, section C)
   * — the single entry point BOTH `onPointerMove`'s preview and
   * `onPointerDown`'s commit call, so a click always commits to exactly the
   * point the preview was just showing.
   *
   * With no lock held, this is exactly `_measureTarget(snap)` — unchanged.
   *
   * With `lockAxis` held: `snapConstraint()` sent the anchor and the lock
   * to the kernel, so the snap already lies on the lock line (a reference's
   * station, or the lock point nearest the ray). The reported station is
   * its component along the axis, `dot(free - p0, axis)`. The kernel
   * always answers an anchored lock, so in the app a `'ground'`/`'plane'`
   * snap (`SnapService`'s own fallback, used only when the kernel answers
   * nothing) does not reach this point under a lock. The branch that takes
   * such a snap's station from the ray (`stationOnAxisFromRay`, the TS
   * mirror of the kernel's `closest_point_on_line_to_ray`) stays as a
   * guard for a snap fed without the kernel (tests, a future caller).
   *
   * `_snapProjected` (see `snapProjected`) is set here to whether the
   * axis-projected point actually differs from the free point by more than
   * `1e-9` — true whenever the free snap doesn't happen to already lie
   * exactly on the locked axis, which in practice is most of the time a
   * locked axis is held over real geometry. That's the intended, disclosed
   * behavior (a locked result that doesn't literally land on the snapped
   * point discloses that fact), not a bug to suppress.
   */
  private _measurePoint(snap: Snap, ray: Ray): [number, number, number] {
    const free = this._measureTarget(snap)
    const axis = this._measureLock()
    if (axis === null || this.stage.kind !== 'measure') return free

    const { p0 } = this.stage
    const t = snap.kind === 'ground' || snap.kind === 'plane'
      ? stationOnAxisFromRay(p0, axis, ray.origin, ray.direction)
      : dotV3(subV3(free, p0), axis)
    const projected = pointAlong(p0, axis, t)
    this._snapProjected = Math.hypot(
      free[0] - projected[0],
      free[1] - projected[1],
      free[2] - projected[2],
    ) > 1e-9
    return projected
  }

  private _reportOffsetOrTyped(offsetDist: number): void {
    if (this.typed !== '') {
      this._pushReadout(this._typedReadout(), false)
      return
    }
    this._pushReadout(formatLength(offsetDist), false)
  }

  private _reportDistanceOrTyped(p0: [number, number, number], p1: [number, number, number]): void {
    if (this.typed !== '') {
      this._pushReadout(this._typedReadout(), false)
      return
    }
    const dx = p1[0] - p0[0], dy = p1[1] - p0[1], dz = p1[2] - p0[2]
    this._pushReadout(formatLength(Math.sqrt(dx * dx + dy * dy + dz * dz)), false)
  }

  /**
   * Rebuild the preview line(s) in the preview group, dispatched by stage.
   * Removes the previous preview (if any) first.
   *
   * - `parallel` mode: the long guide-preview line through (origin, edgeDir),
   *   colored `GUIDE_COLOR` (neutral — it isn't the axis being measured,
   *   just the guide's own run direction), PLUS a connector segment from
   *   `edgePoint` to `origin` (WP-6) — this visually draws the resolved
   *   offset itself, so the direction/distance the guide got pulled from its
   *   source edge is legible at a glance. The connector is colored by the
   *   axis-color rule (`_axisColorFor`) and is skipped entirely when the
   *   offset is degenerate (cursor still effectively on the edge).
   * - `measure` mode: a single segment from p0 to p1, colored by the same
   *   axis-color rule as the connector above (an on-axis measurement reads
   *   as that axis's color; anything else falls back to `GUIDE_COLOR`), PLUS
   *   — while `lockAxis` is held (the locked-axis-projection fix, section
   *   E) — a leader-line segment through `p0` spanning
   *   `±AXIS_LEADER_HALF_LENGTH` along the locked axis, colored the same
   *   way. `CueLayer`'s own dashed direction cue used to draw this (driven
   *   by the kernel-returned `Snap.direction`, which `SnapLock::Axis` used
   *   to set), but since this lock no longer reaches the kernel at all,
   *   `Snap.direction` instead reflects the free snap's OWN natural
   *   direction (an edge's direction, or none) — so this tool draws its own
   *   leader line now, matching `CueLayer`'s prior visual size exactly.
   */
  private _updatePreviewLine(): void {
    this._clearPreviewLine()

    // The preview is a solid line (the placed guide renders dashed). A
    // screen-constant manual dash here would just duplicate SceneRenderer's
    // dash logic for a transient overlay; a thin solid line reads clearly and
    // avoids the metre-sized-dash problem entirely.
    if (this.stage.kind === 'parallel') {
      const { origin, edgeDir, edgePoint } = this.stage
      const nx = edgeDir[0] * GUIDE_HALF_LENGTH
      const ny = edgeDir[1] * GUIDE_HALF_LENGTH
      const nz = edgeDir[2] * GUIDE_HALF_LENGTH
      const guidePts = new Float32Array([
        origin[0] - nx, origin[1] - ny, origin[2] - nz,
        origin[0] + nx, origin[1] + ny, origin[2] + nz,
      ])
      this.previewLine = this._makePreviewSegment(guidePts, GUIDE_COLOR)

      const rel = subV3(origin, edgePoint)
      const offsetLen = Math.sqrt(rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2])
      if (offsetLen > 1e-9) {
        const dir: [number, number, number] = [rel[0] / offsetLen, rel[1] / offsetLen, rel[2] / offsetLen]
        const connectorPts = new Float32Array([
          edgePoint[0], edgePoint[1], edgePoint[2],
          origin[0], origin[1], origin[2],
        ])
        this.previewConnector = this._makePreviewSegment(connectorPts, this._axisColorFor(dir))
      }
    } else if (this.stage.kind === 'measure') {
      const { p0, p1 } = this.stage
      const rel: [number, number, number] = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]]
      const len = Math.sqrt(rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2])
      const color = len > 1e-9
        ? this._axisColorFor([rel[0] / len, rel[1] / len, rel[2] / len])
        : GUIDE_COLOR
      const pts = new Float32Array([p0[0], p0[1], p0[2], p1[0], p1[1], p1[2]])
      this.previewLine = this._makePreviewSegment(pts, color)

      const axis = this._measureLock()
      if (axis !== null) {
        // The kernel no longer draws this (see this method's doc) — an
        // ADDITIONAL segment through p0, not a replacement for the one above.
        const nx = axis[0] * AXIS_LEADER_HALF_LENGTH
        const ny = axis[1] * AXIS_LEADER_HALF_LENGTH
        const nz = axis[2] * AXIS_LEADER_HALF_LENGTH
        const axisPts = new Float32Array([
          p0[0] - nx, p0[1] - ny, p0[2] - nz,
          p0[0] + nx, p0[1] + ny, p0[2] + nz,
        ])
        this.previewAxisGuide = this._makePreviewSegment(axisPts, this._axisColorFor(axis))
      }
    }
  }

  /**
   * The axis-color rule (WP-6): `direction` colored like a drawing axis when
   * it lies within `AXIS_ALONG_EDGE_DEG` (3°) of one — the same tolerance
   * `tapeOffset.ts` already uses for "this direction runs along that axis" —
   * else the neutral `GUIDE_COLOR` fallback. Theme- and drawing-axes-frame-
   * aware, unlike `MoveTool`'s hardcoded `AXIS_COLOR` or `CueLayer`'s
   * largest-absolute-component heuristic (neither respects a moved frame or
   * the current theme) — deliberately not reused here.
   */
  private _axisColorFor(direction: readonly [number, number, number]): number {
    return axisColorForDirection(
      direction,
      AXIS_ALONG_EDGE_COS,
      axisColorsForTheme(getResolvedTheme()),
      getDrawingAxes(this.wasmScene),
    )?.color ?? GUIDE_COLOR
  }

  /** Build one preview `LineSegments` (2-point) from `pts`, add it to the
   *  preview group, and return it — shared by the guide-preview line and the
   *  offset connector so both get identical construction discipline
   *  (`LineBasicMaterial`, `depthTest: false`) and disposal (`_clearPreviewLine`). */
  private _makePreviewSegment(pts: Float32Array, color: number): THREE.LineSegments {
    const geo = new THREE.BufferGeometry()
    geo.setAttribute('position', new THREE.BufferAttribute(pts, 3))
    const mat = new THREE.LineBasicMaterial({ color, depthTest: false })
    const line = new THREE.LineSegments(geo, mat)
    this.preview.add(line)
    return line
  }

  private _clearPreviewLine(): void {
    this.previewLine = this._disposePreviewSegment(this.previewLine)
    this.previewConnector = this._disposePreviewSegment(this.previewConnector)
    this.previewAxisGuide = this._disposePreviewSegment(this.previewAxisGuide)
  }

  /** Dispose one preview segment's geometry/material and remove it from the
   *  preview group, if present. Always returns null, so callers can write
   *  `this.field = this._disposePreviewSegment(this.field)`. */
  private _disposePreviewSegment(line: THREE.LineSegments | null): null {
    if (line === null) return null
    line.geometry.dispose()
    if (line.material instanceof THREE.Material) {
      line.material.dispose()
    }
    this.preview.remove(line)
    return null
  }
}
