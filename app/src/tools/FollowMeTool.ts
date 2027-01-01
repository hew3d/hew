/**
 * FollowMeTool — sweep a profile region along a path (the follow-me design).
 *
 * Gesture (SketchUp's preselect-the-path idiom):
 *   1. Activate with the path already selected (sketch edges, a drawn
 *      curve, or a whole island) → the tool starts at "click the profile".
 *      The selection is the path, exactly as picked: one selected segment
 *      of a polyline sweeps that segment alone (triple-click a segment with
 *      the Select tool to take its whole connected run — SketchUp's
 *      "select all connected"); a drawn curve or a whole island stays whole.
 *   2. Or pick the path with the tool itself: clicking a sketch edge takes
 *      that edge's whole connected island as the path; clicking a solid
 *      face means "run around this face's boundary" (molding). While the
 *      cursor is at the path stage, the face-loop (or edge-island) under it
 *      is highlighted — the sweep target is shown *before* the click, so a
 *      solid's face, which cannot be preselected, is discoverable and picked
 *      directly rather than through whatever the ray happens to hit.
 *   3. Click the profile region → immediate commit. The profile outline is
 *      consumed exactly like an extrusion's; the path stays. A sketch region
 *      is always the PRIMARY profile pick; when the click misses every
 *      region, an eligible SOLID FACE under the cursor is the fallback
 *      profile (design §3a — `follow_me_face_along_edges`/
 *      `follow_me_face_around_face`; holes tunnel through). Clicking a solid
 *      FACE instead re-picks the PATH — but only while the path is a
 *      leftover preselection (the stale-selection recovery); once a path is
 *      picked deliberately in-tool, a face click there is the profile
 *      fallback instead, never a silent path substitution. When the profile
 *      face belongs to the SAME solid the (face-loop) path runs on, the
 *      kernel merges the sweep into it automatically, in one undo step — no
 *      gesture needed, the object identity says it all. A SKETCH-REGION
 *      profile has no such identity to read, so merging one into a face-loop
 *      path's solid instead, deliberately, needs Ctrl/Cmd-click (design §3b —
 *      see the MERGE GESTURE note below); a plain click always births a
 *      separate object.
 *   Esc steps back one stage. Kernel refusals surface as toasts; because the
 *   path source (a solid face) changes what "no good" means, the two face-
 *   specific refusals are re-worded against the FACE the user picked
 *   ("that face is parallel to the profile" / "…thinner than the profile is
 *   deep") rather than the generic drawn-path copy.
 *
 * MERGE GESTURE. Sweeping a sketch-region profile around a face-loop path
 * (the "molding around a tabletop" scenario) normally births a separate
 * object — the user unions or subtracts it explicitly. Holding Ctrl/Cmd at
 * the profile click instead commits `follow_me_merged_around_face` (design
 * §3b): the kernel decides Subtract (the sweep carved into the solid's
 * interior — a chamfer, a dado) or Union (it only rides the surface — a
 * molding) itself, on clones, and the whole thing lands as ONE undo step.
 * Move's own copy-toggle modifier (Alt/Option) is a durable TAP, read only in
 * `onKey` — there is no live "is Alt held right now" signal to reuse, so this
 * follows `PaintTool`'s whole-object-fill precedent instead: the Viewport
 * reads the real `PointerEvent`'s `ctrlKey`/`metaKey` directly and calls
 * `setMergeModifier` immediately before dispatching `onPointerDown`/
 * `onPointerUp` (`activeTool instanceof FollowMeTool`) — a live read, not a
 * toggle, so the modifier at the actual commit (a plain click, or a drag's
 * release) is what decides. Merging only exists for a face-loop path from a
 * PLAIN (non-instanced) object — the modifier is a no-op on an edge path or
 * an instanced-face path, neither of which has a merged wasm entry point.
 *
 * The kernel owns every geometric eligibility decision (perpendicularity,
 * chain validity, tight bends, self-intersection); this tool only gathers
 * the two picks, previews the target, and relays the typed error copy —
 * never a silent no-op when a pick lands on nothing.
 *
 * START VERDICT. Where a profile may legally BEGIN on a path used to be
 * invisible: every wrong placement came back as a post-click toast. Hovering
 * a profile region now outlines it in a verdict color, badges its centre, and
 * replaces the status hint with what is wrong (or, now, what will be fixed
 * automatically) and where to move it. `followMeStart.ts` holds that logic,
 * mirrors the kernel branch by branch, and is deliberately FOUR-valued since
 * auto-orientation (design §2c): it claims a placement is fine only for
 * f64-exact sketch-edge paths under the kernel's own tolerances, claims an
 * INFO verdict (not a warning — auto-orientation will stand the profile up
 * before sweeping) for a placement square to nothing on the path, claims a
 * refusal only when decisively wrong in a way the fold cannot fix (including
 * the corner's own fold-back refusal, which — unlike most sweep-wide
 * refusals — IS decidable from the start placement alone, given the hovered
 * profile's own boundary), and otherwise says nothing. The kernel remains the
 * only authority — a predicted refusal warns, it never blocks the click.
 *
 * (An earlier version of this affordance also marked every legal start ON
 * the path itself, before a profile was even picked — a circle's four
 * quadrants, an open path's two ends, almost every polyline/face-loop vertex
 * once corner seams landed. Using it in practice showed that answers the
 * wrong question: by the time Follow Me is invoked, the profile is already
 * placed, and the question is whether THIS profile works, not where one
 * could go. That marker layer was removed; the hover verdict above is what
 * remains.)
 *
 * DRAG FOR A PARTIAL SWEEP. Past the profile stage, a plain click still
 * commits the full sweep; pressing and then moving along the highlighted path
 * arms a live partial-sweep preview (a station marker + a VCB length readout)
 * that the RELEASE commits with an explicit `stop_len`. Unlike every other
 * gesture in this codebase (click-move-click — a press arms, a SECOND press
 * commits, since there is normally no reason to tell "a plain click" apart
 * from "the start of a drag"), this one genuinely needs a release: a plain
 * click and a press-drag-release must commit DIFFERENT things from the same
 * first press, which only the real release can disambiguate. So Follow Me is
 * one of the few tools that implements the optional `Tool.onPointerUp` hook
 * (see its doc in types.ts) — the press arms, `onPointerMove` previews, and
 * `onPointerUp` commits: full sweep when the release lands within
 * `MIN_PARTIAL_SWEEP_LEN` of arc length from the press (a plain click),
 * partial otherwise. Typing a length and pressing Enter commits a partial
 * sweep directly, with or without a drag first — always FORWARD, regardless
 * of drag direction (see K2 below); Esc during a drag cancels back to the
 * profile stage, keeping the picked path. Inside an unevenly scaled component
 * instance the kernel refuses every partial sweep, dragged or typed; only the
 * full sweep works there.
 *
 * DIRECTION-AWARE DRAG (K2). A closed loop's seam has two directions; the
 * kernel's `stop_len` accepts NEGATIVE to mean "sweep |stop| the OTHER way
 * around the loop" (design §10a). Which way the user dragged can only be
 * read from the drag's own frame-to-frame HISTORY, not a single cursor
 * sample (a point just behind the seam and a point almost a full lap ahead
 * of it can be neighbors in world space) — `_advanceDragLen` accumulates a
 * signed arc length from wrapped per-frame deltas; see its doc and
 * `DraggingStage`'s. The VCB stays a plain positive length with a "reverse "
 * prefix rather than a signed number the user has to parse. A reversed stop
 * can refuse `PathTooTight` for either of two kernel-side reasons sharing
 * one code (a corner-only-seam refusing outright, or a genuine tight bend
 * folding under the reversed walk) — `_refusalMessage` reframes a negative-
 * stop `PathTooTight` to cover both honestly rather than naming "corner"
 * specifically.
 *
 * FACE FRAME GUARD. `face_boundary` and `follow_me_around_face` take only
 * (object, face): they are coordinate-correct ONLY for a plain, identity-
 * placed, top-level (or group-member — a Group has no pose of its own,
 * ARCHITECTURE.md §2.7, so a group member's coordinates are already world
 * coordinates) object. A face on a component INSTANCE used to be refused
 * outright (its geometry is stored in definition-local space); it is now a
 * legal PATH — `follow_me_around_instance_face` (design §2e) takes the
 * instance handle too and poses the loop into world space kernel-side, a
 * reflected placement bakes like any other — but never a legal PROFILE through
 * THAT entry point (no world `follow_me_face_*` variant takes an instance).
 *
 * A face reached while EDITING a component INSTANCE's shared DEFINITION
 * (`_activeInstance`/`_componentContext`, component-edit-parity.md phase A2)
 * is a member — definition-local coordinates too, but now with its own
 * dedicated `_in_instance`/`_in_component` family for BOTH roles:
 * `follow_me_around_face_in_instance`/`follow_me_merged_around_face_in_
 * instance` for a member-face PATH, `follow_me_face_along_edges_in_instance`/
 * `follow_me_face_around_face_in_instance` for a member-face PROFILE — the
 * wholesale refusal this tool used to apply for the whole editing context is
 * gone (`_faceFollowable` now scopes to THAT instance's own members, exactly
 * like every other face tool). A member-face PATH's preview/hover geometry
 * is posed into world space the same way an un-entered instance's face
 * already was (`_faceLoopWorld`, generalized to take an explicit instance).
 *
 * Sketch-EDGE paths are not context-gated at PICK time. Inside a component
 * instance a sketch-region profile with an edge path commits through
 * `follow_me_along_edges_in_instance`, which takes a path sketch owned by
 * the same definition and refuses any other, typed. This tool reads edge
 * coordinates only through `sketch_edge_endpoints`, which refuses a
 * def-owned sketch, so such a path arms with no highlight, start verdict or
 * partial-sweep drag; the profile click sweeps it in full, and a typed
 * length stops it short.
 *
 * A GROUP editing context is fully legal (unrelated to the above):
 * `follow_me_grouped`/the trailing `group` arg births the result inside the
 * group being edited (design §2f), threaded from the Viewport's
 * active-context stack via `setEditContext`.
 */

import { plural, t } from '@lingui/core/macro'
import * as THREE from 'three'
import { LineSegments2 } from 'three/examples/jsm/lines/LineSegments2.js'
import type { Tool, Snap, EditContext, OnMeasurement, BlockedEntry } from './types'
import { editContextEq } from './types'
import type { Ray } from '../viewport/math'
import { sameRay, screenConstantWorldHalfFromWorldPerPixel } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import type { NodeRef } from '../panels/treeModel'
import { parseKernelErrorCode, kernelErrorMessage } from '../kernelErrors'
import { defaultFaceEligible, type FaceEligible } from './faceDraw'
import { lockHintForPick } from '../lock/lockModel'
import { clearPreview } from './transformPreview'
import { getResolvedTheme } from '../settings/theme'
import { makeFatSegments, disposeFatSegments, PREVIEW_LINE_STYLE } from '../viewport/fatLine'
import { EDGE_COLOR_SELECTED } from '../viewport/SceneRenderer'
import {
  editShapeBuffer,
  isShapeInputKey,
  isBareModifier,
  isZeroPercent,
  parseShapeToken,
  formatDegrees,
  formatPercent,
} from './shapeInput'
import { editLengthBuffer, isLengthInputKey } from './moveInput'
import { isEntryKey, noteTypedAttempt, openEntryClass, typedEntryBlocked, typeInto, type EntryBox, type EntryClass, typedLengthReadout } from './typedEntry'
import { RetypeWindow, idleRetypeCapturesKey } from './retypeWindow'
import { behaviorEnabled } from '../preview'
import { formatLength, parseTypedLength, getLengthUnit } from '../settings/units'
import {
  evaluateStart,
  refusalGuidance,
  orientGuidance,
  chainPath,
  type PathPolyline,
  type PathSegment,
  type PlaneDef,
  type StartVerdict,
  type Vec3,
} from './followMeStart'
import { isDraftRef, resolveDraft } from './planeUnits'
import { pickRegionAt, pickFaceAt, regionRing, ringSegments, rayAtProfile, facePickOccurrence } from './profilePick'
import { pickEdgePath } from './edgePathPick'
import { exceedsDragThreshold } from '../viewport/dragMove'
import { seamWalk, nearestOnWalk, signedArmLen, subWalkTo, reverseWalk, snapStopToCorner, type SeamWalk } from './followMeDrag'

/**
 * Twist and end scale are a Preview feature (src/preview, `follow-me-twist`).
 * Without it Follow Me types a length and nothing else: no suffix grammar, no
 * offer in the hint, no retype of a finished sweep. Fixed when the app loads.
 */
const TWIST = behaviorEnabled('follow-me-twist')
const isInputKey = (key: string): boolean => (TWIST ? isShapeInputKey(key) : isLengthInputKey(key))
const editBuffer = (buf: string, key: string, format: ReturnType<typeof getLengthUnit>): string =>
  TWIST ? editShapeBuffer(buf, key, format) : editLengthBuffer(buf, key, format)
const parseToken = (buf: string): ReturnType<typeof parseShapeToken> => (TWIST ? parseShapeToken(buf) : null)

/** `outer` x `inner`, both row-major 3x4 affine poses. */
function composePose(outer: ArrayLike<number>, inner: ArrayLike<number>): number[] {
  const out = new Array<number>(12)
  for (let r = 0; r < 3; r++) {
    for (let c = 0; c < 4; c++) {
      out[r * 4 + c] =
        outer[r * 4] * inner[c] +
        outer[r * 4 + 1] * inner[4 + c] +
        outer[r * 4 + 2] * inner[8 + c] +
        (c === 3 ? outer[r * 4 + 3] : 0)
    }
  }
  return out
}

/** `p` mapped by a row-major 3x4 affine pose. */
function posePoint(pose: ArrayLike<number>, p: readonly number[]): Vec3 {
  return [
    pose[0] * p[0] + pose[1] * p[1] + pose[2] * p[2] + pose[3],
    pose[4] * p[0] + pose[5] * p[1] + pose[6] * p[2] + pose[7],
    pose[8] * p[0] + pose[9] * p[1] + pose[10] * p[2] + pose[11],
  ]
}

/** A plane normal mapped by a pose's linear part (inverse transpose, via
 *  the cofactors), normalized. */
function poseNormal(pose: ArrayLike<number>, n: readonly number[]): Vec3 {
  const a = [pose[0], pose[1], pose[2]]
  const b = [pose[4], pose[5], pose[6]]
  const c = [pose[8], pose[9], pose[10]]
  const cr = (u: number[], v: number[]): number[] => [
    u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0],
  ]
  // det * L^-T has rows b x c, c x a, a x b; the det's sign keeps a
  // mirroring pose's normal on the mapped plane's same side.
  const dot3 = (u: number[], v: readonly number[]): number => u[0] * v[0] + u[1] * v[1] + u[2] * v[2]
  const bc = cr(b, c)
  const sign = dot3(a, bc) < 0 ? -1 : 1
  const m: Vec3 = [sign * dot3(bc, n), sign * dot3(cr(c, a), n), sign * dot3(cr(a, b), n)]
  const len = Math.hypot(m[0], m[1], m[2])
  return len > 0 ? [m[0] / len, m[1] / len, m[2] / len] : m
}

function sweepEndedAtCorner(): string {
  return t`Sweep ended at the corner.`
}

export type PathTarget =
  | { kind: 'edges'; sketchHandle: bigint; edgeHandles: bigint[] }
  // `instance` is `undefined` for a plain, top-level (or group-member) face —
  // coordinate-correct for `face_boundary`/`follow_me_around_face` as-is —
  // and defined for a face reached through a component placement (design
  // §2e): definition-local geometry that only `follow_me_around_instance_face`
  // (which takes the instance handle too, and poses the loop into world space
  // kernel-side) can sweep AS A PATH — never as a PROFILE, which has no
  // instance-aware entry point at all.
  // `occurrence` says which placement of the member inside `instance` was
  // picked (hidden ones counted); undefined for a world face.
  | {
      kind: 'face'
      objectHandle: bigint
      faceHandle: bigint
      instance: bigint | undefined
      occurrence: number | undefined
    }

/** A solid face picked as the PROFILE (design §3a) — a plain, non-instanced
 *  object OUTSIDE any instance context, or a definition MEMBER while editing
 *  INSIDE its own instance's context (component-edit-parity.md phase A2 —
 *  `_faceFollowable`'s frame guard scopes which); holes tunnel through via
 *  `follow_me_face_along_edges`/`follow_me_face_around_face`(`_in_instance`). */
interface ProfileFaceTarget {
  objectHandle: bigint
  faceHandle: bigint
}

/**
 * The outcome of resolving a path-stage pick: a usable target, a real face
 * the tool cannot correctly sweep (refused with copy, never a wrong-frame
 * sweep), or nothing under the cursor.
 */
type PathPick =
  | { kind: 'target'; path: PathTarget }
  | { kind: 'ineligible-face'; message: string }
  | { kind: 'none' }

/**
 * Where the current path came from. A path inherited from the
 * activation-time selection (`preselection`) may be a stale/hijacked
 * leftover from placing the profile, so a solid-face click at the profile
 * stage is allowed to re-target it (the molding recovery). A path the user
 * picked deliberately in the tool (`in-tool`) is never silently replaced by
 * a stray face graze.
 */
type PathSource = 'preselection' | 'in-tool'

