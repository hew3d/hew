/**
 * MoveTool — SketchUp-style two-click object translate, with axis-lock and
 * numeric VCB entry.
 *
 * Gesture:
 *   1. First click  : set the base point (snapped).
 *   2. Move         : rubber-band preview by moving a three.js clone of the
 *                     selection's meshes (no kernel calls mid-drag).
 *   3. Second click : commit translation = dest − base (one node → the
 *                     per-kind transform method; a multi-selection → one
 *                     transform_selection call, one undo step).
 *   4. Esc          : cancel.
 *
 * Axis lock (while in 'base' stage):
 *   ArrowRight → lock X (red guide line)
 *   ArrowLeft  → lock Y (green guide line)
 *   ArrowUp    → lock Z (blue guide line)
 *   ArrowDown or same arrow again → clear lock
 *   Shift (held) → lock to the axis the drag is currently moving along;
 *                  releasing Shift clears that lock (an arrow lock overrides it).
 *
 * Copy: tapping the platform copy modifier toggles copy mode — a DURABLE
 * toggle, not hold-to-copy, so an exact distance can be typed with the
 * modifier long released (SketchUp's own Ctrl/Option split, see
 * `platform.ts`'s `COPY_MODIFIER_KEY`): Option on macOS (`onKey`'s bare
 * keydown toggle below), Ctrl on Windows/Linux (a Viewport-level Control
 * clean tap that calls `toggleCopyMode` directly, so a Ctrl+Z/Ctrl+C chord
 * never triggers it). While on, the readout is prefixed "Copy ·", the cursor
 * grows a `+` badge, and the commit becomes a duplicate: one
 * `duplicate_selection_array` call (count 1, ONE undo step for the whole
 * selection's copies), the clones becoming the new selection so follow-up
 * moves chain copies. Object/group copies are independent baked geometry; an
 * instance copy shares its definition at the offset pose. Drawn shapes
 * copy too: one draft per plane context copies the shapes at the offset
 * (`duplicateSketchSelection`, on a face or over the void alike), curve
 * identity preserved; the whole copy — drawing and objects — is ONE undo
 * step, atomic. Tapping the modifier again returns to plain Move. Holding it through a drag still works: the keydown/clean-tap
 * on entry toggles copy on.
 *
 * Array copy (SketchUp's N× / N÷): immediately after a copy commits, typing
 * `3x` (or `x3`, `*3` — both token orders are accepted) + Enter re-resolves
 * the commit into 3 total copies at the same spacing continuing along the
 * vector; `3/` (or `/3`) + Enter into 3 copies evenly dividing the
 * committed distance. While the gesture stays "hot" (no
 * new action begun) a different `xN`/`/N` can be re-entered and the array
 * re-resolves — implemented as one scene undo of the previous array commit
 * plus a fresh `duplicate_selection_array` (drawn shapes:
 * `duplicateSketchSelectionByAffineArray` over cumulative translations, all
 * reps of one plane context in ONE draft), the whole array one history
 * bracket, so the final history holds ONE step for it. The retracting undo is guarded by the document's
 * HISTORY GENERATION (undo-stack identity, not a content hash): any recorded
 * action, undo, or redo in between ends the window with a toast, while
 * non-undoable view-state toggles (hide, tag visibility) leave it open. The
 * armed window counts as capturing input so Delete/Backspace cannot destroy
 * the just-made copies while the status bar invites "Type ×3…".
 *
 * Numeric VCB:
 *   Type digits / . / - while in 'base' stage → builds a buffer shown as the
 *   "Length" measurement.  Press Enter to commit that exact distance along
 *   the current direction (locked axis or cursor direction) — identical in
 *   move and copy modes.
 *
 * If nothing is selected, the first click auto-selects whatever is under the
 * cursor (via the Viewport-injected selection acquirer — same context-aware
 * resolution a Select click uses) and starts the move on it in the same
 * gesture; only a click over empty space shows a hint toast and stays idle.
 *
 * Guides: a selected construction guide (the app keeps it apart from the
 * node selection, `setGuideTarget`) moves the same way — preview, axis
 * locks, typed and retyped distances — committing one `transform_guide`;
 * copy mode and its ×N / /N array place copies through one
 * `duplicate_guide_array`, the last copy becoming the selected guide. With
 * no nodes selected, a click on a guide starts moving that guide
 * (`setGuideHooks`), before the node acquirer runs — as a Select click
 * takes a guide over the object beneath. A guide taken that way is
 * selected only for the gesture (guideTarget.ts): afterwards the selection
 * is what it was before the click.
 *
 * Guides selected with nodes, or several guides alone, are carried instead
 * (`setCarriedGuides`): they preview and move with the nodes in the same
 * undo step (`transform_mixed_selection`), and a copy or an ×N / /N array
 * copies them beside the nodes (`duplicate_mixed_selection_array`, or
 * `duplicate_mixed_selection_placements` for a grid), every copy joining
 * the new selection. With guides alone the click is their base point.
 * On commit: one kernel transform call, then handleSceneRefresh + onDocumentChanged.
 */