/**
 * A partial sweep in progress: the profile region has been pressed and the
 * cursor is dragging along the picked path (E4 — drag the profile along the
 * path). `walk` is fixed for the whole gesture (computed once at arm time from
 * the profile's plane + centroid — see `followMeDrag.ts`); `armLen` is the
 * arc length at the press, used only to tell a plain click (negligible
 * movement) from a real drag at commit time; `liveLen` is the current SIGNED
 * arc length under the cursor (K2 — see its doc below), updated every move.
 *
 * K2 — DIRECTION-AWARE DRAG. The kernel's `stop_len` (design §10a) now
 * accepts NEGATIVE, meaning "sweep |stop| the OTHER way around a closed
 * loop from the seam" — the shape a clockwise-vs-counterclockwise drag
 * needs. A single unsigned `nearestOnWalk` query per frame can't supply
 * that sign: the forward walk covers the WHOLE loop once, so a point one
 * step BEHIND the seam and a point nearly a full lap AHEAD of it can sit
 * right next to each other in world space while reading arc lengths near
 * `total` and near `0` respectively — reporting the former as `stopLen ≈
 * total` (see the historical bug this fixes: a small reverse drag
 * committing an almost-full-loop forward sweep). The fix has to be
 * direction-aware from the drag's own HISTORY, not a static split of the
 * loop (e.g. "past the halfway point = reverse", which is just as wrong
 * for a sweep genuinely meant to cover most of the loop) — `liveLen` is
 * therefore built incrementally: `lastRawU`/`_advanceDragLen` track the
 * shortest-arc delta between successive raw forward-walk positions and
 * accumulate it, unwrapped, from `armLen`. See `_advanceDragLen`'s doc.
 */
interface DraggingStage {
  kind: 'dragging'
  path: PathTarget
  pathSource: PathSource
  sketchHandle: bigint
  regionHandle: bigint
  /** The world ray of the press that picked the profile region. */
  pickRay: Ray
  walk: SeamWalk
  /** The profile's boundary, for the corner snap of a stop near a corner. */
  ring: Vec3[]
  /** `walk` re-oriented to run the OTHER way from the seam (K2 —
   *  `followMeDrag.reverseWalk`), built once at arm time; non-null only for
   *  a CLOSED path (`closed`) — an open path has no "other way" to walk
   *  (the kernel refuses a negative stop there outright). Consulted by
   *  `_drawDragPreview` whenever `liveLen < 0`. */
  reverse: SeamWalk | null
  /** Whether the picked path is a closed loop. K2's direction accumulator
   *  (`_advanceDragLen`) and the negative-arc-length preview both apply
   *  only here — an open path's walk is already monotonic end-to-end and
   *  needs neither; its `liveLen` just tracks the raw unsigned query,
   *  exactly as before K2. */
  closed: boolean
  armLen: number
  liveLen: number
  /** The profile's boundary at the press, to notice an undo that removed or
   *  moved it under the drag. Empty when it could not be read. */
  profileRing: Vec3[]
  /** The raw, UNSIGNED forward-walk arc length (`nearestOnWalk(walk, …)`,
   *  always in `[0, walk.total]`) as of the last processed pointer event —
   *  `_advanceDragLen`'s only frame-to-frame memory, letting it recover the
   *  true direction of travel from a wrapped delta. Never itself read
   *  anywhere outside that method; `liveLen` is the value with meaning. */
  lastRawU: number
  /** The length typed before the press, for a release that is a click, and
   *  the entry as typed, to show again if the kernel refuses it. */
  clickStop: number | undefined
  clickText: string
  /** The sweep options before the press applied a typed one; an abandoned
   *  drag puts them back. */
  optsBefore: SweepOpts
}

type Stage =
  | { kind: 'pick-path' }
  | { kind: 'pick-profile'; path: PathTarget; pathSource: PathSource }
  | DraggingStage

export type OnFollowMeCommit = (objectId: bigint) => void
export type OnToast = (message: string, code?: string) => void

/**
 * Twist, end scale and station options of one Follow Me gesture
 * (true-curves.md §5.2). Radians, a ratio (1 = none) and a station count
 * (0 = automatic) — the arguments of the `follow_me_*_with` wasm twins.
 */
export interface SweepOpts {
  twist: number
  endScale: number
  stations: number
}

export const DEFAULT_SWEEP_OPTS: Readonly<SweepOpts> = { twist: 0, endScale: 1, stations: 0 }

export function isDefaultSweepOpts(o: SweepOpts): boolean {
  return o.twist === 0 && o.endScale === 1 && o.stations === 0
}

/** The profile stage's offer of the typed options. */
function twistOffer(): string {
  return t`Type 30deg to twist it or 40% to shrink its end.`
}
/** The profile stage's warning when a typed option meets a closed path. */
function closedPathWarning(): string {
  return t`This path is closed, so the sweep can’t take a twist, an end size or stations. Press Esc to clear the option.`
}
/** A typed `0%` end size: the grammar drops it, so say why. */
function endSizeZero(): string {
  return t`End size must be above 0%.`
}

/** "Twist 30° · End 40% · 8 stations", or '' for the defaults. */
export function sweepOptsText(o: SweepOpts): string {
  const parts: string[] = []
  const twist = formatDegrees(o.twist)
  const end = formatPercent(o.endScale)
  if (o.twist !== 0) parts.push(t`Twist ${twist}`)
  if (o.endScale !== 1) parts.push(t`End ${end}`)
  if (o.stations !== 0) parts.push(plural(o.stations, { one: '# station', other: '# stations' }))
  return parts.join(' · ')
}

/**
 * The sweep just committed, kept in a `RetypeWindow` so a twist, end scale or
 * station count typed AFTER the click redoes it. `invoke` replays the exact
 * wasm call (same profile, same path, same stop length) with new options.
 */
interface RetypeSpec {
  invoke: (opts: SweepOpts) => bigint
  opts: SweepOpts
}

/**
 * Path/hover highlight colors. The picked path adopts the SELECTION highlight
 * color (`EDGE_COLOR_SELECTED`, SceneRenderer.ts — the same orange a selected
 * sketch/edge is drawn in, already proven legible on both themes without
 * forking) on FAT lines (`makeFatSegments`) at preview width — the 1px native
 * lines this replaces were nearly invisible. The pre-click hover preview is a
 * lighter TINT of that same hue, theme-forked like `axisColors.ts`/CUE_COLORS
 * below: a naive lighten (a paler, higher-lightness orange) reads fine on the
 * dark canvas but nearly vanishes against the light theme's near-white
 * background, so the light variant is a softened, LOWER-lightness step
 * instead — still visibly the "weaker" cousin of the path color, just reached
 * by desaturating rather than lightening. `sweep` is the drag preview's
 * "swept so far" overlay color — always a stark white-on-orange contrast, so
 * it needs no theme fork (it reads against the path color, not the canvas).
 */
const PATH_HOVER_COLORS = {
  dark: { path: EDGE_COLOR_SELECTED, hover: 0xffcc77, sweep: 0xffffff },
  light: { path: EDGE_COLOR_SELECTED, hover: 0xd99a4e, sweep: 0xffffff },
} as const

export function pathHoverColors(): { path: number; hover: number; sweep: number } {
  return PATH_HOVER_COLORS[getResolvedTheme() === 'light' ? 'light' : 'dark']
}

/**
 * Verdict colors for the hovered profile: "may start here" (a profile that
 * checks out), "will be stood upright automatically" (a profile square to
 * nothing on the path — informational, not a warning, since auto-orientation
 * folds it up before sweeping — design §2c), and "may not" (a profile that
 * will be refused even after the fold).
 *
 * Theme-forked the way `axisColors.ts` forks the world axes, and for the same
 * reason: the light theme's canvas is near-white, so the bright greens that
 * read well on the dark canvas lose most of their contrast there. Colors are
 * chosen at build time (each hover), matching how ScaleTool reads
 * `axisColorsForTheme(getResolvedTheme())` when it draws its gizmo.
 *
 * Color is never the only encoding — the verdict badge is an open RING for
 * "ok"/"orient" and a solid X for "refused", so the two read apart without it.
 */
const CUE_COLORS = {
  dark: { ok: 0x33dd77, orient: 0x4db8ff, blocked: 0xff5544 },
  light: { ok: 0x0f8f4d, orient: 0x1f6fb2, blocked: 0xd0311f },
} as const

export function cueColors(): { ok: number; orient: number; blocked: number } {
  return CUE_COLORS[getResolvedTheme() === 'light' ? 'light' : 'dark']
}

/** The verdict badge on the hovered profile (and the drag gesture's own live
 *  station marker) hold a constant on-screen size: they are handles/
 *  annotations, not model geometry, so a world-sized marker would vanish on a
 *  100 m path and swamp a 10 cm one. Same perspective inverse ScaleTool's
 *  grips use — `worldHalf = px · dist · tan(fov/2) / viewportHeight` — driven
 *  from the Viewport render loop through the shared `updateGripScale` hook.
 *  It lands on the profile's centre, which is exactly where the inference
 *  cursor's own snap indicator sits, so anything smaller is simply covered by
 *  it — at this size the badge reads as a ring/X around that dot. */
const VERDICT_BADGE_PX = 24
/** Floor on a marker's world half-size; guards a degenerate viewport only. */
const MIN_MARKER_WORLD_HALF = 1e-5
/** Half-size a marker renders at for the one frame before the render loop
 *  first calls `updateGripScale` (and in unit tests, which never drive one). */
const FALLBACK_MARKER_HALF_M = 0.02

/**
 * The two marker shapes, built once and SHARED by every marker — the same
 * pattern ScaleTool's gizmo uses for its grips. Only the material differs per
 * marker (the verdict color), and only the material is disposed with a marker;
 * these outlive any one path pick, so `_dispose` skips geometry flagged as
 * shared rather than tearing down a buffer the next pick will reuse.
 */
let sharedRingGeometry: THREE.BufferGeometry | null = null
let sharedCrossGeometry: THREE.BufferGeometry | null = null

function markerGeometry(shape: 'ring' | 'cross'): THREE.BufferGeometry {
  if (shape === 'ring') {
    sharedRingGeometry ??= new THREE.RingGeometry(0.62, 1, 28)
    return sharedRingGeometry
  }
  sharedCrossGeometry ??= crossGeometry()
  return sharedCrossGeometry
}

/** A unit-sized solid "X" in the XY plane — two crossing bars, as four
 *  triangles. Used for the "will be refused" verdict badge, and by the
 *  end-on lock's blocked marker (`viewport/lockEndOn.ts`). */
export function crossGeometry(): THREE.BufferGeometry {
  const w = 0.2 // bar half-width
  const d = Math.SQRT1_2
  const verts: number[] = []
  for (const [dx, dy] of [
    [d, d],
    [-d, d],
  ]) {
    // Along (dx, dy), half-width across its perpendicular (-dy, dx).
    const ax = dx + -dy * w, ay = dy + dx * w
    const bx = dx - -dy * w, by = dy - dx * w
    verts.push(-ax, -ay, 0, ax, ay, 0, bx, by, 0)
    verts.push(-ax, -ay, 0, bx, by, 0, -bx, -by, 0)
  }
  const geo = new THREE.BufferGeometry()
  geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(verts), 3))
  return geo
}

/** Guidance when a path-stage click lands on no followable geometry. */
function pathMiss(): string {
  return t`Click the flat face to run the profile around it — or a drawn line or curve to follow.`
}

/**
 * Below this much arc length of movement between the arming press and the
 * real release (`onPointerUp`), the gesture reads as a plain CLICK (full
 * sweep) rather than a drag — a real click's down and up land at essentially
 * the same point, so this must still read as "no drag" despite the tiny,
 * inevitable jitter between the two events. 1mm is comfortably above
 * camera-projection float noise and comfortably below any deliberate drag.
 */
const MIN_PARTIAL_SWEEP_LEN = 1e-3

/** A picked path or profile that shifted by no more than this (the kernel's
 *  `tol::MAKING`) has not moved. */
const ANCHOR_MOVED = 1e-5

/** The mean of a flat `[x,y,z,x,y,z,…]` point array (a region/face boundary
 *  loop) — the same "profile centroid" the kernel's own seam choice uses
 *  (`profile_centroid`, ops.rs), reused here as the closed-path seam
 *  approximation's anchor (see `followMeDrag.ts`). */
function _centroidOfFlat(flat: ArrayLike<number>): Vec3 {
  let cx = 0
  let cy = 0
  let cz = 0
  const n = flat.length / 3
  for (let i = 0; i < flat.length; i += 3) {
    cx += flat[i]
    cy += flat[i + 1]
    cz += flat[i + 2]
  }
  return [cx / n, cy / n, cz / n]
}

/** Whether geometry read at a pick still reads the same. Nothing read at the
 *  pick proves nothing, so it counts as unchanged. */
function samePoints(before: readonly number[], now: readonly number[]): boolean {
  if (before.length === 0) return true
  if (before.length === now.length && before.every((v, i) => Math.abs(v - now[i]) <= ANCHOR_MOVED)) return true
  // An undo can re-cut one outline into more or fewer segments without moving
  // it: same length, and each one's corners on the other.
  return Math.abs(_lengthOf(before) - _lengthOf(now)) <= ANCHOR_MOVED && _liesOn(before, now) && _liesOn(now, before)
}

/** Total length of flat `[ax,ay,az,bx,by,bz,…]` segments. */
function _lengthOf(segs: readonly number[]): number {
  let total = 0
  for (let i = 0; i + 5 < segs.length; i += 6) {
    total += Math.hypot(segs[i + 3] - segs[i], segs[i + 4] - segs[i + 1], segs[i + 5] - segs[i + 2])
  }
  return total
}

/** Whether every end of `segs` is on one of `others`. */
function _liesOn(segs: readonly number[], others: readonly number[]): boolean {
  for (let i = 0; i + 2 < segs.length; i += 3) {
    let found = false
    for (let j = 0; j + 5 < others.length && !found; j += 6) {
      const d = [0, 1, 2].map((k) => others[j + 3 + k] - others[j + k])
      const p = [0, 1, 2].map((k) => segs[i + k] - others[j + k])
      const l2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
      const s = l2 > 0 ? Math.max(0, Math.min(1, (p[0] * d[0] + p[1] * d[1] + p[2] * d[2]) / l2)) : 0
      found = Math.hypot(p[0] - d[0] * s, p[1] - d[1] * s, p[2] - d[2] * s) <= ANCHOR_MOVED
    }
    if (!found) return false
  }
  return true
}

export class FollowMeTool implements Tool {
  readonly name = 'Follow Me'

  private stage: Stage = { kind: 'pick-path' }
  private preview: THREE.Group
  private wasmScene: WasmScene
  private onCommit: OnFollowMeCommit
  private onToast: OnToast
  private onMeasurementCb: OnMeasurement

  /** Twist / end scale / stations of the gesture in progress. Reset at the
   *  start of every new Follow Me gesture (after a commit, an Esc back to
   *  the path stage, a cancel). */
  private opts: SweepOpts = { ...DEFAULT_SWEEP_OPTS }
  /** A one-line confirmation of a retype ("Twist set to 30°.") shown until
   *  the next pointer move or key. `noteRay` is the ray it was set under:
   *  the Viewport re-sends that ray after a key, which is not a move. */
  private note = ''
  private noteRay: Ray | null = null
  private lastMoveRay: Ray | null = null
  /** The finished sweep, retypeable through its options (see `RetypeSpec`). */
  private readonly retype: RetypeWindow<RetypeSpec>

  /** The picked-path highlight (persists from pick until commit/cancel). A
   *  fat line (`makeFatSegments`) — see `PATH_HOVER_COLORS`. */
  private pathHighlight: LineSegments2 | null = null
  /** The picked path's segments at the pick, to notice an undo that removed or
   *  moved it. Empty when they could not be read. */
  private pathAnchor: number[] = []
  /** The pre-click hover preview of the target under the cursor. */
  private hoverHighlight: LineSegments2 | null = null
  /** The verdict badge on the hovered profile region (screen-constant, so it
   *  reads even when the profile itself is a few pixels across). */
  private hoverMarker: THREE.Object3D | null = null
  /** Identity of what the hover currently shows, so a still cursor doesn't
   *  rebuild the same geometry every move. */
  private hoverKey: string | null = null
  /** The picked path as this tool understands it geometrically, resolved once
   *  per path pick and reused for every hover verdict. Null when the path
   *  cannot be chained (branching/disconnected — the kernel refuses it too, so
   *  no cue is offered rather than a cue for one component). */
  private pathPoly: PathPolyline | null = null
  /** Identity of the profile region the last hover verdict was computed for,
   *  so a still cursor doesn't re-query the kernel every move. */
  private profileHoverKey: string | null = null
  /** The current hover's start verdict — drives the status hint. */
  private profileVerdict: StartVerdict | null = null
  /** The region currently under the cursor at the profile stage (or null),
   *  kept live so typing a length + Enter can commit a partial sweep against
   *  it WITHOUT requiring a drag to have armed first (E4). */
  private hoveredRegion: { sketchHandle: bigint; regionHandle: bigint; pickRay: Ray } | null = null
  /** The eligible solid face currently under the cursor at the profile stage,
   *  when no sketch region is hit (design §3a's fallback profile) — drives
   *  the hover highlight and status hint. Only ever set while `pathSource`
   *  is `'in-tool'` (see `_hoverProfileFace`'s doc). */
  private hoveredProfileFace: ProfileFaceTarget | null = null
  /** The "Locked." line when the face under the cursor belongs to a locked
   *  thing (it is not offered as a profile; the click says the same). */
  private hoverLockedHint: string | null = null

  /** The pointer on screen, where the drag's press was, and whether it has
   *  since traveled far enough to be a drag. Null without screen positions. */
  private screen: [number, number] | null = null
  private pressScreen: [number, number] | null = null
  private draggedOnScreen = false

  /** VCB buffer — raw string being typed by the user, live at the profile
   *  stage and while dragging (see `capturesKey`). */
  private typed: string = ''
  /** The box shows `typed` in red because Enter found no profile to sweep. */
  private typedUnused = false
  /** A profile click the kernel refused: while the same entry is over that
   *  profile the box is red and Enter does no more. Any edit of the entry, or
   *  a change to the document, lifts it. */
  private refused: { profile: string | null; text: string; meters: number | null; reason: string } | null = null
  /** The "swept so far" overlay during a drag — a brighter sub-segment of the
   *  path highlight, from the seam up to the live drag point. */
  private dragHighlight: LineSegments2 | null = null
  /** The live station marker at the drag point. */
  private stationMarker: THREE.Object3D | null = null

  /** The current editing context (component-edit-parity.md phase A1) — a
   *  single value replacing the old `_activeContext`/`_componentContext`/
   *  `_contextScoped`/`_activeGroup` duck-typed fields (`setActiveContext`/
   *  `setComponentContext`/`setContextScoped`/`setActiveGroup`). The getters
   *  below preserve their exact old read semantics so the rest of this file
   *  is unchanged, except `_componentContext`'s effect: Follow Me now ROUTES
   *  through the `_in_instance` wasm family instead of refusing wholesale
   *  (component-edit-parity.md phase A2 — see `_faceFollowable`). */
  private _editContext: EditContext = { kind: 'top' }

  /** True once `setEditContext` has been called at least once. The Viewport
   *  always calls it once right after constructing a tool, to prime it with
   *  the CURRENT context (`Tool.setEditContext`'s own doc) — but unlike
   *  every other context-aware tool, this constructor can itself pre-arm the
   *  tool at `pick-profile` from a preselection (`initialSelection` above).
   *  If that first priming call were treated as a genuine change from the
   *  hardcoded `{kind:'top'}` default (the normal abort-on-change rule below,
   *  component-edit-parity.md phase A2), it would immediately cancel and
   *  wipe out a perfectly valid preselected path the instant the tool was
   *  constructed while already inside a non-top context — before the user
   *  did anything at all. So the first call after construction only
   *  assigns; the abort rule starts protecting real, user-armed gestures
   *  from the SECOND call on. */
  private _editContextPrimed = false

  /** The entered-object context id (null at top level); mirrors PushPullTool.
   *  Only the shared `defaultFaceEligible` fallback reads it — in production
   *  the Viewport injects `faceDrawEligible`, which knows the full path. */
  private get _activeContext(): bigint | null {
    return this._editContext.kind === 'object' ? this._editContext.id : null
  }
  /** Richer eligibility injected by the Viewport (knows the full
   *  group/instance context path); null = the shared default policy. */
  private _faceEligible: FaceEligible | null = null
  /** Whether an object's faces are inside a closed group the user could
   *  select here (`closedGroupFace`), for the path pick. */
  private _closedGroupFace: ((object: bigint) => boolean) | null = null
  /** True while ANY editing context is entered (object, group, or instance) —
   *  affects only the ineligible-face hint's wording (a generic "step out"),
   *  matching `PushPullTool`'s own `_contextScoped`; eligibility itself comes
   *  from `_faceEligible`/`_componentContext` below, which already understand
   *  the full context path (see the FACE FRAME GUARD note). */
  private get _contextScoped(): boolean {
    return this._editContext.kind !== 'top'
  }
  /** The component DEFINITION being edited (double-click into an instance),
   *  or null. Unchanged meaning from the old `_componentContext` field — but
   *  Follow Me now routes through the `_in_instance` family instead of
   *  refusing every face interaction wholesale (component-edit-parity.md
   *  phase A2 — see the FACE FRAME GUARD note, updated). */
  private get _componentContext(): bigint | null {
    return this._editContext.kind === 'instance' ? this._editContext.component : null
  }
  /** The entered component INSTANCE id, or null — the handle every
   *  `*_in_instance` follow-me surface needs (component-edit-parity.md phase
   *  A2; `_componentContext` above is the DEFINITION, which the world
   *  `follow_me_around_instance_face` used instead — the new surfaces key on
   *  the instance so the kernel can map through its specific pose). */
  private get _activeInstance(): bigint | null {
    return this._editContext.kind === 'instance' ? this._editContext.id : null
  }
  /** The group being edited (double-click into a group), or null; threaded as
   *  the trailing `group` arg on `follow_me_along_edges`/`follow_me_around_face`
   *  so the sweep births inside it (design §2f) instead of at top level. The
   *  other follow-me entry points (merged, face-profile, instance-face path)
   *  have no group-birth surface yet and always land top-level regardless. */
  private get _activeGroup(): bigint | null {
    return this._editContext.kind === 'group' ? this._editContext.id : null
  }
  /** Live Ctrl/Cmd modifier state at the moment of commit — read fresh by the
   *  Viewport from the real `PointerEvent` right before dispatching
   *  `onPointerDown`/`onPointerUp` (`activeTool instanceof FollowMeTool`,
   *  matching `PaintTool`'s whole-object-fill precedent), because Move's own
   *  copy modifier is a durable TAP with no live "is it held right now"
   *  signal to reuse (see the MERGE GESTURE doc note). Only ever consulted
   *  for a sketch-region profile swept around a face-loop path from a plain
   *  object — a no-op everywhere else. */
  private _mergeModifier = false

  constructor(
    wasmScene: WasmScene,
    previewGroup: THREE.Group,
    onCommit: OnFollowMeCommit,
    onToast: OnToast,
    onMeasurement: OnMeasurement = () => { /* no-op */ },
    initialSelection: readonly NodeRef[] = [],
  ) {
    this.wasmScene = wasmScene
    this.preview = previewGroup
    this.onCommit = onCommit
    this.onToast = onToast
    this.onMeasurementCb = onMeasurement
    this.retype = new RetypeWindow(wasmScene, { buffer: isInputKey })

    const preselected = this._pathFromSelection(initialSelection)
    if (preselected !== null) {
      this.stage = { kind: 'pick-profile', path: preselected, pathSource: 'preselection' }
      this._highlightPath(preselected)
    }
  }

  /**
   * Re-draw the at-rest overlay after the tool becomes active.
   *
   * `ToolController.setTool(makeFollowMeTool())` evaluates the constructor
   * FIRST and only then calls the OUTGOING tool's `cancel()` — and most tools'
   * `cancel()` runs `clearPreview()`, which empties the whole shared preview
   * group. So a preselected path picked up in the constructor had its
   * highlight silently wiped whenever Follow Me was entered from a tool with
   * a preview to clear (Push/Pull, Move, Offset…) — exactly the
   * bounce-between-tools flow the highlight has to survive. `ToolController`
   * documents this hook for precisely that case; ScaleTool's always-on gizmo
   * was the only other user. Idempotent: `_highlightPath` clears before it
   * draws, and three.js disposal is safe to repeat.
   */
  activate(): void {
    if (this.stage.kind === 'pick-profile') this._highlightPath(this.stage.path)
  }

  /** Live status-bar guidance for the current stage (see Tool.statusHint),
   *  with the active sweep options appended once any are set. */
  statusHint(): string {
    if (this.note !== '') return this.note
    if (this.stage.kind === 'pick-profile' && this.hoverLockedHint !== null) return this.hoverLockedHint
    const base = this._stageHint()
    const opts = sweepOptsText(this.opts)
    if (opts !== '') {
      if (!this._optionsBlocked()) return `${base} (${opts})`
      // Said now, not after the click. The stage copy invites a click that
      // would be refused, so only a placement refusal is kept beside it.
      return this.stage.kind === 'pick-profile' && this.profileVerdict?.kind === 'refused'
        ? `${base} (${opts}) ${closedPathWarning()}`
        : `(${opts}) ${closedPathWarning()}`
    }
    // Typed options are otherwise invisible: name them at the profile stage
    // (spelled `deg`, which every keyboard can type).
    const offer = TWIST && this.stage.kind === 'pick-profile' && this.profileVerdict?.kind !== 'refused'
    return offer ? `${base} ${twistOffer()}` : base
  }

  private _stageHint(): string {
    if (this.stage.kind === 'pick-path') {
      if (this.retype.isOpen) {
        return t`Type a twist (30deg), an end size (40%) or stations (8s) to redo the sweep, or click the next path.`
      }
      return t`Click the path to follow — a drawn line or curve, or a solid face to run around.`
    }
    if (this.stage.kind === 'dragging') {
      const { walk, ring, liveLen } = this.stage
      if (snapStopToCorner(walk, ring, this._clampedDragLen(liveLen), this.opts).corner !== null) {
        return sweepEndedAtCorner()
      }
      return t`Drag along the path for a partial sweep, or type a length — release to commit. Esc backs up.`
    }
    // A predicted verdict outranks the generic stage copy: the whole point of
    // the start verdict is that a wrong (or auto-fixed) placement is
    // legible BEFORE the click, not as a toast after it. `unknown`
    // deliberately says nothing extra — this tool never claims certainty it
    // cannot compute (see followMeStart).
    if (this.profileVerdict !== null) {
      if (this.profileVerdict.kind === 'refused') {
        return refusalGuidance(this.profileVerdict.reason)
      }
      if (this.profileVerdict.kind === 'orient') {
        return `${orientGuidance()} ${t`Click to sweep it, or drag along the path for a partial sweep.`}${this._mergeHintSuffix()}${this._groupGapSuffix()}`
      }
      if (this.profileVerdict.kind === 'ok') {
        // A carried (perpendicular-but-detached) open-path end is honest
        // about what the sweep will actually do: it does NOT start on the
        // path as drawn — the path's shape is carried to wherever the
        // profile stands (design §2a).
        const base = this.profileVerdict.carried === true
          ? t`The sweep starts at the profile and follows the path’s shape — click to sweep it, or drag along the path for a partial sweep.`
          : t`This profile starts cleanly on the path — click to sweep it, or drag along the path for a partial sweep.`
        return base + this._mergeHintSuffix() + this._groupGapSuffix()
      }
    }
    // The fallback SOLID-FACE profile (design §3a) — offered only once a
    // path is deliberately picked in-tool (see `_hoverProfileFace`'s doc).
    // The merge happens automatically (kernel-side, from object identity)
    // when the face belongs to the SAME solid the path runs on — no
    // modifier to advertise here, unlike the sketch-region flow below.
    // `_commitFaceProfile` has no group-birth surface at all (see
    // `_groupGapSuffix`'s doc), so this branch always appends it.
    if (this.hoveredProfileFace !== null) {
      const path = this.stage.path
      const autoMerges =
        path.kind === 'face' &&
        path.objectHandle === this.hoveredProfileFace.objectHandle &&
        // A plain path (never instanced), OR a member-face path while
        // editing INSIDE that same instance (component-edit-parity.md phase
        // A2 — `follow_me_face_around_face_in_instance` auto-merges from
        // object identity exactly like the world variant). An instance-face
        // path referenced from OUTSIDE its own context (read-only, no merge
        // entry point) still shows the generic hint.
        (path.instance === undefined ||
          (this._activeInstance !== null && path.instance === this._activeInstance))
      const base = autoMerges
        ? t`Click this face to sweep it as the profile — it merges straight into the solid the path runs on.`
        : t`Click this face to use it as the profile.`
      return base + this._groupGapSuffix(true)
    }
    // The face-click re-pick is offered only while the path is a leftover
    // preselection (the recovery); once a path is deliberately picked, the
    // hint stops promising a face click will retarget it and instead offers
    // the fallback face-profile pick (see the `hoveredProfileFace` branch
    // above) plus, for a face-loop path, the merge gesture.
    return this.stage.pathSource === 'preselection'
      ? t`Click the profile to sweep along the highlighted path — a solid-face click follows that face instead; Esc re-picks the path.`
      : `${t`Click the profile to sweep along the highlighted path, or drag along it for a partial sweep.`}${this._mergeHintSuffix()} ${t`Esc re-picks the path.`}`
  }

  /** " Ctrl/Cmd-click to merge with the solid." when the picked path is a
   *  face loop from a plain (non-instanced) object — the only shape
   *  `follow_me_merged_around_face` accepts — else empty (the MERGE GESTURE
   *  doc note). */
  private _mergeHintSuffix(): string {
    if (
      this.stage.kind === 'pick-profile' &&
      this.stage.path.kind === 'face' &&
      // A plain path, OR a member-face path while editing INSIDE that same
      // instance (`follow_me_merged_around_face_in_instance` exists too,
      // component-edit-parity.md phase A2) — never an instance-face path
      // referenced from OUTSIDE its own context (read-only, no merge entry
      // point there).
      (this.stage.path.instance === undefined ||
        (this._activeInstance !== null && this.stage.path.instance === this._activeInstance)) &&
      // A grouped solid cannot be joined to.
      this.wasmScene.node_parent(0, this.stage.path.objectHandle) === undefined &&
      // A locked solid can be followed but not merged into.
      lockHintForPick(this.wasmScene, this.stage.path.objectHandle, this.stage.path.instance, { shape: true }) === null
    ) {
      return ` ${t`Ctrl/Cmd-click to merge with the solid.`}`
    }
    return ''
  }

  /**
   * " — will land at the top level, not inside the group you're editing"
   * when a group IS being edited (`_activeGroup !== null`) but the commit
   * this hint is describing has no group-birth surface at all: the
   * instance-face-path route (`follow_me_around_instance_face`) and the
   * solid-face-profile fallback (`follow_me_face_along_edges`/
   * `follow_me_face_around_face`, via `_commitFaceProfile`) — unlike the
   * plain sketch-region-profile routes, which correctly thread
   * `_activeGroup` (see that field's doc) and need no disclosure here.
   * The merge gesture (`follow_me_merged_around_face`) needs no equivalent
   * either: the kernel already refuses a grouped path solid outright
   * (`GroupedOperand`), so there is nothing silent left to disclose there.
   * `forFaceProfile` is true for the `hoveredProfileFace` call site, which
   * has no group surface unconditionally; false for the verdict call
   * sites, which only lack one when the PATH itself is an instance face.
   */
  private _groupGapSuffix(forFaceProfile = false): string {
    if (this._activeGroup === null) return ''
    const noGroupSurface =
      forFaceProfile ||
      (this.stage.kind === 'pick-profile' &&
        this.stage.path.kind === 'face' &&
        this.stage.path.instance !== undefined)
    return noGroupSurface
      ? ` ${t`It will land at the top level, not inside the group you’re editing.`}`
      : ''
  }

  /**
   * True once a path is picked (`pick-profile`) or a sweep is underway
   * (`dragging`) — anything past the idle `pick-path` stage. Unlike
   * `capturesKey` (which deliberately never captures Escape, so cancel
   * always reaches the tool), this is the Viewport's signal — mirroring
   * MoveTool/PushPullTool/etc.'s `capturingInput` — that Escape itself
   * belongs to THIS gesture rather than to a context-exit: an armed Follow
   * Me sweep must step its own stage back on Escape, not have the edit
   * context pop out from under it first.
   */
  capturingInput(): boolean {
    return this.stage.kind !== 'pick-path'
  }

  /** Armed for Escape's purposes: a gesture in progress, or a post-commit
   *  value being typed (see `toolHasArmedGesture` in tools/types.ts). */
  hasArmedGesture(): boolean {
    return this.capturingInput() || this.typed !== '' || this._endedText !== ''
  }

  /** The text of the ended window's buffer, as last shown (the buffer itself
   *  lives in `retype`). Non-empty only in the `ended` state (D39). */
  private _endedText: string = ''

  /** Quietly close the retype window and clear its entry (a pointer press, a
   *  tool switch). The host uses `endRetype` for Undo, Redo and deletes. */
  disarmRetype(): void {
    this.retype.reset()
    if (this.stage.kind === 'pick-path' && (this.typed !== '' || this._endedText !== '')) {
      this.typed = ''
      this._endedText = ''
      this.onMeasurementCb('')
    }
  }

  /** The host disarms (Undo, Redo, delete): the window ends, and typed keys
   *  after it show blocked (D38). */
  endRetype(): void {
    if (this.stage.kind !== 'pick-path') return
    this.retype.end()
    if (this.typed !== '') {
      this.typed = ''
      this.onMeasurementCb('')
    }
  }

  /** A plugin hold blanks the measurement box: the text it showed goes too,
   *  so a later key cannot extend a value no one can see. The resize window
   *  stays as it was. */
  dropIdleEntry(): void {
    if (this.stage.kind !== 'pick-path') return
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- key name, not copy
    if (this._endedText !== '') while (this.retype.endedKey('Backspace') !== null) { /* drain */ }
    this.typed = ''
    this._endedText = ''
  }

  /** The document changed: a window another write made stale ends now, with
   *  no key needed, and its measurement clears (D37 b). */
  onDocumentChanged(): void {
    // Whatever refused the click may be gone.
    if (this.refused !== null) {
      this.refused = null
      if (this.stage.kind === 'pick-profile' && this.typed !== '') this._reportTyped()
    }
    if (this.stage.kind !== 'pick-path' || !this.retype.check()) return
    this.typed = ''
    this._endedText = ''
    this.onMeasurementCb('')
  }

  /** Key-time staleness (D37 a). A value half typed in the open window moves
   *  into the ended buffer, so the keys already typed are not lost. */
  private _checkRetype(): void {
    if (this.stage.kind !== 'pick-path' || !this.retype.check()) return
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
    const blocked: BlockedEntry = { code: 'RetypeEnded', reason: t`Follow Me already finished. Click to start again.` }
    this.onMeasurementCb(typedLengthReadout(text), { blocked })
  }

  /** Found too late: the window is over and the typed text goes back into
   *  the red buffer (D41). Nothing is applied or toasted. */
  private _showEndedFrom(buf: string): void {
    let shown: string | null = null
    for (const ch of buf) shown = this.retype.endedKey(ch)
    this._showEnded(shown)
  }