import { formatNumber } from '../i18n/format'
import { plural, t } from '@lingui/core/macro'
import * as THREE from 'three'
import type { BlockedEntry, ClickAcquire, Tool, Snap, EditContext, SnapConstraint, OnMeasurement } from './types'
import { editContextEq } from './types'
import { allFree, isDraftRef, planeOfCtx } from './planeUnits'
import { worldFacePlane } from './faceDraw'
import type { Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import { offAxis, shownDirection } from './shiftHold'
import { getDrawingAxes } from './drawingAxes'
import { LockEndOnCue } from '../viewport/lockEndOn'
import { REFERENCE_EDGE_COLOR } from '../viewport/CueLayer'
import type { ReferenceEdgeGesture } from './referenceEdge'
import { translationAffine, affineToFloat64 } from './transformMath'
import { parseKernelErrorCode, kernelErrorMessage } from '../kernelErrors'
import { clearPreview } from './transformPreview'
import { gateCopyOperands, leaveBehind } from '../lock/lockGate'
import {
  commitSelectionTransform,
  buildSelectionPreview,
  dropRidingDrafts,
  copyOwnersAndDrawing,
  planDraftTransforms,
  heldToFace,
  notInPlane,
  StretchGhost,
  type DraftGroup,
} from './transformSelection'
import { surfaceSketchTransformReports } from './draftCommit'
import {
  arrowToAxis,
  axisLockColorName,
  editArrayBuffer,
  editLengthBuffer,
  isLengthInputKey,
  parseArraySpec,
  pointAlong,
  lockedTypedDirection,
  type ArraySpec,
} from './moveInput'
import { cantReadEntry, classifyEntry, isEntryKey, noteTypedAttempt, openEntryClass, typedEntryBlocked, typeInto, type EntryBox, type EntryClass, typedLengthReadout, shownList } from './typedEntry'
import { RetypeWindow, EndedEntry, isTypedEntryKey } from './retypeWindow'
import { LandedSelection } from './landedSelection'
import { lockedLine } from './lockedLine'
import { buildGuidePreview, withGuidePreviews } from './guidePreview'
import { GuideTarget, type OnGuideCommit } from './guideTarget'
import type { NodeRef } from '../panels/treeModel'
import { isSketchScopedKind, nodeKindToNumber, nodeRefFromJs, pruneDeadSelection, type SelItem } from '../panels/treeModel'
import { displayedLength, isFreePick } from './displayedValue'
import { formatLength, parseTypedLength, getLengthUnit } from '../settings/units'
import { isMac, COPY_MODIFIER_LABEL } from '../platform'
import { nextCopyState, linkedFor, type CopyState, type OnCopyModeChange } from './copyMode'
import { getCopiesLinked } from '../settings/editing'
import { parseLinkedResult, type LinkedWrapRef } from '../viewport/linkedWraps'
import { DashedLink } from './dashedLink'
import { planeStamp, targetStamp } from './targetStamp'
import { valueListSeparator } from '../units/decimalText'
import { effectiveDecimalMark } from '../settings/decimalMark'
import {
  buildVertexGhost,
  commitCornerMove,
  cornerHeldToFace,
  disposeVertexGhost,
  grabDrawingVertex,
  type VertexGrab,
} from './vertexDrag'

/** Whether anything a live gesture captured (nodes, guides) has gone from
 *  the document, as after an Undo or a menu delete. Inside a component
 *  (`activeInstance`) its own members count as present. */
export function gestureTargetsGone(
  wasmScene: WasmScene,
  nodes: readonly NodeRef[],
  guides: readonly bigint[],
  activeInstance: bigint | null,
): boolean {
  const captured: SelItem[] = [...nodes, ...guides.map((id) => ({ kind: 'guide' as const, id }))]
  const component = activeInstance === null ? undefined : wasmScene.instance_def(activeInstance)
  const kept = component === undefined
    ? pruneDeadSelection(wasmScene, captured)
    : pruneDeadSelection(
      wasmScene,
      captured,
      Array.from(wasmScene.component_member_objects(component)),
      Array.from(wasmScene.component_member_sketches(component)),
    )
  return kept.length !== captured.length
}

/** A move or copy landed on `nodes`, and on `guides` when guides were
 *  carried (the moved ones, or their copies); both become the selection. */
export type OnMoveCommit = (nodes: NodeRef[], guides: readonly bigint[]) => void
export type OnToast = (message: string, code?: string) => void
export type { OnCopyModeChange } from './copyMode'

/** Axis guide colours matching the world axis convention */
const AXIS_COLOR: Record<0 | 1 | 2, number> = {
  0: 0xff0000,   // X — red
  1: 0x00aa00,   // Y — green
  2: 0x0000ff,   // Z — blue
}

/** Half-extent of the axis guide line drawn through the base point */
const GUIDE_HALF_LENGTH = 50

type Stage =
  | { kind: 'idle' }
  | {
      kind: 'base'
      nodes: NodeRef[]
      /** The construction guide being moved instead of `nodes` (then empty). */
      guide: bigint | null
      /** The guides carried with `nodes` (`setCarriedGuides`). */
      guides: bigint[]
      base: [number, number, number]
      previewMesh: THREE.Object3D | null
      /** Last snapped/computed destination (updated every pointer move). */
      dest: [number, number, number]
      /** The drawing vertex being dragged instead of nodes (then `nodes` is
       *  empty and `guide` null): Move's click landed on a point of the
       *  drawing, so only that point moves and its lines follow. */
      vertex: VertexGrab | null
      /** The drawn shapes among `nodes`, planned when the gesture began. */
      drawn: DraftGroup[]
      /** The ghost of the lines that stretch with the selected ones. */
      stretch: StretchGhost | null
    }

/**
 * The move (or copy) just committed, kept in a `RetypeWindow`
 * (retypeWindow.ts) so a distance typed AFTER the commit redoes it at that
 * distance along the same direction — a negative value flips it. `copy`
 * is the copy toggle in force at the commit, re-applied for the redo. Lives
 * beside the ×N / /N array window: while idle, one typed buffer serves
 * both — a buffer that parses as an array spec (`3x`, `/3`) resolves the
 * array, anything else that parses as a length retypes the distance.
 */
/** What an array resolve placed: node copies with the carried guides'
 *  copies, or a lone guide's (the last one). */
type ArrayLanding = { nodes: NodeRef[]; guides: bigint[] } | { guide: bigint }

type RetypeSpec = { nodes: NodeRef[]; guide: bigint | null; guides: bigint[]; vector: [number, number, number]; copyState: CopyState; linked: boolean; vertex?: VertexGrab; zeroed?: boolean }

/** The keys the open window takes, which the ended one takes too (Q1). */
const isArrayToken = (k: string): boolean => k === 'x' || k === 'X' || k === '*' || k === '/'
const isArrayOpener = (k: string): boolean => isTypedEntryKey(k) || isArrayToken(k)
const isArrayBufferKey = (k: string): boolean => isArrayOpener(k) || k === ','

/** A node copy's kernel result: the node copies and the carried guides'. */
type CopyResult = { nodes: NodeRef[]; guides: bigint[] }

export class MoveTool implements Tool {
  readonly name = 'Move'
  /** Click-drag-release works as well as click-click (Tool.dragCommits). */
  readonly dragCommits = true

  /** Hover highlight (types.ts `ClickAcquire`), mirroring `onPointerDown`'s
   * idle branch: with no nodes selected a click takes a guide under it; with
   * no guide selected either it takes the node under it. A selected guide
   * with no guide under the click is moved from there — nothing to highlight
   * but the guide already selected. */
  clickAcquire(): ClickAcquire | null {
    if (this.stage.kind !== 'idle' || this.selection.length > 0 || this.carriedGuides.length > 0) return null
    // A hovered drawing point is what the click takes: no shape highlight.
    if (this.hoverVertex) return null
    const guides = this.guides.canAcquire
    const nodes = this.guides.selected === null && this.acquireSelection !== null
    return guides || nodes ? { guides, nodes } : null
  }

  /** Why the click would do nothing: an end-on lock, or a drawing on a face
   *  asked to leave it. Null when nothing blocks. */
  blockedReason(): string | null {
    if (this.stage.kind !== 'base') return null
    return (this._lockDir() !== null ? this.endOn.reason() : null) ?? this.heldReason
  }

  /** Beside the cursor: the reason while it blocks the click, or "Locked"
   *  when everything selected is. */
  hoverHint(): string | null {
    const blocked = this.blockedReason()
    if (blocked !== null) return blocked
    if (this.stage.kind !== 'idle' || this.guides.selected !== null) return null
    return lockedLine(this.wasmScene, this.selection, this.copyMode)
  }

  /** Live status-bar guidance for the current stage (see Tool.statusHint). */
  statusHint(): string {
    const blocked = this.blockedReason()
    if (blocked !== null) return blocked
    if (this.stage.kind === 'idle') {
      const moved = this._selectionMoved()
      if (this.retype.isOpen && !moved) {
        return this.arrayHot !== null
          ? this._armedArrayHint(true)
          : t`Type an exact distance to redo the move you just made — or click a base point to start another.`
      }
      if (this.arrayHot !== null && !moved) {
        return this._armedArrayHint()
      }
      if (this.selection.length === 0 && this.guides.selected === null && this.carriedGuides.length === 0) {
        if (this.hoverVertex) return t`Click to pick up this point — its lines follow.`
        return t`Click the object you want to move.`
      }
      const kind = this._copyKindLabel()
      const next = this._cycleNextLabel()
      return this.copyState === 'off'
        ? t`Click a base point to start the move.`
        : t`${kind} is on — click a base point to start the copy. Tap ${COPY_MODIFIER_LABEL} to ${next}.`
    }
    // A dragged point has no copy to offer.
    if (this.stage.vertex !== null) return t`Click the destination — type an exact distance, arrow keys lock an axis.`
    const next = this._cycleNextLabel()
    return this.copyState === 'off'
      ? t`Click the destination — type an exact distance, arrow keys lock an axis, tap ${COPY_MODIFIER_LABEL} to place a copy.`
      : t`Click where the copy lands — type an exact distance, arrow keys lock an axis, tap ${COPY_MODIFIER_LABEL} to ${next}.`
  }

  /** Whether `key` is an arrow Move owns right now: only with a grid laid or
   *  a two-count spec being typed. Otherwise arrows keep their global meaning,
   *  as they did before grids. */
  private _arrowsAreGridKeys(key: string): boolean {
    if (this.arrayHot === null) return false
    if (arrowToAxis(key) === null && key !== 'ArrowDown') return false
    return this.arrayLast?.count2 !== undefined || /x.*,/.test(this.typed)
  }

  /** The hint while the array window is armed: what to type, and, once a
   *  grid is laid, which way its rows run. */
  private _armedArrayHint(redoable = false): string {
    const hot = this.arrayHot
    if (hot !== null && this.arrayLast?.count2 !== undefined) {
      // Always the axis of the grid that is laid, never a pending choice.
      const axis = this._gridAxisIndex(hot)
      if (axis !== null) {
        const color = axisLockColorName(axis)
        return t`Rows along ${color} — press an arrow key to change them, or type another count. Enter applies.`
      }
      return t`Rows across the move — press an arrow key to change them, or type another count. Enter applies.`
    }
    const grid = `4x${valueListSeparator(effectiveDecimalMark())}3x`
    return redoable
      ? t`Type an exact distance to redo the copy you just made, 3x to add copies, 3/ to divide it, or ${grid} for a grid — Enter applies.`
      : t`Type 3x to make 3 copies, 3/ to divide the distance, or ${grid} for a grid — Enter applies.`
  }

  private stage: Stage = { kind: 'idle' }
  private preview: THREE.Group
  private wasmScene: WasmScene
  private onCommit: OnMoveCommit
  private onToast: OnToast
  private onMeasurementCb: OnMeasurement

  /** Current axis lock: 0=X, 1=Y, 2=Z, null=free */
  private lockAxis: 0 | 1 | 2 | null = null
  /** True when the *current* axis lock was set by holding Shift (vs. an arrow). */
  private shiftAxisLock: boolean = false
  /** Shift held on the parallel snap of a reference edge
   *  (`referenceEdge.ts`): the move locks along the edge. */
  private refLockDir: [number, number, number] | null = null
  /** The reference edge's direction while the cursor rides its parallel
   *  line, for Shift to lock to. */
  private shownDir: [number, number, number] | null = null
  /** Durable copy toggle (tap Option on macOS, Ctrl elsewhere — see
   *  `toggleCopyMode`) — while true, commits duplicate. */
  private copyState: CopyState = 'off'
  /** Whether a copy commits right now (any state but plain Move). */
  private get copyMode(): boolean {
    return this.copyState !== 'off'
  }
  /** True from a click refused because the target is locked until the next
   *  click or Escape: typed digits are swallowed, not sent to hotkeys. */
  private refusedClick = false
  /** VCB buffer — raw string being typed by the user */
  private typed: string = ''
  /**
   * The just-committed copy gesture, kept "hot" for an ×N / /N array
   * refinement. `sources` are the ORIGINAL duplicable nodes, `vector` the
   * committed offset, and `historyGen` the document's history generation
   * right after the commit — the undo-STACK identity that proves the
   * re-resolve's scene undo will retract exactly our action. A content
   * hash cannot stand in here: a net-zero pair of undoable edits restores
   * the hash while burying our action two entries deep (the undo would
   * silently eat the unrelated edit and a second array would stack on the
   * first), while a non-undoable view-state toggle changes the hash
   * without invalidating the window at all.
   */
  private arrayHot: {
    /** The ORIGINAL object/group/instance sources (one `duplicate_selection_array` call). */
    sources: NodeRef[]
    /** The ORIGINAL drawn shapes / sketches (`duplicateSketchSelectionByAffineArray`). */
    sketchSources: NodeRef[]
    /** The ORIGINAL guide (`duplicate_guide_array`), when a guide was copied. */
    guide: bigint | null
    /** The ORIGINAL carried guides, copied beside `sources`. */
    guides: bigint[]
    vector: [number, number, number]
    historyGen: string
    /** Whether the copy this window follows was linked; the array repeats it. */
    linked: boolean
    /** False when the copy (or the last array) recorded no history step, as
     *  when it lands on drawing already there: nothing to retract. */
    recorded: boolean
    /** The copy state the copy was made under, re-armed on the retype window. */
    copyState: CopyState
    /** The second-direction axis of the grid that is laid (null = the default direction). */
    axis2: 0 | 1 | 2 | null
    /** An arrow choice not yet laid (typed text was in the way); undefined = none. */
    pendingAxis2?: 0 | 1 | 2 | null
  } | null = null
  /** Array-copy VCB buffer ("x3" / "/3"), live only while `arrayHot` is set. */
  private arrayTyped: string = ''

  /** The ×N / /N spec the array window last resolved, or null while the hot
   *  copy is still a single copy — a distance typed afterwards re-spaces the
   *  whole array rather than collapsing it back to one copy. */
  private arrayLast: ArraySpec | null = null
  /** The move/copy just committed, redoable at a typed distance until the
   *  next pointer action, Escape, tool switch, or other document mutation
   *  (see `RetypeSpec` and retypeWindow.ts). */
  private readonly retype: RetypeWindow<RetypeSpec>
  /** What the latest commit left selected: a typed value stops once the
   *  selection is something else. */
  private readonly landedSel = new LandedSelection()
  /** The copy state tapped to since the commit the open window would redo,
   *  which the typed value then redoes it in; null when not tapped. */
  private tapped: CopyState | null = null
  /** The ended state of the array window (a copy arms both windows; when they
   *  end, this is the one that shows and takes keys). */
  private readonly endedArray = new EndedEntry({ opener: isArrayOpener, buffer: isArrayBufferKey })
  /** True when the window that ended was the array window (D35). */
  private endedAsArray = false
  /** The text of the ended buffer, as last shown. */
  private _endedText = ''

  /** THREE.js LineSegments for the axis guide drawn in the preview group */
  private guideLine: THREE.LineSegments | null = null
  /** The end-on lock's blocked state and its X at the base point
   *  (`viewport/lockEndOn.ts`). */
  private readonly endOn = new LockEndOnCue()
  /** SketchUp's dashed line from the base point to the destination, live
   * while a move runs (`_setLink`). Null when not shown. */
  private link: DashedLink | null = null

  /** The full selection at tool activation (set by Viewport from selectedIds). */
  private selection: NodeRef[] = []
  /**
   * Auto-select fallback, injected by the Viewport: given the click ray,
   * pick + context-resolve the node under the cursor, lift it into the app
   * selection, and return it — or null on a miss. Lets a click on an object
   * with an empty selection select AND start moving it in one gesture.
   *
   * The selection a click takes lasts only for the gesture, as SketchUp's
   * Move on a pre-highlighted entity: once the move lands, is cancelled, or
   * is refused, `release` empties the app selection again — after a copy
   * or an ×N / /N array too: the array refines from the gesture's own
   * sources, not from the selection. A selection made beforehand is kept
   * (copies become it, so a follow-up move chains off them).
   */
  private acquireSelection: ((ray: Ray) => NodeRef[] | null) | null = null
  private releaseSelection: (() => void) | null = null
  /** The gesture's nodes were taken by its click (`acquireSelection`). */
  private nodesAcquired = false
  setSelectionAcquirer(
    acquire: ((ray: Ray) => NodeRef[] | null) | null,
    release: (() => void) | null = null,
  ): void {
    this.acquireSelection = acquire
    this.releaseSelection = release
  }

  /** The construction guide this tool acts on instead of nodes (see
   *  guideTarget.ts). */
  private readonly guides = new GuideTarget()
  /** The app's selected guide, pushed by the Viewport like `setSelection`. */
  setGuideTarget(guide: bigint | null): void {
    this.guides.selected = guide
    this.landedSel.push()
  }
  /** The guides carried with the node selection: every selected guide when
   *  nodes are selected too, or when several guides are (never the lone
   *  guide `setGuideTarget` names). */
  private carriedGuides: bigint[] = []
  /** Pushed by the Viewport like `setSelection`; an in-flight gesture keeps
   *  the guides it started with. */
  setCarriedGuides(guides: readonly bigint[]): void {
    this.carriedGuides = [...guides]
    this.landedSel.push()
  }
  private _guidesNow(): bigint[] {
    return this.guides.selected === null ? this.carriedGuides : [this.guides.selected, ...this.carriedGuides]
  }
  /** A commit landed, leaving `this.selection` and the guides as they are. */
  private _noteLanded(): void {
    this.tapped = null
    this.landedSel.landed(this.selection, this._guidesNow())
  }
  /** Whether what the live gesture works on has changed since it began. */
  private _targetsMoved: () => boolean = () => false
  private _holdTargets(stamp: () => string): void {
    const was = stamp()
    this._targetsMoved = () => stamp() !== was
  }
  private _selectionMoved(): boolean {
    return this.landedSel.changed(this.selection, this._guidesNow())
  }
  /** The Viewport's guide click pick and post-commit refresh. */
  setGuideHooks(
    acquire: ((ray: Ray) => bigint | null) | null,
    onCommit: OnGuideCommit,
    probe: ((ray: Ray) => bigint | null) | null = null,
  ): void {
    this.guides.setHooks(acquire, onCommit, probe)
  }

  /** The Viewport's refresh after a drawing point was moved. Set, it lets a
   *  click with nothing selected pick up the point of the drawing under the
   *  cursor (SketchUp's Move on a hovered endpoint); unset, Move takes whole
   *  shapes only. */
  private vertexCommit: (() => void) | null = null
  setVertexHooks(onCommit: (() => void) | null): void {
    this.vertexCommit = onCommit
  }
  /** Whether a drawing point is under the cursor for a click to pick up. */
  private hoverVertex = false
  /** The incident-edge ghost of a point being dragged. */
  private vertexGhost: THREE.LineSegments | null = null
  /** Why the destination is blocked (a face drawing asked off its face). */
  private heldReason: string | null = null
  /** The blocked X at a held destination. */
  private readonly heldCue = new LockEndOnCue()

  /** The drawing point a click with `snap` / `ray` would pick up: only on an
   *  endpoint snap (the cue the person sees), only a point of the drawing (a
   *  solid's own corners never pick), and only with nothing selected or
   *  carried, no guide targeted, and Move not copying (a point has no copy;
   *  the copy toggle keeps taking whole shapes). */
  private _vertexUnder(snap: Snap | null, ray: Ray): VertexGrab | null {
    if (snap === null || snap.kind !== 'endpoint' || this.vertexCommit === null) return null
    if (this.selection.length > 0 || this.carriedGuides.length > 0 || this.guides.selected !== null) return null
    if (this.copyMode || this._activeInstance !== null) return null
    // A guide under the click is what the click takes.
    if (this.guides.under(ray) !== null) return null
    const grab = grabDrawingVertex(this.wasmScene, ray, this._editContext)
    if (grab === null || grab.incident.length === 0) return null
    const d = Math.hypot(grab.base[0] - snap.x, grab.base[1] - snap.y, grab.base[2] - snap.z)
    return d < 1e-5 ? grab : null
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
  /**
   * Keep the cached targets in step with the app selection (Tool.
   * setSelection) — the Viewport pushes every change, including the
   * undo/redo prune, so the next gesture always starts from live handles
   * instead of committing against dead ones. An in-flight gesture keeps
   * the nodes it started with (its stage holds its own copy); the armed
   * array window is untouched — undo already disarms it explicitly.
   */
  setSelection(nodes: NodeRef[]): void {
    this.selection = nodes
    this.landedSel.push()
    // Something else selected between gestures: no longer ours to release.
    if (this.stage.kind === 'idle' && nodes.length > 0) this.nodesAcquired = false
  }
  /** THREE.js object group from the SceneRenderer (read-only reference for cloning). */
  private objectsGroup: THREE.Group | null = null
  /** THREE.js instances group from the SceneRenderer (read-only reference for cloning). */
  private instanceGroupGetter: ((id: bigint) => THREE.Group | null) | null = null
  /** Notifies the Viewport when the durable copy toggle flips (cursor badge). */
  private onCopyModeChange: OnCopyModeChange
  /**
   * Commit callback for an ×N / /N array re-resolve. Unlike `onCommit`'s
   * targeted refresh, this must trigger a FULL scene refresh: the re-resolve
   * scene-undoes the previous copies (their meshes must vanish) before the
   * new ones land. Defaults to `onCommit` for tests/callers that don't care.
   */
  private onArrayCommit: OnMoveCommit

  constructor(
    wasmScene: WasmScene,
    previewGroup: THREE.Group,
    objectsGroup: THREE.Group | null,
    selection: NodeRef[],
    onCommit: OnMoveCommit,
    onToast: OnToast,
    onMeasurement: OnMeasurement = () => { /* no-op */ },
    instanceGroupGetter: ((id: bigint) => THREE.Group | null) | null = null,
    onCopyModeChange: OnCopyModeChange = () => { /* no-op */ },
    onArrayCommit: OnMoveCommit | null = null,
  ) {
    this.wasmScene = wasmScene
    this.preview = previewGroup
    this.objectsGroup = objectsGroup
    this.selection = selection
    this.onCommit = onCommit
    this.onToast = onToast
    this.onMeasurementCb = onMeasurement
    // A re-commit may record nothing (a copy onto drawing already there);
    // the window then holds zero entries (`holds`).
    this.retype = new RetypeWindow(wasmScene, { buffer: (k) => isArrayToken(k) || isLengthInputKey(k) }, true)
    this.instanceGroupGetter = instanceGroupGetter
    this.onCopyModeChange = onCopyModeChange
    this.onArrayCommit = onArrayCommit ?? onCommit
  }

  /**
   * Flip the durable copy toggle. Called from `onKey`'s bare Option/Alt tap
   * on macOS, and — duck-typed by method name — from the Viewport's
   * window-scope Control clean tap on Windows/Linux (see `platform.ts`'s
   * `COPY_MODIFIER_KEY`). Same effect either way: advances the copy cycle (Move, Copy, the other kind of copy, Move), notifies
   * the cursor badge, and refreshes the mid-gesture measurement readout so
   * the "Copy · " prefix appears/disappears immediately rather than waiting
   * for the next pointer move.
   */
  toggleCopyMode(): void {
    // A dragged point has no copy.
    if (this.stage.kind === 'base' && this.stage.vertex !== null) return
    this.copyState = nextCopyState(this.copyState)
    this.onCopyModeChange(this.copyState, linkedFor(this.copyState, getCopiesLinked()))
    // Tapped after a commit: the typed value redoes it this way. A dragged
    // point has no copy.
    if (this.stage.kind === 'idle' && this.retype.isOpen && this.retype.spec?.vertex === undefined) {
      this.tapped = this.copyState
      if (this.typed !== '') this._reportIdle()
    }
    if (this.stage.kind === 'base') {
      this._reportMeasurement(this.stage.base, this.stage.dest)
      // A copy takes the selected lines alone: nothing stretches.
      if (this.stage.stretch !== null) this.stage.stretch.lines.visible = !this.copyMode
      this._judgeHeld()
    }
  }

  /** The loose nodes the latest linked copy wrapped as sets; a wrap removes
   *  a world node, so the host needs a full refresh rather than a targeted one. */
  private linkedWraps: readonly LinkedWrapRef[] = []
  /** While a retype redoes a copy: the kind that copy was, whatever the preference says now. */
  private retypeLinked: boolean | null = null
  /** The copy state a typed value would redo or apply: the one the open retype window holds, else the current one. */
  private _shownCopyState(): CopyState {
    return this.retype.isOpen && this.retype.spec !== null ? (this.tapped ?? this.retype.spec.copyState) : this.copyState
  }
  /** The current copy state, for the host to badge the cursor when the preference changes mid-gesture. */
  currentCopyState(): CopyState {
    return this.copyState
  }
  /** Hand over (and forget) the wraps the latest copy made. */
  takeLinkedWraps(): readonly LinkedWrapRef[] {
    const w = this.linkedWraps
    this.linkedWraps = []
    return w
  }

  /** What a copy made right now is called: "Copy" for the preferred kind,
   *  "Linked copy" or "Independent copy" when the tap chose the other one. */
  private _copyKindLabel(state: CopyState = this.copyState): string {
    if (state === 'alternate') {
      return getCopiesLinked() ? t`Independent copy` : t`Linked copy`
    }
    return t`Copy`
  }

  /** What the next tap of the copy key switches to, as an action phrase. */
  private _cycleNextLabel(): string {
    if (this.copyState === 'primary') {
      return getCopiesLinked() ? t`make an independent copy` : t`make a linked copy`
    }
    return t`move instead`
  }

  // ── Optional Tool interface extensions ─────────────────────────────────────

  snapConstraint(): SnapConstraint | null {
    if (this.stage.kind !== 'base') return null
    const result: SnapConstraint = {
      anchor: this.stage.base,
    }
    if (this.lockAxis !== null) {
      result.lockAxis = this.lockAxis
    } else if (this.refLockDir !== null) {
      result.lockDirection = this.refLockDir
    }
    // A dragged drawing point stays on its plane unless an arrow lock takes
    // it off; a free one also reaches a point snapped off the plane.
    const grab = this.stage.vertex
    if (grab !== null) {
      if (this.lockAxis === null) {
        result.constraintPlane = grab.plane
        if (grab.free) result.offPlanePoints = true
      }
      return result
    }
    // A selection of drawn shapes with a face edge slides ON its plane: constrain the destination snap to it so a corner
    // snapped on some other face never lands the shape off its own (which the
    // kernel would refuse `NotInPlane`). Mixed selections and shapes on
    // different planes stay unconstrained — the kernel still refuses honestly.
    const plane = this._drawingPlane(this.selection)
    // A lock that leaves the plane is followed, so the blocked state shows
    // (a reference edge's line is only ever offered in the plane).
    if (plane !== null && !(this.lockAxis !== null && this._leaves(this.lockAxis, plane.normal))) {
      result.constraintPlane = plane
    }
    return result
  }

  /** A move under way can catch a reference edge: the destination then
   *  snaps to the line through the base point along it (`parallelSnap`).
   *  A lock decides alone, so none is offered under one, and a destination
   *  held to a plane is offered only a line that stays in it. */
  referenceEdgeGesture(): ReferenceEdgeGesture | null {
    if (this.stage.kind !== 'base') return null
    if (this._lockDir() !== null) return {}
    const { base, vertex } = this.stage
    const plane = vertex !== null ? (vertex.free ? null : vertex.plane) : this._drawingPlane(this.selection)
    return plane === null ? { anchor: base } : { anchor: base, planeNormal: [...plane.normal] }
  }

  /** The direction the move is locked to: an arrow or Shift axis, or a
   *  reference edge's run. Null when unlocked. */
  private _lockDir(): [number, number, number] | null {
    return this.lockAxis !== null ? this.axisDir(this.lockAxis) : this.refLockDir
  }

  /** The one world plane every drawn shape in `nodes` lies on, when the
   *  selection is drawn shapes only and they share it (one plane context);
   *  else null. */
  private _drawingPlane(nodes: readonly NodeRef[]): { point: [number, number, number]; normal: [number, number, number] } | null {
    if (nodes.length === 0 || !nodes.every(isDraftRef)) return null
    const ctx = nodes[0].ctx
    if (ctx === undefined || !nodes.every((n) => n.ctx === ctx)) return null
    // A shape drawn wholly over the void may leave its plane (it detaches);
    // only a selection with a face edge in it is held to the plane.
    if (nodes.every((n) => allFree(this.wasmScene, n))) return null
    const pl = planeOfCtx(ctx)
    return pl === null ? null : { point: [...pl.point], normal: [...pl.normal] }
  }

  private _leaves(axis: 0 | 1 | 2, normal: readonly number[]): boolean {
    const d = this.axisDir(axis)
    return Math.abs(d[0] * normal[0] + d[1] * normal[1] + d[2] * normal[2]) > 1e-9
  }

  /** The refusal a move to `dest` would raise, known before the click. */
  private _heldAt(dest: readonly [number, number, number]): Error | null {
    if (this.stage.kind !== 'base') return null
    const { base, vertex, drawn } = this.stage
    if (vertex !== null) {
      return cornerHeldToFace(vertex, [dest[0], dest[1], dest[2]]) ? notInPlane() : null
    }
    if (this.copyMode || drawn.length === 0) return null
    return heldToFace(drawn, affineToFloat64(translationAffine(dest[0] - base[0], dest[1] - base[1], dest[2] - base[2])))
  }

  /** Show or clear the blocked state for the current destination. */
  private _judgeHeld(): boolean {
    if (this.stage.kind !== 'base') return false
    const err = this._heldAt(this.stage.dest)
    this.heldReason = err === null ? null : kernelErrorMessage('NotInPlane', err.message)
    if (err === null) this.heldCue.hide(this.preview)
    else this.heldCue.show(this.preview, this.stage.dest)
    return err !== null
  }

  /** The two-click move itself, without the post-commit array window that
   *  `capturingInput` also covers (the drag gate, Tool.gestureInFlight). */
  gestureInFlight(): boolean {
    return this.stage.kind === 'base'
  }

  capturingInput(): boolean {
    // The ARMED ×N / /N window captures even before anything is typed —
    // deliberate semantics: while the status bar is inviting "Type 3x…",
    // no single KEYSTROKE may destroy the just-made copies (App.tsx's
    // Delete/Backspace handler defers to this check, refined per key by
    // `capturesKey` below, and the copies ARE the current selection).
    // Backspace edits the possibly-empty array buffer instead; Esc remains
    // the way out, and any pointer action ends the window naturally.
    //
    // An EXPLICIT delete command (Edit ▸ Delete, the dock's Erase) is the
    // deliberate counterpart: it executes — the Viewport's delete path
    // first calls `disarmArray()` so the window closes cleanly, then
    // deletes. Only the ambiguous bare keystroke is guarded here.
    return this.stage.kind === 'base' || this.arrayHot !== null
  }

  /**
   * Per-key refinement of the capture (see Tool.capturesKey). A live
   * two-click gesture keeps the whole keyboard — its length VCB legitimately
   * eats letters (unit suffixes) and Space ("5' 3"). The ARMED array window
   * takes only what its buffer needs — digits, the x/X/* and / mode tokens,
   * Backspace, Enter — plus the bare Delete keystroke, which stays guarded
   * so no single keypress can destroy the just-made copies. Everything else
   * falls through to its global meaning; in particular Space is NEVER
   * captured — it performs its normal reset-to-Select, and the tool switch
   * cancels this tool, quietly ending the window like the other explicit
   * exits.
   */
  capturesKey(key: string): boolean {
    if (this.stage.kind === 'base') return true
    this._checkRetype()
    if (this.retype.status() === 'ended') return this._endedCaptures(key)
    // After a refused click (a locked thing) digits belong to nobody: they
    // are ignored rather than jumping the view.
    if (this.refusedClick && ((key >= '0' && key <= '9') || key === '-' || key === '.' || key === ',')) return true
    if (this.arrayHot === null && !this.retype.isOpen) return false
    const arrayKey = key === 'x' || key === 'X' || key === '*' || key === '/'
    if ((key >= '0' && key <= '9') || key === '-' || key === '.' || key === ',') return true
    // The array window's own set, unchanged: its tokens and the guarded
    // Delete keystroke, whatever the buffer holds.
    if (this.arrayHot !== null && (arrayKey || key === ',' || key === 'Backspace' || key === 'Delete' || key === 'Enter')) return true
    // The grid's second direction is chosen with the arrow keys while the window is armed.
    if (this._arrowsAreGridKeys(key)) return true
    // The retype window: with an empty buffer every other key keeps its
    // global meaning; once something is typed the length grammar follows.
    if (this.typed === '' || key === ' ') return false // Space always resets to Select
    return key === 'Enter' || key === 'Backspace' || arrayKey || isLengthInputKey(key)
  }

  /** Armed for Escape's purposes while a gesture is live, the array window
   *  is open, or a post-commit value is being typed. */
  hasArmedGesture(): boolean {
    return this.stage.kind === 'base' || this.arrayHot !== null || this.typed !== '' || this._endedText !== ''
  }

  /** Quietly close the retype window and clear its entry (a pointer press, a
   *  tool switch). The host uses `endRetype` for Undo, Redo and deletes. */
  disarmRetype(): void {
    this._closeRetype()
    if (this.stage.kind === 'idle' && (this.typed !== '' || this._endedText !== '')) {
      this.typed = ''
      this._endedText = ''
      this.onMeasurementCb('')
    }
  }

  /** Close both windows and drop the ended state: none (D35). */
  private _closeRetype(): void {
    this.retype.close()
    this.endedArray.reset()
    this.endedAsArray = false
  }

  /** The host disarms (Undo, Redo, delete): the window ends, and typed keys
   *  after it show blocked (D38). */
  endRetype(): void {
    if (this.stage.kind !== 'idle' || !this.retype.isOpen) return
    this.retype.end()
    this._noteEnded()
    this.typed = ''
    this.arrayTyped = ''
    this._endedText = ''
    this.onMeasurementCb('')
  }

  /** The host opened or replaced the document: every handle the tool holds
   *  belongs to the old one. */
  onDocumentReset(): void {
    this.nodesAcquired = false
    this.refusedClick = false
    this._resetToIdle()
  }

  /** Undo or redo ends a live gesture: what it was measured on may have
   *  moved or gone. */
  onHistoryChanged(): void {
    if (this.stage.kind !== 'idle') this.cancel()
  }

  /** End a gesture whose targets have gone, or moved under it. */
  private _dropGestureWithoutTargets(): void {
    if (this.stage.kind !== 'base') return
    const { nodes, guide, guides } = this.stage
    const held = guide === null ? guides : [...guides, guide]
    if (gestureTargetsGone(this.wasmScene, nodes, held, this._activeInstance) || this._targetsMoved()) this.cancel()
  }

  /** The document changed: a window another write made stale ends now, with
   *  no key needed, and its measurement clears (D37 b). */
  onDocumentChanged(): void {
    this._dropGestureWithoutTargets()
    if (this.stage.kind !== 'idle' || !this.retype.check()) return
    this._noteEnded()
    this.typed = ''
    this.arrayTyped = ''
    this._endedText = ''
    this.onMeasurementCb('')
  }

  /** Key-time staleness (D37 a). A value half typed in the open window moves
   *  into the ended buffer. */
  private _checkRetype(): void {
    if (this.stage.kind !== 'idle') return
    if (!this.retype.check()) {
      if (!this.retype.isOpen || !this._selectionMoved()) return
      this.retype.end()
    }
    const carried = this.typed || this.arrayTyped
    this.typed = ''
    this.arrayTyped = ''
    this._noteEnded()
    this._carryIntoEnded(carried)
  }

  /** The window just ended: a hot array becomes the array window's ended
   *  state, which shows the array sentence (D35, D41). */
  private _noteEnded(): void {
    if (this.arrayHot !== null) {
      this.arrayHot = null
      this.endedArray.arm()
      this.endedArray.end()
      this.endedAsArray = true
    } else {
      this.endedAsArray = false
    }
  }

  private _endedCaptures(key: string): boolean {
    return this.endedAsArray ? this.endedArray.endedCaptures(key) : this.retype.endedCaptures(key)
  }

  private _endedKey(key: string): string | null {
    return this.endedAsArray ? this.endedArray.endedKey(key) : this.retype.endedKey(key)
  }

  private _carryIntoEnded(typed: string): void {
    let shown: string | null = null
    for (const ch of typed) shown = this._endedKey(ch)
    this._showEnded(shown)
  }

  /** Show the ended buffer in the error color; null hides the box. */
  private _showEnded(text: string | null): void {
    this._endedText = text ?? ''
    if (text === null) {
      this.onMeasurementCb('')
      return
    }
    const reason = this.endedAsArray
      ? t`The copies are already placed. Click to start again.`
      : t`Move already finished. Click to start again.`
    const shown = /[xX*]/.test(text) || this.endedAsArray ? shownList(text.replace(/[xX]/g, '×')) : typedLengthReadout(text)
    this.onMeasurementCb(shown, { blocked: { code: 'RetypeEnded', reason } })
  }


  /**
   * Cleanly close the armed ×N / /N window without resolving it — called by
   * the Viewport before an explicit delete command removes the selection
   * (which is the just-made copies), so no hot state points at deleted
   * nodes and a later Enter can't fire a wrong-action undo or a confusing
   * toast. Quiet by design: the user asked for the delete; the window
   * simply no longer exists.
   */
  disarmArray(): void {
    // An explicit document command ends the window: the array window becomes
    // the ended array state, so typed keys after it show blocked (D38).
    this.endRetype()
    if (this.arrayHot === null && this.arrayTyped === '') return
    this.arrayHot = null
    this.arrayTyped = ''
    this.onMeasurementCb('')
  }

  typedEntry(): string {
    return this.typed
  }

  /** The box the open buffer is read by: an array spec only in the idle
   *  window of a hot copy, and only for text that is or can become one and is
   *  not a distance (`1/2` is), else a length. */
  private _entryBox(): EntryBox {
    if (this.stage.kind !== 'idle' || this.arrayHot === null || !/[x/]/.test(this.typed)) return 'length'
    const mark = effectiveDecimalMark()
    const format = getLengthUnit()
    const array =
      classifyEntry(this.typed, 'array', mark, format) !== 'invalid' &&
      classifyEntry(this.typed, 'length', mark, format) !== 'readable'
    return array ? 'array' : 'length'
  }

  typedEntryClass(): EntryClass | null {
    return openEntryClass(this.typed, this._entryBox())
  }

  /** Report the typed buffer again, red when it cannot be read (ruling 6). */
  showTypedEntry(): void {
    if (this.stage.kind === 'base') this._reportTyped()
    else this._reportIdle()
  }


  shiftLockEngaged(): boolean {
    return this.stage.kind === 'base' && this.shiftAxisLock
  }

  /**
   * Shift-held axis lock: pressing Shift while the drag is already
   * moving along a dominant axis locks to it; releasing Shift clears that lock.
   * An explicit arrow lock takes precedence and is left alone.
   */
  setShiftHeld(held: boolean): void {
    if (this.stage.kind !== 'base') return
    if (held) {
      if (this.lockAxis !== null || this.refLockDir !== null) return
      if (this.shownDir !== null) {
        // Off the axes: lock along the direction shown.
        this.refLockDir = this.shownDir
        this.shiftAxisLock = true
        this._updateGuideLine()
        this._reportMeasurement(this.stage.base, this.stage.dest)
        return
      }
      const axis = this._dominantAxis()
      if (axis === null) return
      this.lockAxis = axis
      this.shiftAxisLock = true
      this._updateGuideLine()
      this._reportMeasurement(this.stage.base, this.stage.dest)
    } else if (this.shiftAxisLock) {
      this.lockAxis = null
      this.refLockDir = null
      this.shiftAxisLock = false
      this._updateGuideLine()
      this._reportMeasurement(this.stage.base, this.stage.dest)
    }
  }

  /**
   * Unit direction of drawing axis `axis` (0=red/X, 1=green/Y, 2=blue/Z) in
   * the CURRENT frame (tool-parity design §4 — movable drawing axes). Reads
   * the kernel's live frame every call rather than caching it: cheap (a
   * handful of float reads through `getDrawingAxes`) and always current,
   * even mid-gesture if a concurrent undo/redo moved the frame under it.
   * Replaces the old world-constant `AXIS_DIR` lookup table.
   */
  private axisDir(axis: 0 | 1 | 2): [number, number, number] {
    const f = getDrawingAxes(this.wasmScene)
    return axis === 0 ? f.x : axis === 1 ? f.y : f.z
  }

  /** The drawing axis (in the CURRENT frame) the base→dest drag is most
   *  aligned with, or null. Projects the drag vector onto each of the
   *  frame's three directions (dot product) and picks the largest |dot| —
   *  under a moved frame this locks Shift to the axis the drag visually
   *  looks closest to, not literal world XYZ. */
  private _dominantAxis(): 0 | 1 | 2 | null {
    if (this.stage.kind !== 'base') return null
    const { base, dest } = this.stage
    const d: [number, number, number] = [dest[0] - base[0], dest[1] - base[1], dest[2] - base[2]]
    const f = getDrawingAxes(this.wasmScene)
    const dots: [number, number, number] = [
      Math.abs(d[0] * f.x[0] + d[1] * f.x[1] + d[2] * f.x[2]),
      Math.abs(d[0] * f.y[0] + d[1] * f.y[1] + d[2] * f.y[2]),
      Math.abs(d[0] * f.z[0] + d[1] * f.z[1] + d[2] * f.z[2]),
    ]
    const max = Math.max(dots[0], dots[1], dots[2])
    if (max < 1e-9) return null
    if (max === dots[0]) return 0
    if (max === dots[1]) return 1
    return 2
  }

  // ── Tool interface ──────────────────────────────────────────────────────────

  onPointerMove(snap: Snap | null, ray: Ray): void {
    if (this.stage.kind === 'idle') {
      this.hoverVertex = this._vertexUnder(snap, ray) !== null
      return
    }
    if (snap === null) return
    const { base, previewMesh, vertex, stretch } = this.stage
    this.shownDir = offAxis(shownDirection(snap, base, [snap.x, snap.y, snap.z]), getDrawingAxes(this.wasmScene))
    if (this.endOn.judge(this._lockDir() !== null, snap, base, ray)) this.endOn.show(this.preview, base)
    else this.endOn.hide(this.preview)

    const dest: [number, number, number] = [snap.x, snap.y, snap.z]
    this.stage.dest = dest
    this._setLink(base, dest)

    if (previewMesh !== null) {
      const dx = snap.x - base[0]
      const dy = snap.y - base[1]
      const dz = snap.z - base[2]
      previewMesh.position.set(dx, dy, dz)
    }
    if (vertex !== null) this._showVertexGhost(vertex, dest)
    stretch?.update(affineToFloat64(translationAffine(dest[0] - base[0], dest[1] - base[1], dest[2] - base[2])))
    this._judgeHeld()

    this._reportMeasurement(base, dest)
  }

  onPointerDown(snap: Snap | null, ray: Ray): void {
    this.refusedClick = false
    // Any pointer action ends the retype window — the next move begins —
    // and a half-typed post-commit value must not leak into the next
    // gesture's own length buffer.
    this._closeRetype()
    if (this.stage.kind === 'idle' && (this.typed !== '' || this._endedText !== '')) {
      this.typed = ''
      this._endedText = ''
      this.onMeasurementCb('')
    }
    if (snap === null) return

    if (this.stage.kind === 'idle') {
      let nodes = this.selection
      const carried = this.carriedGuides
      // No nodes selected: a click on a guide takes THAT guide, whether
      // another one is selected or none — selecting and moving it in one
      // gesture. A click elsewhere moves the selected guide from there.
      // With nodes or carried guides selected the click is their base
      // point, a guide's snap included.
      const guide = this.guides.start(ray, nodes.length === 0 && carried.length === 0, true)
      this.nodesAcquired = false
      // Nothing selected and the click is on a point of the drawing: pick up
      // that point (its lines follow). A guide under the click still wins.
      const grab = guide === null ? this._vertexUnder(snap, ray) : null
      if (grab !== null) {
        this.hoverVertex = false
        this.arrayHot = null
        this.arrayTyped = ''
        this._holdTargets(() => planeStamp(this.wasmScene, grab.ctx))
        this.stage = { kind: 'base', nodes: [], guide: null, guides: [], base: grab.base, previewMesh: null, dest: [...grab.base], vertex: grab, drawn: [], stretch: null }
        this._setLink(grab.base, grab.base)
        this._showVertexGhost(grab, grab.base)
        this._updateGuideLine()
        return
      }
      if (nodes.length === 0 && guide === null && carried.length === 0 && this.acquireSelection !== null) {
        // Empty selection: auto-select whatever the click landed on and
        // start the move on it in the same gesture (no separate Select step).
        const acquired = this.acquireSelection(ray)
        if (acquired !== null && acquired.length > 0) {
          this.selection = acquired
          nodes = acquired
          this.nodesAcquired = true
        }
      }
      if (nodes.length === 0 && guide === null && carried.length === 0) {
        this.onToast(t`Click an object to move it`)
        return
      }
      // Locked things are left behind (OW-1): the move runs on the rest and
      // one toast says what it left; if nothing is left, nothing starts and
      // the toast is the "Locked." line with Unlock.
      // A COPY of a locked thing is allowed (the original stays put): in
      // copy mode only a node frozen by what holds it is refused.
      if (guide === null && nodes.length > 0) {
        const go = this.copyMode
          ? gateCopyOperands(this.wasmScene, nodes, this.onToast)
          : leaveBehind(this.wasmScene, nodes, this.onToast, { descendants: true })
        if (go === null) {
          this._releaseAcquiredNodes()
          // The refusal ended the gesture before it began: a number typed
          // next is not a distance, and must not reach the view hotkeys.
          this.refusedClick = true
          return
        }
        nodes = go
      }

      // Starting a new gesture ends the ×N / /N refinement window.
      this.arrayHot = null
      this.arrayTyped = ''

      const previewMesh = guide !== null ? buildGuidePreview(this.wasmScene, guide) : this._buildPreview(nodes, carried)
      const base: [number, number, number] = [snap.x, snap.y, snap.z]
      if (previewMesh !== null) {
        previewMesh.position.set(0, 0, 0)
        this.preview.add(previewMesh)
      }

      const moving = guide === null ? dropRidingDrafts(this.wasmScene, nodes) : []
      const drawn = moving.some(isDraftRef) ? planDraftTransforms(this.wasmScene, moving) : []
      const stretch = drawn.length > 0 ? StretchGhost.of(this.wasmScene, moving) : null
      if (stretch !== null) {
        stretch.lines.visible = !this.copyMode
        this.preview.add(stretch.lines)
        stretch.update(affineToFloat64(translationAffine(0, 0, 0)))
      }
      const held = guide === null ? carried : [...carried, guide]
      const inside = this._activeInstance
      this._holdTargets(() => targetStamp(this.wasmScene, nodes, held, inside))
      this.stage = { kind: 'base', nodes, guide, guides: carried, base, previewMesh, dest: [...base], vertex: null, drawn, stretch }
      this._setLink(base, base)
      this._updateGuideLine()
    } else if (this.stage.kind === 'base') {
      const { nodes, guide, guides, base } = this.stage
      // An end-on lock with nothing hovered: blocked before the click, so
      // the click does nothing and the gesture stays open for a typed
      // distance or a point to match (`viewport/lockEndOn.ts`).
      if (this.endOn.judge(this._lockDir() !== null, snap, base, ray)) {
        this.endOn.show(this.preview, base)
        return
      }
      // Blocked before the click: the gesture stays open.
      this.stage.dest = [snap.x, snap.y, snap.z]
      if (this._judgeHeld()) return
      const tx = snap.x - base[0]
      const ty = snap.y - base[1]
      const tz = snap.z - base[2]

      // Degenerate: no movement
      if (Math.abs(tx) < 1e-9 && Math.abs(ty) < 1e-9 && Math.abs(tz) < 1e-9) {
        this._resetToIdle()
        this.guides.ended()
        this._releaseAcquiredNodes()
        return
      }

      // A free pick commits the DISPLAYED distance through the typed path
      // (direction from base -> cursor, or the locked axis, as when typed).
      if (isFreePick(snap, base)) {
        const lock = this._lockDir()
        const len = lock !== null
          ? Math.abs(tx * lock[0] + ty * lock[1] + tz * lock[2])
          : Math.hypot(tx, ty, tz)
        const shown = displayedLength(len)
        if (shown > 0) {
          this.stage.dest = [snap.x, snap.y, snap.z]
          this._commitFromTyped(shown)
          return
        }
      }

      if (this.stage.vertex !== null) {
        this._commitVertexAndReset(this.stage.vertex, tx, ty, tz)
        return
      }
      this._commitAndReset(nodes, guide, guides, tx, ty, tz)
    }
  }

  onKey(ev: KeyboardEvent): void {
    if (ev.key === 'Escape') {
      this.refusedClick = false
      this.cancel()
      return
    }

    // ── Durable copy toggle: TAP Option to flip, any stage — macOS only ──
    // A toggle rather than hold-to-copy so an exact distance can be typed
    // afterwards (macOS Option+digit would otherwise mangle the keystrokes).
    // Modifier keys don't autorepeat everywhere, but guard anyway.
    // Windows/Linux use Ctrl instead (SketchUp's own split): a bare Control
    // keydown reports `ctrlKey: true` on itself, so the generic dispatch that
    // reaches `onKey` never carries it (see Viewport's `onKeyDown`, gated on
    // `!isMod`) — that platform's toggle is armed/fired entirely from the
    // Viewport's window-scope Control clean tap instead, which calls
    // `toggleCopyMode` directly (see `platform.ts`'s `COPY_MODIFIER_KEY` and
    // `cleanModifierTap.ts` — the clean tap is also what makes a Ctrl+Z/
    // Ctrl+C chord safe there, which a bare keydown toggle like this one
    // cannot guarantee).
    if (isMac && ev.key === 'Alt') {
      if (!ev.repeat) {
        ev.preventDefault() // keep the browser's Alt menu-focus behavior out
        this.toggleCopyMode()
      }
      return
    }

    // ── Idle: the array window (×N / /N while a copy is "hot") and the
    // retype window (a distance after any commit) share one buffer — see
    // `RetypeSpec`. Enter routes by what the buffer parses as.
    if (this.stage.kind === 'idle') {
      // Ended window: typed keys show blocked, Enter does nothing (D39).
      this._checkRetype()
      if (this.retype.status() === 'ended') {
        if (this._endedCaptures(ev.key)) this._showEnded(this._endedKey(ev.key))
        return
      }
      if (this.arrayHot === null && !this.retype.isOpen) return
      if (ev.key === 'Enter') {
        const buf = this.typed
        const isArray = this.arrayHot !== null && parseArraySpec(buf) !== null
        if (!isArray && parseTypedLength(buf) === null && /\d/.test(buf)) {
          noteTypedAttempt()
          this._reportIdle(cantReadEntry(buf)) // the entry stays, red, for Backspace to correct
          return
        }
        this.typed = ''
        this.onMeasurementCb('')
        if (this.arrayHot !== null && parseArraySpec(buf) !== null) {
          this.arrayTyped = buf
          this._resolveArray() // re-arms the retype window on the array
          return
        }
        const meters = parseTypedLength(buf)
        if (meters !== null && this.retype.isOpen) this._retypeDistance(meters, buf)
        return
      }
      if (this._arrowsAreGridKeys(ev.key)) {
        this._chooseGridAxis(arrowToAxis(ev.key))
        return
      }
      // Pressed before a grid is typed, an arrow is not captured, but the
      // choice is kept for the grid that may follow.
      if (this.arrayHot !== null && (arrowToAxis(ev.key) !== null || ev.key === 'ArrowDown')) {
        this.arrayHot = { ...this.arrayHot, pendingAxis2: arrowToAxis(ev.key) }
        return
      }
      const next = this._editIdleBuffer(this.typed, ev.key)
      if (next !== this.typed) {
        this.typed = next
        this._reportIdle()
      }
      return
    }

    // ── Axis lock via arrow keys ──
    if (ev.key === 'ArrowRight' || ev.key === 'ArrowLeft' || ev.key === 'ArrowUp' || ev.key === 'ArrowDown') {
      const requested = arrowToAxis(ev.key)
      if (requested === null || requested === this.lockAxis) {
        // ArrowDown, or pressing same arrow again → clear lock
        this.lockAxis = null
      } else {
        this.lockAxis = requested
      }
      // An explicit arrow lock supersedes any Shift-held lock.
      this.shiftAxisLock = false
      this.refLockDir = null
      this.shownDir = null
      // A changed lock is judged again at the next pointer event.
      this.endOn.clear(this.preview)
      this.heldReason = null
      this.heldCue.hide(this.preview)
      this._updateGuideLine()
      this._reportMeasurement(this.stage.base, this.stage.dest)
      return
    }

    // ── Numeric VCB ──
    if (ev.key === 'Enter') {
      const meters = parseTypedLength(this.typed)
      if (meters !== null) this._commitFromTyped(meters)
      else if (this.typed !== '') {
        noteTypedAttempt()
        this.showTypedEntry()
      }
      return
    }

    // Feed length-input keys (digits, dot, minus, feet/inch/fraction marks,
    // explicit unit-suffix letters, Backspace) into the buffer.
    if (isEntryKey(this.typed, ev.key, isLengthInputKey)) {
      this.typed = typeInto(this.typed, ev.key, (b, k) => editLengthBuffer(b, k, getLengthUnit()))
      this._reportTyped()
    }
  }

  /** Report the typed buffer as the measurement readout, tagged with the
   *  current display unit; a distance that cannot work shows red, with its
   *  reason, before Enter. */
  private _reportTyped(): void {
    const readout = this._decorate(this._typedReadout())
    const unread = typedEntryBlocked(this.typed, this._entryBox())
    if (unread !== undefined) {
      this.onMeasurementCb(readout, { blocked: unread })
      return
    }
    const meters = parseTypedLength(this.typed)
    const offset = meters === null ? null : this._typedOffset(meters)
    const held = offset === null || this.stage.kind !== 'base'
      ? null
      : this._heldAt([this.stage.base[0] + offset[0], this.stage.base[1] + offset[1], this.stage.base[2] + offset[2]])
    if (held === null) this.onMeasurementCb(readout)
    else this.onMeasurementCb(readout, { blocked: { code: 'NotInPlane', reason: kernelErrorMessage('NotInPlane', held.message) } })
  }

  /** The typed-buffer readout, suffixed for metric formats (imperial tokens
   * like `'`/`"` are already visible in the buffer itself). */
  private _typedReadout(): string {
    return typedLengthReadout(this.typed)
  }

  cancel(): void {
    const live = this.stage.kind === 'base'
    this._resetToIdle()
    if (live) {
      this.guides.ended()
      this._releaseAcquiredNodes()
    }
  }

  /** A gesture on click-taken nodes ended (landed, cancelled, or refused):
   *  give the selection back to empty, what it was before the click. */
  private _releaseAcquiredNodes(): void {
    if (!this.nodesAcquired) return
    this.nodesAcquired = false
    this.selection = []
    this.releaseSelection?.()
  }

  /** A transform or copy landed (moved nodes, copies, an ×N / /N array, a
   *  retyped value): click-taken nodes were selected for the gesture only,
   *  so the selection empties again, copies included — SketchUp's rule.
   *  The flag stays set while the post-commit windows are open, since a
   *  retype or an array re-lands on the same click-taken source. */
  private _landedOnAcquired(): void {
    if (!this.nodesAcquired) return
    this.selection = []
    this.releaseSelection?.()
  }

  // ── Private helpers ─────────────────────────────────────────────────────────

  /** Commit the move via translationAffine, then reset to idle. */
  private _commitAndReset(nodes: NodeRef[], guide: bigint | null, guides: bigint[], tx: number, ty: number, tz: number): void {
    this._resetToIdle()
    // The commit refreshes the document: that is not another write (D36).
    this.retype.ownWrite(() => this._commit(nodes, guide, guides, tx, ty, tz))
  }

  /** Move the dragged drawing point by (tx, ty, tz) as one undo step, and
   *  arm the retype window on it. True when the kernel accepted it. */
  private _commitVertex(grab: VertexGrab, tx: number, ty: number, tz: number): boolean {
    try {
      commitCornerMove(this.wasmScene, grab, [grab.base[0] + tx, grab.base[1] + ty, grab.base[2] + tz])
    } catch (err) {
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      this.onToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
      return false
    }
    this.vertexCommit?.()
    this.retype.arm({ nodes: [], guide: null, guides: [], vector: [tx, ty, tz], copyState: 'off', linked: false, vertex: grab })
    this._noteLanded()
    return true
  }

  private _commitVertexAndReset(grab: VertexGrab, tx: number, ty: number, tz: number): void {
    this._resetToIdle()
    this.retype.ownWrite(() => this._commitVertex(grab, tx, ty, tz))
  }

  /** Redraw the dragged point's incident-edge ghost at `cursor`. */
  private _showVertexGhost(grab: VertexGrab, cursor: [number, number, number]): void {
    if (this.vertexGhost !== null) disposeVertexGhost(this.vertexGhost)
    this.vertexGhost = buildVertexGhost(grab, cursor)
    this.preview.add(this.vertexGhost)
  }

  /** The offset a typed `dist` moves by, along the lock or toward the cursor. */
  private _typedOffset(dist: number): [number, number, number] | null {
    if (this.stage.kind !== 'base') return null
    const { base, dest } = this.stage
    // Signed along a lock: match the cursor side so typing "2" means "2 in
    // the direction the cursor is pointing".
    const lock = this._lockDir()
    const dir: [number, number, number] = lock !== null
      ? lockedTypedDirection(lock, base, dest)
      : [dest[0] - base[0], dest[1] - base[1], dest[2] - base[2]]
    const endpoint = pointAlong(base, dir, dist)
    return [endpoint[0] - base[0], endpoint[1] - base[1], endpoint[2] - base[2]]
  }

  /**
   * Commit from the typed VCB buffer.  The direction is:
   *   - The locked axis (signed by which side of the base the cursor is on),
   *   - or the vector from base → last dest if no axis is locked.
   */
  private _commitFromTyped(dist: number): void {
    if (this.stage.kind !== 'base') return
    const { nodes, guide, guides, base, dest, vertex } = this.stage
    const offset = this._typedOffset(dist)
    if (offset === null) return
    const [tx, ty, tz] = offset
    // Blocked, as its readout already says: Enter does nothing.
    if (this._heldAt([base[0] + tx, base[1] + ty, base[2] + tz]) !== null) return

    if (Math.abs(tx) < 1e-9 && Math.abs(ty) < 1e-9 && Math.abs(tz) < 1e-9) {
      // A distance typed before the cursor left the base point has no
      // direction to go in; say so rather than silently doing nothing.
      // The gesture ends here, like every other exit from a live one.
      const aimless = this.lockAxis === null && Math.hypot(dest[0] - base[0], dest[1] - base[1], dest[2] - base[2]) < 1e-12
      this._resetToIdle()
      this.guides.ended()
      this._releaseAcquiredNodes()
      // With a direction (a lock, or a moved cursor) a length too small to
      // matter just ends the gesture, like a click in place.
      if (dist !== 0 && aimless) {
        this.onToast(t`Move the cursor the way it should go, or lock an axis with an arrow key, then type the distance.`)
      }
      return
    }

    if (vertex !== null) {
      this._commitVertexAndReset(vertex, tx, ty, tz)
      return
    }
    this._commitAndReset(nodes, guide, guides, tx, ty, tz)
  }

  private _resetToIdle(): void {
    this._closeRetype()
    this._endedText = ''
    this.endOn.clear(this.preview)
    this.heldReason = null
    this.heldCue.hide(this.preview)
    this.stage = { kind: 'idle' }
    this.lockAxis = null
    this.shiftAxisLock = false
    this.refLockDir = null
    this.shownDir = null
    this.typed = ''
    this.arrayHot = null
    this.arrayTyped = ''
    clearPreview(this.preview)
    this.vertexGhost = null // clearPreview disposed it
    this.guideLine = null   // clearPreview removed it
    this.link = null        // and disposed this one
    this.onMeasurementCb('')
  }

  /** The rubber-band clone of `nodes`, with an overlay line for each
   *  carried guide. */
  private _buildPreview(nodes: NodeRef[], guides: readonly bigint[]): THREE.Object3D | null {
    const mesh = nodes.length > 0
      ? buildSelectionPreview(this.wasmScene, this.objectsGroup, this.instanceGroupGetter, nodes, this._activeInstance)
      : null
    return withGuidePreviews(this.wasmScene, mesh, guides)
  }

  /** True when the kernel accepted the commit (false = refused, toasted).
   *  Opens the retype window on the result either way it commits — a plain
   *  move or a copy (whose array window opens alongside). */
  private _commit(allNodes: NodeRef[], guide: bigint | null, guides: bigint[], tx: number, ty: number, tz: number): boolean {
    if (guide !== null) return this._commitGuide(guide, tx, ty, tz)
    try {
      // Drawn shapes on a selected object ride with it (see `dropRidingDrafts`).
      const nodes = dropRidingDrafts(this.wasmScene, allNodes)
      this.arrayLast = null
      const affineF64 = affineToFloat64(translationAffine(tx, ty, tz))
      const genAtStart = this.wasmScene.history_generation()
      const copyables = nodes.filter(
        (n) => n.kind === 'object' || n.kind === 'group' || n.kind === 'instance',
      )
      const hasSketchNodes = nodes.some((n) => isSketchScopedKind(n.kind))
      if (this.copyMode && (copyables.length > 0 || hasSketchNodes || guides.length > 0)) {
        // Copy mode: duplicate at the offset instead of moving. Each copy is
        // the same kind as its source; the copies become the selection so a
        // follow-up move chains off them.
        //
        // The whole copy is ONE undo step and atomic (`copyOwnersAndDrawing`
        // brackets the history when drawing and objects copy together): the
        // drawn shapes copy through the drafting engine, then all duplicable
        // nodes clone in ONE `duplicate_selection_array` call (count 1), so a
        // single Cmd+Z removes everything and an ×N / /N refinement retracts
        // exactly one step. A refusal changes nothing; the finally block only
        // reselects whatever did land.
        const committed: NodeRef[] = []
        let guideCopies: bigint[] = []
        // The preference is read at the moment of the copy, not when the
        // tool was armed.
        const linked = this.retypeLinked ?? linkedFor(this.copyState, getCopiesLinked())
        const genBefore = this.wasmScene.history_generation()
        let recorded = true
        try {
          const sketchSources = nodes.filter((n) => isSketchScopedKind(n.kind))
          // A later step of the copy can still refuse and take the guide
          // copies back, so they count only once the whole copy has landed.
          let made: bigint[] = []
          committed.push(
            ...copyOwnersAndDrawing(
              this.wasmScene,
              copyables,
              sketchSources,
              [affineF64],
              () => {
                const copies = this._duplicateArray(copyables, guides, affineF64, 1, linked)
                made = copies.guides
                return copies.nodes
              },
              guides.length > 0,
            ),
          )
          guideCopies = made
          recorded = this.wasmScene.history_generation() !== genBefore
          // The copy gesture is now "hot" for an ×N / /N array refinement,
          // whichever kinds were copied; the resolve retracts its one step.
          this.arrayHot = {
            sources: copyables,
            sketchSources,
            guide: null,
            guides,
            vector: [tx, ty, tz],
            historyGen: this.wasmScene.history_generation().toString(),
            linked,
            recorded,
            copyState: this.copyState,
            axis2: null,
          }
          this.arrayTyped = ''
        } finally {
          if (committed.length > 0 || guideCopies.length > 0) {
            this.selection = committed
            this.carriedGuides = guideCopies
            this.onCommit(committed, guideCopies)
            this._landedOnAcquired()
          }
        }
        surfaceSketchTransformReports((m) => this.onToast(m))
        this._armRetype({ nodes, guide: null, guides, vector: [tx, ty, tz], copyState: this.copyState, linked }, recorded)
        this._noteLanded()
      } else {
        // Copy may have been switched off after the gesture began, with
        // locked things admitted as copy sources: a move leaves them behind.
        const movable = leaveBehind(this.wasmScene, allNodes, this.onToast, { descendants: true })
        if (movable === null) {
          if (!this.retype.isOpen) this._releaseAcquiredNodes()
          return false
        }
        // The whole selection: the planner leaves riding shapes to their
        // owner and hands them back re-found where they landed.
        const committed = commitSelectionTransform(this.wasmScene, movable, affineF64, this._activeInstance, undefined, guides)
        this.selection = committed
        this.onCommit(committed, guides)
        surfaceSketchTransformReports((m) => this.onToast(m))
        this._landedOnAcquired()
        // A move has no copies left to array.
        this.arrayHot = null
        this.arrayTyped = ''
        // The window is armed with the PRE-commit `nodes`, not `committed`:
        // its apply() undoes the commit first, which restores the drawing
        // with its ORIGINAL unit keys (they are geometry hashes), and an
        // arranging landing's re-resolved refs name the moved geometry.
        this._armRetype({ nodes: movable, guide: null, guides, vector: [tx, ty, tz], copyState: 'off', linked: false },
          this.wasmScene.history_generation() !== genAtStart)
        this._noteLanded()
      }
      return true
    } catch (err) {
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      this.onToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
      // A refused first landing ends the gesture. A refused retype does not:
      // the window survives on the landing already made (whose selection was
      // already given back), and a later retype that lands must give it back
      // again, so the click-taken flag stays.
      if (!this.retype.isOpen) this._releaseAcquiredNodes()
      return false
    }
  }

  /** Open the retype window on a commit. One that recorded no history step
   *  is held with no entries, so a retype never undoes earlier work. */
  private _armRetype(spec: RetypeSpec, recorded: boolean): void {
    if (recorded) this.retype.arm(spec)
    else this.retype.armHeld(spec)
  }

  /** `_commit` for a construction guide: one `transform_guide`, or in copy
   *  mode one `duplicate_guide_array` (count 1) whose copy becomes the
   *  selected guide and is hot for an ×N / /N array. */
  private _commitGuide(guide: bigint, tx: number, ty: number, tz: number): boolean {
    try {
      this.arrayLast = null
      const affineF64 = affineToFloat64(translationAffine(tx, ty, tz))
      if (this.copyMode) {
        const copy = this.wasmScene.duplicate_guide_array(guide, affineF64, 1)[0]
        this.arrayHot = {
          sources: [],
          sketchSources: [],
          guide,
          guides: [],
          vector: [tx, ty, tz],
          historyGen: this.wasmScene.history_generation().toString(),
          linked: false,
          recorded: true,
          copyState: this.copyState,
          axis2: null,
        }
        this.arrayTyped = ''
        this.guides.landed(copy)
        this.retype.arm({ nodes: [], guide, guides: [], vector: [tx, ty, tz], copyState: this.copyState, linked: false })
      } else {
        this.wasmScene.transform_guide(guide, affineF64)
        this.guides.landed(guide)
        this.arrayHot = null
        this.arrayTyped = ''
        this.retype.arm({ nodes: [], guide, guides: [], vector: [tx, ty, tz], copyState: 'off', linked: false })
      }
      this._noteLanded()
      return true
    } catch (err) {
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      this.onToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
      return false
    }
  }

  /**
   * Redo the move/copy just committed at |`d`| along its own direction (a
   * negative value flips it) through the shared window: undo the commit,
   * re-commit under the copy toggle it was made with, roll back on refusal.
   */
  private _retypeDistance(d: number, typedText: string): void {
    const spec = this.retype.spec
    if (spec === null) return
    const [vx, vy, vz] = spec.vector
    const len = Math.hypot(vx, vy, vz)
    if (len < 1e-12) return
    if (Math.abs(d) < 1e-9) {
      if (!spec.zeroed) this._takeBack(spec, typedText)
      return
    }
    const k = d / len
    const v: [number, number, number] = [vx * k, vy * k, vz * k]
    const copyState = this.tapped ?? spec.copyState
    const linked = copyState === spec.copyState ? spec.linked : linkedFor(copyState, getCopiesLinked())
    const arrayLast = this.arrayLast
    const arrayHot = this.arrayHot
    const arrayed = arrayLast !== null && arrayHot !== null
    const lay = (hot: RetypeSpec, along: [number, number, number]): boolean =>
      arrayed && hot.copyState !== 'off' ? this._relayArray(hot, along) : this._commitHot(hot, along)
    const outcome = this.retype.apply(
      (hot) => lay({ ...hot, copyState, linked }, v),
      (hot) => {
        // A refused plain move has already dropped the array it replaced.
        this.arrayLast = arrayLast
        this.arrayHot = arrayHot
        // Taken back by a typed 0: there is nothing to lay again.
        return hot.zeroed === true || lay(hot, hot.vector)
      },
      (hot) => ({ ...hot, vector: v, copyState, linked, zeroed: false }),
    )
    if (outcome === 'stale') {
      // Found too late: the window is over and the text goes back (D41).
      this._noteEnded()
      this._carryIntoEnded(typedText)
    } else if (outcome === 'failed') {
      if (this.retype.isOpen) {
        this.arrayLast = arrayLast
        this.arrayHot ??= arrayHot
      }
      this._restampArrayWindow()
    }
  }

  /** A typed 0: take the commit back, copies included, and leave the sources
   *  as they were. The window stays open on them, holding no history step,
   *  so a following value lays the commit again. */
  private _takeBack(spec: RetypeSpec, typedText: string): void {
    const outcome = this.retype.retract()
    if (outcome === 'stale') {
      this._noteEnded()
      this._carryIntoEnded(typedText)
    }
    if (outcome !== 'ok') return
    const copyState = this.tapped ?? spec.copyState
    const linked = copyState === spec.copyState ? spec.linked : linkedFor(copyState, getCopiesLinked())
    this.arrayHot = null
    this.arrayTyped = ''
    this.arrayLast = null
    this.tapped = null
    if (spec.vertex !== undefined) {
      this.vertexCommit?.()
    } else if (spec.guide !== null) {
      this.guides.landed(spec.guide)
    } else {
      this.selection = spec.nodes
      this.carriedGuides = spec.guides
      // A full refresh: the copies' meshes have to go.
      this.onArrayCommit(spec.nodes, spec.guides)
      this._landedOnAcquired()
    }
    this._noteLanded()
    this.retype.armHeld({ ...spec, copyState, linked, zeroed: true })
  }

  /** After a refused retype whose window survived (the document was put
   *  back as it was), the array window's history stamp is stale: the attempt's
   *  undo/redo moved the generation. Re-stamp it so the next ×N is not
   *  rejected as 'model changed'. */
  private _restampArrayWindow(): void {
    if (this.arrayHot === null || !this.retype.isOpen) return
    this.arrayHot = { ...this.arrayHot, historyGen: this.wasmScene.history_generation().toString() }
  }

  /**
   * Re-space the array the window last resolved so its single-copy vector
   * is `v` (SketchUp: after `3x`, typing a new distance moves all three
   * copies), keeping the resolved count and multiply/divide mode. The array
   * window is re-stamped on the new vector so a further `Nx` continues from
   * the new spacing.
   */
  private _relayArray(hot: RetypeSpec, v: [number, number, number]): boolean {
    const spec = this.arrayLast
    if (spec === null) return this._commitHot(hot, v)
    const arr = this.arrayHot
    if (arr === null) return this._commitHot(hot, v)
    try {
      const genBefore = this.wasmScene.history_generation()
      const laid = { ...arr, linked: hot.linked, copyState: hot.copyState }
      const created = this._arrayAt(laid, v, spec)
      this.arrayHot = {
        ...laid,
        recorded: this.wasmScene.history_generation() !== genBefore,
        vector: v,
        historyGen: this.wasmScene.history_generation().toString(),
      }
      this._landArray(created)
      return true
    } catch (err) {
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      this.onToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
      return false
    }
  }

  /** Lay the hot move down along `v`, under the copy toggle it was committed with. */
  private _commitHot(hot: RetypeSpec, v: [number, number, number]): boolean {
    if (hot.vertex !== undefined) return this._commitVertex(hot.vertex, v[0], v[1], v[2])
    const prev = this.copyState
    this.copyState = hot.copyState
    this.retypeLinked = hot.linked
    try {
      return this._commit(hot.nodes, hot.guide, hot.guides, v[0], v[1], v[2])
    } finally {
      this.copyState = prev
      this.retypeLinked = null
    }
  }

  /** The idle buffer's editor: an array token (`x`, `/`) or a buffer already
   *  holding one follows the array grammar; everything else the length
   *  grammar. */
  private _editIdleBuffer(buf: string, key: string): string {
    return typeInto(buf, key, (b, k) => this._editIdleGrammar(b, k))
  }

  private _editIdleGrammar(buf: string, key: string): string {
    const multiplyKey = key === 'x' || key === 'X' || key === '*'
    if (this.arrayHot !== null) {
      // A copy is hot: the full array grammar, `/` included (divide).
      if (/[x/]/.test(buf) || multiplyKey || key === '/' || key === ',') return editArrayBuffer(buf, key)
    } else if (multiplyKey || /x/.test(buf)) {
      // No copy to array: an `x3` attempt is still kept as typed — so Enter
      // finds no length in it and stays inert — rather than being read as
      // the distance `3`. `/` here is an imperial fraction bar (`1/2"`).
      return editArrayBuffer(buf, key)
    }
    if (isLengthInputKey(key)) return editLengthBuffer(buf, key, getLengthUnit())
    return buf
  }

  /** The idle buffer's readout: an array spec as typed (`3×`), a length in
   *  display units. */
  private _idleReadout(): string {
    if (this.typed === '') return ''
    const arrayish = /x/.test(this.typed) || this._entryBox() === 'array'
    return arrayish ? shownList(this.typed.replace(/x/g, '×')) : this._decorate(this._typedReadout())
  }

  /** The idle box: the typed readout, red with `blocked` or with the
   *  unreadable entry's own reason. */
  private _reportIdle(blocked?: BlockedEntry): void {
    const text = this._idleReadout()
    const red = blocked ?? typedEntryBlocked(this.typed, this._entryBox())
    if (red !== undefined) this.onMeasurementCb(text, { blocked: red })
    else this.onMeasurementCb(text)
  }

  /**
   * A refused x N resolve. The previous commit's one entry was already
   * retracted and the refused attempt aborted its own history bracket, which
   * restores the document, redo stack included, exactly: one redo brings the
   * previous array (or the single copy) back.
   */
  private _restoreAfterRefusedArray(hot: NonNullable<MoveTool['arrayHot']>, genBefore: bigint): void {
    try {
      if (this.wasmScene.history_generation() !== genBefore) throw new Error('history moved during a refused array')
      if (hot.recorded) this.wasmScene.scene_redo().free()
      this.arrayHot = { ...hot, historyGen: this.wasmScene.history_generation().toString() }
      // The undo + redo moved the generation: re-arm the retype window on
      // the restored entry, or a distance typed next reports 'stale'.
      this._armRetype({ nodes: [...hot.sources, ...hot.sketchSources], guide: hot.guide, guides: hot.guides, vector: hot.vector, copyState: hot.copyState, linked: hot.linked }, hot.recorded)
    } catch {
      this.arrayHot = null
    }
  }

  /** The unit direction of a grid's second axis for a move `v`: the arrow
   *  key's drawing axis when one was chosen, else the horizontal direction
   *  most nearly perpendicular to the move (world Z crossed with it; world X
   *  when the move is vertical). Null when the chosen axis runs along the move. */
  private _gridDir2(v: readonly [number, number, number], axis2: 0 | 1 | 2 | null): [number, number, number] | null {
    const len = Math.hypot(v[0], v[1], v[2])
    if (len < 1e-12) return null
    if (axis2 !== null) {
      const d = this.axisDir(axis2)
      const cx = d[1] * v[2] - d[2] * v[1]
      const cy = d[2] * v[0] - d[0] * v[2]
      const cz = d[0] * v[1] - d[1] * v[0]
      // Near-parallel (under about 6 degrees) would stack the rows on the columns.
      return Math.hypot(cx, cy, cz) < 0.1 * len ? null : [d[0], d[1], d[2]]
    }
    // z cross v
    const hx = -v[1]
    const hy = v[0]
    const h = Math.hypot(hx, hy)
    if (h < 1e-9 * len) return [1, 0, 0]
    return [hx / h, hy / h, 0]
  }

  /** The drawing axis (0 red, 1 green, 2 blue) a laid grid's rows run along,
   *  or null when they run along none of them. */
  private _gridAxisIndex(hot: NonNullable<MoveTool['arrayHot']>): 0 | 1 | 2 | null {
    if (hot.axis2 !== null) return hot.axis2
    const d = this._gridDir2(hot.vector, null)
    if (d === null) return null
    for (const a of [0, 1, 2] as const) {
      const f = this.axisDir(a)
      if (Math.abs(f[0] * d[0] + f[1] * d[1] + f[2] * d[2]) > 0.999) return a
    }
    return null
  }

  /** An arrow key while the array window is armed (Down clears): chooses
   *  the grid's second direction. A laid grid is re-laid along it at once;
   *  otherwise the choice waits for the next two-count Enter. */
  private _chooseGridAxis(axis: 0 | 1 | 2 | null): void {
    const hot = this.arrayHot
    if (hot === null) return
    const laid = this.arrayLast?.count2 !== undefined
    if (axis !== null && this._gridDir2(hot.vector, axis) === null) {
      this.onToast(t`Rows cannot run along the move — pick another direction.`)
      return
    }
    const last = this.arrayLast
    if (laid && last !== null && this.typed === '') {
      if (axis !== hot.axis2) this._resolveArray(last, axis)
    } else {
      // Held back until Enter: the laid grid, and the hint, stay as they are.
      this.arrayHot = { ...hot, pendingAxis2: axis }
    }
  }

  /** The translations an array of `spec` lays down for the move `v`, in
   *  placement order. A grid is the lattice `i*v + j*s2` (`s2` one move long
   *  along the second direction) with the original's slot left out. */
  private _placementSteps(
    arr: NonNullable<MoveTool['arrayHot']>,
    v: [number, number, number],
    spec: ArraySpec,
  ): [number, number, number][] {
    if (spec.count2 === undefined) {
      const step: [number, number, number] =
        spec.mode === 'divide' ? [v[0] / spec.count, v[1] / spec.count, v[2] / spec.count] : v
      const out: [number, number, number][] = []
      for (let k = 1; k <= spec.count; k += 1) out.push([step[0] * k, step[1] * k, step[2] * k])
      return out
    }
    const len = Math.hypot(v[0], v[1], v[2])
    const d = this._gridDir2(v, arr.axis2) ?? this._gridDir2(v, null) ?? [1, 0, 0]
    const out: [number, number, number][] = []
    for (let i = 0; i <= spec.count; i += 1) {
      for (let j = 0; j <= spec.count2; j += 1) {
        if (i === 0 && j === 0) continue
        out.push([i * v[0] + j * len * d[0], i * v[1] + j * len * d[1], i * v[2] + j * len * d[2]])
      }
    }
    return out
  }

  /** Lay the array `spec` describes for the move `v` on the hot sources:
   *  the drawn shapes through the same translations, the objects through
   *  one call — `duplicate_selection_array` for a row, `duplicate_selection_placements`
   *  for a grid, their mixed twins when guides are carried — or a hot
   *  guide's copies through one `duplicate_guide_array` call. */
  private _arrayAt(
    arr: NonNullable<MoveTool['arrayHot']>,
    v: [number, number, number],
    spec: ArraySpec,
  ): ArrayLanding {
    if (arr.guide !== null) {
      const step: [number, number, number] =
        spec.mode === 'divide' ? [v[0] / spec.count, v[1] / spec.count, v[2] / spec.count] : v
      const affine = affineToFloat64(translationAffine(step[0], step[1], step[2]))
      const copies = this.wasmScene.duplicate_guide_array(arr.guide, affine, spec.count)
      return { guide: copies[copies.length - 1] }
    }
    const steps = this._placementSteps(arr, v, spec)
    const affines = steps.map((s) => affineToFloat64(translationAffine(s[0], s[1], s[2])))
    let guides: bigint[] = []
    const nodes = copyOwnersAndDrawing(
      this.wasmScene,
      arr.sources,
      arr.sketchSources,
      affines,
      () => {
        const copies = spec.count2 === undefined
          ? this._duplicateArray(arr.sources, arr.guides, affines[0], spec.count, arr.linked)
          : this._duplicatePlacements(arr.sources, arr.guides, affines, arr.linked)
        guides = copies.guides
        return copies.nodes
      },
      arr.guides.length > 0,
    )
    return { nodes, guides }
  }

  /** Hand an array's copies to the host: node and carried-guide copies
   *  become the selection (none when the click took the source,
   *  `_landedOnAcquired`), a lone guide's last copy the selected guide. */
  private _landArray(landed: ArrayLanding): void {
    if ('guide' in landed) {
      this.guides.landed(landed.guide)
    } else {
      this.selection = landed.nodes
      this.carriedGuides = landed.guides
      this.onArrayCommit(landed.nodes, landed.guides)
      surfaceSketchTransformReports((m) => this.onToast(m))
      this._landedOnAcquired()
    }
    this._noteLanded()
  }

  /** One `duplicate_selection_array` call over `nodes`, mapped to NodeRefs.
   *  A linked copy goes through the call that reports its wraps; the
   *  returned nodes are then placements. Carried `guides` take the mixed
   *  call, which copies them in the same step and reports the wraps either
   *  way. */
  private _duplicateArray(
    nodes: readonly NodeRef[],
    guides: readonly bigint[],
    affineF64: Float64Array,
    count: number,
    linked: boolean,
  ): CopyResult {
    this.linkedWraps = []
    const kinds = new Uint8Array(nodes.map((n) => nodeKindToNumber(n.kind)))
    const ids = new BigUint64Array(nodes.map((n) => n.id))
    if (guides.length > 0 || linked) {
      const result = parseLinkedResult(
        guides.length > 0
          ? this.wasmScene.duplicate_mixed_selection_array(kinds, ids, new BigUint64Array(guides), affineF64, count, linked)
          : this.wasmScene.duplicate_selection_array_linked(kinds, ids, affineF64, count),
      )
      this.linkedWraps = result.linked
      return { nodes: result.nodes, guides: result.guides }
    }
    const copies = this.wasmScene
      .duplicate_selection_array(kinds, ids, affineF64, count, false)
      .map(nodeRefFromJs)
    return { nodes: copies, guides: [] }
  }

  /** One `duplicate_selection_placements` call over `nodes` (a grid), mapped
   *  to NodeRefs; a linked grid reports its wraps as a linked row does, and
   *  carried `guides` take the mixed call as `_duplicateArray`'s do. */
  private _duplicatePlacements(
    nodes: readonly NodeRef[],
    guides: readonly bigint[],
    affines: readonly Float64Array[],
    linked: boolean,
  ): CopyResult {
    this.linkedWraps = []
    const kinds = new Uint8Array(nodes.map((n) => nodeKindToNumber(n.kind)))
    const ids = new BigUint64Array(nodes.map((n) => n.id))
    const flat = new Float64Array(affines.length * 12)
    affines.forEach((a, i) => flat.set(a, i * 12))
    if (guides.length > 0 || linked) {
      const result = parseLinkedResult(
        guides.length > 0
          ? this.wasmScene.duplicate_mixed_selection_placements(kinds, ids, new BigUint64Array(guides), flat, linked)
          : this.wasmScene.duplicate_selection_placements_linked(kinds, ids, flat),
      )
      this.linkedWraps = result.linked
      return { nodes: result.nodes, guides: result.guides }
    }
    const copies = this.wasmScene.duplicate_selection_placements(kinds, ids, flat, false).map(nodeRefFromJs)
    return { nodes: copies, guides: [] }
  }

  /** The array buffer as a readout, with the display glyph for `x` (the
   * buffer holds at most one, leading `x5` or trailing `5x`). */
  private _arrayReadout(): string {
    return shownList(this.arrayTyped.replace(/x/g, '×'))
  }

  /**
   * Resolve the typed ×N / /N array against the hot copy commit: one scene
   * undo retracts the previous array commit (guarded by the HISTORY
   * GENERATION, so the undo provably pops our own action and can never
   * clobber an intervening one), then ONE `duplicate_selection_array` call
   * places the whole array — leaving a single undo step for all N copies.
   * The gesture stays hot afterwards so a different count can be re-entered.
   */
  private _resolveArray(override?: ArraySpec, axis2?: 0 | 1 | 2 | null): void {
    // The resolve refreshes the document: that is not another write (D36).
    this.retype.ownWrite(() => this._resolveArrayOwn(override, axis2))
  }

  private _resolveArrayOwn(override?: ArraySpec, axis2?: 0 | 1 | 2 | null): void {
    const current = this.arrayHot
    const typedText = this.arrayTyped
    const spec = override ?? parseArraySpec(this.arrayTyped)
    this.arrayTyped = ''
    this.onMeasurementCb('')
    if (current === null || spec === null) return
    // A chosen direction takes effect only if the re-lay succeeds. An arrow
    // held back while text was typed applies now.
    const chosen = axis2 !== undefined ? axis2 : current.pendingAxis2
    const aimed = chosen === undefined ? current : { ...current, axis2: chosen }
    // A copy kind tapped since the copy applies to its array too.
    const kind = this.tapped
    const hot = kind === null || kind === 'off' ? aimed : { ...aimed, copyState: kind, linked: linkedFor(kind, getCopiesLinked()) }

    const cap = this.wasmScene.max_array_count()
    // A grid's copies are its lattice slots less the original's own.
    const placements = spec.count2 === undefined ? spec.count : (spec.count + 1) * (spec.count2 + 1) - 1
    if (placements > cap) {
      const limit = formatNumber(cap, { grouping: false })
      this.onToast(
        plural(cap, { one: `Array copy is limited to ${limit} copy`, other: `Array copy is limited to ${limit} copies` }),
      )
      return
    }
    // A grid of guides alone stacks the copies along each guide's own line;
    // carried with nodes, a guide follows each node copy instead.
    if (spec.count2 !== undefined && hot.guide !== null) {
      this.onToast(t`A guide copies along one direction only — type a single count.`)
      return
    }
    if (spec.count2 !== undefined && hot.sources.length === 0 && hot.sketchSources.length === 0 && hot.guides.length > 0) {
      this.onToast(t`Guides copy along one direction only — type a single count.`)
      return
    }

    // History-identity guard: re-resolve only if the undo stack is exactly
    // as our commit left it (top of stack = our action). The generation
    // moves on every recorded action, undo, and redo — a mutation in
    // between means the refinement window is over, and the user is told so
    // rather than Enter silently doing nothing. View-state toggles (hide/
    // tag visibility) don't move it, so decluttering the scene mid-gesture
    // keeps the window open.
    if (this.wasmScene.history_generation().toString() !== current.historyGen) {
      // Found too late: the window is over and the text goes back (D41).
      this.retype.end()
      this._noteEnded()
      this._carryIntoEnded(typedText)
      return
    }

    // Retract the previous commit/resolve: one entry, or none when it
    // recorded nothing.
    if (current.recorded) this.wasmScene.scene_undo().free()
    const genBefore = this.wasmScene.history_generation()
    let created: ArrayLanding
    try {
      created = this._arrayAt(hot, hot.vector, spec)
    } catch (err) {
      this._restoreAfterRefusedArray(current, genBefore)
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      this.onToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
      return
    }

    const recorded = this.wasmScene.history_generation() !== genBefore
    this.arrayHot = {
      ...hot,
      recorded,
      pendingAxis2: undefined,
      historyGen: this.wasmScene.history_generation().toString(),
    }
    this.arrayLast = spec
    // The grid is laid across the move; say the chosen direction was not used.
    if (spec.count2 !== undefined && hot.axis2 !== null && this._gridDir2(hot.vector, hot.axis2) === null) {
      this.arrayHot = { ...this.arrayHot, axis2: null }
      this.onToast(t`Rows cannot run along the move — pick another direction.`)
    }
    // A distance typed now re-spaces THIS array (see `_relayArray`); the
    // array is one undo step, so one undo retracts it.
    this._armRetype({ nodes: [...hot.sources, ...hot.sketchSources], guide: hot.guide, guides: hot.guides, vector: hot.vector, copyState: hot.copyState, linked: hot.linked }, recorded)
    this._landArray(created)
  }

  /**
   * Report the live distance measurement.
   * When the user has typed something, that buffer is the readout; otherwise
   * compute the signed distance along the locked axis (or total distance).
   */
  private _reportMeasurement(base: [number, number, number], dest: [number, number, number]): void {
    if (this.typed !== '') {
      this._reportTyped()
      return
    }

    let dist: number
    const lockedDir = this._lockDir()
    if (lockedDir !== null) {
      dist = (dest[0] - base[0]) * lockedDir[0]
           + (dest[1] - base[1]) * lockedDir[1]
           + (dest[2] - base[2]) * lockedDir[2]
    } else {
      const dx = dest[0] - base[0]
      const dy = dest[1] - base[1]
      const dz = dest[2] - base[2]
      dist = Math.sqrt(dx * dx + dy * dy + dz * dz)
    }

    this.onMeasurementCb(this._decorate(formatLength(dist)))
  }

  /** Prefix a "Copy" tag onto the readout while the copy toggle is on. */
  private _decorate(text: string): string {
    const shown = this._shownCopyState()
    if (shown === 'off') return text
    const kind = this._copyKindLabel(shown)
    return t({ comment: 'Measurements box readout while a copy is armed: the kind of copy (Copy, Independent copy, or Linked copy), then the measured value', message: `${kind} · ${text}` })
  }

  /** Run the base→destination dashed line, creating it on first use
   * (`_resetToIdle` clears it with the rest of the preview). */
  private _setLink(from: readonly [number, number, number], to: readonly [number, number, number]): void {
    if (this.link === null) {
      this.link = new DashedLink(() => getDrawingAxes(this.wasmScene))
      this.preview.add(this.link.line)
    }
    this.link.set(from, to)
  }

  /** Keep the dashed line's dash a constant on-screen size — the render
   * loop's per-frame screen-constant hook (Tool.updateDiskScale). */
  updateDiskScale(camera: THREE.Camera, worldPerPixel: (dist: number) => number): void {
    this.link?.fitDash(camera, worldPerPixel)
    this.endOn.updateScale(camera, worldPerPixel)
    this.heldCue.updateScale(camera, worldPerPixel)
  }

  /**
   * Rebuild the axis guide line in the preview group.
   * Called whenever lockAxis changes or the stage enters 'base'.
   * Removes the previous guide (if any) before adding a new one.
   */
  private _updateGuideLine(): void {
    // Remove old guide
    if (this.guideLine !== null) {
      this.guideLine.geometry.dispose()
      if (this.guideLine.material instanceof THREE.Material) {
        this.guideLine.material.dispose()
      }
      this.preview.remove(this.guideLine)
      this.guideLine = null
    }

    const dir = this._lockDir()
    if (this.stage.kind !== 'base' || dir === null) return

    const [bx, by, bz] = this.stage.base
    const color = this.lockAxis !== null ? AXIS_COLOR[this.lockAxis] : REFERENCE_EDGE_COLOR

    const pts = new Float32Array([
      bx - dir[0] * GUIDE_HALF_LENGTH,
      by - dir[1] * GUIDE_HALF_LENGTH,
      bz - dir[2] * GUIDE_HALF_LENGTH,
      bx + dir[0] * GUIDE_HALF_LENGTH,
      by + dir[1] * GUIDE_HALF_LENGTH,
      bz + dir[2] * GUIDE_HALF_LENGTH,
    ])

    const geo = new THREE.BufferGeometry()
    geo.setAttribute('position', new THREE.BufferAttribute(pts, 3))
    const mat = new THREE.LineBasicMaterial({ color, depthTest: false })
    const line = new THREE.LineSegments(geo, mat)
    this.preview.add(line)
    this.guideLine = line
  }
}