  /**
   * Per-key VCB capture (see the routing note at MoveTool.capturesKey).
   * `isLengthInputKey` accepts unit-suffix letters (m/c/k/f/t/i/n) so an
   * explicit unit can be typed in any display format — but several of those
   * ARE ALSO bare tool-switch shortcuts (m→Move, c→Circle, f→Offset). Once
   * genuinely mid-entry (`dragging`, where digits are the only way to name a
   * length at all, or `pick-profile` once a digit has already started the
   * buffer) every length-input key must capture, or a shortcut letter typed
   * as a unit suffix (e.g. the "m" in "5m") would switch tools mid-entry and
   * silently eat the rest of the number. But an EMPTY buffer at `pick-
   * profile` is not yet "typing a length" — the user has done nothing but
   * hover — so only tokens that can legitimately START a fresh entry capture
   * there (never a bare unit letter out of context): letting `m`/`c`/`f`
   * through uncaptured in that case is what keeps ordinary tool-switching
   * working while a profile is merely being looked at, matching how
   * MoveTool/SectionPlaneTool only capture the whole keyboard once their own
   * drag has actually started. Escape is deliberately NOT listed here: it is
   * always let through so cancel/back-up keeps working regardless of buffer
   * state.
   */
  capturesKey(key: string): boolean {
    if (this.stage.kind === 'pick-path') {
      this._checkRetype()
      if (this.retype.status() === 'ended') return this.retype.endedCaptures(key)
      return this.retype.isOpen && idleRetypeCapturesKey(key, this.typed, isInputKey)
    }
    if (this.stage.kind === 'dragging' || this.typed !== '') {
      return key === 'Enter' || isInputKey(key)
    }
    // pick-profile, nothing typed yet: only what can START a fresh entry —
    // the non-letter subset of isLengthInputKey (digits, sign, decimal
    // point, feet/inch/fraction marks, Backspace) — never a bare unit-suffix
    // letter or Space, which are indistinguishable from their shortcuts here.
    return key === 'Backspace' || /^[0-9.,\-'"/]$/.test(key)
  }

  /** The single editing-context channel (component-edit-parity.md phase A1;
   *  replaces `setActiveContext`/`setComponentContext`/`setContextScoped`/
   *  `setActiveGroup`). */
  setEditContext(ctx: EditContext): void {
    if (!this._editContextPrimed) {
      this._editContextPrimed = true
      this._editContext = ctx
      return
    }
    if (editContextEq(ctx, this._editContext)) return
    this._editContext = ctx
    this.cancel()
  }

  /** Inject the Viewport's context-path-aware face policy (or null for the
   *  shared default). Wired like PushPullTool so Follow Me is on the same
   *  face-eligibility system as every other face tool. */
  setFaceEligibility(pred: FaceEligible | null): void {
    this._faceEligible = pred
  }

  setClosedGroupFace(pred: ((object: bigint) => boolean) | null): void {
    this._closedGroupFace = pred
  }

  /** Live Ctrl/Cmd modifier read, called by the Viewport right before
   *  dispatching a pointer event — see the field doc. */
  setMergeModifier(held: boolean): void {
    this._mergeModifier = held
  }

  /**
   * Whether the face on `object` (hit through `instance`) may become a PATH
   * (`forProfile: false`) or a PROFILE (`forProfile: true`) — see the FACE
   * FRAME GUARD note. Inside a component INSTANCE's editing context
   * (component-edit-parity.md phase A2), only THAT instance's own members
   * are in scope, for path AND profile alike (`follow_me_*_in_instance`/
   * `follow_me_face_*_in_instance` both exist now — the wholesale refusal
   * this tool used to apply here is gone).
   *
   * Outside an instance context, an instanced face is a legal PATH
   * unconditionally (never a legal PROFILE — no WORLD kernel surface takes
   * one): unlike every other face interaction here, sweeping AROUND an
   * instance's face never touches the instance or its definition — it is a
   * read-only geometric reference, the same as clicking any other visible
   * face — so it deliberately BYPASSES the injected `_faceEligible` policy
   * (`faceDrawEligible`), which exists to gate DIRECT EDITS (draw/push-pull)
   * behind having entered the component first. Routing an instance path
   * through that policy would refuse it at the top level
   * (`resolvePickToSelectable` resolves an un-entered instanced pick to the
   * INSTANCE node, never `'object'`), defeating the whole point of the
   * relaxation.
   *
   * A PLAIN face (no instance) keeps the shared context-path-aware policy
   * every other face tool uses — Follow Me adds no separate group/top-level
   * logic of its own for that case (a GROUP editing context already resolves
   * correctly through it once the blanket `_contextScoped` refusal — see
   * that field's doc — no longer overrides it).
   */
  private _faceFollowable(object: bigint, instance: bigint | undefined, forProfile: boolean): boolean {
    const activeInstance = this._activeInstance
    if (activeInstance !== null) return instance === activeInstance
    if (instance !== undefined) return !forProfile
    // A path is only read, so a face inside a closed group serves as one.
    if (!forProfile && this._closedGroupFace?.(object) === true) return true
    return this._faceEligible !== null
      ? this._faceEligible(object, instance)
      : defaultFaceEligible(this.wasmScene, this._activeContext, object, instance)
  }

  /** Why an ineligible face refused, phrased as the way in — mirrors
   *  `PushPullTool._ineligibleFaceHint`'s shape, with Follow Me's
   *  instance-scoping refusal (an out-of-scope member, not a policy gap)
   *  checked first. */
  private _ineligibleFaceHint(instance: bigint | undefined, forProfile: boolean): string {
    if (this._activeInstance !== null) {
      return instance === undefined
        ? t`That face isn’t part of the component you’re editing — press Esc to step out first.`
        : t`That face belongs to a different component instance — press Esc to step out first.`
    }
    if (this._contextScoped || this._activeContext !== null) {
      return t`That face isn’t part of what you’re editing — press Esc to step out first.`
    }
    if (instance !== undefined) {
      // Only reachable for a PROFILE pick — a PATH pick never refuses an
      // instanced face for being one (see `_faceFollowable`).
      return t`That face belongs to a component — Follow Me can only use a plain face as the profile. Pick a sketch region instead, or explode the instance.`
    }
    return forProfile
      ? t`That face is inside a group — enter the group to use it as the profile, or ungroup it first.`
      : t`That face is inside a group — enter the group first, or ungroup it, then follow the face.`
  }

  onPointerMove(_snap: Snap | null, ray: Ray): void {
    if (!sameRay(this.noteRay, ray)) this.note = ''
    this.lastMoveRay = ray
    // Mid-drag: the cursor's projection onto the picked path IS the live
    // partial-sweep length (E4) — update the station marker, the brightened
    // "swept so far" overlay, and the VCB readout.
    if (this.stage.kind === 'dragging') {
      const { arcLen: rawU } = nearestOnWalk(this.stage.walk, ray.origin, ray.direction)
      // `liveLen` stores the TRUE, UNCLAMPED accumulated total — see
      // `_advanceDragLen`'s doc for why clamping it here (rather than only
      // at display/commit time, in `_clampedDragLen`) would desync it from
      // `lastRawU`'s own always-unclamped sensor reading.
      const signedLen = this._advanceDragLen(rawU)
      this.stage = { ...this.stage, liveLen: signedLen, lastRawU: rawU }
      const clamped = this._clampedDragLen(signedLen)
      this._drawDragPreview(clamped)
      this._reportDragMeasurement(clamped)
      return
    }
    // At the profile stage the picked path stays highlighted and the hover
    // instead answers the question the UI used to leave until after the click:
    // would THIS profile be accepted as a start?
    if (this.stage.kind === 'pick-profile') {
      this._hoverProfile(ray)
      // The red box belongs to the profile and length that were refused.
      if (this.refused !== null) this._reportTyped()
      // The entry Enter could not use has a profile now.
      if (this.typedUnused && (this.hoveredRegion !== null || this.hoveredProfileFace !== null)) {
        this.typedUnused = false
        if (this.typed !== '') this._reportTyped()
      }
      return
    }
    // Path stage: show the sweep target — the face-loop or edge-chain under
    // the cursor — before the click commits to it.
    let pick: PathPick
    try {
      pick = this._pickPath(ray)
    } catch {
      pick = { kind: 'none' }
    }
    if (pick.kind === 'target') {
      const { key, points } = this._targetHighlight(pick.path)
      this._showHover(key, points)
      return
    }
    // An ineligible face is never previewed as a sweep target.
    this._clearHover()
  }

  onPointerDown(_snap: Snap | null, ray: Ray): void {
    // Any pointer action ends the retype window — the next sweep begins.
    this.disarmRetype()
    if (this.stage.kind === 'pick-path') {
      const pick = this._pickPath(ray)
      if (pick.kind === 'target') {
        this.stage = { kind: 'pick-profile', path: pick.path, pathSource: 'in-tool' }
        this._highlightPath(pick.path)
        return
      }
      // Never a silent no-op: a solid face cannot be preselected, so a
      // path-stage click that hits nothing — or lands on a face the tool
      // cannot correctly sweep (instanced / in-context) — says what to aim at.
      this.onToast(pick.kind === 'ineligible-face' ? pick.message : pathMiss())
      return
    }

    if (this.stage.kind === 'dragging') {
      // A real mouse always alternates down/up, so a SECOND down while
      // already dragging (no up in between) should not happen — but stay
      // inert rather than double-arm or double-commit if it somehow does;
      // `onPointerUp` is the only thing that ends this gesture.
      return
    }

    // pick-profile: a region click commits (the primary profile pick). A
    // solid-face click's meaning depends on where the path came from:
    //  - `pathSource === 'preselection'`: RE-PICKS the path — the recovery
    //    that matters when a stale selection from placing the profile
    //    silently became the path: the user "clicks the box's top face"
    //    expecting to pick it, and before this fallback that click was a dead
    //    no-op. Faces are never profiles while the recovery is still live —
    //    unambiguous.
    //  - `pathSource === 'in-tool'`: a deliberately-picked path is NEVER
    //    retargeted by a stray face graze, so a face click here is instead
    //    the FALLBACK PROFILE (design §3a) — a solid face swept as-is,
    //    holes tunneling through. A near-miss of a small profile's interior
    //    (no region AND no eligible face) stays quiet either way; surfacing
    //    a toast on every near-miss would be noise, not guidance.
    //
    // `pick_sketch_region` only ever walks WORLD-tree sketches
    // (`Document::sketch_ids()` deliberately excludes definition-owned
    // ones) — inside an instance's own editing context, a plane-mode
    // profile drawn there (`begin_sketch_on_plane_in_instance`) is reached
    // through the scoped, pose-mapping `pick_sketch_region_in_instance`
    // sibling instead.
    const regionHit = pickRegionAt(this.wasmScene, ray, this._activeInstance)
    if (regionHit === null) {
      const faceHit = pickFaceAt(this.wasmScene, ray)
      if (faceHit === null) return
      const { objectHandle: object, faceHandle: face, instance, occurrence } = faceHit
      if (this.stage.pathSource === 'preselection') {
        // Same frame guard as the path stage: a stale-preselection recovery
        // must not adopt an instanced/in-context face the sweep can't place.
        if (!this._faceFollowable(object, instance, false)) {
          this.onToast(this._ineligibleFaceHint(instance, false))
          return
        }
        // The recovered face is now a deliberate pick — mark it in-tool so a
        // further stray graze can't re-target it in turn.
        const path: PathTarget = { kind: 'face', objectHandle: object, faceHandle: face, instance, occurrence }
        this.stage = { kind: 'pick-profile', path, pathSource: 'in-tool' }
        this._highlightPath(path)
        // The refusal was about the old path.
        this.refused = null
        if (this.typed !== '' || !isDefaultSweepOpts(this.opts)) this._reportTyped()
        return
      }
      // in-tool: try the face as a PROFILE instead. No kernel entry point
      // combines a face profile with an instance-face PATH reached from
      // OUTSIDE that instance's own editing context (read-only reference,
      // via `follow_me_around_instance_face`) — that specific pairing stays
      // quiet (a near-miss) rather than a confusing toast for an edge case
      // with no home yet. Editing INSIDE that SAME instance's definition
      // (component-edit-parity.md phase A2) is different: `_commitFaceProfile`
      // routes both sides through the `_in_instance` family, so a member-face
      // path there must fall through to the profile pick below, not bail here.
      const activeInstance = this._activeInstance
      const pathIsOutsideInstanceFace =
        this.stage.path.kind === 'face' &&
        this.stage.path.instance !== undefined &&
        (activeInstance === null || this.stage.path.instance !== activeInstance)
      if (pathIsOutsideInstanceFace) return
      if (this._optionsBlocked()) {
        if (this.typed !== '') noteTypedAttempt()
        return
      }
      // A face of a locked thing is not swept: the click says so and offers
      // Unlock (OW-1). The path alone may be locked — it is only read.
      const lockedProfile = lockHintForPick(this.wasmScene, object, instance, { shape: true })
      if (lockedProfile !== null) {
        this.onToast(lockedProfile.message, lockedProfile.code)
        return
      }
      if (!this._faceFollowable(object, instance, true)) {
        this.onToast(this._ineligibleFaceHint(instance, true))
        return
      }
      if (this._clickUsesUnread()) return
      this._applyPendingOption(this.stage.path)
      const length = this._clickLength()
      this._commitFaceProfile(object, face, this.stage.path, this.stage.pathSource, length, length !== undefined)
      return
    }
    // A twist, end size or station count set on a closed path: the profile is
    // marked red and a click on it does nothing.
    if (this._optionsBlocked()) {
      if (this.typed !== '') noteTypedAttempt()
      return
    }
    const { sketchHandle, regionHandle } = regionHit
    const optsBefore = this.opts
    if (this._clickUsesUnread()) return
    this._applyPendingOption(this.stage.path)
    this._armOrCommit(this.stage.path, this.stage.pathSource, sketchHandle, regionHandle, ray, optsBefore)
  }

  /** The partial-sweep length in the box, which a profile click commits as
   *  Enter does. */
  private _clickLength(): number | undefined {
    if (parseToken(this.typed.trim()) !== null) return undefined
    const meters = parseTypedLength(this.typed)
    return meters === null || Math.abs(meters) < 1e-6 ? undefined : Math.abs(meters)
  }

  onPointerScreenMove(xPx: number, yPx: number): void {
    this.screen = [xPx, yPx]
    if (this.pressScreen !== null && exceedsDragThreshold(...this.pressScreen, xPx, yPx)) this.draggedOnScreen = true
  }

  /**
   * The real release (E4): commits the armed drag. A negligible move from
   * the arming press (within `MIN_PARTIAL_SWEEP_LEN` of arc length) commits
   * the FULL sweep — a plain click, exactly as it always has; a real
   * press-drag-release commits the dragged partial length. Feature-detected
   * by the Viewport (`Tool.onPointerUp`) — see that interface doc for why
   * this is the one gesture click-move-click can't express: "click commits
   * one thing, press-drag-release commits another" needs the real release
   * to tell a plain click from a drag that never moved anywhere near the
   * seam, which `onPointerDown` alone cannot.
   */
  onPointerUp(_snap: Snap | null, ray: Ray): void {
    if (this.stage.kind !== 'dragging') return
    const { path, pathSource, sketchHandle, regionHandle, pickRay, walk, armLen, clickStop } = this.stage
    // An option entered mid-drag on a closed path: the release does nothing.
    if (this._optionsBlocked()) {
      this.stage = { kind: 'pick-profile', path, pathSource }
      this._clearDragPreview()
      this.typed = ''
      this._reportTyped()
      this.profileHoverKey = null
      this._hoverProfile(pickRay)
      return
    }
    const { arcLen: rawU } = nearestOnWalk(walk, ray.origin, ray.direction)
    // Same signed accumulator as every `onPointerMove` frame (K2) — the
    // release is just one more sample of the same drag history, not a
    // fresh unsigned query that would re-introduce the direction ambiguity
    // `_advanceDragLen` exists to resolve. Clamped for the actual commit —
    // see `_clampedDragLen`'s doc for why the STORED accumulator must stay
    // unclamped while only the value sent onward is bounded.
    const signedLen = this._clampedDragLen(this._advanceDragLen(rawU))
    // A release within the click distance of its press is a click, however far
    // along the path the tremble reads (behind a closed path's seam, a stub).
    const still = this.pressScreen !== null && !this.draggedOnScreen
    const draggedLen = still || Math.abs(signedLen - armLen) < MIN_PARTIAL_SWEEP_LEN ? undefined : signedLen
    // A click carrying a typed length commits that length, and is judged at it.
    const typedClick = draggedLen === undefined && clickStop !== undefined
    const stopLen = draggedLen ?? clickStop
    if (this._releaseOnRed(sketchHandle, this.stage.ring, stopLen, walk.total, path, pathSource, pickRay)) return
    this._applyPendingOption(path)
    // The Viewport reads the real release event's Ctrl/Cmd state into
    // `_mergeModifier` immediately before calling this (see its doc) — a
    // fresh, commit-time read, not whatever was held at the arming press.
    this._commit(path, sketchHandle, regionHandle, pickRay, stopLen, this._mergeModifier, typedClick)
  }

  /**
   * A release on a red start verdict does nothing. The verdict is recomputed
   * here, for the region that was pressed (a tap with no hover has none
   * stored). Gated: `detached` (the kernel refuses every stop) and
   * `last-leg-short` for a full-length release only (every shorter stop
   * builds). `corner-overhang` is not gated: its verdict does not yet agree
   * with the kernel on every placement. Nothing is committed, no toast shows,
   * and the tool goes back to the profile stage with the red outline and its
   * reason restored. A typed length comes through here only from a click
   * that commits it. Returns true when
   * the release was swallowed.
   */
  private _releaseOnRed(
    sketchHandle: bigint,
    ring: readonly Vec3[],
    stopLen: number | undefined,
    total: number | null,
    path: PathTarget,
    pathSource: PathSource,
    pickRay: Ray,
  ): boolean {
    const verdict = this._startVerdict(sketchHandle, ring)
    if (verdict.kind !== 'refused') return false
    const fullLength = stopLen === undefined || total === null || stopLen >= total - 1e-9
    const gated =
      verdict.reason === 'detached' || (verdict.reason === 'last-leg-short' && fullLength)
    if (!gated) return false
    this.stage = { kind: 'pick-profile', path, pathSource }
    this._clearDragPreview()
    this.typed = ''
    this.onMeasurementCb('')
    this.profileHoverKey = null
    this._hoverProfile(pickRay)
    return true
  }

  /** The browser took the pointer away (palm rejection, a system gesture), so
   *  no release will come: drop the drag, as Escape does. */
  onPointerCancel(): void {
    if (this.stage.kind === 'dragging') this._abandonDrag()
  }

  /** Back from a drag to the PROFILE stage (not the path stage): the path is
   *  still picked and highlighted, only the drag is abandoned. */
  private _abandonDrag(): void {
    if (this.stage.kind !== 'dragging') return
    const { path, pathSource, optsBefore } = this.stage
    this.stage = { kind: 'pick-profile', path, pathSource }
    this.opts = optsBefore
    this.typed = ''
    this._clearDragPreview()
    this.onMeasurementCb('')
  }

  /** Another document replaced this one: every held handle now names nothing,
   *  or something else. */
  onDocumentReset(): void {
    this.note = ''
    this.cancel()
  }

  /** Undo/redo: the gesture ends only when what it is anchored to is gone or
   *  has moved. A lost path ends it; a lost profile only ends its drag. */
  onHistoryChanged(): void {
    this.note = ''
    if (this.stage.kind === 'pick-path') {
      this._clearHover()
      return
    }
    const { path } = this.stage
    if (!samePoints(this.pathAnchor, this._targetHighlight(path).points)) {
      this.cancel()
      return
    }
    if (this.stage.kind === 'dragging') {
      const { sketchHandle, regionHandle, profileRing } = this.stage
      const ring = regionRing(this.wasmScene, sketchHandle, regionHandle)
      if (samePoints(ringSegments(profileRing), ringSegments(ring))) return
      this._abandonDrag()
    }
    // What was under the cursor may be gone too, and Enter commits to it.
    this.profileHoverKey = null
    this.profileVerdict = null
    this.hoveredRegion = null
    this.hoveredProfileFace = null
    this.hoverLockedHint = null
    this._clearHover()
    if (this.lastMoveRay !== null) this._hoverProfile(this.lastMoveRay)
  }

  /**
   * Arm the drag-to-partial-sweep gesture (E4): build the seam walk for this
   * profile region and enter `dragging`. When a walk can't be built — the
   * path can't be chained (branching/disconnected), or the profile's plane
   * can't be read (a stale handle mid-click) — there is nothing to preview or
   * measure, so this falls back to the pre-drag behavior: a click commits the
   * full sweep outright, exactly as it always has. The kernel is unaffected
   * either way; this only decides whether a live preview is possible.
   */
  private _armOrCommit(
    path: PathTarget,
    pathSource: PathSource,
    sketchHandle: bigint,
    regionHandle: bigint,
    ray: Ray,
    optsBefore: SweepOpts,
  ): void {
    const clickStop = this._clickLength()
    const clickText = this.typed
    const walk = this._buildWalk(sketchHandle, regionHandle)
    if (walk === null) {
      // No drag preview possible — commit outright, exactly as a plain click
      // would. `_mergeModifier` was just set by the Viewport from this same
      // press event (see its doc), so this is still a live, commit-time read.
      if (
        clickStop === undefined &&
        this._releaseOnRed(sketchHandle, this._profileRing(sketchHandle, regionHandle), undefined, null, path, pathSource, ray)
      ) {
        return
      }
      this._commit(path, sketchHandle, regionHandle, ray, clickStop, this._mergeModifier, clickStop !== undefined)
      return
    }
    const { arcLen } = nearestOnWalk(walk, ray.origin, ray.direction)
    const closed = this.pathPoly?.closed ?? false
    const armLen = closed ? signedArmLen(walk, arcLen) : arcLen
    this.typed = ''
    this.pressScreen = this.screen
    this.draggedOnScreen = false
    this.stage = {
      kind: 'dragging',
      clickStop,
      clickText,
      optsBefore,
      path,
      pathSource,
      sketchHandle,
      regionHandle,
      pickRay: ray,
      walk,
      ring: this._profileRing(sketchHandle, regionHandle),
      reverse: closed ? reverseWalk(walk) : null,
      closed,
      armLen,
      liveLen: armLen,
      profileRing: regionRing(this.wasmScene, sketchHandle, regionHandle),
      lastRawU: arcLen,
    }
    // The profile-region verdict outline/badge is retired the moment the
    // gesture starts — the picked-path highlight (undisturbed) and the new
    // drag overlay are the only cues from here. The key goes too, so the
    // verdict is drawn again if the gesture ends back at the profile stage.
    this._clearHover()
    this.profileHoverKey = null
    this._drawDragPreview(armLen)
    this._reportDragMeasurement(armLen)
  }

  /** The active instance's pose, or null outside one (or unreadable). */
  private _profilePose(): ArrayLike<number> | null {
    const instance = this._activeInstance
    if (instance === null) return null
    try {
      const pose = this.wasmScene.instance_pose(instance)
      return pose !== undefined && pose.length >= 12 ? pose : null
    } catch {
      return null // a stale instance mid-query: nothing to pose by
    }
  }

  /** A profile region's boundary in the world frame the path walk uses. A
   *  definition-owned region reads back in definition coordinates, so inside
   *  an instance it is posed like `_faceLoopWorld` poses a member face. */
  private _profileRing(sketchHandle: bigint, regionHandle: bigint): Vec3[] {
    const ring = regionRing(this.wasmScene, sketchHandle, regionHandle)
    const pose = this._profilePose()
    return pose === null ? ring : ring.map((p) => posePoint(pose, p))
  }

  /** A profile sketch's plane in the world frame (see `_profileRing`). */
  private _profilePlane(sketchHandle: bigint): PlaneDef | null {
    const pl = this.wasmScene.sketch_plane(sketchHandle)
    if (pl === undefined || pl.length < 6) return null
    const point: Vec3 = [pl[0], pl[1], pl[2]]
    const normal: Vec3 = [pl[3], pl[4], pl[5]]
    const pose = this._profilePose()
    if (pose === null) return { point, normal }
    return { point: posePoint(pose, point), normal: poseNormal(pose, normal) }
  }

  /** The seam-relative arc-length walk for a profile region — see
   *  `followMeDrag.ts` for what this approximates and why. Null when the
   *  path can't be chained or the plane/boundary can't be read. */
  private _buildWalk(sketchHandle: bigint, regionHandle: bigint): SeamWalk | null {
    if (this.pathPoly === null) return null
    try {
      const plane = this._profilePlane(sketchHandle)
      if (plane === null) return null
      const loop = this._profileRing(sketchHandle, regionHandle).flat()
      if (loop.length < 9) return null
      const centroid = _centroidOfFlat(loop)
      return seamWalk(this.pathPoly, plane, centroid)
    } catch {
      return null
    }
  }

  /**
   * K2 — advance the drag's SIGNED arc-length accumulator to the walk
   * position nearest `ray`, from the current `dragging` stage (a no-op,
   * returning `rawU` itself, outside that stage). `rawU` is this frame's
   * raw, UNSIGNED forward-walk arc length (`nearestOnWalk`, always in
   * `[0, walk.total]`).
   *
   * OPEN path: returned unchanged — `nearestOnWalk` is already monotonic
   * end-to-end, so there is no reverse direction to disambiguate (the
   * kernel refuses a negative stop on an open path outright).
   *
   * CLOSED path: `rawU` alone can't tell "just started dragging backward"
   * from "dragged almost an entire lap forward" — both land near the same
   * raw value on the WRONG side of the loop from the seam (see the
   * `DraggingStage` doc's worked example). The fix is the drag's own
   * HISTORY: take the SHORTEST-arc delta between this frame's `rawU` and
   * last frame's (`lastRawU`) — wrapped by `±walk.total` so a delta that
   * would exceed half the loop is read the other way around instead —
   * and accumulate it onto the running signed total (`liveLen`). A real
   * drag never jumps more than a small fraction of the loop between two
   * consecutive pointer-move frames, so the shortest-arc reading is the
   * true one; the accumulated total can legitimately exceed a single
   * `nearestOnWalk` query's range, which is exactly the point — it is a
   * running position, not a fresh snapshot.
   *
   * DELIBERATELY UNCLAMPED. A drag that goes past a full lap and then
   * reverses needs to remember HOW FAR past — clamping the returned value
   * here (and feeding that clamped value back in as next frame's `liveLen`)
   * would silently discard that overshoot, desyncing the stored
   * accumulator from `lastRawU` (which always keeps the true, unclamped
   * sensor reading): a tiny reverse tick right after a big overshoot would
   * then read as a real, large partial-sweep shortfall instead of staying
   * pinned at "still past a full lap." `_clampedDragLen` is the only place
   * that bounds the value, applied once at each point of USE (the VCB
   * readout, the preview, the committed `stop_len`) — never baked back into
   * the stored state this method's own `liveLen + delta` builds on.
   */
  private _advanceDragLen(rawU: number): number {
    if (this.stage.kind !== 'dragging') return rawU
    const { walk, closed, lastRawU, liveLen } = this.stage
    if (!closed || !(walk.total > 1e-9)) return rawU
    let delta = rawU - lastRawU
    if (delta > walk.total / 2) delta -= walk.total
    else if (delta < -walk.total / 2) delta += walk.total
    return liveLen + delta
  }

  /** Bound a (possibly past-a-full-lap) signed drag length to `±walk.total`
   *  for display/commit — see `_advanceDragLen`'s doc for why the STORED
   *  accumulator must stay unclamped while only the value sent onward here
   *  is bounded. A no-op outside `dragging` (returns `signedLen` as-is). */
  private _clampedDragLen(signedLen: number): number {
    if (this.stage.kind !== 'dragging') return signedLen
    const total = this.stage.walk.total
    return Math.max(-total, Math.min(total, signedLen))
  }

  onKey(ev: KeyboardEvent): void {
    if (!isBareModifier(ev.key)) this.note = ''
    if (ev.key === 'Escape') {
      if (this.stage.kind === 'pick-path' && this.retype.isOpen) {
        this.disarmRetype()
        return
      }
      if (this.stage.kind === 'dragging') {
        this._abandonDrag()
        return
      }
      if (this.stage.kind === 'pick-profile' && (this.typed !== '' || !isDefaultSweepOpts(this.opts))) {
        // Clear what was typed first; the picked path stays for another try.
        this.typed = ''
        this.opts = { ...DEFAULT_SWEEP_OPTS }
        this.onMeasurementCb('')
        return
      }
      if (this.stage.kind === 'pick-profile') {
        // Step back one stage: drop the picked path, keep the tool.
        this.stage = { kind: 'pick-path' }
            this.typed = ''
        this.hoveredRegion = null
        this.hoveredProfileFace = null
        this.hoverLockedHint = null
        this.opts = { ...DEFAULT_SWEEP_OPTS }
        this._clearPath()
        this._clearHover()
        this.onMeasurementCb('')
      } else {
        this.cancel()
      }
      return
    }

    // ── Ended window: typed keys show blocked (D39) ──
    if (this.stage.kind === 'pick-path') {
      this._checkRetype()
      if (this.retype.status() === 'ended') {
        if (this.retype.endedCaptures(ev.key)) this._showEnded(this.retype.endedKey(ev.key))
        return
      }
      this._retypeKey(ev)
      return
    }

    // ── Numeric VCB — live at the profile stage AND while dragging ──
    if (ev.key === 'Enter') {
      // A twist (30°), end size (40%) or station count (8s) sets an option
      // and keeps the gesture going; a plain number is a partial-sweep length.
      const token = parseToken(this.typed.trim())
      if (token !== null) {
        this.opts = this._withToken(this.opts, token)
        this.typed = ''
        this._reportTyped()
        return
      }
      if (TWIST && isZeroPercent(this.typed)) {
        this.onToast(endSizeZero())
        this.typed = ''
        this.onMeasurementCb('')
        return
      }
      if (this._refusedHere()) return
      const meters = parseTypedLength(this.typed)
      // Blocked: the box is already red and stays so.
      if (meters !== null && this._optionsBlocked()) {
        this._reportTyped()
        return
      }
      if (meters === null) {
        if (this.typed !== '') {
          noteTypedAttempt()
          this.showTypedEntry()
        }
        return
      }
      // K2: typed entry always commits FORWARD. The signed drag-direction
      // concept (see `_advanceDragLen`) only exists for the pointer
      // gesture's own history — a typed length has no direction to read a
      // sign from, and the length grammar happens to accept a leading `-`
      // (`editLengthBuffer`) for other tools' sake; that must not silently
      // reach the kernel's reverse-sweep meaning here.
      const stopLen = Math.abs(meters)
      // A KeyboardEvent carries its own live modifier state — no need to
      // route this through `_mergeModifier` (that field exists only because
      // `onPointerDown`/`onPointerUp` don't carry the raw DOM event).
      const merge = ev.ctrlKey || ev.metaKey
      if (this.stage.kind === 'dragging') {
        this._commit(
          this.stage.path,
          this.stage.sketchHandle,
          this.stage.regionHandle,
          this.stage.pickRay,
          stopLen,
          merge,
        )
        return
      }
      // pick-profile: a typed length commits a partial sweep directly
      // against whatever profile is under the cursor right now — a drag is
      // not required first (E4: "typing a length + Enter at the profile
      // stage commits a partial sweep of that length").
      if (this.hoveredRegion !== null) {
        this._commit(
          this.stage.path,
          this.hoveredRegion.sketchHandle,
          this.hoveredRegion.regionHandle,
          this.hoveredRegion.pickRay,
          stopLen,
          merge,
        )
      } else if (this.hoveredProfileFace !== null) {
        const { objectHandle, faceHandle } = this.hoveredProfileFace
        this._commitFaceProfile(objectHandle, faceHandle, this.stage.path, this.stage.pathSource, stopLen)
      } else {
        this.typedUnused = true
        this._reportTyped()
      }
      return
    }

    // Space with nothing typed is the host's (back to Select), not an entry.
    if (ev.key === ' ' && this.typed === '' && this.stage.kind === 'pick-profile') return
    if (isEntryKey(this.typed, ev.key, isInputKey)) {
      this.typed = typeInto(this.typed, ev.key, (b, k) => editBuffer(b, k, getLengthUnit()))
      this.typedUnused = false
      this.refused = null
      this._reportTyped()
    }
  }

  /** The box the open buffer is read by. */
  private _entryBox(): EntryBox {
    return TWIST ? 'lengthOrShape' : 'length'
  }

  typedEntryClass(): EntryClass | null {
    return openEntryClass(this.typed, this._entryBox())
  }

  /** Report the typed buffer again, red when it cannot be read (ruling 6). */
  showTypedEntry(): void {
    this._reportTyped()
  }

  /** A click that would use the typed buffer commits nothing when the buffer
   *  cannot be read: the entry stays, red. */
  private _clickUsesUnread(): boolean {
    if (this.typed === '') return false
    noteTypedAttempt()
    if (typedEntryBlocked(this.typed, this._entryBox()) === undefined) return false
    this.showTypedEntry()
    return true
  }

  /** Show the typed entry, in red when it cannot be used as things stand. */
  private _reportTyped(): void {
    const unread = typedEntryBlocked(this.typed, this._entryBox())
    if (unread !== undefined) {
      this.onMeasurementCb(typedLengthReadout(this.typed), { blocked: unread })
      return
    }
    if (this.refused !== null && this._refusedHere()) {
      this.onMeasurementCb(typedLengthReadout(this.typed), { blocked: { code: 'TypedValueUnused', reason: this.refused.reason } })
      return
    }
    // Options a closed path cannot take stay in the box, in red.
    if (this.typed === '') {
      const text = this._optionsBlocked() ? sweepOptsText(this.opts) : ''
      if (text === '') this.onMeasurementCb('')
      else this.onMeasurementCb(text, { blocked: { code: 'TypedValueUnused', reason: closedPathWarning() } })
      return
    }
    let reason: string | null = null
    if (this.stage.kind !== 'pick-path') {
      if (this.typedUnused) {
        reason = this.hoverLockedHint ?? t`Point at the profile to sweep, then press Enter.`
      } else if (this._optionsBlocked() || (this._pathIsClosed(this.stage.path) && parseToken(this.typed.trim()) !== null)) {
        reason = closedPathWarning()
      }
    }
    const text = typedLengthReadout(this.typed)
    if (reason === null) this.onMeasurementCb(text)
    else this.onMeasurementCb(text, { blocked: { code: 'TypedValueUnused', reason } })
  }

  /** The profile under the pointer, or null over none. */
  private _hoveredProfileKey(): string | null {
    const region = this.hoveredRegion
    if (region !== null) return `region:${region.sketchHandle}:${region.regionHandle}`
    const face = this.hoveredProfileFace
    return face === null ? null : `face:${face.objectHandle}:${face.faceHandle}`
  }

  /** Whether the entry shown is the one refused on the profile under the
   *  pointer. */
  private _refusedHere(): boolean {
    return this.refused !== null && this.typed !== '' && this.typed === this.refused.text &&
      this.refused.profile === this._hoveredProfileKey() &&
      // The same digits are another length after a unit change.
      this.refused.meters === parseTypedLength(this.typed)
  }

  /** A twist, end size or station count still in the box when the sweep is
   *  committed counts as entered. A closed path takes none: the box already
   *  shows it in red, and the plain sweep goes ahead. */
  private _applyPendingOption(path: PathTarget): void {
    const token = parseToken(this.typed.trim())
    if (token !== null && !this._pathIsClosed(path)) this.opts = this._withToken(this.opts, token)
  }

  /** `opts` with one typed token applied. */
  private _withToken(opts: SweepOpts, token: NonNullable<ReturnType<typeof parseShapeToken>>): SweepOpts {
    switch (token.kind) {
      case 'angle': return { ...opts, twist: token.radians }
      case 'percent': return { ...opts, endScale: token.ratio }
      case 'count': return { ...opts, stations: token.n }
    }
  }

  /**
   * Typing at the idle path stage while the retype window is open: a twist,
   * end size or station count redoes the sweep just made, exactly as a click
   * with those options would have. Plain numbers are ignored here (a partial
   * length needs a profile under the cursor).
   */
  private _retypeKey(ev: KeyboardEvent): void {
    if (!this.retype.isOpen) return
    if (ev.key === 'Enter') {
      const buf = this.typed
      const token = parseToken(buf.trim())
      const unreadable = token === null && !isZeroPercent(buf) && parseTypedLength(buf) === null
      if (unreadable && /\d/.test(buf)) {
        noteTypedAttempt()
        this.showTypedEntry() // the entry stays, red, for Backspace to correct
        return
      }
      this.typed = ''
      this.onMeasurementCb('')
      if (token === null) {
        if (isZeroPercent(buf)) this.onToast(endSizeZero())
        return
      }
      this._retypeApply(token, buf)
      return
    }
    if (isEntryKey(this.typed, ev.key, isInputKey)) {
      this.typed = typeInto(this.typed, ev.key, (b, k) => editBuffer(b, k, getLengthUnit()))
      const unread = typedEntryBlocked(this.typed, this._entryBox())
      if (unread !== undefined) this.onMeasurementCb(typedLengthReadout(this.typed), { blocked: unread })
      else this.onMeasurementCb(typedLengthReadout(this.typed))
    }
  }

  private _retypeApply(token: NonNullable<ReturnType<typeof parseShapeToken>>, typedText: string): void {
    const result: { id: bigint | null } = { id: null }
    const run = (spec: RetypeSpec, opts: SweepOpts): boolean => {
      try {
        result.id = spec.invoke(opts)
        return true
      } catch (err) {
        this._toastRefusal(err)
        return false
      }
    }
    const spec = this.retype.spec
    if (spec === null) return
    const nextOpts = this._withToken(spec.opts, token)
    const outcome = this.retype.apply(
      (s) => run(s, nextOpts),
      (s) => run(s, s.opts),
      (s) => ({ ...s, opts: nextOpts }),
    )
    if (outcome === 'stale') {
      this._showEndedFrom(typedText)
      return
    }
    if (result.id !== null) {
      this.onCommit(result.id)
      // A refused retype that swept the original again set nothing.
      if (outcome !== 'ok') return
      // Say what the retype did; the sweep itself looks much the same.
      const noteTwist = token.kind === 'angle' ? formatDegrees(token.radians) : ''
      const noteEnd = token.kind === 'percent' ? formatPercent(token.ratio) : ''
      const noteStations = token.kind === 'count' ? token.n : 0
      this.note =
        token.kind === 'angle'
          ? t`Twist set to ${noteTwist}.`
          : token.kind === 'percent'
            ? t`End size set to ${noteEnd}.`
            : t`Stations set to ${noteStations}.`
      this.noteRay = this.lastMoveRay
    }
  }

  private _toastRefusal(err: unknown): void {
    const code = parseKernelErrorCode(err)
    const rawMsg = err instanceof Error ? err.message : String(err)
    this.onToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
  }

  cancel(): void {
    this.stage = { kind: 'pick-path' }
    this.typed = ''
    this.refused = null
    this._endedText = ''
    this.opts = { ...DEFAULT_SWEEP_OPTS }
    this.retype.close()
    this.hoveredRegion = null
    this.hoveredProfileFace = null
    this.hoverLockedHint = null
    // Route every live overlay through its own proper disposal FIRST — a fat
    // line (`LineSegments2`) needs `disposeFatSegments` to drop its material
    // from the resolution registry (`fatLine.ts`), which the generic
    // `clearPreview` sweep below does not know to do (it disposes the
    // geometry/material fine via the `instanceof THREE.Mesh` branch, since
    // `LineSegments2` extends `Mesh`, but never calls `disposeFatSegments`,
    // leaking the material reference in that registry forever). `clearPreview`
    // then only needs to catch anything these don't already own.
    this._clearPath()
    this._clearHover()
    this._clearDragPreview()
    this.onMeasurementCb('')
    clearPreview(this.preview)
  }

  /**
   * Resolve a preselection into a path. Drawn refs (edges, curves, shapes)
   * contribute their edges; they must all live in ONE free sketch.
   * Anything else (objects, groups…) yields no preselected path — the tool
   * starts at pick-path instead. Stale handles resolve to nothing.
   *
   * The selection is honored exactly as picked — a single selected edge
   * sweeps that one segment, however long the polyline it belongs to. This
   * used to expand a sole edge to its whole connected island, which made a
   * deliberate one-segment path unreachable from a preselection; the
   * whole-run intent now has its own gesture (triple-click with the Select
   * tool selects the island), and the in-tool path click keeps its island
   * pickup for discoverability. Curves (an arc's facets) and islands still
   * contribute all their edges — those ARE the unit the user selected.
   */
  private _pathFromSelection(selection: readonly NodeRef[]): PathTarget | null {
    let sketchHandle: bigint | null = null
    const edges = new Set<bigint>()
    for (const ref of selection) {
      if (!isDraftRef(ref)) continue
      // Only drawing in a FREE sketch is a sweepable path (a drawing on a
      // face has no sketch handle to hand the kernel).
      const r = resolveDraft(this.wasmScene, ref)
      if (r === null) return null // stale handle — no usable preselection
      for (const e of r.edges) {
        if (e.store.kind !== 'free') return null
        if (sketchHandle === null) sketchHandle = e.store.sketch
        else if (sketchHandle !== e.store.sketch) return null // spans two sketches
        try {
          const island = this.wasmScene.sketch_island_at_edge_positions(
            e.store.sketch, new Float64Array(e.a), new Float64Array(e.b),
          )
          if (island === undefined) return null
          for (const h of this.wasmScene.sketch_island_edges(e.store.sketch, island)) {
            const ends = this.wasmScene.sketch_edge_endpoints(e.store.sketch, h)
            if (ends === undefined) continue
            const same = (i: number, p: readonly number[]) =>
              Math.abs(ends[i] - p[0]) <= 1e-6 && Math.abs(ends[i + 1] - p[1]) <= 1e-6 && Math.abs(ends[i + 2] - p[2]) <= 1e-6
            if ((same(0, e.a) && same(3, e.b)) || (same(0, e.b) && same(3, e.a))) edges.add(h)
          }
        } catch {
          return null // stale handle — no usable preselection
        }
      }
    }
    if (sketchHandle === null || edges.size === 0) return null
    return { kind: 'edges', sketchHandle, edgeHandles: [...edges] }
  }

  /**
   * Resolve a path-stage pick. A sketch edge expands to its whole connected
   * island (the shape the user drew — the kernel refuses a branching island
   * with its own guidance) and is always a usable target — sketch edges carry
   * world coordinates and are NOT frame-gated (only the face branch is).
   *
   * A solid face means "run around this face's outer boundary", but ONLY when
   * it is a face the sweep can place correctly (plain, top-level, non-
   * instanced — the FACE FRAME GUARD). An ineligible face is reported as such
   * so the click is refused with copy instead of silently sweeping the wrong
   * frame, and so the hover preview never renders on it.
   */
  private _pickPath(ray: Ray): PathPick {
    const edgePath = pickEdgePath(this.wasmScene, ray)
    if (edgePath !== null) return { kind: 'target', path: { kind: 'edges', ...edgePath } }

    const facePick = this.wasmScene.pick_face(
      ray.origin[0], ray.origin[1], ray.origin[2],
      ray.direction[0], ray.direction[1], ray.direction[2],
    )
    if (facePick !== undefined) {
      let object: bigint
      let face: bigint
      let instance: bigint | undefined
      let occurrence: number | undefined
      try {
        object = facePick.object()
        face = facePick.face()
        instance = facePick.instance()
        occurrence = instance === undefined ? undefined : facePickOccurrence(facePick)
      } finally {
        facePick.free()
      }
      if (!this._faceFollowable(object, instance, false)) {
        return { kind: 'ineligible-face', message: this._ineligibleFaceHint(instance, false) }
      }
      return { kind: 'target', path: { kind: 'face', objectHandle: object, faceHandle: face, instance, occurrence } }
    }
    return { kind: 'none' }
  }

  /**
   * Commit a sketch-region-profile sweep. `stopLen` is the optional
   * partial-sweep arc length (E4) — `undefined` sweeps the full path exactly
   * as before. `merge` (the live Ctrl/Cmd read — see `_mergeModifier`'s doc)
   * only ever changes anything for a face-loop path from a plain object (the
   * MERGE GESTURE); it is silently a no-op on an edge path or an
   * instance-face path, neither of which has a merged wasm entry point.
   *
   * `fallback` is computed BEFORE the kernel call from whatever stage this
   * commit is running from (`pick-profile` or `dragging`), so a refusal drops
   * back to the PROFILE stage (path still picked/highlighted) rather than
   * leaving a stale, already-released `dragging` stage behind.
   */
  private _commit(
    path: PathTarget,
    sketchHandle: bigint,
    regionHandle: bigint,
    pickRay: Ray,
    stopLen?: number,
    merge = false,
    /** `stopLen` was typed and committed by a click: refused, the click does
     *  nothing and the box turns red. */
    fromClick = false,
  ): void {
    const fallback: Stage =
      this.stage.kind === 'dragging' || this.stage.kind === 'pick-profile'
        ? { kind: 'pick-profile', path: this.stage.path, pathSource: this.stage.pathSource }
        : { kind: 'pick-path' }
    const opts = { ...this.opts }
    const clickText = this.stage.kind === 'dragging' ? this.stage.clickText : this.typed
    // A retype replays the sweep after an undo, which re-keys the profile's
    // handles: find the same profile again by looking at it, not by handle.
    // A definition-owned region reads back in definition coordinates, so
    // inside an instance the world ray that picked it is the one to repeat.
    const activeInstance = this._activeInstance
    const lookRay = activeInstance !== null ? pickRay : this._profileRay(sketchHandle, regionHandle)
    const replay = (o: SweepOpts, merged: boolean): bigint => {
      const hit = lookRay === null ? null : pickRegionAt(this.wasmScene, lookRay, activeInstance)
      return this._invokeFollowMe(
        path, hit?.sketchHandle ?? sketchHandle, hit?.regionHandle ?? regionHandle, stopLen, merged, o,
      )
    }
    // Read before the commit consumes the profile and the path is cleared.
    const endsAtCorner = this._stopSnapsToCorner(sketchHandle, regionHandle, stopLen)
    const sayCorner = (): void => {
      if (!endsAtCorner) return
      this.note = sweepEndedAtCorner()
      this.noteRay = this.lastMoveRay
    }
    try {
      this._guardClosedPath(path, opts)
      const objectId = this._invokeFollowMe(path, sketchHandle, regionHandle, stopLen, merge, opts)
      this._finishCommit(objectId, { invoke: (o) => replay(o, merge), opts })
      sayCorner()
    } catch (err) {
      // MERGE FALLBACK (K4): a corner/edge-only contact refuses the MERGE
      // itself (`DegenerateContact` — the boolean step found no real
      // overlap to subtract or union), but the plain separate-birth sweep
      // this same profile/path pair would otherwise commit is still
      // perfectly valid. Retry it once, silently, before giving up — the
      // same "try the other thing" instinct the kernel's own
      // `Document::follow_me_merged` already applies one layer in (an
      // Intersect probe failing falls back to Union), just applied one
      // layer OUT, at the gesture the merge flag controls. `merge` being
      // true is what guarantees this branch is even reachable: a plain
      // commit never calls the merged wasm entry point at all (see
      // `_invokeFollowMe`), so it can never produce this code in the first
      // place. `ArrangementFailed` (the boolean could not resolve where the
      // sweep meets the solid, a refusal that arose as `DegenerateContact`
      // before it had a name of its own) takes the same fallback, with a
      // note that does not claim the two only touch.
      const code = parseKernelErrorCode(err)
      // `ResultTooThin` (a sliver the boolean could not merge away, which used to
      // arrive as `DegenerateContact`) and `OperandFaceNotFlat` (a face of
      // the solid being merged into is too bent to cut) are both properties
      // of the merge against the existing solid; the separate sweep never
      // touches that solid, so the same fallback applies.
      if (
        merge &&
        (code === 'DegenerateContact' ||
          code === 'ArrangementFailed' ||
          code === 'ResultTooThin' ||
          code === 'OperandFaceNotFlat' ||
          code === 'GroupedOperand')
      ) {
        try {
          const objectId = this._invokeFollowMe(path, sketchHandle, regionHandle, stopLen, false, opts)
          this._finishCommit(objectId, { invoke: (o) => replay(o, false), opts })
          sayCorner()
          this.onToast(
            code === 'DegenerateContact'
              ? t`The profile only touches the solid at an edge or corner — left as a separate object.`
              : code === 'ArrangementFailed'
                ? t`Hew couldn't join the sweep to the solid where they meet — left as a separate object.`
                : code === 'ResultTooThin'
                  ? t`Joining the sweep to the solid would leave a piece too thin to keep — left as a separate object.`
                  : code === 'OperandFaceNotFlat'
                    ? t`The solid has a face that isn't flat enough to join the sweep to — left as a separate object.`
                    : t`The solid is inside a group — left as a separate object.`,
          )
          return
        } catch (fallbackErr) {
          // The separate-birth sweep failed too — ITS refusal is what the
          // user needs to hear now, the merge's is superseded.
          if (fromClick) this._blockClick(path, fallback, fallbackErr, clickText, pickRay, stopLen)
          else this._refuseCommit(path, fallback, fallbackErr, stopLen)
          return
        }
      }
      // Typed refusal: keep the picked path so the user can adjust the
      // profile and click (or drag/type) again.
      if (fromClick) this._blockClick(path, fallback, err, clickText, pickRay, stopLen)
      else this._refuseCommit(path, fallback, err, stopLen)
    }
  }

  /** Whether `stopLen` falls inside a corner's miter span, so the kernel
   *  ends the sweep at the corner (the same rule, mirrored in
   *  `followMeDrag.snapStopToCorner`). False for a full sweep. */
  private _stopSnapsToCorner(sketchHandle: bigint, regionHandle: bigint, stopLen: number | undefined): boolean {
    if (stopLen === undefined) return false
    try {
      const walk = this._buildWalk(sketchHandle, regionHandle)
      if (walk === null) return false
      const ring = this._profileRing(sketchHandle, regionHandle)
      return snapStopToCorner(walk, ring, stopLen, this.opts).corner !== null
    } catch {
      return false
    }
  }

  /** A ray looking at a world profile region from its plane's normal side,
   *  kept to find the region again after an undo re-keys its handle. Null for
   *  a stale region. */
  private _profileRay(sketchHandle: bigint, regionHandle: bigint): Ray | null {
    try {
      const ring = regionRing(this.wasmScene, sketchHandle, regionHandle)
      const pl = this.wasmScene.sketch_plane(sketchHandle)
      if (ring.length < 3 || pl === undefined || pl.length < 6) return null
      return rayAtProfile(ring, [pl[3], pl[4], pl[5]])
    } catch {
      return null
    }
  }

  /** Shared success cleanup for every commit path (`_commit`,
   *  `_commitFaceProfile`, and the K4 merge fallback above): drop back to
   *  `pick-path`, clear every live overlay, and fire the caller's commit
   *  callback. */
  private _finishCommit(objectId: bigint, redo?: RetypeSpec): void {
    const closed = this.stage.kind !== 'pick-path' && this._pathIsClosed(this.stage.path)
    this.stage = { kind: 'pick-path' }
    this.typed = ''
    this.opts = { ...DEFAULT_SWEEP_OPTS }
    // The options reset for the next gesture, but the sweep just made stays
    // retypeable: a twist or end size typed now redoes it. Not around a closed
    // path, which takes none of them.
    if (TWIST && !closed && redo !== undefined && typeof this.wasmScene.history_generation === 'function') {
      // Arming is part of the commit, not a foreign write (D36).
      this.retype.ownWrite(() => this.retype.arm(redo))
    } else {
      this.retype.close()
    }
    this.hoveredRegion = null
    this.hoveredProfileFace = null
    this._clearPath()
    this._clearHover()
    this._clearDragPreview()
    this.onMeasurementCb('')
    this.onCommit(objectId)
  }

  /** A click whose typed length the kernel will not sweep does nothing: no
   *  toast, the entry stays in the box, red, with the reason, and the profile
   *  under the cursor is marked again. */
  private _blockClick(
    path: PathTarget,
    fallback: Stage,
    err: unknown,
    text: string,
    ray: Ray | null,
    stopLen?: number,
  ): void {
    this.stage = fallback
    this.typed = text
    if (text !== '') noteTypedAttempt()
    this._clearDragPreview()
    const code = parseKernelErrorCode(err)
    const rawMsg = err instanceof Error ? err.message : String(err)
    // The shared copy says to click the profile, which needs the entry gone.
    const reason = code === 'AmbiguousInstanceScale'
      ? t`This component instance is scaled unevenly, so Follow Me can't stop a sweep partway along the path inside it. Press Esc to clear the length, then click the profile.`
      : this._refusalMessage(path, code, rawMsg, stopLen)
    this.onMeasurementCb(typedLengthReadout(text), { blocked: { code: 'TypedValueUnused', reason } })
    this.profileHoverKey = null
    if (ray !== null) this._hoverProfile(ray)
    this.refused = { profile: this._hoveredProfileKey(), text, meters: parseTypedLength(text), reason }
  }

  /** Shared refusal cleanup: drop back to `fallback` (the picked path stays
   *  live) and toast the typed error. `stopLen` is threaded through to
   *  `_refusalMessage` — K2's negative-stop corner refusal reads it. */
  private _refuseCommit(path: PathTarget, fallback: Stage, err: unknown, stopLen?: number): void {
    this.stage = fallback
    this.typed = ''
    this._clearDragPreview()
    this.onMeasurementCb('')
    const code = parseKernelErrorCode(err)
    const rawMsg = err instanceof Error ? err.message : String(err)
    this.onToast(this._refusalMessage(path, code, rawMsg, stopLen), code ?? undefined)
  }

  /** The actual wasm call for a sketch-region profile, routed by what kind of
   *  path it is — see the PathTarget/FACE FRAME GUARD/MERGE GESTURE docs for
   *  why each branch calls what it does. */
  private _invokeFollowMe(
    path: PathTarget,
    sketchHandle: bigint,
    regionHandle: bigint,
    stopLen: number | undefined,
    merge: boolean,
    opts: SweepOpts = this.opts,
  ): bigint {
    const plain = isDefaultSweepOpts(opts)
    const { twist, endScale, stations } = opts
    const activeInstance = this._activeInstance
    if (path.kind === 'edges') {
      if (activeInstance !== null) {
        // Inside a component instance the profile region is owned by the
        // definition, which only the `_in_instance` family accepts.
        const edges = new BigUint64Array(path.edgeHandles)
        return plain
          ? this.wasmScene.follow_me_along_edges_in_instance(
              activeInstance, sketchHandle, regionHandle, path.sketchHandle, edges, stopLen,
            )
          : this.wasmScene.follow_me_along_edges_in_instance_with(
              activeInstance, sketchHandle, regionHandle, path.sketchHandle, edges, stopLen,
              twist, endScale, stations,
            )
      }
      return plain
        ? this.wasmScene.follow_me_along_edges(
            sketchHandle,
            regionHandle,
            path.sketchHandle,
            new BigUint64Array(path.edgeHandles),
            stopLen,
            this._activeGroup,
          )
        : this.wasmScene.follow_me_along_edges_with(
            sketchHandle,
            regionHandle,
            path.sketchHandle,
            new BigUint64Array(path.edgeHandles),
            stopLen,
            this._activeGroup,
            twist,
            endScale,
            stations,
          )
    }
    if (activeInstance !== null) {
      // Editing INSIDE a component instance's own definition (component-
      // edit-parity.md phase A2): `_faceFollowable` already scoped the path
      // pick to a member of THIS instance, so `path.objectHandle` is a
      // definition member — route through the `_in_instance` family instead
      // of the world one. No group-birth surface here either (mirrors the
      // world variants' merge entry point, which also has none).
      if (!plain) {
        return merge
          ? this.wasmScene.follow_me_merged_around_face_in_instance_with(
              activeInstance, sketchHandle, regionHandle, path.objectHandle, path.faceHandle, stopLen,
              twist, endScale, stations,
            )
          : this.wasmScene.follow_me_around_face_in_instance_with(
              activeInstance, sketchHandle, regionHandle, path.objectHandle, path.faceHandle, stopLen,
              twist, endScale, stations,
            )
      }
      return merge
        ? this.wasmScene.follow_me_merged_around_face_in_instance(
            activeInstance, sketchHandle, regionHandle, path.objectHandle, path.faceHandle, stopLen,
          )
        : this.wasmScene.follow_me_around_face_in_instance(
            activeInstance, sketchHandle, regionHandle, path.objectHandle, path.faceHandle, stopLen,
          )
    }
    if (path.instance !== undefined) {
      // No group-birth surface on the instance-face entry point — always
      // top-level, regardless of `_activeGroup` (the kernel scoped it that
      // way; see the field doc). The picked placement rides along; a pick
      // that cannot name one sends nothing and the kernel's own rule applies.
      const occ: [number] | [] = path.occurrence === undefined ? [] : [path.occurrence]
      return plain
        ? this.wasmScene.follow_me_around_instance_face(
            sketchHandle,
            regionHandle,
            path.instance,
            path.objectHandle,
            path.faceHandle,
            stopLen,
            ...occ,
          )
        : this.wasmScene.follow_me_around_instance_face_with(
            sketchHandle,
            regionHandle,
            path.instance,
            path.objectHandle,
            path.faceHandle,
            stopLen,
            twist,
            endScale,
            stations,
            ...occ,
          )
    }
    if (merge) {
      return plain
        ? this.wasmScene.follow_me_merged_around_face(
            sketchHandle,
            regionHandle,
            path.objectHandle,
            path.faceHandle,
            stopLen,
          )
        : this.wasmScene.follow_me_merged_around_face_with(
            sketchHandle,
            regionHandle,
            path.objectHandle,
            path.faceHandle,
            stopLen,
            twist,
            endScale,
            stations,
          )
    }
    return plain
      ? this.wasmScene.follow_me_around_face(
          sketchHandle,
          regionHandle,
          path.objectHandle,
          path.faceHandle,
          stopLen,
          this._activeGroup,
        )
      : this.wasmScene.follow_me_around_face_with(
          sketchHandle,
          regionHandle,
          path.objectHandle,
          path.faceHandle,
          stopLen,
          this._activeGroup,
          twist,
          endScale,
          stations,
        )
  }

  /** Whether sweeping `path` in full goes around a loop (a face loop or a
   *  closed drawn chain). */
  private _pathIsClosed(path: PathTarget): boolean {
    return path.kind === 'face' || (this.pathPoly?.closed ?? false)
  }

  /** Whether the options set so far would refuse any sweep of the path. */
  private _optionsBlocked(): boolean {
    return this.stage.kind !== 'pick-path' && !isDefaultSweepOpts(this.opts) && this._pathIsClosed(this.stage.path)
  }

  /**
   * A twist, end size or station count needs an open path: the kernel refuses
   * them on a face loop or a closed drawn chain (`TwistNeedsOpenPath`), for a
   * partial sweep too. Say so before calling rather than after, with the same
   * copy the kernel's refusal gets.
   */
  private _guardClosedPath(path: PathTarget, opts: SweepOpts): void {
    if (isDefaultSweepOpts(opts)) return
    if (this._pathIsClosed(path)) throw new Error('TwistNeedsOpenPath: twist and end size need an open path')
  }

  /**
   * Commit a SOLID-FACE profile (design §3a) — the fallback pick when a
   * profile-stage click misses every sketch region. Never carries a `merge`
   * flag: when the profile face belongs to the SAME solid the (face-loop)
   * path runs on, `follow_me_face_around_face`/`follow_me_face_along_edges`
   * merge automatically, kernel-side, from the object identity alone (design
   * §3b) — there is no modifier to read here. `stopLen` is the optional
   * partial-sweep arc length, exactly as `_commit`'s.
   */
  private _commitFaceProfile(
    profileObject: bigint,
    profileFace: bigint,
    path: PathTarget,
    pathSource: PathSource,
    stopLen?: number,
    fromClick = false,
  ): void {
    const fallback: Stage = { kind: 'pick-profile', path, pathSource }
    const opts = { ...this.opts }
    const invoke = (o: SweepOpts): bigint =>
      this._invokeFaceProfile(profileObject, profileFace, path, stopLen, o)
    try {
      this._guardClosedPath(path, opts)
      this._finishCommit(invoke(opts), { invoke, opts })
    } catch (err) {
      if (fromClick) this._blockClick(path, fallback, err, this.typed, this.lastMoveRay, stopLen)
      else this._refuseCommit(path, fallback, err, stopLen)
    }
  }

  /** The wasm call for a solid-face profile — plain or with sweep options. */
  private _invokeFaceProfile(
    profileObject: bigint,
    profileFace: bigint,
    path: PathTarget,
    stopLen: number | undefined,
    opts: SweepOpts,
  ): bigint {
    const activeInstance = this._activeInstance
    const plain = isDefaultSweepOpts(opts)
    const { twist, endScale, stations } = opts
    // Editing INSIDE a component instance's own definition (component-
    // edit-parity.md phase A2): `profileObject` is a definition member
    // (`_faceFollowable` scoped the profile pick to THIS instance too) —
    // route through the `_in_instance` family.
    if (activeInstance !== null) {
      if (path.kind === 'edges') {
        const edges = new BigUint64Array(path.edgeHandles)
        return plain
          ? this.wasmScene.follow_me_face_along_edges_in_instance(
              activeInstance, profileObject, profileFace, path.sketchHandle, edges, stopLen,
            )
          : this.wasmScene.follow_me_face_along_edges_in_instance_with(
              activeInstance, profileObject, profileFace, path.sketchHandle, edges, stopLen,
              twist, endScale, stations,
            )
      }
      return plain
        ? this.wasmScene.follow_me_face_around_face_in_instance(
            activeInstance, profileObject, profileFace, path.objectHandle, path.faceHandle, stopLen,
          )
        : this.wasmScene.follow_me_face_around_face_in_instance_with(
            activeInstance, profileObject, profileFace, path.objectHandle, path.faceHandle, stopLen,
            twist, endScale, stations,
          )
    }
    if (path.kind === 'edges') {
      const edges = new BigUint64Array(path.edgeHandles)
      return plain
        ? this.wasmScene.follow_me_face_along_edges(
            profileObject, profileFace, path.sketchHandle, edges, stopLen,
          )
        : this.wasmScene.follow_me_face_along_edges_with(
            profileObject, profileFace, path.sketchHandle, edges, stopLen,
            twist, endScale, stations,
          )
    }
    return plain
      ? this.wasmScene.follow_me_face_around_face(
          profileObject, profileFace, path.objectHandle, path.faceHandle, stopLen,
        )
      : this.wasmScene.follow_me_face_around_face_with(
          profileObject, profileFace, path.objectHandle, path.faceHandle, stopLen,
          twist, endScale, stations,
        )
  }

  /**
   * Plain-language copy for a refused sweep. Two refusals mean something
   * different when the path is a *solid face* the user clicked directly: the
   * generic drawn-path copy talks about placing the profile on a
   * perpendicular surface, but here the profile is already placed and the
   * FACE is the wrong one — so name the face. Everything else defers to the
   * shared kernel-error table (kernelErrors.ts), the one surfacing path.
   *
   * K2: a NEGATIVE `stopLen` that comes back `PathTooTight` can mean either
   * of two different things kernel-side (confirmed by reading
   * `Object::from_follow_me_impl`, not assumed): a CORNER seam refuses a
   * reversed stop outright (a corner closes in one direction only, by
   * design — the `Anchor::Corner` arm's own guard), OR the reversed walk
   * genuinely folds into itself at a bend narrower than the profile (the
   * SAME generic advance/self-intersection check a forward sweep can also
   * fail, just now failing on the reversed geometry instead) — the two
   * share one error code with no way to tell them apart from here. The
   * copy below is worded to cover BOTH honestly rather than naming
   * "corner" specifically and risking a wrong explanation for the second
   * case; it still wins over the generic ("turns tighter") and face-
   * specific PathTooTight copy below, since a positive `stopLen` can never
   * hit either kernel cause this covers.
   */
  private _refusalMessage(
    path: PathTarget,
    code: string | null,
    rawMsg: string,
    stopLen?: number,
  ): string {
    if (stopLen !== undefined && stopLen < 0 && code === 'PathTooTight') {
      return t`This path can't be swept in reverse from here — it either only closes going one direction, or bends too tightly to walk backward. Drag forward instead, or start the profile somewhere with more room to reverse.`
    }
    // The shared copy suggests dragging; a drag sends the same partial
    // length here and is refused the same way.
    if (code === 'AmbiguousInstanceScale') {
      return t`This component instance is scaled unevenly, so Follow Me can't stop a sweep partway along the path inside it. Click the profile to sweep the whole path instead.`
    }
    // Through an instance entered from outside, a face pick always carries
    // its occurrence, so an unknown object whose face still reads back is a
    // stale pick: the component's placements changed since the click.
    if (
      code === 'UnknownObject' &&
      path.kind === 'face' &&
      path.instance !== undefined &&
      this._activeInstance === null &&
      this._faceStillReads(path.objectHandle, path.faceHandle)
    ) {
      return t`That component changed after you picked the face. Pick the face again.`
    }
    if (path.kind === 'face') {
      if (code === 'ProfileNotPerpendicular') {
        return t`That face is parallel to the profile — pick the flat face the profile stands across, not one it runs along.`
      }
      if (code === 'PathTooTight') {
        return t`That face is thinner than the profile is deep — pick a wider face, or use a shallower profile.`
      }
    }
    return kernelErrorMessage(code ?? 'Unknown', rawMsg)
  }

  /** Whether the face's boundary can still be read (false once it is gone). */
  private _faceStillReads(object: bigint, face: bigint): boolean {
    try {
      return this.wasmScene.face_boundary(object, face).length > 0
    } catch {
      return false
    }
  }

  /** Draw the picked path as the persistent highlight (viewport ephemera), and
   *  resolve its geometry for the hover verdict that follows every subsequent
   *  profile hover (see `_hoverProfile`). */
  private _highlightPath(path: PathTarget): void {
    this._clearPath()
    // Committing to a path retires the pre-click hover preview.
    this._clearHover()
    this._resolvePathGeometry(path)
    const { points } = this._targetHighlight(path)
    this.pathAnchor = points
    if (points.length === 0) return
    this.pathHighlight = this._buildLines(points, pathHoverColors().path, 996)
    this.preview.add(this.pathHighlight)
  }

  /** Show the pre-click hover preview of the target under the cursor. */
  private _showHover(key: string, points: number[], color = pathHoverColors().hover): void {
    if (key === this.hoverKey) return // same target — nothing to rebuild
    this._clearHover()
    if (points.length === 0) return
    this.hoverHighlight = this._buildLines(points, color, 995)
    this.preview.add(this.hoverHighlight)
    this.hoverKey = key
  }

  // ----------------------------------------------------------- start verdict

  /**
   * Answer, while the cursor is still moving, whether the profile under it
   * would be accepted as a start for the picked path — and outline it in the
   * verdict's color. The kernel stays the sole authority: a predicted refusal
   * never BLOCKS the click, it only warns, and an `unknown` verdict warns
   * about nothing (see followMeStart's three-valued contract).
   */
  private _hoverProfile(ray: Ray): void {
    let sketchHandle: bigint
    let regionHandle: bigint
    try {
      // Same instance-scoped pick as the commit path (`onPointerDown`
      // above) — `pick_sketch_region` alone would never find a def-owned
      // profile region drawn inside the entered instance's own definition.
      const hit = pickRegionAt(this.wasmScene, ray, this._activeInstance)
      if (hit === null) {
        this.profileHoverKey = null
        this.profileVerdict = null
        this.hoveredRegion = null
        // No sketch region under the cursor — the fallback SOLID-FACE profile
        // (design §3a) gets its own hover cue instead of a bare clear.
        this._hoverProfileFace(ray)
        return
      }
      sketchHandle = hit.sketchHandle
      regionHandle = hit.regionHandle
    } catch {
      this.profileHoverKey = null
      this.profileVerdict = null
      this.hoveredRegion = null
      this._clearHover()
      return
    }
    // A sketch region wins over any face fallback — clear its hover state.
    this.hoveredProfileFace = null
    this.hoverLockedHint = null
    // Kept live even when the region is unchanged (below), so a typed
    // Enter can commit against it at any moment (E4).
    this.hoveredRegion = { sketchHandle, regionHandle, pickRay: ray }
    // The options are part of the key: setting or clearing one can block or
    // unblock the profile already under the cursor.
    const optionsBlocked = this._optionsBlocked()
    const key = `region:${sketchHandle}:${regionHandle}:${optionsBlocked}`
    if (key === this.profileHoverKey) return // same region — verdict still current
    this.profileHoverKey = key

    // The profile's own boundary — needed for BOTH the outline drawn below
    // AND the corner-seam fold test (design §2b), which needs the actual
    // profile geometry to judge, not just its plane (see followMeStart.ts).
    // A stale region yields no ring; the verdict below degrades gracefully
    // (a corner placement reads 'unknown' without ring data).
    const ring: Vec3[] = this._profileRing(sketchHandle, regionHandle)
    this.profileVerdict = this._startVerdict(sketchHandle, ring)

    const points = ringSegments(ring)
    this._clearHover()
    if (points.length === 0) return
    const verdictColors = cueColors()
    const hoverTint = pathHoverColors().hover
    const badgeColor = (): number => {
      if (optionsBlocked) return verdictColors.blocked
      switch (this.profileVerdict?.kind) {
        case 'refused': return verdictColors.blocked
        case 'ok': return verdictColors.ok
        case 'orient': return verdictColors.orient
        default: return hoverTint
      }
    }
    this.hoverHighlight = this._buildLines(points, badgeColor(), 995)
    this.preview.add(this.hoverHighlight)
    this.hoverKey = key
    // A verdict badge at the region's centre. The outline alone is a poor
    // signal — a profile is often only a few pixels across, exactly when the
    // answer matters most — and the badge is screen-constant, so it reads at
    // any profile size. `unknown` gets no badge: nothing is being claimed.
    //
    // The anchor is the plain MEAN of the boundary vertices, not an
    // area-weighted centroid, and deliberately so: it is the same point the
    // kernel calls `profile_centroid` (ops.rs, "the mean of its outer ring
    // vertices") and anchors the seam nearest to. The badge therefore sits
    // where the sweep would actually start from, which is the thing being
    // judged. For a strongly concave profile that point can fall outside the
    // outline — the same caveat the kernel's own seam choice carries.
    if ((optionsBlocked || this.profileVerdict.kind !== 'unknown') && ring.length > 0) {
      const centroid = _centroidOfFlat(ring.flat())
      this.hoverMarker = this._makeMarker(
        centroid,
        badgeColor(),
        optionsBlocked || this.profileVerdict.kind === 'refused' ? 'cross' : 'ring',
        VERDICT_BADGE_PX,
      )
      this.preview.add(this.hoverMarker)
    }
  }

  /**
   * The fallback SOLID-FACE profile hover (design §3a): when no sketch
   * region is under the cursor, an eligible face gets its own hover
   * highlight and a status hint (see `statusHint`'s `hoveredProfileFace`
   * branch) — the same "show the target before the click" treatment the
   * path stage gives a face-loop path. Only offered once a path is picked
   * DELIBERATELY in-tool (a leftover preselection's face click is still the
   * path-recovery gesture — see `onPointerDown`'s doc), and never for an
   * instance-face path reached from OUTSIDE that instance's own editing
   * context (no kernel entry point combines the two there) — but editing
   * INSIDE that same instance (component-edit-parity.md phase A2) routes
   * both sides through the `_in_instance` family, so the fallback profile
   * IS offered then (see `onPointerDown`'s identical exception).
   */
  private _hoverProfileFace(ray: Ray): void {
    this.hoverLockedHint = null
    const activeInstance = this._activeInstance
    const pathIsOutsideInstanceFace =
      this.stage.kind === 'pick-profile' &&
      this.stage.path.kind === 'face' &&
      this.stage.path.instance !== undefined &&
      (activeInstance === null || this.stage.path.instance !== activeInstance)
    if (
      this.stage.kind !== 'pick-profile' ||
      this.stage.pathSource !== 'in-tool' ||
      pathIsOutsideInstanceFace
    ) {
      this.hoveredProfileFace = null
      this._clearHover()
      return
    }
    let faceHit: ReturnType<typeof pickFaceAt>
    try {
      faceHit = pickFaceAt(this.wasmScene, ray)
    } catch {
      faceHit = null
    }
    if (faceHit === null) {
      this.hoveredProfileFace = null
      this._clearHover()
      return
    }
    const { objectHandle: object, faceHandle: face, instance } = faceHit
    // A face of a locked thing is not offered: say so beside the cursor, as
    // every other tool does (the click's refusal stays the backstop).
    const locked = lockHintForPick(this.wasmScene, object, instance, { shape: true })
    if (locked !== null) {
      this.hoverLockedHint = locked.message
      this.hoveredProfileFace = null
      this._clearHover()
      return
    }
    if (!this._faceFollowable(object, instance, true)) {
      this.hoveredProfileFace = null
      this._clearHover()
      return
    }
    this.hoveredProfileFace = { objectHandle: object, faceHandle: face }
    const optionsBlocked = this._optionsBlocked()
    const key = `profile-face:${object}:${face}:${optionsBlocked}`
    if (key === this.hoverKey) return // same face — nothing to rebuild
    let points: number[] = []
    try {
      // Editing INSIDE a component instance's own definition (component-
      // edit-parity.md phase A2): `object` is a definition member, so
      // `face_boundary` answers in DEFINITION-local space — pose-map through
      // the entered instance, exactly like `_faceLoopWorld` does for a
      // face-loop PATH.
      const loop = this._activeInstance !== null
        ? this._faceLoopWorld(object, face, this._activeInstance)
        : Array.from(this.wasmScene.face_boundary(object, face))
      for (let i = 0; i < loop.length; i += 3) {
        const j = (i + 3) % loop.length
        points.push(loop[i], loop[i + 1], loop[i + 2], loop[j], loop[j + 1], loop[j + 2])
      }
    } catch {
      points = []
    }
    this._showHover(key, points, optionsBlocked ? cueColors().blocked : undefined)
  }

  /** The start verdict for a profile region living in `profileSketch`. The
   *  kernel builds the profile on its SKETCH's plane verbatim
   *  (`Sketch::profile` → `Profile::new(self.plane, …)`), so the sketch plane
   *  IS the plane the sweep tests — no re-derivation from the polygon.
   *  `ring` is the profile's own boundary — consulted only for a closed-path
   *  CORNER seam's fold test (design §2b); every other branch ignores it. */
  private _startVerdict(profileSketch: bigint, ring: readonly Vec3[]): StartVerdict {
    if (this.pathPoly === null) return { kind: 'unknown' }
    try {
      const plane = this._profilePlane(profileSketch)
      if (plane === null) return { kind: 'unknown' }
      return evaluateStart(this.pathPoly, plane, ring)
    } catch {
      return { kind: 'unknown' }
    }
  }

  /**
   * Resolve the picked path into the geometry the start verdict reasons over:
   * segments with their analytic curve attribution, whether the chain closes,
   * and whether the coordinates are f64-exact.
   *
   * Sketch edges come across as f64 (`sketch_edge_endpoints`), reproducing the
   * kernel's own arithmetic; a face loop comes across as f32
   * (`face_boundary`), far coarser than the kernel's 1e-9 tolerances, which is
   * why it is flagged inexact and can only ever earn a refusal or an
   * "unknown", never an affirmative "this will start cleanly".
   */
  private _resolvePathGeometry(path: PathTarget): void {
    this.pathPoly = null
    try {
      if (path.kind === 'edges') {
        const geomCache = new Map<string, PathSegment['curve']>()
        const segments: PathSegment[] = []
        for (const edge of path.edgeHandles) {
          const ends = this.wasmScene.sketch_edge_endpoints(path.sketchHandle, edge)
          if (ends === undefined || ends.length < 6) return
          // A chain with no analytic definition is NOT a curve as far as the
          // sweep is concerned — every `same_curve`/tangent branch in the
          // kernel is gated on the `CurveGeom` being present — so it stays
          // null and its joints are treated as ordinary corners.
          let curve: PathSegment['curve'] = null
          const cid = this.wasmScene.sketch_edge_curve(path.sketchHandle, edge)
          if (cid !== undefined) {
            const idKey = cid.toString()
            if (!geomCache.has(idKey)) {
              const g = this.wasmScene.sketch_curve_geom(path.sketchHandle, cid)
              geomCache.set(
                idKey,
                g !== undefined && g.length >= 4
                  ? { center: [g[0], g[1], g[2]], radius: g[3] }
                  : null,
              )
            }
            curve = geomCache.get(idKey) ?? null
          }
          segments.push({
            a: [ends[0], ends[1], ends[2]],
            b: [ends[3], ends[4], ends[5]],
            curve,
          })
        }
        // Walk the edge graph into ONE oriented chain, exactly as the
        // kernel's `chain_sketch_edges` does — sketch edges arrive in
        // whatever direction they were drawn, and the start rule is only
        // sound against a consistently oriented path (see `chainPath`).
        const chained = chainPath(segments)
        if (chained === null) return // branching/disconnected: the kernel refuses it too
        this.pathPoly = { ...chained, exact: true }
        return
      }
      const loop = this._faceLoopWorld(path.objectHandle, path.faceHandle, path.instance, path.occurrence)
      if (loop.length < 9) return
      const segments: PathSegment[] = []
      for (let i = 0; i < loop.length; i += 3) {
        const j = (i + 3) % loop.length
        segments.push({
          a: [loop[i], loop[i + 1], loop[i + 2]],
          b: [loop[j], loop[j + 1], loop[j + 2]],
          curve: null,
        })
      }
      // A face loop already arrives in boundary order, but run it through the
      // same walk so the invariant `pathPoly` carries is established in one
      // place rather than assumed here.
      const chained = chainPath(segments)
      if (chained === null || !chained.closed) return
      this.pathPoly = { ...chained, exact: false }
    } catch {
      this.pathPoly = null
    }
  }

  private _makeMarker(p: Vec3, color: number, shape: 'ring' | 'cross', screenPx: number): THREE.Object3D {
    // A flat shape in its own XY plane, turned to face the camera every frame
    // (see `updateGripScale`). Billboarding is what makes it legible: the
    // badge lands at the profile's centre (or, for the drag station marker,
    // the live point on the path), over the inference cursor's own snap
    // indicator, and a solid blob there is simply swallowed by it, whereas a
    // screen-space ring or X reads around it.
    const material = new THREE.MeshBasicMaterial({
      color,
      depthTest: false,
      side: THREE.DoubleSide,
    })
    // 'ring' is an open ring — "starts cleanly"/"drag position", with the
    // point it marks visible through the middle rather than covered. 'cross'
    // is a solid X — "will be refused", told apart from the ring by shape,
    // not by color alone.
    const obj = new THREE.Mesh(markerGeometry(shape), material)
    obj.userData.sharedGeometry = true
    obj.position.set(p[0], p[1], p[2])
    obj.scale.setScalar(FALLBACK_MARKER_HALF_M)
    // Above the path/hover highlights (996/995) so the badge is never buried
    // under the very outline it annotates, and above CueLayer's inference
    // guide line (998), which is live at the same time and would otherwise be
    // an undefined tie.
    obj.renderOrder = 999
    obj.userData.screenPx = screenPx
    return obj
  }

  /**
   * Hold the verdict badge and the drag gesture's live station marker at a
   * constant on-screen size. Named to match the hook the Viewport render loop
   * already feature-detects (`'updateGripScale' in tool`), and using the same
   * `worldPerPixel`-callback form ScaleTool documents — stable under fov
   * change, zoom, and viewport resize, and projection-agnostic
   * (docs/design/camera.md §1; a former `instanceof PerspectiveCamera` guard
   * here silently hid both markers under parallel projection).
   */
  updateGripScale(camera: THREE.Camera, worldPerPixel: (dist: number) => number): void {
    const all: THREE.Object3D[] = []
    if (this.hoverMarker !== null) all.push(this.hoverMarker)
    if (this.stationMarker !== null) all.push(this.stationMarker)
    for (const marker of all) {
      marker.quaternion.copy(camera.quaternion) // face the viewer
      const dist = camera.position.distanceTo(marker.position)
      const px = (marker.userData.screenPx as number | undefined) ?? VERDICT_BADGE_PX
      marker.scale.setScalar(
        screenConstantWorldHalfFromWorldPerPixel(px, worldPerPixel(dist), MIN_MARKER_WORLD_HALF),
      )
    }
  }

  private _clearPath(): void {
    this._dispose(this.pathHighlight)
    this.pathHighlight = null
    this.pathPoly = null
    this.pathAnchor = []
    this.profileHoverKey = null
    this.profileVerdict = null
  }

  private _clearHover(): void {
    this._dispose(this.hoverHighlight)
    this.hoverHighlight = null
    this._dispose(this.hoverMarker)
    this.hoverMarker = null
    this.hoverKey = null
  }

  /** Drop the drag-in-progress overlay (the brightened "swept so far"
   *  sub-path and the live station marker) — see `_drawDragPreview`. */
  private _clearDragPreview(): void {
    this._dispose(this.dragHighlight)
    this.dragHighlight = null
    this._dispose(this.stationMarker)
    this.stationMarker = null
  }

  /**
   * Draw (replacing any previous frame's) the drag-in-progress preview: the
   * path from the seam up to `signedLen`, brightened over the base path
   * highlight, and a live station marker at the drag point — E4's "reuse the
   * path highlight, brightening the swept portion up to the drag point".
   * K2: a NEGATIVE `signedLen` sweeps the OTHER way from the seam — walk the
   * pre-built `reverse` orientation instead of clamping to 0, so the preview
   * shows the actual direction the release would commit.
   */
  private _drawDragPreview(signedLen: number): void {
    if (this.stage.kind !== 'dragging') return
    this._clearDragPreview()
    const { walk, reverse, ring } = this.stage
    // A stop inside a corner's miter span ends AT the corner: draw the
    // sweep the kernel will build, not the cursor.
    const shown = snapStopToCorner(walk, ring, signedLen, this.opts).stopLen
    const sub =
      shown < 0 && reverse !== null ? subWalkTo(reverse, -shown) : subWalkTo(walk, shown)
    const points: number[] = []
    for (let i = 0; i < sub.length - 1; i++) {
      const a = sub[i]
      const b = sub[i + 1]
      points.push(a[0], a[1], a[2], b[0], b[1], b[2])
    }
    const sweepColor = pathHoverColors().sweep
    if (points.length > 0) {
      // Above the base path highlight (996), below the badge/CueLayer tier
      // (998/999) — an overlay on top of the path it brightens, not a
      // competing annotation.
      this.dragHighlight = makeFatSegments(new Float32Array(points), {
        color: sweepColor,
        widthPx: PREVIEW_LINE_STYLE.widthPx + 1,
        depthTest: false,
        renderOrder: 997,
      })
      this.preview.add(this.dragHighlight)
    }
    const tip = sub[sub.length - 1]
    this.stationMarker = this._makeMarker(tip, sweepColor, 'ring', VERDICT_BADGE_PX)
    this.preview.add(this.stationMarker)
  }

  /** Report the live drag length to the VCB — the typed buffer's readout
   *  when the user is typing, otherwise the formatted live arc length. K2:
   *  `signedLen` can be negative (dragging the other way from the seam),
   *  but the VCB always reads a plain positive length — direction is its
   *  own short word prefix, not a sign the readout expects to be parsed. */
  private _reportDragMeasurement(signedLen: number): void {
    if (this.typed !== '') {
      this._reportTyped()
      return
    }
    const tag = signedLen < 0 ? 'reverse ' : ''
    this.onMeasurementCb(`${tag}${formatLength(Math.abs(signedLen))}`)
  }

  private _dispose(obj: THREE.Object3D | null): void {
    if (obj === null) return
    this.preview.remove(obj)
    if (obj instanceof LineSegments2) {
      // Fat lines are registered with `fatLine.ts`'s resolution registry at
      // construction (`makeFatSegments`); the generic Mesh path below WOULD
      // dispose the geometry/material fine (LineSegments2 extends Mesh), but
      // would never drop the material from that registry, leaking the
      // reference (and re-touching a disposed material on every resize)
      // forever. `disposeFatSegments` is the one correct teardown.
      disposeFatSegments(obj)
      return
    }
    if (!(obj instanceof THREE.Mesh) && !(obj instanceof THREE.LineSegments)) return
    // Marker geometry is shared across every marker and every path pick (see
    // `markerGeometry`); disposing it here would free a buffer the next pick
    // still needs. Materials are per-marker and always disposed.
    if (obj.userData.sharedGeometry !== true) obj.geometry.dispose()
    const mat = obj.material
    if (Array.isArray(mat)) mat.forEach((m) => m.dispose())
    else mat.dispose()
  }

  private _buildLines(points: number[], color: number, renderOrder: number): LineSegments2 {
    return makeFatSegments(new Float32Array(points), {
      color,
      widthPx: PREVIEW_LINE_STYLE.widthPx,
      depthTest: false,
      renderOrder,
    })
  }

  /**
   * The highlight geometry for a path target: a flat list of world-space
   * line-segment endpoints (pairs) tracing the swept loop/chain, plus a
   * stable identity key so the hover preview only rebuilds when the target
   * changes. A stale handle yields no points (the commit will surface the
   * error instead of a misleading highlight).
   */
  private _targetHighlight(path: PathTarget): { key: string; points: number[] } {
    const points: number[] = []
    try {
      if (path.kind === 'edges') {
        for (const edge of path.edgeHandles) {
          const ends = this.wasmScene.sketch_edge_endpoints(path.sketchHandle, edge)
          if (ends !== undefined && ends.length >= 6) {
            points.push(ends[0], ends[1], ends[2], ends[3], ends[4], ends[5])
          }
        }
        const key = `edges:${path.sketchHandle}:${[...path.edgeHandles].sort().join(',')}`
        return { key, points }
      }
      const loop = this._faceLoopWorld(path.objectHandle, path.faceHandle, path.instance, path.occurrence)
      for (let i = 0; i < loop.length; i += 3) {
        const j = (i + 3) % loop.length
        points.push(loop[i], loop[i + 1], loop[i + 2], loop[j], loop[j + 1], loop[j + 2])
      }
      // The instance is part of the key so a definition's several placements
      // — each posing the same face loop to a DIFFERENT world position —
      // never collide on one cached highlight.
      const at = path.instance === undefined ? 'world' : `${path.instance}#${path.occurrence ?? ''}`
      return { key: `face:${path.objectHandle}:${path.faceHandle}:${at}`, points }
    } catch {
      return { key: 'stale', points: [] }
    }
  }

  /**
   * The world-space boundary loop of a face-loop path's target face, flat
   * `[x,y,z, x,y,z, …]` triples in boundary order. A face on a plain
   * (non-instanced) object is already in world space (`face_boundary`); an
   * instanced face is definition-local and is pose-mapped via `instance_pose`
   * (design §2e) — the same mapping `follow_me_around_instance_face` applies
   * kernel-side — so the preview/start-affordance geometry lines up with
   * where the sweep will actually run. Empty on a stale handle or an
   * unreadable pose (never a crash — every caller already treats a short
   * result as "nothing to show").
   */
  private _faceLoopWorld(
    objectHandle: bigint,
    faceHandle: bigint,
    instance: bigint | undefined,
    occurrence?: number,
  ): number[] {
    const loop = this.wasmScene.face_boundary(objectHandle, faceHandle)
    if (instance === undefined) return Array.from(loop)
    let pose: ArrayLike<number> | undefined = this.wasmScene.instance_pose(instance)
    if (pose === undefined || pose.length < 12) return []
    if (occurrence !== undefined) {
      // A nested placement: the member's own def-local pose sits between the
      // instance and the face. The occurrence counts per member over the
      // full expanded list, hidden entries included (the picker's own count).
      const members = this.wasmScene.instance_expanded_members(instance)
      const locals = this.wasmScene.instance_expanded_local_poses(instance)
      let seen = 0
      for (let k = 0; k < members.length; k++) {
        if (members[k] !== objectHandle) continue
        if (seen++ !== occurrence) continue
        if (locals.length >= (k + 1) * 12) pose = composePose(pose, locals.subarray(k * 12, k * 12 + 12))
        break
      }
    }
    const out: number[] = []
    for (let i = 0; i < loop.length; i += 3) {
      const x = loop[i]
      const y = loop[i + 1]
      const z = loop[i + 2]
      out.push(
        pose[0] * x + pose[1] * y + pose[2] * z + pose[3],
        pose[4] * x + pose[5] * y + pose[6] * z + pose[7],
        pose[8] * x + pose[9] * y + pose[10] * z + pose[11],
      )
    }
    return out
  }
}
